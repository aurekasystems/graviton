//! M0 spike for Graviton: can rustic_core carry the backup core?
//!
//! Subcommands (see ../run-spike.sh for the full sequence):
//!   backend <work>             custom two-directory backend, partial reads, prune
//!   commit  <work>             own trees/blobs and commit objects without `backup`
//!   index-gen <repo> <dirs> <files-per-dir> <file-size>
//!   index-mem <repo> ids|full  memory of the in-memory index

mod backend;
mod memsource;

use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use aes256ctr_poly1305aes::{
    Aes256CtrPoly1305Aes,
    aead::{Aead, generic_array::GenericArray},
};
use anyhow::{Result, anyhow, bail};
use bytes::Bytes;
use rustic_core::{
    BackupOptions, ConfigOptions, Credentials, IndexedFull, IndexedTree, KeyOptions, LimitOption,
    LocalDestination, LsOptions, PathList, PruneOptions, Repository, RepositoryBackends,
    RepositoryOptions, RestoreOptions, WriteBackend,
    repofile::{MasterKey, SnapshotFile},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use backend::DualDirBackend;
use memsource::{GenSource, MemSource, pseudo_random};

const PASSWORD: &str = "spike";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("backend") => cmd_backend(Path::new(&args[2])),
        Some("commit") => cmd_commit(Path::new(&args[2])),
        Some("index-gen") => cmd_index_gen(
            Path::new(&args[2]),
            args[3].parse()?,
            args[4].parse()?,
            args[5].parse()?,
        ),
        Some("cat-snap") => {
            // print the decrypted raw JSON of a snapshot file
            let be = Arc::new(DualDirBackend::new(&args[2], &args[2]));
            let repo = open_repo(be)?;
            let raw = repo.cat_file(rustic_core::FileType::Snapshot, &args[3]).map_err(rust_err)?;
            println!("{}", String::from_utf8_lossy(&raw));
            Ok(())
        }
        Some("index-mem") => cmd_index_mem(Path::new(&args[2]), &args[3]),
        _ => bail!("usage: m0-spike backend|commit|index-gen|index-mem ..."),
    }
}

// ---------------------------------------------------------------- helpers

fn rust_err(e: Box<rustic_core::RusticError>) -> anyhow::Error {
    anyhow!("{e}")
}

fn open_repo(be: Arc<DualDirBackend>) -> Result<Repository<rustic_core::OpenStatus>> {
    let be: Arc<dyn WriteBackend> = be;
    let repo = Repository::new(&RepositoryOptions::default(), &RepositoryBackends::new(be, None))
        .map_err(rust_err)?;
    repo.open(&Credentials::password(PASSWORD)).map_err(rust_err)
}

fn init_repo(be: Arc<DualDirBackend>) -> Result<Repository<rustic_core::OpenStatus>> {
    let be: Arc<dyn WriteBackend> = be;
    let repo = Repository::new(&RepositoryOptions::default(), &RepositoryBackends::new(be, None))
        .map_err(rust_err)?;
    repo.init(
        &Credentials::password(PASSWORD),
        &KeyOptions::default(),
        &ConfigOptions::default(),
    )
    .map_err(rust_err)
}

fn print_stats(title: &str, be: &DualDirBackend) {
    let s = be.stats.lock().unwrap();
    println!("  [{title}] backend calls:");
    for (k, v) in &s.ops {
        println!("    {k:<24} calls={:<7} bytes={}", v.calls, v.bytes);
    }
    if s.fallbacks > 0 {
        println!("    reads served by mirror B: {}", s.fallbacks);
    }
}

