mod field_paths;

use std::collections::{HashMap, HashSet};

use duckdb::{params_from_iter, types::Value as SqlValue};
use heap_query::{BinaryOp, Expr, Function, Literal, Query, Source, UnaryOp};
use serde_json::Value;

use crate::{Database, StoreError, queries};

pub(crate) fn execute(db: &Database, query: &Query, params: &Value) -> Result<Value, StoreError> {
    let snapshot = queries::number(params, "snapshot_index", 0)?;
    if snapshot >= db.metadata()?.snapshot_count as u64 {
        return Err(StoreError::NotFound(format!("snapshot {snapshot}")));
    }
    let weak = match params.get("include_weak") {
        None => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| StoreError::InvalidQuery("include_weak must be boolean".into()))?,
    };
    if !matches!(&query.source, Source::Table {name} if !matches!(name.as_str(), "objects" | "dominators"))
    {
        db.ensure_analysis(snapshot, weak)?;
    }
    let cap = queries::number(params, "limit", 1000)?;
    if !(1..=1000).contains(&cap) {
        return Err(StoreError::InvalidQuery(
            "query limit must be 1..1000".into(),
        ));
    }
    validate_to_string(db, query, snapshot, weak)?;
    let cursor = queries::number(params, "offset", 0)?;
    let remaining = match query.limit {
        Some(total) => total.saturating_sub(cursor),
        None => u64::MAX,
    };
    if remaining == 0 {
        return queries::page(Vec::new(), cap, cursor);
    }
    let limit = remaining.min(cap);
    let offset = query
        .offset
        .checked_add(cursor)
        .ok_or_else(|| StoreError::InvalidQuery("query offset overflow".into()))?;
    offset
        .checked_add(limit)
        .ok_or_else(|| StoreError::InvalidQuery("query range overflow".into()))?;
    // A probe row may establish another CLI page, but never exceed the query's
    // own total LIMIT window.
    let fetch = remaining.min(limit.saturating_add(1));
    let names = required_fields(query);
    let field_types = field_types(db, &query.source, snapshot, &names)?;
    let resolved_paths = field_paths::resolve(db, query, snapshot, weak)?;
    let (sql, bindings) = compile(
        query,
        snapshot,
        weak,
        fetch,
        offset,
        field_types,
        resolved_paths,
    )?;
    queries::page(
        queries::rows(db, &sql, params_from_iter(bindings.iter()))?,
        limit,
        cursor,
    )
}

#[derive(Clone, Copy)]
struct Context {
    object_source: bool,
    object_columns: bool,
}
struct Compiler {
    bindings: Vec<SqlValue>,
    parameter_indices: HashMap<String, usize>,
    context: Context,
    aliases: Vec<String>,
    field_types: HashMap<String, Vec<String>>,
    resolved_paths: field_paths::ResolvedPaths,
}

