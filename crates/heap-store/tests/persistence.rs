#![allow(clippy::unwrap_used)]

use std::path::Path;

use heap_model::{
    FieldValue, GcRoot, Header, HeapClass, HeapDump, HeapObject, HeapValue, Reference, Snapshot,
};
use heap_query::{BinaryOp, Expr, Function, Literal, Projection, Query, Source};
use heap_store::{Database, StoreError};
use serde_json::json;
use tempfile::TempDir;

fn object(id: u64) -> HeapObject {
    HeapObject {
        id,
        class_id: 100,
        kind: "instance".into(),
        shallow_size: 24,
        file_offset: 0,
        array_length: None,
        primitive_type: None,
        fields: Vec::new(),
        display: None,
    }
}

fn fixture(source: &Path) -> HeapDump {
    let mut snapshot = Snapshot::default();
    snapshot.classes.insert(
        100,
        HeapClass {
            id: 100,
            name: "example.Node".into(),
            super_id: 0,
            loader_id: 0,
            instance_size: 24,
            fields: Vec::new(),
            static_fields: Vec::new(),
        },
    );
    let big = u64::MAX - 1;
    for id in [1, 2, 3, big] {
        snapshot.objects.insert(id, object(id));
    }
    snapshot
        .objects
        .get_mut(&big)
        .unwrap()
        .fields
        .push(FieldValue {
            name: "weight".into(),
            declaring_class_id: 100,
            value: HeapValue {
                type_name: "long".into(),
                value: "9223372036854775807".into(),
            },
        });

    for (id, number, wide, flag, child, code, ratio) in [
        (1, "7", "9223372036854775807", "false", "0", "65", "1.5"),
        (2, "42", "9", "true", "1", "66", "2.25"),
    ] {
        let object = snapshot.objects.get_mut(&id).unwrap();
        for (name, type_name, value) in [
            ("number", "int", number),
            ("wide", "long", wide),
            ("flag", "boolean", flag),
            ("child", "object", child),
            ("code", "char", code),
            ("ratio", "float", ratio),
        ] {
            object.fields.push(FieldValue {
                name: name.into(),
                declaring_class_id: 100,
                value: HeapValue {
                    type_name: type_name.into(),
                    value: value.into(),
                },
            });
        }
    }
    snapshot.objects.get_mut(&big).unwrap().display = Some("中文,\"quote\"\n🦀".into());
    snapshot.roots.push(GcRoot {
        object_id: 1,
        kind: "jni_global".into(),
        thread_serial: None,
        frame_number: None,
    });
    snapshot.roots.push(GcRoot {
        object_id: 1,
        kind: "system_class".into(),
        thread_serial: None,
        frame_number: None,
    });
    snapshot.roots.push(GcRoot {
        object_id: 3,
        kind: "unreachable".into(),
        thread_serial: None,
        frame_number: None,
    });
    snapshot.references = vec![
        Reference {
            source: 1,
            target: 2,
            label: "left".into(),
            strength: "strong".into(),
        },
        Reference {
            source: 1,
            target: 2,
            label: "right".into(),
            strength: "strong".into(),
        },
        Reference {
            source: 2,
            target: 1,
            label: "cycle".into(),
            strength: "strong".into(),
        },
        Reference {
            source: 1,
            target: 3,
            label: "referent".into(),
            strength: "weak".into(),
        },
    ];
    let mut bytes = Vec::new();
    type ArrayFixture<'a> = (&'a str, u8, Vec<u8>, Vec<&'a str>);
    let values: Vec<ArrayFixture<'_>> = vec![
        ("boolean", 4, vec![0, 1], vec!["false", "true"]),
        (
            "char",
            5,
            [0u16, 0xd800]
                .into_iter()
                .flat_map(u16::to_be_bytes)
                .collect(),
            vec!["0", "55296"],
        ),
        (
            "float",
            6,
            [f32::NAN, f32::INFINITY]
                .into_iter()
                .flat_map(f32::to_be_bytes)
                .collect(),
            vec!["NaN", "inf"],
        ),
        (
            "double",
            7,
            [-0f64, f64::NEG_INFINITY]
                .into_iter()
                .flat_map(f64::to_be_bytes)
                .collect(),
            vec!["-0", "-inf"],
        ),
        ("byte", 8, vec![128, 127], vec!["-128", "127"]),
        (
            "short",
            9,
            [i16::MIN, i16::MAX]
                .into_iter()
                .flat_map(i16::to_be_bytes)
                .collect(),
            vec!["-32768", "32767"],
        ),
        (
            "int",
            10,
            [i32::MIN, i32::MAX]
                .into_iter()
                .flat_map(i32::to_be_bytes)
                .collect(),
            vec!["-2147483648", "2147483647"],
        ),
        (
            "long",
            11,
            [i64::MIN, i64::MAX]
                .into_iter()
                .flat_map(i64::to_be_bytes)
                .collect(),
            vec!["-9223372036854775808", "9223372036854775807"],
        ),
    ];
    for (i, (name, tag, payload, _)) in values.into_iter().enumerate() {
        let id = 10 + i as u64;
        let offset = bytes.len() as u64;
        bytes.push(0x23);
        bytes.extend(id.to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
        bytes.extend(2u32.to_be_bytes());
        bytes.push(tag);
        bytes.extend(payload);
        let mut o = object(id);
        o.kind = "primitive_array".into();
        o.file_offset = offset;
        o.array_length = Some(2);
        o.primitive_type = Some(name.into());
        snapshot.objects.insert(id, o);
    }
    let id = 20u64;
    let offset = bytes.len() as u64;
    bytes.push(0x22);
    bytes.extend(id.to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(3u32.to_be_bytes());
    bytes.extend(100u64.to_be_bytes());
    for value in [1u64, 0, big] {
        bytes.extend(value.to_be_bytes());
    }
    let mut o = object(id);
    o.kind = "object_array".into();
    o.file_offset = offset;
    o.array_length = Some(3);
    snapshot.objects.insert(id, o);
    std::fs::write(source, bytes).unwrap();
    HeapDump {
        header: Header {
            version: "JAVA PROFILE 1.0.2".into(),
            id_size: 8,
            timestamp_ms: 0,
        },
        snapshots: vec![snapshot],
    }
}

fn create() -> (TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let path = dir.path().join("heap.duckdb");
    let dump = fixture(&source);
    let db = Database::create(&path, &source, &"a".repeat(64), &dump, &|| false).unwrap();
    drop(db);
    (dir, source, path)
}

#[test]
fn reopen_and_query_all_payloads_without_source() {
    let (_dir, source, path) = create();
    std::fs::remove_file(source).unwrap();
    let db = Database::open(&path).unwrap();
    assert_eq!(db.metadata().unwrap().snapshot_count, 1);
    let expected = [
        vec!["false", "true"],
        vec!["0", "55296"],
        vec!["NaN", "inf"],
        vec!["-0", "-inf"],
        vec!["-128", "127"],
        vec!["-32768", "32767"],
        vec!["-2147483648", "2147483647"],
        vec!["-9223372036854775808", "9223372036854775807"],
    ];
    for (i, expected) in expected.into_iter().enumerate() {
        let value = db
            .query("array", &json!({"object_id":(10+i).to_string()}))
            .unwrap();
        assert_eq!(
            value["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["value"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
    let value = db
        .query("array", &json!({"object_id":"20","start":1,"limit":2}))
        .unwrap();
    assert_eq!(value["items"][0]["value"], "0");
    assert_eq!(value["items"][1]["value"], (u64::MAX - 1).to_string());
    let value = db
        .query("object", &json!({"object_id":(u64::MAX-1).to_string()}))
        .unwrap();
    assert_eq!(value["id"], (u64::MAX - 1).to_string());
    assert_eq!(value["display"], "中文,\"quote\"\n🦀");
    let fields = db
        .query("fields", &json!({"object_id":(u64::MAX-1).to_string()}))
        .unwrap();
    assert_eq!(fields["items"][0]["value"]["value"], "9223372036854775807");
}

#[test]
fn persisted_analysis_duplicates_and_weak_policy_are_correct() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    assert_eq!(
        db.query("summary", &json!({})).unwrap()["reachable_count"],
        "2"
    );
    assert_eq!(
        db.query("summary", &json!({"include_weak":true})).unwrap()["reachable_count"],
        "3"
    );
    let incoming = db
        .query("refs", &json!({"object_id":"2","direction":"in"}))
        .unwrap();
    assert_eq!(incoming["items"].as_array().unwrap().len(), 2);
    let path_result = db.query("path", &json!({"object_id":"2"})).unwrap();
    assert_eq!(path_result["status"], "found");
    assert_eq!(path_result["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(
        db.query("path", &json!({"object_id":"3"})).unwrap()["status"],
        "unreachable"
    );
    assert_eq!(
        db.query("path", &json!({"object_id":"3","include_weak":true}))
            .unwrap()["status"],
        "found"
    );
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(
        db.query("summary", &json!({"include_weak":true})).unwrap()["reachable_count"],
        "3"
    );
}

#[test]
fn query_pagination_and_invalid_parameters_are_explicit() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let page = db
        .query("instances", &json!({"class_id":"100","limit":2}))
        .unwrap();
    assert_eq!(page["truncated"], true);
    assert_eq!(page["next_offset"], "2");
    assert!(
        db.query("array", &json!({"object_id":"20","start":4}))
            .is_err()
    );
    assert!(db.query("summary", &json!({"snapshot_index":1})).is_err());
    assert!(
        db.query("refs", &json!({"object_id":"1","direction":"delete"}))
            .is_err()
    );
    assert!(
        db.query("histogram", &json!({"sort":"name; DROP TABLE metadata"}))
            .is_err()
    );
    assert!(db.query("summary", &json!({"limit":0})).is_err());
    assert_eq!(
        db.query("path", &json!({"object_id":"2","max_depth":0}))
            .unwrap()["status"],
        "depth_limit"
    );
    assert_eq!(
        db.query("path", &json!({"object_id":"2","max_visited":1}))
            .unwrap()["status"],
        "visit_limit"
    );
}

#[test]
fn snapshot_ids_are_isolated_in_one_database() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let mut dump = fixture(&source);
    let mut other = Snapshot::default();
    other.objects.insert(1, object(1));
    dump.snapshots.push(other);
    let path = dir.path().join("heap.duckdb");
    let db = Database::create(&path, &source, &"b".repeat(64), &dump, &|| false).unwrap();
    assert_eq!(db.metadata().unwrap().snapshot_count, 2);
    assert_eq!(
        db.query("summary", &json!({"snapshot_index":1})).unwrap()["object_count"],
        "1"
    );
    assert!(
        db.query("object", &json!({"snapshot_index":1,"object_id":"20"}))
            .is_err()
    );
}

#[test]
fn cancellation_existing_output_and_bad_schema_do_not_destroy_data() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let dump = fixture(&source);
    let path = dir.path().join("heap.duckdb");
    assert!(matches!(
        Database::create(&path, &source, &"c".repeat(64), &dump, &|| true),
        Err(StoreError::Cancelled)
    ));
    assert!(!path.exists());
    let db = Database::create(&path, &source, &"c".repeat(64), &dump, &|| false).unwrap();
    drop(db);
    assert!(Database::create(&path, &source, &"c".repeat(64), &dump, &|| false).is_err());
    assert!(Database::open(&path).is_ok());
    let conn = duckdb::Connection::open(&path).unwrap();
    let mut metadata =
        serde_json::to_value(Database::open(&path).unwrap().metadata().unwrap()).unwrap();
    metadata["schema_version"] = json!(999);
    conn.execute(
        "UPDATE metadata SET value=? WHERE key='metadata'",
        duckdb::params![metadata.to_string()],
    )
    .unwrap();
    drop(conn);
    assert!(matches!(
        Database::open(&path),
        Err(StoreError::InvalidDatabase(_))
    ));
}

#[test]
fn query_ir_executes_bound_literals_and_rejects_raw_sql() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let count = Query {
        source: Source::Table {
            name: "objects".into(),
        },
        projections: vec![Projection {
            expression: Expr::Function {
                name: Function::Count,
                arguments: vec![Expr::Wildcard],
            },
            alias: Some("n".into()),
        }],
        filter: None,
        group_by: Vec::new(),
        order_by: Vec::new(),
        distinct: false,
        limit: None,
        offset: 0,
    };
    assert_eq!(
        db.execute_ir(&count, &json!({})).unwrap()["items"][0]["n"],
        "13"
    );
    let query = Query {
        source: Source::Class {
            pattern: "example.Node".into(),
            regex: false,
            include_subclasses: false,
        },
        projections: vec![Projection {
            expression: Expr::Property {
                path: vec!["@objectAddress".into()],
            },
            alias: Some("id".into()),
        }],
        filter: Some(Expr::Binary {
            left: Box::new(Expr::Property {
                path: vec!["weight".into()],
            }),
            op: BinaryOp::Eq,
            right: Box::new(Expr::Literal {
                value: Literal::Integer("9223372036854775807".into()),
            }),
        }),
        group_by: Vec::new(),
        order_by: Vec::new(),
        distinct: false,
        limit: None,
        offset: 0,
    };
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"][0]["id"],
        (u64::MAX - 1).to_string()
    );
    let mut hostile = count.clone();
    hostile.source = Source::Table {
        name: "objects; DROP TABLE metadata".into(),
    };
    assert!(db.execute_ir(&hostile, &json!({})).is_err());
    assert!(
        db.query("sql", &json!({"sql":"DELETE FROM objects"}))
            .is_err()
    );
    assert_eq!(
        db.execute_ir(&count, &json!({})).unwrap()["items"][0]["n"],
        "13"
    );
}

