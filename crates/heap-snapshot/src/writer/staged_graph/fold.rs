//! Contract P -> array -> class only when the array cannot dominate the class.
//! The snapshot and reference indexes always retain the original dense IDs.
use super::*;

pub(crate) fn analyze_folded(
    mut edges: Column<MappedEdge>,
    roots: Vec<u32>,
    mut sizes: Column<u64>,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
    primitive: Vec<bool>,
) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>> {
    check(cancel)?;
    let n = sizes.len();
    if primitive.len() != n || n >= UNKNOWN as usize {
        return Err(invalid("invalid primitive array flags"));
    }
    if !primitive.contains(&true) {
        return analyze(edges, roots, sizes, dir, cancel);
    }

    // A folded slot holds its owner's original dense ID. All other slots
    // receive compact IDs. Never contract adjacent candidates.
    let mut index = vec![UNKNOWN; n];
    let mut class_bit = vec![0u8; n];
    let mut classes = Vec::new();
    let mut folded = primitive.clone();
    for (i, &root) in roots.iter().enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        folded[root as usize] = false;
    }
    for (i, item) in edges.iter()?.enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        let edge = item?;
        if !strong(edge) {
            continue;
        }
        let a = edge.source as usize;
        let b = edge.target as usize;
        if primitive[b] {
            if primitive[a] || (index[b] != UNKNOWN && index[b] != edge.source) {
                folded[b] = false;
            }
            index[b] = edge.source;
        }
        if folded[a] {
            if primitive[b] || class_bit[a] != 0 {
                folded[a] = false;
                continue;
            }
            // The parser emits at most one class edge and eight distinct
            // primitive classes. Keep unexpected shapes in the full graph.
            let slot = classes
                .iter()
                .position(|&c| c == b)
                .unwrap_or(classes.len());
            if slot == 8 {
                folded[a] = false;
                continue;
            }
            if slot == classes.len() {
                classes.push(b);
            }
            class_bit[a] = 1 << slot;
        }
    }
    drop(primitive);
    for (i, flag) in folded.iter_mut().enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        *flag &= index[i] != UNKNOWN;
    }
    if !folded.contains(&true) {
        drop((folded, index, class_bit));
        return analyze(edges, roots, sizes, dir, cancel);
    }

    let mut plan = Plan {
        index,
        folded,
        classes,
        class_bit,
    };
    let mut graph = plan.project(&mut edges, &roots, dir, cancel)?;
    if plan.keep_witnesses(graph.order.numbers(), &roots, cancel)? {
        drop(graph);
        graph = plan.project(&mut edges, &roots, dir, cancel)?;
    }
    drop(edges);
    let Plan {
        mut index, folded, ..
    } = plan;
    drop(plan.class_bit);
    let numbers = graph.order.numbers();
    let mut sums = vec![0u64; numbers.len()];
    for (i, size) in sizes.iter()?.enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        let size = size?;
        let id = if folded[i] {
            index[index[i] as usize]
        } else {
            index[i]
        } as usize;
        if numbers[id] != 0 {
            sums[id] = sums[id]
                .checked_add(size)
                .ok_or(AnalysisError::SizeOverflow("retained size"))?;
        }
    }
    let mut compact_sizes = Column::new(Some(dir), 0);
    for (i, size) in sums.into_iter().enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        compact_sizes.push(size)?;
    }

    let rows = finish(
        graph.edges,
        graph.roots,
        compact_sizes,
        dir,
        cancel,
        graph.order,
    )?;
    // Compact IDs are no longer needed. Reuse their slots for original
    // parent IDs. The graph size check reserves two sentinel values.
    const UNREACHABLE: u32 = UNKNOWN - 1;
    let mut retained = Vec::with_capacity(rows.len());
    for (i, (parent, sum)) in rows.enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        index[graph.dense[i] as usize] = if sum.is_none() {
            UNREACHABLE
        } else {
            parent.map_or(UNKNOWN, |p| graph.dense[p as usize])
        };
        retained.push(sum.unwrap_or_default());
    }
    drop(graph.dense);

    // The caller requires an infallible iterator. Finish scratch I/O first.
    // Most primitive arrays fit a u16 size; only exceptions need a wide slot.
    let mut leaves = Vec::with_capacity(n - retained.len());
    let mut wide = Vec::new();
    for (i, size) in sizes.iter()?.enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        let size = size?;
        if folded[i] && index[index[i] as usize] != UNREACHABLE {
            if size >= u64::from(u16::MAX) {
                leaves.push(u16::MAX);
                wide.push(size);
            } else {
                leaves.push(size as u16);
            }
        }
    }
    let mut leaves = leaves.into_iter();
    let mut wide = wide.into_iter();
    let mut retained = retained.into_iter();
    Ok(Box::new((0..n).map(move |i| {
        let parent = index[i];
        if folded[i] {
            if index[parent as usize] == UNREACHABLE {
                return (None, None);
            }
            let size = match leaves.next() {
                Some(u16::MAX) => wide.next(),
                other => other.map(u64::from),
            };
            (Some(parent), size)
        } else {
            let sum = retained.next();
            match parent {
                UNREACHABLE => (None, None),
                UNKNOWN => (None, sum),
                id => (Some(id), sum),
            }
        }
    })))
}

