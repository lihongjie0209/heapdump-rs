//! Cross-process tests prove queries reuse self-contained databases, not parser memory.
#![allow(clippy::unwrap_used)]
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const NODE: u64 = 0x8000_0000_0000_1000;
const CHILD: u64 = NODE + 16;
const ARRAY: u64 = NODE + 32;

fn record(bytes: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    bytes.push(tag);
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    bytes.extend_from_slice(payload);
}

fn fixture(path: &Path) {
    let mut b = b"JAVA PROFILE 1.0.2\0".to_vec();
    b.extend_from_slice(&8_u32.to_be_bytes());
    b.extend_from_slice(&0_u64.to_be_bytes());
    for (id, text) in [
        (1_u64, "example.Node"),
        (2, "number"),
        (3, "child"),
        (4, "payload"),
    ] {
        let mut p = id.to_be_bytes().to_vec();
        p.extend_from_slice(text.as_bytes());
        record(&mut b, 1, &p);
    }
    let mut load = 1_u32.to_be_bytes().to_vec();
    load.extend_from_slice(&100_u64.to_be_bytes());
    load.extend_from_slice(&0_u32.to_be_bytes());
    load.extend_from_slice(&1_u64.to_be_bytes());
    record(&mut b, 2, &load);
    let mut heap = vec![0xff];
    heap.extend_from_slice(&NODE.to_be_bytes());
    heap.push(0x20);
    heap.extend_from_slice(&100_u64.to_be_bytes());
    heap.extend_from_slice(&0_u32.to_be_bytes());
    for _ in 0..6 {
        heap.extend_from_slice(&0_u64.to_be_bytes());
    }
    heap.extend_from_slice(&24_u32.to_be_bytes());
    heap.extend_from_slice(&0_u16.to_be_bytes());
    heap.extend_from_slice(&1_u16.to_be_bytes());
    heap.extend_from_slice(&4_u64.to_be_bytes());
    heap.push(2);
    heap.extend_from_slice(&ARRAY.to_be_bytes());
    heap.extend_from_slice(&2_u16.to_be_bytes());
    heap.extend_from_slice(&2_u64.to_be_bytes());
    heap.push(10);
    heap.extend_from_slice(&3_u64.to_be_bytes());
    heap.push(2);
    for (id, n, child) in [(NODE, 42_i32, CHILD), (CHILD, 7, NODE)] {
        heap.push(0x21);
        heap.extend_from_slice(&id.to_be_bytes());
        heap.extend_from_slice(&0_u32.to_be_bytes());
        heap.extend_from_slice(&100_u64.to_be_bytes());
        heap.extend_from_slice(&12_u32.to_be_bytes());
        heap.extend_from_slice(&n.to_be_bytes());
        heap.extend_from_slice(&child.to_be_bytes());
    }
    heap.push(0x23);
    heap.extend_from_slice(&ARRAY.to_be_bytes());
    heap.extend_from_slice(&0_u32.to_be_bytes());
    heap.extend_from_slice(&3_u32.to_be_bytes());
    heap.push(8);
    heap.extend_from_slice(&[0, 255, 127]);
    record(&mut b, 0x1c, &heap);
    record(&mut b, 0x2c, &[]);
    fs::write(path, b).unwrap();
}

struct Harness {
    _dir: TempDir,
    catalog: PathBuf,
    source: PathBuf,
}
impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.hprof");
        fixture(&source);
        Self {
            catalog: dir.path().join("catalog"),
            source,
            _dir: dir,
        }
    }
    fn command(&self, args: &[&str]) -> Output {
        // No Java/Python/Node or DuckDB executable can be found by the child.
        Command::new(env!("CARGO_BIN_EXE_heapdump"))
            .arg("--catalog-dir")
            .arg(&self.catalog)
            .args(["--format", "json", "--quiet"])
            .args(args)
            .env("PATH", "/nonexistent-runtime-environment")
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        let output = self.command(args);
        assert!(
            output.status.success(),
            "args={args:?} stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["code"], "OK");
        value["data"].clone()
    }
    fn import(&self) -> Value {
        self.ok(&[
            "import",
            self.source.to_str().unwrap(),
            "--name",
            "prod",
            "--standalone",
        ])
    }
}

