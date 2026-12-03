#!/bin/sh
# Knuth's trip test. Remaining differences must be limited to those tripman.tex
# permits: glue set values (5b), string counts (5f) and terminal echo of input.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
knuth="$root/vendor/knuth"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cp "$knuth/tex.web" "$work/"
(cd "$work" && tangle tex.web "$root/engine/web/trip.ch" >/dev/null)
uv run --no-project "$root/engine/web2rs/pas2rs.py" "$work/tex.p" "$root/engine/src/tex.rs" >/dev/null
cargo build --quiet --manifest-path "$root/engine/Cargo.toml" --bin texrun
texrun="$root/engine/target/debug/texrun"

cp "$knuth/trip.tex" "$work/"
pltotf "$knuth/trip.pl" "$work/trip.tfm" >/dev/null
"$texrun" tex "$work" "$work/tex.pool" '\n\input trip\n' >/dev/null
echo "== pass 1 (tripin.log)"
diff "$work/trip.log" "$knuth/tripin.log" || true
"$texrun" tex "$work" "$work/tex.pool" ' &trip  trip \n' >/dev/null
echo "== pass 2 (trip.log)"
diff "$work/trip.log" "$knuth/trip.log" || true
echo "== dvi (trip.typ)"
TEXFONTS="$work:" dvitype -output-level=2 -dpi=72.27 -page-start='*.*.*.*.*.*.*.*.*.*' "$work/trip.dvi" > "$work/trip.typ"
diff "$work/trip.typ" "$knuth/trip.typ" || true
