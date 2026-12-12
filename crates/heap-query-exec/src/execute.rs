use crate::{api::*, numeric, pattern};
use heap_query::{BinaryOp as B, Expr, Function as F, Literal, Query, UnaryOp};
use num_bigint::BigInt;
use num_rational::BigRational;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
};

#[derive(Debug, Clone)]
enum Key {
    Null,
    Bool(bool),
    Exact(BigRational),
    Float(f64),
    Text(String),
}
impl Key {
    fn tag(&self) -> u8 {
        match self {
            Self::Null => 0,
            Self::Bool(_) => 1,
            Self::Exact(_) => 2,
            Self::Float(_) => 3,
            Self::Text(_) => 4,
        }
    }
}
impl PartialEq for Key {
    fn eq(&self, b: &Self) -> bool {
        self.cmp(b) == Ordering::Equal
    }
}
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
impl Ord for Key {
    fn cmp(&self, b: &Self) -> Ordering {
        match (self, b) {
            (Self::Null, Self::Null) => Ordering::Equal,
            (Self::Bool(a), Self::Bool(b)) => a.cmp(b),
            (Self::Exact(a), Self::Exact(b)) => a.cmp(b),
            (Self::Float(a), Self::Float(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            _ => self.tag().cmp(&b.tag()),
        }
    }
}
fn key(value: &Scalar) -> Result<Key, ExecutionError> {
    Ok(match value {
        v if numeric::null(v) => Key::Null,
        Scalar::Boolean(v) => Key::Bool(*v),
        Scalar::Text(v) => Key::Text(v.clone()),
        Scalar::Float32(v) => {
            if v.is_nan() {
                return Err(ExecutionError::unsupported(
                    "NaN grouping/distinct/ordering has no frozen policy",
                ));
            }
            Key::Float(if *v == 0.0 { 0.0 } else { f64::from(*v) })
        }
        Scalar::Float64(v) => {
            if v.is_nan() {
                return Err(ExecutionError::unsupported(
                    "NaN grouping/distinct/ordering has no frozen policy",
                ));
            }
            Key::Float(if *v == 0.0 { 0.0 } else { *v })
        }
        v => Key::Exact(numeric::rational(v)?),
    })
}
fn size(value: &Scalar) -> usize {
    128usize.saturating_add(match value {
        Scalar::Text(s) | Scalar::Decimal(s) => s.len().saturating_mul(4),
        Scalar::Integer(n) => n.to_signed_bytes_le().len().saturating_mul(4),
        _ => 32,
    })
}
fn boolean(value: Scalar) -> Result<Option<bool>, ExecutionError> {
    if numeric::null(&value) {
        return Ok(None);
    }
    if let Scalar::Boolean(value) = value {
        Ok(Some(value))
    } else {
        Err(ExecutionError::new(
            ExecutionErrorKind::Type,
            "predicate requires BOOLEAN or NULL",
        ))
    }
}
fn bool_value(value: Option<bool>) -> Scalar {
    value.map_or(Scalar::Null, Scalar::Boolean)
}
fn aggregate(name: F) -> bool {
    matches!(name, F::Count | F::Sum | F::Min | F::Max | F::Avg)
}

struct GroupView<'a> {
    expressions: &'a [Expr],
    keys: &'a [Scalar],
    aggregates: &'a [Expr],
    values: &'a [Scalar],
}
struct Engine<'a, S: ?Sized> {
    source: &'a S,
    context: &'a QueryContext,
    memory: usize,
    scanned: u64,
    patterns: BTreeMap<(bool, String), Regex>,
    numeric_literals: [BTreeMap<String, Scalar>; 2],
}
impl<S: QuerySource + ?Sized> Engine<'_, S> {
    fn charge(&mut self, bytes: usize) -> Result<(), ExecutionError> {
        self.memory = self
            .memory
            .checked_add(bytes)
            .ok_or_else(|| ExecutionError::budget("memory accounting overflow"))?;
        if self.memory > self.context.max_memory_bytes {
            return Err(ExecutionError::budget(
                "query retained-memory budget exceeded",
            ));
        }
        Ok(())
    }
    fn release(&mut self, bytes: usize) {
        self.memory = self.memory.saturating_sub(bytes);
    }
    // Cache lazily, so invalid literals in untaken short-circuit branches keep
    // their existing behavior. Integer and decimal spellings have separate keys.
    fn numeric_literal(&mut self, text: &str, decimal: bool) -> Result<Scalar, ExecutionError> {
        let index = usize::from(decimal);
        if let Some(value) = self.numeric_literals[index].get(text) {
            return Ok(value.clone());
        }
        let value = if decimal {
            numeric::decimal(text)?;
            Scalar::Decimal(text.to_owned())
        } else {
            if text.len() > 4096 {
                return Err(ExecutionError::budget(
                    "integer literal exceeds digit budget",
                ));
            }
            let number = text.parse::<BigInt>().map_err(|_| {
                ExecutionError::new(ExecutionErrorKind::InvalidQuery, "invalid integer literal")
            })?;
            numeric::exact(BigRational::from_integer(number), false)?
        };
        self.charge(
            128usize
                .saturating_add(text.len().saturating_mul(4))
                .saturating_add(size(&value)),
        )?;
        self.numeric_literals[index].insert(text.to_owned(), value.clone());
        Ok(value)
    }
    fn eval(
        &mut self,
        expression: &Expr,
        row: &QueryRow,
        group: Option<&GroupView<'_>>,
    ) -> Result<Scalar, ExecutionError> {
        self.context.check_cancelled()?;
        if let Some(g) = group {
            if let Some(i) = g.expressions.iter().position(|e| e == expression) {
                return Ok(g.keys[i].clone());
            }
            if let Some(i) = g.aggregates.iter().position(|e| e == expression) {
                return Ok(g.values[i].clone());
            }
        }
        let value = match expression {
            Expr::Wildcard => row.object_address.map(Scalar::Reference).ok_or_else(|| {
                ExecutionError::unsupported("wildcard is not a scalar on this row")
            })?,
            Expr::Property { path } => {
                if group.is_some() {
                    return Err(ExecutionError::new(
                        ExecutionErrorKind::InvalidQuery,
                        "ungrouped property in aggregate query",
                    ));
                }
                self.source.property(row, path)?
            }
            Expr::Literal { value } => match value {
                Literal::Null => Scalar::Null,
                Literal::Boolean(v) => Scalar::Boolean(*v),
                Literal::String(v) => Scalar::Text(v.clone()),
                Literal::Integer(v) => self.numeric_literal(v, false)?,
                Literal::Decimal(v) => self.numeric_literal(v, true)?,
            },
            Expr::Unary { op, expression } => {
                let value = self.eval(expression, row, group)?;
                match op {
                    UnaryOp::Not => bool_value(boolean(value)?.map(|b| !b)),
                    UnaryOp::Negate => numeric::negate(value)?,
                    UnaryOp::Positive => {
                        if numeric::null(&value) {
                            Scalar::Null
                        } else if matches!(value, Scalar::Float32(_) | Scalar::Float64(_)) {
                            value
                        } else {
                            numeric::rational(&value)?;
                            if matches!(value, Scalar::Reference(_)) {
                                return Err(ExecutionError::new(
                                    ExecutionErrorKind::Type,
                                    "unary + on reference",
                                ));
                            }
                            value
                        }
                    }
                }
            }
            Expr::IsNull {
                expression,
                negated,
            } => Scalar::Boolean(numeric::null(&self.eval(expression, row, group)?) != *negated),
            Expr::Binary {
                left,
                op: B::And,
                right,
            } => {
                let a = boolean(self.eval(left, row, group)?)?;
                if a == Some(false) {
                    Scalar::Boolean(false)
                } else {
                    let b = boolean(self.eval(right, row, group)?)?;
                    bool_value(match (a, b) {
                        (_, Some(false)) => Some(false),
                        (Some(true), Some(true)) => Some(true),
                        _ => None,
                    })
                }
            }
            Expr::Binary {
                left,
                op: B::Or,
                right,
            } => {
                let a = boolean(self.eval(left, row, group)?)?;
                if a == Some(true) {
                    Scalar::Boolean(true)
                } else {
                    let b = boolean(self.eval(right, row, group)?)?;
                    bool_value(match (a, b) {
                        (_, Some(true)) => Some(true),
                        (Some(false), Some(false)) => Some(false),
                        _ => None,
                    })
                }
            }
            Expr::Binary { left, op, right } => {
                let a = self.eval(left, row, group)?;
                let b = self.eval(right, row, group)?;
                match op {
                    B::Add | B::Subtract | B::Multiply | B::Divide | B::Modulo => {
                        numeric::arithmetic(&a, *op, &b)?
                    }
                    B::Like | B::RegexMatch => {
                        if numeric::null(&a) || numeric::null(&b) {
                            Scalar::Null
                        } else {
                            let (Scalar::Text(text), Scalar::Text(pattern)) = (&a, &b) else {
                                return Err(ExecutionError::new(
                                    ExecutionErrorKind::Type,
                                    "LIKE/regex requires two text values",
                                ));
                            };
                            let cache_key = (*op == B::RegexMatch, pattern.clone());
                            if !self.patterns.contains_key(&cache_key) {
                                if pattern.len() > 4096 {
                                    return Err(ExecutionError::budget(
                                        "pattern exceeds 4096 bytes",
                                    ));
                                }
                                self.charge(2 * 1024 * 1024 + pattern.len() * 4)?;
                                let regex = if cache_key.0 {
                                    pattern::mat_regex(pattern)?
                                } else {
                                    pattern::sql_like(pattern)?
                                };
                                self.patterns.insert(cache_key.clone(), regex);
                            }
                            let regex = self.patterns.get(&cache_key).ok_or_else(|| {
                                ExecutionError::new(
                                    ExecutionErrorKind::InvalidQuery,
                                    "regex cache missing",
                                )
                            })?;
                            Scalar::Boolean(regex.is_match(text))
                        }
                    }
                    B::Eq | B::NotEq | B::Less | B::LessEq | B::Greater | B::GreaterEq => {
                        if numeric::null(&a) || numeric::null(&b) {
                            Scalar::Null
                        } else {
                            let cmp = numeric::compare(&a, &b)?;
                            Scalar::Boolean(match op {
                                B::Eq => cmp == Some(Ordering::Equal),
                                B::NotEq => cmp != Some(Ordering::Equal),
                                B::Less => cmp == Some(Ordering::Less),
                                B::LessEq => matches!(cmp, Some(Ordering::Less | Ordering::Equal)),
                                B::Greater => cmp == Some(Ordering::Greater),
                                B::GreaterEq => {
                                    matches!(cmp, Some(Ordering::Greater | Ordering::Equal))
                                }
                                _ => false,
                            })
                        }
                    }
                    _ => return Err(ExecutionError::unsupported("unsupported binary operator")),
                }
            }
            Expr::Function { name, arguments } => {
                if aggregate(*name) {
                    return Err(ExecutionError::new(
                        ExecutionErrorKind::InvalidQuery,
                        "aggregate evaluated outside grouping",
                    ));
                }
                if *name == F::ClassOf {
                    return Err(ExecutionError::unsupported(
                        "classof requires a class-object IR contract",
                    ));
                }
                let argument = arguments.first().ok_or_else(|| {
                    ExecutionError::new(
                        ExecutionErrorKind::InvalidQuery,
                        "function requires one argument",
                    )
                })?;
                let value = if matches!(argument, Expr::Wildcard) {
                    None
                } else {
                    Some(self.eval(argument, row, group)?)
                };
                if value.as_ref().is_some_and(numeric::null) {
                    Scalar::Null
                } else {
                    match name {
                        F::ToString => {
                            let display = self.source.to_string(row, value.as_ref())?;
                            if !matches!(display, Scalar::Text(_) | Scalar::Null) {
                                return Err(ExecutionError::new(
                                    ExecutionErrorKind::Type,
                                    "to_string adapter must return complete text or NULL",
                                ));
                            }
                            display
                        }
                        F::ShallowSize | F::RetainedSize => {
                            let address = match value {
                                None => row.object_address,
                                Some(Scalar::Reference(n)) => Some(n),
                                _ => {
                                    return Err(ExecutionError::new(
                                        ExecutionErrorKind::Type,
                                        "size function requires an object reference",
                                    ));
                                }
                            };
                            let target = QueryRow {
                                object_address: address,
                                columns: BTreeMap::new(),
                                source_context: None,
                            };
                            if target.object_address.is_none() {
                                return Err(ExecutionError::unsupported(
                                    "source has no object identity",
                                ));
                            }
                            self.source.property(
                                &target,
                                &[if *name == F::ShallowSize {
                                    "@usedHeapSize"
                                } else {
                                    "@retainedHeapSize"
                                }
                                .into()],
                            )?
                        }
                        _ => {
                            return Err(ExecutionError::unsupported("unsupported scalar function"));
                        }
                    }
                }
            }
        };
        if size(&value) > self.context.max_memory_bytes {
            return Err(ExecutionError::budget("scalar exceeds query memory budget"));
        }
        Ok(if numeric::null(&value) {
            Scalar::Null
        } else {
            value
        })
    }
    fn project(
        &mut self,
        q: &Query,
        row: &QueryRow,
        group: Option<&GroupView<'_>>,
    ) -> Result<Vec<(String, Scalar)>, ExecutionError> {
        let mut values = Vec::new();
        let mut names = BTreeSet::new();
        for (index, p) in q.projections.iter().enumerate() {
            if p.expression == Expr::Wildcard {
                if p.alias.is_some() || group.is_some() {
                    return Err(ExecutionError::unsupported(
                        "aliased/grouped SELECT * is unsupported",
                    ));
                }
                for (name, value) in self.source.wildcard(row)? {
                    if !names.insert(name.clone()) {
                        return Err(ExecutionError::new(
                            ExecutionErrorKind::InvalidQuery,
                            "duplicate output column",
                        ));
                    }
                    values.push((name, value));
                }
            } else {
                let name = p.alias.clone().unwrap_or_else(|| {
                    if let Expr::Property { path } = &p.expression {
                        path.join(".")
                    } else {
                        format!("column_{}", index + 1)
                    }
                });
                if !names.insert(name.clone()) {
                    return Err(ExecutionError::new(
                        ExecutionErrorKind::InvalidQuery,
                        "duplicate output column",
                    ));
                }
                values.push((name, self.eval(&p.expression, row, group)?));
            }
        }
        Ok(values)
    }
    fn sort_keys(
        &mut self,
        q: &Query,
        row: &QueryRow,
        group: Option<&GroupView<'_>>,
    ) -> Result<Vec<SortKey>, ExecutionError> {
        q.order_by.iter().map(|order| {
            let resolved = if let Expr::Property { path } = &order.expression {
                if path.len() == 1 { q.projections.iter().find(|p| p.alias.as_ref() == Some(&path[0])).map(|p| &p.expression) } else { None }
            } else if let Expr::Literal { value: Literal::Integer(n) } = &order.expression {
                if q.projections.iter().any(|p| p.expression == Expr::Wildcard) {
                    return Err(ExecutionError::unsupported("ORDER BY ordinal with wildcard requires a schema-column-order contract"));
                }
                let index = n.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or_else(|| ExecutionError::new(ExecutionErrorKind::InvalidQuery, "ORDER BY ordinal must be positive"))?;
                Some(&q.projections.get(index).ok_or_else(|| ExecutionError::new(ExecutionErrorKind::InvalidQuery, "ORDER BY ordinal exceeds projection count"))?.expression)
            } else { None };
            let value = self.eval(resolved.unwrap_or(&order.expression), row, group)?;
            Ok(SortKey { value: key(&value)?, descending: order.descending })
        }).collect()
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct SortKey {
    value: Key,
    descending: bool,
}
impl PartialOrd for SortKey {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
impl Ord for SortKey {
    fn cmp(&self, b: &Self) -> Ordering {
        match (&self.value, &b.value) {
            (Key::Null, Key::Null) => Ordering::Equal,
            (Key::Null, _) => Ordering::Greater,
            (_, Key::Null) => Ordering::Less,
            _ => {
                let cmp = self.value.cmp(&b.value);
                if self.descending { cmp.reverse() } else { cmp }
            }
        }
    }
}
#[derive(Debug)]
struct Entry {
    pending_row: Option<QueryRow>,
    values: Vec<(String, Scalar)>,
    keys: Vec<SortKey>,
    sequence: u64,
    bytes: usize,
}
impl PartialEq for Entry {
    fn eq(&self, b: &Self) -> bool {
        self.cmp(b) == Ordering::Equal
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
impl Ord for Entry {
    fn cmp(&self, b: &Self) -> Ordering {
        self.keys.cmp(&b.keys).then(self.sequence.cmp(&b.sequence))
    }
}

struct Collector {
    ordered: bool,
    distinct: bool,
    seen: BTreeSet<Vec<Key>>,
    heap: BinaryHeap<Entry>,
    page: Vec<Entry>,
    skip: u64,
    take: u64,
    target: u64,
    matched: u64,
    more: bool,
    types: Vec<u8>,
}
impl Collector {
    fn new(q: &Query, c: &QueryContext) -> Result<Self, ExecutionError> {
        let take = c
            .limit
            .min(q.limit.map_or(u64::MAX, |n| n.saturating_sub(c.cursor)));
        let skip = q.offset.checked_add(c.cursor).ok_or_else(|| {
            ExecutionError::new(ExecutionErrorKind::InvalidQuery, "offset + cursor overflow")
        })?;
        let probe = u64::from(q.limit.is_none_or(|n| c.cursor.saturating_add(take) < n));
        let target = skip
            .checked_add(take)
            .and_then(|n| n.checked_add(probe))
            .ok_or_else(|| {
                ExecutionError::new(
                    ExecutionErrorKind::InvalidQuery,
                    "pagination window overflow",
                )
            })?;
        Ok(Self {
            ordered: !q.order_by.is_empty(),
            distinct: q.distinct,
            seen: BTreeSet::new(),
            heap: BinaryHeap::new(),
            page: Vec::new(),
            skip,
            take,
            target,
            matched: 0,
            more: false,
            types: Vec::new(),
        })
    }
    fn accept<S: QuerySource + ?Sized>(
        &mut self,
        engine: &mut Engine<'_, S>,
        entry: Entry,
    ) -> Result<bool, ExecutionError> {
        if self.distinct {
            let keys = entry
                .values
                .iter()
                .map(|(_, v)| key(v))
                .collect::<Result<Vec<_>, _>>()?;
            if self.seen.contains(&keys) {
                return Ok(false);
            }
            if self.seen.len() >= engine.context.max_buffered_rows {
                return Err(ExecutionError::budget("DISTINCT row budget exceeded"));
            }
            engine.charge(entry.bytes.saturating_mul(2))?;
            self.seen.insert(keys);
        }
        if self.ordered {
            if self.types.is_empty() {
                self.types = vec![0; entry.keys.len()];
            }
            for (expected, key) in self.types.iter_mut().zip(&entry.keys) {
                let actual = key.value.tag();
                if actual != 0 {
                    if *expected != 0 && *expected != actual {
                        return Err(ExecutionError::new(
                            ExecutionErrorKind::Type,
                            "incompatible ORDER BY value types",
                        ));
                    }
                    *expected = actual;
                }
            }
            if (self.heap.len() as u64) < self.target {
                if self.heap.len() >= engine.context.max_buffered_rows {
                    return Err(ExecutionError::budget("ORDER BY/top-K row budget exceeded"));
                }
                engine.charge(entry.bytes)?;
                self.heap.push(entry);
            } else if self.heap.peek().is_some_and(|worst| entry < *worst) {
                if let Some(old) = self.heap.pop() {
                    engine.release(old.bytes);
                }
                engine.charge(entry.bytes)?;
                self.heap.push(entry);
            }
            return Ok(false);
        }
        self.matched = self
            .matched
            .checked_add(1)
            .ok_or_else(|| ExecutionError::budget("row count overflow"))?;
        if self.matched <= self.skip {
            return Ok(false);
        }
        if (self.page.len() as u64) < self.take {
            if self.page.len() >= engine.context.max_buffered_rows {
                return Err(ExecutionError::budget("output page row budget exceeded"));
            }
            engine.charge(entry.bytes)?;
            self.page.push(entry);
            Ok(self.matched >= self.target)
        } else {
            self.more = true;
            Ok(true)
        }
    }
    fn finish(mut self) -> (Vec<Entry>, bool) {
        if self.ordered {
            let entries = self.heap.into_sorted_vec();
            self.more = (entries.len() as u64) > self.skip.saturating_add(self.take);
            self.page = entries
                .into_iter()
                .skip(usize::try_from(self.skip).unwrap_or(usize::MAX))
                .take(usize::try_from(self.take).unwrap_or(usize::MAX))
                .collect();
        }
        (self.page, self.more)
    }
}

#[derive(Debug)]
enum Accumulator {
    Count(u64),
    Sum {
        value: Option<Scalar>,
        count: u64,
        average: bool,
    },
    Extreme {
        value: Option<Scalar>,
        minimum: bool,
    },
}
impl Accumulator {
    fn new(function: F) -> Self {
        match function {
            F::Count => Self::Count(0),
            F::Sum | F::Avg => Self::Sum {
                value: None,
                count: 0,
                average: function == F::Avg,
            },
            _ => Self::Extreme {
                value: None,
                minimum: function == F::Min,
            },
        }
    }
    fn bytes(&self) -> usize {
        128 + match self {
            Self::Sum { value: Some(v), .. } | Self::Extreme { value: Some(v), .. } => size(v),
            _ => 0,
        }
    }
    fn add(&mut self, value: Scalar) -> Result<(), ExecutionError> {
        if numeric::null(&value) {
            return Ok(());
        }
        match self {
            Self::Count(count) => {
                *count = count
                    .checked_add(1)
                    .ok_or_else(|| ExecutionError::budget("COUNT overflow"))?
            }
            Self::Sum {
                value: sum, count, ..
            } => {
                if matches!(
                    value,
                    Scalar::Reference(_) | Scalar::Boolean(_) | Scalar::Text(_)
                ) {
                    return Err(ExecutionError::new(
                        ExecutionErrorKind::Type,
                        "SUM/AVG requires numeric values",
                    ));
                }
                *sum = Some(match sum.take() {
                    Some(old) => numeric::arithmetic(&old, B::Add, &value)?,
                    None => {
                        if !matches!(value, Scalar::Float32(_) | Scalar::Float64(_)) {
                            numeric::rational(&value)?;
                        }
                        value
                    }
                });
                *count = count
                    .checked_add(1)
                    .ok_or_else(|| ExecutionError::budget("aggregate count overflow"))?;
            }
            Self::Extreme {
                value: old,
                minimum,
            } => {
                if matches!(&value, Scalar::Float32(n) if n.is_nan())
                    || matches!(&value, Scalar::Float64(n) if n.is_nan())
                {
                    return Err(ExecutionError::unsupported(
                        "MIN/MAX over NaN has no frozen policy",
                    ));
                }
                let replace = match old {
                    None => true,
                    Some(prior) => match numeric::compare(&value, prior)? {
                        Some(cmp) => {
                            if *minimum {
                                cmp == Ordering::Less
                            } else {
                                cmp == Ordering::Greater
                            }
                        }
                        None => {
                            return Err(ExecutionError::unsupported(
                                "MIN/MAX over NaN has no frozen policy",
                            ));
                        }
                    },
                };
                if replace {
                    *old = Some(value);
                }
            }
        }
        Ok(())
    }
    fn finish(&self) -> Result<Scalar, ExecutionError> {
        Ok(match self {
            Self::Count(count) => Scalar::Unsigned(*count),
            Self::Extreme { value, .. } => value.clone().unwrap_or(Scalar::Null),
            Self::Sum { value: None, .. } => Scalar::Null,
            Self::Sum {
                value: Some(value),
                average: false,
                ..
            } => value.clone(),
            Self::Sum {
                value: Some(value),
                count,
                average: true,
            } => match value {
                Scalar::Float32(n) => {
                    if *count > 1 << 24 {
                        return Err(ExecutionError::unsupported(
                            "Float32 AVG count exceeds exact denominator range",
                        ));
                    }
                    Scalar::Float32(*n / (*count as f32))
                }
                Scalar::Float64(n) => {
                    if *count > 1 << 53 {
                        return Err(ExecutionError::unsupported(
                            "Float64 AVG count exceeds exact denominator range",
                        ));
                    }
                    Scalar::Float64(*n / (*count as f64))
                }
                _ => numeric::exact(
                    numeric::rational(value)? / BigRational::from_integer(BigInt::from(*count)),
                    true,
                )?,
            },
        })
    }
}
struct Group {
    keys: Vec<Scalar>,
    states: Vec<Accumulator>,
}

fn walk(
    expression: &Expr,
    depth: usize,
    inside_aggregate: bool,
    aggs: &mut Vec<Expr>,
    allow_aggregate: bool,
) -> Result<(), ExecutionError> {
    if depth > 64 {
        return Err(ExecutionError::new(
            ExecutionErrorKind::InvalidQuery,
            "expression nesting exceeds 64",
        ));
    }
    match expression {
        Expr::Property { path } if path.is_empty() || path.len() > 16 => {
            return Err(ExecutionError::new(
                ExecutionErrorKind::InvalidQuery,
                "property path must contain 1..16 segments",
            ));
        }
        Expr::Binary { left, right, .. } => {
            walk(left, depth + 1, inside_aggregate, aggs, allow_aggregate)?;
            walk(right, depth + 1, inside_aggregate, aggs, allow_aggregate)?;
        }
        Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => walk(
            expression,
            depth + 1,
            inside_aggregate,
            aggs,
            allow_aggregate,
        )?,
        Expr::Function { name, arguments } => {
            if arguments.len() != 1 {
                return Err(ExecutionError::new(
                    ExecutionErrorKind::InvalidQuery,
                    "function requires exactly one argument",
                ));
            }
            if *name == F::ClassOf {
                return Err(ExecutionError::unsupported(
                    "classof requires a class-object IR contract",
                ));
            }
            if aggregate(*name) {
                if inside_aggregate || !allow_aggregate {
                    return Err(ExecutionError::new(
                        ExecutionErrorKind::InvalidQuery,
                        "nested aggregate or aggregate in WHERE/GROUP BY",
                    ));
                }
                if arguments[0] == Expr::Wildcard && *name != F::Count {
                    return Err(ExecutionError::new(
                        ExecutionErrorKind::InvalidQuery,
                        "only COUNT accepts aggregate wildcard",
                    ));
                }
                walk(&arguments[0], depth + 1, true, aggs, false)?;
                if !aggs.contains(expression) {
                    aggs.push(expression.clone());
                }
            } else {
                walk(
                    &arguments[0],
                    depth + 1,
                    inside_aggregate,
                    aggs,
                    allow_aggregate,
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn grouped(expression: &Expr, q: &Query, aggregates: &[Expr]) -> Result<(), ExecutionError> {
    if q.group_by.contains(expression) || aggregates.contains(expression) {
        return Ok(());
    }
    match expression {
        Expr::Property { .. } | Expr::Wildcard => {
            return Err(ExecutionError::new(
                ExecutionErrorKind::InvalidQuery,
                "projection/order expression is not grouped or aggregated",
            ));
        }
        Expr::Binary { left, right, .. } => {
            grouped(left, q, aggregates)?;
            grouped(right, q, aggregates)?;
        }
        Expr::Unary { expression, .. } | Expr::IsNull { expression, .. } => {
            grouped(expression, q, aggregates)?
        }
        Expr::Function { arguments, .. } => {
            for argument in arguments {
                grouped(argument, q, aggregates)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn entry<S: QuerySource + ?Sized>(
    engine: &mut Engine<'_, S>,
    q: &Query,
    row: &QueryRow,
    group: Option<&GroupView<'_>>,
    sequence: u64,
) -> Result<Entry, ExecutionError> {
    let values = engine.project(q, row, group)?;
    let keys = engine.sort_keys(q, row, group)?;
    let bytes = 512
        + values
            .iter()
            .map(|(name, v)| name.len() * 4 + size(v))
            .sum::<usize>()
        + keys
            .iter()
            .map(|k| match &k.value {
                Key::Text(s) => 128 + s.len() * 4,
                Key::Exact(n) => {
                    128 + (n.numer().to_signed_bytes_le().len()
                        + n.denom().to_signed_bytes_le().len())
                        * 4
                }
                _ => 128,
            })
            .sum::<usize>();
    Ok(Entry {
        pending_row: None,
        values,
        keys,
        sequence,
        bytes,
    })
}
fn json_scalar(value: Scalar) -> Result<Value, ExecutionError> {
    Ok(match value {
        Scalar::Null | Scalar::Reference(0) => Value::Null,
        Scalar::Boolean(n) => json!(n),
        Scalar::Text(s) => json!(s),
        Scalar::Signed(n) => json!(n.to_string()),
        Scalar::Unsigned(n) | Scalar::Reference(n) => json!(n.to_string()),
        Scalar::Integer(n) => json!(n.to_string()),
        Scalar::Decimal(s) => {
            numeric::decimal(&s)?;
            json!(s)
        }
        Scalar::Float32(n) => {
            if n.is_finite() {
                json!(n)
            } else {
                json!({"type":"float32","value":n.to_string()})
            }
        }
        Scalar::Float64(n) => {
            if n.is_finite() {
                json!(n)
            } else {
                json!({"type":"float64","value":n.to_string()})
            }
        }
    })
}

/// Execute one validated IR query. Does not parse source text or access a database.
pub fn execute<S: QuerySource + ?Sized>(
    source: &S,
    query: &Query,
    context: &QueryContext,
) -> Result<Value, ExecutionError> {
    context.check_cancelled()?;
    if query.projections.is_empty() {
        return Err(ExecutionError::new(
            ExecutionErrorKind::InvalidQuery,
            "query requires projections",
        ));
    }
    let mut aggs = Vec::new();
    for projection in &query.projections {
        walk(&projection.expression, 0, false, &mut aggs, true)?;
    }
    if let Some(filter) = &query.filter {
        walk(filter, 0, false, &mut aggs, false)?;
    }
    for expression in &query.group_by {
        walk(expression, 0, false, &mut aggs, false)?;
    }
    for order in &query.order_by {
        walk(&order.expression, 0, false, &mut aggs, true)?;
    }
    if query.distinct
        && !query
            .projections
            .iter()
            .any(|p| p.expression == Expr::Wildcard)
    {
        for order in &query.order_by {
            let alias = matches!(&order.expression, Expr::Property { path } if path.len() == 1 && query.projections.iter().any(|p| p.alias.as_ref() == Some(&path[0])));
            let ordinal = matches!(
                &order.expression,
                Expr::Literal {
                    value: Literal::Integer(_)
                }
            );
            if !alias
                && !ordinal
                && !query
                    .projections
                    .iter()
                    .any(|p| p.expression == order.expression)
            {
                return Err(ExecutionError::unsupported(
                    "DISTINCT requires ORDER BY expressions to be projected",
                ));
            }
        }
    }
    let aggregation = !aggs.is_empty() || !query.group_by.is_empty();
    if aggregation {
        for p in &query.projections {
            grouped(&p.expression, query, &aggs)?;
        }
        for order in &query.order_by {
            let alias = matches!(&order.expression,Expr::Property { path } if path.len()==1 && query.projections.iter().any(|p|p.alias.as_ref()==Some(&path[0])));
            if !alias {
                grouped(&order.expression, query, &aggs)?;
            }
        }
    }
    let mut collector = Collector::new(query, context)?;
    if collector.take == 0 {
        return Ok(
            json!({"items":[],"next_cursor":null,"next_offset":null,"truncated":false,"scanned_rows":"0"}),
        );
    }
    let mut engine = Engine {
        source,
        context,
        memory: 0,
        scanned: 0,
        patterns: BTreeMap::new(),
        numeric_literals: [BTreeMap::new(), BTreeMap::new()],
    };
    let mut group_index: BTreeMap<Vec<Key>, usize> = BTreeMap::new();
    let mut groups = Vec::<Group>::new();
    if aggregation && query.group_by.is_empty() {
        let states = aggs
            .iter()
            .map(|expr| {
                if let Expr::Function { name, .. } = expr {
                    Accumulator::new(*name)
                } else {
                    Accumulator::Count(0)
                }
            })
            .collect::<Vec<_>>();
        engine.charge(512 + states.iter().map(Accumulator::bytes).sum::<usize>())?;
        groups.push(Group {
            keys: Vec::new(),
            states,
        });
        group_index.insert(Vec::new(), 0);
    }
    let stream = source.scan(&query.source)?;
    for item in stream {
        context.check_cancelled()?;
        if engine.scanned >= context.max_scanned_rows {
            return Err(ExecutionError::budget("scan row budget exceeded"));
        }
        let row = item?;
        engine.scanned += 1;
        if let Some(filter) = &query.filter
            && boolean(engine.eval(filter, &row, None)?)? != Some(true)
        {
            continue;
        }
        if aggregation {
            let values = query
                .group_by
                .iter()
                .map(|e| engine.eval(e, &row, None))
                .collect::<Result<Vec<_>, _>>()?;
            let keys = values.iter().map(key).collect::<Result<Vec<_>, _>>()?;
            let index = if let Some(index) = group_index.get(&keys) {
                *index
            } else {
                if groups.len() >= context.max_buffered_rows {
                    return Err(ExecutionError::budget("GROUP BY row budget exceeded"));
                }
                let states = aggs
                    .iter()
                    .map(|expr| {
                        if let Expr::Function { name, .. } = expr {
                            Accumulator::new(*name)
                        } else {
                            Accumulator::Count(0)
                        }
                    })
                    .collect::<Vec<_>>();
                engine.charge(
                    512 + values.iter().map(size).sum::<usize>() * 4
                        + states.iter().map(Accumulator::bytes).sum::<usize>(),
                )?;
                let index = groups.len();
                groups.push(Group {
                    keys: values,
                    states,
                });
                group_index.insert(keys, index);
                index
            };
            for (expr, state) in aggs.iter().zip(&mut groups[index].states) {
                let Expr::Function { arguments, .. } = expr else {
                    return Err(ExecutionError::new(
                        ExecutionErrorKind::InvalidQuery,
                        "invalid aggregate plan",
                    ));
                };
                let value = if arguments[0] == Expr::Wildcard {
                    Scalar::Boolean(true)
                } else {
                    engine.eval(&arguments[0], &row, None)?
                };
                let before = state.bytes();
                state.add(value)?;
                engine.release(before);
                engine.charge(state.bytes())?;
            }
        } else {
            if !collector.ordered && !collector.distinct {
                if collector.matched < collector.skip {
                    collector.matched += 1;
                    continue;
                }
                if collector.page.len() as u64 >= collector.take {
                    collector.more = true;
                    break;
                }
            }
            let sequence = engine.scanned;
            let next = if collector.ordered && !collector.distinct {
                let keys = engine.sort_keys(query, &row, None)?;
                let bytes = 1024
                    + std::mem::size_of::<QueryRow>()
                    + row
                        .columns
                        .iter()
                        .map(|(name, value)| name.len() * 4 + size(value))
                        .sum::<usize>()
                    + keys
                        .iter()
                        .map(|key| match &key.value {
                            Key::Text(text) => 128 + text.len() * 4,
                            Key::Exact(value) => {
                                128 + (value.numer().to_signed_bytes_le().len()
                                    + value.denom().to_signed_bytes_le().len())
                                    * 4
                            }
                            _ => 128,
                        })
                        .sum::<usize>();
                Entry {
                    pending_row: Some(row),
                    values: Vec::new(),
                    keys,
                    sequence,
                    bytes,
                }
            } else {
                entry(&mut engine, query, &row, None, sequence)?
            };
            if collector.accept(&mut engine, next)? {
                break;
            }
        }
    }
    if aggregation {
        let row = QueryRow::default();
        for (sequence, group) in groups.iter().enumerate() {
            context.check_cancelled()?;
            let values = group
                .states
                .iter()
                .map(Accumulator::finish)
                .collect::<Result<Vec<_>, _>>()?;
            let view = GroupView {
                expressions: &query.group_by,
                keys: &group.keys,
                aggregates: &aggs,
                values: &values,
            };
            let next = entry(&mut engine, query, &row, Some(&view), sequence as u64)?;
            if collector.accept(&mut engine, next)? {
                break;
            }
        }
    }
    let (entries, more) = collector.finish();
    let count = entries.len() as u64;
    let mut items = Vec::new();
    for mut entry in entries {
        context.check_cancelled()?;
        if let Some(row) = entry.pending_row.take() {
            entry.values = engine.project(query, &row, None)?;
            engine.charge(
                512 + entry
                    .values
                    .iter()
                    .map(|(name, value)| name.len() * 4 + size(value))
                    .sum::<usize>(),
            )?;
        }
        let mut object = serde_json::Map::new();
        for (name, value) in entry.values {
            object.insert(name, json_scalar(value)?);
        }
        items.push(Value::Object(object));
    }
    let next = if more {
        Some(
            context
                .cursor
                .checked_add(count)
                .ok_or_else(|| ExecutionError::budget("next cursor overflow"))?
                .to_string(),
        )
    } else {
        None
    };
    let output = json!({"items":items,"next_cursor":next,"next_offset":next,"truncated":more,"scanned_rows":engine.scanned.to_string()});
    let encoded = serde_json::to_vec(&output)
        .map_err(|e| ExecutionError::new(ExecutionErrorKind::InvalidQuery, e.to_string()))?;
    if encoded.len() > context.max_output_bytes {
        return Err(ExecutionError::budget("JSON output byte budget exceeded"));
    }
    Ok(output)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod literal_cache_tests {
    use super::*;
    struct NoSource;
    impl QuerySource for NoSource {
        fn scan(
            &self,
            _: &heap_query::Source,
        ) -> Result<crate::api::RowStream<'_>, ExecutionError> {
            Err(ExecutionError::source("unused"))
        }
        fn property(&self, _: &QueryRow, _: &[String]) -> Result<Scalar, ExecutionError> {
            Err(ExecutionError::source("unused"))
        }
    }
    fn engine(context: &QueryContext) -> Engine<'_, NoSource> {
        Engine {
            source: &NoSource,
            context,
            memory: 0,
            scanned: 0,
            patterns: BTreeMap::new(),
            numeric_literals: [BTreeMap::new(), BTreeMap::new()],
        }
    }
    #[test]
    fn numeric_cache_keeps_exact_types_and_charges_once_per_spelling() {
        let context = QueryContext::default();
        let mut e = engine(&context);
        for (text, value) in [
            ("-9223372036854775808", Scalar::Signed(i64::MIN)),
            ("18446744073709551615", Scalar::Unsigned(u64::MAX)),
            (
                "18446744073709551616",
                Scalar::Integer("18446744073709551616".parse().unwrap()),
            ),
        ] {
            assert_eq!(e.numeric_literal(text, false).unwrap(), value);
            let charged = e.memory;
            for _ in 0..1000 {
                assert_eq!(e.numeric_literal(text, false).unwrap(), value);
            }
            assert_eq!(e.memory, charged);
        }
        assert_eq!(e.numeric_literal("1", false).unwrap(), Scalar::Signed(1));
        assert_eq!(
            e.numeric_literal("1", true).unwrap(),
            Scalar::Decimal("1".into())
        );
        assert_eq!(e.numeric_literals[0].len(), 4);
        assert_eq!(e.numeric_literals[1].len(), 1);
    }
    #[test]
    fn cache_is_lazy_budgeted_and_private_to_each_execution() {
        let context = QueryContext {
            max_memory_bytes: 160,
            ..QueryContext::default()
        };
        let mut e = engine(&context);
        let row = QueryRow {
            columns: BTreeMap::new(),
            object_address: None,
            source_context: None,
        };
        let skipped = Expr::Binary {
            op: B::And,
            left: Box::new(Expr::Literal {
                value: Literal::Boolean(false),
            }),
            right: Box::new(Expr::Literal {
                value: Literal::Integer("invalid".into()),
            }),
        };
        assert_eq!(
            e.eval(&skipped, &row, None).unwrap(),
            Scalar::Boolean(false)
        );
        assert!(e.numeric_literals.iter().all(BTreeMap::is_empty));
        assert_eq!(
            e.numeric_literal("1", false).unwrap_err().kind,
            ExecutionErrorKind::Budget
        );
        assert!(e.numeric_literals.iter().all(BTreeMap::is_empty));
        let normal = QueryContext::default();
        let mut fresh = engine(&normal);
        assert_eq!(
            fresh.numeric_literal("invalid", false).unwrap_err().kind,
            ExecutionErrorKind::InvalidQuery
        );
        assert!(fresh.numeric_literal(&"9".repeat(4097), false).is_err());
        assert!(fresh.numeric_literals.iter().all(BTreeMap::is_empty));
    }
}