fn compile(
    query: &Query,
    snapshot: u64,
    weak: bool,
    fetch: u64,
    offset: u64,
    field_types: HashMap<String, Vec<String>>,
    resolved_paths: field_paths::ResolvedPaths,
) -> Result<(String, Vec<SqlValue>), StoreError> {
    if query.projections.is_empty() {
        return Err(StoreError::InvalidQuery("query needs a projection".into()));
    }
    if query.projections.len() > 1000 || query.group_by.len() > 100 || query.order_by.len() > 100 {
        return Err(StoreError::InvalidQuery(
            "query contains too many expressions".into(),
        ));
    }
    let object_source = !matches!(query.source, Source::Table { .. });
    let object_columns = match &query.source {
        Source::Table { name } => name == "objects",
        _ => true,
    };
    let mut compiler = Compiler {
        bindings: Vec::new(),
        parameter_indices: HashMap::new(),
        context: Context {
            object_source,
            object_columns,
        },
        field_types,
        resolved_paths,
        aliases: query
            .projections
            .iter()
            .filter_map(|p| p.alias.clone())
            .collect(),
    };
    let projections = query
        .projections
        .iter()
        .map(|p| {
            let mut expression = compiler.expr(&p.expression, 0, false)?;
            if let Some(alias) = &p.alias {
                expression.push_str(" AS ");
                expression.push_str(&quote(alias));
            }
            Ok(expression)
        })
        .collect::<Result<Vec<_>, StoreError>>()?
        .join(",");
    let source = compiler.source(&query.source, snapshot, weak)?;
    let mut sql = format!(
        "SELECT {}{projections} FROM {source}",
        if query.distinct { "DISTINCT " } else { "" }
    );
    if let Some(filter) = &query.filter {
        sql.push_str(" WHERE ");
        sql.push_str(&compiler.expr(filter, 0, false)?);
    }
    if !query.group_by.is_empty() {
        sql.push_str(" GROUP BY ");
        sql.push_str(
            &query
                .group_by
                .iter()
                .map(|e| compiler.expr(e, 0, false))
                .collect::<Result<Vec<_>, _>>()?
                .join(","),
        );
    }
    let mut order = query
        .order_by
        .iter()
        .map(|o| {
            Ok(format!(
                "{} {}",
                compiler.expr(&o.expression, 0, true)?,
                if o.descending { "DESC" } else { "ASC" }
            ))
        })
        .collect::<Result<Vec<_>, StoreError>>()?;
    let aggregate = query
        .projections
        .iter()
        .any(|p| is_aggregate(&p.expression));
    if !aggregate && query.group_by.is_empty() && !query.distinct {
        let key = match &query.source {
            Source::Table { name } => match name.as_str() {
                "histogram" => "class_id",
                "refs" | "roots" => "seq",
                "dominators" => "object_id",
                _ => "id",
            },
            _ => "id",
        };
        order.push(format!("q.{} ASC", quote(key)));
    } else if order.is_empty() && !query.group_by.is_empty() {
        for expression in &query.group_by {
            order.push(compiler.expr(expression, 0, false)?);
        }
    }
    if !order.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order.join(","));
    }
    sql.push_str(&format!(" LIMIT {fetch} OFFSET {offset}"));
    Ok((sql, compiler.bindings))
}

