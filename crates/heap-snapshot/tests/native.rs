#![allow(clippy::unwrap_used)]
use heap_model::{GcRoot, Header, HeapClass, compact::*};
use heap_snapshot::{SnapshotError, SnapshotFile};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
fn import_edges(values: impl IntoIterator<Item = EdgeFact>) -> Vec<ImportEdgeFact> {
    values
        .into_iter()
        .map(|edge| edge.try_into().unwrap())
        .collect()
}
fn edge_facts(values: &[ImportEdgeFact]) -> Vec<EdgeFact> {
    values.iter().map(ImportEdgeFact::to_fact).collect()
}
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture {
    dir: PathBuf,
    source: PathBuf,
    destination: PathBuf,
    sha: String,
    dump: CompactDump,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
const BIG: u64 = u64::MAX - 10;
fn fixture() -> Fixture {
    let dir = std::env::temp_dir().join(format!(
        "heap-native-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let source = dir.join("source.hprof");
    let destination = dir.join("snapshot.heap");
    let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
    bytes.extend_from_slice(&8u32.to_be_bytes());
    bytes.extend_from_slice(&0u64.to_be_bytes());
    let instance_record = bytes.len() as u64;
    bytes.push(0x21);
    bytes.extend_from_slice(&BIG.to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(&900u64.to_be_bytes());
    bytes.extend_from_slice(&12u32.to_be_bytes());
    let instance_payload = bytes.len() as u64;
    bytes.extend_from_slice(&42i32.to_be_bytes());
    bytes.extend_from_slice(&20u64.to_be_bytes());
    let array_record = bytes.len() as u64;
    bytes.push(0x22);
    bytes.extend_from_slice(&20u64.to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(&3u32.to_be_bytes());
    bytes.extend_from_slice(&901u64.to_be_bytes());
    let array_payload = bytes.len() as u64;
    for id in [BIG, 0, 30] {
        bytes.extend_from_slice(&id.to_be_bytes());
    }
    let primitive_record = bytes.len() as u64;
    bytes.push(0x23);
    bytes.extend_from_slice(&30u64.to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(&3u32.to_be_bytes());
    bytes.push(10);
    let primitive_payload = bytes.len() as u64;
    for v in [7i32, -9, 42] {
        bytes.extend_from_slice(&v.to_be_bytes());
    }
    let sha = format!("{:x}", Sha256::digest(&bytes));
    fs::write(&source, bytes).unwrap();
    let mut metadata = SnapshotMetadata::default();
    metadata.classes.insert(
        900,
        HeapClass {
            id: 900,
            name: "Node".into(),
            super_id: 0,
            loader_id: 0,
            instance_size: 24,
            fields: vec![],
            static_fields: vec![],
        },
    );
    metadata.layouts.insert(
        900,
        vec![
            FieldLayout {
                declaring_class: 900,
                name: "number".into(),
                type_tag: 10,
            },
            FieldLayout {
                declaring_class: 900,
                name: "child".into(),
                type_tag: 2,
            },
        ],
    );
    metadata.roots = vec![
        GcRoot {
            object_id: BIG,
            kind: "unknown".into(),
            thread_serial: None,
            frame_number: None,
        },
        GcRoot {
            object_id: 30,
            kind: "unreachable".into(),
            thread_serial: None,
            frame_number: None,
        },
    ];
    let objects = vec![
        ObjectFact {
            address: BIG,
            class_address: Some(900),
            record_offset: instance_record,
            payload_offset: instance_payload,
            payload_len: 12,
            array_len: None,
            kind: ObjectKind::Instance,
            primitive_type: None,
            shallow_size: 24,
        },
        ObjectFact {
            address: 20,
            class_address: Some(901),
            record_offset: array_record,
            payload_offset: array_payload,
            payload_len: 24,
            array_len: Some(3),
            kind: ObjectKind::ObjectArray,
            primitive_type: None,
            shallow_size: 32,
        },
        ObjectFact {
            address: 30,
            class_address: Some(902),
            record_offset: primitive_record,
            payload_offset: primitive_payload,
            payload_len: 12,
            array_len: Some(3),
            kind: ObjectKind::PrimitiveArray,
            primitive_type: Some(10),
            shallow_size: 24,
        },
    ];
    let edges = vec![
        EdgeFact {
            source: BIG,
            target: 20,
            site: ReferenceSite::InstanceField(1),
            strength: EdgeStrength::Strong,
        },
        EdgeFact {
            source: BIG,
            target: 20,
            site: ReferenceSite::Class,
            strength: EdgeStrength::Strong,
        },
        EdgeFact {
            source: 20,
            target: 30,
            site: ReferenceSite::ArrayElement(2),
            strength: EdgeStrength::Weak,
        },
        EdgeFact {
            source: BIG,
            target: 9999,
            site: ReferenceSite::Reserved(1),
            strength: EdgeStrength::Strong,
        },
        EdgeFact {
            source: 8888,
            target: 30,
            site: ReferenceSite::Reserved(2),
            strength: EdgeStrength::Strong,
        },
    ];
    Fixture {
        dir,
        source,
        destination,
        sha,
        dump: CompactDump {
            header: Header {
                version: "JAVA PROFILE 1.0.2".into(),
                id_size: 8,
                timestamp_ms: 0,
            },
            snapshots: vec![CompactSnapshot {
                metadata,
                objects: objects.into_iter().map(Into::into).collect(),
                edges: import_edges(edges),
                deferred_reference_warning: None,
            }],
        },
    }
}
#[test]
fn reopen_without_source_preserves_exact_payload_and_paged_indexes() {
    let f = fixture();
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    drop(file);
    fs::remove_file(&f.source).unwrap();
    let file = SnapshotFile::open(&f.destination).unwrap();
    assert_eq!(file.metadata().snapshot_count, 1);
    let s = file.snapshot(0).unwrap();
    assert_eq!(s.object_count(), 3);
    assert_eq!(s.edge_count(), 5);
    assert_eq!(
        s.edges(0, 100).unwrap(),
        edge_facts(&f.dump.snapshots[0].edges)
    );
    assert_eq!(s.edges(4, 2).unwrap()[0].source, 8888);
    assert!(s.edges(5, 2).unwrap().is_empty());
    assert!(s.edges(u64::MAX, 2).unwrap().is_empty());
    assert!(s.edges(0, 65537).is_err());
    assert_eq!(s.find_object(BIG).unwrap(), Some(2));
    assert_eq!(s.find_object(123).unwrap(), None);
    assert_eq!(s.objects(1, 1).unwrap()[0].address, 30);
    assert!(s.objects(999, 2).unwrap().is_empty());
    let fields = s.field_values(2, 0, 1).unwrap();
    assert_eq!(fields[0].name, "number");
    assert_eq!(fields[0].value.value, "42");
    assert_eq!(s.field_values(2, 1, 1).unwrap()[0].value.value, "20");
    assert_eq!(
        s.array_values(0, 1, 2)
            .unwrap()
            .iter()
            .map(|v| v.value.clone())
            .collect::<Vec<_>>(),
        vec!["0", "30"]
    );
    assert_eq!(s.array_values(1, 1, 1).unwrap()[0].value, "-9");
    assert_eq!(s.reference_count(2, false, false).unwrap(), 3);
    assert_eq!(
        s.references(2, false, 1, 1, false).unwrap()[0].site,
        ReferenceSite::Class
    );
    assert_eq!(s.reference_count(1, true, false).unwrap(), 1);
    assert_eq!(s.reference_count(1, true, true).unwrap(), 2);
    assert_eq!(s.references(1, true, 0, 1, false).unwrap()[0].source, 8888);
    assert_eq!(
        s.reference_label(&s.references(2, false, 0, 1, false).unwrap()[0])
            .unwrap(),
        "Node.child"
    );
    let strong = s.analysis(false).unwrap();
    assert_eq!(strong.reachable, vec![true, false, true]);
    assert_eq!(strong.retained_sizes[2], Some(56));
    assert!(strong.warnings.iter().any(|v| v.contains("2 dangling")));
    let weak = s.analysis(true).unwrap();
    assert_eq!(weak.reachable, vec![true, true, true]);
    assert_eq!(weak.retained_sizes[2], Some(80));
    let graph = s.graph(false).unwrap();
    assert_eq!(graph.out_targets.len(), 2);
    assert_eq!(graph.in_sources.len(), 2);
    assert_eq!(graph.roots, vec![2]);
    assert_eq!(
        s.histogram().unwrap().iter().map(|r| r.count).sum::<u64>(),
        3
    );
    assert!(s.objects(0, 65537).is_err());
    assert!(file.snapshot(1).is_err());
}
#[test]
fn snapshot_identity_and_no_overwrite() {
    let mut f = fixture();
    let mut second = f.dump.snapshots[0].clone();
    second.edges.clear();
    f.dump.snapshots.push(second);
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    assert_eq!(file.metadata().snapshot_count, 2);
    assert_eq!(
        file.snapshot(1)
            .unwrap()
            .reference_count(2, false, true)
            .unwrap(),
        0
    );
    assert_eq!(
        file.snapshot(0)
            .unwrap()
            .reference_count(2, false, true)
            .unwrap(),
        3
    );
    assert!(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).is_err()
    );
    assert_eq!(
        SnapshotFile::open(&f.destination)
            .unwrap()
            .metadata()
            .snapshot_count,
        2
    );
}
#[test]
fn cancellation_and_invalid_import_leave_no_file_or_temporary() {
    let f = fixture();
    let calls = Cell::new(0);
    assert!(matches!(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| {
            let n = calls.get();
            calls.set(n + 1);
            n >= 3
        }),
        Err(SnapshotError::Cancelled)
    ));
    assert!(!f.destination.exists());
    assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 1);
    assert!(
        SnapshotFile::create(&f.destination, &f.source, "bad", f.dump.clone(), &|| false).is_err()
    );
    assert!(!f.destination.exists());
    let mut dump = f.dump.clone();
    dump.snapshots[0].objects[0].payload_len = u64::MAX;
    assert!(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, dump.clone(), &|| false).is_err()
    );
    assert!(!f.destination.exists());
    dump = f.dump.clone();
    let duplicate = dump.snapshots[0].objects[0];
    dump.snapshots[0].objects.push(duplicate);
    assert!(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, dump.clone(), &|| false).is_err()
    );
    assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 1);
}
#[test]
fn rejects_truncation_version_checksum_and_forged_section_bounds() {
    let f = fixture();
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap(),
    );
    let original = fs::read(&f.destination).unwrap();
    fs::write(&f.destination, &original[..original.len() - 1]).unwrap();
    assert!(SnapshotFile::open(&f.destination).is_err());
    let mut bytes = original.clone();
    bytes[8..12].copy_from_slice(&99u32.to_le_bytes());
    fs::write(&f.destination, &bytes).unwrap();
    assert!(matches!(
        SnapshotFile::open(&f.destination),
        Err(SnapshotError::UnsupportedVersion(99))
    ));
    let offset = u64::from_le_bytes(original[16..24].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(original[24..32].try_into().unwrap()) as usize;
    let mut bytes = original.clone();
    bytes[offset] ^= 1;
    fs::write(&f.destination, bytes).unwrap();
    assert!(SnapshotFile::open(&f.destination).is_err());
    let mut toc: serde_json::Value =
        serde_json::from_slice(&original[offset..offset + size]).unwrap();
    toc["snapshots"][0]["objects"]["offset"] = serde_json::json!(u64::MAX - 1);
    let toc = serde_json::to_vec(&toc).unwrap();
    let mut bytes = original[..offset].to_vec();
    bytes[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&toc);
    let mut footer = original[original.len() - 64..].to_vec();
    footer[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
    footer[32..64].copy_from_slice(&Sha256::digest(&toc));
    bytes.extend_from_slice(&footer);
    fs::write(&f.destination, bytes).unwrap();
    assert!(SnapshotFile::open(&f.destination).is_err());
}

#[test]
fn compact_scan_to_reopened_container_matches_parser_oracle() {
    let f = fixture();
    let original = fs::read(&f.source).unwrap();
    let header_len = b"JAVA PROFILE 1.0.2\0".len() + 12;
    let mut bytes = original[..header_len].to_vec();
    fn record(bytes: &mut Vec<u8>, tag: u8, payload: &[u8]) {
        bytes.push(tag);
        bytes.extend(0u32.to_be_bytes());
        bytes.extend((payload.len() as u32).to_be_bytes());
        bytes.extend(payload);
    }
    for (id, name) in [
        (101u64, "number"),
        (102, "child"),
        (103, "STATIC"),
        (104, "example/Node"),
    ] {
        let mut payload = id.to_be_bytes().to_vec();
        payload.extend(name.as_bytes());
        record(&mut bytes, 1, &payload);
    }
    let mut load = 1u32.to_be_bytes().to_vec();
    load.extend(900u64.to_be_bytes());
    load.extend(0u32.to_be_bytes());
    load.extend(104u64.to_be_bytes());
    record(&mut bytes, 2, &load);
    let mut heap = vec![0x20];
    heap.extend(900u64.to_be_bytes());
    heap.extend(0u32.to_be_bytes());
    for _ in 0..6 {
        heap.extend(0u64.to_be_bytes());
    }
    heap.extend(24u32.to_be_bytes());
    heap.extend(0u16.to_be_bytes());
    heap.extend(1u16.to_be_bytes());
    heap.extend(103u64.to_be_bytes());
    heap.push(2);
    heap.extend(BIG.to_be_bytes());
    heap.extend(2u16.to_be_bytes());
    heap.extend(101u64.to_be_bytes());
    heap.push(10);
    heap.extend(102u64.to_be_bytes());
    heap.push(2);
    heap.extend(&original[header_len..]);
    heap.push(0xff);
    heap.extend(BIG.to_be_bytes());
    heap.push(5);
    heap.extend(900u64.to_be_bytes());
    record(&mut bytes, 0x0c, &heap);
    fs::write(&f.source, &bytes).unwrap();
    let sha = format!("{:x}", Sha256::digest(&bytes));
    let dump = heap_parser::compact::scan_file_with_control(&f.source, &|| false).unwrap();
    let legacy = heap_parser::parse_file(&f.source).unwrap();
    drop(SnapshotFile::create(&f.destination, &f.source, &sha, dump.clone(), &|| false).unwrap());
    fs::remove_file(&f.source).unwrap();
    let reopened = SnapshotFile::open(&f.destination).unwrap();
    let s = reopened.snapshot(0).unwrap();
    assert_eq!(s.object_count(), 4);
    for compact in &dump.snapshots[0].objects {
        let fact = &compact.to_fact();
        let id = s.find_object(fact.address).unwrap().unwrap();
        assert_eq!(s.object(id).unwrap(), *fact);
        let handle = s.object_handle(id).unwrap();
        assert_eq!(handle.fact(), fact);
        assert_eq!(
            serde_json::to_value(handle.field_values(0, 100).unwrap()).unwrap(),
            serde_json::to_value(s.field_values(id, 0, 100).unwrap()).unwrap()
        );
        match fact.kind {
            ObjectKind::Class | ObjectKind::Instance => assert_eq!(
                serde_json::to_value(s.field_values(id, 0, 100).unwrap()).unwrap(),
                serde_json::to_value(&legacy.snapshots[0].objects[&fact.address].fields).unwrap()
            ),
            ObjectKind::ObjectArray | ObjectKind::PrimitiveArray => assert_eq!(
                s.array_values(id, 0, 100).unwrap(),
                heap_parser::compact::read_array(
                    &mut std::io::Cursor::new(&bytes),
                    &dump.header,
                    fact,
                    0,
                    100
                )
                .unwrap()
            ),
        }
        let expected: Vec<_> = dump.snapshots[0]
            .edges
            .iter()
            .filter(|edge| edge.source == fact.address)
            .map(ImportEdgeFact::to_fact)
            .collect();
        assert_eq!(s.references(id, false, 0, 100, true).unwrap(), expected);
    }
    assert_eq!(
        s.field_values(s.find_object(900).unwrap().unwrap(), 0, 100)
            .unwrap()
            .len(),
        1,
        "static fields are not duplicated"
    );
    assert_eq!(
        s.class_object_count(900).unwrap(),
        1,
        "class object with unknown metaclass is not its own instance"
    );
    assert!(s.analysis(false).unwrap().reachable.iter().all(|v| *v));
}

#[test]
fn large_payload_pages_cross_cache_boundaries_without_source() {
    let mut f = fixture();
    let mut bytes = vec![0x23];
    bytes.extend(30u64.to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(300000u32.to_be_bytes());
    bytes.push(10);
    let payload = bytes.len() as u64;
    for value in 0..300000i32 {
        bytes.extend(value.to_be_bytes());
    }
    fs::write(&f.source, &bytes).unwrap();
    f.sha = format!("{:x}", Sha256::digest(&bytes));
    f.dump.snapshots[0].edges.clear();
    f.dump.snapshots[0].metadata.roots.clear();
    f.dump.snapshots[0].objects = vec![
        ObjectFact {
            address: 30,
            class_address: None,
            record_offset: 0,
            payload_offset: payload,
            payload_len: 1200000,
            array_len: Some(300000),
            kind: ObjectKind::PrimitiveArray,
            primitive_type: Some(10),
            shallow_size: 1200016,
        }
        .into(),
    ];
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    fs::remove_file(&f.source).unwrap();
    let s = file.snapshot(0).unwrap();
    let histogram = s.histogram().unwrap();
    assert_eq!(histogram[0].class_id, 0);
    assert_eq!(histogram[0].class_name, "<unknown class: int[]>");
    assert!(
        s.metadata()
            .warnings
            .iter()
            .any(|w| w.contains("unknown class identity"))
    );
    for start in [0u64, 4090, 130000, 299990, 1, 200000] {
        let values = s.array_values(0, start, 10).unwrap();
        assert_eq!(values[0].value, start.to_string());
        assert_eq!(values[9].value, (start + 9).to_string());
    }
    let other = SnapshotFile::open(&f.destination).unwrap();
    assert_eq!(
        other
            .snapshot(0)
            .unwrap()
            .array_values(0, 299999, 1)
            .unwrap()[0]
            .value,
        "299999"
    );
}

#[test]
fn cancellation_at_every_build_checkpoint_never_publishes_partial_file() {
    let f = fixture();
    let calls = Cell::new(0);
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap(),
    );
    fs::remove_file(&f.destination).unwrap();
    for stop in 0..calls.get() {
        let current = Cell::new(0);
        let result =
            SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| {
                let count = current.get();
                current.set(count + 1);
                count >= stop
            });
        assert!(
            matches!(result, Err(SnapshotError::Cancelled)),
            "checkpoint {stop}"
        );
        assert!(!f.destination.exists());
        assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 1);
    }
}

