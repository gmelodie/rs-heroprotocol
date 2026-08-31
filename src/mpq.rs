//! Reader for the MPQ archive that a .StormReplay file is, ported from mpyq.

use std::io::Read;
use std::path::Path;

use crate::error::{Error, Result};

const FILE_COMPRESS: u32 = 0x0000_0200;
const FILE_ENCRYPTED: u32 = 0x0001_0000;
const FILE_SINGLE_UNIT: u32 = 0x0100_0000;
const FILE_SECTOR_CRC: u32 = 0x0400_0000;
const FILE_EXISTS: u32 = 0x8000_0000;

#[derive(Debug)]
pub struct Header {
    pub header_size: u32,
    pub archive_size: u32,
    pub format_version: u16,
    pub sector_size_shift: u16,
    pub hash_table_offset: u32,
    pub block_table_offset: u32,
    pub hash_table_entries: u32,
    pub block_table_entries: u32,
}

#[derive(Debug)]
pub struct UserData {
    pub user_data_size: u32,
    pub mpq_header_offset: u32,
    pub user_data_header_size: u32,
    pub content: Vec<u8>,
}

#[derive(Debug)]
struct HashEntry {
    hash_a: u32,
    hash_b: u32,
    block_table_index: u32,
}

#[derive(Debug)]
struct BlockEntry {
    offset: u32,
    archived_size: u32,
    size: u32,
    flags: u32,
}

pub struct Archive {
    data: Vec<u8>,
    offset: usize,
    header: Header,
    user_data: Option<UserData>,
    hash_table: Vec<HashEntry>,
    block_table: Vec<BlockEntry>,
}

impl Archive {
    pub fn open(path: impl AsRef<Path>) -> Result<Archive> {
        Archive::new(std::fs::read(path)?)
    }

