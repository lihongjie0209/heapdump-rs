//! Compact, multi-pass HPROF import without per-instance field or reference strings.
//!
//! Import facts use original addresses; a downstream index builder assigns dense IDs.
//! UTF8 payloads are not retained: symbol offsets are resolved only for metadata names.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek};
use std::path::Path;

use heap_model::compact::{
    CompactDump, CompactSnapshot, EdgeFact, EdgeStrength, FieldLayout, ImportEdgeFact,
    ImportObjectFact, ObjectFact, ObjectKind, ReferenceSite, SnapshotMetadata,
};
use heap_model::{
    FieldDescriptor, FieldValue, GcRoot, Header, HeapClass, HeapObject, HeapThread, HeapValue,
    StackFrame,
};

mod histogram;
pub use histogram::preview_histogram;
pub mod spill;
use crate::reader::Reader;
use crate::window::SourceWindow;
use crate::{
    ParseError, align, array_size, check_cancel, decode_utf8, invalid, normalize_class_name,
    read_value, type_name, type_name_width, type_width, validate_symbol_encoding,
};
use spill::{Column, NativeDump, NativeSnapshot};

/// Optional coarse wall timings. Never include heap contents in diagnostics.
#[doc(hidden)]
pub struct PhaseTimer(Option<std::time::Instant>);
impl PhaseTimer {
    pub fn start() -> Self {
        Self(
            (std::env::var_os("HEAPDUMP_TRACE_BUILD").as_deref()
                == Some(std::ffi::OsStr::new("1")))
            .then(std::time::Instant::now),
        )
    }
    pub fn mark(&mut self, phase: &str) {
        if let Some(start) = &mut self.0 {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr().lock(),
                "heap-build {phase} {:.6}",
                start.elapsed().as_secs_f64()
            );
            *start = std::time::Instant::now();
        }
    }
}

#[derive(Default)]
struct Metadata {
    symbols: BTreeMap<u64, (u64, u64)>,
    class_names: BTreeMap<u64, u64>,
    frames: BTreeMap<u64, (u64, u64, u64, u32, i32)>,
    traces: BTreeMap<u32, Vec<u64>>,
    threads: BTreeMap<u32, (u64, u32, u64)>,
    warnings: BTreeSet<String>,
}

struct RawClass {
    offset: u64,
    super_address: u64,
    loader_address: u64,
    declared_size: u32,
    fields: Vec<(u64, u8)>,
    statics: Vec<(u64, HeapValue)>,
    references: Vec<(ReferenceSite, u64)>,
}

struct RawSnapshot {
    metadata: BTreeMap<u64, RawClass>,
    roots: Vec<GcRoot>,
    objects: Column<ImportObjectFact>,
    edges: Column<ImportEdgeFact>,
}
impl RawSnapshot {
    fn new(scratch: Option<&Path>, limit: usize) -> Self {
        Self {
            metadata: BTreeMap::new(),
            roots: Vec::new(),
            objects: Column::packed(scratch, limit),
            edges: Column::packed(scratch, limit),
        }
    }
}