fn chain_fixture(count: u64) -> Fixture {
    let mut f = fixture();
    let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
    bytes.extend(8u32.to_be_bytes());
    bytes.extend(0u64.to_be_bytes());
    let mut objects = Vec::new();
    let mut edges = Vec::new();
    for address in 1..=count {
        let record = bytes.len() as u64;
        bytes.push(0x21);
        bytes.extend(address.to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
        bytes.extend(900u64.to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
        objects.push(
            ObjectFact {
                address,
                class_address: Some(900),
                record_offset: record,
                payload_offset: bytes.len() as u64,
                payload_len: 0,
                array_len: None,
                kind: ObjectKind::Instance,
                primitive_type: None,
                shallow_size: 16,
            }
            .into(),
        );
        if address > 1 {
            edges.push(
                EdgeFact {
                    source: address - 1,
                    target: address,
                    site: ReferenceSite::Class,
                    strength: EdgeStrength::Strong,
                }
                .try_into()
                .unwrap(),
            );
        }
    }
    fs::write(&f.source, &bytes).unwrap();
    f.sha = format!("{:x}", Sha256::digest(&bytes));
    let snapshot = &mut f.dump.snapshots[0];
    snapshot.objects = objects;
    snapshot.edges = edges;
    snapshot.metadata.layouts.insert(900, vec![]);
    snapshot.metadata.roots.truncate(1);
    snapshot.metadata.roots[0].object_id = 1;
    f
}

#[test]
fn packed_pages_cross_pair_block_and_scan_boundaries() {
    let f = chain_fixture(65539);
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    assert_eq!(
        view.class_objects(900, 1021, 8).unwrap(),
        (1021..1029).collect::<Vec<_>>()
    );
    assert_eq!(view.class_objects(900, 65538, 4).unwrap(), vec![65538]);
    for id in [0, 511, 512, 1023, 1024, 65535, 65536, 65538] {
        assert_eq!(
            view.references(id, true, 0, 2, true).unwrap().len(),
            usize::from(id != 0)
        );
        assert_eq!(
            view.references(id, false, 0, 2, true).unwrap().len(),
            usize::from(id != 65538)
        );
    }
    let mut n = 0;
    view.visit_analysis(&|| false, |id, parent, size| {
        assert_eq!(id, n);
        assert_eq!(parent, id.checked_sub(1));
        assert_eq!(size, Some((65539 - id as u64) * 16));
        if id % 512 == 0 || id == 65538 {
            assert_eq!(view.analysis_row(id).unwrap(), (parent, size));
        }
        n += 1;
    })
    .unwrap();
    assert_eq!(n, 65539);
    assert!(view.analysis_row(n).is_err());
}

#[test]
fn packed_sections_reject_corrupt_directory_and_data() {
    let f = chain_fixture(4097);
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap(),
    );
    let bytes = fs::read(&f.destination).unwrap();
    let start = u64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
    let toc: serde_json::Value = serde_json::from_slice(&bytes[start..bytes.len() - 64]).unwrap();
    for key in ["analysis", "class_objects", "in_offsets", "out_offsets"] {
        fs::write(&f.destination, &bytes).unwrap();
        mutate_directory(&f.destination, |toc| {
            toc["snapshots"][0][key]["blocks"]["count"] = serde_json::json!(0)
        });
        assert!(SnapshotFile::open(&f.destination).is_err());
        let mut damaged = bytes.clone();
        let off = toc["snapshots"][0][key]["blocks"]["offset"]
            .as_u64()
            .unwrap() as usize;
        damaged[off + 8] ^= 1;
        fs::write(&f.destination, damaged).unwrap();
        let file = SnapshotFile::open(&f.destination).unwrap();
        let view = file.snapshot(0).unwrap();
        match key {
            "analysis" => {
                assert!(view.analysis_row(0).is_err());
                assert!(view.visit_analysis(&|| false, |_, _, _| {}).is_err());
            }
            "class_objects" => assert!(view.class_objects(900, 0, 1).is_err()),
            _ => assert!(view.references(1, key == "in_offsets", 0, 1, true).is_err()),
        }
    }
}

#[test]
fn graph_and_analysis_control_cancel_before_and_during_dense_work() {
    let f = chain_fixture(10000);
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    assert!(matches!(
        view.graph_with_control(false, &|| true),
        Err(SnapshotError::Cancelled)
    ));
    assert!(matches!(
        view.analysis_with_control(false, &|| true),
        Err(SnapshotError::Cancelled)
    ));
    assert!(matches!(
        view.analysis_with_control(true, &|| true),
        Err(SnapshotError::Cancelled)
    ));
    let graph_calls = Cell::new(0);
    let graph = view
        .graph_with_control(true, &|| {
            graph_calls.set(graph_calls.get() + 1);
            false
        })
        .unwrap();
    assert_eq!(graph.addresses.len(), 10000);
    assert!(graph_calls.get() > 10);
    let current = Cell::new(0);
    assert!(matches!(
        view.graph_with_control(true, &|| {
            let n = current.get();
            current.set(n + 1);
            n >= graph_calls.get() / 2
        }),
        Err(SnapshotError::Cancelled)
    ));
    let current = Cell::new(0);
    assert!(matches!(
        view.analysis_with_control(false, &|| {
            let n = current.get();
            current.set(n + 1);
            n >= 2
        }),
        Err(SnapshotError::Cancelled)
    ));
    let current = Cell::new(0);
    assert!(
        matches!(
            view.analysis_with_control(true, &|| {
                let n = current.get();
                current.set(n + 1);
                n >= graph_calls.get() + 2
            }),
            Err(SnapshotError::Cancelled)
        ),
        "same control reaches dense analyzer after graph construction"
    );
    assert_eq!(
        view.analysis(false).unwrap().retained_sizes[0],
        Some(160000)
    );
    assert_eq!(view.analysis(true).unwrap().retained_sizes[0], Some(160000));
}

#[test]
fn high_indegree_pages_seek_raw_ordinals_and_preserve_weak_parallel_edges() {
    let mut f = fixture();
    f.dump.snapshots[0].edges = (0..20000u64)
        .map(|index| EdgeFact {
            source: 20,
            target: BIG,
            site: ReferenceSite::ArrayElement(index),
            strength: if index % 2 == 0 {
                EdgeStrength::Strong
            } else {
                EdgeStrength::Weak
            },
        })
        .map(|edge| edge.try_into().unwrap())
        .collect();
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    let target = view.find_object(BIG).unwrap().unwrap();
    assert_eq!(view.reference_count(target, true, true).unwrap(), 20000);
    let second = view.references(target, true, 8192, 4096, true).unwrap();
    assert_eq!(second.len(), 4096);
    for (index, edge) in second.iter().enumerate() {
        assert_eq!(edge.site, ReferenceSite::ArrayElement(8192 + index as u64));
        assert_eq!(
            edge.strength,
            if index % 2 == 0 {
                EdgeStrength::Strong
            } else {
                EdgeStrength::Weak
            }
        );
    }
    assert_eq!(
        view.references(target, true, 19999, 100, true)
            .unwrap()
            .len(),
        1
    );
    assert!(
        view.references(target, true, 20000, 100, true)
            .unwrap()
            .is_empty()
    );
    assert!(
        view.references(target, true, u64::MAX, 100, true)
            .unwrap()
            .is_empty()
    );
    assert!(
        view.references(target, true, 8192, 0, true)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        view.references(target, true, 8192, 1, false).unwrap()[0].site,
        ReferenceSite::ArrayElement(16384)
    );
    assert_eq!(
        view.references(view.find_object(20).unwrap().unwrap(), false, 8192, 1, true)
            .unwrap()[0]
            .site,
        ReferenceSite::ArrayElement(8192)
    );
}

#[test]
fn field_labels_preserve_declaring_classes_for_hidden_and_static_fields() {
    let mut f = fixture();
    let snapshot = &mut f.dump.snapshots[0];
    let mut base = snapshot.metadata.classes[&900].clone();
    base.id = 800;
    base.name = "example.Base".into();
    snapshot.metadata.classes.insert(800, base);
    let class = snapshot.metadata.classes.get_mut(&900).unwrap();
    class.name = "example.Derived".into();
    class.super_id = 800;
    class.static_fields.push(heap_model::FieldValue {
        name: "ROOT".into(),
        declaring_class_id: 900,
        value: heap_model::HeapValue {
            type_name: "object".into(),
            value: BIG.to_string(),
        },
    });
    let layout = snapshot.metadata.layouts.get_mut(&900).unwrap();
    layout[0].name = "hidden".into();
    layout[1].name = "hidden".into();
    layout[1].declaring_class = 800;
    let mut missing = snapshot.clone();
    missing.metadata.classes.remove(&800);
    f.dump.snapshots.push(missing);
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    let derived = EdgeFact {
        source: BIG,
        target: 20,
        site: ReferenceSite::InstanceField(0),
        strength: EdgeStrength::Strong,
    };
    let base = EdgeFact {
        site: ReferenceSite::InstanceField(1),
        ..derived
    };
    assert_eq!(
        view.reference_label(&derived).unwrap(),
        "example.Derived.hidden"
    );
    assert_eq!(view.reference_label(&base).unwrap(), "example.Base.hidden");
    let static_edge = EdgeFact {
        source: 900,
        target: BIG,
        site: ReferenceSite::StaticField(0),
        strength: EdgeStrength::Strong,
    };
    assert_eq!(
        view.reference_label(&static_edge).unwrap(),
        "example.Derived.ROOT"
    );
    assert!(
        matches!(file.snapshot(1).unwrap().reference_label(&base),Err(SnapshotError::Invalid(message)) if message.contains("declaring class"))
    );
    assert_eq!(
        view.reference_label(&EdgeFact {
            site: ReferenceSite::ArrayElement(7),
            ..derived
        })
        .unwrap(),
        "[7]"
    );
}

#[test]
fn native_v5_format_has_explicit_new_golden_for_reference_fixture() {
    let f = fixture();
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap(),
    );
    let bytes = fs::read(&f.destination).unwrap();
    let sha = format!("{:x}", Sha256::digest(&bytes));
    // V5 uses the new header, footer and metadata version even on small raw sections.
    // V1 golden a503a319...479ce26 remains historical, not compatibility.
    // This new golden covers source, class IDs, refs, CSR, analysis and metadata.
    assert_eq!(
        sha,
        "7661dda51ad04e546f594445e2839fd3ff74638453db4783d15aab2fa0082909"
    );
}

