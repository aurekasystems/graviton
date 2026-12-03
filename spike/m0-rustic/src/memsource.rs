//! Virtual `ReadSource`s: feed rustic_core trees and file contents that do
//! not come from a local directory.
//!
//! This is how a sync engine would write a commit: it builds the tree from its
//! own state (local files plus metadata) and lets rustic chunk, deduplicate,
//! encrypt and pack it. No `backup` command, no filesystem scan.

use std::{
    ffi::OsStr,
    io::Cursor,
    path::PathBuf,
};

use bytes::Bytes;
use rustic_core::{
    ReadSource, ReadSourceEntry, ReadSourceOpen, RusticResult,
    jiff::Timestamp,
    repofile::{Metadata, Node, NodeType},
};

pub struct MemOpen(pub Bytes);

impl ReadSourceOpen for MemOpen {
    type Reader = Cursor<Bytes>;
    fn open(self) -> RusticResult<Self::Reader> {
        Ok(Cursor::new(self.0))
    }
}

fn node(path: &PathBuf, tpe: NodeType, size: u64) -> Node {
    let meta = Metadata {
        mode: Some(if tpe == NodeType::Dir { 0o40755 } else { 0o100644 }),
        mtime: Some(Timestamp::from_second(1_764_633_600).unwrap()),
        size,
        ..Default::default()
    };
    Node::new_node(path.file_name().unwrap_or(OsStr::new("")), tpe, meta)
}

fn dir_entry(path: PathBuf) -> RusticResult<ReadSourceEntry<MemOpen>> {
    Ok(ReadSourceEntry { node: node(&path, NodeType::Dir, 0), path, open: None })
}

fn file_entry(path: PathBuf, data: Bytes) -> RusticResult<ReadSourceEntry<MemOpen>> {
    Ok(ReadSourceEntry {
        node: node(&path, NodeType::File, data.len() as u64),
        path,
        open: Some(MemOpen(data)),
    })
}

/// A small in-memory tree: list of (relative path, content). Directories are
/// derived from the paths. Paths must be given in sorted order.
pub struct MemSource {
    pub root: PathBuf,
    pub files: Vec<(String, Bytes)>,
}

impl ReadSource for MemSource {
    type Open = MemOpen;
    type Iter = std::vec::IntoIter<RusticResult<ReadSourceEntry<MemOpen>>>;

    fn size(&self) -> RusticResult<Option<u64>> {
        Ok(Some(self.files.iter().map(|(_, b)| b.len() as u64).sum()))
    }

    fn entries(&self) -> Self::Iter {
        let mut out = vec![dir_entry(self.root.clone())];
        let mut seen_dirs = std::collections::BTreeSet::new();
        for (p, data) in &self.files {
            let full = self.root.join(p);
            // emit missing parent directories first
            let mut parents: Vec<PathBuf> = full
                .ancestors()
                .skip(1)
                .take_while(|a| a.starts_with(&self.root) && *a != self.root)
                .map(PathBuf::from)
                .collect();
            parents.reverse();
            for d in parents {
                if seen_dirs.insert(d.clone()) {
                    out.push(dir_entry(d));
                }
            }
            out.push(file_entry(full, data.clone()));
        }
        out.into_iter()
    }
}

/// Generates `dirs * files_per_dir` tiny unique files lazily, to create a
/// repository with about one data blob per file.
pub struct GenSource {
    pub root: PathBuf,
    pub dirs: u32,
    pub files_per_dir: u32,
    pub file_size: usize,
}

pub struct GenIter {
    root: PathBuf,
    dirs: u32,
    fpd: u32,
    size: usize,
    state: Option<(u32, Option<u32>)>, // (dir, None = emit dir entry / Some(file))
    started: bool,
}

/// Deterministic pseudo-random bytes (xorshift64*), unique per seed.
pub fn pseudo_random(seed: u64, len: usize) -> Bytes {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut v = Vec::with_capacity(len + 8);
    while v.len() < len {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        v.extend_from_slice(&x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes());
    }
    v.truncate(len);
    v.into()
}

impl Iterator for GenIter {
    type Item = RusticResult<ReadSourceEntry<MemOpen>>;
    fn next(&mut self) -> Option<Self::Item> {
        if !self.started {
            self.started = true;
            self.state = Some((0, None));
            return Some(dir_entry(self.root.clone()));
        }
        let (d, f) = self.state?;
        if d >= self.dirs {
            return None;
        }
        let dir = self.root.join(format!("d{d:05}"));
        match f {
            None => {
                self.state = Some((d, Some(0)));
                Some(dir_entry(dir))
            }
            Some(i) => {
                self.state = if i + 1 >= self.fpd { Some((d + 1, None)) } else { Some((d, Some(i + 1))) };
                let seed = u64::from(d) * u64::from(self.fpd) + u64::from(i) + 1;
                // first 8 bytes = index, rest pseudo-random: unique content per file
                let mut data = seed.to_le_bytes().to_vec();
                data.extend_from_slice(&pseudo_random(seed, self.size.saturating_sub(8)));
                Some(file_entry(dir.join(format!("f{i:05}")), data.into()))
            }
        }
    }
}

impl ReadSource for GenSource {
    type Open = MemOpen;
    type Iter = GenIter;

    fn size(&self) -> RusticResult<Option<u64>> {
        Ok(Some(u64::from(self.dirs) * u64::from(self.files_per_dir) * self.file_size as u64))
    }

    fn entries(&self) -> Self::Iter {
        GenIter {
            root: self.root.clone(),
            dirs: self.dirs,
            fpd: self.files_per_dir,
            size: self.file_size,
            state: None,
            started: false,
        }
    }
}
