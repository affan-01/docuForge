# First issues

Open these on GitHub (labels: `learning`), one per contributor.

## 1. File-size CLI
Write a CLI that takes a path and prints its size in bytes (and a human-readable
form). Handle: missing file, directory given, permission denied.
**Acceptance test:** `cargo test` covers a known-size fixture and each error path.

## 2. Directory inspector (M1)
`docuforge inspect <dir>`: walk the directory, detect supported formats by
content (PDF, PNG, JPEG, TIFF magic bytes), report file counts and bytes per
format, and list duplicates by BLAKE3 hash. Unreadable files are reported, not
fatal. Crates: `clap`, `blake3`.
**Acceptance test:** an integration test over a small fixture folder with one
duplicate, one mislabeled extension and one unreadable entry.
