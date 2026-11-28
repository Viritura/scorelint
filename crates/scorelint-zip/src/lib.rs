//! A deliberately small ZIP reader for score containers such as `.mscz`,
//! `.dorico`, and `.mxl`.
//!
//! These formats use stored or deflated entries without encryption or ZIP64,
//! so only that subset is accepted.

use thiserror::Error;

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_DIRECTORY: u32 = 0x0605_4b50;
/// Upper bound on any decompressed entry, which protects against archive bombs.
const MAX_ENTRY_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Error)]
#[error("{0}")]
pub struct ZipError(String);

fn error(message: impl Into<String>) -> ZipError {
    ZipError(message.into())
}

struct Entry {
    name: String,
    method: u16,
    flags: u16,
    crc: u32,
    compressed: usize,
    uncompressed: usize,
    local_offset: usize,
}

/// The central directory of an archive held in memory.
pub struct Archive<'a> {
    bytes: &'a [u8],
    entries: Vec<Entry>,
}

fn slice(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8], ZipError> {
    offset
        .checked_add(length)
        .and_then(|end| bytes.get(offset..end))
        .ok_or_else(|| error("truncated archive"))
}

fn u16_at(bytes: &[u8], offset: usize) -> Result<u16, ZipError> {
    slice(bytes, offset, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(bytes: &[u8], offset: usize) -> Result<u32, ZipError> {
    slice(bytes, offset, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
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

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, ZipError> {
        if bytes.len() < 22 {
            return Err(error("not a ZIP archive"));
        }
        let earliest = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
        let end = (earliest..=bytes.len() - 22)
            .rev()
            .find(|&offset| u32_at(bytes, offset).ok() == Some(END_OF_DIRECTORY))
            .ok_or_else(|| error("not a ZIP archive"))?;
        let count = usize::from(u16_at(bytes, end + 10)?);
        let directory = u32_at(bytes, end + 16)?;
        if count == usize::from(u16::MAX) || directory == u32::MAX {
            return Err(error("ZIP64 archives are not supported"));
        }
        let mut offset = directory as usize;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            if u32_at(bytes, offset)? != CENTRAL_HEADER {
                return Err(error("corrupt central directory"));
            }
            let name_len = usize::from(u16_at(bytes, offset + 28)?);
            let extra_len = usize::from(u16_at(bytes, offset + 30)?);
            let comment_len = usize::from(u16_at(bytes, offset + 32)?);
            let name = slice(bytes, offset + 46, name_len)?;
            entries.push(Entry {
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
        Ok(Self { bytes, entries })
    }

    /// Entry names in central-directory order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.name.as_str())
    }

    /// The decompressed entry, or `None` when the archive has no such entry.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, ZipError> {
        self.entries
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| self.read_entry(entry))
            .transpose()
    }

    /// The entry decoded as UTF-8, or `None` when the archive has no such entry.
    pub fn read_text(&self, name: &str) -> Result<Option<String>, ZipError> {
        self.read(name)?
            .map(|bytes| {
                String::from_utf8(bytes).map_err(|_| error(format!("{name} is not UTF-8")))
            })
            .transpose()
    }

    fn read_entry(&self, entry: &Entry) -> Result<Vec<u8>, ZipError> {
        let bytes = self.bytes;
        if entry.flags & 1 != 0 {
            return Err(error("encrypted archives are not supported"));
        }
        if entry.uncompressed > MAX_ENTRY_BYTES {
            return Err(error(format!(
                "{} is larger than the supported {MAX_ENTRY_BYTES} bytes",
                entry.name
            )));
        }
        let header = entry.local_offset;
        if u32_at(bytes, header)? != LOCAL_HEADER {
            return Err(error("corrupt local entry header"));
        }
        let start = header
            + 30
            + usize::from(u16_at(bytes, header + 26)?)
            + usize::from(u16_at(bytes, header + 28)?);
        let data = slice(bytes, start, entry.compressed)?;
        let content = match entry.method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, entry.uncompressed)
                .map_err(|_| error(format!("{} cannot be inflated", entry.name)))?,
            other => {
                return Err(error(format!(
                    "compression method {other} is not supported"
                )))
            }
        };
        if content.len() != entry.uncompressed || crc32(&content) != entry.crc {
            return Err(error(format!("{} failed its CRC check", entry.name)));
        }
        Ok(content)
    }
}

/// Build a stored, uncompressed archive. Intended for tests of formats built
/// on ZIP containers.
#[doc(hidden)]
pub fn store(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut directory = Vec::new();
    let as_u32 = |n: usize| u32::try_from(n).expect("test archive too large");
    let as_u16 = |n: usize| u16::try_from(n).expect("test archive too large");
    for (name, content) in files {
        let offset = as_u32(archive.len());
        let crc = crc32(content);
        let size = as_u32(content.len());
        let name_len = as_u16(name.len());
        archive.extend(LOCAL_HEADER.to_le_bytes());
        // Version needed, flags, method (stored), modification time and date.
        archive.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        archive.extend(crc.to_le_bytes());
        archive.extend(size.to_le_bytes());
        archive.extend(size.to_le_bytes());
        archive.extend(name_len.to_le_bytes());
        archive.extend(0u16.to_le_bytes());
        archive.extend(name.as_bytes());
        archive.extend(*content);
        directory.extend(CENTRAL_HEADER.to_le_bytes());
        directory.extend([20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        directory.extend(crc.to_le_bytes());
        directory.extend(size.to_le_bytes());
        directory.extend(size.to_le_bytes());
        directory.extend(name_len.to_le_bytes());
        // Extra and comment lengths, disk number, and file attributes.
        directory.extend([0; 12]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let directory_offset = as_u32(archive.len());
    let count = as_u16(files.len());
    archive.extend(&directory);
    archive.extend(END_OF_DIRECTORY.to_le_bytes());
    archive.extend([0; 4]);
    archive.extend(count.to_le_bytes());
    archive.extend(count.to_le_bytes());
    archive.extend(as_u32(directory.len()).to_le_bytes());
    archive.extend(directory_offset.to_le_bytes());
    archive.extend(0u16.to_le_bytes());
    archive
}

#[cfg(test)]
mod tests {
    use super::{crc32, store, Archive};

    #[test]
    fn crc_matches_the_zip_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn reads_stored_entries_back() {
        let bytes = store(&[("a.txt", b"alpha"), ("dir/b.txt", b"beta")]);
        let archive = Archive::open(&bytes).unwrap();
        assert_eq!(archive.names().collect::<Vec<_>>(), ["a.txt", "dir/b.txt"]);
        assert_eq!(
            archive.read_text("dir/b.txt").unwrap().as_deref(),
            Some("beta")
        );
        assert!(archive.read("missing").unwrap().is_none());
        assert!(Archive::open(b"not a zip").is_err());
    }
}
