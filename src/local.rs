//! Optional local build manifest (`$XDG_CONFIG_HOME/mote/local-packages.toml`).
//!
//! This is deliberately separate from `catalog.toml`: trusted catalog sources
//! remain `core` / `extra` / `mote`. Local build entries are user-level
//! metadata for reviewed PKGBUILD / GitHub release / AUR flows and are never
//! installed by the catalog or installer.

use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
};

unsafe extern "C" {
    fn geteuid() -> u32;
}

fn is_root() -> bool {
    unsafe { geteuid() == 0 }
}

pub const SOURCES: [&str; 3] = ["aur", "github", "local"];
pub const STATUSES: [&str; 5] = ["review", "built", "installed", "update", "rebuild"];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LocalPackage {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub source: String,
    #[serde(default)]
    pub upstream: String,
    #[serde(default)]
    pub pkgbase: String,
    #[serde(default)]
    pub pkgbuild_sha256: String,
    #[serde(default)]
    pub artifact_sha256: String,
    #[serde(default)]
    pub installed_version: String,
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub checked_at: String,
}

fn default_status() -> String {
    "review".into()
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LocalManifest {
    pub version: u32,
    #[serde(default)]
    pub packages: Vec<LocalPackage>,
}

impl Default for LocalManifest {
    fn default() -> Self {
        Self {
            version: 1,
            packages: Vec::new(),
        }
    }
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-+._".contains(&c))
}

fn valid_upstream(value: &str) -> bool {
    let Some((owner, repo)) = value.split_once('/') else {
        return false;
    };
    if owner.is_empty() || repo.is_empty() || repo.contains('/') {
        return false;
    }
    [owner, repo].iter().all(|part| {
        part.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
    })
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn validate_package(pkg: &LocalPackage) -> Result<(), String> {
    if !valid_name(&pkg.id) {
        return Err(format!("本地条目 id 无效：{:?}", pkg.id));
    }
    if pkg.name.trim().is_empty() || pkg.name.chars().any(char::is_control) {
        return Err(format!("本地条目 {} 的 name 无效", pkg.id));
    }
    if !SOURCES.contains(&pkg.source.as_str()) {
        return Err(format!(
            "本地条目 {} 的 source 必须是 {}，当前为 {:?}",
            pkg.id,
            SOURCES.join("/"),
            pkg.source
        ));
    }
    if !pkg.upstream.is_empty() && !valid_upstream(&pkg.upstream) {
        return Err(format!(
            "本地条目 {} 的 upstream 必须是 owner/repo 形式",
            pkg.id
        ));
    }
    if pkg.source == "github" && pkg.upstream.is_empty() {
        return Err(format!(
            "本地条目 {} 的 source=github 需要 upstream=owner/repo",
            pkg.id
        ));
    }
    if pkg.source == "aur" && pkg.pkgbase.is_empty() {
        return Err(format!("本地条目 {} 的 source=aur 需要 pkgbase", pkg.id));
    }
    if !pkg.pkgbase.is_empty() && !valid_name(&pkg.pkgbase) {
        return Err(format!("本地条目 {} 的 pkgbase 无效", pkg.id));
    }
    for (field, value) in [
        ("pkgbuild_sha256", &pkg.pkgbuild_sha256),
        ("artifact_sha256", &pkg.artifact_sha256),
    ] {
        if !value.is_empty() && !valid_sha256(value) {
            return Err(format!(
                "本地条目 {} 的 {field} 必须是 64 位十六进制 SHA-256",
                pkg.id
            ));
        }
    }
    if !STATUSES.contains(&pkg.status.as_str()) {
        return Err(format!(
            "本地条目 {} 的 status 必须是 {}，当前为 {:?}",
            pkg.id,
            STATUSES.join("/"),
            pkg.status
        ));
    }
    if pkg.checked_at.chars().any(char::is_control) {
        return Err(format!("本地条目 {} 的 checked_at 无效", pkg.id));
    }
    Ok(())
}

fn validate_manifest(manifest: &LocalManifest) -> Result<(), String> {
    if manifest.version != 1 {
        return Err(format!(
            "不支持的本地清单版本：{}（当前只支持 1）",
            manifest.version
        ));
    }
    let mut ids = HashSet::new();
    for pkg in &manifest.packages {
        validate_package(pkg)?;
        if !ids.insert(pkg.id.as_str()) {
            return Err(format!("本地清单包含重复 id：{}", pkg.id));
        }
    }
    Ok(())
}

impl LocalManifest {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let manifest: Self = toml::from_str(raw).map_err(|e| e.to_string())?;
        validate_manifest(&manifest)?;
        Ok(manifest)
    }

    pub fn find(&self, id: &str) -> Option<&LocalPackage> {
        self.packages.iter().find(|pkg| pkg.id == id)
    }

    pub fn upsert(&mut self, package: LocalPackage) {
        if let Some(existing) = self.packages.iter_mut().find(|p| p.id == package.id) {
            *existing = package;
        } else {
            self.packages.push(package);
        }
    }

    pub fn remove(&mut self, id: &str) -> Option<LocalPackage> {
        let index = self.packages.iter().position(|p| p.id == id)?;
        Some(self.packages.remove(index))
    }

    pub fn to_text(&self) -> Result<String, String> {
        validate_manifest(self)?;
        toml::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let path = manifest_path()?;
        write_atomic(&path, &self.to_text()?)?;
        Ok(path)
    }
}

pub fn manifest_path() -> Result<PathBuf, String> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".config"))
        })
        .map(|p| p.join("mote/local-packages.toml"))
        .ok_or_else(|| "XDG_CONFIG_HOME/HOME is not set to an absolute path".into())
}

