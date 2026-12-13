use heap_model::compact::{
    CompactDump, EdgeFact, EdgeStrength, ObjectFact, ObjectKind, ReferenceSite,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    io::{self, Write},
    path::Path,
    time::Instant,
};

struct DigestWriter(Sha256);
impl Write for DigestWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn json_digest(value: &impl Serialize) -> Result<[u8; 32], serde_json::Error> {
    let mut writer = DigestWriter(Sha256::new());
    serde_json::to_writer(&mut writer, value)?;
    Ok(writer.0.finalize().into())
}
fn object_bytes(f: &ObjectFact) -> [u8; 64] {
    let mut out = [0; 64];
    out[0] = match f.kind {
        ObjectKind::Class => 0,
        ObjectKind::Instance => 1,
        ObjectKind::ObjectArray => 2,
        ObjectKind::PrimitiveArray => 3,
    };
    out[1] = u8::from(f.class_address.is_some())
        | (u8::from(f.array_len.is_some()) << 1)
        | (u8::from(f.primitive_type.is_some()) << 2);
    out[2] = f.primitive_type.unwrap_or(0);
    for (slot, value) in out[8..].chunks_exact_mut(8).zip([
        f.address,
        f.class_address.unwrap_or(0),
        f.record_offset,
        f.payload_offset,
        f.payload_len,
        f.array_len.unwrap_or(0),
        f.shallow_size,
    ]) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
    out
}
fn edge_bytes(f: &EdgeFact) -> [u8; 32] {
    let mut out = [0; 32];
    out[..8].copy_from_slice(&f.source.to_le_bytes());
    out[8..16].copy_from_slice(&f.target.to_le_bytes());
    let (kind, ordinal) = match f.site {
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
    out[16] = kind;
    out[17] = match f.strength {
        EdgeStrength::Strong => 0,
        EdgeStrength::Weak => 1,
    };
    out[24..].copy_from_slice(&ordinal.to_le_bytes());
    out
}
#[derive(Serialize)]
struct Signature {
    sha256: String,
    snapshots: usize,
    objects: u64,
    edges: u64,
}
fn signature(dump: &CompactDump) -> Result<Signature, Box<dyn Error>> {
    let mut hash = Sha256::new();
    hash.update(b"heap-parser-canonical-v1\0");
    hash.update(json_digest(&dump.header)?);
    hash.update((dump.snapshots.len() as u64).to_le_bytes());
    let (mut objects, mut edges) = (0u64, 0u64);
    for snapshot in &dump.snapshots {
        hash.update(b"snapshot\0");
        hash.update(json_digest(&snapshot.metadata)?);
        hash.update([u8::from(snapshot.deferred_reference_warning.is_some())]);
        hash.update((snapshot.deferred_reference_warning.unwrap_or(0) as u64).to_le_bytes());
        hash.update((snapshot.objects.len() as u64).to_le_bytes());
        hash.update((snapshot.edges.len() as u64).to_le_bytes());
        for object in &snapshot.objects {
            hash.update(object_bytes(&object.to_fact()));
        }
        for edge in &snapshot.edges {
            hash.update(edge_bytes(&edge.to_fact()));
        }
        objects = objects
            .checked_add(snapshot.objects.len() as u64)
            .ok_or("object count overflow")?;
        edges = edges
            .checked_add(snapshot.edges.len() as u64)
            .ok_or("edge count overflow")?;
    }
    Ok(Signature {
        sha256: format!("{:x}", hash.finalize()),
        snapshots: dump.snapshots.len(),
        objects,
        edges,
    })
}
fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("usage: import-parallel-probe SOURCE WORKERS".into());
    }
    let workers: usize = args[1].to_str().ok_or("invalid workers")?.parse()?;
    if !(1..=32).contains(&workers) {
        return Err("workers must be 1..=32".into());
    }
    let source = Path::new(&args[0]);
    let length = source.metadata()?.len();
    let start = Instant::now();
    let dump =
        heap_parser::compact::scan_native_window_with_control(source, 0, length, workers, &|| {
            false
        })?;
    let phase_seconds = start.elapsed().as_secs_f64();
    let start = Instant::now();
    let result = signature(&dump)?;
    let signature_seconds = start.elapsed().as_secs_f64();
    serde_json::to_writer(
        io::stdout().lock(),
        &serde_json::json!({"schema":1,"workers":workers,"source_bytes":length,"phase_seconds":phase_seconds,"signature_seconds":signature_seconds,"signature":result}),
    )?;
    println!();
    Ok(())
}
fn main() {
    if run().is_err() {
        eprintln!("probe failed (source details suppressed)");
        std::process::exit(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn object() -> ObjectFact {
        ObjectFact {
            address: 1,
            class_address: None,
            record_offset: 2,
            payload_offset: 3,
            payload_len: 4,
            array_len: None,
            kind: ObjectKind::Instance,
            primitive_type: None,
            shallow_size: 5,
        }
    }
    #[test]
    fn option_presence_and_extrema() {
        let base = object();
        for value in [0, u64::MAX] {
            let mut changed = base.clone();
            changed.class_address = Some(value);
            assert_ne!(object_bytes(&base), object_bytes(&changed));
            changed = base.clone();
            changed.array_len = Some(value);
            assert_ne!(object_bytes(&base), object_bytes(&changed));
        }
        let mut changed = base.clone();
        changed.primitive_type = Some(0);
        assert_ne!(object_bytes(&base), object_bytes(&changed));
        assert_eq!(&object_bytes(&base)[8..16], &1u64.to_le_bytes());
    }
    #[test]
    fn edge_variants_distinct() {
        let sites = [
            ReferenceSite::InstanceField(0),
            ReferenceSite::StaticField(0),
            ReferenceSite::ArrayElement(0),
            ReferenceSite::Class,
            ReferenceSite::Superclass,
            ReferenceSite::ClassLoader,
            ReferenceSite::Signers,
            ReferenceSite::ProtectionDomain,
            ReferenceSite::ConstantPool(0),
            ReferenceSite::Reserved(0),
        ];
        let encodings: std::collections::BTreeSet<_> = sites
            .into_iter()
            .map(|site| {
                edge_bytes(&EdgeFact {
                    source: 1,
                    target: 2,
                    site,
                    strength: EdgeStrength::Strong,
                })
            })
            .collect();
        assert_eq!(encodings.len(), 10);
    }
    #[test]
    fn serial_parallel_complete_signature() {
        let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
        bytes.extend_from_slice(&4u32.to_be_bytes());
        bytes.extend_from_slice(&0u64.to_be_bytes());
        let mut body = vec![0x23];
        body.extend_from_slice(&123u32.to_be_bytes());
        body.extend_from_slice(&0u32.to_be_bytes());
        body.extend_from_slice(&3u32.to_be_bytes());
        body.push(8);
        body.extend_from_slice(&[1, 2, 3]);
        bytes.push(0x0c);
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&body);
        let path = std::env::temp_dir().join(format!("import-probe-test-{}", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .expect("exclusive fixture");
        file.write_all(&bytes).expect("fixture bytes");
        drop(file);
        let first = heap_parser::compact::scan_native_window_with_control(
            &path,
            0,
            bytes.len() as u64,
            1,
            &|| false,
        )
        .expect("serial");
        let second = heap_parser::compact::scan_native_window_with_control(
            &path,
            0,
            bytes.len() as u64,
            2,
            &|| false,
        )
        .expect("parallel");
        std::fs::remove_file(&path).expect("own fixture cleanup");
        assert_eq!(
            signature(&first).expect("signature").sha256,
            signature(&second).expect("signature").sha256
        );
        assert_eq!(signature(&first).expect("signature").objects, 1);
        let mut changed = first.clone();
        changed.snapshots[0].deferred_reference_warning = Some(0);
        assert_ne!(
            signature(&first).expect("signature").sha256,
            signature(&changed).expect("signature").sha256
        );
        changed = first.clone();
        changed.snapshots[0].objects[0].payload_len += 1;
        assert_ne!(
            signature(&first).expect("signature").sha256,
            signature(&changed).expect("signature").sha256
        );
    }
    #[test]
    fn metadata_stream_matches_sha() {
        let value = vec!["abc"; 10000];
        assert_eq!(
            json_digest(&value).expect("digest"),
            <[u8; 32]>::from(Sha256::digest(serde_json::to_vec(&value).expect("json")))
        );
    }
}
