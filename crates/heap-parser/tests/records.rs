#![expect(
    clippy::unwrap_used,
    reason = "test fixtures fail immediately on setup or assertion errors"
)]
use heap_parser::{ParseError, parse_file, parse_file_with_control, read_array_elements};
use std::fs;
use tempfile::NamedTempFile;

struct Fixture {
    data: Vec<u8>,
    width: u32,
}
impl Fixture {
    fn new(width: u32) -> Self {
        let mut data = b"JAVA PROFILE 1.0.2\0".to_vec();
        data.extend(width.to_be_bytes());
        data.extend(123u64.to_be_bytes());
        Self { data, width }
    }
    fn id(&self, id: u64) -> Vec<u8> {
        if self.width == 4 {
            (id as u32).to_be_bytes().to_vec()
        } else {
            id.to_be_bytes().to_vec()
        }
    }
    fn record(&mut self, tag: u8, payload: &[u8]) {
        self.data.push(tag);
        self.data.extend(0u32.to_be_bytes());
        self.data.extend((payload.len() as u32).to_be_bytes());
        self.data.extend(payload);
    }
    fn string(&mut self, id: u64, value: &str) {
        let mut p = self.id(id);
        p.extend(value.as_bytes());
        self.record(1, &p);
    }
    fn class(
        &mut self,
        id: u64,
        name: &str,
        super_id: u64,
        fields: &[(u64, u8)],
        statics: &[(u64, u8, Vec<u8>)],
    ) -> Vec<u8> {
        self.string(10000 + id, name);
        let mut load = (id as u32).to_be_bytes().to_vec();
        load.extend(self.id(id));
        load.extend(0u32.to_be_bytes());
        load.extend(self.id(10000 + id));
        self.record(2, &load);
        let mut p = vec![0x20];
        p.extend(self.id(id));
        p.extend(0u32.to_be_bytes());
        p.extend(self.id(super_id));
        for _ in 0..5 {
            p.extend(self.id(0));
        }
        p.extend(32u32.to_be_bytes());
        p.extend(0u16.to_be_bytes());
        p.extend((statics.len() as u16).to_be_bytes());
        for (name, tag, value) in statics {
            p.extend(self.id(*name));
            p.push(*tag);
            p.extend(value);
        }
        p.extend((fields.len() as u16).to_be_bytes());
        for (name, tag) in fields {
            p.extend(self.id(*name));
            p.push(*tag);
        }
        p
    }
    fn instance(&self, id: u64, class_id: u64, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![0x21];
        p.extend(self.id(id));
        p.extend(0u32.to_be_bytes());
        p.extend(self.id(class_id));
        p.extend((payload.len() as u32).to_be_bytes());
        p.extend(payload);
        p
    }
    fn object_array(&self, id: u64, class_id: u64, ids: &[u64]) -> Vec<u8> {
        let mut p = vec![0x22];
        p.extend(self.id(id));
        p.extend(0u32.to_be_bytes());
        p.extend((ids.len() as u32).to_be_bytes());
        p.extend(self.id(class_id));
        for id in ids {
            p.extend(self.id(*id));
        }
        p
    }
    fn primitive_array(&self, id: u64, tag: u8, count: u32, bytes: &[u8]) -> Vec<u8> {
        let mut p = vec![0x23];
        p.extend(self.id(id));
        p.extend(0u32.to_be_bytes());
        p.extend(count.to_be_bytes());
        p.push(tag);
        p.extend(bytes);
        p
    }
    fn root(&self, tag: u8, id: u64) -> Vec<u8> {
        let mut p = vec![tag];
        p.extend(self.id(id));
        match tag {
            1 => p.extend(self.id(999)),
            2 | 3 | 8 | 0x8e => {
                p.extend(7u32.to_be_bytes());
                p.extend(9u32.to_be_bytes());
            }
            4 | 6 => p.extend(7u32.to_be_bytes()),
            _ => {}
        }
        p
    }
    fn write(&self) -> NamedTempFile {
        let file = NamedTempFile::new().unwrap();
        fs::write(file.path(), &self.data).unwrap();
        file
    }
}
fn populated(width: u32) -> Fixture {
    let mut f = Fixture::new(width);
    f.string(101, "hidden");
    f.string(102, "long_value");
    f.string(103, "ROOT");
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.class(20, "example/Base", 10, &[(101, 10)], &[]));
    heap.extend(f.class(
        30,
        "example/Child",
        20,
        &[(101, 2), (102, 11)],
        &[(103, 2, f.id(1000))],
    ));
    heap.extend(f.class(40, "[Ljava/lang/Object;", 10, &[], &[]));
    heap.extend(f.instance(1001, 10, &[]));
    let mut values = f.id(1001);
    values.extend(i64::MIN.to_be_bytes());
    values.extend(42i32.to_be_bytes());
    heap.extend(f.instance(1000, 30, &values));
    heap.extend(f.object_array(2000, 40, &[1001, 0, 1001]));
    heap.extend(f.primitive_array(3000, 8, 4, &[128, 255, 0, 127]));
    heap.extend(f.root(5, 30));
    f.record(0x0c, &heap);
    f
}

#[test]
fn four_and_eight_byte_ids_inheritance_static_fields_and_parallel_array_edges() {
    for width in [4, 8] {
        let f = populated(width);
        let file = f.write();
        let dump = parse_file(file.path()).unwrap();
        let s = &dump.snapshots[0];
        assert_eq!(dump.header.id_size, width);
        let child = &s.objects[&1000];
        assert_eq!(
            child
                .fields
                .iter()
                .map(|v| (
                    v.declaring_class_id,
                    v.name.as_str(),
                    v.value.value.as_str()
                ))
                .collect::<Vec<_>>(),
            vec![
                (30, "hidden", "1001"),
                (30, "long_value", "-9223372036854775808"),
                (20, "hidden", "42")
            ]
        );
        assert_eq!(s.classes[&30].name, "example.Child");
        assert!(
            s.references
                .iter()
                .any(|r| r.source == 30 && r.target == 1000 && r.label == "example.Child.ROOT")
        );
        let edges: Vec<_> = s
            .references
            .iter()
            .filter(|r| r.source == 2000 && r.target == 1001)
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(edges, vec!["[0]", "[2]"]);
        let page =
            read_array_elements(file.path(), &dump.header, &s.objects[&2000], 0, 100).unwrap();
        assert_eq!(
            page.iter().map(|v| v.value.as_str()).collect::<Vec<_>>(),
            vec!["1001", "0", "1001"]
        );
        let page = read_array_elements(file.path(), &dump.header, &s.objects[&3000], 1, 2).unwrap();
        assert_eq!(
            page.iter().map(|v| v.value.as_str()).collect::<Vec<_>>(),
            vec!["-1", "0"]
        );
        assert!(read_array_elements(file.path(), &dump.header, &s.objects[&3000], 5, 1).is_err());
    }
}

#[test]
fn all_primitive_types_preserve_signed_values_nan_infinity_and_null_slots() {
    let mut f = Fixture::new(8);
    let mut heap = Vec::new();
    let arrays: Vec<(u8, Vec<u8>, Vec<&str>)> = vec![
        (4, vec![0, 1], vec!["false", "true"]),
        (
            5,
            [0u16.to_be_bytes(), 0x4e2du16.to_be_bytes()].concat(),
            vec!["0", "20013"],
        ),
        (
            6,
            [
                f32::NAN.to_bits().to_be_bytes(),
                f32::INFINITY.to_bits().to_be_bytes(),
            ]
            .concat(),
            vec!["NaN", "inf"],
        ),
        (
            7,
            [
                f64::NEG_INFINITY.to_bits().to_be_bytes(),
                (-0.0f64).to_bits().to_be_bytes(),
            ]
            .concat(),
            vec!["-inf", "-0"],
        ),
        (8, vec![128, 127], vec!["-128", "127"]),
        (
            9,
            [i16::MIN.to_be_bytes(), i16::MAX.to_be_bytes()].concat(),
            vec!["-32768", "32767"],
        ),
        (
            10,
            [i32::MIN.to_be_bytes(), i32::MAX.to_be_bytes()].concat(),
            vec!["-2147483648", "2147483647"],
        ),
        (
            11,
            [i64::MIN.to_be_bytes(), i64::MAX.to_be_bytes()].concat(),
            vec!["-9223372036854775808", "9223372036854775807"],
        ),
    ];
    for (i, (tag, bytes, _)) in arrays.iter().enumerate() {
        heap.extend(f.primitive_array(u64::MAX - i as u64, *tag, 2, bytes));
    }
    f.record(0x0c, &heap);
    let file = f.write();
    let dump = parse_file(file.path()).unwrap();
    for (i, (_, _, expected)) in arrays.iter().enumerate() {
        let values = read_array_elements(
            file.path(),
            &dump.header,
            &dump.snapshots[0].objects[&(u64::MAX - i as u64)],
            0,
            20,
        )
        .unwrap();
        assert_eq!(
            values.iter().map(|v| v.value.as_str()).collect::<Vec<_>>(),
            *expected
        );
    }
}

#[test]
fn all_standard_and_supported_android_roots_keep_context_and_duplicates() {
    let mut f = Fixture::new(8);
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.instance(99, 10, &[]));
    for tag in [
        0xff, 1, 2, 3, 4, 5, 6, 7, 8, 0x89, 0x8a, 0x8b, 0x8c, 0x8d, 0x8e, 0x90,
    ] {
        heap.extend(f.root(tag, 99));
    }
    f.record(0xc, &heap);
    let file = f.write();
    let dump = parse_file(file.path()).unwrap();
    let roots = &dump.snapshots[0].roots;
    assert_eq!(roots.len(), 16);
    assert_eq!(roots[2].thread_serial, Some(7));
    assert_eq!(roots[2].frame_number, Some(9));
    assert_eq!(roots[15].kind, "unreachable");
}

#[test]
fn segmented_and_multiple_snapshots_do_not_merge_objects() {
    let mut f = Fixture::new(4);
    let classes = f.class(10, "java/lang/Object", 0, &[], &[]);
    f.record(0x1c, &classes);
    f.record(0x1c, &f.instance(99, 10, &[]));
    f.record(0x2c, &[]);
    let mut second = classes;
    second.extend(f.instance(100, 10, &[]));
    f.record(0x0c, &second);
    let file = f.write();
    let dump = parse_file(file.path()).unwrap();
    assert_eq!(dump.snapshots.len(), 2);
    assert!(dump.snapshots[0].objects.contains_key(&99));
    assert!(!dump.snapshots[1].objects.contains_key(&99));
    assert!(dump.snapshots[1].objects.contains_key(&100));
}

#[test]
fn record_headers_and_payload_truncations_return_errors_without_panics() {
    let f = populated(8);
    let file = NamedTempFile::new().unwrap();
    for end in 0..f.data.len() {
        fs::write(file.path(), &f.data[..end]).unwrap();
        assert!(parse_file(file.path()).is_err(), "prefix {end}");
    }
}

