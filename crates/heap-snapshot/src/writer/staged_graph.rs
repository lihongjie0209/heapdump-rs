//! Only one CSR direction is live at a time. The LT pass needs predecessor
//! rows in descending DFS order exactly once, so it can read them sequentially.
use super::{BUILD_STEP, Column, EdgeStrength, MappedEdge, Result, UNKNOWN, check, invalid};
use heap_analyzer::{AnalysisError, dense::AnalysisRow, streaming::Preorder};
use std::path::Path;

mod fold;
pub(super) use fold::analyze_folded;

fn analysis_error(error: AnalysisError) -> crate::SnapshotError {
    match error {
        AnalysisError::Cancelled => crate::SnapshotError::Cancelled,
        other => crate::SnapshotError::Analysis(other),
    }
}

fn csr(
    edges: &mut Column<MappedEdge>,
    count: usize,
    project: impl Fn(u32, u32) -> Option<(u32, u32)>,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<u32>, Vec<u32>)> {
    // Project each original edge at most once per pass, so every prefix
    // (including the final sentinel) fits a u32.
    if edges.len() > u32::MAX as usize {
        return Err(invalid("narrow CSR edge overflow"));
    }
    let pairs = |edge: MappedEdge| {
        if edge.strength != EdgeStrength::Strong || edge.source == UNKNOWN || edge.target == UNKNOWN
        {
            None
        } else {
            project(edge.source, edge.target)
        }
    };
    let mut offsets = vec![0u32; count + 1];
    for (i, item) in edges.iter()?.enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        if let Some((node, _)) = pairs(item?) {
            offsets[node as usize + 1] += 1;
        }
    }
    for i in 0..count {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        offsets[i + 1] += offsets[i];
    }
    let mut body = vec![0u32; offsets[count] as usize];
    for (i, item) in edges.iter()?.enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        if let Some((node, other)) = pairs(item?) {
            let cursor = &mut offsets[node as usize];
            body[*cursor as usize] = other;
            *cursor += 1;
        }
    }
    offsets.rotate_right(1);
    offsets[0] = 0;
    Ok((offsets, body))
}

