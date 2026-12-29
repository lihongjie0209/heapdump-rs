//! Immutable heap snapshots with paged fixed-width native indexes.
//! Dense identifiers are private snapshot-local positions, not HPROF addresses.
mod blocks;
mod format;
mod reader;
mod source;
pub use source::ExternalSource;
mod writer;

pub use reader::{MAX_PAGE_ITEMS, ObjectHandle, SnapshotFile, SnapshotView};
use serde::{Deserialize, Serialize};
pub use writer::SnapshotBuilder;

/// Metadata shared by all snapshots in one index.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotFileMetadata {
    pub schema_version: u32,
    pub source_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<ExternalSource>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_sha256: String,
    pub source_size: u64,
    pub snapshot_count: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("snapshot I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid snapshot: {0}")]
    Invalid(String),
    #[error("unsupported snapshot version: {0}")]
    UnsupportedVersion(u32),
    #[error("operation cancelled")]
    Cancelled,
    #[error("snapshot metadata: {0}")]
    Json(#[from] serde_json::Error),
    #[error("payload: {0}")]
    Parse(#[from] heap_parser::ParseError),
    #[error("analysis: {0}")]
    Analysis(#[from] heap_analyzer::AnalysisError),
}

pub(crate) type Result<T> = std::result::Result<T, SnapshotError>;
pub(crate) fn invalid(message: impl Into<String>) -> SnapshotError {
    SnapshotError::Invalid(message.into())
}
pub(crate) fn check(cancel: &dyn Fn() -> bool) -> Result<()> {
    if cancel() {
        Err(SnapshotError::Cancelled)
    } else {
        Ok(())
    }
}
