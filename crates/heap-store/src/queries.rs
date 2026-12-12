use std::collections::{BTreeMap, HashMap, HashSet};

use duckdb::{Params, params, types::ValueRef};
use heap_model::{FieldDescriptor, FieldValue, GcRoot, HeapClass, HeapObject, Reference, Snapshot};
use serde_json::{Map, Value, json};

use crate::{Database, StoreError, arrays};

pub(crate) fn query(db: &Database, name: &str, p: &Value) -> Result<Value, StoreError> {
    if !p.is_object() {
        return Err(StoreError::InvalidQuery(
            "parameters must be an object".into(),
        ));
    }
    let s = number(p, "snapshot_index", 0)?;
    if s >= db.metadata()?.snapshot_count as u64 {
        return Err(StoreError::NotFound(format!("snapshot {s}")));
    }
    let weak = p
        .get("include_weak")
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| StoreError::InvalidQuery("include_weak must be boolean".into()))
        })
        .transpose()?
        .unwrap_or(false);
    let limit = number(p, "limit", 50)?;
    if !(1..=1000).contains(&limit) {
        return Err(StoreError::InvalidQuery("limit must be 1..1000".into()));
    }
    let offset = number(p, "offset", 0)?;
    offset
        .checked_add(limit + 1)
        .ok_or_else(|| StoreError::InvalidQuery("offset overflow".into()))?;
    match name {
        "summary" => summary(db, s, weak),
        "histogram" | "classes" => {
            let search = p.get("search").and_then(Value::as_str).unwrap_or("");
            let order = match p.get("order").and_then(Value::as_str).unwrap_or("desc") {
                "asc" => "ASC",
                "desc" => "DESC",
                _ => return Err(StoreError::InvalidQuery("order must be asc or desc".into())),
            };
            let sort = match p
                .get("sort")
                .and_then(Value::as_str)
                .unwrap_or("shallow_size")
            {
                "count" => "h.count",
                "shallow_size" => "h.shallow_size",
                "name" => "h.class_name",
                _ => return Err(StoreError::InvalidQuery("invalid histogram sort".into())),
            };
            let sql = format!(
                "SELECT h.class_id,h.class_name,c.loader_id,h.count,h.shallow_size FROM histogram h LEFT JOIN heap_classes c ON h.snapshot_index=c.snapshot_index AND h.class_id=c.id WHERE h.snapshot_index=? AND contains(h.class_name,?) ORDER BY {sort} {order},h.class_id LIMIT ? OFFSET ?"
            );
            page(
                rows(db, &sql, params![s, search, limit + 1, offset])?,
                limit,
                offset,
            )
        }
        "instances" => {
            let id = required_id(p, "class_id")?;
            let exists: u64 = db.conn.query_row(
                "SELECT count(*) FROM heap_classes WHERE snapshot_index=? AND id=?",
                params![s, id],
                |r| r.get(0),
            )?;
            if exists == 0 {
                return Err(StoreError::NotFound(format!("class {id}")));
            }
            db.ensure_analysis(s, weak)?;
            let sql = format!(
                "{} WHERE o.snapshot_index=? AND o.class_id=? ORDER BY o.id LIMIT ? OFFSET ?",
                object_select()
            );
            page(
                rows(db, &sql, params![weak, s, id, limit + 1, offset])?,
                limit,
                offset,
            )
        }
        "object" => object(db, s, weak, required_id(p, "object_id")?),
        "fields" => {
            let id = required_id(p, "object_id")?;
            let object = load_object(db, s, id)?;
            let mut fields = object.fields;
            if object.kind == "class" {
                let mut st = db.conn.prepare(
                    "SELECT static_fields FROM heap_classes WHERE snapshot_index=? AND id=?",
                )?;
                let mut rs = st.query(params![s, id])?;
                if let Some(r) = rs.next()? {
                    fields = serde_json::from_str::<Vec<FieldValue>>(&r.get::<_, String>(0)?)?;
                }
            }
            let start = usize::try_from(offset)
                .map_err(|_| StoreError::InvalidQuery("offset overflow".into()))?;
            let selected = fields
                .into_iter()
                .skip(start)
                .take(limit as usize + 1)
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()?;
            page(selected, limit, offset)
        }
        "array" => array(db, s, p, limit),
        "refs" => {
            let id = required_id(p, "object_id")?;
            let _ = load_object(db, s, id)?;
            let direction = p.get("direction").and_then(Value::as_str).unwrap_or("out");
            let (filter, neighbor) = match direction {
                "out" => ("r.source", "r.target"),
                "in" => ("r.target", "r.source"),
                _ => {
                    return Err(StoreError::InvalidQuery(
                        "direction must be in or out".into(),
                    ));
                }
            };
            let sql = format!(
                "SELECT r.source,r.target,r.label,r.strength,coalesce(c.name,'<unknown>') AS class_name,o.kind,o.shallow_size FROM heap_refs r LEFT JOIN heap_objects o ON r.snapshot_index=o.snapshot_index AND {neighbor}=o.id LEFT JOIN heap_classes c ON o.snapshot_index=c.snapshot_index AND o.class_id=c.id WHERE r.snapshot_index=? AND {filter}=? ORDER BY r.seq LIMIT ? OFFSET ?"
            );
            page(
                rows(db, &sql, params![s, id, limit + 1, offset])?,
                limit,
                offset,
            )
        }
        "roots" => {
            let kind = p.get("kind").and_then(Value::as_str);
            let sql = "SELECT object_id,kind,thread_serial,frame_number FROM heap_roots WHERE snapshot_index=? AND (? IS NULL OR kind=?) ORDER BY seq LIMIT ? OFFSET ?";
            page(
                rows(db, sql, params![s, kind, kind, limit + 1, offset])?,
                limit,
                offset,
            )
        }
        "threads" => {
            let mut stmt=db.conn.prepare("SELECT value FROM heap_threads WHERE snapshot_index=? ORDER BY serial LIMIT ? OFFSET ?")?;
            let mut rs = stmt.query(params![s, limit + 1, offset])?;
            let mut items = Vec::new();
            while let Some(row) = rs.next()? {
                items.push(serde_json::from_str::<Value>(&row.get::<_, String>(0)?)?);
            }
            page(items, limit, offset)
        }
        "thread" => {
            let serial = number(p, "thread_serial", u64::MAX)?;
            let thread: String = db
                .conn
                .query_row(
                    "SELECT value FROM heap_threads WHERE snapshot_index=? AND serial=?",
                    params![s, serial],
                    |r| r.get(0),
                )
                .map_err(|e| match e {
                    duckdb::Error::QueryReturnedNoRows => {
                        StoreError::NotFound(format!("thread {serial}"))
                    }
                    other => StoreError::Database(other),
                })?;
            let thread: Value = serde_json::from_str(&thread)?;
            let traces = if let Some(trace) = thread["stack_trace_serial"].as_u64() {
                let text: Option<String> = db
                    .conn
                    .query_row(
                        "SELECT value FROM heap_traces WHERE snapshot_index=? AND serial=?",
                        params![s, trace],
                        |r| r.get(0),
                    )
                    .optional()?;
                text.map(|t| serde_json::from_str::<Vec<u64>>(&t))
                    .transpose()?
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let mut frames = Vec::new();
            for id in traces {
                let text: Option<String> = db
                    .conn
                    .query_row(
                        "SELECT value FROM heap_frames WHERE snapshot_index=? AND id=?",
                        params![s, id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(text) = text {
                    frames.push(serde_json::from_str::<Value>(&text)?);
                }
            }
            let roots = rows(
                db,
                "SELECT object_id,kind,thread_serial,frame_number FROM heap_roots WHERE snapshot_index=? AND thread_serial=? ORDER BY seq",
                params![s, serial],
            )?;
            Ok(json!({"thread":thread,"frames":frames,"roots":roots,"snapshot_index":s}))
        }
        "dominators" => {
            db.ensure_analysis(s, weak)?;
            let parent = p
                .get("parent_id")
                .filter(|v| !v.is_null())
                .map(parse_id)
                .transpose()?;
            let filter = if parent.is_some() {
                "d.parent_id=?"
            } else {
                "d.parent_id IS NULL"
            };
            let sql = format!(
                "{} WHERE o.snapshot_index=? AND d.object_id IS NOT NULL AND {filter} ORDER BY d.retained_size DESC,o.id LIMIT ? OFFSET ?",
                object_select()
            );
            let items = if let Some(parent) = parent {
                rows(db, &sql, params![weak, s, parent, limit + 1, offset])?
            } else {
                rows(db, &sql, params![weak, s, limit + 1, offset])?
            };
            page(items, limit, offset)
        }
        "path" => root_path(
            db,
            s,
            weak,
            required_id(p, "object_id")?,
            number(p, "max_depth", 256)?,
            number(p, "max_visited", 100000)?,
        ),
        "report" => {
            let mut result = summary(db, s, weak)?;
            let top_classes = rows(
                db,
                "SELECT class_id,class_name,count,shallow_size FROM histogram WHERE snapshot_index=? ORDER BY shallow_size DESC,class_id LIMIT ?",
                params![s, limit],
            )?;
            let sql = format!(
                "{} WHERE o.snapshot_index=? AND d.object_id IS NOT NULL ORDER BY d.retained_size DESC,o.id LIMIT ?",
                object_select()
            );
            let candidates = rows(db, &sql, params![weak, s, limit])?;
            result["top_classes"] = json!(top_classes);
            result["retained_candidates"] = json!(candidates);
            result["interpretation"] = json!(
                "Ranked retained objects are investigation candidates, not proof of a memory leak. Use path and refs to examine ownership."
            );
            Ok(result)
        }
        "sql" => Err(StoreError::InvalidQuery(
            "SQL must first be parsed by heap-query into QueryIR; raw SQL execution is disabled"
                .into(),
        )),
        _ => Err(StoreError::InvalidQuery(format!("unknown query {name}"))),
    }
}

fn summary(db: &Database, s: u64, weak: bool) -> Result<Value, StoreError> {
    db.ensure_analysis(s, weak)?;
    let count: u64 = db.conn.query_row(
        "SELECT count(*) FROM heap_objects WHERE snapshot_index=?",
        params![s],
        |r| r.get(0),
    )?;
    let classes: u64 = db.conn.query_row(
        "SELECT count(*) FROM heap_classes WHERE snapshot_index=?",
        params![s],
        |r| r.get(0),
    )?;
    let roots: u64 = db.conn.query_row(
        "SELECT count(*) FROM heap_roots WHERE snapshot_index=?",
        params![s],
        |r| r.get(0),
    )?;
    let reachable: u64 = db.conn.query_row(
        "SELECT count(*) FROM heap_dominators WHERE snapshot_index=? AND include_weak=?",
        params![s, weak],
        |r| r.get(0),
    )?;
    let shallow:String=db.conn.query_row("SELECT CAST(coalesce(sum(shallow_size),0) AS VARCHAR) FROM heap_objects WHERE snapshot_index=?",params![s],|r|r.get(0))?;
    let warnings: String = db.conn.query_row(
        "SELECT warnings FROM analysis_state WHERE snapshot_index=? AND include_weak=?",
        params![s, weak],
        |r| r.get(0),
    )?;
    let source_warnings: String = db.conn.query_row(
        "SELECT warnings FROM snapshots WHERE snapshot_index=?",
        params![s],
        |r| r.get(0),
    )?;
    let mut warnings: Vec<String> = serde_json::from_str(&warnings)?;
    warnings.extend(serde_json::from_str::<Vec<String>>(&source_warnings)?);
    Ok(
        json!({"snapshot_index":s,"include_weak":weak,"object_count":count.to_string(),"class_count":classes.to_string(),"root_count":roots.to_string(),"reachable_count":reachable.to_string(),"unreachable_count":count.saturating_sub(reachable).to_string(),"shallow_size":shallow,"warnings":warnings,"size_accuracy":"estimated; see parser object-layout assumptions"}),
    )
}

pub(crate) fn object_select() -> &'static str {
    "SELECT o.id,o.class_id,coalesce(c.name,'<unknown>') AS class_name,o.kind,o.shallow_size,d.retained_size,o.array_length,o.display,d.parent_id AS dominator_id,o.file_offset FROM heap_objects o LEFT JOIN heap_classes c ON o.snapshot_index=c.snapshot_index AND o.class_id=c.id LEFT JOIN heap_dominators d ON o.snapshot_index=d.snapshot_index AND o.id=d.object_id AND d.include_weak=?"
}

fn object(db: &Database, s: u64, weak: bool, id: u64) -> Result<Value, StoreError> {
    db.ensure_analysis(s, weak)?;
    let sql = format!("{} WHERE o.snapshot_index=? AND o.id=?", object_select());
    rows(db, &sql, params![weak, s, id])?
        .into_iter()
        .next()
        .ok_or_else(|| StoreError::NotFound(format!("object {id}")))
}

fn array(db: &Database, s: u64, p: &Value, limit: u64) -> Result<Value, StoreError> {
    let id = required_id(p, "object_id")?;
    let object = load_object(db, s, id)?;
    let total = object
        .array_length
        .ok_or_else(|| StoreError::InvalidQuery("object is not an array".into()))?;
    let start = number(p, "start", 0)?;
    if start > total {
        return Err(StoreError::InvalidQuery(
            "array start exceeds length".into(),
        ));
    }
    let end = start
        .checked_add(limit)
        .ok_or_else(|| StoreError::InvalidQuery("array range overflow".into()))?
        .min(total);
    let type_name = object.primitive_type.as_deref().unwrap_or("object");
    let mut stmt=db.conn.prepare("SELECT start_index,element_count,element_size,payload FROM array_payloads WHERE snapshot_index=? AND object_id=? AND start_index<? AND start_index+element_count>? ORDER BY start_index")?;
    let mut rs = stmt.query(params![s, id, end, start])?;
    let mut items = Vec::new();
    while let Some(r) = rs.next()? {
        let chunk_start: u64 = r.get(0)?;
        let count: u64 = r.get(1)?;
        let size: u32 = r.get(2)?;
        let bytes: Vec<u8> = r.get(3)?;
        if bytes.len() as u64
            != count
                .checked_mul(u64::from(size))
                .ok_or_else(|| StoreError::InvalidDatabase("array chunk size overflow".into()))?
            || size == 0
        {
            return Err(StoreError::InvalidDatabase("corrupted array chunk".into()));
        }
        for index in start.max(chunk_start)..end.min(chunk_start + count) {
            let offset = usize::try_from(index - chunk_start)
                .map_err(|_| StoreError::InvalidDatabase("array chunk offset overflow".into()))?
                * size as usize;
            let value = arrays::decode(type_name, &bytes[offset..offset + size as usize])?;
            items.push(json!({"index":index.to_string(),"type_name":type_name,"value":value}));
        }
    }
    if items.len() as u64 != end - start {
        return Err(StoreError::InvalidDatabase(
            "array payload is incomplete".into(),
        ));
    }
    Ok(
        json!({"snapshot_index":s,"items":items,"total":total.to_string(),"next_start":if end<total{Some(end.to_string())}else{None},"next_offset":if end<total{Some(end.to_string())}else{None},"truncated":end<total}),
    )
}

pub(crate) fn page(mut items: Vec<Value>, limit: u64, offset: u64) -> Result<Value, StoreError> {
    let truncated = items.len() as u64 > limit;
    items.truncate(limit as usize);
    let next = if truncated {
        Some(
            offset
                .checked_add(limit)
                .ok_or_else(|| StoreError::InvalidQuery("offset overflow".into()))?
                .to_string(),
        )
    } else {
        None
    };
    Ok(json!({"items":items,"next_offset":next,"truncated":truncated}))
}

pub(crate) fn rows<P: Params>(
    db: &Database,
    sql: &str,
    params: P,
) -> Result<Vec<Value>, StoreError> {
    let mut statement = db.conn.prepare(sql)?;
    // DuckDB's Arrow-backed result metadata is available after execution.
    let mut result = statement.query(params)?;
    let mut output = Vec::new();
    while let Some(row) = result.next()? {
        let mut item = Map::new();
        let names = row.as_ref().column_names();
        for (i, name) in names.iter().enumerate() {
            item.insert(name.clone(), wire_value(row.get_ref(i)?)?);
        }
        output.push(Value::Object(item));
    }
    Ok(output)
}

fn wire_value(value: ValueRef<'_>) -> Result<Value, StoreError> {
    Ok(match value {
        ValueRef::Null => Value::Null,
        ValueRef::Boolean(v) => json!(v),
        ValueRef::Text(v) => json!(String::from_utf8_lossy(v)),
        ValueRef::TinyInt(v) => json!(v.to_string()),
        ValueRef::SmallInt(v) => json!(v.to_string()),
        ValueRef::Int(v) => json!(v.to_string()),
        ValueRef::BigInt(v) => json!(v.to_string()),
        ValueRef::HugeInt(v) => json!(v.to_string()),
        ValueRef::UHugeInt(v) => json!(v.to_string()),
        ValueRef::UTinyInt(v) => json!(v.to_string()),
        ValueRef::USmallInt(v) => json!(v.to_string()),
        ValueRef::UInt(v) => json!(v.to_string()),
        ValueRef::UBigInt(v) => json!(v.to_string()),
        ValueRef::Float(v) => json!(v.to_string()),
        ValueRef::Double(v) => json!(v.to_string()),
        ValueRef::Decimal(v) => json!(v.to_string()),
        other => {
            return Err(StoreError::InvalidQuery(format!(
                "unsupported result type {other:?}; cast it to VARCHAR"
            )));
        }
    })
}

pub(crate) fn number(p: &Value, name: &str, default: u64) -> Result<u64, StoreError> {
    p.get(name)
        .map(parse_id)
        .transpose()
        .map(|v| v.unwrap_or(default))
}
fn required_id(p: &Value, name: &str) -> Result<u64, StoreError> {
    p.get(name)
        .ok_or_else(|| StoreError::InvalidQuery(format!("missing {name}")))
        .and_then(parse_id)
}
fn parse_id(v: &Value) -> Result<u64, StoreError> {
    if let Some(n) = v.as_u64() {
        return Ok(n);
    }
    if let Some(text) = v.as_str() {
        let value = if let Some(hex) = text.strip_prefix("0x") {
            u64::from_str_radix(hex, 16)
        } else {
            text.parse()
        };
        return value.map_err(|_| StoreError::InvalidQuery("invalid unsigned integer".into()));
    }
    Err(StoreError::InvalidQuery(
        "expected unsigned integer/string".into(),
    ))
}

trait Optional<T> {
    fn optional(self) -> Result<Option<T>, duckdb::Error>;
}
impl<T> Optional<T> for Result<T, duckdb::Error> {
    fn optional(self) -> Result<Option<T>, duckdb::Error> {
        match self {
            Ok(v) => Ok(Some(v)),
            Err(duckdb::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

pub(crate) fn load_object(db: &Database, s: u64, id: u64) -> Result<HeapObject, StoreError> {
    let mut stmt=db.conn.prepare("SELECT id,class_id,kind,shallow_size,file_offset,array_length,primitive_type,fields,display FROM heap_objects WHERE snapshot_index=? AND id=?")?;
    let mut rs = stmt.query(params![s, id])?;
    let r = rs
        .next()?
        .ok_or_else(|| StoreError::NotFound(format!("object {id}")))?;
    object_row(r)
}
fn object_row(r: &duckdb::Row<'_>) -> Result<HeapObject, StoreError> {
    Ok(HeapObject {
        id: r.get(0)?,
        class_id: r.get(1)?,
        kind: r.get(2)?,
        shallow_size: r.get(3)?,
        file_offset: r.get(4)?,
        array_length: r.get(5)?,
        primitive_type: r.get(6)?,
        fields: serde_json::from_str(&r.get::<_, String>(7)?)?,
        display: r.get(8)?,
    })
}

pub(crate) fn load_snapshot(db: &Database, s: u64) -> Result<Snapshot, StoreError> {
    let mut snapshot = Snapshot::default();
    let warnings: String = db.conn.query_row(
        "SELECT warnings FROM snapshots WHERE snapshot_index=?",
        params![s],
        |r| r.get(0),
    )?;
    snapshot.warnings = serde_json::from_str(&warnings)?;
    let mut st=db.conn.prepare("SELECT id,name,super_id,loader_id,instance_size,fields,static_fields FROM heap_classes WHERE snapshot_index=?")?;
    let mut rs = st.query(params![s])?;
    while let Some(r) = rs.next()? {
        let c = HeapClass {
            id: r.get(0)?,
            name: r.get(1)?,
            super_id: r.get(2)?,
            loader_id: r.get(3)?,
            instance_size: r.get(4)?,
            fields: serde_json::from_str::<Vec<FieldDescriptor>>(&r.get::<_, String>(5)?)?,
            static_fields: serde_json::from_str(&r.get::<_, String>(6)?)?,
        };
        snapshot.classes.insert(c.id, c);
    }
    let mut st=db.conn.prepare("SELECT id,class_id,kind,shallow_size,file_offset,array_length,primitive_type,fields,display FROM heap_objects WHERE snapshot_index=?")?;
    let mut rs = st.query(params![s])?;
    while let Some(r) = rs.next()? {
        let o = object_row(r)?;
        snapshot.objects.insert(o.id, o);
    }
    let mut st = db.conn.prepare(
        "SELECT source,target,label,strength FROM heap_refs WHERE snapshot_index=? ORDER BY seq",
    )?;
    let mut rs = st.query(params![s])?;
    while let Some(r) = rs.next()? {
        snapshot.references.push(Reference {
            source: r.get(0)?,
            target: r.get(1)?,
            label: r.get(2)?,
            strength: r.get(3)?,
        });
    }
    let mut st=db.conn.prepare("SELECT object_id,kind,thread_serial,frame_number FROM heap_roots WHERE snapshot_index=? ORDER BY seq")?;
    let mut rs = st.query(params![s])?;
    while let Some(r) = rs.next()? {
        snapshot.roots.push(GcRoot {
            object_id: r.get(0)?,
            kind: r.get(1)?,
            thread_serial: r.get(2)?,
            frame_number: r.get(3)?,
        });
    }
    for (table, target) in [("heap_threads", 0), ("heap_frames", 1), ("heap_traces", 2)] {
        let mut st = db
            .conn
            .prepare(&format!("SELECT value FROM {table} WHERE snapshot_index=?"))?;
        let mut rs = st.query(params![s])?;
        while let Some(r) = rs.next()? {
            let value: String = r.get(0)?;
            match target {
                0 => {
                    let t: heap_model::HeapThread = serde_json::from_str(&value)?;
                    snapshot.threads.insert(t.serial, t);
                }
                1 => {
                    let f: heap_model::StackFrame = serde_json::from_str(&value)?;
                    snapshot.frames.insert(f.id, f);
                }
                _ => {}
            }
        }
    }
    let mut st = db
        .conn
        .prepare("SELECT serial,value FROM heap_traces WHERE snapshot_index=?")?;
    let mut rs = st.query(params![s])?;
    while let Some(r) = rs.next()? {
        snapshot
            .stack_traces
            .insert(r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?)?);
    }
    Ok(snapshot)
}

fn root_path(
    db: &Database,
    s: u64,
    weak: bool,
    target: u64,
    max_depth: u64,
    max_visited: u64,
) -> Result<Value, StoreError> {
    if max_depth > 100000 || max_visited == 0 || max_visited > 10000000 {
        return Err(StoreError::InvalidQuery(
            "max_depth must be <=100000 and max_visited 1..10000000".into(),
        ));
    }
    let _ = load_object(db, s, target)?;
    let search = PathSearch {
        snapshot: s,
        weak,
        target,
    };
    let root_rows = rows(
        db,
        "SELECT r.object_id,r.kind,r.thread_serial,r.frame_number FROM heap_roots r JOIN heap_objects o ON r.snapshot_index=o.snapshot_index AND r.object_id=o.id WHERE r.snapshot_index=? AND r.kind<>'unreachable' ORDER BY r.seq",
        params![s],
    )?;
    let mut roots = BTreeMap::new();
    for r in root_rows {
        roots.entry(parse_id(&r["object_id"])?).or_insert(r);
    }
    let mut seen = HashSet::from([target]);
    let mut frontier = vec![target];
    let mut parent: HashMap<u64, Reference> = HashMap::new();
    for depth in 0..=max_depth {
        if let Some(root) = frontier.iter().find(|id| roots.contains_key(id)).copied() {
            return found_path(db, search, root, &parent, &roots, seen.len());
        }
        let mut next = Vec::new();
        let mut depth_limited = false;
        for batch in frontier.chunks(512) {
            let ids = batch
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let filter = if weak { "" } else { "AND r.strength='strong'" };
            let sql = format!(
                "SELECT r.source,r.target,r.label,r.strength FROM heap_refs r JOIN heap_objects o ON r.snapshot_index=o.snapshot_index AND r.source=o.id WHERE r.snapshot_index={s} AND r.target IN ({ids}) {filter} ORDER BY r.seq"
            );
            let mut st = db.conn.prepare(&sql)?;
            let mut rs = st.query([])?;
            while let Some(r) = rs.next()? {
                let source: u64 = r.get(0)?;
                if seen.contains(&source) {
                    continue;
                }
                if depth == max_depth {
                    depth_limited = true;
                    continue;
                }
                if seen.len() as u64 >= max_visited {
                    return path_stop(s, "visit_limit", seen.len());
                }
                seen.insert(source);
                parent.insert(
                    source,
                    Reference {
                        source,
                        target: r.get(1)?,
                        label: r.get(2)?,
                        strength: r.get(3)?,
                    },
                );
                next.push(source);
                if roots.contains_key(&source) {
                    return found_path(db, search, source, &parent, &roots, seen.len());
                }
            }
        }
        if depth_limited {
            return path_stop(s, "depth_limit", seen.len());
        }
        if next.is_empty() {
            return path_stop(s, "unreachable", seen.len());
        }
        frontier = next;
    }
    path_stop(s, "depth_limit", seen.len())
}
#[derive(Clone, Copy)]
struct PathSearch {
    snapshot: u64,
    weak: bool,
    target: u64,
}

fn found_path(
    db: &Database,
    search: PathSearch,
    root: u64,
    parents: &HashMap<u64, Reference>,
    roots: &BTreeMap<u64, Value>,
    visited: usize,
) -> Result<Value, StoreError> {
    let PathSearch {
        snapshot,
        weak,
        target,
    } = search;
    let mut ids = vec![root];
    let mut edges = Vec::new();
    let mut current = root;
    while current != target {
        let edge = parents
            .get(&current)
            .ok_or_else(|| StoreError::InvalidDatabase("broken BFS parent chain".into()))?;
        current = edge.target;
        ids.push(current);
        edges.push(json!({"source":edge.source.to_string(),"target":edge.target.to_string(),"label":edge.label,"strength":edge.strength}));
    }
    let nodes = ids
        .into_iter()
        .map(|id| object(db, snapshot, weak, id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(
        json!({"snapshot_index":snapshot,"status":"found","truncated":false,"reason":null,"nodes":nodes,"edges":edges,"root":roots.get(&root),"visited_count":visited.to_string()}),
    )
}

fn path_stop(s: u64, status: &str, visited: usize) -> Result<Value, StoreError> {
    Ok(
        json!({"snapshot_index":s,"status":status,"truncated":status!="unreachable","reason":if status=="unreachable"{None}else{Some(status)},"nodes":[],"edges":[],"root":null,"visited_count":visited.to_string()}),
    )
}
