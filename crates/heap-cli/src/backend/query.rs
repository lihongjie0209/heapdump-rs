//! Storage adapter for the common SQL/OQL interpreter.
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use heap_model::{
    FieldValue, HeapValue,
    compact::{DenseAnalysis, EdgeStrength, ObjectFact},
};
use heap_parser::compact::FieldScalar;
use heap_query::Source;
use heap_query_exec::{
    ExecutionError, ExecutionErrorKind, QueryContext, QueryRow, QuerySource, RowStream, Scalar,
};
use heap_snapshot::{ObjectHandle, SnapshotFile, SnapshotView};
use serde_json::Value;

use super::{BackendError, Result, native};

fn source_error(error: impl std::fmt::Display) -> ExecutionError {
    ExecutionError::source(error.to_string())
}
fn invalid(message: impl Into<String>) -> ExecutionError {
    ExecutionError::new(ExecutionErrorKind::InvalidQuery, message)
}
const OBJECT_SOURCE_BIT: u64 = 1 << 32;
fn object_scan_row(address: u64, dense: u32, object_source: bool) -> QueryRow {
    QueryRow {
        object_address: Some(address),
        columns: BTreeMap::new(),
        source_context: Some(u64::from(dense) | (u64::from(object_source) << 32)),
    }
}
fn object_context(row: &QueryRow) -> std::result::Result<Option<(u32, bool)>, ExecutionError> {
    let Some(context) = row.source_context else {
        return Ok(None);
    };
    if context & !(u64::from(u32::MAX) | OBJECT_SOURCE_BIT) != 0 {
        return Err(invalid("invalid native object source context"));
    }
    Ok(Some((context as u32, context & OBJECT_SOURCE_BIT != 0)))
}

pub(super) fn execute(
    file: &SnapshotFile,
    query: &heap_query::Query,
    params: &Value,
    cancelled: Arc<AtomicBool>,
) -> Result<Value> {
    let index = usize::try_from(native::number(params, "snapshot_index", 0)?)
        .map_err(|_| BackendError::Invalid("snapshot index overflow".into()))?;
    let weak = params.get("include_weak").map_or(Ok(false), |v| {
        v.as_bool()
            .ok_or_else(|| BackendError::Invalid("include_weak must be boolean".into()))
    })?;
    let source = NativeSource {
        view: file.snapshot(index)?,
        snapshot: index,
        weak,
        analysis: OnceCell::new(),
        fields: RefCell::new(None),
        object_handle: RefCell::new(None),
        cancelled: Arc::clone(&cancelled),
    };
    let context = QueryContext {
        limit: native::number(params, "limit", 50)?,
        cursor: native::number(params, "offset", 0)?,
        max_scanned_rows: 50_000_000,
        cancelled: Some(cancelled),
        ..QueryContext::default()
    };
    let mut result = heap_query_exec::execute(&source, query, &context)?;
    if result.get("next_offset").is_none() {
        result["next_offset"] = result.get("next_cursor").cloned().unwrap_or(Value::Null);
    }
    Ok(result)
}

struct NativeSource<'a> {
    view: SnapshotView<'a>,
    snapshot: usize,
    weak: bool,
    analysis: OnceCell<DenseAnalysis>,
    fields: RefCell<Option<(u64, usize, Scalar)>>,
    object_handle: RefCell<Option<(u32, ObjectHandle<'a>)>>,
    cancelled: Arc<AtomicBool>,
}

