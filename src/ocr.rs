//! OCR adapter around the `ocrs` engine (M2, step 2; see ADR 0004).
//!
//! The rest of DocuForge only sees the small types defined here
//! ([`TextRecognizer`], [`RecognizedLine`], [`BBox`]). No `ocrs` or `rten`
//! type leaks out, so the engine can be swapped later without touching the CLI
//! or the output format.
//!
//! Models are never bundled: the caller passes the paths of the detection and
//! recognition model files (ONNX) (see ADR 0004 for where they come from and why
//! they are not committed to git).

use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use image::GrayImage;
use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};
use rten::Model;

/// Why loading a model or recognizing an image failed.
#[derive(Debug)]
pub enum OcrError {
    /// A model file could not be read or is not a valid ONNX model.
    ModelLoad {
        path: PathBuf,
        source: Box<dyn Error + Send + Sync>,
    },
    /// The engine rejected the models (for example, wrong model for the job).
    Engine(Box<dyn Error + Send + Sync>),
    /// The image cannot be given to the engine (for example, zero pixels).
    InvalidImage(Box<dyn Error + Send + Sync>),
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelLoad { path, source } => {
                write!(f, "could not load model {}: {source}", path.display())
            }
            Self::Engine(e) => write!(f, "OCR engine error: {e}"),
            Self::InvalidImage(e) => write!(f, "image cannot be used for OCR: {e}"),
        }
    }
}

impl Error for OcrError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::ModelLoad { source, .. } => Some(source.as_ref()),
            Self::Engine(e) | Self::InvalidImage(e) => Some(e.as_ref()),
        }
    }
}

/// An axis-aligned box in pixel coordinates of the image given to
/// [`TextRecognizer::recognize`]. `left`/`top` are inclusive, `right`/`bottom`
/// are exclusive, and the origin is the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BBox {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// One recognized word and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognizedWord {
    pub text: String,
    pub bbox: BBox,
}

/// One recognized line of text, in reading order, with its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognizedLine {
    pub text: String,
    pub bbox: BBox,
    pub words: Vec<RecognizedWord>,
}

/// Runs text detection and recognition on grayscale images.
pub struct TextRecognizer {
    engine: OcrEngine,
}

/// Convert an `ocrs` rectangle into our own [`BBox`].
fn to_bbox(item: &impl TextItem) -> BBox {
    let rect = item.bounding_rect();
    BBox {
        left: rect.left(),
        top: rect.top(),
        right: rect.right(),
        bottom: rect.bottom(),
    }
}

fn load_model(path: &Path) -> Result<Model, OcrError> {
    Model::load_file(path).map_err(|e| OcrError::ModelLoad {
        path: path.to_path_buf(),
        source: Box::new(e),
    })
}

impl TextRecognizer {
    /// Load the detection and recognition models and build the engine.
    ///
    /// Errors: `ModelLoad` if either file is missing or not a valid model;
    /// `Engine` if the models do not fit what the engine expects.
    pub fn load(detection_model: &Path, recognition_model: &Path) -> Result<Self, OcrError> {
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(load_model(detection_model)?),
            recognition_model: Some(load_model(recognition_model)?),
            ..Default::default()
        })
        .map_err(|e| OcrError::Engine(Box::new(e)))?;
        Ok(Self { engine })
    }

    /// Find and read the text in `image`. Lines come back in reading order;
    /// an image with no text gives an empty list, which is not an error.
    ///
    /// The input is the grayscale image from [`crate::preprocess`]. Note that
    /// debug builds of the engine are extremely slow (ADR 0004): use
    /// `--release` for real images.
    pub fn recognize(&self, image: &GrayImage) -> Result<Vec<RecognizedLine>, OcrError> {
        let source = ImageSource::from_bytes(image.as_raw(), image.dimensions())
            .map_err(|e| OcrError::InvalidImage(Box::new(e)))?;
        let input = self
            .engine
            .prepare_input(source)
            .map_err(|e| OcrError::Engine(Box::new(e)))?;

        // Three stages: find words, group them into lines, read each line.
        let words = self
            .engine
            .detect_words(&input)
            .map_err(|e| OcrError::Engine(Box::new(e)))?;
        let line_boxes = self.engine.find_text_lines(&input, &words);
        let lines = self
            .engine
            .recognize_text(&input, &line_boxes)
            .map_err(|e| OcrError::Engine(Box::new(e)))?;

        // `None` means no text was found in that line box; skip it.
        Ok(lines
            .into_iter()
            .flatten()
            .map(|line| RecognizedLine {
                text: line.to_string(),
                bbox: to_bbox(&line),
                words: line
                    .words()
                    .map(|w| RecognizedWord {
                        text: w.to_string(),
                        bbox: to_bbox(&w),
                    })
                    .collect(),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use image::GrayImage;

    use super::{OcrError, TextRecognizer};

    /// A fresh, empty temp directory per test (same approach as preprocess.rs).
    fn temp_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("docuforge-ocr-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    // `TextRecognizer` has no `Debug`, so `unwrap_err` is unavailable; this
    // helper does the same job.
    fn load_error(det: &std::path::Path, rec: &std::path::Path) -> OcrError {
        match TextRecognizer::load(det, rec) {
            Ok(_) => panic!("expected loading to fail"),
            Err(e) => e,
        }
    }

    #[test]
    fn missing_model_file_is_model_load_error() {
        let dir = temp_dir("missing");
        let err = load_error(&dir.join("det.onnx"), &dir.join("rec.onnx"));
        assert!(matches!(err, OcrError::ModelLoad { .. }), "{err:?}");
        // The message names the file, so the user knows which path is wrong.
        assert!(err.to_string().contains("det.onnx"), "{err}");
    }

    #[test]
    fn garbage_model_file_is_model_load_error() {
        let dir = temp_dir("garbage");
        let det = dir.join("det.onnx");
        let rec = dir.join("rec.onnx");
        fs::write(&det, b"this is not a model").unwrap();
        fs::write(&rec, b"neither is this").unwrap();

        let err = load_error(&det, &rec);

        assert!(matches!(err, OcrError::ModelLoad { .. }), "{err:?}");
    }

    #[test]
    fn directory_as_model_path_is_model_load_error() {
        let dir = temp_dir("directory");
        let err = load_error(&dir, &dir);
        assert!(matches!(err, OcrError::ModelLoad { .. }), "{err:?}");
    }

    /// Needs the real models, which are never committed (ADR 0004). Run with:
    /// `DOCUFORGE_DET_MODEL=<det.onnx> DOCUFORGE_REC_MODEL=<rec.onnx>
    ///  cargo test --release -- --ignored`
    #[test]
    #[ignore = "needs OCR model files; see the doc comment"]
    fn blank_image_has_no_text_with_real_models() {
        let det = std::env::var("DOCUFORGE_DET_MODEL").expect("DOCUFORGE_DET_MODEL");
        let rec = std::env::var("DOCUFORGE_REC_MODEL").expect("DOCUFORGE_REC_MODEL");
        let recognizer = TextRecognizer::load(det.as_ref(), rec.as_ref()).unwrap();

        let lines = recognizer
            .recognize(&GrayImage::from_pixel(200, 100, image::Luma([255])))
            .unwrap();

        assert!(lines.is_empty(), "{lines:?}");
    }
}
