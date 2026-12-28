//! Built-in queries over native indexes; decode payload only for selected objects.
use heap_model::compact::{DenseAnalysis, EdgeStrength, ObjectFact, ObjectKind};
use heap_snapshot::{SnapshotFile, SnapshotView};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{cmp::Reverse, collections::BinaryHeap};

use super::{BackendError, Result};

pub(super) fn number(params: &Value, name: &str, default: u64) -> Result<u64> {
    params.get(name).map_or(Ok(default), |value| {
        value
            .as_u64()
            .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
            .ok_or_else(|| BackendError::Invalid(format!("{name} must be an unsigned integer")))
    })
}

pub(super) fn kind_name(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Class => "class",
        ObjectKind::Instance => "instance",
        ObjectKind::ObjectArray => "object_array",
        ObjectKind::PrimitiveArray => "primitive_array",
    }
}

pub(super) fn primitive_name(tag: u8) -> &'static str {
    match tag {
        4 => "boolean",
        5 => "char",
        6 => "float",
        7 => "double",
        8 => "byte",
        9 => "short",
        10 => "int",
        11 => "long",
        _ => "unknown",
    }
}

pub(super) fn class_name(view: &SnapshotView<'_>, object: &ObjectFact) -> String {
    object
        .class_address
        .and_then(|id| view.metadata().classes.get(&id))
        .map(|class| class.name.clone())
        .unwrap_or_else(|| match object.primitive_type {
            Some(tag) => format!("{}[]", primitive_name(tag)),
            None => "<unknown>".into(),
        })
}

pub(super) fn dense_id(view: &SnapshotView<'_>, address: u64) -> Result<u32> {
    view.find_object(address)?
        .ok_or_else(|| BackendError::Invalid(format!("object {address} not found")))
}

pub(super) fn object_json(
    view: &SnapshotView<'_>,
    dense: u32,
    analysis: Option<AnalysisRow>,
) -> Result<Value> {
    let object = view.object(dense)?;
    let (dominator, retained) = analysis.unwrap_or_default();
    let parent = dominator
        .map(|id| view.object(id).map(|o| o.address.to_string()))
        .transpose()?;
    Ok(
        json!({"id":object.address.to_string(),"class_id":object.class_address.map(|v|v.to_string()),
        "class_name":class_name(view,&object),"kind":kind_name(object.kind),
        "shallow_size":object.shallow_size.to_string(),"retained_size":retained.map(|v|v.to_string()),
        "array_length":object.array_len.map(|v|v.to_string()),"display":super::query::display(view,dense)?,
        "dominator_id":parent,"file_offset":object.record_offset.to_string()}),
    )
}

fn page(mut items: Vec<Value>, limit: u64, offset: u64) -> Result<Value> {
    let truncated = items.len() as u64 > limit;
    items.truncate(limit as usize);
    let next = if truncated {
        Some(
            offset
                .checked_add(limit)
                .ok_or_else(|| BackendError::Invalid("pagination overflow".into()))?
                .to_string(),
        )
    } else {
        None
    };
    Ok(json!({"items":items,"truncated":truncated,"next_offset":next}))
}

type AnalysisRow = (Option<u32>, Option<u64>);
fn selected_row(
    view: &SnapshotView<'_>,
    id: u32,
    weak: Option<&DenseAnalysis>,
) -> Result<AnalysisRow> {
    if let Some(a) = weak {
        Ok((
            a.immediate_dominators[id as usize],
            a.retained_sizes[id as usize],
        ))
    } else {
        Ok(view.analysis_row(id)?)
    }
}

