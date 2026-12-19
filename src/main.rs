//! DocuForge command-line interface. Thin wrapper: all real work lives in the
//! library crate so a future GUI can reuse it.

use docuforge::inspect::{Report, inspect_dir, inspect_dir_parallel};
use std::fmt::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str =
    "usage: docuforge inspect <directory> [--workers <1..64>]\n       docuforge --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.as_slice() {
        [flag] if flag == "--version" || flag == "-V" => {
            println!("docuforge {}", docuforge::VERSION);
            ExitCode::SUCCESS
        }

        [cmd, dir] if cmd == "inspect" => run_inspect(Path::new(dir), None),

        [cmd, dir, flag, count] if cmd == "inspect" && flag == "--workers" => {
            match count.parse::<usize>() {
                Ok(n) if (1..=64).contains(&n) => run_inspect(Path::new(dir), Some(n)),
                _ => {
                    eprintln!("error: worker count must be between 1 and 64");
                    ExitCode::from(2)
                }
            }
        }

        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run_inspect(root: &Path, workers: Option<usize>) -> ExitCode {
    // Start measuring inspection time
    let start = Instant::now();

    // Choose sequential or parallel inspection
    let result = match workers {
        Some(count) => inspect_dir_parallel(root, count),
        None => inspect_dir(root),
    };

    // Process the inspection result
    match result {
        Ok(report) => {
            let elapsed = start.elapsed();

            print!("{}", render(root, &report));

            println!("Inspection duration: {:.2} s", elapsed.as_secs_f64());

            println!(
                "Throughput: {:.2} files/s",
                files_per_second(report.scanned_files(), elapsed)
            );

            ExitCode::SUCCESS
        }

        Err(error) => {
            eprintln!("error: cannot inspect {}: {error}", root.display());

            ExitCode::FAILURE
        }
    }
}
fn files_per_second(files: u64, elapsed: Duration) -> f64 {
    let seconds = elapsed.as_secs_f64();

    if seconds > 0.0 {
        files as f64 / seconds
    } else {
        0.0
    }
}

/// Turn a report into human-readable text. Kept separate from printing so it
/// stays easy to test and to change.
fn render(root: &Path, report: &Report) -> String {
    // Writing into a `String` cannot fail, so the `Result`s are ignored.
    let mut out = String::new();
    let _ = writeln!(out, "Inspected: {}", root.display());

    let _ = writeln!(out, "\nFormats:");
    if report.by_format.is_empty() {
        let _ = writeln!(out, "  (none recognized)");
    }
    for (format, stats) in &report.by_format {
        let name = format!("{format:?}").to_uppercase();
        let _ = writeln!(
            out,
            "  {name:<5} {} file(s), {}",
            stats.files,
            format_bytes(stats.bytes)
        );
    }
    let _ = writeln!(out, "  unrecognized: {} file(s)", report.unrecognized);

    let _ = writeln!(out, "\nDuplicate groups: {}", report.duplicates.len());
    for group in &report.duplicates {
        let _ = writeln!(out, "  hash {}", &group.hash[..12.min(group.hash.len())]);
        for path in &group.paths {
            let _ = writeln!(out, "    {}", path.display());
        }
    }

    let _ = writeln!(out, "\nUnreadable: {}", report.unreadable.len());
    for item in &report.unreadable {
        let _ = writeln!(out, "  {}: {}", item.path.display(), item.error);
    }
    let _ = writeln!(out, "\nInspection summary:");
    let _ = writeln!(out, "  Successfully scanned: {}", report.scanned_files());
    let _ = writeln!(out, "  Recognized files: {}", report.recognized_files());
    let _ = writeln!(
        out,
        "  Recognized size: {}",
        format_bytes(report.recognized_bytes())
    );
    out
}

/// Convert a byte count into a human-readable binary size.
fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    const TIB: u64 = GIB * 1024;

    let value = bytes as f64;

    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < MIB {
        format!("{:.2} KiB", value / KIB as f64)
    } else if bytes < GIB {
        format!("{:.2} MiB", value / MIB as f64)
    } else if bytes < TIB {
        format!("{:.2} GiB", value / GIB as f64)
    } else {
        format!("{:.2} TiB", value / TIB as f64)
    }
}
#[cfg(test)]
mod tests {
    use super::format_bytes;

    #[test]
    fn formats_zero_bytes() {
        assert_eq!(format_bytes(0), "0 B");
    }

    #[test]
    fn formats_small_byte_counts() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1023), "1023 B");
    }

    #[test]
    fn formats_kibibytes() {
        assert_eq!(format_bytes(1024), "1.00 KiB");
        assert_eq!(format_bytes(1536), "1.50 KiB");
    }

    #[test]
    fn formats_mebibytes() {
        assert_eq!(format_bytes(1_048_576), "1.00 MiB");
        assert_eq!(format_bytes(1_572_864), "1.50 MiB");
    }

    #[test]
    fn formats_gibibytes() {
        assert_eq!(format_bytes(1_073_741_824), "1.00 GiB");
        assert_eq!(format_bytes(2_147_483_648), "2.00 GiB");
    }

    #[test]
    fn formats_realistic_file_sizes() {
        assert_eq!(format_bytes(49_982_798), "47.67 MiB");
        assert_eq!(format_bytes(1_414_310), "1.35 MiB");
        assert_eq!(format_bytes(996_258), "972.91 KiB");
    }
    #[test]
    fn calculates_throughput_and_handles_zero_duration() {
        use super::files_per_second;
        use std::time::Duration;

        assert_eq!(files_per_second(10, Duration::from_secs(2)), 5.0);

        assert_eq!(files_per_second(10, Duration::ZERO), 0.0);
    }
}
