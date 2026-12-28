//! Streaming HPROF decoding, with lazy primitive payloads and explicit layout estimates.
//! No JVM, HTTP server, or database is needed to use this crate.
mod address_sort;
mod reader;
mod window;

/// Compact import facts and bounded on-demand decoding for native snapshot indexes.
pub mod compact;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::Path;

use heap_model::{
    FieldDescriptor, FieldValue, GcRoot, Header, HeapClass, HeapDump, HeapObject, HeapThread,
    HeapValue, Reference, Snapshot, StackFrame,
};
use reader::Reader;
use thiserror::Error;

/// A malformed format, unsupported record, cancelled operation, or underlying I/O failure.
#[derive(Debug, Error)]
pub enum ParseError {
    /// Source I/O failed.
    #[error("HPROF I/O: {0}")]
    Io(#[from] std::io::Error),
    /// An invalid file is rejected at a known offset.
    #[error("invalid HPROF at offset {offset}: {message}")]
    Invalid { offset: u64, message: String },
    /// Unframed heap tags cannot safely be skipped.
    #[error("unsupported HPROF heap tag 0x{tag:02x} at offset {offset}")]
    UnsupportedHeapTag { offset: u64, tag: u8 },
    /// Caller requested cooperative cancellation.
    #[error("HPROF parsing cancelled")]
    Cancelled,
    /// A scoped parser worker panicked; all workers were joined before returning.
    #[error("HPROF parser worker {worker} panicked")]
    WorkerPanicked { worker: usize },
}

fn invalid(offset: u64, message: impl Into<String>) -> ParseError {
    ParseError::Invalid {
        offset,
        message: message.into(),
    }
}

#[derive(Clone)]
struct RawClass {
    super_id: u64,
    loader_id: u64,
    instance_size: u32,
    fields: Vec<(u64, u8)>,
    statics: Vec<(u64, HeapValue)>,
    extra_refs: Vec<(String, u64)>,
    offset: u64,
}

struct RawInstance {
    id: u64,
    class_id: u64,
    offset: u64,
    payload: u64,
    length: u32,
}

#[derive(Default)]
struct RawSnapshot {
    classes: BTreeMap<u64, RawClass>,
    instances: Vec<RawInstance>,
    objects: BTreeMap<u64, HeapObject>,
    references: Vec<Reference>,
    roots: Vec<GcRoot>,
}

#[derive(Default)]
struct Metadata {
    strings: BTreeMap<u64, String>,
    class_names: BTreeMap<u64, u64>,
    frames: BTreeMap<u64, RawFrame>,
    traces: BTreeMap<u32, Vec<u64>>,
    threads: BTreeMap<u32, RawThread>,
    warnings: BTreeSet<String>,
}

struct RawFrame {
    method: u64,
    signature: u64,
    source: u64,
    class_serial: u32,
    line: i32,
}
struct RawThread {
    object: u64,
    trace: u32,
    name: u64,
}

/// Parse all complete snapshots in a standard HPROF file.
pub fn parse_file(path: &Path) -> Result<HeapDump, ParseError> {
    parse_file_with_control(path, &|| false)
}

/// Parse with cancellation checks during record scanning and object decoding.
pub fn parse_file_with_control(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<HeapDump, ParseError> {
    check_cancel(cancelled)?;
    let mut input = Reader::new(File::open(path)?)?;
    let mut version = Vec::new();
    loop {
        let b = input.u8()?;
        if b == 0 {
            break;
        }
        if version.len() >= 64 {
            return Err(invalid(0, "header is not NUL terminated"));
        }
        version.push(b);
    }
    let version = String::from_utf8(version).map_err(|_| invalid(0, "header is not ASCII"))?;
    if !matches!(
        version.as_str(),
        "JAVA PROFILE 1.0.1" | "JAVA PROFILE 1.0.2" | "JAVA PROFILE 1.0.3"
    ) {
        return Err(invalid(0, format!("unsupported header {version:?}")));
    }
    let id_size = input.u32()?;
    if id_size != 4 && id_size != 8 {
        return Err(invalid(input.pos() - 4, "identifier width must be 4 or 8"));
    }
    let header = Header {
        version,
        id_size,
        timestamp_ms: input.u64()?,
    };
    let mut meta = Metadata::default();
    let mut raw_snapshots = Vec::new();
    let mut segmented = None;
    while input.pos() < input.len() {
        check_cancel(cancelled)?;
        let tag_offset = input.pos();
        let tag = input.u8()?;
        input.u32()?; // Microseconds relative to file header.
        let length = u64::from(input.u32()?);
        let end = input
            .pos()
            .checked_add(length)
            .ok_or_else(|| invalid(tag_offset, "record length overflow"))?;
        input.set_limit(end)?;
        match tag {
            0x01 => {
                let id = input.id(id_size)?;
                let bytes = input.bytes(end - input.pos())?;
                let text = decode_utf8(&bytes).map_err(|m| invalid(tag_offset, m))?;
                if meta.strings.insert(id, text).is_some() {
                    return Err(invalid(tag_offset, "duplicate UTF8 identifier"));
                }
            }
            0x02 => {
                input.u32()?;
                let id = input.id(id_size)?;
                input.u32()?;
                let name = input.id(id_size)?;
                meta.class_names.insert(id, name);
            }
            0x03 => {
                input.u32()?;
            }
            0x04 => {
                let id = input.id(id_size)?;
                let frame = RawFrame {
                    method: input.id(id_size)?,
                    signature: input.id(id_size)?,
                    source: input.id(id_size)?,
                    class_serial: input.u32()?,
                    line: input.u32()? as i32,
                };
                meta.frames.insert(id, frame);
            }
            0x05 => {
                let serial = input.u32()?;
                input.u32()?;
                let count = u64::from(input.u32()?);
                input.require_elements(count, u64::from(id_size))?;
                let mut frames = Vec::new();
                for _ in 0..count {
                    frames.push(input.id(id_size)?);
                }
                meta.traces.insert(serial, frames);
            }
            0x0a => {
                let serial = input.u32()?;
                let thread = RawThread {
                    object: input.id(id_size)?,
                    trace: input.u32()?,
                    name: input.id(id_size)?,
                };
                input.id(id_size)?;
                input.id(id_size)?;
                meta.threads.insert(serial, thread);
            }
            0x0b => {
                input.u32()?;
            }
            0x0c => {
                if segmented.is_some() {
                    return Err(invalid(
                        tag_offset,
                        "HEAP_DUMP inside unfinished segmented snapshot",
                    ));
                }
                let mut raw = RawSnapshot::default();
                parse_heap(&mut input, id_size, &mut raw, cancelled)?;
                raw_snapshots.push(raw);
            }
            0x1c => {
                let raw = segmented.get_or_insert_with(RawSnapshot::default);
                parse_heap(&mut input, id_size, raw, cancelled)?;
            }
            0x2c => {
                if length != 0 {
                    return Err(invalid(tag_offset, "HEAP_DUMP_END has nonempty payload"));
                }
                let raw = segmented
                    .take()
                    .ok_or_else(|| invalid(tag_offset, "HEAP_DUMP_END without segment"))?;
                raw_snapshots.push(raw);
            }
            // Allocation sites, heap summaries, CPU samples, and control settings are
            // framed records, so omission cannot desynchronize heap object decoding.
            0x06 | 0x07 | 0x0d | 0x0e => {
                input.skip(end - input.pos())?;
            }
            _ => {
                meta.warnings
                    .insert(format!("skipped framed top-level record tag 0x{tag:02x}"));
                input.skip(end - input.pos())?;
            }
        }
        if input.pos() != end {
            return Err(invalid(
                input.pos(),
                format!("record 0x{tag:02x} length mismatch"),
            ));
        }
        input.reset_limit();
    }
    if segmented.is_some() {
        return Err(invalid(
            input.pos(),
            "segmented snapshot lacks HEAP_DUMP_END",
        ));
    }
    if raw_snapshots.is_empty() {
        return Err(invalid(input.pos(), "file contains no heap snapshot"));
    }
    let mut snapshots = Vec::new();
    for raw in raw_snapshots {
        check_cancel(cancelled)?;
        snapshots.push(finish_snapshot(&mut input, &header, &meta, raw, cancelled)?);
    }
    Ok(HeapDump { header, snapshots })
}

fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), ParseError> {
    if cancelled() {
        Err(ParseError::Cancelled)
    } else {
        Ok(())
    }
}

fn reference(
    refs: &mut Vec<Reference>,
    source: u64,
    target: u64,
    label: impl Into<String>,
    strength: &str,
) {
    if target != 0 {
        refs.push(Reference {
            source,
            target,
            label: label.into(),
            strength: strength.to_owned(),
        });
    }
}

fn parse_heap(
    input: &mut Reader,
    id_size: u32,
    raw: &mut RawSnapshot,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ParseError> {
    let mut count = 0u64;
    while input.pos() < input.limit() {
        if count.is_multiple_of(1024) {
            check_cancel(cancelled)?;
        }
        count += 1;
        let offset = input.pos();
        let tag = input.u8()?;
        match tag {
            0xff | 0x01..=0x08 | 0x89..=0x8e | 0x90 => {
                let object_id = input.id(id_size)?;
                let (kind, thread_serial, frame_number) = match tag {
                    0xff => ("unknown", None, None),
                    0x01 => {
                        input.id(id_size)?;
                        ("jni_global", None, None)
                    }
                    0x02 => ("jni_local", Some(input.u32()?), Some(input.u32()?)),
                    0x03 => ("java_frame", Some(input.u32()?), Some(input.u32()?)),
                    0x04 => ("native_stack", Some(input.u32()?), None),
                    0x05 => ("sticky_class", None, None),
                    0x06 => ("thread_block", Some(input.u32()?), None),
                    0x07 => ("monitor_used", None, None),
                    0x08 => ("thread_object", Some(input.u32()?), Some(input.u32()?)),
                    0x89 => ("interned_string", None, None),
                    0x8a => ("finalizing", None, None),
                    0x8b => ("debugger", None, None),
                    0x8c => ("reference_cleanup", None, None),
                    0x8d => ("vm_internal", None, None),
                    0x8e => ("jni_monitor", Some(input.u32()?), Some(input.u32()?)),
                    0x90 => ("unreachable", None, None),
                    _ => return Err(invalid(offset, "invalid root dispatch")),
                };
                raw.roots.push(GcRoot {
                    object_id,
                    kind: kind.to_owned(),
                    thread_serial,
                    frame_number,
                });
            }
            0x20 => parse_class(input, id_size, raw, offset)?,
            0x21 => {
                let id = input.id(id_size)?;
                input.u32()?;
                let class_id = input.id(id_size)?;
                let length = input.u32()?;
                let payload = input.pos();
                input.skip(u64::from(length))?;
                raw.instances.push(RawInstance {
                    id,
                    class_id,
                    offset,
                    payload,
                    length,
                });
            }
            0x22 => {
                let id = input.id(id_size)?;
                input.u32()?;
                let length = input.u32()?;
                let class_id = input.id(id_size)?;
                input.require_elements(u64::from(length), u64::from(id_size))?;
                insert_object(
                    raw,
                    HeapObject {
                        id,
                        class_id,
                        kind: "object_array".to_owned(),
                        shallow_size: array_size(u64::from(length), 4)?,
                        file_offset: offset,
                        array_length: Some(u64::from(length)),
                        primitive_type: None,
                        fields: Vec::new(),
                        display: None,
                    },
                )?;
                reference(&mut raw.references, id, class_id, "<class>", "strong");
                for index in 0..length {
                    if index.is_multiple_of(4096) {
                        check_cancel(cancelled)?;
                    }
                    let target = input.id(id_size)?;
                    reference(
                        &mut raw.references,
                        id,
                        target,
                        format!("[{index}]"),
                        "strong",
                    );
                }
            }
            0x23 => {
                let id = input.id(id_size)?;
                input.u32()?;
                let length = input.u32()?;
                let type_tag = input.u8()?;
                if type_tag == 2 {
                    return Err(invalid(
                        offset,
                        "primitive array cannot have object element type",
                    ));
                }
                let width = type_width(type_tag, id_size)?;
                input.require_elements(u64::from(length), width)?;
                input.skip(u64::from(length) * width)?;
                insert_object(
                    raw,
                    HeapObject {
                        id,
                        class_id: 0,
                        kind: "primitive_array".to_owned(),
                        shallow_size: array_size(u64::from(length), width)?,
                        file_offset: offset,
                        array_length: Some(u64::from(length)),
                        primitive_type: Some(type_name(type_tag)?.to_owned()),
                        fields: Vec::new(),
                        display: None,
                    },
                )?;
            }
            // Android's heap identifier is metadata, not an object or graph edge.
            0xfe => {
                input.u32()?;
                input.id(id_size)?;
            }
            _ => return Err(ParseError::UnsupportedHeapTag { offset, tag }),
        }
    }
    Ok(())
}

fn insert_object(raw: &mut RawSnapshot, object: HeapObject) -> Result<(), ParseError> {
    if object.id == 0 || raw.objects.contains_key(&object.id) {
        return Err(invalid(
            object.file_offset,
            "null or duplicate object identifier",
        ));
    }
    raw.objects.insert(object.id, object);
    Ok(())
}

fn parse_class(
    input: &mut Reader,
    id_size: u32,
    raw: &mut RawSnapshot,
    offset: u64,
) -> Result<(), ParseError> {
    let id = input.id(id_size)?;
    input.u32()?;
    let super_id = input.id(id_size)?;
    let loader_id = input.id(id_size)?;
    let mut extra_refs = Vec::new();
    for name in [
        "<signers>",
        "<protectionDomain>",
        "<reserved1>",
        "<reserved2>",
    ] {
        let target = input.id(id_size)?;
        if target != 0 {
            extra_refs.push((name.to_owned(), target));
        }
    }
    let instance_size = input.u32()?;
    let cp_count = input.u16()?;
    for _ in 0..cp_count {
        let index = input.u16()?;
        let tag = input.u8()?;
        let value = read_value(input, tag, id_size)?;
        if tag == 2 {
            let target = value
                .value
                .parse()
                .map_err(|_| invalid(offset, "invalid object constant"))?;
            extra_refs.push((format!("<constant_pool[{index}]>"), target));
        }
    }
    let static_count = input.u16()?;
    let mut statics = Vec::new();
    for _ in 0..static_count {
        let name = input.id(id_size)?;
        let tag = input.u8()?;
        statics.push((name, read_value(input, tag, id_size)?));
    }
    let field_count = input.u16()?;
    let mut fields = Vec::new();
    for _ in 0..field_count {
        let name = input.id(id_size)?;
        let tag = input.u8()?;
        type_name(tag)?;
        fields.push((name, tag));
    }
    if id == 0
        || raw
            .classes
            .insert(
                id,
                RawClass {
                    super_id,
                    loader_id,
                    instance_size,
                    fields,
                    statics,
                    extra_refs,
                    offset,
                },
            )
            .is_some()
    {
        return Err(invalid(offset, "null or duplicate class identifier"));
    }
    Ok(())
}

fn finish_snapshot(
    input: &mut Reader,
    header: &Header,
    meta: &Metadata,
    mut raw: RawSnapshot,
    cancelled: &dyn Fn() -> bool,
) -> Result<Snapshot, ParseError> {
    let mut result = Snapshot {
        objects: std::mem::take(&mut raw.objects),
        references: std::mem::take(&mut raw.references),
        roots: raw.roots,
        warnings: meta.warnings.iter().cloned().collect(),
        ..Snapshot::default()
    };
    result.warnings.push("shallow sizes are estimates: 12-byte object header, 16-byte array header, 4-byte heap references, 8-byte object alignment; HPROF IDs do not determine VM reference width".to_owned());
    for (&id, class) in &raw.classes {
        let name_id = meta
            .class_names
            .get(&id)
            .copied()
            .ok_or_else(|| invalid(class.offset, "CLASS_DUMP has no LOAD_CLASS name"))?;
        let name = normalize_class_name(string(meta, name_id, class.offset)?);
        let fields = class
            .fields
            .iter()
            .map(|&(name, tag)| {
                Ok(FieldDescriptor {
                    name: string(meta, name, class.offset)?.to_owned(),
                    type_name: type_name(tag)?.to_owned(),
                })
            })
            .collect::<Result<Vec<_>, ParseError>>()?;
        let static_fields = class
            .statics
            .iter()
            .map(|(name, value)| {
                Ok(FieldValue {
                    name: string(meta, *name, class.offset)?.to_owned(),
                    declaring_class_id: id,
                    value: value.clone(),
                })
            })
            .collect::<Result<Vec<_>, ParseError>>()?;
        result.classes.insert(
            id,
            HeapClass {
                id,
                name,
                super_id: class.super_id,
                loader_id: class.loader_id,
                instance_size: u64::from(class.instance_size),
                fields,
                static_fields,
            },
        );
    }
    let java_class_id = result
        .classes
        .values()
        .find(|c| c.name == "java.lang.Class")
        .map(|c| c.id);
    for (&id, class) in &raw.classes {
        if result.objects.contains_key(&id) {
            return Err(invalid(class.offset, "class identifier duplicates object"));
        }
        let static_size = class.statics.iter().try_fold(0u64, |n, (_, value)| {
            let width = if value.type_name == "object" {
                4
            } else {
                type_name_width(&value.type_name)?
            };
            n.checked_add(width)
                .ok_or_else(|| invalid(class.offset, "class size overflow"))
        })?;
        result.objects.insert(
            id,
            HeapObject {
                id,
                class_id: java_class_id.unwrap_or(id),
                kind: "class".to_owned(),
                shallow_size: align(static_size, 8)?,
                file_offset: class.offset,
                array_length: None,
                primitive_type: None,
                fields: result.classes[&id].static_fields.clone(),
                display: Some(result.classes[&id].name.clone()),
            },
        );
        if let Some(target) = java_class_id {
            reference(&mut result.references, id, target, "<class>", "strong");
        }
        reference(
            &mut result.references,
            id,
            class.super_id,
            "<super>",
            "strong",
        );
        reference(
            &mut result.references,
            id,
            class.loader_id,
            "<class_loader>",
            "strong",
        );
        for (label, target) in &class.extra_refs {
            reference(&mut result.references, id, *target, label, "strong");
        }
        for field in &result.classes[&id].static_fields {
            if field.value.type_name == "object" {
                let target = field
                    .value
                    .value
                    .parse()
                    .map_err(|_| invalid(class.offset, "invalid static object value"))?;
                reference(
                    &mut result.references,
                    id,
                    target,
                    format!("{}.{}", result.classes[&id].name, field.name),
                    "strong",
                );
            }
        }
    }
    let mut field_cache: BTreeMap<u64, Vec<(u64, u64, u8)>> = BTreeMap::new();
    let mut size_cache = BTreeMap::new();
    for (index, instance) in raw.instances.into_iter().enumerate() {
        if index.is_multiple_of(1024) {
            check_cancel(cancelled)?;
        }
        if result.objects.contains_key(&instance.id) || instance.id == 0 {
            return Err(invalid(
                instance.offset,
                "null or duplicate instance identifier",
            ));
        }
        if let std::collections::btree_map::Entry::Vacant(entry) =
            field_cache.entry(instance.class_id)
        {
            let layout = instance_layout(&raw.classes, instance.class_id, instance.offset)?;
            size_cache.insert(
                instance.class_id,
                estimated_instance_size(&layout, instance.offset)?,
            );
            entry.insert(layout);
        }
        let layout = &field_cache[&instance.class_id];
        let expected = layout.iter().try_fold(0u64, |n, (_, _, tag)| {
            n.checked_add(type_width(*tag, header.id_size)?)
                .ok_or_else(|| invalid(instance.offset, "field size overflow"))
        })?;
        if expected != u64::from(instance.length) {
            return Err(invalid(
                instance.offset,
                format!(
                    "instance field payload length {} does not match class layout {expected}",
                    instance.length
                ),
            ));
        }
        input.reset_limit();
        input.seek(instance.payload)?;
        input.set_limit(instance.payload + u64::from(instance.length))?;
        let mut fields = Vec::with_capacity(layout.len());
        for &(declaring_class_id, name_id, tag) in layout {
            let name = string(meta, name_id, instance.offset)?.to_owned();
            let value = read_value(input, tag, header.id_size)?;
            if tag == 2 {
                let target = value
                    .value
                    .parse()
                    .map_err(|_| invalid(instance.offset, "invalid object field"))?;
                let strength = if name == "referent"
                    && result.classes[&declaring_class_id].name == "java.lang.ref.Reference"
                {
                    "weak"
                } else {
                    "strong"
                };
                reference(
                    &mut result.references,
                    instance.id,
                    target,
                    format!("{}.{}", result.classes[&declaring_class_id].name, name),
                    strength,
                );
            }
            fields.push(FieldValue {
                name,
                declaring_class_id,
                value,
            });
        }
        reference(
            &mut result.references,
            instance.id,
            instance.class_id,
            "<class>",
            "strong",
        );
        let shallow_size = size_cache[&instance.class_id];
        result.objects.insert(
            instance.id,
            HeapObject {
                id: instance.id,
                class_id: instance.class_id,
                kind: "instance".to_owned(),
                shallow_size,
                file_offset: instance.offset,
                array_length: None,
                primitive_type: None,
                fields,
                display: None,
            },
        );
    }
    input.reset_limit();
    // Primitive array records omit the class ID. Resolve their descriptor by class
    // name when present, otherwise make an explicitly labelled synthetic class.
    let mut synthetic = u64::MAX;
    let mut primitive_classes = BTreeMap::new();
    for object in result.objects.values() {
        if let Some(kind) = &object.primitive_type {
            primitive_classes.entry(kind.clone()).or_insert(0u64);
        }
    }
    for (kind, id) in &mut primitive_classes {
        let name = format!("{kind}[]");
        if let Some(class) = result.classes.values().find(|c| c.name == name) {
            *id = class.id;
        } else {
            while result.classes.contains_key(&synthetic) || result.objects.contains_key(&synthetic)
            {
                synthetic = synthetic
                    .checked_sub(1)
                    .ok_or_else(|| invalid(0, "synthetic class IDs exhausted"))?;
            }
            *id = synthetic;
            result.classes.insert(
                *id,
                HeapClass {
                    id: *id,
                    name: name.clone(),
                    super_id: 0,
                    loader_id: 0,
                    instance_size: 0,
                    fields: Vec::new(),
                    static_fields: Vec::new(),
                },
            );
            result.warnings.push(format!(
                "synthetic class metadata for {name}: primitive array class was not present"
            ));
        }
    }
    for object in result.objects.values_mut() {
        if let Some(kind) = &object.primitive_type {
            object.class_id = primitive_classes[kind];
        }
    }
    for object in result
        .objects
        .values()
        .filter(|o| o.kind == "primitive_array")
    {
        if result.objects.contains_key(&object.class_id) {
            reference(
                &mut result.references,
                object.id,
                object.class_id,
                "<class>",
                "strong",
            );
        }
    }
    // Missing targets are retained as edges so diagnostics can report incomplete
    // dumps. They never become fabricated objects or GC roots.
    let dangling = result
        .references
        .iter()
        .filter(|r| !result.objects.contains_key(&r.target))
        .count();
    if dangling > 0 {
        result.warnings.push(format!(
            "{dangling} references target objects not present in this snapshot"
        ));
    }
    for (&id, frame) in &meta.frames {
        result.frames.insert(
            id,
            StackFrame {
                id,
                method_name: optional_string(meta, frame.method),
                signature: optional_string(meta, frame.signature),
                source_file: optional_string(meta, frame.source),
                class_serial: frame.class_serial,
                line_number: frame.line,
            },
        );
    }
    result.stack_traces = meta.traces.clone();
    for (&serial, thread) in &meta.threads {
        result.threads.insert(
            serial,
            HeapThread {
                serial,
                object_id: thread.object,
                name: optional_string(meta, thread.name),
                stack_trace_serial: Some(thread.trace),
            },
        );
    }
    for root in &result.roots {
        if root.kind == "thread_object"
            && let Some(serial) = root.thread_serial
        {
            result.threads.entry(serial).or_insert_with(|| HeapThread {
                serial,
                object_id: root.object_id,
                name: format!("thread-{serial}"),
                stack_trace_serial: root.frame_number,
            });
        }
    }
    populate_strings(input, header, &mut result, cancelled)?;
    // Modern HotSpot dumps often omit START_THREAD records. Root thread objects
    // can still expose their name through the actual java.lang.Thread field.
    for thread in result.threads.values_mut() {
        if !thread.name.starts_with("thread-") {
            continue;
        }
        let name = result
            .objects
            .get(&thread.object_id)
            .and_then(|object| {
                object.fields.iter().find(|field| {
                    field.name == "name"
                        && field.value.type_name == "object"
                        && result
                            .classes
                            .get(&field.declaring_class_id)
                            .is_some_and(|class| class.name == "java.lang.Thread")
                })
            })
            .and_then(|field| field.value.value.parse::<u64>().ok())
            .and_then(|id| result.objects.get(&id))
            .and_then(|object| object.display.clone());
        if let Some(name) = name {
            thread.name = name;
        }
    }
    Ok(result)
}

fn instance_layout(
    classes: &BTreeMap<u64, RawClass>,
    class_id: u64,
    offset: u64,
) -> Result<Vec<(u64, u64, u8)>, ParseError> {
    let mut visited = BTreeSet::new();
    let mut id = class_id;
    let mut result = Vec::new();
    while id != 0 {
        if !visited.insert(id) {
            return Err(invalid(offset, "cyclic class inheritance"));
        }
        let class = classes
            .get(&id)
            .ok_or_else(|| invalid(offset, format!("missing class 0x{id:x}")))?;
        result.extend(class.fields.iter().map(|&(name, tag)| (id, name, tag)));
        id = class.super_id;
    }
    Ok(result)
}

fn estimated_instance_size(layout: &[(u64, u64, u8)], offset: u64) -> Result<u64, ParseError> {
    let fields = layout.iter().try_fold(12u64, |n, (_, _, tag)| {
        n.checked_add(if *tag == 2 { 4 } else { type_width(*tag, 8)? })
            .ok_or_else(|| invalid(offset, "instance size overflow"))
    })?;
    align(fields, 8)
}

fn string(meta: &Metadata, id: u64, offset: u64) -> Result<&str, ParseError> {
    meta.strings
        .get(&id)
        .map(String::as_str)
        .ok_or_else(|| invalid(offset, format!("missing UTF8 string 0x{id:x}")))
}
fn optional_string(meta: &Metadata, id: u64) -> String {
    meta.strings.get(&id).cloned().unwrap_or_default()
}

fn normalize_class_name(name: &str) -> String {
    let dimensions = name.bytes().take_while(|b| *b == b'[').count();
    if dimensions == 0 {
        return name.replace('/', ".");
    }
    let base = &name[dimensions..];
    let mut normalized = match base {
        "Z" => "boolean".to_owned(),
        "C" => "char".to_owned(),
        "F" => "float".to_owned(),
        "D" => "double".to_owned(),
        "B" => "byte".to_owned(),
        "S" => "short".to_owned(),
        "I" => "int".to_owned(),
        "J" => "long".to_owned(),
        _ => base
            .strip_prefix('L')
            .and_then(|n| n.strip_suffix(';'))
            .unwrap_or(base)
            .replace('/', "."),
    };
    for _ in 0..dimensions {
        normalized.push_str("[]");
    }
    normalized
}

fn align(n: u64, alignment: u64) -> Result<u64, ParseError> {
    n.checked_add(alignment - 1)
        .map(|x| x / alignment * alignment)
        .ok_or_else(|| invalid(0, "size alignment overflow"))
}
fn array_size(length: u64, width: u64) -> Result<u64, ParseError> {
    let bytes = length
        .checked_mul(width)
        .and_then(|n| n.checked_add(16))
        .ok_or_else(|| invalid(0, "array size overflow"))?;
    align(bytes, 8)
}
fn type_name(tag: u8) -> Result<&'static str, ParseError> {
    match tag {
        2 => Ok("object"),
        4 => Ok("boolean"),
        5 => Ok("char"),
        6 => Ok("float"),
        7 => Ok("double"),
        8 => Ok("byte"),
        9 => Ok("short"),
        10 => Ok("int"),
        11 => Ok("long"),
        _ => Err(invalid(0, format!("unknown value type {tag}"))),
    }
}
fn type_width(tag: u8, id_size: u32) -> Result<u64, ParseError> {
    Ok(match tag {
        2 => u64::from(id_size),
        4 | 8 => 1,
        5 | 9 => 2,
        6 | 10 => 4,
        7 | 11 => 8,
        _ => return Err(invalid(0, format!("unknown value type {tag}"))),
    })
}
fn type_name_width(name: &str) -> Result<u64, ParseError> {
    Ok(match name {
        "boolean" | "byte" => 1,
        "char" | "short" => 2,
        "float" | "int" => 4,
        "double" | "long" => 8,
        _ => return Err(invalid(0, "unknown primitive name")),
    })
}
fn read_value<R: std::io::Read + std::io::Seek>(
    input: &mut Reader<R>,
    tag: u8,
    id_size: u32,
) -> Result<HeapValue, ParseError> {
    let type_name = type_name(tag)?.to_owned();
    let value = match tag {
        2 => input.id(id_size)?.to_string(),
        4 => match input.u8()? {
            0 => "false".to_owned(),
            1 => "true".to_owned(),
            _ => return Err(invalid(input.pos() - 1, "boolean value is neither 0 nor 1")),
        },
        5 => input.u16()?.to_string(),
        6 => f32::from_bits(input.u32()?).to_string(),
        7 => f64::from_bits(input.u64()?).to_string(),
        8 => (input.u8()? as i8).to_string(),
        9 => (input.u16()? as i16).to_string(),
        10 => (input.u32()? as i32).to_string(),
        11 => (input.u64()? as i64).to_string(),
        _ => return Err(invalid(input.pos(), "unknown value tag")),
    };
    Ok(HeapValue { type_name, value })
}

/// Read a bounded page of array values directly from its validated HPROF record.
/// Null object slots are returned as object values with the string "0".
pub fn read_array_elements(
    path: &Path,
    header: &Header,
    object: &HeapObject,
    start: u64,
    limit: usize,
) -> Result<Vec<HeapValue>, ParseError> {
    let mut input = Reader::new(File::open(path)?)?;
    read_array(&mut input, header, object, start, limit)
}

fn read_array<R: std::io::Read + std::io::Seek>(
    input: &mut Reader<R>,
    header: &Header,
    object: &HeapObject,
    start: u64,
    limit: usize,
) -> Result<Vec<HeapValue>, ParseError> {
    if header.id_size != 4 && header.id_size != 8 {
        return Err(invalid(0, "invalid array reader ID width"));
    }
    if object.kind != "object_array" && object.kind != "primitive_array" {
        return Err(invalid(object.file_offset, "object is not an array"));
    }
    input.reset_limit();
    input.seek(object.file_offset)?;
    let tag = input.u8()?;
    if (tag == 0x22 && object.kind != "object_array")
        || (tag == 0x23 && object.kind != "primitive_array")
        || !matches!(tag, 0x22 | 0x23)
    {
        return Err(invalid(
            object.file_offset,
            "array metadata does not match record tag",
        ));
    }
    if input.id(header.id_size)? != object.id {
        return Err(invalid(
            object.file_offset,
            "array metadata does not match object identifier",
        ));
    }
    input.u32()?;
    let length = u64::from(input.u32()?);
    if Some(length) != object.array_length {
        return Err(invalid(
            object.file_offset,
            "array metadata does not match element count",
        ));
    }
    let type_tag = if tag == 0x22 {
        if input.id(header.id_size)? != object.class_id {
            return Err(invalid(
                object.file_offset,
                "array class does not match metadata",
            ));
        }
        2
    } else {
        input.u8()?
    };
    if tag == 0x23
        && (type_tag == 2 || object.primitive_type.as_deref() != Some(type_name(type_tag)?))
    {
        return Err(invalid(
            object.file_offset,
            "primitive array type does not match metadata",
        ));
    }
    let width = type_width(type_tag, header.id_size)?;
    input.require_elements(length, width)?;
    if start > length {
        return Err(invalid(
            object.file_offset,
            "array page start exceeds length",
        ));
    }
    input.skip(
        start
            .checked_mul(width)
            .ok_or_else(|| invalid(object.file_offset, "array page offset overflow"))?,
    )?;
    let count = (length - start).min(
        u64::try_from(limit)
            .map_err(|_| invalid(object.file_offset, "array page size overflow"))?,
    );
    let mut values = Vec::new();
    values
        .try_reserve(
            usize::try_from(count)
                .map_err(|_| invalid(object.file_offset, "array page allocation overflow"))?,
        )
        .map_err(|_| invalid(object.file_offset, "array page allocation failed"))?;
    for _ in 0..count {
        values.push(read_value(input, type_tag, header.id_size)?);
    }
    Ok(values)
}

fn populate_strings(
    input: &mut Reader,
    header: &Header,
    snapshot: &mut Snapshot,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ParseError> {
    let utf16_high_shift = snapshot
        .classes
        .values()
        .find(|c| c.name == "java.lang.StringUTF16")
        .and_then(|c| c.static_fields.iter().find(|f| f.name == "HI_BYTE_SHIFT"))
        .and_then(|f| f.value.value.parse::<u32>().ok());
    let string_classes: BTreeSet<_> = snapshot
        .classes
        .values()
        .filter(|c| c.name == "java.lang.String")
        .map(|c| c.id)
        .collect();
    let ids: Vec<_> = snapshot
        .objects
        .values()
        .filter(|o| string_classes.contains(&o.class_id))
        .map(|o| o.id)
        .collect();
    for (i, id) in ids.into_iter().enumerate() {
        if i.is_multiple_of(1024) {
            check_cancel(cancelled)?;
        }
        let object = &snapshot.objects[&id];
        let Some(field) = object
            .fields
            .iter()
            .find(|f| f.name == "value" && f.value.type_name == "object")
        else {
            continue;
        };
        let Some(array) = field
            .value
            .value
            .parse::<u64>()
            .ok()
            .and_then(|id| snapshot.objects.get(&id))
        else {
            continue;
        };
        let offset = object
            .fields
            .iter()
            .find(|f| f.name == "offset")
            .and_then(|f| f.value.value.parse().ok())
            .unwrap_or(0);
        let count = object
            .fields
            .iter()
            .find(|f| f.name == "count")
            .and_then(|f| f.value.value.parse::<u64>().ok())
            .unwrap_or_else(|| array.array_length.unwrap_or(0).saturating_sub(offset));
        let available = array.array_length.unwrap_or(0).saturating_sub(offset);
        let page = read_array(
            input,
            header,
            array,
            offset,
            usize::try_from(count.min(available).min(4096))
                .map_err(|_| invalid(0, "string preview length overflow"))?,
        )?;
        let display = match array.primitive_type.as_deref() {
            Some("char") => {
                let units = page
                    .iter()
                    .map(|v| v.value.parse::<u16>())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| invalid(array.file_offset, "invalid char value"))?;
                Some(String::from_utf16_lossy(&units))
            }
            Some("byte") => {
                let coder = object
                    .fields
                    .iter()
                    .find(|f| f.name == "coder")
                    .and_then(|f| f.value.value.parse::<u8>().ok());
                let bytes = page
                    .iter()
                    .map(|v| v.value.parse::<i8>().map(|n| n as u8))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| invalid(array.file_offset, "invalid byte value"))?;
                match coder {
                    Some(0) => Some(bytes.iter().map(|b| char::from(*b)).collect()),
                    Some(1) => utf16_high_shift
                        .filter(|v| *v == 0 || *v == 8)
                        .map(|shift| {
                            let units: Vec<_> = bytes
                                .chunks_exact(2)
                                .map(|b| {
                                    if shift == 8 {
                                        u16::from_be_bytes([b[0], b[1]])
                                    } else {
                                        u16::from_le_bytes([b[0], b[1]])
                                    }
                                })
                                .collect();
                            String::from_utf16_lossy(&units)
                        }),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(mut display) = display {
            if count > 4096 {
                display.push('…');
            }
            if let Some(object) = snapshot.objects.get_mut(&id) {
                object.display = Some(display);
            }
        }
    }
    Ok(())
}

fn decode_utf8(bytes: &[u8]) -> Result<String, &'static str> {
    if let Ok(value) = std::str::from_utf8(bytes) {
        return Ok(value.to_owned());
    }
    let mut units = Vec::new();
    visit_modified_utf8_units(bytes, |unit| units.push(unit))?;
    String::from_utf16(&units).map_err(|_| "invalid UTF16 surrogate metadata")
}

fn validate_symbol_encoding(bytes: &[u8]) -> Result<(), &'static str> {
    if std::str::from_utf8(bytes).is_ok() {
        return Ok(());
    }
    // Java constants can contain isolated UTF-16 code units (for example,
    // charset lookup tables). They are legal MUTF8 even when they cannot be
    // represented as a Rust String. Unreferenced symbols need byte validation,
    // not Unicode-scalar conversion; their original bytes remain in the source.
    visit_modified_utf8_units(bytes, |_| {})
}

fn visit_modified_utf8_units(bytes: &[u8], mut visit: impl FnMut(u16)) -> Result<(), &'static str> {
    // MUTF8 encodes NUL as C0 80 and UTF-16 units individually. Conversion to
    // Unicode scalar text is a separate, stricter operation for resolved names.
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let (unit, len) = if b < 0x80 {
            (u16::from(b), 1)
        } else if b & 0xe0 == 0xc0 {
            if i + 1 >= bytes.len() || bytes[i + 1] & 0xc0 != 0x80 {
                return Err("invalid UTF8 metadata");
            }
            let unit = (u16::from(b & 0x1f) << 6) | u16::from(bytes[i + 1] & 0x3f);
            if unit < 0x80 && unit != 0 {
                return Err("overlong UTF8 metadata");
            }
            (unit, 2)
        } else if b & 0xf0 == 0xe0 {
            if i + 2 >= bytes.len() || bytes[i + 1] & 0xc0 != 0x80 || bytes[i + 2] & 0xc0 != 0x80 {
                return Err("invalid UTF8 metadata");
            }
            let unit = (u16::from(b & 0x0f) << 12)
                | (u16::from(bytes[i + 1] & 0x3f) << 6)
                | u16::from(bytes[i + 2] & 0x3f);
            if unit < 0x800 {
                return Err("overlong UTF8 metadata");
            }
            (unit, 3)
        } else {
            return Err("invalid UTF8 metadata");
        };
        visit(unit);
        i += len;
    }
    Ok(())
}
