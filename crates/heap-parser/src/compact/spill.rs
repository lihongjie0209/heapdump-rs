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

type ScratchWriter = BufWriter<FrameEncoder<File>>;

/// Sequential import column. Appending stops before the first read.
pub struct Column<T> {
    pub(super) memory: Vec<T>,
    dir: Option<PathBuf>,
    limit: usize,
    writer: Option<Box<ScratchWriter>>,
    file: Option<File>,
    count: usize,
    sealed: bool,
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
            file: None,
            count: 0,
            sealed: false,
        }
    }
    pub(super) fn memory(values: Vec<T>) -> Self {
        Self {
            count: values.len(),
            memory: values,
            ..Self::new(None, usize::MAX)
        }
    }
    fn spill(&mut self) -> io::Result<()> {
        if !self.is_spilled()
            && let Some(dir) = &self.dir
        {
            // Compress only private spill data. Block checksums detect corruption
            // before any field from a damaged block reaches the index builder.
            let frame = FrameInfo::new()
                .block_size(BlockSize::Max256KB)
                .block_checksums(true);
            let mut file = Box::new(BufWriter::with_capacity(
                64 * 1024,
                FrameEncoder::with_frame_info(frame, tempfile::tempfile_in(dir)?),
            ));
            for item in &self.memory {
                encode(&mut file, item)?;
            }
            self.memory = Vec::new();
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
            self.spill()?;
        }
        if let Some(file) = &mut self.writer {
            encode(file, &item)?;
        } else {
            self.memory.push(item);
        }
        self.count += 1;
        Ok(())
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn is_spilled(&self) -> bool {
        self.writer.is_some() || self.file.is_some()
    }
    fn seal(&mut self) -> io::Result<()> {
        self.sealed = true;
        if let Some(writer) = self.writer.take() {
            let encoder = writer.into_inner().map_err(|e| e.into_error())?;
            self.file = Some(encoder.finish().map_err(io::Error::other)?);
        }
        Ok(())
    }
    pub fn iter(&mut self) -> io::Result<impl Iterator<Item = io::Result<T>> + '_> {
        self.seal()?;
        let mut reader = if let Some(file) = &mut self.file {
            file.rewind()?;
            Some(BufReader::with_capacity(
                64 * 1024,
                FrameDecoder::new(BufReader::with_capacity(64 * 1024, file)),
            ))
        } else {
            None
        };
        let memory = &self.memory;
        Ok((0..self.count).map(move |i| match &mut reader {
            Some(input) => bincode::deserialize_from(input).map_err(io::Error::other),
            None => memory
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
fn merge(
    mut runs: Vec<Objects>,
    dir: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Objects, ParseError> {
    let mut inputs = runs
        .iter_mut()
        .map(Column::iter)
        .collect::<io::Result<Vec<_>>>()?;
    let mut heads = Vec::new();
    let mut heap = BinaryHeap::new();
    for (i, input) in inputs.iter_mut().enumerate() {
        let object = input.next().ok_or_else(|| invalid(0, "empty sort run"))??;
        heap.push(Reverse((object.address, i)));
        heads.push(object);
    }
    let mut output = Column::new(Some(dir), 0);
    let mut previous = None;
    while let Some(Reverse((address, i))) = heap.pop() {
        if output.len().is_multiple_of(4096) {
            check_cancel(cancel)?;
        }
        if previous == Some(address) {
            return Err(invalid(0, "duplicate object identifier"));
        }
        previous = Some(address);
        output.push(heads[i])?;
        if let Some(next) = inputs[i].next() {
            heads[i] = next?;
            heap.push(Reverse((heads[i].address, i)));
        }
    }
    output.seal()?;
    Ok(output)
}

pub(super) fn resolve<R: Read + Seek>(
    source: &mut Reader<R>,
    context: &ResolveContext<'_>,
    mut objects: Objects,
    edges: &mut Column<ImportEdgeFact>,
    parallel: Option<&ParallelControl<'_>>,
    cancel: &dyn Fn() -> bool,
) -> Result<Objects, ParseError> {
    let mut process = |batch: &mut [ImportObjectFact]| -> Result<(), ParseError> {
        if let Some(p) = parallel {
            resolve_objects_parallel(source, context, batch, edges, p)?;
            crate::address_sort::sort_objects_parallel(batch, p.workers, p.cancelled)?;
        } else {
            resolve_objects(source, context, batch, edges, cancel)?;
            crate::address_sort::sort_objects(batch, cancel)?;
        }
        if batch.windows(2).any(|w| w[0].address == w[1].address) {
            return Err(invalid(0, "duplicate object identifier"));
        }
        Ok(())
    };
    if !objects.is_spilled() {
        process(&mut objects.memory)?;
        return Ok(objects);
    }
    let dir = objects
        .dir
        .clone()
        .ok_or_else(|| invalid(0, "missing scratch directory"))?;
    let limit = objects.limit.max(1);
    // One merge for medium-sized imports. Keep the smaller fan-in for
    // very long run lists, where multiple levels hold open files at once.
    let fan_in = if (33..=128).contains(&objects.len().div_ceil(limit)) {
        128
    } else {
        32
    };
    let mut levels: Vec<Vec<Objects>> = Vec::new();
    let mut input = objects.iter()?;
    loop {
        let mut batch = Vec::with_capacity(limit);
        for item in input.by_ref().take(limit) {
            if batch.len().is_multiple_of(4096) {
                check_cancel(cancel)?;
            }
            batch.push(item?);
        }
        if batch.is_empty() {
            break;
        }
        process(&mut batch)?;
        let mut run = Column::new(Some(&dir), 0);
        for (i, item) in batch.into_iter().enumerate() {
            if i.is_multiple_of(4096) {
                check_cancel(cancel)?;
            }
            run.push(item)?;
        }
        run.seal()?;
        for level in 0.. {
            if levels.len() == level {
                levels.push(Vec::new());
            }
            levels[level].push(run);
            if levels[level].len() < fan_in {
                break;
            }
            run = merge(std::mem::take(&mut levels[level]), &dir, cancel)?;
        }
    }
    drop(input);
    drop(objects);
    let mut result = None;
    for mut runs in levels {
        if let Some(run) = result.take() {
            runs.push(run);
        }
        result = match runs.len() {
            0 | 1 => runs.pop(),
            _ => Some(merge(runs, &dir, cancel)?),
        };
    }
    result.ok_or_else(|| invalid(0, "empty spilled object column"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{SeekFrom, Write};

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