pub(super) fn analyze(
    mut edges: Column<MappedEdge>,
    roots: Vec<u32>,
    mut sizes: Column<u64>,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>> {
    let order = preorder(&mut edges, sizes.len(), &roots, cancel)?;
    finish(edges, roots, sizes.iter()?, dir, cancel, order)
}

fn preorder(
    edges: &mut Column<MappedEdge>,
    count: usize,
    roots: &[u32],
    cancel: &dyn Fn() -> bool,
) -> Result<Preorder> {
    let (offsets, targets) = csr(edges, count, |a, b| Some((a, b)), cancel)?;
    Preorder::traverse(&offsets, &targets, roots, cancel).map_err(analysis_error)
}

fn finish(
    mut edges: Column<MappedEdge>,
    roots: Vec<u32>,
    sizes: impl Iterator<Item = std::io::Result<u64>>,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
    order: Preorder,
) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>> {
    check(cancel)?;
    let mut input = Column::new(Some(dir), 0);
    {
        let numbers = order.numbers();
        let (offsets, sources) = csr(
            &mut edges,
            order.slots(),
            |a, b| {
                let source = numbers[a as usize];
                let target = numbers[b as usize];
                (source != 0 && target != 0).then_some((target, source))
            },
            cancel,
        )?;
        drop(edges);
        let mut root_flags = vec![false; order.slots()];
        for (i, root) in roots.into_iter().enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            root_flags[numbers[root as usize] as usize] = true;
        }
        for node in (2..order.slots()).rev() {
            if node.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            if root_flags[node] {
                input.push(1)?;
            }
            for chunk in
                sources[offsets[node] as usize..offsets[node + 1] as usize].chunks(BUILD_STEP)
            {
                check(cancel)?;
                for &source in chunk {
                    input.push(source)?;
                }
            }
            input.push(0)?;
        }
    }
    order
        .rows(input.iter()?, sizes, cancel)
        .map_err(analysis_error)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use heap_model::compact::DenseGraph;

    #[test]
    fn staged_and_resident_rows_match_for_random_multigraphs() -> Result<()> {
        let dir = std::env::temp_dir();
        let mut state = 0x235709u64;
        let mut random = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 32) as u32
        };
        for round in 0..128 {
            let n = round % 33;
            let mut graph = DenseGraph::default();
            let mut projected = Column::new(Some(&dir), 3);
            let mut shallow = Column::new(Some(&dir), 2);
            let mut edges = Column::new(Some(&dir), 3);
            let mut sizes = Column::new(Some(&dir), 2);
            let mut incoming = vec![Vec::new(); n];
            graph.out_offsets.push(0);
            for i in 0..n {
                let size = u64::from(random() % 5) * 8;
                sizes.push(size)?;
                shallow.push(size)?;
                graph.shallow_sizes.push(size);
                if round % 4 != 0 && (i == 0 || random() % 3 == 0) {
                    graph.roots.extend([i as u32, i as u32]);
                }
                for _ in 0..random() % 9 {
                    let source = if random() % 19 == 0 {
                        UNKNOWN
                    } else {
                        i as u32
                    };
                    let target = if random() % 17 == 0 {
                        UNKNOWN
                    } else {
                        random() % n as u32
                    };
                    let strength = if random() % 4 == 0 {
                        EdgeStrength::Weak
                    } else {
                        EdgeStrength::Strong
                    };
                    projected.push(MappedEdge {
                        source,
                        target,
                        strength,
                    })?;
                    edges.push(MappedEdge {
                        source,
                        target,
                        strength,
                    })?;
                    if strength == EdgeStrength::Strong && source != UNKNOWN && target != UNKNOWN {
                        graph.out_targets.push(target);
                        incoming[target as usize].push(source);
                    }
                }
                graph.out_offsets.push(graph.out_targets.len() as u64);
            }
            graph.in_offsets.push(0);
            for row in incoming {
                graph.in_sources.extend(row);
                graph.in_offsets.push(graph.in_sources.len() as u64);
            }
            let staged =
                analyze(edges, graph.roots.clone(), sizes, &dir, &|| false)?.collect::<Vec<_>>();
            let flags = (0..n).map(|_| random() % 2 == 0).collect();
            let folded = analyze_folded(
                projected,
                graph.roots.clone(),
                shallow,
                &dir,
                &|| false,
                flags,
            )?
            .collect::<Vec<_>>();
            assert_eq!(folded, staged, "folded round {round}");
            let resident = heap_analyzer::dense::import_rows(graph, &|| false)?.collect::<Vec<_>>();
            assert_eq!(staged, resident, "round {round}");
        }
        Ok(())
    }

    #[test]
    fn folding_preserves_class_cycles_late_roots_and_parallel_owners() -> Result<()> {
        let dir = std::env::temp_dir();
        // 0 -> 1 -> class 2 -> 3 -> 4 -> class 2. Only 1 can dominate
        // the class. Array 5 has two parallel references from the same
        // owner, 6 has two different owners, 7 has an unreachable owner.
        let base = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 2),
            (3, 5),
            (3, 5),
            (3, 6),
            (0, 6),
            (8, 7),
            (7, 2),
        ];
        for extra in [None, Some((5, 2)), Some((0, 2)), Some((0, 4)), Some((0, 9))] {
            for roots in [vec![0], vec![0, 2], vec![0, 1, 1], vec![0, 3], vec![]] {
                let mut edges = Column::new(Some(&dir), 0);
                let mut sizes = Column::new(Some(&dir), 0);
                let mut original = Column::new(Some(&dir), 0);
                let mut shallow = Column::new(Some(&dir), 0);
                for (source, target) in
                    base.into_iter()
                        .chain(extra)
                        .chain([(9, 2), (UNKNOWN, 4), (5, UNKNOWN)])
                {
                    let edge = MappedEdge {
                        source,
                        target,
                        strength: EdgeStrength::Strong,
                    };
                    edges.push(edge)?;
                    original.push(edge)?;
                }
                for size in [1, 0, 3, 4, 5, 1u64 << 34, 7, u64::MAX, 8, 9] {
                    sizes.push(size)?;
                    shallow.push(size)?;
                }
                let expected =
                    analyze(original, roots.clone(), shallow, &dir, &|| false)?.collect::<Vec<_>>();
                let flags = vec![
                    false, true, false, false, true, true, true, true, false, true,
                ];
                let actual = analyze_folded(edges, roots.clone(), sizes, &dir, &|| false, flags)?
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected, "extra {extra:?} roots {roots:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn folded_overflow_depends_on_owner_reachability() -> Result<()> {
        let dir = std::env::temp_dir();
        for roots in [vec![], vec![0]] {
            let mut edges = Column::new(None, 10);
            let mut sizes = Column::new(None, 10);
            edges.push(MappedEdge {
                source: 0,
                target: 1,
                strength: EdgeStrength::Strong,
            })?;
            sizes.push(u64::MAX)?;
            sizes.push(1)?;
            let reached = !roots.is_empty();
            let rows = analyze_folded(edges, roots, sizes, &dir, &|| false, vec![false, true]);
            if reached {
                assert!(matches!(
                    rows,
                    Err(crate::SnapshotError::Analysis(AnalysisError::SizeOverflow(
                        _
                    )))
                ));
            } else {
                assert_eq!(rows?.collect::<Vec<_>>(), [(None, None); 2]);
            }
        }
        Ok(())
    }

    #[test]
    fn narrow_reference_indexes_halve_storage_preserving_all_ordinals() -> Result<()> {
        use super::super::write_indexes;
        use std::io::{BufWriter, Write};
        let dir = std::env::temp_dir();
        let mut column = Column::new(Some(&dir), 1);
        for (source, target) in [(0, 2), (0, 2), (1, UNKNOWN), (UNKNOWN, 2), (2, 2)] {
            column.push(MappedEdge {
                source,
                target,
                strength: EdgeStrength::Strong,
            })?;
        }
        let encode = |wide: bool, edges: &mut Column<MappedEdge>| -> Result<Vec<u8>> {
            let path = dir.join(format!("heap-width-{}-{wide}", std::process::id()));
            let mut file = BufWriter::new(std::fs::File::create_new(&path)?);
            if wide {
                write_indexes::<u64>(&mut file, edges, 4, &|| false)?;
            } else {
                write_indexes::<u32>(&mut file, edges, 4, &|| false)?;
            }
            file.flush()?;
            drop(file);
            let data = std::fs::read(&path)?;
            std::fs::remove_file(path)?;
            Ok(data)
        };
        let wide = encode(true, &mut column)?;
        let narrow = encode(false, &mut column)?;
        assert_eq!(wide.len(), 2 * narrow.len());
        for (a, b) in wide.chunks_exact(8).zip(narrow.chunks_exact(4)) {
            assert_eq!(&a[..4], b);
            assert_eq!(&a[4..], &[0; 4]);
        }
        Ok(())
    }
}
