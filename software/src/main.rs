use cpui::{App, Color, CursorIcon, Options, Theme, Tone, Ui};
use mote_catalog::{
    App as CatalogApp, Catalog, PackageInfo, PreviewPackage, TransactionPreview, package_infos,
    preview_install, preview_remove,
};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

mod detail;
mod leftover;
mod local_page;
use detail::{CleanupState, DetailAction, DetailState};
use local_page::{LocalAction, LocalState};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 640;

unsafe extern "C" {
    fn geteuid() -> u32;
}

fn is_root() -> bool {
    unsafe { geteuid() == 0 }
}

fn theme() -> Theme {
    let mut t = Theme::light()
        .with_accent(Color::hex(0x593bb5))
        .with_radius(0);
    t.background = Color::hex(0xfafafa);
    t.surface = Color::hex(0xeeedf2);
    t.border = Color::hex(0xceccd6);
    t.foreground = Color::hex(0x191922);
    t
}

pub(crate) fn tag(ui: &mut Ui<'_>, text: &str, accent: bool) {
    let color = if accent {
        ui.theme().accent
    } else {
        ui.theme().muted_foreground
    };
    ui.row().px(6).py(2).bordered().children(|ui| {
        ui.text(text).text_sm().text_color(color);
    });
}

fn category_label(id: &str) -> String {
    match id {
        "backup" => "备份",
        "terminal" => "终端",
        "file-manager" => "文件管理器",
        other => other,
    }
    .into()
}

enum JobResult {
    Loaded(Result<BTreeSet<String>, String>),
    Detail {
        id: String,
        info: Result<Vec<PackageInfo>, String>,
        plan: Result<TransactionPreview, String>,
    },
    Action {
        id: String,
        name: String,
        install: bool,
        ok: bool,
        message: String,
        installed: Result<BTreeSet<String>, String>,
        cleanup: Option<Result<Vec<leftover::Candidate>, String>>,
    },
    Cleaned {
        id: String,
        result: Result<Vec<PathBuf>, String>,
    },
}

