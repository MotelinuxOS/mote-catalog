use mote_catalog::{
    format_size,
    local::{self, LocalPackage},
    package_infos, preview_install,
    render::{self, RenderOptions},
    App, Catalog, PackageInfo, TransactionPreview,
};
use std::io::IsTerminal;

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

fn v1_command_label(args: &[&str]) -> String {
    if args.first() == Some(&"providers") && args.get(1) == Some(&"list") {
        "providers list".to_string()
    } else {
        args.first().copied().unwrap_or("motectl").to_string()
    }
}

fn v1_error(command: &str, code: &str, message: &str, exit_code: i32, retryable: bool) -> (String, i32) {
    let out = format!(
        "{{\"schema\":\"motectl/v1\",\"command\":{},\"status\":\"error\",\"data\":null,\"warnings\":[],\"error\":{{\"code\":{},\"message\":{},\"retryable\":{},\"write_state\":\"none\"}},\"exit_code\":{}}}\n",
        json_escape(command),
        json_escape(code),
        json_escape(message),
        retryable,
        exit_code
    );
    (out, exit_code)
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

本地软件
  local list | show | validate | path
  local review | record | diff | remove
  local build | install | fetch-aur | fetch-github | check-updates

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
    if args.iter().any(|a| *a == "--help" || *a == "-h") || args.as_slice() == ["help"] {
        print!("{}", help_text());
        return Ok(());
    }
    if args.iter().any(|a| *a == "--version" || *a == "-V") || args.as_slice() == ["version"] {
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
