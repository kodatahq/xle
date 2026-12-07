//! OPC package (the zip container) with copy-on-write parts.
//!
//! Parts that are not modified are copied into the output *still compressed*,
//! with their original local header metadata, so they come out byte-identical.

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::io::{Cursor, Read, Seek, Write};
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

/// Default limit on the decompressed size of a package, all parts together: 2 GiB. A real
/// workbook stays far below it (a 290 MB worksheet is already very large); a zip bomb (a few
/// MB that unzip to many GB) does not. `XLE_MAX_UNZIPPED_BYTES` sets another limit.
pub const DEFAULT_MAX_UNZIPPED_BYTES: u64 = 2 << 30;

pub fn max_unzipped_bytes() -> u64 {
    std::env::var("XLE_MAX_UNZIPPED_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_MAX_UNZIPPED_BYTES)
}

fn too_large(limit: u64) -> Error {
    Error::Refused(format!(
        "this file unzips to more than {} MB, the limit for a workbook (it may be a zip bomb). \
         If it is a real workbook, set XLE_MAX_UNZIPPED_BYTES to a higher number of bytes",
        limit >> 20
    ))
}

/// Refuses a zip whose entries declare more decompressed bytes in total than
/// [`max_unzipped_bytes`]. Reads go through [`read_entry`], which never returns more than an
/// entry declares, so a forged size cannot get past this check.
pub fn check_unzipped_size<R: Read + Seek>(z: &mut ZipArchive<R>) -> Result<()> {
    check_unzipped_size_within(z, max_unzipped_bytes())
}

fn check_unzipped_size_within<R: Read + Seek>(z: &mut ZipArchive<R>, limit: u64) -> Result<()> {
    let mut total = 0u64;
    for i in 0..z.len() {
        total = total.saturating_add(z.by_index_raw(i)?.size());
        if total > limit {
            return Err(too_large(limit));
        }
    }
    Ok(())
}

/// [`check_unzipped_size`] on raw bytes, before they go to another reader (the formula
/// evaluator, the .xlsb/.ods importer). Bytes that are not a zip are left to that reader.
pub fn check_zip_bytes(bytes: &[u8]) -> Result<()> {
    if !bytes.starts_with(b"PK") {
        return Ok(());
    }
    match ZipArchive::new(Cursor::new(bytes)) {
        Ok(mut z) => check_unzipped_size(&mut z),
        Err(_) => Ok(()),
    }
}

/// Decompresses one entry, never more than the size it declares.
pub fn read_entry<R: Read + ?Sized>(f: &mut zip::read::ZipFile<'_, R>) -> Result<Vec<u8>> {
    let declared = f.size();
    let mut v = Vec::with_capacity(declared.min(max_unzipped_bytes()).min(64 << 20) as usize);
    f.by_ref().take(declared.saturating_add(1)).read_to_end(&mut v)?;
    if v.len() as u64 > declared {
        return Err(Error::Package(format!(
            "{} unzips to more bytes than its header says",
            f.name().unwrap_or_default()
        )));
    }
    Ok(v)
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
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
        check_unzipped_size(&mut archive)?;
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
                    Ok(Some(read_entry(&mut f)?))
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

#[cfg(test)]
mod limit_tests {
    use super::*;

    fn zip_of(parts: &[(&str, usize)]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, n) in parts {
            w.start_file(*name, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
            w.write_all(&vec![b' '; *n]).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn a_zip_that_unzips_past_the_limit_is_refused() {
        let bytes = zip_of(&[("a.xml", 600_000), ("b.xml", 600_000)]);
        assert!(bytes.len() < 20_000, "highly compressible: {} bytes", bytes.len());
        let mut z = ZipArchive::new(Cursor::new(&bytes[..])).unwrap();
        assert!(check_unzipped_size_within(&mut z, 2_000_000).is_ok());
        let err = check_unzipped_size_within(&mut z, 1_000_000).unwrap_err().to_string();
        assert!(err.contains("zip bomb"), "{err}");
    }

    #[test]
    fn read_entry_returns_the_declared_bytes() {
        let bytes = zip_of(&[("a.xml", 1234)]);
        let mut z = ZipArchive::new(Cursor::new(&bytes[..])).unwrap();
        let mut f = z.by_index(0).unwrap();
        assert_eq!(read_entry(&mut f).unwrap().len(), 1234);
    }
}
