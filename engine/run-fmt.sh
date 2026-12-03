#!/bin/sh
# Build pdflatex.fmt with our engine into $1 (default /tmp/fmt).
set -eu
cd "$(dirname "$0")"
out="${1:-/tmp/fmt}"
rm -rf "$out" && mkdir -p "$out"
cargo build --quiet --release --bin texrun
./target/release/texrun pdftex "$out" pdftex.pool '*pdflatex.ini\n'
