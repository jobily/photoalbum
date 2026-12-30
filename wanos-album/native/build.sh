#!/usr/bin/env bash
# Compile sqlite3.c and wa_native.c into object files for the active Rust target.
# Usage: CC="zig cc" TARGET=armv7-unknown-linux-musleabihf ./native/build.sh <out_dir>
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
OUT="${1:-$ROOT}"
CC_BIN="${CC:-cc}"
TARGET="${TARGET:-}"
mkdir -p "$OUT"
if [ -n "$TARGET" ]; then
  case "$TARGET" in
    armv7-unknown-linux-musleabihf) ZT=armv7-linux-musleabihf ;;
    aarch64-unknown-linux-musl) ZT=aarch64-linux-musl ;;
    *) ZT="$TARGET" ;;
  esac
  # shellcheck disable=SC2086
  $CC_BIN -target "$ZT" -O2 -DSQLITE_THREADSAFE=1 -c "$ROOT/sqlite3.c" -o "$OUT/sqlite3.o"
  # shellcheck disable=SC2086
  $CC_BIN -target "$ZT" -O2 -c "$ROOT/wa_native.c" -o "$OUT/wa_native.o"
else
  # shellcheck disable=SC2086
  $CC_BIN -O2 -DSQLITE_THREADSAFE=1 -c "$ROOT/sqlite3.c" -o "$OUT/sqlite3.o"
  # shellcheck disable=SC2086
  $CC_BIN -O2 -c "$ROOT/wa_native.c" -o "$OUT/wa_native.o"
fi
ls -lh "$OUT/sqlite3.o" "$OUT/wa_native.o"