#[test]
fn invalid_identifier_width_unknown_heap_tag_and_unterminated_segments_fail() {
    let mut bad = Fixture::new(3);
    bad.record(0xc, &[]);
    assert!(parse_file(bad.write().path()).is_err());
    let mut bad = Fixture::new(4);
    bad.record(0xc, &[0x42]);
    assert!(matches!(
        parse_file(bad.write().path()),
        Err(ParseError::UnsupportedHeapTag { tag: 0x42, .. })
    ));
    let mut bad = Fixture::new(4);
    bad.record(0x1c, &[]);
    assert!(parse_file(bad.write().path()).is_err());
    let mut bad = Fixture::new(4);
    bad.record(0x2c, &[]);
    assert!(parse_file(bad.write().path()).is_err());
}

#[test]
fn reference_referent_is_weak_but_same_named_application_field_is_strong() {
    let mut f = Fixture::new(8);
    f.string(100, "referent");
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.class(20, "java/lang/ref/Reference", 10, &[(100, 2)], &[]));
    heap.extend(f.class(30, "java/lang/ref/WeakReference", 20, &[], &[]));
    heap.extend(f.class(40, "example/Holder", 10, &[(100, 2)], &[]));
    heap.extend(f.instance(99, 10, &[]));
    heap.extend(f.instance(1000, 30, &f.id(99)));
    heap.extend(f.instance(1001, 40, &f.id(99)));
    f.record(0xc, &heap);
    let file = f.write();
    let dump = parse_file(file.path()).unwrap();
    let refs = &dump.snapshots[0].references;
    assert_eq!(
        refs.iter()
            .find(|r| r.source == 1000 && r.target == 99)
            .unwrap()
            .strength,
        "weak"
    );
    assert_eq!(
        refs.iter()
            .find(|r| r.source == 1001 && r.target == 99)
            .unwrap()
            .strength,
        "strong"
    );
}

#[test]
fn cancellation_is_typed_and_array_reader_checks_record_identity() {
    let f = populated(8);
    let file = f.write();
    assert!(matches!(
        parse_file_with_control(file.path(), &|| true),
        Err(ParseError::Cancelled)
    ));
    let dump = parse_file(file.path()).unwrap();
    let mut array = dump.snapshots[0].objects[&3000].clone();
    array.id = 999;
    assert!(read_array_elements(file.path(), &dump.header, &array, 0, 1).is_err());
}

#[test]
fn bad_inheritance_and_instance_lengths_are_rejected() {
    let mut f = Fixture::new(4);
    let mut heap = f.class(10, "example/Cycle", 10, &[], &[]);
    heap.extend(f.instance(99, 10, &[]));
    f.record(0xc, &heap);
    assert!(parse_file(f.write().path()).is_err());
    let mut f = populated(8);
    f.data.truncate(f.data.len() - 1);
    assert!(parse_file(f.write().path()).is_err());
}

#[test]
fn modified_utf8_names_preserve_null_and_supplementary_characters() {
    let mut f = Fixture::new(8);
    let mut p = f.id(101);
    p.extend([0x61, 0xc0, 0x80, 0xed, 0xa0, 0xbe, 0xed, 0xb6, 0x80]);
    f.record(1, &p);
    let mut heap = f.class(10, "example/Node", 0, &[(101, 10)], &[]);
    heap.extend(f.instance(99, 10, &42u32.to_be_bytes()));
    f.record(0xc, &heap);
    let dump = parse_file(f.write().path()).unwrap();
    assert_eq!(dump.snapshots[0].objects[&99].fields[0].name, "a\0🦀");
}

#[test]
fn compact_accepts_unused_mutf8_constants_with_unpaired_java_code_units() {
    use heap_parser::compact::{
        scan_file_for_native_storage_with_control, scan_native_window_with_control,
    };
    for width in [4, 8] {
        let mut fixture = populated(width);
        let original = fixture.write();
        let expected =
            scan_file_for_native_storage_with_control(original.path(), &|| false).unwrap();
        let mut table = Vec::new();
        // A generated charset-style table, not copied from any user's dump.
        for unit in 0xd000u16..=0xdfff {
            table.extend([
                0xe0 | ((unit >> 12) as u8),
                0x80 | (((unit >> 6) & 0x3f) as u8),
                0x80 | ((unit & 0x3f) as u8),
            ]);
        }
        for (index, bytes) in [&[0xed, 0xa0, 0x80][..], &[0xed, 0xb0, 0x80][..], &table]
            .iter()
            .enumerate()
        {
            let mut payload = fixture.id(0xffff_0000 + index as u64);
            payload.extend_from_slice(bytes);
            fixture.record(1, &payload);
        }
        let file = fixture.write();
        for workers in [1, 4] {
            let actual = scan_native_window_with_control(
                file.path(),
                0,
                fixture.data.len() as u64,
                workers,
                &|| false,
            )
            .unwrap();
            assert_compact_equal(actual, &expected);
        }
    }
}

#[test]
fn compact_still_rejects_malformed_unused_mutf8_and_unrepresentable_names() {
    for bytes in [
        &[0xed, 0xa0][..],
        &[0xed, 0x20, 0x80][..],
        &[0xc1, 0x81][..],
        &[0x80][..],
    ] {
        let mut fixture = populated(8);
        let offset = fixture.data.len() as u64;
        let mut payload = fixture.id(0xffff_0000);
        payload.extend_from_slice(bytes);
        fixture.record(1, &payload);
        assert!(
            matches!(heap_parser::compact::scan_file_with_control(fixture.write().path(), &|| false), Err(ParseError::Invalid { offset: actual, .. }) if actual == offset)
        );
    }
    // Names still require exact Unicode text: do not silently replace a lone
    // surrogate by U+FFFD or make two different field names compare equal.
    let mut fixture = Fixture::new(8);
    let mut payload = fixture.id(101);
    payload.extend([0xed, 0xa0, 0x80]);
    fixture.record(1, &payload);
    let mut heap = fixture.class(10, "example/Node", 0, &[(101, 10)], &[]);
    heap.extend(fixture.instance(99, 10, &42u32.to_be_bytes()));
    fixture.record(0x0c, &heap);
    assert!(
        matches!(heap_parser::compact::scan_file_with_control(fixture.write().path(), &|| false), Err(ParseError::Invalid { message, .. }) if message == "invalid UTF16 surrogate metadata")
    );
}

#[test]
fn stack_frames_traces_threads_and_ended_threads_are_retained() {
    let mut f = Fixture::new(4);
    for (id, s) in [
        (101, "run"),
        (102, "()V"),
        (103, "Thread.java"),
        (104, "worker-中文"),
    ] {
        f.string(id, s);
    }
    let mut p = f.id(55);
    for id in [101, 102, 103] {
        p.extend(f.id(id));
    }
    p.extend(1u32.to_be_bytes());
    p.extend((-3i32).to_be_bytes());
    f.record(4, &p);
    let mut p = 9u32.to_be_bytes().to_vec();
    p.extend(7u32.to_be_bytes());
    p.extend(1u32.to_be_bytes());
    p.extend(f.id(55));
    f.record(5, &p);
    let mut p = 7u32.to_be_bytes().to_vec();
    p.extend(f.id(99));
    p.extend(9u32.to_be_bytes());
    p.extend(f.id(104));
    p.extend(f.id(0));
    p.extend(f.id(0));
    f.record(0xa, &p);
    f.record(0xb, &7u32.to_be_bytes());
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.instance(99, 10, &[]));
    heap.extend(f.root(8, 99));
    f.record(0xc, &heap);
    let dump = parse_file(f.write().path()).unwrap();
    let s = &dump.snapshots[0];
    assert_eq!(s.frames[&55].line_number, -3);
    assert_eq!(s.stack_traces[&9], vec![55]);
    assert_eq!(s.threads[&7].name, "worker-中文");
}

#[test]
fn newer_hprof_header_variants_and_unknown_framed_records_are_safe() {
    for version in ["1.0.1", "1.0.2", "1.0.3"] {
        let mut f = populated(4);
        f.data[13..18].copy_from_slice(version.as_bytes());
        f.record(0x77, &[1, 2, 3]);
        let dump = parse_file(f.write().path()).unwrap();
        assert!(
            dump.snapshots[0]
                .warnings
                .iter()
                .any(|w| w.contains("0x77"))
        );
    }
}

#[test]
fn empty_arrays_and_oversized_payload_counts_are_checked_without_allocating_payloads() {
    let mut f = Fixture::new(8);
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.class(40, "[Ljava/lang/Object;", 10, &[], &[]));
    heap.extend(f.object_array(1000, 40, &[]));
    heap.extend(f.primitive_array(1001, 8, 0, &[]));
    f.record(0xc, &heap);
    let file = f.write();
    let dump = parse_file(file.path()).unwrap();
    for id in [1000, 1001] {
        assert!(
            read_array_elements(
                file.path(),
                &dump.header,
                &dump.snapshots[0].objects[&id],
                0,
                usize::MAX
            )
            .unwrap()
            .is_empty()
        );
    }
    let mut bad = Fixture::new(8);
    bad.record(0xc, &bad.primitive_array(99, 11, u32::MAX, &[]));
    assert!(parse_file(bad.write().path()).is_err());
}

#[test]
fn constant_pool_signers_protection_loader_and_reserved_class_references_are_retained() {
    let mut f = Fixture::new(8);
    let mut class = f.class(10, "example/Node", 0, &[], &[]);
    // Class header IDs: class ID, superclass, loader, signers, domain, reserved1, reserved2.
    for index in 1..6 {
        let offset = 1 + 8 + 4 + index * 8;
        class[offset..offset + 8].copy_from_slice(&99u64.to_be_bytes());
    }
    let cp_count_offset = 1 + 7 * 8 + 8;
    class[cp_count_offset..cp_count_offset + 2].copy_from_slice(&1u16.to_be_bytes());
    let mut constant = 7u16.to_be_bytes().to_vec();
    constant.push(2);
    constant.extend(f.id(99));
    class.splice(cp_count_offset + 2..cp_count_offset + 2, constant);
    class.extend(f.instance(99, 10, &[]));
    f.record(0xc, &class);
    let dump = parse_file(f.write().path()).unwrap();
    let labels: Vec<_> = dump.snapshots[0]
        .references
        .iter()
        .filter(|r| r.source == 10 && r.target == 99)
        .map(|r| r.label.as_str())
        .collect();
    for label in [
        "<class_loader>",
        "<signers>",
        "<protectionDomain>",
        "<reserved1>",
        "<reserved2>",
        "<constant_pool[7]>",
    ] {
        assert!(labels.contains(&label), "missing {label}: {labels:?}");
    }
}