fn restore_to(repo: &Repository<impl IndexedFull>, snap: &str, dest: &Path) -> Result<()> {
    let node = repo.node_from_snapshot_path(snap, |_| true).map_err(rust_err)?;
    let ls = repo.ls(&node, &LsOptions::default()).map_err(rust_err)?;
    let dest_str = format!("{}/", dest.display());
    let dest = LocalDestination::new(&dest_str, true, !node.is_dir()).map_err(rust_err)?;
    let opts = RestoreOptions::default();
    let plan = repo.prepare_restore(&opts, ls.clone(), &dest, false).map_err(rust_err)?;
    repo.restore(plan, &opts, ls, &dest).map_err(rust_err)?;
    Ok(())
}

/// relative path -> sha256 of every regular file below `dir`
fn tree_hashes(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) -> Result<()> {
        for e in fs::read_dir(dir)? {
            let e = e?;
            let p = e.path();
            if e.file_type()?.is_dir() {
                walk(base, &p, out)?;
            } else {
                let mut h = Sha256::new();
                let mut f = fs::File::open(&p)?;
                let mut buf = vec![0; 1 << 20];
                loop {
                    let n = f.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    h.update(&buf[..n]);
                }
                let rel = p.strip_prefix(base)?.to_string_lossy().to_string();
                out.insert(rel, hex::encode(h.finalize()));
            }
        }
        Ok(())
    }
    walk(dir, dir, &mut out)?;
    Ok(out)
}

fn assert_same(a: &Path, b: &Path) -> Result<usize> {
    let ha = tree_hashes(a)?;
    let hb = tree_hashes(b)?;
    if ha != hb {
        bail!("restore differs: {} vs {} files", ha.len(), hb.len());
    }
    Ok(ha.len())
}

/// Mixed test data: many small files, some medium, one large, one duplicate.
fn gen_dataset(dir: &Path, seed: u64) -> Result<u64> {
    let mut total = 0u64;
    fs::create_dir_all(dir.join("docs"))?;
    fs::create_dir_all(dir.join("photos"))?;
    fs::create_dir_all(dir.join("vm"))?;
    for i in 0..300u64 {
        let size = 1024 + ((i * 7919 + seed) % 64) as usize * 1024;
        let data = pseudo_random(seed * 100_000 + i, size);
        fs::write(dir.join("docs").join(format!("doc-{seed}-{i:04}.bin")), &data)?;
        total += size as u64;
    }
    for i in 0..20u64 {
        let size = (1 + (i % 4) as usize) * 1024 * 1024;
        let data = pseudo_random(seed * 200_000 + i, size);
        fs::write(dir.join("photos").join(format!("img-{seed}-{i:02}.raw")), &data)?;
        total += size as u64;
    }
    // duplicate of a photo -> dedup
    fs::copy(
        dir.join("photos").join(format!("img-{seed}-03.raw")),
        dir.join("photos").join(format!("img-{seed}-03-copy.raw")),
    )?;
    let large = pseudo_random(seed * 300_000, 64 * 1024 * 1024);
    fs::write(dir.join("vm").join("disk.img"), &large)?;
    total += large.len() as u64;
    Ok(total)
}

fn snapshot_ids(repo: &Repository<impl rustic_core::Open>) -> Result<Vec<SnapshotFile>> {
    let mut s = repo.get_all_snapshots().map_err(rust_err)?;
    s.sort_by(|a, b| a.time.cmp(&b.time));
    Ok(s)
}

// ---------------------------------------------------------------- backend