impl Compiler {
    fn bind(&mut self, value: SqlValue) -> String {
        let key = format!("{value:?}");
        if let Some(index) = self.parameter_indices.get(&key) {
            return format!("${index}");
        }
        self.bindings.push(value);
        let index = self.bindings.len();
        self.parameter_indices.insert(key, index);
        format!("${index}")
    }
    fn source(&mut self, source: &Source, snapshot: u64, weak: bool) -> Result<String, StoreError> {
        let object_rel = format!(
            "SELECT o.*,coalesce(c.name,'<unknown>') AS class_name,d.retained_size,d.parent_id AS dominator_id FROM heap_objects o LEFT JOIN heap_classes c ON o.snapshot_index=c.snapshot_index AND o.class_id=c.id LEFT JOIN heap_dominators d ON o.snapshot_index=d.snapshot_index AND o.id=d.object_id AND d.include_weak={} WHERE o.snapshot_index={snapshot}",
            if weak { "true" } else { "false" }
        );
        Ok(match source {
            Source::Table { name } => {
                let filter = if name == "dominators" {
                    format!(" AND include_weak={}", if weak { "true" } else { "false" })
                } else {
                    String::new()
                };
                match name.as_str() {
                    "objects" => format!("({object_rel}) q"),
                    "classes" | "refs" | "roots" | "histogram" | "dominators" => format!(
                        "(SELECT * FROM {} WHERE snapshot_index={snapshot}{filter}) q",
                        quote(name)
                    ),
                    _ => {
                        return Err(StoreError::InvalidQuery(format!(
                            "unsupported source table {name}"
                        )));
                    }
                }
            }
            Source::Objects { ids } => {
                if ids.len() > 10000 {
                    return Err(StoreError::InvalidQuery(
                        "too many source object IDs".into(),
                    ));
                }
                let ids = ids
                    .iter()
                    .map(|text| parse_u64(text))
                    .collect::<Result<Vec<_>, _>>()?;
                let filter = if ids.is_empty() {
                    "false".into()
                } else {
                    format!(
                        "id IN ({})",
                        ids.into_iter()
                            .map(|id| self.bind(SqlValue::UBigInt(id)))
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                };
                format!("(SELECT * FROM ({object_rel}) base WHERE {filter}) q")
            }
            Source::Class {
                pattern,
                regex,
                include_subclasses,
            } => {
                if *regex {
                    validate_regex(pattern)?;
                }
                let pattern = self.bind(SqlValue::Text(pattern.clone()));
                let pred = if *regex {
                    format!("regexp_full_match(name,{pattern})")
                } else {
                    format!("name={pattern}")
                };
                let selected = if *include_subclasses {
                    format!(
                        "WITH RECURSIVE selected(id) AS (SELECT id FROM heap_classes WHERE snapshot_index={snapshot} AND {pred} UNION SELECT c.id FROM heap_classes c JOIN selected p ON c.super_id=p.id WHERE c.snapshot_index={snapshot}) SELECT id FROM selected"
                    )
                } else {
                    format!(
                        "SELECT id FROM heap_classes WHERE snapshot_index={snapshot} AND {pred}"
                    )
                };
                format!("(SELECT * FROM ({object_rel}) base WHERE class_id IN ({selected})) q")
            }
        })
    }
    fn expr(&mut self, expr: &Expr, depth: usize, order: bool) -> Result<String, StoreError> {
        if depth > 64 {
            return Err(StoreError::InvalidQuery(
                "expression nesting exceeds 64".into(),
            ));
        }
        Ok(match expr {
            Expr::Wildcard => "q.*".into(),
            Expr::Property { path } => self.property(path, order)?,
            Expr::Literal { value } => match value {
                Literal::Null => "NULL".into(),
                Literal::Boolean(v) => self.bind(SqlValue::Boolean(*v)),
                Literal::String(v) => self.bind(SqlValue::Text(v.clone())),
                Literal::Integer(v) => {
                    if v.starts_with('-') {
                        self.bind(SqlValue::HugeInt(v.parse().map_err(|_| {
                            StoreError::InvalidQuery("integer literal exceeds 128 bits".into())
                        })?))
                    } else {
                        let value = if let Some(hex) = v.strip_prefix("0x") {
                            u128::from_str_radix(hex, 16)
                        } else {
                            v.trim_start_matches('+').parse()
                        }
                        .map_err(|_| StoreError::InvalidQuery("invalid integer literal".into()))?;
                        if value <= i128::MAX as u128 {
                            self.bind(SqlValue::HugeInt(value as i128))
                        } else {
                            self.bind(SqlValue::UHugeInt(value))
                        }
                    }
                }
                Literal::Decimal(v) => {
                    let digits = v.trim_start_matches(['-', '+']);
                    let parts = digits.split('.').collect::<Vec<_>>();
                    if parts.len() != 2
                        || parts.iter().any(|p| !p.chars().all(|c| c.is_ascii_digit()))
                        || parts.iter().map(|p| p.len()).sum::<usize>() > 38
                        || parts[1].len() > 18
                    {
                        return Err(StoreError::InvalidQuery(
                            "decimal must fit DECIMAL(38,18), without exponent".into(),
                        ));
                    }
                    let scale = parts[1].len();
                    let parameter = self.bind(SqlValue::Text(v.clone()));
                    format!("CAST({parameter} AS DECIMAL(38,{scale}))")
                }
            },
            Expr::Binary { left, op, right } => {
                if matches!(op, BinaryOp::RegexMatch) {
                    match right.as_ref() {
                        Expr::Literal {
                            value: Literal::String(pattern),
                        } => validate_regex(pattern)?,
                        _ => {
                            return Err(StoreError::InvalidQuery(
                                "regular expression must be a literal in this version".into(),
                            ));
                        }
                    }
                    return Ok(format!(
                        "regexp_full_match({},{})",
                        self.expr(left, depth + 1, false)?,
                        self.expr(right, depth + 1, false)?
                    ));
                }
                let op = match op {
                    BinaryOp::Eq => "=",
                    BinaryOp::NotEq => "<>",
                    BinaryOp::Less => "<",
                    BinaryOp::LessEq => "<=",
                    BinaryOp::Greater => ">",
                    BinaryOp::GreaterEq => ">=",
                    BinaryOp::And => "AND",
                    BinaryOp::Or => "OR",
                    BinaryOp::Add => "+",
                    BinaryOp::Subtract => "-",
                    BinaryOp::Multiply => "*",
                    BinaryOp::Divide => "/",
                    BinaryOp::Modulo => "%",
                    BinaryOp::Like => "LIKE",
                    BinaryOp::RegexMatch => {
                        return Err(StoreError::InvalidQuery("invalid regex lowering".into()));
                    }
                };
                format!(
                    "({} {op} {})",
                    self.expr(left, depth + 1, false)?,
                    self.expr(right, depth + 1, false)?
                )
            }
            Expr::Unary { op, expression } => format!(
                "({} {})",
                match op {
                    UnaryOp::Not => "NOT",
                    UnaryOp::Negate => "-",
                    UnaryOp::Positive => "+",
                },
                self.expr(expression, depth + 1, false)?
            ),
            Expr::IsNull {
                expression,
                negated,
            } => format!(
                "({} IS {}NULL)",
                self.expr(expression, depth + 1, false)?,
                if *negated { "NOT " } else { "" }
            ),
            Expr::Function { name, arguments } => {
                if arguments.len() > 16 {
                    return Err(StoreError::InvalidQuery(
                        "too many function arguments".into(),
                    ));
                }
                match name {
                    Function::Count
                    | Function::Sum
                    | Function::Min
                    | Function::Max
                    | Function::Avg => {
                        if arguments.len() != 1 {
                            return Err(StoreError::InvalidQuery(
                                "aggregate requires one argument".into(),
                            ));
                        }
                        let function = match name {
                            Function::Count => "count",
                            Function::Sum => "sum",
                            Function::Min => "min",
                            Function::Max => "max",
                            _ => "avg",
                        };
                        let argument = if matches!(arguments[0], Expr::Wildcard)
                            && matches!(name, Function::Count)
                        {
                            "*".into()
                        } else {
                            self.expr(&arguments[0], depth + 1, false)?
                        };
                        format!("{function}({argument})")
                    }
                    Function::ToString
                    | Function::ClassOf
                    | Function::ShallowSize
                    | Function::RetainedSize => {
                        if !self.context.object_columns
                            || arguments.len() != 1
                            || !matches!(arguments[0], Expr::Wildcard)
                        {
                            return Err(StoreError::InvalidQuery(
                                "heap function currently requires the source object".into(),
                            ));
                        }
                        match name {
                            Function::ToString => "q.display".into(),
                            Function::ClassOf => {
                                return Err(StoreError::InvalidQuery(
                                    "ClassOf IClass values are not supported".into(),
                                ));
                            }
                            Function::ShallowSize => "q.shallow_size".into(),
                            _ => "q.retained_size".into(),
                        }
                    }
                }
            }
        })
    }
    fn property(&mut self, path: &[String], order: bool) -> Result<String, StoreError> {
        if path.is_empty() {
            return Err(StoreError::InvalidQuery("empty property path".into()));
        }
        if order && path.len() == 1 && self.aliases.contains(&path[0]) {
            return Ok(quote(&path[0]));
        }
        let pseudo = match path
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["@objectAddress"] => Some("id"),
            ["@usedHeapSize"] => Some("shallow_size"),
            ["@retainedHeapSize"] => Some("retained_size"),
            ["@class", "name"] | ["@className"] => Some("class_name"),
            _ => None,
        };
        if let Some(column) = pseudo {
            if !self.context.object_columns {
                return Err(StoreError::InvalidQuery(
                    "heap property requires object source".into(),
                ));
            }
            return Ok(format!("q.{}", quote(column)));
        }
        if path.len() != 1 {
            if !self.context.object_columns {
                return Err(StoreError::InvalidQuery(
                    "reference-field chains require an object source".into(),
                ));
            }
            return field_paths::lower(self, path);
        }
        let name = &path[0];
        if !self.context.object_source {
            // Identifiers are quoted, never interpolated as executable SQL.
            return Ok(format!("q.{}", quote(name)));
        }
        let parameter = self.bind(SqlValue::Text(name.clone()));
        let types = self
            .field_types
            .get(name)
            .ok_or_else(|| StoreError::InvalidQuery(format!("unknown instance field {name}")))?;
        let categories = types
            .iter()
            .map(|t| field_type(t))
            .collect::<Result<Vec<_>, _>>()?;
        let kind = categories
            .first()
            .copied()
            .ok_or_else(|| StoreError::InvalidQuery("field has no type".into()))?;
        if categories.iter().any(|category| *category != kind) {
            return Err(StoreError::InvalidQuery(format!(
                "field {name} has incompatible types across selected objects"
            )));
        }
        let value = if kind == "UBIGINT" {
            "NULLIF(f.value,'0')"
        } else {
            "f.value"
        };
        Ok(format!(
            "(SELECT CAST({value} AS {kind}) FROM heap_fields f WHERE f.snapshot_index=q.snapshot_index AND f.object_id=q.id AND f.name={parameter} ORDER BY f.ordinal LIMIT 1)"
        ))
    }
}
fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}
fn parse_u64(value: &str) -> Result<u64, StoreError> {
    let value = if let Some(hex) = value.strip_prefix("0x") {
        u64::from_str_radix(hex, 16)
    } else {
        value.parse()
    };
    value.map_err(|_| StoreError::InvalidQuery("invalid source object ID".into()))
}
fn is_aggregate(e: &Expr) -> bool {
    match e {
        Expr::Function {
            name: Function::Count | Function::Sum | Function::Min | Function::Max | Function::Avg,
            ..
        } => true,
        Expr::Binary { left, right, .. } => is_aggregate(left) || is_aggregate(right),
        Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
            is_aggregate(expression)
        }
        _ => false,
    }
}

