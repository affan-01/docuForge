# 0002. Initial scope and repository direction

Date: 2026-12-15
Status: proposed

## Context
This repository started as an empty Rust scaffold under a different name. The
DocuForge guide defines the project's direction and a learning-first plan.

## Decision
- Repurpose the repository as DocuForge, a single Cargo package (split into a
  workspace only when module boundaries are stable).
- v0.1 scope as in SPEC.md section 2; CPU-first; offline; English printed text.
- OCR backend candidate: `ocrs` + RTen, to be confirmed in M2.
- License: open; to be chosen jointly after reviewing dependency and model
  licenses (candidates: MIT OR Apache-2.0, or Apache-2.0).

## Consequences
No OCR, PDF or GUI code is added before the M1 Document Inspector gate is met.
The GitHub repository should be renamed (e.g. `docuforge`) once the name is
confirmed.
