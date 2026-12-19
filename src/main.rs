use mote_catalog::{
    format_size,
    local::{self, LocalPackage},
    package_infos, preview_install, preview_remove,
    render::{self, CheckRow, CheckStatus, HistoryEvent, RenderOptions, UpgradeEntry},
    App, Catalog, PackageInfo, TransactionPreview,
};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_string_list(items: &[String]) -> String {
    format!(
        "[{}]",
        items
            .iter()
            .map(|item| json_escape(item))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn app_json(app: &App) -> String {
    format!(
        "{{\"id\":{},\"name\":{},\"description\":{},\"provides\":{},\"source\":{},\"packages\":{},\"pending\":{},\"recommended\":{},\"previews\":{}}}",
        json_escape(&app.id),
        json_escape(&app.name),
        json_escape(&app.description),
        json_escape(&app.provides),
        json_escape(&app.source),
        json_string_list(&app.packages),
        app.pending,
        app.recommended,
        json_string_list(&app.previews)
    )
}

fn package_info_json(info: &PackageInfo) -> String {
    format!(
        "{{\"repository\":{},\"name\":{},\"version\":{},\"description\":{},\"licenses\":{},\"depends\":{},\"download_size\":{},\"installed_size\":{},\"url\":{}}}",
        json_escape(&info.repository),
        json_escape(&info.name),
        json_escape(&info.version),
        json_escape(&info.description),
        json_string_list(&info.licenses),
        json_string_list(&info.depends),
        info.download_size
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".into()),
        info.installed_size
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".into()),
        json_escape(&info.url)
    )
}

fn preview_json(preview: &TransactionPreview) -> String {
    let packages = preview
        .packages
        .iter()
        .map(|pkg| {
            format!(
                "{{\"repository\":{},\"name\":{},\"version\":{},\"download_size\":{}}}",
                json_escape(&pkg.repository),
                json_escape(&pkg.name),
                json_escape(&pkg.version),
                pkg.download_size
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "null".into())
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let orphans = preview
        .orphans
        .iter()
        .map(|pkg| {
            format!(
                "{{\"name\":{},\"version\":{}}}",
                json_escape(&pkg.name),
                json_escape(&pkg.version)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"packages\":[{}],\"orphans\":[{}],\"total_download_size\":{},\"total_download_human\":{}}}",
        packages,
        orphans,
        preview.total_download_size,
        json_escape(&format_size(preview.total_download_size))
    )
}

fn print_app_line(app: &App) {
    println!(
        "{}\t{}\t{}\t{}{}",
        app.provides,
        app.id,
        app.description,
        app.source,
        if app.pending { "（待验证）" } else { "" }
    );
}

fn local_package_json(pkg: &LocalPackage) -> String {
    format!(
        "{{\"id\":{},\"name\":{},\"description\":{},\"source\":{},\"upstream\":{},\"pkgbase\":{},\"pkgbuild_sha256\":{},\"artifact_sha256\":{},\"installed_version\":{},\"status\":{},\"checked_at\":{}}}",
        json_escape(&pkg.id),
        json_escape(&pkg.name),
        json_escape(&pkg.description),
        json_escape(&pkg.source),
        json_escape(&pkg.upstream),
        json_escape(&pkg.pkgbase),
        json_escape(&pkg.pkgbuild_sha256),
        json_escape(&pkg.artifact_sha256),
        json_escape(&pkg.installed_version),
        json_escape(&pkg.status),
        json_escape(&pkg.checked_at)
    )
}

fn print_local_package_line(pkg: &LocalPackage) {
    let origin = if !pkg.upstream.is_empty() {
        &pkg.upstream
    } else if !pkg.pkgbase.is_empty() {
        &pkg.pkgbase
    } else {
        "-"
    };
    println!(
        "{}\t{}\t{}\t{}\t{}",
        pkg.id, pkg.name, pkg.source, pkg.status, origin
    );
}

fn risk_json(risk: &mote_catalog::risk::RiskAssessment) -> String {
    let findings = risk
        .findings
        .iter()
        .map(|finding| {
            format!(
                "{{\"rule\":{},\"severity\":{},\"line\":{},\"excerpt\":{},\"message\":{}}}",
                json_escape(&finding.rule),
                json_escape(finding.severity.as_str()),
                finding.line,
                json_escape(&finding.excerpt),
                json_escape(&finding.message)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"level\":{},\"findings\":[{}]}}",
        json_escape(risk.level.as_str()),
        findings
    )
}

fn pkgbuild_info_json(info: &local::PkgbuildInfo) -> String {
    format!(
        "{{\"file\":{},\"sha256\":{},\"pkgbase\":{},\"pkgver\":{},\"pkgrel\":{},\"depends\":{},\"makedepends\":{},\"licenses\":{},\"sources\":{},\"risk\":{}}}",
        json_escape(&info.file),
        json_escape(&info.sha256),
        json_escape(&info.pkgbase),
        json_escape(&info.pkgver),
        json_escape(&info.pkgrel),
        json_string_list(&info.depends),
        json_string_list(&info.makedepends),
        json_string_list(&info.licenses),
        json_string_list(&info.sources),
        risk_json(&info.risk)
    )
}

fn build_result_json(result: &local::BuildResult) -> String {
    let artifacts = result
        .artifacts
        .iter()
        .map(|artifact| {
            format!(
                "{{\"path\":{},\"sha256\":{},\"size\":{},\"size_human\":{}}}",
                json_escape(&artifact.path),
                json_escape(&artifact.sha256),
                artifact.size,
                json_escape(&format_size(artifact.size))
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"id\":{},\"work_dir\":{},\"command\":{},\"dry_run\":{},\"artifacts\":[{}]}}",
        json_escape(&result.id),
        json_escape(&result.work_dir),
        json_string_list(&result.command),
        result.dry_run,
        artifacts
    )
}

fn install_result_json(result: &local::LocalInstallResult) -> String {
    let artifacts = result
        .artifacts
        .iter()
        .map(|artifact| {
            format!(
                "{{\"path\":{},\"sha256\":{},\"size\":{}}}",
                json_escape(&artifact.path),
                json_escape(&artifact.sha256),
                artifact.size
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let preview = result
        .preview
        .iter()
        .map(|pkg| {
            format!(
                "{{\"name\":{},\"version\":{}}}",
                json_escape(&pkg.name),
                json_escape(&pkg.version)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"id\":{},\"dry_run\":{},\"installed\":{},\"artifacts\":[{}],\"preview\":[{}],\"command\":{}}}",
        json_escape(&result.id),
        result.dry_run,
        result.installed,
        artifacts,
        preview,
        json_string_list(&result.command)
    )
}

fn print_pkgbuild_info_plain(info: &local::PkgbuildInfo) {
    println!("file: {}", info.file);
    println!("sha256: {}", info.sha256);
    println!("pkgbase: {}", info.pkgbase);
    println!("pkgver: {}", info.pkgver);
    println!("pkgrel: {}", info.pkgrel);
    println!("depends: {}", info.depends.join(" "));
    println!("makedepends: {}", info.makedepends.join(" "));
    println!("license: {}", info.licenses.join(" "));
    println!("source: {}", info.sources.join(" "));
    println!(
        "risk: {} ({})",
        info.risk.level.as_str(),
        info.risk.level.label()
    );
    for finding in &info.risk.findings {
        println!(
            "  finding: {} [{}] line {}: {}",
            finding.rule,
            finding.severity.as_str(),
            finding.line,
            finding.message
        );
        if !finding.excerpt.is_empty() {
            println!("    {}", finding.excerpt);
        }
    }
}

fn fetch_result_json(result: &local::FetchResult) -> String {
    let pkgbuild = result
        .pkgbuild
        .as_deref()
        .map(json_escape)
        .unwrap_or_else(|| "null".into());
    let review = result
        .review
        .as_ref()
        .map(pkgbuild_info_json)
        .unwrap_or_else(|| "null".into());
    let review_error = result
        .review_error
        .as_deref()
        .map(json_escape)
        .unwrap_or_else(|| "null".into());
    format!(
        "{{\"source\":{},\"name\":{},\"directory\":{},\"commit\":{},\"pkgbuild\":{},\"review\":{},\"review_error\":{}}}",
        json_escape(&result.source),
        json_escape(&result.name),
        json_escape(&result.directory),
        json_escape(&result.commit),
        pkgbuild,
        review,
        review_error
    )
}

fn print_fetch_result_plain(result: &local::FetchResult) {
    println!("source: {}", result.source);
    println!("name: {}", result.name);
    println!("directory: {}", result.directory);
    println!("commit: {}", result.commit);
    if let Some(path) = &result.pkgbuild {
        println!("pkgbuild: {path}");
    } else {
        println!("pkgbuild: none");
    }
    if let Some(info) = &result.review {
        print_pkgbuild_info_plain(info);
    } else if let Some(err) = &result.review_error {
        println!("review_error: {err}");
    }
}

fn opt_bool_json(value: Option<bool>) -> String {
    match value {
        Some(true) => "true".into(),
        Some(false) => "false".into(),
        None => "null".into(),
    }
}

fn update_check_json(check: &local::UpdateCheck) -> String {
    let error = check
        .error
        .as_deref()
        .map(json_escape)
        .unwrap_or_else(|| "null".into());
    format!(
        "{{\"id\":{},\"source\":{},\"status\":{},\"installed_version\":{},\"latest_pkgver\":{},\"latest_pkgrel\":{},\"latest_pkgbuild_sha256\":{},\"upstream_commit\":{},\"pkgbuild_changed\":{},\"version_changed\":{},\"note\":{},\"error\":{}}}",
        json_escape(&check.id),
        json_escape(&check.source),
        json_escape(&check.status),
        json_escape(&check.installed_version),
        json_escape(&check.latest_pkgver),
        json_escape(&check.latest_pkgrel),
        json_escape(&check.latest_pkgbuild_sha256),
        json_escape(&check.upstream_commit),
        opt_bool_json(check.pkgbuild_changed),
        opt_bool_json(check.version_changed),
        json_escape(&check.note),
        error
    )
}

fn print_update_check_plain(check: &local::UpdateCheck) {
    let changed = match check.pkgbuild_changed {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    let version = match check.version_changed {
        Some(true) => "changed",
        Some(false) => "same",
        None => "unknown",
    };
    let latest = if check.latest_pkgver.is_empty() {
        "-".to_string()
    } else if check.latest_pkgrel.is_empty() {
        check.latest_pkgver.clone()
    } else {
        format!("{}-{}", check.latest_pkgver, check.latest_pkgrel)
    };
    println!(
        "{}\t{}\tstatus={}\tinstalled={}\tlatest={}\tpkgbuild_changed={}\tversion={}",
        check.id,
        check.source,
        check.status,
        if check.installed_version.is_empty() {
            "-"
        } else {
            &check.installed_version
        },
        latest,
        changed,
        version
    );
    if !check.note.is_empty() {
        println!("  note: {}", check.note);
    }
    if let Some(err) = &check.error {
        println!("  error: {err}");
    }
}

fn require_one<'a>(positionals: &'a [String], name: &str) -> Result<&'a str, String> {
    match positionals {
        [only] => Ok(only.as_str()),
        _ => Err(format!("{name} 需要恰好一个路径参数")),
    }
}

fn run_local(args: &[&str], json: bool) -> Result<(), String> {
    let sub = args[0];
    let mut positionals: Vec<String> = Vec::new();
    let mut id: Option<String> = None;
    let mut source: Option<String> = None;
    let mut upstream: Option<String> = None;
    let mut status: Option<String> = None;
    let mut installed_version: Option<String> = None;
    let mut artifact_sha256: Option<String> = None;
    let mut reviewed = false;
    let mut dry_run = false;
    let mut offline = false;
    let mut git_ref: Option<String> = None;
    let mut index = 1usize;
    while index < args.len() {
        match args[index] {
            "--id"
            | "--source"
            | "--upstream"
            | "--status"
            | "--installed-version"
            | "--artifact-sha256"
            | "--ref" => {
                let flag = args[index];
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| format!("{flag} 需要一个值"))?
                    .to_string();
                match flag {
                    "--id" => id = Some(value),
                    "--source" => source = Some(value),
                    "--upstream" => upstream = Some(value),
                    "--status" => status = Some(value),
                    "--installed-version" => installed_version = Some(value),
                    "--artifact-sha256" => artifact_sha256 = Some(value),
                    "--ref" => git_ref = Some(value),
                    _ => unreachable!(),
                }
            }
            "--reviewed" => reviewed = true,
            "--dry-run" => dry_run = true,
            "--offline" => offline = true,
            other if other.starts_with("--") => {
                return Err(format!("未知选项：{other}"));
            }
            other => positionals.push(other.to_string()),
        }
        index += 1;
    }
    match sub {
        "list" => {
            let manifest = local::load()?;
            let path = local::manifest_path()?;
            if json {
                let items = manifest
                    .packages
                    .iter()
                    .map(local_package_json)
                    .collect::<Vec<_>>()
                    .join(",");
                println!(
                    "{{\"path\":{},\"version\":{},\"packages\":[{}]}}",
                    json_escape(&path.display().to_string()),
                    manifest.version,
                    items
                );
            } else if manifest.packages.is_empty() {
                println!("没有本地构建条目：{}", path.display());
            } else {
                for pkg in &manifest.packages {
                    print_local_package_line(pkg);
                }
            }
            Ok(())
        }
        "show" => {
            let target = match positionals.as_slice() {
                [one] => one.as_str(),
                _ => return Err("local show 需要恰好一个条目 ID".into()),
            };
            let manifest = local::load()?;
            let pkg = manifest
                .find(target)
                .ok_or_else(|| format!("未知本地条目：{target}"))?;
            if json {
                println!("{}", local_package_json(pkg));
            } else {
                print_local_package_plain(pkg);
            }
            Ok(())
        }
        "validate" => {
            let manifest = local::load()?;
            if !json {
                println!("OK（{} 个本地条目）", manifest.packages.len());
            }
            Ok(())
        }
        "path" => {
            println!("{}", local::manifest_path()?.display());
            Ok(())
        }
        "review" => {
            let path = require_one(&positionals, "local review")?;
            let info = local::review_pkgbuild(std::path::Path::new(path))?;
            if json {
                println!("{}", pkgbuild_info_json(&info));
            } else {
                print_pkgbuild_info_plain(&info);
            }
            Ok(())
        }
        "record" => {
            let path = require_one(&positionals, "local record")?;
            let id = id.ok_or("local record 需要 --id")?;
            let info = local::review_pkgbuild(std::path::Path::new(path))?;
            let mut manifest = local::load()?;
            let existing = manifest.find(&id).cloned();
            let package = LocalPackage {
                id: id.clone(),
                name: existing
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| info.pkgbase.clone()),
                description: existing
                    .as_ref()
                    .map(|p| p.description.clone())
                    .unwrap_or_default(),
                source: source
                    .or_else(|| existing.as_ref().map(|p| p.source.clone()))
                    .unwrap_or_else(|| "local".into()),
                upstream: upstream
                    .or_else(|| existing.as_ref().map(|p| p.upstream.clone()))
                    .unwrap_or_default(),
                pkgbase: info.pkgbase.clone(),
                pkgbuild_sha256: info.sha256.clone(),
                artifact_sha256: artifact_sha256
                    .or_else(|| existing.as_ref().map(|p| p.artifact_sha256.clone()))
                    .unwrap_or_default(),
                installed_version: installed_version
                    .or_else(|| existing.as_ref().map(|p| p.installed_version.clone()))
                    .unwrap_or_default(),
                status: status
                    .or_else(|| existing.as_ref().map(|p| p.status.clone()))
                    .unwrap_or_else(|| "review".into()),
                checked_at: existing.map(|p| p.checked_at).unwrap_or_default(),
            };
            local::validate_package(&package)?;
            manifest.upsert(package.clone());
            let manifest_file = manifest.save()?;
            let snapshot = local::save_review_snapshot(&id, std::path::Path::new(path))?;
            if json {
                println!(
                    "{{\"path\":{},\"snapshot\":{},\"package\":{}}}",
                    json_escape(&manifest_file.display().to_string()),
                    json_escape(&snapshot.display().to_string()),
                    local_package_json(&package)
                );
            } else {
                println!("recorded {} -> {}", package.id, manifest_file.display());
                println!("reviewed snapshot -> {}", snapshot.display());
                print_local_package_plain(&package);
            }
            Ok(())
        }
        "remove" => {
            let target = match positionals.as_slice() {
                [one] => one.as_str(),
                _ => return Err("local remove 需要恰好一个条目 ID".into()),
            };
            let mut manifest = local::load()?;
            let removed = manifest
                .remove(target)
                .ok_or_else(|| format!("未知本地条目：{target}"))?;
            let manifest_file = manifest.save()?;
            local::remove_review_snapshot(&removed.id)?;
            if json {
                println!(
                    "{{\"path\":{},\"removed\":{}}}",
                    json_escape(&manifest_file.display().to_string()),
                    local_package_json(&removed)
                );
            } else {
                println!("removed {} from {}", removed.id, manifest_file.display());
            }
            Ok(())
        }
        "check-updates" => {
            let checks = local::check_updates()?;
            let had_error = checks.iter().any(|c| c.error.is_some());
            if json {
                let items = checks
                    .iter()
                    .map(update_check_json)
                    .collect::<Vec<_>>()
                    .join(",");
                println!("{{\"entries\":[{}]}}", items);
            } else {
                for check in &checks {
                    print_update_check_plain(check);
                }
            }
            if had_error {
                return Err("部分条目更新检查失败".into());
            }
            Ok(())
        }
        "fetch-aur" => {
            let pkgbase = require_one(&positionals, "local fetch-aur")?;
            let result = local::fetch_aur(pkgbase)?;
            if json {
                println!("{}", fetch_result_json(&result));
            } else {
                print_fetch_result_plain(&result);
            }
            Ok(())
        }
        "fetch-github" => {
            let repo = require_one(&positionals, "local fetch-github")?;
            let result = local::fetch_github(repo, git_ref.as_deref())?;
            if json {
                println!("{}", fetch_result_json(&result));
            } else {
                print_fetch_result_plain(&result);
            }
            Ok(())
        }
        "diff" => {
            let path = require_one(&positionals, "local diff")?;
            let id = id.ok_or("local diff 需要 --id")?;
            let diff = local::diff_reviewed(&id, std::path::Path::new(path))?;
            if json {
                println!(
                    "{{\"id\":{},\"identical\":{},\"reviewed_sha256\":{},\"current_sha256\":{},\"diff\":{}}}",
                    json_escape(&diff.id),
                    diff.identical,
                    json_escape(&diff.reviewed_sha256),
                    json_escape(&diff.current_sha256),
                    json_escape(&diff.diff)
                );
            } else if diff.identical {
                println!(
                    "no changes since reviewed snapshot ({})",
                    diff.reviewed_sha256
                );
            } else {
                print!("{}", diff.diff);
            }
            Ok(())
        }
        "install" => {
            let target = match positionals.as_slice() {
                [one] => one.as_str(),
                _ => return Err("local install 需要恰好一个条目 ID".into()),
            };
            let result = local::install_local(target, dry_run)?;
            if json {
                println!("{}", install_result_json(&result));
            } else {
                for artifact in &result.artifacts {
                    println!(
                        "artifact: {} sha256={} size={}",
                        artifact.path,
                        artifact.sha256,
                        format_size(artifact.size)
                    );
                }
                for pkg in &result.preview {
                    println!("package: {} {}", pkg.name, pkg.version);
                }
                if result.dry_run {
                    println!("dry-run command: {}", result.command.join(" "));
                } else if result.installed {
                    println!("installed {}", result.id);
                }
            }
            Ok(())
        }
        "build" => {
            let path = require_one(&positionals, "local build")?;
            let id = id.ok_or("local build 需要 --id")?;
            let result =
                local::build_pkgbuild(std::path::Path::new(path), &id, reviewed, dry_run, offline)?;
            if json {
                println!("{}", build_result_json(&result));
            } else if result.dry_run {
                println!("dry-run work_dir: {}", result.work_dir);
                println!("command: {}", result.command.join(" "));
            } else {
                println!("work_dir: {}", result.work_dir);
                for artifact in &result.artifacts {
                    println!(
                        "{}\t{}\t{}",
                        artifact.path,
                        artifact.sha256,
                        format_size(artifact.size)
                    );
                }
            }
            Ok(())
        }
        other => Err(format!("未知 local 子命令：{other}")),
    }
}

fn print_local_package_plain(pkg: &LocalPackage) {
    println!("id: {}", pkg.id);
    println!("name: {}", pkg.name);
    if !pkg.description.is_empty() {
        println!("description: {}", pkg.description);
    }
    println!("source: {}", pkg.source);
    if !pkg.upstream.is_empty() {
        println!("upstream: {}", pkg.upstream);
    }
    if !pkg.pkgbase.is_empty() {
        println!("pkgbase: {}", pkg.pkgbase);
    }
    println!("status: {}", pkg.status);
    if !pkg.installed_version.is_empty() {
        println!("installed_version: {}", pkg.installed_version);
    }
    if !pkg.pkgbuild_sha256.is_empty() {
        println!("pkgbuild_sha256: {}", pkg.pkgbuild_sha256);
    }
    if !pkg.artifact_sha256.is_empty() {
        println!("artifact_sha256: {}", pkg.artifact_sha256);
    }
    if !pkg.checked_at.is_empty() {
        println!("checked_at: {}", pkg.checked_at);
    }
}

fn print_info_plain(app: &App, infos: &Result<Vec<PackageInfo>, String>) {
    println!("id: {}", app.id);
    println!("name: {}", app.name);
    println!("description: {}", app.description);
    println!("provides: {}", app.provides);
    println!("source: {}", app.source);
    println!("packages: {}", app.packages.join(" "));
    println!("pending: {}", app.pending);
    println!("recommended: {}", app.recommended);
    match infos {
        Ok(list) => {
            for info in list {
                println!(
                    "package: {}/{} {} · 下载 {} · 安装 {}{}",
                    info.repository,
                    info.name,
                    info.version,
                    info.download_size
                        .map(format_size)
                        .unwrap_or_else(|| "未知".into()),
                    info.installed_size
                        .map(format_size)
                        .unwrap_or_else(|| "未知".into()),
                    if info.licenses.is_empty() {
                        String::new()
                    } else {
                        format!(" · 许可 {}", info.licenses.join(", "))
                    }
                );
                if !info.depends.is_empty() {
                    println!("depends: {}", info.depends.join(" "));
                }
                if !info.url.is_empty() {
                    println!("url: {}", info.url);
                }
            }
        }
        Err(err) => println!("metadata_error: {err}"),
    }
}

fn print_preview_plain(preview: &TransactionPreview) {
    if preview.packages.is_empty() {
        println!("没有需要安装的软件包（已安装或无需变更）。");
        return;
    }
    for pkg in &preview.packages {
        println!(
            "{}/{}\t{}\t{}",
            pkg.repository,
            pkg.name,
            pkg.version,
            pkg.download_size
                .map(format_size)
                .unwrap_or_else(|| "大小未知".into())
        );
    }
    println!(
        "共 {} 个包，下载 {}",
        preview.packages.len(),
        format_size(preview.total_download_size)
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorChoice {
    Auto,
    Never,
    Always,
}

fn parse_color_choice(value: &str) -> Result<ColorChoice, String> {
    match value {
        "auto" => Ok(ColorChoice::Auto),
        "never" => Ok(ColorChoice::Never),
        "always" => Ok(ColorChoice::Always),
        other => Err(format!("未知颜色模式：{other}（可用 auto|never|always）")),
    }
}

fn terminal_width() -> usize {
    if let Ok(cols) = std::env::var("COLUMNS") {
        if let Ok(width) = cols.trim().parse::<usize>() {
            if width > 0 {
                return width;
            }
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    unsafe {
        #[repr(C)]
        struct Winsize {
            ws_row: u16,
            ws_col: u16,
            ws_xpixel: u16,
            ws_ypixel: u16,
        }
        unsafe extern "C" {
            fn ioctl(fd: i32, request: u64, ...) -> i32;
        }
        let mut ws = Winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let request: u64 = if cfg!(target_os = "macos") {
            0x4008_7468
        } else {
            0x5413
        };
        if ioctl(1, request, &mut ws as *mut Winsize) == 0 && ws.ws_col > 0 {
            return ws.ws_col as usize;
        }
    }
    80
}

fn locale_is_utf8() -> bool {
    for key in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() {
                let lower = value.to_ascii_lowercase();
                return lower.contains("utf-8") || lower.contains("utf8");
            }
        }
    }
    true
}

fn tool_available(env_key: &str, program: &str) -> bool {
    if let Some(value) = std::env::var_os(env_key) {
        PathBuf::from(value).is_file()
    } else {
        executable_on_path(program)
    }
}

fn package_db_info() -> (PathBuf, bool, usize) {
    let path = std::env::var_os("MOTE_PACMAN_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/pacman/local"));
    let Ok(entries) = std::fs::read_dir(&path) else {
        return (path, false, 0);
    };
    let count = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir() && entry.path().join("desc").is_file())
        .count();
    (path, true, count)
}

fn fields_json(fields: &[(String, String)]) -> String {
    format!(
        "[{}]",
        fields
            .iter()
            .map(|(name, value)| format!(
                "{{\"name\":{},\"value\":{}}}",
                json_escape(name),
                json_escape(value)
            ))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn status_snapshot(c: &Catalog) -> (Vec<(String, String)>, bool) {
    let (db_path, db_ok, db_count) = package_db_info();
    let fields = vec![
        (
            "软件包数据库".to_string(),
            if db_ok {
                format!("可读取 · {db_count} 个本地包")
            } else {
                format!("无法读取 {}", db_path.display())
            },
        ),
        (
            "Mote 目录".to_string(),
            format!(
                "{} 个应用 · {} 项推荐",
                c.apps().len(),
                c.recommended_ids().len()
            ),
        ),
        (
            "配置 CLI".to_string(),
            if tool_available("MOTE_CONFIG_BIN", "mote-config") {
                "mote-config 可用".to_string()
            } else {
                "未找到 mote-config".to_string()
            },
        ),
        (
            "会话控制".to_string(),
            if tool_available("MOTE_SESSION_CONTROL_BIN", "mote-session-control") {
                "mote-session-control 可用".to_string()
            } else {
                "未找到 mote-session-control".to_string()
            },
        ),
        (
            "硬件诊断".to_string(),
            if tool_available("MOTE_HW_DIAG_BIN", "mote-hw-diag") {
                "mote-hw-diag 可用".to_string()
            } else {
                "未找到 mote-hw-diag".to_string()
            },
        ),
    ];
    (fields, db_ok)
}

fn read_u64_field(text: &str, key: &str) -> Option<u64> {
    let mut value = None;
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        value = rest
            .split_whitespace()
            .next()
            .and_then(|part| part.parse::<u64>().ok());
    }
    value
}

fn performance_snapshot() -> Result<(Vec<(String, String)>, bool, Vec<String>, u64, u64, f64), String> {
    let proc_root = std::env::var_os("MOTE_PROC_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/proc"));
    let meminfo = std::fs::read_to_string(proc_root.join("meminfo"))
        .map_err(|err| format!("无法读取 {}：{err}", proc_root.join("meminfo").display()))?;
    let total_kb = read_u64_field(&meminfo, "MemTotal")
        .ok_or("meminfo 缺少 MemTotal")?;
    let available_kb = read_u64_field(&meminfo, "MemAvailable")
        .ok_or("meminfo 缺少 MemAvailable")?;
    let total = total_kb.saturating_mul(1024);
    let available = available_kb.saturating_mul(1024);
    let loadavg = std::fs::read_to_string(proc_root.join("loadavg"))
        .map_err(|err| format!("无法读取 {}：{err}", proc_root.join("loadavg").display()))?;
    let load_1m = loadavg
        .split_whitespace()
        .next()
        .and_then(|value| value.parse::<f64>().ok())
        .ok_or("loadavg 无法解析")?;
    let measure = tool_available("MOTE_MEASURE_SESSION_BIN", "measure-session");
    let mut warnings = vec!["基础只读快照，不是性能预算或回归成绩".to_string()];
    if !measure {
        warnings.push("未找到 measure-session，未执行会话采样".to_string());
    }
    let fields = vec![
        ("内存总量".to_string(), format_size(total)),
        ("可用内存".to_string(), format_size(available)),
        ("1 分钟负载".to_string(), format!("{load_1m:.2}")),
        (
            "会话测量工具".to_string(),
            if measure {
                "measure-session 可用".to_string()
            } else {
                "未找到 measure-session".to_string()
            },
        ),
    ];
    Ok((fields, measure, warnings, total, available, load_1m))
}

fn performance_json(fields: &[(String, String)], total: u64, available: u64, load_1m: f64, measure: bool) -> String {
    format!(
        "{{\"fields\":{},\"memory_total_bytes\":{},\"memory_available_bytes\":{},\"load_1m\":{:.2},\"measure_session\":{}}}",
        fields_json(fields),
        total,
        available,
        load_1m,
        measure
    )
}

fn executable_on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

fn tool_check(name: &str, env_key: &str, program: &str) -> CheckRow {
    let available = if let Some(value) = std::env::var_os(env_key) {
        PathBuf::from(value).is_file()
    } else {
        executable_on_path(program)
    };
    if available {
        CheckRow {
            name: name.to_string(),
            status: CheckStatus::Ok,
            detail: format!("{program} 可用"),
        }
    } else {
        CheckRow {
            name: name.to_string(),
            status: CheckStatus::Untested,
            detail: format!("未找到 {program}"),
        }
    }
}

fn doctor_checks(c: &Catalog) -> Vec<CheckRow> {
    let db = std::env::var_os("MOTE_PACMAN_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/pacman/local"));
    let db_ok = std::fs::read_dir(&db).is_ok();
    vec![
        CheckRow {
            name: "软件包数据库".to_string(),
            status: if db_ok { CheckStatus::Ok } else { CheckStatus::Warn },
            detail: if db_ok {
                "可读取".to_string()
            } else {
                format!("无法读取 {}", db.display())
            },
        },
        CheckRow {
            name: "Mote 目录".to_string(),
            status: CheckStatus::Ok,
            detail: format!("{} 个应用", c.apps().len()),
        },
        tool_check("配置 CLI", "MOTE_CONFIG_BIN", "mote-config"),
        tool_check("会话控制", "MOTE_SESSION_CONTROL_BIN", "mote-session-control"),
        tool_check("硬件诊断", "MOTE_HW_DIAG_BIN", "mote-hw-diag"),
    ]
}

fn doctor_check_json(check: &CheckRow) -> String {
    format!(
        "{{\"name\":{},\"status\":{},\"detail\":{}}}",
        json_escape(&check.name),
        json_escape(check.status.as_str()),
        json_escape(&check.detail)
    )
}

fn doctor_json(checks: &[CheckRow]) -> String {
    format!(
        "{{\"checks\":[{}]}}",
        checks.iter().map(doctor_check_json).collect::<Vec<_>>().join(",")
    )
}

fn run_external(
    env_key: &str,
    default_program: &str,
    label: &str,
    args: &[&str],
    json: bool,
) -> Result<(), String> {
    let program = std::env::var_os(env_key)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default_program));
    let mut command = Command::new(&program);
    command.args(args);
    if json {
        command.arg("--json");
    }
    let status = command
        .status()
        .map_err(|err| format!("无法运行 {label}（{}）：{err}", program.display()))?;
    if status.success() {
        Ok(())
    } else {
        std::process::exit(status.code().unwrap_or(1));
    }
}

fn run_doctor(c: &Catalog, json: bool, render_opts: &RenderOptions) -> Result<(), String> {
    let checks = doctor_checks(c);
    if json {
        println!("{}", doctor_json(&checks));
    } else if render_opts.interactive {
        print!("{}", render::render_doctor(&checks, render_opts));
    } else {
        print!("{}", render::render_doctor_plain(&checks));
    }
    Ok(())
}

fn run_external_raw(
    env_key: &str,
    default_program: &str,
    label: &str,
    args: &[&str],
) -> Result<(), String> {
    let program = std::env::var_os(env_key)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default_program));
    let status = Command::new(&program)
        .args(args)
        .status()
        .map_err(|err| format!("无法运行 {label}（{}）：{err}", program.display()))?;
    if status.success() {
        Ok(())
    } else {
        std::process::exit(status.code().unwrap_or(1));
    }
}

fn parse_history_args(args: &[&str]) -> Result<usize, String> {
    let mut limit = 20usize;
    let mut index = 0usize;
    while index < args.len() {
        let arg = args[index];
        let value = if arg == "--limit" {
            index += 1;
            args.get(index)
                .ok_or("history --limit 需要一个数字")?
                .to_string()
        } else if let Some(value) = arg.strip_prefix("--limit=") {
            value.to_string()
        } else {
            return Err(format!("history 未知选项：{arg}"));
        };
        limit = value
            .parse::<usize>()
            .map_err(|_| format!("无效的历史条数：{value}"))?;
        if limit == 0 {
            return Err("历史条数必须大于 0".into());
        }
        if limit > 1000 {
            return Err("历史条数最多 1000".into());
        }
        index += 1;
    }
    Ok(limit)
}

fn parse_pacman_history(text: &str, limit: usize) -> Vec<HistoryEvent> {
    let mut events = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((timestamp_part, rest)) = line.split_once("] [ALPM] ") else {
            continue;
        };
        let timestamp = timestamp_part.trim_start_matches('[').trim().to_string();
        let Some((action_token, package_part)) = rest.split_once(' ') else {
            continue;
        };
        let action = match action_token {
            "installed" | "upgraded" | "downgraded" | "reinstalled" | "removed" => action_token,
            _ => continue,
        };
        let package_part = package_part.trim();
        let (name, detail) = if let Some(open) = package_part.find(" (") {
            (
                package_part[..open].trim(),
                package_part[open + 2..]
                    .trim_end_matches(')')
                    .trim(),
            )
        } else {
            (package_part, "")
        };
        if name.is_empty() {
            continue;
        }
        events.push(HistoryEvent {
            timestamp,
            action: action.to_string(),
            name: name.to_string(),
            detail: detail.to_string(),
        });
    }
    events.reverse();
    events.truncate(limit);
    events
}

fn history_event_json(event: &HistoryEvent) -> String {
    format!(
        "{{\"timestamp\":{},\"action\":{},\"name\":{},\"detail\":{}}}",
        json_escape(&event.timestamp),
        json_escape(&event.action),
        json_escape(&event.name),
        json_escape(&event.detail)
    )
}

fn history_json(events: &[HistoryEvent]) -> String {
    format!(
        "{{\"events\":[{}]}}",
        events.iter().map(history_event_json).collect::<Vec<_>>().join(",")
    )
}

fn read_history(limit: usize) -> Result<Vec<HistoryEvent>, String> {
    let path = std::env::var_os("MOTE_PACMAN_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/log/pacman.log"));
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(parse_pacman_history(&text, limit)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(format!("无法读取 pacman 日志 {}：{err}", path.display())),
    }
}

fn run_history(args: &[&str], json: bool, render_opts: &RenderOptions) -> Result<(), String> {
    let limit = parse_history_args(args)?;
    let events = read_history(limit)?;
    if json {
        println!("{}", history_json(&events));
    } else if render_opts.interactive {
        print!("{}", render::render_history(&events, render_opts));
    } else {
        print!("{}", render::render_history_plain(&events));
    }
    Ok(())
}

fn is_root() -> bool {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() == 0 }
}

fn pacman_bin() -> PathBuf {
    std::env::var_os("MOTE_PACMAN_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/bin/pacman"))
}

fn parse_action_args(args: &[&str], command: &str) -> Result<(bool, Vec<String>), String> {
    let mut preview = false;
    let mut items = Vec::new();
    for arg in args {
        match *arg {
            "--preview" => preview = true,
            value if value.starts_with("--") => {
                return Err(format!("{command} 未知选项：{value}"));
            }
            value => items.push(value.to_string()),
        }
    }
    Ok((preview, items))
}

fn valid_package_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "-+._@".contains(ch))
}

fn resolve_remove_targets(c: &Catalog, items: &[String]) -> Result<Vec<String>, String> {
    let mut targets = Vec::new();
    for item in items {
        if let Some(app) = c.find(item) {
            for package in &app.packages {
                if !targets.contains(package) {
                    targets.push(package.clone());
                }
            }
        } else {
            if !valid_package_name(item) {
                return Err(format!("无效的软件包名：{item}"));
            }
            if !targets.contains(item) {
                targets.push(item.clone());
            }
        }
    }
    if targets.is_empty() {
        return Err("remove 需要至少一个应用 ID 或软件包名".into());
    }
    Ok(targets)
}

fn parse_upgrades_output(text: &str) -> Result<Vec<UpgradeEntry>, String> {
    let mut upgrades = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let Some((name, rest)) = line.split_once(' ') else {
            return Err(format!("无法解析 pacman -Qu 输出：{line}"));
        };
        let Some((old_version, new_version)) = rest.split_once(" -> ") else {
            return Err(format!("无法解析 pacman -Qu 输出：{line}"));
        };
        upgrades.push(UpgradeEntry {
            name: name.to_string(),
            old_version: old_version.trim().to_string(),
            new_version: new_version.trim().to_string(),
        });
    }
    Ok(upgrades)
}

