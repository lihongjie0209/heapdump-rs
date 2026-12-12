//! Streaming, storage-neutral interpreter for heap-query's read-only logical IR.
mod api;
mod execute;
mod numeric;
mod pattern;
pub use api::*;
pub use execute::execute;
pub use num_bigint::BigInt;
