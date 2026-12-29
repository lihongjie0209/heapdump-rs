use crate::blocks::Encoder;
mod adjacency;
mod staged_graph;
mod stream;

use crate::{Result, SnapshotFile, SnapshotFileMetadata, check, format::*, invalid};
use heap_model::{HistogramRow, compact::*};
use heap_parser::compact::PhaseTimer;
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
use crate::{ExternalSource, source::SourceStamp};
// For large copies the coordinator reads and writes while one worker hashes
// the preceding block. Only two buffers exist. The worker always receives
// exactly the bytes already written, in order, including short reads.
fn copy_overlapped(
    input: &mut impl Read,
    output: &mut impl Write,
    cancel: &dyn Fn() -> bool,
) -> Result<(u64, Sha256)> {
    use std::sync::mpsc::sync_channel;
    const BLOCK: usize = 1024 * 1024;
    std::thread::scope(|scope| {
        let (send, blocks) = sync_channel::<(Vec<u8>, usize)>(1);
        let (recycle, buffers) = sync_channel(2);
        let worker = std::thread::Builder::new()
            .name("heap-copy-sha256".into())
            .spawn_scoped(scope, move || {
                let mut hash = Sha256::new();
                for (buf, len) in blocks {
                    hash.update(&buf[..len]);
                    if recycle.send(buf).is_err() {
                        break;
                    }
                }
                hash
            })?;
        let result = (|| {
            let mut initial = (0..2).map(|_| vec![0u8; BLOCK]);
            let mut copied = 0u64;
            loop {
                check(cancel)?;
                let mut buf = match initial.next() {
                    Some(b) => b,
                    None => buffers.recv().map_err(|_| invalid("hash worker stopped"))?,
                };
                let len = input.read(&mut buf)?;
                if len == 0 {
                    break;
                }
                output.write_all(&buf[..len])?;
                copied = copied
                    .checked_add(len as u64)
                    .ok_or_else(|| invalid("source size overflow"))?;
                send.send((buf, len))
                    .map_err(|_| invalid("hash worker stopped"))?;
            }
            Ok::<_, crate::SnapshotError>(copied)
        })();
        drop(send);
        let hash = worker.join().map_err(|_| invalid("hash worker panicked"))?;
        Ok((result?, hash))
    })
}

