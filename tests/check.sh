#!/usr/bin/env bash
# Non-network repository checks used by CI and local development.
set -euo pipefail
cd "$(dirname "$0")/.."
fail() { echo "catalog-checks: FAIL: $*" >&2; exit 1; }

command -v cargo >/dev/null || fail "cargo not found"
[ -f MOTE-LICENSE.txt ] || fail "missing MOTE-LICENSE.txt"
[ -f packages/mote-software/MOTE-LICENSE.txt ] || fail "missing software package license"
[ -f packages/mote-motectl/MOTE-LICENSE.txt ] || fail "missing motectl package license"
cmp -s MOTE-LICENSE.txt packages/mote-motectl/MOTE-LICENSE.txt || fail "motectl license copy differs"
grep -Fxq "license=('MIT')" packages/mote-motectl/PKGBUILD || fail "motectl PKGBUILD license field missing"
[ -f packages/mote-motectl/PKGBUILD ] || fail "missing motectl PKGBUILD"
cmp -s MOTE-LICENSE.txt packages/mote-software/MOTE-LICENSE.txt || fail "Mote license copies differ"
grep -Fxq "license=('MIT')" packages/mote-software/PKGBUILD || fail "software PKGBUILD license field missing"
cargo test --locked
(cd software && cargo test --locked)

bash -n scripts/build-packages.sh scripts/verify-repo.sh scripts/stage-pages.sh \
    packages/mote-software/PKGBUILD tests/check.sh
python3 -m py_compile scripts/check-upstreams.py
python3 scripts/check-upstreams.py --check-config

# Catalog invariants beyond the Rust parser.
grep -q '"/usr/bin/pacman"' software/src/main.rs || fail "software store must call native pacman"
if grep -R -- '"-Sy' software/src >/dev/null 2>&1; then
    fail "software store must not refresh metadata with -Sy"
fi
if grep -REn '(^|[^[:alnum:]_])(yay|paru|pamac)([^[:alnum:]_]|$)' software/src >/dev/null 2>&1; then
    fail "software store must not invoke AUR helpers"
fi
python3 - <<'PY'
import pathlib, tomllib
root = pathlib.Path(".")
catalog = tomllib.loads((root / "catalog.toml").read_text())
apps = catalog["apps"]
ids = {a["id"] for a in apps}
assert len(ids) == len(apps), "duplicate catalog id"
for app in apps:
    assert app["source"] in {"core", "extra", "mote"}, app["id"]
    assert app["packages"], app["id"]
print(f"catalog OK: {len(apps)} apps")
PY

echo "OK: catalog checks"
