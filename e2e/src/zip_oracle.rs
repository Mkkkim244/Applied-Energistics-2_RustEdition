//! Standalone opaque-box ZIP binary reader and CRC-32 / UTF-8 / Unix-mode oracle.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::DeflateDecoder;

pub const ZIP_UTF8_FLAG: u16 = 0x0800;

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub name: String,
    pub gp_flag: u16,
    pub method: u16,
    pub crc32: u32,
    pub comp_size: u32,
    pub uncomp_size: u32,
    pub external_attr: u32,
    pub data: Vec<u8>,
}

impl ZipEntry {
    pub fn has_utf8_flag(&self) -> bool {
        (self.gp_flag & ZIP_UTF8_FLAG) != 0
    }

    pub fn unix_mode(&self) -> u32 {
        (self.external_attr >> 16) & 0o17_7777
    }
}

#[derive(Debug)]
pub struct ZipOracle {
    raw_len: usize,
    entries: BTreeMap<String, ZipEntry>,
}

impl ZipOracle {
    pub fn open(path: &Path) -> Result<Self, String> {
        let raw = fs::read(path).map_err(|e| format!("read zip {}: {e}", path.display()))?;
        Self::from_bytes(&raw)
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 22 {
            return Err("ZIP too small for EOCD".into());
        }
        let search_start = raw.len().saturating_sub(22 + 65_535);
        let eocd_off = (search_start..=raw.len() - 22)
            .rev()
            .find(|&i| raw[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
            .ok_or_else(|| "missing ZIP End of Central Directory signature".to_owned())?;

        let total_entries = u16_le(raw, eocd_off + 10) as usize;
        let cd_size = u32_le(raw, eocd_off + 12) as usize;
        let cd_off = u32_le(raw, eocd_off + 16) as usize;
        if cd_off + cd_size > raw.len() {
            return Err("ZIP central directory out of bounds".into());
        }

        let mut cursor = cd_off;
        let mut entries = BTreeMap::new();
        for _ in 0..total_entries {
            if cursor + 46 > raw.len() || raw[cursor..cursor + 4] != [0x50, 0x4b, 0x01, 0x02] {
                return Err(format!("invalid Central Directory header at {cursor}"));
            }
            let gp_flag = u16_le(raw, cursor + 8);
            let method = u16_le(raw, cursor + 10);
            let crc32 = u32_le(raw, cursor + 16);
            let comp_size = u32_le(raw, cursor + 20);
            let uncomp_size = u32_le(raw, cursor + 24);
            let name_len = u16_le(raw, cursor + 28) as usize;
            let extra_len = u16_le(raw, cursor + 30) as usize;
            let comment_len = u16_le(raw, cursor + 32) as usize;
            let external_attr = u32_le(raw, cursor + 38);
            let local_off = u32_le(raw, cursor + 42) as usize;
            let name_start = cursor + 46;
            let name_end = name_start + name_len;
            if name_end + extra_len + comment_len > raw.len() {
                return Err("ZIP CD record overflow".into());
            }
            let name = String::from_utf8(raw[name_start..name_end].to_vec())
                .map_err(|e| format!("non-UTF8 zip entry name: {e}"))?;
            cursor = name_end + extra_len + comment_len;

            if local_off + 30 > raw.len() || raw[local_off..local_off + 4] != [0x50, 0x4b, 0x03, 0x04]
            {
                return Err(format!("invalid local file header for `{name}`"));
            }
            let l_name_len = u16_le(raw, local_off + 26) as usize;
            let l_extra_len = u16_le(raw, local_off + 28) as usize;
            let data_start = local_off + 30 + l_name_len + l_extra_len;
            let data_end = data_start + comp_size as usize;
            if data_end > raw.len() {
                return Err(format!("compressed slice out of bounds for `{name}`"));
            }
            let comp = &raw[data_start..data_end];
            let data = if name.ends_with('/') {
                Vec::new()
            } else {
                match method {
                    0 => comp.to_vec(),
                    8 => {
                        let mut dec = DeflateDecoder::new(comp);
                        let mut out = Vec::with_capacity(uncomp_size as usize);
                        dec.read_to_end(&mut out)
                            .map_err(|e| format!("deflate error in `{name}`: {e}"))?;
                        out
                    }
                    other => return Err(format!("unsupported ZIP method {other} for `{name}`")),
                }
            };
            if !name.ends_with('/') {
                if data.len() != uncomp_size as usize {
                    return Err(format!(
                        "size mismatch for `{name}`: got {}, expected {}",
                        data.len(),
                        uncomp_size
                    ));
                }
                let actual_crc = crc32fast::hash(&data);
                if actual_crc != crc32 {
                    return Err(format!(
                        "CRC-32 mismatch for `{name}`: got {actual_crc:#010x}, expected {crc32:#010x}"
                    ));
                }
            }
            entries.insert(
                name.clone(),
                ZipEntry {
                    name,
                    gp_flag,
                    method,
                    crc32,
                    comp_size,
                    uncomp_size,
                    external_attr,
                    data,
                },
            );
        }

        Ok(Self {
            raw_len: raw.len(),
            entries,
        })
    }

    pub fn raw_len(&self) -> usize {
        self.raw_len
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> impl Iterator<Item = &ZipEntry> {
        self.entries.values()
    }

    pub fn has(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.entries.get(path).map(|e| e.data.as_slice())
    }

    pub fn get_entry(&self, path: &str) -> Option<&ZipEntry> {
        self.entries.get(path)
    }

    pub fn get_text(&self, path: &str) -> Result<String, String> {
        let bytes = self
            .get(path)
            .ok_or_else(|| format!("missing zip entry `{path}`"))?;
        String::from_utf8(bytes.to_vec())
            .map_err(|e| format!("invalid UTF-8 in `{path}`: {e}"))
    }

    pub fn count_prefix_suffix(&self, prefix: &str, suffix: &str) -> usize {
        self.entries
            .keys()
            .filter(|k| k.starts_with(prefix) && k.ends_with(suffix))
            .count()
    }
}

fn u16_le(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([bytes[off], bytes[off + 1]])
}

fn u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}
