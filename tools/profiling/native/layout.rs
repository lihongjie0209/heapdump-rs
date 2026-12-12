//! Diagnostic only: report ABI sizes, not measured live heap allocation.
use heap_model::compact::{DenseAnalysis, DenseGraph, EdgeFact, ObjectFact, ReferenceSite};
use std::mem::size_of;
fn main() {
    println!("{{\"ObjectFact\":{},\"EdgeFact\":{},\"ReferenceSite\":{},\"DenseGraph\":{},\"DenseAnalysis\":{},\"Option_u32\":{},\"Option_u64\":{},\"usize\":{},\"Vec_u32_header\":{}}}",
        size_of::<ObjectFact>(), size_of::<EdgeFact>(), size_of::<ReferenceSite>(),
        size_of::<DenseGraph>(), size_of::<DenseAnalysis>(), size_of::<Option<u32>>(),
        size_of::<Option<u64>>(), size_of::<usize>(), size_of::<Vec<u32>>());
}
