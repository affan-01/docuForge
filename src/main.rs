//! DocuForge command-line interface. Thin wrapper: all real work lives in the
//! library crate so a future GUI can reuse it.

use docuforge::inspect::{Report, inspect_dir, inspect_dir_parallel};
use docuforge::ocr::TextRecognizer;
use docuforge::ocr_document::{prepare_image_file, recognize};
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: docuforge inspect <directory> [--workers <1..64>]
       docuforge ocr <image> --output <result.json> [--detection-model <file>] [--recognition-model <file>]
       docuforge --version";

/// Where `scripts/fetch-models.sh` puts the models, relative to the current
/// directory. Override with `--detection-model` / `--recognition-model`.
const DEFAULT_DETECTION_MODEL: &str = "models/files/text-detection.onnx";
const DEFAULT_RECOGNITION_MODEL: &str = "models/files/text-recognition.onnx";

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

        [cmd, rest @ ..] if cmd == "ocr" => match parse_ocr_args(rest) {
            Ok(args) => run_ocr(&args),
            Err(message) => {
                eprintln!("error: {message}\n{USAGE}");
                ExitCode::from(2)
            }
        },

        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Parsed command line of `docuforge ocr`.
#[derive(Debug, PartialEq, Eq)]
struct OcrArgs {
    input: PathBuf,
    output: PathBuf,
    detection_model: PathBuf,
    recognition_model: PathBuf,
}

/// Parse the arguments after `ocr`: one input path plus `--output` (`-o`),
/// and optional `--detection-model` and `--recognition-model`.
fn parse_ocr_args(args: &[String]) -> Result<OcrArgs, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut detection: Option<PathBuf> = None;
    let mut recognition: Option<PathBuf> = None;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        // Each flag takes the next argument as its value.
        let slot = match arg.as_str() {
            "--output" | "-o" => &mut output,
            "--detection-model" => &mut detection,
            "--recognition-model" => &mut recognition,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            _ => {
                if input.replace(PathBuf::from(arg)).is_some() {
                    return Err("only one input image is allowed".to_string());
                }
                continue;
            }
        };
        let value = iter.next().ok_or_else(|| format!("{arg} needs a value"))?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!("{arg} was given more than once"));
        }
    }

    Ok(OcrArgs {
        input: input.ok_or("missing input image")?,
        output: output.ok_or("missing --output <result.json>")?,
        detection_model: detection.unwrap_or_else(|| PathBuf::from(DEFAULT_DETECTION_MODEL)),
        recognition_model: recognition.unwrap_or_else(|| PathBuf::from(DEFAULT_RECOGNITION_MODEL)),
    })
}

/// Read an image, find its text and write the result as JSON.
///
/// The input is only ever read. The output must be a new file: an existing
/// path (which includes the input itself) is refused and never overwritten.
fn run_ocr(args: &OcrArgs) -> ExitCode {
    if args.output.exists() {
        eprintln!(
            "error: {} already exists; existing files are never overwritten, choose a new --output path",
            args.output.display()
        );
        return ExitCode::FAILURE;
    }

    // Cheap checks first: a bad image should fail before the models load.
    let image = match prepare_image_file(&args.input) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("error: cannot read {}: {error}", args.input.display());
            return ExitCode::FAILURE;
        }
    };

    let recognizer = match TextRecognizer::load(&args.detection_model, &args.recognition_model) {
        Ok(recognizer) => recognizer,
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!(
                "hint: download the models with `sh scripts/fetch-models.sh`, or pass --detection-model and --recognition-model"
            );
            return ExitCode::FAILURE;
        }
    };

    let start = Instant::now();
    let document = match recognize(&recognizer, image) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("error: OCR failed on {}: {error}", args.input.display());
            return ExitCode::FAILURE;
        }
    };
    let elapsed = start.elapsed();

    // `create_new` fails if the file appeared since the check above, so a
    // race cannot make us overwrite anything. Nothing is created on failure
    // above, so no half-written output is left behind.
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args.output)
        .and_then(|mut file| file.write_all(document.to_json().as_bytes()));
    if let Err(error) = written {
        eprintln!("error: cannot write {}: {error}", args.output.display());
        return ExitCode::FAILURE;
    }

    println!(
        "Recognized {} line(s) in {:.2} s; wrote {}",
        document.lines.len(),
        elapsed.as_secs_f64(),
        args.output.display()
    );
    ExitCode::SUCCESS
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
    use std::path::PathBuf;

    use super::{
        DEFAULT_DETECTION_MODEL, DEFAULT_RECOGNITION_MODEL, OcrArgs, format_bytes, parse_ocr_args,
    };

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn ocr_args_use_default_models() {
        let parsed = parse_ocr_args(&args(&["scan.png", "--output", "out.json"])).unwrap();
        assert_eq!(
            parsed,
            OcrArgs {
                input: PathBuf::from("scan.png"),
                output: PathBuf::from("out.json"),
                detection_model: PathBuf::from(DEFAULT_DETECTION_MODEL),
                recognition_model: PathBuf::from(DEFAULT_RECOGNITION_MODEL),
            }
        );
    }

    #[test]
    fn ocr_args_accept_any_order_short_flag_and_model_overrides() {
        let parsed = parse_ocr_args(&args(&[
            "-o",
            "out.json",
            "--detection-model",
            "d.onnx",
            "scan.png",
            "--recognition-model",
            "r.onnx",
        ]))
        .unwrap();
        assert_eq!(parsed.input, PathBuf::from("scan.png"));
        assert_eq!(parsed.output, PathBuf::from("out.json"));
        assert_eq!(parsed.detection_model, PathBuf::from("d.onnx"));
        assert_eq!(parsed.recognition_model, PathBuf::from("r.onnx"));
    }

    #[test]
    fn ocr_args_reject_bad_input() {
        for (list, needle) in [
            (vec!["--output", "o.json"], "missing input image"),
            (vec!["a.png"], "missing --output"),
            (vec!["a.png", "--output"], "needs a value"),
            (
                vec!["a.png", "b.png", "--output", "o.json"],
                "only one input",
            ),
            (
                vec!["a.png", "--output", "o", "--output", "p"],
                "more than once",
            ),
            (
                vec!["a.png", "--output", "o", "--bogus"],
                "unknown option --bogus",
            ),
        ] {
            let error = parse_ocr_args(&args(&list)).unwrap_err();
            assert!(error.contains(needle), "{list:?} -> {error}");
        }
    }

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
