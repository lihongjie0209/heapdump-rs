//! Independent, bounded file views with HPROF-relative positions.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::{ParseError, invalid};

pub(crate) struct SourceWindow {
    path: PathBuf,
    base: u64,
    length: u64,
}

impl SourceWindow {
    pub(crate) fn new(path: &Path, base: u64, length: u64) -> Result<Self, ParseError> {
        let end = base
            .checked_add(length)
            .ok_or_else(|| invalid(0, "embedded HPROF segment length overflow"))?;
        if end > std::fs::metadata(path)?.len() {
            return Err(invalid(0, "embedded HPROF segment exceeds file length"));
        }
        Ok(Self {
            path: path.to_owned(),
            base,
            length,
        })
    }

    pub(crate) fn open(&self) -> Result<WindowFile, ParseError> {
        let mut file = File::open(&self.path)?;
        if self.base + self.length > file.metadata()?.len() {
            return Err(invalid(0, "embedded HPROF segment exceeds file length"));
        }
        file.seek(SeekFrom::Start(self.base))?;
        Ok(WindowFile {
            file,
            base: self.base,
            length: self.length,
            position: 0,
        })
    }
}

pub(crate) struct WindowFile {
    file: File,
    base: u64,
    length: u64,
    position: u64,
}

impl Read for WindowFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let remaining = self.length - self.position;
        let count = buffer
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let read = self.file.read(&mut buffer[..count])?;
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for WindowFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let position = match from {
            SeekFrom::Start(position) => i128::from(position),
            SeekFrom::Current(delta) => i128::from(self.position) + i128::from(delta),
            SeekFrom::End(delta) => i128::from(self.length) + i128::from(delta),
        };
        if position < 0 || position > i128::from(self.length) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside embedded HPROF segment",
            ));
        }
        let position = position as u64;
        self.file.seek(SeekFrom::Start(self.base + position))?;
        self.position = position;
        Ok(position)
    }
}
