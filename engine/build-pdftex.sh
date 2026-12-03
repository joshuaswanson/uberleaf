#!/bin/sh
# Tangle pdftex.web with our change file and translate it to Rust.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
work="${TMPDIR:-/tmp}/uberleaf-pdftex"
mkdir -p "$work"
uv run --no-project "$root/engine/web2rs/sortch.py" "$root/vendor/pdftex/pdftex.web" "$root/engine/web/pdftex.ch"
cp "$root/vendor/pdftex/pdftex.web" "$work/"
(cd "$work" && tangle pdftex.web "$root/engine/web/pdftex.ch" > tangle.log 2>&1) || { grep -v "^\*" "$work/tangle.log"; exit 1; }
uv run --no-project "$root/engine/web2rs/pas2rs.py" "$work/pdftex.p" "$root/engine/src/pdftex.rs"
cp "$work/pdftex.pool" "$root/engine/pdftex.pool"
