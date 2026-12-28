//! Independent differential check for trusted, single-snapshot V3/V4 imports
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
fn word(reader: &mut impl Read) -> Result<u32> {
    let mut buf = [0; 4];
    reader.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn adjacency(a: &Path, b: &Path, old: &Value, new: &Value, incoming: bool) -> Result<()> {
    let (index, body, flag) = if incoming {
        ("in_offsets", "in_edges", "in_inline")
    } else {
        ("out_offsets", "out_edges", "out_runs")
    };
    if !new[flag].as_bool().ok_or("missing format flag")? {
        for key in [index, body] {
            let len = number(&old[key], "count")?;
            let width = number(&old[key], "width")?;
            assert_eq!(len, number(&new[key], "count")?);
            assert_eq!(width, number(&new[key], "width")?);
            same(
                a,
                b,
                number(&old[key], "offset")?,
                number(&new[key], "offset")?,
                len * width,
            )?;
        }
        return Ok(());
    }
    let n = number(&old["objects"], "count")?;
    let m = number(&old["edges"], "count")?;
    assert_eq!(number(&old[index], "width")?, 4);
    assert_eq!(number(&old[body], "width")?, 4);
    assert_eq!(number(&new[index], "count")?, n);
    assert_eq!(number(&new[index], "width")?, 4);
    let mut offsets = at(a, number(&old[index], "offset")?)?;
    let mut ids = at(a, number(&old[body], "offset")?)?;
    let mut slots = at(b, number(&new[index], "offset")?)?;
    let mut data = at(b, number(&new[body], "offset")?)?;
    let mut bits = Vec::new();
    if !incoming {
        assert_eq!(number(&new[body], "count")?, m.div_ceil(64));
        assert_eq!(number(&new[body], "width")?, 8);
        bits.resize((m.div_ceil(64) * 8) as usize, 0u8);
        data.read_exact(&mut bits)?;
    } else {
        assert_eq!(number(&new[body], "width")?, 4);
    }
    let boundary = |id: u64| id == m || (bits[id as usize / 8] & (1 << (id % 8))) != 0;
    let mut pos = word(&mut offsets)?;
    assert_eq!(pos, 0);
    let mut list_words = 0;
    for node in 0..n {
        let end = word(&mut offsets)?;
        let degree = end.checked_sub(pos).ok_or("descending CSR offsets")?;
        let slot = word(&mut slots)?;
        if degree == 0 {
            assert_eq!(slot, u32::MAX, "node {node}");
        } else if incoming {
            if degree == 1 {
                assert_eq!(slot, word(&mut ids)?, "node {node}");
            } else {
                assert_eq!(slot as u64, (1 << 31) | list_words);
                assert_eq!(degree, word(&mut data)?);
                for _ in 0..degree {
                    assert_eq!(word(&mut ids)?, word(&mut data)?, "node {node}");
                }
                list_words += u64::from(degree) + 1;
            }
        } else {
            let start = u64::from(slot);
            let stop = start + u64::from(degree);
            assert!(stop <= m && boundary(stop));
            for i in start..stop {
                assert_eq!(boundary(i), i == start, "node {node}");
                assert_eq!(u64::from(word(&mut ids)?), i, "node {node}");
            }
        }
        pos = end;
    }
    assert_eq!(u64::from(pos), number(&old[body], "count")?);
    if incoming {
        assert_eq!(list_words, number(&new[body], "count")?);
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !(2..=3).contains(&args.len()) {
        return Err("expected V3.heap V4.heap [source.hprof]".into());
    }
    let (a, b) = (Path::new(&args[0]), Path::new(&args[1]));
    let mut va = directory(a, 3)?;
    let mut vb = directory(b, 4)?;
    let old = &mut va["snapshots"][0];
    let new = &mut vb["snapshots"][0];
    // Offsets and block checksums up to the first changed index are stable.
    let end = number(&old["out_offsets"], "offset")?;
    assert_eq!(number(&new["out_offsets"], "offset")?, end);
    same(a, b, 64, 64, end - 64)?;
    println!("PASS embedded HPROF, objects, classes, edges");
    for incoming in [false, true] {
        adjacency(a, b, old, new, incoming)?;
        println!("PASS {} adjacency", if incoming { "in" } else { "out" });
    }
    let size = number(&old["analysis"], "count")? * number(&old["analysis"], "width")?;
    same(
        a,
        b,
        number(&old["analysis"], "offset")?,
        number(&new["analysis"], "offset")?,
        size,
    )?;
    println!("PASS all analysis rows");
    for s in [old, new] {
        s["analysis"]["offset"] = Value::Null;
        for k in [
            "out_offsets",
            "out_edges",
            "in_offsets",
            "in_edges",
            "out_runs",
            "in_inline",
        ] {
            s.as_object_mut().ok_or("invalid directory")?.remove(k);
        }
    }
    if va != vb {
        return Err("different metadata or block directories".into());
    }
    println!("PASS directory");
    if let Some(source) = args.get(2) {
        let preview = heap_parser::compact::preview_histogram(Path::new(source), 0, &|| false)?;
        let file = heap_snapshot::SnapshotFile::open(b)?;
        let view = file.snapshot(0)?;
        let stored = view.histogram()?;
        assert_eq!(preview.len(), stored.len());
        for (i, ((row, loader), persisted)) in preview.iter().zip(&stored).enumerate() {
            let actual = view
                .metadata()
                .classes
                .get(&persisted.class_id)
                .map(|c| c.loader_id);
            if *loader != actual
                || row.class_name != persisted.class_name
                || row.class_id != persisted.class_id
                || row.count != persisted.count
                || row.shallow_size != persisted.shallow_size
            {
                return Err(format!("preview mismatch at row {i}").into());
            }
        }
        println!("PASS preview {} rows", preview.len());
    }
    Ok(())
}