fn class_query(projections: Vec<Projection>) -> Query {
    Query {
        source: Source::Class {
            pattern: "example.Node".into(),
            regex: false,
            include_subclasses: false,
        },
        projections,
        filter: None,
        group_by: Vec::new(),
        order_by: Vec::new(),
        distinct: false,
        limit: None,
        offset: 0,
    }
}
fn prop(name: &str) -> Expr {
    Expr::Property {
        path: vec![name.into()],
    }
}
fn project(name: &str) -> Projection {
    Projection {
        expression: prop(name),
        alias: Some(name.into()),
    }
}

#[test]
fn numeric_fields_use_types_for_comparison_order_aggregate_and_null() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let mut q = class_query(vec![project("number")]);
    q.filter = Some(Expr::Binary {
        left: Box::new(prop("number")),
        op: BinaryOp::Greater,
        right: Box::new(Expr::Literal {
            value: Literal::Integer("7".into()),
        }),
    });
    assert_eq!(
        db.execute_ir(&q, &json!({})).unwrap()["items"],
        json!([{"number":"42"}])
    );
    q.filter = None;
    q.order_by = vec![heap_query::OrderBy {
        expression: prop("number"),
        descending: false,
    }];
    q.limit = Some(2);
    assert_eq!(
        db.execute_ir(&q, &json!({})).unwrap()["items"],
        json!([{"number":"7"},{"number":"42"}])
    );
    let sum = class_query(vec![Projection {
        expression: Expr::Function {
            name: Function::Sum,
            arguments: vec![prop("wide")],
        },
        alias: Some("total".into()),
    }]);
    assert_eq!(
        db.execute_ir(&sum, &json!({})).unwrap()["items"][0]["total"],
        "9223372036854775816"
    );
    let mut q = class_query(vec![project("@objectAddress")]);
    q.filter = Some(Expr::IsNull {
        expression: Box::new(prop("child")),
        negated: false,
    });
    let value = db.execute_ir(&q, &json!({})).unwrap();
    assert!(
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["@objectAddress"] == "1")
    );
    assert!(
        !value["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["@objectAddress"] == "2")
    );
    let mut q = class_query(vec![project("flag"), project("code"), project("ratio")]);
    q.source = Source::Objects {
        ids: vec!["2".into()],
    };
    assert_eq!(
        db.execute_ir(&q, &json!({})).unwrap()["items"],
        json!([{"flag":true,"code":"66","ratio":"2.25"}])
    );
    let bad = class_query(vec![project("missing_field")]);
    assert!(db.execute_ir(&bad, &json!({})).is_err());
}

