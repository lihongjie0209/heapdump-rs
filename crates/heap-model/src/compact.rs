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

/// Import-only object storage. Presence bits preserve every `Option<u64>` value
/// without the extra word used by Rust's general `Option<u64>` representation.
/// Public readers continue to return [`ObjectFact`]; conversion is one item at a
/// time so an import never needs a second, expanded object array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ObjectFact", into = "ObjectFact")]
pub struct ImportObjectFact {
    pub address: u64,
    class_address: u64,
    pub record_offset: u64,
    pub payload_offset: u64,
    pub payload_len: u64,
    array_len: u64,
    pub shallow_size: u64,
    pub kind: ObjectKind,
    pub primitive_type: Option<u8>,
    presence: u8,
}

impl ImportObjectFact {
    pub fn class_address(&self) -> Option<u64> {
        (self.presence & 1 != 0).then_some(self.class_address)
    }
    pub fn set_class_address(&mut self, address: Option<u64>) {
        self.class_address = address.unwrap_or(0);
        self.presence = (self.presence & !1) | u8::from(address.is_some());
    }
    pub fn array_len(&self) -> Option<u64> {
        (self.presence & 2 != 0).then_some(self.array_len)
    }
    /// Expand only this record, preserving full addresses, offsets and lengths.
    pub fn to_fact(&self) -> ObjectFact {
        ObjectFact {
            address: self.address,
            class_address: self.class_address(),
            record_offset: self.record_offset,
            payload_offset: self.payload_offset,
            payload_len: self.payload_len,
            array_len: self.array_len(),
            shallow_size: self.shallow_size,
            kind: self.kind,
            primitive_type: self.primitive_type,
        }
    }
}
impl From<ObjectFact> for ImportObjectFact {
    fn from(value: ObjectFact) -> Self {
        Self {
            address: value.address,
            class_address: value.class_address.unwrap_or(0),
            record_offset: value.record_offset,
            payload_offset: value.payload_offset,
            payload_len: value.payload_len,
            array_len: value.array_len.unwrap_or(0),
            shallow_size: value.shallow_size,
            kind: value.kind,
            primitive_type: value.primitive_type,
            presence: u8::from(value.class_address.is_some())
                | (u8::from(value.array_len.is_some()) << 1),
        }
    }
}
impl From<ImportObjectFact> for ObjectFact {
    fn from(value: ImportObjectFact) -> Self {
        value.to_fact()
    }
}

/// A reference ordinal outside the import representation's HPROF-width domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportFactError {
    pub array_ordinal: u64,
}
impl std::fmt::Display for ImportFactError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "array reference ordinal {} exceeds u32 import capacity",
            self.array_ordinal
        )
    }
}
impl std::error::Error for ImportFactError {}

// HPROF array lengths and all field/constant-pool ordinals fit u32. Keep the
// general public ReferenceSite unchanged while using its narrower input domain
// in the heap-sized import array. Reserved carries its byte without truncation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportSite {
    InstanceField,
    StaticField,
    ArrayElement,
    Class,
    Superclass,
    ClassLoader,
    Signers,
    ProtectionDomain,
    ConstantPool,
    Reserved(u8),
}

/// Import-only reference storage; both object addresses retain all u64 bits.
/// Conversion rejects oversized array ordinals rather than truncating them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "EdgeFact", into = "EdgeFact")]
pub struct ImportEdgeFact {
    pub source: u64,
    pub target: u64,
    ordinal: u32,
    site: ImportSite,
    pub strength: EdgeStrength,
}
impl ImportEdgeFact {
    pub fn site(&self) -> ReferenceSite {
        match self.site {
            ImportSite::InstanceField => ReferenceSite::InstanceField(self.ordinal),
            ImportSite::StaticField => ReferenceSite::StaticField(self.ordinal),
            ImportSite::ArrayElement => ReferenceSite::ArrayElement(u64::from(self.ordinal)),
            ImportSite::Class => ReferenceSite::Class,
            ImportSite::Superclass => ReferenceSite::Superclass,
            ImportSite::ClassLoader => ReferenceSite::ClassLoader,
            ImportSite::Signers => ReferenceSite::Signers,
            ImportSite::ProtectionDomain => ReferenceSite::ProtectionDomain,
            ImportSite::ConstantPool => ReferenceSite::ConstantPool(self.ordinal),
            ImportSite::Reserved(value) => ReferenceSite::Reserved(value),
        }
    }
    pub fn to_fact(&self) -> EdgeFact {
        EdgeFact {
            source: self.source,
            target: self.target,
            site: self.site(),
            strength: self.strength,
        }
    }
}
impl TryFrom<EdgeFact> for ImportEdgeFact {
    type Error = ImportFactError;
    fn try_from(value: EdgeFact) -> Result<Self, Self::Error> {
        let (site, ordinal) = match value.site {
            ReferenceSite::InstanceField(n) => (ImportSite::InstanceField, n),
            ReferenceSite::StaticField(n) => (ImportSite::StaticField, n),
            ReferenceSite::ArrayElement(n) => (
                ImportSite::ArrayElement,
                u32::try_from(n).map_err(|_| ImportFactError { array_ordinal: n })?,
            ),
            ReferenceSite::Class => (ImportSite::Class, 0),
            ReferenceSite::Superclass => (ImportSite::Superclass, 0),
            ReferenceSite::ClassLoader => (ImportSite::ClassLoader, 0),
            ReferenceSite::Signers => (ImportSite::Signers, 0),
            ReferenceSite::ProtectionDomain => (ImportSite::ProtectionDomain, 0),
            ReferenceSite::ConstantPool(n) => (ImportSite::ConstantPool, n),
            ReferenceSite::Reserved(n) => (ImportSite::Reserved(n), 0),
        };
        Ok(Self {
            source: value.source,
            target: value.target,
            ordinal,
            site,
            strength: value.strength,
        })
    }
}
impl From<ImportEdgeFact> for EdgeFact {
    fn from(value: ImportEdgeFact) -> Self {
        value.to_fact()
    }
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
    pub objects: Vec<ImportObjectFact>,
    pub edges: Vec<ImportEdgeFact>,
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