    pub fn new(data: Vec<u8>) -> Result<Archive> {
        let (user_data, offset) = match data.get(..4) {
            Some(b"MPQ\x1a") => (None, 0),
            Some(b"MPQ\x1b") => {
                let user_data = read_user_data(&data)?;
                let offset = user_data.mpq_header_offset as usize;
                (Some(user_data), offset)
            }
            _ => return Err(Error::Corrupted("not an MPQ archive".into())),
        };

        let header = read_header(&data, offset)?;
        let mut archive = Archive {
            data,
            offset,
            header,
            user_data,
            hash_table: Vec::new(),
            block_table: Vec::new(),
        };
        archive.hash_table = archive.read_hash_table()?;
        archive.block_table = archive.read_block_table()?;
        Ok(archive)
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The user data header, where a replay keeps its protocol header.
    pub fn user_data(&self) -> Option<&UserData> {
        self.user_data.as_ref()
    }

    /// The archived file names, from `(listfile)`.
    pub fn files(&self) -> Result<Vec<Vec<u8>>> {
        let listfile = self
            .read_file("(listfile)")?
            .ok_or_else(|| Error::Corrupted("no (listfile)".into()))?;
        Ok(listfile
            .split(|&byte| byte == b'\n')
            .map(|line| line.strip_suffix(b"\r").unwrap_or(line).to_vec())
            .filter(|line| !line.is_empty())
            .collect())
    }

    pub fn read_file(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let hash_a = hash(name, HashType::A);
        let hash_b = hash(name, HashType::B);
        let Some(entry) = self.hash_table.iter().find(|e| e.hash_a == hash_a && e.hash_b == hash_b)
        else {
            return Ok(None);
        };
        let block = self
            .block_table
            .get(entry.block_table_index as usize)
            .ok_or_else(|| Error::Corrupted("block table index".into()))?;

        if block.flags & FILE_EXISTS == 0 || block.archived_size == 0 {
            return Ok(None);
        }
        if block.flags & FILE_ENCRYPTED != 0 {
            return Err(Error::Unsupported("encrypted archive file".into()));
        }

        let start = self.offset + block.offset as usize;
        let data =
            self.data.get(start..start + block.archived_size as usize).ok_or(Error::Truncated)?;

        if block.flags & FILE_SINGLE_UNIT != 0 {
            let compressed = block.flags & FILE_COMPRESS != 0 && block.size > block.archived_size;
            return Ok(Some(match compressed {
                true => decompress(data)?,
                false => data.to_vec(),
            }));
        }
        Ok(Some(self.read_sectors(block, data)?))
    }

    /// A multi-sector file: each sector is compressed on its own and they concatenate.
    fn read_sectors(&self, block: &BlockEntry, data: &[u8]) -> Result<Vec<u8>> {
        let shift = self.header.sector_size_shift;
        if shift > 23 {
            return Err(Error::Corrupted(format!("sector size shift {shift}")));
        }
        let sector_size = 512usize << shift;
        let crc = block.flags & FILE_SECTOR_CRC != 0;
        let sectors = block.size as usize / sector_size + 1 + usize::from(crc);

        let table = data.get(..4 * (sectors + 1)).ok_or(Error::Truncated)?;
        let positions: Vec<usize> = table
            .chunks_exact(4)
            .map(|p| u32::from_le_bytes(p.try_into().unwrap()) as usize)
            .collect();

        let mut result = Vec::with_capacity(block.size as usize);
        let mut bytes_left = block.size as usize;
        for pair in positions.windows(2).take(positions.len() - usize::from(crc) - 1) {
            let sector = data.get(pair[0]..pair[1]).ok_or(Error::Truncated)?;
            let sector = match block.flags & FILE_COMPRESS != 0 && bytes_left > sector.len() {
                true => decompress(sector)?,
                false => sector.to_vec(),
            };
            bytes_left = bytes_left.saturating_sub(sector.len());
            result.extend_from_slice(&sector);
        }
        Ok(result)
    }

    fn read_hash_table(&self) -> Result<Vec<HashEntry>> {
        let data = self.read_table(
            "(hash table)",
            self.header.hash_table_offset,
            self.header.hash_table_entries,
        )?;
        Ok(data
            .chunks_exact(16)
            .map(|e| HashEntry {
                hash_a: u32::from_le_bytes(e[0..4].try_into().unwrap()),
                hash_b: u32::from_le_bytes(e[4..8].try_into().unwrap()),
                block_table_index: u32::from_le_bytes(e[12..16].try_into().unwrap()),
            })
            .collect())
    }

    fn read_block_table(&self) -> Result<Vec<BlockEntry>> {
        let data = self.read_table(
            "(block table)",
            self.header.block_table_offset,
            self.header.block_table_entries,
        )?;
        Ok(data
            .chunks_exact(16)
            .map(|e| BlockEntry {
                offset: u32::from_le_bytes(e[0..4].try_into().unwrap()),
                archived_size: u32::from_le_bytes(e[4..8].try_into().unwrap()),
                size: u32::from_le_bytes(e[8..12].try_into().unwrap()),
                flags: u32::from_le_bytes(e[12..16].try_into().unwrap()),
            })
            .collect())
    }

    fn read_table(&self, name: &str, offset: u32, entries: u32) -> Result<Vec<u8>> {
        let start = self.offset + offset as usize;
        let data = self.data.get(start..start + entries as usize * 16).ok_or(Error::Truncated)?;
        Ok(decrypt(data, hash(name, HashType::Table)))
    }
}

fn read_header(data: &[u8], offset: usize) -> Result<Header> {
    let h = data.get(offset..offset + 32).ok_or(Error::Truncated)?;
    if &h[..4] != b"MPQ\x1a" {
        return Err(Error::Corrupted("bad MPQ header magic".into()));
    }
    Ok(Header {
        header_size: u32::from_le_bytes(h[4..8].try_into().unwrap()),
        archive_size: u32::from_le_bytes(h[8..12].try_into().unwrap()),
        format_version: u16::from_le_bytes(h[12..14].try_into().unwrap()),
        sector_size_shift: u16::from_le_bytes(h[14..16].try_into().unwrap()),
        hash_table_offset: u32::from_le_bytes(h[16..20].try_into().unwrap()),
        block_table_offset: u32::from_le_bytes(h[20..24].try_into().unwrap()),
        hash_table_entries: u32::from_le_bytes(h[24..28].try_into().unwrap()),
        block_table_entries: u32::from_le_bytes(h[28..32].try_into().unwrap()),
    })
}

fn read_user_data(data: &[u8]) -> Result<UserData> {
    let h = data.get(..16).ok_or(Error::Truncated)?;
    let size = u32::from_le_bytes(h[12..16].try_into().unwrap());
    let content = data.get(16..16 + size as usize).ok_or(Error::Truncated)?;
    Ok(UserData {
        user_data_size: u32::from_le_bytes(h[4..8].try_into().unwrap()),
        mpq_header_offset: u32::from_le_bytes(h[8..12].try_into().unwrap()),
        user_data_header_size: size,
        content: content.to_vec(),
    })
}

fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    let (&method, body) = data.split_first().ok_or(Error::Truncated)?;
    match method {
        0 => Ok(data.to_vec()), // mpyq keeps the method byte here, so the port keeps it too

        2 => {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(body).read_to_end(&mut out)?;
            Ok(out)
        }
        16 => {
            let mut out = Vec::new();
            bzip2::read::BzDecoder::new(body).read_to_end(&mut out)?;
            Ok(out)
        }
        other => Err(Error::Unsupported(format!("compression type {other}"))),
    }
}

