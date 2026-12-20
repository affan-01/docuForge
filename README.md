# DocuForge

A Rust-native, local-first document processing workstation: high-volume OCR and
document conversion with resource-aware scheduling, dependable recovery, accuracy
and privacy. A long-term open alternative to ABBYY FineReader.

> **Status:** planning / learning phase. `inspect` and a first `ocr` command
> (images only, not PDFs) exist; no conversion features yet, and OCR accuracy
> has not been measured.
> DocuForge is a provisional name.

## First public milestone (v0.1)

A CPU-first CLI that turns scanned PDFs into searchable PDFs, with repeatable
tests and benchmarks. Offline only: pretrained OCR models run locally; no cloud
or LLM is required. Full scope and acceptance gates are in [SPEC.md](SPEC.md).

## Getting started

```sh
rustup component add rustfmt clippy rust-analyzer
cargo run
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

No Docker, cloud account, model service or GPU SDK is needed.

### Inspect a folder

```sh
cargo run --release -- inspect ./documents
cargo run --release -- inspect ./documents --workers 4   # 1 to 64 worker threads
```

Reports counts and sizes per format (PDF, PNG, JPEG, TIFF), unrecognized files,
duplicate groups (BLAKE3) and unreadable files. It only reads; inputs are never
modified. Details: [docs/decisions/0003-inspector-behavior.md](docs/decisions/0003-inspector-behavior.md).

Example output (abridged, paths shortened) for a folder holding two identical
PDFs, two more PDFs, a PDF without an extension, a text file named `fake.pdf`
and an empty file:

```text
Formats:
  PDF   5 file(s), 2.35 KiB
  unrecognized: 2 file(s)

Duplicate groups: 1
  hash 1492292c7337
    docs/invoice-copy.pdf
    docs/invoice.pdf

Unreadable: 0
```

Format is decided from the first bytes of each file, not the extension, so the
extensionless PDF is counted and `fake.pdf` is not. The check does not validate
the whole file: a PDF cut off after its header still counts as a PDF. Exit
codes: 0 success, 1 the folder cannot be read, 2 bad command-line arguments.

### Read the text in an image (OCR)

```sh
sh scripts/fetch-models.sh            # once: download and verify the models
cargo run --release -- ocr scan.png --output result.json
```

Finds text in a PNG, JPEG or TIFF image and writes it as JSON: one block per
line with its words and pixel boxes (`[left, top, right, bottom]`, origin at the
top-left). Use `--release`: debug builds of the OCR engine are extremely slow.
The input is only read, and `--output` must be a new file: an existing file is
never overwritten. Models default to `models/files/`; override with
`--detection-model` and `--recognition-model`. Printed text only, and accuracy
is not measured yet (see [docs/decisions/0004-ocr-engine-ocrs.md](docs/decisions/0004-ocr-engine-ocrs.md)).

#### What it looks like

A clean image (Arial 28 pt, a computer-rendered test image). On the left is the
input with the boxes from the JSON drawn on it; on the right is the extracted
data, one block per line:

![A clean test image next to the JSON that ocr extracted from it](docs/images/ocr-example-clean.png)

The same text at a small size (Arial 12 pt). The words and digits are right,
but two punctuation marks are wrong (`:` read as `?`, and `,` read as `.`).
Because a wrong comma can change an amount, check extracted numbers; nothing
corrects them automatically:

![A small-text test image with the two wrongly read characters highlighted](docs/images/ocr-example-errors.png)

These are two synthetic images rendered on a computer, chosen to show the
output format and one kind of mistake. They say nothing about accuracy on real
scans or photos, which has not been measured. Of 7 such test images (PNG, JPEG
and TIFF; Arial, Times New Roman and Courier New; one small and one
low-contrast), 4 were read perfectly and 3 had one or two punctuation errors.

**PDF input is not supported yet** (planned for M3): `ocr` on a PDF stops with
"PDF input is not supported yet" and creates no output. Run `inspect` to see
which files in a folder are images. Exit codes: 0 success, 1 the image, models
or output path could not be used, 2 bad command-line arguments.

## Working on the project

- Development guidelines (for people and coding agents): [AGENTS.md](AGENTS.md)
- Architecture decisions: [docs/decisions/](docs/decisions/)
- Model manifests (no binaries): [models/manifests/](models/manifests/)

Every change goes through a small issue, a feature branch and a reviewed pull
request. CI runs fmt, clippy and tests on Linux, macOS and Windows.

## Benchmarks

None yet. We publish only measured results with their commands, fixtures and
machine details; see the release rule in SPEC.md.