#[test]
fn owned_creation_supports_empty_snapshot_indexes() {
    let f = fixture();
    let dump = CompactDump {
        header: f.dump.header.clone(),
        snapshots: vec![CompactSnapshot::default()],
    };
    let file = SnapshotFile::create(&f.destination, &f.source, &f.sha, dump, &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    assert_eq!(view.object_count(), 0);
    assert_eq!(view.edge_count(), 0);
    assert!(view.objects(0, 1).unwrap().is_empty());
    assert!(view.edges(0, 1).unwrap().is_empty());
    assert!(view.find_object(0).unwrap().is_none());
    let graph = view.graph(false).unwrap();
    assert_eq!(graph.out_offsets, vec![0]);
    assert_eq!(graph.in_offsets, vec![0]);
    assert!(view.analysis(false).unwrap().reachable.is_empty());
    assert!(view.analysis(true).unwrap().reachable.is_empty());
    assert!(view.histogram().unwrap().is_empty());
}

#[test]
fn repeated_source_mapping_preserves_unknown_parallel_weak_and_snapshot_scope() {
    let mut f = fixture();
    let e = |source, target, site, strength| EdgeFact {
        source,
        target,
        site,
        strength,
    };
    let edges = vec![
        e(
            BIG,
            20,
            ReferenceSite::InstanceField(1),
            EdgeStrength::Strong,
        ),
        e(BIG, 20, ReferenceSite::InstanceField(1), EdgeStrength::Weak),
        e(8888, 30, ReferenceSite::Reserved(1), EdgeStrength::Strong),
        e(8888, 20, ReferenceSite::Reserved(2), EdgeStrength::Weak),
        e(
            20,
            BIG,
            ReferenceSite::ArrayElement(0),
            EdgeStrength::Strong,
        ),
        e(BIG, 9999, ReferenceSite::Reserved(3), EdgeStrength::Strong),
        e(8888, 30, ReferenceSite::Reserved(4), EdgeStrength::Strong),
        e(8888, 9999, ReferenceSite::Reserved(5), EdgeStrength::Weak),
        e(BIG, 20, ReferenceSite::Class, EdgeStrength::Strong),
    ];
    f.dump.snapshots[0].edges = import_edges(edges.clone());
    let mut second = f.dump.snapshots[0].clone();
    second.objects.retain(|o| o.address != 30);
    second.edges = import_edges(vec![e(
        BIG,
        20,
        ReferenceSite::InstanceField(1),
        EdgeStrength::Strong,
    )]);
    f.dump.snapshots.push(second);
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    assert_eq!(view.edges(0, 100).unwrap(), edges);
    let id = view.find_object(20).unwrap().unwrap();
    let incoming: Vec<_> = edges.iter().filter(|e| e.target == 20).copied().collect();
    assert_eq!(view.references(id, true, 0, 100, true).unwrap(), incoming);
    assert_eq!(view.reference_count(id, true, false).unwrap(), 2);
    let graph = view.graph(false).unwrap();
    assert_eq!(graph.out_targets.len(), 3);
    assert_eq!(
        view.analysis(false).unwrap().reachable,
        vec![true, false, true]
    );
    assert_eq!(
        view.analysis(true).unwrap().reachable,
        vec![true, false, true]
    );
    assert!(
        view.analysis(false)
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.starts_with("5 dangling"))
    );
    let second = file.snapshot(1).unwrap();
    assert_eq!(second.find_object(BIG).unwrap(), Some(1));
    assert_eq!(second.graph(false).unwrap().out_targets, vec![0]);
    assert_eq!(second.analysis(false).unwrap().reachable, vec![true, true]);
}

