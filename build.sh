#!/bin/sh
# Build the native Rust tools (mesaviva-admin, mesaviva-sim) and copy them to ./bin
set -e
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(pwd)/target}"
cargo build --release
mkdir -p bin
# Replace (new inode), never overwrite in place: macOS kills binaries whose signature changed under it.
for b in mesaviva-admin mesaviva-sim; do
  cp "$CARGO_TARGET_DIR/release/$b" "bin/.$b.new" && mv -f "bin/.$b.new" "bin/$b"
done
