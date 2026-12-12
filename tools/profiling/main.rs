//! Development-only stage attribution, not a production importer or optimization.
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use heap_model::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(feature = "track-rust-alloc")]
mod tracked {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::AtomicU64;
    pub struct Tracked;
    pub static LIVE: AtomicU64 = AtomicU64::new(0);
    pub static PEAK: AtomicU64 = AtomicU64::new(0);
    pub static ALLOCS: AtomicU64 = AtomicU64::new(0);
    pub static REQUESTED: AtomicU64 = AtomicU64::new(0);
    fn add(size: usize) {
        let live = LIVE.fetch_add(size as u64, Ordering::Relaxed) + size as u64;
        PEAK.fetch_max(live, Ordering::Relaxed);
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        REQUESTED.fetch_add(size as u64, Ordering::Relaxed);
    }
    // SAFETY: All actual allocations and deallocations are delegated to System
    // with the caller's original pointer/layout. Counters never allocate.
    unsafe impl GlobalAlloc for Tracked {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let p = unsafe { System.alloc(l) };
            if !p.is_null() {
                add(l.size());
            }
            p
        }
        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
            let p = unsafe { System.alloc_zeroed(l) };
            if !p.is_null() {
                add(l.size());
            }
            p
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            LIVE.fetch_sub(l.size() as u64, Ordering::Relaxed);
            unsafe { System.dealloc(p, l) };
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            let out = unsafe { System.realloc(p, l, n) };
            if !out.is_null() {
                LIVE.fetch_sub(l.size() as u64, Ordering::Relaxed);
                add(n);
            }
            out
        }
    }
    pub fn snapshot() -> Value {
        json!({"live_bytes":LIVE.load(Ordering::Relaxed),"peak_bytes":PEAK.load(Ordering::Relaxed),"allocation_calls":ALLOCS.load(Ordering::Relaxed),"cumulative_requested_bytes":REQUESTED.load(Ordering::Relaxed)})
    }
}
#[cfg(feature = "track-rust-alloc")]
#[global_allocator]
static ALLOCATOR: tracked::Tracked = tracked::Tracked;

