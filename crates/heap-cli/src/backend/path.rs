//! Reverse BFS reads only visited adjacency pages, not the entire stored graph.
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

use heap_model::compact::{EdgeFact, EdgeStrength};
use heap_snapshot::SnapshotView;
use serde_json::{Value, json};

use super::{BackendError, Result, native};

fn stop(snapshot: usize, status: &str, visited: usize) -> Value {
    json!({"snapshot_index":snapshot,"status":status,"truncated":status!="unreachable",
        "reason":if status=="unreachable"{None}else{Some(status)},"nodes":[],"edges":[],"root":null,"visited_count":visited.to_string()})
}

pub(super) fn find(
    view: &SnapshotView<'_>,
    snapshot: usize,
    target: u32,
    weak: bool,
    max_depth: usize,
    max_visited: usize,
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
    let target_address = view.object(target)?.address;
    let mut roots = HashMap::new();
    for root in &view.metadata().roots {
        check()?;
        if root.kind != "unreachable" && view.find_object(root.object_id)?.is_some() {
            roots.entry(root.object_id).or_insert(root);
        }
    }
    if max_visited == 0 {
        return Ok(stop(snapshot, "visit_limit", 0));
    }
    // Each entry stores the edge toward the target. The target is its own sentinel.
    let mut parents: HashMap<u64, Option<EdgeFact>> = HashMap::from([(target_address, None)]);
    let mut queue = VecDeque::from([(target, target_address, 0usize)]);
    let mut boundary = Vec::new();
    while let Some((dense, address, depth)) = queue.pop_front() {
        check()?;
        if let Some(root) = roots.get(&address) {
            let mut nodes = Vec::new();
            let mut edges = Vec::new();
            let mut current = address;
            loop {
                check()?;
                let id = native::dense_id(view, current)?;
                nodes.push(native::object_json(view, id, None)?);
                if current == target_address {
                    break;
                }
                let edge = parents
                    .get(&current)
                    .and_then(Option::as_ref)
                    .ok_or_else(|| {
                        BackendError::Invalid("broken indexed path parent chain".into())
                    })?;
                edges.push(json!({"source":edge.source.to_string(),"target":edge.target.to_string(),"label":view.reference_label(edge)?,"strength":if edge.strength==EdgeStrength::Strong{"strong"}else{"weak"}}));
                current = edge.target;
            }
            return Ok(
                json!({"snapshot_index":snapshot,"status":"found","truncated":false,"reason":null,"nodes":nodes,"edges":edges,"root":root,"visited_count":parents.len().to_string()}),
            );
        }
        if depth == max_depth {
            boundary.push(dense);
            continue;
        }
        let mut start = 0;
        loop {
            check()?;
            // Raw pagination seeks directly; apply reference policy after reading.
            let page = view.references(dense, true, start, 1024, true)?;
            if page.is_empty() {
                break;
            }
            start += page.len() as u64;
            for edge in page {
                if !weak && edge.strength != EdgeStrength::Strong
                    || parents.contains_key(&edge.source)
                {
                    continue;
                }
                let Some(parent_dense) = view.find_object(edge.source)? else {
                    continue;
                };
                if parents.len() == max_visited {
                    return Ok(stop(snapshot, "visit_limit", parents.len()));
                }
                parents.insert(edge.source, Some(edge));
                if roots.contains_key(&edge.source) {
                    // A root discovered at this breadth is already a shortest path.
                    queue.clear();
                    queue.push_front((parent_dense, edge.source, depth + 1));
                    break;
                }
                queue.push_back((parent_dense, edge.source, depth + 1));
            }
            if queue
                .front()
                .is_some_and(|(_, address, _)| roots.contains_key(address))
            {
                break;
            }
        }
    }
    // Exhausting a frontier at exactly the depth limit can still prove unreachable.
    for dense in boundary {
        let mut start = 0;
        loop {
            check()?;
            let page = view.references(dense, true, start, 1024, true)?;
            if page.is_empty() {
                break;
            }
            start += page.len() as u64;
            for edge in page {
                if (weak || edge.strength == EdgeStrength::Strong)
                    && !parents.contains_key(&edge.source)
                    && view.find_object(edge.source)?.is_some()
                {
                    return Ok(stop(snapshot, "depth_limit", parents.len()));
                }
            }
        }
    }
    Ok(stop(snapshot, "unreachable", parents.len()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use heap_model::{GcRoot, Header, compact::*};
    use heap_snapshot::SnapshotFile;
    use sha2::{Digest, Sha256};

    #[test]
    fn indexed_paths_match_dense_oracle_for_random_graphs_and_budgets() {
        // This fixture tests index graph traversal; no object payload is decoded.
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("graph.hprof");
        let bytes = b"JAVA PROFILE 1.0.2\0\0\0\0\x08\0\0\0\0\0\0\0\0";
        std::fs::write(&source, bytes).unwrap();
        let sha = format!("{:x}", Sha256::digest(bytes));
        let mut seed = 7719u64;
        for case in 0..16 {
            let mut snapshot = CompactSnapshot::default();
            for index in 0..12 {
                snapshot.objects.push(
                    ObjectFact {
                        address: 100 + index,
                        class_address: None,
                        record_offset: 0,
                        payload_offset: 0,
                        payload_len: 0,
                        array_len: Some(0),
                        kind: ObjectKind::ObjectArray,
                        primitive_type: None,
                        shallow_size: 16,
                    }
                    .into(),
                );
            }
            for address in [100, 105] {
                snapshot.metadata.roots.push(GcRoot {
                    object_id: address,
                    kind: "unknown".into(),
                    thread_serial: None,
                    frame_number: None,
                });
            }
            snapshot.metadata.roots.push(GcRoot {
                object_id: 111,
                kind: "unreachable".into(),
                thread_serial: None,
                frame_number: None,
            });
            for index in 0..40 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let source = 100 + seed % 12;
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let target = 100 + seed % 13; // includes dangling 112
                snapshot.edges.push(
                    EdgeFact {
                        source,
                        target,
                        site: ReferenceSite::ArrayElement(index),
                        strength: if index % 3 == 0 {
                            EdgeStrength::Weak
                        } else {
                            EdgeStrength::Strong
                        },
                    }
                    .try_into()
                    .unwrap(),
                );
            }
            let dump = CompactDump {
                header: Header {
                    version: "JAVA PROFILE 1.0.2".into(),
                    id_size: 8,
                    timestamp_ms: 0,
                },
                snapshots: vec![snapshot],
            };
            let file = SnapshotFile::create(
                &dir.path().join(format!("graph-{case}.heap")),
                &source,
                &sha,
                dump,
                &|| false,
            )
            .unwrap();
            let view = file.snapshot(0).unwrap();
            for weak in [false, true] {
                let graph = view.graph(weak).unwrap();
                for target in 0..12 {
                    for (depth, visited) in [(0, 12), (1, 12), (8, 12), (8, 0), (8, 1), (8, 3)] {
                        let expected = heap_analyzer::shortest_dense_root_path(
                            &graph,
                            target,
                            depth,
                            visited,
                            &|| false,
                        )
                        .unwrap();
                        let actual = find(
                            &view,
                            0,
                            target,
                            weak,
                            depth,
                            visited,
                            &AtomicBool::new(false),
                        )
                        .unwrap();
                        assert_eq!(
                            actual["status"], expected.status,
                            "case={case} target={target} depth={depth} visited={visited}"
                        );
                        assert_eq!(actual["visited_count"], expected.visited_count.to_string());
                        let nodes: Vec<_> = expected
                            .nodes
                            .iter()
                            .map(|&id| graph.addresses[id as usize].to_string())
                            .collect();
                        let actual_nodes: Vec<_> = actual["nodes"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|row| row["id"].as_str().unwrap().to_owned())
                            .collect();
                        assert_eq!(actual_nodes, nodes);
                    }
                }
            }
            assert!(matches!(
                find(&view, 0, 0, false, 8, 12, &AtomicBool::new(true)),
                Err(BackendError::Cancelled)
            ));
        }
    }
}
