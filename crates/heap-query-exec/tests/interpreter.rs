#![allow(clippy::unwrap_used, clippy::expect_used)]
use heap_query::{Expr, Function, Projection, Query, Source, parse_oql, parse_sql};
use heap_query_exec::*;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool},
};

struct Memory {
    rows: Vec<QueryRow>,
    visited: Cell<usize>,
    properties: Cell<usize>,
    fail_display: bool,
}
impl Memory {
    fn new(values: Vec<Scalar>) -> Self {
        Self {
            rows: values
                .into_iter()
                .enumerate()
                .map(|(i, v)| QueryRow {
                    columns: BTreeMap::from([
                        ("x".into(), v),
                        (
                            "g".into(),
                            Scalar::Text(if i % 2 == 0 { "even" } else { "odd" }.into()),
                        ),
                    ]),
                    object_address: Some(i as u64 + 1),
                    source_context: None,
                })
                .collect(),
            visited: Cell::new(0),
            properties: Cell::new(0),
            fail_display: false,
        }
    }
}
impl QuerySource for Memory {
    fn scan(&self, source: &Source) -> Result<RowStream<'_>, ExecutionError> {
        let ids = if let Source::Objects { ids } = source {
            Some(
                ids.iter()
                    .map(|id| {
                        id.parse::<u64>()
                            .map_err(|_| ExecutionError::source("invalid address"))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        } else {
            None
        };
        Ok(Box::new(
            self.rows
                .iter()
                .filter(move |row| {
                    ids.as_ref()
                        .is_none_or(|ids| row.object_address.is_some_and(|id| ids.contains(&id)))
                })
                .map(|r| {
                    self.visited.set(self.visited.get() + 1);
                    Ok(r.clone())
                }),
        ))
    }
    fn property(&self, row: &QueryRow, path: &[String]) -> Result<Scalar, ExecutionError> {
        self.properties.set(self.properties.get() + 1);
        match path {
            [name] if name == "@objectAddress" => {
                Ok(Scalar::Unsigned(row.object_address.unwrap_or(0)))
            }
            [name] if name == "@usedHeapSize" => Ok(Scalar::Unsigned(24)),
            [name] if name == "@retainedHeapSize" => Ok(Scalar::Unsigned(48)),
            [a, b] if a == "@class" && b == "name" => Ok(Scalar::Text("C".into())),
            [name] => row
                .columns
                .get(name)
                .cloned()
                .ok_or_else(|| ExecutionError::source(format!("missing field {name}"))),
            _ => Err(ExecutionError::source(
                "field chain unavailable in this mock",
            )),
        }
    }
    fn to_string(&self, _row: &QueryRow, value: Option<&Scalar>) -> Result<Scalar, ExecutionError> {
        if self.fail_display {
            return Err(ExecutionError::unsupported("incomplete/truncated display"));
        }
        Ok(value
            .cloned()
            .unwrap_or_else(|| Scalar::Text("object display".into())))
    }
}
fn run(source: &impl QuerySource, sql: &str) -> Value {
    execute(source, &parse_sql(sql).unwrap(), &QueryContext::default()).unwrap()
}
fn numbers(values: &[i64]) -> Memory {
    Memory::new(values.iter().copied().map(Scalar::Signed).collect())
}

#[test]
fn exact_u64_signed_decimal_and_reference_comparisons_never_round() {
    let source = Memory::new(vec![
        Scalar::Unsigned(u64::MAX),
        Scalar::Signed(i64::MIN),
        Scalar::Unsigned(9007199254740993),
        Scalar::Reference(9007199254740993),
    ]);
    let value = run(&source, "SELECT x FROM objects WHERE x = 9007199254740993");
    assert_eq!(
        value["items"],
        json!([{"x":"9007199254740993"},{"x":"9007199254740993"}])
    );
    let value = run(&source, "SELECT x FROM objects ORDER BY x");
    assert_eq!(value["items"][0]["x"], i64::MIN.to_string());
    assert_eq!(value["items"][3]["x"], u64::MAX.to_string());
    let value = run(
        &numbers(&[1]),
        "SELECT 18446744073709551615 + 1 AS huge, 0.1 + 0.2 AS exact, -9223372036854775808 - 1 AS low FROM objects",
    );
    assert_eq!(
        value["items"],
        json!([{"huge":"18446744073709551616","exact":"0.3","low":"-9223372036854775809"}])
    );
}

#[test]
fn sql_null_logic_in_not_in_and_short_circuit() {
    let source = Memory::new(vec![
        Scalar::Signed(1),
        Scalar::Signed(2),
        Scalar::Null,
        Scalar::Reference(0),
    ]);
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE x IN (1,NULL)")["items"],
        json!([{"x":"1"}])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE x NOT IN (1,NULL)")["items"],
        json!([])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE x IS NULL")["items"],
        json!([{"x":null},{"x":null}])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE x = NULL")["items"],
        json!([])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE false AND 1 / 0 > 0")["items"],
        json!([])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE true OR 1 / 0 > 0")["items"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn sql_wildcards_and_mat_regex_are_distinct_full_matches() {
    let source = Memory::new(vec![
        Scalar::Text("monday".into()),
        Scalar::Text("daytime".into()),
        Scalar::Text("a\nb".into()),
        Scalar::Text("Class[]".into()),
        Scalar::Text("Outer$Inner".into()),
    ]);
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE x LIKE '%day'")["items"],
        json!([{"x":"monday"}])
    );
    let q = parse_oql(r#"SELECT x FROM C WHERE x LIKE ".*day""#).unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default()).unwrap()["items"],
        json!([{"x":"monday"}])
    );
    let q = parse_oql(r#"SELECT x FROM C WHERE x LIKE "day""#).unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default()).unwrap()["items"],
        json!([])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE x LIKE 'a_b'")["items"],
        json!([{"x":"a\nb"}])
    );
    for (pattern, expected) in [("Class[]", "Class[]"), ("Outer$Inner", "Outer$Inner")] {
        let q = parse_oql(&format!("SELECT x FROM C WHERE x LIKE '{pattern}'")).unwrap();
        assert_eq!(
            execute(&source, &q, &QueryContext::default()).unwrap()["items"],
            json!([{"x":expected}])
        );
    }
    for pattern in ["(?=a)a", r"(a)\1", r"\p{Lower}", "[a&&b]"] {
        let mut q = parse_sql("SELECT x FROM objects WHERE x LIKE 'placeholder'").unwrap();
        if let Some(Expr::Binary { op, right, .. }) = &mut q.filter {
            *op = heap_query::BinaryOp::RegexMatch;
            **right = Expr::Literal {
                value: heap_query::Literal::String(pattern.into()),
            };
        }
        assert_eq!(
            execute(&source, &q, &QueryContext::default())
                .unwrap_err()
                .kind,
            ExecutionErrorKind::Unsupported
        );
    }
}

#[test]
fn pagination_is_relative_to_total_query_window_with_both_cursor_names() {
    let source = numbers(&(0..20).collect::<Vec<_>>());
    let q = parse_sql("SELECT x FROM objects LIMIT 5 OFFSET 3").unwrap();
    let context = QueryContext {
        limit: 2,
        ..Default::default()
    };
    let first = execute(&source, &q, &context).unwrap();
    assert_eq!(first["items"], json!([{"x":"3"},{"x":"4"}]));
    assert_eq!(first["next_offset"], "2");
    assert_eq!(first["next_cursor"], "2");
    let last = execute(
        &source,
        &q,
        &QueryContext {
            cursor: 4,
            ..context.clone()
        },
    )
    .unwrap();
    assert_eq!(last["items"], json!([{"x":"7"}]));
    assert_eq!(last["next_offset"], Value::Null);
    assert_eq!(
        execute(
            &source,
            &q,
            &QueryContext {
                cursor: 5,
                ..context
            }
        )
        .unwrap()["items"],
        json!([])
    );
    assert!(
        execute(
            &source,
            &q,
            &QueryContext {
                cursor: u64::MAX,
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn count_sum_avg_min_max_and_empty_aggregate_are_streaming() {
    let source = numbers(&(0..10000).collect::<Vec<_>>());
    let q=parse_sql("SELECT count(*) AS n, sum(x) AS total, min(x) AS lo, max(x) AS hi, avg(x) AS average FROM objects").unwrap();
    let result = execute(
        &source,
        &q,
        &QueryContext {
            max_buffered_rows: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        result["items"],
        json!([{"n":"10000","total":"49995000","lo":"0","hi":"9999","average":"4999.5"}])
    );
    assert_eq!(source.visited.get(), 10000);
    let empty = numbers(&[]);
    assert_eq!(
        run(&empty, "SELECT count(*) AS n,sum(x) AS total FROM objects")["items"],
        json!([{"n":"0","total":null}])
    );
    let q = parse_sql("SELECT avg(x) FROM objects").unwrap();
    assert_eq!(
        execute(&numbers(&[1, 2, 2]), &q, &QueryContext::default())
            .unwrap_err()
            .kind,
        ExecutionErrorKind::Unsupported
    );
}

#[test]
fn grouping_distinct_order_alias_and_ordinals() {
    let source = numbers(&[5, 2, 3, 2]);
    assert_eq!(
        run(
            &source,
            "SELECT g, count(*) AS n, sum(x) AS s FROM objects GROUP BY g ORDER BY s DESC"
        )["items"],
        json!([{"g":"even","n":"2","s":"8"},{"g":"odd","n":"2","s":"4"}])
    );
    assert_eq!(
        run(&source, "SELECT DISTINCT x FROM objects ORDER BY 1 DESC")["items"],
        json!([{"x":"5"},{"x":"3"},{"x":"2"}])
    );
    let q = parse_sql("SELECT x,count(*) FROM objects").unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default())
            .unwrap_err()
            .kind,
        ExecutionErrorKind::InvalidQuery
    );
    let q = parse_sql("SELECT g,count(*) FROM objects GROUP BY g").unwrap();
    assert_eq!(
        execute(
            &source,
            &q,
            &QueryContext {
                max_buffered_rows: 1,
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Budget
    );
}

#[test]
fn bounded_top_k_does_not_buffer_every_input_row_and_ties_are_stable() {
    let source = numbers(&(0..1000).rev().collect::<Vec<_>>());
    let q = parse_sql("SELECT x FROM objects ORDER BY x LIMIT 3").unwrap();
    let result = execute(
        &source,
        &q,
        &QueryContext {
            max_buffered_rows: 3,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result["items"], json!([{"x":"0"},{"x":"1"},{"x":"2"}]));
    assert_eq!(source.visited.get(), 1000);
    let source = numbers(&[2, 2, 2]);
    assert_eq!(
        run(&source, "SELECT g,x FROM objects ORDER BY x")["items"],
        json!([{"g":"even","x":"2"},{"g":"odd","x":"2"},{"g":"even","x":"2"}])
    );
}

#[test]
fn budgets_cancellation_adapter_errors_and_incomplete_display_are_explicit() {
    let source = numbers(&[1, 2, 3, 4]);
    let q = parse_sql("SELECT sum(x) FROM objects").unwrap();
    assert_eq!(
        execute(
            &source,
            &q,
            &QueryContext {
                max_scanned_rows: 2,
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Budget
    );
    let q = parse_sql("SELECT x FROM objects").unwrap();
    for context in [
        QueryContext {
            max_memory_bytes: 1,
            ..Default::default()
        },
        QueryContext {
            max_output_bytes: 1,
            ..Default::default()
        },
        QueryContext {
            max_buffered_rows: 0,
            ..Default::default()
        },
    ] {
        assert_eq!(
            execute(&source, &q, &context).unwrap_err().kind,
            ExecutionErrorKind::Budget
        );
    }
    assert_eq!(
        execute(
            &source,
            &q,
            &QueryContext {
                cancelled: Some(Arc::new(AtomicBool::new(true))),
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Cancelled
    );
    let q = parse_sql("SELECT missing FROM objects").unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default())
            .unwrap_err()
            .kind,
        ExecutionErrorKind::Source
    );
    let mut source = numbers(&[1]);
    source.fail_display = true;
    let q = parse_oql("SELECT toString(o) FROM C o").unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default())
            .unwrap_err()
            .kind,
        ExecutionErrorKind::Unsupported
    );
}

#[test]
fn source_selection_wildcards_metadata_and_ieee_values_keep_types() {
    let source = numbers(&[8, 9]);
    let q = parse_oql("SELECT * FROM OBJECTS 0x2").unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default()).unwrap()["items"],
        json!([{"x":"9","g":"odd"}])
    );
    let q=parse_oql("SELECT o.@clazz.name AS class, shallowSize(o) AS size, retainedSize(o) AS retained FROM C o").unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default()).unwrap()["items"][0],
        json!({"class":"C","size":"24","retained":"48"})
    );
    let source = Memory::new(vec![Scalar::Float32(0.5), Scalar::Float32(f32::NAN)]);
    assert_eq!(
        run(&source, "SELECT x FROM objects WHERE x = x")["items"],
        json!([{"x":0.5}])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects")["items"][1]["x"]["type"],
        "float32"
    );
    assert_eq!(
        execute(
            &source,
            &parse_sql("SELECT x + 1 FROM objects").unwrap(),
            &QueryContext::default()
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Unsupported
    );
}

#[test]
fn sql_and_oql_execute_the_same_ir_semantics_and_invalid_ir_is_rejected() {
    let source = numbers(&[1, 2, 3]);
    let sql = parse_sql("SELECT x FROM objects WHERE x > 1 ORDER BY x DESC").unwrap();
    let oql = parse_oql("SELECT o.x FROM C o WHERE o.x > 1 ORDER BY o.x DESC").unwrap();
    assert_eq!(
        execute(&source, &sql, &QueryContext::default()).unwrap(),
        execute(&source, &oql, &QueryContext::default()).unwrap()
    );
    let mut q: Query = sql;
    q.projections = vec![Projection {
        expression: Expr::Function {
            name: Function::ClassOf,
            arguments: vec![Expr::Wildcard],
        },
        alias: None,
    }];
    assert_eq!(
        execute(&numbers(&[]), &q, &QueryContext::default())
            .unwrap_err()
            .kind,
        ExecutionErrorKind::Unsupported
    );
}

#[test]
fn nulls_sort_last_in_both_directions_and_exact_float_mixing_is_rejected() {
    let source = Memory::new(vec![
        Scalar::Null,
        Scalar::Signed(2),
        Scalar::Signed(1),
        Scalar::Reference(0),
    ]);
    assert_eq!(
        run(&source, "SELECT x FROM objects ORDER BY x ASC")["items"],
        json!([{"x":"1"},{"x":"2"},{"x":null},{"x":null}])
    );
    assert_eq!(
        run(&source, "SELECT x FROM objects ORDER BY x DESC")["items"],
        json!([{"x":"2"},{"x":"1"},{"x":null},{"x":null}])
    );
    let source = Memory::new(vec![Scalar::Float64(9007199254740992.0)]);
    assert_eq!(
        execute(
            &source,
            &parse_sql("SELECT x FROM objects WHERE x = 9007199254740993").unwrap(),
            &QueryContext::default()
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Unsupported
    );
    assert_eq!(
        execute(
            &numbers(&[1, 2]),
            &parse_sql("SELECT DISTINCT x FROM objects ORDER BY g").unwrap(),
            &QueryContext::default()
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Unsupported
    );
}

struct LazyFields {
    wildcard_calls: Cell<usize>,
}
impl QuerySource for LazyFields {
    fn scan(&self, _: &Source) -> Result<RowStream<'_>, ExecutionError> {
        Ok(Box::new((1..1001).rev().map(|id| {
            Ok(QueryRow {
                object_address: Some(id),
                source_context: None,
                columns: BTreeMap::new(),
            })
        })))
    }
    fn property(&self, row: &QueryRow, path: &[String]) -> Result<Scalar, ExecutionError> {
        if path == ["rank"] {
            Ok(Scalar::Unsigned(row.object_address.unwrap()))
        } else if path == ["next", "value"] {
            Ok(Scalar::Text("chain final".into()))
        } else {
            Err(ExecutionError::source("missing field"))
        }
    }
    fn wildcard(&self, row: &QueryRow) -> Result<BTreeMap<String, Scalar>, ExecutionError> {
        self.wildcard_calls.set(self.wildcard_calls.get() + 1);
        Ok(BTreeMap::from([
            ("id".into(), Scalar::Unsigned(row.object_address.unwrap())),
            (
                "payload".into(),
                Scalar::Text("complete lazy fields".into()),
            ),
        ]))
    }
}
#[test]
fn ordered_wildcard_materializes_only_final_page_and_field_paths_are_delegated() {
    let source = LazyFields {
        wildcard_calls: Cell::new(0),
    };
    let q = parse_oql("SELECT * FROM C ORDER BY rank LIMIT 3").unwrap();
    let result = execute(
        &source,
        &q,
        &QueryContext {
            max_buffered_rows: 3,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(source.wildcard_calls.get(), 3);
    assert_eq!(result["items"][0]["id"], "1");
    let q = parse_oql("SELECT o.next.value FROM C o LIMIT 1").unwrap();
    assert_eq!(
        execute(&source, &q, &QueryContext::default()).unwrap()["items"],
        json!([{"next.value":"chain final"}])
    );
}

struct CancelScan {
    flag: Arc<AtomicBool>,
}
impl QuerySource for CancelScan {
    fn scan(&self, _: &Source) -> Result<RowStream<'_>, ExecutionError> {
        Ok(Box::new((0..100).map(|i| {
            if i == 3 {
                self.flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Ok(QueryRow::default())
        })))
    }
    fn property(&self, _: &QueryRow, _: &[String]) -> Result<Scalar, ExecutionError> {
        Ok(Scalar::Signed(1))
    }
}
#[test]
fn streaming_scan_cancel_and_arithmetic_errors_never_return_partial_success() {
    let flag = Arc::new(AtomicBool::new(false));
    let source = CancelScan { flag: flag.clone() };
    let q = parse_sql("SELECT count(*) FROM objects").unwrap();
    assert_eq!(
        execute(
            &source,
            &q,
            &QueryContext {
                cancelled: Some(flag),
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Cancelled
    );
    let source = numbers(&[1]);
    assert_eq!(
        execute(
            &source,
            &parse_sql("SELECT x / 0 FROM objects").unwrap(),
            &QueryContext::default()
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Arithmetic
    );
    assert_eq!(
        execute(
            &source,
            &parse_sql("SELECT x / 3 FROM objects").unwrap(),
            &QueryContext::default()
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Unsupported
    );
    assert_eq!(
        run(&source, "SELECT x / 8 AS exact FROM objects")["items"],
        json!([{"exact":"0.125"}])
    );
}

struct OpaqueRows {
    count: u64,
    wildcard_calls: Cell<usize>,
}
impl QuerySource for OpaqueRows {
    fn scan(&self, _: &Source) -> Result<RowStream<'_>, ExecutionError> {
        Ok(Box::new((1..=self.count).rev().map(|id| {
            Ok(QueryRow {
                object_address: Some(id),
                columns: BTreeMap::new(),
                // All high bits are deliberately legal to this generic adapter.
                source_context: Some(u64::MAX - id),
            })
        })))
    }
    fn property(&self, row: &QueryRow, path: &[String]) -> Result<Scalar, ExecutionError> {
        let id = row
            .object_address
            .ok_or_else(|| ExecutionError::source("missing identity"))?;
        if row.source_context != Some(u64::MAX - id) {
            return Err(ExecutionError::source("opaque context was not preserved"));
        }
        match path {
            [name] if name == "x" => Ok(Scalar::Unsigned(id)),
            _ => Err(ExecutionError::source("missing column")),
        }
    }
    fn wildcard(&self, row: &QueryRow) -> Result<BTreeMap<String, Scalar>, ExecutionError> {
        self.wildcard_calls.set(self.wildcard_calls.get() + 1);
        Ok(BTreeMap::from([(
            "x".into(),
            self.property(row, &["x".into()])?,
        )]))
    }
}

#[test]
fn opaque_context_survives_deferred_sorted_rows_without_becoming_a_column() {
    let source = OpaqueRows {
        count: 1000,
        wildcard_calls: Cell::new(0),
    };
    let query = parse_sql("SELECT * FROM objects ORDER BY x LIMIT 3").unwrap();
    let result = execute(&source, &query, &QueryContext::default()).unwrap();
    assert_eq!(result["items"], json!([{"x":"1"},{"x":"2"},{"x":"3"}]));
    assert_eq!(source.wildcard_calls.get(), 3);
    assert_eq!(result["scanned_rows"], "1000");
    assert!(result.get("source_context").is_none());
    let row = QueryRow {
        source_context: Some(u64::MAX),
        columns: BTreeMap::from([("visible".into(), Scalar::Boolean(true))]),
        ..Default::default()
    };
    assert_eq!(Memory::new(Vec::new()).wildcard(&row).unwrap(), row.columns);
    assert!(QueryRow::default().source_context.is_none());
}

#[test]
fn retained_row_budget_accounts_for_the_opaque_context_field() {
    let source = OpaqueRows {
        count: 1,
        wildcard_calls: Cell::new(0),
    };
    let query = parse_sql("SELECT x FROM objects ORDER BY x LIMIT 1 OFFSET 1").unwrap();
    // One exact-integer sort key owns one numerator byte and one denominator
    // byte. The old row's accounting would omit the newly carried Option<u64>.
    let omitting_context =
        1024 + 128 + 2 * 4 + std::mem::size_of::<QueryRow>() - std::mem::size_of::<Option<u64>>();
    assert_eq!(
        execute(
            &source,
            &query,
            &QueryContext {
                max_memory_bytes: omitting_context,
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ExecutionErrorKind::Budget
    );
    let result = execute(
        &source,
        &query,
        &QueryContext {
            max_memory_bytes: omitting_context + std::mem::size_of::<Option<u64>>(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result["items"], json!([]));
    assert_eq!(result["scanned_rows"], "1");
}
