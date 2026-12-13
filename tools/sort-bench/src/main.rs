use heap_model::compact::{ImportObjectFact, ObjectFact, ObjectKind};
pub use heap_parser::ParseError;
use rayon::prelude::*;
use rdst::{RadixKey, RadixSort};
use sha2::{Digest, Sha256};
use std::{error::Error, path::Path, time::Instant};
fn invalid(offset: u64, message: impl Into<String>) -> ParseError {
    ParseError::Invalid {
        offset,
        message: message.into(),
    }
}
fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), ParseError> {
    if cancelled() {
        Err(ParseError::Cancelled)
    } else {
        Ok(())
    }
}
#[path = "../../../crates/heap-parser/src/address_sort.rs"]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Only MSD is reused; the budgeted parallel helper is measured through the parser probe"
    )
)]
mod address_sort;

const ALGORITHMS: [&str; 6] = [
    "std",
    "msd",
    "radsort",
    "radsort-cached",
    "rayon2",
    "rdst-indirect2",
];
#[derive(Clone, Copy)]
struct Index {
    key: u64,
    position: usize,
}
impl RadixKey for Index {
    const LEVELS: usize = 8;
    fn get_level(&self, level: usize) -> u8 {
        (self.key >> (level * 8)) as u8
    }
}
fn sort(values: &mut [ImportObjectFact], algorithm: &str) -> Result<(), Box<dyn Error>> {
    match algorithm {
        "std" => values.sort_unstable_by_key(|v| v.address),
        "msd" => address_sort::sort_objects(values, &|| false)?,
        "radsort" => radsort::sort_by_key(values, |v| v.address),
        "radsort-cached" => radsort::sort_by_cached_key(values, |v| v.address),
        "rayon2" => values.par_sort_unstable_by_key(|v| v.address),
        "rdst-indirect2" => {
            let mut indices: Vec<_> = values
                .iter()
                .enumerate()
                .map(|(position, v)| Index {
                    key: v.address,
                    position,
                })
                .collect();
            indices.radix_sort_builder().with_low_mem_tuner().sort();
            let mut destinations = vec![0usize; values.len()];
            for (to, index) in indices.iter().enumerate() {
                destinations[index.position] = to;
            }
            drop(indices);
            for i in 0..values.len() {
                while destinations[i] != i {
                    let to = destinations[i];
                    values.swap(i, to);
                    destinations.swap(i, to);
                }
            }
        }
        _ => return Err("unknown algorithm".into()),
    }
    Ok(())
}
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
fn synthetic(count: usize, distribution: &str) -> Result<Vec<ImportObjectFact>, Box<dyn Error>> {
    let mut state = 0x123456789abcdefu64;
    (0..count)
        .map(|i| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let key = match distribution {
                "random" => state,
                "aligned" => 0x300000000 | ((state & 0xffffffffff) << 3),
                "sorted" => i as u64,
                "reversed" => u64::MAX - i as u64,
                "equal" => 42,
                "runs" => ((i / 4096) as u64 ^ 0x5555) * 4096 + (i % 4096) as u64,
                _ => return Err("invalid distribution".into()),
            };
            Ok(fact(key, i as u64))
        })
        .collect()
}
fn digest(values: &[ImportObjectFact]) -> String {
    let mut hash = Sha256::new();
    for value in values {
        let f = value.to_fact();
        hash.update([
            match f.kind {
                ObjectKind::Class => 0,
                ObjectKind::Instance => 1,
                ObjectKind::ObjectArray => 2,
                ObjectKind::PrimitiveArray => 3,
            },
            u8::from(f.class_address.is_some()),
            u8::from(f.array_len.is_some()),
            u8::from(f.primitive_type.is_some()),
            f.primitive_type.unwrap_or(0),
        ]);
        for n in [
            f.address,
            f.class_address.unwrap_or(0),
            f.record_offset,
            f.payload_offset,
            f.payload_len,
            f.array_len.unwrap_or(0),
            f.shallow_size,
        ] {
            hash.update(n.to_le_bytes());
        }
    }
    format!("{:x}", hash.finalize())
}
fn run() -> Result<(), Box<dyn Error>> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build_global()?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [mode, input, parameter] = args.as_slice() else {
        return Err("arguments: synthetic COUNT DISTRIBUTION | real SOURCE all".into());
    };
    let setup = Instant::now();
    let (mut original, source_count) = match mode.as_str() {
        "synthetic" => {
            let count: usize = input.parse()?;
            if count > 40_000_000 {
                return Err("count exceeds bound".into());
            }
            (synthetic(count, parameter)?, count)
        }
        "real" if parameter == "all" => {
            let path = Path::new(input);
            let dump = heap_parser::compact::scan_native_window_with_control(
                path,
                0,
                path.metadata()?.len(),
                2,
                &|| false,
            )?;
            if dump.snapshots.len() != 1 {
                return Err("one snapshot required".into());
            }
            let mut snapshots = dump.snapshots.into_iter();
            let snapshot = snapshots.next().ok_or("missing snapshot")?;
            let objects = snapshot.objects;
            let count = objects.len();
            drop(snapshot.edges);
            drop(snapshot.metadata);
            (objects, count)
        }
        _ => return Err("invalid mode".into()),
    };
    // Restore original source record order; no persisted copy or field values emitted.
    if mode == "real" {
        original.sort_unstable_by_key(|v| v.record_offset);
    }
    let setup_seconds = setup.elapsed().as_secs_f64();
    // Full-record reference includes duplicate keys, normalized by original ordinal.
    let mut expected = original.clone();
    expected.sort_unstable_by_key(|v| (v.address, v.record_offset));
    let golden = digest(&expected);
    drop(expected);
    println!(
        "{}",
        serde_json::json!({"kind":"identity","mode":mode,"distribution":parameter,"count":source_count,"record_bytes":std::mem::size_of::<ImportObjectFact>(),"setup_seconds":setup_seconds,"threads":2,"golden":golden})
    );
    for round in 0..3 {
        let mut order = ALGORITHMS;
        if round == 1 {
            order.reverse();
        } else if round == 2 {
            order.rotate_left(3);
        }
        for algorithm in order {
            let mut values = original.clone();
            let start = Instant::now();
            sort(&mut values, algorithm)?;
            let elapsed = start.elapsed().as_secs_f64();
            if !values.windows(2).all(|p| p[0].address <= p[1].address) {
                return Err("not sorted".into());
            }
            // Timed sort is address-only; normalize ties outside timer for full-record equality.
            for run in values.chunk_by_mut(|a, b| a.address == b.address) {
                if run.len() > 1 {
                    run.sort_unstable_by_key(|v| v.record_offset);
                }
            }
            if digest(&values) != golden {
                return Err("full record mismatch".into());
            }
            println!(
                "{}",
                serde_json::json!({"kind":"sample","algorithm":algorithm,"round":round,"seconds":elapsed,"exact":true})
            );
        }
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => {
            eprintln!("sort benchmark failed (input details suppressed)");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_algorithms_preserve_every_record_across_distributions() -> Result<(), Box<dyn Error>> {
        rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build_global()?;
        for distribution in ["random", "aligned", "sorted", "reversed", "equal", "runs"] {
            for count in [0, 1, 256, 257, 4096] {
                let source = synthetic(count, distribution)?;
                let mut expected = source.clone();
                expected.sort_unstable_by_key(|v| (v.address, v.record_offset));
                for algorithm in ALGORITHMS {
                    let mut values = source.clone();
                    sort(&mut values, algorithm)?;
                    assert!(values.windows(2).all(|p| p[0].address <= p[1].address));
                    for run in values.chunk_by_mut(|a, b| a.address == b.address) {
                        run.sort_unstable_by_key(|v| v.record_offset);
                    }
                    assert_eq!(values, expected, "{algorithm}/{distribution}/{count}");
                }
            }
        }
        Ok(())
    }
}