/// Scan all snapshots into compact location and edge facts. Caller owns publication.
/// No legacy `Snapshot`, decoded instance fields, or per-edge label strings are built.
pub fn scan_file_with_control(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<CompactDump, ParseError> {
    scan_file_internal(path, cancelled, false)
}

/// Scan for a native writer that completes reference-target diagnostics while mapping IDs.
///
/// Each snapshot carries `deferred_reference_warning = Some(insertion_position)`.
/// The writer must check every edge target and insert the usual dangling-reference
/// warning at that position before publication. Use [`scan_file_with_control`] for
/// standalone facts with diagnostics already complete. All format validation and
/// object/edge extraction are identical in both modes.
pub fn scan_file_for_native_storage_with_control(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<CompactDump, ParseError> {
    scan_file_internal(path, cancelled, true)
}

fn scan_file_internal(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    defer_reference_warning: bool,
) -> Result<CompactDump, ParseError> {
    check_cancel(cancelled)?;
    let length = std::fs::metadata(path)?.len();
    scan_window_internal(
        &SourceWindow::new(path, 0, length)?,
        cancelled,
        defer_reference_warning,
        None,
        None,
        usize::MAX,
    )?
    .resident()
}

/// Scan a fixed embedded HPROF segment with offsets relative to that segment.
///
/// The caller must keep the path and segment immutable until scanning returns.
/// Native target diagnostics are deferred as in
/// [`scan_file_for_native_storage_with_control`]. Each reader independently opens
/// the path; reads and seeks cannot escape the segment. `workers` must be 1..=32.
/// Existing serial APIs accept cancellation callbacks without `Sync`.
pub fn scan_native_window_with_control(
    path: &Path,
    offset: u64,
    length: u64,
    workers: usize,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<CompactDump, ParseError> {
    check_cancel(cancelled)?;
    if !(1..=32).contains(&workers) {
        return Err(invalid(0, "parser workers must be in 1..=32"));
    }
    let window = SourceWindow::new(path, offset, length)?;
    let parallel = ParallelControl {
        window: &window,
        workers,
        cancelled,
    };
    scan_window_internal(
        &window,
        cancelled,
        true,
        (workers > 1).then_some(&parallel),
        None,
        usize::MAX,
    )?
    .resident()
}

/// Native CLI import. Bound object and edge staging independently; scratch
/// must be writable and have space for raw facts, sorted runs and merging.
/// Consume each object iterator to completion before publication. The final
/// merge checks cross-run duplicates and reads scratch blocks during iteration.
/// The writer must continue polling cancellation as it consumes the iterator.
pub fn scan_for_writer(
    path: &Path,
    offset: u64,
    length: u64,
    workers: usize,
    scratch: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<NativeDump, ParseError> {
    scan_for_writer_with_limit(path, offset, length, workers, scratch, 1 << 20, cancelled)
}

/// Like [`scan_for_writer`], with a maximum number of resident records per column.
pub fn scan_for_writer_with_limit(
    path: &Path,
    offset: u64,
    length: u64,
    workers: usize,
    scratch: &Path,
    limit: usize,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<NativeDump, ParseError> {
    check_cancel(cancelled)?;
    if limit == 0 {
        return Err(invalid(0, "zero record limit"));
    }
    if !(1..=32).contains(&workers) {
        return Err(invalid(0, "parser workers must be in 1..=32"));
    }
    let window = SourceWindow::new(path, offset, length)?;
    let parallel = ParallelControl {
        window: &window,
        workers,
        cancelled,
    };
    scan_window_internal(
        &window,
        cancelled,
        true,
        (workers > 1).then_some(&parallel),
        Some(scratch),
        limit,
    )
}

fn scan_window_internal(
    window: &SourceWindow,
    cancelled: &dyn Fn() -> bool,
    defer_reference_warning: bool,
    parallel: Option<&ParallelControl<'_>>,
    scratch: Option<&Path>,
    limit: usize,
) -> Result<NativeDump, ParseError> {
    check_cancel(cancelled)?;
    let mut timing = PhaseTimer::start();
    let mut source = Reader::new(window.open()?)?;
    // File::open provides an independent OS file offset. File::try_clone would
    // share the offset and let random symbol seeks invalidate the scan buffer.
    let mut symbol_source = Reader::with_capacity(8192, window.open()?)?;
    let header = read_header(&mut source)?;
    let mut metadata = Metadata::default();
    let mut snapshots = Vec::new();
    let mut segmented = None;
    while source.pos() < source.len() {
        check_cancel(cancelled)?;
        let offset = source.pos();
        let tag = source.u8()?;
        source.u32()?;
        let length = u64::from(source.u32()?);
        let end = source
            .pos()
            .checked_add(length)
            .ok_or_else(|| invalid(offset, "record length overflow"))?;
        source.set_limit(end)?;
        match tag {
            1 => {
                let id = source.id(header.id_size)?;
                let location = (source.pos(), end - source.pos());
                if metadata.symbols.insert(id, location).is_some() {
                    return Err(invalid(offset, "duplicate UTF8 identifier"));
                }
                let bytes = source.bytes(end - source.pos())?;
                validate_symbol_encoding(&bytes).map_err(|message| invalid(offset, message))?;
            }
            2 => {
                source.u32()?;
                let id = source.id(header.id_size)?;
                source.u32()?;
                metadata.class_names.insert(id, source.id(header.id_size)?);
            }
            3 => {
                source.u32()?;
            }
            4 => {
                let id = source.id(header.id_size)?;
                let frame = (
                    source.id(header.id_size)?,
                    source.id(header.id_size)?,
                    source.id(header.id_size)?,
                    source.u32()?,
                    source.u32()? as i32,
                );
                metadata.frames.insert(id, frame);
            }
            5 => {
                let serial = source.u32()?;
                source.u32()?;
                let count = source.u32()?;
                source.require_elements(u64::from(count), u64::from(header.id_size))?;
                let mut ids = Vec::new();
                for i in 0..count {
                    if i.is_multiple_of(4096) {
                        check_cancel(cancelled)?;
                    }
                    ids.push(source.id(header.id_size)?);
                }
                metadata.traces.insert(serial, ids);
            }
            0x0a => {
                let serial = source.u32()?;
                let thread = (
                    source.id(header.id_size)?,
                    source.u32()?,
                    source.id(header.id_size)?,
                );
                source.id(header.id_size)?;
                source.id(header.id_size)?;
                metadata.threads.insert(serial, thread);
            }
            0x0b => {
                source.u32()?;
            }
            0x0c => {
                if segmented.is_some() {
                    return Err(invalid(
                        offset,
                        "HEAP_DUMP inside unfinished segmented snapshot",
                    ));
                }
                let mut snapshot = RawSnapshot::new(scratch, limit);
                scan_heap(&mut source, &header, &mut snapshot, cancelled)?;
                snapshots.push(snapshot);
            }
            0x1c => {
                scan_heap(
                    &mut source,
                    &header,
                    segmented.get_or_insert_with(|| RawSnapshot::new(scratch, limit)),
                    cancelled,
                )?;
            }
            0x2c => {
                if length != 0 {
                    return Err(invalid(offset, "HEAP_DUMP_END has nonempty payload"));
                }
                snapshots.push(
                    segmented
                        .take()
                        .ok_or_else(|| invalid(offset, "HEAP_DUMP_END without segment"))?,
                );
            }
            6 | 7 | 0x0d | 0x0e => {
                source.skip(end - source.pos())?;
            }
            _ => {
                metadata
                    .warnings
                    .insert(format!("skipped framed top-level record tag 0x{tag:02x}"));
                source.skip(end - source.pos())?;
            }
        }
        if source.pos() != end {
            return Err(invalid(
                source.pos(),
                format!("record 0x{tag:02x} length mismatch"),
            ));
        }
        source.reset_limit();
    }
    if segmented.is_some() {
        return Err(invalid(
            source.pos(),
            "segmented snapshot lacks HEAP_DUMP_END",
        ));
    }
    if snapshots.is_empty() {
        return Err(invalid(source.pos(), "file contains no heap snapshot"));
    }
    timing.mark("scan");
    let mut output = Vec::new();
    for raw in snapshots {
        output.push(resolve_snapshot(
            &mut source,
            &mut symbol_source,
            &header,
            &metadata,
            raw,
            SnapshotResolveControl {
                cancelled,
                defer_reference_warning,
                parallel,
            },
        )?);
    }
    timing.mark("resolve");
    Ok(NativeDump {
        header,
        snapshots: output,
    })
}

fn read_header<R: Read + Seek>(source: &mut Reader<R>) -> Result<Header, ParseError> {
    let mut bytes = Vec::new();
    loop {
        let b = source.u8()?;
        if b == 0 {
            break;
        }
        if bytes.len() >= 64 {
            return Err(invalid(0, "header is not NUL terminated"));
        }
        bytes.push(b);
    }
    let version = String::from_utf8(bytes).map_err(|_| invalid(0, "header is not ASCII"))?;
    if !matches!(
        version.as_str(),
        "JAVA PROFILE 1.0.1" | "JAVA PROFILE 1.0.2" | "JAVA PROFILE 1.0.3"
    ) {
        return Err(invalid(0, format!("unsupported header {version:?}")));
    }
    let id_size = source.u32()?;
    if id_size != 4 && id_size != 8 {
        return Err(invalid(source.pos() - 4, "identifier width must be 4 or 8"));
    }
    Ok(Header {
        version,
        id_size,
        timestamp_ms: source.u64()?,
    })
}

fn edge(
    output: &mut Column<ImportEdgeFact>,
    source: u64,
    target: u64,
    site: ReferenceSite,
    strength: EdgeStrength,
) -> Result<(), ParseError> {
    if target != 0 {
        output.push(
            ImportEdgeFact::try_from(EdgeFact {
                source,
                target,
                site,
                strength,
            })
            .map_err(|error| invalid(0, error.to_string()))?,
        )?;
    }
    Ok(())
}

fn scan_heap<R: Read + Seek>(
    source: &mut Reader<R>,
    header: &Header,
    output: &mut RawSnapshot,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ParseError> {
    let mut records = 0u64;
    while source.pos() < source.limit() {
        if records.is_multiple_of(1024) {
            check_cancel(cancelled)?;
        }
        records += 1;
        let offset = source.pos();
        let tag = source.u8()?;
        match tag {
            0xff | 1..=8 | 0x89..=0x8e | 0x90 => {
                let object_id = source.id(header.id_size)?;
                let (kind, thread_serial, frame_number) = match tag {
                    0xff => ("unknown", None, None),
                    1 => {
                        source.id(header.id_size)?;
                        ("jni_global", None, None)
                    }
                    2 => ("jni_local", Some(source.u32()?), Some(source.u32()?)),
                    3 => ("java_frame", Some(source.u32()?), Some(source.u32()?)),
                    4 => ("native_stack", Some(source.u32()?), None),
                    5 => ("sticky_class", None, None),
                    6 => ("thread_block", Some(source.u32()?), None),
                    7 => ("monitor_used", None, None),
                    8 => ("thread_object", Some(source.u32()?), Some(source.u32()?)),
                    0x89 => ("interned_string", None, None),
                    0x8a => ("finalizing", None, None),
                    0x8b => ("debugger", None, None),
                    0x8c => ("reference_cleanup", None, None),
                    0x8d => ("vm_internal", None, None),
                    0x8e => ("jni_monitor", Some(source.u32()?), Some(source.u32()?)),
                    0x90 => ("unreachable", None, None),
                    _ => return Err(invalid(offset, "invalid root dispatch")),
                };
                output.roots.push(GcRoot {
                    object_id,
                    kind: kind.to_owned(),
                    thread_serial,
                    frame_number,
                });
            }
            0x20 => scan_class(source, header, output, offset)?,
            0x21 => {
                let address = source.id(header.id_size)?;
                source.u32()?;
                let class = source.id(header.id_size)?;
                let length = u64::from(source.u32()?);
                let payload = source.pos();
                source.skip(length)?;
                output.objects.push(
                    ObjectFact {
                        address,
                        class_address: Some(class),
                        record_offset: offset,
                        payload_offset: payload,
                        payload_len: length,
                        array_len: None,
                        kind: ObjectKind::Instance,
                        primitive_type: None,
                        shallow_size: 0,
                    }
                    .into(),
                )?;
            }
            0x22 => {
                let address = source.id(header.id_size)?;
                source.u32()?;
                let length = u64::from(source.u32()?);
                let class = source.id(header.id_size)?;
                let payload = source.pos();
                source.require_elements(length, u64::from(header.id_size))?;
                output.objects.push(
                    ObjectFact {
                        address,
                        class_address: Some(class),
                        record_offset: offset,
                        payload_offset: payload,
                        payload_len: length * u64::from(header.id_size),
                        array_len: Some(length),
                        kind: ObjectKind::ObjectArray,
                        primitive_type: None,
                        shallow_size: array_size(length, 4)?,
                    }
                    .into(),
                )?;
                edge(
                    &mut output.edges,
                    address,
                    class,
                    ReferenceSite::Class,
                    EdgeStrength::Strong,
                )?;
                for slot in 0..length {
                    if slot.is_multiple_of(4096) {
                        check_cancel(cancelled)?;
                    }
                    edge(
                        &mut output.edges,
                        address,
                        source.id(header.id_size)?,
                        ReferenceSite::ArrayElement(slot),
                        EdgeStrength::Strong,
                    )?;
                }
            }
            0x23 => {
                let address = source.id(header.id_size)?;
                source.u32()?;
                let length = u64::from(source.u32()?);
                let tag = source.u8()?;
                if tag == 2 {
                    return Err(invalid(
                        offset,
                        "primitive array cannot have object element type",
                    ));
                }
                let width = type_width(tag, header.id_size)?;
                let payload = source.pos();
                source.require_elements(length, width)?;
                source.skip(length * width)?;
                output.objects.push(
                    ObjectFact {
                        address,
                        class_address: None,
                        record_offset: offset,
                        payload_offset: payload,
                        payload_len: length * width,
                        array_len: Some(length),
                        kind: ObjectKind::PrimitiveArray,
                        primitive_type: Some(tag),
                        shallow_size: array_size(length, width)?,
                    }
                    .into(),
                )?;
            }
            0xfe => {
                source.u32()?;
                source.id(header.id_size)?;
            }
            _ => return Err(ParseError::UnsupportedHeapTag { offset, tag }),
        }
    }
    Ok(())
}

fn scan_class<R: Read + Seek>(
    source: &mut Reader<R>,
    header: &Header,
    output: &mut RawSnapshot,
    offset: u64,
) -> Result<(), ParseError> {
    let (address, class) = read_class(source, header, offset)?;
    if address == 0 || output.metadata.contains_key(&address) {
        return Err(invalid(offset, "null or duplicate class identifier"));
    }
    output.objects.push(
        ObjectFact {
            address,
            class_address: None,
            record_offset: offset,
            payload_offset: offset,
            payload_len: source.pos() - offset,
            array_len: None,
            kind: ObjectKind::Class,
            primitive_type: None,
            shallow_size: 0,
        }
        .into(),
    )?;
    output.metadata.insert(address, class);
    Ok(())
}

fn read_class<R: Read + Seek>(
    source: &mut Reader<R>,
    header: &Header,
    offset: u64,
) -> Result<(u64, RawClass), ParseError> {
    let address = source.id(header.id_size)?;
    source.u32()?;
    let super_address = source.id(header.id_size)?;
    let loader_address = source.id(header.id_size)?;
    let mut references = Vec::new();
    for site in [
        ReferenceSite::Signers,
        ReferenceSite::ProtectionDomain,
        ReferenceSite::Reserved(0),
        ReferenceSite::Reserved(1),
    ] {
        references.push((site, source.id(header.id_size)?));
    }
    let declared_size = source.u32()?;
    let constants = source.u16()?;
    for _ in 0..constants {
        let slot = source.u16()?;
        let tag = source.u8()?;
        if tag == 2 {
            references.push((
                ReferenceSite::ConstantPool(u32::from(slot)),
                source.id(header.id_size)?,
            ));
        } else {
            // Constant-pool values are class-level metadata. Validate booleans and
            // type tags with the same decoder as the legacy format path.
            read_value(source, tag, header.id_size)?;
        }
    }
    let count = source.u16()?;
    let mut statics = Vec::new();
    for _ in 0..count {
        let name = source.id(header.id_size)?;
        let tag = source.u8()?;
        statics.push((name, read_value(source, tag, header.id_size)?));
    }
    let count = source.u16()?;
    let mut fields = Vec::new();
    for _ in 0..count {
        let name = source.id(header.id_size)?;
        let tag = source.u8()?;
        type_name(tag)?;
        fields.push((name, tag));
    }
    Ok((
        address,
        RawClass {
            offset,
            super_address,
            loader_address,
            declared_size,
            fields,
            statics,
            references,
        },
    ))
}

fn class_shallow_size(class: &RawClass) -> Result<u64, ParseError> {
    let size = class.statics.iter().try_fold(0u64, |n, (_, value)| {
        n.checked_add(if value.type_name == "object" {
            4
        } else {
            type_name_width(&value.type_name)?
        })
        .ok_or_else(|| invalid(class.offset, "class size overflow"))
    })?;
    align(size, 8)
}

fn resolve_symbol<R: Read + Seek>(
    source: &mut Reader<R>,
    meta: &Metadata,
    id: u64,
) -> Result<String, ParseError> {
    let &(offset, len) = meta
        .symbols
        .get(&id)
        .ok_or_else(|| invalid(source.pos(), format!("missing UTF8 string 0x{id:x}")))?;
    source.reset_limit();
    source.seek(offset)?;
    decode_utf8(&source.bytes(len)?).map_err(|message| invalid(offset, message))
}
fn optional_symbol<R: Read + Seek>(
    source: &mut Reader<R>,
    meta: &Metadata,
    id: u64,
) -> Result<String, ParseError> {
    if id == 0 {
        return Ok(String::new());
    }
    resolve_symbol(source, meta, id)
}

struct SnapshotResolveControl<'a> {
    cancelled: &'a dyn Fn() -> bool,
    defer_reference_warning: bool,
    parallel: Option<&'a ParallelControl<'a>>,
}

fn resolve_snapshot<R: Read + Seek>(
    source: &mut Reader<R>,
    symbol_source: &mut Reader<R>,
    header: &Header,
    meta: &Metadata,
    mut raw: RawSnapshot,
    control: SnapshotResolveControl<'_>,
) -> Result<NativeSnapshot, ParseError> {
    let SnapshotResolveControl {
        cancelled,
        defer_reference_warning,
        parallel,
    } = control;
    let mut metadata = SnapshotMetadata {
        roots: raw.roots,
        warnings: meta.warnings.iter().cloned().collect(),
        ..SnapshotMetadata::default()
    };
    metadata.warnings.push("shallow sizes are estimates: 12-byte object header, 16-byte array header, 4-byte heap references, 8-byte object alignment; HPROF IDs do not determine VM reference width".to_owned());
    for (&address, class) in &raw.metadata {
        check_cancel(cancelled)?;
        let name_id = *meta
            .class_names
            .get(&address)
            .ok_or_else(|| invalid(class.offset, "CLASS_DUMP has no LOAD_CLASS name"))?;
        let name = normalize_class_name(&resolve_symbol(symbol_source, meta, name_id)?);
        let mut fields = Vec::new();
        for &(name, tag) in &class.fields {
            fields.push(FieldDescriptor {
                name: resolve_symbol(symbol_source, meta, name)?,
                type_name: type_name(tag)?.to_owned(),
            });
        }
        let mut statics = Vec::new();
        for (name, value) in &class.statics {
            statics.push(FieldValue {
                name: resolve_symbol(symbol_source, meta, *name)?,
                declaring_class_id: address,
                value: value.clone(),
            });
        }
        metadata.classes.insert(
            address,
            HeapClass {
                id: address,
                name,
                super_id: class.super_address,
                loader_id: class.loader_address,
                instance_size: u64::from(class.declared_size),
                fields,
                static_fields: statics,
            },
        );
    }
    let class_meta = metadata
        .classes
        .values()
        .find(|class| class.name == "java.lang.Class")
        .map(|class| class.id);
    if class_meta.is_none() {
        metadata.warnings.push("java.lang.Class metadata is absent; class objects have unknown metaclass identity, not their represented class".to_owned());
    }
    let mut plans = HashMap::with_capacity(raw.metadata.len());
    for (&address, class) in &raw.metadata {
        check_cancel(cancelled)?;
        let mut fields = Vec::new();
        let mut current = address;
        let mut visited = BTreeSet::new();
        while current != 0 {
            if !visited.insert(current) {
                return Err(invalid(class.offset, "cyclic class inheritance"));
            }
            let parent = raw
                .metadata
                .get(&current)
                .ok_or_else(|| invalid(class.offset, format!("missing class 0x{current:x}")))?;
            for &(name, tag) in &parent.fields {
                fields.push(FieldLayout {
                    declaring_class: current,
                    name: resolve_symbol(symbol_source, meta, name)?,
                    type_tag: tag,
                });
            }
            current = parent.super_address;
        }
        let plan = InstancePlan::compile(&fields, &metadata, header.id_size, class.offset)?;
        plans.insert(address, plan);
        metadata.layouts.insert(address, fields);
        edge(
            &mut raw.edges,
            address,
            class.super_address,
            ReferenceSite::Superclass,
            EdgeStrength::Strong,
        )?;
        edge(
            &mut raw.edges,
            address,
            class.loader_address,
            ReferenceSite::ClassLoader,
            EdgeStrength::Strong,
        )?;
        if let Some(id) = class_meta {
            edge(
                &mut raw.edges,
                address,
                id,
                ReferenceSite::Class,
                EdgeStrength::Strong,
            )?;
        }
        for &(site, target) in &class.references {
            edge(&mut raw.edges, address, target, site, EdgeStrength::Strong)?;
        }
        for (slot, (_, value)) in class.statics.iter().enumerate() {
            if value.type_name == "object" {
                let target = value
                    .value
                    .parse()
                    .map_err(|_| invalid(class.offset, "invalid static object value"))?;
                edge(
                    &mut raw.edges,
                    address,
                    target,
                    ReferenceSite::StaticField(
                        u32::try_from(slot)
                            .map_err(|_| invalid(class.offset, "too many static fields"))?,
                    ),
                    EdgeStrength::Strong,
                )?;
            }
        }
    }
    let mut primitive_classes = [None; 12];
    for tag in 4..=11 {
        let name = format!("{}[]", type_name(tag)?);
        primitive_classes[usize::from(tag)] = metadata
            .classes
            .values()
            .find(|class| class.name == name)
            .map(|class| class.id);
    }
    let context = ResolveContext {
        plans: &plans,
        classes: &raw.metadata,
        class_meta,

        primitive_classes: &primitive_classes,
        id_size: header.id_size,
    };
    raw.objects = spill::resolve(
        source,
        &context,
        raw.objects,
        &mut raw.edges,
        parallel,
        cancelled,
    )?;
    source.reset_limit();
    let deferred_reference_warning = if defer_reference_warning {
        // Native address mapping already visits each edge and can finish this diagnostic.
        Some(metadata.warnings.len())
    } else {
        let dangling = raw
            .edges
            .memory
            .iter()
            .filter(|edge| {
                raw.objects
                    .memory
                    .binary_search_by_key(&edge.target, |object| object.address)
                    .is_err()
            })
            .count();
        if dangling > 0 {
            metadata.warnings.push(format!(
                "{dangling} references target objects not present in this snapshot"
            ));
        }
        None
    };
    for (&id, &(method, signature, file, class_serial, line_number)) in &meta.frames {
        metadata.frames.insert(
            id,
            StackFrame {
                id,
                method_name: optional_symbol(symbol_source, meta, method)?,
                signature: optional_symbol(symbol_source, meta, signature)?,
                source_file: optional_symbol(symbol_source, meta, file)?,
                class_serial,
                line_number,
            },
        );
    }
    metadata.stack_traces = meta.traces.clone();
    for (&serial, &(object_id, trace, name)) in &meta.threads {
        metadata.threads.insert(
            serial,
            HeapThread {
                serial,
                object_id,
                name: optional_symbol(symbol_source, meta, name)?,
                stack_trace_serial: Some(trace),
            },
        );
    }
    for root in &metadata.roots {
        if root.kind == "thread_object"
            && let Some(serial) = root.thread_serial
        {
            metadata
                .threads
                .entry(serial)
                .or_insert_with(|| HeapThread {
                    serial,
                    object_id: root.object_id,
                    name: format!("thread-{serial}"),
                    stack_trace_serial: root.frame_number,
                });
        }
    }
    Ok(NativeSnapshot {
        metadata,
        objects: raw.objects,
        edges: raw.edges,
        deferred_reference_warning,
    })
}

struct ParallelControl<'a> {
    window: &'a SourceWindow,
    workers: usize,
    cancelled: &'a (dyn Fn() -> bool + Sync),
}

// Flatten inherited layouts once. Only references and validated booleans
// need payload reads. All fields still contribute to both size calculations.
struct InstancePlan {
    payload_len: u64,
    shallow_size: u64,
    edge_bound: usize,
    reads: Vec<FieldRead>,
}
struct FieldRead {
    offset: u64,
    kind: ReadKind,
}
enum ReadKind {
    Boolean,
    Reference(u32, EdgeStrength),
}

impl InstancePlan {
    fn compile(
        layout: &[FieldLayout],
        metadata: &SnapshotMetadata,
        id_size: u32,
        at: u64,
    ) -> Result<Self, ParseError> {
        let mut payload_len = 0u64;
        let mut shallow = 12u64;
        let mut reads = Vec::new();
        let mut edge_bound = 1; // class edge
        for (slot, field) in layout.iter().enumerate() {
            let width = type_width(field.type_tag, id_size)?;
            let offset = payload_len;
            payload_len = payload_len
                .checked_add(width)
                .ok_or_else(|| invalid(at, "field size overflow"))?;
            shallow = shallow
                .checked_add(if field.type_tag == 2 { 4 } else { width })
                .ok_or_else(|| invalid(at, "instance size overflow"))?;
            let kind = match field.type_tag {
                2 => {
                    let weak = field.name == "referent"
                        && metadata.classes[&field.declaring_class].name
                            == "java.lang.ref.Reference";
                    edge_bound += 1;
                    ReadKind::Reference(
                        u32::try_from(slot).map_err(|_| invalid(at, "too many instance fields"))?,
                        if weak {
                            EdgeStrength::Weak
                        } else {
                            EdgeStrength::Strong
                        },
                    )
                }
                4 => ReadKind::Boolean,
                _ => continue,
            };
            reads.push(FieldRead { offset, kind });
        }
        Ok(Self {
            payload_len,
            shallow_size: align(shallow, 8)?,
            edge_bound,
            reads,
        })
    }
}

struct ResolveContext<'a> {
    plans: &'a HashMap<u64, InstancePlan>,
    classes: &'a BTreeMap<u64, RawClass>,
    class_meta: Option<u64>,

    primitive_classes: &'a [Option<u64>; 12],
    id_size: u32,
}

fn resolve_objects<R: Read + Seek>(
    source: &mut Reader<R>,
    context: &ResolveContext<'_>,
    objects: &mut [ImportObjectFact],
    edges: &mut Column<ImportEdgeFact>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ParseError> {
    for (index, object) in objects.iter_mut().enumerate() {
        if index.is_multiple_of(1024) {
            check_cancel(cancelled)?;
        }
        if object.address == 0 {
            return Err(invalid(object.record_offset, "null object identifier"));
        }
        match object.kind {
            ObjectKind::Class => {
                object.set_class_address(context.class_meta);
                let class = &context.classes[&object.address];
                object.shallow_size = class_shallow_size(class)?;
            }
            ObjectKind::Instance => {
                let class = object
                    .class_address()
                    .ok_or_else(|| invalid(object.record_offset, "instance has no class"))?;
                let plan = context.plans.get(&class).ok_or_else(|| {
                    invalid(object.record_offset, format!("missing class 0x{class:x}"))
                })?;
                object.shallow_size = plan.shallow_size;
                if plan.payload_len != object.payload_len {
                    return Err(invalid(
                        object.record_offset,
                        "instance field payload length does not match class layout",
                    ));
                }
                let end = object
                    .payload_offset
                    .checked_add(plan.payload_len)
                    .filter(|&end| end <= source.len())
                    .ok_or_else(|| {
                        invalid(object.record_offset, "record extends past file boundary")
                    })?;
                if !plan.reads.is_empty() {
                    source.reset_limit();
                    source.seek(object.payload_offset + plan.reads[0].offset)?;
                    source.set_limit(end)?;
                    for read in &plan.reads {
                        let at = object.payload_offset + read.offset;
                        if source.pos() != at {
                            source.seek(at)?;
                        }
                        match read.kind {
                            ReadKind::Reference(slot, strength) => edge(
                                edges,
                                object.address,
                                source.id(context.id_size)?,
                                ReferenceSite::InstanceField(slot),
                                strength,
                            )?,
                            ReadKind::Boolean => {
                                if source.u8()? > 1 {
                                    return Err(invalid(at, "boolean value is neither 0 nor 1"));
                                }
                            }
                        }
                    }
                }
                edge(
                    edges,
                    object.address,
                    class,
                    ReferenceSite::Class,
                    EdgeStrength::Strong,
                )?;
            }
            ObjectKind::PrimitiveArray => {
                let tag = object.primitive_type.ok_or_else(|| {
                    invalid(object.record_offset, "primitive array lacks element type")
                })?;
                object.set_class_address(context.primitive_classes[usize::from(tag)]);
                if let Some(id) = object.class_address() {
                    edge(
                        edges,
                        object.address,
                        id,
                        ReferenceSite::Class,
                        EdgeStrength::Strong,
                    )?;
                }
            }
            ObjectKind::ObjectArray => {}
        }
    }
    Ok(())
}

const MAX_BATCH_OBJECTS: usize = 16 * 1024;
const MAX_BATCH_EDGES: usize = 64 * 1024;

fn object_edge_bound(object: &ImportObjectFact, context: &ResolveContext<'_>) -> usize {
    match object.kind {
        ObjectKind::Instance => object
            .class_address()
            .and_then(|class| context.plans.get(&class))
            .map(|plan| plan.edge_bound)
            .unwrap_or(1),
        ObjectKind::PrimitiveArray => 1,
        ObjectKind::Class | ObjectKind::ObjectArray => 0,
    }
}

fn resolve_objects_parallel<R: Read + Seek>(
    source: &mut Reader<R>,
    context: &ResolveContext<'_>,
    objects: &mut [ImportObjectFact],
    edges: &mut Column<ImportEdgeFact>,
    parallel: &ParallelControl<'_>,
) -> Result<(), ParseError> {
    use std::collections::VecDeque;
    use std::sync::mpsc::sync_channel;

    // Each worker opens once and retains its own bounded buffer/cursor. No
    // objects or layouts are cloned: jobs borrow disjoint mutable fact slices.
    let count = parallel.workers.min(objects.len());
    if count == 0 {
        return Ok(());
    }
    let mut readers = Vec::with_capacity(count);
    for _ in 0..count {
        readers.push(Reader::new(parallel.window.open()?)?);
    }
    std::thread::scope(|scope| {
        let mut queues = Vec::with_capacity(count);
        let mut handles: Vec<(usize, std::thread::ScopedJoinHandle<'_, ()>)> =
            Vec::with_capacity(count);
        for (worker, mut reader) in readers.into_iter().enumerate() {
            let (send_job, receive_job) = sync_channel::<(&mut [ImportObjectFact], usize)>(1);
            let (send_result, receive_result) = sync_channel(1);
            let cancelled = parallel.cancelled;
            let handle = std::thread::Builder::new().spawn_scoped(scope, move || {
                while let Ok((objects, capacity)) = receive_job.recv() {
                    let mut edges = Column::memory(Vec::with_capacity(capacity));
                    let result =
                        resolve_objects(&mut reader, context, objects, &mut edges, cancelled)
                            .map(|()| edges.memory);
                    let failed = result.is_err();
                    if send_result.send(result).is_err() || failed {
                        break;
                    }
                }
            });
            let handle = match handle {
                Ok(handle) => handle,
                Err(error) => {
                    drop(queues);
                    for (_, handle) in handles {
                        let _ = handle.join();
                    }
                    return Err(ParseError::Io(error));
                }
            };
            queues.push((send_job, receive_result));
            handles.push((worker, handle));
        }
        let mut outcome = (|| {
            let mut remaining = objects;
            let mut pending = VecDeque::<usize>::new();
            let mut next_worker = 0;
            while !remaining.is_empty() || !pending.is_empty() {
                check_cancel(parallel.cancelled)?;
                let oversized = remaining
                    .first()
                    .is_some_and(|object| object_edge_bound(object, context) > MAX_BATCH_EDGES);
                if pending.len() == count
                    || remaining.is_empty()
                    || oversized && !pending.is_empty()
                {
                    if let Some(worker) = pending.pop_front() {
                        let result: Result<Vec<ImportEdgeFact>, ParseError> = queues[worker]
                            .1
                            .recv()
                            .map_err(|_| ParseError::WorkerPanicked { worker })?;
                        edges.append_batch(&result?)?;
                    }
                    continue;
                }
                if oversized {
                    // Inherited layouts can exceed u16 fields. Decode that one
                    // object straight into canonical edges after older jobs drain.
                    let (object, tail) = remaining.split_at_mut(1);
                    resolve_objects(source, context, object, edges, parallel.cancelled)?;
                    remaining = tail;
                    continue;
                }
                let mut length = 0;
                let mut capacity = 0;
                for object in remaining.iter().take(MAX_BATCH_OBJECTS) {
                    let bound = object_edge_bound(object, context);
                    if capacity + bound > MAX_BATCH_EDGES {
                        break;
                    }
                    capacity += bound;
                    length += 1;
                }
                let (batch, tail) = remaining.split_at_mut(length);
                remaining = tail;
                let worker = next_worker;
                queues[worker]
                    .0
                    .send((batch, capacity))
                    .map_err(|_| ParseError::WorkerPanicked { worker })?;
                pending.push_back(worker);
                next_worker = (next_worker + 1) % count;
            }
            Ok(())
        })();
        // Drop both ends before joining: on any error/panic, a later worker
        // cannot deadlock on an unconsumed bounded result channel.
        drop(queues);
        for (worker, handle) in handles {
            if handle.join().is_err() && outcome.is_ok() {
                outcome = Err(ParseError::WorkerPanicked { worker });
            }
        }
        outcome
    })
}

/// Decode only the requested field page from an embedded-HProf-relative source.
/// Class objects expose their represented class's static fields, not metaclass fields.
pub fn read_fields<R: Read + Seek>(
    source: &mut R,
    header: &Header,
    metadata: &SnapshotMetadata,
    object: &ObjectFact,
    start: u64,
    limit: usize,
) -> Result<Vec<FieldValue>, ParseError> {
    if !matches!(object.kind, ObjectKind::Instance | ObjectKind::Class) {
        return Ok(Vec::new());
    }
    let mut source = Reader::with_capacity(lazy_capacity(object)?, source)?;
    let (fields, start) = validated_fields(&mut source, header, metadata, object, start)?;
    let layout = match fields {
        ValidatedFields::Static(fields) => {
            return Ok(fields.iter().skip(start).take(limit).cloned().collect());
        }
        ValidatedFields::Instance(layout) => layout,
    };
    // Preserve paging's existing validation scope: preceding widths and selected values.
    for field in layout.iter().take(start) {
        source.skip(type_width(field.type_tag, header.id_size)?)?;
    }
    let mut values = Vec::new();
    for field in layout.iter().skip(start).take(limit) {
        values.push(FieldValue {
            name: field.name.clone(),
            declaring_class_id: field.declaring_class,
            value: read_value(&mut source, field.type_tag, header.id_size)?,
        });
    }
    Ok(values)
}

/// One directly decoded field value. Instance fields retain their HPROF machine
/// type; represented-class static fields retain their existing metadata value.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldScalar {
    Reference(u64),
    Boolean(bool),
    Char(u16),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Stored(HeapValue),
}
impl FieldScalar {
    /// Preserve the legacy HeapValue type names and decimal/string formatting.
    /// Char values remain numeric UTF-16 code units, not Unicode replacement text.
    pub fn into_heap_value(self) -> HeapValue {
        let (type_name, value) = match self {
            Self::Reference(value) => ("object", value.to_string()),
            Self::Boolean(value) => ("boolean", value.to_string()),
            Self::Char(value) => ("char", value.to_string()),
            Self::Byte(value) => ("byte", value.to_string()),
            Self::Short(value) => ("short", value.to_string()),
            Self::Int(value) => ("int", value.to_string()),
            Self::Long(value) => ("long", value.to_string()),
            Self::Float(value) => ("float", value.to_string()),
            Self::Double(value) => ("double", value.to_string()),
            Self::Stored(value) => return value,
        };
        HeapValue {
            type_name: type_name.into(),
            value,
        }
    }
}

/// Read one field as its legacy HeapValue representation without cloning names.
///
/// Class ordinals address represented-class static fields. Instance ordinals use
/// derived-to-base layout order, retaining hidden fields as separate ordinals.
/// Non-class/instance objects return `None`. Ordinal equal to field count returns
/// `None` after validation; greater ordinals return the same bounds error as paging.
/// All instance layout type tags and total width are checked against the payload,
/// including fields after the target. Only the selected value is decoded.
pub fn read_field<R: Read + Seek>(
    source: &mut R,
    header: &Header,
    metadata: &SnapshotMetadata,
    object: &ObjectFact,
    ordinal: u64,
) -> Result<Option<HeapValue>, ParseError> {
    Ok(
        read_field_scalar(source, header, metadata, object, ordinal)?
            .map(FieldScalar::into_heap_value),
    )
}

/// Read one machine-typed field by flattened layout ordinal. Validation is the
/// same as read_field, including the complete instance layout after the target.
/// Class fields use Stored, preserving metadata types and unsupported-value errors.
pub fn read_field_scalar<R: Read + Seek>(
    source: &mut R,
    header: &Header,
    metadata: &SnapshotMetadata,
    object: &ObjectFact,
    ordinal: u64,
) -> Result<Option<FieldScalar>, ParseError> {
    if !matches!(object.kind, ObjectKind::Instance | ObjectKind::Class) {
        return Ok(None);
    }
    let mut source = Reader::with_capacity(lazy_capacity(object)?, source)?;
    let (fields, ordinal) = validated_fields(&mut source, header, metadata, object, ordinal)?;
    let layout = match fields {
        ValidatedFields::Static(fields) => {
            return Ok(fields
                .get(ordinal)
                .map(|field| FieldScalar::Stored(field.value.clone())));
        }
        ValidatedFields::Instance(layout) => layout,
    };
    let mut end = source.pos();
    let mut target = end;
    for (index, field) in layout.iter().enumerate() {
        if index == ordinal {
            target = end;
        }
        end = end
            .checked_add(type_width(field.type_tag, header.id_size)?)
            .filter(|&end| end <= source.limit())
            .ok_or_else(|| invalid(end, "truncated record or invalid element count"))?;
    }
    let Some(field) = layout.get(ordinal) else {
        return Ok(None);
    };
    source.seek(target)?;
    read_field_machine(&mut source, field.type_tag, header.id_size).map(Some)
}

fn read_field_machine<R: Read + Seek>(
    source: &mut Reader<R>,
    tag: u8,
    id_size: u32,
) -> Result<FieldScalar, ParseError> {
    Ok(match tag {
        2 => FieldScalar::Reference(source.id(id_size)?),
        4 => FieldScalar::Boolean(match source.u8()? {
            0 => false,
            1 => true,
            _ => {
                return Err(invalid(
                    source.pos() - 1,
                    "boolean value is neither 0 nor 1",
                ));
            }
        }),
        5 => FieldScalar::Char(source.u16()?),
        6 => FieldScalar::Float(f32::from_bits(source.u32()?)),
        7 => FieldScalar::Double(f64::from_bits(source.u64()?)),
        8 => FieldScalar::Byte(source.u8()? as i8),
        9 => FieldScalar::Short(source.u16()? as i16),
        10 => FieldScalar::Int(source.u32()? as i32),
        11 => FieldScalar::Long(source.u64()? as i64),
        _ => return Err(invalid(0, format!("unknown value type {tag}"))),
    })
}

enum ValidatedFields<'a> {
    Static(&'a [FieldValue]),
    Instance(&'a [FieldLayout]),
}

fn validated_fields<'a, R: Read + Seek>(
    source: &mut Reader<R>,
    header: &Header,
    metadata: &'a SnapshotMetadata,
    object: &ObjectFact,
    start: u64,
) -> Result<(ValidatedFields<'a>, usize), ParseError> {
    source.seek(object.record_offset)?;
    let tag = source.u8()?;
    if (object.kind == ObjectKind::Class && tag != 0x20)
        || (object.kind == ObjectKind::Instance && tag != 0x21)
    {
        return Err(invalid(
            object.record_offset,
            "object metadata does not match record tag",
        ));
    }
    if source.id(header.id_size)? != object.address {
        return Err(invalid(
            object.record_offset,
            "object metadata does not match record identifier",
        ));
    }
    if object.kind == ObjectKind::Class {
        if object.payload_offset != object.record_offset {
            return Err(invalid(
                object.record_offset,
                "class payload metadata mismatch",
            ));
        }
        let end = object
            .record_offset
            .checked_add(object.payload_len)
            .ok_or_else(|| invalid(object.record_offset, "class length overflow"))?;
        source.set_limit(end)?;
        let fields = &metadata
            .classes
            .get(&object.address)
            .ok_or_else(|| invalid(object.record_offset, "missing represented class metadata"))?
            .static_fields;
        let start = usize::try_from(start)
            .map_err(|_| invalid(object.record_offset, "field page start overflow"))?;
        if start > fields.len() {
            return Err(invalid(
                object.record_offset,
                "field page start exceeds length",
            ));
        }
        return Ok((ValidatedFields::Static(fields), start));
    }
    source.u32()?;
    let class = source.id(header.id_size)?;
    let len = u64::from(source.u32()?);
    if object.class_address != Some(class)
        || object.payload_offset != source.pos()
        || object.payload_len != len
    {
        return Err(invalid(
            object.record_offset,
            "instance payload metadata mismatch",
        ));
    }
    let layout = metadata
        .layouts
        .get(&class)
        .ok_or_else(|| invalid(object.record_offset, "missing class layout"))?;
    let start = usize::try_from(start)
        .map_err(|_| invalid(object.record_offset, "field page start overflow"))?;
    if start > layout.len() {
        return Err(invalid(
            object.record_offset,
            "field page start exceeds length",
        ));
    }
    source.set_limit(
        object
            .payload_offset
            .checked_add(len)
            .ok_or_else(|| invalid(object.record_offset, "instance length overflow"))?,
    )?;
    Ok((ValidatedFields::Instance(layout), start))
}

/// Decode a bounded array page from a file or container section implementing Read+Seek.
/// The section's start is logical offset zero; no original source pathname is needed.
pub fn read_array<R: Read + Seek>(
    source: &mut R,
    header: &Header,
    object: &ObjectFact,
    start: u64,
    limit: usize,
) -> Result<Vec<HeapValue>, ParseError> {
    let kind = match object.kind {
        ObjectKind::ObjectArray => "object_array",
        ObjectKind::PrimitiveArray => "primitive_array",
        _ => return Err(invalid(object.record_offset, "object is not an array")),
    };
    let count = object
        .array_len
        .ok_or_else(|| invalid(object.record_offset, "array length metadata missing"))?;
    let tag = if object.kind == ObjectKind::ObjectArray {
        2
    } else {
        object.primitive_type.ok_or_else(|| {
            invalid(
                object.record_offset,
                "primitive array type metadata missing",
            )
        })?
    };
    let width = type_width(tag, header.id_size)?;
    let header_length = 1
        + u64::from(header.id_size)
        + 4
        + 4
        + if tag == 2 {
            u64::from(header.id_size)
        } else {
            1
        };
    let payload = object
        .record_offset
        .checked_add(header_length)
        .ok_or_else(|| invalid(object.record_offset, "array payload offset overflow"))?;
    if object.payload_offset != payload
        || object.payload_len
            != count
                .checked_mul(width)
                .ok_or_else(|| invalid(object.record_offset, "array payload length overflow"))?
    {
        return Err(invalid(
            object.record_offset,
            "array payload metadata mismatch",
        ));
    }
    let primitive_type = object
        .primitive_type
        .map(|tag| type_name(tag).map(str::to_owned))
        .transpose()?;
    let legacy = HeapObject {
        id: object.address,
        class_id: object.class_address.unwrap_or(0),
        kind: kind.to_owned(),
        shallow_size: object.shallow_size,
        file_offset: object.record_offset,
        array_length: object.array_len,
        primitive_type,
        fields: Vec::new(),
        display: None,
    };
    let mut input = Reader::with_capacity(lazy_capacity(object)?, source)?;
    crate::read_array(&mut input, header, &legacy, start, limit)
}

// A Node record is often only a few dozen bytes. Creating a 1MiB scan buffer for
// each lazy read zeroes orders of magnitude more memory than the requested data.
// Bound the private buffer by the validated record extent, with a small page cap;
// the public readers still validate their actual record tags, IDs and lengths.
fn lazy_capacity(object: &ObjectFact) -> Result<usize, ParseError> {
    let end = object
        .payload_offset
        .checked_add(object.payload_len)
        .ok_or_else(|| invalid(object.record_offset, "object payload end overflow"))?;
    let extent = end
        .checked_sub(object.record_offset)
        .ok_or_else(|| invalid(object.record_offset, "object payload precedes record"))?;
    usize::try_from(extent.clamp(1, 8192))
        .map_err(|_| invalid(object.record_offset, "lazy reader capacity overflow"))
}
