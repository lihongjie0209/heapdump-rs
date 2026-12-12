#![allow(clippy::unwrap_used)] // Test fixtures deliberately fail immediately on unexpected errors.
use heap_query::*;

#[test]
fn languages_produce_equivalent_scalar_ir() {
    let mut oql = parse_oql("SELECT DISTINCT x.size AS n, count(*) FROM java.lang.Object x WHERE x.size >= 9007199254740993 AND x.name IS NOT NULL GROUP BY x.size ORDER BY x.size DESC LIMIT 10 OFFSET 2").unwrap();
    let sql = parse_sql("SELECT DISTINCT x.size AS n, count(*) FROM objects x WHERE x.size >= 9007199254740993 AND x.name IS NOT NULL GROUP BY x.size ORDER BY x.size DESC LIMIT 10 OFFSET 2").unwrap();
    oql.source = Source::Table {
        name: "objects".into(),
    };
    assert_eq!(oql, sql);
}

#[test]
fn addresses_preserve_all_u64_bits_and_normalize() {
    let q = parse_oql("SELECT * FROM OBJECTS 0xffffffffffffffff, 0x8000000000000000, 0").unwrap();
    assert_eq!(
        q.source,
        Source::Objects {
            ids: vec![u64::MAX.to_string(), (1u64 << 63).to_string(), "0".into()]
        }
    );
    for s in [
        "0x10000000000000000",
        "18446744073709551616",
        "0x",
        "-1",
        "'12'",
    ] {
        assert!(
            parse_oql(&format!("SELECT * FROM OBJECTS {s}")).is_err(),
            "{s}"
        );
    }
}

