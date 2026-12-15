# Development guidelines

These apply to both contributors and to any coding agent working in this repo.

- Treat both contributors as Rust beginners with coding experience.
- Explain unfamiliar concepts and design tradeoffs.
- Implement one small issue at a time; avoid broad rewrites.
- During the learning phase, guide and review; let contributors write the
  initial implementation themselves.
- Prefer safe idiomatic Rust and minimal dependencies.
- Explain any unsafe code, FFI, or unavoidable allocations.
- Add unit/integration tests and error-path tests.
- Run `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`.
- Profile release builds before optimization.
- Never invent benchmarks or claim untested features.
- Keep core functionality offline; no mandatory LLM or cloud.
- Check library and model licenses before redistribution.
- Document public interfaces and architectural decisions (docs/decisions/).
- Do not commit model binaries, secrets, private documents or generated output.
- Never modify input documents in place; write to distinct output paths.

## Current milestone

Document Inspector (see SPEC.md, milestone M1). Do not add OCR or GUI yet.
