# ADR 0005: Memory-admitted batch scheduler foundation

Status: Proposed (M4 implementation slice)

## Context

The merged `inspect --workers` feature bounds the number of active threads and
queued file paths. Actual OCR workloads differ in decoded raster size and
scratch memory, so limiting worker count alone is not an adequate admission
policy. `src/job.rs` already defines a validated job lifecycle.

## Decision

Add `src/scheduler.rs` as a reusable library component, independent of OCR
models, output formats, and SQLite.

- Require pending jobs with unique `JobId`s and positive estimates no larger
  than the configured budget. Reject an invalid batch before executing any
  tasks.
- Use a configurable pool of 1–64 worker threads and `sync_channel` for both
  the task queue and completion queue (each capacity `2 * workers`).
- Use a `Mutex`/`Condvar` byte-weighted admission counter. Each active task
  holds an RAII permit, released on success, error, or panic.
- Run a producer thread concurrently with the collector to avoid a bounded
  channel cycle: main thread never blocks submitting all work while workers
  block publishing results.
- Record per-job success, error, or recovered processor panic and transition
  `Pending -> Running -> Completed/Failed` accordingly. Other tasks continue.
- Return results in submission order, regardless of execution order.
- Report peak *estimated active bytes* for validation; no invented RSS figure.

## Usage

```rust
use std::path::PathBuf;
use docuforge::job::{Job, JobId};
use docuforge::scheduler::{BatchTask, SchedulerConfig, run_batch};

let inputs = vec!["scan-a.png", "scan-b.png"];
let tasks = inputs.into_iter().enumerate().map(|(i, path)| {
    let input = PathBuf::from(path);
    let output = input.with_extension("json");
    BatchTask::new(Job::new(JobId(i as u64), input.clone(), output), 64 * 1024 * 1024, input)
}).collect();

let report = run_batch(
    SchedulerConfig { workers: 2, memory_budget_bytes: 128 * 1024 * 1024 },
    tasks,
    |path: PathBuf| std::fs::metadata(path).map(|m| m.len()),
)?;
```

The example processes metadata only; it does **not** perform OCR or write files.

## Limitations and next work

This limit is **admission control, not a hard operating-system memory cap**.
It excludes work allocated before calling the scheduler, the vector of pending
payloads, model memory shared across workers, queued inputs, and completed
result objects. Supply lightweight paths as payloads, decode inside workers,
and add safety reserves when selecting a budget. `peak_estimated_active_bytes`
is a sum of estimates, not measured resident set size (RSS).

A future OCR adapter must choose a safe per-worker model initialization strategy,
then integrate the CLI `batch` command. Actual raster/scratch/model estimates,
cancellation, result streaming or persistence, and SQLite resume handling are
separate changes. Returning a `Vec` of results scales linearly with batch size;
for very large batches use a future ordered streaming consumer / checkpoint store.

Before claiming milestone M4 complete, benchmark representative images using
consistent RSS measurements, verify OCR output order/fidelity, and test a variety
of worker limits. There are no performance claims associated with this ADR.