pub fn load() -> Result<LocalManifest, String> {
    let path = manifest_path()?;
    match fs::read_to_string(&path) {
        Ok(text) => LocalManifest::parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LocalManifest::default()),
        Err(e) => Err(format!("无法读取 {}：{e}", path.display())),
    }
}

pub fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("无效路径：{}", path.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
    if let Ok(previous) = fs::read_to_string(path) {
        if previous == content {
            return Ok(());
        }
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        fs::write(PathBuf::from(&backup), previous).map_err(|e| format!("无法写入备份：{e}"))?;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("无效路径：{}", path.display()))?;
    let temp = parent.join(format!(".{name}.tmp.{}", process::id()));
    let _ = fs::remove_file(&temp);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|e| format!("无法打开临时文件：{e}"))?;
    let result = (|| -> io::Result<()> {
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        fs::rename(&temp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&temp);
        return Err(format!("无法写入 {}：{e}", path.display()));
    }
    Ok(())
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(value);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

pub(crate) fn strip_comment(line: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            out.push(ch);
            escaped = true;
            continue;
        }
        match quote {
            Some(q) if ch == q => {
                quote = None;
                out.push(ch);
            }
            Some(_) => out.push(ch),
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                out.push(ch);
            }
            None if ch == '#' => break,
            None => out.push(ch),
        }
    }
    out
}

fn paren_balance(text: &str) -> i32 {
    let mut balance = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch == '(' => balance += 1,
            None if ch == ')' => balance -= 1,
            None => {}
        }
    }
    balance
}

fn shell_words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut has_word = false;
    for ch in value.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_word = true;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }
        match quote {
            Some(q) if ch == q => {
                quote = None;
                has_word = true;
            }
            Some(_) => {
                current.push(ch);
                has_word = true;
            }
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                has_word = true;
            }
            None if ch.is_whitespace() => {
                if has_word {
                    words.push(std::mem::take(&mut current));
                    has_word = false;
                }
            }
            None => {
                current.push(ch);
                has_word = true;
            }
        }
    }
    if has_word {
        words.push(current);
    }
    words
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PkgbuildInfo {
    pub file: String,
    pub sha256: String,
    pub pkgbase: String,
    pub pkgver: String,
    pub pkgrel: String,
    pub depends: Vec<String>,
    pub makedepends: Vec<String>,
    pub licenses: Vec<String>,
    pub sources: Vec<String>,
    pub risk: crate::risk::RiskAssessment,
}

pub fn resolve_pkgbuild(path: &Path) -> Result<PathBuf, String> {
    let candidate = if path.is_dir() {
        path.join("PKGBUILD")
    } else {
        path.to_path_buf()
    };
    let meta = fs::symlink_metadata(&candidate)
        .map_err(|e| format!("无法读取 PKGBUILD {}：{e}", candidate.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("PKGBUILD 不能是符号链接：{}", candidate.display()));
    }
    if !meta.is_file() {
        return Err(format!("不是普通文件：{}", candidate.display()));
    }
    Ok(candidate)
}

