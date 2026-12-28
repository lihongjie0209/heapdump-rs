//! Independent heap graph analysis with iterative algorithms and explicit query budgets.
//!
//! Histograms cover all objects. Dominators and retained sizes cover only objects
//! reachable from valid GC roots under the selected reference policy. Missing
//! retained-size entries for unreachable objects do not represent a zero size.
#![deny(missing_docs)]

use std::collections::{BTreeMap, HashMap, VecDeque};

use heap_model::{AnalysisOptions, AnalysisResult, HistogramRow, RootPathResult, Snapshot};
use thiserror::Error;

/// Compact dense graph analysis without object materialization.
pub mod dense;
/// Staged CSR traversal and reverse-order dominator input for native imports.
pub mod streaming;

pub use dense::{analyze_dense, shortest_dense_root_path};

/// A failure to construct or analyze the supplied graph.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AnalysisError {
    /// A temporary import column could not be read.
    #[error("analysis scratch read: {0}")]
    Scratch(String),
    /// The caller requested cooperative cancellation.
    #[error("analysis cancelled")]
    Cancelled,
    /// The compact graph violates its structural contract.
    #[error("invalid dense graph: {0}")]
    InvalidGraph(String),
    /// An object's map key differs from its declared identity.
    #[error("object map key {key} differs from object id {object_id}")]
    InconsistentObjectId {
        /// The key used by the snapshot object map.
        key: u64,
        /// The identity declared by the object metadata.
        object_id: u64,
    },
    /// The requested object does not exist in this snapshot.
    #[error("object {0} does not exist in this snapshot")]
    ObjectNotFound(u64),
    /// Adding shallow sizes would exceed the supported unsigned byte count.
    #[error("byte count overflow while computing {0}")]
    SizeOverflow(&'static str),
}

/// Compute histograms, reachability, immediate dominators and retained sizes.
pub fn analyze(
    snapshot: &Snapshot,
    options: &AnalysisOptions,
) -> Result<AnalysisResult, AnalysisError> {
    analyze_with_control(snapshot, options, &|| false)
}

/// Compute the result, returning [`AnalysisError::Cancelled`] when requested.
pub fn analyze_with_control(
    snapshot: &Snapshot,
    options: &AnalysisOptions,
    cancelled: &dyn Fn() -> bool,
) -> Result<AnalysisResult, AnalysisError> {
    let mut control = Control::new(cancelled)?;
    let mut warnings = snapshot.warnings.clone();
    let histogram = histogram(snapshot, &mut control, &mut warnings)?;
    let graph = Graph::build(snapshot, options, &mut control, &mut warnings)?;
    let tree = dominators(&graph, &mut control)?;
    let mut retained = vec![0_u64; tree.vertex.len()];
    for (number, &vertex) in tree.vertex.iter().enumerate().skip(2) {
        control.tick()?;
        retained[number] = snapshot.objects[&graph.ids[vertex as usize]].shallow_size;
    }
    // A dominator precedes its child in DFS order, allowing nonrecursive accumulation.
    for number in (2..tree.vertex.len()).rev() {
        control.tick()?;
        let parent = tree.idom[number] as usize;
        retained[parent] = retained[parent]
            .checked_add(retained[number])
            .ok_or(AnalysisError::SizeOverflow("retained size"))?;
    }
    let mut reachable = Vec::with_capacity(tree.vertex.len().saturating_sub(2));
    let mut immediate_dominators = BTreeMap::new();
    let mut retained_sizes = BTreeMap::new();
    for (vertex, &id) in graph.ids.iter().enumerate() {
        control.tick()?;
        let number = tree.number[vertex] as usize;
        if number == 0 {
            continue;
        }
        reachable.push(id);
        let parent = tree.idom[number] as usize;
        let parent_id = (parent > 1).then(|| graph.ids[tree.vertex[parent] as usize]);
        immediate_dominators.insert(id, parent_id);
        retained_sizes.insert(id, retained[number]);
    }
    control.finish()?;
    Ok(AnalysisResult {
        histogram,
        reachable,
        immediate_dominators,
        retained_sizes,
        warnings,
    })
}

/// Find one shortest root-to-object path under the selected reference policy.
///
/// Depth is measured in edges; the starting object counts toward `max_visited`.
/// A root object has a zero-edge path. Budget exhaustion is never proof of
/// unreachability. For duplicate root reasons the first in input order is returned.
pub fn shortest_root_path(
    snapshot: &Snapshot,
    options: &AnalysisOptions,
    object_id: u64,
    max_depth: usize,
    max_visited: usize,
) -> Result<RootPathResult, AnalysisError> {
    shortest_root_path_with_control(
        snapshot,
        options,
        object_id,
        max_depth,
        max_visited,
        &|| false,
    )
}

