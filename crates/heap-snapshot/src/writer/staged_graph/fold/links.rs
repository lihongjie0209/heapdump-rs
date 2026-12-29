use super::{DEAD, Result, UNKNOWN, poll};
use crate::writer::ordinal::Ordinals;

// Most parents are adjacent to their children in address order. Store a
// signed distance biased by 126, with two sentinels and one escape code.
// Promoting an escaped link never shifts the remaining exception slots.
const FAR: u8 = 253;
const CORE: u8 = 254;
const UNREACHABLE: u8 = 255;

pub(super) enum Links {
    Direct(Vec<u32>),
    Relative {
        codes: Vec<u8>,
        far: Ordinals,
        values: Vec<u32>,
    },
}
fn code(i: usize, p: u32) -> u8 {
    match p {
        UNKNOWN => CORE,
        DEAD => UNREACHABLE,
        _ => ((i64::from(p) - i as i64 + 126) as u64).min(u64::from(FAR)) as u8,
    }
}

impl Links {
    pub(super) fn pack(source: Vec<u32>, cancel: &dyn Fn() -> bool) -> Result<Self> {
        let n = source.len();
        let mut count = 0;
        for (i, &p) in source.iter().enumerate() {
            poll(i, cancel)?;
            count += usize::from(code(i, p) == FAR);
        }
        if count > n / 2 {
            return Ok(Self::Direct(source));
        }
        let mut codes = Vec::with_capacity(n);
        let mut values = Vec::with_capacity(count);
        let mut far = Ordinals::new(n);
        for (i, p) in source.into_iter().enumerate() {
            poll(i, cancel)?;
            let c = code(i, p);
            codes.push(c);
            if c == FAR {
                far.mark(i);
                values.push(p);
            }
        }
        far.finish(cancel)?;
        Ok(Self::Relative { codes, far, values })
    }
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Direct(v) => v.len(),
            Self::Relative { codes, .. } => codes.len(),
        }
    }
    #[inline]
    pub(super) fn core(&self, i: usize) -> bool {
        match self {
            Self::Direct(v) => v[i] == UNKNOWN,
            Self::Relative { codes, .. } => codes[i] == CORE,
        }
    }
    pub(super) fn promote(&mut self, i: usize) {
        match self {
            Self::Direct(v) => v[i] = UNKNOWN,
            Self::Relative { codes, .. } => codes[i] = CORE,
        }
    }
    #[inline]
    pub(super) fn get(&self, i: usize) -> u32 {
        match self {
            Self::Direct(v) => v[i],
            Self::Relative { codes, far, values } => match codes[i] {
                FAR => values[far.rank(i)],
                CORE => UNKNOWN,
                UNREACHABLE => DEAD,
                distance => (i as u32)
                    .wrapping_add(u32::from(distance))
                    .wrapping_sub(126),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_distances_sentinels_and_promoted_exception() -> Result<()> {
        let mut expected: Vec<_> = (0..1024u32).map(|i| i.saturating_sub(126)).collect();
        for (i, v) in expected[300..555].iter_mut().enumerate() {
            *v = (300 + 2 * i - 127) as u32;
        }
        expected[63] = 999;
        expected[64] = UNKNOWN;
        expected[65] = DEAD;
        let mut table = Links::pack(expected.clone(), &|| false)?;
        assert!(matches!(table, Links::Relative { .. }));
        table.promote(63);
        expected[63] = UNKNOWN;
        for (i, p) in expected.into_iter().enumerate() {
            assert_eq!(table.get(i), p);
        }
        let direct = Links::pack((0..1024).rev().collect(), &|| false)?;
        assert!(matches!(direct, Links::Direct(_)));
        Ok(())
    }
}
