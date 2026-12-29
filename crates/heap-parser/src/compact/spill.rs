//! Private temporary storage. Only locally encoded, fixed-domain facts are read.
//! Scratch records are not a snapshot ABI and never contain Rust memory images.
use super::*;
use lz4_flex::frame::{BlockSize, FrameDecoder, FrameEncoder, FrameInfo};

use serde::{Serialize, de::DeserializeOwned};
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs::File,
    io::{self, BufReader, BufWriter},
    path::PathBuf,
};

mod blocks;
pub use blocks::SpillWords;
use blocks::{Codec, ROWS};

type ScratchWriter = BufWriter<FrameEncoder<File>>;

fn scratch_reader(file: &mut File) -> io::Result<impl Read + '_> {
    file.rewind()?;
    Ok(BufReader::with_capacity(
        64 * 1024,
        FrameDecoder::new(BufReader::with_capacity(64 * 1024, file)),
    ))
}

/// Sequential import column. Appending stops before the first read.
pub struct Column<T> {
    pub(super) memory: Vec<T>,
    dir: Option<PathBuf>,
    limit: usize,
    writer: Option<Box<ScratchWriter>>,
    codec: Option<Codec<T>>,
    file: Option<File>,
    count: usize,
    sealed: bool,
    merge: Option<Box<SortedRuns<T>>>,
}

// Only object columns use this representation. Each input is a single sealed
// run, so reopening an iterator never requires recursive merges.
struct SortedRuns<T> {
    runs: Vec<Column<T>>,
    address: fn(&T) -> u64,
}

fn encode<T: Serialize>(file: &mut ScratchWriter, value: &T) -> io::Result<()> {
    bincode::serialize_into(file, value).map_err(io::Error::other)
}