#[derive(Clone, Copy)]
enum HashType {
    A = 1,
    B = 2,
    Table = 3,
}

fn hash(name: &str, kind: HashType) -> u32 {
    let mut seed1: u32 = 0x7FED_7FED;
    let mut seed2: u32 = 0xEEEE_EEEE;
    for byte in name.bytes() {
        let ch = byte.to_ascii_uppercase() as usize;
        let value = ENCRYPTION_TABLE[((kind as usize) << 8) + ch];
        seed1 = value ^ seed1.wrapping_add(seed2);
        seed2 = (ch as u32)
            .wrapping_add(seed1)
            .wrapping_add(seed2)
            .wrapping_add(seed2 << 5)
            .wrapping_add(3);
    }
    seed1
}

fn decrypt(data: &[u8], key: u32) -> Vec<u8> {
    let mut seed1 = key;
    let mut seed2: u32 = 0xEEEE_EEEE;
    let mut result = Vec::with_capacity(data.len());
    for word in data.chunks_exact(4) {
        seed2 = seed2.wrapping_add(ENCRYPTION_TABLE[0x400 + (seed1 & 0xff) as usize]);
        let value = u32::from_le_bytes(word.try_into().unwrap()) ^ seed1.wrapping_add(seed2);

        seed1 = ((!seed1 << 0x15).wrapping_add(0x1111_1111)) | (seed1 >> 0x0b);
        seed2 = value.wrapping_add(seed2).wrapping_add(seed2 << 5).wrapping_add(3);

        result.extend_from_slice(&value.to_le_bytes());
    }
    result
}

static ENCRYPTION_TABLE: [u32; 0x500] = encryption_table();

const fn encryption_table() -> [u32; 0x500] {
    let mut table = [0u32; 0x500];
    let mut seed: u32 = 0x0010_0001;
    let mut i = 0;
    while i < 256 {
        let mut index = i;
        let mut j = 0;
        while j < 5 {
            seed = (seed * 125 + 3) % 0x2AAAAB;
            let temp1 = (seed & 0xFFFF) << 0x10;
            seed = (seed * 125 + 3) % 0x2AAAAB;
            table[index] = temp1 | (seed & 0xFFFF);
            index += 0x100;
            j += 1;
        }
        i += 1;
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encryption_table_matches_the_reference() {
        assert_eq!(ENCRYPTION_TABLE[0], 1439053538);
        assert_eq!(ENCRYPTION_TABLE[0x400], 423274136);
        assert_eq!(ENCRYPTION_TABLE[0x4ff], 1929586796);
    }

    #[test]
    fn file_hashes_match_the_reference() {
        assert_eq!(hash("(listfile)", HashType::A), 4251285776);
        assert_eq!(hash("(listfile)", HashType::B), 1318820007);
        assert_eq!(hash("(hash table)", HashType::Table), 3283040112);
        assert_eq!(hash("(block table)", HashType::Table), 3968054179);
        assert_eq!(hash("replay.details", HashType::A), 3548627612);
        assert_eq!(hash("replay.details", HashType::B), 4013960850);
    }

    /// The hash ignores case, which is how MPQ file names compare.
    #[test]
    fn hashing_ignores_case() {
        assert_eq!(hash("replay.details", HashType::A), hash("REPLAY.DETAILS", HashType::A));
    }

    /// A shift of 55 makes `512 << shift` zero, and the file size divides by it.
    #[test]
    fn an_absurd_sector_size_is_an_error() {
        let archive = Archive {
            data: vec![0; 4096],
            offset: 0,
            header: Header {
                header_size: 32,
                archive_size: 4096,
                format_version: 0,
                sector_size_shift: 55,
                hash_table_offset: 0,
                block_table_offset: 0,
                hash_table_entries: 0,
                block_table_entries: 0,
            },
            user_data: None,
            hash_table: Vec::new(),
            block_table: Vec::new(),
        };
        let block = BlockEntry { offset: 0, archived_size: 100, size: 100, flags: FILE_EXISTS };
        assert!(archive.read_sectors(&block, &[0; 100]).is_err());
    }

    #[test]
    fn a_short_file_is_not_an_archive() {
        assert!(Archive::new(b"MPQ\x1b".to_vec()).is_err());
        assert!(Archive::new(Vec::new()).is_err());
    }
}
