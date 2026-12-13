#!/bin/sh
set -eu

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$ROOT_DIR"

echo "==> Building RaRust Linux release binaries..."
cargo build --release -p rarust-cli -p rarust-sfx -p rarust-gui

echo "==> Running Linux workspace unit & integration tests..."
cargo test -p rarust-rar5 -p rarust-core -p rarust-cli

echo "==> Packaging Linux tarball and .deb into dist/..."
python3 packaging/linux/package_linux.py \
    --bin-dir target/release \
    --dist-dir dist \
    --version 1.0.0 \
    --arch amd64

echo "==> Linux release artifacts:"
ls -lh dist/RaRust-linux-x86_64.tar.gz dist/RaRust-linux-x86_64.deb dist/rarust-cli-linux-x86_64