#[test]
fn ir_limit_is_a_total_window_and_cursor_is_relative_to_it() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let q = Query {
        source: Source::Table {
            name: "objects".into(),
        },
        projections: vec![project("id")],
        filter: None,
        group_by: Vec::new(),
        order_by: Vec::new(),
        distinct: false,
        limit: Some(3),
        offset: 2,
    };
    let first = db.execute_ir(&q, &json!({"limit":2})).unwrap();
    assert_eq!(first["items"], json!([{"id":"3"},{"id":"10"}]));
    assert_eq!(first["next_offset"], "2");
    let second = db.execute_ir(&q, &json!({"limit":2,"offset":2})).unwrap();
    assert_eq!(second["items"], json!([{"id":"11"}]));
    assert_eq!(second["next_offset"], serde_json::Value::Null);
    assert_eq!(
        db.execute_ir(&q, &json!({"limit":2,"offset":3})).unwrap()["items"],
        json!([])
    );
}

#[test]
fn ir_or_predicate_cannot_escape_snapshot_and_unsupported_regex_is_explicit() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let mut dump = fixture(&source);
    let mut other = Snapshot::default();
    other.objects.insert(999, object(999));
    dump.snapshots.push(other);
    let path = dir.path().join("heap.duckdb");
    let db = Database::create(&path, &source, &"d".repeat(64), &dump, &|| false).unwrap();
    let mut q = Query {
        source: Source::Table {
            name: "objects".into(),
        },
        projections: vec![project("id")],
        filter: Some(Expr::Binary {
            left: Box::new(Expr::Literal {
                value: Literal::Boolean(false),
            }),
            op: BinaryOp::Or,
            right: Box::new(Expr::Literal {
                value: Literal::Boolean(true),
            }),
        }),
        group_by: Vec::new(),
        order_by: Vec::new(),
        distinct: false,
        limit: None,
        offset: 0,
    };
    assert_eq!(
        db.execute_ir(&q, &json!({"snapshot_index":1})).unwrap()["items"],
        json!([{"id":"999"}])
    );
    q.filter = Some(Expr::Binary {
        left: Box::new(Expr::Property {
            path: vec!["display".into()],
        }),
        op: BinaryOp::RegexMatch,
        right: Box::new(Expr::Literal {
            value: Literal::String("(?=x)x".into()),
        }),
    });
    assert!(matches!(
        db.execute_ir(&q, &json!({})),
        Err(StoreError::InvalidQuery(_))
    ));
}