pub fn review_pkgbuild(path: &Path) -> Result<PkgbuildInfo, String> {
    let file = resolve_pkgbuild(path)?;
    let bytes = fs::read(&file).map_err(|e| format!("无法读取 {}：{e}", file.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut values: HashMap<String, Vec<String>> = HashMap::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut index = 0usize;
    while index < lines.len() {
        let cleaned = strip_comment(lines[index]);
        let trimmed = cleaned.trim();
        index += 1;
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((name_part, value_part)) = trimmed.split_once('=') else {
            continue;
        };
        let name = name_part.trim();
        if !matches!(
            name,
            "pkgbase"
                | "pkgname"
                | "pkgver"
                | "pkgrel"
                | "depends"
                | "makedepends"
                | "license"
                | "source"
        ) {
            continue;
        }
        let mut value = value_part.trim().to_string();
        let mut balance = paren_balance(&value);
        while balance > 0 && index < lines.len() {
            let next = strip_comment(lines[index]);
            value.push(' ');
            value.push_str(next.trim());
            balance += paren_balance(&next);
            index += 1;
        }
        let value = value.trim();
        let words = if value.starts_with('(') && value.ends_with(')') {
            shell_words(&value[1..value.len() - 1])
        } else {
            shell_words(value)
        };
        if !words.is_empty() {
            values.insert(name.to_string(), words);
        }
    }
    let first = |key: &str| {
        values
            .get(key)
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default()
    };
    let pkgbase = {
        let base = first("pkgbase");
        if base.is_empty() {
            first("pkgname")
        } else {
            base
        }
    };
    if pkgbase.is_empty() {
        return Err("PKGBUILD 缺少 pkgbase/pkgname".into());
    }
    let pkgver = first("pkgver");
    let pkgrel = first("pkgrel");
    let depends = values.remove("depends").unwrap_or_default();
    let makedepends = values.remove("makedepends").unwrap_or_default();
    let licenses = values.remove("license").unwrap_or_default();
    let sources = values.remove("source").unwrap_or_default();
    let risk = crate::risk::assess_pkgbuild(&text, &sources);
    Ok(PkgbuildInfo {
        file: file.display().to_string(),
        sha256: sha256_hex(&bytes),
        pkgbase,
        pkgver,
        pkgrel,
        depends,
        makedepends,
        licenses,
        sources,
        risk,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildArtifact {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildResult {
    pub id: String,
    pub work_dir: String,
    pub command: Vec<String>,
    pub dry_run: bool,
    pub artifacts: Vec<BuildArtifact>,
}

fn cache_home() -> Result<PathBuf, String> {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".cache"))
        })
        .ok_or_else(|| "XDG_CACHE_HOME/HOME is not set to an absolute path".into())
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("无法创建 {}：{e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("无法读取 {}：{e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!("不支持符号链接：{}", from.display()));
        }
        if meta.is_dir() {
            copy_tree(&from, &to)?;
        } else if meta.is_file() {
            fs::copy(&from, &to).map_err(|e| format!("无法复制 {}：{e}", from.display()))?;
        }
    }
    Ok(())
}

fn sh_quote(value: &str) -> String {
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-+:=@%,".contains(&b))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn ensure_executable(path: &Path) -> Result<PathBuf, String> {
    let meta = fs::metadata(path).map_err(|e| format!("无法访问 {}：{e}", path.display()))?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(format!("不可执行：{}", path.display()));
    }
    Ok(path.to_path_buf())
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?).find_map(|dir| {
        let candidate = dir.join(name);
        candidate
            .metadata()
            .ok()
            .filter(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .map(|_| candidate)
    })
}

fn review_snapshot_path(id: &str) -> Result<PathBuf, String> {
    if !valid_name(id) {
        return Err(format!("本地条目 id 无效：{id:?}"));
    }
    let manifest = manifest_path()?;
    let base = manifest
        .parent()
        .ok_or_else(|| "无法定位本地清单目录".to_string())?;
    Ok(base.join("local-review").join(id).join("PKGBUILD"))
}

