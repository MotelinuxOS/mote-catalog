//! Optional local build manifest (`$XDG_CONFIG_HOME/mote/local-packages.toml`).
//!
//! This is deliberately separate from `catalog.toml`: trusted catalog sources
//! remain `core` / `extra` / `mote`. Local build entries are user-level
//! metadata for future reviewed PKGBUILD / GitHub release / AUR flows and are
//! never installed by the catalog or installer.

use serde::Deserialize;
use std::{collections::HashSet, env, fs, path::PathBuf};

pub const SOURCES: [&str; 3] = ["aur", "github", "local"];
pub const STATUSES: [&str; 5] = ["review", "built", "installed", "update", "rebuild"];

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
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

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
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

impl LocalManifest {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let manifest: Self = toml::from_str(raw).map_err(|e| e.to_string())?;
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
        Ok(manifest)
    }

    pub fn find(&self, id: &str) -> Option<&LocalPackage> {
        self.packages.iter().find(|pkg| pkg.id == id)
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
}
