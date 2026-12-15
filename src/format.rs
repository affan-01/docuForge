//! File format detection by content ("magic bytes"), never by extension.

/// Document/image formats DocuForge v0.1 understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Format {
    Pdf,
    Png,
    Jpeg,
    Tiff,
}

/// How many leading bytes `detect` needs to see. Read this many from a file;
/// no need to load the whole thing.
pub const HEADER_LEN: usize = 8;

/// Detect the format from the first bytes of a file.
///
/// Returns `None` if the bytes match no supported format (including when
/// `header` is empty or shorter than a signature).
///
/// Signatures:
/// - PDF:  `%PDF-`
/// - PNG:  `89 50 4E 47 0D 0A 1A 0A`
/// - JPEG: `FF D8 FF`
/// - TIFF: `49 49 2A 00` (little-endian) or `4D 4D 00 2A` (big-endian)
///
/// `starts_with` on a `&[u8]` compares safely and never panics on short input.
pub fn detect(header: &[u8]) -> Option<Format> {
    // PDF: "%PDF-"
    if header.starts_with(b"%PDF-") {
        return Some(Format::Pdf);
    }

    // PNG: 89 50 4E 47 0D 0A 1A 0A
    const PNG: &[u8] = b"\x89PNG\r\n\x1A\n";
    if header.starts_with(PNG) {
        return Some(Format::Png);
    }

    // JPEG: FF D8 FF
    if header.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Format::Jpeg);
    }

    // TIFF (little-endian): 49 49 2A 00
    if header.starts_with(&[0x49, 0x49, 0x2A, 0x00]) {
        return Some(Format::Tiff);
    }

    // TIFF (big-endian): 4D 4D 00 2A
    if header.starts_with(&[0x4D, 0x4D, 0x00, 0x2A]) {
        return Some(Format::Tiff);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::{Format, HEADER_LEN, detect};

    // `b"..."` is a byte string literal: its type is `&[u8; N]`, which
    // coerces to `&[u8]` when passed to `detect`.

    #[test]
    fn detects_pdf() {
        assert_eq!(detect(b"%PDF-1.7"), Some(Format::Pdf));
    }

    #[test]
    fn detects_png() {
        assert_eq!(detect(b"\x89PNG\r\n\x1A\nrest of file"), Some(Format::Png));
    }

    #[test]
    fn detects_jpeg() {
        assert_eq!(detect(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(Format::Jpeg));
    }

    #[test]
    fn detects_tiff_little_endian() {
        assert_eq!(detect(&[0x49, 0x49, 0x2A, 0x00]), Some(Format::Tiff));
    }

    #[test]
    fn detects_tiff_big_endian() {
        assert_eq!(detect(&[0x4D, 0x4D, 0x00, 0x2A]), Some(Format::Tiff));
    }

    #[test]
    fn empty_input_is_unknown() {
        assert_eq!(detect(&[]), None);
    }

    #[test]
    fn truncated_signatures_are_unknown() {
        // Each prefix is shorter than its full signature.
        assert_eq!(detect(b"%PD"), None);
        assert_eq!(detect(b"\x89PNG\r\n\x1A"), None); // missing final `\n`
        assert_eq!(detect(&[0xFF, 0xD8]), None); // JPEG needs 3 bytes
        assert_eq!(detect(&[0x49, 0x49, 0x2A]), None); // TIFF LE needs 4
        assert_eq!(detect(&[0x4D, 0x4D, 0x00]), None); // TIFF BE needs 4
    }

    #[test]
    fn near_miss_signatures_are_unknown() {
        // One byte differs from a real signature.
        assert_eq!(detect(b"%PDX-1.7"), None);
        assert_eq!(detect(&[0xFF, 0xD8, 0x00]), None);
        assert_eq!(detect(&[0x49, 0x49, 0x00, 0x2A]), None);
        assert_eq!(detect(&[0x4D, 0x4D, 0x2A, 0x00]), None);
    }

    #[test]
    fn unknown_bytes_are_unknown() {
        assert_eq!(detect(b"hello, world"), None);
        assert_eq!(detect(&[0x00; 16]), None);
    }

    #[test]
    fn signature_fits_in_header_len() {
        // The PNG signature is the longest one, so HEADER_LEN must cover it.
        let png = b"\x89PNG\r\n\x1A\n";
        assert!(png.len() <= HEADER_LEN);
        assert_eq!(detect(&png[..HEADER_LEN]), Some(Format::Png));
    }
}
