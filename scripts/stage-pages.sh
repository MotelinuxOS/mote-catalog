#!/usr/bin/env bash
# Stage the repository for GitHub Pages. Symlinks in the local pacman repository
# are dereferenced because upload-pages-artifact rejects symbolic/hard links.
set -euo pipefail

REPO=${1:?usage: stage-pages.sh REPO_DIR OUT_DIR}
OUT=${2:?usage: stage-pages.sh REPO_DIR OUT_DIR}
fail() { echo "stage-pages: FAIL: $*" >&2; exit 1; }

[ -f "$REPO/mote.db" ] || fail "missing $REPO/mote.db"
rm -rf -- "$OUT"
mkdir -p "$OUT/x86_64"

shopt -s nullglob
files=(
    "$REPO"/mote.db
    "$REPO"/mote.files
    "$REPO"/mote.db.sig
    "$REPO"/mote.files.sig
    "$REPO"/*.pkg.tar.zst
    "$REPO"/*.pkg.tar.zst.sig
)
copied=0
for f in "${files[@]}"; do
    [ -e "$f" ] || continue
    cp -L "$f" "$OUT/x86_64/"
    copied=$((copied + 1))
done
[ "$copied" -gt 0 ] || fail "nothing copied"
links=$(find "$OUT" -type l -print)
[ -z "$links" ] || fail "staged output contains symbolic links: $links"

cat > "$OUT/index.html" <<'HTML'
<!doctype html>
<meta charset="utf-8">
<title>Mote static package repository</title>
<h1>Mote static package repository</h1>
<p>This directory contains signed Mote-built packages only. Arch official packages come from Arch mirrors.</p>
<p>pacman server path: <code>/x86_64</code></p>
HTML

echo "OK: staged GitHub Pages repository in $OUT"