fn cmd_backend(work: &Path) -> Result<()> {
    let _ = fs::remove_dir_all(work);
    fs::create_dir_all(work)?;
    let src = work.join("src");
    let total = gen_dataset(&src, 1)?;
    println!("== 1. dataset: {} MiB", total >> 20);

    let (ma, mb) = (work.join("mirror-a"), work.join("mirror-b"));
    let be = Arc::new(DualDirBackend::new(&ma, &mb));

    // --- init + backup
    let t = Instant::now();
    let repo = init_repo(be.clone())?.to_indexed_ids().map_err(rust_err)?;
    let snap = SnapshotFile::default();
    let s1 = repo
        .backup(&BackupOptions::default(), &PathList::from_string(&src.to_string_lossy()).map_err(rust_err)?, snap)
        .map_err(rust_err)?;
    println!("== 2. backup 1: snapshot {} in {:.1}s", &s1.id.to_string()[..8], t.elapsed().as_secs_f32());
    if let Some(sum) = &s1.summary {
        println!(
            "  files={} data_added={} MiB data_added_packed={} MiB data_blobs={}",
            sum.total_files_processed,
            sum.data_added >> 20,
            sum.data_added_packed >> 20,
            sum.data_blobs
        );
    }
    print_stats("backup", &be);

    // --- full restore
    let repo = repo.drop_index().to_indexed().map_err(rust_err)?;
    be.reset_stats();
    let t = Instant::now();
    restore_to(&repo, &s1.id.to_string(), &work.join("restore-1"))?;
    let n = assert_same(&src, &work.join("restore-1").join(src.strip_prefix("/")?))
        .or_else(|_| assert_same(&src, &work.join("restore-1")))?;
    println!("== 3. full restore: {n} files byte-identical in {:.1}s", t.elapsed().as_secs_f32());
    print_stats("restore", &be);

    // --- random access read inside the large file
    be.reset_stats();
    let path = format!("{}:{}/vm/disk.img", s1.id, src.display());
    let node = repo.node_from_snapshot_path(&path, |_| true).map_err(rust_err)?;
    let of = repo.open_file(&node).map_err(rust_err)?;
    let got = repo.read_file_at(&of, 40 << 20, 1 << 20).map_err(rust_err)?;
    let want = fs::read(src.join("vm/disk.img"))?;
    assert_eq!(&got[..], &want[40 << 20..41 << 20]);
    println!("== 4. random read 1 MiB at offset 40 MiB of a 64 MiB file: correct");
    print_stats("read_file_at", &be);

    // --- lose mirror A completely, restore from B
    fs::remove_dir_all(&ma)?;
    be.reset_stats();
    restore_to(&repo, &s1.id.to_string(), &work.join("restore-2"))?;
    let n = assert_same(&src, &work.join("restore-2").join(src.strip_prefix("/")?))
        .or_else(|_| assert_same(&src, &work.join("restore-2")))?;
    println!("== 5. mirror A deleted: restore from mirror B, {n} files byte-identical");
    print_stats("restore-from-B", &be);
    // "repair": copy B back to A
    copy_dir(&mb, &ma)?;

    // --- second backup with changes, forget first, prune
    for e in fs::read_dir(src.join("docs"))? {
        let e = e?;
        if e.file_name().to_string_lossy().ends_with('0') || e.file_name().to_string_lossy().contains("-00") {
            fs::remove_file(e.path())?;
        }
    }
    fs::remove_file(src.join("vm/disk.img"))?;
    gen_dataset(&src.join("new"), 2)?;
    let repo = repo.drop_index().to_indexed_ids().map_err(rust_err)?;
    be.reset_stats();
    let s2 = repo
        .backup(
            &BackupOptions::default(),
            &PathList::from_string(&src.to_string_lossy()).map_err(rust_err)?,
            SnapshotFile::default(),
        )
        .map_err(rust_err)?;
    println!("== 6. backup 2 (changed data, uses backup 1 as parent): snapshot {}", &s2.id.to_string()[..8]);
    print_stats("backup-2", &be);

    repo.delete_snapshots(&[s1.id]).map_err(rust_err)?;
    let repo = repo.drop_index().to_indexed_ids().map_err(rust_err)?;
    for (label, instant) in [("default (two-phase)", false), ("instant-delete", true)] {
        be.reset_stats();
        be.set_logging(true);
        let mut opts = PruneOptions::default();
        opts.max_repack = LimitOption::Percentage(100);
        opts.max_unused = LimitOption::Percentage(0);
        opts.instant_delete = instant;
        let plan = repo.prune_plan(&opts).map_err(rust_err)?;
        let st = &plan.stats;
        println!(
            "== 7. prune {label}: packs_to_delete={:?} packs={:?}",
            st.packs_to_delete, st.packs
        );
        repo.prune(&opts, plan).map_err(rust_err)?;
        print_stats(&format!("prune {label}"), &be);
        let log = be.stats.lock().unwrap().log.take().unwrap_or_default();
        let mut seq: Vec<String> = Vec::new();
        for l in log {
            let key = l.split(' ').take(2).collect::<Vec<_>>().join(" ");
            if seq.last().map(|s| s.starts_with(&key)) != Some(true) {
                seq.push(key);
            }
        }
        println!("    call sequence: {}", seq.join(" -> "));
        be.set_logging(false);
    }
    let repo = repo.drop_index().to_indexed().map_err(rust_err)?;
    restore_to(&repo, &s2.id.to_string(), &work.join("restore-3"))?;
    let n = assert_same(&src, &work.join("restore-3").join(src.strip_prefix("/")?))
        .or_else(|_| assert_same(&src, &work.join("restore-3")))?;
    println!("== 8. after prune: restore of backup 2, {n} files byte-identical");
    println!("REPO_A={}", ma.display());
    println!("REPO_B={}", mb.display());
    println!("SNAP2={}", s2.id.to_hex().as_str());
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let t = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &t)?;
        } else {
            fs::copy(e.path(), t)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- commits

/// Encrypt like restic: nonce(16) || AES-256-CTR(data) || Poly1305-AES MAC(16).
fn restic_encrypt(key: &MasterKey, plain: &[u8]) -> Result<Vec<u8>> {
    let mut k = [0u8; 64];
    k[0..32].copy_from_slice(&key.encrypt);
    k[32..48].copy_from_slice(&key.mac.k);
    k[48..64].copy_from_slice(&key.mac.r);
    let cipher = Aes256CtrPoly1305Aes::new(GenericArray::from_slice(&k));
    let nonce: [u8; 16] = rand::random();
    let ct = cipher
        .encrypt(GenericArray::from_slice(&nonce), plain)
        .map_err(|e| anyhow!("encrypt: {e}"))?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Write an encrypted JSON snapshot file ourselves (not through rustic), with
/// fields restic/rustic do not know. Returns its id.
fn write_raw_snapshot(dirs: &[&Path], key: &MasterKey, snap: &Value) -> Result<String> {
    let enc = restic_encrypt(key, serde_json::to_vec(snap)?.as_slice())?;
    let id = hex::encode(Sha256::digest(&enc));
    for d in dirs {
        fs::write(d.join("snapshots").join(&id), &enc)?;
    }
    Ok(id)
}

fn mem(root: &str, files: &[(&str, &str)]) -> MemSource {
    MemSource {
        root: PathBuf::from(root),
        files: files.iter().map(|(p, c)| (p.to_string(), Bytes::from(c.to_string()))).collect(),
    }
}

fn cmd_commit(work: &Path) -> Result<()> {
    let _ = fs::remove_dir_all(work);
    fs::create_dir_all(work)?;
    let (ma, mb) = (work.join("mirror-a"), work.join("mirror-b"));
    let be = Arc::new(DualDirBackend::new(&ma, &mb));
    let repo = init_repo(be.clone())?.to_indexed_ids().map_err(rust_err)?;
    let key = repo.key();

    // Two "devices" each produce a tree from their own state, via a virtual
    // ReadSource. rustic chunks/dedups/encrypts/packs; it also saves a
    // snapshot, which we treat as scratch and delete right away.
    let big = String::from_utf8(pseudo_random(7, 3 << 20).iter().map(|b| b'a' + b % 26).collect())?;
    let dev1 = mem(
        "/library",
        &[("docs/plan.txt", "plan v1 from laptop\n"), ("docs/shared.txt", "same on both\n"), ("media/big.txt", &big)],
    );
    let dev2 = mem(
        "/library",
        &[("docs/notes.txt", "notes from phone\n"), ("docs/shared.txt", "same on both\n"), ("media/big.txt", &big)],
    );
    let opts = BackupOptions::default();
    let mut scratch = Vec::new();
    let mut trees = Vec::new();
    for (i, src) in [dev1, dev2].iter().enumerate() {
        let s = repo
            .archive(&opts, src, SnapshotFile::default(), &[PathBuf::from("/library")])
            .map_err(rust_err)?;
        println!("== tree from device {} written: tree {}", i + 1, &s.tree.to_string()[..8]);
        scratch.push(s.id);
        trees.push(s.tree);
    }
    repo.delete_snapshots(&scratch).map_err(rust_err)?;
    let repo = repo.drop_index().to_indexed_ids().map_err(rust_err)?;

    // Merge both trees into a new tree (conflicts: prefer first).
    let mut summary = rustic_core::repofile::SnapshotSummary::default();
    let merged = repo.merge_trees(&trees, &|a, b| a.name.cmp(&b.name), &mut summary).map_err(rust_err)?;
    println!("== merged tree written: {}", &merged.to_string()[..8]);

    // Our own commit objects: restic snapshot JSON + extra fields.
    let dirs = [ma.as_path(), mb.as_path()];
    let graviton = |dev: &str, ctr: u64| json!({"format": 1, "device": dev, "counter": ctr, "sig": "ed25519:placeholder"});
    let c1 = write_raw_snapshot(&dirs, &key, &json!({
        "time": "2026-12-03T10:00:00+01:00", "tree": trees[0].to_hex().to_string(), "paths": ["/library"],
        "hostname": "laptop", "username": "", "tags": ["graviton-commit"], "graviton": graviton("laptop", 1)
    }))?;
    let c2 = write_raw_snapshot(&dirs, &key, &json!({
        "time": "2026-12-03T10:05:00+01:00", "tree": trees[1].to_hex().to_string(), "paths": ["/library"],
        "hostname": "phone", "username": "", "tags": ["graviton-commit"], "graviton": graviton("phone", 1)
    }))?;
    let c3 = write_raw_snapshot(&dirs, &key, &json!({
        "time": "2026-12-03T10:10:00+01:00", "tree": merged.to_hex().to_string(), "paths": ["/library"],
        "parent": c1, "parents": [c1, c2],
        "hostname": "laptop", "username": "", "tags": ["graviton-commit", "merge"], "graviton": graviton("laptop", 2)
    }))?;
    println!("== commits written by our own code: c1={} c2={} c3(merge)={}", &c1[..8], &c2[..8], &c3[..8]);

    // Foreign objects in the repository directory (outside restic's namespace).
    for d in &dirs {
        fs::create_dir_all(d.join("graviton/refs"))?;
        fs::write(d.join("graviton/refs/head"), format!("{c3}\n"))?;
        fs::write(d.join("graviton/catalog.bin"), pseudo_random(9, 4096))?;
    }

    // An "orphan" commit: tree only referenced from a graviton object, not from
    // a restic snapshot. Expect stock prune to delete its data.
    let orphan = mem("/library", &[("orphan/only-here.txt", "this blob is only referenced by a graviton object\n")]);
    let s = repo.archive(&opts, &orphan, SnapshotFile::default(), &[PathBuf::from("/library")]).map_err(rust_err)?;
    repo.delete_snapshots(&[s.id]).map_err(rust_err)?;
    for d in &dirs {
        fs::write(d.join("graviton/orphan-tree"), format!("{}\n", s.tree.to_hex().as_str()))?;
    }
    println!("== orphan tree (no snapshot references it): {}", &s.tree.to_string()[..8]);

    // Read everything back with rustic.
    let repo = open_repo(be.clone())?;
    let snaps = snapshot_ids(&repo)?;
    println!("== rustic lists {} snapshots:", snaps.len());
    for s in &snaps {
        println!("    {} host={} parents={:?} tags={}", &s.id.to_string()[..8], s.hostname, s.parents.iter().map(|p| p.to_string()[..8].to_string()).collect::<Vec<_>>(), s.tags);
    }
    let repo = repo.to_indexed().map_err(rust_err)?;
    let out = work.join("restore-merge");
    restore_to(&repo, &c3, &out)?;
    let h = tree_hashes(&out)?;
    println!("== rustic restored merge commit: {} files: {:?}", h.len(), h.keys().collect::<Vec<_>>());
    check_tree(&repo, merged)?;
    println!("REPO_A={}", ma.display());
    println!("COMMIT_MERGE={c3}");
    println!("ORPHAN_TREE={}", s.tree.to_hex().as_str());
    Ok(())
}

fn check_tree(repo: &Repository<impl IndexedTree>, tree: rustic_core::TreeId) -> Result<()> {
    let t = repo.get_tree(&tree).map_err(rust_err)?;
    let names: Vec<_> = t.nodes.iter().map(|n| n.name.clone()).collect();
    println!("    merged tree top level: {names:?}");
    Ok(())
}

// ---------------------------------------------------------------- index memory

fn cmd_index_gen(repo_dir: &Path, dirs: u32, fpd: u32, size: usize) -> Result<()> {
    let _ = fs::remove_dir_all(repo_dir);
    let be = Arc::new(DualDirBackend::new(repo_dir, repo_dir));
    let repo = init_repo(be)?.to_indexed_ids().map_err(rust_err)?;
    let src = GenSource { root: PathBuf::from("/gen"), dirs, files_per_dir: fpd, file_size: size };
    let t = Instant::now();
    let s = repo
        .archive(&BackupOptions::default(), &src, SnapshotFile::default(), &[PathBuf::from("/gen")])
        .map_err(rust_err)?;
    let sum = s.summary.unwrap_or_default();
    println!(
        "generated {} files, data_blobs={} tree_blobs={} in {:.0}s",
        sum.total_files_processed,
        sum.data_blobs,
        sum.tree_blobs,
        t.elapsed().as_secs_f32()
    );
    Ok(())
}

fn rss() -> (u64, u64) {
    let s = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let get = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            / 1024
    };
    (get("VmRSS:"), get("VmHWM:"))
}

fn cmd_index_mem(repo_dir: &Path, mode: &str) -> Result<()> {
    let be = Arc::new(DualDirBackend::new(repo_dir, repo_dir));
    let repo = open_repo(be)?;
    let (r1, h1) = rss();
    println!("after open (scrypt KDF): rss={r1}MiB peak={h1}MiB");
    // reset the high-water mark so the peak below is only the index load
    let _ = fs::write("/proc/self/clear_refs", "5");
    let t = Instant::now();
    let ((rss_after, peak), repo) = match mode {
        "ids" => {
            let r = repo.to_indexed_ids().map_err(rust_err)?;
            (rss(), r.drop_index())
        }
        "full" => {
            let r = repo.to_indexed().map_err(rust_err)?;
            (rss(), r.drop_index())
        }
        _ => bail!("mode ids|full"),
    };
    let load = t.elapsed().as_secs_f32();
    // count blobs afterwards (infos_index itself allocates a lot)
    let info = repo.infos_index().map_err(rust_err)?;
    let blobs: u64 = info.blobs.iter().map(|b| b.count).sum();
    let packs: u64 = info.packs.iter().map(|b| b.count).sum();
    let delta = rss_after.saturating_sub(r1);
    println!(
        "RESULT mode={mode} blobs={blobs} packs={packs} rss_open={r1}MiB rss_indexed={rss_after}MiB delta={delta}MiB peak_during_load={peak}MiB bytes_per_blob={:.0} load={load:.1}s",
        (delta as f64 * 1048576.0) / blobs as f64
    );
    Ok(())
}
