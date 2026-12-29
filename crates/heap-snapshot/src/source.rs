//! Bounded freshness checks for indexes referencing a local, immutable HPROF.
use crate::{Result, invalid};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use twox_hash::XxHash64;
#[derive(PartialEq, Eq, Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SourceStamp {
    pub(crate) len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}
impl SourceStamp {
    pub(crate) fn read(metadata: &fs::Metadata) -> Result<Self> {
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (
                    metadata.dev(),
                    metadata.ino(),
                    metadata.ctime(),
                    metadata.ctime_nsec(),
                )
            },
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalSource {
    path: PathBuf,
    stamp: SourceStamp,
    fingerprint: String,
}

impl ExternalSource {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn size(&self) -> u64 {
        self.stamp.len
    }
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }
    pub fn capture(path: &Path) -> Result<Self> {
        let path = path.canonicalize()?;
        Ok(Self::sample(&path)?.0)
    }
    pub fn check_stamp(&self) -> Result<()> {
        if SourceStamp::read(&fs::metadata(&self.path)?)? != self.stamp {
            return Err(invalid(
                "source HPROF changed; rebuild the index with --force",
            ));
        }
        Ok(())
    }
    pub(crate) fn reopen(&self) -> Result<File> {
        let (current, file) = Self::sample(&self.path).map_err(|e| {
            invalid(format!(
                "cannot verify external HPROF {}: {e}",
                self.path.display()
            ))
        })?;
        if current != *self {
            return Err(invalid(
                "source HPROF changed; rebuild the index with --force",
            ));
        }
        Ok(file)
    }
    fn sample(path: &Path) -> Result<(Self, File)> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() || !path.is_absolute() {
            return Err(invalid("expected a regular HPROF at an absolute path"));
        }
        let stamp = SourceStamp::read(&meta)?;
        let mut file = File::open(path)?;
        let seed = XxHash64::oneshot(0, &serde_json::to_vec(&(path, &stamp))?);
        let hash = fingerprint(&mut file, stamp.len, seed)?;
        let binding = Self {
            path: path.into(),
            stamp,
            fingerprint: format!("sample-xxh64-v1:{hash:016x}"),
        };
        if SourceStamp::read(&file.metadata()?)? != binding.stamp {
            return Err(invalid("source changed while sampling"));
        }
        binding.check_stamp()?;
        Ok((binding, file))
    }
}

// Samples include both ends. Small inputs are read once without overlapping windows.
fn fingerprint(input: &mut (impl Read + Seek), len: u64, mut hash: u64) -> Result<u64> {
    const BLOCK: u64 = 65536;
    const WINDOWS: u64 = 16;
    let mut buf = vec![0; BLOCK as usize];
    let windows = len.div_ceil(BLOCK).clamp(1, WINDOWS);
    for i in 0..windows {
        let offset = if len <= BLOCK * WINDOWS {
            i * BLOCK
        } else {
            ((len - BLOCK) as u128 * i as u128 / (WINDOWS - 1) as u128) as u64
        };
        let bytes = &mut buf[..(len - offset).min(BLOCK) as usize];
        input.seek(SeekFrom::Start(offset))?;
        input.read_exact(bytes)?;
        if i == 0 && !bytes.starts_with(b"JAVA PROFILE ") {
            return Err(invalid("invalid HPROF signature"));
        }
        hash = XxHash64::oneshot(hash ^ offset, bytes);
    }
    Ok(hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_budget_includes_last_byte_and_skips_gaps() -> Result<()> {
        let mut data = vec![0; 4 * 1024 * 1024 + 3];
        data[..13].copy_from_slice(b"JAVA PROFILE ");
        let hash = |buf: &[u8]| fingerprint(&mut std::io::Cursor::new(buf), buf.len() as u64, 0);
        let initial = hash(&data)?;
        data[65536] = 1;
        assert_eq!(hash(&data)?, initial);
        let last = data.len() - 1;
        data[last] = 2;
        assert_ne!(hash(&data)?, initial);
        for size in [14, 65535, 65536, 65537, 1048576, 1048577] {
            let initial = hash(&data[..size])?;
            data[size - 1] ^= 1;
            assert_ne!(hash(&data[..size])?, initial);
            data[size - 1] ^= 1;
        }
        Ok(())
    }

    #[test]
    fn ten_gib_source_reads_exactly_one_mib() -> Result<()> {
        use std::io;
        #[derive(Default)]
        struct VirtualDump {
            pos: u64,
            read: u64,
        }
        impl Seek for VirtualDump {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                let SeekFrom::Start(pos) = to else {
                    return Err(io::Error::other("unexpected seek"));
                };
                self.pos = pos;
                Ok(pos)
            }
        }
        impl Read for VirtualDump {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                out.fill(0);
                if self.pos == 0 {
                    out[..13].copy_from_slice(b"JAVA PROFILE ");
                }
                self.read += out.len() as u64;
                self.pos += out.len() as u64;
                Ok(out.len())
            }
        }
        let mut input = VirtualDump::default();
        fingerprint(&mut input, 10 << 30, 0)?;
        assert_eq!(input.read, 1 << 20);
        assert_eq!(input.pos, 10 << 30);
        Ok(())
    }
}
