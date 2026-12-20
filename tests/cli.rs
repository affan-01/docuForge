//! End-to-end tests: run the real `docuforge` binary.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

/// Cargo builds the binary for integration tests and tells us where it is.
fn docuforge(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_docuforge"))
        .args(args)
        .output()
        .expect("run docuforge")
}

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("docuforge-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create temp dir");
    path
}

#[test]
fn inspect_prints_report_and_succeeds() {
    let dir = temp_dir("ok");
    let png = b"\x89PNG\r\n\x1A\nimage data";
    fs::write(dir.join("a.png"), png).unwrap();
    fs::write(dir.join("copy.png"), png).unwrap();
    fs::write(dir.join("notes.txt"), b"hello").unwrap();

    let out = docuforge(&["inspect", dir.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("PNG"), "{stdout}");
    assert!(stdout.contains("2 file(s)"), "{stdout}");
    assert!(stdout.contains("unrecognized: 1"), "{stdout}");
    assert!(stdout.contains("Duplicate groups: 1"), "{stdout}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inspect_missing_directory_fails_with_message() {
    let dir = temp_dir("missing").join("nope");

    let out = docuforge(&["inspect", dir.to_str().unwrap()]);

    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("error:"));
}

#[test]
fn no_arguments_prints_usage_and_exits_2() {
    let out = docuforge(&[]);

    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage:"));
}

#[test]
fn version_flag_prints_version() {
    let out = docuforge(&["--version"]);

    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains(docuforge_version()));
}

