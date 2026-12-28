//! Contract unique-predecessor forests, keeping one complete path to each
//! reachable join. Snapshot IDs and the reference indexes never change.
use super::*;
use std::collections::HashMap;

const DEAD: u32 = UNKNOWN - 1;

pub(crate) fn analyze_folded(
    mut edges: Column<MappedEdge>,
    roots: Vec<u32>,
    sizes: Column<u64>,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
    primitive: Vec<bool>,
) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>> {
    check(cancel)?;
    let n = sizes.len();
    if primitive.len() != n || n >= UNKNOWN as usize {
        return Err(invalid("invalid primitive array flags"));
    }
    drop(primitive);
    // UNKNOWN means a surviving node. DEAD starts as no incoming edge.
    // Repeated references from one owner and self-loops add no new path.
    let mut parent = vec![DEAD; n];
    for (i, &root) in roots.iter().enumerate() {
        poll(i, cancel)?;
        parent[root as usize] = UNKNOWN;
    }
    for (i, item) in edges.iter()?.enumerate() {
        poll(i, cancel)?;
        let e = item?;
        if e.strength != EdgeStrength::Strong
            || e.source == UNKNOWN
            || e.target == UNKNOWN
            || e.source == e.target
        {
            continue;
        }
        let p = &mut parent[e.target as usize];
        if *p == DEAD {
            *p = e.source;
        } else if *p != e.source {
            *p = UNKNOWN;
        }
    }
    if parent.iter().all(|&p| p == UNKNOWN) {
        drop(parent);
        return analyze(edges, roots, sizes, dir, cancel);
    }

    let mut index = vec![UNKNOWN; n];
    let mut graph = project::<true>(&mut edges, &parent, &mut index, &roots, dir, cancel)?;
    if graph.restore_paths(&mut parent, cancel)? {
        drop(graph);
        graph = project::<false>(&mut edges, &parent, &mut index, &roots, dir, cancel)?;
    }
    drop((edges, roots, graph.origins));
    let numbers = graph.order.numbers();
    for (i, &id) in index.iter().enumerate() {
        poll(i, cancel)?;
        if id == DEAD || numbers[id as usize] == 0 {
            parent[i] = DEAD;
        }
    }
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
    accumulate(parent, index, sizes, cancel)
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
fn resolve(parent: &[u32], index: &mut [u32], cancel: &dyn Fn() -> bool) -> Result<Vec<u32>> {
    let mut dense = Vec::new();
    for (i, &p) in parent.iter().enumerate() {
        poll(i, cancel)?;
        index[i] = match p {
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
            v = parent[v] as usize;
        }
        let id = index[v];
        if id != DEAD {
            v = i;
            while index[v] == DEAD {
                poll(steps, cancel)?;
                steps += 1;
                index[v] = id;
                v = parent[v] as usize;
            }
        }
    }
    Ok(dense)
}

fn project<const RECORD_ORIGINS: bool>(
    edges: &mut Column<MappedEdge>,
    parent: &[u32],
    index: &mut [u32],
    roots: &[u32],
    dir: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Projection> {
    let dense = resolve(parent, index, cancel)?;
    let roots = roots.iter().map(|&r| index[r as usize]).collect::<Vec<_>>();
    let mut compact = Column::new(Some(dir), 1 << 16);
    let mut origins = Column::new(Some(dir), 1 << 16);
    // Common class edges collapse to the same pair. Eviction can only
    // emit a duplicate, never lose an edge.
    let slots = dense.len().clamp(1, 1 << 21).next_power_of_two();
    let mut cache = vec![u64::MAX; slots];
    for (i, item) in edges.iter()?.enumerate() {
        poll(i, cancel)?;
        let e = item?;
        if e.strength != EdgeStrength::Strong
            || e.source == UNKNOWN
            || e.target == UNKNOWN
            || parent[e.target as usize] != UNKNOWN
        {
            continue;
        }
        let source = index[e.source as usize];
        let target = index[e.target as usize];
        if source == DEAD || source == target {
            continue;
        }
        let pair = (u64::from(source) << 32) | u64::from(target);
        let slot = (source.wrapping_mul(0x9e3779b9) ^ target) as usize & (slots - 1);
        if cache[slot] != pair {
            cache[slot] = pair;
            compact.push(MappedEdge {
                source,
                target,
                strength: EdgeStrength::Strong,
            })?;
            if RECORD_ORIGINS {
                origins.push(e.source)?;
            }
        }
    }
    drop(cache);
    let order = preorder(&mut compact, dense.len(), &roots, cancel)?;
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
    fn restore_paths(&mut self, parent: &mut [u32], cancel: &dyn Fn() -> bool) -> Result<bool> {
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
                while parent[v] != UNKNOWN {
                    poll(steps, cancel)?;
                    steps += 1;
                    changed = true;
                    v = std::mem::replace(&mut parent[v], UNKNOWN) as usize;
                }
            }
        }
        Ok(changed)
    }
}

// Reuse compact indices as narrow sums. Most vertices have small subtrees
// and few children; reserve wide entries only where needed.
fn accumulate(
    parent: Vec<u32>,
    mut sums: Vec<u32>,
    mut sizes: Column<u64>,
    cancel: &dyn Fn() -> bool,
) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>> {
    let n = parent.len();
    let mut children = vec![0u8; n];
    let mut extra = HashMap::<usize, u32>::new();
    let mut wide = HashMap::new();
    let mut total = 0u64;
    for (i, size) in sizes.iter()?.enumerate() {
        poll(i, cancel)?;
        let size = size?;
        if parent[i] == DEAD {
            continue;
        }
        total = total
            .checked_add(size)
            .ok_or(AnalysisError::SizeOverflow("retained size"))?;
        store(&mut sums, &mut wide, i, size);
        if parent[i] != UNKNOWN {
            let p = parent[i] as usize;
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
        if parent[i] == DEAD || children[i] != 0 {
            continue;
        }
        let mut v = i;
        while parent[v] != UNKNOWN {
            poll(steps, cancel)?;
            steps += 1;
            children[v] = 1;
            let p = parent[v] as usize;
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
    Ok(Box::new((0..n).map(move |i| match parent[i] {
        DEAD => (None, None),
        p => ((p != UNKNOWN).then_some(p), Some(value(&sums, &wide, i))),
    })))
}

fn value(sums: &[u32], wide: &HashMap<usize, u64>, i: usize) -> u64 {
    match sums[i] {
        u32::MAX => wide[&i],
        v => u64::from(v),
    }
}

fn store(sums: &mut [u32], wide: &mut HashMap<usize, u64>, i: usize, size: u64) {
    if size >= u64::from(u32::MAX) {
        sums[i] = u32::MAX;
        wide.insert(i, size);
    } else {
        sums[i] = size as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let actual = analyze_folded(
            edges,
            roots.to_vec(),
            shallow,
            &dir,
            &|| false,
            vec![false; sizes.len()],
        )?
        .collect::<Vec<_>>();
        assert_eq!(actual, expected);
        Ok(actual)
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
