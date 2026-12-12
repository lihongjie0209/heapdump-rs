use crate::{Result, SnapshotFile, SnapshotFileMetadata, check, format::*, invalid};
use heap_model::{HistogramRow, compact::*};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File, OpenOptions},
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
struct Cleanup(Option<PathBuf>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}
impl SnapshotFile {
    /// Build an immutable container, atomically publish without replacing an existing path.
    /// The original HPROF is embedded byte-for-byte; construction vectors are not external-sorted.
    pub fn create(
        path: &Path,
        source: &Path,
        sha: &str,
        dump: &CompactDump,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self> {
        check(cancel)?;
        if path.exists() {
            return Err(invalid("destination already exists"));
        }
        let mut input = File::open(source)?;
        let source_size = input.metadata()?.len();
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = path
            .file_name()
            .ok_or_else(|| invalid("destination has no file name"))?
            .to_string_lossy();
        let mut temporary = None;
        for _ in 0..100 {
            let p = parent.join(format!(
                ".{name}.{}.{}.partial",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&p)
            {
                Ok(file) => {
                    temporary = Some((p, file));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        let (temp, output) =
            temporary.ok_or_else(|| invalid("could not reserve temporary file"))?;
        let _cleanup = Cleanup(Some(temp.clone()));
        let mut output = BufWriter::with_capacity(1024 * 1024, output);
        output.write_all(&[0; HEADER_SIZE as usize])?;
        let mut digest = Sha256::new();
        let mut buffer = [0u8; 65536];
        let mut copied = 0u64;
        loop {
            check(cancel)?;
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            output.write_all(&buffer[..count])?;
            digest.update(&buffer[..count]);
            copied = copied
                .checked_add(count as u64)
                .ok_or_else(|| invalid("source size overflow"))?;
        }
        if copied != source_size {
            return Err(invalid("source changed while copying"));
        }
        let actual = format!("{:x}", digest.finalize());
        if !actual.eq_ignore_ascii_case(sha) {
            return Err(invalid("source SHA-256 does not match import fingerprint"));
        }
        let metadata = SnapshotFileMetadata {
            schema_version: VERSION,
            source_name: source
                .file_name()
                .map(|v| v.to_string_lossy().into_owned())
                .unwrap_or_default(),
            source_sha256: actual,
            source_size,
            snapshot_count: dump.snapshots.len(),
        };
        let mut directory = Directory {
            metadata,
            header: dump.header.clone(),
            raw: Section {
                offset: HEADER_SIZE,
                count: source_size,
                width: 1,
            },
            snapshots: Vec::new(),
        };
        for snapshot in &dump.snapshots {
            check(cancel)?;
            directory
                .snapshots
                .push(write_snapshot(&mut output, snapshot, source_size, cancel)?);
        }
        check(cancel)?;
        let toc = serde_json::to_vec(&directory)?;
        if toc.len() as u64 > MAX_TOC {
            return Err(invalid("metadata directory exceeds format limit"));
        }
        let toc_offset = output.stream_position()?;
        output.write_all(&toc)?;
        let mut footer = [0; 64];
        footer[..8].copy_from_slice(FOOTER);
        footer[8..12].copy_from_slice(&VERSION.to_le_bytes());
        footer[16..24].copy_from_slice(&toc_offset.to_le_bytes());
        footer[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
        footer[32..64].copy_from_slice(&Sha256::digest(&toc));
        output.write_all(&footer)?;
        let mut header = [0; 64];
        header[..8].copy_from_slice(MAGIC);
        header[8..12].copy_from_slice(&VERSION.to_le_bytes());
        header[16..24].copy_from_slice(&toc_offset.to_le_bytes());
        header[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
        header[32..40].copy_from_slice(&HEADER_SIZE.to_le_bytes());
        header[40..48].copy_from_slice(&source_size.to_le_bytes());
        header[48..56].copy_from_slice(&1u64.to_le_bytes());
        output.seek(SeekFrom::Start(0))?;
        output.write_all(&header)?;
        output.flush()?;
        output.get_ref().sync_all()?;
        check(cancel)?;
        // Hard-link publication is atomic and fails if another writer won this name.
        // The temporary is on the same filesystem and is always removed by Cleanup.
        let reopened = Self::open(&temp)?;
        check(cancel)?;
        fs::hard_link(&temp, path)?;
        let mut published = Cleanup(Some(path.to_path_buf()));
        if let Ok(parent_file) = File::open(parent) {
            parent_file.sync_all()?;
        }
        published.0 = None;
        Ok(reopened)
    }
}
fn write_snapshot(
    file: &mut BufWriter<File>,
    snapshot: &CompactSnapshot,
    source_size: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<SnapshotDirectory> {
    let mut objects: Vec<&ObjectFact> = snapshot.objects.iter().collect();
    objects.sort_unstable_by_key(|o| o.address);
    if objects.len() >= u32::MAX as usize {
        return Err(invalid("snapshot exceeds dense u32 object capacity"));
    }
    let mut previous = None;
    for o in &objects {
        if o.address == 0 || previous == Some(o.address) {
            return Err(invalid("duplicate or null object address"));
        }
        previous = Some(o.address);
        if o.record_offset >= source_size
            || o.payload_offset
                .checked_add(o.payload_len)
                .is_none_or(|end| end > source_size)
        {
            return Err(invalid("object payload lies outside source"));
        }
    }
    let ids: HashMap<u64, u32> = objects
        .iter()
        .enumerate()
        .map(|(i, o)| (o.address, i as u32))
        .collect();
    let n = objects.len();
    let mut out_counts = vec![0u64; n + 1];
    let mut in_counts = vec![0u64; n + 1];
    let mut dangling = 0u64;
    for (index, edge) in snapshot.edges.iter().enumerate() {
        if index % 65536 == 0 {
            check(cancel)?;
        }
        let source = ids.get(&edge.source).copied();
        let target = ids.get(&edge.target).copied();
        if let Some(id) = source {
            out_counts[id as usize + 1] += 1;
        }
        if let Some(id) = target {
            in_counts[id as usize + 1] += 1;
        }
        if source.is_none() || target.is_none() {
            dangling += 1;
        }
    }
    for i in 0..n {
        out_counts[i + 1] += out_counts[i];
        in_counts[i + 1] += in_counts[i];
    }
    let mut out_edges =
        vec![0; usize::try_from(out_counts[n]).map_err(|_| invalid("CSR too large"))?];
    let mut in_edges =
        vec![0; usize::try_from(in_counts[n]).map_err(|_| invalid("CSR too large"))?];
    let mut oc = out_counts.clone();
    let mut ic = in_counts.clone();
    for (index, edge) in snapshot.edges.iter().enumerate() {
        if index % 65536 == 0 {
            check(cancel)?;
        }
        if let Some(&id) = ids.get(&edge.source) {
            out_edges[oc[id as usize] as usize] = index as u64;
            oc[id as usize] += 1;
        }
        if let Some(&id) = ids.get(&edge.target) {
            in_edges[ic[id as usize] as usize] = index as u64;
            ic[id as usize] += 1;
        }
    }
    let object_section = section(file, objects.len() as u64, OBJECT_SIZE)?;
    for (i, o) in objects.iter().enumerate() {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        file.write_all(&encode_object(o))?;
    }
    let edge_section = section(file, snapshot.edges.len() as u64, EDGE_SIZE)?;
    for (i, edge) in snapshot.edges.iter().enumerate() {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        file.write_all(&encode_edge(edge))?;
    }
    let out_offsets = write_numbers(file, &out_counts, cancel)?;
    let out_body = write_numbers(file, &out_edges, cancel)?;
    let in_offsets = write_numbers(file, &in_counts, cancel)?;
    let in_body = write_numbers(file, &in_edges, cancel)?;
    // Raw adjacency is durable; its bodies and construction cursors are no
    // longer needed while allocating the strong-policy graph and LT scratch.
    drop(out_edges);
    drop(in_edges);
    drop(oc);
    drop(ic);
    let mut histogram = BTreeMap::<(Option<u64>, Option<u8>, u8), (u64, u64)>::new();
    let mut unknown_count = 0u64;
    for object in &objects {
        let unknown = object.class_address.is_none();
        if unknown {
            unknown_count += 1;
        }
        let kind = if unknown {
            match object.kind {
                ObjectKind::Class => 1,
                ObjectKind::Instance => 2,
                ObjectKind::ObjectArray => 3,
                ObjectKind::PrimitiveArray => 4,
            }
        } else {
            0
        };
        let entry = histogram
            .entry((
                object.class_address,
                if unknown { object.primitive_type } else { None },
                kind,
            ))
            .or_default();
        entry.0 += 1;
        entry.1 = entry
            .1
            .checked_add(object.shallow_size)
            .ok_or_else(|| invalid("histogram size overflow"))?;
    }
    let mut histogram: Vec<HistogramRow> = histogram
        .into_iter()
        .map(|((class, primitive, kind), (count, shallow_size))| {
            let class_name = match class {
                Some(id) => snapshot
                    .metadata
                    .classes
                    .get(&id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| format!("<unknown class @0x{id:x}>")),
                None => match kind {
                    1 => "<unknown metaclass>".into(),
                    3 => "<unknown object-array class>".into(),
                    4 => format!(
                        "<unknown class: {}[]>",
                        match primitive {
                            Some(4) => "boolean",
                            Some(5) => "char",
                            Some(6) => "float",
                            Some(7) => "double",
                            Some(8) => "byte",
                            Some(9) => "short",
                            Some(10) => "int",
                            Some(11) => "long",
                            _ => "unknown primitive",
                        }
                    ),
                    _ => "<unknown instance class>".into(),
                },
            };
            HistogramRow {
                class_id: class.unwrap_or(0),
                class_name,
                count,
                shallow_size,
            }
        })
        .collect();
    histogram.sort_by(|a, b| {
        b.shallow_size
            .cmp(&a.shallow_size)
            .then(a.class_id.cmp(&b.class_id))
            .then(a.class_name.cmp(&b.class_name))
    });
    out_counts.fill(0);
    in_counts.fill(0);
    // Reuse policy-filtered CSR, without copying strings or decoding fields.
    let mut graph = DenseGraph {
        addresses: objects.iter().map(|o| o.address).collect(),
        shallow_sizes: objects.iter().map(|o| o.shallow_size).collect(),
        out_offsets: out_counts,
        in_offsets: in_counts,
        ..DenseGraph::default()
    };
    drop(objects);
    let mut pairs = Vec::new();
    for (i, e) in snapshot.edges.iter().enumerate() {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        if e.strength == EdgeStrength::Strong
            && let (Some(&s), Some(&t)) = (ids.get(&e.source), ids.get(&e.target))
        {
            graph.out_offsets[s as usize + 1] += 1;
            graph.in_offsets[t as usize + 1] += 1;
            pairs.push((s, t));
        }
    }
    for i in 0..n {
        graph.out_offsets[i + 1] += graph.out_offsets[i];
        graph.in_offsets[i + 1] += graph.in_offsets[i];
    }
    graph.out_targets = vec![0; pairs.len()];
    graph.in_sources = vec![0; pairs.len()];
    let mut oc = graph.out_offsets.clone();
    let mut ic = graph.in_offsets.clone();
    for (s, t) in pairs {
        graph.out_targets[oc[s as usize] as usize] = t;
        oc[s as usize] += 1;
        graph.in_sources[ic[t as usize] as usize] = s;
        ic[t as usize] += 1;
    }
    drop(oc);
    drop(ic);
    let mut missing_roots = 0usize;
    for root in &snapshot.metadata.roots {
        if root.kind == "unreachable" {
            continue;
        }
        if let Some(&id) = ids.get(&root.object_id) {
            graph.roots.push(id);
        } else {
            missing_roots += 1;
        }
    }
    drop(ids);
    check(cancel)?;
    let mut analysis = heap_analyzer::analyze_dense(&graph, cancel).map_err(|error| {
        if matches!(error, heap_analyzer::AnalysisError::Cancelled) {
            crate::SnapshotError::Cancelled
        } else {
            crate::SnapshotError::Analysis(error)
        }
    })?;
    if dangling != 0 {
        analysis.warnings.push(format!("{dangling} dangling reference(s) retained in reference indexes and excluded from analysis"));
    }
    if missing_roots != 0 {
        analysis.warnings.push(format!(
            "{missing_roots} missing root object(s) excluded from analysis"
        ));
    }
    let analysis_section = section(file, n as u64, ANALYSIS_SIZE)?;
    for i in 0..n {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        let mut b = [0; 16];
        b[..4].copy_from_slice(
            &analysis.immediate_dominators[i]
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        b[4] = u8::from(analysis.reachable[i]);
        b[8..16].copy_from_slice(&analysis.retained_sizes[i].unwrap_or(0).to_le_bytes());
        file.write_all(&b)?;
    }
    let mut metadata = snapshot.metadata.clone();
    if unknown_count != 0 {
        metadata.warnings.push(format!("{unknown_count} object(s) have unknown class identity; histogram class_id 0 is a sentinel, primitive array names describe element type only"));
    }
    Ok(SnapshotDirectory {
        metadata,
        objects: object_section,
        edges: edge_section,
        out_offsets,
        out_edges: out_body,
        in_offsets,
        in_edges: in_body,
        analysis: analysis_section,
        analysis_warnings: analysis.warnings,
        histogram,
    })
}
fn section(file: &mut BufWriter<File>, count: u64, width: u64) -> Result<Section> {
    let section = Section {
        offset: file.stream_position()?,
        count,
        width,
    };
    section.end()?;
    Ok(section)
}
fn write_numbers(
    file: &mut BufWriter<File>,
    values: &[u64],
    cancel: &dyn Fn() -> bool,
) -> Result<Section> {
    let section = section(file, values.len() as u64, 8)?;
    for (i, v) in values.iter().enumerate() {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        file.write_all(&v.to_le_bytes())?;
    }
    Ok(section)
}