#[test]
fn import_reopen_query_arrays_without_source_or_runtime_environment() {
    let h = Harness::new();
    let imported = h.import();
    assert_eq!(imported["reused"], false);
    let native_path = imported["dump"]["database_path"].as_str().unwrap();
    assert!(native_path.ends_with(".heap"));
    assert_eq!(&fs::read(native_path).unwrap()[..8], b"RHEAP005");
    let listed = h.ok(&["list"]);
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    fs::remove_file(&h.source).unwrap();
    let info = h.ok(&["info", "prod"]);
    assert_eq!(info["snapshot_count"], 1);
    let histogram = h.ok(&["histogram", "prod"]);
    assert!(
        histogram["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["class_name"] == "example.Node")
    );
    let object = h.ok(&["object", "prod", "--id", &format!("0x{NODE:x}")]);
    assert!(object.to_string().contains(&NODE.to_string()));
    let fields = h.ok(&["fields", "prod", "--id", &NODE.to_string()]);
    assert!(fields.to_string().contains("42"));
    let array = h.ok(&["array", "prod", "--id", &ARRAY.to_string()]);
    let text = array.to_string();
    assert!(text.contains("127"));
    assert!(text.contains("-1"));
    let path = h.ok(&["path", "prod", "--id", &CHILD.to_string()]);
    assert_eq!(path["status"], "found");
    h.ok(&["dominators", "prod"]);
    h.ok(&["summary", "prod"]);
    let database = imported["dump"]["database_path"].as_str().unwrap();
    h.ok(&["summary", database]);
    h.ok(&["remove", "prod"]);
    assert!(Path::new(database).is_file());
    h.ok(&["register", database, "--name", "restored"]);
    h.ok(&["summary", "restored"]);
}

#[test]
fn repeated_import_reuses_database_and_bad_force_preserves_old_results() {
    let h = Harness::new();
    let first = h.import();
    let second = h.import();
    assert_eq!(second["reused"], true);
    assert_eq!(first["dump"]["id"], second["dump"]["id"]);
    let path = first["dump"]["database_path"].as_str().unwrap();
    fs::write(&h.source, b"invalid HPROF").unwrap();
    let output = h.command(&[
        "import",
        h.source.to_str().unwrap(),
        "--force",
        "--output",
        path,
    ]);
    assert!(!output.status.success());
    assert!(Path::new(path).exists());
    h.ok(&["summary", "prod"]);
    let list = h.ok(&["list"]);
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
}

#[test]
fn query_languages_reach_common_ir_and_errors_keep_envelope() {
    let h = Harness::new();
    h.import();
    h.ok(&["query", "prod", "--sql", "SELECT * FROM histogram LIMIT 10"]);
    h.ok(&["query", "prod", "--oql", "SELECT * FROM example.Node"]);
    let ir = h.ok(&[
        "query",
        "missing",
        "--sql",
        "SELECT * FROM objects",
        "--explain-ir",
    ]);
    assert_eq!(ir["source"]["kind"], "table");
    let output = h.command(&["query", "prod", "--sql", "DELETE FROM objects"]);
    assert!(!output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_ne!(value["code"], "OK");
    assert!(value["data"].is_null());
    let output = h.command(&["object", "prod"]);
    assert_eq!(output.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["code"], "INVALID_ARGUMENTS");
}

#[test]
fn extended_query_frontends_execute_against_reopened_storage_without_source() {
    let h = Harness::new();
    h.import();
    fs::remove_file(&h.source).unwrap();
    let count = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT count(*) AS n FROM example.Node",
    ]);
    // Missing java.lang.Class must not make the represented class its own instance.
    assert_eq!(count["items"], serde_json::json!([{"n":"2"}]));
    let chain = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT n.child.number AS value FROM OBJECTS 0x8000000000001000, 0x8000000000001010 n WHERE n.child.number > 9L ORDER BY n.child.number",
    ]);
    assert_eq!(chain["items"], serde_json::json!([{"value":"42"}]));
    let grouped = h.ok(&[
        "query", "prod", "--oql",
        "SELECT n.child.number AS value, count(*) AS n FROM example.Node n GROUP BY n.child.number ORDER BY n.child.number",
    ]);
    assert_eq!(
        grouped["items"],
        serde_json::json!([{"value":"7","n":"1"},{"value":"42","n":"1"}])
    );
    let regex = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT * FROM example.Node n WHERE n.@clazz.name LIKE 'Node'",
    ]);
    assert_eq!(regex["items"], serde_json::json!([]));
    let sql = h.ok(&[
        "query",
        "prod",
        "--sql",
        "SELECT id FROM objects WHERE id IN (9223372036854779904, NULL) AND id BETWEEN 9223372036854779904 AND 9223372036854779920",
    ]);
    assert_eq!(sql["items"], serde_json::json!([{"id":NODE.to_string()}]));
    let unknown = h.ok(&[
        "query",
        "prod",
        "--sql",
        "SELECT id FROM objects WHERE id NOT IN (9223372036854779904, NULL)",
    ]);
    assert_eq!(unknown["items"], serde_json::json!([]));
}