fn field_types(
    db: &Database,
    source: &Source,
    snapshot: u64,
    names: &HashSet<String>,
) -> Result<HashMap<String, Vec<String>>, StoreError> {
    if names.is_empty() || matches!(source, Source::Table { .. }) {
        return Ok(HashMap::new());
    }
    let mut compiler = Compiler {
        bindings: Vec::new(),
        parameter_indices: HashMap::new(),
        context: Context {
            object_source: true,
            object_columns: true,
        },
        aliases: Vec::new(),
        field_types: HashMap::new(),
        resolved_paths: HashMap::new(),
    };
    let relation = compiler.source(source, snapshot, false)?;
    let placeholders = names
        .iter()
        .map(|name| compiler.bind(SqlValue::Text(name.clone())))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT DISTINCT f.name,f.type_name FROM {relation} JOIN heap_fields f ON q.snapshot_index=f.snapshot_index AND q.id=f.object_id WHERE f.name IN ({placeholders}) AND NOT EXISTS (SELECT 1 FROM heap_fields earlier WHERE earlier.snapshot_index=f.snapshot_index AND earlier.object_id=f.object_id AND earlier.name=f.name AND earlier.ordinal<f.ordinal)"
    );
    let mut statement = db.conn.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(compiler.bindings.iter()))?;
    let mut types: HashMap<String, Vec<String>> = HashMap::new();
    while let Some(row) = rows.next()? {
        types.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    Ok(types)
}

