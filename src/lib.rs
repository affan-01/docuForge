//! DocuForge core engine.
//!
//! The engine stays independent of any interface: the CLI (and later a GUI)
//! only call into this library. Modules are added milestone by milestone;
//! see SPEC.md for the planned layout.

pub mod batch_plan;
pub mod format;
pub mod inspect;
pub mod job;
pub mod ocr;
pub mod ocr_document;
pub mod preprocess;
pub mod scheduler;

/// Crate version, exposed so the CLI and tests share one source of truth.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::VERSION.is_empty());
    }
}
