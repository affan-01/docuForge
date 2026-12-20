//! Run OCR on one image file and describe the result as JSON (M2, step 3).
//!
//! The JSON follows the document representation in SPEC.md section 5, with
//! one page and one block per recognized line. Open decisions from SPEC.md
//! ("coordinate space, units, origin and rotation") are settled for now like
//! this, and may change before M3:
//! - Coordinates are pixels of the input image, origin at the top-left,
//!   `bbox = [left, top, right, bottom]`. The image is not resized, so these
//!   are also the original image's pixels.
//! - Boxes can slightly exceed the image (for example a left edge of -3),
//!   because the engine reports them unclamped; they are passed through as is.
//! - There is no `model_score`: the engine adapter does not provide one, and we
//!   do not invent one.
//!
//! Nothing here writes to disk; the caller decides where the JSON goes, so the
//! input image is never touched.

use std::error::Error;
use std::fmt::{self, Write};
use std::fs;
use std::path::Path;

use image::GrayImage;

use crate::ocr::{BBox, OcrError, RecognizedLine, TextRecognizer};
use crate::preprocess::{PreprocessError, decode_image, to_grayscale};

/// An image that was read, hashed and converted, ready for OCR.
pub struct PreparedImage {
    /// `blake3:<hex>` of the exact file bytes that were decoded.
    pub document_id: String,
    pub gray: GrayImage,
}

/// What OCR found in one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrDocument {
    pub document_id: String,
    pub width: u32,
    pub height: u32,
    pub lines: Vec<RecognizedLine>,
}

/// Why reading an image or recognizing its text failed.
#[derive(Debug)]
pub enum OcrDocumentError {
    Image(PreprocessError),
    Ocr(OcrError),
}

impl fmt::Display for OcrDocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(e) => write!(f, "{e}"),
            Self::Ocr(e) => write!(f, "{e}"),
        }
    }
}

impl Error for OcrDocumentError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Image(e) => Some(e),
            Self::Ocr(e) => Some(e),
        }
    }
}

/// Read `path` once, hash the bytes, decode them and convert to grayscale.
///
/// Errors: see [`PreprocessError`] (missing file, not a PNG/JPEG/TIFF, corrupt).
pub fn prepare_image_file(path: &Path) -> Result<PreparedImage, PreprocessError> {
    let bytes = fs::read(path).map_err(PreprocessError::Io)?;
    let gray = to_grayscale(&decode_image(&bytes)?);
    Ok(PreparedImage {
        document_id: format!("blake3:{}", blake3::hash(&bytes).to_hex()),
        gray,
    })
}

/// Run OCR on a prepared image.
pub fn recognize(
    recognizer: &TextRecognizer,
    image: PreparedImage,
) -> Result<OcrDocument, OcrDocumentError> {
    let lines = recognizer
        .recognize(&image.gray)
        .map_err(OcrDocumentError::Ocr)?;
    Ok(OcrDocument {
        document_id: image.document_id,
        width: image.gray.width(),
        height: image.gray.height(),
        lines,
    })
}

