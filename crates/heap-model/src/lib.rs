//! Domain types shared by the standalone parser, analyzer, store and HTTP service.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub mod compact;

/// A dump can contain multiple independent heap snapshots.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeapDump {
    pub header: Header,
    pub snapshots: Vec<Snapshot>,
}

/// HPROF file header, without inferred VM object-layout assumptions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Header {
    pub version: String,
    pub id_size: u32,
    #[serde(with = "u64_string")]
    pub timestamp_ms: u64,
}

/// A self-contained object graph; primitive array payloads stay in the source file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub classes: BTreeMap<u64, HeapClass>,
    pub objects: BTreeMap<u64, HeapObject>,
    pub references: Vec<Reference>,
    pub roots: Vec<GcRoot>,
    pub threads: BTreeMap<u32, HeapThread>,
    pub frames: BTreeMap<u64, StackFrame>,
    pub stack_traces: BTreeMap<u32, Vec<u64>>,
    pub warnings: Vec<String>,
}

/// Classes are identified by their dump ID, never by class name alone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeapClass {
    #[serde(with = "u64_string")]
    pub id: u64,
    pub name: String,
    #[serde(with = "u64_string")]
    pub super_id: u64,
    #[serde(with = "u64_string")]
    pub loader_id: u64,
    #[serde(with = "u64_string")]
    pub instance_size: u64,
    pub fields: Vec<FieldDescriptor>,
    pub static_fields: Vec<FieldValue>,
}

/// A field definition; type_name uses HPROF primitive names or "object".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldDescriptor {
    pub name: String,
    pub type_name: String,
}

/// Exact textual values preserve 64-bit integers, NaN and reference addresses in JSON.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HeapValue {
    pub type_name: String,
    pub value: String,
}

/// Resolved field value, including its declaring class to disambiguate hidden fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldValue {
    pub name: String,
    #[serde(with = "u64_string")]
    pub declaring_class_id: u64,
    pub value: HeapValue,
}

/// Per-object metadata. Large arrays are exposed by the parser's paged reader.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeapObject {
    #[serde(with = "u64_string")]
    pub id: u64,
    #[serde(with = "u64_string")]
    pub class_id: u64,
    pub kind: String,
    #[serde(with = "u64_string")]
    pub shallow_size: u64,
    #[serde(with = "u64_string")]
    pub file_offset: u64,
    pub array_length: Option<u64>,
    pub primitive_type: Option<String>,
    pub fields: Vec<FieldValue>,
    pub display: Option<String>,
}

/// A directed multi-edge. Labels retain field identities and array indices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reference {
    #[serde(with = "u64_string")]
    pub source: u64,
    #[serde(with = "u64_string")]
    pub target: u64,
    pub label: String,
    pub strength: String,
}

/// Root records retain duplicate reasons and thread/stack context.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcRoot {
    #[serde(with = "u64_string")]
    pub object_id: u64,
    pub kind: String,
    pub thread_serial: Option<u32>,
    pub frame_number: Option<u32>,
}

/// Thread metadata present in HPROF, without claiming a complete live thread dump.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeapThread {
    pub serial: u32,
    #[serde(with = "u64_string")]
    pub object_id: u64,
    pub name: String,
    pub stack_trace_serial: Option<u32>,
}

/// A stack frame; HPROF negative line numbers carry native/unknown conventions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackFrame {
    #[serde(with = "u64_string")]
    pub id: u64,
    pub method_name: String,
    pub signature: String,
    pub source_file: String,
    pub class_serial: u32,
    pub line_number: i32,
}

/// The immutable reference policy used for all results within an analysis.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AnalysisOptions {
    #[serde(default)]
    pub include_weak: bool,
}

/// Per-class histogram row. Class retained sizes are deliberately not summed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistogramRow {
    #[serde(with = "u64_string")]
    pub class_id: u64,
    pub class_name: String,
    #[serde(with = "u64_string")]
    pub count: u64,
    #[serde(with = "u64_string")]
    pub shallow_size: u64,
}

/// Computed result, with immediate dominators rooted at an implicit virtual root.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AnalysisResult {
    pub histogram: Vec<HistogramRow>,
    pub reachable: Vec<u64>,
    pub immediate_dominators: BTreeMap<u64, Option<u64>>,
    pub retained_sizes: BTreeMap<u64, u64>,
    pub warnings: Vec<String>,
}

/// Query completion must distinguish proof of no path from depth/budget truncation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RootPathResult {
    pub status: String,
    pub truncated: bool,
    pub reason: Option<String>,
    pub nodes: Vec<HeapObject>,
    pub edges: Vec<Reference>,
    pub root: Option<GcRoot>,
    pub visited_count: usize,
}

/// Serde adapter for unsigned identifiers and byte counts in public JSON.
pub mod u64_string {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(D::Error::custom)
    }
}
