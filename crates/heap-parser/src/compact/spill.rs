//! Private temporary storage. Only locally encoded, fixed-domain facts are read.
//! Scratch records are not a snapshot ABI and never contain Rust memory images.
use super::*;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs::File,
    io::{self, BufReader, BufWriter, Write},
    path::PathBuf,
};

/// Sequential import column. Appending stops before the first read.
pub struct Column<T> {
    pub(super) memory: Vec<T>,
    dir: Option<PathBuf>,
    limit: usize,
    file: Option<BufWriter<File>>,
    count: usize,
    sealed: bool,
}

fn encode<T: Serialize>(file: &mut BufWriter<File>, value: &T) -> io::Result<()> {
    bincode::serialize_into(file, value).map_err(io::Error::other)
}

impl<T: Copy + Serialize + DeserializeOwned> Column<T> {
    /// Spill after this many items. None keeps the standalone API in memory.
    pub fn new(dir: Option<&Path>, limit: usize) -> Self {
        Self {
            memory: Vec::new(),
            dir: dir.map(Path::to_owned),
            limit,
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
        if self.file.is_none()
            && let Some(dir) = &self.dir
        {
            let mut file = BufWriter::with_capacity(256 * 1024, tempfile::tempfile_in(dir)?);
            for item in &self.memory {
                encode(&mut file, item)?;
            }
            self.memory = Vec::new();
            self.file = Some(file);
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
        if let Some(file) = &mut self.file {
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
        self.file.is_some()
    }
    pub fn iter(&mut self) -> io::Result<impl Iterator<Item = io::Result<T>> + '_> {
        self.sealed = true;
        let mut reader = if let Some(file) = &mut self.file {
            file.flush()?;
            file.get_mut().rewind()?;
            Some(BufReader::with_capacity(128 * 1024, file.get_mut()))
        } else {
            None
        };
        let memory = &self.memory;
        Ok((0..self.count).map(move |i| match &mut reader {
            Some(input) => bincode::deserialize_from(input).map_err(io::Error::other),
            None => Ok(memory[i]),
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
    // Hierarchical merges cap open descriptors even for adversarial inputs.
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
        for level in 0.. {
            if levels.len() == level {
                levels.push(Vec::new());
            }
            levels[level].push(run);
            if levels[level].len() < 32 {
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