#[test]
fn parser_style_class_fields_are_persisted_only_once() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let mut dump = fixture(&source);
    let field = FieldValue {
        name: "payload".into(),
        declaring_class_id: 100,
        value: HeapValue {
            type_name: "object".into(),
            value: "1".into(),
        },
    };
    dump.snapshots[0]
        .classes
        .get_mut(&100)
        .unwrap()
        .static_fields = vec![field.clone()];
    let mut class = object(100);
    class.kind = "class".into();
    class.fields = vec![field];
    dump.snapshots[0].objects.insert(100, class);
    let path = dir.path().join("heap.duckdb");
    let db = Database::create(&path, &source, &"e".repeat(64), &dump, &|| false).unwrap();
    drop(db);
    let conn = duckdb::Connection::open(&path).unwrap();
    let count: u64 = conn
        .query_row(
            "SELECT count(*) FROM heap_fields WHERE object_id=100 AND name='payload'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn cancellation_during_import_rolls_back_and_removes_partial_database() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let dump = fixture(&source);
    let path = dir.path().join("cancelled.duckdb");
    let calls = AtomicUsize::new(0);
    let result = Database::create(&path, &source, &"f".repeat(64), &dump, &|| {
        calls.fetch_add(1, Ordering::Relaxed) > 5
    });
    assert!(matches!(result, Err(StoreError::Cancelled)));
    assert!(!path.exists());
    assert!(source.exists());
}

