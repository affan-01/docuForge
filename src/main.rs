//! DocuForge command-line interface. Thin wrapper: all real work lives in the
//! library crate so a future GUI can reuse it.

use std::fmt::Write;
use std::path::Path;
use std::process::ExitCode;

use docuforge::inspect::{Report, inspect_dir};

const USAGE: &str = "usage: docuforge inspect <directory>\n       docuforge --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.as_slice() {
        [flag] if flag == "--version" || flag == "-V" => {
            println!("docuforge {}", docuforge::VERSION);
            ExitCode::SUCCESS
        }
        [cmd, dir] if cmd == "inspect" => run_inspect(Path::new(dir)),
        _ => {
            eprintln!("{USAGE}");
            // 2 is the conventional exit code for command-line usage errors.
            ExitCode::from(2)
        }
    }
}

fn run_inspect(root: &Path) -> ExitCode {
    match inspect_dir(root) {
        Ok(report) => {
            print!("{}", render(root, &report));
            // Unreadable files are reported but don't make the run fail.
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: cannot inspect {}: {error}", root.display());
            ExitCode::FAILURE
        }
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
            "  {name:<5} {} file(s), {} bytes",
            stats.files, stats.bytes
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

    out
}
