use std::collections::HashMap;
use std::fs::File;

use heap_model::HistogramRow;

use super::{
    BTreeMap, Header, Metadata, ParseError, Path, Reader, align, array_size, check_cancel,
    class_shallow_size, invalid, normalize_class_name, read_class, read_header, resolve_symbol,
    type_name, type_width,
};

/// Preview a zero-based HPROF snapshot in one heap pass plus class-name lookups.
/// Each row carries its class loader, if the class is known. Memory scales with
/// symbols and classes. This is not an integrity check: payload values, duplicate
/// object IDs, reference targets and unrelated snapshots are not inspected.
pub fn preview_histogram(
    path: &Path,
    snapshot: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<(HistogramRow, Option<u64>)>, ParseError> {
    check_cancel(cancel)?;
    let file = File::open(path)?;
    let before = file.metadata()?;
    let mut input = Reader::new(&file)?;
    let header = read_header(&mut input)?;
    let mut meta = Metadata::default();
    let mut preview = Preview::default();
    let mut index = 0;
    let mut segmented = false;
    while input.pos() < input.len() {
        check_cancel(cancel)?;
        let offset = input.pos();
        let tag = input.u8()?;
        input.skip(4)?;
        let len = u64::from(input.u32()?);
        let end = input
            .pos()
            .checked_add(len)
            .ok_or_else(|| invalid(offset, "record length overflow"))?;
        input.set_limit(end)?;
        match tag {
            1 => {
                let id = input.id(header.id_size)?;
                if meta
                    .symbols
                    .insert(id, (input.pos(), end - input.pos()))
                    .is_some()
                {
                    return Err(invalid(offset, "duplicate UTF8 identifier"));
                }
                input.skip(end - input.pos())?;
            }
            2 => {
                input.skip(4)?;
                let id = input.id(header.id_size)?;
                input.skip(4)?;
                meta.class_names.insert(id, input.id(header.id_size)?);
            }
            0x0c | 0x1c => {
                if segmented && tag == 0x0c {
                    return Err(invalid(
                        offset,
                        "HEAP_DUMP inside unfinished segmented snapshot",
                    ));
                }
                if index == snapshot {
                    preview.scan(&mut input, &header, cancel)?;
                } else {
                    input.skip(len)?;
                }
                segmented = tag == 0x1c;
                if !segmented {
                    index += 1;
                }
            }
            0x2c => {
                if !segmented || len != 0 {
                    return Err(invalid(offset, "invalid HEAP_DUMP_END"));
                }
                segmented = false;
                index += 1;
            }
            _ => input.skip(len)?,
        }
        if input.pos() != end {
            return Err(invalid(offset, "record length mismatch"));
        }
        input.reset_limit();
    }
    if segmented {
        return Err(invalid(
            input.pos(),
            "segmented snapshot lacks HEAP_DUMP_END",
        ));
    }
    if snapshot >= index {
        return Err(invalid(
            input.pos(),
            format!("snapshot {snapshot} out of range ({index} snapshots)"),
        ));
    }
    drop(input);
    // Reuse the open file even if another process replaces the path.
    let mut symbols = Reader::with_capacity(8192, &file)?;
    let rows = preview.finish(&mut symbols, &meta, cancel)?;
    let after = file.metadata()?;
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        return Err(invalid(0, "source changed during histogram preview"));
    }
    Ok(rows)
}

#[derive(Default)]
struct Preview {
    classes: BTreeMap<u64, Class>,
    mirrors: Total,
    instances: HashMap<u64, Instances>,
    arrays: HashMap<u64, Total>,
    primitives: [Total; 12],
}

struct Class {
    offset: u64,
    parent: u64,
    loader: u64,
    name: String,
    // Before resolution, widths include only this class's declared fields.
    payload: u64,
    heap: u64,
    resolved: bool,
}

struct Instances {
    offset: u64,
    payload: u64,
    count: u64,
}

#[derive(Default)]
struct Total {
    count: u64,
    bytes: u64,
}

impl Total {
    fn add(&mut self, count: u64, bytes: u64) -> Result<(), ParseError> {
        self.count += count;
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or_else(|| invalid(0, "histogram size overflow"))?;
        Ok(())
    }
}