/// Quote and escape `s` as a JSON string (RFC 8259): quote, backslash and all
/// control characters are escaped; everything else, including non-ASCII text,
/// is written as is (JSON is UTF-8).
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Remaining control characters (below U+0020) need \u escapes.
            c if (c as u32) < 0x20 => {
                // Writing into a `String` cannot fail.
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_bbox(b: &BBox) -> String {
    format!("[{}, {}, {}, {}]", b.left, b.top, b.right, b.bottom)
}

impl OcrDocument {
    /// The document as pretty-printed JSON (2-space indent, trailing newline).
    pub fn to_json(&self) -> String {
        // Writing into a `String` cannot fail, so the `Result`s are ignored.
        let mut out = String::new();
        let _ = writeln!(out, "{{");
        let _ = writeln!(out, "  \"schema_version\": 1,");
        let _ = writeln!(
            out,
            "  \"document_id\": {},",
            json_string(&self.document_id)
        );
        let _ = writeln!(out, "  \"pages\": [");
        let _ = writeln!(out, "    {{");
        let _ = writeln!(out, "      \"page_number\": 1,");
        let _ = writeln!(out, "      \"width\": {},", self.width);
        let _ = writeln!(out, "      \"height\": {},", self.height);
        if self.lines.is_empty() {
            let _ = writeln!(out, "      \"blocks\": []");
        } else {
            let _ = writeln!(out, "      \"blocks\": [");
            for (i, line) in self.lines.iter().enumerate() {
                let _ = writeln!(out, "        {{");
                let _ = writeln!(out, "          \"id\": \"block-{:02}\",", i + 1);
                let _ = writeln!(out, "          \"type\": \"line\",");
                let _ = writeln!(out, "          \"text\": {},", json_string(&line.text));
                let _ = writeln!(out, "          \"bbox\": {},", json_bbox(&line.bbox));
                let _ = writeln!(out, "          \"source\": \"ocr\",");
                if line.words.is_empty() {
                    let _ = writeln!(out, "          \"words\": []");
                } else {
                    let _ = writeln!(out, "          \"words\": [");
                    for (j, word) in line.words.iter().enumerate() {
                        let comma = if j + 1 < line.words.len() { "," } else { "" };
                        let _ = writeln!(
                            out,
                            "            {{\"text\": {}, \"bbox\": {}}}{comma}",
                            json_string(&word.text),
                            json_bbox(&word.bbox)
                        );
                    }
                    let _ = writeln!(out, "          ]");
                }
                let comma = if i + 1 < self.lines.len() { "," } else { "" };
                let _ = writeln!(out, "        }}{comma}");
            }
            let _ = writeln!(out, "      ]");
        }
        let _ = writeln!(out, "    }}");
        let _ = writeln!(out, "  ]");
        let _ = writeln!(out, "}}");
        out
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use image::{Rgb, RgbImage};

    use super::{OcrDocument, json_string, prepare_image_file};
    use crate::ocr::{BBox, RecognizedLine, RecognizedWord};
    use crate::preprocess::PreprocessError;

    fn temp_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("docuforge-ocrdoc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    fn bbox(left: i32, top: i32, right: i32, bottom: i32) -> BBox {
        BBox {
            left,
            top,
            right,
            bottom,
        }
    }

    // --- json_string ---

    #[test]
    fn json_string_escapes_quotes_backslashes_and_controls() {
        assert_eq!(json_string("plain"), "\"plain\"");
        assert_eq!(json_string("a\"b"), "\"a\\\"b\"");
        assert_eq!(json_string("a\\b"), "\"a\\\\b\"");
        assert_eq!(json_string("a\nb\tc\rd"), "\"a\\nb\\tc\\rd\"");
        assert_eq!(json_string("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn json_string_keeps_non_ascii_text() {
        assert_eq!(json_string("café €"), "\"café €\"");
    }

    // --- to_json ---

    #[test]
    fn json_for_a_document_with_one_line() {
        let doc = OcrDocument {
            document_id: "blake3:abc".to_string(),
            width: 200,
            height: 100,
            lines: vec![RecognizedLine {
                text: "Hi \"you\"".to_string(),
                bbox: bbox(-3, 4, 50, 20),
                words: vec![
                    RecognizedWord {
                        text: "Hi".to_string(),
                        bbox: bbox(-3, 4, 10, 20),
                    },
                    RecognizedWord {
                        text: "\"you\"".to_string(),
                        bbox: bbox(12, 4, 50, 20),
                    },
                ],
            }],
        };

        let json = doc.to_json();

        for expected in [
            "\"schema_version\": 1,",
            "\"document_id\": \"blake3:abc\",",
            "\"page_number\": 1,",
            "\"width\": 200,",
            "\"height\": 100,",
            "\"id\": \"block-01\",",
            "\"text\": \"Hi \\\"you\\\"\",",
            "\"bbox\": [-3, 4, 50, 20],",
            "\"source\": \"ocr\",",
            "{\"text\": \"Hi\", \"bbox\": [-3, 4, 10, 20]},",
            "{\"text\": \"\\\"you\\\"\", \"bbox\": [12, 4, 50, 20]}\n",
        ] {
            assert!(json.contains(expected), "missing {expected:?} in:\n{json}");
        }
        assert!(json.ends_with("}\n"));
        // No model_score: nothing provides one.
        assert!(!json.contains("model_score"));
    }

    #[test]
    fn json_for_a_document_without_text_has_empty_blocks() {
        let doc = OcrDocument {
            document_id: "blake3:abc".to_string(),
            width: 1,
            height: 1,
            lines: vec![],
        };
        assert!(doc.to_json().contains("\"blocks\": []"));
    }

    #[test]
    fn json_numbers_blocks_in_order_with_commas_between() {
        let line = |t: &str| RecognizedLine {
            text: t.to_string(),
            bbox: bbox(0, 0, 1, 1),
            words: vec![],
        };
        let doc = OcrDocument {
            document_id: "x".to_string(),
            width: 1,
            height: 1,
            lines: vec![line("one"), line("two")],
        };

        let json = doc.to_json();

        let first = json.find("block-01").unwrap();
        let second = json.find("block-02").unwrap();
        assert!(first < second);
        // The first block closes with a comma, the last one without.
        assert_eq!(json.matches("        },\n").count(), 1);
        assert_eq!(json.matches("        }\n").count(), 1);
    }

    // --- prepare_image_file ---

    #[test]
    fn prepare_hashes_the_file_bytes_and_keeps_dimensions() {
        let dir = temp_dir("prepare");
        let path = dir.join("tiny.png");
        RgbImage::from_pixel(8, 4, Rgb([1, 2, 3]))
            .save(&path)
            .unwrap();

        let prepared = prepare_image_file(&path).unwrap();

        let expected = format!(
            "blake3:{}",
            blake3::hash(&fs::read(&path).unwrap()).to_hex()
        );
        assert_eq!(prepared.document_id, expected);
        assert_eq!((prepared.gray.width(), prepared.gray.height()), (8, 4));
    }

    #[test]
    fn prepare_reports_missing_and_non_image_files() {
        let dir = temp_dir("prepare-errors");

        let missing = prepare_image_file(&dir.join("nope.png")).err().unwrap();
        assert!(matches!(missing, PreprocessError::Io(_)), "{missing:?}");

        let text = dir.join("fake.png");
        fs::write(&text, b"not an image").unwrap();
        let unsupported = prepare_image_file(&text).err().unwrap();
        assert!(
            matches!(unsupported, PreprocessError::UnsupportedFormat),
            "{unsupported:?}"
        );
    }
}
