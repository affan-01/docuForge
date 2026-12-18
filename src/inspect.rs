//! Directory inspection: inventory, format detection and duplicate detection.
//!
//! This module only reads files. It never modifies or moves inputs.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::format::{Format, HEADER_LEN, detect};

/// Count and total size for one format.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FormatStats {
    pub files: u64,
    pub bytes: u64,
}

/// Files with identical content (same BLAKE3 hash).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateGroup {
    /// Hex-encoded BLAKE3 hash shared by every file in `paths`.
    pub hash: String,
    /// Always 2 or more entries, sorted for stable output.
    pub paths: Vec<PathBuf>,
}

/// A file that could not be read. Reported, never fatal.
#[derive(Debug)]
pub struct Unreadable {
    pub path: PathBuf,
    pub error: io::Error,
}

/// Result of inspecting a directory tree.
#[derive(Debug, Default)]
pub struct Report {
    /// Per-format totals. `BTreeMap` keeps output order deterministic.
    pub by_format: BTreeMap<Format, FormatStats>,
    /// Readable files that matched no supported format.
    pub unrecognized: u64,
    pub duplicates: Vec<DuplicateGroup>,
    pub unreadable: Vec<Unreadable>,
}

impl Report {
    /// Number of successfully inspected files
    /// whose formats were recognized.
    pub fn recognized_files(&self) -> u64 {
        self.by_format.values().map(|stats| stats.files).sum()
    }

    /// Total number of successfully inspected files.
    pub fn scanned_files(&self) -> u64 {
        self.recognized_files() + self.unrecognized
    }

    /// Combined size of recognized documents.
    pub fn recognized_bytes(&self) -> u64 {
        self.by_format.values().map(|stats| stats.bytes).sum()
    }
}

/// Walk `root` recursively and build a [`Report`].
///
/// Errors: returns `Err` only if `root` itself is missing or not a directory.
/// Problems with individual entries go into `Report::unreadable` instead.
///
/// Symlinks are skipped: following them could loop forever or escape `root`.
/// Each file is opened once: the header is read for format detection, then the
/// rest is streamed through BLAKE3, so no file is ever loaded fully into memory.
pub fn inspect_dir(root: &Path) -> io::Result<Report> {
    if !fs::metadata(root)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a directory", root.display()),
        ));
    }

    let mut report = Report::default();
    let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();

    // An explicit stack instead of recursion: deep trees can't overflow the
    // call stack.
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                report.unreadable.push(Unreadable { path: dir, error });
                continue;
            }
        };

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    report.unreadable.push(Unreadable {
                        path: dir.clone(),
                        error,
                    });
                    continue;
                }
            };
            let path = entry.path();
            // `DirEntry::file_type` does not follow symlinks.
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(error) => {
                    report.unreadable.push(Unreadable { path, error });
                    continue;
                }
            };

            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file() {
                match scan_file(&path) {
                    Ok((format, bytes, hash)) => {
                        match format {
                            Some(format) => {
                                let stats = report.by_format.entry(format).or_default();
                                stats.files += 1;
                                stats.bytes += bytes;
                            }
                            None => report.unrecognized += 1,
                        }
                        by_hash.entry(hash).or_default().push(path);
                    }
                    Err(error) => report.unreadable.push(Unreadable { path, error }),
                }
            }
            // Symlinks and other special files are ignored.
        }
    }

    report.duplicates = by_hash
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .map(|(hash, mut paths)| {
            paths.sort();
            DuplicateGroup { hash, paths }
        })
        .collect();
    report.duplicates.sort_by(|a, b| a.paths.cmp(&b.paths));
    report.unreadable.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(report)
}