/// Find a path with cancellation. Cancellation is an explicit partial query outcome.
pub fn shortest_root_path_with_control(
    snapshot: &Snapshot,
    options: &AnalysisOptions,
    object_id: u64,
    max_depth: usize,
    max_visited: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<RootPathResult, AnalysisError> {
    let object = snapshot
        .objects
        .get(&object_id)
        .ok_or(AnalysisError::ObjectNotFound(object_id))?;
    if object.id != object_id {
        return Err(AnalysisError::InconsistentObjectId {
            key: object_id,
            object_id: object.id,
        });
    }
    let mut visited_count = 0;
    match search_path(
        snapshot,
        options,
        object_id,
        (max_depth, max_visited),
        cancelled,
        &mut visited_count,
    ) {
        Err(AnalysisError::Cancelled) => Ok(path_outcome("cancelled", visited_count)),
        result => result,
    }
}

fn histogram(
    snapshot: &Snapshot,
    control: &mut Control<'_>,
    warnings: &mut Vec<String>,
) -> Result<Vec<HistogramRow>, AnalysisError> {
    let mut rows = BTreeMap::<u64, HistogramRow>::new();
    let mut missing_class_count = 0_usize;
    for (&key, object) in &snapshot.objects {
        control.tick()?;
        if key != object.id {
            return Err(AnalysisError::InconsistentObjectId {
                key,
                object_id: object.id,
            });
        }
        let row = rows.entry(object.class_id).or_insert_with(|| {
            let name = if let Some(class) = snapshot.classes.get(&object.class_id) {
                class.name.clone()
            } else {
                missing_class_count += 1;
                format!("<unknown class 0x{:x}>", object.class_id)
            };
            HistogramRow {
                class_id: object.class_id,
                class_name: name,
                count: 0,
                shallow_size: 0,
            }
        });
        row.count += 1;
        row.shallow_size = row
            .shallow_size
            .checked_add(object.shallow_size)
            .ok_or(AnalysisError::SizeOverflow("class histogram"))?;
    }
    if missing_class_count != 0 {
        warnings.push(format!("{missing_class_count} class identities have no class metadata; histogram uses explicit unknown-class labels"));
    }
    Ok(rows.into_values().collect())
}

struct Control<'a> {
    cancelled: &'a dyn Fn() -> bool,
    ticks: usize,
}

impl<'a> Control<'a> {
    fn new(cancelled: &'a dyn Fn() -> bool) -> Result<Self, AnalysisError> {
        if cancelled() {
            return Err(AnalysisError::Cancelled);
        }
        Ok(Self {
            cancelled,
            ticks: 0,
        })
    }

    fn tick(&mut self) -> Result<(), AnalysisError> {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks & 1023 == 0 {
            self.finish()?;
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), AnalysisError> {
        if (self.cancelled)() {
            Err(AnalysisError::Cancelled)
        } else {
            Ok(())
        }
    }
}

struct Csr {
    offsets: Vec<usize>,
    entries: Vec<usize>,
}

impl Csr {
    fn from_counts(counts: &[usize]) -> Self {
        let mut offsets = Vec::with_capacity(counts.len() + 1);
        offsets.push(0);
        for &count in counts {
            offsets.push(offsets[offsets.len() - 1] + count);
        }
        let entries = vec![0; offsets[offsets.len() - 1]];
        Self { offsets, entries }
    }

