//! Lossless scratch encoding. Nearby objects tend to have similar addresses,
//! lengths and offsets. Separate their deltas so LZ4 sees repeated strides.
use super::*;
use std::io::Write;

pub(super) const ROWS: usize = 1024;

/// Convert a private import row to explicit words, independent of Rust layout.
/// Neither these words nor their deltas are part of the snapshot file format.
pub trait SpillWords<const N: usize>: Copy {
    fn words(self) -> [u64; N];
    fn from_words(words: [u64; N]) -> io::Result<Self>;
}

pub(super) struct Codec<T> {
    pub write: fn(&mut ScratchWriter, &[T]) -> io::Result<()>,
    pub read: fn(&mut dyn Read, &mut Vec<T>, usize) -> io::Result<()>,
}

impl<T: Copy + Serialize + DeserializeOwned> Column<T> {
    pub fn packed<const N: usize>(dir: Option<&Path>, limit: usize) -> Self
    where
        T: SpillWords<N>,
    {
        Self {
            codec: Some(Codec {
                write: write_block::<T, N>,
                read: read_block::<T, N>,
            }),
            ..Self::new(dir, limit)
        }
    }
}

fn write_block<T: SpillWords<N>, const N: usize>(
    out: &mut ScratchWriter,
    rows: &[T],
) -> io::Result<()> {
    let mut data = [[0u8; ROWS * 8]; N];
    let mut last = [0u64; N];
    for (i, row) in rows.iter().enumerate() {
        let values = row.words();
        for j in 0..N {
            let delta = values[j].wrapping_sub(last[j]);
            data[j][8 * i..8 * i + 8].copy_from_slice(&delta.to_le_bytes());
        }
        last = values;
    }
    for column in data.iter() {
        out.write_all(&column[..rows.len() * 8])?;
    }
    Ok(())
}

fn read_block<T: SpillWords<N>, const N: usize>(
    input: &mut dyn Read,
    rows: &mut Vec<T>,
    count: usize,
) -> io::Result<()> {
    let mut data = [[0u8; ROWS * 8]; N];
    for column in &mut data {
        input.read_exact(&mut column[..count * 8])?;
    }
    let mut last = [0u64; N];
    for i in 0..count {
        for j in 0..N {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&data[j][i * 8..i * 8 + 8]);
            last[j] = last[j].wrapping_add(u64::from_le_bytes(bytes));
        }
        rows.push(T::from_words(last)?);
    }
    Ok(())
}

fn bad_tag() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid scratch record tag")
}
impl SpillWords<8> for ImportObjectFact {
    fn words(self) -> [u64; 8] {
        let kind = match self.kind {
            ObjectKind::Class => 0,
            ObjectKind::Instance => 1,
            ObjectKind::ObjectArray => 2,
            ObjectKind::PrimitiveArray => 3,
        };
        let tag = kind
            | (u64::from(self.class_address().is_some()) << 2)
            | (u64::from(self.array_len().is_some()) << 3)
            | (u64::from(self.primitive_type.is_some()) << 4)
            | (u64::from(self.primitive_type.unwrap_or_default()) << 8);
        [
            self.address,
            self.record_offset,
            self.payload_offset.wrapping_sub(self.record_offset),
            self.class_address().unwrap_or_default(),
            self.payload_len,
            self.array_len().unwrap_or_default(),
            self.shallow_size,
            tag,
        ]
    }
    fn from_words(
        [
            address,
            record_offset,
            gap,
            class,
            payload_len,
            len,
            shallow_size,
            tag,
        ]: [u64; 8],
    ) -> io::Result<Self> {
        if tag & !0xff1f != 0 {
            return Err(bad_tag());
        }
        let kind = match tag & 3 {
            0 => ObjectKind::Class,
            1 => ObjectKind::Instance,
            2 => ObjectKind::ObjectArray,
            _ => ObjectKind::PrimitiveArray,
        };
        Ok(ObjectFact {
            address,
            record_offset,
            payload_offset: record_offset.wrapping_add(gap),
            class_address: (tag & 4 != 0).then_some(class),
            payload_len,
            array_len: (tag & 8 != 0).then_some(len),
            shallow_size,
            kind,
            primitive_type: (tag & 16 != 0).then_some((tag >> 8) as u8),
        }
        .into())
    }
}

