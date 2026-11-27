//! A deliberately small ZIP reader for Dorico `.dorico` project archives.
//!
//! Dorico projects use stored or deflated entries without encryption or ZIP64,
//! so only that subset is accepted.

use crate::DoricoError;

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_DIRECTORY: u32 = 0x0605_4b50;
/// Upper bound on the decompressed score, which protects against archive bombs.
const MAX_ENTRY_BYTES: usize = 256 * 1024 * 1024;
const SCORE_ENTRY: &str = "score.dtn";

struct Entry {
    name: String,
    method: u16,
    flags: u16,
    crc: u32,
    compressed: usize,
    uncompressed: usize,
    local_offset: usize,
}

fn archive_error(message: impl Into<String>) -> DoricoError {
    DoricoError::Archive(message.into())
}

fn slice(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8], DoricoError> {
    offset
        .checked_add(length)
        .and_then(|end| bytes.get(offset..end))
        .ok_or_else(|| archive_error("truncated archive"))
}

fn u16_at(bytes: &[u8], offset: usize) -> Result<u16, DoricoError> {
    slice(bytes, offset, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(bytes: &[u8], offset: usize) -> Result<u32, DoricoError> {
    slice(bytes, offset, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn entries(bytes: &[u8]) -> Result<Vec<Entry>, DoricoError> {
    if bytes.len() < 22 {
        return Err(archive_error("not a ZIP archive"));
    }
    let earliest = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let end = (earliest..=bytes.len() - 22)
        .rev()
        .find(|&offset| u32_at(bytes, offset).ok() == Some(END_OF_DIRECTORY))
        .ok_or_else(|| archive_error("not a ZIP archive"))?;
    let count = usize::from(u16_at(bytes, end + 10)?);
    let directory = u32_at(bytes, end + 16)?;
    if count == usize::from(u16::MAX) || directory == u32::MAX {
        return Err(archive_error("ZIP64 archives are not supported"));
    }
    let mut offset = directory as usize;
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(bytes, offset)? != CENTRAL_HEADER {
            return Err(archive_error("corrupt central directory"));
        }
        let name_len = usize::from(u16_at(bytes, offset + 28)?);
        let extra_len = usize::from(u16_at(bytes, offset + 30)?);
        let comment_len = usize::from(u16_at(bytes, offset + 32)?);
        let name = slice(bytes, offset + 46, name_len)?;
        result.push(Entry {
            name: String::from_utf8_lossy(name).into_owned(),
            flags: u16_at(bytes, offset + 8)?,
            method: u16_at(bytes, offset + 10)?,
            crc: u32_at(bytes, offset + 16)?,
            compressed: u32_at(bytes, offset + 20)? as usize,
            uncompressed: u32_at(bytes, offset + 24)? as usize,
            local_offset: u32_at(bytes, offset + 42)? as usize,
        });
        offset += 46 + name_len + extra_len + comment_len;
    }
    Ok(result)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn read(bytes: &[u8], entry: &Entry) -> Result<Vec<u8>, DoricoError> {
    if entry.flags & 1 != 0 {
        return Err(archive_error("encrypted archives are not supported"));
    }
    if entry.uncompressed > MAX_ENTRY_BYTES {
        return Err(archive_error(format!(
            "{} is larger than the supported {MAX_ENTRY_BYTES} bytes",
            entry.name
        )));
    }
    let header = entry.local_offset;
    if u32_at(bytes, header)? != LOCAL_HEADER {
        return Err(archive_error("corrupt local entry header"));
    }
    let start = header
        + 30
        + usize::from(u16_at(bytes, header + 26)?)
        + usize::from(u16_at(bytes, header + 28)?);
    let data = slice(bytes, start, entry.compressed)?;
    let content = match entry.method {
        0 => data.to_vec(),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, entry.uncompressed)
            .map_err(|_| archive_error(format!("{} cannot be inflated", entry.name)))?,
        other => {
            return Err(archive_error(format!(
                "compression method {other} is not supported"
            )))
        }
    };
    if content.len() != entry.uncompressed || crc32(&content) != entry.crc {
        return Err(archive_error(format!(
            "{} failed its CRC check",
            entry.name
        )));
    }
    Ok(content)
}

/// The main score tree, which every Dorico project stores as `score.dtn`.
pub(crate) fn score_dtn(bytes: &[u8]) -> Result<Vec<u8>, DoricoError> {
    let entries = entries(bytes)?;
    let entry = entries
        .iter()
        .find(|entry| entry.name == SCORE_ENTRY)
        .ok_or_else(|| archive_error("archive contains no score.dtn"))?;
    read(bytes, entry)
}

#[cfg(test)]
mod tests {
    use super::crc32;

    #[test]
    fn crc_matches_the_zip_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
