//! Allocation-free MSD radix sorting for the native object's full u64 address.
use crate::{ParseError, check_cancel};
use heap_model::compact::ImportObjectFact;

const SMALL: usize = 256;
// Real/synthetic measurements cover parallel sorting from one million records.
const PARALLEL_MIN: usize = 1_000_000;

pub(crate) fn sort_objects_parallel(
    objects: &mut [ImportObjectFact],
    workers: usize,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<(), ParseError> {
    check_cancel(cancelled)?;
    if !(1..=32).contains(&workers) {
        return Err(crate::invalid(0, "sort workers must be in 1..=32"));
    }
    if workers == 1 || objects.len() < PARALLEL_MIN {
        return sort_objects(objects, cancelled);
    }
    use rayon::prelude::*;
    // Decoder workers have already joined. An explicit private pool respects
    // the requested budget regardless of RAYON_NUM_THREADS or global pools.
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .thread_name(|index| format!("heap-sort-{index}"))
        .build()
        .map_err(|error| ParseError::Io(std::io::Error::other(error)))?;
    check_cancel(cancelled)?;
    pool.install(|| objects.par_sort_unstable_by_key(|object| object.address));
    // Rayon sorting has no cooperative interruption API. Join the bounded pool
    // before returning cancellation; never publish facts after cancellation.
    drop(pool);
    check_cancel(cancelled)
}

pub(crate) fn sort_objects(
    objects: &mut [ImportObjectFact],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ParseError> {
    check_cancel(cancelled)?;
    if objects.len() <= SMALL {
        objects.sort_unstable_by_key(|object| object.address);
        return Ok(());
    }
    let first = objects[0].address;
    let mut variation = 0u64;
    let mut previous = first;
    let mut ordered = true;
    for (index, object) in objects.iter().enumerate() {
        if index.is_multiple_of(4096) {
            check_cancel(cancelled)?;
        }
        variation |= first ^ object.address;
        ordered &= previous <= object.address;
        previous = object.address;
    }
    if ordered {
        return Ok(());
    }
    let shift = ((63 - variation.leading_zeros()) / 8) * 8;
    radix(objects, shift, cancelled)
}

fn radix(
    objects: &mut [ImportObjectFact],
    shift: u32,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ParseError> {
    check_cancel(cancelled)?;
    if objects.len() <= SMALL {
        objects.sort_unstable_by_key(|object| object.address);
        return Ok(());
    }
    let mut counts = [0usize; 256];
    for (index, object) in objects.iter().enumerate() {
        if index.is_multiple_of(4096) {
            check_cancel(cancelled)?;
        }
        counts[((object.address >> shift) & 255) as usize] += 1;
    }
    let mut next = [0usize; 256];
    let mut ends = [0usize; 256];
    let mut end = 0;
    for bucket in 0..256 {
        next[bucket] = end;
        end += counts[bucket];
        ends[bucket] = end;
    }
    // Each swap fills one position in its destination bucket. Only fixed-size
    // bucket cursors are retained; no second object table or unsafe moves.
    let mut steps = 0usize;
    for bucket in 0..256 {
        while next[bucket] < ends[bucket] {
            if steps.is_multiple_of(4096) {
                check_cancel(cancelled)?;
            }
            steps += 1;
            let target = ((objects[next[bucket]].address >> shift) & 255) as usize;
            if target == bucket {
                next[bucket] += 1;
            } else {
                objects.swap(next[bucket], next[target]);
                next[target] += 1;
            }
        }
    }
    if shift != 0 {
        let mut remaining = objects;
        for count in counts {
            let (bucket, tail) = remaining.split_at_mut(count);
            if count > 1 {
                radix(bucket, shift - 8, cancelled)?;
            }
            remaining = tail;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use heap_model::compact::{ObjectFact, ObjectKind};

    fn fact(address: u64, ordinal: u64) -> ImportObjectFact {
        ObjectFact {
            address,
            class_address: Some(ordinal),
            record_offset: ordinal,
            payload_offset: ordinal.wrapping_mul(3),
            payload_len: ordinal.wrapping_mul(5),
            array_len: Some(ordinal),
            kind: ObjectKind::Instance,
            primitive_type: None,
            shallow_size: ordinal.wrapping_mul(7),
        }
        .into()
    }

    #[test]
    fn complete_records_match_comparison_sort_across_address_distributions()
    -> Result<(), ParseError> {
        for count in [0, 1, 255, 256, 257, 4096, 35000] {
            for distribution in 0..6 {
                let mut state = 0x123456789abcdefu64;
                let mut values: Vec<_> = (0..count)
                    .map(|i| {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        let address = match distribution {
                            0 => state,
                            1 => 0xfffe000000000000 | (state & 0xfffff) << 3,
                            2 => i as u64,
                            3 => u64::MAX - i as u64,
                            4 => 42,
                            _ => (i % 2) as u64 * u64::MAX,
                        };
                        fact(address, i as u64)
                    })
                    .collect();
                let mut expected = values.clone();
                expected.sort_unstable_by_key(|v| v.address);
                sort_objects(&mut values, &|| false)?;
                assert!(values.windows(2).all(|p| p[0].address <= p[1].address));
                // Equal addresses have no ordering contract; verify every full
                // record survives, including duplicate-key inputs rejected later.
                values.sort_unstable_by_key(|v| v.record_offset);
                expected.sort_unstable_by_key(|v| v.record_offset);
                assert_eq!(values, expected);
            }
        }
        Ok(())
    }

    #[test]
    fn cancellation_is_checked_during_large_partition() {
        use std::cell::Cell;
        let mut values: Vec<_> = (0..20000).rev().map(|i| fact(i, i)).collect();
        let calls = Cell::new(0);
        let result = sort_objects(&mut values, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 9
        });
        assert!(matches!(result, Err(ParseError::Cancelled)));
    }

    #[test]
    fn parallel_sort_preserves_full_records_and_reports_pending_cancellation()
    -> Result<(), ParseError> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut values: Vec<_> = (0..PARALLEL_MIN as u64)
            .map(|i| fact(i.wrapping_mul(0x9e3779b97f4a7c15), i))
            .collect();
        let mut expected = values.clone();
        expected.sort_unstable_by_key(|v| v.address);
        sort_objects_parallel(&mut values, 2, &|| false)?;
        assert_eq!(values, expected);
        values.reverse();
        // A pending request observed after Rayon returns must suppress success,
        // even though the full table is already sorted and all tasks joined.
        let polls = AtomicUsize::new(0);
        let result = sort_objects_parallel(&mut values, 2, &|| {
            polls.fetch_add(1, Ordering::Relaxed) >= 2
        });
        assert!(matches!(result, Err(ParseError::Cancelled)));
        assert_eq!(values, expected);
        assert!(matches!(
            sort_objects_parallel(&mut values, 2, &|| true),
            Err(ParseError::Cancelled)
        ));
        Ok(())
    }
}
