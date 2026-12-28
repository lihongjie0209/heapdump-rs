mod staged_graph;
use crate::{Result, SnapshotFile, SnapshotFileMetadata, check, format::*, invalid};
use heap_model::{HistogramRow, compact::*};
use heap_parser::compact::spill::{Column, NativeDump, NativeSnapshot};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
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
#[derive(PartialEq, Eq)]
struct SourceStamp {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}
impl SourceStamp {
    fn read(metadata: &fs::Metadata) -> Result<Self> {
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (
                    metadata.dev(),
                    metadata.ino(),
                    metadata.ctime(),
                    metadata.ctime_nsec(),
                )
            },
        })
    }
}

/// A private native container with one verified embedded source copy.
/// Dropping an unfinished builder removes its partial file.
pub struct SnapshotBuilder {
    destination: PathBuf,
    temporary: PathBuf,
    output: BufWriter<File>,
    cleanup: Cleanup,
    source_name: String,
    source_sha256: String,
    source_size: u64,
    raw_stamp: SourceStamp,
}
impl SnapshotBuilder {
    /// Copy and hash the source once into a private sibling of the destination.
    /// The source may be removed after this returns; subsequent parsing uses `raw_path`.
    pub fn stage(path: &Path, source: &Path, cancel: &dyn Fn() -> bool) -> Result<Self> {
        check(cancel)?;
        if path.exists() {
            return Err(invalid("destination already exists"));
        }
        let mut input = File::open(source)?;
        let before = SourceStamp::read(&input.metadata()?)?;
        if !input.metadata()?.is_file() {
            return Err(invalid("input must be a regular HPROF file"));
        }
        if SourceStamp::read(&fs::metadata(source)?)? != before {
            return Err(invalid("source changed before copying"));
        }
        let source_size = before.len;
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
            let mut options = OpenOptions::new();
            options.read(true).write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&p) {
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
        let cleanup = Cleanup(Some(temp.clone()));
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
        if SourceStamp::read(&input.metadata()?)? != before
            || SourceStamp::read(&fs::metadata(source)?)? != before
        {
            return Err(invalid("source changed while copying"));
        }
        output.flush()?;
        check(cancel)?;
        let raw_stamp = SourceStamp::read(&output.get_ref().metadata()?)?;
        if SourceStamp::read(&fs::metadata(&temp)?)? != raw_stamp {
            return Err(invalid("private raw section changed while staging"));
        }
        Ok(Self {
            destination: path.to_path_buf(),
            temporary: temp,
            output,
            cleanup,
            source_name: source
                .file_name()
                .map(|v| v.to_string_lossy().into_owned())
                .unwrap_or_default(),
            source_sha256: actual,
            source_size,
            raw_stamp,
        })
    }

    /// Private container path. Its raw section is immutable until `finish` consumes this builder.
    pub fn raw_path(&self) -> &Path {
        &self.temporary
    }
    /// Physical offset of the embedded original HPROF.
    pub fn raw_offset(&self) -> u64 {
        HEADER_SIZE
    }
    /// Complete copied source length in bytes.
    pub fn source_size(&self) -> u64 {
        self.source_size
    }
    /// SHA-256 of precisely the bytes copied into the private raw section.
    pub fn source_sha256(&self) -> &str {
        &self.source_sha256
    }

    /// Append native indexes and atomically publish the completed container.
    /// Parsing must use the bounded raw section of this builder, with HPROF-relative offsets.
    pub fn finish(self, dump: CompactDump, cancel: &dyn Fn() -> bool) -> Result<SnapshotFile> {
        self.finish_native(dump.into(), cancel)
    }

    /// Publish a native import, consuming temporary fact columns as we go.
    pub fn finish_native(
        self,
        dump: NativeDump,
        cancel: &dyn Fn() -> bool,
    ) -> Result<SnapshotFile> {
        let Self {
            destination: path,
            temporary: temp,
            output,
            cleanup,
            source_name,
            source_sha256: actual,
            source_size,
            raw_stamp,
        } = self;
        let _cleanup = cleanup;
        let mut output = output;
        check(cancel)?;
        if SourceStamp::read(&output.get_ref().metadata()?)? != raw_stamp
            || SourceStamp::read(&fs::metadata(&temp)?)? != raw_stamp
        {
            return Err(invalid("private raw section changed before indexing"));
        }
        // Never seek through or rewrite the embedded source bytes while appending indexes.
        if output.stream_position()? != HEADER_SIZE + source_size {
            return Err(invalid("private raw section length changed"));
        }
        let metadata = SnapshotFileMetadata {
            schema_version: VERSION,
            source_name,
            source_sha256: actual,
            source_size,
            snapshot_count: dump.snapshots.len(),
        };
        let mut directory = Directory {
            metadata,
            header: dump.header,
            raw: Section {
                offset: HEADER_SIZE,
                count: source_size,
                width: 1,
            },
            snapshots: Vec::new(),
        };
        for snapshot in dump.snapshots {
            check(cancel)?;
            directory.snapshots.push(write_snapshot(
                &mut output,
                &temp,
                snapshot,
                source_size,
                cancel,
            )?);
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
        let reopened = SnapshotFile::open(&temp)?;
        check(cancel)?;
        fs::hard_link(&temp, &path)?;
        let mut published = Cleanup(Some(path.to_path_buf()));
        if let Ok(parent_file) = File::open(
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new(".")),
        ) {
            parent_file.sync_all()?;
        }
        published.0 = None;
        Ok(reopened)
    }
}