fn scan_leftovers(
    identities: &[leftover::PackageIdentity],
) -> Result<Vec<leftover::Candidate>, String> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "HOME 未设置".to_string())?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for identity in identities {
        for candidate in
            leftover::scan_home(&home, identity).map_err(|e| format!("扫描残留失败：{e}"))?
        {
            if seen.insert(candidate.path.clone()) {
                out.push(candidate);
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn installed_packages() -> Result<BTreeSet<String>, String> {
    let out = Command::new("/usr/bin/pacman")
        .arg("-Qq")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("无法运行 pacman -Qq：{e}"))?;
    if !out.status.success() {
        return Err("无法读取已安装软件包".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

fn run_pacman(args: &[String]) -> Result<(), String> {
    let mut cmd = if is_root() {
        Command::new("/usr/bin/pacman")
    } else {
        let mut cmd = Command::new("/usr/bin/pkexec");
        cmd.arg("--disable-internal-agent").arg("/usr/bin/pacman");
        cmd
    };
    let out = cmd
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("无法启动管理员授权或 pacman：{e}"))?;
    if out.status.success() {
        return Ok(());
    }
    if matches!(out.status.code(), Some(126 | 127)) {
        return Err("未获得管理员授权（已取消或 polkit 不可用）".into());
    }
    let mut text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let mut tail: String = text.trim().chars().rev().take(500).collect();
    tail = tail.chars().rev().collect();
    text.clear();
    Err(format!("pacman 失败：{tail}"))
}

enum Route {
    Catalog,
    Detail(DetailState),
    Local(LocalState),
}

struct Software {
    logo: cpui::Bitmap,
    preview: bool,
    catalog: Catalog,
    installed: Option<BTreeSet<String>>,
    query: String,
    category: String,
    categories: Vec<(String, String)>,
    busy: Option<String>,
    rx: Option<Receiver<JobResult>>,
    message: String,
    tone: Tone,
    route: Route,
}

impl Software {
    fn new(preview: bool) -> Self {
        let catalog = Catalog::bundled().unwrap_or_else(|_| Catalog::empty());
        let mut categories = vec![("all".to_string(), "全部分类".to_string())];
        let mut seen = BTreeSet::new();
        for app in catalog.apps() {
            if seen.insert(app.provides.clone()) {
                categories.push((app.provides.clone(), category_label(&app.provides)));
            }
        }
        let installed = if preview {
            Some(demo_installed(&catalog))
        } else {
            None
        };
        Self {
            logo: cpui::Bitmap::from_png(include_bytes!("../assets/mote.png")).unwrap(),
            preview,
            catalog,
            installed,
            query: String::new(),
            category: "all".into(),
            categories,
            busy: None,
            rx: None,
            message: String::new(),
            tone: Tone::Neutral,
            route: Route::Catalog,
        }
    }

    fn start_load(&mut self, ui: &mut Ui<'_>) {
        if self.rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let wake = ui.waker();
        thread::spawn(move || {
            let _ = tx.send(JobResult::Loaded(installed_packages()));
            wake.wake();
        });
        ui.request_repaint();
    }

    fn refresh(&mut self, ui: &mut Ui<'_>) {
        if self.busy.is_some() {
            return;
        }
        self.message.clear();
        self.rx = None;
        if self.preview {
            self.installed = Some(demo_installed(&self.catalog));
        } else {
            self.installed = None;
            self.start_load(ui);
        }
    }

    fn poll(&mut self) {
        let mut result = None;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(job) => result = Some(Ok(job)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => result = Some(Err(())),
            }
        }
        match result {
            Some(Ok(JobResult::Loaded(Ok(set)))) => {
                self.rx = None;
                self.installed = Some(set);
            }
            Some(Ok(JobResult::Loaded(Err(err)))) => {
                self.rx = None;
                self.installed = Some(BTreeSet::new());
                self.message = err;
                self.tone = Tone::Danger;
            }
            Some(Ok(JobResult::Detail { id, info, plan })) => {
                self.rx = None;
                if let Route::Detail(state) = &mut self.route
                    && state.app.id == id
                {
                    state.info = Some(info);
                    state.plan = Some(plan);
                }
            }
            Some(Ok(JobResult::Action {
                id,
                name,
                install,
                ok,
                message,
                installed,
                cleanup,
            })) => {
                self.rx = None;
                if self.busy.as_deref() == Some(id.as_str()) {
                    self.busy = None;
                }
                if let Ok(set) = installed {
                    self.installed = Some(set);
                }
                self.message = message;
                self.tone = if ok { Tone::Success } else { Tone::Danger };
                if let Some(cleanup) = cleanup
                    && let Route::Detail(state) = &mut self.route
                    && state.app.id == id
                {
                    match cleanup {
                        Ok(candidates) => {
                            state.leftover = Some(CleanupState::new(candidates));
                        }
                        Err(err) => {
                            self.message = err;
                            self.tone = Tone::Danger;
                        }
                    }
                }
                let _ = (name, install);
            }
            Some(Ok(JobResult::Cleaned { id, result })) => {
                self.rx = None;
                self.busy = None;
                match result {
                    Ok(moved) => {
                        if let Route::Detail(state) = &mut self.route
                            && state.app.id == id
                        {
                            state.leftover = None;
                        }
                        self.message = format!("已将 {} 项残留移入回收站", moved.len());
                        self.tone = Tone::Success;
                    }
                    Err(err) => {
                        self.message = err;
                        self.tone = Tone::Danger;
                    }
                }
            }
            Some(Err(())) => {
                self.rx = None;
                self.busy = None;
                self.message = "后台任务意外中断，请重试".into();
                self.tone = Tone::Danger;
            }
            _ => {}
        }
    }

    fn perform(&mut self, app: &CatalogApp, install: bool, remove_orphans: bool, ui: &mut Ui<'_>) {
        if self.busy.is_some() || app.pending {
            return;
        }
        if self.preview {
            let mut set = self.installed.clone().unwrap_or_default();
            if install {
                for p in &app.packages {
                    set.insert(p.clone());
                }
                self.message = format!("预览：已模拟安装 {}", app.name);
            } else {
                for p in &app.packages {
                    set.remove(p);
                }
                if remove_orphans
                    && let Route::Detail(state) = &self.route
                    && let Some(Ok(plan)) = &state.plan
                {
                    for orphan in &plan.orphans {
                        set.remove(&orphan.name);
                    }
                }
                self.message = format!(
                    "预览：已模拟卸载 {}{}",
                    app.name,
                    if remove_orphans {
                        "（含孤儿依赖）"
                    } else {
                        ""
                    }
                );
            }
            self.installed = Some(set);
            self.tone = Tone::Success;
            return;
        }
        let mut args: Vec<String> = if install {
            vec!["-S".into(), "--noconfirm".into(), "--needed".into()]
        } else {
            vec!["-R".into(), "--noconfirm".into()]
        };
        if !install && remove_orphans {
            args.push("--recursive".into());
        }
        if install {
            match self.catalog.plan(&app.id) {
                Ok(specs) => args.extend(specs),
                Err(err) => {
                    self.message = err;
                    self.tone = Tone::Danger;
                    return;
                }
            }
        } else {
            args.extend(app.packages.iter().cloned());
        }
        let id = app.id.clone();
        let name = app.name.clone();
        let packages = app.packages.clone();
        self.busy = Some(name.clone());
        self.message.clear();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let wake = ui.waker();
        thread::spawn(move || {
            let identities = if install {
                Vec::new()
            } else {
                packages
                    .iter()
                    .map(|pkg| leftover::package_identity(pkg))
                    .collect::<Vec<_>>()
            };
            let result = run_pacman(&args);
            let installed = installed_packages();
            let (ok, message) = match result {
                Ok(()) if install => (true, format!("已安装 {name}")),
                Ok(()) => (true, format!("已卸载 {name}")),
                Err(err) => (false, err),
            };
            let cleanup = if !install && ok {
                Some(scan_leftovers(&identities))
            } else {
                None
            };
            let _ = tx.send(JobResult::Action {
                id,
                name,
                install,
                ok,
                message,
                installed,
                cleanup,
            });
            wake.wake();
        });
        ui.request_repaint();
    }

    fn perform_cleanup(&mut self, id: &str, paths: Vec<PathBuf>, ui: &mut Ui<'_>) {
        if self.busy.is_some() || paths.is_empty() {
            return;
        }
        self.busy = Some("清理残留".into());
        self.message.clear();
        let id = id.to_string();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let wake = ui.waker();
        thread::spawn(move || {
            let result = match std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                Some(home) => leftover::execute_cleanup(&PathBuf::from(home), &paths),
                None => Err("HOME 未设置".into()),
            };
            let _ = tx.send(JobResult::Cleaned { id, result });
            wake.wake();
        });
        ui.request_repaint();
    }

    fn body(&mut self, ui: &mut Ui<'_>) {
        let detail = matches!(&self.route, Route::Detail(_));
        let local = matches!(&self.route, Route::Local(_));
        if detail {
            self.detail_body(ui);
        } else if local {
            self.local_body(ui);
        } else {
            self.catalog_body(ui);
        }
    }

    fn local_body(&mut self, ui: &mut Ui<'_>) {
        let action = if let Route::Local(state) = &self.route {
            local_page::view(ui, state)
        } else {
            None
        };
        match action {
            Some(LocalAction::Back) => self.route = Route::Catalog,
            Some(LocalAction::Refresh) => {
                self.route = Route::Local(LocalState::load(self.preview));
            }
            Some(LocalAction::Select(index)) => {
                if let Route::Local(state) = &mut self.route {
                    state.select(index);
                }
            }
            None => {}
        }
    }

    fn fill_demo_detail(&self, state: &mut DetailState) {
        let installed = self.installed.clone().unwrap_or_default();
        let is_installed = !state.app.packages.is_empty()
            && state.app.packages.iter().all(|p| installed.contains(p));
        let infos = state
            .app
            .packages
            .iter()
            .map(|pkg| PackageInfo {
                repository: state.app.source.clone(),
                name: pkg.clone(),
                version: "1.0 (预览)".into(),
                description: state.app.description.clone(),
                licenses: vec!["MIT".into()],
                depends: Vec::new(),
                download_size: Some(1024 * 1024),
                installed_size: Some(4 * 1024 * 1024),
                url: String::new(),
            })
            .collect();
        state.info = Some(Ok(infos));
        let packages: Vec<PreviewPackage> = state
            .app
            .packages
            .iter()
            .map(|pkg| PreviewPackage {
                repository: state.app.source.clone(),
                name: pkg.clone(),
                version: "1.0 (预览)".into(),
                download_size: if is_installed {
                    None
                } else {
                    Some(1024 * 1024)
                },
            })
            .collect();
        let total_download_size = if is_installed {
            0
        } else {
            1024 * 1024 * state.app.packages.len() as u64
        };
        state.plan = Some(Ok(TransactionPreview {
            packages,
            orphans: Vec::new(),
            total_download_size,
        }));
    }

    fn open_detail(&mut self, app: CatalogApp, ui: &mut Ui<'_>) {
        let mut state = DetailState::new(app.clone());
        if self.preview {
            self.fill_demo_detail(&mut state);
            self.route = Route::Detail(state);
            self.message.clear();
            return;
        }
        let installed = self.installed.clone().unwrap_or_default();
        let is_installed =
            !app.packages.is_empty() && app.packages.iter().all(|p| installed.contains(p));
        let pending = app.pending;
        let specs = if pending {
            Vec::new()
        } else if is_installed {
            app.packages.clone()
        } else {
            self.catalog.plan(&app.id).unwrap_or_default()
        };
        let packages = app.packages.clone();
        let id = app.id.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let wake = ui.waker();
        thread::spawn(move || {
            let info = if pending || specs.is_empty() {
                Ok(Vec::new())
            } else {
                package_infos(&specs)
            };
            let plan = if pending {
                Ok(TransactionPreview::default())
            } else if is_installed {
                preview_remove(&packages)
            } else {
                preview_install(&specs)
            };
            let _ = tx.send(JobResult::Detail { id, info, plan });
            wake.wake();
        });
        self.route = Route::Detail(state);
        self.message.clear();
        ui.request_repaint();
    }

    fn detail_body(&mut self, ui: &mut Ui<'_>) {
        let installed = self.installed.clone().unwrap_or_default();
        let busy = self.busy.is_some();
        let message = self.message.clone();
        let tone = self.tone;
        let preview = self.preview;
        let (app, action, remove_orphans) = match &mut self.route {
            Route::Detail(state) => {
                let done = state.app.packages.iter().all(|p| installed.contains(p));
                let partial = !done && state.app.packages.iter().any(|p| installed.contains(p));
                let action = detail::view(ui, state, done, partial, busy, preview, &message, tone);
                (state.app.clone(), action, state.remove_orphans)
            }
            Route::Catalog | Route::Local(_) => return,
        };
        match action {
            Some(DetailAction::Back) => {
                self.route = Route::Catalog;
                self.rx = None;
                self.message.clear();
            }
            Some(DetailAction::Install) => self.perform(&app, true, false, ui),
            Some(DetailAction::Remove) => self.perform(&app, false, remove_orphans, ui),
            Some(DetailAction::TrashLeftovers) => {
                let paths = match &self.route {
                    Route::Detail(state) => state
                        .leftover
                        .as_ref()
                        .map(|cleanup| {
                            cleanup
                                .candidates
                                .iter()
                                .zip(cleanup.selected.iter())
                                .filter(|(_, selected)| **selected)
                                .map(|(candidate, _)| candidate.path.clone())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    Route::Catalog | Route::Local(_) => Vec::new(),
                };
                if !paths.is_empty() {
                    self.perform_cleanup(&app.id, paths, ui);
                }
            }
            Some(DetailAction::DismissLeftovers) => {
                if let Route::Detail(state) = &mut self.route {
                    state.leftover = None;
                }
            }
            None => {}
        }
    }

    fn catalog_body(&mut self, ui: &mut Ui<'_>) {
        let mut open_local = false;
        ui.column().p(20).w_fill().h_fill().gap(12).children(|ui| {
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.image(&self.logo).size(32, 32);
                ui.heading("Mote Software");
                ui.spacer();
                if self.preview {
                    tag(ui, "预览模式", true);
                }
                if ui
                    .button("本地来源")
                    .outline()
                    .small()
                    .disabled(self.busy.is_some() || self.rx.is_some())
                    .clicked()
                {
                    open_local = true;
                }
                if ui
                    .button("刷新")
                    .outline()
                    .small()
                    .disabled(self.busy.is_some() || self.rx.is_some())
                    .clicked()
                {
                    self.refresh(ui);
                }
            });
            ui.text("按需运行 · 使用 Arch 原生 pacman 安装与卸载 · 无后台常驻服务")
                .muted()
                .text_sm();
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text_input(&mut self.query)
                    .w_fill()
                    .aria_label("搜索软件")
                    .placeholder("搜索名称、用途或分类")
                    .clearable();
                let categories = self.categories.clone();
                ui.select(&mut self.category, &categories)
                    .w(150)
                    .aria_label("分类");
            });
            if !self.message.is_empty() {
                ui.alert(&self.message).tone(self.tone);
            }
            if let Some(busy) = self.busy.clone() {
                ui.row().items_center().gap(8).children(|ui| {
                    ui.spinner();
                    ui.text(format!("正在处理 {busy}…"));
                });
            }
            let query = self.query.clone();
            let category = self.category.clone();
            let mut apps: Vec<CatalogApp> = self
                .catalog
                .search(&query)
                .filter(|a| category == "all" || a.provides == category)
                .cloned()
                .collect();
            apps.sort_by_key(|app| (app.pending, !app.recommended));
            let installed = self.installed.clone().unwrap_or_default();
            let loading = self.installed.is_none();
            let mut open: Option<CatalogApp> = None;
            ui.scroll().w_fill().h_fill().children(|ui| {
                if loading {
                    ui.row().items_center().gap(8).children(|ui| {
                        ui.spinner();
                        ui.text("正在读取已安装软件包…");
                    });
                } else if apps.is_empty() {
                    ui.text("没有匹配的软件。").muted();
                } else {
                    ui.grid_cols(2).w_fill().gap(12).children(|ui| {
                        for app in &apps {
                            let is_installed = app.packages.iter().all(|p| installed.contains(p));
                            let partial =
                                !is_installed && app.packages.iter().any(|p| installed.contains(p));
                            let t = ui.theme();
                            let (button_clicked, response) = ui
                                .card()
                                .w_fill()
                                .p(16)
                                .gap(8)
                                .hover(|s| s.border(1, t.border_strong))
                                .children_with_response(|ui| {
                                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                                        ui.text(&app.name).font_medium();
                                        if app.recommended {
                                            tag(ui, "推荐", true);
                                        }
                                        if app.pending {
                                            tag(ui, "待验证", false);
                                        }
                                        if is_installed {
                                            tag(ui, "已安装", true);
                                        } else if partial {
                                            tag(ui, "部分安装", false);
                                        }
                                        ui.spacer();
                                    });
                                    ui.text(&app.description).muted().text_sm();
                                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                                        tag(ui, &app.provides, false);
                                        ui.text(&app.source).muted().text_sm();
                                        ui.spacer();
                                        ui.button("查看详情")
                                            .outline()
                                            .small()
                                            .aria_label(format!("查看详情 {}", app.name))
                                            .clicked()
                                    })
                                });
                            if response.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if button_clicked || response.clicked() {
                                open = Some(app.clone());
                            }
                        }
                    });
                }
            });
            ui.row().w_fill().items_center().children(|ui| {
                ui.text("系统更新与仓库配置仍使用原生 Arch 工具（pacman -Syu）")
                    .muted()
                    .text_sm();
            });
            if let Some(app) = open {
                self.open_detail(app, ui);
            }
        });
        if open_local {
            self.route = Route::Local(LocalState::load(self.preview));
        }
    }
}

