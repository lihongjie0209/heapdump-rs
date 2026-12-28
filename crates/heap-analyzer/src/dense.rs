//! Analysis over caller-owned policy-filtered CSR indexes.
use crate::{AnalysisError, Control, GraphAccess, dominators};
use heap_model::compact::{DenseAnalysis, DenseGraph, DenseRootPath};
use std::collections::VecDeque;

struct View<'a> {
    graph: &'a DenseGraph,
    roots: Vec<bool>,
}
impl GraphAccess for View<'_> {
    fn len(&self) -> usize {
        self.graph.shallow_sizes.len()
    }
    fn root(&self, node: usize) -> bool {
        self.roots[node]
    }
    fn degree(&self, node: usize, incoming: bool) -> usize {
        if node == self.len() {
            return self.graph.roots.len();
        }
        let offsets = if incoming {
            &self.graph.in_offsets
        } else {
            &self.graph.out_offsets
        };
        (offsets[node + 1] - offsets[node]) as usize
    }
    fn edge(&self, node: usize, position: usize, incoming: bool) -> usize {
        if node == self.len() {
            return self.graph.roots[position] as usize;
        }
        let (offsets, edges) = if incoming {
            (&self.graph.in_offsets, &self.graph.in_sources)
        } else {
            (&self.graph.out_offsets, &self.graph.out_targets)
        };
        edges[offsets[node] as usize + position] as usize
    }
}
fn validate<'a>(
    graph: &'a DenseGraph,
    control: &mut Control<'_>,
) -> Result<View<'a>, AnalysisError> {
    if graph.shallow_sizes.len() != graph.addresses.len() {
        return Err(AnalysisError::InvalidGraph(
            "object count or shallow-size length".into(),
        ));
    }
    validate_columns(graph, control)
}
fn validate_columns<'a>(
    graph: &'a DenseGraph,
    control: &mut Control<'_>,
) -> Result<View<'a>, AnalysisError> {
    let n = graph.shallow_sizes.len();
    let bad = |message: &str| AnalysisError::InvalidGraph(message.into());
    if n > u32::MAX as usize || graph.out_targets.len() != graph.in_sources.len() {
        return Err(bad("object count or shallow-size length"));
    }
    for (offsets, edges) in [
        (&graph.out_offsets, &graph.out_targets),
        (&graph.in_offsets, &graph.in_sources),
    ] {
        if offsets.len() != n + 1
            || offsets.first() != Some(&0)
            || offsets.last().copied() != Some(edges.len() as u64)
        {
            return Err(bad("CSR length or endpoint"));
        }
        for pair in offsets.windows(2) {
            control.tick()?;
            if pair[0] > pair[1] || pair[1] > edges.len() as u64 {
                return Err(bad("CSR offsets not monotonic or outside body"));
            }
        }
        for &edge in edges {
            control.tick()?;
            if edge as usize >= n {
                return Err(bad("edge vertex outside graph"));
            }
        }
    }
    let mut roots = vec![false; n];
    for &root in &graph.roots {
        control.tick()?;
        if root as usize >= n {
            return Err(bad("root outside graph"));
        }
        roots[root as usize] = true;
    }
    control.finish()?;
    Ok(View { graph, roots })
}
/// Analyze dense indexes directly, without copying CSR edges or creating identity maps.
/// The caller supplies matching inbound/outbound indexes and filters reference policy.
pub fn analyze_dense(
    graph: &DenseGraph,
    cancelled: &dyn Fn() -> bool,
) -> Result<DenseAnalysis, AnalysisError> {
    let mut control = Control::new(cancelled)?;
    let view = validate(graph, &mut control)?;
    let rows = compute(view, &mut control)?;
    let n = graph.addresses.len();
    let mut result = DenseAnalysis {
        immediate_dominators: Vec::with_capacity(n),
        retained_sizes: Vec::with_capacity(n),
        reachable: Vec::with_capacity(n),
        warnings: vec![],
    };
    for (parent, retained) in rows {
        control.tick()?;
        result.immediate_dominators.push(parent);
        result.reachable.push(retained.is_some());
        result.retained_sizes.push(retained);
    }
    control.finish()?;
    Ok(result)
}

/// Dense ID and retained bytes, in vertex order. An unreachable vertex has
/// no retained value, while a reachable zero-size object has Some(0).
pub type AnalysisRow = (Option<u32>, Option<u64>);

/// Analyze import columns after the writer releases the address dictionary.
/// The caller checks cancellation while draining the returned rows.
pub fn import_rows(
    graph: DenseGraph,
    cancelled: &dyn Fn() -> bool,
) -> Result<impl ExactSizeIterator<Item = AnalysisRow>, AnalysisError> {
    let mut control = Control::new(cancelled)?;
    let view = validate_columns(&graph, &mut control)?;
    compute(view, &mut control)
}