impl NativeSource<'_> {
    fn object_fact(&self, dense: u32) -> std::result::Result<ObjectFact, ExecutionError> {
        let cached = self.object_handle.borrow();
        if let Some((id, handle)) = cached.as_ref()
            && *id == dense
        {
            return Ok(handle.fact().clone());
        }
        drop(cached);
        let handle = self.view.object_handle(dense).map_err(source_error)?;
        let fact = handle.fact().clone();
        *self.object_handle.borrow_mut() = Some((dense, handle));
        Ok(fact)
    }
    fn check_cancelled(&self) -> std::result::Result<(), ExecutionError> {
        if self.cancelled.load(Ordering::Relaxed) {
            Err(ExecutionError::new(
                ExecutionErrorKind::Cancelled,
                "query cancelled",
            ))
        } else {
            Ok(())
        }
    }
    fn analysis_row(
        &self,
        id: u32,
    ) -> std::result::Result<heap_analyzer::dense::AnalysisRow, ExecutionError> {
        self.check_cancelled()?;
        if !self.weak {
            return self.view.analysis_row(id).map_err(source_error);
        }
        let analysis = self.analysis()?;
        Ok((
            analysis.immediate_dominators[id as usize],
            analysis.retained_sizes[id as usize],
        ))
    }
    fn analysis(&self) -> std::result::Result<&DenseAnalysis, ExecutionError> {
        if self.analysis.get().is_none() {
            let result = self
                .view
                .analysis_with_control(self.weak, &|| self.cancelled.load(Ordering::Relaxed))
                .map_err(source_error)?;
            let _ = self.analysis.set(result);
        }
        self.analysis
            .get()
            .ok_or_else(|| source_error("analysis unavailable"))
    }
    fn object_row(
        &self,
        id: u32,
        object_source: bool,
    ) -> std::result::Result<QueryRow, ExecutionError> {
        self.check_cancelled()?;
        let object = self.object_fact(id)?;
        Ok(object_scan_row(object.address, id, object_source))
    }
    fn object(&self, row: &QueryRow) -> std::result::Result<(u32, ObjectFact), ExecutionError> {
        let dense = match object_context(row)? {
            Some((dense, _)) => dense,
            _ => self
                .view
                .find_object(
                    row.object_address
                        .ok_or_else(|| invalid("object context required"))?,
                )
                .map_err(source_error)?
                .ok_or_else(|| invalid("object not found"))?,
        };
        let fact = self.object_fact(dense)?;
        if row.object_address != Some(fact.address) {
            return Err(invalid(
                "source object identity does not match its dense index",
            ));
        }
        Ok((dense, fact))
    }
    fn all_fields(&self, dense: u32) -> std::result::Result<Vec<FieldValue>, ExecutionError> {
        self.check_cancelled()?;
        // The supported HPROF field count is class-level and bounded, not a heap-sized allocation.
        let object = self.object_fact(dense)?;
        let count = if object.kind == heap_model::compact::ObjectKind::Class {
            self.view
                .metadata()
                .classes
                .get(&object.address)
                .map(|c| c.static_fields.len())
                .unwrap_or(0)
        } else {
            object
                .class_address
                .and_then(|class| self.view.metadata().layouts.get(&class))
                .map(Vec::len)
                .unwrap_or(0)
        };
        if count > 65536 {
            return Err(ExecutionError::new(
                ExecutionErrorKind::Budget,
                "object field layout exceeds query materialization budget",
            ));
        }
        let cached = self.object_handle.borrow();
        let (_, handle) = cached
            .as_ref()
            .filter(|(id, _)| *id == dense)
            .ok_or_else(|| source_error("object metadata cache missing"))?;
        let values = handle.field_values(0, 65536).map_err(source_error)?;
        Ok(values)
    }
    fn field(
        &self,
        address: u64,
        name: &str,
        dense_hint: Option<u32>,
    ) -> std::result::Result<Scalar, ExecutionError> {
        self.check_cancelled()?;
        let dense = if let Some(id) = dense_hint {
            id
        } else {
            self.view
                .find_object(address)
                .map_err(source_error)?
                .ok_or_else(|| invalid(format!("unresolved reference {address}")))?
        };
        let object = self.object_fact(dense)?;
        if object.address != address {
            return Err(invalid(
                "source object identity does not match its dense index",
            ));
        }
        let (count, ordinal) = match object.kind {
            heap_model::compact::ObjectKind::Class => {
                self.view.metadata().classes.get(&address).map(|class| {
                    (
                        class.static_fields.len(),
                        class
                            .static_fields
                            .iter()
                            .position(|field| field.name == name),
                    )
                })
            }
            heap_model::compact::ObjectKind::Instance => object
                .class_address
                .and_then(|class| self.view.metadata().layouts.get(&class))
                .map(|layout| {
                    (
                        layout.len(),
                        layout.iter().position(|field| field.name == name),
                    )
                }),
            _ => None,
        }
        .unwrap_or((0, None));
        if count > 65536 {
            return Err(ExecutionError::new(
                ExecutionErrorKind::Budget,
                "object field layout exceeds query materialization budget",
            ));
        }
        let ordinal = ordinal
            .ok_or_else(|| invalid(format!("field {name} is missing on object {address}")))?;
        if let Some((cached_address, cached_ordinal, value)) = self.fields.borrow().as_ref()
            && *cached_address == address
            && *cached_ordinal == ordinal
        {
            return Ok(value.clone());
        }
        let cached = self.object_handle.borrow();
        let (_, handle) = cached
            .as_ref()
            .filter(|(id, _)| *id == dense)
            .ok_or_else(|| source_error("object metadata cache missing"))?;
        let value = handle
            .field_scalar(ordinal as u64)
            .map_err(source_error)?
            .ok_or_else(|| source_error("field layout ordinal missing"))?;
        let value = field_scalar(value)?;
        *self.fields.borrow_mut() = Some((address, ordinal, value.clone()));
        Ok(value)
    }
    fn metadata_property(
        &self,
        row: &QueryRow,
        name: &str,
    ) -> std::result::Result<Option<Scalar>, ExecutionError> {
        let (id, object) = self.object(row)?;
        let value = match name {
            "id" | "@objectAddress" => Scalar::Unsigned(object.address),
            "snapshot_index" => Scalar::Unsigned(self.snapshot as u64),
            "class_id" => object.class_address.map_or(Scalar::Null, Scalar::Unsigned),
            "class_name" | "@class.name" => Scalar::Text(native::class_name(&self.view, &object)),
            "kind" => Scalar::Text(native::kind_name(object.kind).into()),
            "shallow_size" | "@usedHeapSize" => Scalar::Unsigned(object.shallow_size),
            "file_offset" => Scalar::Unsigned(object.record_offset),
            "array_length" => object.array_len.map_or(Scalar::Null, Scalar::Unsigned),
            "primitive_type" => object.primitive_type.map_or(Scalar::Null, |tag| {
                Scalar::Text(native::primitive_name(tag).into())
            }),
            "display" => display(&self.view, id)
                .map_err(source_error)?
                .map_or(Scalar::Null, Scalar::Text),
            "retained_size" | "@retainedHeapSize" => self
                .analysis_row(id)?
                .1
                .map_or(Scalar::Null, Scalar::Unsigned),
            "dominator_id" => self
                .analysis_row(id)?
                .0
                .map(|parent| {
                    self.view
                        .object(parent)
                        .map(|v| Scalar::Unsigned(v.address))
                })
                .transpose()
                .map_err(source_error)?
                .unwrap_or(Scalar::Null),
            _ => return Ok(None),
        };
        Ok(Some(value))
    }
    fn class_ids(
        &self,
        pattern: &str,
        regex: bool,
        subclasses: bool,
    ) -> std::result::Result<BTreeSet<u64>, ExecutionError> {
        let re = if regex {
            Some(
                regex::Regex::new(&format!("\\A(?:{pattern})\\z"))
                    .map_err(|e| invalid(e.to_string()))?,
            )
        } else {
            None
        };
        let mut selected: BTreeSet<_> = self
            .view
            .metadata()
            .classes
            .iter()
            .filter(|(_, c)| {
                re.as_ref()
                    .map_or(c.name == pattern, |r| r.is_match(&c.name))
            })
            .map(|(&id, _)| id)
            .collect();
        if subclasses {
            loop {
                let before = selected.len();
                for (&id, class) in &self.view.metadata().classes {
                    if selected.contains(&class.super_id) {
                        selected.insert(id);
                    }
                }
                if selected.len() == before {
                    break;
                }
            }
        }
        Ok(selected)
    }

    fn scan_class(&self, class: u64) -> std::result::Result<RowStream<'_>, ExecutionError> {
        let count = self.view.class_object_count(class).map_err(source_error)?;
        let mut start = 0;
        let mut chunk = Vec::<u32>::new().into_iter();
        let mut finished = false;
        Ok(Box::new(std::iter::from_fn(move || {
            if finished {
                return None;
            }
            if let Err(error) = self.check_cancelled() {
                finished = true;
                return Some(Err(error));
            }
            loop {
                if let Some(id) = chunk.next() {
                    return Some(self.object_row(id, true));
                }
                if start >= count {
                    finished = true;
                    return None;
                }
                // Small pages keep validated object records in the reader cache.
                match self.view.class_objects(class, start, 128) {
                    Ok(page) if !page.is_empty() => {
                        start += page.len() as u64;
                        chunk = page.into_iter();
                    }
                    Ok(_) => {
                        finished = true;
                        return Some(Err(source_error(
                            "class index ended before its declared count",
                        )));
                    }
                    Err(error) => {
                        finished = true;
                        return Some(Err(source_error(error)));
                    }
                }
            }
        })))
    }
}