pub fn review_snapshot(id: &str) -> Result<Option<(PathBuf, PkgbuildInfo)>, String> {
    let path = review_snapshot_path(id)?;
    match fs::metadata(&path) {
        Ok(_) => {
            let info = review_pkgbuild(&path)?;
            Ok(Some((path, info)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("无法读取审阅快照：{e}")),
    }
}

pub fn save_review_snapshot(id: &str, pkgbuild: &Path) -> Result<PathBuf, String> {
    let source = resolve_pkgbuild(pkgbuild)?;
    let bytes = fs::read(&source).map_err(|e| format!("无法读取 {}：{e}", source.display()))?;
    let path = review_snapshot_path(id)?;
    write_atomic(&path, &String::from_utf8_lossy(&bytes))?;
    Ok(path)
}

pub fn remove_review_snapshot(id: &str) -> Result<(), String> {
    let path = review_snapshot_path(id)?;
    if let Some(dir) = path.parent() {
        if dir.exists() {
            fs::remove_dir_all(dir).map_err(|e| format!("无法删除审阅快照：{e}"))?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewDiff {
    pub id: String,
    pub identical: bool,
    pub reviewed_sha256: String,
    pub current_sha256: String,
    pub diff: String,
}

pub fn diff_reviewed(id: &str, current: &Path) -> Result<ReviewDiff, String> {
    let snapshot = review_snapshot_path(id)?;
    if !snapshot.is_file() {
        return Err(format!("尚无已审阅快照：{id}"));
    }
    let current_file = resolve_pkgbuild(current)?;
    let reviewed_bytes = fs::read(&snapshot).map_err(|e| format!("无法读取审阅快照：{e}"))?;
    let current_bytes =
        fs::read(&current_file).map_err(|e| format!("无法读取 {}：{e}", current_file.display()))?;
    let reviewed_sha256 = sha256_hex(&reviewed_bytes);
    let current_sha256 = sha256_hex(&current_bytes);
    let identical = reviewed_bytes == current_bytes;
    let diff = if identical {
        String::new()
    } else {
        let output = Command::new("diff")
            .args([
                "-u",
                "--label",
                "reviewed",
                "--label",
                "current",
                &snapshot.display().to_string(),
                &current_file.display().to_string(),
            ])
            .output()
            .map_err(|e| format!("无法运行 diff：{e}"))?;
        if !matches!(output.status.code(), Some(0 | 1)) {
            return Err(format!(
                "diff 失败：{}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    Ok(ReviewDiff {
        id: id.to_string(),
        identical,
        reviewed_sha256,
        current_sha256,
        diff,
    })
}

/// Build a reviewed local PKGBUILD with makepkg inside a bubblewrap sandbox
/// in a fresh work directory. Requires bwrap for filesystem isolation, never
/// runs as root, never installs anything and never touches pacman.
pub fn build_pkgbuild(
    path: &Path,
    id: &str,
    reviewed: bool,
    dry_run: bool,
    offline: bool,
) -> Result<BuildResult, String> {
    if !valid_name(id) {
        return Err(format!("本地条目 id 无效：{id:?}"));
    }
    let info = review_pkgbuild(path)?;
    let file = resolve_pkgbuild(path)?;
    let dir = file
        .parent()
        .ok_or_else(|| format!("无效 PKGBUILD 路径：{}", file.display()))?;
    let makepkg = env::var_os("MOTE_MAKEPKG_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("makepkg"));
    let makepkg_path = if makepkg.is_absolute() {
        ensure_executable(&makepkg)?
    } else {
        find_in_path(&makepkg.to_string_lossy())
            .ok_or_else(|| "未找到 makepkg（请先安装 base-devel 或检查 PATH）".to_string())?
    };
    let bwrap = env::var_os("MOTE_BWRAP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("bwrap"));
    let bwrap_path = if bwrap.is_absolute() {
        ensure_executable(&bwrap)?
    } else {
        find_in_path(&bwrap.to_string_lossy()).ok_or_else(|| {
            "未找到 bwrap（请安装 bubblewrap；本地构建必须使用文件系统隔离）".to_string()
        })?
    };
    if !dry_run && !reviewed {
        return Err("本地构建前必须先审阅 PKGBUILD，并显式传入 --reviewed".into());
    }
    if !dry_run && is_root() {
        return Err("禁止以 root 身份执行本地构建；请使用普通用户".into());
    }
    let cache = cache_home()?;
    let work_dir = cache
        .join("mote/build")
        .join(format!("{id}-{}", &info.sha256[..12]));
    let src_dir = work_dir.join("src");
    let home_dir = work_dir.join("home");
    let pkgdest = work_dir.join("pkgs");
    let srcdest = work_dir.join("sources");
    let builddir = work_dir.join("build");
    let logdest = work_dir.join("logs");
    let tmpdir = work_dir.join("tmp");
    let mut command = vec![
        sh_quote(&bwrap_path.display().to_string()),
        "--die-with-parent".into(),
        "--ro-bind".into(),
        "/".into(),
        "/".into(),
        "--dev".into(),
        "/dev".into(),
        "--proc".into(),
        "/proc".into(),
        "--tmpfs".into(),
        "/tmp".into(),
        "--bind".into(),
        sh_quote(&work_dir.display().to_string()),
        sh_quote(&work_dir.display().to_string()),
        "--chdir".into(),
        sh_quote(&src_dir.display().to_string()),
    ];
    if offline {
        command.push("--unshare-net".into());
    }
    command.push("--".into());
    command.push(sh_quote(&makepkg_path.display().to_string()));
    command.extend([
        "--cleanbuild".into(),
        "--force".into(),
        "--noconfirm".into(),
    ]);
    if !dry_run {
        if work_dir.exists() {
            fs::remove_dir_all(&work_dir).map_err(|e| format!("无法清理旧工作目录：{e}"))?;
        }
        copy_tree(dir, &src_dir)?;
        for dir in [&home_dir, &pkgdest, &srcdest, &builddir, &logdest, &tmpdir] {
            fs::create_dir_all(dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
        }
        let work = work_dir.display().to_string();
        let src = src_dir.display().to_string();
        let makepkg_s = makepkg_path.display().to_string();
        let mut args = vec![
            "--die-with-parent",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
            "--bind",
            work.as_str(),
            work.as_str(),
            "--chdir",
            src.as_str(),
        ];
        if offline {
            args.push("--unshare-net");
        }
        args.push("--");
        args.push(makepkg_s.as_str());
        args.extend(["--cleanbuild", "--force", "--noconfirm"]);
        let source_dir = srcdest.display().to_string();
        let build_dir = builddir.display().to_string();
        let pkg_dir = pkgdest.display().to_string();
        let log_dir = logdest.display().to_string();
        let tmp_dir = tmpdir.display().to_string();
        let home = home_dir.display().to_string();
        let cargo_home = home_dir.join(".cargo").display().to_string();
        let user = env::var("USER").unwrap_or_else(|_| "user".into());
        let path_env = env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
        let output = Command::new(&bwrap_path)
            .args(args)
            .current_dir(&src_dir)
            .env_clear()
            .env("PATH", path_env)
            .env("USER", &user)
            .env("LOGNAME", &user)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home_dir.join(".config"))
            .env("XDG_CACHE_HOME", home_dir.join(".cache"))
            .env("CARGO_HOME", cargo_home)
            .env("PKGDEST", &pkg_dir)
            .env("SRCDEST", &source_dir)
            .env("BUILDDIR", &build_dir)
            .env("SRCPKGDEST", &log_dir)
            .env("LOGDEST", &log_dir)
            .env("TMPDIR", &tmp_dir)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("无法启动 bwrap/makepkg：{e}"))?;
        if !output.status.success() {
            let mut text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stderr),
                String::from_utf8_lossy(&output.stdout)
            );
            let mut tail: String = text.trim().chars().rev().take(600).collect();
            tail = tail.chars().rev().collect();
            text.clear();
            return Err(format!("隔离构建失败：{tail}"));
        }
    }
    let mut artifacts = Vec::new();
    if !dry_run && pkgdest.is_dir() {
        let mut paths = fs::read_dir(&pkgdest)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains(".pkg.tar."))
            })
            .collect::<Vec<_>>();
        paths.sort();
        for path in paths {
            let bytes =
                fs::read(&path).map_err(|e| format!("无法读取构建产物 {}：{e}", path.display()))?;
            artifacts.push(BuildArtifact {
                path: path.display().to_string(),
                sha256: sha256_hex(&bytes),
                size: bytes.len() as u64,
            });
        }
        if artifacts.is_empty() {
            return Err("makepkg 未产出软件包".into());
        }
    }
    Ok(BuildResult {
        id: id.to_string(),
        work_dir: work_dir.display().to_string(),
        command,
        dry_run,
        artifacts,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallPreview {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalInstallResult {
    pub id: String,
    pub dry_run: bool,
    pub installed: bool,
    pub artifacts: Vec<BuildArtifact>,
    pub preview: Vec<InstallPreview>,
    pub command: Vec<String>,
}

fn read_pacman_output(args: &[String]) -> Result<String, String> {
    let pacman = env::var_os("MOTE_PACMAN_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/bin/pacman"));
    let output = Command::new(pacman)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("无法运行 pacman：{e}"))?;
    if !output.status.success() {
        return Err(format!(
            "pacman 预检失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_u_print(text: &str) -> Result<Vec<InstallPreview>, String> {
    let mut result = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 2 || fields[0].is_empty() || fields[1].is_empty() {
            return Err(format!("无法解析 pacman -U 预览输出：{line}"));
        }
        result.push(InstallPreview {
            name: fields[0].to_string(),
            version: fields[1].to_string(),
        });
    }
    if result.is_empty() {
        return Err("pacman -U 预览未返回任何目标".into());
    }
    Ok(result)
}

/// Install a previously built local artifact after verifying its recorded SHA-256.
/// Never overwrites packages that exist in official/[mote] repositories.
pub fn install_local(id: &str, dry_run: bool) -> Result<LocalInstallResult, String> {
    if !valid_name(id) {
        return Err(format!("本地条目 id 无效：{id:?}"));
    }
    let mut manifest = load()?;
    let entry = manifest
        .find(id)
        .cloned()
        .ok_or_else(|| format!("未知本地条目：{id}"))?;
    if entry.status == "review" {
        return Err("条目尚未构建（status=review），请先 local build".into());
    }
    if entry.pkgbuild_sha256.is_empty() || entry.artifact_sha256.is_empty() {
        return Err("条目缺少 pkgbuild_sha256 或 artifact_sha256，请先构建并记录".into());
    }
    let pkg_dir = cache_home()?
        .join("mote/build")
        .join(format!("{id}-{}", &entry.pkgbuild_sha256[..12]))
        .join("pkgs");
    let mut paths = fs::read_dir(&pkg_dir)
        .map_err(|e| format!("无法读取构建产物目录 {}：{e}", pkg_dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(".pkg.tar."))
        })
        .collect::<Vec<_>>();
    paths.sort();
    if paths.is_empty() {
        return Err(format!("构建产物目录为空：{}", pkg_dir.display()));
    }
    if paths.len() > 1 {
        return Err("当前清单只支持单产物包；多产物包暂不支持".into());
    }
    let artifact = &paths[0];
    let bytes =
        fs::read(artifact).map_err(|e| format!("无法读取构建产物 {}：{e}", artifact.display()))?;
    let sha = sha256_hex(&bytes);
    if !sha.eq_ignore_ascii_case(&entry.artifact_sha256) {
        return Err(format!(
            "构建产物 SHA-256 与清单记录不一致（记录 {}，实际 {sha}）；请重新构建并记录",
            entry.artifact_sha256
        ));
    }
    match crate::package_infos(std::slice::from_ref(&entry.pkgbase)) {
        Ok(list) if !list.is_empty() => {
            return Err(format!(
                "{} 已存在于官方或 Mote 仓库，拒绝用本地包覆盖",
                entry.pkgbase
            ));
        }
        Ok(_) => {}
        Err(err) if err.contains("target not found") => {}
        Err(err) => return Err(format!("无法核对仓库冲突：{err}")),
    }
    let artifact_s = artifact.display().to_string();
    let preview = parse_u_print(&read_pacman_output(&[
        "-U".into(),
        "--print".into(),
        "--noconfirm".into(),
        "--print-format".into(),
        "%n\t%v".into(),
        artifact_s.clone(),
    ])?)?;
    let command = vec![
        "/usr/bin/pacman".to_string(),
        "-U".to_string(),
        "--noconfirm".to_string(),
        artifact_s.clone(),
    ];
    let mut result = LocalInstallResult {
        id: id.to_string(),
        dry_run,
        installed: false,
        artifacts: vec![BuildArtifact {
            path: artifact_s,
            sha256: sha,
            size: bytes.len() as u64,
        }],
        preview: preview.clone(),
        command: command.clone(),
    };
    if dry_run {
        return Ok(result);
    }
    let (program, args): (String, Vec<String>) = if is_root() {
        let mut args = command.clone();
        let program = args.remove(0);
        (program, args)
    } else {
        let pkexec = env::var_os("MOTE_PKEXEC_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/bin/pkexec"));
        let mut args = vec![
            "--disable-internal-agent".to_string(),
            "/usr/bin/pacman".to_string(),
        ];
        args.extend(command.iter().skip(1).cloned());
        result.command = {
            let mut display = vec![pkexec.display().to_string()];
            display.extend(args.clone());
            display
        };
        (pkexec.display().to_string(), args)
    };
    let output = Command::new(&program)
        .args(&args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("无法启动安装授权或 pacman：{e}"))?;
    if !output.status.success() {
        if matches!(output.status.code(), Some(126 | 127)) {
            return Err("未获得管理员授权（已取消或 polkit 不可用）".into());
        }
        let mut text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        let mut tail: String = text.trim().chars().rev().take(600).collect();
        tail = tail.chars().rev().collect();
        text.clear();
        return Err(format!("pacman -U 失败：{tail}"));
    }
    result.installed = true;
    let mut updated = entry;
    updated.status = "installed".into();
    if let Some(first) = preview.first() {
        updated.installed_version = first.version.clone();
    }
    manifest.upsert(updated);
    manifest.save()?;
    Ok(result)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchResult {
    pub source: String,
    pub name: String,
    pub directory: String,
    pub commit: String,
    pub pkgbuild: Option<String>,
    pub review: Option<PkgbuildInfo>,
    pub review_error: Option<String>,
}

fn valid_ref(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && !value.starts_with('/')
        && !value.ends_with('/')
        && !value.contains("..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
}

fn git_bin() -> Result<PathBuf, String> {
    let git = env::var_os("MOTE_GIT_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("git"));
    if git.is_absolute() {
        ensure_executable(&git)
    } else {
        find_in_path(&git.to_string_lossy()).ok_or_else(|| "未找到 git".to_string())
    }
}

fn run_git(git: &Path, args: &[String], cwd: Option<&Path>) -> Result<String, String> {
    let mut command = Command::new(git);
    command
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let output = command.output().map_err(|e| format!("无法运行 git：{e}"))?;
    if !output.status.success() {
        let mut text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        let mut tail: String = text.trim().chars().rev().take(400).collect();
        tail = tail.chars().rev().collect();
        text.clear();
        return Err(format!("git 失败：{tail}"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn fetch_repo(url: &str, dir: &Path, git_ref: Option<&str>) -> Result<String, String> {
    let git = git_bin()?;
    if let Some(meta) = fs::symlink_metadata(dir).ok() {
        if meta.file_type().is_symlink() {
            return Err(format!("缓存目录不能是符号链接：{}", dir.display()));
        }
        if !meta.is_dir() {
            return Err(format!("缓存路径不是目录：{}", dir.display()));
        }
    }
    if !dir.exists() {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
        }
        let mut args = vec!["clone".to_string(), "--depth".to_string(), "1".to_string()];
        if let Some(r) = git_ref {
            args.push("--branch".into());
            args.push(r.to_string());
        }
        args.push(url.to_string());
        args.push(dir.display().to_string());
        if let Err(err) = run_git(&git, &args, None) {
            let _ = fs::remove_dir_all(dir);
            return Err(err);
        }
    } else {
        let mut args = vec![
            "-C".to_string(),
            dir.display().to_string(),
            "fetch".to_string(),
            "--depth".to_string(),
            "1".to_string(),
            "origin".to_string(),
        ];
        if let Some(r) = git_ref {
            args.push(r.to_string());
        }
        run_git(&git, &args, None)?;
        run_git(
            &git,
            &[
                "-C".to_string(),
                dir.display().to_string(),
                "reset".to_string(),
                "--hard".to_string(),
                "FETCH_HEAD".to_string(),
            ],
            None,
        )?;
    }
    let commit = run_git(
        &git,
        &[
            "-C".to_string(),
            dir.display().to_string(),
            "rev-parse".to_string(),
            "HEAD".to_string(),
        ],
        None,
    )?;
    Ok(commit.trim().to_string())
}

fn sources_root() -> Result<PathBuf, String> {
    Ok(cache_home()?.join("mote/local-sources"))
}

/// Fetch an AUR PKGBUILD repository into the user cache for review.
/// Never executes PKGBUILD or writes the manifest.
pub fn fetch_aur(pkgbase: &str) -> Result<FetchResult, String> {
    if !valid_name(pkgbase) {
        return Err(format!("AUR 包名无效：{pkgbase:?}"));
    }
    let dir = sources_root()?.join("aur").join(pkgbase);
    let url = format!("https://aur.archlinux.org/{pkgbase}.git");
    let commit = fetch_repo(&url, &dir, None)?;
    let pkgbuild = dir.join("PKGBUILD");
    match resolve_pkgbuild(&pkgbuild) {
        Ok(path) => {
            let info = review_pkgbuild(&path)?;
            Ok(FetchResult {
                source: "aur".into(),
                name: pkgbase.to_string(),
                directory: dir.display().to_string(),
                commit,
                pkgbuild: Some(path.display().to_string()),
                review: Some(info),
                review_error: None,
            })
        }
        Err(err) => Err(format!("AUR 仓库缺少可审阅的 PKGBUILD：{err}")),
    }
}

/// Fetch a GitHub repository for local PKGBUILD review (no asset guessing).
pub fn fetch_github(owner_repo: &str, git_ref: Option<&str>) -> Result<FetchResult, String> {
    if !valid_upstream(owner_repo) {
        return Err(format!("GitHub 仓库必须是 owner/repo：{owner_repo:?}"));
    }
    if let Some(r) = git_ref {
        if !valid_ref(r) {
            return Err(format!("无效的 git ref：{r:?}"));
        }
    }
    let (owner, repo) = owner_repo.split_once('/').unwrap();
    let dir = sources_root()?.join("github").join(owner).join(repo);
    let url = format!("https://github.com/{owner_repo}.git");
    let commit = fetch_repo(&url, &dir, git_ref)?;
    let pkgbuild = dir.join("PKGBUILD");
    let (pkgbuild, review, review_error) = if pkgbuild.is_file() {
        match review_pkgbuild(&pkgbuild) {
            Ok(info) => (Some(pkgbuild.display().to_string()), Some(info), None),
            Err(err) => (Some(pkgbuild.display().to_string()), None, Some(err)),
        }
    } else {
        (None, None, None)
    };
    Ok(FetchResult {
        source: "github".into(),
        name: owner_repo.to_string(),
        directory: dir.display().to_string(),
        commit,
        pkgbuild,
        review,
        review_error,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateCheck {
    pub id: String,
    pub source: String,
    pub status: String,
    pub installed_version: String,
    pub latest_pkgver: String,
    pub latest_pkgrel: String,
    pub latest_pkgbuild_sha256: String,
    pub upstream_commit: String,
    pub pkgbuild_changed: Option<bool>,
    pub version_changed: Option<bool>,
    pub note: String,
    pub error: Option<String>,
}

impl UpdateCheck {
    fn new(entry: &LocalPackage) -> Self {
        Self {
            id: entry.id.clone(),
            source: entry.source.clone(),
            status: entry.status.clone(),
            installed_version: entry.installed_version.clone(),
            latest_pkgver: String::new(),
            latest_pkgrel: String::new(),
            latest_pkgbuild_sha256: String::new(),
            upstream_commit: String::new(),
            pkgbuild_changed: None,
            version_changed: None,
            note: String::new(),
            error: None,
        }
    }

    fn apply_review(&mut self, entry: &LocalPackage, info: &PkgbuildInfo, commit: String) {
        self.upstream_commit = commit;
        self.latest_pkgver = info.pkgver.clone();
        self.latest_pkgrel = info.pkgrel.clone();
        self.latest_pkgbuild_sha256 = info.sha256.clone();
        if !entry.pkgbuild_sha256.is_empty() {
            self.pkgbuild_changed = Some(!entry.pkgbuild_sha256.eq_ignore_ascii_case(&info.sha256));
        }
        if !entry.installed_version.is_empty() && !info.pkgver.is_empty() {
            let latest = if info.pkgrel.is_empty() {
                info.pkgver.clone()
            } else {
                format!("{}-{}", info.pkgver, info.pkgrel)
            };
            self.version_changed = Some(entry.installed_version != latest);
        }
    }
}

/// Read-only update check for local manifest entries. Fetches latest
/// PKGBUILD metadata from AUR/GitHub cache mirrors; never modifies the
/// manifest, never executes PKGBUILD and never installs.
pub fn check_updates() -> Result<Vec<UpdateCheck>, String> {
    let manifest = load()?;
    let mut checks = Vec::new();
    for entry in &manifest.packages {
        let mut check = UpdateCheck::new(entry);
        match entry.source.as_str() {
            "aur" => match fetch_aur(&entry.pkgbase) {
                Ok(fetched) => match fetched.review {
                    Some(info) => check.apply_review(entry, &info, fetched.commit),
                    None => check.error = Some("AUR 最新仓库缺少 PKGBUILD".into()),
                },
                Err(err) => check.error = Some(err),
            },
            "github" => match fetch_github(&entry.upstream, None) {
                Ok(fetched) => {
                    check.upstream_commit = fetched.commit.clone();
                    match fetched.review {
                        Some(info) => {
                            check.apply_review(entry, &info, fetched.commit);
                        }
                        None => {
                            check.note = if fetched.review_error.is_some() {
                                "仓库 PKGBUILD 无法审阅".into()
                            } else {
                                "仓库无 PKGBUILD，需人工检查上游 release".into()
                            };
                            if let Some(err) = fetched.review_error {
                                check.error = Some(err);
                            }
                        }
                    }
                }
                Err(err) => check.error = Some(err),
            },
            "local" => check.note = "本地来源，无远程检查".into(),
            other => check.error = Some(format!("未知来源类型：{other}")),
        }
        checks.push(check);
    }
    Ok(checks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_manifest() {
        let raw = r#"
version = 1
[[packages]]
id = "hello"
name = "Hello"
description = "Example"
source = "aur"
upstream = "owner/hello"
pkgbase = "hello"
pkgbuild_sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
artifact_sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
installed_version = "1.0-1"
status = "installed"
checked_at = "2026-12-18T00:00:00Z"

[[packages]]
id = "gh-tool"
name = "GitHub Tool"
source = "github"
upstream = "owner/gh-tool"
"#;
        let manifest = LocalManifest::parse(raw).unwrap();
        assert_eq!(manifest.version, 1);
        assert_eq!(manifest.packages.len(), 2);
        assert_eq!(manifest.find("hello").unwrap().status, "installed");
        assert_eq!(manifest.find("gh-tool").unwrap().status, "review");
        assert_eq!(manifest.find("missing"), None);
    }

    #[test]
    fn rejects_invalid_entries() {
        let base = "version = 1\n[[packages]]\nid = \"x\"\nname = \"X\"\n";
        for extra in [
            "source = \"official\"\n",
            "source = \"github\"\n",
            "source = \"github\"\nupstream = \"bad\"\n",
            "source = \"aur\"\n",
            "source = \"local\"\npkgbuild_sha256 = \"abc\"\n",
            "source = \"local\"\nstatus = \"unknown\"\n",
            "source = \"local\"\npkgbase = \"../evil\"\n",
            "source = \"local\"\nchecked_at = \"bad\\u0007\"\n",
        ] {
            assert!(
                LocalManifest::parse(&format!("{base}{extra}")).is_err(),
                "should reject: {extra:?}"
            );
        }
        let duplicate = "version = 1\n[[packages]]\nid = \"x\"\nname = \"X\"\nsource = \"local\"\n[[packages]]\nid = \"x\"\nname = \"Y\"\nsource = \"local\"\n";
        assert!(LocalManifest::parse(duplicate).is_err());
        assert!(LocalManifest::parse("version = 2\n").is_err());
        assert!(LocalManifest::parse("version = 1\nunknown = true\n").is_err());
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn reviews_pkgbuild_without_executing_it() {
        let dir = env::temp_dir().join(format!(
            "mote-local-review-test-{}-{}",
            process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let pkgbuild = dir.join("PKGBUILD");
        fs::write(
            &pkgbuild,
            r#"# comment
pkgname=demo-tool
pkgver=1.2.3
pkgrel=1
depends=(
    'foo>=1.0'
    "bar" # trailing comment
)
makedepends=('git' 'rust')
license=('MIT')
source=("https://example.invalid/$pkgname-$pkgver.tar.gz")
package() {
    echo "pkgver=9.9" > /tmp/should-not-run
}
"#,
        )
        .unwrap();
        let info = review_pkgbuild(&dir).unwrap();
        assert_eq!(info.pkgbase, "demo-tool");
        assert_eq!(info.pkgver, "1.2.3");
        assert_eq!(info.pkgrel, "1");
        assert_eq!(info.depends, ["foo>=1.0", "bar"]);
        assert_eq!(info.makedepends, ["git", "rust"]);
        assert_eq!(info.licenses, ["MIT"]);
        assert_eq!(info.sha256.len(), 64);
        assert!(!std::path::Path::new("/tmp/should-not-run").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn to_text_roundtrips_and_mutates() {
        let mut manifest = LocalManifest::default();
        manifest.upsert(LocalPackage {
            id: "demo".into(),
            name: "Demo".into(),
            description: String::new(),
            source: "local".into(),
            upstream: String::new(),
            pkgbase: "demo".into(),
            pkgbuild_sha256: "a".repeat(64),
            artifact_sha256: String::new(),
            installed_version: String::new(),
            status: "review".into(),
            checked_at: String::new(),
        });
        let text = manifest.to_text().unwrap();
        let parsed = LocalManifest::parse(&text).unwrap();
        assert_eq!(parsed, manifest);
        assert!(manifest.remove("demo").is_some());
        assert!(manifest.packages.is_empty());
    }
}
