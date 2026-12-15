# DocuForge specification (v0.1 draft)

Derived from the DocuForge Project & Rust Development Guide (planning edition,
15 Dec 2026). Everything here is a proposed decision; revise after early
experiments and record changes in `docs/decisions/`.

## 1. Goal

An offline, memory-budgeted batch OCR engine with page-level routing, persistent
job recovery and searchable PDF output. Core bet: avoid unnecessary work (native
text bypass, caching, bounded memory) while preserving accuracy and visual
fidelity.

## 2. Scope

| v0.1 (MVP) | Later |
| --- | --- |
| PDF/PNG/JPEG input; TIFF if supported | Full PDF editing, DOCX fidelity, EPUB/FB2 |
| English printed OCR; native-text bypass | Multilingual, handwriting, equations, translation |
| Searchable PDF, text, JSON; CLI batch mode | Tables/XLSX, desktop correction, comparison |
| Bounded workers, checkpoints, benchmark suite | GPU scheduling, local search, optional LLM |

Non-goals for v0.1: GUI, cloud inference, feature parity with FineReader.

## 3. Planned CLI (not implemented)

```
docuforge inspect ./documents
docuforge ocr input.png --output result.json
docuforge convert scan.pdf --output searchable.pdf
docuforge batch ./input --output ./out --memory-mib 1024
docuforge resume <job-id>
```

Implement in this order: inspect → ocr → convert → batch/resume.

## 4. Pipeline

1. **Ingest and classify**: detect format by content (not extension), hash
   content, inspect PDF text/image regions, reject malformed or oversized input.
2. **Render and preprocess**: render only needed pages; rotate, deskew, resize,
   contrast.
3. **Recognize and reconcile**: use trustworthy native text; OCR scanned
   regions; keep coordinates and scores.
4. **Normalize and persist**: store page results in the Document Intermediate
   Representation (DIR), committed atomically.
5. **Review and export**: build searchable PDF, text, JSON from the DIR, never by
   rerunning OCR.

## 5. Document Intermediate Representation

```json
{
  "schema_version": 1,
  "document_id": "blake3:<hex>",
  "pages": [{
    "page_number": 1,
    "blocks": [{
      "id": "block-01",
      "type": "paragraph",
      "text": "Invoice number: 0142",
      "bbox": [32, 42, 120, 65],
      "source": "ocr",
      "model_score": 0.97
    }]
  }]
}
```

To decide before M3: coordinate space, units, origin and rotation handling.
Production adds token geometry, reading order, model/version, preprocessing
parameters and corrections. Model scores are not calibrated probabilities.

## 6. Searchable PDF requirements

- Preserve original appearance and existing text; overlay an invisible text
  layer at correctly transformed coordinates.
- Handle rotation, crop boxes, fonts and Unicode mappings; test selection,
  copy, search and rendering after export.
- Never modify originals; document metadata/signature effects.

## 7. Models

Candidate for printed text: `ocrs` + RTen (evaluate PP-OCR later). Each model
has a manifest in `models/manifests/` pinning version, source URL, hash,
format, languages, license and resource needs. Verify checksums and licenses
before use; never execute untrusted model code.

## 8. Scheduling and recovery

```
estimated_worker_cost = raster + scratch + inference
available = budget - shared_models - safety_reserve
workers   = min(cpu_limit, floor(available / worker_cost))
```

Admission control, not a hard OS cap. Bounded channels only; ordered results.
Start sequential, measure, then add a bounded pool and byte-weighted permits.

Jobs and page states live in SQLite: `pending → running → completed | failed |
cancelled`. Commit page result and status in one transaction; on restart,
requeue stale `running` pages and finalize exports atomically. Never mark output
complete before it is validated.

## 9. Validation

| Measure | Target |
| --- | --- |
| Throughput | pages/sec, latency distribution; aspirational 2× baseline |
| Peak memory | consistent RSS measurement; aspirational 50% less than baseline |
| Accuracy | CER/WER matched to baseline (OCRmyPDF primary) |
| PDF fidelity | rendered-page comparison, text selection, rotated pages |
| Recovery | interrupted batch reuses committed pages, none duplicated or missing |

**Release rule:** no invented benchmark results. A faster run is not an
improvement if it drops text, corrupts output, or silently lowers quality. Store
raw measurements, commands, fixtures and machine metadata in the repo.

## 10. Milestones

| # | Weeks | Deliverable | Acceptance gate |
| --- | --- | --- | --- |
| M0 | 1–3 | Rust fundamentals, file-size CLI | Both implement and test small CLIs independently |
| M1 | 2–3 | `inspect`: inventory, format detection, BLAKE3 duplicates | Tests incl. error paths; works on both OSes |
| M2 | 4–6 | Preprocessing + `ocr` via ocrs | Sample images recognized locally with coordinates and baseline CER |
| M3 | 7–8 | `convert` to searchable PDF | Passes on scanned, native and mixed fixtures |
| M4 | 9–10 | Bounded scheduler | Ordered output; memory measured at several worker limits |
| M5 | 11 | Persistent batch state, `resume` | Interrupted job resumes without reprocessing verified pages |
| M6 | 12 | Benchmarks and regression tests | Raw reports published |
| M7 | 13–14 | Desktop prototype (egui) | Deferred if CLI unstable |
| M8 | 15–16 | Public release | CI on all OSes, docs, license checks |

If a milestone fails its gate, reduce scope rather than add features.

## 11. Ownership

- **Contributor A, document pipeline:** ingestion, PDF rendering, OCR adapter,
  geometry, text layer, accuracy fixtures.
- **Contributor B, runtime and reliability:** CLI, job model, worker pool,
  scheduling, SQLite checkpoints, benchmark harness.

Agree on traits, schemas and fixtures before building dependent modules.

## 12. Risks

PDF parser vulnerabilities, decompression bombs, very large images, unsafe FFI,
native binary packaging (PDFium), model and font licensing, reading order, OCR
errors. Limit resources, preserve originals, never silently correct important
values. Do not copy ABBYY code or branding.
