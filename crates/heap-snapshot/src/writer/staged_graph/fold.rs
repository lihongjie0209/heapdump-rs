//! Contract unique-predecessor forests, keeping one complete path to each
//! reachable join. Snapshot IDs and the reference indexes never change.
use super::*;
use std::collections::HashMap;

mod links;
use links::Links;

const DEAD: u32 = UNKNOWN - 1;

pub(crate) fn analyze_folded(
    mut edges: Column<MappedEdge>,
    roots: Vec<u32>,
    sizes: Column<u64>,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>> {
    check(cancel)?;
    let mut stages = crate::writer::PhaseTimer::start();
    let n = sizes.len();
    if n >= UNKNOWN as usize {
        return Err(invalid("invalid dense graph size"));
    }
    // UNKNOWN means a surviving node. DEAD starts as no incoming edge.
    // Repeated references from one owner and self-loops add no new path.
    let mut parent = vec![DEAD; n];
    for (i, &root) in roots.iter().enumerate() {
        poll(i, cancel)?;
        parent[root as usize] = UNKNOWN;
    }
    crate::writer::scan_mapped(&mut edges, cancel, |_, e| {
        if e.strength != EdgeStrength::Strong
            || e.source == UNKNOWN
            || e.target == UNKNOWN
            || e.source == e.target
        {
            return Ok(());
        }
        let p = &mut parent[e.target as usize];
        if *p == DEAD {
            *p = e.source;
        } else if *p != e.source {
            *p = UNKNOWN;
        }
        Ok(())
    })?;
    if parent.iter().all(|&p| p == UNKNOWN) {
        drop(parent);
        return analyze(edges, roots, sizes, dir, cancel);
    }

    stages.mark("classify");
    let mut parent = Links::pack(parent, cancel)?;
    stages.mark("pack");
    let mut index = vec![UNKNOWN; n];
    let mut graph = project::<true>(&mut edges, &parent, &mut index, &roots, dir, cancel)?;
    stages.mark("project");
    if graph.restore_paths(&mut parent, cancel)? {
        drop(graph);
        graph = project::<false>(&mut edges, &parent, &mut index, &roots, dir, cancel)?;
    }
    stages.mark("restore-project");
    drop((edges, roots, graph.origins));
    let numbers = graph.order.numbers();
    for (i, id) in index.iter_mut().enumerate() {
        poll(i, cancel)?;
        *id = if *id == DEAD || numbers[*id as usize] == 0 {
            DEAD
        } else {
            parent.get(i)
        };
    }
    drop(parent);
    let mut parent = index;
    // LT supplies only the core parents. Accumulate sizes once over the
    // reconstructed dominator forest, including the virtual root.
    let zero = (0..graph.dense.len()).map(|_| Ok(0));
    let rows = finish(graph.edges, graph.roots, zero, dir, cancel, graph.order)?;
    for (i, (p, _)) in rows.enumerate() {
        poll(i, cancel)?;
        if let Some(p) = p {
            parent[graph.dense[i] as usize] = graph.dense[p as usize];
        }
    }
    drop(graph.dense);
    stages.mark("lt-restore");
    let links = Links::pack(parent, cancel)?;
    stages.mark("repack");
    let result = accumulate(links, sizes, cancel);
    stages.mark("accumulate");
    result
}

#[inline]
fn poll(i: usize, cancel: &dyn Fn() -> bool) -> Result<()> {
    if i.is_multiple_of(BUILD_STEP) {
        check(cancel)?;
    }
    Ok(())
}

struct Projection {
    edges: Column<MappedEdge>,
    origins: Column<u32>,
    roots: Vec<u32>,
    dense: Vec<u32>,
    order: Preorder,
}

// Each chain either ends at a core node, lacks any owner, or enters a
// rootless cycle. Mark the walk DEAD while visiting, then compress the
// successful walks in a second pass. No recursion or per-path stack.
fn resolve(parent: &Links, index: &mut [u32], cancel: &dyn Fn() -> bool) -> Result<Vec<u32>> {
    let mut dense = Vec::new();
    for (i, item) in index.iter_mut().enumerate() {
        poll(i, cancel)?;
        *item = match parent.get(i) {
            DEAD => DEAD,
            UNKNOWN => {
                dense.push(i as u32);
                (dense.len() - 1) as u32
            }
            _ => UNKNOWN,
        };
    }
    let mut steps = 0;
    for i in 0..parent.len() {
        poll(i, cancel)?;
        if index[i] != UNKNOWN {
            continue;
        }
        let mut v = i;
        while index[v] == UNKNOWN {
            poll(steps, cancel)?;
            steps += 1;
            index[v] = DEAD;
            v = parent.get(v) as usize;
        }
        let id = index[v];
        if id != DEAD {
            v = i;
            while index[v] == DEAD {
                poll(steps, cancel)?;
                steps += 1;
                index[v] = id;
                v = parent.get(v) as usize;
            }
        }
    }
    Ok(dense)
}

fn project<const RECORD_ORIGINS: bool>(
    edges: &mut Column<MappedEdge>,
    parent: &Links,
    index: &mut [u32],
    roots: &[u32],
    dir: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Projection> {
    let dense = resolve(parent, index, cancel)?;
    let roots = roots.iter().map(|&r| index[r as usize]).collect::<Vec<_>>();
    let mut compact = crate::writer::mapped_column(Some(dir), 1 << 16, dense.len());
    let mut origins = Column::new(Some(dir), 1 << 16);
    // Projection emits at most one edge per input. The staged path is
    // bounded by u32::MAX input edges, including all parallel references.
    if edges.len() > u32::MAX as usize {
        return Err(invalid("narrow CSR edge overflow"));
    }
    let mut degrees = vec![0u32; dense.len() + 1];
    // Common class edges collapse to the same pair. Eviction can only
    // emit a duplicate, never lose an edge.
    let slots = dense.len().clamp(1, 1 << 21).next_power_of_two();
    let mut cache = vec![u64::MAX; slots];
    crate::writer::scan_mapped(edges, cancel, |_, e| {
        if e.strength != EdgeStrength::Strong
            || e.source == UNKNOWN
            || e.target == UNKNOWN
            || !parent.core(e.target as usize)
        {
            return Ok(());
        }
        let source = index[e.source as usize];
        let target = index[e.target as usize];
        if source == DEAD || source == target {
            return Ok(());
        }
        let pair = (u64::from(source) << 32) | u64::from(target);
        let slot = (source.wrapping_mul(0x9e3779b9) ^ target) as usize & (slots - 1);
        if cache[slot] != pair {
            cache[slot] = pair;
            degrees[source as usize + 1] += 1;
            compact.push(MappedEdge {
                source,
                target,
                strength: EdgeStrength::Strong,
            })?;
            if RECORD_ORIGINS {
                origins.push(e.source)?;
            }
        }
        Ok(())
    })?;
    drop(cache);
    // Count only emitted pairs, after filtering and cache deduplication.
    // This avoids decompressing the projected graph just to count it.
    let (offsets, targets) = fill_csr(
        &mut compact,
        degrees,
        |e| Some((e.source, e.target)),
        cancel,
    )?;
    let order = Preorder::traverse(&offsets, &targets, &roots, cancel).map_err(analysis_error)?;
    Ok(Projection {
        edges: compact,
        origins,
        roots,
        dense,
        order,
    })
}

impl Projection {
    // A reachable non-root has a predecessor earlier in DFS. Restore one
    // such edge's entire original chain. Induction on DFS number gives
    // every core vertex (and every restored vertex) a root path avoiding
    // ALL remaining folds. Thus none of them can dominate a survivor.
    // Projected paths expand to original walks with the same survivors,
    // so LT on the second projection gives their exact original idoms.
    fn restore_paths(&mut self, parent: &mut Links, cancel: &dyn Fn() -> bool) -> Result<bool> {
        let mut kept = vec![false; self.dense.len()];
        for (i, &r) in self.roots.iter().enumerate() {
            poll(i, cancel)?;
            kept[r as usize] = true;
        }
        let numbers = self.order.numbers();
        let mut changed = false;
        let mut steps = 0;
        for (i, (e, origin)) in self.edges.iter()?.zip(self.origins.iter()?).enumerate() {
            poll(i, cancel)?;
            let e = e?;
            let mut v = origin? as usize;
            let target = e.target as usize;
            let source = numbers[e.source as usize];
            if !kept[target] && source != 0 && source < numbers[target] {
                kept[target] = true;
                while !parent.core(v) {
                    poll(steps, cancel)?;
                    steps += 1;
                    changed = true;
                    let next = parent.get(v);
                    parent.promote(v);
                    v = next as usize;
                }
            }
        }
        Ok(changed)
    }
}

// Retained sizes are usually small and aligned. Reserve a full-width
// exception only when a value cannot be represented exactly.
fn accumulate(
    parent: Links,
    mut sizes: Column<u64>,
    cancel: &dyn Fn() -> bool,
) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>> {
    let n = parent.len();
    let mut sums = vec![0u16; n];
    let mut children = vec![0u8; n];
    let mut extra = HashMap::<usize, u32>::new();
    let mut wide = HashMap::new();
    let mut total = 0u64;
    for (i, size) in sizes.iter()?.enumerate() {
        poll(i, cancel)?;
        let size = size?;
        let link = parent.get(i);
        if link == DEAD {
            continue;
        }
        total = total
            .checked_add(size)
            .ok_or(AnalysisError::SizeOverflow("retained size"))?;
        store(&mut sums, &mut wide, i, size);
        if link != UNKNOWN {
            let p = link as usize;
            if children[p] == u8::MAX {
                *extra.entry(p).or_default() += 1;
            } else {
                children[p] += 1;
            }
        }
    }
    drop(sizes);
    // Start only at leaves, walking upward when the last child finishes.
    // A processed node gets a nonzero count to skip it on the outer scan.
    let mut steps = 0;
    for i in 0..n {
        poll(i, cancel)?;
        if parent.get(i) == DEAD || children[i] != 0 {
            continue;
        }
        let mut v = i;
        while !parent.core(v) {
            poll(steps, cancel)?;
            steps += 1;
            children[v] = 1;
            let p = parent.get(v) as usize;
            // Every subtree is bounded by the checked reachable total.
            let sum = value(&sums, &wide, p) + value(&sums, &wide, v);
            store(&mut sums, &mut wide, p, sum);
            if children[p] == u8::MAX
                && let Some(k) = extra.get_mut(&p)
                && *k != 0
            {
                *k -= 1;
                break;
            }
            children[p] -= 1;
            if children[p] != 0 {
                break;
            }
            v = p;
        }
    }
    Ok(Box::new((0..n).map(move |i| match parent.get(i) {
        DEAD => (None, None),
        p => ((p != UNKNOWN).then_some(p), Some(value(&sums, &wide, i))),
    })))
}

fn value(sums: &[u16], wide: &HashMap<usize, u64>, i: usize) -> u64 {
    match sums[i] {
        u16::MAX => wide[&i],
        v if v < 32768 => u64::from(v),
        v => 32768 + u64::from(v - 32768) * 8,
    }
}
fn store(sums: &mut [u16], wide: &mut HashMap<usize, u64>, i: usize, size: u64) {
    sums[i] = if size < 32768 {
        size as u16
    } else if size.is_multiple_of(8) && size < 32768 + 32767 * 8 {
        32768 + ((size - 32768) / 8) as u16
    } else {
        wide.insert(i, size);
        u16::MAX
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_size_code_boundaries() {
        let mut wide = HashMap::new();
        let mut sums = [0];
        for size in [0, 32767, 32768, 32769, 294896, 294904, u64::MAX] {
            store(&mut sums, &mut wide, 0, size);
            assert_eq!(value(&sums, &wide, 0), size);
            assert_eq!(
                sums[0] == u16::MAX,
                matches!(size, 32769 | 294904 | u64::MAX)
            );
        }
    }
    fn compare(sizes: &[u64], roots: &[u32], pairs: &[(u32, u32)]) -> Result<Vec<AnalysisRow>> {
        let dir = std::env::temp_dir();
        let input = || -> Result<_> {
            let mut edges = Column::new(None, pairs.len());
            let mut shallow = Column::new(None, sizes.len());
            for &(source, target) in pairs {
                edges.push(MappedEdge {
                    source,
                    target,
                    strength: EdgeStrength::Strong,
                })?;
            }
            for &size in sizes {
                shallow.push(size)?;
            }
            Ok((edges, shallow))
        };
        let (edges, shallow) = input()?;
        let expected =
            analyze(edges, roots.to_vec(), shallow, &dir, &|| false)?.collect::<Vec<_>>();
        let (edges, shallow) = input()?;
        let actual =
            analyze_folded(edges, roots.to_vec(), shallow, &dir, &|| false)?.collect::<Vec<_>>();
        assert_eq!(actual, expected);
        Ok(actual)
    }

    #[test]
    fn projected_counts_match_spilled_edges_after_filtering_and_deduplication() -> Result<()> {
        let dir = std::env::temp_dir();
        let n = (1 << 16) + 11;
        let mut edges = crate::writer::mapped_column(Some(&dir), 0, n);
        for target in 1..n as u32 {
            for (source, strength) in [
                (0, EdgeStrength::Strong),
                (0, EdgeStrength::Strong),
                (target, EdgeStrength::Strong),
                (1, EdgeStrength::Weak),
                (UNKNOWN, EdgeStrength::Strong),
            ] {
                edges.push(MappedEdge {
                    source,
                    target,
                    strength,
                })?;
            }
        }
        let parent = Links::pack(vec![UNKNOWN; n], &|| false)?;
        let mut index = vec![UNKNOWN; n];
        let projection = project::<true>(&mut edges, &parent, &mut index, &[0], &dir, &|| false)?;
        assert!(projection.edges.is_spilled());
        assert_eq!(projection.edges.len(), n - 1);
        assert_eq!(projection.origins.len(), n - 1);
        assert!(projection.order.numbers().iter().all(|&number| number != 0));
        Ok(())
    }

    #[test]
    fn join_dominator_inside_folded_chain_and_rootless_cycle() -> Result<()> {
        // Both paths into 5 share 2. The cycle via 6 cannot bypass it.
        // The unreachable cycle 7 <-> 8 exits to 5 as well.
        let mut pairs = [
            (0, 1),
            (1, 2),
            (2, 3),
            (2, 4),
            (3, 5),
            (4, 5),
            (5, 6),
            (6, 5),
            (7, 8),
            (8, 7),
            (8, 5),
            (7, 9),
            (3, 3),
            (3, 5),
        ];
        let mut sizes = [1; 10];
        sizes[9] = u64::MAX;
        for _ in 0..2 {
            let rows = compare(&sizes, &[0], &pairs)?;
            assert_eq!(rows[5], (Some(2), Some(2)));
            assert_eq!(rows[9], (None, None));
            compare(&sizes, &[0, 6, 6], &pairs)?;
            pairs.reverse();
        }
        Ok(())
    }

    #[test]
    fn reverse_chain_and_wide_star() -> Result<()> {
        let n = 32_768;
        let mut sizes = vec![1; n as usize];
        sizes[0] = u64::from(u32::MAX);
        let chain = (1..n).map(|i| (i, i - 1)).collect::<Vec<_>>();
        let rows = compare(&sizes, &[n - 1], &chain)?;
        assert_eq!(rows[0], (Some(1), Some(u64::from(u32::MAX))));
        let star = (1..n).map(|i| (n - 1, i - 1)).collect::<Vec<_>>();
        compare(&sizes, &[n - 1], &star)?;
        Ok(())
    }
}
