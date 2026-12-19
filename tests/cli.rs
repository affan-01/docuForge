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