/// Read one file once: detect its format and compute its size and BLAKE3 hash.
fn scan_file(path: &Path) -> io::Result<(Option<Format>, u64, String)> {
    let mut file = fs::File::open(path)?;

    // A single `read` may return fewer bytes than asked, so use `take` +
    // `read_to_end` to reliably get up to HEADER_LEN bytes.
    let mut header = Vec::with_capacity(HEADER_LEN);
    (&mut file)
        .take(HEADER_LEN as u64)
        .read_to_end(&mut header)?;

    let mut hasher = blake3::Hasher::new();
    hasher.update(&header);
    let mut total = header.len() as u64;

    // Stream the remainder in fixed-size chunks (bounded memory), counting
    // bytes as we go.
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }

    Ok((
        detect(&header),
        total,
        hasher.finalize().to_hex().to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{Format, inspect_dir};
    use std::fs;
    use std::path::{Path, PathBuf};

    // Sample file contents. Only the leading bytes matter for detection.
    const PDF_BYTES: &[u8] = b"%PDF-1.7\nsome body text";
    const PNG_BYTES: &[u8] = b"\x89PNG\r\n\x1A\nimage data";
    const JPEG_BYTES: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];

    /// A scratch directory under the OS temp dir, deleted when dropped.
    ///
    /// `Drop` is a trait Rust calls automatically when a value goes out of
    /// scope, so cleanup happens even if an assertion panics.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            // The process id keeps parallel test runs from colliding.
            let path = std::env::temp_dir()
                .join(format!("docuforge-inspect-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp dir");
            TempDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        /// Write `bytes` to `rel` (relative to the temp dir), creating parent
        /// directories as needed. Returns the full path written.
        fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let full = self.0.join(rel);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).expect("create parent dirs");
            }
            fs::write(&full, bytes).expect("write test file");
            full
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn empty_dir_gives_empty_report() {
        let tmp = TempDir::new("empty");
        let report = inspect_dir(tmp.path()).expect("empty dir is valid");

        assert!(report.by_format.is_empty());
        assert_eq!(report.unrecognized, 0);
        assert!(report.duplicates.is_empty());
        assert!(report.unreadable.is_empty());
    }

    #[test]
    fn walks_nested_directories() {
        let tmp = TempDir::new("nested");
        tmp.write("top.pdf", PDF_BYTES);
        tmp.write("a/b/deep.png", PNG_BYTES);
        tmp.write("a/c/scan.jpg", JPEG_BYTES);

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(report.by_format[&Format::Pdf].files, 1);
        assert_eq!(report.by_format[&Format::Png].files, 1);
        assert_eq!(report.by_format[&Format::Jpeg].files, 1);
        assert_eq!(report.unrecognized, 0);
    }

    #[test]
    fn detects_by_content_not_extension() {
        // JPEG bytes saved under a `.pdf` name must be reported as JPEG.
        let tmp = TempDir::new("mislabeled");
        tmp.write("x.pdf", JPEG_BYTES);

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(report.by_format[&Format::Jpeg].files, 1);
        assert!(!report.by_format.contains_key(&Format::Pdf));
    }

    #[test]
    fn counts_unrecognized_files() {
        let tmp = TempDir::new("unrecognized");
        tmp.write("notes.txt", b"hello");
        tmp.write("empty.bin", b"");

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(report.unrecognized, 2);
        assert!(report.by_format.is_empty());
    }

    #[test]
    fn sums_file_count_and_bytes_per_format() {
        let tmp = TempDir::new("totals");
        let short = b"\x89PNG\r\n\x1A\nA";
        let long = b"\x89PNG\r\n\x1A\nABCDEFGH";
        tmp.write("one.png", short);
        tmp.write("two.png", long);

        let report = inspect_dir(tmp.path()).expect("inspect");
        let png = &report.by_format[&Format::Png];

        assert_eq!(png.files, 2);
        assert_eq!(png.bytes, (short.len() + long.len()) as u64);
    }

    #[test]
    fn groups_identical_files_as_duplicates() {
        let tmp = TempDir::new("dupes");
        let a = tmp.write("one/a.pdf", PDF_BYTES);
        let b = tmp.write("two/b.pdf", PDF_BYTES);
        tmp.write("three/c.pdf", b"%PDF-1.4 different content");

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(report.duplicates.len(), 1, "only one identical set");
        let group = &report.duplicates[0];
        assert_eq!(group.paths.len(), 2);
        assert!(group.paths.contains(&a));
        assert!(group.paths.contains(&b));
        // Paths are sorted for stable output.
        assert!(group.paths[0] < group.paths[1]);
        // BLAKE3 hashes are 32 bytes, so 64 hex characters.
        assert_eq!(group.hash.len(), 64);
        assert!(group.hash.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn no_duplicates_when_all_contents_differ() {
        let tmp = TempDir::new("unique");
        tmp.write("a.pdf", b"%PDF-1.7 first");
        tmp.write("b.pdf", b"%PDF-1.7 second");

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert!(report.duplicates.is_empty());
    }

    #[test]
    fn missing_root_is_an_error() {
        let tmp = TempDir::new("missing-root");
        let missing = tmp.path().join("does-not-exist");

        let err = inspect_dir(&missing).expect_err("missing root must fail");

        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn root_that_is_a_file_is_an_error() {
        let tmp = TempDir::new("root-is-file");
        let file = tmp.write("just-a-file.pdf", PDF_BYTES);

        assert!(inspect_dir(&file).is_err());
    }

    #[test]
    fn large_files_are_hashed_past_the_first_chunk() {
        // Bigger than the 64 KiB read buffer, so the streaming loop runs
        // several times. Files differing only in the last byte must not match.
        let mut base = b"\x89PNG\r\n\x1A\n".to_vec();
        base.resize(200_000, 0xAB);
        let mut tweaked = base.clone();
        *tweaked.last_mut().unwrap() = 0xCD;

        let tmp = TempDir::new("large");
        tmp.write("a.png", &base);
        tmp.write("b.png", &base);
        tmp.write("c.png", &tweaked);

        let report = inspect_dir(tmp.path()).expect("inspect");

        let png = &report.by_format[&Format::Png];
        assert_eq!(png.files, 3);
        assert_eq!(png.bytes, 3 * 200_000);
        assert_eq!(report.duplicates.len(), 1);
        assert_eq!(report.duplicates[0].paths.len(), 2);
    }

    #[test]
    fn multiple_duplicate_groups_are_reported_in_stable_order() {
        let tmp = TempDir::new("two-groups");
        tmp.write("z1.pdf", b"%PDF-1.7 zzz");
        tmp.write("z2.pdf", b"%PDF-1.7 zzz");
        tmp.write("a1.png", PNG_BYTES);
        tmp.write("a2.png", PNG_BYTES);
        tmp.write("a3.png", PNG_BYTES);

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(report.duplicates.len(), 2);
        assert_eq!(report.duplicates[0].paths.len(), 3); // a*.png sorts first
        assert_eq!(report.duplicates[1].paths.len(), 2);
        for group in &report.duplicates {
            assert!(group.paths.windows(2).all(|w| w[0] < w[1]));
        }
    }

    #[test]
    fn empty_files_count_as_duplicates_of_each_other() {
        // Documents current behavior: identical content (even none) matches.
        let tmp = TempDir::new("empty-dupes");
        tmp.write("a.bin", b"");
        tmp.write("b.bin", b"");

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(report.unrecognized, 2);
        assert_eq!(report.duplicates.len(), 1);
    }

    #[test]
    fn inspection_does_not_modify_inputs() {
        let tmp = TempDir::new("readonly");
        let a = tmp.write("a.pdf", PDF_BYTES);
        let b = tmp.write("sub/b.png", PNG_BYTES);

        inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(fs::read(&a).unwrap(), PDF_BYTES);
        assert_eq!(fs::read(&b).unwrap(), PNG_BYTES);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn unreadable_file_is_reported_not_fatal() {
        use std::os::windows::fs::OpenOptionsExt;

        let tmp = TempDir::new("unreadable");
        tmp.write("ok.png", PNG_BYTES);
        let locked = tmp.write("locked.pdf", PDF_BYTES);
        // share_mode(0) opens the file exclusively, so other opens fail.
        let _guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&locked)
            .expect("lock file");

        let report = inspect_dir(tmp.path()).expect("inspect still succeeds");

        assert_eq!(report.unreadable.len(), 1);
        assert_eq!(report.unreadable[0].path, locked);
        assert_eq!(report.by_format[&Format::Png].files, 1);
        assert!(!report.by_format.contains_key(&Format::Pdf));
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_reported_not_fatal() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = TempDir::new("unreadable");
        tmp.write("ok.png", PNG_BYTES);
        let locked = tmp.write("locked.pdf", PDF_BYTES);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(&locked).is_ok() {
            return; // running as root: permissions don't apply, can't test
        }

        let report = inspect_dir(tmp.path()).expect("inspect still succeeds");

        assert_eq!(report.unreadable.len(), 1);
        assert_eq!(report.unreadable[0].path, locked);
        assert_eq!(report.by_format[&Format::Png].files, 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_skipped() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new("symlinks");
        let real = tmp.write("real.png", PNG_BYTES);
        // A link to a file: must not be counted a second time.
        symlink(&real, tmp.path().join("link.png")).expect("create symlink");
        // A link back to the root: following it would loop forever.
        symlink(tmp.path(), tmp.path().join("loop")).expect("create symlink");

        let report = inspect_dir(tmp.path()).expect("inspect");

        assert_eq!(report.by_format[&Format::Png].files, 1);
        assert!(report.duplicates.is_empty());
    }
    #[test]
    fn empty_report_has_zero_totals() {
        let report = super::Report::default();

        assert_eq!(report.recognized_files(), 0);
        assert_eq!(report.scanned_files(), 0);
        assert_eq!(report.recognized_bytes(), 0);
    }

    #[test]
    fn report_aggregates_file_statistics() {
        let mut report = super::Report::default();

        report.by_format.insert(
            crate::format::Format::Pdf,
            super::FormatStats {
                files: 2,
                bytes: 2048,
            },
        );

        report.by_format.insert(
            crate::format::Format::Png,
            super::FormatStats {
                files: 3,
                bytes: 4096,
            },
        );

        report.unrecognized = 4;

        assert_eq!(report.recognized_files(), 5);
        assert_eq!(report.scanned_files(), 9);
        assert_eq!(report.recognized_bytes(), 6144);
    }
}