impl<T: Copy + Serialize + DeserializeOwned> Column<T> {
    /// Spill after this many items. None keeps the standalone API in memory.
    pub fn new(dir: Option<&Path>, limit: usize) -> Self {
        Self {
            memory: Vec::new(),
            dir: dir.map(Path::to_owned),
            limit,
            writer: None,
            codec: None,
            file: None,
            count: 0,
            sealed: false,
            merge: None,
        }
    }
    pub(super) fn memory(values: Vec<T>) -> Self {
        Self {
            count: values.len(),
            memory: values,
            ..Self::new(None, usize::MAX)
        }
    }
    fn spill(&mut self, block_size: BlockSize) -> io::Result<()> {
        if !self.is_spilled()
            && let Some(dir) = &self.dir
        {
            // Compress only private spill data. Block checksums detect corruption
            // before any field from a damaged block reaches the index builder.
            let frame = FrameInfo::new()
                .block_size(block_size)
                .block_checksums(true);
            let mut file = Box::new(BufWriter::with_capacity(
                64 * 1024,
                FrameEncoder::with_frame_info(frame, tempfile::tempfile_in(dir)?),
            ));
            if let Some(codec) = &self.codec {
                let mut chunks = self.memory.chunks_exact(ROWS);
                for items in &mut chunks {
                    (codec.write)(&mut file, items)?;
                }
                self.memory = chunks.remainder().to_vec();
            } else {
                for item in &self.memory {
                    encode(&mut file, item)?;
                }
                self.memory = Vec::new();
            }
            self.writer = Some(file);
        }
        Ok(())
    }
    pub fn push(&mut self, item: T) -> io::Result<()> {
        if self.sealed {
            return Err(io::Error::other(
                "cannot append after reading an import column",
            ));
        }
        if self.count == self.limit {
            self.spill(BlockSize::Max256KB)?;
        }
        if let Some(file) = &mut self.writer {
            if let Some(codec) = &self.codec {
                self.memory.push(item);
                if self.memory.len() == ROWS {
                    (codec.write)(file, &self.memory)?;
                    self.memory.clear();
                }
            } else {
                encode(file, &item)?;
            }
        } else {
            self.memory.push(item);
        }
        self.count += 1;
        Ok(())
    }
    // Ordered decoder results can go straight to the packed scratch codec.
    // Only the boundary blocks need copying into the partial block buffer.
    pub(super) fn append_batch(&mut self, mut rows: &[T]) -> io::Result<()> {
        if self.sealed {
            return Err(io::Error::other(
                "cannot append after reading an import column",
            ));
        }
        if self.writer.is_none() {
            let take = if self.dir.is_none() {
                rows.len()
            } else {
                rows.len().min(self.limit - self.count)
            };
            self.memory.extend_from_slice(&rows[..take]);
            self.count += take;
            rows = &rows[take..];
            if rows.is_empty() {
                return Ok(());
            }
            self.spill(BlockSize::Max256KB)?;
        }
        let (Some(writer), Some(codec)) = (&mut self.writer, &self.codec) else {
            for &row in rows {
                self.push(row)?;
            }
            return Ok(());
        };
        let added = rows.len();
        if !self.memory.is_empty() {
            let take = (ROWS - self.memory.len()).min(rows.len());
            self.memory.extend_from_slice(&rows[..take]);
            rows = &rows[take..];
            if self.memory.len() == ROWS {
                (codec.write)(writer, &self.memory)?;
                self.memory.clear();
            }
        }
        let mut chunks = rows.chunks_exact(ROWS);
        for chunk in &mut chunks {
            (codec.write)(writer, chunk)?;
        }
        self.memory.extend_from_slice(chunks.remainder());
        self.count += added;
        Ok(())
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn is_spilled(&self) -> bool {
        self.writer.is_some() || self.file.is_some() || self.merge.is_some()
    }
    fn seal(&mut self) -> io::Result<()> {
        self.sealed = true;
        if let Some(mut writer) = self.writer.take() {
            if let Some(codec) = &self.codec
                && !self.memory.is_empty()
            {
                (codec.write)(&mut writer, &self.memory)?;
            }
            self.memory = Vec::new();
            let encoder = writer.into_inner().map_err(|e| e.into_error())?;
            self.file = Some(encoder.finish().map_err(io::Error::other)?);
        }
        Ok(())
    }
    /// Scan in bounded blocks, amortizing iterator dispatch and error checks
    /// across all rows decoded by the packed codec. Each scan starts at zero.
    pub fn try_for_each_block<E: From<io::Error>>(
        &mut self,
        mut visit: impl FnMut(usize, &[T]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.seal()?;
        if self.merge.is_none() {
            if let Some(file) = self.file.as_mut() {
                if let Some(codec) = &self.codec {
                    let mut input = scratch_reader(file)?;
                    let mut block = Vec::with_capacity(ROWS);
                    for start in (0..self.count).step_by(ROWS) {
                        let len = ROWS.min(self.count - start);
                        block.clear();
                        (codec.read)(&mut input, &mut block, len)?;
                        if block.len() != len {
                            return Err(io::Error::other("incomplete scratch block").into());
                        }
                        visit(start, &block)?;
                    }
                    return Ok(());
                }
            } else {
                for (i, block) in self.memory.chunks(ROWS).enumerate() {
                    visit(i * ROWS, block)?;
                }
                return Ok(());
            }
        }
        // External merges and scalar codecs retain their normal ordering.
        let mut block = Vec::with_capacity(ROWS);
        let mut start = 0;
        for row in self.iter()? {
            block.push(row?);
            if block.len() == ROWS {
                visit(start, &block)?;
                start += block.len();
                block.clear();
            }
        }
        if !block.is_empty() {
            visit(start, &block)?;
        }
        Ok(())
    }
    pub fn iter(&mut self) -> io::Result<impl Iterator<Item = io::Result<T>> + '_> {
        self.seal()?;
        let mut merged = self
            .merge
            .as_deref_mut()
            .map(SortedRuns::iter)
            .transpose()?;
        let mut direct = Self::direct_iter(
            &self.memory,
            &mut self.file,
            self.count,
            self.codec.as_ref(),
        )?;
        Ok(std::iter::from_fn(move || match &mut merged {
            Some(items) => items.next().map(|item| {
                item.map_err(|error| match error {
                    ParseError::Io(error) => error,
                    error => io::Error::new(io::ErrorKind::InvalidData, error),
                })
            }),
            None => direct.next(),
        }))
    }
    fn direct_iter<'a>(
        memory: &'a [T],
        file: &'a mut Option<File>,
        count: usize,
        codec: Option<&'a Codec<T>>,
    ) -> io::Result<impl Iterator<Item = io::Result<T>> + 'a> {
        let mut reader = file.as_mut().map(scratch_reader).transpose()?;
        let mut block = Vec::new();
        Ok((0..count).map(move |i| match (&mut reader, codec) {
            (Some(input), Some(codec)) => {
                if i.is_multiple_of(ROWS) {
                    block.clear();
                    (codec.read)(input, &mut block, ROWS.min(count - i))?;
                }
                block
                    .get(i % ROWS)
                    .copied()
                    .ok_or_else(|| io::Error::other("incomplete scratch block"))
            }
            (Some(input), None) => bincode::deserialize_from(input).map_err(io::Error::other),
            (None, _) => memory
                .get(i)
                .copied()
                .ok_or_else(|| io::Error::other("incomplete import column")),
        }))
    }
    pub(super) fn into_vec(self) -> Result<Vec<T>, ParseError> {
        if self.is_spilled() {
            return Err(invalid(0, "expected resident import facts"));
        }
        Ok(self.memory)
    }
}

