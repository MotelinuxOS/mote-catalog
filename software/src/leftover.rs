//! Deterministic, conservative leftover-cleanup scanner inspired by shorin-pac's safety model.
//! No AI, no recursive crawl, home-directory only, symlink/denylist rejection, trash-only.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confidence {
    High,
    Medium,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub confidence: Confidence,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct PackageIdentity {
    pub package: String,
    pub binaries: Vec<String>,
    pub desktop_ids: Vec<String>,
}

const FORBIDDEN_NAMES: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".pki",
    ".password-store",
    ".mozilla",
    ".config",
    ".cache",
    ".local",
    ".thunderbird",
    "config",
    "cache",
    "local",
    "share",
    "state",
    "mime",
    "mimeapps.list",
    "icons",
    "fonts",
    "themes",
    "dconf",
    "systemd",
    "pulse",
    "pipewire",
    "wireplumber",
    "fontconfig",
    "gtk-2.0",
    "gtk-3.0",
    "gtk-4.0",
    "documents",
    "downloads",
    "desktop",
    "pictures",
    "music",
    "videos",
    "templates",
    "public",
    "bin",
    "lib",
    "include",
];

const MIN_KEYWORD_LEN: usize = 3;
// Container directories that may appear as ancestors of a cleanup target, but are never selectable.
const CONTAINER_NAMES: &[&str] = &[".config", ".cache", ".local", "share", "state"];

fn pacman_bin() -> PathBuf {
    std::env::var_os("MOTE_PACMAN_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/bin/pacman"))
}

fn valid_package_name(package: &str) -> bool {
    !package.trim().is_empty()
        && package.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'+' | b'.')
        })
}

/// Derive keyword sources from `pacman -Ql` output: binary basenames under `/usr/bin/`
/// and desktop IDs under `/usr/share/applications/`.
pub fn identity_from_package_files(package: &str, listing: &str) -> PackageIdentity {
    let mut binaries = BTreeSet::new();
    let mut desktop_ids = BTreeSet::new();
    for line in listing.lines() {
        let Some((_owner, path)) = line.trim().split_once(' ') else {
            continue;
        };
        let path = path.trim();
        if let Some(name) = path.strip_prefix("/usr/bin/") {
            if !name.is_empty() && !name.contains('/') {
                binaries.insert(name.to_string());
            }
        } else if let Some(name) = path.strip_prefix("/usr/share/applications/") {
            if name.ends_with(".desktop") && name.len() > ".desktop".len() {
                desktop_ids.insert(name.replace('/', "-"));
            }
        }
    }
    PackageIdentity {
        package: package.to_string(),
        binaries: binaries.into_iter().collect(),
        desktop_ids: desktop_ids.into_iter().collect(),
    }
}

/// Query metadata for an installed package; falls back to the package name if pacman cannot answer.
pub fn package_identity(package: &str) -> PackageIdentity {
    let fallback = PackageIdentity {
        package: package.to_string(),
        ..Default::default()
    };
    if !valid_package_name(package) {
        return fallback;
    }
    let output = Command::new(pacman_bin())
        .args(["-Ql", package])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let listing = String::from_utf8_lossy(&output.stdout);
            identity_from_package_files(package, &listing)
        }
        _ => fallback,
    }
}

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn base_keywords(identity: &PackageIdentity) -> Vec<(String, Confidence)> {
    let mut out: Vec<(String, Confidence)> = Vec::new();
    let mut push = |raw: &str, confidence: Confidence| {
        let lowered = raw.trim().trim_end_matches(".desktop").to_lowercase();
        if lowered.len() >= MIN_KEYWORD_LEN
            && !FORBIDDEN_NAMES.iter().any(|f| *f == lowered)
            && !out.iter().any(|(existing, _)| existing == &lowered)
        {
            out.push((lowered, confidence));
        }
    };
    push(&identity.package, Confidence::High);
    for suffix in ["-bin", "-git", "-gtk", "-qt", "-app"] {
        if let Some(stripped) = identity.package.strip_suffix(suffix) {
            push(stripped, Confidence::High);
        }
    }
    for binary in &identity.binaries {
        push(binary, Confidence::High);
    }
    for id in &identity.desktop_ids {
        push(id, Confidence::Medium);
        let trimmed = id.trim_end_matches(".desktop");
        if let Some(last) = trimmed.rsplit('.').next() {
            if last.len() >= 5 {
                push(last, Confidence::Medium);
            }
        }
    }
    out
}

pub fn keywords(identity: &PackageIdentity) -> Vec<String> {
    base_keywords(identity)
        .into_iter()
        .map(|(keyword, _)| keyword)
        .collect()
}

