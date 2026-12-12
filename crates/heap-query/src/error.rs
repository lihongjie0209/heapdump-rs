use std::ops::Range;

/// Stable diagnostic category; byte spans refer to the original UTF-8 input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryErrorKind {
    Syntax,
    Unsupported,
    InvalidLiteral,
    ResourceLimit,
}

/// A frontend diagnostic, independent of backend execution errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind:?} at bytes {span:?}: {message}")]
pub struct QueryError {
    pub kind: QueryErrorKind,
    pub span: Range<usize>,
    pub message: String,
}
impl QueryError {
    pub(crate) fn new(
        kind: QueryErrorKind,
        span: Range<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            span,
            message: message.into(),
        }
    }
}
