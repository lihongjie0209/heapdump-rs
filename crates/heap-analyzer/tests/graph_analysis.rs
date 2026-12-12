use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use heap_analyzer::{
    AnalysisError, analyze, analyze_with_control, shortest_root_path,
    shortest_root_path_with_control,
};
use heap_model::{AnalysisOptions, GcRoot, HeapClass, HeapObject, Reference, Snapshot};

fn graph(count: u64) -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.classes.insert(
        42,
        HeapClass {
            id: 42,
            name: "example.Node".to_owned(),
            super_id: 0,
            loader_id: 0,
            instance_size: 1,
            fields: Vec::new(),
            static_fields: Vec::new(),
        },
    );
    for id in 0..count {
        snapshot.objects.insert(
            id,
            HeapObject {
                id,
                class_id: 42,
                kind: "instance".to_owned(),
                shallow_size: id + 1,
                file_offset: 0,
                array_length: None,
                primitive_type: None,
                fields: Vec::new(),
                display: None,
            },
        );
    }
    snapshot
}

fn edge(snapshot: &mut Snapshot, source: u64, target: u64, strength: &str) {
    snapshot.references.push(Reference {
        source,
        target,
        label: format!("field{}", snapshot.references.len()),
        strength: strength.to_owned(),
    });
}

fn root(snapshot: &mut Snapshot, object_id: u64) {
    snapshot.roots.push(GcRoot {
        object_id,
        kind: "jni_global".to_owned(),
        thread_serial: None,
        frame_number: None,
    });
}

// Deliberately uses input-edge scans and sets rather than the implementation's
// indexed graph or dominator algorithm. Removal defines the dominated set.
fn oracle_reachable(
    snapshot: &Snapshot,
    include_weak: bool,
    removed: Option<u64>,
) -> BTreeSet<u64> {
    let mut visited: BTreeSet<u64> = snapshot
        .roots
        .iter()
        .filter(|root| root.kind != "unreachable")
        .map(|r| r.object_id)
        .filter(|id| Some(*id) != removed && snapshot.objects.contains_key(id))
        .collect();
    let mut work: Vec<u64> = visited.iter().copied().collect();
    while let Some(source) = work.pop() {
        for e in &snapshot.references {
            if e.source == source
                && (e.strength == "strong" || include_weak)
                && Some(e.target) != removed
                && snapshot.objects.contains_key(&e.target)
                && visited.insert(e.target)
            {
                work.push(e.target);
            }
        }
    }
    visited
}

fn compare_with_removal_oracle(
    snapshot: &Snapshot,
    include_weak: bool,
) -> Result<(), AnalysisError> {
    let result = analyze(snapshot, &AnalysisOptions { include_weak })?;
    let base = oracle_reachable(snapshot, include_weak, None);
    assert_eq!(result.reachable, base.iter().copied().collect::<Vec<_>>());
    let lost: BTreeMap<u64, BTreeSet<u64>> = base
        .iter()
        .map(|&id| {
            let remaining = oracle_reachable(snapshot, include_weak, Some(id));
            (id, base.difference(&remaining).copied().collect())
        })
        .collect();
    let dominators: BTreeMap<u64, BTreeSet<u64>> = base
        .iter()
        .map(|&id| {
            (
                id,
                base.iter()
                    .copied()
                    .filter(|candidate| lost[candidate].contains(&id))
                    .collect(),
            )
        })
        .collect();
    for &id in &base {
        let retained: u64 = lost[&id]
            .iter()
            .map(|v| snapshot.objects[v].shallow_size)
            .sum();
        assert_eq!(result.retained_sizes[&id], retained, "retained for {id}");
        let parent = dominators[&id]
            .iter()
            .copied()
            .filter(|&d| d != id)
            .max_by_key(|candidate| dominators[candidate].len());
        assert_eq!(result.immediate_dominators[&id], parent, "idom for {id}");
    }
    Ok(())
}

#[test]
fn multi_root_diamond_cycles_duplicates_and_weak_edges_match_removal_definition()
-> Result<(), AnalysisError> {
    let mut s = graph(12);
    for &(src, dst) in &[
        (0, 1),
        (0, 2),
        (1, 3),
        (2, 3),
        (10, 3),
        (1, 4),
        (4, 5),
        (5, 4),
        (0, 8),
        (8, 9),
        (8, 9),
        (11, 11),
    ] {
        edge(&mut s, src, dst, "strong");
    }
    edge(&mut s, 0, 6, "weak");
    edge(&mut s, 6, 7, "strong");
    root(&mut s, 0);
    root(&mut s, 0);
    root(&mut s, 10);
    compare_with_removal_oracle(&s, false)?;
    compare_with_removal_oracle(&s, true)
}