#[test]
fn string_previews_handle_legacy_char_latin1_and_utf16_only_with_known_byte_order() {
    for mode in ["char", "latin1", "utf16-known", "utf16-unknown"] {
        let mut f = Fixture::new(8);
        for (id, name) in [
            (101, "value"),
            (102, "coder"),
            (103, "offset"),
            (104, "count"),
            (105, "HI_BYTE_SHIFT"),
        ] {
            f.string(id, name);
        }
        let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
        let mut fields = vec![(101, 2)];
        if mode == "char" {
            fields.extend([(103, 10), (104, 10)]);
        } else {
            fields.push((102, 8));
        }
        heap.extend(f.class(20, "java/lang/String", 10, &fields, &[]));
        if mode == "utf16-known" {
            heap.extend(f.class(
                30,
                "java/lang/StringUTF16",
                10,
                &[],
                &[(105, 10, 0i32.to_be_bytes().to_vec())],
            ));
        }
        let mut payload = f.id(1001);
        if mode == "char" {
            payload.extend(1i32.to_be_bytes());
            payload.extend(2i32.to_be_bytes());
            let chars: Vec<_> = "x中文y".encode_utf16().flat_map(u16::to_be_bytes).collect();
            heap.extend(f.primitive_array(1001, 5, 4, &chars));
        } else if mode == "latin1" {
            payload.push(0);
            heap.extend(f.primitive_array(1001, 8, 2, &[65, 233]));
        } else {
            payload.push(1);
            let bytes: Vec<_> = "中文🦀".encode_utf16().flat_map(u16::to_le_bytes).collect();
            heap.extend(f.primitive_array(1001, 8, bytes.len() as u32, &bytes));
        }
        heap.extend(f.instance(1000, 20, &payload));
        f.record(0xc, &heap);
        let dump = parse_file(f.write().path()).unwrap();
        let expected = match mode {
            "char" => Some("中文"),
            "latin1" => Some("Aé"),
            "utf16-known" => Some("中文🦀"),
            _ => None,
        };
        assert_eq!(
            dump.snapshots[0].objects[&1000].display.as_deref(),
            expected,
            "mode {mode}"
        );
    }
}

#[test]
fn thread_names_are_resolved_from_thread_fields_when_start_thread_record_is_absent() {
    let mut f = Fixture::new(8);
    f.string(101, "value");
    f.string(102, "coder");
    f.string(103, "name");
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.class(20, "java/lang/String", 10, &[(101, 2), (102, 8)], &[]));
    heap.extend(f.class(30, "java/lang/Thread", 10, &[(103, 2)], &[]));
    heap.extend(f.primitive_array(1001, 8, 6, b"worker"));
    let mut string = f.id(1001);
    string.push(0);
    heap.extend(f.instance(1000, 20, &string));
    heap.extend(f.instance(1002, 30, &f.id(1000)));
    heap.extend(f.root(8, 1002));
    f.record(0xc, &heap);
    let dump = parse_file(f.write().path()).unwrap();
    assert_eq!(dump.snapshots[0].threads[&7].name, "worker");
}

fn compact_label(
    edge: &heap_model::compact::EdgeFact,
    snapshot: &heap_model::compact::CompactSnapshot,
) -> String {
    use heap_model::compact::ReferenceSite;
    match edge.site {
        ReferenceSite::InstanceField(slot) => {
            let object = snapshot
                .objects
                .iter()
                .find(|o| o.address == edge.source)
                .unwrap();
            let field = &snapshot.metadata.layouts[&object.class_address().unwrap()][slot as usize];
            format!(
                "{}.{}",
                snapshot.metadata.classes[&field.declaring_class].name, field.name
            )
        }
        ReferenceSite::StaticField(slot) => {
            let class = &snapshot.metadata.classes[&edge.source];
            format!("{}.{}", class.name, class.static_fields[slot as usize].name)
        }
        ReferenceSite::ArrayElement(slot) => format!("[{slot}]"),
        ReferenceSite::Class => "<class>".into(),
        ReferenceSite::Superclass => "<super>".into(),
        ReferenceSite::ClassLoader => "<class_loader>".into(),
        ReferenceSite::Signers => "<signers>".into(),
        ReferenceSite::ProtectionDomain => "<protectionDomain>".into(),
        ReferenceSite::ConstantPool(slot) => format!("<constant_pool[{slot}]>"),
        ReferenceSite::Reserved(slot) => format!("<reserved{}>", slot + 1),
    }
}