fn field_type(type_name: &str) -> Result<&'static str, StoreError> {
    match type_name {
        "byte" | "short" | "int" | "long" | "char" => Ok("HUGEINT"),
        "float" | "double" => Ok("DOUBLE"),
        "object" => Ok("UBIGINT"),
        "boolean" => Ok("BOOLEAN"),
        other => Err(StoreError::InvalidQuery(format!(
            "unsupported field scalar type {other}"
        ))),
    }
}

fn validate_regex(pattern: &str) -> Result<(), StoreError> {
    let unsupported = ["(?=", "(?!", "(?<=", "(?<!", "(?>", "\\k<"];
    if unsupported.iter().any(|s| pattern.contains(s))
        || pattern
            .as_bytes()
            .windows(2)
            .any(|w| w[0] == b'\\' && (b'1'..=b'9').contains(&w[1]))
    {
        return Err(StoreError::InvalidQuery(
            "regex lookaround, atomic groups and backreferences are unsupported by the RE2 backend"
                .into(),
        ));
    }
    Ok(())
}

fn required_fields(query: &Query) -> HashSet<String> {
    fn visit(expression: &Expr, fields: &mut HashSet<String>) {
        match expression {
            Expr::Property { path } if path.len() == 1 && !path[0].starts_with('@') => {
                fields.insert(path[0].clone());
            }
            Expr::Binary { left, right, .. } => {
                visit(left, fields);
                visit(right, fields);
            }
            Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
                visit(expression, fields)
            }
            Expr::Function { arguments, .. } => {
                for e in arguments {
                    visit(e, fields);
                }
            }
            _ => {}
        }
    }
    let mut fields = HashSet::new();
    for p in &query.projections {
        visit(&p.expression, &mut fields);
    }
    if let Some(filter) = &query.filter {
        visit(filter, &mut fields);
    }
    for e in &query.group_by {
        visit(e, &mut fields);
    }
    let aliases: HashSet<_> = query
        .projections
        .iter()
        .filter_map(|p| p.alias.as_deref())
        .collect();
    for order in &query.order_by {
        if matches!(&order.expression,Expr::Property{path} if path.len()==1 && aliases.contains(path[0].as_str()))
        {
            continue;
        }
        visit(&order.expression, &mut fields);
    }
    fields
}

