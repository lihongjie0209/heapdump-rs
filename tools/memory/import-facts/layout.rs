//! ABI diagnostic only; these are type sizes, not a process-memory measurement.
use heap_model::compact::{EdgeFact, ImportEdgeFact, ImportObjectFact, ObjectFact};
fn main() {
    println!(
        "{{\"ObjectFact\":{},\"ImportObjectFact\":{},\"EdgeFact\":{},\"ImportEdgeFact\":{}}}",
        std::mem::size_of::<ObjectFact>(),
        std::mem::size_of::<ImportObjectFact>(),
        std::mem::size_of::<EdgeFact>(),
        std::mem::size_of::<ImportEdgeFact>(),
    );
}