fn match_confidence(name: &str, identity: &PackageIdentity) -> Option<(Confidence, String)> {
    let lowered = name.to_lowercase();
    let normalized = normalize(name);
    if normalized.len() < MIN_KEYWORD_LEN {
        return None;
    }
    for (keyword, confidence) in base_keywords(identity) {
        if lowered == keyword || normalized == normalize(&keyword) {
            return Some((confidence, format!("名称匹配 {}", keyword)));
        }
    }
    for (keyword, _) in base_keywords(identity) {
        let keyword_norm = normalize(&keyword);
        if keyword_norm.len() < 5 {
            continue;
        }
        if normalized.contains(&keyword_norm) || keyword_norm.contains(&normalized) {
            return Some((Confidence::Medium, format!("包含关键词 {}", keyword)));
        }
    }
    None
}

fn is_forbidden(name: &str) -> bool {
    let lowered = name.to_lowercase();
    FORBIDDEN_NAMES.iter().any(|f| *f == lowered)
}

pub fn home_roots(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".config"),
        home.join(".cache"),
        home.join(".local/share"),
        home.join(".local/state"),
    ]
}

fn scan_root(root: &Path, identity: &PackageIdentity, out: &mut Vec<Candidate>) -> io::Result<()> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if is_forbidden(name) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if let Some((confidence, reason)) = match_confidence(name, identity) {
            out.push(Candidate {
                path,
                confidence,
                reason,
            });
        }
    }
    Ok(())
}

fn scan_top_level_dotdirs(
    home: &Path,
    identity: &PackageIdentity,
    out: &mut Vec<Candidate>,
) -> io::Result<()> {
    let entries = match fs::read_dir(home) {
        Ok(entries) => entries,
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with('.') || is_forbidden(name) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if let Some((confidence, reason)) = match_confidence(name, identity) {
            out.push(Candidate {
                path,
                confidence,
                reason,
            });
        }
    }
    Ok(())
}

/// Scan known user directories (direct children only, no recursion, no symlink following).
pub fn scan_with(
    home: &Path,
    roots: &[PathBuf],
    identity: &PackageIdentity,
) -> io::Result<Vec<Candidate>> {
    let mut out = Vec::new();
    for root in roots {
        scan_root(root, identity, &mut out)?;
    }
    scan_top_level_dotdirs(home, identity, &mut out)?;
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    Ok(out)
}

pub fn scan_home(home: &Path, identity: &PackageIdentity) -> io::Result<Vec<Candidate>> {
    scan_with(home, &home_roots(home), identity)
}

pub fn scan_installed(package: &str) -> Result<Vec<Candidate>, String> {
    if !valid_package_name(package) {
        return Err("包名不合法".into());
    }
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or("HOME 未设置")?;
    let identity = package_identity(package);
    scan_home(&home, &identity).map_err(|e| format!("扫描失败：{e}"))
}

fn safe_components(home: &Path, path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("不是绝对路径：{}", path.display()));
    }
    let relative = path
        .strip_prefix(home)
        .map_err(|_| format!("路径不在家目录内：{}", path.display()))?;
    if relative.as_os_str().is_empty() {
        return Err("不能选择家目录本身".into());
    }
    for protected in [
        ".config",
        ".cache",
        ".local",
        ".local/share",
        ".local/state",
    ] {
        if path == home.join(protected) {
            return Err(format!("不能选择目录根：~/{protected}"));
        }
    }
    let mut current = home.to_path_buf();
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                let Some(name) = part.to_str() else {
                    return Err("路径包含非 UTF-8 名称".into());
                };
                if is_forbidden(name) && !CONTAINER_NAMES.contains(&name) {
                    return Err(format!("受保护路径不可清理：{name}"));
                }
                current.push(part);
                let meta = fs::symlink_metadata(&current)
                    .map_err(|e| format!("无法读取 {}：{e}", current.display()))?;
                if meta.file_type().is_symlink() {
                    return Err(format!("拒绝清理符号链接：{}", current.display()));
                }
            }
            _ => return Err("路径包含不允许的组件".into()),
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupPlan {
    pub entries: Vec<PathBuf>,
}

/// Validate every selected path again before any action. Fail closed on the first unsafe path.
pub fn plan_cleanup(home: &Path, selected: &[PathBuf]) -> Result<CleanupPlan, String> {
    let mut entries = Vec::new();
    for path in selected {
        safe_components(home, path)?;
        entries.push(path.clone());
    }
    Ok(CleanupPlan { entries })
}