#[test]
fn oql_group_by_direct_field_has_consistent_projection_semantics() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let mut query = class_query(vec![
        project("number"),
        Projection {
            expression: Expr::Function {
                name: Function::Count,
                arguments: vec![Expr::Wildcard],
            },
            alias: Some("n".into()),
        },
    ]);
    query.source = Source::Objects {
        ids: vec!["1".into(), "2".into()],
    };
    query.group_by = vec![prop("number")];
    query.order_by = vec![heap_query::OrderBy {
        expression: prop("number"),
        descending: false,
    }];
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([{"number":"7","n":"1"},{"number":"42","n":"1"}])
    );
}

#[test]
fn to_string_requires_complete_decoded_values_for_the_whole_source() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let big = (u64::MAX - 1).to_string();
    let mut query = class_query(vec![Projection {
        expression: Expr::Function {
            name: Function::ToString,
            arguments: vec![Expr::Wildcard],
        },
        alias: Some("text".into()),
    }]);
    query.source = Source::Objects { ids: vec![big] };
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"][0]["text"],
        "中文,\"quote\"\n🦀"
    );
    query.source = Source::Objects {
        ids: vec!["1".into()],
    };
    assert!(matches!(
        db.execute_ir(&query, &json!({})),
        Err(StoreError::InvalidQuery(_))
    ));
    query.source = Source::Table {
        name: "objects".into(),
    };
    assert!(matches!(
        db.execute_ir(&query, &json!({})),
        Err(StoreError::InvalidQuery(_))
    ));

    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let mut dump = fixture(&source);
    dump.snapshots[0]
        .objects
        .get_mut(&(u64::MAX - 1))
        .unwrap()
        .display = Some("decoded prefix…".into());
    let path = dir.path().join("truncated.duckdb");
    let db = Database::create(&path, &source, &"a".repeat(64), &dump, &|| false).unwrap();
    query.source = Source::Objects {
        ids: vec![(u64::MAX - 1).to_string()],
    };
    query.filter = Some(Expr::Binary {
        left: Box::new(Expr::Function {
            name: Function::ToString,
            arguments: vec![Expr::Wildcard],
        }),
        op: BinaryOp::RegexMatch,
        right: Box::new(Expr::Literal {
            value: Literal::String(".*suffix".into()),
        }),
    });
    let error = db.execute_ir(&query, &json!({})).unwrap_err();
    assert!(matches!(error, StoreError::InvalidQuery(_)));
    assert!(error.to_string().contains("truncated"));
}