fn strong(edge: MappedEdge) -> bool {
    edge.strength == EdgeStrength::Strong && edge.source != UNKNOWN && edge.target != UNKNOWN
}

struct Plan {
    index: Vec<u32>,
    folded: Vec<bool>,
    classes: Vec<usize>,
    class_bit: Vec<u8>,
}

struct Projection {
    edges: Column<MappedEdge>,
    roots: Vec<u32>,
    dense: Vec<u32>,
    order: Preorder,
}

impl Plan {
    fn project(
        &mut self,
        edges: &mut Column<MappedEdge>,
        roots: &[u32],
        dir: &Path,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Projection> {
        let mut dense = Vec::new();
        for (i, &flag) in self.folded.iter().enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            if !flag {
                self.index[i] = dense.len() as u32;
                dense.push(i as u32);
            }
        }
        let roots: Vec<_> = roots.iter().map(|&r| self.index[r as usize]).collect();
        let mut compact = Column::new(Some(dir), 1 << 16);
        let mut seen = vec![0u8; dense.len()];
        for (i, item) in edges.iter()?.enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            let edge = item?;
            if !strong(edge) || self.folded[edge.target as usize] {
                continue;
            }
            let a = edge.source as usize;
            let mut source = self.index[a];
            if self.folded[a] {
                source = self.index[source as usize];
                let mask = &mut seen[source as usize];
                if *mask & self.class_bit[a] != 0 {
                    continue;
                }
                *mask |= self.class_bit[a];
            }
            compact.push(MappedEdge {
                source,
                target: self.index[edge.target as usize],
                strength: EdgeStrength::Strong,
            })?;
        }
        drop(seen);
        let order = preorder(&mut compact, dense.len(), &roots, cancel)?;
        Ok(Projection {
            edges: compact,
            roots,
            dense,
            order,
        })
    }

    // Every reachable non-root class has a DFS tree predecessor with a
    // smaller number. Such predecessors have paths avoiding the class.
    // If two distinct folded arrays have such owners, neither can dominate
    // the class. With just one candidate, keep it uncontracted. All other
    // folds have a bypass, so no removed node can dominate a surviving one.
    fn keep_witnesses(
        &mut self,
        numbers: &[u32],
        roots: &[u32],
        cancel: &dyn Fn() -> bool,
    ) -> Result<bool> {
        let mut first = [None; 8];
        let mut multiple = [false; 8];
        for (i, &flag) in self.folded.iter().enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            if !flag || self.class_bit[i] == 0 {
                continue;
            }
            let slot = self.class_bit[i].trailing_zeros() as usize;
            let owner = self.index[i] as usize;
            let source = numbers[self.index[owner] as usize];
            let target = numbers[self.index[self.classes[slot]] as usize];
            if source != 0 && source < target {
                multiple[slot] = first[slot].replace(i).is_some();
            }
        }
        let mut changed = false;
        for (slot, (leaf, many)) in first.into_iter().zip(multiple).enumerate() {
            if let Some(i) = leaf
                && !many
                && !roots.contains(&(self.classes[slot] as u32))
            {
                self.folded[i] = false;
                changed = true;
            }
        }
        Ok(changed)
    }
}
