//! Image loading and basic preprocessing (M2, step 1).
//!
//! This module only reads image files. It never modifies or overwrites inputs.

use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use image::imageops::{self, FilterType};
use image::{DynamicImage, GrayImage};

use crate::format::{Format, HEADER_LEN, detect};

/// Why loading or preprocessing an image failed.
#[derive(Debug)]
pub enum PreprocessError {
    /// The file could not be read (missing, a directory, permission denied...).
    Io(io::Error),
    /// The file content is not PNG, JPEG or TIFF (checked by content, not by
    /// extension; see `crate::format::detect`).
    UnsupportedFormat,
    /// The file is a PDF. PDFs are a known format but not an image; reading
    /// them is planned for a later milestone (M3).
    Pdf,
    /// The format was recognized but the data is corrupt or truncated.
    Decode(image::ImageError),
    /// `max_side` was 0, which can never be satisfied.
    InvalidMaxSide,
}

impl fmt::Display for PreprocessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "could not read image file: {e}"),
            Self::UnsupportedFormat => write!(f, "not a PNG, JPEG or TIFF image"),
            Self::Pdf => write!(
                f,
                "PDF input is not supported yet; give a PNG, JPEG or TIFF image"
            ),
            Self::Decode(e) => write!(f, "could not decode image: {e}"),
            Self::InvalidMaxSide => write!(f, "max_side must be greater than 0"),
        }
    }
}

impl Error for PreprocessError {
    /// Expose the underlying error so callers can walk the error chain.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Decode(e) => Some(e),
            Self::UnsupportedFormat | Self::Pdf | Self::InvalidMaxSide => None,
        }
    }
}

/// Read `path` and decode it as a PNG, JPEG or TIFF image.
///
/// The format is decided by content with [`detect`], never by extension, so a
/// text file named `.png` is `UnsupportedFormat`. PDF is a known format but not
/// an image, so it is rejected too, with its own `Pdf` error. The whole file is read into memory because
/// the decoder needs all of it anyway.
///
/// Errors: `Io` if the file cannot be read (missing, a directory, permission
/// denied), `Pdf` for PDF content, `UnsupportedFormat` for other content,
/// `Decode` if the data is corrupt or truncated.
pub fn load_image(path: &Path) -> Result<DynamicImage, PreprocessError> {
    // `fs::read` fails up front for directories on every OS, unlike `File::open`.
    let bytes = fs::read(path).map_err(PreprocessError::Io)?;
    decode_image(&bytes)
}

/// Decode PNG, JPEG or TIFF bytes that are already in memory.
///
/// Same rules as [`load_image`] (format decided by content, PDF rejected), for
/// callers that also need the raw bytes, for example to hash them, so the file
/// is read once and the hash always matches what was decoded.
pub fn decode_image(bytes: &[u8]) -> Result<DynamicImage, PreprocessError> {
    // `min` avoids a panic on files shorter than HEADER_LEN.
    let header = &bytes[..bytes.len().min(HEADER_LEN)];
    match detect(header) {
        Some(Format::Png | Format::Jpeg | Format::Tiff) => {}
        Some(Format::Pdf) => return Err(PreprocessError::Pdf),
        None => return Err(PreprocessError::UnsupportedFormat),
    }
    image::load_from_memory(bytes).map_err(PreprocessError::Decode)
}

/// Convert to 8-bit grayscale. Dimensions are unchanged.
pub fn to_grayscale(img: &DynamicImage) -> GrayImage {
    img.to_luma8()
}