/// A private native container with an external or embedded HPROF.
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
    external: Option<ExternalSource>,
}
impl SnapshotBuilder {
    /// Copy and hash the source once into a private sibling of the destination.
    /// The source may be removed after this returns; subsequent parsing uses `raw_path`.
    pub fn stage(path: &Path, source: &Path, cancel: &dyn Fn() -> bool) -> Result<Self> {
        Self::stage_impl(path, source, cancel, None)
    }
    pub fn quick(path: &Path, binding: &ExternalSource, cancel: &dyn Fn() -> bool) -> Result<Self> {
        Self::stage_impl(path, binding.path(), cancel, Some(binding.clone()))
    }
    fn stage_impl(
        path: &Path,
        source: &Path,
        cancel: &dyn Fn() -> bool,
        external: Option<ExternalSource>,
    ) -> Result<Self> {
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
        let mut timer = PhaseTimer::start();
        let actual = if let Some(binding) = &external {
            binding.check_stamp()?;
            String::new()
        } else {
            let (copied, digest) = if source_size >= 64 * 1024 * 1024 {
                copy_overlapped(&mut input, &mut output, cancel)?
            } else {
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
                (copied, digest)
            };
            if copied != source_size {
                return Err(invalid("source changed while copying"));
            }
            format!("{:x}", digest.finalize())
        };
        if SourceStamp::read(&input.metadata()?)? != before
            || SourceStamp::read(&fs::metadata(source)?)? != before
        {
            return Err(invalid("source changed while copying"));
        }
        output.flush()?;
        check(cancel)?;
        if external.is_none() {
            timer.mark("copy-hash");
        }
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
            external,
        })
    }

    /// HPROF input for the parser, embedded or external.
    pub fn raw_path(&self) -> &Path {
        self.external
            .as_ref()
            .map_or(&self.temporary, ExternalSource::path)
    }
    pub fn scratch_dir(&self) -> &Path {
        self.temporary.parent().unwrap_or(Path::new("."))
    }
    /// Start of the HPROF in raw_path().
    pub fn raw_offset(&self) -> u64 {
        if self.external.is_some() {
            0
        } else {
            HEADER_SIZE
        }
    }
    /// Complete source length in bytes.
    pub fn source_size(&self) -> u64 {
        self.source_size
    }
    /// SHA-256 of the embedded bytes, empty for a quick index.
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
            external,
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
        let quick = external.is_some();
        let version = if quick { QUICK_VERSION } else { VERSION };
        if let Some(binding) = &external {
            binding.check_stamp()?;
        }
        if output.stream_position()? != HEADER_SIZE + if quick { 0 } else { source_size } {
            return Err(invalid("private raw section length changed"));
        }
        let metadata = SnapshotFileMetadata {
            schema_version: version,
            external,
            source_name,
            source_sha256: actual,
            source_size,
            snapshot_count: dump.snapshots.len(),
        };
        let mut directory = Directory {
            metadata,
            header: dump.header,
            raw: Section {
                offset: if quick { 0 } else { HEADER_SIZE },
                count: source_size,
                width: 1,
                blocks: None,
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
        footer[8..12].copy_from_slice(&version.to_le_bytes());
        footer[16..24].copy_from_slice(&toc_offset.to_le_bytes());
        footer[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
        footer[32..64].copy_from_slice(&Sha256::digest(&toc));
        output.write_all(&footer)?;
        let mut header = [0; 64];
        header[..8].copy_from_slice(if quick { QUICK_MAGIC } else { MAGIC });
        header[8..12].copy_from_slice(&version.to_le_bytes());
        header[16..24].copy_from_slice(&toc_offset.to_le_bytes());
        header[24..32].copy_from_slice(&(toc.len() as u64).to_le_bytes());
        header[32..40].copy_from_slice(&directory.raw.offset.to_le_bytes());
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
// The target needs one extra state for a dangling reference. With at most
// 2^31-1 objects, target+1 fits in 31 bits (UNKNOWN wraps to zero). Keep
// source in the low half so consecutive records usually have tiny deltas.
const NARROW_OBJECT_LIMIT: usize = i32::MAX as usize;
fn mapped_column(dir: Option<&Path>, limit: usize, objects: usize) -> Column<MappedEdge> {
    if objects <= NARROW_OBJECT_LIMIT {
        Column::packed::<1>(dir, limit)
    } else {
        Column::packed::<2>(dir, limit)
    }
}
fn scan_mapped(
    mapped: &mut Column<MappedEdge>,
    cancel: &dyn Fn() -> bool,
    mut visit: impl FnMut(usize, MappedEdge) -> Result<()>,
) -> Result<()> {
    mapped.try_for_each_block(|start, block| {
        check(cancel)?;
        for (i, &e) in block.iter().enumerate() {
            visit(start + i, e)?;
        }
        Ok(())
    })
}
impl heap_parser::compact::spill::SpillWords<1> for MappedEdge {
    fn words(self) -> [u64; 1] {
        let target = self.target.wrapping_add(1);
        debug_assert!(target <= i32::MAX as u32);
        [u64::from(self.source)
            | (u64::from(target) << 32)
            | (u64::from(self.strength == EdgeStrength::Weak) << 63)]
    }

    fn from_words([word]: [u64; 1]) -> std::io::Result<Self> {
        Ok(Self {
            source: word as u32,
            target: ((word >> 32) as u32 & i32::MAX as u32).wrapping_sub(1),
            strength: if word >> 63 == 0 {
                EdgeStrength::Strong
            } else {
                EdgeStrength::Weak
            },
        })
    }
}
impl heap_parser::compact::spill::SpillWords<2> for MappedEdge {
    fn words(self) -> [u64; 2] {
        [
            u64::from(self.source),
            u64::from(self.target) | (u64::from(self.strength == EdgeStrength::Weak) << 32),
        ]
    }
    fn from_words([source, target]: [u64; 2]) -> std::io::Result<Self> {
        if source > u64::from(u32::MAX) || target >> 33 != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid mapped edge",
            ));
        }
        Ok(Self {
            source: source as u32,
            target: target as u32,
            strength: if target >> 32 == 0 {
                EdgeStrength::Strong
            } else {
                EdgeStrength::Weak
            },
        })
    }
}
mod ordinal;
mod rank;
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

    let mut timing = PhaseTimer::start();
    let staged =
        (objects.is_spilled() || edges.len() > 1 << 22) && u32::try_from(edges.len()).is_ok();
    let mut graph = DenseGraph::default();
    let mut ranks = rank::Builder::default();
    let mut sizes = Column::new(temporary.parent(), 0);
    let mut membership = Column::new(temporary.parent(), 1 << 20);
    // One ordinal per histogram entry. Class addresses need not be dense.
    let mut histogram = BTreeMap::<(Option<u64>, Option<u8>, u8), (u64, u64, usize)>::new();
    let mut unknown_count = 0u64;
    let mut previous = None;
    let mut object_time = PhaseTimer::start();
    let object_section = stream::write(
        file,
        &mut objects,
        cancel,
        |object| encode_object(&object.to_fact()),
        |_, object| {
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
            ranks.push(object.address);
            if staged {
                sizes.push(object.shallow_size)?;
            } else {
                graph.addresses.push(object.address);
                graph.shallow_sizes.push(object.shallow_size);
            }
            let ordinal = histogram.len();
            let entry = histogram
                .entry((
                    object.class_address(),
                    if unknown { object.primitive_type } else { None },
                    kind,
                ))
                .or_insert((0, 0, ordinal));
            membership.push(if unknown { UNKNOWN } else { entry.2 as u32 })?;
            entry.0 += 1;
            entry.1 = entry
                .1
                .checked_add(object.shallow_size)
                .ok_or_else(|| invalid("histogram size overflow"))?;
            Ok(())
        },
    )?;
    drop(objects);
    file.flush()?;
    check(cancel)?;
    if file.get_ref().metadata()?.len() != object_section.end() {
        return Err(invalid("object section length changed during import"));
    }
    object_time.mark("object-stream");
    let mut class_buckets = Vec::new();
    let mut class_lookup = vec![usize::MAX; histogram.len()];
    let mut known = 0u64;
    for (&(class, _, _), &(count, _, ordinal)) in &histogram {
        if let Some(class_address) = class {
            class_lookup[ordinal] = class_buckets.len();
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
    for (dense, ordinal) in membership.iter()?.enumerate() {
        if dense.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        let ordinal = ordinal?;
        if ordinal == UNKNOWN {
            continue;
        }
        let bucket = *class_lookup
            .get(ordinal as usize)
            .filter(|&&i| i < class_buckets.len())
            .ok_or_else(|| invalid("invalid class ordinal"))?;
        let cursor = &mut class_cursors[bucket];
        let info = &class_buckets[bucket];
        if *cursor >= info.offset + info.count {
            return Err(invalid("class bucket overflow"));
        }
        class_ids[*cursor as usize] = dense as u32;
        *cursor += 1;
    }
    drop(membership);
    if class_cursors
        .iter()
        .zip(&class_buckets)
        .any(|(end, b)| *end != b.offset + b.count)
    {
        return Err(invalid("class bucket underflow"));
    }
    object_time.mark("class-scatter");
    let class_objects = write_numbers(file, &class_ids, cancel)?;
    drop(class_ids);
    drop(class_cursors);
    drop(class_lookup);
    object_time.mark("class-write");
    let ids = ranks.finish(cancel)?;
    timing.mark("objects");
    let mut mapped = mapped_column(
        temporary.parent(),
        if edges.len() > 1 << 22 { 0 } else { 1 << 22 },
        n,
    );
    let mut runs = adjacency::Runs::new(n, edges.len());
    let mut dangling = 0u64;
    let mut missing_targets = 0usize;
    let mut last_source: Option<(u64, u32)> = None;
    let edge_section = stream::write(
        file,
        &mut edges,
        cancel,
        |edge| encode_edge(&edge.to_fact()),
        |index, edge| {
            let source = match last_source {
                Some((address, id)) if address == edge.source => id,
                _ => {
                    let id = ids.get(edge.source).unwrap_or(UNKNOWN);
                    if let Some(active) = &mut runs
                        && !active.begin(index, id)
                    {
                        runs = None;
                    }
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
            Ok(())
        },
    )?;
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
    timing.mark("map");
    let out_runs = runs.is_some();
    let (out_offsets, out_body) = if let Some(runs) = runs {
        runs.write(file, cancel)?
    } else if u32::try_from(mapped.len()).is_ok() {
        write_direction::<u32>(file, &mut mapped, n, |e| e.source, cancel)?
    } else {
        write_direction::<u64>(file, &mut mapped, n, |e| e.source, cancel)?
    };
    timing.mark("outgoing");
    let (in_inline, in_offsets, in_body) = adjacency::incoming(file, &mut mapped, n, cancel)?;
    timing.mark("incoming");
    let mut analysis_warnings = Vec::new();
    let rows: Box<dyn ExactSizeIterator<Item = heap_analyzer::dense::AnalysisRow> + '_> = if staged
    {
        staged_graph::analyze_folded(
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
    timing.mark("analysis");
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
    let mut analysis_section = section(file, n as u64, ANALYSIS_SIZE)?;
    let mut packed = (n >= PACK_MIN).then(|| Encoder::new(analysis_section.offset));
    for (i, (parent, retained)) in rows.enumerate() {
        if i % BUILD_STEP == 0 {
            check(cancel)?;
        }
        let mut b = [0; 16];
        b[..4].copy_from_slice(&parent.unwrap_or(u32::MAX).to_le_bytes());
        b[4] = u8::from(retained.is_some());
        b[8..16].copy_from_slice(&retained.unwrap_or(0).to_le_bytes());
        if let Some(encoder) = packed.as_mut() {
            encoder.push(file, &b)?;
        } else {
            file.write_all(&b)?;
        }
    }
    if let Some(encoder) = packed {
        analysis_section.blocks = Some(encoder.finish(file)?);
    }
    timing.mark("write-analysis");
    let mut histogram: Vec<HistogramRow> = histogram
        .into_iter()
        .map(|((class, primitive, kind), (count, shallow_size, _))| {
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
        out_runs,
        in_inline,
        out_offsets,
        out_edges: out_body,
        in_offsets,
        in_edges: in_body,
        analysis: analysis_section,
        analysis_warnings,
        histogram,
    })
}

fn section(file: &mut BufWriter<File>, count: u64, width: u64) -> Result<Section> {
    let section = Section {
        offset: file.stream_position()?,
        count,
        width,
        blocks: None,
    };
    section.end()?;
    Ok(section)
}
// Each cursor is bounded by the total number of mapped edges, even when
// all parallel references belong to a single object. Persist the same width as the cursor.
trait IndexWord: Default + Copy + TryFrom<usize> + Into<u64> + From<u8> + std::ops::AddAssign {}
impl IndexWord for u32 {}
impl IndexWord for u64 {}
#[cfg(test)]
fn write_indexes<T: IndexWord>(
    file: &mut BufWriter<File>,
    mapped: &mut Column<MappedEdge>,
    n: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<(Section, Section, Section, Section)> {
    T::try_from(mapped.len()).map_err(|_| invalid("CSR index width overflow"))?;
    let (out_offsets, out_body) = write_direction::<T>(file, mapped, n, |e| e.source, cancel)?;
    let (in_offsets, in_body) = write_direction::<T>(file, mapped, n, |e| e.target, cancel)?;
    Ok((out_offsets, out_body, in_offsets, in_body))
}

fn write_direction<T: IndexWord>(
    file: &mut BufWriter<File>,
    mapped: &mut Column<MappedEdge>,
    n: usize,
    endpoint: impl Fn(MappedEdge) -> u32,
    cancel: &dyn Fn() -> bool,
) -> Result<(Section, Section)> {
    let mut counts = vec![T::default(); n + 1];
    for (index, edge) in mapped.iter()?.enumerate() {
        let edge = edge?;
        if index % BUILD_STEP == 0 {
            check(cancel)?;
        }
        let node = endpoint(edge);
        if node != UNKNOWN {
            counts[node as usize + 1] += T::from(1u8);
        }
    }
    write_counted(file, mapped, counts, endpoint, cancel)
}
fn write_counted<T: IndexWord>(
    file: &mut BufWriter<File>,
    mapped: &mut Column<MappedEdge>,
    mut counts: Vec<T>,
    endpoint: impl Fn(MappedEdge) -> u32,
    cancel: &dyn Fn() -> bool,
) -> Result<(Section, Section)> {
    for i in 0..counts.len() - 1 {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        let count = counts[i];
        counts[i + 1] += count;
    }
    let offsets = write_numbers(file, &counts, cancel)?;
    let body = write_edge_body(file, mapped, &mut counts, endpoint, cancel)?;
    Ok((offsets, body))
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
    write_numbers(file, &indices, cancel)
}

const PACK_MIN: usize = 4096;
fn write_numbers<T: IndexWord>(
    file: &mut BufWriter<File>,
    values: &[T],
    cancel: &dyn Fn() -> bool,
) -> Result<Section> {
    let mut section = section(file, values.len() as u64, size_of::<T>() as u64)?;
    if section.width == 4 && values.len() >= PACK_MIN {
        let mut encoder = Encoder::new(section.offset);
        // Pair adjacent IDs before delta encoding. Zero padding in the last
        // word is outside the logical count and never exposed to callers.
        for (i, pair) in values.chunks(2).enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            let word = pair[0].into() | (pair.get(1).copied().unwrap_or_default().into() << 32);
            encoder.push(file, &word.to_le_bytes())?;
        }
        section.blocks = Some(encoder.finish(file)?);
        return Ok(section);
    }
    for (i, v) in values.iter().enumerate() {
        if i % 65536 == 0 {
            check(cancel)?;
        }
        file.write_all(&(*v).into().to_le_bytes()[..size_of::<T>()])?;
    }
    Ok(section)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{EdgeStrength, MappedEdge, NARROW_OBJECT_LIMIT, UNKNOWN, mapped_column};
    #[test]
    fn mapped_spill_crosses_width_limit_and_rewinds() -> std::io::Result<()> {
        let dir = std::env::temp_dir();
        for n in [
            NARROW_OBJECT_LIMIT,
            NARROW_OBJECT_LIMIT + 1,
            u32::MAX as usize - 1,
        ] {
            let mut column = mapped_column(Some(&dir), 0, n);
            let ids = [0, UNKNOWN, n as u32 - 1, 1];
            let expected = (0..2051)
                .map(|i| MappedEdge {
                    source: ids[i % 4],
                    target: ids[(i / 4) % 4],
                    strength: if i % 32 < 16 {
                        EdgeStrength::Strong
                    } else {
                        EdgeStrength::Weak
                    },
                })
                .collect::<Vec<_>>();
            for &e in &expected {
                column.push(e)?;
            }
            assert!(column.is_spilled());
            let stopped = column.try_for_each_block(|start, _| {
                if start > 0 {
                    return Err(std::io::Error::other("stop"));
                }
                Ok(())
            });
            assert_eq!(stopped.unwrap_err().to_string(), "stop");
            let mut scanned = Vec::new();
            column.try_for_each_block(|start, block| {
                assert_eq!(start, scanned.len());
                scanned.extend_from_slice(block);
                Ok::<_, std::io::Error>(())
            })?;
            for actual in [
                scanned,
                column.iter()?.collect::<std::io::Result<Vec<_>>>()?,
            ] {
                assert_eq!(actual.len(), expected.len());
                for (a, b) in actual.iter().zip(&expected) {
                    assert_eq!(
                        (a.source, a.target, a.strength),
                        (b.source, b.target, b.strength)
                    );
                }
            }
        }
        Ok(())
    }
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
    use super::rank::AddressIndex;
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
            if addresses.is_empty() {
                assert_eq!(index.bytes(), 0);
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
    fn dense_pages_sparse_neighbors_and_holes_have_exact_ranks() {
        let values: Vec<_> = (1..8192)
            .map(|v| v * 8)
            .chain([65537, 65539, 3 << 16])
            .chain((1..8192).map(|v| (4 << 16) + v * 8))
            .collect();
        let index = AddressIndex::new(&values, &|| false).unwrap();
        assert!(index.bytes() < values.len());
        for a in 0..(5 << 16) {
            assert_eq!(
                index.get(a),
                values.binary_search(&a).ok().map(|i| i as u32)
            );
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
            assert!(index.bytes() < 1024);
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
                    index.bytes(),
                    h.0,
                    r.0
                );
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod object_section_tests {
    use super::*;
    use std::cell::Cell;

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
        let raw_end = HEADER_SIZE + bytes.len() as u64;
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
                            && fs::metadata(&path).unwrap().len() > raw_end
                        {
                            // This checkpoint is after flush, before checking the physical object section length.
                            File::options()
                                .write(true)
                                .open(path)
                                .unwrap()
                                .set_len(raw_end)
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
            matches!(result, Err(crate::SnapshotError::Invalid(message)) if message.contains("object section length changed"))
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
    fn stream_input(dir: &Path, n: usize) -> Result<Column<u64>> {
        let mut c = Column::new(Some(dir), 0);
        for i in 0..n {
            c.push(i as u64)?;
        }
        Ok(c)
    }

    #[test]
    fn streamed_batches_match_serial_sections_with_and_without_tail() -> Result<()> {
        let (dir, _, _) = fixture();
        for n in [16 * BUILD_STEP, 17 * BUILD_STEP + 7] {
            let path = dir.0.join("out");
            let mut parallel = stream_input(&dir.0, n)?;
            let mut serial = Column::new(None, n);
            for i in 0..n {
                serial.push(i as u64)?;
            }
            let run = |column: &mut Column<u64>| -> Result<_> {
                let mut file = BufWriter::new(File::create(&path)?);
                let mut seen = 0;
                let section = stream::write(
                    &mut file,
                    column,
                    &|| false,
                    |v| v.to_le_bytes(),
                    |i, v| {
                        assert_eq!((i, v), (seen, seen as u64));
                        seen += 1;
                        Ok(())
                    },
                )?;
                file.flush()?;
                assert_eq!(seen, n);
                Ok((serde_json::to_vec(&section)?, fs::read(&path)?))
            };
            assert_eq!(run(&mut serial)?, run(&mut parallel)?);
        }
        Ok(())
    }

    #[test]
    fn streamed_batches_join_on_cancel_index_error_and_write_failure() -> Result<()> {
        let (dir, source, _) = fixture();
        let mut rows = stream_input(&dir.0, 20 * BUILD_STEP)?;
        let mut out = BufWriter::new(File::create(dir.0.join("out"))?);
        let calls = Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() >= 3
        };
        let encode = |v: &u64| v.to_le_bytes();
        assert!(matches!(
            stream::write(&mut out, &mut rows, &cancel, encode, |_, _| Ok(())),
            Err(crate::SnapshotError::Cancelled)
        ));
        let result = stream::write(&mut out, &mut rows, &|| false, encode, |i, _| {
            if i == BUILD_STEP + 2 {
                return Err(invalid("rejected row"));
            }
            Ok(())
        });
        assert!(
            matches!(result,Err(crate::SnapshotError::Invalid(ref msg)) if msg=="rejected row")
        );
        let mut readonly = BufWriter::with_capacity(1, File::open(source)?);
        assert!(matches!(
            stream::write(&mut readonly, &mut rows, &|| false, encode, |_, _| Ok(())),
            Err(crate::SnapshotError::Io(_))
        ));
        Ok(())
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
    fn overlapped_copy_preserves_tail_and_joins_on_failure() {
        let bytes: Vec<u8> = (0..3 * 1024 * 1024 + 117)
            .map(|i| (i % 251) as u8)
            .collect();
        let mut out = Vec::new();
        let (count, hash) = copy_overlapped(&mut bytes.as_slice(), &mut out, &|| false).unwrap();
        assert_eq!(count as usize, bytes.len());
        assert_eq!(out, bytes);
        assert_eq!(hash.finalize(), Sha256::digest(&bytes));
        let calls = Cell::new(0);
        let result = copy_overlapped(&mut bytes.as_slice(), &mut std::io::sink(), &|| {
            calls.set(calls.get() + 1);
            calls.get() == 3
        });
        assert!(matches!(result, Err(crate::SnapshotError::Cancelled)));
        let result = copy_overlapped(
            &mut bytes.as_slice(),
            &mut [0u8; 16].as_mut_slice(),
            &|| false,
        );
        assert!(matches!(result, Err(crate::SnapshotError::Io(_))));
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
