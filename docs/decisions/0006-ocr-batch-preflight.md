# ADR 0006: OCR batch preflight planning

Status: Proposed (stacked on M4 scheduler PR)

## Context

The scheduler is deliberately generic; it accepts pending `Job` values with
estimated active-task memory and lightweight payloads. The OCR adapter handles
one image at a time. We need a bridge that checks inputs and output names
before any expensive model loading or concurrent work begins.

## Decision

Introduce `src/batch_plan.rs` with `plan_image_batch`, accepting explicit image
paths, an existing output directory, and a positive estimated-work budget.
It returns `BatchTask<PathBuf>` objects ready for `run_batch`.

- Use content-based format guessing, not filename extensions, for PNG/JPEG/TIFF.
- Read image dimensions from headers without decoding complete pixel buffers.
- Estimate per-job work as `compressed bytes + 16 * width * height + 32 MiB`.
- Refuse input symlinks, repeated canonical inputs, output name collisions,
  and pre-existing outputs. Reject any estimate larger than the budget.
- Preserve submission order with predictable `JobId`s starting at zero.
- Create **no output files** and initialize **no OCR models** during planning.

## Limitations and follow-up

The cost formula is a conservative heuristic, **not measured RSS**. It does not
include shared or per-worker OCR models, process overhead, queued input paths,
completed outputs or decoder-specific transient allocations. The later OCR
executor must reserve model memory and protect against unexpected allocations.

Header inspection does not fully validate image data; corrupt images may fail
when decoded later. Input and output filesystem state may change after planning;
output creation must use atomic no-clobber semantics at execution time.

The next PR will connect this plan to real OCR workers and CLI batch execution,
including a deliberate per-worker model initialization and output strategy.