/// Native snapshot inputs, already ordered by object address.
pub struct NativeSnapshot {
    pub metadata: SnapshotMetadata,
    pub objects: Column<ImportObjectFact>,
    pub edges: Column<ImportEdgeFact>,
    pub deferred_reference_warning: Option<usize>,
}

pub struct NativeDump {
    pub header: Header,
    pub snapshots: Vec<NativeSnapshot>,
}

impl From<CompactDump> for NativeDump {
    fn from(dump: CompactDump) -> Self {
        Self {
            header: dump.header,
            snapshots: dump
                .snapshots
                .into_iter()
                .map(|mut s| {
                    s.objects.sort_unstable_by_key(|o| o.address);
                    NativeSnapshot {
                        metadata: s.metadata,
                        objects: Column::memory(s.objects),
                        edges: Column::memory(s.edges),
                        deferred_reference_warning: s.deferred_reference_warning,
                    }
                })
                .collect(),
        }
    }
}

impl NativeDump {
    pub(super) fn resident(self) -> Result<CompactDump, ParseError> {
        Ok(CompactDump {
            header: self.header,
            snapshots: self
                .snapshots
                .into_iter()
                .map(|s| {
                    Ok(CompactSnapshot {
                        metadata: s.metadata,
                        objects: s.objects.into_vec()?,
                        edges: s.edges.into_vec()?,
                        deferred_reference_warning: s.deferred_reference_warning,
                    })
                })
                .collect::<Result<_, ParseError>>()?,
        })
    }
}

type Objects = Column<ImportObjectFact>;
impl<T: Copy + Serialize + DeserializeOwned> SortedRuns<T> {
    fn iter(&mut self) -> io::Result<impl Iterator<Item = Result<T, ParseError>> + '_> {
        let address = self.address;
        let mut inputs = Vec::with_capacity(self.runs.len());
        let mut heads = Vec::with_capacity(self.runs.len());
        let mut heap = BinaryHeap::with_capacity(self.runs.len());
        for (index, run) in self.runs.iter_mut().enumerate() {
            let mut input =
                Column::direct_iter(&run.memory, &mut run.file, run.count, run.codec.as_ref())?;
            let head = input
                .next()
                .ok_or_else(|| io::Error::other("empty sort run"))??;
            heap.push(Reverse((address(&head), index)));
            heads.push(head);
            inputs.push(input);
        }
        // Leave the winning input out of the heap while it stays ahead.
        // Most consecutive identifiers come from the same spill file.
        let mut winner = heap.pop();
        let mut bound = heap.peek().map_or(u64::MAX, |Reverse((key, _))| *key);
        let mut previous = None;
        let mut failed = false;
        Ok(std::iter::from_fn(move || {
            if failed {
                return None;
            }
            let Reverse((key, i)) = winner?;
            if previous == Some(key) {
                failed = true;
                return Some(Err(invalid(0, "duplicate object identifier")));
            }
            previous = Some(key);
            let item = heads[i];
            match inputs[i].next() {
                Some(Ok(next)) => {
                    heads[i] = next;
                    let next_key = address(&next);
                    let mut candidate = Reverse((next_key, i));
                    if next_key > bound {
                        if let Some(mut other) = heap.peek_mut() {
                            std::mem::swap(&mut *other, &mut candidate);
                        }
                        bound = heap.peek().map_or(u64::MAX, |Reverse((key, _))| *key);
                    }
                    winner = Some(candidate);
                }
                Some(Err(error)) => {
                    failed = true;
                    return Some(Err(ParseError::Io(error)));
                }
                None => {
                    winner = heap.pop();
                    bound = heap.peek().map_or(u64::MAX, |Reverse((key, _))| *key);
                }
            }
            Some(Ok(item))
        }))
    }
}