impl QuerySource for NativeSource<'_> {
    fn scan(&self, source: &Source) -> std::result::Result<RowStream<'_>, ExecutionError> {
        match source {
            Source::Objects { ids } => {
                let mut ids = ids
                    .iter()
                    .map(|text| {
                        let value = if let Some(hex) = text.strip_prefix("0x") {
                            u64::from_str_radix(hex, 16)
                        } else {
                            text.parse()
                        };
                        value.map_err(|e| invalid(e.to_string()))
                    })
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                ids.sort_unstable();
                ids.dedup();
                Ok(Box::new(ids.into_iter().map(|address| {
                    let id = self
                        .view
                        .find_object(address)
                        .map_err(source_error)?
                        .ok_or_else(|| invalid(format!("object {address} not found")))?;
                    self.object_row(id, true)
                })))
            }
            Source::Class {
                pattern,
                regex,
                include_subclasses,
            } => {
                let ids = self.class_ids(pattern, *regex, *include_subclasses)?;
                if ids.is_empty() {
                    return Ok(Box::new(std::iter::empty()));
                }
                if ids.len() == 1
                    && let Some(&class) = ids.first()
                {
                    return self.scan_class(class);
                }
                Ok(Box::new((0..self.view.object_count()).filter_map(
                    move |id| {
                        if let Err(error) = self.check_cancelled() {
                            return Some(Err(error));
                        }
                        match self.view.object(id as u32) {
                            Ok(object)
                                if object
                                    .class_address
                                    .is_some_and(|class| ids.contains(&class)) =>
                            {
                                Some(self.object_row(id as u32, true))
                            }
                            Ok(_) => None,
                            Err(error) => Some(Err(source_error(error))),
                        }
                    },
                )))
            }
            Source::Table { name } => match name.as_str() {
                "objects" => Ok(Box::new(
                    (0..self.view.object_count()).map(|id| self.object_row(id as u32, false)),
                )),
                "classes" => Ok(Box::new(self.view.metadata().classes.values().map(|c| {
                    Ok(QueryRow {
                        object_address: None,
                        source_context: None,
                        columns: BTreeMap::from([
                            (
                                "snapshot_index".into(),
                                Scalar::Unsigned(self.snapshot as u64),
                            ),
                            ("id".into(), Scalar::Unsigned(c.id)),
                            ("name".into(), Scalar::Text(c.name.clone())),
                            ("loader_id".into(), Scalar::Unsigned(c.loader_id)),
                            ("super_id".into(), Scalar::Unsigned(c.super_id)),
                            ("instance_size".into(), Scalar::Unsigned(c.instance_size)),
                            (
                                "fields".into(),
                                Scalar::Text(
                                    serde_json::to_string(&c.fields).map_err(source_error)?,
                                ),
                            ),
                            (
                                "static_fields".into(),
                                Scalar::Text(
                                    serde_json::to_string(&c.static_fields)
                                        .map_err(source_error)?,
                                ),
                            ),
                        ]),
                    })
                }))),
                "roots" => Ok(Box::new(self.view.metadata().roots.iter().enumerate().map(
                    |(seq, r)| {
                        Ok(QueryRow {
                            object_address: None,
                            source_context: None,
                            columns: BTreeMap::from([
                                (
                                    "snapshot_index".into(),
                                    Scalar::Unsigned(self.snapshot as u64),
                                ),
                                ("seq".into(), Scalar::Unsigned(seq as u64)),
                                ("object_id".into(), Scalar::Unsigned(r.object_id)),
                                ("kind".into(), Scalar::Text(r.kind.clone())),
                                (
                                    "thread_serial".into(),
                                    r.thread_serial
                                        .map_or(Scalar::Null, |v| Scalar::Unsigned(u64::from(v))),
                                ),
                                (
                                    "frame_number".into(),
                                    r.frame_number
                                        .map_or(Scalar::Null, |v| Scalar::Unsigned(u64::from(v))),
                                ),
                            ]),
                        })
                    },
                ))),
                "histogram" => {
                    let rows = self.view.histogram().map_err(source_error)?;
                    Ok(Box::new(rows.into_iter().map(|r| {
                        Ok(QueryRow {
                            object_address: None,
                            source_context: None,
                            columns: BTreeMap::from([
                                (
                                    "snapshot_index".into(),
                                    Scalar::Unsigned(self.snapshot as u64),
                                ),
                                ("class_id".into(), Scalar::Unsigned(r.class_id)),
                                ("class_name".into(), Scalar::Text(r.class_name)),
                                ("count".into(), Scalar::Unsigned(r.count)),
                                ("shallow_size".into(), Scalar::Unsigned(r.shallow_size)),
                            ]),
                        })
                    })))
                }
                "dominators" => Ok(Box::new((0..self.view.object_count()).filter_map(
                    move |id| {
                        let (parent, bytes) = match self.analysis_row(id as u32) {
                            Ok((parent, Some(bytes))) => (parent, bytes),
                            Ok((_, None)) => return None,
                            Err(error) => return Some(Err(error)),
                        };
                        Some((|| {
                            let address =
                                self.view.object(id as u32).map_err(source_error)?.address;
                            let parent = parent
                                .map(|v| self.view.object(v).map(|o| Scalar::Unsigned(o.address)))
                                .transpose()
                                .map_err(source_error)?
                                .unwrap_or(Scalar::Null);
                            Ok(QueryRow {
                                object_address: None,
                                source_context: None,
                                columns: BTreeMap::from([
                                    (
                                        "snapshot_index".into(),
                                        Scalar::Unsigned(self.snapshot as u64),
                                    ),
                                    ("include_weak".into(), Scalar::Boolean(self.weak)),
                                    ("object_id".into(), Scalar::Unsigned(address)),
                                    ("parent_id".into(), parent),
                                    ("retained_size".into(), Scalar::Unsigned(bytes)),
                                ]),
                            })
                        })())
                    },
                ))),
                "refs" => {
                    // Preserve native ingest sequence while streaming bounded edge pages.
                    let mut start = 0u64;
                    let mut chunk = Vec::<heap_model::compact::EdgeFact>::new().into_iter();
                    let mut seq = 0u64;
                    Ok(Box::new(std::iter::from_fn(move || {
                        loop {
                            if let Some(edge) = chunk.next() {
                                let row = {
                                    let row = QueryRow {
                                        object_address: None,
                                        source_context: None,
                                        columns: BTreeMap::from([
                                            (
                                                "snapshot_index".into(),
                                                Scalar::Unsigned(self.snapshot as u64),
                                            ),
                                            ("seq".into(), Scalar::Unsigned(seq)),
                                            ("source".into(), Scalar::Unsigned(edge.source)),
                                            ("target".into(), Scalar::Unsigned(edge.target)),
                                            ("__edgeindex".into(), Scalar::Unsigned(seq)),
                                            (
                                                "strength".into(),
                                                Scalar::Text(
                                                    if edge.strength == EdgeStrength::Strong {
                                                        "strong"
                                                    } else {
                                                        "weak"
                                                    }
                                                    .into(),
                                                ),
                                            ),
                                        ]),
                                    };
                                    seq += 1;
                                    Ok(row)
                                };
                                return Some(row);
                            }
                            if start >= self.view.edge_count() {
                                return None;
                            }
                            if let Err(error) = self.check_cancelled() {
                                return Some(Err(error));
                            }
                            match self.view.edges(start, 1024) {
                                Ok(next) if next.is_empty() => {
                                    return None;
                                }
                                Ok(next) => {
                                    start += next.len() as u64;
                                    chunk = next.into_iter();
                                }
                                Err(error) => {
                                    start = self.view.edge_count();
                                    return Some(Err(source_error(error)));
                                }
                            }
                        }
                    })))
                }
                _ => Err(ExecutionError::unsupported(format!(
                    "table {name} is unavailable"
                ))),
            },
        }
    }

    fn property(
        &self,
        row: &QueryRow,
        path: &[String],
    ) -> std::result::Result<Scalar, ExecutionError> {
        if path.is_empty() || path.len() > 16 {
            return Err(invalid("property must contain 1..16 segments"));
        }
        if row.object_address.is_none() {
            if path == ["label"]
                && let Some(Scalar::Unsigned(index)) = row.columns.get("__edgeindex")
            {
                let edge = self
                    .view
                    .edges(*index, 1)
                    .map_err(source_error)?
                    .into_iter()
                    .next()
                    .ok_or_else(|| invalid("reference index missing"))?;
                return Ok(Scalar::Text(
                    self.view.reference_label(&edge).map_err(source_error)?,
                ));
            }
            return if path.len() == 1 {
                row.columns
                    .get(&path[0])
                    .cloned()
                    .ok_or_else(|| invalid(format!("column {} not found", path[0])))
            } else {
                Err(invalid("field traversal requires an object source"))
            };
        }
        if path[0].starts_with('@') {
            return self
                .metadata_property(row, &path.join("."))?
                .ok_or_else(|| ExecutionError::unsupported("unsupported metadata property"));
        }
        let context = object_context(row)?;
        let object_source = context.is_some_and(|(_, object_source)| object_source);
        if !object_source && path.len() == 1 {
            if let Some(value) = self.metadata_property(row, &path[0])? {
                return Ok(value);
            }
            if path[0] == "fields" {
                let (id, _) = self.object(row)?;
                return Ok(Scalar::Text(
                    serde_json::to_string(&self.all_fields(id)?).map_err(source_error)?,
                ));
            }
        }
        let mut address = row
            .object_address
            .ok_or_else(|| invalid("object context missing"))?;
        // The scanner already resolved the source. Reference hops still resolve
        // their own addresses; a source ID cannot be reused for a child object.
        let source_dense = context.map(|(dense, _)| dense);
        for (index, name) in path.iter().enumerate() {
            let value = self.field(address, name, if index == 0 { source_dense } else { None })?;
            if index + 1 == path.len() {
                return Ok(value);
            }
            match value {
                Scalar::Reference(0) | Scalar::Null => return Ok(Scalar::Null),
                Scalar::Reference(next) => address = next,
                _ => {
                    return Err(invalid(
                        "field-chain intermediate is not an object reference",
                    ));
                }
            }
        }
        Err(invalid("empty field chain"))
    }

    fn wildcard(
        &self,
        row: &QueryRow,
    ) -> std::result::Result<BTreeMap<String, Scalar>, ExecutionError> {
        if row.object_address.is_none() {
            let mut columns = row.columns.clone();
            if columns.remove("__edgeindex").is_some() {
                columns.insert("label".into(), self.property(row, &["label".into()])?);
            }
            return Ok(columns);
        }
        let names = [
            "snapshot_index",
            "id",
            "class_id",
            "class_name",
            "kind",
            "shallow_size",
            "retained_size",
            "array_length",
            "primitive_type",
            "display",
            "dominator_id",
            "file_offset",
        ];
        let mut columns = BTreeMap::new();
        for name in names {
            if let Some(value) = self.metadata_property(row, name)? {
                columns.insert(name.into(), value);
            }
        }
        let (id, _) = self.object(row)?;
        columns.insert(
            "fields".into(),
            Scalar::Text(serde_json::to_string(&self.all_fields(id)?).map_err(source_error)?),
        );
        Ok(columns)
    }

    fn to_string(
        &self,
        row: &QueryRow,
        value: Option<&Scalar>,
    ) -> std::result::Result<Scalar, ExecutionError> {
        let address = match value {
            None => row.object_address,
            Some(Scalar::Reference(address)) => Some(*address),
            Some(Scalar::Text(text)) => return Ok(Scalar::Text(text.clone())),
            _ => {
                return Err(ExecutionError::unsupported(
                    "toString requires an object or string",
                ));
            }
        };
        let id = self
            .view
            .find_object(address.ok_or_else(|| invalid("toString requires object context"))?)
            .map_err(source_error)?
            .ok_or_else(|| invalid("toString object not found"))?;
        display(&self.view, id)
            .map_err(source_error)?
            .map(Scalar::Text)
            .ok_or_else(|| ExecutionError::unsupported("complete object display is unavailable"))
    }
}