impl SnapshotFile {
    /// Build a container while verifying the caller's expected source SHA-256.
    pub fn create(
        path: &Path,
        source: &Path,
        sha: &str,
        dump: CompactDump,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self> {
        Self::create_native(path, source, sha, dump.into(), cancel)
    }

    pub fn create_native(
        path: &Path,
        source: &Path,
        sha: &str,
        dump: NativeDump,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let builder = SnapshotBuilder::stage(path, source, cancel)?;
        if !builder.source_sha256().eq_ignore_ascii_case(sha) {
            return Err(invalid("source SHA-256 does not match import fingerprint"));
        }
        builder.finish_native(dump, cancel)
    }
}

/// Dense endpoints are construction-only. The persisted edge retains both raw
/// addresses, origin and strength, including dangling and parallel references.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct MappedEdge {
    source: u32,
    target: u32,
    strength: EdgeStrength,
}
/// Compact directory over the existing sorted/validated address column. Small
/// snapshots use fewer radix bits; no address or per-object mapping is copied.
struct AddressIndex<'a> {
    addresses: &'a [u64],
    minimum: u64,
    maximum: u64,
    shift: u32,
    offsets: Vec<u32>,
}
impl<'a> AddressIndex<'a> {
    fn new(addresses: &'a [u64], cancel: &dyn Fn() -> bool) -> Result<Self> {
        check(cancel)?;
        let minimum = addresses.first().copied().unwrap_or(0);
        let maximum = addresses.last().copied().unwrap_or(0);
        if addresses.is_empty() {
            return Ok(Self {
                addresses,
                minimum,
                maximum,
                shift: 0,
                offsets: Vec::new(),
            });
        }
        let count = u32::try_from(addresses.len())
            .map_err(|_| invalid("address index exceeds dense u32 capacity"))?;
        let bits = (usize::BITS - addresses.len().leading_zeros()).min(16);
        let shift = (u64::BITS - (maximum - minimum).leading_zeros()).saturating_sub(bits);
        let buckets = 1usize << bits;
        let mut offsets = vec![0u32; buckets + 1];
        // Upstream object validation guarantees strictly increasing addresses.
        for (index, &address) in addresses.iter().enumerate() {
            if index % BUILD_STEP == 0 {
                check(cancel)?;
            }
            let bucket = ((address - minimum) >> shift) as usize;
            offsets[bucket + 1] += 1;
        }
        for bucket in 0..buckets {
            if bucket % BUILD_STEP == 0 {
                check(cancel)?;
            }
            offsets[bucket + 1] += offsets[bucket];
        }
        if offsets[buckets] != count {
            return Err(invalid("inconsistent address directory count"));
        }
        check(cancel)?;
        Ok(Self {
            addresses,
            minimum,
            maximum,
            shift,
            offsets,
        })
    }
    fn get(&self, address: u64) -> Option<u32> {
        if self.addresses.is_empty() || address < self.minimum || address > self.maximum {
            return None;
        }
        let bucket = ((address - self.minimum) >> self.shift) as usize;
        let start = self.offsets[bucket];
        let end = self.offsets[bucket + 1];
        self.addresses[start as usize..end as usize]
            .binary_search(&address)
            .ok()
            .map(|position| start + position as u32)
    }
}
const UNKNOWN: u32 = u32::MAX;
const BUILD_STEP: usize = 4096;
fn write_snapshot(
    file: &mut BufWriter<File>,
    temporary: &Path,
    snapshot: NativeSnapshot,
    source_size: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<SnapshotDirectory> {
    let NativeSnapshot {
        mut metadata,
        mut objects,
        mut edges,
        deferred_reference_warning,
    } = snapshot;
    if deferred_reference_warning.is_some_and(|index| index > metadata.warnings.len()) {
        return Err(invalid(
            "deferred reference warning index exceeds warning count",
        ));
    }
    let n = objects.len();
    if n >= u32::MAX as usize {
        return Err(invalid("snapshot exceeds dense u32 object capacity"));
    }
    check(cancel)?;

    let mut histogram = BTreeMap::<(Option<u64>, Option<u8>, u8), (u64, u64)>::new();
    let mut unknown_count = 0u64;
    let mut previous = None;
    let object_section = section(file, n as u64, OBJECT_SIZE)?;
    for (index, object) in objects.iter()?.enumerate() {
        let object = object?;
        if index % BUILD_STEP == 0 {
            check(cancel)?;
        }
        if object.address == 0 || previous.is_some_and(|p| p >= object.address) {
            return Err(invalid("duplicate or null object address"));
        }
        previous = Some(object.address);
        if object.class_address() == Some(0) {
            return Err(invalid("null class address must be None"));
        }
        if object.record_offset >= source_size
            || object
                .payload_offset
                .checked_add(object.payload_len)
                .is_none_or(|end| end > source_size)
        {
            return Err(invalid("object payload lies outside source"));
        }
        file.write_all(&encode_object(&object.to_fact()))?;
        let unknown = object.class_address().is_none();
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
                object.class_address(),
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
    // Once written, use the persisted class column during graph readback.
    // Avoid replaying and decompressing the entire sorted object stream.
    let external_objects = objects.is_spilled();
    drop(objects);
    let mut class_buckets = Vec::new();
    let mut class_lookup = BTreeMap::new();
    let mut known = 0u64;
    for (&(class, _, _), &(count, _)) in &histogram {
        if let Some(class_address) = class {
            class_lookup.insert(class_address, class_buckets.len());
            class_buckets.push(ClassBucket {
                class_address,
                offset: known,
                count,
            });
            known = known
                .checked_add(count)
                .ok_or_else(|| invalid("class member count overflow"))?;
        }
    }
    let mut class_ids =
        vec![0u32; usize::try_from(known).map_err(|_| invalid("class index too large"))?];
    let mut class_cursors: Vec<u64> = class_buckets.iter().map(|bucket| bucket.offset).collect();
    check(cancel)?;
    file.flush()?;
    check(cancel)?;
    // Independent file description: try_clone would move the output cursor.
    let mut graph = read_columns(
        &mut File::open(temporary)?,
        &object_section,
        cancel,
        |dense, class| {
            if class != 0 {
                let bucket = *class_lookup
                    .get(&class)
                    .ok_or_else(|| invalid("missing class histogram bucket"))?;
                let cursor = &mut class_cursors[bucket];
                let info = &class_buckets[bucket];
                if *cursor >= info.offset + info.count {
                    return Err(invalid("class bucket overflow during readback"));
                }
                class_ids[*cursor as usize] = dense as u32;
                *cursor += 1;
            }
            Ok(())
        },
    )?;
    if class_cursors
        .iter()
        .zip(&class_buckets)
        .any(|(end, b)| *end != b.offset + b.count)
    {
        return Err(invalid("class bucket underflow during readback"));
    }
    let class_objects = section(file, known, 4)?;
    for (index, id) in class_ids.iter().enumerate() {
        if index % BUILD_STEP == 0 {
            check(cancel)?;
        }
        file.write_all(&id.to_le_bytes())?;
    }
    drop(class_ids);
    drop(class_cursors);
    drop(class_lookup);
    let ids = AddressIndex::new(&graph.addresses, cancel)?;
    let edge_section = section(file, edges.len() as u64, EDGE_SIZE)?;
    let mut mapped = Column::new(temporary.parent(), 1 << 22);
    let mut dangling = 0u64;
    let mut missing_targets = 0usize;
    let mut last_source: Option<(u64, u32)> = None;
    for (index, edge) in edges.iter()?.enumerate() {
        let edge = edge?;
        if index % BUILD_STEP == 0 {
            check(cancel)?;
        }
        file.write_all(&encode_edge(&edge.to_fact()))?;
        let source = match last_source {
            Some((address, id)) if address == edge.source => id,
            _ => {
                let id = ids.get(edge.source).unwrap_or(UNKNOWN);
                last_source = Some((edge.source, id));
                id
            }
        };
        let target = ids.get(edge.target).unwrap_or(UNKNOWN);
        if deferred_reference_warning.is_some() && target == UNKNOWN {
            missing_targets += 1;
        }
        if source == UNKNOWN || target == UNKNOWN {
            dangling += 1;
        }
        mapped.push(MappedEdge {
            source,
            target,
            strength: edge.strength,
        })?;
    }
    drop(edges);
    if let Some(index) = deferred_reference_warning
        && missing_targets != 0
    {
        metadata.warnings.insert(
            index,
            format!("{missing_targets} references target objects not present in this snapshot"),
        );
    }
    let mut missing_roots = 0usize;
    for (index, root) in metadata.roots.iter().enumerate() {
        if index % BUILD_STEP == 0 {
            check(cancel)?;
        }
        if root.kind == "unreachable" {
            continue;
        }
        if let Some(id) = ids.get(root.object_id) {
            graph.roots.push(id);
        } else {
            missing_roots += 1;
        }
    }
    drop(ids);
    drop(std::mem::take(&mut graph.addresses));
    let staged = (external_objects || mapped.is_spilled()) && u32::try_from(mapped.len()).is_ok();
    let mut sizes = Column::new(temporary.parent(), 0);
    if staged {
        for (i, size) in std::mem::take(&mut graph.shallow_sizes)
            .into_iter()
            .enumerate()
        {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            sizes.push(size)?;
        }
    }
    let (out_offsets, out_body, in_offsets, in_body) = if u32::try_from(mapped.len()).is_ok() {
        write_indexes::<u32>(file, &mut mapped, n, cancel)?
    } else {
        write_indexes::<u64>(file, &mut mapped, n, cancel)?
    };
    let mut analysis_warnings = Vec::new();
    let rows: Box<dyn ExactSizeIterator<Item = heap_analyzer::dense::AnalysisRow> + '_> = if staged
    {
        staged_graph::analyze(
            mapped,
            graph.roots,
            sizes,
            temporary.parent().unwrap_or(Path::new(".")),
            cancel,
        )?
    } else {
        graph.out_offsets = vec![0; n + 1];
        graph.in_offsets = vec![0; n + 1];
        for (index, edge) in mapped.iter()?.enumerate() {
            let edge = edge?;
            if index % BUILD_STEP == 0 {
                check(cancel)?;
            }
            if edge.strength == EdgeStrength::Strong
                && edge.source != UNKNOWN
                && edge.target != UNKNOWN
            {
                graph.out_offsets[edge.source as usize + 1] += 1;
                graph.in_offsets[edge.target as usize + 1] += 1;
            }
        }
        for i in 0..n {
            if i % BUILD_STEP == 0 {
                check(cancel)?;
            }
            graph.out_offsets[i + 1] += graph.out_offsets[i];
            graph.in_offsets[i + 1] += graph.in_offsets[i];
        }
        let strong =
            usize::try_from(graph.out_offsets[n]).map_err(|_| invalid("strong CSR too large"))?;
        graph.out_targets = vec![0; strong];
        graph.in_sources = vec![0; strong];
        for (index, edge) in mapped.iter()?.enumerate() {
            let edge = edge?;
            if index % BUILD_STEP == 0 {
                check(cancel)?;
            }
            if edge.strength == EdgeStrength::Strong
                && edge.source != UNKNOWN
                && edge.target != UNKNOWN
            {
                let cursor = &mut graph.out_offsets[edge.source as usize];
                graph.out_targets[*cursor as usize] = edge.target;
                *cursor += 1;
                let cursor = &mut graph.in_offsets[edge.target as usize];
                graph.in_sources[*cursor as usize] = edge.source;
                *cursor += 1;
            }
        }
        graph.out_offsets.rotate_right(1);
        graph.in_offsets.rotate_right(1);
        graph.out_offsets[0] = 0;
        graph.in_offsets[0] = 0;
        drop(mapped);
        check(cancel)?;

        Box::new(
            heap_analyzer::dense::import_rows(graph, cancel).map_err(|error| {
                if matches!(error, heap_analyzer::AnalysisError::Cancelled) {
                    crate::SnapshotError::Cancelled
                } else {
                    crate::SnapshotError::Analysis(error)
                }
            })?,
        )
    };
    if rows.len() != n {
        return Err(invalid("analysis row count mismatch"));
    }
    if dangling != 0 {
        analysis_warnings.push(format!("{dangling} dangling reference(s) retained in reference indexes and excluded from analysis"));
    }
    if missing_roots != 0 {
        analysis_warnings.push(format!(
            "{missing_roots} missing root object(s) excluded from analysis"
        ));
    }
    let analysis_section = section(file, n as u64, ANALYSIS_SIZE)?;
    for (i, (parent, retained)) in rows.enumerate() {
        if i % BUILD_STEP == 0 {
            check(cancel)?;
        }
        let mut b = [0; 16];
        b[..4].copy_from_slice(&parent.unwrap_or(u32::MAX).to_le_bytes());
        b[4] = u8::from(retained.is_some());
        b[8..16].copy_from_slice(&retained.unwrap_or(0).to_le_bytes());
        file.write_all(&b)?;
    }
    let mut histogram: Vec<HistogramRow> = histogram
        .into_iter()
        .map(|((class, primitive, kind), (count, shallow_size))| {
            let class_name = match class {
                Some(id) => metadata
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
    if unknown_count != 0 {
        metadata.warnings.push(format!("{unknown_count} object(s) have unknown class identity; histogram class_id 0 is a sentinel, primitive array names describe element type only"));
    }
    Ok(SnapshotDirectory {
        metadata,
        objects: object_section,
        class_objects,
        class_buckets,
        edges: edge_section,
        out_offsets,
        out_edges: out_body,
        in_offsets,
        in_edges: in_body,
        analysis: analysis_section,
        analysis_warnings,
        histogram,
    })
}

#[cfg(test)]
fn read_graph_columns<R: Read + Seek>(
    source: &mut R,
    objects: &Section,
    cancel: &dyn Fn() -> bool,
) -> Result<DenseGraph> {
    read_columns(source, objects, cancel, |_, _| Ok(()))
}

// Read the fixed-width object section in bounded blocks.
fn read_columns<R: Read + Seek>(
    source: &mut R,
    objects: &Section,
    cancel: &dyn Fn() -> bool,
    mut visit_class: impl FnMut(usize, u64) -> Result<()>,
) -> Result<DenseGraph> {
    check(cancel)?;
    if objects.width != OBJECT_SIZE
        || objects.count >= u64::from(u32::MAX)
        || objects.offset < HEADER_SIZE
    {
        return Err(invalid("invalid object section for graph-column readback"));
    }
    let end = objects.end()?;
    if end > source.seek(SeekFrom::End(0))? {
        return Err(invalid("object section readback exceeds file length"));
    }
    let count = usize::try_from(objects.count)
        .map_err(|_| invalid("object readback count exceeds platform capacity"))?;
    let mut graph = DenseGraph {
        addresses: Vec::with_capacity(count),
        shallow_sizes: Vec::with_capacity(count),
        ..DenseGraph::default()
    };
    if count == 0 {
        return Ok(graph);
    }
    source.seek(SeekFrom::Start(objects.offset))?;
    const BLOCK_OBJECTS: usize = 4096;
    let mut buffer = vec![0u8; count.min(BLOCK_OBJECTS) * OBJECT_SIZE as usize];
    let mut remaining = count;
    let mut previous = None;
    while remaining != 0 {
        check(cancel)?;
        let take = remaining.min(BLOCK_OBJECTS);
        let bytes = &mut buffer[..take * OBJECT_SIZE as usize];
        source.read_exact(bytes)?;
        for object in bytes.chunks_exact(OBJECT_SIZE as usize) {
            // These are the persisted little-endian columns, not Rust layout.
            let address = u64_at(object, 0);
            if address == 0 || previous.is_some_and(|previous| previous >= address) {
                return Err(invalid("invalid object address order in graph readback"));
            }
            previous = Some(address);
            visit_class(graph.addresses.len(), u64_at(object, 8))?;
            graph.addresses.push(address);
            graph.shallow_sizes.push(u64_at(object, 48));
        }
        remaining -= take;
    }
    check(cancel)?;
    Ok(graph)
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
// Each cursor is bounded by the total number of mapped edges, even when
// all parallel references belong to a single object. Persisted words stay u64.
trait IndexWord: Default + Copy + TryFrom<usize> + Into<u64> + From<u8> + std::ops::AddAssign {}
impl IndexWord for u32 {}
impl IndexWord for u64 {}
fn write_indexes<T: IndexWord>(
    file: &mut BufWriter<File>,
    mapped: &mut Column<MappedEdge>,
    n: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<(Section, Section, Section, Section)> {
    T::try_from(mapped.len()).map_err(|_| invalid("CSR index width overflow"))?;
    let mut out_counts = vec![T::default(); n + 1];
    let mut in_counts = vec![T::default(); n + 1];
    for (index, edge) in mapped.iter()?.enumerate() {
        let edge = edge?;
        if index % BUILD_STEP == 0 {
            check(cancel)?;
        }
        if edge.source != UNKNOWN {
            out_counts[edge.source as usize + 1] += T::from(1u8);
        }
        if edge.target != UNKNOWN {
            in_counts[edge.target as usize + 1] += T::from(1u8);
        }
    }
    for i in 0..n {
        if i % BUILD_STEP == 0 {
            check(cancel)?;
        }
        let out = out_counts[i];
        out_counts[i + 1] += out;
        let incoming = in_counts[i];
        in_counts[i + 1] += incoming;
    }
    // Write one direction at a time. Offsets reach disk before becoming
    // cursors. Edge IDs fit in 32 bits for most inputs, but the on-disk
    // references always use u64 (including dumps with > 2^32 edges).
    let out_offsets = write_numbers(file, &out_counts, cancel)?;
    let out_body = write_edge_body(file, mapped, &mut out_counts, |e| e.source, cancel)?;
    let in_offsets = write_numbers(file, &in_counts, cancel)?;
    let in_body = write_edge_body(file, mapped, &mut in_counts, |e| e.target, cancel)?;
    Ok((out_offsets, out_body, in_offsets, in_body))
}
fn write_edge_body<T: IndexWord>(
    file: &mut BufWriter<File>,
    mapped: &mut Column<MappedEdge>,
    cursors: &mut [T],
    endpoint: impl Fn(MappedEdge) -> u32,
    cancel: &dyn Fn() -> bool,
) -> Result<Section> {
    let total: u64 = (*cursors
        .last()
        .ok_or_else(|| invalid("missing CSR sentinel"))?)
    .into();
    let size = usize::try_from(total).map_err(|_| invalid("CSR too large"))?;
    let body = section(file, total, 8)?;
    let mut indices = vec![T::default(); size];
    for (index, edge) in mapped.iter()?.enumerate() {
        if index.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        let node = endpoint(edge?);
        if node != UNKNOWN {
            let cursor = &mut cursors[node as usize];
            indices[(*cursor).into() as usize] =
                T::try_from(index).map_err(|_| invalid("CSR edge ID overflow"))?;
            *cursor += T::from(1u8);
        }
    }
    for (i, edge) in indices.into_iter().enumerate() {
        if i.is_multiple_of(65536) {
            check(cancel)?;
        }
        file.write_all(&edge.into().to_le_bytes())?;
    }
    Ok(body)
}

fn write_numbers<T: IndexWord>(
    file: &mut BufWriter<File>,
    values: &[T],
    cancel: &dyn Fn() -> bool,
) -> Result<Section> {
    let section = section(file, values.len() as u64, 8)?;
    for (i, v) in values.iter().enumerate() {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        file.write_all(&(*v).into().to_le_bytes())?;
    }
    Ok(section)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::MappedEdge;
    #[test]
    fn mapped_endpoints_stay_within_twelve_bytes_per_raw_edge() {
        // This construction-only buffer replaces raw EdgeFact values before CSR
        // allocation. Growing it to raw-address width defeats that memory bound.
        assert!(std::mem::size_of::<MappedEdge>() <= 12);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod address_index_tests {
    use super::AddressIndex;
    use std::{cell::Cell, collections::HashMap};
    fn random(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }
    #[test]
    fn compact_directory_matches_random_state_hashmap_across_full_u64_and_skew() {
        let mut rng = 0x9e3779b97f4a7c15;
        let mut uniform: Vec<u64> = (0..8192).map(|_| random(&mut rng)).collect();
        uniform.extend([0, u64::MAX]);
        uniform.sort_unstable();
        uniform.dedup();
        let mut concentrated: Vec<u64> = (0..8192).map(|i| 0x300000000 + i * 8).collect();
        concentrated.push(u64::MAX);
        for addresses in [
            vec![],
            vec![u64::MAX],
            vec![0, 1, 3, 1 << 32, 1 << 63, u64::MAX - 1, u64::MAX],
            (0..8192).map(|i| 1024 + i * 8).collect(),
            (0..8192).map(|i| u64::MAX - 100000 + i * 8).collect(),
            concentrated,
            uniform,
        ] {
            let reference: HashMap<u64, u32> = addresses
                .iter()
                .enumerate()
                .map(|(id, &a)| (a, id as u32))
                .collect();
            let index = AddressIndex::new(&addresses, &|| false).unwrap();
            assert!(index.offsets.len() <= 65537);
            if addresses.is_empty() {
                assert!(index.offsets.is_empty());
            }
            if addresses.len() == 1 {
                assert_eq!(index.offsets.len(), 3);
            }
            for &address in &addresses {
                assert_eq!(index.get(address), reference.get(&address).copied());
                assert_eq!(
                    index.get(address.wrapping_add(1)),
                    reference.get(&address.wrapping_add(1)).copied()
                );
            }
            for _ in 0..10000 {
                let address = random(&mut rng);
                assert_eq!(index.get(address), reference.get(&address).copied());
            }
            for address in [0, 1, u64::MAX - 1, u64::MAX] {
                assert_eq!(index.get(address), reference.get(&address).copied());
            }
        }
    }
    #[test]
    fn address_directory_build_is_cancellable_and_adapts_to_tiny_snapshots() {
        let addresses: Vec<u64> = (0..20000).map(|i| i * 16).collect();
        assert!(matches!(
            AddressIndex::new(&addresses, &|| true),
            Err(crate::SnapshotError::Cancelled)
        ));
        let calls = Cell::new(0);
        assert!(matches!(
            AddressIndex::new(&addresses, &|| {
                let n = calls.get();
                calls.set(n + 1);
                n >= 3
            }),
            Err(crate::SnapshotError::Cancelled)
        ));
        for count in 1..64 {
            let values: Vec<u64> = (0..count).map(|i| u64::MAX - 1000 + i * 8).collect();
            let index = AddressIndex::new(&values, &|| false).unwrap();
            assert_eq!(
                index.offsets.len(),
                (1usize << (usize::BITS - values.len().leading_zeros())) + 1
            );
        }
    }
    #[test]
    #[ignore = "local release address-mapping microbenchmark; not dump performance"]
    fn address_mapping_release_microbenchmark() {
        use std::{hint::black_box, time::Instant};
        let n = 262144usize;
        let mut state = 0x123456789abcdef1;
        let dense: Vec<u64> = (0..n).map(|i| 0x300000000 + i as u64 * 8).collect();
        let high: Vec<u64> = (0..n)
            .map(|i| u64::MAX - (n as u64 + 1) * 32 + i as u64 * 32)
            .collect();
        let clustered: Vec<u64> = (0..n)
            .map(|i| 0x300000000 + (i as u64 / 8) * 8192 + (i as u64 % 8) * 24)
            .collect();
        let mut outlier = clustered.clone();
        outlier.push(u64::MAX);
        let mut uniform: Vec<u64> = (0..n).map(|_| random(&mut state)).collect();
        uniform.extend([0, u64::MAX]);
        uniform.sort_unstable();
        uniform.dedup();
        let mut hostile: Vec<u64> = (0..n).map(|i| i as u64 * 2).collect();
        hostile.push(u64::MAX);
        println!(
            "case,n,queries,hashmap_capacity,radix_bytes,hash_build_ns,radix_build_ns,round,hash_lookup_ns,radix_lookup_ns"
        );
        for (name, addresses) in [
            ("dense", dense),
            ("high-uniform", high),
            ("h2-clustered", clustered),
            ("h2-clustered-outlier", outlier),
            ("full-u64-random", uniform),
            ("adversarial-concentrated", hostile),
        ] {
            let start = Instant::now();
            let mut reference = HashMap::with_capacity(addresses.len());
            for (id, &a) in addresses.iter().enumerate() {
                reference.insert(a, id as u32);
            }
            let hash_build = start.elapsed().as_nanos();
            let start = Instant::now();
            let index = AddressIndex::new(&addresses, &|| false).unwrap();
            let radix_build = start.elapsed().as_nanos();
            let queries: Vec<u64> = (0..n * 2)
                .map(|i| {
                    let hit = addresses[(random(&mut state) as usize) % addresses.len()];
                    if i % 2 == 0 {
                        hit
                    } else if name == "full-u64-random" {
                        random(&mut state)
                    } else {
                        hit.wrapping_add(1)
                    }
                })
                .collect();
            // Validate every hit/miss before timing; no checksum-only correctness.
            for &query in &queries {
                assert_eq!(index.get(query), reference.get(&query).copied());
            }
            let hash_lookup = || {
                let start = Instant::now();
                let mut sum = 0u64;
                for &q in &queries {
                    sum = sum.wrapping_add(
                        black_box(reference.get(&black_box(q)).copied()).unwrap_or(u32::MAX) as u64,
                    );
                }
                black_box(sum);
                (start.elapsed().as_nanos(), sum)
            };
            let radix_lookup = || {
                let start = Instant::now();
                let mut sum = 0u64;
                for &q in &queries {
                    sum =
                        sum.wrapping_add(
                            black_box(index.get(black_box(q))).unwrap_or(u32::MAX) as u64
                        );
                }
                black_box(sum);
                (start.elapsed().as_nanos(), sum)
            };
            for round in 0..3 {
                let (h, r) = if round % 2 == 0 {
                    (hash_lookup(), radix_lookup())
                } else {
                    let r = radix_lookup();
                    let h = hash_lookup();
                    (h, r)
                };
                assert_eq!(h.1, r.1);
                println!(
                    "{name},{},{},{},{},{hash_build},{radix_build},{round},{},{}",
                    addresses.len(),
                    queries.len(),
                    reference.capacity(),
                    index.offsets.capacity() * 4,
                    h.0,
                    r.0
                );
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod graph_column_readback_tests {
    use super::*;
    use std::{cell::Cell, io::Cursor};

    struct Source {
        inner: Cursor<Vec<u8>>,
        largest_read: usize,
        reads: usize,
        fail_after: Option<usize>,
    }
    impl Read for Source {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            self.largest_read = self.largest_read.max(bytes.len());
            if self.fail_after == Some(self.reads) {
                return Err(std::io::Error::other("injected readback failure"));
            }
            self.reads += 1;
            self.inner.read(bytes)
        }
    }
    impl Seek for Source {
        fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(from)
        }
    }
    fn encoded(count: usize) -> (Source, Section) {
        let mut bytes = vec![0u8; HEADER_SIZE as usize];
        for index in 0..count {
            bytes.extend_from_slice(&encode_object(&ObjectFact {
                address: u64::MAX - (count - index - 1) as u64 * 16,
                class_address: None,
                record_offset: u64::MAX,
                payload_offset: u64::MAX - 1,
                payload_len: 0,
                array_len: None,
                kind: ObjectKind::Instance,
                primitive_type: None,
                shallow_size: u64::MAX - index as u64,
            }));
        }
        // Bytes after the object section must never enter graph-column decoding.
        bytes.extend_from_slice(b"not another object record");
        (
            Source {
                inner: Cursor::new(bytes),
                largest_read: 0,
                reads: 0,
                fail_after: None,
            },
            Section {
                offset: HEADER_SIZE,
                count: count as u64,
                width: OBJECT_SIZE,
            },
        )
    }
    #[test]
    fn bounded_readback_preserves_little_endian_columns_across_blocks_and_u64_extremes() {
        let count = 4096 + 17;
        let (mut source, section) = encoded(count);
        let graph = read_graph_columns(&mut source, &section, &|| false).unwrap();
        assert_eq!(source.largest_read, 256 * 1024);
        assert_eq!(source.reads, 2);
        assert_eq!(source.inner.position(), section.end().unwrap());
        assert_eq!(graph.addresses.len(), count);
        for index in 0..count {
            assert_eq!(
                graph.addresses[index],
                u64::MAX - (count - index - 1) as u64 * 16
            );
            assert_eq!(graph.shallow_sizes[index], u64::MAX - index as u64);
        }
        assert!(
            graph.roots.is_empty() && graph.out_offsets.is_empty() && graph.in_offsets.is_empty()
        );
    }
    #[test]
    fn malformed_sections_truncation_and_read_errors_are_typed_failures() {
        let (source, section) = encoded(2);
        for bad in [
            Section {
                width: 63,
                ..section.clone()
            },
            Section {
                count: u64::from(u32::MAX),
                ..section.clone()
            },
            Section {
                offset: u64::MAX - 63,
                ..section.clone()
            },
            Section {
                offset: 0,
                ..section.clone()
            },
        ] {
            let mut cursor = Cursor::new(source.inner.get_ref().clone());
            assert!(matches!(
                read_graph_columns(&mut cursor, &bad, &|| false),
                Err(crate::SnapshotError::Invalid(_))
            ));
        }
        let mut truncated =
            Cursor::new(source.inner.get_ref()[..section.end().unwrap() as usize - 1].to_vec());
        assert!(matches!(
            read_graph_columns(&mut truncated, &section, &|| false),
            Err(crate::SnapshotError::Invalid(_))
        ));
        let (mut source, section) = encoded(4097);
        source.fail_after = Some(1);
        assert!(matches!(
            read_graph_columns(&mut source, &section, &|| false),
            Err(crate::SnapshotError::Io(_))
        ));
    }
    #[test]
    fn empty_and_cancellation_paths_do_not_read_past_their_boundary() {
        let (mut empty, section) = encoded(0);
        let graph = read_graph_columns(&mut empty, &section, &|| false).unwrap();
        assert!(graph.addresses.is_empty() && graph.shallow_sizes.is_empty());
        assert_eq!(empty.reads, 0);
        assert!(matches!(
            read_graph_columns(&mut empty, &section, &|| true),
            Err(crate::SnapshotError::Cancelled)
        ));
        let (mut source, section) = encoded(4097);
        let calls = Cell::new(0usize);
        assert!(matches!(
            read_graph_columns(&mut source, &section, &|| {
                let previous = calls.get();
                calls.set(previous + 1);
                previous >= 2
            }),
            Err(crate::SnapshotError::Cancelled)
        ));
        assert_eq!(source.reads, 1);
    }
    #[test]
    fn invalid_address_order_is_rejected_before_address_index_construction() {
        for address in [0, u64::MAX - 16] {
            let (mut source, section) = encoded(2);
            let second = (section.offset + OBJECT_SIZE) as usize;
            source.inner.get_mut()[second..second + 8].copy_from_slice(&address.to_le_bytes());
            assert!(matches!(
                read_graph_columns(&mut source, &section, &|| false),
                Err(crate::SnapshotError::Invalid(_))
            ));
        }
    }
    #[test]
    fn independent_file_description_does_not_move_buffered_writer_cursor() {
        let path = std::env::temp_dir().join(format!(
            "heap-graph-columns-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _cleanup = Cleanup(Some(path.clone()));
        let (source, section) = encoded(3);
        let bytes = source.inner.into_inner();
        let mut output = BufWriter::with_capacity(
            31,
            OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap(),
        );
        output.write_all(&bytes).unwrap();
        output.flush().unwrap();
        let writer_position = output.stream_position().unwrap();
        let mut independent = File::open(&path).unwrap();
        let graph = read_graph_columns(&mut independent, &section, &|| false).unwrap();
        assert_eq!(graph.addresses.last(), Some(&u64::MAX));
        assert_eq!(output.stream_position().unwrap(), writer_position);
        output.write_all(b"tail").unwrap();
        output.flush().unwrap();
        let mut expected = bytes;
        expected.extend_from_slice(b"tail");
        assert_eq!(fs::read(&path).unwrap(), expected);
    }
    #[test]
    fn readback_failure_cleans_unpublished_temporary_and_preserves_existing_results() {
        struct TestDirectory(PathBuf);
        impl Drop for TestDirectory {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let directory = TestDirectory(std::env::temp_dir().join(format!(
            "heap-readback-failure-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        )));
        fs::create_dir(&directory.0).unwrap();
        let source = directory.0.join("heap.hprof");
        let destination = directory.0.join("new.heap");
        let old = directory.0.join("old.heap");
        fs::write(&old, b"old result is immutable").unwrap();
        let mut heap = vec![0x23];
        heap.extend_from_slice(&1u64.to_be_bytes());
        heap.extend_from_slice(&0u32.to_be_bytes());
        heap.extend_from_slice(&1u32.to_be_bytes());
        heap.push(8);
        heap.push(7);
        let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
        bytes.extend_from_slice(&8u32.to_be_bytes());
        bytes.extend_from_slice(&0u64.to_be_bytes());
        bytes.push(0x0c);
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&(heap.len() as u32).to_be_bytes());
        let record = bytes.len() as u64;
        bytes.extend_from_slice(&heap);
        fs::write(&source, &bytes).unwrap();
        let object_end = HEADER_SIZE + bytes.len() as u64 + OBJECT_SIZE;
        let dump = CompactDump {
            header: heap_model::Header {
                version: "JAVA PROFILE 1.0.2".into(),
                id_size: 8,
                timestamp_ms: 0,
            },
            snapshots: vec![CompactSnapshot {
                objects: vec![
                    ObjectFact {
                        address: 1,
                        class_address: None,
                        record_offset: record,
                        payload_offset: bytes.len() as u64 - 1,
                        payload_len: 1,
                        array_len: Some(1),
                        kind: ObjectKind::PrimitiveArray,
                        primitive_type: Some(8),
                        shallow_size: 24,
                    }
                    .into(),
                ],
                ..CompactSnapshot::default()
            }],
        };
        let injected = Cell::new(false);
        let result = SnapshotFile::create(
            &destination,
            &source,
            &format!("{:x}", Sha256::digest(&bytes)),
            dump,
            &|| {
                if !injected.get() {
                    for entry in fs::read_dir(&directory.0).unwrap() {
                        let path = entry.unwrap().path();
                        if path
                            .extension()
                            .is_some_and(|extension| extension == "partial")
                            && fs::metadata(&path).unwrap().len() == object_end
                        {
                            // This checkpoint is after flush, before graph-column reading.
                            File::options()
                                .write(true)
                                .open(path)
                                .unwrap()
                                .set_len(object_end - 1)
                                .unwrap();
                            injected.set(true);
                        }
                    }
                }
                false
            },
        );
        assert!(injected.get());
        assert!(
            matches!(result, Err(crate::SnapshotError::Invalid(message)) if message.contains("readback exceeds file length"))
        );
        assert!(!destination.exists());
        assert_eq!(fs::read(&old).unwrap(), b"old result is immutable");
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 2);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod staged_tests {
    use super::*;
    use std::cell::Cell;

    struct Directory(PathBuf);
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> (Directory, PathBuf, Vec<u8>) {
        let directory = Directory(std::env::temp_dir().join(format!(
            "heap-stage-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        )));
        fs::create_dir(&directory.0).unwrap();
        let source = directory.0.join("heap.hprof");
        let mut bytes = b"JAVA PROFILE 1.0.2\0".to_vec();
        bytes.extend_from_slice(&8u32.to_be_bytes());
        bytes.extend_from_slice(&0u64.to_be_bytes());
        let mut heap = vec![0x23];
        heap.extend_from_slice(&1u64.to_be_bytes());
        heap.extend_from_slice(&0u32.to_be_bytes());
        heap.extend_from_slice(&1u32.to_be_bytes());
        heap.extend_from_slice(&[8, 7]);
        bytes.push(0x0c);
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&(heap.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&heap);
        fs::write(&source, &bytes).unwrap();
        (directory, source, bytes)
    }
    #[test]
    fn spilled_snapshot_is_byte_identical_with_parallel_dangling_and_cyclic_edges() {
        let (directory, source, mut bytes) = fixture();
        // Replace the single heap body with shuffled array objects and one root.
        bytes.truncate(31);
        let mut heap = vec![0xff];
        heap.extend(8u64.to_be_bytes());
        for id in [8u64, 4, 6, 3, 5, 1, 7, 2] {
            heap.push(0x22);
            heap.extend(id.to_be_bytes());
            heap.extend(0u32.to_be_bytes());
            heap.extend(4u32.to_be_bytes());
            heap.extend(99u64.to_be_bytes());
            for target in [id % 8 + 1, 1, 0, 1] {
                heap.extend(target.to_be_bytes());
            }
        }
        bytes.push(0x0c);
        bytes.extend(0u32.to_be_bytes());
        bytes.extend((heap.len() as u32).to_be_bytes());
        bytes.extend(heap);
        fs::write(&source, &bytes).unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let baseline = directory.0.join("baseline.heap");
        let dump =
            heap_parser::compact::scan_file_for_native_storage_with_control(&source, &|| false)
                .unwrap();
        SnapshotFile::create(&baseline, &source, &hash, dump, &|| false).unwrap();
        let dest = directory.0.join("external.heap");
        let builder = SnapshotBuilder::stage(&dest, &source, &|| false).unwrap();
        let dump = heap_parser::compact::scan_for_writer_with_limit(
            builder.raw_path(),
            builder.raw_offset(),
            builder.source_size(),
            2,
            &directory.0,
            2,
            &|| false,
        )
        .unwrap();
        assert!(dump.snapshots[0].edges.is_spilled() && dump.snapshots[0].objects.is_spilled());
        builder.finish_native(dump, &|| false).unwrap();
        assert_eq!(fs::read(baseline).unwrap(), fs::read(dest).unwrap());
    }

    #[test]
    fn staged_raw_is_exact_private_and_finishes_without_original_source() {
        let (directory, source, bytes) = fixture();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let dump =
            heap_parser::compact::scan_file_for_native_storage_with_control(&source, &|| false)
                .unwrap();
        let legacy = directory.0.join("legacy.heap");
        SnapshotFile::create(&legacy, &source, &hash, dump.clone(), &|| false).unwrap();
        let destination = directory.0.join("staged.heap");
        let builder = SnapshotBuilder::stage(&destination, &source, &|| false).unwrap();
        let partial = builder.raw_path().to_path_buf();
        assert_eq!(builder.source_sha256(), hash);
        assert_eq!(builder.source_size(), bytes.len() as u64);
        assert_eq!(
            &fs::read(&partial).unwrap()[builder.raw_offset() as usize..],
            bytes
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&partial).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::remove_file(&source).unwrap();
        let file = builder.finish(dump, &|| false).unwrap();
        assert_eq!(file.metadata().source_sha256, hash);
        assert_eq!(file.snapshot(0).unwrap().object_count(), 1);
        drop(file);
        assert!(!partial.exists());
        assert_eq!(fs::read(legacy).unwrap(), fs::read(destination).unwrap());
    }
    #[test]
    fn altered_private_raw_is_rejected_before_any_index_append() {
        for change in 0..3 {
            let (directory, source, bytes) = fixture();
            let dump =
                heap_parser::compact::scan_file_for_native_storage_with_control(&source, &|| false)
                    .unwrap();
            let destination = directory.0.join("result.heap");
            let builder = SnapshotBuilder::stage(&destination, &source, &|| false).unwrap();
            let partial = builder.raw_path().to_path_buf();
            match change {
                0 => {
                    // Same-length content modification.
                    let mut file = OpenOptions::new().write(true).open(&partial).unwrap();
                    file.seek(SeekFrom::Start(HEADER_SIZE)).unwrap();
                    file.write_all(b"X").unwrap();
                    file.sync_all().unwrap();
                }
                1 => {
                    OpenOptions::new()
                        .write(true)
                        .open(&partial)
                        .unwrap()
                        .set_len(HEADER_SIZE + bytes.len() as u64 - 1)
                        .unwrap();
                }
                _ => {
                    // A replacement with identical bytes and mtime must still fail on Unix inode identity.
                    let replacement = directory.0.join("replacement");
                    fs::write(&replacement, fs::read(&partial).unwrap()).unwrap();
                    let modified = fs::metadata(&partial).unwrap().modified().unwrap();
                    OpenOptions::new()
                        .write(true)
                        .open(&replacement)
                        .unwrap()
                        .set_times(fs::FileTimes::new().set_modified(modified))
                        .unwrap();
                    fs::remove_file(&partial).unwrap();
                    fs::rename(&replacement, &partial).unwrap();
                }
            }
            let result = builder.finish(dump, &|| false);
            // Platforms without inode identity still reject changed content or length;
            // identical-byte replacements are semantically harmless on those platforms.
            if change < 2 || cfg!(unix) {
                assert!(matches!(result, Err(crate::SnapshotError::Invalid(_))));
                assert!(!destination.exists());
            }
            assert!(!partial.exists());
        }
    }
    #[test]
    fn stage_drop_cancel_and_source_mutation_remove_unpublished_files() {
        let (directory, source, _) = fixture();
        let destination = directory.0.join("staged.heap");
        let builder = SnapshotBuilder::stage(&destination, &source, &|| false).unwrap();
        let partial = builder.raw_path().to_path_buf();
        drop(builder);
        assert!(!partial.exists() && !destination.exists());
        let calls = Cell::new(0);
        let result = SnapshotBuilder::stage(&destination, &source, &|| {
            let count = calls.get();
            calls.set(count + 1);
            count >= 2
        });
        assert!(matches!(result, Err(crate::SnapshotError::Cancelled)));
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
        let changed = Cell::new(false);
        let result = SnapshotBuilder::stage(&destination, &source, &|| {
            if !changed.replace(true) {
                fs::write(&source, b"changed").unwrap();
            }
            false
        });
        // Mutating before opening is a coherent new source, so this alone is accepted.
        drop(result);
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
        let calls = Cell::new(0);
        let result = SnapshotBuilder::stage(&destination, &source, &|| {
            let count = calls.get();
            calls.set(count + 1);
            if count == 1 {
                fs::write(&source, b"different length during copying").unwrap();
            }
            false
        });
        assert!(matches!(result, Err(crate::SnapshotError::Invalid(_))));
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    }
}