fn docuforge_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
#[test]
fn inspect_displays_statistics() {
    let dir = temp_dir("statistics");

    fs::write(dir.join("document.pdf"), b"%PDF-1.7\nexample content").unwrap();

    fs::write(dir.join("notes.txt"), b"ordinary text").unwrap();

    let out = docuforge(&["inspect", dir.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    assert!(stdout.contains("Inspection summary:"), "{stdout}");
    assert!(stdout.contains("Successfully scanned: 2"), "{stdout}");
    assert!(stdout.contains("Recognized files: 1"), "{stdout}");
    assert!(stdout.contains("Recognized size: 24 B"), "{stdout}");
    assert!(stdout.contains("Inspection duration:"), "{stdout}");
    assert!(stdout.contains("Throughput:"), "{stdout}");

    let _ = fs::remove_dir_all(&dir);
}
#[test]
fn inspect_with_parallel_workers_succeeds() {
    let dir = temp_dir("parallel-cli");

    fs::write(dir.join("one.pdf"), b"%PDF-1.7\nexample").unwrap();
    fs::write(dir.join("two.pdf"), b"%PDF-1.7\nexample").unwrap();

    let out = docuforge(&["inspect", dir.to_str().unwrap(), "--workers", "4"]);

    assert!(out.status.success());

    let stdout = String::from_utf8_lossy(&out.stdout);

    assert!(stdout.contains("Successfully scanned: 2"));
    assert!(stdout.contains("Recognized files: 2"));
    assert!(stdout.contains("Duplicate groups: 1"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inspect_rejects_zero_workers() {
    let out = docuforge(&["inspect", ".", "--workers", "0"]);

    assert_eq!(out.status.code(), Some(2));

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("worker count must be between 1 and 64"));
}

// --- ocr ---

/// A tiny valid PNG written by the `image` crate (no binary fixture committed).
fn write_png(path: &std::path::Path) {
    image::RgbImage::from_pixel(32, 16, image::Rgb([255, 255, 255]))
        .save(path)
        .unwrap();
}

#[test]
fn ocr_without_output_prints_usage_and_exits_2() {
    let out = docuforge(&["ocr", "scan.png"]);

    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("missing --output"), "{stderr}");
    assert!(stderr.contains("usage:"), "{stderr}");
}

#[test]
fn ocr_missing_image_fails_before_loading_models() {
    let dir = temp_dir("ocr-missing-image");
    let output = dir.join("out.json");

    let out = docuforge(&[
        "ocr",
        dir.join("nope.png").to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ]);

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert!(!output.exists(), "no output may be created on failure");
}

#[test]
fn ocr_rejects_a_text_file_named_png() {
    let dir = temp_dir("ocr-fake-png");
    let input = dir.join("fake.png");
    fs::write(&input, b"not an image").unwrap();
    let output = dir.join("out.json");

    let out = docuforge(&[
        "ocr",
        input.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ]);

    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a PNG, JPEG or TIFF"));
    assert!(!output.exists());
}

#[test]
fn ocr_explains_that_pdf_input_is_not_supported_yet() {
    let dir = temp_dir("ocr-pdf");
    let input = dir.join("doc.pdf");
    fs::write(&input, b"%PDF-1.7\nexample content").unwrap();
    let output = dir.join("out.json");

    let out = docuforge(&[
        "ocr",
        input.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ]);

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("PDF input is not supported yet"),
        "{stderr}"
    );
    assert!(!output.exists());
    assert_eq!(fs::read(&input).unwrap(), b"%PDF-1.7\nexample content");
}

#[test]
fn ocr_missing_models_fails_with_hint_and_creates_no_output() {
    let dir = temp_dir("ocr-missing-models");
    let input = dir.join("page.png");
    write_png(&input);
    let output = dir.join("out.json");

    let out = docuforge(&[
        "ocr",
        input.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--detection-model",
        dir.join("det.onnx").to_str().unwrap(),
        "--recognition-model",
        dir.join("rec.onnx").to_str().unwrap(),
    ]);

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("det.onnx"), "{stderr}");
    assert!(stderr.contains("fetch-models.sh"), "{stderr}");
    assert!(!output.exists());
}

#[test]
fn ocr_never_overwrites_an_existing_output_or_the_input() {
    let dir = temp_dir("ocr-no-overwrite");
    let input = dir.join("page.png");
    write_png(&input);
    let original = fs::read(&input).unwrap();
    let existing = dir.join("existing.json");
    fs::write(&existing, b"keep me").unwrap();

    // Output is an existing file.
    let out = docuforge(&[
        "ocr",
        input.to_str().unwrap(),
        "--output",
        existing.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("already exists"));
    assert_eq!(fs::read(&existing).unwrap(), b"keep me");

    // Output is the input image itself.
    let out = docuforge(&[
        "ocr",
        input.to_str().unwrap(),
        "--output",
        input.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("already exists"));
    assert_eq!(fs::read(&input).unwrap(), original);
}

/// Needs the real models (never committed; see ADR 0004). Run with
/// `DOCUFORGE_DET_MODEL=<det.onnx> DOCUFORGE_REC_MODEL=<rec.onnx>
///  cargo test --release --test cli -- --ignored`
#[test]
#[ignore = "needs OCR model files; see the doc comment"]
fn ocr_writes_json_for_a_blank_image_with_real_models() {
    let det = std::env::var("DOCUFORGE_DET_MODEL").expect("DOCUFORGE_DET_MODEL");
    let rec = std::env::var("DOCUFORGE_REC_MODEL").expect("DOCUFORGE_REC_MODEL");
    let dir = temp_dir("ocr-real");
    let input = dir.join("blank.png");
    image::RgbImage::from_pixel(200, 100, image::Rgb([255, 255, 255]))
        .save(&input)
        .unwrap();
    let before = fs::read(&input).unwrap();
    let output = dir.join("out.json");

    let out = docuforge(&[
        "ocr",
        input.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--detection-model",
        &det,
        "--recognition-model",
        &rec,
    ]);

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = fs::read_to_string(&output).unwrap();
    assert!(json.contains("\"schema_version\": 1"), "{json}");
    assert!(json.contains("\"document_id\": \"blake3:"), "{json}");
    assert!(json.contains("\"blocks\": []"), "{json}");
    assert_eq!(fs::read(&input).unwrap(), before, "input must not change");
}