#[derive(Default)]
struct Ranking {
    reachable: usize,
    warnings: Vec<String>,
    // Largest tuple is the worst candidate. Smaller dense ID wins equal sizes.
    best: BinaryHeap<(Reverse<u64>, u32, Option<u32>)>,
}
impl Ranking {
    fn scan(
        view: &SnapshotView<'_>,
        weak: bool,
        parent: Option<Option<u32>>,
        keep: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let mut result = Self::default();
        let mut visit = |id: u32, dominator: Option<u32>, retained: Option<u64>| {
            let Some(bytes) = retained else { return };
            result.reachable += 1;
            if keep == 0 || parent.is_some_and(|p| p != dominator) {
                return;
            }
            let row = (Reverse(bytes), id, dominator);
            if result.best.len() < keep {
                result.best.push(row);
            } else if result.best.peek().is_some_and(|worst| row < *worst)
                && let Some(mut worst) = result.best.peek_mut()
            {
                *worst = row;
            }
        };
        if weak {
            let analysis = view.analysis_with_control(true, cancel)?;
            for (i, retained) in analysis.retained_sizes.into_iter().enumerate() {
                if i.is_multiple_of(4096) && cancel() {
                    return Err(BackendError::Cancelled);
                }
                visit(i as u32, analysis.immediate_dominators[i], retained);
            }
            result.warnings = analysis.warnings;
        } else {
            view.visit_analysis(cancel, visit)?;
            result.warnings = view.analysis_warnings().to_vec();
        }
        Ok(result)
    }
    fn objects(self, view: &SnapshotView<'_>, skip: usize) -> Result<Vec<Value>> {
        self.best
            .into_sorted_vec()
            .into_iter()
            .skip(skip)
            .map(|(Reverse(bytes), id, parent)| object_json(view, id, Some((parent, Some(bytes)))))
            .collect()
    }
}
fn summary(
    view: &SnapshotView<'_>,
    snapshot: usize,
    weak: bool,
    analysis: &Ranking,
) -> Result<Value> {
    let count = view.object_count();
    let reachable = analysis.reachable;
    let mut shallow = 0u64;
    for row in view.histogram()? {
        shallow = shallow
            .checked_add(row.shallow_size)
            .ok_or_else(|| BackendError::Invalid("shallow size overflow".into()))?;
    }
    let mut warnings = view.metadata().warnings.clone();
    warnings.extend(analysis.warnings.iter().cloned());
    Ok(
        json!({"snapshot_index":snapshot,"include_weak":weak,"object_count":count.to_string(),
        "class_count":view.metadata().classes.len().to_string(),"root_count":view.metadata().roots.len().to_string(),
        "reachable_count":reachable.to_string(),"unreachable_count":count.saturating_sub(reachable).to_string(),
        "shallow_size":shallow.to_string(),"warnings":warnings,"size_accuracy":"estimated; see parser object-layout assumptions","storage_format":"native_snapshot"}),
    )
}

pub(crate) fn histogram_page(
    mut rows: Vec<(heap_model::HistogramRow, Option<u64>)>,
    p: &Value,
    limit: u64,
    offset: u64,
) -> Result<Value> {
    let skip =
        usize::try_from(offset).map_err(|_| BackendError::Invalid("offset overflow".into()))?;
    let take = limit as usize + 1;
    let search = p.get("search").and_then(Value::as_str).unwrap_or("");

    rows.retain(|(r, _)| r.class_name.contains(search));
    let ascending = match p.get("order").and_then(Value::as_str).unwrap_or("desc") {
        "asc" => true,
        "desc" => false,
        _ => return Err(BackendError::Invalid("invalid order".into())),
    };
    let sort = p
        .get("sort")
        .and_then(Value::as_str)
        .unwrap_or("shallow_size");
    if !matches!(sort, "count" | "name" | "shallow_size") {
        return Err(BackendError::Invalid("invalid histogram sort".into()));
    }
    rows.sort_by(|(a, _), (b, _)| {
        let order = match sort {
            "count" => a.count.cmp(&b.count),
            "name" => a.class_name.cmp(&b.class_name),
            _ => a.shallow_size.cmp(&b.shallow_size),
        };
        (if ascending { order } else { order.reverse() }).then(a.class_id.cmp(&b.class_id))
    });
    let items = rows.into_iter().skip(skip).take(take).map(|(row,loader)| {
                let loader = loader.map(|id| id.to_string());
                json!({"class_id":row.class_id.to_string(),"class_name":row.class_name,"loader_id":loader,"count":row.count.to_string(),"shallow_size":row.shallow_size.to_string()})
            }).collect();
    page(items, limit, offset)
}
fn thread_json(view: &SnapshotView<'_>, thread: &heap_model::HeapThread) -> Result<Value> {
    let mut row = serde_json::to_value(thread)?;
    if let Some(id) = view.find_object(thread.object_id)? {
        let fields = view.field_values(id, 0, 65536)?;
        if let Some(field) = fields
            .iter()
            .find(|f| f.name == "name" && f.value.type_name == "object")
        {
            let address = field
                .value
                .value
                .parse::<u64>()
                .map_err(|e| BackendError::Invalid(e.to_string()))?;
            if let Some(name_id) = view.find_object(address)?
                && let Some(name) = super::query::display(view, name_id)?
            {
                row["name"] = json!(name);
            }
        }
    }
    Ok(row)
}

