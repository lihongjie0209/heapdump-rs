//! Map a selected subset of dense IDs to consecutive slots. Prefix counts are
//! finalized once, then every lookup needs one mask and one popcount.
use super::{BUILD_STEP, Result, check};

pub(super) struct Ordinals {
    bits: Vec<u64>,
    bases: Vec<u32>,
    count: usize,
}

impl Ordinals {
    pub(super) fn new(n: usize) -> Self {
        Self {
            bits: vec![0; n.div_ceil(64)],
            bases: Vec::new(),
            count: 0,
        }
    }

    pub(super) fn mark(&mut self, id: usize) {
        self.bits[id / 64] |= 1 << (id % 64);
    }

    pub(super) fn finish(&mut self, cancel: &dyn Fn() -> bool) -> Result<()> {
        self.bases.clear();
        self.count = 0;
        for (i, word) in self.bits.iter().enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            self.bases.push(self.count as u32);
            self.count += word.count_ones() as usize;
        }
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.count
    }

    #[inline]
    pub(super) fn get(&self, id: usize) -> Option<usize> {
        let word = self.bits[id / 64];
        let mask = 1u64 << (id % 64);
        (word & mask != 0).then(|| self.rank(id))
    }
    #[inline]
    pub(super) fn rank(&self, id: usize) -> usize {
        let lower = (1u64 << (id % 64)) - 1;
        (self.bases[id / 64] + (self.bits[id / 64] & lower).count_ones()) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_marks_and_empty_words_preserve_dense_order() -> Result<()> {
        let mut ids = Ordinals::new(259);
        let present = [0, 63, 64, 65, 192, 258];
        for &i in present.iter().rev() {
            ids.mark(i);
            ids.mark(i);
        }
        ids.finish(&|| false)?;
        assert_eq!(ids.len(), present.len());
        for i in 0..259 {
            assert_eq!(ids.get(i), present.binary_search(&i).ok());
        }
        Ok(())
    }
}
