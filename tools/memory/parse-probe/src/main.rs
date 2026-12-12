//! Read-only diagnostic. Parser stage and canonical hashing are timed separately.
use heap_model::compact::{EdgeFact, EdgeStrength, ObjectFact, ObjectKind, ReferenceSite};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{error::Error, fs, io, mem::size_of, path::PathBuf, time::Instant};

#[cfg(feature = "packed-import")]
type ImportObject = heap_model::compact::ImportObjectFact;
#[cfg(not(feature = "packed-import"))]
type ImportObject = ObjectFact;
#[cfg(feature = "packed-import")]
type ImportEdge = heap_model::compact::ImportEdgeFact;
#[cfg(not(feature = "packed-import"))]
type ImportEdge = EdgeFact;

#[cfg(feature = "packed-import")]
fn object(value: &ImportObject) -> ObjectFact {
    value.to_fact()
}
#[cfg(not(feature = "packed-import"))]
fn object(value: &ImportObject) -> ObjectFact {
    value.clone()
}
#[cfg(feature = "packed-import")]
fn edge(value: &ImportEdge) -> EdgeFact {
    value.to_fact()
}
#[cfg(not(feature = "packed-import"))]
fn edge(value: &ImportEdge) -> EdgeFact {
    *value
}

fn rss() -> io::Result<Value> {
    let status = fs::read_to_string("/proc/self/status")?;
    let mut values = serde_json::Map::new();
    for key in ["VmRSS", "VmHWM"] {
        let number = status
            .lines()
            .find_map(|line| {
                line.strip_prefix(&format!("{key}:"))?
                    .split_whitespace()
                    .next()
            })
            .ok_or_else(|| io::Error::other("missing process memory counter"))?;
        values.insert(
            format!("{key}_kib"),
            json!(number.parse::<u64>().map_err(io::Error::other)?),
        );
    }
    Ok(Value::Object(values))
}