#[test]
fn several_field_projections_keep_object_identity_across_reference_cycles() {
    let h = Harness::new();
    h.import();
    fs::remove_file(&h.source).unwrap();
    let data=h.ok(&["query","prod","--oql",
        "SELECT n.number AS value, n.child.child.number AS cycle, n.child.number AS child, n.@objectAddress AS address FROM example.Node n ORDER BY n.number"]);
    assert_eq!(
        data["items"],
        serde_json::json!([
            {"value":"7","child":"42","cycle":"7","address": CHILD.to_string()},
            {"value":"42","child":"7","cycle":"42","address": NODE.to_string()},
        ])
    );
}

#[test]
fn indexed_class_scan_matches_table_filter_and_preserves_relative_pages() {
    let h = Harness::new();
    h.import();
    fs::remove_file(&h.source).unwrap();
    let indexed = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT n.@objectAddress AS address FROM example.Node n",
    ]);
    let scanned = h.ok(&[
        "query",
        "prod",
        "--sql",
        "SELECT id AS address FROM objects WHERE class_name = 'example.Node'",
    ]);
    assert_eq!(indexed["items"], scanned["items"]);
    assert_eq!(
        indexed["items"],
        serde_json::json!([
        {"address": NODE.to_string()}, {"address": CHILD.to_string()}])
    );
    let page = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT n.@objectAddress AS address FROM example.Node n",
        "--limit",
        "1",
        "--offset",
        "1",
    ]);
    assert_eq!(
        page["items"],
        serde_json::json!([{"address": CHILD.to_string()}])
    );
    assert_eq!(page["truncated"], false);
}