fn class_index_fixture() -> Fixture {
    let mut f = fixture();
    let mut bytes = fs::read(&f.source).unwrap();
    let record = bytes.len() as u64;
    bytes.push(0x21);
    bytes.extend((BIG - 1).to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(900u64.to_be_bytes());
    bytes.extend(12u32.to_be_bytes());
    let payload = bytes.len() as u64;
    bytes.extend(7i32.to_be_bytes());
    bytes.extend(0u64.to_be_bytes());
    f.dump.snapshots[0].objects.push(
        ObjectFact {
            address: BIG - 1,
            class_address: Some(900),
            record_offset: record,
            payload_offset: payload,
            payload_len: 12,
            array_len: None,
            kind: ObjectKind::Instance,
            primitive_type: None,
            shallow_size: 24,
        }
        .into(),
    );
    for address in [800u64, 999] {
        let record = bytes.len() as u64;
        bytes.push(0x20);
        bytes.extend(address.to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
        for _ in 0..6 {
            bytes.extend(0u64.to_be_bytes());
        }
        bytes.extend(0u32.to_be_bytes());
        for _ in 0..3 {
            bytes.extend(0u16.to_be_bytes());
        }
        f.dump.snapshots[0].objects.push(
            ObjectFact {
                address,
                class_address: Some(999),
                record_offset: record,
                payload_offset: record,
                payload_len: bytes.len() as u64 - record,
                array_len: None,
                kind: ObjectKind::Class,
                primitive_type: None,
                shallow_size: 0,
            }
            .into(),
        );
        f.dump.snapshots[0].metadata.classes.insert(
            address,
            HeapClass {
                id: address,
                name: if address == 999 {
                    "java.lang.Class".into()
                } else {
                    "Empty".into()
                },
                super_id: 0,
                loader_id: 0,
                instance_size: 0,
                fields: vec![],
                static_fields: vec![],
            },
        );
    }
    let record = bytes.len() as u64;
    bytes.push(0x23);
    bytes.extend(40u64.to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    bytes.push(8);
    f.dump.snapshots[0].objects.push(
        ObjectFact {
            address: 40,
            class_address: None,
            record_offset: record,
            payload_offset: bytes.len() as u64,
            payload_len: 0,
            array_len: Some(0),
            kind: ObjectKind::PrimitiveArray,
            primitive_type: Some(8),
            shallow_size: 16,
        }
        .into(),
    );
    fs::write(&f.source, &bytes).unwrap();
    f.sha = format!("{:x}", Sha256::digest(&bytes));
    f
}
#[test]
fn v4_class_pages_match_independent_full_scan_for_instances_arrays_and_metaclasses() {
    let mut f = class_index_fixture();
    let mut second = f.dump.snapshots[0].clone();
    second.objects.retain(|o| o.address != BIG);
    f.dump.snapshots.push(second);
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    assert_eq!(file.metadata().schema_version, 5);
    fs::remove_file(&f.source).unwrap();
    for snapshot in 0..2 {
        let view = file.snapshot(snapshot).unwrap();
        let objects = view.objects(0, 100).unwrap();
        for class in [0u64, 800, 900, 901, 902, 999, 123456] {
            let expected: Vec<u32> = objects
                .iter()
                .enumerate()
                .filter(|(_, o)| o.class_address == Some(class))
                .map(|(id, _)| id as u32)
                .collect();
            assert_eq!(
                view.class_object_count(class).unwrap(),
                expected.len() as u64
            );
            assert_eq!(view.class_objects(class, 0, 100).unwrap(), expected);
            let mut pages = Vec::new();
            for start in 0..expected.len() {
                pages.extend(view.class_objects(class, start as u64, 1).unwrap());
            }
            assert_eq!(pages, expected);
            assert!(
                view.class_objects(class, expected.len() as u64, 1)
                    .unwrap()
                    .is_empty()
            );
            assert!(
                view.class_objects(class, expected.len() as u64 + 1, 1)
                    .is_err()
            );
            assert!(view.class_objects(class, 0, 65537).is_err());
        }
    }
    assert_eq!(
        file.snapshot(0).unwrap().class_object_count(900).unwrap(),
        2
    );
    assert_eq!(
        file.snapshot(1).unwrap().class_object_count(900).unwrap(),
        1
    );
    assert_eq!(
        file.snapshot(0).unwrap().class_object_count(999).unwrap(),
        2
    );
    let bytes = fs::read(&f.destination).unwrap();
    assert_eq!(&bytes[..8], b"RHEAP005");
    let mut old = bytes;
    old[..8].copy_from_slice(b"RHEAP001");
    old[8..12].copy_from_slice(&1u32.to_le_bytes());
    fs::write(&f.destination, old).unwrap();
    assert!(SnapshotFile::open(&f.destination).is_err());
}
fn mutate_directory(path: &std::path::Path, mutate: impl FnOnce(&mut serde_json::Value)) {
    let original = fs::read(path).unwrap();
    let offset = u64::from_le_bytes(original[16..24].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(original[24..32].try_into().unwrap()) as usize;
    let mut toc: serde_json::Value =
        serde_json::from_slice(&original[offset..offset + size]).unwrap();
    mutate(&mut toc);
    let toc = serde_json::to_vec(&toc).unwrap();
    let mut bytes = original[..offset].to_vec();
    bytes[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
    bytes.extend(&toc);
    let mut footer = original[original.len() - 64..].to_vec();
    footer[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
    footer[32..64].copy_from_slice(&Sha256::digest(&toc));
    bytes.extend(footer);
    fs::write(path, bytes).unwrap();
}
#[test]
fn v4_class_directory_and_lazy_members_reject_corrupt_bounds_order_and_membership() {
    let f = class_index_fixture();
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap(),
    );
    let original = fs::read(&f.destination).unwrap();
    for (field, value) in [
        ("width", serde_json::json!(8)),
        ("count", serde_json::json!(u64::MAX)),
        ("offset", serde_json::json!(u64::MAX)),
    ] {
        fs::write(&f.destination, &original).unwrap();
        mutate_directory(&f.destination, |toc| {
            toc["snapshots"][0]["class_objects"][field] = value
        });
        assert!(SnapshotFile::open(&f.destination).is_err());
    }
    for (field, value) in [
        ("offset", serde_json::json!(u64::MAX)),
        ("count", serde_json::json!(0)),
        ("class_address", serde_json::json!(0)),
    ] {
        fs::write(&f.destination, &original).unwrap();
        mutate_directory(&f.destination, |toc| {
            toc["snapshots"][0]["class_buckets"][0][field] = value
        });
        assert!(SnapshotFile::open(&f.destination).is_err());
    }
    fs::write(&f.destination, &original).unwrap();
    mutate_directory(&f.destination, |toc| {
        toc["snapshots"][0]["class_buckets"][1]["class_address"] =
            toc["snapshots"][0]["class_buckets"][0]["class_address"].clone()
    });
    assert!(
        SnapshotFile::open(&f.destination).is_err(),
        "duplicate or unsorted classes rejected"
    );
    let offset = u64::from_le_bytes(original[16..24].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(original[24..32].try_into().unwrap()) as usize;
    let toc: serde_json::Value = serde_json::from_slice(&original[offset..offset + size]).unwrap();
    let section = toc["snapshots"][0]["class_objects"]["offset"]
        .as_u64()
        .unwrap() as usize;
    let bucket = toc["snapshots"][0]["class_buckets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["class_address"] == 900)
        .unwrap();
    let at = section + bucket["offset"].as_u64().unwrap() as usize * 4;
    for id in [u32::MAX, 0] {
        let mut bytes = original.clone();
        bytes[at..at + 4].copy_from_slice(&id.to_le_bytes());
        fs::write(&f.destination, bytes).unwrap();
        let file = SnapshotFile::open(&f.destination).unwrap();
        assert!(file.snapshot(0).unwrap().class_objects(900, 0, 1).is_err());
    }
    let mut bytes = original.clone();
    let first = bytes[at..at + 4].to_vec();
    bytes[at + 4..at + 8].copy_from_slice(&first);
    fs::write(&f.destination, bytes).unwrap();
    let file = SnapshotFile::open(&f.destination).unwrap();
    assert!(
        file.snapshot(0).unwrap().class_objects(900, 1, 1).is_err(),
        "page boundary duplicate rejected"
    );
}

#[test]
fn deferred_target_diagnostic_is_byte_exact_with_prevalidated_warnings() {
    let f = fixture();
    let mut deferred = f.dump.clone();
    let snapshot = &mut deferred.snapshots[0];
    snapshot.metadata.warnings = vec![
        "before-0".into(),
        "before-1".into(),
        "after-0".into(),
        "after-1".into(),
    ];
    snapshot.deferred_reference_warning = Some(2);
    let weak = EdgeFact {
        source: BIG,
        target: 9999,
        site: ReferenceSite::Reserved(7),
        strength: EdgeStrength::Weak,
    };
    snapshot.edges.extend(import_edges([
        weak,
        weak,
        EdgeFact {
            source: 8888,
            target: 9999,
            ..weak
        },
    ]));
    let mut known = snapshot.clone();
    known.edges.retain(|e| e.target != 9999);
    known.deferred_reference_warning = Some(known.metadata.warnings.len());
    deferred.snapshots.push(known);
    let mut first = f.dump.snapshots[0].clone();
    first.metadata.warnings = vec!["later".into()];
    first.deferred_reference_warning = Some(0);
    deferred.snapshots.push(first);
    let mut empty = f.dump.snapshots[0].clone();
    empty.edges.clear();
    empty.metadata.warnings.clear();
    empty.deferred_reference_warning = Some(0);
    deferred.snapshots.push(empty);
    let mut validated = deferred.clone();
    for snapshot in &mut validated.snapshots {
        let slot = snapshot.deferred_reference_warning.take().unwrap();
        // Independent pre-P2 oracle: target existence only, across all policies,
        // keeping raw edge multiplicity and ignoring source membership entirely.
        let count = snapshot
            .edges
            .iter()
            .filter(|edge| {
                !snapshot
                    .objects
                    .iter()
                    .any(|object| object.address == edge.target)
            })
            .count();
        if count != 0 {
            snapshot.metadata.warnings.insert(
                slot,
                format!("{count} references target objects not present in this snapshot"),
            );
        }
    }
    let baseline = f.dir.join("prevalidated.native");
    let first = SnapshotFile::create(&baseline, &f.source, &f.sha, validated, &|| false).unwrap();
    let second =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, deferred, &|| false).unwrap();
    assert_eq!(
        fs::read(&baseline).unwrap(),
        fs::read(&f.destination).unwrap(),
        "runtime pending marker must not change V5 bytes"
    );
    assert_eq!(
        second.snapshot(0).unwrap().metadata().warnings,
        vec![
            "before-0",
            "before-1",
            "4 references target objects not present in this snapshot",
            "after-0",
            "after-1"
        ]
    );
    assert_eq!(
        second.snapshot(1).unwrap().metadata().warnings,
        vec!["before-0", "before-1", "after-0", "after-1"],
        "known target with missing source is not a missing-target warning"
    );
    assert_eq!(
        second.snapshot(2).unwrap().metadata().warnings,
        vec![
            "1 references target objects not present in this snapshot",
            "later"
        ]
    );
    for index in 0..4 {
        assert_eq!(
            first.snapshot(index).unwrap().edge_count(),
            second.snapshot(index).unwrap().edge_count()
        );
        assert_eq!(
            first
                .snapshot(index)
                .unwrap()
                .analysis(true)
                .unwrap()
                .retained_sizes,
            second
                .snapshot(index)
                .unwrap()
                .analysis(true)
                .unwrap()
                .retained_sizes
        );
    }
}
#[test]
fn deferred_warning_invalid_slot_fails_typed_and_cancellation_cleans_up() {
    let f = fixture();
    for slot in [1, usize::MAX] {
        let mut dump = f.dump.clone();
        dump.snapshots[0].deferred_reference_warning = Some(slot);
        assert!(
            matches!(SnapshotFile::create(&f.destination,&f.source,&f.sha,dump,&||false),Err(SnapshotError::Invalid(message))if message.contains("warning index"))
        );
        assert!(!f.destination.exists());
        assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 1);
    }
    let mut dump = f.dump.clone();
    dump.snapshots[0].deferred_reference_warning = Some(0);
    let total = Cell::new(0);
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, dump.clone(), &|| {
            total.set(total.get() + 1);
            false
        })
        .unwrap(),
    );
    fs::remove_file(&f.destination).unwrap();
    for stop in 0..total.get() {
        let calls = Cell::new(0);
        assert!(matches!(
            SnapshotFile::create(&f.destination, &f.source, &f.sha, dump.clone(), &|| {
                let n = calls.get();
                calls.set(n + 1);
                n >= stop
            }),
            Err(SnapshotError::Cancelled)
        ));
        assert!(!f.destination.exists());
        assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 1);
    }
}

fn object_handle_fixture() -> Fixture {
    let mut f = fixture();
    let mut bytes = fs::read(&f.source).unwrap();
    let mut facts = Vec::new();
    for (number, reference, max) in [(i64::MIN, u64::MAX, i64::MAX), (7, 0, -9)] {
        let record = bytes.len() as u64;
        bytes.push(0x21);
        bytes.extend(BIG.to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
        bytes.extend(900u64.to_be_bytes());
        bytes.extend(32u32.to_be_bytes());
        let payload = bytes.len() as u64;
        bytes.extend(number.to_be_bytes());
        bytes.extend(reference.to_be_bytes());
        bytes.extend(max.to_be_bytes());
        bytes.extend(0u64.to_be_bytes());
        facts.push(ObjectFact {
            address: BIG,
            class_address: Some(900),
            record_offset: record,
            payload_offset: payload,
            payload_len: 32,
            array_len: None,
            kind: ObjectKind::Instance,
            primitive_type: None,
            shallow_size: 48,
        });
    }
    let snapshot = &mut f.dump.snapshots[0];
    snapshot.objects.retain(|object| object.address != BIG);
    snapshot.objects.push(facts[0].clone().into());
    snapshot.edges.clear();
    let mut base = snapshot.metadata.classes[&900].clone();
    base.id = 800;
    base.name = "Base".into();
    snapshot.metadata.classes.insert(800, base);
    snapshot.metadata.layouts.insert(
        900,
        vec![
            FieldLayout {
                declaring_class: 900,
                name: "hidden".into(),
                type_tag: 11,
            },
            FieldLayout {
                declaring_class: 800,
                name: "hidden".into(),
                type_tag: 2,
            },
            FieldLayout {
                declaring_class: 900,
                name: "max".into(),
                type_tag: 11,
            },
            FieldLayout {
                declaring_class: 900,
                name: "null".into(),
                type_tag: 2,
            },
        ],
    );
    let mut second = snapshot.clone();
    second.objects.retain(|object| object.address != BIG);
    second.objects.push(facts[1].clone().into());
    second.metadata.layouts.get_mut(&900).unwrap()[0].name = "second-hidden".into();
    f.dump.snapshots.push(second);
    fs::write(&f.source, &bytes).unwrap();
    f.sha = format!("{:x}", Sha256::digest(&bytes));
    f
}
#[test]
fn opaque_object_handles_preserve_exact_fields_pages_and_snapshot_binding() {
    let f = object_handle_fixture();
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    fs::remove_file(&f.source).unwrap();
    // Returned handles borrow the file, not the temporary SnapshotView value.
    let first = file.snapshot(0).unwrap().object_handle(2).unwrap();
    let second = file.snapshot(1).unwrap().object_handle(2).unwrap();
    assert_eq!(first.fact().address, BIG);
    assert_eq!(second.fact().address, BIG);
    assert_ne!(first.fact().record_offset, second.fact().record_offset);
    let values = first.field_values(0, 10).unwrap();
    assert_eq!(
        values
            .iter()
            .map(|f| f.value.value.as_str())
            .collect::<Vec<_>>(),
        vec![
            "-9223372036854775808",
            "18446744073709551615",
            "9223372036854775807",
            "0"
        ]
    );
    assert_eq!(values[0].name, "hidden");
    assert_eq!(values[1].name, "hidden");
    assert_eq!(values[0].declaring_class_id, 900);
    assert_eq!(values[1].declaring_class_id, 800);
    assert_eq!(second.field_values(0, 1).unwrap()[0].name, "second-hidden");
    assert_eq!(
        second
            .field_values(0, 10)
            .unwrap()
            .iter()
            .map(|f| f.value.value.as_str())
            .collect::<Vec<_>>(),
        vec!["7", "0", "-9", "0"]
    );
    for snapshot in 0..2 {
        let view = file.snapshot(snapshot).unwrap();
        let handle = view.object_handle(2).unwrap();
        let all = handle.field_values(0, 10).unwrap();
        for (ordinal, expected) in all.iter().enumerate() {
            assert_eq!(
                serde_json::to_value(handle.field_value(ordinal as u64).unwrap()).unwrap(),
                serde_json::to_value(Some(&expected.value)).unwrap()
            );
            assert_eq!(
                handle
                    .field_scalar(ordinal as u64)
                    .unwrap()
                    .unwrap()
                    .into_heap_value(),
                expected.value
            );
        }
        assert!(handle.field_scalar(all.len() as u64).unwrap().is_none());
        assert!(handle.field_scalar(all.len() as u64 + 1).is_err());
        assert!(handle.field_value(all.len() as u64).unwrap().is_none());
        assert!(handle.field_value(all.len() as u64 + 1).is_err());
        for (start, limit) in [(0, 0), (0, 1), (1, 2), (4, 5)] {
            assert_eq!(
                serde_json::to_value(handle.field_values(start, limit).unwrap()).unwrap(),
                serde_json::to_value(view.field_values(2, start, limit).unwrap()).unwrap()
            );
        }
        assert_eq!(
            handle.field_values(5, 1).unwrap_err().to_string(),
            view.field_values(2, 5, 1).unwrap_err().to_string()
        );
        assert_eq!(
            handle.field_values(0, 65537).unwrap_err().to_string(),
            view.field_values(2, 0, 65537).unwrap_err().to_string()
        );
        assert!(view.object_handle(u32::MAX).is_err());
        assert!(
            view.object_handle(0)
                .unwrap()
                .field_values(0, 1)
                .unwrap()
                .is_empty()
        );
        assert!(view.array_values(2, 0, 1).is_err());
    }
}
#[test]
fn object_handles_keep_raw_tag_address_class_length_bounds_and_type_guards() {
    let f = object_handle_fixture();
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap(),
    );
    let original = fs::read(&f.destination).unwrap();
    let fact = &f.dump.snapshots[0]
        .objects
        .iter()
        .find(|object| object.address == BIG)
        .unwrap();
    let raw = 64 + fact.record_offset as usize;
    let compare_errors = || {
        let file = SnapshotFile::open(&f.destination).unwrap();
        let view = file.snapshot(0).unwrap();
        let handle = view.object_handle(2).unwrap();
        assert!(handle.field_value(0).is_err());
        assert!(handle.field_scalar(0).is_err());
        assert_eq!(
            handle.field_values(0, 10).unwrap_err().to_string(),
            view.field_values(2, 0, 10).unwrap_err().to_string()
        );
    };
    for (at, value) in [
        (raw, 0x22),
        (raw + 1, 0),
        (raw + 13, 0xff),
        (raw + 21, 0xff),
    ] {
        let mut bytes = original.clone();
        bytes[at] = value;
        fs::write(&f.destination, bytes).unwrap();
        compare_errors();
    }
    // Forge matching oversized raw + index lengths before compression.
    let mut oversized = f.dump.clone();
    let index = oversized.snapshots[0]
        .objects
        .iter_mut()
        .find(|o| o.address == BIG)
        .unwrap();
    index.payload_len = 1_000_000;
    let mut source = fs::read(&f.source).unwrap();
    let at = fact.record_offset as usize + 21;
    source[at..at + 4].copy_from_slice(&1_000_000u32.to_be_bytes());
    source.resize(source.len() + 1_000_000, 0);
    fs::write(&f.source, &source).unwrap();
    fs::remove_file(&f.destination).unwrap();
    let sha = format!("{:x}", Sha256::digest(&source));
    drop(SnapshotFile::create(&f.destination, &f.source, &sha, oversized, &|| false).unwrap());
    // Shorten only the embedded source bounds, keeping compressed data intact.
    let mut truncated = fs::read(&f.destination).unwrap();
    truncated[40..48].copy_from_slice(&original[40..48]);
    fs::write(&f.destination, truncated).unwrap();
    let raw_size = u64::from_le_bytes(original[40..48].try_into().unwrap());
    mutate_directory(&f.destination, |toc| {
        toc["raw"]["count"] = serde_json::json!(raw_size);
        toc["metadata"]["source_size"] = serde_json::json!(raw_size);
    });
    compare_errors();
    fs::write(&f.destination, &original).unwrap();
    mutate_directory(&f.destination, |toc| {
        toc["snapshots"][0]["metadata"]["layouts"]["900"][0]["type_tag"] = serde_json::json!(4)
    });
    compare_errors();
    fs::write(&f.destination, &original[..original.len() - 1]).unwrap();
    assert!(SnapshotFile::open(&f.destination).is_err());
}

#[test]
fn projected_analysis_rows_match_graph_and_allow_nested_reads() {
    let f = fixture();
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    let expected =
        heap_analyzer::analyze_dense(&view.graph_with_control(false, &|| false).unwrap(), &|| {
            false
        })
        .unwrap();
    let mut visited = 0;
    view.visit_analysis(&|| false, |id, parent, retained| {
        assert_eq!(visited, id as usize);
        assert_eq!(parent, expected.immediate_dominators[visited]);
        assert_eq!(retained, expected.retained_sizes[visited]);
        assert_eq!(view.analysis_row(id).unwrap(), (parent, retained));
        visited += 1;
    })
    .unwrap();
    assert_eq!(visited, view.object_count());
    assert!(view.analysis_row(visited as u32).is_err());
    assert!(matches!(
        view.visit_analysis(&|| true, |_, _, _| panic!("cancelled")),
        Err(SnapshotError::Cancelled)
    ));
}

#[test]
fn corrupted_record_blocks_fail_on_access_and_bad_offsets_fail_on_open() {
    let f = fixture();
    drop(
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap(),
    );
    let original = fs::read(&f.destination).unwrap();
    let offset = u64::from_le_bytes(original[16..24].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(original[24..32].try_into().unwrap()) as usize;
    let toc: serde_json::Value = serde_json::from_slice(&original[offset..offset + size]).unwrap();
    for section in ["objects", "edges"] {
        let start = toc["snapshots"][0][section]["offset"].as_u64().unwrap() as usize;
        let mut corrupted = original.clone();
        corrupted[start + 8] ^= 1;
        fs::write(&f.destination, &corrupted).unwrap();
        let file = SnapshotFile::open(&f.destination).unwrap();
        let view = file.snapshot(0).unwrap();
        assert_eq!(view.object(0).is_err(), section == "objects");
        assert_eq!(view.edges(0, 1).is_err(), section == "edges");
        drop(file);
        fs::write(&f.destination, &original).unwrap();
        mutate_directory(&f.destination, |toc| {
            toc["snapshots"][0][section]["ends"][0] = serde_json::json!(u64::MAX)
        });
        assert!(SnapshotFile::open(&f.destination).is_err());
    }
}

#[test]
fn source_runs_and_inline_incoming_match_raw_scan_and_reject_bad_pointers() {
    let mut f = fixture();
    let edges: Vec<_> = (0..2050)
        .map(|i| EdgeFact {
            source: match i {
                0..=2046 => BIG,
                2047 => 9999,
                _ => 20,
            },
            target: match i {
                0 => 30,
                2047 => BIG,
                2048 => 9999,
                _ => 20,
            },
            site: ReferenceSite::ArrayElement(i),
            strength: if i % 3 == 0 {
                EdgeStrength::Weak
            } else {
                EdgeStrength::Strong
            },
        })
        .collect();
    f.dump.snapshots[0].edges = import_edges(edges.iter().copied());
    let file =
        SnapshotFile::create(&f.destination, &f.source, &f.sha, f.dump.clone(), &|| false).unwrap();
    let view = file.snapshot(0).unwrap();
    for address in [20, 30, BIG] {
        let id = view.find_object(address).unwrap().unwrap();
        for incoming in [false, true] {
            for weak in [false, true] {
                let expected: Vec<_> = edges
                    .iter()
                    .copied()
                    .filter(|edge| {
                        let endpoint = if incoming { edge.target } else { edge.source };
                        endpoint == address && (weak || edge.strength == EdgeStrength::Strong)
                    })
                    .collect();
                assert_eq!(
                    view.reference_count(id, incoming, weak).unwrap(),
                    expected.len() as u64
                );
                for start in [0, 1, 63, 2045, expected.len()] {
                    let page: Vec<_> = expected.iter().skip(start).take(5).copied().collect();
                    assert_eq!(
                        view.references(id, incoming, start as u64, 5, weak)
                            .unwrap(),
                        page
                    );
                }
            }
        }
    }
    drop(file);
    let bytes = fs::read(&f.destination).unwrap();
    let offset = u64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
    let toc: serde_json::Value = serde_json::from_slice(&bytes[offset..bytes.len() - 64]).unwrap();
    let dir = &toc["snapshots"][0];
    assert_eq!(dir["out_runs"], true);
    assert_eq!(dir["in_inline"], true);
    assert_eq!(dir["out_edges"]["count"], 33);
    assert_eq!(dir["in_edges"]["count"], 2048);
    for (section, id, incoming) in [("out_edges", 2, false), ("in_edges", 0, true)] {
        let mut corrupt = bytes.clone();
        let at = dir[section]["offset"].as_u64().unwrap() as usize;
        corrupt[at..at + 4].fill(0);
        fs::write(&f.destination, corrupt).unwrap();
        let file = SnapshotFile::open(&f.destination).unwrap();
        assert!(
            file.snapshot(0)
                .unwrap()
                .reference_count(id, incoming, true)
                .is_err()
        );
    }
    fs::write(&f.destination, bytes).unwrap();
    mutate_directory(&f.destination, |toc| {
        toc["snapshots"][0]["out_edges"]["count"] = 32.into()
    });
    assert!(SnapshotFile::open(&f.destination).is_err());
}