#[test]
fn oql_like_requires_full_match_and_not_a_substring() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let mut query = class_query(vec![Projection {
        expression: Expr::Wildcard,
        alias: None,
    }]);
    query.source = Source::Objects {
        ids: vec!["1".into()],
    };
    let predicate = |pattern: &str| Expr::Binary {
        left: Box::new(Expr::Property {
            path: vec!["@class".into(), "name".into()],
        }),
        op: BinaryOp::RegexMatch,
        right: Box::new(Expr::Literal {
            value: Literal::String(pattern.into()),
        }),
    };
    query.filter = Some(predicate("Node"));
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([])
    );
    query.filter = Some(predicate("example\\.Node"));
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    query.filter = Some(Expr::Unary {
        op: heap_query::UnaryOp::Not,
        expression: Box::new(predicate("Node")),
    });
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

fn chain(parts: &[&str]) -> Expr {
    Expr::Property {
        path: parts.iter().map(|part| (*part).into()).collect(),
    }
}

#[test]
fn reference_field_chains_propagate_null_and_keep_numeric_order_and_groups() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let mut dump = fixture(&source);
    // Every traversed field uses its first ordinal, even if a hidden base field
    // with the same name has an incompatible type or a different value.
    dump.snapshots[0]
        .objects
        .get_mut(&1)
        .unwrap()
        .fields
        .insert(
            0,
            FieldValue {
                name: "child".into(),
                declaring_class_id: 100,
                value: HeapValue {
                    type_name: "object".into(),
                    value: "2".into(),
                },
            },
        );
    dump.snapshots[0]
        .objects
        .get_mut(&2)
        .unwrap()
        .fields
        .push(FieldValue {
            name: "number".into(),
            declaring_class_id: 101,
            value: HeapValue {
                type_name: "int".into(),
                value: "999".into(),
            },
        });
    let path = dir.path().join("chains.duckdb");
    let db = Database::create(&path, &source, &"1".repeat(64), &dump, &|| false).unwrap();
    let mut query = class_query(vec![Projection {
        expression: chain(&["child", "number"]),
        alias: Some("value".into()),
    }]);
    query.source = Source::Objects {
        ids: vec!["1".into(), "2".into()],
    };
    query.order_by = vec![heap_query::OrderBy {
        expression: chain(&["child", "number"]),
        descending: false,
    }];
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([{"value":"7"},{"value":"42"}])
    );
    query.filter = Some(Expr::Binary {
        left: Box::new(chain(&["child", "number"])),
        op: BinaryOp::Greater,
        right: Box::new(Expr::Literal {
            value: Literal::Integer("9".into()),
        }),
    });
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([{"value":"42"}])
    );
    query.filter = None;
    query.projections = vec![Projection {
        expression: chain(&["child", "child", "number"]),
        alias: Some("value".into()),
    }];
    query.order_by.clear();
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([{"value":"7"},{"value":"42"}])
    );
    query.projections.push(Projection {
        expression: Expr::Function {
            name: Function::Count,
            arguments: vec![Expr::Wildcard],
        },
        alias: Some("n".into()),
    });
    query.group_by = vec![chain(&["child", "child", "number"])];
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([{"value":"7","n":"1"},{"value":"42","n":"1"}])
    );

    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let mut query = class_query(vec![Projection {
        expression: chain(&["child", "number"]),
        alias: Some("value".into()),
    }]);
    query.source = Source::Objects {
        ids: vec!["1".into(), "2".into()],
    };
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([{"value":null},{"value":"7"}])
    );
    query.source = Source::Objects {
        ids: vec!["1".into()],
    };
    query.projections = vec![Projection {
        expression: chain(&["child", "child", "number"]),
        alias: Some("value".into()),
    }];
    assert_eq!(
        db.execute_ir(&query, &json!({})).unwrap()["items"],
        json!([{"value":null}])
    );
}