#[test]
fn java_strings_with_unpaired_surrogates_are_not_lossily_equal_in_queries() {
    let h = Harness::new();
    let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
    bytes.extend_from_slice(&8u32.to_be_bytes());
    bytes.extend_from_slice(&0u64.to_be_bytes());
    for (id, name) in [(1u64, "java.lang.String"), (2, "value")] {
        let mut p = id.to_be_bytes().to_vec();
        p.extend_from_slice(name.as_bytes());
        record(&mut bytes, 1, &p);
    }
    let mut load = 1u32.to_be_bytes().to_vec();
    load.extend_from_slice(&100u64.to_be_bytes());
    load.extend_from_slice(&0u32.to_be_bytes());
    load.extend_from_slice(&1u64.to_be_bytes());
    record(&mut bytes, 2, &load);
    let mut heap = Vec::new();
    for id in [1000u64, 1010] {
        heap.push(0xff);
        heap.extend_from_slice(&id.to_be_bytes());
    }
    heap.push(0x20);
    heap.extend_from_slice(&100u64.to_be_bytes());
    heap.extend_from_slice(&0u32.to_be_bytes());
    for _ in 0..6 {
        heap.extend_from_slice(&0u64.to_be_bytes());
    }
    heap.extend_from_slice(&16u32.to_be_bytes());
    heap.extend_from_slice(&0u16.to_be_bytes());
    heap.extend_from_slice(&0u16.to_be_bytes());
    heap.extend_from_slice(&1u16.to_be_bytes());
    heap.extend_from_slice(&2u64.to_be_bytes());
    heap.push(2);
    for (id, array, unit) in [(1000u64, 2000u64, 0xd800u16), (1010, 2010, 0xfffd)] {
        heap.push(0x21);
        heap.extend_from_slice(&id.to_be_bytes());
        heap.extend_from_slice(&0u32.to_be_bytes());
        heap.extend_from_slice(&100u64.to_be_bytes());
        heap.extend_from_slice(&8u32.to_be_bytes());
        heap.extend_from_slice(&array.to_be_bytes());
        heap.push(0x23);
        heap.extend_from_slice(&array.to_be_bytes());
        heap.extend_from_slice(&0u32.to_be_bytes());
        heap.extend_from_slice(&1u32.to_be_bytes());
        heap.push(5);
        heap.extend_from_slice(&unit.to_be_bytes());
    }
    record(&mut bytes, 0x1c, &heap);
    record(&mut bytes, 0x2c, &[]);
    fs::write(&h.source, bytes).unwrap();
    h.import();
    fs::remove_file(&h.source).unwrap();
    assert!(h.ok(&["object", "prod", "--id", "1000"])["display"].is_null());
    assert_eq!(h.ok(&["object", "prod", "--id", "1010"])["display"], "�");
    assert_eq!(
        h.ok(&["array", "prod", "--id", "2000"])["items"][0]["value"],
        "55296"
    );
    let invalid = h.command(&[
        "query",
        "prod",
        "--oql",
        "SELECT toString(s) AS value FROM java.lang.String s",
    ]);
    assert!(!invalid.status.success());
    assert!(
        String::from_utf8_lossy(&invalid.stdout).contains("complete object display is unavailable")
    );
    let valid = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT toString(s) AS value FROM OBJECTS 0x3f2 s",
    ]);
    assert_eq!(valid["items"], serde_json::json!([{"value":"�"}]));
}

#[test]
fn depth_limits_are_explicit_and_do_not_mean_unreachable() {
    let h = Harness::new();
    h.import();
    let output = h.command(&[
        "path",
        "prod",
        "--id",
        &CHILD.to_string(),
        "--max-depth",
        "0",
    ]);
    assert_eq!(output.status.code(), Some(3));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["code"], "QUERY_TRUNCATED");
    assert_eq!(value["data"]["status"], "depth_limit");
}

#[test]
fn opaque_object_context_preserves_wildcards_columns_and_reference_function_fallback() {
    let h = Harness::new();
    h.import();
    fs::remove_file(&h.source).unwrap();
    let oql = h.ok(&["query", "prod", "--oql", "SELECT * FROM example.Node"]);
    let sql = h.ok(&[
        "query",
        "prod",
        "--sql",
        "SELECT * FROM objects WHERE class_name = 'example.Node' AND kind = 'instance'",
    ]);
    assert_eq!(oql["items"], sql["items"]);
    for item in oql["items"].as_array().unwrap() {
        for internal in ["source_context", "__dense", "__object_source"] {
            assert!(item.get(internal).is_none());
        }
    }
    let alias = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT n.number AS source_context FROM example.Node n ORDER BY n.number",
    ]);
    assert_eq!(
        alias["items"],
        serde_json::json!([{"source_context":"7"},{"source_context":"42"}])
    );
    let size = h.ok(&["object", "prod", "--id", &NODE.to_string()])["shallow_size"].clone();
    let fallback = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT shallowSize(n.child) AS child_size FROM example.Node n ORDER BY n.number",
    ]);
    assert_eq!(
        fallback["items"],
        serde_json::json!([{"child_size":size},{"child_size":size}])
    );
    for table in ["refs", "roots", "histogram"] {
        let data = h.ok(&[
            "query",
            "prod",
            "--sql",
            &format!("SELECT * FROM {table} LIMIT 1"),
        ]);
        for item in data["items"].as_array().unwrap() {
            assert!(item.get("source_context").is_none());
            assert!(item.get("__edgeindex").is_none());
        }
    }
}

