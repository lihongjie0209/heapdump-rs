//! Streaming address-to-ordinal index. A single remote or unaligned object
//! only changes the representation of its own 64 KiB page.
use super::{BUILD_STEP, Result, UNKNOWN, check};

#[derive(Default)]
pub(super) struct Builder {
    index: AddressIndex,
    pending: Vec<u16>,
    page: u64,
    count: u32,
}

struct Page {
    number: u64,
    first: u32,
    len: u32,
    offset: usize,
    dense: bool,
}

#[derive(Default)]
pub(super) struct AddressIndex {
    pages: Vec<Page>,
    direct: Vec<u32>,
    sparse: Vec<u16>,
    masks: Vec<u64>,
    ranks: Vec<u16>,
}

impl Builder {
    // The caller validates strict address order and the u32 object bound.
    pub(super) fn push(&mut self, address: u64) {
        let number = address >> 16;
        if number != self.page {
            self.flush();
            self.page = number;
        }
        self.pending.push(address as u16);
        self.count += 1;
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let len = self.pending.len() as u32;
        let first = self.count - len;
        let dense = len >= 768 && self.pending.iter().all(|v| v & 7 == 0);
        let index = &mut self.index;
        let offset = if dense {
            let start = index.masks.len();
            index.masks.resize(start + 128, 0);
            for &low in &self.pending {
                index.masks[start + (low >> 9) as usize] |= 1 << ((low >> 3) & 63);
            }
            // At most 8192 aligned addresses per page.
            let mut ordinal = 0u16;
            for mask in &index.masks[start..] {
                index.ranks.push(ordinal);
                ordinal += mask.count_ones() as u16;
            }
            start
        } else {
            let start = index.sparse.len();
            index.sparse.extend_from_slice(&self.pending);
            start
        };
        index.pages.push(Page {
            number: self.page,
            first,
            len,
            offset,
            dense,
        });
        self.pending.clear();
    }

    pub(super) fn finish(mut self, cancel: &dyn Fn() -> bool) -> Result<AddressIndex> {
        self.flush();
        let mut index = self.index;
        check(cancel)?;
        if let (Some(first), Some(last)) = (index.pages.first(), index.pages.last()) {
            let span = last.number - first.number + 1;
            if span <= (index.pages.len() as u64 * 8).min(1 << 24) {
                index.direct = vec![UNKNOWN; span as usize];
                for (i, page) in index.pages.iter().enumerate() {
                    if i.is_multiple_of(BUILD_STEP) {
                        check(cancel)?;
                    }
                    index.direct[(page.number - first.number) as usize] = i as u32;
                }
            }
        }
        Ok(index)
    }
}

impl AddressIndex {
    #[cfg(test)]
    pub(super) fn new(addresses: &[u64], cancel: &dyn Fn() -> bool) -> Result<Self> {
        let mut b = Builder::default();
        for (i, &a) in addresses.iter().enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            b.push(a);
        }
        b.finish(cancel)
    }

    pub(super) fn get(&self, address: u64) -> Option<u32> {
        let number = address >> 16;
        let id = if self.direct.is_empty() {
            self.pages
                .binary_search_by_key(&number, |p| p.number)
                .ok()?
        } else {
            let slot = usize::try_from(number.checked_sub(self.pages[0].number)?).ok()?;
            *self.direct.get(slot)? as usize
        };
        let page = self.pages.get(id)?;
        let low = address as u16;
        if !page.dense {
            let pos = self.sparse[page.offset..page.offset + page.len as usize]
                .binary_search(&low)
                .ok()?;
            return Some(page.first + pos as u32);
        }
        if low & 7 != 0 {
            return None;
        }
        let word = page.offset + (low >> 9) as usize;
        let mask = self.masks[word];
        let bit = 1u64 << ((low >> 3) & 63);
        (mask & bit != 0)
            .then(|| page.first + u32::from(self.ranks[word]) + (mask & (bit - 1)).count_ones())
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.direct.capacity() * 4
            + self.pages.capacity() * size_of::<Page>()
            + self.masks.capacity() * 8
            + self.ranks.capacity() * 2
            + self.sparse.capacity() * 2
    }
}