#[test]
fn field_chains_reject_non_references_missing_fields_dangling_targets_and_depth() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    let mut query = class_query(vec![Projection {
        expression: chain(&["number", "value"]),
        alias: Some("value".into()),
    }]);
    query.source = Source::Objects {
        ids: vec!["2".into()],
    };
    assert!(
        db.execute_ir(&query, &json!({}))
            .unwrap_err()
            .to_string()
            .contains("non_reference_intermediate")
    );
    query.projections[0].expression = chain(&["child", "missing"]);
    assert!(
        db.execute_ir(&query, &json!({}))
            .unwrap_err()
            .to_string()
            .contains("missing_field")
    );
    query.projections[0].expression = Expr::Property {
        path: vec!["child".into(); 17],
    };
    assert!(
        db.execute_ir(&query, &json!({}))
            .unwrap_err()
            .to_string()
            .contains("16")
    );

    let dir = TempDir::new().unwrap();
    let source = dir.path().join("fixture.hprof");
    let mut dump = fixture(&source);
    let parent = dump.snapshots[0].objects.get_mut(&2).unwrap();
    parent
        .fields
        .iter_mut()
        .find(|field| field.name == "child")
        .unwrap()
        .value
        .value = "999".into();
    let mut foreign = Snapshot::default();
    let mut target = object(999);
    target.fields.push(FieldValue {
        name: "number".into(),
        declaring_class_id: 100,
        value: HeapValue {
            type_name: "int".into(),
            value: "1000".into(),
        },
    });
    foreign.objects.insert(999, target);
    dump.snapshots.push(foreign);
    let path = dir.path().join("dangling.duckdb");
    let db = Database::create(&path, &source, &"2".repeat(64), &dump, &|| false).unwrap();
    query.projections[0].expression = chain(&["child", "number"]);
    assert!(
        db.execute_ir(&query, &json!({"snapshot_index":0}))
            .unwrap_err()
            .to_string()
            .contains("unresolved_reference")
    );
}

#[test]
fn ready_database_reopens_with_all_secondary_indexes_and_primary_keys() {
    let (_dir, _source, path) = create();
    let db = Database::open(&path).unwrap();
    assert_eq!(db.metadata().unwrap().schema_version, 1);
    drop(db);
    let connection = duckdb::Connection::open(&path).unwrap();
    let mut statement = connection
        .prepare("SELECT index_name FROM duckdb_indexes() ORDER BY index_name")
        .unwrap();
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        names,
        vec![
            "array_object",
            "fields_object",
            "objects_class",
            "refs_source",
            "refs_target"
        ]
    );
    assert!(connection.execute("INSERT INTO heap_objects SELECT * FROM heap_objects WHERE snapshot_index=0 AND id=1", []).is_err());
    assert!(connection.execute("INSERT INTO heap_classes SELECT * FROM heap_classes WHERE snapshot_index=0 AND id=100", []).is_err());
    let count: u64 = connection
        .query_row(
            "SELECT count(*) FROM heap_objects WHERE snapshot_index=0 AND id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}
