//! Transfer ownership of fixed-size batches from the spill reader to the
//! index builder, then to the encoder. Only the encoder writes the section.
use super::*;
use crate::blocks::BlockSection;
use std::sync::mpsc::sync_channel;

pub(super) fn write<T, const WIDTH: usize>(
    file: &mut BufWriter<File>,
    column: &mut Column<T>,
    cancel: &dyn Fn() -> bool,
    encode: impl Fn(&T) -> [u8; WIDTH] + Send,
    mut index: impl FnMut(usize, T) -> Result<()>,
) -> Result<BlockSection>
where
    T: Copy + Send + Sync + serde::Serialize + serde::de::DeserializeOwned,
{
    let mut encoder = Encoder::new(file.stream_position()?);
    if !column.is_spilled() || column.len() < 16 * BUILD_STEP {
        for (i, row) in column.iter()?.enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            let row = row?;
            index(i, row)?;
            encoder.push(file, &encode(&row))?;
        }
        return encoder.finish(file);
    }

    // Prime the merge readers on the importing thread. Their initial
    // allocations can reuse space released by the parser.
    let mut rows = column.iter()?;
    std::thread::scope(|scope| {
        // The entire pipeline owns at most four buffers. Disconnects break
        // the cycle on cancellation, worker failure or a short input.
        let (free, pool) = sync_channel(4);
        let (loaded, input) = sync_channel(1);
        let (ready, output) = sync_channel::<Vec<T>>(1);
        for _ in 0..4 {
            free.send(Vec::with_capacity(BUILD_STEP))
                .map_err(|_| invalid("cannot initialize batch pool"))?;
        }
        let writer = std::thread::Builder::new()
            .name("heap-block-writer".into())
            .spawn_scoped(scope, move || -> Result<_> {
                for mut batch in output {
                    for item in &batch {
                        encoder.push(file, &encode(item))?;
                    }
                    batch.clear();
                    let _ = free.send(batch);
                }
                encoder.finish(file)
            })?;
        let reader = std::thread::Builder::new()
            .name("heap-block-reader".into())
            .spawn_scoped(scope, move || -> Result<()> {
                while let Ok(mut batch) = pool.recv() {
                    for row in rows.by_ref().take(BUILD_STEP) {
                        batch.push(row?);
                    }
                    let last = batch.len() < BUILD_STEP;
                    if batch.is_empty() || loaded.send(batch).is_err() || last {
                        break;
                    }
                }
                Ok(())
            })?;
        let indexed = (|| -> Result<()> {
            let mut offset = 0;
            for batch in input {
                check(cancel)?;
                for &row in &batch {
                    index(offset, row)?;
                    offset += 1;
                }
                if ready.send(batch).is_err() {
                    break;
                }
            }
            Ok(())
        })();
        drop(ready);
        let read_result = reader.join();
        let written = writer.join();
        indexed?;
        read_result.map_err(|_| invalid("spill reader panicked"))??;
        written.map_err(|_| invalid("block writer panicked"))?
    })
}
