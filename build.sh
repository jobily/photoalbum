#!/bin/sh
# Zero-dependency build: rustc only, no Cargo.toml / crates.io needed.
set -e
RUSTC=${RUSTC:-rustc}
SRC=src/main.rs
OUT=${OUT:-photoalbum}

"$RUSTC" --edition 2021 -O -C strip=symbols "$SRC" -o "$OUT"

# Optional cross-compilation (requires rustup targets installed):
# RUSTUP_DIST_SERVER=https://rsproxy.cn rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf
# "$RUSTC" --edition 2021 -O -C strip=symbols --target aarch64-unknown-linux-musl \
#   -C linker=rust-lld -C link-self-contained=yes "$SRC" -o "${OUT}_aarch64"
# "$RUSTC" --edition 2021 -O -C strip=symbols --target armv7-unknown-linux-musleabihf \
#   -C linker=rust-lld -C link-self-contained=yes "$SRC" -o "${OUT}_armv7"

# Run unit tests:
# "$RUSTC" --edition 2021 --test "$SRC" -o photoalbum_tests && ./photoalbum_tests