fn demo_installed(catalog: &Catalog) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for id in ["foot", "thunar"] {
        if let Some(app) = catalog.find(id) {
            set.extend(app.packages.iter().cloned());
        }
    }
    set
}

impl App for Software {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll();
        if self.installed.is_none() && self.rx.is_none() && !self.preview {
            self.start_load(ui);
        }
        self.body(ui);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut preview = cfg!(not(target_os = "linux"));
    let mut leftover_scan: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--preview" => preview = true,
            "--leftover-scan" => {
                let package = args.next().ok_or("--leftover-scan 需要一个包名")?;
                leftover_scan = Some(package);
            }
            "--help" | "-h" => {
                println!("mote-software [--preview] [--leftover-scan <package>]");
                return Ok(());
            }
            other => return Err(format!("不支持的参数：{other}").into()),
        }
    }
    if let Some(package) = leftover_scan {
        match leftover::scan_installed(&package) {
            Ok(candidates) => {
                for candidate in candidates {
                    println!(
                        "{}\t{}\t{}",
                        candidate.confidence.as_str(),
                        candidate.reason,
                        candidate.path.display()
                    );
                }
                return Ok(());
            }
            Err(error) => {
                eprintln!("mote-software: {error}");
                std::process::exit(1);
            }
        }
    }
    cpui::run(
        Options::new(if preview {
            "Mote Software 预览"
        } else {
            "Mote Software"
        })
        .theme(theme())
        .app_id("org.motelinux.Software")
        .size(WIDTH, HEIGHT)
        .min_size(860, 560),
        Software::new(preview),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role, Setup};

    fn preview() -> Harness<Software> {
        let mut fonts = cpui_test::fonts();
        #[cfg(target_os = "macos")]
        fonts.ui.push(cpui::FontSpec::Path(
            "/System/Library/Fonts/Hiragino Sans GB.ttc".into(),
        ));
        #[cfg(not(target_os = "macos"))]
        fonts
            .ui
            .push(cpui::FontSpec::Name("Noto Sans CJK SC".into()));
        Harness::with(
            Setup::new().size(WIDTH, HEIGHT).fonts(fonts).theme(theme()),
            Software::new(true),
        )
    }

    #[test]
    fn preview_install_and_uninstall() {
        let mut h = preview();
        assert!(h.app.installed.as_ref().unwrap().contains("foot"));
        h.click(Role::TextInput, "搜索软件");
        h.type_text("kitty");
        h.settle();
        h.click(Role::Button, "查看详情 Kitty");
        assert!(matches!(h.app.route, Route::Detail(_)));
        h.settle();
        h.click(Role::Button, "预览 2 Kitty");
        match &h.app.route {
            Route::Detail(state) => {
                assert_eq!(state.preview, 1);
                assert_eq!(state.images.len(), 2);
            }
            _ => unreachable!(),
        }
        h.click(Role::Button, "安装 Kitty");
        assert!(!h.app.installed.as_ref().unwrap().contains("kitty"));
        assert!(h.find(Role::Button, "确认安装 Kitty").is_some());
        h.click(Role::Button, "确认安装 Kitty");
        assert!(h.app.installed.as_ref().unwrap().contains("kitty"));
        assert!(h.app.message.contains("预览"));
        h.settle();
        h.click(Role::Button, "卸载 Kitty");
        assert!(h.app.installed.as_ref().unwrap().contains("kitty"));
        h.click(Role::Button, "确认卸载 Kitty");
        assert!(!h.app.installed.as_ref().unwrap().contains("kitty"));
        h.click(Role::Button, "返回软件列表");
        assert!(matches!(h.app.route, Route::Catalog));
        assert_eq!(h.app.query, "kitty");
        h.click(Role::Button, "查看详情 Kitty");
        match &h.app.route {
            Route::Detail(state) => assert_eq!(state.preview, 0),
            _ => unreachable!(),
        }
    }

    #[test]
    fn detail_shows_metadata_plan_and_cancel() {
        let mut h = preview();
        h.click(Role::Button, "查看详情 Kitty");
        h.settle();
        assert!(h.find(Role::Label, "软件包元数据").is_some());
        assert!(h.find(Role::Label, "安装计划").is_some());
        assert!(h.find(Role::Label, "kitty 1.0 (预览)").is_some());
        assert!(h.find(Role::Label, "共 1 个包 · 下载 1.00 MiB").is_some());

        h.click(Role::Button, "安装 Kitty");
        h.settle();
        assert!(h.find(Role::Button, "确认安装 Kitty").is_some());
        h.click(Role::Button, "取消");
        h.settle();
        assert!(h.find(Role::Button, "确认安装 Kitty").is_none());
        assert!(!h.app.installed.as_ref().unwrap().contains("kitty"));
    }

    #[test]
    fn pending_app_has_no_install_button() {
        let mut h = preview();
        h.click(Role::TextInput, "搜索软件");
        h.type_text("vykar");
        h.settle();
        h.click(Role::Button, "查看详情 Vykar");
        assert!(matches!(h.app.route, Route::Detail(_)));
        h.settle();
        assert!(h.find(Role::Button, "安装 Vykar").is_none());
        assert!(h.find(Role::Label, "待验证").is_some());
        assert!(h.find(Role::Button, "预览 1 Vykar").is_some());
    }

    #[test]
    fn category_filter() {
        let mut h = preview();
        h.app.category = "terminal".into();
        h.settle();
        assert!(h.find(Role::Label, "Foot").is_some());
        assert!(h.find(Role::Label, "Thunar").is_none());
    }

    #[test]
    fn local_page_shows_manifest_and_reviewed_pkgbuild() {
        let mut h = preview();
        h.click(Role::Button, "本地来源");
        h.settle();
        assert!(matches!(h.app.route, Route::Local(_)));
        assert!(h.find(Role::Button, "本地条目 demo").is_some());
        assert!(h.find(Role::Label, "demo 1.0-1").is_some());
        assert!(h.find(Role::Label, "pkgver=1.0").is_some());
        h.click(Role::Button, "返回软件目录");
        h.settle();
        assert!(matches!(h.app.route, Route::Catalog));
    }

    #[test]
    fn detail_is_an_isolated_page() {
        let mut h = preview();
        h.click(Role::Button, "查看详情 Foot");
        assert!(matches!(h.app.route, Route::Detail(_)));
        h.settle();
        assert!(h.find(Role::TextInput, "搜索软件").is_none());
        h.click(Role::Button, "返回软件列表");
        assert!(matches!(h.app.route, Route::Catalog));
        assert!(h.find(Role::TextInput, "搜索软件").is_some());
    }

    #[test]
    #[ignore = "manual preview export"]
    fn render() {
        let mut h = preview();
        h.settle();
        h.assert_snapshot("software");
        let foot = h.app.catalog.find("foot").unwrap().clone();
        let mut state = DetailState::new(foot);
        h.app.fill_demo_detail(&mut state);
        h.app.route = Route::Detail(state);
        h.settle();
        h.assert_snapshot("software-detail");
        let vykar = h.app.catalog.find("vykar").unwrap().clone();
        let mut state = DetailState::new(vykar);
        h.app.fill_demo_detail(&mut state);
        h.app.route = Route::Detail(state);
        h.settle();
        h.assert_snapshot("software-detail-pending");
    }
}
