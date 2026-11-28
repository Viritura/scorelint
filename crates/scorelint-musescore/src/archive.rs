//! A deliberately small ZIP reader for MuseScore `.mscz` containers.
//!
//! MuseScore archives use stored or deflated entries without encryption or
//! ZIP64, so only that subset is accepted.

use crate::MuseScoreError;

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_DIRECTORY: u32 = 0x0605_4b50;
/// Upper bound on any decompressed archive entry, which protects against archive bombs.
const MAX_ENTRY_BYTES: usize = 256 * 1024 * 1024;

struct Entry {
    name: String,
    method: u16,
    flags: u16,
    crc: u32,
    compressed: usize,
    uncompressed: usize,
    local_offset: usize,
}

fn archive_error(message: impl Into<String>) -> MuseScoreError {
    MuseScoreError::Archive(message.into())
}

fn u16_at(bytes: &[u8], offset: usize) -> Result<u16, MuseScoreError> {
    bytes
        .get(offset..offset + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| archive_error("truncated archive"))
}

fn u32_at(bytes: &[u8], offset: usize) -> Result<u32, MuseScoreError> {
    bytes
        .get(offset..offset + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| archive_error("truncated archive"))
}

fn entries(bytes: &[u8]) -> Result<Vec<Entry>, MuseScoreError> {
    let earliest = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let end = (earliest..=bytes.len().saturating_sub(22))
        .rev()
        .find(|&offset| u32_at(bytes, offset).ok() == Some(END_OF_DIRECTORY))
        .ok_or_else(|| archive_error("not a ZIP archive"))?;
    let count = usize::from(u16_at(bytes, end + 10)?);
    let mut offset = u32_at(bytes, end + 16)? as usize;
    if count == usize::from(u16::MAX) || offset == u32::MAX as usize {
        return Err(archive_error("ZIP64 archives are not supported"));
    }
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(bytes, offset)? != CENTRAL_HEADER {
            return Err(archive_error("corrupt central directory"));
        }
        let name_len = usize::from(u16_at(bytes, offset + 28)?);
        let extra_len = usize::from(u16_at(bytes, offset + 30)?);
        let comment_len = usize::from(u16_at(bytes, offset + 32)?);
        let name = bytes
            .get(offset + 46..offset + 46 + name_len)
            .ok_or_else(|| archive_error("truncated entry name"))?;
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

fn read(bytes: &[u8], entry: &Entry) -> Result<Vec<u8>, MuseScoreError> {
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
    let data = bytes
        .get(start..start + entry.compressed)
        .ok_or_else(|| archive_error("truncated entry data"))?;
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

fn text(bytes: &[u8], entry: &Entry) -> Result<String, MuseScoreError> {
    String::from_utf8(read(bytes, entry)?)
        .map_err(|_| archive_error(format!("{} is not UTF-8", entry.name)))
}

/// The main score and the score's root-level style file, if any.
pub(crate) struct MainScore {
    pub(crate) entry: String,
    pub(crate) text: String,
    pub(crate) style: Option<String>,
}

/// Visit saved part excerpts one at a time to avoid retaining their XML in
/// memory alongside the full score.
pub(crate) fn visit_excerpts(
    bytes: &[u8],
    mut visit: impl FnMut(&str, String) -> Result<(), MuseScoreError>,
) -> Result<(), MuseScoreError> {
    for entry in entries(bytes)?.iter().filter(|entry| {
        entry.name.starts_with("Excerpts/")
            && entry.name.to_ascii_lowercase().ends_with(".mscx")
            && !entry.name.to_ascii_lowercase().contains("do_not_use")
    }) {
        visit(&entry.name, text(bytes, entry)?)?;
    }
    Ok(())
}

/// Select the main score the way MuseScore does: the root-level `.mscx` named
/// after the archive, otherwise the first root-level `.mscx`. Excerpts live in
/// subfolders and are ignored.
pub(crate) fn main_score(
    bytes: &[u8],
    archive_name: Option<&str>,
) -> Result<MainScore, MuseScoreError> {
    let entries = entries(bytes)?;
    let style = entries
        .iter()
        .find(|entry| entry.name == "score_style.mss")
        .map(|entry| text(bytes, entry))
        .transpose()?;
    let root_scores: Vec<_> = entries
        .iter()
        .filter(|entry| {
            !entry.name.contains('/') && entry.name.to_ascii_lowercase().ends_with(".mscx")
        })
        .collect();
    let preferred = archive_name.map(|name| {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
        format!("{stem}.mscx")
    });
    let entry = preferred
        .and_then(|wanted| root_scores.iter().find(|entry| entry.name == wanted))
        .or_else(|| root_scores.first())
        .ok_or_else(|| archive_error("archive contains no root-level .mscx score"))?;
    Ok(MainScore {
        entry: entry.name.clone(),
        text: text(bytes, entry)?,
        style,
    })
}

#[cfg(test)]
mod tests {
    use super::crc32;

    #[test]
    fn crc_matches_the_zip_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
