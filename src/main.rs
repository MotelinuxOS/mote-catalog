use mote_catalog::{
    format_size, package_infos, preview_install, App, Catalog, PackageInfo, TransactionPreview,
};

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
    format!(
        "{{\"packages\":[{}],\"total_download_size\":{},\"total_download_human\":{}}}",
        packages,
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

fn run() -> Result<(), String> {
    let c = Catalog::bundled()?;
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let json = raw_args.iter().any(|a| a == "--json");
    let args: Vec<&str> = raw_args
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--json")
        .collect();
    match args.as_slice() {
        ["providers", "list"] | ["search"] => {
            if json {
                let items = c.apps().iter().map(app_json).collect::<Vec<_>>().join(",");
                println!("[{items}]");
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
            } else {
                print_preview_plain(&preview);
            }
            Ok(())
        }
        _ => Err(
            "用法：motectl providers list | search <关键词> | info <应用 ID> | plan <应用 ID>... | preview <应用 ID>... [--json]"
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
