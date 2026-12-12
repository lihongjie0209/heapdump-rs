//! Local diagnostic only; never linked into the distributed CLI.
use heap_query::Source;
use heap_query_exec::{ExecutionError, QueryContext, QueryRow, QuerySource, RowStream, Scalar};
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::BTreeMap,
    error::Error,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    time::Instant,
};

struct CountedAllocator;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicU64 = AtomicU64::new(0);
static REQUESTED: AtomicU64 = AtomicU64::new(0);
fn record(pointer: *mut u8, bytes: usize) {
    if !pointer.is_null() && ACTIVE.load(Relaxed) {
        CALLS.fetch_add(1, Relaxed);
        REQUESTED.fetch_add(bytes as u64, Relaxed);
    }
}
// SAFETY: all operations delegate unchanged pointers/layouts to System. Counters
// are diagnostic atomics with no allocation, and never own the returned storage.
unsafe impl GlobalAlloc for CountedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        record(pointer, layout.size());
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record(pointer, layout.size());
        pointer
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, bytes: usize) -> *mut u8 {
        let pointer = unsafe { System.realloc(pointer, layout, bytes) };
        record(pointer, bytes);
        pointer
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
    }
}
#[global_allocator]
static ALLOCATOR: CountedAllocator = CountedAllocator;

struct Generated {
    rows: u64,
    visited: Cell<u64>,
}
impl QuerySource for Generated {
    fn scan(&self, _source: &Source) -> Result<RowStream<'_>, ExecutionError> {
        Ok(Box::new((0..self.rows).map(|index| {
            self.visited.set(self.visited.get() + 1);
            Ok(QueryRow {
                columns: BTreeMap::new(),
                object_address: Some(index + 1),
                source_context: None,
            })
        })))
    }
    fn property(&self, row: &QueryRow, path: &[String]) -> Result<Scalar, ExecutionError> {
        let address = row
            .object_address
            .ok_or_else(|| ExecutionError::source("missing address"))?;
        match path {
            [name] if name == "@objectAddress" => Ok(Scalar::Unsigned(address)),
            [name] if name == "value" => Ok(Scalar::Signed(if address == self.rows {
                i64::MAX
            } else {
                address as i64 - self.rows as i64 / 2
            })),
            _ => Err(ExecutionError::source("unexpected property")),
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let rows = arguments
        .next()
        .unwrap_or_else(|| "262144".into())
        .parse::<u64>()?;
    let count = arguments.next().as_deref() == Some("count");
    if rows == 0 || rows > 10_000_000 {
        return Err("rows must be 1..10000000".into());
    }
    let query = heap_query::parse_oql(
        "SELECT v.@objectAddress AS address, v.value AS value FROM C v WHERE v.value = 9223372036854775807L",
    )?;
    let source = Generated {
        rows,
        visited: Cell::new(0),
    };
    let context = QueryContext {
        limit: 1000,
        max_scanned_rows: rows + 1,
        ..QueryContext::default()
    };
    CALLS.store(0, Relaxed);
    REQUESTED.store(0, Relaxed);
    ACTIVE.store(count, Relaxed);
    let started = Instant::now();
    let result = heap_query_exec::execute(&source, &query, &context);
    let elapsed = started.elapsed().as_secs_f64();
    ACTIVE.store(false, Relaxed);
    let calls = CALLS.load(Relaxed);
    let requested = REQUESTED.load(Relaxed);
    let result = result?;
    #[expect(
        clippy::cmp_owned,
        reason = "Counts are decimal JSON strings, not JSON numbers; validation is outside the measured region."
    )]
    if source.visited.get() != rows
        || result["items"] != json!([{"address":rows.to_string(),"value":i64::MAX.to_string()}])
        || result["scanned_rows"] != rows.to_string()
        || result.get("next_cursor").is_none()
        || result.get("next_offset").is_none()
        || result["truncated"] != false
        || result["next_cursor"] != serde_json::Value::Null
        || result["next_offset"] != serde_json::Value::Null
    {
        return Err(format!("wrong complete result: {result}").into());
    }
    println!(
        "{}",
        json!({"rows":rows,"counting_enabled":count,"elapsed_seconds":elapsed,"allocation_and_reallocation_calls":calls,"requested_bytes_not_peak":requested,"result":result,"scope":"generated streaming source, no heap I/O; allocator wrapper instrumentation present; local diagnostic, not MAT or real dump performance"})
    );
    Ok(())
}
