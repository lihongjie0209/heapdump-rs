use crate::{Result, SnapshotError, SnapshotFileMetadata, check, format::*, invalid};
use heap_model::{FieldValue, Header, HeapValue, HistogramRow, compact::*};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    sync::Mutex,
};

const PAGE: u64 = 16384;
const CACHE_PAGES: usize = 32;
/// Maximum records in one public page. Larger requests are rejected, not truncated.
pub const MAX_PAGE_ITEMS: usize = 65536;
struct CachedFile {
    file: File,
    pages: VecDeque<(u64, Vec<u8>)>,
}
/// An immutable self-contained native index file. Opening reads only the directory.
pub struct SnapshotFile {
    io: Mutex<CachedFile>,
    len: u64,
    pub(crate) directory: Directory,
}
/// A borrowed snapshot; records and payload pages are loaded on demand.
pub struct SnapshotView<'a> {
    pub(crate) file: &'a SnapshotFile,
    pub(crate) index: usize,
}
/// Validated object metadata bound to one file and snapshot. Construct only
/// through SnapshotView::object_handle; raw field payloads are still validated.
pub struct ObjectHandle<'a> {
    view: SnapshotView<'a>,
    fact: ObjectFact,
}
impl ObjectHandle<'_> {
    pub fn fact(&self) -> &ObjectFact {
        &self.fact
    }
    pub fn field_values(&self, start: u64, limit: usize) -> Result<Vec<FieldValue>> {
        self.view.fields_from_fact(&self.fact, start, limit)
    }
    /// Read one layout ordinal without materializing names or unrelated values.
    /// The record identity and complete field layout remain validated.
    pub fn field_value(&self, ordinal: u64) -> Result<Option<HeapValue>> {
        let mut source = self.view.field_source(&self.fact)?;
        Ok(heap_parser::compact::read_field(
            &mut source,
            self.view.file.header(),
            self.view.metadata(),
            &self.fact,
            ordinal,
        )?)
    }
    /// Read one field directly as a machine value while retaining the same
    /// file/snapshot binding and raw-record/layout validation as field_value.
    pub fn field_scalar(&self, ordinal: u64) -> Result<Option<heap_parser::compact::FieldScalar>> {
        let mut source = self.view.field_source(&self.fact)?;
        Ok(heap_parser::compact::read_field_scalar(
            &mut source,
            self.view.file.header(),
            self.view.metadata(),
            &self.fact,
            ordinal,
        )?)
    }
}
impl SnapshotFile {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len < HEADER_SIZE + FOOTER_SIZE {
            return Err(invalid("incomplete snapshot"));
        }
        let mut head = [0; 64];
        file.read_exact(&mut head)?;
        if &head[..8] != MAGIC {
            return Err(invalid("not a native heap snapshot"));
        }
        let version = u32_at(&head, 8);
        if version != VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        if u64_at(&head, 48) != 1 {
            return Err(invalid("snapshot is not ready"));
        }
        file.seek(SeekFrom::End(-64))?;
        let mut foot = [0; 64];
        file.read_exact(&mut foot)?;
        if &foot[..8] != FOOTER || u32_at(&foot, 8) != VERSION {
            return Err(invalid("missing completion footer"));
        }
        let offset = u64_at(&head, 16);
        let size = u64_at(&head, 24);
        if offset != u64_at(&foot, 16)
            || size != u64_at(&foot, 24)
            || size > MAX_TOC
            || offset < HEADER_SIZE
            || offset.checked_add(size) != Some(len - FOOTER_SIZE)
        {
            return Err(invalid("invalid directory bounds"));
        }
        let mut bytes = vec![0; usize::try_from(size).map_err(|_| invalid("directory too large"))?];
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut bytes)?;
        if Sha256::digest(&bytes).as_slice() != &foot[32..64] {
            return Err(invalid("directory checksum mismatch"));
        }
        let directory: Directory = serde_json::from_slice(&bytes)?;
        if directory.metadata.schema_version != VERSION
            || directory.metadata.snapshot_count != directory.snapshots.len()
        {
            return Err(invalid("inconsistent directory metadata"));
        }
        if directory.raw.offset != HEADER_SIZE
            || directory.raw.width != 1
            || directory.raw.count != directory.metadata.source_size
            || u64_at(&head, 32) != directory.raw.offset
            || u64_at(&head, 40) != directory.raw.count
        {
            return Err(invalid("invalid embedded source section"));
        }
        let mut intervals = vec![(directory.raw.offset, directory.raw.end()?)];
        for s in &directory.snapshots {
            let n = s.objects.count;
            if n >= u64::from(u32::MAX)
                || s.objects.width != OBJECT_SIZE
                || s.edges.width != EDGE_SIZE
                || s.analysis.width != ANALYSIS_SIZE
                || s.analysis.count != n
            {
                return Err(invalid("invalid object/analysis section shape"));
            }
            if s.class_objects.width != 4 || s.class_objects.count > n {
                return Err(invalid("invalid class index section shape"));
            }
            let mut class_end = 0u64;
            let mut previous_class = None;
            for bucket in &s.class_buckets {
                if bucket.class_address == 0
                    || previous_class.is_some_and(|previous| previous >= bucket.class_address)
                    || bucket.count == 0
                    || bucket.offset != class_end
                {
                    return Err(invalid("invalid class bucket directory"));
                }
                class_end = bucket
                    .offset
                    .checked_add(bucket.count)
                    .ok_or_else(|| invalid("class bucket end overflow"))?;
                if class_end > s.class_objects.count {
                    return Err(invalid("class bucket outside index"));
                }
                previous_class = Some(bucket.class_address);
            }
            if class_end != s.class_objects.count {
                return Err(invalid("incomplete class bucket coverage"));
            }
            for sec in [&s.out_offsets, &s.in_offsets] {
                if sec.width != 8 || sec.count != n + 1 {
                    return Err(invalid("invalid CSR offsets shape"));
                }
            }
            for sec in [&s.out_edges, &s.in_edges] {
                if sec.width != 8 || sec.count > s.edges.count {
                    return Err(invalid("invalid CSR body shape"));
                }
            }
            for sec in s.sections() {
                intervals.push((sec.offset, sec.end()?));
            }
        }
        intervals.sort_unstable();
        let mut end = HEADER_SIZE;
        for (start, finish) in intervals {
            if start < end || finish < start || finish > offset {
                return Err(invalid("overlapping or out-of-bounds sections"));
            }
            end = finish;
        }
        Ok(Self {
            io: Mutex::new(CachedFile {
                file,
                pages: VecDeque::new(),
            }),
            len,
            directory,
        })
    }
    pub fn metadata(&self) -> &SnapshotFileMetadata {
        &self.directory.metadata
    }
    pub fn header(&self) -> &Header {
        &self.directory.header
    }
    pub fn snapshot(&self, index: usize) -> Result<SnapshotView<'_>> {
        if index >= self.directory.snapshots.len() {
            return Err(invalid("snapshot index out of bounds"));
        }
        Ok(SnapshotView { file: self, index })
    }
    pub(crate) fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        self.read_end(offset, len)?;
        let mut output = Vec::with_capacity(len);
        self.copy_at(offset, len, |bytes| output.extend_from_slice(bytes))?;
        Ok(output)
    }
    fn read_at_into(&self, offset: u64, output: &mut [u8]) -> Result<()> {
        let mut written = 0;
        self.copy_at(offset, output.len(), |bytes| {
            output[written..written + bytes.len()].copy_from_slice(bytes);
            written += bytes.len();
        })
    }
    fn read_end(&self, offset: u64, len: usize) -> Result<u64> {
        let end = offset
            .checked_add(len as u64)
            .ok_or_else(|| invalid("read overflow"))?;
        if end > self.len {
            return Err(invalid("read outside snapshot"));
        }
        Ok(end)
    }
    // Share validation and LRU behavior without allocating an intermediate Vec
    // for callers that already own their destination buffer.
    fn copy_at(&self, offset: u64, len: usize, mut copy: impl FnMut(&[u8])) -> Result<()> {
        let end = self.read_end(offset, len)?;
        let mut io = self
            .io
            .lock()
            .map_err(|_| invalid("snapshot reader poisoned"))?;
        let mut pos = offset;
        while pos < end {
            let page = pos / PAGE * PAGE;
            // Small record reads alternate between a few recent metadata/raw
            // pages. The back is MRU; searching from the front scans stale pages.
            let index = io.pages.iter().rposition(|(p, _)| *p == page);
            let entry = if let Some(index) = index {
                io.pages
                    .remove(index)
                    .ok_or_else(|| invalid("page cache inconsistency"))?
            } else {
                // Reuse the evicted page's allocation. Full-page replacement
                // overwrites every byte, so it needs no fresh allocation/zeroing.
                // A failed read never installs a partly overwritten cache entry.
                let mut bytes = if io.pages.len() == CACHE_PAGES {
                    io.pages
                        .pop_front()
                        .ok_or_else(|| invalid("page cache inconsistency"))?
                        .1
                } else {
                    Vec::new()
                };
                bytes.resize(PAGE.min(self.len - page) as usize, 0);
                io.file.seek(SeekFrom::Start(page))?;
                io.file.read_exact(&mut bytes)?;
                (page, bytes)
            };
            let start = (pos - page) as usize;
            let count = (end - pos).min(entry.1.len() as u64 - start as u64) as usize;
            copy(&entry.1[start..start + count]);
            pos += count as u64;
            io.pages.push_back(entry);
            if io.pages.len() > CACHE_PAGES {
                io.pages.pop_front();
            }
        }
        Ok(())
    }
}
impl<'a> SnapshotView<'a> {
    fn dir(&self) -> &SnapshotDirectory {
        &self.file.directory.snapshots[self.index]
    }
    pub fn metadata(&self) -> &SnapshotMetadata {
        &self.dir().metadata
    }
    fn class_bucket(&self, class_address: u64) -> Option<&ClassBucket> {
        self.dir()
            .class_buckets
            .binary_search_by_key(&class_address, |bucket| bucket.class_address)
            .ok()
            .map(|index| &self.dir().class_buckets[index])
    }
    pub fn class_object_count(&self, class_address: u64) -> Result<u64> {
        Ok(self
            .class_bucket(class_address)
            .map_or(0, |bucket| bucket.count))
    }
    pub fn class_objects(&self, class_address: u64, start: u64, limit: usize) -> Result<Vec<u32>> {
        page_limit(limit)?;
        let count = self.class_object_count(class_address)?;
        if start > count {
            return Err(invalid("class page start exceeds member count"));
        }
        let length = (count - start).min(limit as u64) as usize;
        if length == 0 {
            return Ok(Vec::new());
        }
        let bucket = self
            .class_bucket(class_address)
            .ok_or_else(|| invalid("missing class bucket"))?;
        let first = bucket
            .offset
            .checked_add(start)
            .ok_or_else(|| invalid("class page offset overflow"))?;
        // Include adjacent boundary values so independently requested pages also
        // reject duplicated/reversed dense IDs at their page boundaries.
        let read_start = first - u64::from(start > 0);
        let read_end = first
            .checked_add(length as u64)
            .and_then(|end| end.checked_add(u64::from(start + (length as u64) < count)))
            .ok_or_else(|| invalid("class page end overflow"))?;
        let data = self.file.read_at(
            self.dir().class_objects.at(read_start)?,
            (read_end - read_start) as usize * 4,
        )?;
        let mut previous = None;
        let mut ids = Vec::with_capacity(length);
        for (index, bytes) in data.chunks_exact(4).enumerate() {
            let id = u32_at(bytes, 0);
            if id as usize >= self.object_count() || previous.is_some_and(|previous| previous >= id)
            {
                return Err(invalid("invalid class member dense ID order/bounds"));
            }
            previous = Some(id);
            let ordinal = read_start + index as u64;
            if ordinal >= first && ordinal < first + length as u64 {
                if self.object(id)?.class_address != Some(class_address) {
                    return Err(invalid("class index membership mismatch"));
                }
                ids.push(id);
            }
        }
        Ok(ids)
    }
    pub fn object_count(&self) -> usize {
        self.dir().objects.count as usize
    }
    pub fn object_handle(&self, id: u32) -> Result<ObjectHandle<'a>> {
        Ok(ObjectHandle {
            view: SnapshotView {
                file: self.file,
                index: self.index,
            },
            fact: self.object(id)?,
        })
    }
    pub fn object(&self, id: u32) -> Result<ObjectFact> {
        let mut bytes = [0; OBJECT_SIZE as usize];
        self.file
            .read_at_into(self.dir().objects.at(u64::from(id))?, &mut bytes)?;
        decode_object(&bytes)
    }
    pub fn objects(&self, start: usize, limit: usize) -> Result<Vec<ObjectFact>> {
        page_limit(limit)?;
        let count = self.object_count().saturating_sub(start).min(limit);
        if count == 0 {
            return Ok(Vec::new());
        }
        let bytes = self.file.read_at(
            self.dir().objects.at(start as u64)?,
            count * OBJECT_SIZE as usize,
        )?;
        bytes
            .chunks_exact(OBJECT_SIZE as usize)
            .map(decode_object)
            .collect()
    }
    pub fn find_object(&self, address: u64) -> Result<Option<u32>> {
        let (mut lo, mut hi) = (0, self.object_count());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let value = self.object(mid as u32)?.address;
            if value < address {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < self.object_count() && self.object(lo as u32)?.address == address {
            Ok(Some(lo as u32))
        } else {
            Ok(None)
        }
    }
    /// Total raw edges, including weak, parallel and dangling references.
    pub fn edge_count(&self) -> u64 {
        self.dir().edges.count
    }
    /// Original import order, independent of either adjacency index.
    pub fn edges(&self, start: u64, limit: usize) -> Result<Vec<EdgeFact>> {
        page_limit(limit)?;
        let count = self.edge_count().saturating_sub(start).min(limit as u64) as usize;
        if count == 0 {
            return Ok(Vec::new());
        }
        let bytes = self
            .file
            .read_at(self.dir().edges.at(start)?, count * EDGE_SIZE as usize)?;
        bytes
            .chunks_exact(EDGE_SIZE as usize)
            .map(decode_edge)
            .collect()
    }
    fn edge(&self, id: u64) -> Result<EdgeFact> {
        decode_edge(
            &self
                .file
                .read_at(self.dir().edges.at(id)?, EDGE_SIZE as usize)?,
        )
    }
    fn number(&self, section: &Section, id: u64) -> Result<u64> {
        Ok(u64_at(&self.file.read_at(section.at(id)?, 8)?, 0))
    }
    fn adjacency(&self, id: u32, incoming: bool) -> Result<(u64, u64, &Section)> {
        self.object(id)?;
        let d = self.dir();
        let (offsets, body) = if incoming {
            (&d.in_offsets, &d.in_edges)
        } else {
            (&d.out_offsets, &d.out_edges)
        };
        let start = self.number(offsets, u64::from(id))?;
        let end = self.number(offsets, u64::from(id) + 1)?;
        if start > end || end > body.count {
            return Err(invalid("corrupt CSR bounds"));
        }
        Ok((start, end, body))
    }
    pub fn references(
        &self,
        id: u32,
        incoming: bool,
        start: u64,
        limit: usize,
        include_weak: bool,
    ) -> Result<Vec<EdgeFact>> {
        page_limit(limit)?;
        let (begin, end, body) = self.adjacency(id, incoming)?;
        if include_weak {
            let first = begin
                .checked_add(start.min(end - begin))
                .ok_or_else(|| invalid("CSR page offset overflow"))?;
            let count = (end - first).min(limit as u64) as usize;
            if count == 0 {
                return Ok(Vec::new());
            }
            let ordinals = self.file.read_at(body.at(first)?, count * 8)?;
            return ordinals
                .chunks_exact(8)
                .map(|bytes| self.edge(u64_at(bytes, 0)))
                .collect();
        }
        let mut skipped = 0u64;
        let mut result = Vec::with_capacity(limit.min(1024));
        for at in begin..end {
            if result.len() == limit {
                break;
            }
            let edge = self.edge(self.number(body, at)?)?;
            if edge.strength == EdgeStrength::Strong {
                if skipped < start {
                    skipped += 1;
                } else {
                    result.push(edge);
                }
            }
        }
        Ok(result)
    }
    pub fn reference_count(&self, id: u32, incoming: bool, include_weak: bool) -> Result<u64> {
        let (begin, end, body) = self.adjacency(id, incoming)?;
        if include_weak {
            return Ok(end - begin);
        }
        let mut count = 0;
        for at in begin..end {
            if self.edge(self.number(body, at)?)?.strength == EdgeStrength::Strong {
                count += 1;
            }
        }
        Ok(count)
    }
    pub fn graph(&self, include_weak: bool) -> Result<DenseGraph> {
        self.graph_with_control(include_weak, &|| false)
    }
    pub fn graph_with_control(
        &self,
        include_weak: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<DenseGraph> {
        check(cancelled)?;
        const STEP: usize = 4096;
        let mut graph = DenseGraph::default();
        let n = self.object_count();
        graph.addresses.reserve(n);
        graph.shallow_sizes.reserve(n);
        for start in (0..n).step_by(STEP) {
            check(cancelled)?;
            for object in self.objects(start, STEP)? {
                graph.addresses.push(object.address);
                graph.shallow_sizes.push(object.shallow_size);
            }
        }
        let mut ids = HashMap::with_capacity(n);
        for (i, address) in graph.addresses.iter().enumerate() {
            if i % STEP == 0 {
                check(cancelled)?;
            }
            ids.insert(*address, i as u32);
        }
        let mut pairs = Vec::new();
        let mut out = vec![0u64; n + 1];
        let mut incoming = vec![0u64; n + 1];
        for start in (0..self.dir().edges.count).step_by(STEP) {
            check(cancelled)?;
            let count = (self.dir().edges.count - start).min(STEP as u64) as usize;
            let bytes = self
                .file
                .read_at(self.dir().edges.at(start)?, count * EDGE_SIZE as usize)?;
            for b in bytes.chunks_exact(EDGE_SIZE as usize) {
                let e = decode_edge(b)?;
                if !include_weak && e.strength == EdgeStrength::Weak {
                    continue;
                }
                if let (Some(&s), Some(&t)) = (ids.get(&e.source), ids.get(&e.target)) {
                    out[s as usize + 1] += 1;
                    incoming[t as usize + 1] += 1;
                    pairs.push((s, t));
                }
            }
        }
        for i in 0..n {
            if i % STEP == 0 {
                check(cancelled)?;
            }
            out[i + 1] += out[i];
            incoming[i + 1] += incoming[i];
        }
        graph.out_targets = vec![0; pairs.len()];
        graph.in_sources = vec![0; pairs.len()];
        let mut oc = Vec::with_capacity(out.len());
        let mut ic = Vec::with_capacity(incoming.len());
        for (o, i) in out.chunks(STEP).zip(incoming.chunks(STEP)) {
            check(cancelled)?;
            oc.extend_from_slice(o);
            ic.extend_from_slice(i);
        }
        for (index, (s, t)) in pairs.into_iter().enumerate() {
            if index % STEP == 0 {
                check(cancelled)?;
            }
            graph.out_targets[oc[s as usize] as usize] = t;
            oc[s as usize] += 1;
            graph.in_sources[ic[t as usize] as usize] = s;
            ic[t as usize] += 1;
        }
        graph.out_offsets = out;
        graph.in_offsets = incoming;
        for (index, root) in self.metadata().roots.iter().enumerate() {
            if index % STEP == 0 {
                check(cancelled)?;
            }
            if root.kind != "unreachable"
                && let Some(&id) = ids.get(&root.object_id)
            {
                graph.roots.push(id);
            }
        }
        check(cancelled)?;
        Ok(graph)
    }
    pub fn analysis(&self, include_weak: bool) -> Result<DenseAnalysis> {
        self.analysis_with_control(include_weak, &|| false)
    }
    pub fn analysis_with_control(
        &self,
        include_weak: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<DenseAnalysis> {
        check(cancelled)?;
        if include_weak {
            let mut result =
                heap_analyzer::analyze_dense(&self.graph_with_control(true, cancelled)?, cancelled)
                    .map_err(|error| {
                        if matches!(error, heap_analyzer::AnalysisError::Cancelled) {
                            SnapshotError::Cancelled
                        } else {
                            SnapshotError::Analysis(error)
                        }
                    })?;
            result.warnings.extend(self.dir().analysis_warnings.clone());
            return Ok(result);
        }
        let mut result = DenseAnalysis {
            warnings: self.dir().analysis_warnings.clone(),
            ..DenseAnalysis::default()
        };
        for start in (0..self.object_count()).step_by(4096) {
            check(cancelled)?;
            let count = (self.object_count() - start).min(4096);
            let bytes = self.file.read_at(
                self.dir().analysis.at(start as u64)?,
                count * ANALYSIS_SIZE as usize,
            )?;
            for b in bytes.chunks_exact(ANALYSIS_SIZE as usize) {
                let parent = u32_at(b, 0);
                if parent != u32::MAX && parent as usize >= self.object_count() {
                    return Err(invalid("invalid dominator id"));
                }
                if b[4] > 1 {
                    return Err(invalid("invalid reachable flag"));
                }
                let reachable = b[4] != 0;
                result
                    .immediate_dominators
                    .push((parent != u32::MAX).then_some(parent));
                result.retained_sizes.push(reachable.then(|| u64_at(b, 8)));
                result.reachable.push(reachable);
            }
        }
        check(cancelled)?;
        Ok(result)
    }
    pub fn histogram(&self) -> Result<Vec<HistogramRow>> {
        Ok(self.dir().histogram.clone())
    }
    pub fn field_values(&self, id: u32, start: u64, limit: usize) -> Result<Vec<FieldValue>> {
        page_limit(limit)?;
        self.object_handle(id)?.field_values(start, limit)
    }
    fn fields_from_fact(
        &self,
        object: &ObjectFact,
        start: u64,
        limit: usize,
    ) -> Result<Vec<FieldValue>> {
        page_limit(limit)?;
        let mut source = self.field_source(object)?;
        Ok(heap_parser::compact::read_fields(
            &mut source,
            self.file.header(),
            self.metadata(),
            object,
            start,
            limit,
        )?)
    }
    fn field_source(&self, object: &ObjectFact) -> Result<SectionReader<'a>> {
        Ok(SectionReader {
            file: self.file,
            section: &self.file.directory.raw,
            read_end: object
                .payload_offset
                .checked_add(object.payload_len)
                .ok_or_else(|| invalid("payload end overflow"))?,
            pos: 0,
        })
    }
    pub fn array_values(&self, id: u32, start: u64, limit: usize) -> Result<Vec<HeapValue>> {
        page_limit(limit)?;
        let object = self.object(id)?;
        let mut source = SectionReader {
            file: self.file,
            section: &self.file.directory.raw,
            read_end: object
                .payload_offset
                .checked_add(object.payload_len)
                .ok_or_else(|| invalid("payload end overflow"))?,
            pos: 0,
        };
        Ok(heap_parser::compact::read_array(
            &mut source,
            self.file.header(),
            &object,
            start,
            limit,
        )?)
    }
    pub fn reference_label(&self, edge: &EdgeFact) -> Result<String> {
        Ok(match edge.site {
            ReferenceSite::InstanceField(ordinal) => {
                let id = self
                    .find_object(edge.source)?
                    .ok_or_else(|| invalid("missing field source"))?;
                let object = self.object(id)?;
                let class = object
                    .class_address
                    .ok_or_else(|| invalid("missing field source class"))?;
                let layout = self
                    .metadata()
                    .layouts
                    .get(&class)
                    .and_then(|v| v.get(ordinal as usize))
                    .ok_or_else(|| invalid("missing field layout ordinal"))?;
                let declaring = self
                    .metadata()
                    .classes
                    .get(&layout.declaring_class)
                    .ok_or_else(|| invalid("missing declaring class metadata"))?;
                format!("{}.{}", declaring.name, layout.name)
            }
            ReferenceSite::StaticField(ordinal) => {
                let class = self
                    .metadata()
                    .classes
                    .get(&edge.source)
                    .ok_or_else(|| invalid("missing represented class metadata"))?;
                let field = class
                    .static_fields
                    .get(ordinal as usize)
                    .ok_or_else(|| invalid("missing static field ordinal"))?;
                format!("{}.{}", class.name, field.name)
            }
            ReferenceSite::ArrayElement(index) => format!("[{index}]"),
            ReferenceSite::Class => "<class>".into(),
            ReferenceSite::Superclass => "<superclass>".into(),
            ReferenceSite::ClassLoader => "<classLoader>".into(),
            ReferenceSite::Signers => "<signers>".into(),
            ReferenceSite::ProtectionDomain => "<protectionDomain>".into(),
            ReferenceSite::ConstantPool(i) => format!("<constantPool:{i}>"),
            ReferenceSite::Reserved(i) => format!("<reserved:{i}>"),
        })
    }
}
fn page_limit(limit: usize) -> Result<()> {
    if limit > MAX_PAGE_ITEMS {
        Err(invalid(format!("page limit exceeds {MAX_PAGE_ITEMS}")))
    } else {
        Ok(())
    }
}
struct SectionReader<'a> {
    file: &'a SnapshotFile,
    section: &'a Section,
    pos: u64,
    read_end: u64,
}
impl Read for SectionReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self
            .section
            .count
            .min(self.read_end)
            .saturating_sub(self.pos)
            .min(PAGE)
            .min(buf.len() as u64) as usize;
        if count == 0 {
            return Ok(0);
        }
        let offset = self
            .section
            .offset
            .checked_add(self.pos)
            .ok_or_else(|| io::Error::other("source offset overflow"))?;
        self.file
            .read_at_into(offset, &mut buf[..count])
            .map_err(io::Error::other)?;
        self.pos += count as u64;
        Ok(count)
    }
}
impl Seek for SectionReader<'_> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let pos = match from {
            SeekFrom::Start(v) => i128::from(v),
            SeekFrom::Current(v) => i128::from(self.pos) + i128::from(v),
            SeekFrom::End(v) => i128::from(self.section.count) + i128::from(v),
        };
        if pos < 0 || pos > i128::from(self.section.count) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside embedded HPROF",
            ));
        }
        self.pos = pos as u64;
        Ok(self.pos)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod buffer_tests {
    use super::*;
    use std::io::Write;

    fn fixture(suffix: &str) -> (std::path::PathBuf, Vec<u8>, SnapshotFile) {
        let path = std::env::temp_dir().join(format!(
            "heap-reader-buffer-{suffix}-{}",
            std::process::id()
        ));
        let bytes: Vec<u8> = (0..PAGE as usize * (CACHE_PAGES + 2) + 17)
            .map(|i| (i ^ (i >> 8) ^ (i >> 16)) as u8)
            .collect();
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        file.write_all(&bytes).unwrap();
        let snapshot = SnapshotFile {
            io: Mutex::new(CachedFile {
                file,
                pages: VecDeque::new(),
            }),
            len: bytes.len() as u64,
            directory: Directory {
                metadata: SnapshotFileMetadata {
                    schema_version: VERSION,
                    source_name: "buffer-test".into(),
                    source_sha256: String::new(),
                    source_size: bytes.len() as u64,
                    snapshot_count: 0,
                },
                header: Header {
                    version: "JAVA PROFILE 1.0.2".into(),
                    id_size: 8,
                    timestamp_ms: 0,
                },
                raw: Section {
                    offset: 0,
                    count: bytes.len() as u64,
                    width: 1,
                },
                snapshots: Vec::new(),
            },
        };
        (path, bytes, snapshot)
    }

    #[test]
    fn caller_buffers_preserve_cross_page_evicted_tail_and_invalid_read_behavior() {
        let (path, bytes, snapshot) = fixture("boundaries");
        for start in [
            0,
            PAGE as usize - 3,
            PAGE as usize * 2 - 31,
            bytes.len() - 64,
        ] {
            let mut output = [0; 64];
            snapshot.read_at_into(start as u64, &mut output).unwrap();
            assert_eq!(output.as_slice(), &bytes[start..start + 64]);
        }
        for page in 0..CACHE_PAGES + 2 {
            let at = page * PAGE as usize;
            let mut output = [0; 1];
            snapshot.read_at_into(at as u64, &mut output).unwrap();
            assert_eq!(output[0], bytes[at]);
        }
        let mut output = [0; 64];
        snapshot.read_at_into(0, &mut output).unwrap();
        assert_eq!(output.as_slice(), &bytes[..64]);
        snapshot.read_at_into(bytes.len() as u64, &mut []).unwrap();
        let mut sentinel = [123; 64];
        assert!(
            snapshot
                .read_at_into(bytes.len() as u64 - 1, &mut sentinel)
                .is_err()
        );
        assert!(snapshot.read_at_into(u64::MAX, &mut sentinel).is_err());
        assert!(snapshot.read_at(u64::MAX, usize::MAX).is_err());
        assert_eq!(sentinel, [123; 64]);
        drop(snapshot);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn replacement_reuses_lru_storage_and_never_caches_failed_reads() {
        let (path, bytes, snapshot) = fixture("reuse");
        for page in 0..CACHE_PAGES {
            snapshot.read_at_into(page as u64 * PAGE, &mut [0]).unwrap();
        }
        let pointer = snapshot
            .io
            .lock()
            .unwrap()
            .pages
            .front()
            .unwrap()
            .1
            .as_ptr();
        // A hit promotes page zero, making page one the next victim.
        snapshot.read_at_into(0, &mut [0]).unwrap();
        assert_eq!(
            snapshot.io.lock().unwrap().pages.back().unwrap().1.as_ptr(),
            pointer
        );
        let victim = snapshot
            .io
            .lock()
            .unwrap()
            .pages
            .front()
            .unwrap()
            .1
            .as_ptr();
        let tail = bytes.len() as u64 - 17;
        let mut output = [0; 17];
        snapshot.read_at_into(tail, &mut output).unwrap();
        assert_eq!(output.as_slice(), &bytes[bytes.len() - 17..]);
        {
            let io = snapshot.io.lock().unwrap();
            let cached = &io.pages.back().unwrap().1;
            assert_eq!(cached.as_ptr(), victim);
            assert_eq!(cached.len(), 17);
            assert_eq!(cached.capacity(), PAGE as usize);
            assert_eq!(io.pages.len(), CACHE_PAGES);
        }
        // Force the short tail buffer through LRU, then replace with a full page.
        for page in 0..CACHE_PAGES - 1 {
            snapshot.read_at_into(page as u64 * PAGE, &mut [0]).unwrap();
        }
        snapshot
            .read_at_into(CACHE_PAGES as u64 * PAGE, &mut [0])
            .unwrap();
        {
            let io = snapshot.io.lock().unwrap();
            assert_eq!(io.pages.back().unwrap().1.as_ptr(), victim);
            assert_eq!(io.pages.back().unwrap().1.len(), PAGE as usize);
        }
        let absent = (CACHE_PAGES + 1) as u64 * PAGE;
        // Only seven bytes of this page remain: read_exact overwrites part of
        // the recycled buffer before failing, and must not cache those bytes.
        snapshot
            .io
            .lock()
            .unwrap()
            .file
            .set_len(absent + 7)
            .unwrap();
        let mut sentinel = [123; 1];
        assert!(snapshot.read_at_into(absent, &mut sentinel).is_err());
        assert_eq!(sentinel, [123]);
        assert!(
            snapshot
                .io
                .lock()
                .unwrap()
                .pages
                .iter()
                .all(|(at, _)| *at != absent)
        );
        // Previously cached good pages remain readable; no partial entry leaked.
        snapshot.read_at_into(0, &mut sentinel).unwrap();
        assert_eq!(sentinel[0], bytes[0]);
        drop(snapshot);
        std::fs::remove_file(path).unwrap();
    }
}