#[test]
fn compact_facts_and_typed_lazy_pages_match_legacy_without_source_path() {
    use heap_model::compact::{EdgeStrength, ObjectKind};
    for width in [4, 8] {
        let f = populated(width);
        let file = f.write();
        let legacy = parse_file(file.path()).unwrap();
        let compact = heap_parser::compact::scan_file_with_control(file.path(), &|| false).unwrap();
        assert_eq!(compact.snapshots.len(), legacy.snapshots.len());
        let snapshot = &compact.snapshots[0];
        let oracle = &legacy.snapshots[0];
        assert_eq!(snapshot.objects.len(), oracle.objects.len());
        assert_eq!(snapshot.metadata.layouts.len(), 4);
        let mut expected: Vec<_> = oracle
            .references
            .iter()
            .map(|r| (r.source, r.target, r.label.clone(), r.strength.clone()))
            .collect();
        let mut actual: Vec<_> = snapshot
            .edges
            .iter()
            .map(|r| {
                (
                    r.source,
                    r.target,
                    compact_label(&r.to_fact(), snapshot),
                    if r.strength == EdgeStrength::Strong {
                        "strong".to_owned()
                    } else {
                        "weak".to_owned()
                    },
                )
            })
            .collect();
        expected.sort();
        actual.sort();
        assert_eq!(actual, expected);
        assert_eq!(
            serde_json::to_value(&snapshot.metadata.roots).unwrap(),
            serde_json::to_value(&oracle.roots).unwrap()
        );
        let bytes = fs::read(file.path()).unwrap();
        file.close().unwrap();
        let mut source = std::io::Cursor::new(bytes);
        for fact in &snapshot.objects {
            let fact = &fact.to_fact();
            let old = &oracle.objects[&fact.address];
            assert_eq!(fact.record_offset, old.file_offset);
            assert_eq!(fact.shallow_size, old.shallow_size);
            match fact.kind {
                ObjectKind::Instance | ObjectKind::Class => {
                    let fields = heap_parser::compact::read_fields(
                        &mut source,
                        &compact.header,
                        &snapshot.metadata,
                        fact,
                        0,
                        1000,
                    )
                    .unwrap();
                    assert_eq!(
                        serde_json::to_value(&fields).unwrap(),
                        serde_json::to_value(&old.fields).unwrap()
                    );
                }
                ObjectKind::ObjectArray | ObjectKind::PrimitiveArray => {
                    let values = heap_parser::compact::read_array(
                        &mut source,
                        &compact.header,
                        fact,
                        0,
                        1000,
                    )
                    .unwrap();
                    if fact.address == 2000 {
                        assert_eq!(
                            values.iter().map(|v| v.value.as_str()).collect::<Vec<_>>(),
                            vec!["1001", "0", "1001"]
                        );
                    }
                    if fact.address == 3000 {
                        assert_eq!(
                            values.iter().map(|v| v.value.as_str()).collect::<Vec<_>>(),
                            vec!["-128", "-1", "0", "127"]
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn compact_missing_metaclass_does_not_classify_class_objects_as_their_own_instances() {
    use heap_model::compact::ObjectKind;
    let mut f = Fixture::new(8);
    let mut heap = f.class(10, "example/Node", 0, &[], &[]);
    heap.extend(f.instance(99, 10, &[]));
    f.record(0xc, &heap);
    let compact =
        heap_parser::compact::scan_file_with_control(f.write().path(), &|| false).unwrap();
    let s = &compact.snapshots[0];
    assert_eq!(
        s.objects.iter().find(|o| o.address == 10).unwrap().kind,
        ObjectKind::Class
    );
    assert_eq!(
        s.objects
            .iter()
            .find(|o| o.address == 10)
            .unwrap()
            .class_address(),
        None
    );
    assert_eq!(
        s.objects
            .iter()
            .find(|o| o.address == 99)
            .unwrap()
            .class_address(),
        Some(10)
    );
    assert!(
        s.metadata
            .warnings
            .iter()
            .any(|w| w.contains("metaclass identity"))
    );
    let mut f = Fixture::new(8);
    let mut heap = f.class(10, "example/Node", 0, &[], &[]);
    heap.extend(f.class(20, "java/lang/Class", 0, &[], &[]));
    f.record(0xc, &heap);
    let compact =
        heap_parser::compact::scan_file_with_control(f.write().path(), &|| false).unwrap();
    assert_eq!(
        compact.snapshots[0]
            .objects
            .iter()
            .find(|o| o.address == 10)
            .unwrap()
            .class_address(),
        Some(20)
    );
}

#[test]
fn compact_all_primitives_preserve_bits_nulls_and_class_identity() {
    let mut f = Fixture::new(8);
    let mut heap = Vec::new();
    let values = [
        (4, vec![0, 1]),
        (5, [0u16.to_be_bytes(), 0xd83eu16.to_be_bytes()].concat()),
        (
            6,
            [
                f32::NAN.to_bits().to_be_bytes(),
                f32::INFINITY.to_bits().to_be_bytes(),
            ]
            .concat(),
        ),
        (
            7,
            [
                f64::NEG_INFINITY.to_bits().to_be_bytes(),
                (-0.0f64).to_bits().to_be_bytes(),
            ]
            .concat(),
        ),
        (8, vec![128, 127]),
        (9, [i16::MIN.to_be_bytes(), i16::MAX.to_be_bytes()].concat()),
        (
            10,
            [i32::MIN.to_be_bytes(), i32::MAX.to_be_bytes()].concat(),
        ),
        (
            11,
            [i64::MIN.to_be_bytes(), i64::MAX.to_be_bytes()].concat(),
        ),
    ];
    for (tag, payload) in &values {
        heap.extend(f.primitive_array(u64::from(*tag), *tag, 2, payload));
    }
    f.record(0xc, &heap);
    let file = f.write();
    let compact = heap_parser::compact::scan_file_with_control(file.path(), &|| false).unwrap();
    let legacy = parse_file(file.path()).unwrap();
    let mut source = std::io::Cursor::new(f.data);
    assert_eq!(
        compact.snapshots[0].metadata.classes.len(),
        0,
        "no invented primitive class address"
    );
    for fact in &compact.snapshots[0].objects {
        let fact = &fact.to_fact();
        assert_eq!(fact.class_address, None);
        let old = read_array_elements(
            file.path(),
            &legacy.header,
            &legacy.snapshots[0].objects[&fact.address],
            0,
            100,
        )
        .unwrap();
        assert_eq!(
            heap_parser::compact::read_array(&mut source, &compact.header, fact, 0, 100).unwrap(),
            old
        );
    }
}

#[test]
fn compact_bad_input_cancellation_and_tampered_lazy_metadata_fail_safely() {
    let f = populated(8);
    let file = f.write();
    assert!(matches!(
        heap_parser::compact::scan_file_with_control(file.path(), &|| true),
        Err(ParseError::Cancelled)
    ));
    for end in 0..f.data.len() {
        fs::write(file.path(), &f.data[..end]).unwrap();
        assert!(
            heap_parser::compact::scan_file_with_control(file.path(), &|| false).is_err(),
            "prefix {end}"
        );
    }
    fs::write(file.path(), &f.data).unwrap();
    let compact = heap_parser::compact::scan_file_with_control(file.path(), &|| false).unwrap();
    let s = &compact.snapshots[0];
    let mut instance = s
        .objects
        .iter()
        .find(|o| o.address == 1000)
        .unwrap()
        .to_fact();
    instance.payload_len += 1;
    let mut source = std::io::Cursor::new(f.data.clone());
    assert!(
        heap_parser::compact::read_fields(
            &mut source,
            &compact.header,
            &s.metadata,
            &instance,
            0,
            100
        )
        .is_err()
    );
    let mut array = s
        .objects
        .iter()
        .find(|o| o.address == 2000)
        .unwrap()
        .to_fact();
    array.address += 1;
    assert!(
        heap_parser::compact::read_array(&mut source, &compact.header, &array, 0, 100).is_err()
    );
    let mut malformed = Fixture::new(8);
    let mut symbol = malformed.id(100);
    symbol.push(0xff);
    malformed.record(1, &symbol);
    malformed.record(0xc, &[]);
    assert!(
        heap_parser::compact::scan_file_with_control(malformed.write().path(), &|| false).is_err()
    );
}

#[test]
fn compact_split_snapshots_root_context_and_weak_policy_match_legacy() {
    use heap_model::compact::EdgeStrength;
    let mut f = Fixture::new(4);
    f.string(100, "referent");
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.class(20, "java/lang/ref/Reference", 10, &[(100, 2)], &[]));
    heap.extend(f.class(30, "java/lang/ref/WeakReference", 20, &[], &[]));
    heap.extend(f.instance(99, 10, &[]));
    heap.extend(f.instance(1000, 30, &f.id(99)));
    for tag in [
        0xff, 1, 2, 3, 4, 5, 6, 7, 8, 0x89, 0x8a, 0x8b, 0x8c, 0x8d, 0x8e, 0x90,
    ] {
        heap.extend(f.root(tag, 1000));
    }
    f.record(0x1c, &heap);
    f.record(0x1c, &[]);
    f.record(0x2c, &[]);
    f.record(0xc, &[]);
    let file = f.write();
    let compact = heap_parser::compact::scan_file_with_control(file.path(), &|| false).unwrap();
    let legacy = parse_file(file.path()).unwrap();
    assert_eq!(compact.snapshots.len(), 2);
    assert!(compact.snapshots[1].objects.is_empty());
    assert_eq!(
        serde_json::to_value(&compact.snapshots[0].metadata.roots).unwrap(),
        serde_json::to_value(&legacy.snapshots[0].roots).unwrap()
    );
    assert_eq!(
        compact.snapshots[0]
            .edges
            .iter()
            .find(|e| e.source == 1000 && e.target == 99)
            .unwrap()
            .strength,
        EdgeStrength::Weak
    );
}

#[test]
fn compact_validates_all_header_variants_utf8_roots_and_unframed_unknown_tags() {
    for version in ["1.0.1", "1.0.2", "1.0.3"] {
        let mut f = populated(4);
        f.data[13..18].copy_from_slice(version.as_bytes());
        f.record(0x77, &[1, 2, 3]);
        let dump =
            heap_parser::compact::scan_file_with_control(f.write().path(), &|| false).unwrap();
        assert!(
            dump.snapshots[0]
                .metadata
                .warnings
                .iter()
                .any(|w| w.contains("0x77"))
        );
    }
    let mut f = Fixture::new(8);
    let mut p = f.id(101);
    p.extend([0x61, 0xc0, 0x80, 0xed, 0xa0, 0xbe, 0xed, 0xb6, 0x80]);
    f.record(1, &p);
    let mut heap = f.class(10, "example/Node", 0, &[(101, 10)], &[]);
    heap.extend(f.instance(99, 10, &42u32.to_be_bytes()));
    f.record(0xc, &heap);
    let dump = heap_parser::compact::scan_file_with_control(f.write().path(), &|| false).unwrap();
    assert_eq!(dump.snapshots[0].metadata.layouts[&10][0].name, "a\0🦀");
    let mut bad = Fixture::new(8);
    bad.record(0xc, &[0x42]);
    assert!(matches!(
        heap_parser::compact::scan_file_with_control(bad.write().path(), &|| false),
        Err(ParseError::UnsupportedHeapTag { tag: 0x42, .. })
    ));
    let mut bad = Fixture::new(8);
    bad.record(0x1c, &[]);
    assert!(heap_parser::compact::scan_file_with_control(bad.write().path(), &|| false).is_err());
    let mut bad = Fixture::new(8);
    bad.record(0x2c, &[]);
    assert!(heap_parser::compact::scan_file_with_control(bad.write().path(), &|| false).is_err());
}

#[test]
fn compact_metadata_preserves_stack_frames_traces_and_explicit_thread_names() {
    let mut f = Fixture::new(4);
    for (id, s) in [
        (101, "run"),
        (102, "()V"),
        (103, "Thread.java"),
        (104, "worker-中文"),
    ] {
        f.string(id, s);
    }
    let mut p = f.id(55);
    for id in [101, 102, 103] {
        p.extend(f.id(id));
    }
    p.extend(1u32.to_be_bytes());
    p.extend((-3i32).to_be_bytes());
    f.record(4, &p);
    let mut p = 9u32.to_be_bytes().to_vec();
    p.extend(7u32.to_be_bytes());
    p.extend(1u32.to_be_bytes());
    p.extend(f.id(55));
    f.record(5, &p);
    let mut p = 7u32.to_be_bytes().to_vec();
    p.extend(f.id(99));
    p.extend(9u32.to_be_bytes());
    p.extend(f.id(104));
    p.extend(f.id(0));
    p.extend(f.id(0));
    f.record(0xa, &p);
    f.record(0xb, &7u32.to_be_bytes());
    let mut heap = f.class(10, "java/lang/Object", 0, &[], &[]);
    heap.extend(f.instance(99, 10, &[]));
    heap.extend(f.root(8, 99));
    f.record(0xc, &heap);
    let file = f.write();
    let oracle = parse_file(file.path()).unwrap();
    let dump = heap_parser::compact::scan_file_with_control(file.path(), &|| false).unwrap();
    assert_eq!(
        serde_json::to_value(&dump.snapshots[0].metadata.frames).unwrap(),
        serde_json::to_value(&oracle.snapshots[0].frames).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&dump.snapshots[0].metadata.threads).unwrap(),
        serde_json::to_value(&oracle.snapshots[0].threads).unwrap()
    );
    assert_eq!(
        dump.snapshots[0].metadata.stack_traces,
        oracle.snapshots[0].stack_traces
    );
}

#[test]
fn compact_metadata_class_edges_and_invalid_instance_values_are_validated() {
    use heap_model::compact::ReferenceSite;
    let mut f = Fixture::new(8);
    let mut class = f.class(10, "example/Node", 0, &[], &[]);
    for index in 1..6 {
        let offset = 1 + 8 + 4 + index * 8;
        class[offset..offset + 8].copy_from_slice(&99u64.to_be_bytes());
    }
    let cp = 1 + 7 * 8 + 8;
    class[cp..cp + 2].copy_from_slice(&1u16.to_be_bytes());
    let mut value = 7u16.to_be_bytes().to_vec();
    value.push(2);
    value.extend(f.id(99));
    class.splice(cp + 2..cp + 2, value);
    class.extend(f.instance(99, 10, &[]));
    f.record(0xc, &class);
    let dump = heap_parser::compact::scan_file_with_control(f.write().path(), &|| false).unwrap();
    let sites: Vec<_> = dump.snapshots[0]
        .edges
        .iter()
        .filter(|e| e.source == 10 && e.target == 99)
        .map(|e| e.site())
        .collect();
    for site in [
        ReferenceSite::ClassLoader,
        ReferenceSite::Signers,
        ReferenceSite::ProtectionDomain,
        ReferenceSite::Reserved(0),
        ReferenceSite::Reserved(1),
        ReferenceSite::ConstantPool(7),
    ] {
        assert!(sites.contains(&site));
    }
    let mut bad = Fixture::new(8);
    bad.string(101, "flag");
    let mut heap = bad.class(10, "example/Node", 0, &[(101, 4)], &[]);
    heap.extend(bad.instance(99, 10, &[2]));
    bad.record(0xc, &heap);
    assert!(heap_parser::compact::scan_file_with_control(bad.write().path(), &|| false).is_err());
    let mut bad = Fixture::new(8);
    let mut heap = bad.class(10, "example/Cycle", 10, &[], &[]);
    heap.extend(bad.instance(99, 10, &[]));
    bad.record(0xc, &heap);
    assert!(heap_parser::compact::scan_file_with_control(bad.write().path(), &|| false).is_err());
}

struct RecordingSource {
    inner: std::io::Cursor<Vec<u8>>,
    largest_read: usize,
}
impl std::io::Read for RecordingSource {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.largest_read = self.largest_read.max(bytes.len());
        std::io::Read::read(&mut self.inner, bytes)
    }
}
impl std::io::Seek for RecordingSource {
    fn seek(&mut self, from: std::io::SeekFrom) -> std::io::Result<u64> {
        std::io::Seek::seek(&mut self.inner, from)
    }
}

#[test]
fn compact_lazy_reads_bound_prefetch_to_record_extent_and_small_page_cap() {
    use heap_model::compact::ObjectKind;
    let f = populated(8);
    let file = f.write();
    let dump = heap_parser::compact::scan_file_with_control(file.path(), &|| false).unwrap();
    let snapshot = &dump.snapshots[0];
    let bytes = fs::read(file.path()).unwrap();
    file.close().unwrap();
    for address in [1000, 2000, 3000] {
        let object = snapshot
            .objects
            .iter()
            .find(|o| o.address == address)
            .unwrap();
        let object = &object.to_fact();
        let mut source = RecordingSource {
            inner: std::io::Cursor::new(bytes.clone()),
            largest_read: 0,
        };
        if object.kind == ObjectKind::Instance {
            let fields = heap_parser::compact::read_fields(
                &mut source,
                &dump.header,
                &snapshot.metadata,
                object,
                0,
                10,
            )
            .unwrap();
            assert_eq!(fields.len(), 3);
            assert_eq!(fields[2].value.value, "42");
        } else {
            let values =
                heap_parser::compact::read_array(&mut source, &dump.header, object, 0, 10).unwrap();
            assert!(!values.is_empty());
        }
        let extent = object.payload_offset + object.payload_len - object.record_offset;
        assert!(
            source.largest_read <= extent as usize,
            "record extent={extent}, read request={}",
            source.largest_read
        );
    }
    let mut f = Fixture::new(8);
    let heap = f.primitive_array(99, 8, 20000, &vec![42; 20000]);
    f.record(0xc, &heap);
    let dump = heap_parser::compact::scan_file_with_control(f.write().path(), &|| false).unwrap();
    let object = &dump.snapshots[0].objects[0].to_fact();
    let mut source = RecordingSource {
        inner: std::io::Cursor::new(f.data),
        largest_read: 0,
    };
    let values =
        heap_parser::compact::read_array(&mut source, &dump.header, object, 10000, 3).unwrap();
    assert_eq!(
        values
            .iter()
            .map(|value| value.value.as_str())
            .collect::<Vec<_>>(),
        vec!["42", "42", "42"]
    );
    assert!(source.largest_read <= 8192);
    let mut bad = object.clone();
    bad.payload_offset = u64::MAX;
    bad.payload_len = 1;
    assert!(heap_parser::compact::read_array(&mut source, &dump.header, &bad, 0, 1).is_err());
}

#[test]
fn compact_random_symbol_reads_preserve_scan_offsets_across_snapshots_and_far_metadata() {
    let mut f = Fixture::new(8);
    f.string(101, "number-中文");
    let classes = f.class(10, "example/Node", 0, &[(101, 10), (102, 2)], &[]);
    // Symbols may appear after class declarations and on opposite sides of the
    // scan buffer. Metadata resolution must not move the instance reader's FD.
    f.record(0x77, &vec![0; 1024 * 1024 + 17]);
    f.string(102, "next");
    let mut payload = 42i32.to_be_bytes().to_vec();
    payload.extend(f.id(100));
    let mut first = classes.clone();
    first.extend(f.instance(99, 10, &payload));
    let mut payload = 43i32.to_be_bytes().to_vec();
    payload.extend(f.id(0));
    first.extend(f.instance(100, 10, &payload));
    first.extend(f.root(0xff, 99));
    f.record(0x1c, &first);
    f.record(0x2c, &[]);
    f.record(0x77, &vec![0; 1024 * 1024 + 31]);
    for (id, name) in [
        (103, "run-🦀"),
        (104, "()V"),
        (105, "File.java"),
        (106, "worker-中文"),
    ] {
        f.string(id, name);
    }
    let mut frame = f.id(55);
    for id in [103, 104, 105] {
        frame.extend(f.id(id));
    }
    frame.extend(1u32.to_be_bytes());
    frame.extend(7u32.to_be_bytes());
    f.record(4, &frame);
    let mut trace = 9u32.to_be_bytes().to_vec();
    trace.extend(7u32.to_be_bytes());
    trace.extend(1u32.to_be_bytes());
    trace.extend(f.id(55));
    f.record(5, &trace);
    let mut thread = 7u32.to_be_bytes().to_vec();
    thread.extend(f.id(199));
    thread.extend(9u32.to_be_bytes());
    thread.extend(f.id(106));
    thread.extend(f.id(0));
    thread.extend(f.id(0));
    f.record(0xa, &thread);
    let mut second = classes;
    let mut payload = (-17i32).to_be_bytes().to_vec();
    payload.extend(f.id(0));
    second.extend(f.instance(199, 10, &payload));
    second.extend(f.root(8, 199));
    f.record(0xc, &second);
    let file = f.write();
    let oracle = parse_file(file.path()).unwrap();
    let compact = heap_parser::compact::scan_file_with_control(file.path(), &|| false).unwrap();
    assert_eq!(compact.snapshots.len(), 2);
    let mut source = std::io::Cursor::new(f.data);
    for (snapshot, old) in compact.snapshots.iter().zip(&oracle.snapshots) {
        assert_eq!(
            serde_json::to_value(&snapshot.metadata.classes).unwrap(),
            serde_json::to_value(&old.classes).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&snapshot.metadata.frames).unwrap(),
            serde_json::to_value(&old.frames).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&snapshot.metadata.threads).unwrap(),
            serde_json::to_value(&old.threads).unwrap()
        );
        assert_eq!(snapshot.metadata.stack_traces, old.stack_traces);
        for object in snapshot
            .objects
            .iter()
            .filter(|o| o.kind == heap_model::compact::ObjectKind::Instance)
        {
            let object = &object.to_fact();
            let fields = heap_parser::compact::read_fields(
                &mut source,
                &compact.header,
                &snapshot.metadata,
                object,
                0,
                100,
            )
            .unwrap();
            assert_eq!(
                serde_json::to_value(&fields).unwrap(),
                serde_json::to_value(&old.objects[&object.address].fields).unwrap()
            );
        }
        let mut expected: Vec<_> = old
            .references
            .iter()
            .map(|e| (e.source, e.target, e.label.clone(), e.strength.clone()))
            .collect();
        let mut actual: Vec<_> = snapshot
            .edges
            .iter()
            .map(|e| {
                (
                    e.source,
                    e.target,
                    compact_label(&e.to_fact(), snapshot),
                    if e.strength == heap_model::compact::EdgeStrength::Strong {
                        "strong".to_owned()
                    } else {
                        "weak".to_owned()
                    },
                )
            })
            .collect();
        expected.sort();
        actual.sort();
        assert_eq!(actual, expected);
    }
}

#[test]
fn native_storage_scan_defers_only_target_diagnostic_with_identical_facts() {
    use heap_model::compact::EdgeStrength;
    use heap_parser::compact::{scan_file_for_native_storage_with_control, scan_file_with_control};
    for width in [4, 8] {
        for missing in [false, true] {
            let mut f = Fixture::new(width);
            f.string(101, "referent");
            // A framed unknown record establishes warning order before class resolution.
            f.record(0x77, &[1]);
            let mut heap = f.class(10, "java/lang/ref/Reference", 0, &[(101, 2)], &[]);
            heap.extend(f.instance(99, 10, &f.id(if missing { 9999 } else { 1000 })));
            heap.extend(f.instance(1000, 10, &f.id(99)));
            heap.extend(f.root(8, 99));
            f.record(0xc, &heap);
            // Both independent snapshots must carry their own completion position.
            f.record(0xc, &heap);
            let file = f.write();
            let full = scan_file_with_control(file.path(), &|| false).unwrap();
            let deferred =
                scan_file_for_native_storage_with_control(file.path(), &|| false).unwrap();
            assert_eq!(full.snapshots.len(), 2);
            assert_eq!(deferred.snapshots.len(), 2);
            assert_eq!(
                serde_json::to_value(&full.header).unwrap(),
                serde_json::to_value(&deferred.header).unwrap()
            );
            for (normal, mut native) in full.snapshots.iter().zip(deferred.snapshots) {
                assert_eq!(normal.deferred_reference_warning, None);
                assert_eq!(normal.objects, native.objects);
                assert_eq!(normal.edges, native.edges);
                assert!(
                    native
                        .edges
                        .iter()
                        .any(|edge| edge.strength == EdgeStrength::Weak)
                );
                let position = native.deferred_reference_warning.unwrap();
                assert_eq!(position, native.metadata.warnings.len());
                assert_eq!(
                    native
                        .metadata
                        .warnings
                        .iter()
                        .filter(|w| w.contains("not present"))
                        .count(),
                    0
                );
                let count = native
                    .edges
                    .iter()
                    .filter(|edge| {
                        native
                            .objects
                            .binary_search_by_key(&edge.target, |object| object.address)
                            .is_err()
                    })
                    .count();
                assert_eq!(count, usize::from(missing));
                if count > 0 {
                    native.metadata.warnings.insert(
                        position,
                        format!("{count} references target objects not present in this snapshot"),
                    );
                }
                assert_eq!(
                    serde_json::to_value(&normal.metadata).unwrap(),
                    serde_json::to_value(&native.metadata).unwrap()
                );
            }
        }
    }
}

#[test]
fn native_storage_scan_preserves_bad_input_and_cancellation() {
    use heap_parser::compact::scan_file_for_native_storage_with_control;
    let mut fixture = populated(8);
    let file = fixture.write();
    assert!(matches!(
        scan_file_for_native_storage_with_control(file.path(), &|| true),
        Err(ParseError::Cancelled)
    ));
    let calls = std::cell::Cell::new(0usize);
    assert!(matches!(
        scan_file_for_native_storage_with_control(file.path(), &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 5
        }),
        Err(ParseError::Cancelled)
    ));
    fixture.data.truncate(fixture.data.len() - 1);
    assert!(scan_file_for_native_storage_with_control(fixture.write().path(), &|| false).is_err());
}

#[test]
fn compact_single_field_matches_paged_values_and_preserves_hidden_ordinals() {
    use heap_model::compact::ObjectKind;
    use heap_parser::compact::{read_field, read_fields, scan_file_with_control};
    for width in [4, 8] {
        let fixture = populated(width);
        let file = fixture.write();
        let bytes = fs::read(file.path()).unwrap();
        let dump = scan_file_with_control(file.path(), &|| false).unwrap();
        let snapshot = &dump.snapshots[0];
        for object in &snapshot.objects {
            let object = &object.to_fact();
            let all = read_fields(
                &mut std::io::Cursor::new(&bytes),
                &dump.header,
                &snapshot.metadata,
                object,
                0,
                100,
            )
            .unwrap();
            for (index, field) in all.iter().enumerate() {
                assert_eq!(
                    read_field(
                        &mut std::io::Cursor::new(&bytes),
                        &dump.header,
                        &snapshot.metadata,
                        object,
                        index as u64
                    )
                    .unwrap(),
                    Some(field.value.clone())
                );
            }
            assert_eq!(
                read_field(
                    &mut std::io::Cursor::new(&bytes),
                    &dump.header,
                    &snapshot.metadata,
                    object,
                    all.len() as u64
                )
                .unwrap(),
                None
            );
            if matches!(object.kind, ObjectKind::Instance | ObjectKind::Class) {
                assert!(
                    read_field(
                        &mut std::io::Cursor::new(&bytes),
                        &dump.header,
                        &snapshot.metadata,
                        object,
                        all.len() as u64 + 1
                    )
                    .is_err()
                );
            }
        }
        let object = &snapshot
            .objects
            .iter()
            .find(|o| o.address == 1000)
            .unwrap()
            .to_fact();
        assert_eq!(
            snapshot.metadata.layouts[&30]
                .iter()
                .map(|f| (f.declaring_class, f.name.as_str()))
                .collect::<Vec<_>>(),
            vec![(30, "hidden"), (30, "long_value"), (20, "hidden")]
        );
        assert_eq!(
            read_field(
                &mut std::io::Cursor::new(&bytes),
                &dump.header,
                &snapshot.metadata,
                object,
                1
            )
            .unwrap()
            .unwrap()
            .value,
            i64::MIN.to_string()
        );
    }
}

#[test]
fn compact_single_field_keeps_null_i64_extremes_and_selected_boolean_validation() {
    use heap_parser::compact::{read_field, read_fields, scan_file_with_control};
    let mut fixture = Fixture::new(8);
    for (id, name) in [(101, "min"), (102, "max"), (103, "null"), (104, "flag")] {
        fixture.string(id, name);
    }
    let mut heap = fixture.class(
        10,
        "example/Values",
        0,
        &[(101, 11), (102, 11), (103, 2), (104, 4)],
        &[],
    );
    let mut payload = i64::MIN.to_be_bytes().to_vec();
    payload.extend(i64::MAX.to_be_bytes());
    payload.extend(fixture.id(0));
    payload.push(1);
    heap.extend(fixture.instance(99, 10, &payload));
    fixture.record(0xc, &heap);
    let file = fixture.write();
    let bytes = fs::read(file.path()).unwrap();
    let dump = scan_file_with_control(file.path(), &|| false).unwrap();
    let snapshot = &dump.snapshots[0];
    let object = &snapshot
        .objects
        .iter()
        .find(|o| o.address == 99)
        .unwrap()
        .to_fact();
    let all = read_fields(
        &mut std::io::Cursor::new(&bytes),
        &dump.header,
        &snapshot.metadata,
        object,
        0,
        100,
    )
    .unwrap();
    assert_eq!(
        all.iter()
            .map(|f| f.value.value.as_str())
            .collect::<Vec<_>>(),
        vec!["-9223372036854775808", "9223372036854775807", "0", "true"]
    );
    for (ordinal, field) in all.iter().enumerate() {
        assert_eq!(
            read_field(
                &mut std::io::Cursor::new(&bytes),
                &dump.header,
                &snapshot.metadata,
                object,
                ordinal as u64
            )
            .unwrap(),
            Some(field.value.clone())
        );
    }
    let mut malformed = bytes.clone();
    malformed[(object.payload_offset + object.payload_len - 1) as usize] = 2;
    assert!(
        read_field(
            &mut std::io::Cursor::new(&malformed),
            &dump.header,
            &snapshot.metadata,
            object,
            3
        )
        .is_err()
    );
}

#[test]
fn compact_single_field_rejects_invalid_prefix_tail_layout_and_short_tail_payload() {
    use heap_parser::compact::{read_field, read_fields, scan_file_with_control};
    let fixture = populated(8);
    let file = fixture.write();
    let bytes = fs::read(file.path()).unwrap();
    let dump = scan_file_with_control(file.path(), &|| false).unwrap();
    let snapshot = &dump.snapshots[0];
    let object = &snapshot
        .objects
        .iter()
        .find(|o| o.address == 1000)
        .unwrap()
        .to_fact();
    for bad_index in [0, 2] {
        let mut metadata = snapshot.metadata.clone();
        metadata.layouts.get_mut(&30).unwrap()[bad_index].type_tag = 0x42;
        assert!(
            read_field(
                &mut std::io::Cursor::new(&bytes),
                &dump.header,
                &metadata,
                object,
                0
            )
            .is_err()
        );
        assert!(
            read_field(
                &mut std::io::Cursor::new(&bytes),
                &dump.header,
                &metadata,
                object,
                2
            )
            .is_err()
        );
        assert!(
            read_fields(
                &mut std::io::Cursor::new(&bytes),
                &dump.header,
                &metadata,
                object,
                0,
                100
            )
            .is_err()
        );
    }
    let mut short = object.clone();
    short.payload_len = 8;
    let mut changed = bytes.clone();
    let length_at = short.payload_offset as usize - 4;
    changed[length_at..length_at + 4].copy_from_slice(&8u32.to_be_bytes());
    // Old paging still permits a valid first page; ordinal reads validate the whole layout.
    assert!(
        read_fields(
            &mut std::io::Cursor::new(&changed),
            &dump.header,
            &snapshot.metadata,
            &short,
            0,
            1
        )
        .is_ok()
    );
    assert!(
        read_field(
            &mut std::io::Cursor::new(&changed),
            &dump.header,
            &snapshot.metadata,
            &short,
            0
        )
        .is_err()
    );
    assert!(
        read_fields(
            &mut std::io::Cursor::new(&changed),
            &dump.header,
            &snapshot.metadata,
            &short,
            0,
            100
        )
        .is_err()
    );
    for change in 0..5 {
        let mut fact = object.clone();
        let mut data = bytes.clone();
        match change {
            0 => fact.address += 1,
            1 => fact.class_address = Some(999),
            2 => fact.payload_len += 1,
            3 => fact.payload_offset += 1,
            _ => data[fact.record_offset as usize] = 0x22,
        }
        assert!(
            read_field(
                &mut std::io::Cursor::new(&data),
                &dump.header,
                &snapshot.metadata,
                &fact,
                0
            )
            .is_err()
        );
        assert!(
            read_fields(
                &mut std::io::Cursor::new(&data),
                &dump.header,
                &snapshot.metadata,
                &fact,
                0,
                1
            )
            .is_err()
        );
    }
}

#[test]
fn typed_single_field_matches_old_full_page_for_all_machine_types_and_float_bits() {
    use heap_parser::compact::{
        FieldScalar, read_field_scalar, read_fields, scan_file_with_control,
    };
    for width in [4, 8] {
        let mut fixture = Fixture::new(width);
        let reference = if width == 8 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        let mut cases = vec![
            (2, fixture.id(reference), FieldScalar::Reference(reference)),
            (2, fixture.id(0), FieldScalar::Reference(0)),
            (4, vec![0], FieldScalar::Boolean(false)),
            (4, vec![1], FieldScalar::Boolean(true)),
            (
                5,
                0xd800u16.to_be_bytes().to_vec(),
                FieldScalar::Char(0xd800),
            ),
            (
                5,
                u16::MAX.to_be_bytes().to_vec(),
                FieldScalar::Char(u16::MAX),
            ),
            (8, vec![128], FieldScalar::Byte(i8::MIN)),
            (8, vec![127], FieldScalar::Byte(i8::MAX)),
            (
                9,
                i16::MIN.to_be_bytes().to_vec(),
                FieldScalar::Short(i16::MIN),
            ),
            (
                9,
                i16::MAX.to_be_bytes().to_vec(),
                FieldScalar::Short(i16::MAX),
            ),
            (
                10,
                i32::MIN.to_be_bytes().to_vec(),
                FieldScalar::Int(i32::MIN),
            ),
            (
                10,
                i32::MAX.to_be_bytes().to_vec(),
                FieldScalar::Int(i32::MAX),
            ),
            (
                11,
                i64::MIN.to_be_bytes().to_vec(),
                FieldScalar::Long(i64::MIN),
            ),
            (
                11,
                i64::MAX.to_be_bytes().to_vec(),
                FieldScalar::Long(i64::MAX),
            ),
        ];
        for bits in [
            0u32, 0x80000000, 1, 0x7f7fffff, 0x7f800000, 0xff800000, 0x7fc01234, 0xffc05678,
        ] {
            cases.push((
                6,
                bits.to_be_bytes().to_vec(),
                FieldScalar::Float(f32::from_bits(bits)),
            ));
        }
        for bits in [
            0u64,
            0x8000000000000000,
            1,
            0x7fefffffffffffff,
            0x7ff0000000000000,
            0xfff0000000000000,
            0x7ff8000000001234,
            0xfff8000000005678,
        ] {
            cases.push((
                7,
                bits.to_be_bytes().to_vec(),
                FieldScalar::Double(f64::from_bits(bits)),
            ));
        }
        for ordinal in 0..cases.len() {
            fixture.string(100 + ordinal as u64, &format!("f{ordinal}"));
        }
        let fields: Vec<_> = cases
            .iter()
            .enumerate()
            .map(|(i, (tag, _, _))| (100 + i as u64, *tag))
            .collect();
        let mut heap = fixture.class(10, "example/Typed", 0, &fields, &[]);
        let payload: Vec<_> = cases
            .iter()
            .flat_map(|(_, bytes, _)| bytes.iter().copied())
            .collect();
        heap.extend(fixture.instance(99, 10, &payload));
        fixture.record(0xc, &heap);
        let file = fixture.write();
        let dump = scan_file_with_control(file.path(), &|| false).unwrap();
        let snapshot = &dump.snapshots[0];
        let object = snapshot
            .objects
            .iter()
            .find(|f| f.address == 99)
            .unwrap()
            .to_fact();
        let all = read_fields(
            &mut std::io::Cursor::new(&fixture.data),
            &dump.header,
            &snapshot.metadata,
            &object,
            0,
            100,
        )
        .unwrap();
        assert_eq!(all.len(), cases.len());
        for (ordinal, (_, _, expected)) in cases.iter().enumerate() {
            let value = read_field_scalar(
                &mut std::io::Cursor::new(&fixture.data),
                &dump.header,
                &snapshot.metadata,
                &object,
                ordinal as u64,
            )
            .unwrap()
            .unwrap();
            match (&value, expected) {
                (FieldScalar::Float(a), FieldScalar::Float(b)) => {
                    assert_eq!(a.to_bits(), b.to_bits())
                }
                (FieldScalar::Double(a), FieldScalar::Double(b)) => {
                    assert_eq!(a.to_bits(), b.to_bits())
                }
                _ => assert_eq!(&value, expected),
            }
            assert_eq!(value.into_heap_value(), all[ordinal].value);
        }
        assert!(
            read_field_scalar(
                &mut std::io::Cursor::new(&fixture.data),
                &dump.header,
                &snapshot.metadata,
                &object,
                cases.len() as u64
            )
            .unwrap()
            .is_none()
        );
        assert!(
            read_field_scalar(
                &mut std::io::Cursor::new(&fixture.data),
                &dump.header,
                &snapshot.metadata,
                &object,
                cases.len() as u64 + 1
            )
            .is_err()
        );
    }
}

#[test]
fn typed_static_fields_keep_stored_metadata_and_non_instance_objects_return_none() {
    use heap_model::HeapValue;
    use heap_parser::compact::{
        FieldScalar, read_field_scalar, read_fields, scan_file_with_control,
    };
    let fixture = populated(8);
    let dump = scan_file_with_control(fixture.write().path(), &|| false).unwrap();
    let snapshot = &dump.snapshots[0];
    for fact in &snapshot.objects {
        let fact = fact.to_fact();
        let all = read_fields(
            &mut std::io::Cursor::new(&fixture.data),
            &dump.header,
            &snapshot.metadata,
            &fact,
            0,
            100,
        )
        .unwrap();
        for (ordinal, expected) in all.iter().enumerate() {
            let value = read_field_scalar(
                &mut std::io::Cursor::new(&fixture.data),
                &dump.header,
                &snapshot.metadata,
                &fact,
                ordinal as u64,
            )
            .unwrap()
            .unwrap();
            if fact.kind == heap_model::compact::ObjectKind::Class {
                assert!(matches!(value, FieldScalar::Stored(_)));
            }
            assert_eq!(value.into_heap_value(), expected.value);
        }
    }
    let fact = snapshot
        .objects
        .iter()
        .find(|f| f.address == 30)
        .unwrap()
        .to_fact();
    let mut metadata = snapshot.metadata.clone();
    let arbitrary = HeapValue {
        type_name: "unknown-stored-type".into(),
        value: "unchanged".into(),
    };
    metadata.classes.get_mut(&30).unwrap().static_fields[0].value = arbitrary.clone();
    assert_eq!(
        read_field_scalar(
            &mut std::io::Cursor::new(&fixture.data),
            &dump.header,
            &metadata,
            &fact,
            0
        )
        .unwrap(),
        Some(FieldScalar::Stored(arbitrary))
    );
    for address in [2000, 3000] {
        let fact = snapshot
            .objects
            .iter()
            .find(|f| f.address == address)
            .unwrap()
            .to_fact();
        assert!(
            read_field_scalar(
                &mut std::io::Cursor::new(&fixture.data),
                &dump.header,
                &snapshot.metadata,
                &fact,
                u64::MAX
            )
            .unwrap()
            .is_none()
        );
    }
}

#[test]
fn typed_field_preserves_header_layout_payload_and_selected_boolean_errors() {
    use heap_parser::compact::{
        FieldScalar, read_field_scalar, read_fields, scan_file_with_control,
    };
    let fixture = populated(8);
    let dump = scan_file_with_control(fixture.write().path(), &|| false).unwrap();
    let snapshot = &dump.snapshots[0];
    let object = snapshot
        .objects
        .iter()
        .find(|f| f.address == 1000)
        .unwrap()
        .to_fact();
    for change in 0..10 {
        let mut data = fixture.data.clone();
        let mut fact = object.clone();
        let mut metadata = snapshot.metadata.clone();
        match change {
            0 => data[fact.record_offset as usize] = 0x22,
            1 => fact.address += 1,
            2 => fact.class_address = Some(999),
            3 => fact.payload_offset += 1,
            4 => fact.payload_len += 1,
            5 => metadata.layouts.get_mut(&30).unwrap()[0].type_tag = 0x42,
            6 => metadata.layouts.get_mut(&30).unwrap()[2].type_tag = 0x42,
            7 => {
                fact.payload_len = 8;
                let offset = fact.payload_offset as usize - 4;
                data[offset..offset + 4].copy_from_slice(&8u32.to_be_bytes());
            }
            8 => {
                fact.payload_len = u64::MAX;
            }
            _ => {
                fact.payload_offset = u64::MAX;
            }
        }
        let typed = read_field_scalar(
            &mut std::io::Cursor::new(&data),
            &dump.header,
            &metadata,
            &fact,
            0,
        )
        .unwrap_err();
        let old = read_fields(
            &mut std::io::Cursor::new(&data),
            &dump.header,
            &metadata,
            &fact,
            0,
            100,
        )
        .unwrap_err();
        assert_eq!(typed.to_string(), old.to_string(), "case{change}");
    }
    let mut metadata = snapshot.metadata.clone();
    metadata.layouts.get_mut(&30).unwrap()[2].type_tag = 4;
    let mut data = fixture.data.clone();
    data[(object.payload_offset + 16) as usize] = 2;
    // Only the chosen value is decoded; unrelated boolean contents are not a
    // stronger validation policy than the previous ordinal read API.
    assert_eq!(
        read_field_scalar(
            &mut std::io::Cursor::new(&data),
            &dump.header,
            &metadata,
            &object,
            0
        )
        .unwrap(),
        Some(FieldScalar::Reference(1001))
    );
    let typed = read_field_scalar(
        &mut std::io::Cursor::new(&data),
        &dump.header,
        &metadata,
        &object,
        2,
    )
    .unwrap_err();
    let old = read_fields(
        &mut std::io::Cursor::new(&data),
        &dump.header,
        &metadata,
        &object,
        0,
        100,
    )
    .unwrap_err();
    assert_eq!(typed.to_string(), old.to_string());
}

#[test]
fn embedded_native_window_matches_serial_offsets_and_excludes_container_bytes() {
    use heap_parser::compact::{
        scan_file_for_native_storage_with_control, scan_native_window_with_control,
    };
    for width in [4, 8] {
        let fixture = populated(width);
        let original = fixture.write();
        let expected =
            scan_file_for_native_storage_with_control(original.path(), &|| false).unwrap();
        let container = NamedTempFile::new().unwrap();
        let mut bytes = vec![0xa5; 64];
        bytes.extend(&fixture.data);
        bytes.extend(b"not an HPROF record");
        fs::write(container.path(), bytes).unwrap();
        for workers in [1, 2, 4] {
            let actual = scan_native_window_with_control(
                container.path(),
                64,
                fixture.data.len() as u64,
                workers,
                &|| false,
            )
            .unwrap();
            assert_compact_equal(actual, &expected);
        }
    }
}

#[test]
fn embedded_native_window_checks_bounds_workers_cancellation_and_relative_errors() {
    use heap_parser::compact::scan_native_window_with_control;
    let fixture = populated(8);
    let file = fixture.write();
    for (offset, length, workers) in [(u64::MAX, 1, 1), (0, u64::MAX, 1), (0, 1, 0), (0, 1, 33)] {
        assert!(matches!(
            scan_native_window_with_control(file.path(), offset, length, workers, &|| false),
            Err(ParseError::Invalid { .. })
        ));
    }
    assert!(matches!(
        scan_native_window_with_control(file.path(), 0, fixture.data.len() as u64, 1, &|| true),
        Err(ParseError::Cancelled)
    ));
    let container = NamedTempFile::new().unwrap();
    let mut bytes = vec![0; 64];
    bytes.extend(b"bad\0");
    bytes.extend(&fixture.data);
    fs::write(container.path(), bytes).unwrap();
    assert!(matches!(
        scan_native_window_with_control(container.path(), 64, 4, 1, &|| false),
        Err(ParseError::Invalid { offset: 0, .. })
    ));
    // A truncated segment cannot consume the valid bytes following its declared end.
    assert!(scan_native_window_with_control(file.path(), 0, 10, 1, &|| false).is_err());
}

fn parallel_fixture(width: u32, count: u64, invalid: &[u64]) -> Fixture {
    let mut f = Fixture::new(width);
    f.string(101, "referent");
    f.string(102, "live");
    f.string(103, "number");
    let mut heap = f.class(10, "java/lang/ref/Reference", 0, &[(101, 2)], &[]);
    heap.extend(f.class(20, "example/Node", 10, &[(102, 4), (103, 11)], &[]));
    heap.extend(f.class(30, "[Lexample/Node;", 0, &[], &[]));
    for index in 0..count {
        let mut payload = vec![if invalid.contains(&index) { 2 } else { 1 }];
        payload.extend(i64::MIN.to_be_bytes());
        payload.extend(f.id(1000 + (index + 1) % count));
        heap.extend(f.instance(1000 + index, 20, &payload));
    }
    heap.extend(f.object_array(1000000, 30, &[1000, 0, 1001]));
    heap.extend(f.primitive_array(1000001, 10, 1, &42i32.to_be_bytes()));
    heap.extend(f.root(5, 1000));
    // Two segments and separate snapshots exercise all accumulation boundaries.
    f.record(0x1c, &heap);
    f.record(0x2c, &[]);
    f.record(0x0c, &heap);
    f
}

fn assert_compact_equal(
    actual: heap_model::compact::CompactDump,
    expected: &heap_model::compact::CompactDump,
) {
    assert_eq!(
        serde_json::to_value(&actual.header).unwrap(),
        serde_json::to_value(&expected.header).unwrap()
    );
    assert_eq!(actual.snapshots.len(), expected.snapshots.len());
    for (actual, expected) in actual.snapshots.iter().zip(&expected.snapshots) {
        assert_eq!(actual.objects, expected.objects);
        assert_eq!(actual.edges, expected.edges);
        assert_eq!(
            actual.deferred_reference_warning,
            expected.deferred_reference_warning
        );
        assert_eq!(
            serde_json::to_value(&actual.metadata).unwrap(),
            serde_json::to_value(&expected.metadata).unwrap()
        );
    }
}

#[test]
fn parallel_instance_decode_matches_serial_order_weak_edges_and_multiple_snapshots() {
    use heap_parser::compact::{
        scan_file_for_native_storage_with_control, scan_native_window_with_control,
    };
    for width in [4, 8] {
        let fixture = parallel_fixture(width, 35000, &[]);
        let file = fixture.write();
        let expected = scan_file_for_native_storage_with_control(file.path(), &|| false).unwrap();
        for workers in [2, 4, 32] {
            let actual = scan_native_window_with_control(
                file.path(),
                0,
                fixture.data.len() as u64,
                workers,
                &|| false,
            )
            .unwrap();
            assert_compact_equal(actual, &expected);
        }
    }
}

#[test]
fn parallel_instance_errors_choose_original_object_order_and_join_later_jobs() {
    use heap_parser::compact::{
        scan_file_for_native_storage_with_control, scan_native_window_with_control,
    };
    for invalid in [&[500, 17000, 33000][..], &[17000, 33000][..]] {
        let fixture = parallel_fixture(8, 35000, invalid);
        let file = fixture.write();
        let expected = scan_file_for_native_storage_with_control(file.path(), &|| false)
            .unwrap_err()
            .to_string();
        for workers in [2, 4, 32] {
            for _ in 0..3 {
                let actual = scan_native_window_with_control(
                    file.path(),
                    0,
                    fixture.data.len() as u64,
                    workers,
                    &|| false,
                )
                .unwrap_err();
                assert_eq!(actual.to_string(), expected);
            }
        }
    }
}

#[test]
fn parallel_worker_cancellation_and_panic_are_typed_and_do_not_deadlock() {
    use heap_parser::compact::scan_native_window_with_control;
    let fixture = parallel_fixture(8, 35000, &[]);
    let file = fixture.write();
    let coordinator = std::thread::current().id();
    let cancelled = || std::thread::current().id() != coordinator;
    assert!(matches!(
        scan_native_window_with_control(file.path(), 0, fixture.data.len() as u64, 4, &cancelled),
        Err(ParseError::Cancelled)
    ));
    let panicked = || {
        assert_eq!(
            std::thread::current().id(),
            coordinator,
            "injected worker callback panic"
        );
        false
    };
    assert!(matches!(
        scan_native_window_with_control(file.path(), 0, fixture.data.len() as u64, 4, &panicked),
        Err(ParseError::WorkerPanicked { .. })
    ));
}

#[test]
fn serial_precancel_precedes_missing_source_io() {
    use heap_parser::compact::{scan_file_for_native_storage_with_control, scan_file_with_control};
    let missing = tempfile::tempdir().unwrap().path().join("missing.hprof");
    assert!(matches!(
        scan_file_with_control(&missing, &|| true),
        Err(ParseError::Cancelled)
    ));
    assert!(matches!(
        scan_file_for_native_storage_with_control(&missing, &|| true),
        Err(ParseError::Cancelled)
    ));
}

#[test]
fn parallel_oversized_inherited_layout_falls_back_after_prior_batches() {
    use heap_parser::compact::{
        scan_file_for_native_storage_with_control, scan_native_window_with_control,
    };
    let mut fixture = Fixture::new(4);
    fixture.string(101, "value");
    let mut heap = fixture.class(10, "example/Base", 0, &vec![(101, 2); 65535], &[]);
    heap.extend(fixture.class(20, "example/Child", 10, &[(101, 2)], &[]));
    heap.extend(fixture.class(30, "example/Empty", 0, &[], &[]));
    heap.extend(fixture.instance(100, 30, &[]));
    let mut payload = vec![0; 65536 * 4];
    payload[..4].copy_from_slice(&100u32.to_be_bytes());
    heap.extend(fixture.instance(101, 20, &payload));
    heap.extend(fixture.instance(102, 30, &[]));
    fixture.record(0x0c, &heap);
    let file = fixture.write();
    let expected = scan_file_for_native_storage_with_control(file.path(), &|| false).unwrap();
    for workers in [2, 4] {
        let actual = scan_native_window_with_control(
            file.path(),
            0,
            fixture.data.len() as u64,
            workers,
            &|| false,
        )
        .unwrap();
        assert_compact_equal(actual, &expected);
    }
}

#[test]
fn parallel_reference_dense_batches_preserve_edges_across_edge_budget() {
    use heap_parser::compact::{
        scan_file_for_native_storage_with_control, scan_native_window_with_control,
    };
    let mut fixture = Fixture::new(8);
    fixture.string(101, "link");
    let mut heap = fixture.class(10, "example/Dense", 0, &[(101, 2); 8], &[]);
    for index in 0..9000 {
        let mut payload = Vec::new();
        for slot in 0..8 {
            payload.extend(fixture.id(1000 + (index + slot + 1) % 9000));
        }
        heap.extend(fixture.instance(1000 + index, 10, &payload));
    }
    fixture.record(0xc, &heap);
    let file = fixture.write();
    let expected = scan_file_for_native_storage_with_control(file.path(), &|| false).unwrap();
    let actual =
        scan_native_window_with_control(file.path(), 0, fixture.data.len() as u64, 4, &|| false)
            .unwrap();
    assert_compact_equal(actual, &expected);
}

#[test]
fn external_runs_match_resident_order_for_segmented_and_parallel_snapshots() {
    use heap_parser::compact::{
        scan_file_for_native_storage_with_control, scan_for_writer_with_limit,
    };
    let dir = tempfile::tempdir().unwrap();
    for width in [4, 8] {
        let fixture = parallel_fixture(width, 130, &[]);
        let file = fixture.write();
        let expected = scan_file_for_native_storage_with_control(file.path(), &|| false).unwrap();
        for workers in [1, 4] {
            let mut dump = scan_for_writer_with_limit(
                file.path(),
                0,
                fixture.data.len() as u64,
                workers,
                dir.path(),
                4,
                &|| false,
            )
            .unwrap();
            assert_eq!(dump.snapshots.len(), 2);
            for (s, r) in dump.snapshots.iter_mut().zip(&expected.snapshots) {
                assert!(s.objects.is_spilled() && s.edges.is_spilled());
                for _ in 0..2 {
                    assert_eq!(
                        s.objects
                            .iter()
                            .unwrap()
                            .collect::<Result<Vec<_>, _>>()
                            .unwrap(),
                        r.objects
                    );
                    assert_eq!(
                        s.edges
                            .iter()
                            .unwrap()
                            .collect::<Result<Vec<_>, _>>()
                            .unwrap(),
                        r.edges
                    );
                }
                assert_eq!(s.deferred_reference_warning, r.deferred_reference_warning);
                assert_eq!(
                    serde_json::to_value(&s.metadata).unwrap(),
                    serde_json::to_value(&r.metadata).unwrap()
                );
            }
        }
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn pipelined_spill_reports_earliest_batch_and_releases_scratch() {
    use heap_parser::compact::scan_for_writer_with_limit;
    let dir = tempfile::tempdir().unwrap();
    for invalid in [&[0, 7, 12][..], &[7, 12][..], &[12][..]] {
        let fixture = parallel_fixture(8, 14, invalid);
        let file = fixture.write();
        let run = |workers| {
            scan_for_writer_with_limit(
                file.path(),
                0,
                fixture.data.len() as u64,
                workers,
                dir.path(),
                4,
                &|| false,
            )
            .err()
            .unwrap()
            .to_string()
        };
        let expected = run(1);
        assert!(expected.contains("boolean"));
        assert_eq!(run(4), expected);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
#[test]
fn spilled_runs_detect_cross_run_duplicates_and_scratch_failures() {
    use heap_parser::compact::scan_for_writer_with_limit;
    let mut f = Fixture::new(8);
    let mut heap = vec![];
    for id in [u64::MAX, 4, 3, 2, 1, u64::MAX] {
        heap.extend(f.primitive_array(id, 8, 1, &[42]));
    }
    f.record(0x0c, &heap);
    let file = f.write();
    let dir = tempfile::tempdir().unwrap();
    let run = |scratch: &std::path::Path| {
        scan_for_writer_with_limit(file.path(), 0, f.data.len() as u64, 1, scratch, 2, &|| {
            false
        })
    };
    {
        let mut dump = run(dir.path()).unwrap();
        let objects = &mut dump.snapshots[0].objects;
        assert_eq!(objects.len(), 6);
        for _ in 0..2 {
            let mut iter = objects.iter().unwrap();
            assert_eq!(iter.next().unwrap().unwrap().address, 1);
            let error = iter.find_map(Result::err).unwrap();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
            assert!(error.to_string().contains("duplicate object identifier"));
            assert!(iter.next().is_none());
        }
    }
    assert!(matches!(run(file.path()), Err(ParseError::Io(_))));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn exact_fan_in_defers_duplicates_only_in_the_final_merge() {
    let dir = tempfile::tempdir().unwrap();
    for run_count in [32, 128, 129] {
        let mut f = Fixture::new(8);
        let mut heap = Vec::new();
        for id in 1..=run_count {
            heap.extend(f.primitive_array(if id == 32 { 1 } else { id }, 8, 1, &[42]));
        }
        f.record(0x0c, &heap);
        let file = f.write();
        let result = heap_parser::compact::scan_for_writer_with_limit(
            file.path(),
            0,
            f.data.len() as u64,
            1,
            dir.path(),
            1,
            &|| false,
        );
        if run_count == 129 {
            // The first 32 runs were materialized as an intermediate level.
            assert!(
                matches!(result, Err(ParseError::Invalid { message, .. }) if message.contains("duplicate object identifier"))
            );
        } else {
            let mut dump = result.unwrap();
            let mut items = dump.snapshots[0].objects.iter().unwrap();
            assert_eq!(items.next().unwrap().unwrap().address, 1);
            assert_eq!(
                items.next().unwrap().unwrap_err().kind(),
                std::io::ErrorKind::InvalidData
            );
        }
    }
}

#[test]
fn cancellation_inside_parallel_spill_discards_private_runs() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = parallel_fixture(8, 300, &[]);
    let file = fixture.write();
    let coordinator = std::thread::current().id();
    let result = heap_parser::compact::scan_for_writer_with_limit(
        file.path(),
        0,
        fixture.data.len() as u64,
        2,
        dir.path(),
        4,
        &|| std::thread::current().id() != coordinator,
    );
    assert!(matches!(result, Err(ParseError::Cancelled)));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn reading_a_spill_column_seals_it_even_on_partial_iteration() {
    use heap_parser::compact::spill::Column;
    let dir = tempfile::tempdir().unwrap();
    let mut column = Column::new(Some(dir.path()), 1);
    for n in 0..50000u64 {
        column.push(n).unwrap();
    }
    assert_eq!(column.iter().unwrap().next().unwrap().unwrap(), 0);
    assert!(column.push(12).is_err());
    assert!(column.iter().unwrap().map(Result::unwrap).eq(0..50000));
}

#[test]
fn multi_level_merge_keeps_short_last_run_and_full_width_addresses() {
    let mut f = Fixture::new(8);
    let mut heap = Vec::new();
    let mut expected = Vec::new();
    for i in 0..259u64 {
        let id = u64::MAX - (i * 47 % 259);
        heap.extend(f.primitive_array(id, 8, 1, &[1]));
        expected.push(id);
    }
    f.record(0x0c, &heap);
    let file = f.write();
    let scratch = tempfile::tempdir().unwrap();
    expected.sort_unstable();
    for limit in [2, 3, 8, 9] {
        let mut dump = heap_parser::compact::scan_for_writer_with_limit(
            file.path(),
            0,
            f.data.len() as u64,
            1,
            scratch.path(),
            limit,
            &|| false,
        )
        .unwrap();
        let objects = &mut dump.snapshots[0].objects;
        assert_eq!(objects.len(), expected.len());
        assert_eq!(
            objects.iter().unwrap().next().unwrap().unwrap().address,
            expected[0]
        );
        assert!(
            objects
                .iter()
                .unwrap()
                .map(|v| v.unwrap().address)
                .eq(expected.iter().copied())
        );
    }
}

#[test]
fn compiled_layout_preserves_field_ordinals_after_skipped_scalars_and_inheritance() {
    use heap_model::compact::{EdgeStrength, ReferenceSite};
    for width in [4, 8] {
        let mut f = Fixture::new(width);
        f.string(101, "long");
        f.string(102, "referent");
        f.string(103, "flag");
        f.string(104, "next");
        let mut heap = f.class(
            10,
            "java/lang/ref/Reference",
            0,
            &[(101, 11), (102, 2)],
            &[],
        );
        heap.extend(f.class(
            11,
            "example/Node",
            10,
            &[(101, 11), (104, 2), (103, 4)],
            &[],
        ));
        let mut payload = vec![0xff; 8];
        payload.extend(f.id(21));
        payload.push(1);
        payload.extend([0xff; 8]);
        payload.extend(f.id(22));
        heap.extend(f.instance(20, 11, &payload));
        f.record(0xc, &heap);
        let dump =
            heap_parser::compact::scan_file_with_control(f.write().path(), &|| false).unwrap();
        let actual: Vec<_> = dump.snapshots[0]
            .edges
            .iter()
            .filter(|e| e.source == 20)
            .map(|e| (e.target, e.site(), e.strength))
            .collect();
        assert_eq!(
            actual,
            [
                (21, ReferenceSite::InstanceField(1), EdgeStrength::Strong),
                (22, ReferenceSite::InstanceField(4), EdgeStrength::Weak),
                (11, ReferenceSite::Class, EdgeStrength::Strong)
            ]
        );
        let obj = dump.snapshots[0]
            .objects
            .iter()
            .find(|o| o.address == 20)
            .unwrap();
        assert_eq!(obj.shallow_size, 40);
    }
}