fn sorted_runs(runs: Vec<Objects>) -> SortedRuns<ImportObjectFact> {
    SortedRuns {
        runs,
        address: |object| object.address,
    }
}

// A merge may keep 128 decoders live. A packed object block already
// fills 64 KiB, so bound each run's LZ4 frame blocks to that size.
fn run_output(dir: &Path) -> io::Result<Objects> {
    let mut output = Objects::packed(Some(dir), 0);
    output.spill(BlockSize::Max64KB)?;
    Ok(output)
}

fn merge(runs: Vec<Objects>, dir: &Path, cancel: &dyn Fn() -> bool) -> Result<Objects, ParseError> {
    let mut output = run_output(dir)?;
    for item in sorted_runs(runs).iter()? {
        if output.len().is_multiple_of(4096) {
            check_cancel(cancel)?;
        }
        output.push(item?)?;
    }
    output.seal()?;
    Ok(output)
}

fn sort_batch(
    batch: &mut [ImportObjectFact],
    parallel: Option<&ParallelControl<'_>>,
    cancel: &dyn Fn() -> bool,
) -> Result<(), ParseError> {
    if let Some(p) = parallel {
        crate::address_sort::sort_objects_parallel(batch, p.workers, p.cancelled)?;
    } else {
        crate::address_sort::sort_objects(batch, cancel)?;
    }
    if batch.windows(2).any(|w| w[0].address == w[1].address) {
        return Err(invalid(0, "duplicate object identifier"));
    }
    Ok(())
}

// Bound the heap independently of the batch size. Fragmented inputs fall back
// to the existing in-place sort instead of allocating one cursor per object.
const MAX_RUNS: usize = 4096;

fn spill_batch(
    batch: &mut [ImportObjectFact],
    dir: &Path,
    parallel: Option<&ParallelControl<'_>>,
    cancel: &dyn Fn() -> bool,
) -> Result<Objects, ParseError> {
    let mut runs = BinaryHeap::new();
    let mut start = 0;
    for i in 1..batch.len() {
        if i.is_multiple_of(4096) {
            check_cancel(cancel)?;
        }
        if batch[i].address < batch[i - 1].address {
            runs.push(Reverse((batch[start].address, start, i)));
            if runs.len() == MAX_RUNS {
                sort_batch(batch, parallel, cancel)?;
                runs.clear();
                start = 0;
                break;
            }
            start = i;
        }
    }
    let mut output = run_output(dir)?;
    if !batch.is_empty() {
        runs.push(Reverse((batch[start].address, start, batch.len())));
        let mut previous = None;
        while let Some(Reverse((_, mut pos, end))) = runs.pop() {
            // Drain a contiguous prefix without touching the heap per row.
            let bound = runs.peek().map_or(u64::MAX, |Reverse((key, _, _))| *key);
            while pos < end && batch[pos].address <= bound {
                if output.len().is_multiple_of(4096) {
                    check_cancel(cancel)?;
                }
                let item = batch[pos];
                if previous == Some(item.address) {
                    return Err(invalid(0, "duplicate object identifier"));
                }
                previous = Some(item.address);
                output.push(item)?;
                pos += 1;
            }
            if pos < end {
                runs.push(Reverse((batch[pos].address, pos, end)));
            }
        }
    }
    output.seal()?;
    Ok(output)
}

