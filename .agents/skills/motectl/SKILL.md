---
name: motectl
description: Use Mote's `motectl` CLI to search the Mote Catalog, inspect package metadata, resolve install targets, preview read-only pacman transactions, delegate desktop config/session operations, run read-only doctor checks, and manage local PKGBUILD records. Use when a user asks about Mote software, catalog search/preview, local AUR/GitHub PKGBUILD review/build records, stable JSON output for scripts, or when an AI needs Mote-specific package metadata without editing files or calling pacman directly.
---

# motectl

`motectl` is the Mote Catalog command-line entry. It shares the Rust catalog, metadata, and preview planning with Mote Software; it never maintains a second package database or invokes AUR helpers.

## Current commands

```sh
motectl providers list
motectl search <关键词>
motectl info <应用 ID>
motectl plan <应用 ID>...
motectl preview <应用 ID>...
motectl config <mote-config 参数...>
motectl session <mote-session-control 参数...>
motectl recover [--dry-run] [--json]
motectl doctor [--json]
motectl drivers check [--root DIR] [--wireless-test]
motectl history [--limit N] [--json]
motectl install <应用 ID>... [--preview]
motectl remove <应用 ID|包名>... [--preview]
motectl update --preview
motectl status [--json]
motectl performance [--json]
motectl local list|show|validate|path
motectl local review|record|diff|remove
motectl local build|install|fetch-aur|fetch-github|check-updates
motectl --help
motectl --version
```

`config`, `session`, `recover` delegate to the existing `mote-config`/`mote-session-control` commands (no duplicated config logic); `--format=json-v1` invokes the owner with `--json` and wraps its output in the v1 envelope, mapping authorization/argument/backend failures and marking mutating failures `write_state=unknown`; `doctor` is a read-only check of pacman local DB readability, catalog size, and tool availability; `drivers check` delegates to read-only `mote-hw-diag` (`--wireless-test` needs explicit user consent and never contacts public sites); `history` reads `pacman.log` and shows the most recent events first. `install`/`remove` are preview-first: `--preview` uses read-only `pacman --print`; actual writes require an interactive terminal and invoke `pkexec`/native `pacman` without `--noconfirm`, and are refused in pipes/JSON/json-v1. `remove` never auto-removes orphan dependencies. `update --preview` only reads local `pacman -Qu` state and is not a full system upgrade; use `pacman -Syu` for upgrades. For delegated commands `--json` is forwarded to `mote-config`/`mote-session-control`; `drivers check` does not yet support `--json`/json-v1. `config`/`session`/`recover` json-v1 embeds the owner `--json` output as `data` or a JSON string when the owner returns plain text.

`status` is a read-only summary of the pacman local DB, catalog size, and tool availability. `performance` reads only `/proc/meminfo` and `/proc/loadavg`; it is explicitly not a performance-budget or regression result, and returns `partial` when `measure-session` is unavailable. No remaining design-doc CLI families are unimplemented. The CLI is packaged separately as `mote-motectl` (unique owner of `/usr/bin/motectl`); `mote-software` only ships the GUI. If `/usr/bin/motectl` is missing on an old install, it arrives through normal `pacman -Syu` meta upgrade rather than manual file copying.

## Output modes

- In an interactive TTY, catalog commands use the Mote Grid human layout automatically; no extra flag is needed.
- Pipes/redirects preserve the legacy raw text for existing commands. `--plain` explicitly selects legacy text. `--json` preserves the legacy JSON structures.
- `--format=json-v1` emits exactly one `motectl/v1` JSON object on stdout and uses v1 exit codes. It is mutually exclusive with `--json` and `--plain`.
- `--color=auto|never|always` and `--ascii` control presentation. `NO_COLOR`, `TERM=dumb`, and non-UTF-8 locales are respected. Structured output never contains ANSI styling.

### json-v1 envelope

```json
{"schema":"motectl/v1","command":"search","status":"ok","data":{"items":[]},"warnings":[],"error":null,"exit_code":0}
```

- `status`: `ok`, `partial`, `error`, `cancelled`.
- `warnings`: array of `{code,message}`.
- `error`: null or `{code,message,retryable,write_state}` with `write_state` in `none`/`changed`/`unknown`.
- Exit codes: `0` success/empty, `1` unclassified, `2` argument error, `3` not found, `4` partial result, `5` transaction busy, `6` authorization/interaction required, `7` backend failure, `8` plan changed, `130` interrupt.
- `plan --format=json-v1` returns only resolved specs (no preview); use `preview` for a transaction preview. `local` subcommands currently return `UNSUPPORTED` in json-v1; use legacy `--json`/plain for local until migrated.
- `info --format=json-v1` returns `partial`/exit 4 with `METADATA_UNAVAILABLE` when pacman metadata cannot be read, while still returning catalog fields.

## Safety and usage rules

- `plan`, `preview`, `info`, `search`, and `providers list` are read-only; they never refresh indexes, modify `pacman.conf`, or escalate privileges.
- `local build` requires explicit user confirmation plus `--reviewed` and an isolated bwrap/makepkg run; do not run it without the user's agreement.
- `local install` verifies the recorded artifact hash and uses `pkexec pacman -U` only after confirmation; never bypass signatures or use `--nodeps`/`--noconfirm` on a real system without user approval.
- `local remove` removes only a local manifest record, not an installed system package.
- Never call `yay`, `paru`, `flatpak`, or raw `pacman -S` from this skill as a substitute for a missing `motectl` command.
- Do not edit catalog/config/manifest files directly; use `motectl local` and show the user planned changes before writing.