/// Decode only known String layouts, with a bounded complete result.
pub(super) fn display(view: &SnapshotView<'_>, id: u32) -> Result<Option<String>> {
    use heap_model::compact::ObjectKind;
    let object = view.object(id)?;
    if object.kind == ObjectKind::Class {
        return Ok(view
            .metadata()
            .classes
            .get(&object.address)
            .map(|c| c.name.clone()));
    }
    if native::class_name(view, &object) != "java.lang.String" {
        return Ok(None);
    }
    let fields = view.field_values(id, 0, 65536)?;
    let Some(value) = fields
        .iter()
        .find(|f| f.name == "value" && f.value.type_name == "object")
    else {
        return Ok(None);
    };
    let address = value
        .value
        .value
        .parse::<u64>()
        .map_err(|e| BackendError::Invalid(e.to_string()))?;
    let Some(array_id) = view.find_object(address)? else {
        return Ok(None);
    };
    let array = view.object(array_id)?;
    let total = array
        .array_len
        .ok_or_else(|| BackendError::Invalid("String value is not an array".into()))?;
    let field_number = |name: &str| -> Option<u64> {
        fields
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.value.value.parse().ok())
    };
    let start = field_number("offset").unwrap_or(0);
    let len = field_number("count").unwrap_or(total.saturating_sub(start));
    if start.checked_add(len).is_none_or(|end| end > total) {
        return Err(BackendError::Invalid("invalid String array slice".into()));
    }
    if len > 262144 {
        return Ok(None);
    }
    let mut values = Vec::with_capacity(len as usize);
    let mut position = start;
    while position < start + len {
        let page = view.array_values(
            array_id,
            position,
            (start + len - position).min(65536) as usize,
        )?;
        if page.is_empty() {
            return Err(BackendError::Invalid(
                "incomplete String array payload".into(),
            ));
        }
        position += page.len() as u64;
        values.extend(page);
    }
    match array.primitive_type {
        Some(5) => {
            let units = values
                .iter()
                .map(|v| {
                    v.value
                        .parse::<u16>()
                        .map_err(|e| BackendError::Invalid(e.to_string()))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(String::from_utf16(&units).ok())
        }
        Some(8) => {
            let bytes = values
                .iter()
                .map(|v| {
                    v.value
                        .parse::<i8>()
                        .map(|v| v as u8)
                        .map_err(|e| BackendError::Invalid(e.to_string()))
                })
                .collect::<Result<Vec<_>>>()?;
            match field_number("coder") {
                Some(0) => Ok(Some(bytes.into_iter().map(char::from).collect())),
                Some(1) => {
                    let shift = view
                        .metadata()
                        .classes
                        .values()
                        .find(|c| c.name == "java.lang.StringUTF16")
                        .and_then(|c| c.static_fields.iter().find(|f| f.name == "HI_BYTE_SHIFT"))
                        .and_then(|f| f.value.value.parse::<u32>().ok());
                    let Some(shift) = shift.filter(|v| *v == 0 || *v == 8) else {
                        return Ok(None);
                    };
                    if bytes.len() % 2 != 0 {
                        return Err(BackendError::Invalid("odd UTF16 String byte length".into()));
                    }
                    let units = bytes
                        .chunks_exact(2)
                        .map(|pair| {
                            (u16::from(pair[0]) << shift) | (u16::from(pair[1]) << (8 - shift))
                        })
                        .collect::<Vec<_>>();
                    Ok(String::from_utf16(&units).ok())
                }
                _ => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

fn field_scalar(value: FieldScalar) -> std::result::Result<Scalar, ExecutionError> {
    Ok(match value {
        FieldScalar::Reference(value) => Scalar::Reference(value),
        FieldScalar::Boolean(value) => Scalar::Boolean(value),
        FieldScalar::Char(value) => Scalar::Text(value.to_string()),
        FieldScalar::Byte(value) => Scalar::Signed(i64::from(value)),
        FieldScalar::Short(value) => Scalar::Signed(i64::from(value)),
        FieldScalar::Int(value) => Scalar::Signed(i64::from(value)),
        FieldScalar::Long(value) => Scalar::Signed(value),
        // The legacy string roundtrip canonicalized NaN payload/sign. Keep that
        // query-level behavior while preserving raw bits in the parser API.
        FieldScalar::Float(value) => Scalar::Float32(if value.is_nan() { f32::NAN } else { value }),
        FieldScalar::Double(value) => {
            Scalar::Float64(if value.is_nan() { f64::NAN } else { value })
        }
        FieldScalar::Stored(value) => return scalar(&value),
    })
}
fn scalar(value: &HeapValue) -> std::result::Result<Scalar, ExecutionError> {
    let parsed = match value.type_name.as_str() {
        "object" => Scalar::Reference(value.value.parse().map_err(source_error)?),
        "boolean" => Scalar::Boolean(value.value.parse().map_err(source_error)?),
        "byte" | "short" | "int" | "long" => {
            Scalar::Signed(value.value.parse().map_err(source_error)?)
        }
        "float" => Scalar::Float32(value.value.parse().map_err(source_error)?),
        "double" => Scalar::Float64(value.value.parse().map_err(source_error)?),
        "char" => Scalar::Text(value.value.clone()),
        other => {
            return Err(ExecutionError::unsupported(format!(
                "field type {other} is unavailable"
            )));
        }
    };
    Ok(parsed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod context_tests {
    use super::*;

    #[test]
    fn native_object_rows_use_no_internal_columns_and_preserve_full_addresses() {
        for (dense, object_source, token) in [
            (0, false, 0),
            (0, true, 4294967296),
            (u32::MAX, false, 4294967295),
            (u32::MAX, true, 8589934591),
        ] {
            let row = object_scan_row(u64::MAX, dense, object_source);
            assert!(row.columns.is_empty());
            assert_eq!(row.object_address, Some(u64::MAX));
            assert_eq!(row.source_context, Some(token));
            assert_eq!(object_context(&row).unwrap(), Some((dense, object_source)));
        }
    }

    #[test]
    fn native_context_rejects_reserved_bits_and_allows_address_fallback() {
        let mut row = QueryRow {
            object_address: Some(u64::MAX),
            ..Default::default()
        };
        assert_eq!(object_context(&row).unwrap(), None);
        for bit in 33..64 {
            row.source_context = Some(1 << bit);
            assert_eq!(
                object_context(&row).unwrap_err().kind,
                ExecutionErrorKind::InvalidQuery
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod typed_field_tests {
    use super::*;

    #[test]
    fn direct_field_mapping_preserves_all_legacy_scalar_and_ieee_policies() {
        let mut values = vec![
            FieldScalar::Reference(0),
            FieldScalar::Reference(u64::MAX),
            FieldScalar::Boolean(false),
            FieldScalar::Boolean(true),
            FieldScalar::Char(0),
            FieldScalar::Char(0xd800),
            FieldScalar::Char(u16::MAX),
            FieldScalar::Byte(i8::MIN),
            FieldScalar::Byte(i8::MAX),
            FieldScalar::Short(i16::MIN),
            FieldScalar::Short(i16::MAX),
            FieldScalar::Int(i32::MIN),
            FieldScalar::Int(i32::MAX),
            FieldScalar::Long(i64::MIN),
            FieldScalar::Long(i64::MAX),
        ];
        for bits in [
            0u32, 0x80000000, 1, 0x7f7fffff, 0x7f800000, 0xff800000, 0x7fc01234, 0xffc05678,
        ] {
            values.push(FieldScalar::Float(f32::from_bits(bits)));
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
            values.push(FieldScalar::Double(f64::from_bits(bits)));
        }
        for typed in values {
            let old = scalar(&typed.clone().into_heap_value()).unwrap();
            let value = field_scalar(typed).unwrap();
            match (value, old) {
                (Scalar::Float32(a), Scalar::Float32(b)) => assert_eq!(a.to_bits(), b.to_bits()),
                (Scalar::Float64(a), Scalar::Float64(b)) => assert_eq!(a.to_bits(), b.to_bits()),
                (a, b) => assert_eq!(a, b),
            }
        }
        let unknown = HeapValue {
            type_name: "unknown-static-type".into(),
            value: "unchanged".into(),
        };
        assert_eq!(
            field_scalar(FieldScalar::Stored(unknown.clone())),
            scalar(&unknown)
        );
        assert_eq!(
            field_scalar(FieldScalar::Stored(unknown)).unwrap_err().kind,
            ExecutionErrorKind::Unsupported
        );
        let stored = HeapValue {
            type_name: "long".into(),
            value: i64::MIN.to_string(),
        };
        assert_eq!(
            field_scalar(FieldScalar::Stored(stored)).unwrap(),
            Scalar::Signed(i64::MIN)
        );
    }
}