#[test]
fn class_patterns_arrays_and_special_attributes() {
    let q = parse_oql(r#"SELECT s.@objectAddress, s.@objectId, s.@usedHeapSize, s.@retainedHeapSize, s.@class.name, toString(s), classof(s) FROM INSTANCEOF "java\\.lang\\..*" s"#).unwrap();
    assert_eq!(
        q.source,
        Source::Class {
            pattern: r"java\.lang\..*".into(),
            regex: true,
            include_subclasses: true
        }
    );
    assert!(parse_oql("SELECT * FROM java.lang.String[]").is_ok());
}

#[test]
fn precedence_is_boolean_then_comparison_then_arithmetic() {
    let q = parse_oql("SELECT * FROM C WHERE NOT a = 1 OR b = 2 AND c + 3 * 4 > 5").unwrap();
    let Expr::Binary {
        op: BinaryOp::Or,
        left,
        right,
    } = q.filter.unwrap()
    else {
        panic!()
    };
    assert!(matches!(
        *left,
        Expr::Unary {
            op: UnaryOp::Not,
            ..
        }
    ));
    assert!(matches!(
        *right,
        Expr::Binary {
            op: BinaryOp::And,
            ..
        }
    ));
}

#[test]
fn strings_comments_unicode_and_exact_decimals() {
    let mut oql = parse_oql("/* hi */ SELECT '你好''世界', 'a\\n', 1.234567890123456789e-100 FROM C -- end\n WHERE name = 'x'").unwrap();
    let sql = parse_sql(
        "SELECT '你好''世界', 'a\n', 1.234567890123456789e-100 FROM objects WHERE name = 'x'",
    )
    .unwrap();
    oql.source = sql.source.clone();
    assert_eq!(oql, sql);
}

#[test]
fn unsupported_sql_never_becomes_executable_ir() {
    for s in [
        "DELETE FROM objects",
        "UPDATE objects SET x=1",
        "SELECT * FROM objects; SELECT * FROM roots",
        "SELECT * INTO foo FROM objects",
        "SELECT * FROM read_csv('x')",
        "WITH x AS (SELECT * FROM objects) SELECT * FROM x",
        "SELECT * FROM objects JOIN roots ON true",
        "SELECT * FROM objects UNION SELECT * FROM roots",
        "SELECT random() FROM objects",
        "SELECT count(DISTINCT x) FROM objects",
        "SELECT x FROM objects ORDER BY x NULLS FIRST",
        "SELECT * FROM objects FOR UPDATE",
        "SELECT (SELECT x FROM roots) FROM objects",
        "SELECT * FROM secret",
        "SELECT x FROM objects LIMIT -1",
        "SELECT x FROM objects WHERE x IN (1,2)",
        "SELECT sum(x) OVER () FROM objects",
        "SELECT other.x FROM objects",
    ] {
        assert!(parse_sql(s).is_err(), "{s}");
    }
}

#[test]
fn unsupported_oql_and_malformed_inputs_are_diagnostic() {
    for s in [
        "",
        "SELECT",
        "SELECT * FROM",
        "SELECT * FROM C WHERE",
        "SELECT * FROM C WHERE x =",
        "SELECT 'unterminated FROM C",
        "SELECT x.a.b FROM C x",
        "SELECT arbitrary(x) FROM C x",
        "SELECT x.@unknown FROM C x",
        "SELECT * FROM (SELECT * FROM C)",
        "SELECT * FROM C UNION (SELECT * FROM D)",
        "SELECT * FROM C UNION",
        "SELECT * FROM C; SELECT * FROM D",
        "SELECT 1e+ FROM C",
        "SELECT * FROM C LIMIT 18446744073709551616",
    ] {
        let e = parse_oql(s).unwrap_err();
        assert!(e.span.start <= e.span.end && e.span.end <= s.len(), "{e}");
        assert!(!e.message.is_empty());
    }
    let e = parse_oql("SELECT * FROM C WHERE x =").unwrap_err();
    assert_eq!(e.kind, QueryErrorKind::Syntax);
    assert_eq!(e.span, 25..25);
}

#[test]
fn bounded_nesting_and_input_size() {
    for n in [80, 500, 2000] {
        let s = format!("SELECT {}x{} FROM objects", "(".repeat(n), ")".repeat(n));
        assert!(parse_oql(&s).is_err());
        assert!(parse_sql(&s).is_err());
    }
    assert_eq!(
        parse_oql(&" ".repeat(65537)).unwrap_err().kind,
        QueryErrorKind::ResourceLimit
    );
}

#[test]
fn supported_sql_tables_aliases_null_and_functions() {
    for table in [
        "objects",
        "classes",
        "refs",
        "roots",
        "histogram",
        "dominators",
    ] {
        assert!(parse_sql(&format!("SELECT a.* FROM {table} a")).is_ok());
    }
    let q = parse_sql("SELECT x FROM objects WHERE x IS NOT NULL").unwrap();
    assert!(matches!(q.filter, Some(Expr::IsNull { negated: true, .. })));
    assert!(
        parse_sql("SELECT count(*), sum(size), min(size), max(size), avg(size) FROM histogram")
            .is_ok()
    );
}

#[test]
fn wildcard_function_arity_and_dereferences_are_rejected() {
    for s in [
        "SELECT sum(*) FROM C",
        "SELECT sum(c) FROM C c",
        "SELECT * FROM C WHERE * = 1",
        "SELECT classof() FROM C",
        "SELECT toString(x, y) FROM C",
        "SELECT @class FROM C",
        "SELECT x.a.b FROM C x",
    ] {
        assert!(parse_oql(s).is_err(), "{s}");
    }
    assert!(parse_sql("SELECT sum(*) FROM objects").is_err());
}

#[test]
fn deterministic_malformed_utf8_corpus_does_not_panic() {
    let pieces = [
        "SELECT ", "FROM ", "WHERE ", "C ", "x ", "* ", "( ", ") ", "' ", "\\", "你好", "@", "0x",
        "1e-", "NULL ", "AND ", "; ", "/*", "--", "\n",
    ];
    let mut state = 17u64;
    for _ in 0..1000 {
        let mut text = String::new();
        for _ in 0..20 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            text.push_str(pieces[(state >> 32) as usize % pieces.len()]);
        }
        for result in [parse_oql(&text), parse_sql(&text)] {
            if let Err(e) = result {
                assert!(e.span.start <= e.span.end && e.span.end <= text.len());
                assert!(text.is_char_boundary(e.span.start) && text.is_char_boundary(e.span.end));
            }
        }
    }
}
