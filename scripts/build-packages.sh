#!/usr/bin/env bash
# Build Mote's own packages into a local pacman repository.
# The resulting repository contains only Mote-built packages; Arch official packages
# are never copied, mirrored or rebuilt here.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
REPO_DIR=${REPO_DIR:-"$ROOT/dist/repo/x86_64"}
SIGN_KEY=${MOTE_SIGN_KEY:-}

command -v makepkg >/dev/null || { echo "build-packages: makepkg not found; run in Arch Linux" >&2; exit 1; }
command -v repo-add >/dev/null || { echo "build-packages: repo-add not found; install pacman tools" >&2; exit 1; }

if [ "$(id -u)" -eq 0 ]; then
    builder=${SUDO_USER:-}
    if [ -z "$builder" ] || [ "$builder" = root ] || ! id "$builder" >/dev/null 2>&1; then
        builder=motebuild
        id "$builder" >/dev/null 2>&1 || useradd -m -s /bin/bash "$builder"
    fi
    command -v runuser >/dev/null || { echo "build-packages: runuser (util-linux) is required when run as root" >&2; exit 1; }
    mkdir -p "$REPO_DIR" "$ROOT/dist"
    chown -R "$builder" "$REPO_DIR" "$ROOT/dist"
    builder_home=$(getent passwd "$builder" | cut -d: -f6 || true)
    [ -n "$builder_home" ] && [ -d "$builder_home" ] || builder_home=/tmp
    exec runuser -u "$builder" -- env \
        HOME="$builder_home" USER="$builder" LOGNAME="$builder" \
        REPO_DIR="$REPO_DIR" MOTE_SIGN_KEY="$SIGN_KEY" \
        "$ROOT/scripts/build-packages.sh" "$@"
fi

mkdir -p "$REPO_DIR"
rm -f "$REPO_DIR"/mote.db* "$REPO_DIR"/mote.files* 2>/dev/null || true

for pkgdir in "$ROOT"/packages/*/; do
    [ -f "$pkgdir/PKGBUILD" ] || continue
    pkgname=$(basename "$pkgdir")
    echo "==> building $pkgname"
    work=$(mktemp -d)
    cp "$pkgdir/PKGBUILD" "$work/PKGBUILD"
    case "$pkgname" in
        mote-software)
            mkdir -p "$work/catalog/software"
            cp "$pkgdir/MOTE-LICENSE.txt" "$work/catalog/"
            cp -a "$ROOT/Cargo.toml" "$ROOT/Cargo.lock" "$ROOT/catalog.toml" "$ROOT/src" "$work/catalog/"
            cp -a "$ROOT/software/Cargo.toml" "$ROOT/software/Cargo.lock" \
                "$ROOT/software/src" "$ROOT/software/assets" \
                "$ROOT/software/mote-software.desktop" "$work/catalog/software/"
            ;;
        mote-motectl)
            mkdir -p "$work/catalog"
            cp "$pkgdir/MOTE-LICENSE.txt" "$work/catalog/"
            cp -a "$ROOT/Cargo.toml" "$ROOT/Cargo.lock" "$ROOT/catalog.toml" "$ROOT/src" "$work/catalog/"
            ;;
        *)
            cp -a "$pkgdir/." "$work/"
            ;;
    esac
    sign_args=()
    if [ -n "$SIGN_KEY" ]; then
        sign_args=(--sign --key "$SIGN_KEY")
    fi
    (
        cd "$work"
        PKGDEST="$REPO_DIR" makepkg --cleanbuild --nodeps -f "${sign_args[@]}"
    )
    rm -rf -- "$work"
done

ls -1 "$REPO_DIR"/*.pkg.tar.zst >/dev/null 2>&1 || { echo "build-packages: no packages built" >&2; exit 1; }

if [ -n "$SIGN_KEY" ]; then
    repo-add --sign --key "$SIGN_KEY" "$REPO_DIR/mote.db.tar.zst" "$REPO_DIR"/*.pkg.tar.zst
else
    echo "WARNING: MOTE_SIGN_KEY not set; building an UNSIGNED development repository." >&2
    repo-add "$REPO_DIR/mote.db.tar.zst" "$REPO_DIR"/*.pkg.tar.zst
fi

echo "==> repository ready: $REPO_DIR"
ls -1 "$REPO_DIR" | sed 's/^/  /'
