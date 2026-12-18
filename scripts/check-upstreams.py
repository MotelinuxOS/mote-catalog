#!/usr/bin/env python3
"""Detect upstream releases for Mote catalog packages and open/update GitHub issues.

Only Mote-built (source = "mote") catalog apps are tracked. Upstream updates are
reported for human review; this script never downloads upstream binaries, writes
PKGBUILDs, or signs anything.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VALID = re.compile(r"^[a-z0-9][a-z0-9+._-]*$")


def read_toml(path: Path):
    with path.open("rb") as f:
        return tomllib.load(f)


def load_config(root: Path):
    upstream = read_toml(root / "upstream.toml").get("upstream", [])
    catalog = read_toml(root / "catalog.toml").get("apps", [])
    apps = {a["id"]: a for a in catalog}
    seen = set()
    for entry in upstream:
        ident = entry.get("id", "")
        repo = entry.get("repo", "")
        package = entry.get("package", "")
        if ident in seen or not VALID.fullmatch(ident):
            raise SystemExit(f"upstream.toml: invalid or duplicate id: {ident!r}")
        seen.add(ident)
        if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
            raise SystemExit(f"upstream.toml: invalid GitHub repo: {repo!r}")
        if not VALID.fullmatch(package):
            raise SystemExit(f"upstream.toml: invalid package name: {package!r}")
        app = apps.get(ident)
        if not app:
            raise SystemExit(f"upstream.toml: {ident} is not present in catalog.toml")
        if app.get("source") != "mote":
            raise SystemExit(f"upstream.toml: {ident} must have source = \"mote\"")
    return upstream


def parse_pkgver(path: Path) -> str:
    if not path.is_file():
        return ""
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        m = re.fullmatch(r"\s*pkgver\s*=\s*['\"]?([^'\"\s]+)['\"]?\s*", line)
        if m:
            return m.group(1)
    return ""


def normalize(tag: str, prefix: str) -> str:
    tag = tag.strip()
    if prefix and tag.startswith(prefix):
        tag = tag[len(prefix):]
    return tag


def version_key(value: str):
    parts = re.findall(r"\d+", value)
    return tuple(int(p) for p in parts) if parts else (0,)


def request_json(url: str, token: str | None):
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "mote-catalog-upstream-check",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, headers=headers)
    with urllib.request.urlopen(req, timeout=20) as resp:
        return json.load(resp)


def latest_release(repo: str, token: str | None):
    try:
        data = request_json(f"https://api.github.com/repos/{repo}/releases/latest", token)
        assets = [
            {"name": a.get("name", ""), "url": a.get("browser_download_url", "")}
            for a in data.get("assets", [])
        ]
        return {
            "tag": data.get("tag_name", ""),
            "published": data.get("published_at") or "",
            "url": data.get("html_url", ""),
            "assets": assets,
        }
    except urllib.error.HTTPError as exc:
        if exc.code != 404:
            raise
    data = request_json(f"https://api.github.com/repos/{repo}/tags?per_page=1", token)
    if not data:
        return None
    tag = data[0].get("name", "")
    return {"tag": tag, "published": "", "url": f"https://github.com/{repo}/releases/tag/{tag}", "assets": []}


def issue_body(entry: dict, latest: dict, current: str, tag_prefix: str) -> str:
    version = normalize(latest["tag"], tag_prefix)
    assets = "\n".join(f"- [{a['name']}]({a['url']})" for a in latest["assets"]) or "- (none)"
    state = f"当前 PKGBUILD 版本：`{current}`" if current else "当前尚未收录 PKGBUILD（待首次核实）"
    return f"""上游项目：https://github.com/{entry['repo']}
最新标签：`{latest['tag']}`（{latest.get('published') or '发布时间未知'}）
{state}

发布页：{latest.get('url', '')}

资产：
{assets}

后续步骤：
1. 核对上游标签、资产名称、许可证与源码分发义务。
2. 从发布页或校验文件确认 SHA256，不要使用未核实值。
3. 通过 `mote-packages/<package>/prepare.py` 生成/更新 PKGBUILD，并在隔离 Arch 环境执行 `makepkg --verifysource` 与干净构建、`namcap`。
4. 提交 PKGBUILD 并打标签后，由受保护的 release 环境完成签名并发布静态仓库。

自动化不会下载、安装或自动信任上游二进制。最新版本（规范化）：`{version}`。
"""


def sync_issue(slug: str, token: str, entry: dict, body: str, should_open: bool) -> str:
    title = f"[upstream] {entry['id']} 上游更新"
    issues_url = f"https://api.github.com/repos/{slug}/issues?state=open&per_page=100"
    data = request_json(issues_url, token)
    existing = next((i for i in data if i.get("title") == title), None)
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "mote-catalog-upstream-check",
        "Authorization": f"Bearer {token}",
        "Content-Type": "application/json",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    if existing:
        number = existing["number"]
        if should_open:
            if existing.get("body") != body:
                _send("PATCH", f"https://api.github.com/repos/{slug}/issues/{number}", headers, {"body": body})
                return f"updated issue #{number}"
            return f"issue #{number} already current"
        _send("PATCH", f"https://api.github.com/repos/{slug}/issues/{number}", headers, {"state": "closed"})
        return f"closed issue #{number}"
    if not should_open:
        return "up to date"
    data = _send("POST", f"https://api.github.com/repos/{slug}/issues", headers, {"title": title, "body": body})
    return f"opened issue #{data.get('number')}"


def _send(method: str, url: str, headers: dict, payload: dict):
    req = urllib.request.Request(url, data=json.dumps(payload).encode(), headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=20) as resp:
        return json.load(resp)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-config", action="store_true", help="validate upstream.toml and catalog ids only")
    parser.add_argument("--dry-run", action="store_true", help="query GitHub and print result without creating issues")
    args = parser.parse_args()

    entries = load_config(ROOT)
    if args.check_config:
        print(f"upstream config OK: {len(entries)} entries")
        return 0
    if not entries:
        print("upstream.toml has no entries")
        return 0

    token = os.environ.get("GITHUB_TOKEN") or None
    slug = os.environ.get("GITHUB_REPOSITORY", "")
    for entry in entries:
        latest = latest_release(entry["repo"], token)
        if not latest:
            print(f"{entry['id']}: no upstream releases or tags found")
            continue
        prefix = entry.get("tag_prefix", "")
        latest_version = normalize(latest["tag"], prefix)
        current = entry.get("version", "").strip()
        if not current:
            current = parse_pkgver(ROOT / "packages" / entry["package"] / "PKGBUILD")
        if current:
            should_open = version_key(latest_version) != version_key(current)
        else:
            should_open = True
        status = "update" if should_open else "up-to-date"
        print(f"{entry['id']}: current={current or 'pending'} latest={latest_version} ({status})")
        if args.dry_run:
            continue
        if not token or not slug or "/" not in slug:
            print("  (no GITHUB_TOKEN/GITHUB_REPOSITORY; issue sync skipped)", file=sys.stderr)
            continue
        body = issue_body(entry, latest, current, prefix)
        result = sync_issue(slug, token, entry, body, should_open)
        print(f"  issue: {result}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
