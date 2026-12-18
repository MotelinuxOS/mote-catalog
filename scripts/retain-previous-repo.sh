#!/usr/bin/env bash
# Retain previously published package files on GitHub Pages across deployments.
# Old database indexes may still reference old package versions; keep them fetchable.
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

if ! curl -fsSL --retry 2 --max-time 90 "$URL/mote.db" -o "$tmp/mote.db"; then
    echo "retain-previous-repo: no previous repo at $URL; nothing to retain"
    exit 0
fi
if ! curl -fsSL --retry 2 --max-time 90 "$URL/mote.db.sig" -o "$tmp/mote.db.sig"; then
    warn "previous mote.db.sig unavailable; not retaining old packages"
    exit 0
fi

verify_gpg() {
    local sig=$1 file=$2
    if [ -n "$alt_home" ]; then
        GNUPGHOME="$alt_home" gpg --batch --verify "$sig" "$file" >/dev/null 2>&1
    else
        gpg --batch --verify "$sig" "$file" >/dev/null 2>&1
    fi
}

if ! verify_gpg "$tmp/mote.db.sig" "$tmp/mote.db"; then
    if curl -fsSL --retry 2 --max-time 60 "$URL/mote-keyring.asc" -o "$tmp/old-keyring.asc" 2>/dev/null; then
        alt_home="$tmp/alt-gnupg"
        mkdir -p -m 700 "$alt_home"
        if GNUPGHOME="$alt_home" gpg --batch --import "$tmp/old-keyring.asc" >/dev/null 2>&1 \
            && verify_gpg "$tmp/mote.db.sig" "$tmp/mote.db"; then
            :
        else
            warn "previous mote.db signature could not be verified; not retaining old packages"
            exit 0
        fi
    else
        warn "no keyring verifies previous mote.db; not retaining old packages"
        exit 0
    fi
fi

retained=0
while IFS= read -r entry; do
    case "$entry" in
        */desc) ;;
        *) continue ;;
    esac
    filename=$(bsdtar -xOf "$tmp/mote.db" "$entry" 2>/dev/null | awk '
        $0 == "%FILENAME%" { getline; gsub(/^[[:space:]]+|[[:space:]]+$/, "", $0); print; exit }
    ')
    case "$filename" in
        ""|*/*|..*|*.pkg.tar.zst) ;;
        *) continue ;;
    esac
    case "$filename" in
        *.pkg.tar.zst) ;;
        *) continue ;;
    esac
    dest="$OUT/x86_64/$filename"
    [ -f "$dest" ] && continue
    case "$filename" in
        *[!A-Za-z0-9@._+:-]*) warn "unsafe previous package filename ignored: $filename"; continue ;;
    esac
    if ! curl -fsSL --retry 2 --max-time 180 "$URL/$filename" -o "$tmp/old.pkg"; then
        warn "previous package unavailable: $filename"
        continue
    fi
    if ! curl -fsSL --retry 2 --max-time 60 "$URL/$filename.sig" -o "$tmp/old.pkg.sig"; then
        warn "previous package signature unavailable: $filename"
        continue
    fi
    if ! verify_gpg "$tmp/old.pkg.sig" "$tmp/old.pkg"; then
        warn "previous package signature invalid: $filename"
        continue
    fi
    cp -f "$tmp/old.pkg" "$dest"
    cp -f "$tmp/old.pkg.sig" "$dest.sig"
    retained=$((retained + 1))
done < <(bsdtar -tf "$tmp/mote.db")

echo "retain-previous-repo: retained $retained previous package(s)"