/// Move a validated path to the FreeDesktop trash using `gio trash`. Never deletes directly.
pub fn trash(home: &Path, path: &Path) -> Result<(), String> {
    safe_components(home, path)?;
    let output = Command::new("/usr/bin/gio")
        .args(["trash", "--"])
        .arg(path)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("无法运行 gio trash：{e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "移入回收站失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

pub fn execute_cleanup(home: &Path, selected: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let plan = plan_cleanup(home, selected)?;
    let mut moved = Vec::new();
    for path in plan.entries {
        trash(home, &path)?;
        moved.push(path);
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn fixture(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("mote-leftover-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn identity() -> PackageIdentity {
        PackageIdentity {
            package: "demo-app-git".into(),
            binaries: vec!["demo-app".into()],
            desktop_ids: vec!["org.example.DemoApp.desktop".into()],
        }
    }

    #[test]
    fn keywords_normalize_package_binary_and_desktop() {
        let kws = keywords(&identity());
        assert!(kws.contains(&"demo-app-git".into()));
        assert!(kws.contains(&"demo-app".into()));
        assert!(kws.contains(&"org.example.demoapp".into()));
        assert!(!kws.iter().any(|k| k == "config" || k == "cache"));
    }

    #[test]
    fn parses_pacman_file_listing_for_binaries_and_desktop_ids() {
        let listing = "demo-app-git /usr/bin/\n\
demo-app-git /usr/bin/demo-app\n\
demo-app-git /usr/bin/demo-helper\n\
demo-app-git /usr/share/applications/org.example.DemoApp.desktop\n\
demo-app-git /usr/share/applications/sub/demo.desktop\n\
demo-app-git /usr/share/doc/demo-app/README\n\
demo-app-git /etc/demo-app.conf\n";
        let id = identity_from_package_files("demo-app-git", listing);
        assert_eq!(id.binaries, vec!["demo-app", "demo-helper"]);
        assert_eq!(
            id.desktop_ids,
            vec!["org.example.DemoApp.desktop", "sub-demo.desktop"]
        );
        let kws = keywords(&id);
        for expected in [
            "demo-app-git",
            "demo-app",
            "demo-helper",
            "org.example.demoapp",
            "sub-demo",
        ] {
            assert!(kws.contains(&expected.into()), "missing keyword {expected}");
        }
        assert!(
            !kws.iter()
                .any(|k| k.contains("readme") || k.contains("etc"))
        );
    }

    #[test]
    fn scans_exact_matches_and_ignores_symlinks_and_forbidden() {
        let home = fixture("scan");
        for rel in [
            ".config/demo-app",
            ".cache/demo-app",
            ".local/share/demo-app",
            ".local/state/org.example.DemoApp",
            ".demo-app",
        ] {
            fs::create_dir_all(home.join(rel)).unwrap();
        }
        // Denylisted and symlinked entries must never be returned.
        fs::create_dir_all(home.join(".config/.ssh")).unwrap();
        fs::create_dir_all(home.join(".config/other")).unwrap();
        symlink(
            home.join(".config/demo-app"),
            home.join(".config/demo-app-link"),
        )
        .unwrap();
        let identity = PackageIdentity {
            package: ".ssh".into(),
            ..Default::default()
        };
        assert!(scan_home(&home, &identity).unwrap().is_empty());

        let candidates = scan_home(&home, &identity_with_demo()).unwrap();
        let names: BTreeSet<String> = candidates
            .iter()
            .map(|c| c.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(names.contains("demo-app"));
        assert!(names.contains("org.example.DemoApp"));
        assert!(!names.contains("other"));
        assert!(!names.contains("demo-app-link"));
        assert!(candidates.iter().all(|c| !c.path.ends_with(".ssh")));
        let _ = fs::remove_dir_all(&home);
    }

    fn identity_with_demo() -> PackageIdentity {
        PackageIdentity {
            package: "demo-app".into(),
            ..Default::default()
        }
    }

    #[test]
    fn plan_rejects_outside_symlink_and_forbidden_paths() {
        let home = fixture("plan");
        let outside = fixture("outside");
        fs::create_dir_all(home.join(".config/demo-app")).unwrap();
        fs::create_dir_all(outside.join("demo-app")).unwrap();
        let inside = home.join(".config/demo-app");
        assert!(plan_cleanup(&home, std::slice::from_ref(&inside)).is_ok());
        assert!(plan_cleanup(&home, &[outside.join("demo-app")]).is_err());
        assert!(plan_cleanup(&home, &[home.to_path_buf()]).is_err());
        assert!(plan_cleanup(&home, &[home.join(".config")]).is_err());
        assert!(plan_cleanup(&home, &[home.join(".ssh")]).is_err());
        symlink(&inside, home.join(".config/demo-link")).unwrap();
        assert!(plan_cleanup(&home, &[home.join(".config/demo-link")]).is_err());
        // Path traversal via lexical `..` is rejected.
        assert!(plan_cleanup(&home, &[home.join(".config/../.ssh")]).is_err());
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn rejects_invalid_package_names() {
        assert!(scan_installed("../evil").is_err());
        assert!(scan_installed("").is_err());
        assert!(scan_installed("Bad Name").is_err());
    }
}
