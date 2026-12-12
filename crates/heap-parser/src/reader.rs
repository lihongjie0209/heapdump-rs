use super::{ParseError, invalid};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

const INLINE_CAPACITY: usize = 128;

pub(crate) struct Reader<R: Read + Seek = File> {
    source: BufReader<R>,
    inline: [u8; INLINE_CAPACITY],
    inline_capacity: usize,
    inline_start: u64,
    inline_len: usize,
    inline_cursor: usize,
    position: u64,
    length: u64,
    boundary: u64,
}
impl<R: Read + Seek> Reader<R> {
    pub(crate) fn new(file: R) -> Result<Self, ParseError> {
        Self::with_capacity(1024 * 1024, file)
    }
    pub(crate) fn with_capacity(capacity: usize, mut file: R) -> Result<Self, ParseError> {
        let length = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(0))?;
        Ok(Self {
            // Tiny lazy records are read millions of times. Keep their buffer
            // inline; a zero-capacity BufReader forwards without allocating.
            source: BufReader::with_capacity(
                if capacity <= INLINE_CAPACITY {
                    0
                } else {
                    capacity
                },
                file,
            ),
            inline: [0; INLINE_CAPACITY],
            inline_capacity: if capacity <= INLINE_CAPACITY {
                capacity
            } else {
                0
            },
            inline_start: 0,
            inline_len: 0,
            inline_cursor: 0,
            position: 0,
            length,
            boundary: length,
        })
    }
    pub(crate) fn pos(&self) -> u64 {
        self.position
    }
    pub(crate) fn len(&self) -> u64 {
        self.length
    }
    pub(crate) fn limit(&self) -> u64 {
        self.boundary
    }
    pub(crate) fn set_limit(&mut self, limit: u64) -> Result<(), ParseError> {
        if limit < self.position || limit > self.length {
            return Err(invalid(self.position, "record extends past file boundary"));
        }
        self.boundary = limit;
        Ok(())
    }
    pub(crate) fn reset_limit(&mut self) {
        self.boundary = self.length;
    }
    pub(crate) fn seek(&mut self, position: u64) -> Result<(), ParseError> {
        if position > self.boundary {
            return Err(invalid(self.position, "seek exceeds record boundary"));
        }
        if self.inline_capacity != 0 {
            if position >= self.inline_start
                && position - self.inline_start <= self.inline_len as u64
            {
                self.inline_cursor = (position - self.inline_start) as usize;
            } else {
                self.source.seek(SeekFrom::Start(position))?;
                self.inline_start = position;
                self.inline_len = 0;
                self.inline_cursor = 0;
            }
            self.position = position;
            return Ok(());
        }
        // Relative seeks can consume the existing BufReader window; absolute seeks
        // would discard it for every small instance/array payload.
        if let Ok(delta) = i64::try_from(i128::from(position) - i128::from(self.position)) {
            self.source.seek_relative(delta)?;
        } else {
            self.source.seek(SeekFrom::Start(position))?;
        }
        self.position = position;
        Ok(())
    }
    pub(crate) fn require_elements(&self, count: u64, width: u64) -> Result<(), ParseError> {
        let bytes = count
            .checked_mul(width)
            .ok_or_else(|| invalid(self.position, "element byte length overflow"))?;
        self.ensure(bytes)
    }
    fn ensure(&self, count: u64) -> Result<(), ParseError> {
        if self
            .position
            .checked_add(count)
            .is_none_or(|end| end > self.boundary)
        {
            return Err(invalid(
                self.position,
                "truncated record or invalid element count",
            ));
        }
        Ok(())
    }
    pub(crate) fn skip(&mut self, count: u64) -> Result<(), ParseError> {
        self.ensure(count)?;
        self.seek(self.position + count)
    }
    fn read_exact(&mut self, mut output: &mut [u8]) -> Result<(), ParseError> {
        if self.inline_capacity == 0 {
            self.source.read_exact(output)?;
            return Ok(());
        }
        let mut copied = 0_u64;
        while !output.is_empty() {
            if self.inline_cursor == self.inline_len {
                let count = loop {
                    match self.source.read(&mut self.inline[..self.inline_capacity]) {
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        result => break result?,
                    }
                };
                if count == 0 {
                    return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
                }
                self.inline_start = self.position + copied;
                self.inline_len = count;
                self.inline_cursor = 0;
            }
            let count = output.len().min(self.inline_len - self.inline_cursor);
            output[..count]
                .copy_from_slice(&self.inline[self.inline_cursor..self.inline_cursor + count]);
            self.inline_cursor += count;
            copied += count as u64;
            output = &mut output[count..];
        }
        Ok(())
    }
    fn read<const N: usize>(&mut self) -> Result<[u8; N], ParseError> {
        self.ensure(N as u64)?;
        let mut b = [0; N];
        self.read_exact(&mut b)?;
        self.position += N as u64;
        Ok(b)
    }
    pub(crate) fn bytes(&mut self, count: u64) -> Result<Vec<u8>, ParseError> {
        self.ensure(count)?;
        let count = usize::try_from(count)
            .map_err(|_| invalid(self.position, "allocation length overflow"))?;
        let mut b = Vec::new();
        b.try_reserve_exact(count)
            .map_err(|_| invalid(self.position, "allocation failed"))?;
        b.resize(count, 0);
        self.read_exact(&mut b)?;
        self.position += count as u64;
        Ok(b)
    }
    pub(crate) fn u8(&mut self) -> Result<u8, ParseError> {
        Ok(self.read::<1>()?[0])
    }
    pub(crate) fn u16(&mut self) -> Result<u16, ParseError> {
        Ok(u16::from_be_bytes(self.read()?))
    }
    pub(crate) fn u32(&mut self) -> Result<u32, ParseError> {
        Ok(u32::from_be_bytes(self.read()?))
    }
    pub(crate) fn u64(&mut self) -> Result<u64, ParseError> {
        Ok(u64::from_be_bytes(self.read()?))
    }
    pub(crate) fn id(&mut self, width: u32) -> Result<u64, ParseError> {
        match width {
            4 => Ok(u64::from(self.u32()?)),
            8 => self.u64(),
            _ => Err(invalid(self.position, "invalid identifier width")),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn inline_and_heap_buffers_match_across_refills_seeks_and_limits() {
        let bytes: Vec<u8> = (0..1024).map(|v| (v ^ (v >> 8)) as u8).collect();
        for capacity in [0, 1, 7, 32, 128, 129, 8192] {
            let mut input = Reader::with_capacity(capacity, Cursor::new(&bytes)).unwrap();
            assert_eq!(input.len(), bytes.len() as u64);
            assert_eq!(input.bytes(257).unwrap(), bytes[..257]);
            for position in [200, 201, 0, 127, 128, 129, 1020] {
                input.seek(position).unwrap();
                assert_eq!(
                    input.u32().unwrap(),
                    u32::from_be_bytes(
                        bytes[position as usize..position as usize + 4]
                            .try_into()
                            .unwrap()
                    )
                );
                assert_eq!(input.pos(), position + 4);
            }
            input.seek(100).unwrap();
            input.set_limit(105).unwrap();
            assert_eq!(input.bytes(5).unwrap(), bytes[100..105]);
            assert!(input.u8().is_err());
            assert!(input.seek(106).is_err());
            input.reset_limit();
            assert_eq!(input.u8().unwrap(), bytes[105]);
            input.seek(1024).unwrap();
            assert!(input.u8().is_err());
        }
    }

    struct ShortReads {
        source: Cursor<Vec<u8>>,
        interrupted: bool,
    }
    impl Read for ShortReads {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            let count = output.len().min(3);
            self.source.read(&mut output[..count])
        }
    }
    impl Seek for ShortReads {
        fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
            self.source.seek(from)
        }
    }
    #[test]
    fn inline_buffer_handles_short_reads_interrupts_and_physical_truncation() {
        let source = ShortReads {
            source: Cursor::new((0..64).collect()),
            interrupted: false,
        };
        let mut input = Reader::with_capacity(32, source).unwrap();
        assert_eq!(input.u64().unwrap(), 0x0001020304050607);
        input.seek(3).unwrap();
        assert_eq!(input.bytes(40).unwrap(), (3..43).collect::<Vec<_>>());
        input.source.get_mut().source.get_mut().truncate(44);
        input.seek(60).unwrap();
        assert!(input.u32().is_err());
    }
}