#[test]
fn typed_instance_fields_and_stored_statics_keep_legacy_query_values_without_source() {
    let h = Harness::new();
    let definitions = [
        (2u64, "reference", 2u8),
        (3, "flag", 4),
        (4, "character", 5),
        (5, "tiny", 8),
        (6, "small", 9),
        (7, "integer", 10),
        (8, "minimum", 11),
        (9, "maximum", 11),
        (10, "single", 6),
        (11, "double_value", 7),
    ];
    let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
    bytes.extend(8u32.to_be_bytes());
    bytes.extend(0u64.to_be_bytes());
    for (id, text) in [(1, "example.Typed"), (12, "static_value")]
        .into_iter()
        .chain(definitions.iter().map(|(id, name, _)| (*id, *name)))
    {
        let mut payload = id.to_be_bytes().to_vec();
        payload.extend(text.as_bytes());
        record(&mut bytes, 1, &payload);
    }
    let mut load = 1u32.to_be_bytes().to_vec();
    load.extend(100u64.to_be_bytes());
    load.extend(0u32.to_be_bytes());
    load.extend(1u64.to_be_bytes());
    record(&mut bytes, 2, &load);
    let mut heap = vec![0xff];
    heap.extend(NODE.to_be_bytes());
    heap.push(0x20);
    heap.extend(100u64.to_be_bytes());
    heap.extend(0u32.to_be_bytes());
    for _ in 0..6 {
        heap.extend(0u64.to_be_bytes());
    }
    heap.extend(64u32.to_be_bytes());
    heap.extend(0u16.to_be_bytes());
    heap.extend(1u16.to_be_bytes());
    heap.extend(12u64.to_be_bytes());
    heap.push(7);
    heap.extend(f64::INFINITY.to_bits().to_be_bytes());
    heap.extend((definitions.len() as u16).to_be_bytes());
    for (name, _, tag) in definitions {
        heap.extend(name.to_be_bytes());
        heap.push(tag);
    }
    let mut values = u64::MAX.to_be_bytes().to_vec();
    values.push(1);
    values.extend(0xd800u16.to_be_bytes());
    values.push(128);
    values.extend(i16::MIN.to_be_bytes());
    values.extend(i32::MIN.to_be_bytes());
    values.extend(i64::MIN.to_be_bytes());
    values.extend(i64::MAX.to_be_bytes());
    values.extend((-0.0f32).to_bits().to_be_bytes());
    values.extend(0xfff8000000005678u64.to_be_bytes());
    heap.push(0x21);
    heap.extend(NODE.to_be_bytes());
    heap.extend(0u32.to_be_bytes());
    heap.extend(100u64.to_be_bytes());
    heap.extend((values.len() as u32).to_be_bytes());
    heap.extend(values);
    record(&mut bytes, 0x1c, &heap);
    record(&mut bytes, 0x2c, &[]);
    fs::write(&h.source, bytes).unwrap();
    h.import();
    fs::remove_file(&h.source).unwrap();
    let result=h.ok(&["query","prod","--oql","SELECT n.reference AS ref, n.flag AS flag, n.character AS character, n.tiny AS tiny, n.small AS small, n.integer AS integer, n.minimum AS minimum, n.maximum AS maximum, n.single AS single, n.double_value AS double_value FROM example.Typed n"]);
    let row = &result["items"][0];
    assert_eq!(row["ref"], u64::MAX.to_string());
    assert_eq!(row["flag"], true);
    assert_eq!(row["character"], "55296");
    assert_eq!(row["tiny"], "-128");
    assert_eq!(row["small"], "-32768");
    assert_eq!(row["integer"], i32::MIN.to_string());
    assert_eq!(row["minimum"], i64::MIN.to_string());
    assert_eq!(row["maximum"], i64::MAX.to_string());
    assert_eq!(
        row["single"].as_f64().unwrap().to_bits(),
        (-0.0f64).to_bits()
    );
    assert_eq!(
        row["double_value"],
        serde_json::json!({"type":"float64","value":"NaN"})
    );
    let fields = h.ok(&["fields", "prod", "--id", &NODE.to_string()]);
    let legacy = fields["items"].as_array().unwrap();
    assert_eq!(legacy[0]["value"]["value"], row["ref"]);
    assert_eq!(legacy[2]["value"]["value"], row["character"]);
    assert_eq!(legacy[8]["value"]["value"], "-0");
    assert_eq!(legacy[9]["value"]["value"], "NaN");
    let stored = h.ok(&[
        "query",
        "prod",
        "--oql",
        "SELECT c.static_value AS value FROM OBJECTS 0x64 c",
    ]);
    assert_eq!(
        stored["items"],
        serde_json::json!([{"value":{"type":"float64","value":"inf"}}])
    );
}

