#!/usr/bin/env bash
# Retain previously published package files on GitHub Pages across deployments.
# Old database indexes may still reference old package versions; keep them fetchable.
# An accumulating x86_64/packages.txt manifest makes retention survive multiple releases
# even after a version drops out of the current mote.db.
set -euo pipefail

URL=${1:?usage: retain-previous-repo.sh LIVE_REPO_URL OUT_PAGES_DIR}
OUT=${2:?usage: retain-previous-repo.sh LIVE_REPO_URL OUT_PAGES_DIR}
URL=${URL%/}
fail() { echo "retain-previous-repo: FAIL: $*" >&2; exit 1; }
warn() { echo "retain-previous-repo: WARN: $*" >&2; }

command -v curl >/dev/null || fail "curl required"
command -v bsdtar >/dev/null || fail "bsdtar required"
command -v gpg >/dev/null || fail "gpg required"
[ -d "$OUT/x86_64" ] || fail "missing $OUT/x86_64"

tmp=$(mktemp -d)
alt_home=""
cleanup() {
    rm -rf -- "$tmp"
}
trap cleanup EXIT

verify_gpg() {
    local sig=$1 file=$2
    if [ -n "$alt_home" ]; then
        GNUPGHOME="$alt_home" gpg --batch --verify "$sig" "$file" >/dev/null 2>&1
    else
        gpg --batch --verify "$sig" "$file" >/dev/null 2>&1
    fi
}

# Prefer the accumulating manifest. Fall back to the previous current DB for the
# first release that introduces the manifest.
candidates="$tmp/candidates.txt"
: > "$candidates"
if curl -fsSL --retry 2 --max-time 60 "$URL/packages.txt" -o "$tmp/prev-packages.txt" 2>/dev/null; then
    while IFS= read -r line; do
        line=${line%$'\r'}
        [ -n "$line" ] && printf '%s\n' "$line" >> "$candidates"
    done < "$tmp/prev-packages.txt"
else
    db_ok=0
    if curl -fsSL --retry 2 --max-time 90 "$URL/mote.db" -o "$tmp/mote.db" 2>/dev/null; then
        if curl -fsSL --retry 2 --max-time 90 "$URL/mote.db.sig" -o "$tmp/mote.db.sig" 2>/dev/null; then
            if verify_gpg "$tmp/mote.db.sig" "$tmp/mote.db"; then
                db_ok=1
            elif curl -fsSL --retry 2 --max-time 60 "$URL/mote-keyring.asc" -o "$tmp/old-keyring.asc" 2>/dev/null; then
                alt_home="$tmp/alt-gnupg"
                mkdir -p -m 700 "$alt_home"
                if GNUPGHOME="$alt_home" gpg --batch --import "$tmp/old-keyring.asc" >/dev/null 2>&1 \
                    && verify_gpg "$tmp/mote.db.sig" "$tmp/mote.db"; then
                    db_ok=1
                else
                    warn "previous mote.db signature could not be verified; falling back to empty history"
                fi
            else
                warn "no keyring verifies previous mote.db; falling back to empty history"
            fi
        else
            warn "previous mote.db.sig unavailable; skipping previous DB history"
        fi
    else
        echo "retain-previous-repo: no previous repo at $URL; creating fresh history"
    fi
    if [ "$db_ok" -eq 1 ]; then
        while IFS= read -r entry; do
            case "$entry" in
                */desc) ;;
                *) continue ;;
            esac
            filename=$(bsdtar -xOf "$tmp/mote.db" "$entry" 2>/dev/null | awk '
                $0 == "%FILENAME%" { getline; gsub(/^[[:space:]]+|[[:space:]]+$/, "", $0); print; exit }
            ')
            [ -n "$filename" ] && printf '%s\n' "$filename" >> "$candidates"
        done < <(bsdtar -tf "$tmp/mote.db")
    fi
fi

while IFS= read -r filename; do
    [ -n "$filename" ] || continue
    case "$filename" in
        */*|..*|"") warn "unsafe previous package filename ignored: $filename"; continue ;;
        *.pkg.tar.zst) ;;
        *) continue ;;
    esac
    case "$filename" in
        *[!A-Za-z0-9@._+:-]*) warn "unsafe previous package filename ignored: $filename"; continue ;;
    esac
    dest="$OUT/x86_64/$filename"
    if [ -f "$dest" ] && [ -f "$dest.sig" ]; then
        continue
    fi
    curl -fsSL --retry 2 --max-time 240 "$URL/$filename" -o "$tmp/old.pkg" \
        || fail "previous package unavailable: $filename"
    curl -fsSL --retry 2 --max-time 60 "$URL/$filename.sig" -o "$tmp/old.pkg.sig" \
        || fail "previous package signature unavailable: $filename"
    verify_gpg "$tmp/old.pkg.sig" "$tmp/old.pkg" \
        || fail "previous package signature invalid: $filename"
    cp -f "$tmp/old.pkg" "$dest"
    cp -f "$tmp/old.pkg.sig" "$dest.sig"
    echo "retain-previous-repo: retained $filename"
done < <(sort -u "$candidates")

(
    cd "$OUT/x86_64"
    find . -maxdepth 1 -type f -name '*.pkg.tar.zst' -print | sed 's#^\./##' | sort
) > "$OUT/x86_64/packages.txt"
count=$(wc -l < "$OUT/x86_64/packages.txt" | tr -d ' ')
echo "retain-previous-repo: history manifest contains $count package(s)"
