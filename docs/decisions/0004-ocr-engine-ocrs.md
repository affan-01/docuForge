# 0004. OCR engine for M2: `ocrs` + RTen

Date: 2026-12-16
Status: proposed

## Context
M2 adds an `ocr` command for printed text in images. Requirements, from
SPEC.md and AGENTS.md:
- Runs fully offline; no mandatory cloud service or LLM.
- Returns text with coordinates (bounding boxes), not just a string.
- Builds on Windows and Linux without a heavy native toolchain; the team is
  new to Rust, so a plain `cargo build` matters.
- Model files are pinned and license-checked (SPEC.md section 7) and are never
  committed to git.

SPEC.md names `ocrs` + RTen as the candidate and says to evaluate PP-OCR later.

## Decision
Use the [`ocrs`](https://github.com/robertknight/ocrs) crate, which runs neural
network models on the pure-Rust [RTen](https://github.com/robertknight/rten)
runtime, for M2. Put it behind a small adapter inside DocuForge so the engine
can be swapped without touching the CLI or the output format.

### Alternatives considered
| Engine | Notes | Status of claim |
| --- | --- | --- |
| `ocrs` + RTen | Rust library and CLI; code is MIT OR Apache-2.0; extracts text with layout information; no C++ dependency | Verified from the ocrs README and docs.rs |
| Tesseract | The established open-source engine; used through C++ bindings or by running its executable | Not evaluated here; build and packaging cost on Windows is **unverified** |
| PP-OCR | Deferred by SPEC.md until after the baseline | Not evaluated |

No accuracy or speed comparison has been run. The M2 gate measures a baseline
CER (character error rate) on our own fixtures; that measurement, not this
document, decides whether `ocrs` is good enough.

### Models
- Official models are hosted on Hugging Face at
  [robertknight/ocrs](https://huggingface.co/robertknight/ocrs), as PyTorch
  checkpoints, ONNX and RTen (`.rten`) files. The training code is in
  [ocrs-models](https://github.com/robertknight/ocrs-models).
- **The model license differs from the code license.** The Hugging Face model
  card declares **CC BY-SA 4.0** (attribution and share-alike). The code is
  MIT OR Apache-2.0.
- The ocrs CLI downloads models on first run into `~/.cache/ocrs`. DocuForge
  must not rely on that: we fetch explicitly, verify a checksum, and store the
  files outside git.
- Each model gets a manifest in `models/manifests/` pinning version, source
  URL, SHA-256 or BLAKE3 hash, format, languages, license and resource needs.
- Use only the official repository. Third-party mirrors with the same file
  names exist and have no stated provenance; do not use them.

## Consequences
- Pure Rust means a simple build, but `ocrs` is described by its authors as an
  early-stage project, so expect API changes between versions; pin the version.
- Debug builds of `ocrs` are extremely slow (per its docs). Test OCR in
  `--release`, or set a higher `opt-level` for dependencies in the dev profile.
- CC BY-SA 4.0 on the models may impose attribution and share-alike obligations
  if we redistribute them or ship derivatives. Downloading at runtime instead
  of bundling reduces this but does not remove the need for a legal read before
  the M8 public release.
- Printed text only. Handwriting and unusual scripts are out of scope.
- Revisit this decision if baseline CER misses the target set in M2, or if the
  license review blocks redistribution.

## Open questions
- ~~Exact model file names and versions to pin.~~ Resolved 2026-12-20:
  `text-detection-ssfbcj81.rten` and `text-rec-checkpoint-s52qdbqt.rten`, pinned
  to Hugging Face commit `df0edd17...` in `models/manifests/`. Both files were
  downloaded and their SHA-256 and sizes match the values Hugging Face publishes.
- Which language(s) the official models cover. **Still open:** the model card
  does not say. The manifest records `en` as inferred from the ocrs default
  alphabet; the M2 baseline run should confirm it.
- ~~Whether the `ocrs-models` repository license affects our use of the weights.~~
  Answered: its `LICENSE.md` licenses the code MIT OR Apache-2.0 and says the
  weights are trained on HierText (CC BY-SA 4.0) and inherit that license. So
  CC BY-SA 4.0 applies to the weights; the legal read before M8 still stands.
- How Tesseract compares on build effort and accuracy, if we want a real
  comparison rather than a deferral.
