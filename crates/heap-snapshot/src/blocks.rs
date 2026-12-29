//! Each block is independently seekable. Store little-endian word columns so
//! adjacent records' repeated values form long LZ4 runs. The first three words
//! are differences modulo 2^64 (including the first row relative to zero).
use crate::{Result, format::u64_at, invalid};
use lz4_flex::block;
use serde::{Deserialize, Serialize};
use std::io::Write;
use twox_hash::XxHash64;

pub(crate) const ROWS: usize = 512;
const CHECKSUM: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BlockSection {
    pub offset: u64,
    pub count: u64,
    // Absolute ends in the checksummed TOC avoid a second I/O per random read.
    ends: Vec<u64>,
}

impl BlockSection {
    pub fn end(&self) -> u64 {
        self.ends.last().copied().unwrap_or(self.offset)
    }

    pub fn validate(&self, width: u64) -> Result<()> {
        if self.ends.len() as u64 != self.count.div_ceil(ROWS as u64) {
            return Err(invalid("invalid block count"));
        }
        let mut start = self.offset;
        for (index, &end) in self.ends.iter().enumerate() {
            let max = block::get_maximum_output_size(self.rows(index) * width as usize);
            if !end
                .checked_sub(start)
                .is_some_and(|size| size > CHECKSUM as u64 && size <= (max + CHECKSUM) as u64)
            {
                return Err(invalid("invalid compressed block length"));
            }
            start = end;
        }
        Ok(())
    }

    fn rows(&self, index: usize) -> usize {
        (self.count - index as u64 * ROWS as u64).min(ROWS as u64) as usize
    }

    pub fn locate(&self, id: u64) -> Result<(u64, usize, usize)> {
        if id >= self.count {
            return Err(invalid("index outside compressed section"));
        }
        let index = (id / ROWS as u64) as usize;
        let start = if index == 0 {
            self.offset
        } else {
            self.ends[index - 1]
        };
        Ok((start, (self.ends[index] - start) as usize, self.rows(index)))
    }
}

pub(crate) struct Encoder<const WIDTH: usize> {
    section: BlockSection,
    columns: Vec<u8>,
    compressed: Vec<u8>,
    previous: [u64; 3],
    used: usize,
}

impl<const WIDTH: usize> Encoder<WIDTH> {
    pub fn new(offset: u64) -> Self {
        Self {
            section: BlockSection {
                offset,
                count: 0,
                ends: Vec::new(),
            },
            columns: vec![0; ROWS * WIDTH],
            compressed: vec![0; block::get_maximum_output_size(ROWS * WIDTH)],
            previous: [0; 3],
            used: 0,
        }
    }

    pub fn push(&mut self, output: &mut impl Write, record: &[u8; WIDTH]) -> Result<()> {
        for i in 0..WIDTH / 8 {
            let word = u64_at(record, i * 8);
            let encoded = if i < 3 {
                word.wrapping_sub(std::mem::replace(&mut self.previous[i], word))
            } else {
                word
            };
            let start = (i * ROWS + self.used) * 8;
            self.columns[start..start + 8].copy_from_slice(&encoded.to_le_bytes());
        }
        self.used += 1;
        self.section.count += 1;
        if self.used == ROWS {
            self.flush(output)?;
        }
        Ok(())
    }

    fn flush(&mut self, output: &mut impl Write) -> Result<()> {
        if self.used == 0 {
            return Ok(());
        }
        if self.used < ROWS {
            for i in 1..WIDTH / 8 {
                let start = i * ROWS * 8;
                self.columns
                    .copy_within(start..start + self.used * 8, i * self.used * 8);
            }
        }
        let size = block::compress_into(&self.columns[..self.used * WIDTH], &mut self.compressed)
            .map_err(|_| invalid("failed to compress block"))?;
        let bytes = &self.compressed[..size];
        let start = self.section.end();
        output.write_all(&XxHash64::oneshot(start, bytes).to_le_bytes())?;
        output.write_all(bytes)?;
        self.section.ends.push(
            start
                .checked_add((CHECKSUM + size) as u64)
                .ok_or_else(|| invalid("block offset overflow"))?,
        );
        self.used = 0;
        self.previous = [0; 3];
        Ok(())
    }

    pub fn finish(mut self, output: &mut impl Write) -> Result<BlockSection> {
        self.flush(output)?;
        Ok(self.section)
    }
}

pub(crate) fn unpack_columns(start: u64, bytes: &[u8], columns: &mut [u8]) -> Result<()> {
    if bytes.len() <= CHECKSUM || XxHash64::oneshot(start, &bytes[CHECKSUM..]) != u64_at(bytes, 0) {
        return Err(invalid("record block checksum mismatch"));
    }
    let size = block::decompress_into(&bytes[CHECKSUM..], columns)
        .map_err(|_| invalid("malformed compressed block"))?;
    if size != columns.len() {
        return Err(invalid("incorrect decoded block length"));
    }
    Ok(())
}

pub(crate) fn decode<const WIDTH: usize>(start: u64, bytes: &[u8], rows: usize) -> Result<Vec<u8>> {
    let mut columns = vec![0; rows * WIDTH];
    unpack_columns(start, bytes, &mut columns)?;
    let mut records = vec![0; columns.len()];

    for i in 0..WIDTH / 8 {
        let mut previous = 0u64;
        for (row, record) in records.chunks_exact_mut(WIDTH).enumerate() {
            let word = u64_at(&columns, (i * rows + row) * 8);
            previous = if i < 3 {
                previous.wrapping_add(word)
            } else {
                word
            };
            record[i * 8..i * 8 + 8].copy_from_slice(&previous.to_le_bytes());
        }
    }
    Ok(records)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::format::{decode_object, encode_object};
    use heap_model::compact::{ObjectFact, ObjectKind};

    #[test]
    fn independent_blocks_roundtrip_full_width_fields_and_short_tail() {
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(0);
        let objects: Vec<_> = (0..ROWS * 2 + ROWS - 1)
            .map(|i| {
                let address = u64::MAX - i as u64;
                ObjectFact {
                    address,
                    class_address: (i % 2 == 0).then_some(u64::MAX),
                    record_offset: address,
                    payload_offset: i as u64,
                    payload_len: u64::MAX,
                    array_len: (i % 2 == 0).then_some(u64::MAX),
                    kind: ObjectKind::PrimitiveArray,
                    primitive_type: (i % 2 == 0).then_some(0),
                    shallow_size: u64::MAX,
                }
            })
            .collect();
        for object in &objects {
            encoder.push(&mut bytes, &encode_object(object)).unwrap();
        }
        let mut section = encoder.finish(&mut bytes).unwrap();
        section.validate(64).unwrap();
        assert!(bytes.len() < objects.len() * 64);
        assert!(section.locate(objects.len() as u64).is_err());
        for index in [2, 0, 1] {
            let (start, size, rows) = section.locate((index * ROWS) as u64).unwrap();
            let block = &bytes[start as usize..start as usize + size];
            let decoded = decode::<64>(start, block, rows).unwrap();
            let facts = decoded
                .chunks_exact(64)
                .map(decode_object)
                .collect::<Result<Vec<_>>>()
                .unwrap();
            assert_eq!(facts, objects[index * ROWS..index * ROWS + rows]);
            assert!(decode::<64>(start, block, rows - 1).is_err());
            assert!(decode::<64>(start + 1, block, rows).is_err());
        }
        section.ends[1] = section.ends[0];
        assert!(section.validate(64).is_err());
        section.ends.pop();
        assert!(section.validate(64).is_err());
    }
}