impl SpillWords<3> for ImportEdgeFact {
    fn words(self) -> [u64; 3] {
        use ReferenceSite::*;
        let (site, arg) = match self.site() {
            InstanceField(n) => (0, u64::from(n)),
            StaticField(n) => (1, u64::from(n)),
            ArrayElement(n) => (2, n),
            Class => (3, 0),
            Superclass => (4, 0),
            ClassLoader => (5, 0),
            Signers => (6, 0),
            ProtectionDomain => (7, 0),
            ConstantPool(n) => (8, u64::from(n)),
            Reserved(n) => (9, u64::from(n)),
        };
        [
            self.source,
            self.target,
            arg | (site << 32) | (u64::from(self.strength == EdgeStrength::Weak) << 40),
        ]
    }
    fn from_words([source, target, tag]: [u64; 3]) -> io::Result<Self> {
        use ReferenceSite::*;
        let n = tag as u32;
        let site = match (tag >> 32) & 255 {
            0 => InstanceField(n),
            1 => StaticField(n),
            2 => ArrayElement(u64::from(n)),
            3 => Class,
            4 => Superclass,
            5 => ClassLoader,
            6 => Signers,
            7 => ProtectionDomain,
            8 => ConstantPool(n),
            9 => Reserved(u8::try_from(n).map_err(|_| bad_tag())?),
            _ => return Err(bad_tag()),
        };
        let strength = match tag >> 40 {
            0 => EdgeStrength::Strong,
            1 => EdgeStrength::Weak,
            _ => return Err(bad_tag()),
        };
        EdgeFact {
            source,
            target,
            site,
            strength,
        }
        .try_into()
        .map_err(|_| bad_tag())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_preserve_presence_and_wrapping_at_block_and_spill_boundaries() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let rows: Vec<ImportObjectFact> = (0..ROWS * 4 + 17)
            .map(|i| {
                let value = if i % 2 == 0 {
                    u64::MAX - i as u64
                } else {
                    i as u64
                };
                ObjectFact {
                    address: value,
                    class_address: (i % 3 != 0).then_some(0),
                    record_offset: value,
                    payload_offset: !value,
                    payload_len: value,
                    array_len: (i % 4 != 0).then_some(u64::MAX),
                    shallow_size: !value,
                    kind: [
                        ObjectKind::Class,
                        ObjectKind::Instance,
                        ObjectKind::ObjectArray,
                        ObjectKind::PrimitiveArray,
                    ][i % 4],
                    primitive_type: (i % 5 != 0).then_some(i as u8),
                }
                .into()
            })
            .collect();
        for limit in [0, 1, ROWS - 1, ROWS, ROWS + 1, ROWS * 2 + 5] {
            let mut col = Column::packed(Some(dir.path()), limit);
            for &item in &rows {
                col.push(item)?;
            }
            assert_eq!(col.iter()?.nth(ROWS).transpose()?, Some(rows[ROWS]));
            assert_eq!(col.iter()?.collect::<io::Result<Vec<_>>>()?, rows);
        }
        Ok(())
    }

    #[test]
    fn references_round_trip_all_sites_and_detect_damage() -> io::Result<()> {
        use ReferenceSite::*;
        let dir = tempfile::tempdir()?;
        let mut col = Column::packed(Some(dir.path()), 0);
        let sites = [
            InstanceField(u32::MAX),
            StaticField(10),
            ArrayElement(u64::from(u32::MAX)),
            Class,
            Superclass,
            ClassLoader,
            Signers,
            ProtectionDomain,
            ConstantPool(0),
            Reserved(255),
        ];
        let mut rows = Vec::new();
        for i in 0..2 * ROWS {
            let edge = ImportEdgeFact::try_from(EdgeFact {
                source: i as u64,
                target: u64::MAX - i as u64,
                site: sites[i % sites.len()],
                strength: if i % 3 == 0 {
                    EdgeStrength::Strong
                } else {
                    EdgeStrength::Weak
                },
            })
            .map_err(io::Error::other)?;
            rows.push(edge);
            col.push(edge)?;
        }
        assert_eq!(col.iter()?.collect::<io::Result<Vec<_>>>()?, rows);
        let file = col
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("missing file"))?;
        file.set_len(12)?;
        assert!(matches!(col.iter()?.next(), Some(Err(_))));
        Ok(())
    }
}
