use super::*;

/// For grouped sources, map dense ID to first raw edge and mark the start
/// of every run, including unknown sources, to terminate the preceding run.
/// A repeated source discards this optimization and triggers ordinary CSR.
pub(super) struct Runs {
    starts: Vec<u32>,
    boundaries: Vec<u64>,
}

impl Runs {
    pub(super) fn new(n: usize, edges: usize) -> Option<Self> {
        u32::try_from(edges).ok()?;
        Some(Self {
            starts: vec![UNKNOWN; n],
            boundaries: vec![0; edges.div_ceil(64)],
        })
    }

    pub(super) fn begin(&mut self, index: usize, source: u32) -> bool {
        self.boundaries[index / 64] |= 1 << (index % 64);
        if source == UNKNOWN {
            return true;
        }
        let start = &mut self.starts[source as usize];
        if *start != UNKNOWN {
            return false;
        }
        *start = index as u32;
        true
    }

    pub(super) fn write(
        self,
        file: &mut BufWriter<File>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(Section, Section)> {
        let starts = write_numbers(file, &self.starts, cancel)?;
        let boundaries = write_numbers(file, &self.boundaries, cancel)?;
        Ok((starts, boundaries))
    }
}

pub(super) fn incoming(
    file: &mut BufWriter<File>,
    mapped: &mut Column<MappedEdge>,
    n: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<(bool, Section, Section)> {
    if mapped.len() >= LIST_TAG as usize {
        let (offsets, body) = if u32::try_from(mapped.len()).is_ok() {
            write_direction::<u32>(file, mapped, n, |e| e.target, cancel)?
        } else {
            write_direction::<u64>(file, mapped, n, |e| e.target, cancel)?
        };
        return Ok((false, offsets, body));
    }

    // Until serialization a tagged slot holds degree minus two. This leaves
    // MAX available for absence even at the maximum supported degree.
    let mut slots = vec![UNKNOWN; n + 1];
    let mut singles = 0usize;
    let mut lists = 0usize;
    let mut known = 0usize;
    for (index, edge) in mapped.iter()?.enumerate() {
        if index.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        let target = edge?.target;
        if target == UNKNOWN {
            continue;
        }
        known += 1;
        let slot = &mut slots[target as usize];
        if *slot == UNKNOWN {
            *slot = index as u32;
            singles += 1;
        } else if *slot < LIST_TAG {
            *slot = LIST_TAG;
            singles -= 1;
            lists += 1;
        } else {
            *slot += 1;
        }
    }
    if lists > singles {
        // A degree word per list would cost more than the singleton savings.
        // Recover shifted counts in place without rereading mapped edges.
        let mut previous = 0;
        for (i, slot) in slots.iter_mut().enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            let count = match *slot {
                UNKNOWN => 0,
                value if value < LIST_TAG => 1,
                value => value - LIST_TAG + 2,
            };
            *slot = previous;
            previous = count;
        }
        let (offsets, body) = write_counted(file, mapped, slots, |e| e.target, cancel)?;
        return Ok((false, offsets, body));
    }

    slots.truncate(n);
    // Each list stores [degree, edge IDs...]. Its start fits below LIST_TAG
    // because the entire body is bounded by the number of known edges.
    let mut selected = ordinal::Ordinals::new(n);
    let mut cursors = Vec::with_capacity(lists);
    let mut next = 0usize;
    for (i, slot) in slots.iter_mut().enumerate() {
        if i.is_multiple_of(BUILD_STEP) {
            check(cancel)?;
        }
        if *slot >= LIST_TAG && *slot != UNKNOWN {
            let degree = *slot - LIST_TAG + 2;
            selected.mark(i);
            cursors.push(next as u32);
            *slot = LIST_TAG | next as u32;
            next += degree as usize + 1;
        }
    }
    let offsets = write_numbers(file, &slots, cancel)?;
    drop(slots);
    // Release all singleton slots before allocating the potentially large
    // list body. Only multi-edge targets need a mutable write cursor.
    debug_assert_eq!(next, known - singles + lists);
    let mut body = vec![0u32; next];
    if lists > 0 {
        selected.finish(cancel)?;
        debug_assert_eq!(selected.len(), lists);
        for (i, &start) in cursors.iter().enumerate() {
            if i.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            let end = cursors.get(i + 1).copied().unwrap_or(next as u32);
            body[start as usize] = end - start - 1;
        }
        for (index, edge) in mapped.iter()?.enumerate() {
            if index.is_multiple_of(BUILD_STEP) {
                check(cancel)?;
            }
            let target = edge?.target;
            if target != UNKNOWN
                && let Some(slot) = selected.get(target as usize)
            {
                cursors[slot] += 1;
                body[cursors[slot] as usize] = index as u32;
            }
        }
    }
    Ok((true, offsets, write_numbers(file, &body, cancel)?))
}