#[test]
fn deterministic_random_graphs_match_independent_dominator_and_retained_oracle()
-> Result<(), AnalysisError> {
    let mut state = 0x123456789abcdef_u64;
    let mut random = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state
    };
    for _ in 0..240 {
        let count = random() % 12 + 1;
        let mut s = graph(count);
        for source in 0..count {
            if random() % 4 == 0 {
                root(&mut s, source);
            }
            for target in 0..count {
                if random() % 4 == 0 {
                    let strength = if random() % 5 == 0 { "weak" } else { "strong" };
                    edge(&mut s, source, target, strength);
                }
            }
        }
        compare_with_removal_oracle(&s, false)?;
        compare_with_removal_oracle(&s, true)?;
    }
    Ok(())
}

#[test]
fn one_hundred_thousand_node_chain_does_not_recurse() -> Result<(), AnalysisError> {
    let count = 100_000;
    let mut s = graph(count);
    root(&mut s, 0);
    for id in 1..count {
        edge(&mut s, id - 1, id, "strong");
    }
    let result = analyze(&s, &AnalysisOptions::default())?;
    assert_eq!(result.reachable.len(), count as usize);
    assert_eq!(result.retained_sizes[&0], count * (count + 1) / 2);
    assert_eq!(result.immediate_dominators[&(count - 1)], Some(count - 2));
    let path = shortest_root_path(
        &s,
        &AnalysisOptions::default(),
        count - 1,
        count as usize,
        count as usize,
    )?;
    assert_eq!(path.status, "found");
    assert_eq!(path.nodes.len(), count as usize);
    Ok(())
}

#[test]
fn histogram_covers_unreachable_objects_but_retained_does_not() -> Result<(), AnalysisError> {
    let s = graph(4);
    let result = analyze(&s, &AnalysisOptions::default())?;
    assert_eq!(
        (result.histogram[0].count, result.histogram[0].shallow_size),
        (4, 10)
    );
    assert!(result.reachable.is_empty());
    assert!(result.retained_sizes.is_empty());
    Ok(())
}

#[test]
fn empty_snapshot_is_a_valid_empty_analysis() -> Result<(), AnalysisError> {
    let result = analyze(&Snapshot::default(), &AnalysisOptions::default())?;
    assert!(result.histogram.is_empty());
    assert!(result.immediate_dominators.is_empty());
    Ok(())
}

#[test]
fn dangling_edges_roots_and_missing_classes_are_diagnosed() -> Result<(), AnalysisError> {
    let mut s = graph(2);
    s.classes.clear();
    root(&mut s, 0);
    root(&mut s, 999);
    edge(&mut s, 0, 999, "strong");
    edge(&mut s, 999, 1, "strong");
    let result = analyze(&s, &AnalysisOptions::default())?;
    assert_eq!(result.reachable, vec![0]);
    assert!(result.warnings.iter().any(|v| v.contains("2 references")));
    assert!(result.warnings.iter().any(|v| v.contains("1 GC root")));
    assert!(result.warnings.iter().any(|v| v.contains("unknown-class")));
    Ok(())
}

#[test]
fn invalid_identity_is_rejected_without_panicking() {
    let mut s = graph(1);
    if let Some(object) = s.objects.get_mut(&0) {
        object.id = 1;
    }
    assert_eq!(
        analyze(&s, &AnalysisOptions::default()).err(),
        Some(AnalysisError::InconsistentObjectId {
            key: 0,
            object_id: 1
        })
    );
}

#[test]
fn histogram_size_overflow_returns_a_typed_error() {
    let mut s = graph(2);
    if let Some(object) = s.objects.get_mut(&0) {
        object.shallow_size = u64::MAX;
    }
    assert_eq!(
        analyze(&s, &AnalysisOptions::default()).err(),
        Some(AnalysisError::SizeOverflow("class histogram"))
    );
}

#[test]
fn analysis_honors_cancellation_after_work_has_started() {
    let s = graph(3000);
    let checks = Cell::new(0);
    let result = analyze_with_control(&s, &AnalysisOptions::default(), &|| {
        checks.set(checks.get() + 1);
        checks.get() > 2
    });
    assert_eq!(result.err(), Some(AnalysisError::Cancelled));
}

fn chain() -> Snapshot {
    let mut s = graph(6);
    root(&mut s, 0);
    for id in 1..4 {
        edge(&mut s, id - 1, id, "strong");
    }
    edge(&mut s, 0, 3, "weak");
    edge(&mut s, 4, 5, "strong");
    edge(&mut s, 5, 4, "strong");
    s
}