impl Preview {
    fn scan(
        &mut self,
        input: &mut Reader<&File>,
        header: &Header,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), ParseError> {
        let width = header.id_size;
        let id = u64::from(width);
        let mut records = 0u64;
        while input.pos() < input.limit() {
            if records.is_multiple_of(1024) {
                check_cancel(cancel)?;
            }
            records += 1;
            let offset = input.pos();
            let tag = input.u8()?;
            match tag {
                0xff | 5 | 7 | 0x89..=0x8d | 0x90 => input.skip(id)?,
                1 => input.skip(2 * id)?,
                2 | 3 | 8 | 0x8e => input.skip(id + 8)?,
                4 | 6 | 0xfe => input.skip(id + 4)?,
                0x20 => {
                    let (address, raw) = read_class(input, header, offset)?;
                    self.mirrors.add(1, class_shallow_size(&raw)?)?;
                    let mut class = Class {
                        offset,
                        parent: raw.super_address,
                        loader: raw.loader_address,
                        name: String::new(),
                        payload: 0,
                        heap: 0,
                        resolved: false,
                    };
                    for (_, field) in raw.fields {
                        class.payload += type_width(field, width)?;
                        class.heap += type_width(field, 4)?;
                    }
                    if address == 0 || self.classes.insert(address, class).is_some() {
                        return Err(invalid(offset, "null or duplicate class identifier"));
                    }
                }
                0x21..=0x23 => {
                    if input.id(width)? == 0 {
                        return Err(invalid(offset, "null object identifier"));
                    }
                    input.skip(4)?;
                    if tag == 0x21 {
                        let class = input.id(width)?;
                        let payload = u64::from(input.u32()?);
                        input.skip(payload)?;
                        let bucket = self.instances.entry(class).or_insert(Instances {
                            offset,
                            payload,
                            count: 0,
                        });
                        if bucket.payload != payload {
                            return Err(invalid(
                                offset,
                                "inconsistent instance field payload length",
                            ));
                        }
                        bucket.count += 1;
                    } else {
                        let length = u64::from(input.u32()?);
                        if tag == 0x22 {
                            let class = input.id(width)?;
                            input.skip(length * id)?;
                            self.arrays
                                .entry(class)
                                .or_default()
                                .add(1, array_size(length, 4)?)?;
                        } else {
                            let primitive = input.u8()?;
                            if primitive == 2 {
                                return Err(invalid(
                                    offset,
                                    "primitive array cannot have object element type",
                                ));
                            }
                            let size = type_width(primitive, width)?;
                            input.skip(length * size)?;
                            self.primitives[usize::from(primitive)]
                                .add(1, array_size(length, size)?)?;
                        }
                    }
                }
                _ => return Err(ParseError::UnsupportedHeapTag { offset, tag }),
            }
        }
        Ok(())
    }

