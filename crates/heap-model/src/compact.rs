//! Compact import facts and dense graph contracts for native snapshot indexes.
//!
//! Addresses are original HPROF identifiers. Dense IDs are snapshot-local u32
//! positions; they must never be exposed as original object addresses.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{GcRoot, Header, HeapClass, HeapThread, StackFrame};

/// Physical record kind, independent of an object's Java class identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObjectKind {
    Class,
    Instance,
    ObjectArray,
    PrimitiveArray,
}

/// One object location. All offsets are relative to the embedded HPROF section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectFact {
    pub address: u64,
    /// None means the dump does not provide a real class address.
    pub class_address: Option<u64>,
    pub record_offset: u64,
    pub payload_offset: u64,
    pub payload_len: u64,
    pub array_len: Option<u64>,
    pub kind: ObjectKind,
    /// Original HPROF primitive type tag; None for non-primitive arrays.
    pub primitive_type: Option<u8>,
    pub shallow_size: u64,
}

/// Class-level flattened layout, in derived-to-base HPROF payload order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldLayout {
    pub declaring_class: u64,
    pub name: String,
    pub type_tag: u8,
}

/// Stable origin of a reference, reconstructed as a display label on demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReferenceSite {
    InstanceField(u32),
    StaticField(u32),
    ArrayElement(u64),
    Class,
    Superclass,
    ClassLoader,
    Signers,
    ProtectionDomain,
    ConstantPool(u32),
    Reserved(u8),
}

/// Reference policy classification; weak includes non-strong referents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeStrength {
    Strong,
    Weak,
}

/// A reference import fact without per-edge owned strings. Nulls are omitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeFact {
    pub source: u64,
    pub target: u64,
    pub site: ReferenceSite,
    pub strength: EdgeStrength,
}

/// Small metadata shared by all objects in one snapshot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SnapshotMetadata {
    pub classes: BTreeMap<u64, HeapClass>,
    pub layouts: BTreeMap<u64, Vec<FieldLayout>>,
    pub roots: Vec<GcRoot>,
    pub threads: BTreeMap<u32, HeapThread>,
    pub frames: BTreeMap<u64, StackFrame>,
    pub stack_traces: BTreeMap<u32, Vec<u64>>,
    pub warnings: Vec<String>,
}

/// First implementation uses compact vectors; external-sort construction is later.
#[derive(Debug, Clone, Default)]
pub struct CompactSnapshot {
    pub metadata: SnapshotMetadata,
    pub objects: Vec<ObjectFact>,
    pub edges: Vec<EdgeFact>,
    /// Native import may defer target membership checks until address mapping.
    /// Some records the insertion position for the original dangling warning.
    /// None means the parser has already performed that diagnostic.
    pub deferred_reference_warning: Option<usize>,
}

/// Import facts; no per-instance decoded fields or string previews are retained.
#[derive(Debug, Clone)]
pub struct CompactDump {
    pub header: Header,
    pub snapshots: Vec<CompactSnapshot>,
}

/// Policy-filtered dense graph. Offsets have N+1 entries and edges retain duplicates.
#[derive(Debug, Clone, Default)]
pub struct DenseGraph {
    pub addresses: Vec<u64>,
    pub shallow_sizes: Vec<u64>,
    pub out_offsets: Vec<u64>,
    pub out_targets: Vec<u32>,
    pub in_offsets: Vec<u64>,
    pub in_sources: Vec<u32>,
    /// Valid roots excluding HPROF unreachable markers, in input order.
    pub roots: Vec<u32>,
}

/// Dense results avoid allocating per-object maps. Unreachable retained values are None.
#[derive(Debug, Clone, Default)]
pub struct DenseAnalysis {
    pub immediate_dominators: Vec<Option<u32>>,
    pub retained_sizes: Vec<Option<u64>>,
    pub reachable: Vec<bool>,
    pub warnings: Vec<String>,
}

/// Bounded path result with dense IDs, converted to object records only for output.
#[derive(Debug, Clone)]
pub struct DenseRootPath {
    pub status: String,
    pub truncated: bool,
    pub reason: Option<String>,
    pub nodes: Vec<u32>,
    pub visited_count: usize,
}
