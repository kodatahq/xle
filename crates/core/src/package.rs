//! OPC package (the zip container) with copy-on-write parts.
//!
//! Parts that are not modified are copied into the output *still compressed*,
//! with their original local header metadata, so they come out byte-identical.

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

enum PartState {
    Original,
    Modified(Vec<u8>),
    Removed,
}

pub struct Package {
    archive: ZipArchive<Cursor<Vec<u8>>>,
    /// Entry names in original order.
    names: Vec<String>,
    /// Lower-cased name -> index, for case-insensitive part lookup (OPC part
    /// names are case-insensitive).
    index: HashMap<String, usize>,
    states: Vec<PartState>,
    added: Vec<(String, Vec<u8>)>,
    original_len: usize,
}

/// Lookup key: OPC part names are case-insensitive; some non-conforming
/// producers write `\\` as the path separator, which Excel tolerates.
fn key(name: &str) -> String {
    name.to_ascii_lowercase().replace('\\', "/")
}

impl Package {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            // OLE compound file: an encrypted OOXML package or a legacy .xls.
            return Err(Error::Encrypted);
        }
        if !bytes.starts_with(b"PK") {
            return Err(Error::NotAWorkbook);
        }
        let original_len = bytes.len();
        let archive = ZipArchive::new(Cursor::new(bytes))?;
        let mut names = Vec::with_capacity(archive.len());
        let mut index = HashMap::new();
        for i in 0..archive.len() {
            let n = archive.name_for_index(i).ok_or_else(|| Error::Package("bad entry".into()))??.to_string();
            index.entry(key(&n)).or_insert(i);
            names.push(n);
        }
        let states = names.iter().map(|_| PartState::Original).collect();
        Ok(Package { archive, names, index, states, added: vec![], original_len })
    }

    /// Normalize a part name: strip a leading `/`.
    fn norm(name: &str) -> &str {
        name.strip_prefix('/').unwrap_or(name)
    }

    fn find(&self, name: &str) -> Option<usize> {
        let n = Self::norm(name);
        self.index.get(&key(n)).copied()
    }

    /// Read a part's (decompressed) bytes. Returns None if it does not exist.
    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        if let Some(i) = self.find(name) {
            return match &self.states[i] {
                PartState::Modified(b) => Ok(Some(b.clone())),
                PartState::Removed => Ok(None),
                PartState::Original => {
                    let mut f = self.archive.by_index(i)?;
                    let mut v = Vec::with_capacity(f.size() as usize);
                    f.read_to_end(&mut v)?;
                    Ok(Some(v))
                }
            };
        }
        Ok(self.added.iter().find(|(n, _)| n.eq_ignore_ascii_case(Self::norm(name))).map(|(_, b)| b.clone()))
    }

    pub fn write(&mut self, name: &str, data: Vec<u8>) {
        if let Some(i) = self.find(name) {
            self.states[i] = PartState::Modified(data);
        } else if let Some(e) = self.added.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(Self::norm(name))) {
            e.1 = data;
        } else {
            self.added.push((Self::norm(name).to_string(), data));
        }
    }

    pub fn remove(&mut self, name: &str) {
        if let Some(i) = self.find(name) {
            self.states[i] = PartState::Removed;
        }
        self.added.retain(|(n, _)| !n.eq_ignore_ascii_case(Self::norm(name)));
    }

    pub fn part_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .names
            .iter()
            .zip(&self.states)
            .filter(|(_, s)| !matches!(s, PartState::Removed))
            .map(|(n, _)| n.clone())
            .collect();
        v.extend(self.added.iter().map(|(n, _)| n.clone()));
        v
    }

    /// Serialize the package. Untouched parts are raw-copied (no recompression).
    pub fn save(&mut self) -> Result<Vec<u8>> {
        let cap = self.original_len + 1024;
        let mut w = ZipWriter::new(Cursor::new(Vec::with_capacity(cap)));
        for i in 0..self.names.len() {
            match &self.states[i] {
                PartState::Removed => {}
                PartState::Original => {
                    let f = self.archive.by_index_raw(i)?;
                    w.raw_copy_file(f)?;
                }
                PartState::Modified(data) => {
                    let (method, mtime) = {
                        let f = self.archive.by_index_raw(i)?;
                        (f.compression(), f.last_modified())
                    };
                    let mut opts = SimpleFileOptions::default()
                        .compression_method(if method == CompressionMethod::Stored {
                            CompressionMethod::Stored
                        } else {
                            CompressionMethod::Deflated
                        })
                        .large_file(data.len() as u64 >= 0xFFFF_FFFF);
                    if let Some(t) = mtime {
                        opts = opts.last_modified_time(t);
                    }
                    w.start_file(self.names[i].clone(), opts)?;
                    w.write_all(data)?;
                }
            }
        }
        for (name, data) in &self.added {
            let opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .large_file(data.len() as u64 >= 0xFFFF_FFFF);
            w.start_file(name.clone(), opts)?;
            w.write_all(data)?;
        }
        Ok(w.finish()?.into_inner())
    }
}
