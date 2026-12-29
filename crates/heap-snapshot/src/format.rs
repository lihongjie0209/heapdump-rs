use crate::blocks::BlockSection;
use crate::{Result, SnapshotFileMetadata, invalid};
use heap_model::{Header, HistogramRow, compact::*};
use serde::{Deserialize, Serialize};

pub(crate) const VERSION: u32 = 5;
pub(crate) const QUICK_VERSION: u32 = 6;
pub(crate) const QUICK_MAGIC: &[u8; 8] = b"RHEAP006";
pub(crate) const MAGIC: &[u8; 8] = b"RHEAP005";
// Compact incoming slots below LIST_TAG are singleton edge IDs. Higher
// values point into the list body, except u32::MAX which denotes no edges.
pub(crate) const LIST_TAG: u32 = 1 << 31;
pub(crate) const FOOTER: &[u8; 8] = b"RHEAPEND";
pub(crate) const HEADER_SIZE: u64 = 64;
pub(crate) const FOOTER_SIZE: u64 = 64;
pub(crate) const OBJECT_SIZE: u64 = 64;
pub(crate) const EDGE_SIZE: u64 = 32;
pub(crate) const ANALYSIS_SIZE: u64 = 16;
pub(crate) const MAX_TOC: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Section {
    pub offset: u64,
    pub count: u64,
    pub width: u64,
    // Packed u32 indexes store pairs per word. Analysis rows use two words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<BlockSection>,
}
impl Section {
    pub fn len(&self) -> Result<u64> {
        self.count
            .checked_mul(self.width)
            .ok_or_else(|| invalid("section size overflow"))
    }
    pub fn end(&self) -> Result<u64> {
        if let Some(b) = &self.blocks {
            let (rows, width) = match self.width {
                4 => (self.count.div_ceil(2), 8),
                ANALYSIS_SIZE => (self.count, ANALYSIS_SIZE),
                _ => return Err(invalid("invalid packed section width")),
            };
            if b.offset != self.offset || b.count != rows {
                return Err(invalid("inconsistent packed section"));
            }
            b.validate(width)?;
            return Ok(b.end());
        }
        self.offset
            .checked_add(self.len()?)
            .ok_or_else(|| invalid("section end overflow"))
    }
    pub fn at(&self, index: u64) -> Result<u64> {
        if self.blocks.is_some() {
            return Err(invalid("packed section requires block lookup"));
        }
        if index >= self.count {
            return Err(invalid("index outside section"));
        }
        self.offset
            .checked_add(
                index
                    .checked_mul(self.width)
                    .ok_or_else(|| invalid("index overflow"))?,
            )
            .ok_or_else(|| invalid("offset overflow"))
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ClassBucket {
    pub class_address: u64,
    /// Ordinal within the u32 class_objects section, not a byte offset.
    pub offset: u64,
    pub count: u64,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct SnapshotDirectory {
    pub metadata: SnapshotMetadata,
    pub objects: BlockSection,
    pub class_objects: Section,
    pub class_buckets: Vec<ClassBucket>,
    pub edges: BlockSection,
    pub out_runs: bool,
    pub in_inline: bool,
    pub out_offsets: Section,
    pub out_edges: Section,
    pub in_offsets: Section,
    pub in_edges: Section,
    pub analysis: Section,
    pub analysis_warnings: Vec<String>,
    pub histogram: Vec<HistogramRow>,
}
impl SnapshotDirectory {
    pub fn sections(&self) -> [&Section; 6] {
        [
            &self.class_objects,
            &self.out_offsets,
            &self.out_edges,
            &self.in_offsets,
            &self.in_edges,
            &self.analysis,
        ]
    }
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Directory {
    pub metadata: SnapshotFileMetadata,
    pub header: Header,
    pub raw: Section,
    pub snapshots: Vec<SnapshotDirectory>,
}
pub(crate) fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]))
}
pub(crate) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or([0; 4]))
}
pub(crate) fn encode_object(o: &ObjectFact) -> [u8; 64] {
    let mut b = [0; 64];
    for (i, v) in [
        o.address,
        o.class_address.unwrap_or(0),
        o.record_offset,
        // Most payloads begin a fixed distance from their record header.
        o.payload_offset.wrapping_sub(o.record_offset),
        o.payload_len,
        o.array_len.unwrap_or(0),
        o.shallow_size,
    ]
    .iter()
    .enumerate()
    {
        b[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
    }
    b[56] = match o.kind {
        ObjectKind::Class => 0,
        ObjectKind::Instance => 1,
        ObjectKind::ObjectArray => 2,
        ObjectKind::PrimitiveArray => 3,
    };
    b[57] = o.primitive_type.unwrap_or(0);
    b[58] = u8::from(o.array_len.is_some()) | (u8::from(o.primitive_type.is_some()) << 1);
    b
}
pub(crate) fn decode_object(b: &[u8]) -> Result<ObjectFact> {
    if b.len() != 64 {
        return Err(invalid("invalid object width"));
    }
    if b[58] > 3 {
        return Err(invalid("invalid object presence flags"));
    }
    let kind = match b[56] {
        0 => ObjectKind::Class,
        1 => ObjectKind::Instance,
        2 => ObjectKind::ObjectArray,
        3 => ObjectKind::PrimitiveArray,
        _ => return Err(invalid("invalid object kind")),
    };
    let class = u64_at(b, 8);
    let len = u64_at(b, 40);
    Ok(ObjectFact {
        address: u64_at(b, 0),
        class_address: (class != 0).then_some(class),
        record_offset: u64_at(b, 16),
        payload_offset: u64_at(b, 16).wrapping_add(u64_at(b, 24)),
        payload_len: u64_at(b, 32),
        array_len: (b[58] & 1 != 0).then_some(len),
        kind,
        primitive_type: (b[58] & 2 != 0).then_some(b[57]),
        shallow_size: u64_at(b, 48),
    })
}
pub(crate) fn encode_edge(e: &EdgeFact) -> [u8; 32] {
    let mut b = [0; 32];
    b[..8].copy_from_slice(&e.source.to_le_bytes());
    b[8..16].copy_from_slice(&e.target.to_le_bytes());
    let (tag, arg) = match e.site {
        ReferenceSite::InstanceField(v) => (0, u64::from(v)),
        ReferenceSite::StaticField(v) => (1, u64::from(v)),
        ReferenceSite::ArrayElement(v) => (2, v),
        ReferenceSite::Class => (3, 0),
        ReferenceSite::Superclass => (4, 0),
        ReferenceSite::ClassLoader => (5, 0),
        ReferenceSite::Signers => (6, 0),
        ReferenceSite::ProtectionDomain => (7, 0),
        ReferenceSite::ConstantPool(v) => (8, u64::from(v)),
        ReferenceSite::Reserved(v) => (9, u64::from(v)),
    };
    b[16..24].copy_from_slice(&arg.to_le_bytes());
    b[24] = tag;
    b[25] = u8::from(e.strength == EdgeStrength::Weak);
    b
}
pub(crate) fn decode_edge(b: &[u8]) -> Result<EdgeFact> {
    if b.len() != 32 {
        return Err(invalid("invalid edge width"));
    }
    let arg = u64_at(b, 16);
    let int = || u32::try_from(arg).map_err(|_| invalid("edge ordinal overflow"));
    let site = match b[24] {
        0 => ReferenceSite::InstanceField(int()?),
        1 => ReferenceSite::StaticField(int()?),
        2 => ReferenceSite::ArrayElement(arg),
        3 => ReferenceSite::Class,
        4 => ReferenceSite::Superclass,
        5 => ReferenceSite::ClassLoader,
        6 => ReferenceSite::Signers,
        7 => ReferenceSite::ProtectionDomain,
        8 => ReferenceSite::ConstantPool(int()?),
        9 => ReferenceSite::Reserved(
            u8::try_from(arg).map_err(|_| invalid("reserved ordinal overflow"))?,
        ),
        _ => return Err(invalid("invalid reference site")),
    };
    let strength = match b[25] {
        0 => EdgeStrength::Strong,
        1 => EdgeStrength::Weak,
        _ => return Err(invalid("invalid edge strength")),
    };
    Ok(EdgeFact {
        source: u64_at(b, 0),
        target: u64_at(b, 8),
        site,
        strength,
    })
}
