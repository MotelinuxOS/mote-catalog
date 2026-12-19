---
name: motectl
description: Use Mote's `motectl` CLI to search the Mote Catalog, inspect package metadata, resolve install targets, preview read-only pacman transactions, and manage local PKGBUILD records. Use when a user asks about Mote software, catalog search/preview, local AUR/GitHub PKGBUILD review/build records, stable JSON output for scripts, or when an AI needs Mote-specific package metadata without editing files or calling pacman directly.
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
motectl local list|show|validate|path
motectl local review|record|diff|remove
motectl local build|install|fetch-aur|fetch-github|check-updates
motectl --help
motectl --version
```

The following design-doc commands are **not implemented yet**; do not claim they exist or emulate them with raw commands: `install`, `remove`, `update`, `history`, `doctor`, `status`, `drivers`, `performance`, `config`, `session`, `recover`.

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
