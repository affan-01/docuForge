//! Preflight planning for future image OCR batches (M4 -> M2 integration).
//!
//! Reads image headers, not image pixels, and produces scheduler-ready jobs.
//! The memory estimate is conservative policy, not an RSS guarantee. Nothing
//! here writes output files or loads OCR models.

use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use image::{ImageFormat, ImageReader};

use crate::job::{Job, JobId};
use crate::scheduler::BatchTask;

/// A per-image reserve for decoding and OCR scratch buffers. Model memory is
/// excluded; the batch executor must reserve it before choosing its budget.
const IMAGE_SCRATCH_RESERVE: u64 = 32 * 1024 * 1024;
/// A planning allowance for decoded RGB, grayscale and temporary raster data.
const ESTIMATED_BYTES_PER_PIXEL: u64 = 16;

#[derive(Debug)]
pub enum BatchPlanError {
    ZeroBudget,
    OutputDirectory {
        path: PathBuf,
        source: io::Error,
    },
    OutputNotDirectory(PathBuf),
    InputIo {
        path: PathBuf,
        source: io::Error,
    },
    InputNotRegularFile(PathBuf),
    DuplicateInput(PathBuf),
    MissingFileName(PathBuf),
    UnsupportedImage(PathBuf),
    ImageHeader {
        path: PathBuf,
        source: image::ImageError,
    },
    InvalidDimensions(PathBuf),
    ArithmeticOverflow(PathBuf),
    OutputCollision(PathBuf),
    OutputAlreadyExists(PathBuf),
    TooManyJobs,
    ExceedsBudget {
        path: PathBuf,
        estimate: u64,
        budget: u64,
    },
}

impl fmt::Display for BatchPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroBudget => write!(f, "batch memory budget must be positive"),
            Self::OutputDirectory { path, source } => {
                write!(
                    f,
                    "cannot resolve output directory {}: {source}",
                    path.display()
                )
            }
            Self::OutputNotDirectory(path) => {
                write!(f, "output path is not a directory: {}", path.display())
            }
            Self::InputIo { path, source } => {
                write!(f, "cannot inspect {}: {source}", path.display())
            }
            Self::InputNotRegularFile(path) => {
                write!(f, "input is not a regular file: {}", path.display())
            }
            Self::DuplicateInput(path) => {
                write!(f, "duplicate input file: {}", path.display())
            }
            Self::MissingFileName(path) => {
                write!(f, "input has no file name: {}", path.display())
            }
            Self::UnsupportedImage(path) => {
                write!(f, "unsupported image format: {}", path.display())
            }
            Self::ImageHeader { path, source } => {
                write!(
                    f,
                    "cannot read image dimensions from {}: {source}",
                    path.display()
                )
            }
            Self::InvalidDimensions(path) => {
                write!(f, "invalid image dimensions: {}", path.display())
            }
            Self::ArithmeticOverflow(path) => {
                write!(
                    f,
                    "image is too large to estimate safely: {}",
                    path.display()
                )
            }
            Self::OutputCollision(path) => {
                write!(f, "multiple inputs would produce {}", path.display())
            }
            Self::OutputAlreadyExists(path) => {
                write!(
                    f,
                    "refusing to overwrite existing output {}",
                    path.display()
                )
            }
            Self::TooManyJobs => write!(f, "too many jobs to assign unique IDs"),
            Self::ExceedsBudget {
                path,
                estimate,
                budget,
            } => {
                write!(
                    f,
                    "{} needs estimated {estimate} bytes; budget is {budget}",
                    path.display()
                )
            }
        }
    }
}