#[test]
fn experimental_parallel_import_matches_serial_bytes_and_reopens_without_source() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("large.hprof");
    let count = 64_u32 * 1024 * 1024;
    let mut file = fs::File::create(&source).unwrap();
    file.write_all(b"JAVA PROFILE 1.0.2\0").unwrap();
    file.write_all(&4_u32.to_be_bytes()).unwrap();
    file.write_all(&0_u64.to_be_bytes()).unwrap();
    file.write_all(&[0x1c]).unwrap();
    file.write_all(&0_u32.to_be_bytes()).unwrap();
    file.write_all(&(count + 14).to_be_bytes()).unwrap();
    file.write_all(&[0x23]).unwrap();
    file.write_all(&1_u32.to_be_bytes()).unwrap();
    file.write_all(&0_u32.to_be_bytes()).unwrap();
    file.write_all(&count.to_be_bytes()).unwrap();
    file.write_all(&[8]).unwrap();
    file.seek(SeekFrom::Current(i64::from(count))).unwrap();
    file.write_all(&[0x2c, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    drop(file);
    let serial = dir.path().join("serial.heap");
    let parallel = dir.path().join("parallel.heap");
    for (index, output) in [&serial, &parallel].into_iter().enumerate() {
        let mut command = Command::new(env!("CARGO_BIN_EXE_heapdump"));
        command
            .arg("--catalog-dir")
            .arg(dir.path().join(format!("catalog-{index}")))
            .args(["--format", "json", "--quiet", "import"])
            .arg(&source)
            .arg("--output")
            .arg(output);
        if index == 1 {
            command.arg("--parallel-import");
        } else {
            command.arg("--standalone");
        }
        let response = command.output().unwrap();
        assert!(
            response.status.success(),
            "{}",
            String::from_utf8_lossy(&response.stderr)
        );
        let value: Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(value["data"]["reused"], false);
    }
    assert_eq!(
        fs::metadata(&serial).unwrap().len(),
        fs::metadata(&parallel).unwrap().len()
    );
    let mut left = fs::File::open(&serial).unwrap();
    let mut right = fs::File::open(&parallel).unwrap();
    let mut a = vec![0; 65536];
    let mut b = vec![0; 65536];
    loop {
        let count = left.read(&mut a).unwrap();
        if count == 0 {
            break;
        }
        right.read_exact(&mut b[..count]).unwrap();
        assert_eq!(a[..count], b[..count]);
    }
    fs::remove_file(source).unwrap();
    let response = Command::new(env!("CARGO_BIN_EXE_heapdump"))
        .arg("--catalog-dir")
        .arg(dir.path().join("empty-catalog"))
        .args(["--format", "json", "--quiet", "summary"])
        .arg(&parallel)
        .env("PATH", "/nonexistent")
        .env("JAVA_HOME", "/nonexistent")
        .output()
        .unwrap();
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stderr)
    );
    let value: Value = serde_json::from_slice(&response.stdout).unwrap();
    assert_eq!(value["data"]["object_count"], "1");
}

