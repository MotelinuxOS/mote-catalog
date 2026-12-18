#!/usr/bin/env bash
# Verify a locally built [mote] repository. Signed mode verifies package/database
# signatures with gpg; --unsigned is only for development/PR checks.
set -euo pipefail

usage() {
    echo "Usage: $0 REPO_DIR [--unsigned]"
}

REPO=""
UNSIGNED=0
for arg in "$@"; do
    case "$arg" in
        --unsigned) UNSIGNED=1 ;;
        -h|--help) usage; exit 0 ;;
        -*) echo "verify-repo: unknown option $arg" >&2; exit 2 ;;
        *) [ -z "$REPO" ] || { echo "verify-repo: multiple directories" >&2; exit 2; }; REPO=$arg ;;
    esac
done
[ -n "$REPO" ] || { usage >&2; exit 2; }
fail() { echo "verify-repo: FAIL: $*" >&2; exit 1; }

[ -f "$REPO/mote.db" ] || fail "missing $REPO/mote.db"
[ -f "$REPO/mote.files" ] || fail "missing $REPO/mote.files"
shopt -s nullglob
pkgs=("$REPO"/*.pkg.tar.zst)
[ "${#pkgs[@]}" -gt 0 ] || fail "no packages in $REPO"
command -v bsdtar >/dev/null || fail "bsdtar is required"

if [ "$UNSIGNED" -eq 0 ]; then
    command -v gpg >/dev/null || fail "gpg is required for signed verification"
    [ -f "$REPO/mote.db.sig" ] || fail "missing $REPO/mote.db.sig"
    gpg --batch --verify "$REPO/mote.db.sig" "$REPO/mote.db" >/dev/null 2>&1 || fail "mote.db signature verification failed"
fi

db="$REPO/mote.db"
for p in "${pkgs[@]}"; do
    if [ "$UNSIGNED" -eq 0 ]; then
        [ -f "${p}.sig" ] || fail "missing signature: ${p}.sig"
        gpg --batch --verify "${p}.sig" "$p" >/dev/null 2>&1 || fail "signature verification failed: $p"
    fi
    name=$(bsdtar -xOf "$p" .PKGINFO 2>/dev/null | sed -n 's/^pkgname = //p' | head -1)
    [ -n "$name" ] || fail "package metadata missing: $p"
    entries=$(bsdtar -tf "$db" 2>/dev/null || true)
    case "$entries" in
        *"${name}-"*) ;;
        *) fail "package $name is not indexed in mote.db" ;;
    esac
done

echo "OK: repository verified ($REPO, ${#pkgs[@]} packages, unsigned=$UNSIGNED)"
