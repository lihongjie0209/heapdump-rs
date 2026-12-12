use heap_query::Source;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Typed values. Decimal text is exact (not a floating-point approximation).
/// Reference(0) represents a null reference and is normalized to NULL by evaluation.
#[derive(Debug, Clone, PartialEq)]
pub enum Scalar {
    Null,
    Boolean(bool),
    Signed(i64),
    Unsigned(u64),
    Integer(num_bigint::BigInt),
    Decimal(String),
    Text(String),
    Float32(f32),
    Float64(f64),
    Reference(u64),
}

/// One cheap scan row. Adapters should keep instance fields out of columns and
/// resolve them lazily through property(), using object_address as identity.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueryRow {
    pub columns: BTreeMap<String, Scalar>,
    pub object_address: Option<u64>,
    /// Adapter-defined opaque scan identity. The interpreter only carries this
    /// token with the row; it is never a column or part of serialized output.
    pub source_context: Option<u64>,
}

pub type RowStream<'a> = Box<dyn Iterator<Item = Result<QueryRow, ExecutionError>> + 'a>;

/// The adapter binds a snapshot and reference policy. Never mixes snapshots.
pub trait QuerySource {
    /// Must stream rows; errors, including unsupported sources, are explicit.
    /// Iteration order must be deterministic for repeatable unsorted pagination.
    fn scan(&self, source: &Source) -> Result<RowStream<'_>, ExecutionError>;

    /// Resolves canonical root metadata or 1..16 ordinary field segments.
    /// Reference intermediates: zero propagates NULL; missing/dangling/primitive
    /// intermediates error. Finite cycles and typed final references are allowed.
    fn property(&self, row: &QueryRow, path: &[String]) -> Result<Scalar, ExecutionError>;

    /// Project SELECT *. Default exposes the lightweight columns unchanged.
    fn wildcard(&self, row: &QueryRow) -> Result<BTreeMap<String, Scalar>, ExecutionError> {
        Ok(row.columns.clone())
    }

    /// Complete decoded display, not ID formatting. NULL input is handled by the
    /// interpreter. None denotes the current source object (toString(alias)).
    /// Adapters must reject partial/incomplete displays instead of passing them off
    /// as complete string values usable in filters and grouping.
    fn to_string(
        &self,
        _row: &QueryRow,
        _value: Option<&Scalar>,
    ) -> Result<Scalar, ExecutionError> {
        Err(ExecutionError::unsupported(
            "complete object display is unavailable",
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionErrorKind {
    Unsupported,
    InvalidQuery,
    Type,
    Arithmetic,
    Budget,
    Cancelled,
    Source,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind:?}: {message}")]
pub struct ExecutionError {
    pub kind: ExecutionErrorKind,
    pub message: String,
}
impl ExecutionError {
    pub fn new(kind: ExecutionErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ExecutionErrorKind::Unsupported, message)
    }
    pub fn source(message: impl Into<String>) -> Self {
        Self::new(ExecutionErrorKind::Source, message)
    }
    pub(crate) fn budget(message: impl Into<String>) -> Self {
        Self::new(ExecutionErrorKind::Budget, message)
    }
}

/// Pagination is relative to Query's total LIMIT/OFFSET window, not an override.
/// The adapter holds snapshot/reference-policy context; this context holds budgets.
#[derive(Debug, Clone)]
pub struct QueryContext {
    pub limit: u64,
    pub cursor: u64,
    pub max_scanned_rows: u64,
    pub max_buffered_rows: usize,
    /// Conservative accounted retained memory, plus a separate output-byte bound.
    pub max_memory_bytes: usize,
    pub max_output_bytes: usize,
    pub cancelled: Option<Arc<AtomicBool>>,
}
impl Default for QueryContext {
    fn default() -> Self {
        Self {
            limit: 50,
            cursor: 0,
            max_scanned_rows: 1_000_000,
            max_buffered_rows: 100_000,
            max_memory_bytes: 64 * 1024 * 1024,
            max_output_bytes: 8 * 1024 * 1024,
            cancelled: None,
        }
    }
}
impl QueryContext {
    pub(crate) fn check_cancelled(&self) -> Result<(), ExecutionError> {
        if self
            .cancelled
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            Err(ExecutionError::new(
                ExecutionErrorKind::Cancelled,
                "query cancelled",
            ))
        } else {
            Ok(())
        }
    }
}