#[repr(C)]
#[derive(Default)]
struct Mallinfo2 {
    arena: usize,
    ordblks: usize,
    smblks: usize,
    hblks: usize,
    hblkhd: usize,
    usmblks: usize,
    fsmblks: usize,
    uordblks: usize,
    fordblks: usize,
    keepcost: usize,
}
unsafe extern "C" {
    fn mallinfo2() -> Mallinfo2;
    fn malloc_trim(pad: usize) -> i32;
}
fn memory() -> Value {
    let mut status = BTreeMap::new();
    if let Ok(text) = fs::read_to_string("/proc/self/status") {
        for line in text.lines() {
            if let Some((key, value)) = line.split_once(':') {
                if matches!(
                    key,
                    "VmRSS" | "VmHWM" | "RssAnon" | "RssFile" | "RssShmem" | "VmSize" | "VmData"
                ) {
                    if let Some(value) = value
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        status.insert(key.to_owned(), value);
                    }
                }
            }
        }
    }
    let mut rollup = BTreeMap::new();
    if let Ok(text) = fs::read_to_string("/proc/self/smaps_rollup") {
        for line in text.lines().skip(1) {
            if let Some((key, value)) = line.split_once(':') {
                if let Some(value) = value
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    rollup.insert(key.to_owned(), value);
                }
            }
        }
    }
    // SAFETY: repr(C) is transcribed from this Linux/glibc host's malloc.h;
    // this is an observational API and does not mutate any allocation.
    let m = unsafe { mallinfo2() };
    #[cfg(feature = "track-rust-alloc")]
    let rust = tracked::snapshot();
    #[cfg(not(feature = "track-rust-alloc"))]
    let rust = Value::Null;
    json!({"proc_status_kib":status,"smaps_rollup_kib":rollup,"glibc_mallinfo2_bytes":{"arena":m.arena,"hblkhd":m.hblkhd,"uordblks":m.uordblks,"fordblks":m.fordblks,"keepcost":m.keepcost},"rust_requested_allocations":rust})
}
#[derive(Default)]
struct Usage {
    count: u64,
    len: u64,
    capacity: u64,
}
fn text_usage(map: &mut BTreeMap<&'static str, Usage>, category: &'static str, text: &String) {
    let u = map.entry(category).or_default();
    u.count += 1;
    u.len += text.len() as u64;
    u.capacity += text.capacity() as u64;
}
fn field_usage(strings: &mut BTreeMap<&'static str, Usage>, field: &FieldValue) {
    text_usage(strings, "field.name", &field.name);
    text_usage(strings, "field.value.type_name", &field.value.type_name);
    text_usage(strings, "field.value.value", &field.value.value);
}
fn map_estimate(count: usize, key: usize, value: usize) -> Value {
    // Estimated Rust BTreeMap branching-factor-6 node range; NOT measured RSS.
    let slot = (key + value) as u64;
    let lower_nodes = count.div_ceil(11) as u64;
    let upper_nodes = if count <= 11 {
        usize::from(count != 0)
    } else {
        count.div_ceil(5)
    } as u64;
    json!({"entries":count,"occupied_key_value_bytes":count as u64*slot,"estimated_node_storage_lower_bytes":lower_nodes*(16+11*slot),"estimated_node_storage_upper_bytes":upper_nodes*(16+11*slot+12*size_of::<usize>() as u64),"assumption":"branching factor 6; 5..11 populated slots per non-root node; node header/pointers estimated, not allocator or RSS measurement"})
}
fn inventory(dump: &HeapDump) -> Value {
    let mut strings = BTreeMap::<&'static str, Usage>::new();
    let (mut objects, mut classes, mut refs, mut fields, mut roots) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let (mut object_field_vec, mut descriptor_vec, mut static_field_vec, mut ref_vec, mut root_vec) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut maps = Vec::new();
    text_usage(&mut strings, "header.version", &dump.header.version);
    for (i, s) in dump.snapshots.iter().enumerate() {
        objects += s.objects.len() as u64;
        classes += s.classes.len() as u64;
        refs += s.references.len() as u64;
        roots += s.roots.len() as u64;
        ref_vec += s.references.capacity() as u64 * size_of::<Reference>() as u64;
        root_vec += s.roots.capacity() as u64 * size_of::<GcRoot>() as u64;
        maps.push(json!({"snapshot":i,"objects":map_estimate(s.objects.len(),size_of::<u64>(),size_of::<HeapObject>()),"classes":map_estimate(s.classes.len(),size_of::<u64>(),size_of::<HeapClass>())}));
        for o in s.objects.values() {
            text_usage(&mut strings, "object.kind", &o.kind);
            if let Some(t) = &o.primitive_type {
                text_usage(&mut strings, "object.primitive_type", t);
            }
            if let Some(t) = &o.display {
                text_usage(&mut strings, "object.display", t);
            }
            fields += o.fields.len() as u64;
            object_field_vec += o.fields.capacity() as u64 * size_of::<FieldValue>() as u64;
            for f in &o.fields {
                field_usage(&mut strings, f);
            }
        }
        for c in s.classes.values() {
            text_usage(&mut strings, "class.name", &c.name);
            descriptor_vec += c.fields.capacity() as u64 * size_of::<FieldDescriptor>() as u64;
            static_field_vec += c.static_fields.capacity() as u64 * size_of::<FieldValue>() as u64;
            fields += c.static_fields.len() as u64;
            for f in &c.fields {
                text_usage(&mut strings, "descriptor.name", &f.name);
                text_usage(&mut strings, "descriptor.type_name", &f.type_name);
            }
            for f in &c.static_fields {
                field_usage(&mut strings, f);
            }
        }
        for r in &s.references {
            text_usage(&mut strings, "reference.label", &r.label);
            text_usage(&mut strings, "reference.strength", &r.strength);
        }
        for r in &s.roots {
            text_usage(&mut strings, "root.kind", &r.kind);
        }
        for w in &s.warnings {
            text_usage(&mut strings, "warning", w);
        }
        for t in s.threads.values() {
            text_usage(&mut strings, "thread.name", &t.name);
        }
        for f in s.frames.values() {
            text_usage(&mut strings, "frame.method_name", &f.method_name);
            text_usage(&mut strings, "frame.signature", &f.signature);
            text_usage(&mut strings, "frame.source_file", &f.source_file);
        }
    }
    let string_count: u64 = strings.values().map(|u| u.count).sum();
    let string_len: u64 = strings.values().map(|u| u.len).sum();
    let string_capacity: u64 = strings.values().map(|u| u.capacity).sum();
    let strings: Value = strings
        .into_iter()
        .map(|(name, u)| {
            (
                name.to_owned(),
                json!({"count":u.count,"len_bytes":u.len,"capacity_bytes":u.capacity}),
            )
        })
        .collect();
    json!({"counts":{"snapshots":dump.snapshots.len(),"objects":objects,"classes":classes,"references":refs,"fields_including_class_static_copies":fields,"roots":roots,"owned_string_values":string_count},"size_of_bytes":{"HeapObject":size_of::<HeapObject>(),"FieldValue":size_of::<FieldValue>(),"HeapValue":size_of::<HeapValue>(),"Reference":size_of::<Reference>(),"HeapClass":size_of::<HeapClass>(),"String":size_of::<String>(),"Snapshot":size_of::<Snapshot>()},"vec_backing_capacity_bytes":{"object_fields":object_field_vec,"class_field_descriptors":descriptor_vec,"class_static_fields":static_field_vec,"references":ref_vec,"roots":root_vec},"strings":{"len_bytes":string_len,"capacity_bytes":string_capacity,"categories":strings},"btree_map_estimates":maps,"limits":"live owned buffers observed through len/capacity; excludes allocator headers, padding, parser temporaries, several small metadata maps, and C++ allocations; BTreeMap node estimates are not measured bytes"})
}
fn write_json(path: PathBuf, value: &Value) -> Result<(), Box<dyn std::error::Error>> {
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let source=PathBuf::from(args.next().ok_or("usage: heap-stage-profile DUMP NEW_OUTPUT [--analysis-first] [--parse-only] [--trim-diagnostic]")?).canonicalize()?;
    let output = PathBuf::from(args.next().ok_or("missing output directory")?);
    let flags: Vec<_> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    fs::create_dir(&output)?;
    let start = Instant::now();
    let phase = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let p = phase.clone();
    let done = stop.clone();
    let timeline = output.join("timeline.jsonl");
    let sampler = if flags.iter().any(|v| v == "--sample") {
        Some(std::thread::spawn(move || {
            let Ok(mut f) = File::create(timeline) else {
                return;
            };
            while !done.load(Ordering::Relaxed) {
                let row = json!({"elapsed_seconds":start.elapsed().as_secs_f64(),"phase":p.load(Ordering::Relaxed),"memory":memory()});
                let _ = writeln!(f, "{row}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }))
    } else {
        None
    };
    let mut events = Vec::new();
    let mut mark = |name: &str, elapsed: f64| {
        let row = json!({"event":name,"elapsed_seconds":start.elapsed().as_secs_f64(),"stage_seconds":elapsed,"memory":memory()});
        eprintln!("{name}: {elapsed:.3}s");
        events.push(row);
    };
    mark("start", 0.0);
    phase.store(1, Ordering::Relaxed);
    let t = Instant::now();
    let mut file = File::open(&source)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    drop(file);
    drop(buffer);
    let hash = format!("{:x}", hasher.finalize());
    mark("hash", t.elapsed().as_secs_f64());
    phase.store(2, Ordering::Relaxed);
    let t = Instant::now();
    let dump = heap_parser::parse_file(&source)?;
    mark("parse", t.elapsed().as_secs_f64());
    phase.store(3, Ordering::Relaxed);
    let t = Instant::now();
    write_json(output.join("inventory.json"), &inventory(&dump))?;
    mark("inventory_diagnostic", t.elapsed().as_secs_f64());
    if flags.iter().any(|v| v == "--analysis-first") {
        phase.store(4, Ordering::Relaxed);
        let t = Instant::now();
        let mut results = Vec::new();
        for s in &dump.snapshots {
            results.push(heap_analyzer::analyze(s, &AnalysisOptions::default())?);
        }
        mark("standalone_analyze_extra_work", t.elapsed().as_secs_f64());
        let rows:Vec<_>=results.iter().map(|r|json!({"reachable":r.reachable.len(),"idom_entries":r.immediate_dominators.len(),"retained_entries":r.retained_sizes.len()})).collect();
        write_json(output.join("analysis_counts.json"), &json!(rows))?;
        drop(results);
        mark("after_drop_extra_analysis", 0.0);
    }
    if !flags.iter().any(|v| v == "--parse-only") {
        phase.store(5, Ordering::Relaxed);
        let t = Instant::now();
        let db = heap_store::Database::create(
            &output.join("profile.duckdb"),
            &source,
            &hash,
            &dump,
            &|| false,
        )?;
        mark(
            "store_create_includes_one_internal_analyze",
            t.elapsed().as_secs_f64(),
        );
        phase.store(6, Ordering::Relaxed);
        let t = Instant::now();
        drop(db);
        mark("drop_database", t.elapsed().as_secs_f64());
    }
    phase.store(7, Ordering::Relaxed);
    let t = Instant::now();
    drop(dump);
    mark("drop_domain_dump", t.elapsed().as_secs_f64());
    if flags.iter().any(|v| v == "--trim-diagnostic") {
        let t = Instant::now();
        let result = unsafe { malloc_trim(0) };
        mark(
            "malloc_trim_diagnostic_not_product_behavior",
            t.elapsed().as_secs_f64(),
        );
        write_json(output.join("trim.json"), &json!({"returned":result}))?;
    }
    stop.store(true, Ordering::Relaxed);
    if let Some(sampler) = sampler {
        let _ = sampler.join();
    }
    write_json(
        output.join("events.json"),
        &json!({"source":source,"source_sha256":hash,"source_bytes":fs::metadata(&source)?.len(),"tracked_rust_allocator":cfg!(feature="track-rust-alloc"),"analysis_first_is_extra_not_baseline":flags.iter().any(|v|v=="--analysis-first"),"events":events}),
    )?;
    Ok(())
}
