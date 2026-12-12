use super::{ParseError, invalid};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

pub(crate) struct Reader<R: Read + Seek = File> {
    source: BufReader<R>,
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
            source: BufReader::with_capacity(capacity, file),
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
    fn read<const N: usize>(&mut self) -> Result<[u8; N], ParseError> {
        self.ensure(N as u64)?;
        let mut b = [0; N];
        self.source.read_exact(&mut b)?;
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
        self.source.read_exact(&mut b)?;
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