// Display is a UI preview unless the selected source can conservatively prove
// that every displayed value is complete. Never filter silently on a prefix.
fn validate_to_string(
    db: &Database,
    query: &Query,
    snapshot: u64,
    weak: bool,
) -> Result<(), StoreError> {
    let mut expressions: Vec<&Expr> = query
        .projections
        .iter()
        .map(|p| &p.expression)
        .chain(query.filter.iter())
        .chain(query.group_by.iter())
        .chain(query.order_by.iter().map(|o| &o.expression))
        .collect();
    let mut uses_to_string = false;
    while let Some(expression) = expressions.pop() {
        match expression {
            Expr::Function { name, arguments } => {
                uses_to_string |= matches!(name, Function::ToString);
                expressions.extend(arguments);
            }
            Expr::Binary { left, right, .. } => {
                expressions.push(left);
                expressions.push(right);
            }
            Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
                expressions.push(expression)
            }
            _ => {}
        }
    }
    if !uses_to_string {
        return Ok(());
    }
    if matches!(&query.source, Source::Table { name } if name != "objects") {
        return Err(StoreError::InvalidQuery(
            "ToString requires an object source".into(),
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
    let marker = compiler.bind(SqlValue::Text("…".into()));
    let sql = format!(
        "SELECT EXISTS(SELECT 1 FROM {relation} WHERE q.display IS NULL OR ends_with(q.display,{marker}))"
    );
    let incomplete: bool =
        db.conn
            .query_row(&sql, params_from_iter(compiler.bindings.iter()), |row| {
                row.get(0)
            })?;
    if incomplete {
        return Err(StoreError::InvalidQuery("ToString is unsupported for this source: decoded strings are missing or may be truncated previews; the entire source is checked before filtering".into()));
    }
    Ok(())
}
