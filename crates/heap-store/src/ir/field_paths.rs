//! Resolve finite reference-field chains from stored data before SQL lowering.
use std::collections::{HashMap, HashSet};

use duckdb::{params_from_iter, types::Value as SqlValue};
use heap_query::{Expr, Query, Source};

use super::{Compiler, Context, Database, StoreError, field_type};

pub(super) type ResolvedPaths = HashMap<Vec<String>, Option<&'static str>>;

/// Collect only ordinary multi-field paths; pseudo-properties and source aliases
/// retain their existing handling in the main compiler.
pub(super) fn required(query: &Query) -> HashSet<Vec<String>> {
    let mut paths = HashSet::new();
    let mut pending: Vec<&Expr> = query
        .projections
        .iter()
        .map(|p| &p.expression)
        .chain(query.filter.iter())
        .chain(query.group_by.iter())
        .chain(query.order_by.iter().map(|o| &o.expression))
        .collect();
    while let Some(expression) = pending.pop() {
        match expression {
            Expr::Property { path } if path.len() > 1 && !path[0].starts_with('@') => {
                paths.insert(path.clone());
            }
            Expr::Binary { left, right, .. } => {
                pending.push(left);
                pending.push(right);
            }
            Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
                pending.push(expression);
            }
            Expr::Function { arguments, .. } => pending.extend(arguments),
            _ => {}
        }
    }
    paths
}

/// Validate all traversed live nodes, then infer an exact common terminal scalar
/// type. A reference zero stops traversal; missing nonzero targets never do.
pub(super) fn resolve(
    db: &Database,
    query: &Query,
    snapshot: u64,
    weak: bool,
) -> Result<ResolvedPaths, StoreError> {
    let paths = required(query);
    if paths.is_empty() {
        return Ok(HashMap::new());
    }
    if matches!(&query.source, Source::Table { name } if name != "objects") {
        return Err(StoreError::InvalidQuery(
            "reference-field chains require an object source".into(),
        ));
    }
    let mut resolved = HashMap::new();
    for path in paths {
        if path.len() > 16 {
            return Err(StoreError::InvalidQuery(
                "reference-field chains are limited to 16 fields".into(),
            ));
        }
        if path
            .iter()
            .any(|name| name.is_empty() || name.starts_with('@'))
        {
            return Err(StoreError::InvalidQuery(
                "reference-field chains contain only ordinary field names".into(),
            ));
        }
        let mut compiler = Compiler {
            bindings: Vec::new(),
            parameter_indices: HashMap::new(),
            context: Context {
                object_source: false,
                object_columns: true,
            },
            aliases: Vec::new(),
            field_types: HashMap::new(),
            resolved_paths: HashMap::new(),
        };
        let relation = compiler.source(&query.source, snapshot, weak)?;
        let mut joins = Vec::new();
        let mut checks = Vec::new();
        let mut current = "q.id".to_owned();
        let mut final_alias = String::new();
        for (step, name) in path.iter().enumerate() {
            let field = format!("chain_field_{step}");
            let parameter = compiler.bind(SqlValue::Text(name.clone()));
            joins.push(format!(
                "LEFT JOIN LATERAL (SELECT f.type_name,f.value FROM heap_fields f WHERE f.snapshot_index=q.snapshot_index AND f.object_id={current} AND f.name={parameter} ORDER BY f.ordinal LIMIT 1) {field} ON TRUE"
            ));
            checks.push(format!(
                "WHEN {current} IS NOT NULL AND {field}.type_name IS NULL THEN 'missing_field'"
            ));
            if step + 1 != path.len() {
                checks.push(format!(
                    "WHEN {current} IS NOT NULL AND {field}.type_name<>'object' THEN 'non_reference_intermediate'"
                ));
                let target = format!("chain_target_{step}");
                joins.push(format!(
                    "LEFT JOIN heap_objects {target} ON {target}.snapshot_index=q.snapshot_index AND {target}.id=TRY_CAST(NULLIF({field}.value,'0') AS UBIGINT) AND {field}.type_name='object'"
                ));
                checks.push(format!(
                    "WHEN {current} IS NOT NULL AND {field}.type_name='object' AND {field}.value<>'0' AND {target}.id IS NULL THEN 'unresolved_reference'"
                ));
                current = format!("{target}.id");
            }
            final_alias = field;
        }
        let sql = format!(
            "SELECT DISTINCT {final_alias}.type_name,CASE {} ELSE NULL END AS problem FROM {relation} {}",
            checks.join(" "),
            joins.join(" ")
        );
        let mut statement = db.conn.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(compiler.bindings.iter()))?;
        let mut final_type = None;
        while let Some(row) = rows.next()? {
            let problem: Option<String> = row.get(1)?;
            if let Some(problem) = problem {
                return Err(StoreError::InvalidQuery(format!(
                    "field chain {}: {problem}",
                    path.join(".")
                )));
            }
            if let Some(type_name) = row.get::<_, Option<String>>(0)? {
                let scalar = field_type(&type_name)?;
                if final_type.is_some_and(|existing| existing != scalar) {
                    return Err(StoreError::InvalidQuery(format!(
                        "field chain {} has incompatible terminal scalar types",
                        path.join(".")
                    )));
                }
                final_type = Some(scalar);
            }
        }
        // None means every selected traversal stopped at a zero reference (or
        // the source is empty). An untyped SQL NULL correctly propagates through
        // comparisons, ordering and aggregates without guessing a Java type.
        resolved.insert(path, final_type);
    }
    Ok(resolved)
}

pub(super) fn lower(compiler: &mut Compiler, path: &[String]) -> Result<String, StoreError> {
    let terminal = compiler
        .resolved_paths
        .get(path)
        .ok_or_else(|| StoreError::InvalidQuery("unresolved reference-field chain".into()))?;
    let Some(kind) = *terminal else {
        return Ok("NULL".into());
    };
    let mut object_id = "q.id".to_owned();
    for (step, name) in path.iter().enumerate() {
        let parameter = compiler.bind(SqlValue::Text(name.clone()));
        let last = step + 1 == path.len();
        let scalar = if last { kind } else { "UBIGINT" };
        let value = if !last || kind == "UBIGINT" {
            "NULLIF(f.value,'0')"
        } else {
            "f.value"
        };
        object_id = format!(
            "(SELECT CAST({value} AS {scalar}) FROM heap_fields f WHERE f.snapshot_index=q.snapshot_index AND f.object_id={object_id} AND f.name={parameter} ORDER BY f.ordinal LIMIT 1)"
        );
    }
    Ok(object_id)
}
