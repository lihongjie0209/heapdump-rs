use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use heap_model::HeapObject;

use crate::StoreError;

pub(crate) fn width(type_name: &str, id_size: u32) -> Result<usize, StoreError> {
    match type_name {
        "object" => Ok(id_size as usize),
        "boolean" | "byte" => Ok(1),
        "char" | "short" => Ok(2),
        "float" | "int" => Ok(4),
        "double" | "long" => Ok(8),
        _ => Err(StoreError::InvalidDatabase(format!(
            "unknown array element type {type_name}"
        ))),
    }
}

pub(crate) fn payload_location(
    file: &mut File,
    id_size: u32,
    object: &HeapObject,
) -> Result<(usize, u64), StoreError> {
    file.seek(SeekFrom::Start(object.file_offset))?;
    let mut tag = [0; 1];
    file.read_exact(&mut tag)?;
    let id = read_id(file, id_size)?;
    let mut rest = [0; 8];
    file.read_exact(&mut rest)?;
    let length = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]) as u64;
    if id != object.id || Some(length) != object.array_length {
        return Err(StoreError::InvalidDatabase(
            "array source metadata mismatch".into(),
        ));
    }
    let type_name = match object.kind.as_str() {
        "object_array" if tag[0] == 0x22 => {
            let class_id = read_id(file, id_size)?;
            if class_id != object.class_id {
                return Err(StoreError::InvalidDatabase("array class mismatch".into()));
            }
            "object"
        }
        "primitive_array" if tag[0] == 0x23 => {
            let mut code = [0];
            file.read_exact(&mut code)?;
            let name = match code[0] {
                4 => "boolean",
                5 => "char",
                6 => "float",
                7 => "double",
                8 => "byte",
                9 => "short",
                10 => "int",
                11 => "long",
                _ => {
                    return Err(StoreError::InvalidDatabase(
                        "invalid primitive array type".into(),
                    ));
                }
            };
            if object.primitive_type.as_deref() != Some(name) {
                return Err(StoreError::InvalidDatabase(
                    "array primitive type mismatch".into(),
                ));
            }
            name
        }
        _ => {
            return Err(StoreError::InvalidDatabase(
                "array record tag/kind mismatch or payload unavailable".into(),
            ));
        }
    };
    Ok((width(type_name, id_size)?, file.stream_position()?))
}

fn read_id(file: &mut File, id_size: u32) -> Result<u64, StoreError> {
    let mut buf = [0; 8];
    let offset = 8_usize
        .checked_sub(id_size as usize)
        .ok_or_else(|| StoreError::InvalidDatabase("invalid ID width".into()))?;
    file.read_exact(&mut buf[offset..])?;
    Ok(u64::from_be_bytes(buf))
}

pub(crate) fn decode(type_name: &str, bytes: &[u8]) -> Result<String, StoreError> {
    fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N], StoreError> {
        bytes
            .try_into()
            .map_err(|_| StoreError::InvalidDatabase("array element width mismatch".into()))
    }
    Ok(match type_name {
        "object" => {
            let mut b = [0; 8];
            let offset = 8_usize
                .checked_sub(bytes.len())
                .ok_or_else(|| StoreError::InvalidDatabase("invalid ID width".into()))?;
            b[offset..].copy_from_slice(bytes);
            u64::from_be_bytes(b).to_string()
        }
        "boolean" => (fixed::<1>(bytes)?[0] != 0).to_string(),
        "byte" => i8::from_be_bytes(fixed(bytes)?).to_string(),
        "char" => u16::from_be_bytes(fixed(bytes)?).to_string(),
        "short" => i16::from_be_bytes(fixed(bytes)?).to_string(),
        "int" => i32::from_be_bytes(fixed(bytes)?).to_string(),
        "long" => i64::from_be_bytes(fixed(bytes)?).to_string(),
        "float" => f32::from_be_bytes(fixed(bytes)?).to_string(),
        "double" => f64::from_be_bytes(fixed(bytes)?).to_string(),
        _ => {
            return Err(StoreError::InvalidDatabase(
                "unknown array element type".into(),
            ));
        }
    })
}
