#!/bin/sh
# Membuat folder uji performa: 10.000 dan 50.000 file kosong.
# Pemakaian: scripts/make-perf-folders.sh [folder-tujuan]   (default: /tmp/digidaw-finder-perf)
set -eu
ROOT="${1:-/tmp/digidaw-finder-perf}"
mkdir -p "$ROOT/10k" "$ROOT/50k"
i=0; while [ $i -lt 10000 ]; do : > "$ROOT/10k/file-$i.txt"; i=$((i+1)); done
i=0; while [ $i -lt 50000 ]; do : > "$ROOT/50k/file-$i.txt"; i=$((i+1)); done
echo "Siap: $ROOT/10k (10.000 file), $ROOT/50k (50.000 file)"
