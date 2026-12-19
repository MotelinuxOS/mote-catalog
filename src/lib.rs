use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    env,
    process::{Command, Stdio},
};

pub mod local;
pub mod render;
pub mod risk;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    apps: Vec<App>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub id: String,
    pub name: String,
    pub description: String,
    pub provides: String,
    pub source: String,
    pub packages: Vec<String>,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub recommended: bool,
    #[serde(default)]
    pub previews: Vec<String>,
}

fn valid(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-+._".contains(&c))
}

impl Catalog {
    pub fn bundled() -> Result<Self, String> {
        Self::parse(include_str!("../catalog.toml"))
    }
    pub fn empty() -> Self {
        Self { apps: Vec::new() }
    }
    pub fn parse(raw: &str) -> Result<Self, String> {
        let catalog: Self = toml::from_str(raw).map_err(|e| e.to_string())?;
        let mut ids = HashSet::new();
        for a in &catalog.apps {
            if !valid(&a.id)
                || !ids.insert(&a.id)
                || !valid(&a.provides)
                || !matches!(a.source.as_str(), "extra" | "core" | "mote")
                || a.packages.is_empty()
                || !a.packages.iter().all(|p| valid(p))
                || a.previews.len() > 8
                || !a.previews.iter().all(|p| valid(p))
                || [&a.name, &a.description]
                    .iter()
                    .any(|v| v.trim().is_empty() || v.chars().any(char::is_control))
            {
                return Err("目录条目无效或 ID 重复".into());
            }
        }
        Ok(catalog)
    }
    pub fn apps(&self) -> &[App] {
        &self.apps
    }
    pub fn find(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.id == id)
    }
    pub fn search(&self, q: &str) -> impl Iterator<Item = &App> {
        let q = q.trim().to_lowercase();
        self.apps.iter().filter(move |a| {
            [&a.id, &a.name, &a.description, &a.provides]
                .iter()
                .any(|v| v.to_lowercase().contains(&q))
        })
    }
    pub fn recommended_ids(&self) -> Vec<String> {
        self.apps
            .iter()
            .filter(|a| a.recommended && !a.pending)
            .map(|a| a.id.clone())
            .collect()
    }
    pub fn plan(&self, id: &str) -> Result<Vec<String>, String> {
        let app = self.apps.iter().find(|a| a.id == id).ok_or("未知应用")?;
        if app.pending {
            return Err("软件包待验证，暂不可安装".into());
        }
        Ok(app
            .packages
            .iter()
            .map(|p| format!("{}/{p}", app.source))
            .collect())
    }
    pub fn validate_selection(&self, ids: &[String]) -> Result<(), String> {
        if ids.len() > 64 {
            return Err("选择的软件过多".into());
        }
        let mut seen = HashSet::new();
        for id in ids {
            if !seen.insert(id.as_str()) {
                return Err("软件选择包含重复项".into());
            }
            self.plan(id)?;
        }
        Ok(())
    }
    pub fn plan_many(&self, ids: &[String]) -> Result<Vec<String>, String> {
        self.validate_selection(ids)?;
        let mut out = Vec::new();
        for id in ids {
            for spec in self.plan(id)? {
                if !out.contains(&spec) {
                    out.push(spec);
                }
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageInfo {
    pub repository: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub licenses: Vec<String>,
    pub depends: Vec<String>,
    pub download_size: Option<u64>,
    pub installed_size: Option<u64>,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewPackage {
    pub repository: String,
    pub name: String,
    pub version: String,
    pub download_size: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransactionPreview {
    pub packages: Vec<PreviewPackage>,
    pub orphans: Vec<PreviewPackage>,
    pub total_download_size: u64,
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [(&str, f64); 4] = [
        ("GiB", 1024.0 * 1024.0 * 1024.0),
        ("MiB", 1024.0 * 1024.0),
        ("KiB", 1024.0),
        ("B", 1.0),
    ];
    for (unit, value) in UNITS {
        if bytes as f64 >= value || unit == "B" {
            let scaled = bytes as f64 / value;
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{scaled:.2} {unit}")
            };
        }
    }
    format!("{bytes} B")
}

fn parse_size(text: &str) -> Option<u64> {
    let mut parts = text.split_whitespace();
    let number: f64 = parts.next()?.parse().ok()?;
    let unit = parts.next().unwrap_or("B");
    let multiplier = match unit {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((number * multiplier).round() as u64)
}

fn split_list(value: &str) -> Vec<String> {
    if matches!(value.trim(), "" | "None" | "Unknown") {
        return Vec::new();
    }
    value
        .split_whitespace()
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn parse_pacman_info(text: &str) -> Result<Vec<PackageInfo>, String> {
    let mut blocks: Vec<BTreeMap<String, String>> = Vec::new();
    let mut current: BTreeMap<String, String> = BTreeMap::new();
    let mut last_key: Option<String> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                blocks.push(std::mem::take(&mut current));
                last_key = None;
            }
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            if let Some(key) = last_key.as_deref() {
                if let Some(existing) = current.get_mut(key) {
                    if !existing.is_empty() {
                        existing.push(' ');
                    }
                    existing.push_str(line.trim());
                }
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(format!("无法解析 pacman 输出行：{line}"));
        };
        let key = key.trim().to_string();
        let value = value.trim().to_string();
        if key == "Repository" && current.contains_key("Repository") {
            blocks.push(std::mem::take(&mut current));
        }
        current.insert(key.clone(), value);
        last_key = Some(key);
    }
    if !current.is_empty() {
        blocks.push(current);
    }
    let mut infos = Vec::new();
    for block in blocks {
        let required = |key: &str| {
            block
                .get(key)
                .filter(|v| !v.is_empty() && v.as_str() != "None")
                .cloned()
                .ok_or_else(|| format!("pacman 信息缺少字段：{key}"))
        };
        infos.push(PackageInfo {
            repository: required("Repository")?,
            name: required("Name")?,
            version: required("Version")?,
            description: block.get("Description").cloned().unwrap_or_default(),
            licenses: split_list(block.get("Licenses").map(String::as_str).unwrap_or("")),
            depends: split_list(block.get("Depends On").map(String::as_str).unwrap_or("")),
            download_size: block.get("Download Size").and_then(|v| parse_size(v)),
            installed_size: block.get("Installed Size").and_then(|v| parse_size(v)),
            url: block.get("URL").cloned().unwrap_or_default(),
        });
    }
    if infos.is_empty() {
        return Err("pacman 未返回软件包信息".into());
    }
    Ok(infos)
}

pub fn parse_install_print(text: &str) -> Result<TransactionPreview, String> {
    let mut packages = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 4 {
            return Err(format!("无法解析 pacman 事务输出：{line}"));
        }
        let size = if fields[3].is_empty() || fields[3] == "None" {
            None
        } else {
            fields[3].parse::<u64>().ok()
        };
        packages.push(PreviewPackage {
            repository: fields[0].to_string(),
            name: fields[1].to_string(),
            version: fields[2].to_string(),
            download_size: size,
        });
    }
    let total_download_size = packages.iter().filter_map(|p| p.download_size).sum::<u64>();
    Ok(TransactionPreview {
        packages,
        orphans: Vec::new(),
        total_download_size,
    })
}

pub fn parse_remove_print(text: &str) -> Result<TransactionPreview, String> {
    let mut packages = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 2 || fields[0].is_empty() || fields[1].is_empty() {
            return Err(format!("无法解析 pacman 移除输出：{line}"));
        }
        packages.push(PreviewPackage {
            repository: "local".into(),
            name: fields[0].to_string(),
            version: fields[1].to_string(),
            download_size: None,
        });
    }
    Ok(TransactionPreview {
        packages,
        orphans: Vec::new(),
        total_download_size: 0,
    })
}

pub fn classify_remove_preview(
    preview: TransactionPreview,
    requested: &[String],
) -> TransactionPreview {
    let targets: HashSet<&str> = requested
        .iter()
        .map(|spec| spec.rsplit('/').next().unwrap_or(spec))
        .collect();
    let mut out = TransactionPreview::default();
    for pkg in preview.packages {
        if targets.contains(pkg.name.as_str()) {
            out.packages.push(pkg);
        } else {
            out.orphans.push(pkg);
        }
    }
    out
}

fn pacman_bin() -> std::path::PathBuf {
    env::var_os("MOTE_PACMAN_BIN")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/usr/bin/pacman".into())
}

fn run_readonly_pacman(args: &[String]) -> Result<String, String> {
    let output = Command::new(pacman_bin())
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("无法运行 pacman：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("pacman 预检失败：{}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn package_infos(specs: &[String]) -> Result<Vec<PackageInfo>, String> {
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec!["-Si".to_string()];
    args.extend(specs.iter().cloned());
    parse_pacman_info(&run_readonly_pacman(&args)?)
}

pub fn preview_install(specs: &[String]) -> Result<TransactionPreview, String> {
    if specs.is_empty() {
        return Err("没有可安装的目标".into());
    }
    let mut args = vec![
        "-S".to_string(),
        "--print".to_string(),
        "--noconfirm".to_string(),
        "--needed".to_string(),
        "--print-format".to_string(),
        "%r\t%n\t%v\t%s".to_string(),
    ];
    args.extend(specs.iter().cloned());
    parse_install_print(&run_readonly_pacman(&args)?)
}

pub fn preview_remove(packages: &[String]) -> Result<TransactionPreview, String> {
    if packages.is_empty() {
        return Err("没有可移除的目标".into());
    }
    let mut args = vec![
        "-R".to_string(),
        "--recursive".to_string(),
        "--print".to_string(),
        "--noconfirm".to_string(),
        "--print-format".to_string(),
        "%n\t%v".to_string(),
    ];
    args.extend(packages.iter().cloned());
    let all = parse_remove_print(&run_readonly_pacman(&args)?)?;
    Ok(classify_remove_preview(all, packages))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search() {
        let c = Catalog::bundled().unwrap();
        assert_eq!(c.search("备份").count(), 2);
        assert_eq!(c.search("KITTY").count(), 1);
    }
    #[test]
    fn gate() {
        let c = Catalog::bundled().unwrap();
        assert!(c.plan("vykar").is_err());
        assert!(c.plan("unknown").is_err());
        assert_eq!(c.plan("foot").unwrap(), ["extra/foot"]);
        assert_eq!(c.find("foot").unwrap().previews.len(), 2);
    }
    #[test]
    fn selection_and_recommended() {
        let c = Catalog::bundled().unwrap();
        assert_eq!(
            c.recommended_ids(),
            vec!["foot".to_string(), "thunar".to_string()]
        );
        assert_eq!(
            c.plan_many(&["foot".into(), "kitty".into(), "foot".into()])
                .unwrap_err(),
            "软件选择包含重复项"
        );
        assert_eq!(
            c.plan_many(&["foot".into(), "kitty".into()]).unwrap(),
            vec!["extra/foot".to_string(), "extra/kitty".to_string()]
        );
        assert!(c.validate_selection(&["vykar".into()]).is_err());
        assert!(c.validate_selection(&["mote-software".into()]).is_err());
    }
    #[test]
    fn invalid() {
        let raw = include_str!("../catalog.toml");
        for s in [
            raw.repeat(2),
            raw.replace("[\"foot\"]", "[\"--help\"]"),
            format!("{raw}\nscript='foo'"),
        ] {
            assert!(Catalog::parse(&s).is_err())
        }
    }

    #[test]
    fn parses_pacman_info() {
        let text = "Repository      : extra\n\
Name            : foot\n\
Version         : 1.28.0-2\n\
Description     : Wayland terminal emulator\n\
URL             : https://codeberg.org/dnkl/foot\n\
Licenses        : MIT\n\
Depends On      : fcft  fontconfig  libxkbcommon\n\
Download Size   : 327.12 KiB\n\
Installed Size  : 960.00 KiB\n\
\n\
Repository      : core\n\
Name            : git\n\
Version         : 2.51.0-1\n\
Description     : the fast distributed version control system\n\
URL             : https://git-scm.com/\n\
Licenses        : None\n\
Depends On      : curl  glibc\n\
Download Size   : 12.00 MiB\n\
Installed Size  : 60.00 MiB\n";
        let infos = parse_pacman_info(text).unwrap();
        assert_eq!(infos.len(), 2);
        assert_eq!(infos[0].name, "foot");
        assert_eq!(infos[0].repository, "extra");
        assert_eq!(infos[0].licenses, ["MIT"]);
        assert_eq!(infos[0].depends, ["fcft", "fontconfig", "libxkbcommon"]);
        assert!(infos[0].download_size.unwrap() > 330_000);
        assert!(infos[0].installed_size.unwrap() > 980_000);
        assert!(infos[1].licenses.is_empty());
        assert!(parse_pacman_info("Name  : only\n").is_err());
    }

    #[test]
    fn parses_transaction_previews_and_sizes() {
        let preview =
            parse_install_print("extra\tfoot\t1.28.0-2\t1048576\nextra\tfcft\t3.3.0-1\t2048\n")
                .unwrap();
        assert_eq!(preview.packages.len(), 2);
        assert_eq!(preview.total_download_size, 1_050_624);
        assert_eq!(preview.packages[0].repository, "extra");
        assert!(parse_install_print("bad line").is_err());
        let remove = parse_remove_print("foot\t1.28.0-2\n").unwrap();
        assert_eq!(remove.packages[0].name, "foot");
        assert_eq!(remove.packages[0].version, "1.28.0-2");
        assert!(remove.orphans.is_empty());
        assert_eq!(remove.total_download_size, 0);
        assert!(parse_remove_print("foot").is_err());
        let classified = classify_remove_preview(
            parse_remove_print("foot\t1.28.0-2\nfcft\t3.3.0-1\nfontconfig\t2.16.0-1\n").unwrap(),
            &["extra/foot".to_string()],
        );
        assert_eq!(classified.packages.len(), 1);
        assert_eq!(classified.packages[0].name, "foot");
        assert_eq!(classified.orphans.len(), 2);
        assert_eq!(classified.orphans[0].name, "fcft");
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1024), "1.00 KiB");
        assert_eq!(format_size(1024 * 1024), "1.00 MiB");
    }
}
