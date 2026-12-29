//! Native snapshot storage and query boundary.
mod native;
pub(crate) use native::histogram_page;
mod path;
mod query;

use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

use heap_snapshot::SnapshotFile;
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BackendError {
    #[error(transparent)]
    Snapshot(#[from] heap_snapshot::SnapshotError),
    #[error(transparent)]
    Parse(#[from] heap_parser::ParseError),
    #[error(transparent)]
    Query(#[from] heap_query_exec::ExecutionError),
    #[error(transparent)]
    Analysis(#[from] heap_analyzer::AnalysisError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(String),
    #[error("operation cancelled")]
    Cancelled,
}

type Result<T> = std::result::Result<T, BackendError>;

pub struct Metadata {
    pub schema_version: u32,
    pub source_name: String,
    pub source_sha256: String,
    pub external: Option<heap_snapshot::ExternalSource>,
    pub source_size: u64,
    pub snapshot_count: usize,
}

pub struct Database(SnapshotFile);

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self(SnapshotFile::open(path)?))
    }

    pub fn create(
        path: &Path,
        source: &Path,
        sha: &str,
        workers: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Self> {
        let dump = heap_parser::compact::scan_for_writer(
            source,
            0,
            std::fs::metadata(source)?.len(),
            workers,
            path.parent().unwrap_or(Path::new(".")),
            cancelled,
        )?;
        Self::create_from_dump(path, source, sha, dump, cancelled)
    }

    pub(crate) fn create_from_dump(
        path: &Path,
        source: &Path,
        sha: &str,
        dump: heap_parser::compact::spill::NativeDump,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self> {
        Ok(Self(SnapshotFile::create_native(
            path, source, sha, dump, cancelled,
        )?))
    }

    pub(crate) fn stage_source(
        path: &Path,
        source: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<heap_snapshot::SnapshotBuilder> {
        Ok(heap_snapshot::SnapshotBuilder::stage(
            path, source, cancelled,
        )?)
    }

    pub(crate) fn finish_staged(
        builder: heap_snapshot::SnapshotBuilder,
        workers: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Self> {
        let dump = heap_parser::compact::scan_for_writer(
            builder.raw_path(),
            builder.raw_offset(),
            builder.source_size(),
            workers,
            builder.scratch_dir(),
            cancelled,
        )?;
        Ok(Self(builder.finish_native(dump, cancelled)?))
    }

    pub fn metadata(&self) -> Result<Metadata> {
        let m = self.0.metadata();
        Ok(Metadata {
            schema_version: m.schema_version,
            source_name: m.source_name.clone(),
            source_sha256: m.source_sha256.clone(),
            external: m.external.clone(),
            source_size: m.source_size,
            snapshot_count: m.snapshot_count,
        })
    }

    pub fn query(&self, name: &str, params: &Value, cancelled: &AtomicBool) -> Result<Value> {
        native::execute(&self.0, name, params, cancelled)
    }

    pub fn execute_ir(
        &self,
        ir: &heap_query::Query,
        params: &Value,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Value> {
        query::execute(&self.0, ir, params, cancelled)
    }
}
