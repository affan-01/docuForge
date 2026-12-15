# DocuForge

A Rust-native, local-first document processing workstation: high-volume OCR and
document conversion with resource-aware scheduling, dependable recovery, accuracy
and privacy. A long-term open alternative to ABBYY FineReader.

> **Status:** planning / learning phase. Only `inspect` exists so far; no OCR or
> conversion features yet.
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
```

Reports counts and sizes per format (PDF, PNG, JPEG, TIFF), unrecognized files,
duplicate groups (BLAKE3) and unreadable files. It only reads; inputs are never
modified. Details: [docs/decisions/0003-inspector-behavior.md](docs/decisions/0003-inspector-behavior.md).

## Working on the project

- Development guidelines (for people and coding agents): [AGENTS.md](AGENTS.md)
- Architecture decisions: [docs/decisions/](docs/decisions/)
- Model manifests (no binaries): [models/manifests/](models/manifests/)

Every change goes through a small issue, a feature branch and a reviewed pull
request. CI runs fmt, clippy and tests on Linux, macOS and Windows.

## Benchmarks

None yet. We publish only measured results with their commands, fixtures and
machine details; see the release rule in SPEC.md.
