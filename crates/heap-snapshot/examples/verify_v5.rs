//! Independent differential check for trusted, single-snapshot V4/V5 imports
//! from the same source. No dependency on either version's snapshot reader.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn at(path: &Path, offset: u64) -> Result<BufReader<File>> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    Ok(BufReader::with_capacity(1 << 20, f))
}
fn number(s: &Value, key: &str) -> Result<u64> {
    s[key]
        .as_u64()
        .ok_or_else(|| format!("invalid {key}").into())
}
fn directory(path: &Path, version: u8) -> Result<Value> {
    let mut header = [0; 64];
    at(path, 0)?.read_exact(&mut header)?;
    assert_eq!(&header[..8], format!("RHEAP00{version}").as_bytes());
    let off = u64::from_le_bytes(header[16..24].try_into()?);
    let len = u64::from_le_bytes(header[24..32].try_into()?);
    assert!(len <= 256 << 20);
    let mut bytes = vec![0; len as usize];
    let mut input = at(path, off)?;
    input.read_exact(&mut bytes)?;
    let mut footer = [0; 64];
    input.read_exact(&mut footer)?;
    assert_eq!(&footer[..8], b"RHEAPEND");
    assert_eq!(&footer[16..32], &header[16..32]);
    assert_eq!(&footer[32..], &Sha256::digest(&bytes)[..]);
    let mut d: Value = serde_json::from_slice(&bytes)?;
    assert_eq!(d["metadata"]["schema_version"], version);
    d["metadata"]["schema_version"] = Value::Null;
    assert_eq!(
        d["snapshots"].as_array().ok_or("missing snapshot")?.len(),
        1
    );
    Ok(d)
}

fn same(a: &Path, b: &Path, left: u64, right: u64, mut size: u64) -> Result<()> {
    let (mut old, mut new) = (at(a, left)?, at(b, right)?);
    let mut x = vec![0; 1 << 20];
    let mut y = vec![0; 1 << 20];
    while size > 0 {
        let n = size.min(x.len() as u64) as usize;
        old.read_exact(&mut x[..n])?;
        new.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Err(format!("section mismatch with {size} bytes left").into());
        }
        size -= n as u64;
    }
    Ok(())
}
fn block(input: &mut impl Read, offset: &mut u64, end: &Value) -> Result<Vec<u8>> {
    let next = end.as_u64().ok_or("bad block end")?;
    let size = next.checked_sub(*offset).ok_or("reversed block")?;
    assert!((9..=65536).contains(&size));
    let mut bytes = vec![0; size as usize - 8];
    let mut check = [0; 8];
    input.read_exact(&mut check)?;
    input.read_exact(&mut bytes)?;
    assert_eq!(
        u64::from_le_bytes(check),
        twox_hash::XxHash64::oneshot(*offset, &bytes)
    );
    *offset = next;
    Ok(bytes)
}

// The record bytes stay identical but checksums include physical offsets.
fn records(a: &Path, b: &Path, x: &Value, y: &Value) -> Result<()> {
    let (mut i, mut j) = (number(x, "offset")?, number(y, "offset")?);
    let (mut left, mut right) = (at(a, i)?, at(b, j)?);
    let xs = x["ends"].as_array().ok_or("missing ends")?;
    let ys = y["ends"].as_array().ok_or("missing ends")?;
    assert_eq!(xs.len(), ys.len());
    assert_eq!(xs.len() as u64, number(x, "count")?.div_ceil(512));
    for (u, v) in xs.iter().zip(ys) {
        assert!(block(&mut left, &mut i, u)? == block(&mut right, &mut j, v)?);
    }
    Ok(())
}

// Independent of the production decoder. Compare every reconstructed byte,
// including missing parents, reachability flags and full 64-bit retained sizes.
fn index(a: &Path, b: &Path, x: &Value, y: &Value) -> Result<()> {
    let count = number(x, "count")?;
    let width = number(x, "width")?;
    assert_eq!(width, number(y, "width")?);
    let offset = number(x, "offset")?;
    let mut pos = number(y, "offset")?;
    if y["blocks"].is_null() {
        return same(a, b, offset, pos, count * width);
    }
    let mut before = at(a, offset)?;
    let mut after = at(b, pos)?;
    let cols = match width {
        4 => 1,
        16 => 2,
        _ => return Err("unexpected width".into()),
    };
    let mut remaining = count * width;
    let mut raw = [0u8; 8192];
    let mut expected = [0u8; 8192];
    for end in y["blocks"]["ends"].as_array().ok_or("missing index ends")? {
        let bytes = block(&mut after, &mut pos, end)?;
        let n = lz4_flex::block::decompress_into(&bytes, &mut raw)?;
        let logical = remaining.min((cols * 4096) as u64) as usize;
        assert!(logical > 0);
        assert_eq!(n, logical.next_multiple_of(8));
        before.read_exact(&mut expected[..logical])?;
        expected[logical..n].fill(0);
        let rows = n / (8 * cols);
        for c in 0..cols {
            let mut value = 0u64;
            for r in 0..rows {
                let k = (c * rows + r) * 8;
                value = value.wrapping_add(u64::from_le_bytes(raw[k..k + 8].try_into()?));
                let dest = (r * cols + c) * 8;
                assert_eq!(value.to_le_bytes(), expected[dest..dest + 8]);
            }
        }
        remaining -= logical as u64;
    }
    assert_eq!(remaining, 0);
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("expected V4.heap V5.heap".into());
    }
    let (a, b) = (Path::new(&args[0]), Path::new(&args[1]));
    let mut old = directory(a, 4)?;
    let mut new = directory(b, 5)?;
    same(a, b, 64, 64, number(&old["raw"], "count")?)?;
    println!("PASS raw HPROF");
    for key in [
        "objects",
        "edges",
        "class_objects",
        "out_offsets",
        "out_edges",
        "in_offsets",
        "in_edges",
        "analysis",
    ] {
        let x = old["snapshots"][0]
            .as_object_mut()
            .ok_or("snapshot")?
            .remove(key)
            .ok_or("missing old section")?;
        let y = new["snapshots"][0]
            .as_object_mut()
            .ok_or("snapshot")?
            .remove(key)
            .ok_or("missing new section")?;
        let n = number(&x, "count")?;
        assert_eq!(n, number(&y, "count")?);
        if matches!(key, "objects" | "edges") {
            records(a, b, &x, &y)?;
        } else {
            index(a, b, &x, &y)?;
        }
        println!("PASS {key}: {n} rows");
    }
    if old != new {
        return Err("snapshot metadata differs".into());
    }
    println!("PASS remaining metadata");
    Ok(())
}