#[test]
fn copy_first_and_parallel_decoding_preserve_complete_native_files() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source.hprof");
    fixture(&source);
    let modes: &[(&str, &[&str])] = &[
        ("standalone", &["--standalone"]),
        ("hash-first", &["--parallel-import"]),
        ("workers2", &["--standalone", "--parse-threads", "2"]),
        ("workers4", &["--standalone", "--parse-threads", "4"]),
        ("copy", &["--copy-first"]),
        ("copy2", &["--copy-first", "--parse-threads", "2"]),
        ("copy4", &["--copy-first", "--parse-threads", "4"]),
        ("overlap2", &["--parallel-import", "--parse-threads", "2"]),
    ];
    let mut reference = None;
    let mut databases = Vec::new();
    for (label, flags) in modes {
        let database = dir.path().join(format!("{label}.heap"));
        let output = Command::new(env!("CARGO_BIN_EXE_heapdump"))
            .arg("--catalog-dir")
            .arg(dir.path().join(format!("catalog-{label}")))
            .args(["--format", "json", "import"])
            .arg(&source)
            .arg("--output")
            .arg(&database)
            .args(*flags)
            .env("PATH", "/nonexistent")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{label}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["data"]["reused"], false);
        if *label == "standalone" {
            assert!(
                String::from_utf8_lossy(&output.stderr)
                    .contains("Copying and hashing controlled source")
            );
        }
        let bytes = fs::read(&database).unwrap();
        if let Some(expected) = &reference {
            assert_eq!(&bytes, expected, "{label}");
        } else {
            reference = Some(bytes);
        }
        databases.push(database);
    }
    fs::remove_file(source).unwrap();
    for database in databases {
        let response = Command::new(env!("CARGO_BIN_EXE_heapdump"))
            .arg("--catalog-dir")
            .arg(dir.path().join("empty-catalog"))
            .args(["--format", "json", "--quiet", "query"])
            .arg(database)
            .args([
                "--oql",
                "SELECT n.number AS number FROM example.Node n ORDER BY n.number",
            ])
            .env("PATH", "/nonexistent")
            .output()
            .unwrap();
        assert!(
            response.status.success(),
            "{}",
            String::from_utf8_lossy(&response.stdout)
        );
        let result: Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(
            result["data"]["items"],
            serde_json::json!([{"number":"7"},{"number":"42"}])
        );
    }
}

#[test]
fn indexed_instances_and_streamed_rankings_match_individual_objects() {
    let h = Harness::new();
    h.import();
    fs::remove_file(&h.source).unwrap();
    let mut expected = Vec::new();
    for id in [100, NODE, CHILD, ARRAY] {
        let object = h.ok(&["object", "prod", "--id", &id.to_string()]);
        assert_eq!(
            object,
            h.ok(&["object", "prod", "--include-weak", "--id", &id.to_string()])
        );
        if !object["retained_size"].is_null() {
            expected.push(object);
        }
    }
    expected.sort_by_key(|v| {
        (
            std::cmp::Reverse(v["retained_size"].as_str().unwrap().parse::<u64>().unwrap()),
            v["id"].as_str().unwrap().parse::<u64>().unwrap(),
        )
    });
    let report = h.ok(&["report", "prod", "--limit", "2"]);
    assert_eq!(
        report["retained_candidates"],
        serde_json::json!(&expected[..2])
    );
    assert_eq!(report["reachable_count"], expected.len().to_string());
    let node_id = NODE.to_string();
    let filtered = expected
        .iter()
        .filter(|r| r["dominator_id"] == node_id)
        .collect::<Vec<_>>();
    assert!(!filtered.is_empty());
    for offset in 0..=filtered.len() {
        let page = h.ok(&[
            "dominators",
            "prod",
            "--parent-id",
            &NODE.to_string(),
            "--limit",
            "1",
            "--offset",
            &offset.to_string(),
        ]);
        assert_eq!(
            page["items"],
            serde_json::json!(filtered.iter().skip(offset).take(1).collect::<Vec<_>>())
        );
        assert_eq!(page["truncated"], offset + 1 < filtered.len());
    }
    for (offset, id) in [(0, NODE), (1, CHILD)] {
        let page = h.ok(&[
            "instances",
            "prod",
            "--class-id",
            "100",
            "--limit",
            "1",
            "--offset",
            &offset.to_string(),
        ]);
        assert_eq!(
            page["items"][0],
            h.ok(&["object", "prod", "--id", &id.to_string()])
        );
        assert_eq!(page["truncated"], offset == 0);
    }
    assert_eq!(
        h.ok(&["instances", "prod", "--class-id", "100", "--offset", "42"])["items"],
        serde_json::json!([])
    );
}