/// Downscale so the longest side is at most `max_side`, keeping the aspect
/// ratio. Never upscales: an image already small enough is returned unchanged.
///
/// Errors: `InvalidMaxSide` if `max_side` is 0.
///
/// The new size is computed with integer math (widened to `u64` so large
/// images cannot overflow) and rounded to nearest. Each side is clamped to at
/// least 1 so very thin images never collapse to zero pixels.
///
/// Filter: `Lanczos3` is a sharp filter that preserves thin strokes well when
/// shrinking, which matters for text. It is slower than `Triangle` and can add
/// slight ringing; revisit if the M2 baseline CER suggests otherwise.
pub fn resize_to_max_side(img: &GrayImage, max_side: u32) -> Result<GrayImage, PreprocessError> {
    if max_side == 0 {
        return Err(PreprocessError::InvalidMaxSide);
    }

    let (width, height) = img.dimensions();
    let longest = width.max(height);
    // Already small enough (this also covers empty images, avoiding a divide by 0).
    if longest <= max_side {
        return Ok(img.clone());
    }

    let scale = |side: u32| -> u32 {
        let scaled =
            (u64::from(side) * u64::from(max_side) + u64::from(longest) / 2) / u64::from(longest);
        // `scaled` <= max_side, which is a u32, so this cannot truncate.
        (scaled as u32).max(1)
    };

    Ok(imageops::resize(
        img,
        scale(width),
        scale(height),
        FilterType::Lanczos3,
    ))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use image::{DynamicImage, GrayImage, Rgb, RgbImage};

    use super::{PreprocessError, load_image, resize_to_max_side, to_grayscale};

    /// A fresh, empty temp directory per test (same approach as tests/cli.rs).
    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "docuforge-preprocess-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    // --- load_image ---

    #[test]
    fn loads_png_with_expected_dimensions() {
        let dir = temp_dir("load-ok");
        let path = dir.join("tiny.png");
        // Generate the fixture in code so no binary file is committed.
        RgbImage::from_pixel(8, 4, Rgb([10, 20, 30]))
            .save(&path)
            .unwrap();

        let img = load_image(&path).unwrap();

        assert_eq!((img.width(), img.height()), (8, 4));
    }

    #[test]
    fn missing_file_is_io_error() {
        let dir = temp_dir("missing");
        let err = load_image(&dir.join("nope.png")).unwrap_err();
        assert!(matches!(err, PreprocessError::Io(_)), "{err:?}");
    }

    #[test]
    fn directory_is_io_error() {
        let dir = temp_dir("directory");
        let err = load_image(&dir).unwrap_err();
        assert!(matches!(err, PreprocessError::Io(_)), "{err:?}");
    }

    #[test]
    fn text_file_named_png_is_unsupported() {
        let dir = temp_dir("text");
        let path = dir.join("fake.png");
        fs::write(&path, b"this is not an image").unwrap();

        let err = load_image(&path).unwrap_err();

        assert!(matches!(err, PreprocessError::UnsupportedFormat), "{err:?}");
    }

    #[test]
    fn pdf_file_is_rejected_with_its_own_error() {
        let dir = temp_dir("pdf");
        let path = dir.join("doc.pdf");
        fs::write(&path, b"%PDF-1.4\n%%EOF\n").unwrap();

        let err = load_image(&path).unwrap_err();

        assert!(matches!(err, PreprocessError::Pdf), "{err:?}");
        assert!(err.to_string().contains("PDF input is not supported yet"));
    }

    #[test]
    fn truncated_png_is_decode_error() {
        let dir = temp_dir("truncated");
        let full = dir.join("full.png");
        RgbImage::from_pixel(32, 32, Rgb([1, 2, 3]))
            .save(&full)
            .unwrap();
        let bytes = fs::read(&full).unwrap();
        // Valid signature, but the file ends mid-stream.
        let cut = dir.join("cut.png");
        fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();

        let err = load_image(&cut).unwrap_err();

        assert!(matches!(err, PreprocessError::Decode(_)), "{err:?}");
    }

    // --- to_grayscale ---

    #[test]
    fn grayscale_keeps_dimensions() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(5, 7, Rgb([200, 100, 50])));
        let gray = to_grayscale(&img);
        assert_eq!((gray.width(), gray.height()), (5, 7));
    }

    // --- resize_to_max_side ---

    #[test]
    fn resize_keeps_aspect_ratio() {
        let out = resize_to_max_side(&GrayImage::new(400, 200), 100).unwrap();
        assert_eq!((out.width(), out.height()), (100, 50));
    }

    #[test]
    fn resize_handles_portrait_images() {
        let out = resize_to_max_side(&GrayImage::new(200, 400), 100).unwrap();
        assert_eq!((out.width(), out.height()), (50, 100));
    }

    #[test]
    fn resize_never_upscales() {
        let out = resize_to_max_side(&GrayImage::new(40, 20), 100).unwrap();
        assert_eq!((out.width(), out.height()), (40, 20));
    }

    #[test]
    fn resize_never_produces_zero_sized_side() {
        // 1000x1 shrunk to max 10 would round the height to 0 without care.
        let out = resize_to_max_side(&GrayImage::new(1000, 1), 10).unwrap();
        assert_eq!(out.width(), 10);
        assert!(out.height() >= 1);
    }

    #[test]
    fn resize_rejects_zero_max_side() {
        let err = resize_to_max_side(&GrayImage::new(10, 10), 0).unwrap_err();
        assert!(matches!(err, PreprocessError::InvalidMaxSide), "{err:?}");
    }
}