#[test]
fn shortest_root_path_excludes_a_weak_shortcut_and_preserves_edge_labels()
-> Result<(), AnalysisError> {
    let s = chain();
    let path = shortest_root_path(&s, &AnalysisOptions::default(), 3, 3, 4)?;
    assert_eq!(path.status, "found");
    assert_eq!(
        path.nodes.iter().map(|o| o.id).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(
        path.edges
            .iter()
            .map(|e| e.label.as_str())
            .collect::<Vec<_>>(),
        vec!["field0", "field1", "field2"]
    );
    let weak = shortest_root_path(&s, &AnalysisOptions { include_weak: true }, 3, 1, 4)?;
    assert_eq!(weak.nodes.len(), 2);
    Ok(())
}

#[test]
fn root_target_has_zero_edge_path_with_one_visit() -> Result<(), AnalysisError> {
    let mut s = chain();
    root(&mut s, 0);
    let result = shortest_root_path(&s, &AnalysisOptions::default(), 0, 0, 1)?;
    assert_eq!(
        (
            result.status.as_str(),
            result.nodes.len(),
            result.edges.len(),
            result.visited_count
        ),
        ("found", 1, 0, 1)
    );
    Ok(())
}

#[test]
fn zero_visit_budget_does_not_visit_even_a_root() -> Result<(), AnalysisError> {
    let result = shortest_root_path(&chain(), &AnalysisOptions::default(), 0, 0, 0)?;
    assert_eq!(
        (result.status.as_str(), result.visited_count),
        ("visit_limit", 0)
    );
    Ok(())
}

#[test]
fn depth_and_visit_limits_are_distinct_from_unreachable() -> Result<(), AnalysisError> {
    let s = chain();
    let depth = shortest_root_path(&s, &AnalysisOptions::default(), 3, 2, 100)?;
    assert_eq!(
        (depth.status.as_str(), depth.truncated),
        ("depth_limit", true)
    );
    let visits = shortest_root_path(&s, &AnalysisOptions::default(), 3, 100, 3)?;
    assert_eq!(
        (visits.status.as_str(), visits.visited_count),
        ("visit_limit", 3)
    );
    let dead = shortest_root_path(&s, &AnalysisOptions::default(), 5, 100, 2)?;
    assert_eq!(
        (dead.status.as_str(), dead.truncated),
        ("unreachable", false)
    );
    Ok(())
}

#[test]
fn depth_boundary_without_unseen_predecessors_is_not_truncated() -> Result<(), AnalysisError> {
    let mut s = graph(1);
    edge(&mut s, 0, 0, "strong");
    let result = shortest_root_path(&s, &AnalysisOptions::default(), 0, 0, 1)?;
    assert_eq!(
        (result.status.as_str(), result.truncated),
        ("unreachable", false)
    );
    Ok(())
}

#[test]
fn unknown_target_is_an_error() {
    assert_eq!(
        shortest_root_path(&chain(), &AnalysisOptions::default(), 999, 10, 10).err(),
        Some(AnalysisError::ObjectNotFound(999))
    );
}

#[test]
fn cancellation_is_a_partial_query_outcome() -> Result<(), AnalysisError> {
    let result =
        shortest_root_path_with_control(&chain(), &AnalysisOptions::default(), 3, 10, 10, &|| {
            true
        })?;
    assert_eq!(
        (result.status.as_str(), result.truncated),
        ("cancelled", true)
    );
    Ok(())
}

#[test]
fn all_unsigned_id_bits_are_preserved() -> Result<(), AnalysisError> {
    let mut s = graph(2);
    let Some(mut last) = s.objects.remove(&1) else {
        panic!("fixture should contain object 1");
    };
    last.id = u64::MAX;
    s.objects.insert(u64::MAX, last);
    root(&mut s, 0);
    edge(&mut s, 0, u64::MAX, "strong");
    let result = analyze(&s, &AnalysisOptions::default())?;
    assert_eq!(result.immediate_dominators[&u64::MAX], Some(0));
    Ok(())
}

#[test]
fn unreachable_marker_is_not_a_root_under_either_reference_policy() -> Result<(), AnalysisError> {
    let mut s = graph(3);
    root(&mut s, 0);
    s.roots.push(GcRoot {
        object_id: 1,
        kind: "unreachable".to_owned(),
        thread_serial: None,
        frame_number: None,
    });
    edge(&mut s, 1, 2, "strong");
    for include_weak in [false, true] {
        let options = AnalysisOptions { include_weak };
        let result = analyze(&s, &options)?;
        assert_eq!(result.reachable, vec![0]);
        let marker = shortest_root_path(&s, &options, 1, 10, 10)?;
        assert_eq!(marker.status, "unreachable");
        let descendant = shortest_root_path(&s, &options, 2, 10, 10)?;
        assert_eq!(descendant.status, "unreachable");
        compare_with_removal_oracle(&s, include_weak)?;
    }
    Ok(())
}