impl Error for BatchPlanError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::OutputDirectory { source, .. } | Self::InputIo { source, .. } => Some(source),
            Self::ImageHeader { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Plan explicit image inputs for a later OCR batch, in submission order.
///
/// `output_dir` must already exist. Input symlinks, duplicate source files,
/// unsupported formats, existing outputs and naming collisions are rejected.
/// No outputs are created. File extensions are not trusted for image detection.
/// A successful plan may still encounter corrupt image data during decoding.
///
/// Memory is an estimate: compressed input length + 16 bytes/pixel + 32 MiB.
/// It excludes shared OCR models and other process memory. Admission limits
/// do not prevent allocations beyond the estimate at runtime.
pub fn plan_image_batch(
    inputs: &[PathBuf],
    output_dir: &Path,
    memory_budget_bytes: u64,
) -> Result<Vec<BatchTask<PathBuf>>, BatchPlanError> {
    if memory_budget_bytes == 0 {
        return Err(BatchPlanError::ZeroBudget);
    }
    let root = output_dir
        .canonicalize()
        .map_err(|source| BatchPlanError::OutputDirectory {
            path: output_dir.to_path_buf(),
            source,
        })?;
    if !root.is_dir() {
        return Err(BatchPlanError::OutputNotDirectory(root));
    }

    let mut tasks = Vec::with_capacity(inputs.len());
    let mut unique_inputs = HashSet::with_capacity(inputs.len());
    let mut unique_outputs = HashSet::with_capacity(inputs.len());

    for (index, input) in inputs.iter().enumerate() {
        // Refuse symlinks even if their target is a regular image file.
        let metadata = fs::symlink_metadata(input).map_err(|source| BatchPlanError::InputIo {
            path: input.clone(),
            source,
        })?;
        if !metadata.file_type().is_file() {
            return Err(BatchPlanError::InputNotRegularFile(input.clone()));
        }
        let canonical = input
            .canonicalize()
            .map_err(|source| BatchPlanError::InputIo {
                path: input.clone(),
                source,
            })?;
        if !unique_inputs.insert(canonical.clone()) {
            return Err(BatchPlanError::DuplicateInput(input.clone()));
        }

        let stem = input
            .file_stem()
            .ok_or_else(|| BatchPlanError::MissingFileName(input.clone()))?;
        let mut output = root.join(stem);
        output.set_extension("json");
        if !unique_outputs.insert(output.clone()) {
            return Err(BatchPlanError::OutputCollision(output));
        }
        // symlink_metadata catches even dangling symlinks, unlike exists().
        match fs::symlink_metadata(&output) {
            Ok(_) => return Err(BatchPlanError::OutputAlreadyExists(output)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(BatchPlanError::InputIo {
                    path: output,
                    source,
                });
            }
        }

        let mut reader = ImageReader::open(input).map_err(|source| BatchPlanError::InputIo {
            path: input.clone(),
            source,
        })?;
        // `open` guesses from the extension; clear it before guessing from bytes
        // so a text file named `.png` cannot masquerade as an image.
        reader.clear_format();
        let reader = reader
            .with_guessed_format()
            .map_err(|source| BatchPlanError::InputIo {
                path: input.clone(),
                source,
            })?;
        if !matches!(
            reader.format(),
            Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Tiff)
        ) {
            return Err(BatchPlanError::UnsupportedImage(input.clone()));
        }
        let (width, height) =
            reader
                .into_dimensions()
                .map_err(|source| BatchPlanError::ImageHeader {
                    path: input.clone(),
                    source,
                })?;
        if width == 0 || height == 0 {
            return Err(BatchPlanError::InvalidDimensions(input.clone()));
        }
        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or_else(|| BatchPlanError::ArithmeticOverflow(input.clone()))?;
        let estimate = pixels
            .checked_mul(ESTIMATED_BYTES_PER_PIXEL)
            .and_then(|v| v.checked_add(metadata.len()))
            .and_then(|v| v.checked_add(IMAGE_SCRATCH_RESERVE))
            .ok_or_else(|| BatchPlanError::ArithmeticOverflow(input.clone()))?;
        if estimate > memory_budget_bytes {
            return Err(BatchPlanError::ExceedsBudget {
                path: input.clone(),
                estimate,
                budget: memory_budget_bytes,
            });
        }

        let id = u64::try_from(index).map_err(|_| BatchPlanError::TooManyJobs)?;
        tasks.push(BatchTask::new(
            Job::new(JobId(id), canonical.clone(), output),
            estimate,
            canonical,
        ));
    }
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

    fn fixture_dir() -> PathBuf {
        let n = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("docuforge-batch-plan-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_png(path: &Path) {
        RgbImage::from_pixel(4, 3, Rgb([255, 255, 255]))
            .save(path)
            .unwrap();
    }

    const BUDGET: u64 = 128 * 1024 * 1024;

    #[test]
    fn plans_images_in_input_order_and_never_writes_outputs() {
        let dir = fixture_dir();
        let a = dir.join("a.png");
        let b = dir.join("b.png");
        write_png(&a);
        write_png(&b);
        let tasks = plan_image_batch(&[b.clone(), a.clone()], &dir, BUDGET).unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].job.id(), JobId(0));
        assert_eq!(tasks[1].job.id(), JobId(1));
        assert_eq!(tasks[0].job.input(), b.canonicalize().unwrap().as_path());
        assert_eq!(
            tasks[0].job.output(),
            dir.canonicalize().unwrap().join("b.json").as_path()
        );
        assert_eq!(tasks[0].payload, b.canonicalize().unwrap());
        assert!(tasks.iter().all(|t| t.estimated_memory_bytes > 0));
        assert!(!dir.join("a.json").exists());
        assert!(!dir.join("b.json").exists());
    }

    #[test]
    fn rejects_zero_and_insufficient_budget() {
        let dir = fixture_dir();
        let image = dir.join("a.png");
        write_png(&image);
        assert!(matches!(
            plan_image_batch(std::slice::from_ref(&image), &dir, 0),
            Err(BatchPlanError::ZeroBudget)
        ));
        assert!(matches!(
            plan_image_batch(&[image], &dir, 10),
            Err(BatchPlanError::ExceedsBudget { .. })
        ));
    }

    #[test]
    fn rejects_output_collision_without_writing() {
        let dir = fixture_dir();
        let a = dir.join("scan.png");
        let b = dir.join("scan.jpg");
        write_png(&a);
        // Content (not extension) determines the format.
        fs::copy(&a, &b).unwrap();
        assert!(matches!(
            plan_image_batch(&[a, b], &dir, BUDGET),
            Err(BatchPlanError::OutputCollision(_))
        ));
        assert!(!dir.join("scan.json").exists());
    }

    #[test]
    fn existing_outputs_are_not_overwritten() {
        let dir = fixture_dir();
        let image = dir.join("a.png");
        write_png(&image);
        fs::write(dir.join("a.json"), "original").unwrap();
        assert!(matches!(
            plan_image_batch(&[image], &dir, BUDGET),
            Err(BatchPlanError::OutputAlreadyExists(_))
        ));
        assert_eq!(fs::read_to_string(dir.join("a.json")).unwrap(), "original");
    }

    #[test]
    fn rejects_duplicate_sources_and_non_images() {
        let dir = fixture_dir();
        let image = dir.join("a.png");
        write_png(&image);
        assert!(matches!(
            plan_image_batch(&[image.clone(), image], &dir, BUDGET),
            Err(BatchPlanError::DuplicateInput(_))
        ));
        let fake = dir.join("fake.png");
        fs::write(&fake, "not an image").unwrap();
        assert!(matches!(
            plan_image_batch(&[fake], &dir, BUDGET),
            Err(BatchPlanError::UnsupportedImage(_))
        ));
    }

    #[test]
    fn empty_inputs_are_allowed_but_output_directory_must_exist() {
        let dir = fixture_dir();
        assert!(plan_image_batch(&[], &dir, BUDGET).unwrap().is_empty());
        assert!(matches!(
            plan_image_batch(&[], &dir.join("missing"), BUDGET),
            Err(BatchPlanError::OutputDirectory { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_input_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = fixture_dir();
        let image = dir.join("a.png");
        write_png(&image);
        let link = dir.join("link.png");
        symlink(image, &link).unwrap();
        assert!(matches!(
            plan_image_batch(&[link], &dir, BUDGET),
            Err(BatchPlanError::InputNotRegularFile(_))
        ));
    }
}