use std::time::{Duration, Instant};
struct BatchTimes {
    enabled: bool,
    read: Duration,
    process: Duration,
    sort: Duration,
}
fn elapsed(t: Option<Instant>) -> Duration {
    t.map_or(Duration::ZERO, |x| x.elapsed())
}
impl BatchTimes {
    fn new() -> Self {
        Self {
            enabled: PhaseTimer::start().0.is_some(),
            read: Duration::ZERO,
            process: Duration::ZERO,
            sort: Duration::ZERO,
        }
    }
    fn start(&self) -> Option<Instant> {
        self.enabled.then(Instant::now)
    }
    fn report(&self) {
        if self.enabled {
            use std::io::Write;
            for (phase, t) in [
                ("batch-read", self.read),
                ("batch-resolve", self.process),
                ("batch-sort-write", self.sort),
            ] {
                let _ = writeln!(
                    io::stderr().lock(),
                    "heap-build {phase} {:.6}",
                    t.as_secs_f64()
                );
            }
        }
    }
}

fn read_batch(
    input: &mut impl Iterator<Item = io::Result<ImportObjectFact>>,
    limit: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<ImportObjectFact>, ParseError> {
    let mut batch = Vec::with_capacity(limit);
    for item in input.take(limit) {
        if batch.len().is_multiple_of(4096) {
            check_cancel(cancel)?;
        }
        batch.push(item?);
    }
    Ok(batch)
}

// One batch ahead and one behind, with no unbounded queues. Only the caller
// emits edges and merges runs. Join older work before returning newer errors.
#[allow(clippy::too_many_arguments)]
fn pipeline_runs(
    input: &mut (impl Iterator<Item = io::Result<ImportObjectFact>> + Send),
    limit: usize,
    count: usize,
    dir: &Path,
    control: &ParallelControl<'_>,
    timings: &mut BatchTimes,
    mut process: impl FnMut(&mut [ImportObjectFact]) -> Result<(), ParseError>,
    mut accept: impl FnMut(usize, Objects) -> Result<(), ParseError>,
) -> Result<(), ParseError> {
    let cancel = control.cancelled;
    let timed = timings.enabled;
    let read = |input: &mut _| {
        let start = timed.then(Instant::now);
        let batch = read_batch(input, limit, cancel);
        (batch, elapsed(start))
    };
    let mut current = read(input);
    let mut previous = None;
    for number in 1..=count {
        let (batch, time) = current;
        timings.read += time;
        let (sorted, processed, next) = std::thread::scope(|scope| {
            let writer = previous
                .take()
                .map(|mut batch: Vec<ImportObjectFact>| {
                    std::thread::Builder::new().spawn_scoped(scope, move || {
                        let start = timed.then(Instant::now);
                        let run = spill_batch(&mut batch, dir, None, cancel)?;
                        Ok::<_, ParseError>((run, elapsed(start)))
                    })
                })
                .transpose()?;
            let reader = (number < count)
                .then(|| std::thread::Builder::new().spawn_scoped(scope, || read(input)));
            let start = timings.start();
            let processed = batch.and_then(|mut batch| {
                process(&mut batch)?;
                Ok(batch)
            });
            timings.process += elapsed(start);
            let sorted = writer
                .map(|w| {
                    w.join().map_err(|_| ParseError::WorkerPanicked {
                        worker: control.workers - 1,
                    })?
                })
                .transpose();
            let next = reader
                .map(|r| {
                    r?.join().map_err(|_| ParseError::WorkerPanicked {
                        worker: control.workers - 2,
                    })
                })
                .transpose();
            Ok::<_, ParseError>((sorted?, processed, next))
        })?;
        if let Some((run, t)) = sorted {
            timings.sort += t;
            accept(number - 1, run)?;
        }
        let mut batch = processed?;
        if let Some(next) = next? {
            current = next;
            previous = Some(batch);
        } else {
            let start = timings.start();
            let run = spill_batch(&mut batch, dir, Some(control), cancel)?;
            timings.sort += elapsed(start);
            return accept(number, run);
        }
    }
    Ok(())
}

pub(super) fn resolve<R: Read + Seek>(
    source: &mut Reader<R>,
    context: &ResolveContext<'_>,
    mut objects: Objects,
    edges: &mut Column<ImportEdgeFact>,
    parallel: Option<&ParallelControl<'_>>,
    cancel: &dyn Fn() -> bool,
) -> Result<Objects, ParseError> {
    // Two workers can overlap reading and sorting with the instance decoders.
    // Keep small, resident and low-worker imports on the sequential run path.
    let pipeline = parallel.filter(|p| {
        p.workers >= 4
            && objects.is_spilled()
            && objects.len() > objects.limit
            && objects.limit <= 1 << 20
    });
    let decoders = pipeline.map(|p| ParallelControl {
        workers: p.workers - 2,
        window: p.window,
        cancelled: p.cancelled,
    });
    let mut process = |batch: &mut [ImportObjectFact]| {
        if let Some(p) = decoders.as_ref().or(parallel) {
            resolve_objects_parallel(source, context, batch, edges, p)
        } else {
            resolve_objects(source, context, batch, edges, cancel)
        }
    };
    if !objects.is_spilled() {
        process(&mut objects.memory)?;
        sort_batch(&mut objects.memory, parallel, cancel)?;
        return Ok(objects);
    }
    let dir = objects
        .dir
        .clone()
        .ok_or_else(|| invalid(0, "missing scratch directory"))?;
    let limit = objects.limit.max(1);
    // One merge for medium-sized imports. Keep the smaller fan-in for
    // very long run lists, where multiple levels hold open files at once.
    let count = objects.len();
    let run_count = count.div_ceil(limit);
    let fan_in = if (33..=128).contains(&run_count) {
        128
    } else {
        32
    };
    let mut levels: Vec<Vec<Objects>> = Vec::new();
    let mut input = objects.iter()?;
    let mut timings = BatchTimes::new();
    let mut accept = |run_number: usize, mut run: Objects| -> Result<(), ParseError> {
        for level in 0.. {
            if levels.len() == level {
                levels.push(Vec::new());
            }
            levels[level].push(run);
            if run_number == run_count || levels[level].len() < fan_in {
                break;
            }
            run = merge(std::mem::take(&mut levels[level]), &dir, cancel)?;
        }
        Ok(())
    };
    if let Some(p) = pipeline {
        pipeline_runs(
            &mut input,
            limit,
            run_count,
            &dir,
            p,
            &mut timings,
            &mut process,
            &mut accept,
        )?;
    } else {
        for run_number in 1..=run_count {
            let started = timings.start();
            let mut batch = read_batch(&mut input, limit, cancel)?;
            timings.read += elapsed(started);
            let started = timings.start();
            process(&mut batch)?;
            timings.process += elapsed(started);
            let started = timings.start();
            let run = spill_batch(&mut batch, &dir, parallel, cancel)?;
            timings.sort += elapsed(started);
            drop(batch);
            accept(run_number, run)?;
        }
    }
    timings.report();
    drop(input);
    drop(objects);
    check_cancel(cancel)?;
    // Materialize only levels needed to bound the final reader fan-in.
    let mut runs = levels
        .pop()
        .ok_or_else(|| invalid(0, "empty spilled object column"))?;
    let mut carry = None;
    for mut level in levels {
        level.extend(carry);
        carry = match level.len() {
            0 | 1 => level.pop(),
            _ => Some(merge(level, &dir, cancel)?),
        };
    }
    runs.extend(carry);
    Ok(Column {
        count,
        sealed: true,
        merge: Some(Box::new(sorted_runs(runs))),
        ..Column::new(None, 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{SeekFrom, Write};

    fn fact(address: u64) -> ImportObjectFact {
        ObjectFact {
            address,
            class_address: Some(address ^ 42),
            record_offset: address.rotate_left(7),
            payload_offset: address,
            payload_len: 8,
            array_len: None,
            kind: ObjectKind::Instance,
            primitive_type: None,
            shallow_size: 24,
        }
        .into()
    }

    #[test]
    fn batch_append_preserves_partial_blocks_and_spill_boundaries() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let rows: Vec<_> = (0..(5 * ROWS + 111) as u64).map(fact).collect();
        for limit in [0, 1, ROWS - 1, ROWS, ROWS + 1, usize::MAX] {
            let mut column = Column::packed(Some(dir.path()), limit);
            column.push(rows[0])?;
            for batch in rows[1..].chunks(2 * ROWS + 3) {
                column.append_batch(batch)?;
            }
            column.append_batch(&[])?;
            assert_eq!(column.len(), rows.len());
            assert_eq!(column.iter()?.collect::<io::Result<Vec<_>>>()?, rows);
            assert!(column.append_batch(&rows[..1]).is_err());
        }
        Ok(())
    }

    #[test]
    fn block_scan_preserves_scalar_and_resident_order() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        for limit in [0, usize::MAX] {
            let mut c = Column::new(Some(dir.path()), limit);
            for i in 0..(ROWS * 2 + 1) {
                c.push(i as u32)?;
            }
            let mut n = 0;
            c.try_for_each_block(|start, block| {
                assert_eq!(start, n);
                for &item in block {
                    assert_eq!(item, n as u32);
                    n += 1;
                }
                Ok::<_, io::Error>(())
            })?;
            assert_eq!(n, c.len());
        }
        Ok(())
    }
    #[test]
    fn natural_runs_and_fragmented_batches_merge_complete_records() -> Result<(), ParseError> {
        let dir = tempfile::tempdir()?;
        let mut runs = Vec::new();
        let mut expected = Vec::new();
        for addresses in [
            vec![0, 1, 2, 3, 9, u64::MAX],
            vec![12, 14, 4, 7, 8, 5, 6, 10, 11, 13],
            (15..15 + MAX_RUNS as u64 + 1).rev().collect(),
        ] {
            let mut batch = addresses.into_iter().map(fact).collect::<Vec<_>>();
            expected.extend_from_slice(&batch);
            runs.push(spill_batch(&mut batch, dir.path(), None, &|| false)?);
        }
        expected.sort_unstable_by_key(|item| item.address);
        let mut merged = sorted_runs(runs);
        for _ in 0..2 {
            assert_eq!(merged.iter()?.collect::<Result<Vec<_>, _>>()?, expected);
        }
        Ok(())
    }

    #[test]
    fn duplicate_identifiers_fail_within_and_across_runs() -> Result<(), ParseError> {
        let dir = tempfile::tempdir()?;
        for addresses in [[0, 1, 1], [2, 1, 2]] {
            let result = spill_batch(&mut addresses.map(fact), dir.path(), None, &|| false);
            assert!(matches!(result, Err(ParseError::Invalid { .. })));
        }
        let mut merged = sorted_runs(vec![
            Column::memory(vec![fact(1), fact(u64::MAX)]),
            Column::memory(vec![fact(2), fact(u64::MAX)]),
        ]);
        let mut iter = merged.iter()?;
        assert!(matches!(iter.nth(3), Some(Err(ParseError::Invalid { .. }))));
        assert!(iter.next().is_none());
        Ok(())
    }

    #[test]
    fn cancellation_interrupts_long_winning_prefix() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut batch = (1..5000).chain([0]).map(fact).collect::<Vec<_>>();
        let polls = std::cell::Cell::new(0);
        let result = spill_batch(&mut batch, dir.path(), None, &|| {
            polls.set(polls.get() + 1);
            polls.get() == 3
        });
        assert!(matches!(result, Err(ParseError::Cancelled)));
        Ok(())
    }

    #[test]
    fn compressed_spill_rewinds_and_detects_damaged_blocks() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut col = Column::new(Some(dir.path()), 8);
        for i in 0..100_000u64 {
            col.push(i % 7)?;
        }
        for _ in 0..2 {
            for (i, item) in col.iter()?.enumerate() {
                assert_eq!(item?, i as u64 % 7);
            }
        }
        let file = col
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("expected spilled file"))?;
        assert!(file.metadata()?.len() < 100_000);
        file.seek(SeekFrom::Start(20))?;
        let mut byte = [0];
        file.read_exact(&mut byte)?;
        file.seek(SeekFrom::Start(20))?;
        file.write_all(&[byte[0] ^ 1])?;
        assert!(matches!(col.iter()?.next(), Some(Err(_))));
        Ok(())
    }
}