#[test]
fn preview_matches_persisted_histogram_without_opening_catalog() {
    let h = Harness::new();
    let input = h.source.to_str().unwrap();
    let preview = h.ok(&["preview", input]);
    let filtered = h.ok(&["preview", input, "--search", "Node"]);
    let page = h.ok(&["preview", input, "--offset", "1", "--limit", "1"]);
    assert!(
        !h.command(&["preview", input, "--snapshot", "1"])
            .status
            .success()
    );
    assert!(!h.catalog.exists());
    h.import();
    assert_eq!(preview, h.ok(&["histogram", "prod"]));
    assert_eq!(filtered, h.ok(&["histogram", "prod", "--search", "Node"]));
    assert_eq!(
        page,
        h.ok(&["histogram", "prod", "--offset", "1", "--limit", "1"])
    );
}

#[test]
fn default_index_reopens_reuses_and_rejects_stale_sources() {
    let h = Harness::new();
    let src = h.source.to_str().unwrap();
    let args = ["import", src, "--name", "quick", "--parse-threads", "2"];
    let first = h.ok(&args);
    let db = first["dump"]["database_path"].as_str().unwrap();
    assert_eq!(&fs::read(db).unwrap()[..8], b"RHEAP006");
    assert_eq!(first["reused"], false);
    assert_eq!(h.ok(&args)["reused"], true);
    let info = h.ok(&["info", "quick"]);
    assert_eq!(info["storage_mode"], "quick-index");
    assert!(info["source_sha256"].is_null());
    assert!(
        info["external"]["fingerprint"]
            .as_str()
            .unwrap()
            .starts_with("sample-xxh64-v1:")
    );
    h.import();
    for (command, id) in [("fields", NODE), ("array", ARRAY)] {
        let id = id.to_string();
        assert_eq!(
            h.ok(&[command, db, "--id", &id]),
            h.ok(&[command, "prod", "--id", &id])
        );
    }
    let other = h.source.with_extension("copy");
    fs::copy(&h.source, &other).unwrap();
    assert_eq!(h.ok(&["import", other.to_str().unwrap()])["reused"], false);
    let mut replacement = fs::read(&h.source).unwrap();
    replacement[24] ^= 1; // change only the HPROF timestamp
    fs::write(&h.source, replacement).unwrap();
    assert!(!h.command(&["summary", db]).status.success());
    let rebuilt = h.ok(&["import", src, "--name", "quick", "--force"]);
    assert_eq!(rebuilt["dump"]["id"], first["dump"]["id"]);
    assert_eq!(rebuilt["reused"], false);
    h.ok(&["summary", db]);
    fs::remove_file(&h.source).unwrap();
    assert!(!h.command(&["info", db]).status.success());
    h.ok(&["remove", "quick", "--delete-database"]);
    assert!(!Path::new(db).exists());
    h.ok(&["summary", "prod"]);
}