fn compute(
    view: View<'_>,
    control: &mut Control<'_>,
) -> Result<impl ExactSizeIterator<Item = AnalysisRow> + use<>, AnalysisError> {
    let tree = dominators(&view, control)?;
    let mut sums = vec![0u64; tree.vertex.len()];
    for (number, &vertex) in tree.vertex.iter().enumerate().skip(2) {
        control.tick()?;
        sums[number] = view.graph.shallow_sizes[vertex as usize];
    }
    for number in (2..tree.vertex.len()).rev() {
        control.tick()?;
        let parent = tree.idom[number] as usize;
        sums[parent] = sums[parent]
            .checked_add(sums[number])
            .ok_or(AnalysisError::SizeOverflow("retained size"))?;
    }
    control.finish()?;
    Ok(tree.number.into_iter().take(view.len()).map(move |number| {
        if number == 0 {
            return (None, None);
        }
        let parent = tree.idom[number as usize] as usize;
        (
            (parent > 1).then(|| tree.vertex[parent]),
            Some(sums[number as usize]),
        )
    }))
}
fn outcome(status: &str, visited: usize) -> DenseRootPath {
    DenseRootPath {
        status: status.into(),
        truncated: !matches!(status, "found" | "unreachable"),
        reason: if matches!(status, "found" | "unreachable") {
            None
        } else {
            Some(status.into())
        },
        nodes: vec![],
        visited_count: visited,
    }
}
/// Reverse BFS with edge-depth and visited-object budgets (the target counts).
/// Cancellation returns a partial `cancelled` result; only exhaustive search proves unreachable.
pub fn shortest_dense_root_path(
    graph: &DenseGraph,
    target: u32,
    max_depth: usize,
    max_visited: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<DenseRootPath, AnalysisError> {
    if cancelled() {
        return Ok(outcome("cancelled", 0));
    }
    let mut control = match Control::new(cancelled) {
        Ok(control) => control,
        Err(AnalysisError::Cancelled) => return Ok(outcome("cancelled", 0)),
        Err(error) => return Err(error),
    };
    let view = match validate(graph, &mut control) {
        Err(AnalysisError::Cancelled) => return Ok(outcome("cancelled", 0)),
        other => other?,
    };
    let n = graph.addresses.len();
    if target as usize >= n {
        return Err(AnalysisError::ObjectNotFound(target as u64));
    }
    if max_visited == 0 {
        return Ok(outcome("visit_limit", 0));
    }
    let mut seen = vec![false; n];
    let mut next = vec![u32::MAX; n];
    seen[target as usize] = true;
    let mut queue = VecDeque::from([(target, 0usize)]);
    let mut visited = 1;
    let mut boundary = Vec::new();
    while let Some((node, depth)) = queue.pop_front() {
        if cancelled() {
            return Ok(outcome("cancelled", visited));
        }
        if view.root(node as usize) {
            let mut result = outcome("found", visited);
            let mut current = node;
            result.nodes.push(current);
            while current != target {
                current = next[current as usize];
                result.nodes.push(current);
            }
            return Ok(result);
        }
        if depth == max_depth {
            boundary.push(node);
            continue;
        }
        for position in 0..view.degree(node as usize, true) {
            if let Err(AnalysisError::Cancelled) = control.tick() {
                return Ok(outcome("cancelled", visited));
            }
            let parent = view.edge(node as usize, position, true);
            if seen[parent] {
                continue;
            }
            if visited == max_visited {
                return Ok(outcome("visit_limit", visited));
            }
            seen[parent] = true;
            next[parent] = node;
            visited += 1;
            if view.root(parent) {
                let mut result = outcome("found", visited);
                let mut current = parent as u32;
                result.nodes.push(current);
                while current != target {
                    if cancelled() {
                        return Ok(outcome("cancelled", visited));
                    }
                    current = next[current as usize];
                    result.nodes.push(current);
                }
                return Ok(result);
            }
            queue.push_back((parent as u32, depth + 1));
        }
    }
    for node in boundary {
        for position in 0..view.degree(node as usize, true) {
            if let Err(AnalysisError::Cancelled) = control.tick() {
                return Ok(outcome("cancelled", visited));
            }
            if !seen[view.edge(node as usize, position, true)] {
                return Ok(outcome("depth_limit", visited));
            }
        }
    }
    Ok(outcome(
        if cancelled() {
            "cancelled"
        } else {
            "unreachable"
        },
        visited,
    ))
}
