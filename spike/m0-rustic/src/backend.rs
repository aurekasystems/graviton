//! `DualDirBackend`: a rustic_core backend that mirrors every repository file
//! into two local directories and counts every call.
//!
//! This stands in for the Graviton object layer (rule D1): rustic hands us
//! `(FileType, Id, bytes)` and never sees where or how we store it. Files are
//! laid out like a restic local repository so stock `restic` can read either
//! mirror directly (rule D7).

use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Mutex,
};

use bytes::Bytes;
use rustic_core::{
    BytesList, ErrorKind, FileType, Id, ReadBackend, RusticError, RusticResult, WriteBackend,
};

#[derive(Default, Debug, Clone)]
pub struct OpStats {
    pub calls: u64,
    pub bytes: u64,
}

#[derive(Default, Debug)]
pub struct Stats {
    /// key: "op/filetype", e.g. "read_partial/pack"
    pub ops: BTreeMap<String, OpStats>,
    /// Number of reads that had to fall back to the second directory.
    pub fallbacks: u64,
    /// Optional call log (enabled during prune to see what it does).
    pub log: Option<Vec<String>>,
}

pub struct DualDirBackend {
    dirs: [PathBuf; 2],
    pub stats: Mutex<Stats>,
}

fn err(msg: &'static str, e: impl std::error::Error + Send + Sync + 'static) -> Box<RusticError> {
    RusticError::with_source(ErrorKind::Backend, msg, e)
}

impl DualDirBackend {
    pub fn new(a: impl Into<PathBuf>, b: impl Into<PathBuf>) -> Self {
        Self {
            dirs: [a.into(), b.into()],
            stats: Mutex::new(Stats::default()),
        }
    }

    fn path(dir: &Path, tpe: FileType, id: &Id) -> PathBuf {
        let hex = id.to_hex();
        let hex = hex.as_str();
        match tpe {
            FileType::Config => dir.join("config"),
            FileType::Pack => dir.join("data").join(&hex[0..2]).join(hex),
            _ => dir.join(tpe.dirname()).join(hex),
        }
    }

    fn record(&self, op: &str, tpe: FileType, id: Option<&Id>, bytes: u64) {
        let mut s = self.stats.lock().unwrap();
        let e = s.ops.entry(format!("{op}/{tpe}")).or_default();
        e.calls += 1;
        e.bytes += bytes;
        if let Some(log) = s.log.as_mut() {
            let id = id.map(|i| i.to_hex().as_str()[..8].to_string()).unwrap_or_default();
            log.push(format!("{op} {tpe} {id} {bytes}"));
        }
    }

    pub fn reset_stats(&self) {
        let mut s = self.stats.lock().unwrap();
        let log = s.log.take().map(|_| Vec::new());
        *s = Stats::default();
        s.log = log;
    }

    pub fn set_logging(&self, on: bool) {
        self.stats.lock().unwrap().log = on.then(Vec::new);
    }

    /// Read from the first directory that has the file.
    fn read_with<T>(
        &self,
        tpe: FileType,
        id: &Id,
        f: impl Fn(&Path) -> std::io::Result<T>,
    ) -> RusticResult<T> {
        let mut last = None;
        for (i, dir) in self.dirs.iter().enumerate() {
            match f(&Self::path(dir, tpe, id)) {
                Ok(v) => {
                    if i > 0 {
                        self.stats.lock().unwrap().fallbacks += 1;
                    }
                    return Ok(v);
                }
                Err(e) => last = Some(e),
            }
        }
        Err(err("file not found in any mirror", last.unwrap()))
    }
}

impl ReadBackend for DualDirBackend {
    fn location(&self) -> String {
        format!("dual:{}|{}", self.dirs[0].display(), self.dirs[1].display())
    }

    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        self.record("list", tpe, None, 0);
        // Union of both mirrors.
        let mut found = BTreeMap::new();
        for dir in &self.dirs {
            if tpe == FileType::Config {
                let p = dir.join("config");
                if let Ok(m) = fs::metadata(&p) {
                    found.insert(Id::default().to_hex().to_string(), m.len() as u32);
                }
                continue;
            }
            let base = dir.join(tpe.dirname());
            let mut files = Vec::new();
            if tpe == FileType::Pack {
                if let Ok(rd) = fs::read_dir(&base) {
                    for sub in rd.flatten() {
                        if let Ok(rd2) = fs::read_dir(sub.path()) {
                            files.extend(rd2.flatten());
                        }
                    }
                }
            } else if let Ok(rd) = fs::read_dir(&base) {
                files.extend(rd.flatten());
            }
            for f in files {
                let name = f.file_name().to_string_lossy().to_string();
                if name.len() == 64 {
                    let size = f.metadata().map(|m| m.len() as u32).unwrap_or(0);
                    found.insert(name, size);
                }
            }
        }
        found
            .into_iter()
            .map(|(name, size)| Ok((name.parse::<Id>()?, size)))
            .collect()
    }

    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        let data = self.read_with(tpe, id, |p| fs::read(p))?;
        self.record("read_full", tpe, Some(id), data.len() as u64);
        Ok(data.into())
    }

    fn read_partial(
        &self,
        tpe: FileType,
        id: &Id,
        _cacheable: bool,
        offset: u32,
        length: u32,
    ) -> RusticResult<Bytes> {
        let data = self.read_with(tpe, id, |p| {
            let mut f = fs::File::open(p)?;
            f.seek(SeekFrom::Start(offset.into()))?;
            let mut buf = vec![0; length as usize];
            f.read_exact(&mut buf)?;
            Ok(buf)
        })?;
        self.record("read_partial", tpe, Some(id), data.len() as u64);
        Ok(data.into())
    }

    fn warmup_path(&self, tpe: FileType, id: &Id) -> String {
        Self::path(&self.dirs[0], tpe, id).display().to_string()
    }
}

impl WriteBackend for DualDirBackend {
    fn create(&self) -> RusticResult<()> {
        for dir in &self.dirs {
            for sub in ["keys", "snapshots", "index", "locks"] {
                fs::create_dir_all(dir.join(sub)).map_err(|e| err("create failed", e))?;
            }
            for i in 0..256 {
                fs::create_dir_all(dir.join("data").join(format!("{i:02x}")))
                    .map_err(|e| err("create failed", e))?;
            }
        }
        Ok(())
    }

    fn write_bytes(
        &self,
        tpe: FileType,
        id: &Id,
        _cacheable: bool,
        content: BytesList,
    ) -> RusticResult<()> {
        let size = content.size() as u64;
        let mut buf = Vec::with_capacity(size as usize);
        for b in content.slice() {
            buf.extend_from_slice(b);
        }
        for dir in &self.dirs {
            let p = Self::path(dir, tpe, id);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).map_err(|e| err("mkdir failed", e))?;
            }
            // Write to a temp name, then rename: objects are immutable once visible.
            let tmp = p.with_extension("tmp");
            fs::write(&tmp, &buf).map_err(|e| err("write failed", e))?;
            fs::rename(&tmp, &p).map_err(|e| err("rename failed", e))?;
        }
        self.record("write", tpe, Some(id), size);
        Ok(())
    }

    fn remove(&self, tpe: FileType, id: &Id, _cacheable: bool) -> RusticResult<()> {
        for dir in &self.dirs {
            let _ = fs::remove_file(Self::path(dir, tpe, id));
        }
        self.record("remove", tpe, Some(id), 0);
        Ok(())
    }
}