pub(super) fn execute(
    file: &SnapshotFile,
    name: &str,
    p: &Value,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let check = || {
        if cancelled.load(Ordering::Relaxed) {
            Err(BackendError::Cancelled)
        } else {
            Ok(())
        }
    };
    check()?;
    if !p.is_object() {
        return Err(BackendError::Invalid("parameters must be an object".into()));
    }
    let snapshot = usize::try_from(number(p, "snapshot_index", 0)?)
        .map_err(|_| BackendError::Invalid("snapshot index overflow".into()))?;
    let view = file.snapshot(snapshot)?;
    let weak = match p.get("include_weak") {
        Some(v) => v
            .as_bool()
            .ok_or_else(|| BackendError::Invalid("include_weak must be boolean".into()))?,
        None => false,
    };
    let limit = number(p, "limit", 50)?;
    let offset = number(p, "offset", 0)?;
    if !(1..=1000).contains(&limit) || offset.checked_add(limit + 1).is_none() {
        return Err(BackendError::Invalid("invalid pagination".into()));
    }
    let skip =
        usize::try_from(offset).map_err(|_| BackendError::Invalid("offset overflow".into()))?;
    let take = limit as usize + 1;
    let cancel = || cancelled.load(Ordering::Relaxed);
    let weak_analysis = || {
        weak.then(|| view.analysis_with_control(true, &cancel))
            .transpose()
    };
    match name {
        "summary" => summary(
            &view,
            snapshot,
            weak,
            &Ranking::scan(&view, weak, None, 0, &cancel)?,
        ),
        "histogram" | "classes" => {
            let rows = view
                .histogram()?
                .into_iter()
                .map(|row| {
                    let loader = view
                        .metadata()
                        .classes
                        .get(&row.class_id)
                        .map(|c| c.loader_id);
                    (row, loader)
                })
                .collect();
            histogram_page(rows, p, limit, offset)
        }
        "object" => {
            let id = dense_id(&view, number(p, "object_id", u64::MAX)?)?;
            let row = selected_row(&view, id, weak_analysis()?.as_ref())?;
            object_json(&view, id, Some(row))
        }
        "instances" => {
            let class = number(p, "class_id", u64::MAX)?;
            if !view.metadata().classes.contains_key(&class) {
                return Err(BackendError::Invalid(format!("class {class} not found")));
            }
            if offset >= view.class_object_count(class)? {
                return page(Vec::new(), limit, offset);
            }
            let analysis = weak_analysis()?;
            let mut items = Vec::new();
            for dense in view.class_objects(class, offset, take)? {
                check()?;
                let row = selected_row(&view, dense, analysis.as_ref())?;
                items.push(object_json(&view, dense, Some(row))?);
            }
            page(items, limit, offset)
        }
        "fields" => {
            let id = dense_id(&view, number(p, "object_id", u64::MAX)?)?;
            let items = view
                .field_values(id, offset, take)?
                .into_iter()
                .map(serde_json::to_value)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            page(items, limit, offset)
        }
        "array" => {
            let id = dense_id(&view, number(p, "object_id", u64::MAX)?)?;
            let object = view.object(id)?;
            let total = object
                .array_len
                .ok_or_else(|| BackendError::Invalid("object is not an array".into()))?;
            let start = number(p, "start", 0)?;
            if start > total {
                return Err(BackendError::Invalid("array start exceeds length".into()));
            }
            let values = view.array_values(id, start, limit as usize)?;
            let end = start
                .checked_add(values.len() as u64)
                .ok_or_else(|| BackendError::Invalid("array range overflow".into()))?;
            let items:Vec<_>=values.into_iter().enumerate().map(|(i,v)|json!({"index":(start+i as u64).to_string(),"type_name":v.type_name,"value":v.value})).collect();
            Ok(
                json!({"snapshot_index":snapshot,"items":items,"total":total.to_string(),"next_start":if end<total{Some(end.to_string())}else{None},"next_offset":if end<total{Some(end.to_string())}else{None},"truncated":end<total}),
            )
        }
        "refs" => {
            let id = dense_id(&view, number(p, "object_id", u64::MAX)?)?;
            let incoming = match p.get("direction").and_then(Value::as_str).unwrap_or("out") {
                "in" => true,
                "out" => false,
                _ => return Err(BackendError::Invalid("direction must be in or out".into())),
            };
            let mut items = Vec::new();
            // refs exposes weak edges as data, independent of graph traversal policy.
            for edge in view.references(id, incoming, offset, take, true)? {
                let neighbor = if incoming { edge.source } else { edge.target };
                let object = view
                    .find_object(neighbor)?
                    .map(|id| view.object(id))
                    .transpose()?;
                items.push(json!({"source":edge.source.to_string(),"target":edge.target.to_string(),"label":view.reference_label(&edge)?,"strength":if edge.strength==EdgeStrength::Strong{"strong"}else{"weak"},"class_name":object.as_ref().map(|o|class_name(&view,o)),"kind":object.as_ref().map(|o|kind_name(o.kind)),"shallow_size":object.as_ref().map(|o|o.shallow_size.to_string())}));
            }
            page(items, limit, offset)
        }
        "roots" => page(
            view.metadata()
                .roots
                .iter()
                .skip(skip)
                .take(take)
                .map(serde_json::to_value)
                .collect::<std::result::Result<Vec<_>, _>>()?,
            limit,
            offset,
        ),
        "threads" => page(
            view.metadata()
                .threads
                .values()
                .skip(skip)
                .take(take)
                .map(|thread| thread_json(&view, thread))
                .collect::<Result<Vec<_>>>()?,
            limit,
            offset,
        ),
        "thread" => {
            let serial = u32::try_from(number(p, "thread_serial", u64::MAX)?)
                .map_err(|_| BackendError::Invalid("invalid thread serial".into()))?;
            let thread = view
                .metadata()
                .threads
                .get(&serial)
                .ok_or_else(|| BackendError::Invalid(format!("thread {serial} not found")))?;
            let frames: Vec<_> = thread
                .stack_trace_serial
                .and_then(|s| view.metadata().stack_traces.get(&s))
                .into_iter()
                .flatten()
                .filter_map(|id| view.metadata().frames.get(id))
                .collect();
            let roots: Vec<_> = view
                .metadata()
                .roots
                .iter()
                .filter(|r| r.thread_serial == Some(serial))
                .collect();
            Ok(
                json!({"snapshot_index":snapshot,"thread":thread_json(&view,thread)?,"frames":frames,"roots":roots}),
            )
        }
        "dominators" => {
            let parent = p
                .get("parent_id")
                .map(|_| number(p, "parent_id", 0))
                .transpose()?
                .map(|address| dense_id(&view, address))
                .transpose()?;
            if skip >= view.object_count() {
                return page(Vec::new(), limit, offset);
            }
            let rows = Ranking::scan(
                &view,
                weak,
                Some(parent),
                skip.saturating_add(take),
                &cancel,
            )?;
            page(rows.objects(&view, skip)?, limit, offset)
        }
        "path" => {
            let target = dense_id(&view, number(p, "object_id", u64::MAX)?)?;
            let depth = number(p, "max_depth", 256)?;
            let visited = number(p, "max_visited", 100000)?;
            if depth > 100000 || !(1..=10000000).contains(&visited) {
                return Err(BackendError::Invalid("invalid path budget".into()));
            }
            super::path::find(
                &view,
                snapshot,
                target,
                weak,
                depth as usize,
                visited as usize,
                cancelled,
            )
        }

        "report" => {
            let analysis = Ranking::scan(&view, weak, None, limit as usize, &cancel)?;
            let mut result = summary(&view, snapshot, weak, &analysis)?;
            let mut classes = view.histogram()?;
            classes.sort_by_key(|r| std::cmp::Reverse(r.shallow_size));
            classes.truncate(limit as usize);
            let candidates = analysis.objects(&view, 0)?;
            result["top_classes"] = serde_json::to_value(classes)?;
            result["retained_candidates"] = json!(candidates);
            result["interpretation"] = json!(
                "Ranked retained objects are investigation candidates, not proof of a memory leak. Use path and refs to examine ownership."
            );
            Ok(result)
        }
        _ => Err(BackendError::Invalid(format!("unknown query {name}"))),
    }
}