    fn neighbors(&self, vertex: usize) -> &[usize] {
        &self.entries[self.offsets[vertex]..self.offsets[vertex + 1]]
    }
}

fn follows(strength: &str, options: &AnalysisOptions) -> bool {
    options.include_weak || strength == "strong"
}

fn identities(
    snapshot: &Snapshot,
    control: &mut Control<'_>,
) -> Result<(Vec<u64>, HashMap<u64, usize>), AnalysisError> {
    let mut ids = Vec::with_capacity(snapshot.objects.len());
    let mut index = HashMap::with_capacity(snapshot.objects.len());
    for (&key, object) in &snapshot.objects {
        control.tick()?;
        if key != object.id {
            return Err(AnalysisError::InconsistentObjectId {
                key,
                object_id: object.id,
            });
        }
        index.insert(key, ids.len());
        ids.push(key);
    }
    Ok((ids, index))
}

struct Graph {
    ids: Vec<u64>,
    outgoing: Csr,
    incoming: Csr,
    roots: Vec<usize>,
    is_root: Vec<bool>,
}

impl Graph {
    fn build(
        snapshot: &Snapshot,
        options: &AnalysisOptions,
        control: &mut Control<'_>,
        warnings: &mut Vec<String>,
    ) -> Result<Self, AnalysisError> {
        let (ids, index) = identities(snapshot, control)?;
        let mut out_counts = vec![0; ids.len()];
        let mut in_counts = vec![0; ids.len()];
        let mut dangling_count = 0_usize;
        for edge in &snapshot.references {
            control.tick()?;
            if let (Some(&source), Some(&target)) =
                (index.get(&edge.source), index.get(&edge.target))
            {
                if follows(&edge.strength, options) {
                    out_counts[source] += 1;
                    in_counts[target] += 1;
                }
            } else {
                dangling_count += 1;
            }
        }
        if dangling_count != 0 {
            warnings.push(format!(
                "ignored {dangling_count} references with missing source or target objects"
            ));
        }
        let mut outgoing = Csr::from_counts(&out_counts);
        let mut incoming = Csr::from_counts(&in_counts);
        let mut out_position = outgoing.offsets[..ids.len()].to_vec();
        let mut in_position = incoming.offsets[..ids.len()].to_vec();
        for edge in &snapshot.references {
            control.tick()?;
            if !follows(&edge.strength, options) {
                continue;
            }
            if let (Some(&source), Some(&target)) =
                (index.get(&edge.source), index.get(&edge.target))
            {
                outgoing.entries[out_position[source]] = target;
                incoming.entries[in_position[target]] = source;
                out_position[source] += 1;
                in_position[target] += 1;
            }
        }
        let mut roots = Vec::new();
        let mut is_root = vec![false; ids.len()];
        let mut dangling_roots = 0_usize;
        for root in &snapshot.roots {
            control.tick()?;
            if root.kind == "unreachable" {
                continue;
            }
            if let Some(&vertex) = index.get(&root.object_id) {
                if !is_root[vertex] {
                    roots.push(vertex);
                    is_root[vertex] = true;
                }
            } else {
                dangling_roots += 1;
            }
        }
        if dangling_roots != 0 {
            warnings.push(format!(
                "ignored {dangling_roots} GC root records whose objects are missing"
            ));
        }
        if roots.is_empty() && !ids.is_empty() {
            warnings.push("no valid GC roots; all objects are classified unreachable".to_owned());
        }
        Ok(Self {
            ids,
            outgoing,
            incoming,
            roots,
            is_root,
        })
    }
}

struct DominatorTree {
    // DFS numbering starts at 1 for the virtual root; index 0 is a sentinel.
    vertex: Vec<u32>,
    number: Vec<u32>,
    idom: Vec<u32>,
}

trait GraphAccess {
    fn len(&self) -> usize;
    fn root(&self, node: usize) -> bool;
    fn degree(&self, node: usize, incoming: bool) -> usize;
    fn edge(&self, node: usize, position: usize, incoming: bool) -> usize;
}

impl GraphAccess for Graph {
    fn len(&self) -> usize {
        self.ids.len()
    }
    fn root(&self, node: usize) -> bool {
        self.is_root[node]
    }
    fn degree(&self, node: usize, incoming: bool) -> usize {
        if node == self.ids.len() {
            self.roots.len()
        } else if incoming {
            self.incoming.neighbors(node).len()
        } else {
            self.outgoing.neighbors(node).len()
        }
    }
    fn edge(&self, node: usize, position: usize, incoming: bool) -> usize {
        if node == self.ids.len() {
            self.roots[position]
        } else if incoming {
            self.incoming.neighbors(node)[position]
        } else {
            self.outgoing.neighbors(node)[position]
        }
    }
}

fn dominators(
    graph: &impl GraphAccess,
    control: &mut Control<'_>,
) -> Result<DominatorTree, AnalysisError> {
    let virtual_root = graph.len();
    // Real DFS numbers occupy 2..=N+1. Dense IDs are not heap addresses.
    if virtual_root >= u32::MAX as usize || virtual_root.checked_add(2).is_none() {
        return Err(AnalysisError::InvalidGraph(
            "too many vertices for DFS numbering".into(),
        ));
    }
    let mut vertex = vec![virtual_root as u32, virtual_root as u32];
    let mut number = vec![0_u32; virtual_root + 1];
    let mut parent = vec![0_u32; virtual_root + 2];
    number[virtual_root] = 1;
    let mut stack = vec![(virtual_root, 0_usize)];
    while let Some((node, next)) = stack.last_mut() {
        control.tick()?;
        if *next == graph.degree(*node, false) {
            stack.pop();
            continue;
        }
        let child = graph.edge(*node, *next, false);
        *next += 1;
        if number[child] == 0 {
            number[child] = vertex.len() as u32;
            parent[vertex.len()] = number[*node];
            vertex.push(child as u32);
            stack.push((child, 0));
        }
    }
    drop(stack);
    parent.truncate(vertex.len());
    let idom = solve(parent, control, |w, position| {
        let dense = vertex[w] as usize;
        let degree = graph.degree(dense, true);
        if position < degree {
            Ok(Some(number[graph.edge(dense, position, true)]))
        } else {
            Ok((position == degree && graph.root(dense)).then_some(1))
        }
    })?;
    Ok(DominatorTree {
        vertex,
        number,
        idom,
    })
}

// A predecessor is a DFS number. None marks the end of a row. The virtual
// root is predecessor 1, even when a GC root was discovered through another root.
fn solve(
    mut parent: Vec<u32>,
    control: &mut Control<'_>,
    mut next: impl FnMut(usize, usize) -> Result<Option<u32>, AnalysisError>,
) -> Result<Vec<u32>, AnalysisError> {
    let length = parent.len();
    let mut semi: Vec<u32> = (0..length).map(|i| i as u32).collect();
    let mut label = semi.clone();

    let mut idom = vec![0_u32; length];
    // Intrusive bucket lists avoid a Vec allocation/header per vertex.
    let mut bucket_head = vec![0_u32; length];
    // Each node is linked once and receives its provisional idom only
    // when unlinked. Store the next pointer in that unused slot until then.
    let mut compression_stack = Vec::new();
    for w in (2..length).rev() {
        control.tick()?;
        let mut position = 0;
        while let Some(predecessor) = next(w, position)? {
            control.tick()?;
            position += 1;
            if predecessor == 0 {
                continue;
            }
            if predecessor as usize >= length {
                return Err(AnalysisError::InvalidGraph(
                    "invalid DFS predecessor".into(),
                ));
            }
            let u = eval(
                predecessor,
                &mut parent,
                w as u32,
                &mut label,
                &semi,
                &mut compression_stack,
                control,
            )?;
            semi[w] = semi[w].min(semi[u as usize]);
        }
        idom[w] = bucket_head[semi[w] as usize];
        bucket_head[semi[w] as usize] = w as u32;
        let tree_parent = parent[w];
        let mut v = bucket_head[tree_parent as usize];
        bucket_head[tree_parent as usize] = 0;
        while v != 0 {
            control.tick()?;
            let next = idom[v as usize];
            let u = eval(
                v,
                &mut parent,
                w as u32 - 1,
                &mut label,
                &semi,
                &mut compression_stack,
                control,
            )?;
            idom[v as usize] = if semi[u as usize] < semi[v as usize] {
                u
            } else {
                tree_parent
            };
            v = next;
        }
    }
    for w in 2..length {
        control.tick()?;
        if idom[w] != semi[w] {
            idom[w] = idom[idom[w] as usize];
        }
    }
    Ok(idom)
}

fn eval(
    v: u32,
    ancestor: &mut [u32],
    unlinked_through: u32,
    label: &mut [u32],
    semi: &[u32],
    stack: &mut Vec<u32>,
    control: &mut Control<'_>,
) -> Result<u32, AnalysisError> {
    // In reverse DFS order the unlinked prefix still stores DFS parents.
    // Linking w just moves the boundary left. Compression may only rewrite
    // the linked suffix, so an extra ancestor column is unnecessary.
    if v <= unlinked_through {
        return Ok(label[v as usize]);
    }
    stack.clear();
    let mut current = v;
    while ancestor[current as usize] > unlinked_through {
        control.tick()?;
        stack.push(current);
        current = ancestor[current as usize];
    }
    while let Some(current) = stack.pop() {
        control.tick()?;
        let parent = ancestor[current as usize];
        if semi[label[parent as usize] as usize] < semi[label[current as usize] as usize] {
            label[current as usize] = label[parent as usize];
        }
        ancestor[current as usize] = ancestor[parent as usize];
    }
    Ok(label[v as usize])
}

fn path_outcome(status: &str, visited_count: usize) -> RootPathResult {
    let reason = match status {
        "depth_limit" => Some("maximum path depth exhausted".to_owned()),
        "visit_limit" => Some("maximum visited-object budget exhausted".to_owned()),
        "cancelled" => Some("query cancelled".to_owned()),
        _ => None,
    };
    RootPathResult {
        status: status.to_owned(),
        truncated: reason.is_some(),
        reason,
        nodes: Vec::new(),
        edges: Vec::new(),
        root: None,
        visited_count,
    }
}

fn search_path(
    snapshot: &Snapshot,
    options: &AnalysisOptions,
    object_id: u64,
    limits: (usize, usize),
    cancelled: &dyn Fn() -> bool,
    visited: &mut usize,
) -> Result<RootPathResult, AnalysisError> {
    let (max_depth, max_visited) = limits;
    let mut control = Control::new(cancelled)?;
    if max_visited == 0 {
        return Ok(path_outcome("visit_limit", 0));
    }
    if let Some(root) = snapshot
        .roots
        .iter()
        .find(|root| root.object_id == object_id && root.kind != "unreachable")
    {
        *visited = 1;
        let mut result = path_outcome("found", 1);
        result.nodes.push(snapshot.objects[&object_id].clone());
        result.root = Some(root.clone());
        control.finish()?;
        return Ok(result);
    }
    let (ids, index) = identities(snapshot, &mut control)?;
    let start = index[&object_id];
    let mut in_counts = vec![0_usize; ids.len()];
    for edge in &snapshot.references {
        control.tick()?;
        if follows(&edge.strength, options)
            && index.contains_key(&edge.source)
            && let Some(&target) = index.get(&edge.target)
        {
            in_counts[target] += 1;
        }
    }
    let mut incoming = Csr::from_counts(&in_counts);
    let mut positions = incoming.offsets[..ids.len()].to_vec();
    for (edge_index, edge) in snapshot.references.iter().enumerate() {
        control.tick()?;
        if follows(&edge.strength, options)
            && index.contains_key(&edge.source)
            && let Some(&target) = index.get(&edge.target)
        {
            incoming.entries[positions[target]] = edge_index;
            positions[target] += 1;
        }
    }
    let mut root_indices = HashMap::with_capacity(snapshot.roots.len());
    for (root_index, root) in snapshot.roots.iter().enumerate() {
        control.tick()?;
        if root.kind != "unreachable" {
            root_indices.entry(root.object_id).or_insert(root_index);
        }
    }
    let mut seen = vec![false; ids.len()];
    let mut next_edge = vec![usize::MAX; ids.len()];
    let mut queue = VecDeque::from([(start, 0_usize)]);
    let mut boundary = Vec::new();
    seen[start] = true;
    *visited = 1;
    while let Some((node, depth)) = queue.pop_front() {
        if cancelled() {
            return Ok(path_outcome("cancelled", *visited));
        }
        if depth == max_depth {
            boundary.push(node);
            continue;
        }
        for &edge_index in incoming.neighbors(node) {
            control.tick()?;
            let edge = &snapshot.references[edge_index];
            let predecessor = index[&edge.source];
            if seen[predecessor] {
                continue;
            }
            if *visited == max_visited {
                return Ok(path_outcome("visit_limit", *visited));
            }
            seen[predecessor] = true;
            *visited += 1;
            next_edge[predecessor] = edge_index;
            if let Some(&root_index) = root_indices.get(&edge.source) {
                let mut result = path_outcome("found", *visited);
                result.root = Some(snapshot.roots[root_index].clone());
                let mut current = predecessor;
                result.nodes.push(snapshot.objects[&ids[current]].clone());
                while current != start {
                    control.tick()?;
                    let edge = &snapshot.references[next_edge[current]];
                    result.edges.push(edge.clone());
                    current = index[&edge.target];
                    result.nodes.push(snapshot.objects[&ids[current]].clone());
                }
                control.finish()?;
                return Ok(result);
            }
            queue.push_back((predecessor, depth + 1));
        }
    }
    // Only unseen predecessors beyond the final frontier prove depth truncation.
    for node in boundary {
        for &edge_index in incoming.neighbors(node) {
            control.tick()?;
            let predecessor = index[&snapshot.references[edge_index].source];
            if !seen[predecessor] {
                return Ok(path_outcome("depth_limit", *visited));
            }
        }
    }
    control.finish()?;
    Ok(path_outcome("unreachable", *visited))
}
