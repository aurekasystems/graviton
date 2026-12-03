#!/usr/bin/env bash
# Reproduces all M0 spike measurements. Needs: Rust >= 1.91, stock restic
# (any 0.16+ binary in PATH or RESTIC=...), ~2 GB free disk, ~3 minutes.
#   ./run-spike.sh [workdir]
set -euo pipefail
cd "$(dirname "$0")"
W="${1:-${TMPDIR:-/tmp}/graviton-m0}"
RESTIC="${RESTIC:-restic}"
export RESTIC_PASSWORD=spike RUST_LOG=warn
mkdir -p "$W"
cargo build --release -q
BIN=./target/release/m0-spike
"$RESTIC" version

echo; echo "######## A. custom backend: two directories, partial reads, prune"
$BIN backend "$W/backend" | tee "$W/backend.log"
"$RESTIC" -r "$W/backend/mirror-b" --no-cache check --read-data
rm -rf "$W/backend/restic-restore"
"$RESTIC" -r "$W/backend/mirror-a" --no-cache restore latest --target "$W/backend/restic-restore"
diff -r "$W/backend/src" "$W/backend/restic-restore$W/backend/src" && echo "stock restic restore: identical"

echo; echo "######## B. own trees and commit objects, stock restic on top"
$BIN commit "$W/commit" | tee "$W/commit.log"
M=$(grep COMMIT_MERGE= "$W/commit.log" | cut -d= -f2)
O=$(grep ORPHAN_TREE= "$W/commit.log" | cut -d= -f2)
R="$W/commit/t"; rm -rf "$R"; cp -r "$W/commit/mirror-a" "$R"
"$RESTIC" -r "$R" --no-cache snapshots
"$RESTIC" -r "$R" --no-cache check --read-data
rm -rf "$W/commit/rr"; "$RESTIC" -r "$R" --no-cache restore "$M" --target "$W/commit/rr"
find "$W/commit/rr" -type f | sort
echo "-- stock prune (orphan tree $O is referenced only by graviton/orphan-tree)"
"$RESTIC" -r "$R" --no-cache prune
ls "$R" "$R/graviton"
"$RESTIC" -r "$R" --no-cache cat blob "$O" >/dev/null 2>&1 && echo "orphan tree still there" || echo "orphan tree deleted by stock prune"
"$RESTIC" -r "$R" --no-cache check --read-data
echo "-- raw commit JSON before and after 'restic tag'"
$BIN cat-snap "$R" "$M"
"$RESTIC" -r "$R" --no-cache tag --add touched-by-restic "$M"
N=$("$RESTIC" -r "$R" --no-cache snapshots --tag touched-by-restic --json | python3 -c "import json,sys; print(json.load(sys.stdin)[0]['id'])")
$BIN cat-snap "$R" "$N"

echo; echo "######## C. index memory, 1M blobs (about 2 minutes to generate)"
$BIN index-gen "$W/idx1m" 1000 1000 256
for m in ids full ids full; do $BIN index-mem "$W/idx1m" "$m"; done