// Canonical diagnostic wire form is independent of in-memory Rust layout. Presence
// bits preserve None versus Some(0)/Some(MAX); all address/offset/ordinal bits survive.
fn object_bytes(value: &ObjectFact) -> [u8; 80] {
    let mut bytes = [0; 80];
    for (index, word) in [
        value.address,
        value.class_address.unwrap_or(0),
        value.record_offset,
        value.payload_offset,
        value.payload_len,
        value.array_len.unwrap_or(0),
        value.shallow_size,
    ]
    .iter()
    .enumerate()
    {
        bytes[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    bytes[56] = u8::from(value.class_address.is_some());
    bytes[57] = u8::from(value.array_len.is_some());
    bytes[58] = match value.kind {
        ObjectKind::Class => 0,
        ObjectKind::Instance => 1,
        ObjectKind::ObjectArray => 2,
        ObjectKind::PrimitiveArray => 3,
    };
    bytes[59] = u8::from(value.primitive_type.is_some());
    bytes[60] = value.primitive_type.unwrap_or(0);
    bytes
}
fn edge_bytes(value: &EdgeFact) -> [u8; 32] {
    let (kind, ordinal) = match value.site {
        ReferenceSite::InstanceField(n) => (0, u64::from(n)),
        ReferenceSite::StaticField(n) => (1, u64::from(n)),
        ReferenceSite::ArrayElement(n) => (2, n),
        ReferenceSite::Class => (3, 0),
        ReferenceSite::Superclass => (4, 0),
        ReferenceSite::ClassLoader => (5, 0),
        ReferenceSite::Signers => (6, 0),
        ReferenceSite::ProtectionDomain => (7, 0),
        ReferenceSite::ConstantPool(n) => (8, u64::from(n)),
        ReferenceSite::Reserved(n) => (9, u64::from(n)),
    };
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&value.source.to_le_bytes());
    bytes[8..16].copy_from_slice(&value.target.to_le_bytes());
    bytes[16..24].copy_from_slice(&ordinal.to_le_bytes());
    bytes[24] = kind;
    bytes[25] = match value.strength {
        EdgeStrength::Strong => 0,
        EdgeStrength::Weak => 1,
    };
    bytes
}
fn fingerprint<const N: usize>(items: impl Iterator<Item = [u8; N]>) -> String {
    let mut hash = Sha256::new();
    let mut batch = Vec::with_capacity(1024 * 1024 + N);
    for bytes in items {
        batch.extend_from_slice(&bytes);
        if batch.len() >= 1024 * 1024 {
            hash.update(&batch);
            batch.clear();
        }
    }
    hash.update(&batch);
    format!("{:x}", hash.finalize())
}
fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("usage: heap-parse-probe INPUT.hprof"))?;
    let before = rss()?;
    let started = Instant::now();
    let dump = heap_parser::compact::scan_file_for_native_storage_with_control(&path, &|| false)?;
    let scan_seconds = started.elapsed().as_secs_f64();
    let after_scan = rss()?;
    let hashing = Instant::now();
    let mut snapshots = Vec::new();
    for snapshot in &dump.snapshots {
        let metadata = serde_json::to_vec(&snapshot.metadata)?;
        snapshots.push(json!({
            "objects": snapshot.objects.len(), "edges": snapshot.edges.len(),
            "object_capacity": snapshot.objects.capacity(), "edge_capacity": snapshot.edges.capacity(),
            "object_type_bytes": size_of::<ImportObject>(), "edge_type_bytes": size_of::<ImportEdge>(),
            "object_sha256": fingerprint(snapshot.objects.iter().map(|raw| object_bytes(&object(raw)))),
            "edge_sha256": fingerprint(snapshot.edges.iter().map(|raw| edge_bytes(&edge(raw)))),
            "metadata_sha256": format!("{:x}", Sha256::digest(&metadata)),
            "deferred_reference_warning": snapshot.deferred_reference_warning,
        }));
    }
    let hash_seconds = hashing.elapsed().as_secs_f64();
    println!(
        "{}",
        json!({"scope":"parser+resolve only; no writer/indexes/dominators/import",
        "packed_import": cfg!(feature = "packed-import"), "scan_seconds":scan_seconds,
        "canonical_hash_seconds":hash_seconds, "rss_before":before,"rss_after_scan":after_scan,
        "rss_after_hash":rss()?, "header":dump.header,"snapshots":snapshots})
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_edge_retains_full_addresses_and_reference_site() {
        let base = EdgeFact {
            source: u64::MAX,
            target: 1 << 63,
            site: ReferenceSite::ArrayElement(u64::MAX),
            strength: EdgeStrength::Weak,
        };
        let bytes = edge_bytes(&base);
        assert_eq!(&bytes[..8], &u64::MAX.to_le_bytes());
        assert_eq!(&bytes[8..16], &(1u64 << 63).to_le_bytes());
        assert_eq!(&bytes[16..24], &u64::MAX.to_le_bytes());
        assert_ne!(
            bytes,
            edge_bytes(&EdgeFact {
                site: ReferenceSite::InstanceField(u32::MAX),
                ..base
            })
        );
        assert_ne!(
            bytes,
            edge_bytes(&EdgeFact {
                strength: EdgeStrength::Strong,
                ..base
            })
        );
    }
    #[test]
    fn canonical_object_does_not_collapse_optional_extremes() {
        let mut value = ObjectFact {
            address: u64::MAX,
            class_address: None,
            record_offset: 0,
            payload_offset: 0,
            payload_len: u64::MAX,
            array_len: None,
            kind: ObjectKind::Instance,
            primitive_type: None,
            shallow_size: 0,
        };
        let none = object_bytes(&value);
        value.class_address = Some(0);
        assert_ne!(none, object_bytes(&value));
        value.class_address = None;
        value.array_len = Some(u64::MAX);
        assert_ne!(none, object_bytes(&value));
        value.array_len = None;
        value.primitive_type = Some(0);
        assert_ne!(none, object_bytes(&value));
    }
}