fn preview_upgrades() -> Result<Vec<UpgradeEntry>, String> {
    let output = Command::new(pacman_bin())
        .args(["-Qu"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("无法运行 pacman：{err}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return parse_upgrades_output(&stdout);
    }
    if stdout.trim().is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.trim().is_empty() {
            return Ok(Vec::new());
        }
        return Err(format!("pacman -Qu 预检失败：{}", stderr.trim()));
    }
    parse_upgrades_output(&stdout)
}

fn upgrades_json(upgrades: &[UpgradeEntry]) -> String {
    let items = upgrades
        .iter()
        .map(|entry| {
            format!(
                "{{\"name\":{},\"old_version\":{},\"new_version\":{}}}",
                json_escape(&entry.name),
                json_escape(&entry.old_version),
                json_escape(&entry.new_version)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"upgrades\":[{items}]}}")
}

fn run_privileged_pacman(args: &[String]) -> Result<(), String> {
    let mut command = if is_root() {
        let mut command = Command::new("/usr/bin/pacman");
        command.args(args);
        command
    } else {
        let pkexec = std::env::var_os("MOTE_PKEXEC_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/bin/pkexec"));
        let mut command = Command::new(pkexec);
        command
            .arg("--disable-internal-agent")
            .arg("/usr/bin/pacman")
            .args(args);
        command
    };
    let status = command
        .status()
        .map_err(|err| format!("无法启动 pacman 或授权：{err}"))?;
    if status.success() {
        Ok(())
    } else if matches!(status.code(), Some(126 | 127)) {
        Err("未获得管理员授权（已取消或 polkit 不可用）".into())
    } else {
        Err(format!("pacman 事务失败（退出码 {:?}）", status.code()))
    }
}

fn v1_command_label(args: &[&str]) -> String {
    if args.first() == Some(&"providers") && args.get(1) == Some(&"list") {
        "providers list".to_string()
    } else {
        args.first().copied().unwrap_or("motectl").to_string()
    }
}

fn v1_error_with_state(
    command: &str,
    code: &str,
    message: &str,
    exit_code: i32,
    retryable: bool,
    write_state: &str,
) -> (String, i32) {
    let out = format!(
        "{{\"schema\":\"motectl/v1\",\"command\":{},\"status\":\"error\",\"data\":null,\"warnings\":[],\"error\":{{\"code\":{},\"message\":{},\"retryable\":{},\"write_state\":{}}},\"exit_code\":{}}}\n",
        json_escape(command),
        json_escape(code),
        json_escape(message),
        retryable,
        json_escape(write_state),
        exit_code
    );
    (out, exit_code)
}

fn v1_error(command: &str, code: &str, message: &str, exit_code: i32, retryable: bool) -> (String, i32) {
    v1_error_with_state(command, code, message, exit_code, retryable, "none")
}

fn v1_ok(command: &str, data: &str) -> (String, i32) {
    let out = format!(
        "{{\"schema\":\"motectl/v1\",\"command\":{},\"status\":\"ok\",\"data\":{},\"warnings\":[],\"error\":null,\"exit_code\":0}}\n",
        json_escape(command),
        data
    );
    (out, 0)
}

fn v1_partial(
    command: &str,
    data: &str,
    warnings: &[(&str, String)],
    exit_code: i32,
) -> (String, i32) {
    let warnings = warnings
        .iter()
        .map(|(code, message)| {
            format!(
                "{{\"code\":{},\"message\":{}}}",
                json_escape(code),
                json_escape(message)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let out = format!(
        "{{\"schema\":\"motectl/v1\",\"command\":{},\"status\":\"partial\",\"data\":{},\"warnings\":[{}],\"error\":null,\"exit_code\":{}}}\n",
        json_escape(command),
        data,
        warnings,
        exit_code
    );
    (out, exit_code)
}

fn v1_map_error(command: &str, message: &str) -> (String, i32) {
    if message.contains("未知应用") || message.contains("未知本地条目") {
        v1_error(command, "NOT_FOUND", message, 3, false)
    } else if message.contains("待验证") {
        v1_error(command, "UNVERIFIED", message, 1, false)
    } else if message.contains("重复")
        || message.contains("过多")
        || message.contains("需要")
        || message.contains("未知选项")
    {
        v1_error(command, "INVALID_ARGUMENT", message, 2, false)
    } else {
        v1_error(command, "BACKEND_ERROR", message, 7, true)
    }
}

fn app_list_json(apps: &[App]) -> String {
    format!(
        "{{\"items\":[{}]}}",
        apps.iter().map(app_json).collect::<Vec<_>>().join(",")
    )
}

fn run_v1_external(
    command: &str,
    env_key: &str,
    default_program: &str,
    args: &[&str],
    mutating: bool,
) -> (String, i32) {
    let program = std::env::var_os(env_key)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default_program));
    let mut child_args = args.to_vec();
    child_args.push("--json");
    let output = match Command::new(&program)
        .args(&child_args)
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => output,
        Err(err) => {
            return v1_error(
                command,
                "BACKEND_ERROR",
                &format!("无法运行 {default_program}（{}）：{err}", program.display()),
                7,
                true,
            )
        }
    };
    let code = output.status.code().unwrap_or(1);
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        let data = if stdout.is_empty() {
            "null".to_string()
        } else if (stdout.starts_with('{') && stdout.ends_with('}'))
            || (stdout.starts_with('[') && stdout.ends_with(']'))
        {
            stdout
        } else {
            json_escape(&stdout)
        };
        return v1_ok(command, &data);
    }
    let message = if stderr.is_empty() {
        format!("{default_program} 失败（退出码 {code}）")
    } else {
        stderr.lines().next().unwrap_or("").to_string()
    };
    let (error_code, exit_code, retryable) = match code {
        126 | 127 => ("AUTHORIZATION_REQUIRED", 6, false),
        2 => ("INVALID_ARGUMENT", 2, false),
        _ => ("OWNER_FAILED", 7, true),
    };
    let write_state = if mutating { "unknown" } else { "none" };
    v1_error_with_state(
        command,
        error_code,
        &message,
        exit_code,
        retryable,
        write_state,
    )
}

fn run_v1(args: &[&str], c: &Catalog) -> (String, i32) {
    match args {
        ["providers", "list"] => v1_ok("providers list", &app_list_json(c.apps())),
        ["search"] => v1_ok(
            "search",
            &app_list_json(&c.apps().iter().cloned().collect::<Vec<_>>()),
        ),
        ["search", q] => v1_ok(
            "search",
            &app_list_json(&c.search(q).cloned().collect::<Vec<_>>()),
        ),
        ["info", id] => {
            let Some(app) = c.find(id) else {
                return v1_error("info", "NOT_FOUND", "未知应用", 3, false);
            };
            let specs = if app.pending {
                Vec::new()
            } else {
                match c.plan(id) {
                    Ok(specs) => specs,
                    Err(err) => return v1_map_error("info", &err),
                }
            };
            let infos = if specs.is_empty() {
                Ok(Vec::new())
            } else {
                package_infos(&specs)
            };
            match infos {
                Ok(list) => {
                    let metadata = list
                        .iter()
                        .map(package_info_json)
                        .collect::<Vec<_>>()
                        .join(",");
                    let data = format!(
                        "{{\"app\":{},\"metadata\":[{}],\"metadata_error\":null}}",
                        app_json(app),
                        metadata
                    );
                    v1_ok("info", &data)
                }
                Err(err) => {
                    let data = format!(
                        "{{\"app\":{},\"metadata\":null,\"metadata_error\":{}}}",
                        app_json(app),
                        json_escape(&err)
                    );
                    v1_partial(
                        "info",
                        &data,
                        &[("METADATA_UNAVAILABLE", err)],
                        4,
                    )
                }
            }
        }
        ["plan", ids @ ..] if !ids.is_empty() => {
            let ids: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
            match c.plan_many(&ids) {
                Ok(specs) => v1_ok(
                    "plan",
                    &format!("{{\"specs\":{}}}", json_string_list(&specs)),
                ),
                Err(err) => v1_map_error("plan", &err),
            }
        }
        ["preview", ids @ ..] if !ids.is_empty() => {
            let ids: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
            let specs = match c.plan_many(&ids) {
                Ok(specs) => specs,
                Err(err) => return v1_map_error("preview", &err),
            };
            let preview = match preview_install(&specs) {
                Ok(preview) => preview,
                Err(err) => return v1_error("preview", "BACKEND_ERROR", &err, 7, true),
            };
            let data = format!(
                "{{\"specs\":{},\"preview\":{}}}",
                json_string_list(&specs),
                preview_json(&preview)
            );
            v1_ok("preview", &data)
        }
        ["install", rest @ ..] => {
            let (preview_only, items) = match parse_action_args(rest, "install") {
                Ok(value) => value,
                Err(err) => return v1_error("install", "INVALID_ARGUMENT", &err, 2, false),
            };
            if items.is_empty() {
                return v1_error("install", "INVALID_ARGUMENT", "install 需要至少一个应用 ID", 2, false);
            }
            let specs = match c.plan_many(&items) {
                Ok(specs) => specs,
                Err(err) => return v1_map_error("install", &err),
            };
            let preview = match preview_install(&specs) {
                Ok(preview) => preview,
                Err(err) => return v1_error("install", "BACKEND_ERROR", &err, 7, true),
            };
            if !preview_only {
                return v1_error(
                    "install",
                    "INTERACTION_REQUIRED",
                    "安装需要交互终端确认；--format=json-v1 仅支持 --preview",
                    6,
                    false,
                );
            }
            let data = format!(
                "{{\"specs\":{},\"preview\":{}}}",
                json_string_list(&specs),
                preview_json(&preview)
            );
            v1_ok("install", &data)
        }
        ["remove", rest @ ..] => {
            let (preview_only, items) = match parse_action_args(rest, "remove") {
                Ok(value) => value,
                Err(err) => return v1_error("remove", "INVALID_ARGUMENT", &err, 2, false),
            };
            if items.is_empty() {
                return v1_error("remove", "INVALID_ARGUMENT", "remove 需要至少一个目标", 2, false);
            }
            let targets = match resolve_remove_targets(c, &items) {
                Ok(targets) => targets,
                Err(err) => return v1_error("remove", "INVALID_ARGUMENT", &err, 2, false),
            };
            let preview = match preview_remove(&targets) {
                Ok(preview) => preview,
                Err(err) => return v1_error("remove", "BACKEND_ERROR", &err, 7, true),
            };
            if !preview_only {
                return v1_error(
                    "remove",
                    "INTERACTION_REQUIRED",
                    "移除需要交互终端确认；--format=json-v1 仅支持 --preview",
                    6,
                    false,
                );
            }
            let data = format!(
                "{{\"targets\":{},\"preview\":{}}}",
                json_string_list(&targets),
                preview_json(&preview)
            );
            v1_ok("remove", &data)
        }
        ["update", rest @ ..] => {
            let mut preview_only = false;
            for arg in rest {
                match *arg {
                    "--preview" => preview_only = true,
                    other => {
                        return v1_error(
                            "update",
                            "INVALID_ARGUMENT",
                            &format!("update 未知选项：{other}"),
                            2,
                            false,
                        )
                    }
                }
            }
            if !preview_only {
                return v1_error(
                    "update",
                    "INVALID_ARGUMENT",
                    "完整系统升级请使用 pacman -Syu；--format=json-v1 仅支持 --preview",
                    2,
                    false,
                );
            }
            match preview_upgrades() {
                Ok(upgrades) => v1_ok("update", &upgrades_json(&upgrades)),
                Err(err) => v1_error("update", "BACKEND_ERROR", &err, 7, true),
            }
        }
        ["history", rest @ ..] => {
            let limit = match parse_history_args(rest) {
                Ok(limit) => limit,
                Err(err) => {
                    return v1_error("history", "INVALID_ARGUMENT", &err, 2, false)
                }
            };
            match read_history(limit) {
                Ok(events) => v1_ok("history", &history_json(&events)),
                Err(err) => v1_error("history", "BACKEND_ERROR", &err, 7, true),
            }
        }
        ["drivers", "check", ..] => v1_error(
            "drivers",
            "UNSUPPORTED",
            "drivers check 尚未接入 --format=json-v1",
            2,
            false,
        ),
        ["doctor"] => {
            let checks = doctor_checks(c);
            let data = doctor_json(&checks);
            let warnings: Vec<(&str, String)> = checks
                .iter()
                .filter(|check| matches!(check.status, CheckStatus::Warn | CheckStatus::Error))
                .map(|check| {
                    (
                        "CHECK_ISSUE",
                        format!("{}：{}", check.name, check.detail),
                    )
                })
                .collect();
            if warnings.is_empty() {
                v1_ok("doctor", &data)
            } else {
                v1_partial("doctor", &data, &warnings, 4)
            }
        }
        ["config", rest @ ..] => {
            let sub = rest.first().copied().unwrap_or("");
            let mutating = matches!(sub, "set" | "unset") && !rest.contains(&"--dry-run");
            run_v1_external("config", "MOTE_CONFIG_BIN", "mote-config", rest, mutating)
        }
        ["session", rest @ ..] => {
            let sub = rest.first().copied().unwrap_or("");
            let mutating = matches!(sub, "apply" | "recover") && !rest.contains(&"--dry-run");
            run_v1_external(
                "session",
                "MOTE_SESSION_CONTROL_BIN",
                "mote-session-control",
                rest,
                mutating,
            )
        }
        ["recover", rest @ ..] => {
            let mut child_args = Vec::with_capacity(rest.len() + 1);
            child_args.push("recover");
            child_args.extend_from_slice(rest);
            run_v1_external(
                "recover",
                "MOTE_SESSION_CONTROL_BIN",
                "mote-session-control",
                &child_args,
                !rest.contains(&"--dry-run"),
            )
        }
        ["status"] => {
            let (fields, db_ok) = status_snapshot(c);
            let data = format!(
                "{{\"fields\":{},\"package_db_readable\":{}}}",
                fields_json(&fields),
                db_ok
            );
            if db_ok {
                v1_ok("status", &data)
            } else {
                v1_partial(
                    "status",
                    &data,
                    &[("DATABASE_UNAVAILABLE", "无法读取软件包数据库".to_string())],
                    4,
                )
            }
        }
        ["performance"] => match performance_snapshot() {
            Ok((fields, measure, warnings, total, available, load_1m)) => {
                let data = performance_json(&fields, total, available, load_1m, measure);
                if measure {
                    v1_ok("performance", &data)
                } else {
                    let warnings: Vec<(&str, String)> = warnings
                        .into_iter()
                        .map(|warning| ("MEASURE_SESSION_UNAVAILABLE", warning))
                        .collect();
                    v1_partial("performance", &data, &warnings, 4)
                }
            }
            Err(err) => v1_error("performance", "BACKEND_ERROR", &err, 7, true),
        },
        ["local", rest @ ..] if !rest.is_empty() => v1_error(
            "local",
            "UNSUPPORTED",
            "local 子命令尚未接入 --format=json-v1",
            2,
            false,
        ),
        other => v1_error(
            &v1_command_label(other),
            "INVALID_ARGUMENT",
            "未知命令或参数",
            2,
            false,
        ),
    }
}

fn help_text() -> String {
    r#"MOTE  /  命令

查询
  providers list              读取软件目录
  search <关键词>             搜索软件目录
  info <应用 ID>              查看目录与包元数据
  plan <应用 ID>...           解析安装目标
  preview <应用 ID>...        只读事务预览
  history [--limit N]         最近的 pacman 操作历史

变更
  install <应用 ID>... [--preview]  安装（需交互终端确认；预览只读）
  remove <应用 ID|包名>... [--preview]  移除（需交互终端确认；预览只读）
  update --preview            只读预览本地 pacman 索引升级（完整升级用 pacman -Syu）
  config <参数...>            委托 mote-config
  session <参数...>           委托 mote-session-control
  recover [--dry-run]         恢复 last-good（委托 mote-session-control recover）

本地软件
  local list | show | validate | path
  local review | record | diff | remove
  local build | install | fetch-aur | fetch-github | check-updates

诊断
  doctor                      只读系统检查
  status                      只读系统/目录/工具状态
  performance                 只读 /proc 快照（非预算成绩）
  drivers check <参数...>     委托 mote-hw-diag 只读硬件诊断

选项
  --plain                      无装饰文本（兼容旧输出）
  --json                       原有 JSON 输出
  --format=json-v1             单个 motectl/v1 JSON 对象
  --color=auto|never|always    颜色模式
  --ascii                      ASCII 装饰
  --help, -h                   显示帮助
  --version, -V                显示版本
"#.to_string()
}

fn run() -> Result<(), String> {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let mut json = false;
    let mut plain = false;
    let mut json_v1 = false;
    let mut ascii = false;
    let mut color_choice = ColorChoice::Auto;
    let mut args: Vec<&str> = Vec::new();
    let mut index = 0usize;
    while index < raw_args.len() {
        let arg = raw_args[index].as_str();
        match arg {
            "--json" => json = true,
            "--plain" => plain = true,
            "--ascii" => ascii = true,
            "--color" => {
                index += 1;
                let value = raw_args
                    .get(index)
                    .ok_or("--color 需要一个值：auto|never|always")?;
                color_choice = parse_color_choice(value)?;
            }
            value if value.starts_with("--color=") => {
                color_choice = parse_color_choice(&value["--color=".len()..])?;
            }
            "--format" => {
                index += 1;
                let value = raw_args
                    .get(index)
                    .ok_or("--format 需要一个值：json-v1")?;
                if value == "json-v1" {
                    json_v1 = true;
                } else {
                    return Err(format!("未知输出格式：{value}（支持 json-v1）"));
                }
            }
            value if value.starts_with("--format=") => {
                let format = &value["--format=".len()..];
                if format == "json-v1" {
                    json_v1 = true;
                } else {
                    return Err(format!("未知输出格式：{format}（支持 json-v1）"));
                }
            }
            other => args.push(other),
        }
        index += 1;
    }
    if args.len() == 1 && matches!(args[0], "--help" | "-h" | "help") {
        print!("{}", help_text());
        return Ok(());
    }
    if args.len() == 1 && matches!(args[0], "--version" | "-V" | "version") {
        println!("motectl {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if json_v1 && (json || plain) {
        let command = v1_command_label(&args);
        let (out, code) = v1_error(
            &command,
            "INVALID_ARGUMENT",
            "--format=json-v1 不能与 --json 或 --plain 同时使用",
            2,
            false,
        );
        print!("{out}");
        std::process::exit(code);
    }
    if json_v1 {
        let c = Catalog::bundled()?;
        let (out, code) = run_v1(&args, &c);
        print!("{out}");
        if code != 0 {
            std::process::exit(code);
        }
        return Ok(());
    }
    let c = Catalog::bundled()?;
    if json && plain {
        return Err("选项不能同时使用：--json 与 --plain".into());
    }
    let stdout_tty = std::io::stdout().is_terminal();
    let interactive = stdout_tty && !json && !plain;
    let no_color = std::env::var("NO_COLOR")
        .map(|value| !value.is_empty())
        .unwrap_or(false);
    let dumb_term = std::env::var("TERM")
        .map(|value| value == "dumb")
        .unwrap_or(false);
    let color = match color_choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => interactive && !no_color && !dumb_term,
    };
    let render_opts = RenderOptions::new(
        terminal_width(),
        color,
        ascii || !locale_is_utf8(),
        interactive,
    );
    match args.as_slice() {
        ["providers", "list"] | ["search"] => {
            if json {
                let items = c.apps().iter().map(app_json).collect::<Vec<_>>().join(",");
                println!("[{items}]");
            } else if interactive {
                print!("{}", render::render_search(c.apps(), &render_opts));
            } else {
                for app in c.apps() {
                    print_app_line(app);
                }
            }
            Ok(())
        }
        ["search", q] => {
            if json {
                let items = c.search(q).map(app_json).collect::<Vec<_>>().join(",");
                println!("[{items}]");
            } else if interactive {
                let apps: Vec<App> = c.search(q).cloned().collect();
                print!("{}", render::render_search(&apps, &render_opts));
            } else {
                for app in c.search(q) {
                    print_app_line(app);
                }
            }
            Ok(())
        }
        ["info", id] => {
            let app = c.find(id).ok_or("未知应用")?;
            let specs = c.plan(id).unwrap_or_default();
            let infos = if specs.is_empty() {
                Ok(Vec::new())
            } else {
                package_infos(&specs)
            };
            if json {
                let (metadata, error) = match &infos {
                    Ok(list) => (
                        format!(
                            "[{}]",
                            list.iter()
                                .map(package_info_json)
                                .collect::<Vec<_>>()
                                .join(",")
                        ),
                        "null".to_string(),
                    ),
                    Err(err) => ("null".to_string(), json_escape(err)),
                };
                println!(
                    "{{\"app\":{},\"metadata\":{},\"metadata_error\":{}}}",
                    app_json(app),
                    metadata,
                    error
                );
            } else if interactive {
                print!("{}", render::render_info(app, &infos, &render_opts));
            } else {
                print_info_plain(app, &infos);
            }
            Ok(())
        }
        ["plan", ids @ ..] if !ids.is_empty() => {
            let ids: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
            let specs = c.plan_many(&ids)?;
            if json {
                let (preview, error) = match preview_install(&specs) {
                    Ok(preview) => (preview_json(&preview), "null".to_string()),
                    Err(err) => (
                        "null".to_string(),
                        json_escape(err.lines().next().unwrap_or("")),
                    ),
                };
                println!(
                    "{{\"specs\":{},\"preview\":{},\"preview_error\":{}}}",
                    json_string_list(&specs),
                    preview,
                    error
                );
            } else if interactive {
                print!("{}", render::render_plan(&ids, &specs, &render_opts));
            } else {
                println!("仅预览，不执行安装：{}", specs.join(" "));
            }
            Ok(())
        }
        ["preview", ids @ ..] if !ids.is_empty() => {
            let ids: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
            let specs = c.plan_many(&ids)?;
            let preview = preview_install(&specs)?;
            if json {
                println!(
                    "{{\"specs\":{},\"preview\":{}}}",
                    json_string_list(&specs),
                    preview_json(&preview)
                );
            } else if interactive {
                print!("{}", render::render_preview(&preview, &render_opts));
            } else {
                print_preview_plain(&preview);
            }
            Ok(())
        }
        ["config", rest @ ..] => run_external(
            "MOTE_CONFIG_BIN",
            "mote-config",
            "mote-config",
            rest,
            json,
        ),
        ["session", rest @ ..] => run_external(
            "MOTE_SESSION_CONTROL_BIN",
            "mote-session-control",
            "mote-session-control",
            rest,
            json,
        ),
        ["recover", rest @ ..] => {
            let mut child_args = Vec::with_capacity(rest.len() + 1);
            child_args.push("recover");
            child_args.extend_from_slice(rest);
            run_external(
                "MOTE_SESSION_CONTROL_BIN",
                "mote-session-control",
                "mote-session-control",
                &child_args,
                json,
            )
        }
        ["doctor"] => run_doctor(&c, json, &render_opts),
        ["install", rest @ ..] => {
            let (preview_only, items) = parse_action_args(rest, "install")?;
            if items.is_empty() {
                return Err("install 需要至少一个应用 ID".into());
            }
            let specs = c.plan_many(&items)?;
            let preview = preview_install(&specs)?;
            if preview_only {
                if json {
                    println!(
                        "{{\"specs\":{},\"preview\":{}}}",
                        json_string_list(&specs),
                        preview_json(&preview)
                    );
                } else if interactive {
                    print!("{}", render::render_preview(&preview, &render_opts));
                } else {
                    print_preview_plain(&preview);
                }
                return Ok(());
            }
            if json || plain || !stdout_tty || !std::io::stdin().is_terminal() {
                return Err("安装需要交互终端确认；请使用 --preview 预览或原生 pacman -S".into());
            }
            print!("{}", render::render_preview(&preview, &render_opts));
            if preview.packages.is_empty() {
                return Ok(());
            }
            let mut args = vec!["-S".to_string(), "--needed".to_string()];
            args.extend(specs);
            run_privileged_pacman(&args)
        }
        ["remove", rest @ ..] => {
            let (preview_only, items) = parse_action_args(rest, "remove")?;
            if items.is_empty() {
                return Err("remove 需要至少一个目标".into());
            }
            let targets = resolve_remove_targets(&c, &items)?;
            let preview = preview_remove(&targets)?;
            if preview_only {
                if json {
                    println!(
                        "{{\"targets\":{},\"preview\":{}}}",
                        json_string_list(&targets),
                        preview_json(&preview)
                    );
                } else if interactive {
                    print!("{}", render::render_remove(&preview, &render_opts));
                } else {
                    print!("{}", render::render_remove_plain(&preview));
                }
                return Ok(());
            }
            if json || plain || !stdout_tty || !std::io::stdin().is_terminal() {
                return Err("移除需要交互终端确认；请使用 --preview 预览或原生 pacman -R".into());
            }
            print!("{}", render::render_remove(&preview, &render_opts));
            let mut args = vec!["-R".to_string()];
            args.extend(targets);
            run_privileged_pacman(&args)
        }
        ["update", rest @ ..] => {
            let mut preview_only = false;
            for arg in rest {
                match *arg {
                    "--preview" => preview_only = true,
                    other => return Err(format!("update 未知选项：{other}")),
                }
            }
            if !preview_only {
                return Err("完整系统升级仍使用 pacman -Syu；预览请使用 motectl update --preview".into());
            }
            let upgrades = preview_upgrades()?;
            if json {
                println!("{}", upgrades_json(&upgrades));
            } else if interactive {
                print!("{}", render::render_upgrades(&upgrades, &render_opts));
            } else {
                print!("{}", render::render_upgrades_plain(&upgrades));
            }
            Ok(())
        }
        ["status"] => {
            let (fields, _) = status_snapshot(&c);
            if json {
                println!("{{\"fields\":{}}}", fields_json(&fields));
            } else if interactive {
                print!("{}", render::render_status(&fields, &render_opts));
            } else {
                print!("{}", render::render_status_plain(&fields));
            }
            Ok(())
        }
        ["performance"] => {
            let (fields, measure, warnings, total, available, load_1m) = performance_snapshot()?;
            if json {
                println!("{}", performance_json(&fields, total, available, load_1m, measure));
            } else if interactive {
                print!("{}", render::render_performance(&fields, &warnings, &render_opts));
            } else {
                print!("{}", render::render_performance_plain(&fields, &warnings));
            }
            Ok(())
        }
        ["history", rest @ ..] => run_history(rest, json, &render_opts),
        ["drivers", "check", rest @ ..] => {
            if json {
                return Err("drivers check 暂不支持 --json；请使用原生 mote-hw-diag".into());
            }
            run_external_raw("MOTE_HW_DIAG_BIN", "mote-hw-diag", "mote-hw-diag", rest)
        }
        ["drivers", ..] => Err("用法：motectl drivers check [--root DIR] [--wireless-test]".into()),
        ["local", rest @ ..] if !rest.is_empty() => run_local(rest, json),
        _ => Err(
            "用法：motectl providers list | search <关键词> | info <应用 ID> | plan <应用 ID>... | preview <应用 ID>... | local list|show <ID>|validate|path|review <PKGBUILD>|record <PKGBUILD>|remove <ID>|build <PKGBUILD> [--json]"
                .into(),
        ),
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