    fn finish(
        mut self,
        symbols: &mut Reader<&File>,
        meta: &Metadata,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<(HistogramRow, Option<u64>)>, ParseError> {
        let mut path = Vec::new();
        for (&address, class) in &mut self.classes {
            check_cancel(cancel)?;
            let name_id = meta
                .class_names
                .get(&address)
                .ok_or_else(|| invalid(class.offset, "CLASS_DUMP has no LOAD_CLASS name"))?;
            class.name = normalize_class_name(&resolve_symbol(symbols, meta, *name_id)?);
        }
        // Accumulate inherited widths once, without recursion or flattened layouts.
        for &address in meta.class_names.keys() {
            if !self.classes.contains_key(&address) {
                continue;
            }
            let mut current = address;
            let mut payload = 0;
            let mut heap = 12;
            while current != 0 {
                check_cancel(cancel)?;
                let class = self.classes.get(&current).ok_or_else(|| {
                    invalid(
                        self.classes[&address].offset,
                        format!("missing class 0x{current:x}"),
                    )
                })?;
                if class.resolved {
                    payload = class.payload;
                    heap = class.heap;
                    break;
                }
                if path.len() >= self.classes.len() {
                    return Err(invalid(class.offset, "cyclic class inheritance"));
                }
                path.push(current);
                current = class.parent;
            }
            while let Some(id) = path.pop() {
                let class = self
                    .classes
                    .get_mut(&id)
                    .ok_or_else(|| invalid(0, "missing class"))?;
                payload += class.payload;
                heap += class.heap;
                class.payload = payload;
                class.heap = heap;
                class.resolved = true;
            }
        }
        let mut totals = self.arrays;
        for (address, instances) in self.instances {
            check_cancel(cancel)?;
            let class = self
                .classes
                .get(&address)
                .ok_or_else(|| invalid(instances.offset, format!("missing class 0x{address:x}")))?;
            if class.payload != instances.payload {
                return Err(invalid(
                    instances.offset,
                    "instance field payload length does not match class layout",
                ));
            }
            let bytes = align(class.heap, 8)?
                .checked_mul(instances.count)
                .ok_or_else(|| invalid(instances.offset, "histogram size overflow"))?;
            totals
                .entry(address)
                .or_default()
                .add(instances.count, bytes)?;
        }
        let mut rows = Vec::new();
        let mut classify = |name: &str, unknown: String, total: Total| -> Result<(), ParseError> {
            if total.count != 0 {
                if let Some((&id, _)) = self.classes.iter().find(|(_, c)| c.name == name) {
                    totals
                        .entry(id)
                        .or_default()
                        .add(total.count, total.bytes)?;
                } else {
                    rows.push((
                        HistogramRow {
                            class_id: 0,
                            class_name: unknown,
                            count: total.count,
                            shallow_size: total.bytes,
                        },
                        None,
                    ));
                }
            }
            Ok(())
        };
        classify(
            "java.lang.Class",
            "<unknown metaclass>".into(),
            self.mirrors,
        )?;
        for (tag, total) in self.primitives.into_iter().enumerate().skip(4) {
            let name = format!("{}[]", type_name(tag as u8)?);
            classify(&name, format!("<unknown class: {name}>"), total)?;
        }
        for (class_id, total) in totals {
            check_cancel(cancel)?;
            let class = self.classes.get(&class_id);
            let class_name = class
                .map(|c| c.name.clone())
                .unwrap_or_else(|| format!("<unknown class @0x{class_id:x}>"));
            rows.push((
                HistogramRow {
                    class_id,
                    class_name,
                    count: total.count,
                    shallow_size: total.bytes,
                },
                class.map(|c| c.loader),
            ));
        }
        rows.sort_by(|(a, _), (b, _)| {
            b.shallow_size
                .cmp(&a.shallow_size)
                .then(a.class_id.cmp(&b.class_id))
                .then(a.class_name.cmp(&b.class_name))
        });
        check_cancel(cancel)?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    fn record(data: &mut Vec<u8>, tag: u8, bytes: &[u8]) {
        data.push(tag);
        data.extend([0; 4]);
        data.extend((bytes.len() as u32).to_be_bytes());
        data.extend(bytes);
    }

    fn header(width: u32) -> Vec<u8> {
        let mut data = b"JAVA PROFILE 1.0.2\0".to_vec();
        data.extend(width.to_be_bytes());
        data.extend([0; 8]);
        data
    }

    #[test]
    fn late_class_names_and_inherited_layouts_match_compact_import()
    -> Result<(), Box<dyn std::error::Error>> {
        for width in [4u32, 8] {
            let id = |v: u64| v.to_be_bytes()[8 - width as usize..].to_vec();
            let mut data = header(width);
            record(&mut data, 0xc, &[]);
            let mut heap = Vec::new();
            for address in [101, 102] {
                heap.push(0x21);
                heap.extend(id(address));
                heap.extend([0; 4]);
                heap.extend(id(1));
                heap.extend((width + 8).to_be_bytes());
                heap.extend(id(0));
                heap.extend([0; 8]);
            }
            heap.push(0x22);
            heap.extend(id(103));
            heap.extend([0; 4]);
            heap.extend(3u32.to_be_bytes());
            heap.extend(id(20));
            heap.extend(id(101).repeat(3));
            for (address, tag) in [(104, 8), (105, 4)] {
                heap.push(0x23);
                heap.extend(id(address));
                heap.extend([0; 4]);
                heap.extend(1u32.to_be_bytes());
                heap.extend([tag, 1]);
            }
            record(&mut data, 0x1c, &heap);
            heap.clear();
            for class in 1..=4 {
                heap.push(0x20);
                heap.extend(id(class));
                heap.extend([0; 4]);
                heap.extend(id(if class == 1 { 2 } else { 0 }));
                heap.extend(id(99));
                heap.extend(id(0).repeat(4));
                heap.extend([0; 6]);
                heap.extend([0, u8::from(class == 1)]);
                if class == 1 {
                    heap.extend(id(99));
                    heap.push(2);
                    heap.extend(id(101));
                }
                heap.extend([0, u8::from(class <= 2)]);
                if class <= 2 {
                    heap.extend(id(99));
                    heap.push(if class == 1 { 2 } else { 11 });
                }
            }
            record(&mut data, 0x1c, &heap);
            record(&mut data, 0x2c, &[]);
            for (class, name) in [
                (1, "p/Child"),
                (2, "p/Base"),
                (3, "java/lang/Class"),
                (4, "[B"),
                (99, "field"),
            ] {
                record(
                    &mut data,
                    1,
                    &[id(class), name.as_bytes().to_vec()].concat(),
                );
                if class != 99 {
                    record(
                        &mut data,
                        2,
                        &[vec![0; 4], id(class), vec![0; 4], id(class)].concat(),
                    );
                }
            }
            let file = NamedTempFile::new()?;
            std::fs::write(file.path(), data)?;
            assert!(preview_histogram(file.path(), 0, &|| false)?.is_empty());
            let rows = preview_histogram(file.path(), 1, &|| false)?;
            let actual: Vec<_> = rows
                .iter()
                .map(|(r, loader)| {
                    (
                        r.class_id,
                        r.class_name.as_str(),
                        r.count,
                        r.shallow_size,
                        *loader,
                    )
                })
                .collect();
            assert_eq!(
                actual,
                vec![
                    (1, "p.Child", 2, 48, Some(99)),
                    (20, "<unknown class @0x14>", 1, 32, None),
                    (0, "<unknown class: boolean[]>", 1, 24, None),
                    (4, "byte[]", 1, 24, Some(99)),
                    (3, "java.lang.Class", 4, 8, Some(99)),
                ]
            );
            let dump = super::super::scan_file_with_control(file.path(), &|| false)?;
            for (row, _) in rows {
                let objects = dump.snapshots[1]
                    .objects
                    .iter()
                    .filter(|o| o.class_address().unwrap_or(0) == row.class_id);
                assert_eq!(objects.clone().count() as u64, row.count);
                assert_eq!(
                    objects.map(|o| o.shallow_size).sum::<u64>(),
                    row.shallow_size
                );
            }
        }
        Ok(())
    }

    #[test]
    fn detects_source_growth_during_preview() -> Result<(), Box<dyn std::error::Error>> {
        let file = NamedTempFile::new()?;
        let mut data = header(4);
        record(&mut data, 0xc, &[]);
        std::fs::write(file.path(), &data)?;
        let calls = std::cell::Cell::new(0);
        let result = preview_histogram(file.path(), 0, &|| {
            calls.set(calls.get() + 1);
            calls.get() == 2 && file.as_file().set_len(data.len() as u64 + 1).is_err()
        });
        assert!(matches!(result, Err(error) if error.to_string().contains("source changed")));
        Ok(())
    }

    #[test]
    fn cancellation_and_invalid_segments_fail() -> Result<(), Box<dyn std::error::Error>> {
        let file = NamedTempFile::new()?;
        let mut data = header(4);
        record(&mut data, 0x1c, &[]);
        std::fs::write(file.path(), &data)?;
        assert!(matches!(
            preview_histogram(file.path(), 0, &|| true),
            Err(ParseError::Cancelled)
        ));
        assert!(preview_histogram(file.path(), 0, &|| false).is_err());
        record(&mut data, 0x2c, &[]);
        record(
            &mut data,
            0x0c,
            &[0x23, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 8],
        );
        std::fs::write(file.path(), data)?;
        assert!(preview_histogram(file.path(), 0, &|| false)?.is_empty());
        assert!(preview_histogram(file.path(), 1, &|| false).is_err());
        assert!(preview_histogram(file.path(), 2, &|| false).is_err());
        Ok(())
    }
}
