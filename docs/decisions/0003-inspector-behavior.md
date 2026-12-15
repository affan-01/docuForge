# 0003. Document Inspector behavior (M1)

Date: 2026-12-15
Status: proposed

## Context
`docuforge inspect <dir>` inventories a directory tree, detects formats and
finds duplicate files. Several behaviors are not obvious from SPEC.md and need
to be fixed so tests and users can rely on them.

## Decision
- **Detect by content, never by extension.** Only the first `HEADER_LEN` (8)
  bytes are inspected, matching magic bytes for PDF, PNG, JPEG and TIFF.
- **Symlinks are skipped.** Following them could loop forever or escape the
  inspected tree. Only regular files and directories are visited.
- **One open per file.** The header is read for detection, then the rest is
  streamed through BLAKE3 in 64 KiB chunks, so memory stays bounded however
  large a file is.
- **Duplicates are by content hash (BLAKE3)**, across all readable files, not
  only recognized formats. Empty files therefore count as duplicates of each
  other. Groups need 2+ paths; paths and groups are sorted for stable output.
- **Per-entry errors are not fatal.** An unreadable file or directory goes into
  `Report::unreadable` and the run continues and exits 0. Only a missing or
  non-directory root is an error (exit code 1).
- **No input is modified.** Inspection only reads.
- **Exit codes:** 0 success, 1 inspection error, 2 usage error.

## Consequences
- Large trees are slow on first read (OS and antivirus scanning); there is no
  progress output yet.
- Hard links to one file are reported as duplicates, like real copies.
- A near-duplicate (same page, different encoding) is not detected; that would
  need a different technique than exact hashing.
