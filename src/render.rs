use crate::{format_size, App, PackageInfo, TransactionPreview};

const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const CYAN: &str = "\x1b[36m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RED: &str = "\x1b[31m";
const RESET: &str = "\x1b[0m";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderOptions {
    pub width: usize,
    pub color: bool,
    pub ascii: bool,
    pub interactive: bool,
}

impl RenderOptions {
    pub fn new(width: usize, color: bool, ascii: bool, interactive: bool) -> Self {
        Self {
            width: width.max(16),
            color,
            ascii,
            interactive,
        }
    }
}

fn separator(length: usize, opts: &RenderOptions) -> String {
    let ch = if opts.ascii { '-' } else { '─' };
    std::iter::repeat(ch).take(length.max(1)).collect()
}

fn paint(text: &str, code: &str, opts: &RenderOptions) -> String {
    if opts.color && !code.is_empty() {
        format!("{code}{text}{RESET}")
    } else {
        text.to_string()
    }
}

pub fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() {
            out.push_str(&format!("\\u{{{:x}}}", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

fn char_width(ch: char) -> usize {
    let cp = ch as u32;
    if matches!(cp, 0x0300..=0x036f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f | 0xfe00..=0xfe0f) {
        return 0;
    }
    if matches!(
        cp,
        0x1100..=0x115f
            | 0x2329..=0x232a
            | 0x2e80..=0xa4cf
            | 0xac00..=0xd7a3
            | 0xf900..=0xfaff
            | 0xfe10..=0xfe19
            | 0xfe30..=0xfe6f
            | 0xff00..=0xff60
            | 0xffe0..=0xffe6
            | 0x1f300..=0x1faff
            | 0x20000..=0x3fffd
    ) {
        2
    } else {
        1
    }
}

pub fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn pad_display_plain(text: &str, width: usize) -> String {
    let clean = sanitize(text);
    let used = display_width(&clean);
    let mut out = clean;
    if used < width {
        out.push_str(&" ".repeat(width - used));
    }
    out
}

fn truncate_description(text: &str, max_width: usize, opts: &RenderOptions) -> String {
    let clean = sanitize(text);
    if display_width(&clean) <= max_width {
        return clean;
    }
    let ellipsis = if opts.ascii { "..." } else {"…"};
    let ell_width = display_width(ellipsis);
    if max_width <= ell_width {
        return ellipsis.chars().take(max_width).collect();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in clean.chars() {
        let w = char_width(ch);
        if used + w > max_width - ell_width {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push_str(ellipsis);
    out
}

fn wrap_value(text: &str, max_width: usize) -> Vec<String> {
    let clean = sanitize(text);
    let max_width = max_width.max(1);
    if clean.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut used = 0usize;
    for ch in clean.chars() {
        let w = char_width(ch).max(1);
        if used > 0 && used + w > max_width {
            lines.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push(ch);
        used += w;
    }
    lines.push(current);
    lines
}

fn wrap_prefixed(text: &str, opts: &RenderOptions, first_prefix: &str, continuation_prefix: &str) -> String {
    let prefix_width = display_width(first_prefix).max(display_width(continuation_prefix));
    let available = opts.width.saturating_sub(prefix_width).max(1);
    let chunks = wrap_value(text, available);
    let mut out = String::new();
    for (index, chunk) in chunks.into_iter().enumerate() {
        if index == 0 {
            out.push_str(first_prefix);
        } else {
            out.push_str(continuation_prefix);
        }
        out.push_str(&chunk);
        out.push('\n');
    }
    out
}

fn header(title: &str, right: &str, opts: &RenderOptions) -> String {
    let left = format!("MOTE  /  {}", sanitize(title));
    let right = sanitize(right);
    let mut out = String::new();
    if right.is_empty() {
        out.push_str(&paint(&left, BOLD, opts));
        out.push('\n');
    } else {
        let lw = display_width(&left);
        let rw = display_width(&right);
        if lw + 2 + rw <= opts.width {
            out.push_str(&paint(&left, BOLD, opts));
            out.push_str(&" ".repeat(opts.width - lw - rw));
            out.push_str(&paint(&right, BOLD, opts));
            out.push('\n');
        } else {
            out.push_str(&paint(&left, BOLD, opts));
            out.push('\n');
            out.push_str(&paint(&right, BOLD, opts));
            out.push('\n');
        }
    }
    out.push_str(&paint(&separator(opts.width.min(88), opts), DIM, opts));
    out.push('\n');
    out
}

fn next_line(label: &str, command: &str, opts: &RenderOptions) -> String {
    let label = sanitize(label);
    let prefix = format!("{label}  ");
    let prefix_width = display_width(&prefix);
    let available = opts.width.saturating_sub(prefix_width).max(1);
    let chunks = wrap_value(command, available);
    let mut out = String::new();
    for (index, chunk) in chunks.into_iter().enumerate() {
        if index == 0 {
            out.push_str(&paint(&prefix, DIM, opts));
        } else {
            out.push_str(&" ".repeat(prefix_width));
        }
        out.push_str(&paint(&chunk, CYAN, opts));
        out.push('\n');
    }
    out
}

fn warning_line(message: &str, opts: &RenderOptions) -> String {
    let marker = if opts.ascii { "[!]" } else { "!" };
    format!(
        "{}  {}\n",
        paint(marker, YELLOW, opts),
        paint(&sanitize(message), YELLOW, opts)
    )
}

fn app_marker(app: &App) -> &'static str {
    if app.pending {
        "待验证"
    } else if app.recommended {
        "推荐"
    } else {
        ""
    }
}

fn render_search_kv(apps: &[App], opts: &RenderOptions, out: &mut String) {
    fn kv(label: &str, value: &str, label_w: usize, color: &str, opts: &RenderOptions, out: &mut String) {
        let prefix = format!("{}  ", pad_display_plain(label, label_w));
        let prefix_width = display_width(&prefix);
        let available = opts.width.saturating_sub(prefix_width).max(1);
        for (index, chunk) in wrap_value(value, available).into_iter().enumerate() {
            if index == 0 {
                out.push_str(&paint(&prefix, DIM, opts));
            } else {
                out.push_str(&" ".repeat(prefix_width));
            }
            out.push_str(&paint(&chunk, color, opts));
            out.push('\n');
        }
    }
    let label_w = 4usize;
    for (index, app) in apps.iter().enumerate() {
        kv("ID", &app.id, label_w, CYAN, opts, out);
        kv("来源", &app.source, label_w, "", opts, out);
        let desc_width = opts.width.saturating_sub(label_w + 2).max(1);
        let desc = truncate_description(&app.description, desc_width, opts);
        kv("说明", &desc, label_w, "", opts, out);
        let marker = app_marker(app);
        if !marker.is_empty() {
            kv("标记", marker, label_w, "", opts, out);
        }
        if index + 1 < apps.len() {
            out.push('\n');
        }
    }
}

pub fn render_search(apps: &[App], opts: &RenderOptions) -> String {
    if apps.is_empty() {
        return "未找到匹配项\n".to_string();
    }
    let mut out = header("软件目录", &format!("{} 项", apps.len()), opts);

    let id_w = apps
        .iter()
        .map(|a| display_width(&sanitize(&a.id)))
        .max()
        .unwrap_or(0)
        .max(display_width("ID"));
    let source_w = apps
        .iter()
        .map(|a| display_width(&sanitize(&a.source)))
        .max()
        .unwrap_or(0)
        .max(display_width("来源"));
    let show_marker = opts.width >= 80;
    let marker_w = if show_marker {
        apps.iter()
            .map(|a| display_width(app_marker(a)))
            .max()
            .unwrap_or(0)
            .max(display_width("标记"))
    } else {
        0
    };
    let gaps = if show_marker { 6 } else { 4 };
    let desc_available = opts
        .width
        .checked_sub(id_w + source_w + marker_w + gaps)
        .unwrap_or(0);
    if opts.width < 48 || desc_available < 8 {
        render_search_kv(apps, opts, &mut out);
    } else {
        let mut header_row = format!(
            "{}  {}  {}",
            pad_display_plain("ID", id_w),
            pad_display_plain("来源", source_w),
            pad_display_plain("说明", desc_available)
        );
        if show_marker {
            header_row.push_str("  ");
            header_row.push_str(&pad_display_plain("标记", marker_w));
        }
        out.push_str(&paint(header_row.trim_end(), DIM, opts));
        out.push('\n');
        for app in apps {
            let id = pad_display_plain(&app.id, id_w);
            let source = pad_display_plain(&app.source, source_w);
            let mut desc = sanitize(&app.description);
            let marker = app_marker(app);
            if !show_marker && !marker.is_empty() {
                desc = format!("{desc} · {marker}");
            }
            let desc = pad_display_plain(&truncate_description(&desc, desc_available, opts), desc_available);
            let mut line = format!(
                "{}  {}  {}",
                paint(&id, CYAN, opts),
                source,
                desc
            );
            if show_marker {
                line.push_str("  ");
                line.push_str(&pad_display_plain(marker, marker_w));
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    if let Some(first) = apps.first() {
        out.push('\n');
        out.push_str(&next_line(
            "查看详情",
            &format!("motectl info {}", sanitize(&first.id)),
            opts,
        ));
    }
    out
}

fn fields_from_info(app: &App, infos: &Result<Vec<PackageInfo>, String>) -> (Vec<(String, String)>, Option<String>) {
    let mut fields = vec![
        ("应用 ID".to_string(), sanitize(&app.id)),
        ("分类".to_string(), sanitize(&app.provides)),
        (
            "来源".to_string(),
            format!(
                "{}/{}",
                sanitize(&app.source),
                app.packages
                    .iter()
                    .map(|p| sanitize(p))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
        ),
    ];
    let mut metadata_error = None;
    match infos {
        Ok(list) => {
            if list.len() == 1 {
                let info = &list[0];
                fields.push(("版本".to_string(), sanitize(&info.version)));
                fields.push((
                    "下载".to_string(),
                    info.download_size
                        .map(format_size)
                        .unwrap_or_else(|| "未知".into()),
                ));
                fields.push((
                    "安装大小".to_string(),
                    info.installed_size
                        .map(format_size)
                        .unwrap_or_else(|| "未知".into()),
                ));
                if !info.licenses.is_empty() {
                    fields.push((
                        "许可".to_string(),
                        info.licenses.iter().map(|v| sanitize(v)).collect::<Vec<_>>().join(", "),
                    ));
                }
                if !info.depends.is_empty() {
                    fields.push((
                        "依赖".to_string(),
                        info.depends.iter().map(|v| sanitize(v)).collect::<Vec<_>>().join(" "),
                    ));
                }
                if !info.url.is_empty() {
                    fields.push(("URL".to_string(), sanitize(&info.url)));
                }
            } else if !list.is_empty() {
                for (index, info) in list.iter().enumerate() {
                    let label = if index == 0 {
                        "软件包".to_string()
                    } else {
                        format!("软件包 {}", index + 1)
                    };
                    fields.push((
                        label,
                        format!(
                            "{}/{} {} · 下载 {} · 安装 {}",
                            sanitize(&info.repository),
                            sanitize(&info.name),
                            sanitize(&info.version),
                            info.download_size
                                .map(format_size)
                                .unwrap_or_else(|| "未知".into()),
                            info.installed_size
                                .map(format_size)
                                .unwrap_or_else(|| "未知".into())
                        ),
                    ));
                }
            }
        }
        Err(err) => metadata_error = Some(sanitize(err)),
    }
    (fields, metadata_error)
}

fn kv_cell(label: &str, value: &str, label_w: usize) -> String {
    format!("{}  {}", pad_display_plain(label, label_w), sanitize(value))
}

fn render_field_single(label: &str, value: &str, label_w: usize, opts: &RenderOptions, out: &mut String) {
    let prefix = format!("{}  ", pad_display_plain(label, label_w));
    let available = opts.width.saturating_sub(display_width(&prefix)).max(1);
    let chunks = wrap_value(value, available);
    for (index, chunk) in chunks.into_iter().enumerate() {
        if index == 0 {
            out.push_str(&paint(&prefix, DIM, opts));
        } else {
            out.push_str(&" ".repeat(display_width(&prefix)));
        }
        out.push_str(&chunk);
        out.push('\n');
    }
}

fn render_fields(fields: &[(String, String)], opts: &RenderOptions, out: &mut String) {
    let label_w = fields
        .iter()
        .map(|(label, _)| display_width(&sanitize(label)))
        .max()
        .unwrap_or(0);
    if opts.width < 80 {
        for (label, value) in fields {
            render_field_single(label, value, label_w, opts, out);
        }
        return;
    }
    let col_w = opts.width.saturating_sub(4) / 2;
    let mut index = 0;
    while index < fields.len() {
        if index + 1 < fields.len() {
            let left = kv_cell(&fields[index].0, &fields[index].1, label_w);
            let right = kv_cell(&fields[index + 1].0, &fields[index + 1].1, label_w);
            if display_width(&left) <= col_w && display_width(&right) <= col_w {
                out.push_str(&paint(&pad_display_plain(&fields[index].0, label_w), DIM, opts));
                out.push_str("  ");
                out.push_str(&sanitize(&fields[index].1));
                out.push_str(&" ".repeat(col_w.saturating_sub(display_width(&left)) + 4));
                out.push_str(&paint(&pad_display_plain(&fields[index + 1].0, label_w), DIM, opts));
                out.push_str("  ");
                out.push_str(&sanitize(&fields[index + 1].1));
                out.push('\n');
                index += 2;
                continue;
            }
        }
        render_field_single(&fields[index].0, &fields[index].1, label_w, opts, out);
        index += 1;
    }
}

pub fn render_info(app: &App, infos: &Result<Vec<PackageInfo>, String>, opts: &RenderOptions) -> String {
    let mut out = header(&app.name, app_marker(app), opts);
    let description = sanitize(&app.description);
    out.push_str(&wrap_prefixed(&description, opts, "", "  "));
    out.push('\n');

    let (fields, metadata_error) = fields_from_info(app, infos);
    render_fields(&fields, opts, &mut out);

    if let Some(err) = metadata_error {
        out.push('\n');
        out.push_str(&warning_line("仓库元数据不可用 · 容量未知", opts));
        out.push_str(&wrap_prefixed(&err, opts, "  ", "  "));
    }
    if app.pending {
        out.push_str(&warning_line("软件包待验证，暂不可安装", opts));
    }
    if !app.pending {
        out.push('\n');
        out.push_str(&next_line(
            "预览安装",
            &format!("motectl preview {}", sanitize(&app.id)),
            opts,
        ));
    }
    out
}

pub fn render_plan(ids: &[String], specs: &[String], opts: &RenderOptions) -> String {
    let mut out = header("安装目标", "仅计划", opts);
    for spec in specs {
        out.push_str(&wrap_prefixed(
            &format!("{}  {}", if opts.ascii { "->" } else { "·" }, sanitize(spec)),
            opts,
            "",
            "   ",
        ));
    }
    out.push('\n');
    out.push_str("仅预览，不执行安装。\n");
    out.push_str(&next_line(
        "预览事务",
        &format!(
            "motectl preview {}",
            ids.iter().map(|id| sanitize(id)).collect::<Vec<_>>().join(" ")
        ),
        opts,
    ));
    out
}

fn render_action_line(symbol: &str, label: &str, line: &str, color: &str, opts: &RenderOptions, out: &mut String) {
    let prefix = format!("  {}  {}", symbol, label);
    let prefix_width = display_width(&prefix);
    let available = opts.width.saturating_sub(prefix_width + 3).max(1);
    let chunks = wrap_value(line, available);
    for (index, chunk) in chunks.into_iter().enumerate() {
        if index == 0 {
            out.push_str(&paint(&prefix, color, opts));
            out.push_str("   ");
        } else {
            out.push_str(&" ".repeat(prefix_width + 3));
        }
        out.push_str(&chunk);
        out.push('\n');
    }
}

pub fn render_preview(preview: &TransactionPreview, opts: &RenderOptions) -> String {
    if preview.packages.is_empty() && preview.orphans.is_empty() {
        return "没有需要安装的软件包（已安装或无需变更）。\n".to_string();
    }
    let mut out = header("安装预览", "仅预览", opts);
    for pkg in &preview.packages {
        let line = format!(
            "{}/{} {}",
            sanitize(&pkg.repository),
            sanitize(&pkg.name),
            sanitize(&pkg.version)
        );
        render_action_line("+", "新增", &line, GREEN, opts, &mut out);
    }
    for pkg in &preview.orphans {
        let line = format!(
            "{}/{} {}",
            sanitize(&pkg.repository),
            sanitize(&pkg.name),
            sanitize(&pkg.version)
        );
        render_action_line("-", "移除", &line, RED, opts, &mut out);
    }
    out.push('\n');
    let mut counts = Vec::new();
    if !preview.packages.is_empty() {
        counts.push(format!("新增 {}", preview.packages.len()));
    }
    if !preview.orphans.is_empty() {
        counts.push(format!("移除 {}", preview.orphans.len()));
    }
    out.push_str(&counts.join("    "));
    out.push('\n');
    if !preview.packages.is_empty() {
        let unknown = preview.packages.iter().any(|pkg| pkg.download_size.is_none());
        let download = if unknown {
            "未知".to_string()
        } else {
            format_size(preview.total_download_size)
        };
        out.push_str(&format!("下载  {download}\n"));
    }
    out.push_str("尚未修改系统。\n");
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    Warn,
    Error,
    Untested,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Untested => "untested",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "通过",
            Self::Warn => "需要处理",
            Self::Error => "失败",
            Self::Untested => "未测试",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRow {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
}

pub fn render_doctor_plain(checks: &[CheckRow]) -> String {
    let mut out = String::new();
    for check in checks {
        out.push_str(&format!(
            "{}\t{}\t{}\n",
            check.status.as_str(),
            sanitize(&check.name),
            sanitize(&check.detail)
        ));
    }
    out
}

pub fn render_doctor(checks: &[CheckRow], opts: &RenderOptions) -> String {
    let issues = checks
        .iter()
        .filter(|check| matches!(check.status, CheckStatus::Warn | CheckStatus::Error))
        .count();
    let right = if issues == 0 {
        "全部正常".to_string()
    } else {
        format!("{issues} 项需要处理")
    };
    let mut out = header("系统检查", &right, opts);
    for check in checks {
        let (marker, color) = match check.status {
            CheckStatus::Ok => (if opts.ascii { "[OK]" } else { "✓" }, GREEN),
            CheckStatus::Warn => (if opts.ascii { "[!]" } else { "!" }, YELLOW),
            CheckStatus::Error => (if opts.ascii { "[ERR]" } else { "✗" }, RED),
            CheckStatus::Untested => (if opts.ascii { "[--]" } else { "·" }, DIM),
        };
        let name = sanitize(&check.name);
        let prefix = format!("  {marker}  {name}  ");
        let prefix_width = display_width(&prefix);
        let available = opts.width.saturating_sub(prefix_width).max(1);
        let chunks = wrap_value(&check.detail, available);
        for (index, chunk) in chunks.into_iter().enumerate() {
            if index == 0 {
                out.push_str("  ");
                out.push_str(&paint(marker, color, opts));
                out.push_str("  ");
                out.push_str(&name);
                out.push_str("  ");
            } else {
                out.push_str(&" ".repeat(prefix_width));
            }
            out.push_str(&chunk);
            out.push('\n');
        }
    }
    if checks.iter().any(|check| !matches!(check.status, CheckStatus::Ok)) {
        out.push('\n');
        out.push_str(&next_line("下一步", "motectl drivers check", opts));
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEvent {
    pub timestamp: String,
    pub action: String,
    pub name: String,
    pub detail: String,
}

fn history_action(action: &str, opts: &RenderOptions) -> (&'static str, &'static str, &'static str) {
    match action {
        "installed" => (if opts.ascii { "+" } else { "+" }, "安装", GREEN),
        "upgraded" => (if opts.ascii { "^" } else { "↑" }, "升级", CYAN),
        "downgraded" => (if opts.ascii { "v" } else { "↓" }, "降级", YELLOW),
        "reinstalled" => (if opts.ascii { "=" } else { "↻" }, "重装", CYAN),
        "removed" => (if opts.ascii { "-" } else { "-" }, "移除", RED),
        _ => ("·", "操作", ""),
    }
}

pub fn render_history_plain(events: &[HistoryEvent]) -> String {
    let mut out = String::new();
    for event in events {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            sanitize(&event.timestamp),
            sanitize(&event.action),
            sanitize(&event.name),
            sanitize(&event.detail)
        ));
    }
    out
}

pub fn render_history(events: &[HistoryEvent], opts: &RenderOptions) -> String {
    if events.is_empty() {
        return "没有安装历史记录\n".to_string();
    }
    let mut out = header("操作历史", &format!("最近 {} 条", events.len()), opts);
    for event in events {
        let (marker, label, color) = history_action(&event.action, opts);
        let value = format!(
            "{} {}  ({})",
            sanitize(&event.name),
            sanitize(&event.detail),
            sanitize(&event.timestamp)
        );
        let prefix = format!("  {}  {}", marker, label);
        let prefix_width = display_width(&prefix);
        let available = opts.width.saturating_sub(prefix_width + 3).max(1);
        let chunks = wrap_value(&value, available);
        for (index, chunk) in chunks.into_iter().enumerate() {
            if index == 0 {
                out.push_str(&paint(&prefix, color, opts));
                out.push_str("   ");
            } else {
                out.push_str(&" ".repeat(prefix_width + 3));
            }
            out.push_str(&chunk);
            out.push('\n');
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeEntry {
    pub name: String,
    pub old_version: String,
    pub new_version: String,
}

pub fn render_upgrades_plain(upgrades: &[UpgradeEntry]) -> String {
    let mut out = String::new();
    for entry in upgrades {
        out.push_str(&format!(
            "{}\t{}\t{}\n",
            sanitize(&entry.name),
            sanitize(&entry.old_version),
            sanitize(&entry.new_version)
        ));
    }
    out
}

pub fn render_upgrades(upgrades: &[UpgradeEntry], opts: &RenderOptions) -> String {
    if upgrades.is_empty() {
        return "没有可用更新（本地索引，未刷新远端）\n".to_string();
    }
    let mut out = header("系统更新", "仅预览", opts);
    for entry in upgrades {
        let value = format!(
            "{}  {} {} {}",
            sanitize(&entry.name),
            sanitize(&entry.old_version),
            if opts.ascii { "->" } else { "→" },
            sanitize(&entry.new_version)
        );
        let marker = if opts.ascii { "^" } else { "↑" };
        let prefix = format!("  {}  升级", marker);
        let prefix_width = display_width(&prefix);
        let available = opts.width.saturating_sub(prefix_width + 3).max(1);
        let chunks = wrap_value(&value, available);
        for (index, chunk) in chunks.into_iter().enumerate() {
            if index == 0 {
                out.push_str(&paint(&prefix, CYAN, opts));
                out.push_str("   ");
            } else {
                out.push_str(&" ".repeat(prefix_width + 3));
            }
            out.push_str(&chunk);
            out.push('\n');
        }
    }
    out.push('\n');
    out.push_str(&format!("升级  {}\n", upgrades.len()));
    out.push_str("尚未修改系统（本地索引，未刷新远端）。\n");
    out
}

pub fn render_remove_plain(preview: &TransactionPreview) -> String {
    let mut out = String::new();
    for pkg in &preview.packages {
        out.push_str(&format!("{}\t{}\n", sanitize(&pkg.name), sanitize(&pkg.version)));
    }
    for pkg in &preview.orphans {
        out.push_str(&format!("# orphan\t{}\t{}\n", sanitize(&pkg.name), sanitize(&pkg.version)));
    }
    out
}

pub fn render_remove(preview: &TransactionPreview, opts: &RenderOptions) -> String {
    if preview.packages.is_empty() {
        return "没有需要移除的软件包\n".to_string();
    }
    let mut out = header("移除预览", "仅预览", opts);
    for pkg in &preview.packages {
        let value = format!("{}/{} {}", sanitize(&pkg.repository), sanitize(&pkg.name), sanitize(&pkg.version));
        let prefix = format!("  {}  移除", if opts.ascii { "-" } else { "-" });
        let prefix_width = display_width(&prefix);
        let available = opts.width.saturating_sub(prefix_width + 3).max(1);
        for (index, chunk) in wrap_value(&value, available).into_iter().enumerate() {
            if index == 0 {
                out.push_str(&paint(&prefix, RED, opts));
                out.push_str("   ");
            } else {
                out.push_str(&" ".repeat(prefix_width + 3));
            }
            out.push_str(&chunk);
            out.push('\n');
        }
    }
    out.push('\n');
    out.push_str(&format!("移除  {}\n", preview.packages.len()));
    if !preview.orphans.is_empty() {
        out.push_str(&warning_line(
            &format!("另有 {} 个依赖可能受影响，不会自动移除", preview.orphans.len()),
            opts,
        ));
    }
    out.push_str("尚未修改系统。\n");
    out
}

pub fn render_status_plain(fields: &[(String, String)]) -> String {
    let mut out = String::new();
    for (label, value) in fields {
        out.push_str(&format!("{}\t{}\n", sanitize(label), sanitize(value)));
    }
    out
}

pub fn render_status(fields: &[(String, String)], opts: &RenderOptions) -> String {
    let mut out = header("Mote 状态", "只读", opts);
    render_fields(fields, opts, &mut out);
    out
}

pub fn render_performance_plain(fields: &[(String, String)], warnings: &[String]) -> String {
    let mut out = render_status_plain(fields);
    for warning in warnings {
        out.push_str(&format!("# warning\t{}\n", sanitize(warning)));
    }
    out
}

pub fn render_performance(fields: &[(String, String)], warnings: &[String], opts: &RenderOptions) -> String {
    let mut out = header("性能快照", "只读", opts);
    render_fields(fields, opts, &mut out);
    if !warnings.is_empty() {
        out.push('\n');
        for warning in warnings {
            out.push_str(&warning_line(warning, opts));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PreviewPackage;

    fn app(id: &str, recommended: bool, pending: bool) -> App {
        App {
            id: id.to_string(),
            name: id.to_string(),
            description: format!("说明 {id} 中文和 English"),
            provides: "terminal".into(),
            source: "extra".into(),
            packages: vec![id.to_string()],
            pending,
            recommended,
            previews: Vec::new(),
        }
    }

    fn strip_ansi(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                while let Some(next) = chars.next() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(ch);
            }
        }
        out
    }

    #[test]
    fn search_layouts_respect_widths_and_keep_ids() {
        let apps = vec![
            app("foot", true, false),
            app("very-long-application-id-0123456789", false, false),
        ];
        for width in [32usize, 48, 79, 80, 120] {
            let opts = RenderOptions::new(width, false, false, true);
            let out = render_search(&apps, &opts);
            assert!(out.contains("软件目录"));
            assert!(out.contains("foot"));
            let compact: String = out.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(compact.contains("very-long-application-id-0123456789"));
            for line in out.lines() {
                if line.chars().all(|c| c == '─') {
                    assert!(display_width(line) <= 88);
                    assert!(display_width(line) <= width);
                }
                if !line.trim().is_empty() {
                    assert!(display_width(line) <= width, "width {width}: {line}");
                }
            }
        }
    }

    #[test]
    fn info_handles_metadata_error_unknown_sizes_and_control_chars() {
        let app = App {
            id: "bad".into(),
            name: "Bad\x1b[31m".into(),
            description: "line1\nline2".into(),
            provides: "tool".into(),
            source: "extra".into(),
            packages: vec!["bad".into()],
            pending: true,
            recommended: false,
            previews: Vec::new(),
        };
        let opts = RenderOptions::new(80, false, false, true);
        let err = Err("pacman\x1b[2J failed".to_string());
        let out = render_info(&app, &err, &opts);
        assert!(!out.contains('\x1b'));
        assert!(!out.contains("\nline2"));
        assert!(out.contains("仓库元数据不可用"));
        assert!(out.contains("待验证"));
        assert!(!out.contains("motectl preview"));
        assert!(!out.contains("0 B"));
    }

    #[test]
    fn preview_reports_unknown_size_not_zero_and_empty_case() {
        let opts = RenderOptions::new(80, false, false, true);
        let empty = TransactionPreview::default();
        assert!(render_preview(&empty, &opts).contains("没有需要安装的软件包"));
        let preview = TransactionPreview {
            packages: vec![PreviewPackage {
                repository: "extra".into(),
                name: "foot".into(),
                version: "1.28.0-2".into(),
                download_size: None,
            }],
            orphans: Vec::new(),
            total_download_size: 0,
        };
        let out = render_preview(&preview, &opts);
        assert!(out.contains("新增"));
        assert!(out.contains("未知"));
        assert!(!out.contains("0 B"));
        assert!(out.contains("尚未修改系统"));
    }

    #[test]
    fn info_plan_preview_respect_widths_and_keep_long_objects() {
        let app = app("foot", false, false);
        let long_version = "1.28.0-2-long-version-0123456789abcdef";
        let infos = Ok(vec![PackageInfo {
            repository: "extra".into(),
            name: "foot".into(),
            version: long_version.into(),
            description: "Wayland terminal emulator".into(),
            licenses: vec!["MIT".into()],
            depends: vec!["fcft".into(), "fontconfig".into()],
            download_size: Some(335_000),
            installed_size: Some(983_040),
            url: "https://example.invalid/foot".into(),
        }]);
        let ids = vec!["foot".to_string()];
        let specs = vec!["extra/very-long-package-name-0123456789".to_string()];
        let preview = TransactionPreview {
            packages: vec![PreviewPackage {
                repository: "extra".into(),
                name: "very-long-package-name-0123456789".into(),
                version: long_version.into(),
                download_size: Some(1024),
            }],
            orphans: Vec::new(),
            total_download_size: 1024,
        };
        for width in [32usize, 48, 79, 80, 120] {
            let opts = RenderOptions::new(width, false, false, true);
            for out in [
                render_info(&app, &infos, &opts),
                render_plan(&ids, &specs, &opts),
                render_preview(&preview, &opts),
            ] {
                for line in out.lines() {
                    if !line.trim().is_empty() {
                        assert!(display_width(line) <= width, "width {width}: {line}");
                    }
                }
            }
            let info = render_info(&app, &infos, &opts);
            let compact: String = info.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(compact.contains(long_version));
            let plan = render_plan(&ids, &specs, &opts);
            let compact: String = plan.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(compact.contains("extra/very-long-package-name-0123456789"));
            let preview = render_preview(&preview, &opts);
            let compact: String = preview.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(compact.contains(long_version));
        }
    }

    #[test]
    fn color_can_be_stripped_and_ascii_uses_plain_decorations() {
        let apps = vec![app("foot", true, false)];
        let colored_opts = RenderOptions::new(80, true, false, true);
        let plain_opts = RenderOptions::new(80, false, false, true);
        let colored = render_search(&apps, &colored_opts);
        assert!(colored.contains("\x1b["));
        assert_eq!(strip_ansi(&colored), render_search(&apps, &plain_opts));

        let ascii_opts = RenderOptions::new(48, false, true, true);
        let ascii = render_search(&apps, &ascii_opts);
        assert!(ascii.contains("-----"));
        let warning = render_info(
            &app("demo", false, true),
            &Err("offline".into()),
            &RenderOptions::new(48, false, true, true),
        );
        assert!(warning.contains("[!]"));
    }
}
