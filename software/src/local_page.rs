//! Read-only GUI review page for optional local build entries.
//! Build/install actions remain in `motectl local`; this page never executes them.

use crate::tag;
use cpui::{IconName as Icon, Ui};
use mote_catalog::{
    local::{self, LocalPackage, PkgbuildInfo},
    risk::RiskLevel,
};
use std::{fs, path::PathBuf};

pub struct LocalState {
    pub entries: Vec<LocalPackage>,
    pub selected: Option<usize>,
    pub info: Option<PkgbuildInfo>,
    pub snapshot_path: Option<PathBuf>,
    pub lines: Vec<String>,
    pub note: String,
    pub preview: bool,
}

impl LocalState {
    pub fn load(preview: bool) -> Self {
        if preview {
            let entry = LocalPackage {
                id: "demo".into(),
                name: "Demo".into(),
                description: "预览示例".into(),
                source: "local".into(),
                upstream: String::new(),
                pkgbase: "demo".into(),
                pkgbuild_sha256: "a".repeat(64),
                artifact_sha256: String::new(),
                installed_version: String::new(),
                status: "review".into(),
                checked_at: String::new(),
            };
            return Self {
                entries: vec![entry],
                selected: Some(0),
                info: Some(demo_info()),
                snapshot_path: None,
                lines: vec![
                    "pkgbase=demo".into(),
                    "pkgver=1.0".into(),
                    "pkgrel=1".into(),
                    "depends=(git)".into(),
                    "license=(MIT)".into(),
                ],
                note: "预览示例；不读取真实清单".into(),
                preview,
            };
        }
        let mut state = Self {
            entries: Vec::new(),
            selected: None,
            info: None,
            snapshot_path: None,
            lines: Vec::new(),
            note: String::new(),
            preview,
        };
        match local::load() {
            Ok(manifest) => {
                state.entries = manifest.packages;
                if !state.entries.is_empty() {
                    state.selected = Some(0);
                    state.load_selected();
                }
            }
            Err(err) => state.note = format!("无法读取本地清单：{err}"),
        }
        state
    }

    pub fn select(&mut self, index: usize) {
        if index < self.entries.len() {
            self.selected = Some(index);
            self.load_selected();
        }
    }

    fn load_selected(&mut self) {
        let Some(index) = self.selected else { return };
        let Some(pkg) = self.entries.get(index) else {
            return;
        };
        let id = pkg.id.clone();
        self.info = None;
        self.snapshot_path = None;
        self.lines.clear();
        match local::review_snapshot(&id) {
            Ok(Some((path, info))) => {
                self.snapshot_path = Some(path.clone());
                self.info = Some(info);
                match fs::read_to_string(&path) {
                    Ok(text) => self.lines = text.lines().map(str::to_owned).collect(),
                    Err(err) => self.note = format!("无法读取审阅快照：{err}"),
                }
            }
            Ok(None) => self.note = "尚未记录已审阅 PKGBUILD 快照".into(),
            Err(err) => self.note = err,
        }
    }
}

fn demo_info() -> PkgbuildInfo {
    PkgbuildInfo {
        file: "preview/PKGBUILD".into(),
        sha256: "a".repeat(64),
        pkgbase: "demo".into(),
        pkgver: "1.0".into(),
        pkgrel: "1".into(),
        depends: vec!["git".into()],
        makedepends: Vec::new(),
        licenses: vec!["MIT".into()],
        sources: Vec::new(),
        risk: Default::default(),
    }
}

pub enum LocalAction {
    Back,
    Refresh,
    Select(usize),
}

pub fn view(ui: &mut Ui<'_>, state: &LocalState) -> Option<LocalAction> {
    let mut action = None;
    ui.column().p(20).w_fill().h_fill().gap(12).children(|ui| {
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            if ui
                .button("返回软件目录")
                .outline()
                .small()
                .icon(Icon::ArrowLeft)
                .clicked()
            {
                action = Some(LocalAction::Back);
            }
            ui.heading("本地来源（只读审阅）");
            ui.spacer();
            if state.preview {
                tag(ui, "预览模式", true);
            }
            if ui.button("刷新").outline().small().clicked() {
                action = Some(LocalAction::Refresh);
            }
        });
        ui.text("仅查看本地清单与已审阅 PKGBUILD；构建/安装请使用 motectl local（需 --reviewed 与 bwrap）")
            .muted()
            .text_sm();
        if !state.note.is_empty() {
            ui.text(&state.note).muted().text_sm();
        }
        if state.entries.is_empty() {
            ui.text("没有本地构建条目。").muted();
            return;
        }
        ui.row().w_fill().h_fill().gap(12).children(|ui| {
            ui.column().w(280).h_fill().gap(6).children(|ui| {
                ui.scroll().w_fill().h_fill().children(|ui| {
                    for (index, pkg) in state.entries.iter().enumerate() {
                        let selected = state.selected == Some(index);
                        let button = ui
                            .button(format!("{}  ·  {}  ·  {}", pkg.id, pkg.source, pkg.status))
                            .w_fill()
                            .small()
                            .aria_label(format!("本地条目 {}", pkg.id));
                        if (if selected {
                            button.primary()
                        } else {
                            button.outline()
                        })
                        .clicked()
                        {
                            action = Some(LocalAction::Select(index));
                        }
                    }
                });
            });
            ui.column().w_fill().h_fill().gap(8).children(|ui| {
                let Some(index) = state.selected else {
                    ui.text("选择左侧条目查看详情").muted();
                    return;
                };
                let Some(pkg) = state.entries.get(index) else {
                    return;
                };
                ui.card().w_fill().p(14).gap(6).children(|ui| {
                    ui.row().items_center().gap(8).children(|ui| {
                        ui.text(&pkg.id).font_medium();
                        tag(ui, &pkg.source, false);
                        tag(ui, &pkg.status, false);
                    });
                    if !pkg.upstream.is_empty() {
                        ui.text(format!("upstream: {}", pkg.upstream)).text_sm().muted();
                    }
                    if !pkg.pkgbase.is_empty() {
                        ui.text(format!("pkgbase: {}", pkg.pkgbase)).text_sm().muted();
                    }
                    if !pkg.installed_version.is_empty() {
                        ui.text(format!("installed: {}", pkg.installed_version))
                            .text_sm()
                            .muted();
                    }
                    ui.text(format!("pkgbuild_sha256: {}", pkg.pkgbuild_sha256))
                        .text_sm()
                        .muted();
                });
                if let Some(info) = &state.info {
                    ui.card().w_fill().p(14).gap(6).children(|ui| {
                        ui.text("审阅解析").text_sm().muted();
                        ui.text(format!(
                            "{} {}-{}",
                            info.pkgbase,
                            if info.pkgver.is_empty() { "?" } else { &info.pkgver },
                            if info.pkgrel.is_empty() { "?" } else { &info.pkgrel }
                        ))
                        .font_medium();
                        if !info.licenses.is_empty() {
                            ui.text(format!("许可：{}", info.licenses.join(", ")))
                                .text_sm()
                                .muted();
                        }
                        if !info.depends.is_empty() {
                            ui.text(format!("依赖：{}", info.depends.join(" ")))
                                .text_sm()
                                .muted();
                        }
                        if !info.makedepends.is_empty() {
                            ui.text(format!("构建依赖：{}", info.makedepends.join(" ")))
                                .text_sm()
                                .muted();
                        }
                    });
                    ui.card().w_fill().p(14).gap(6).children(|ui| {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text("第三方来源风险（固定规则）").text_sm().muted();
                            ui.spacer();
                            tag(
                                ui,
                                &format!("风险{}", info.risk.level.label()),
                                !matches!(info.risk.level, RiskLevel::Low),
                            );
                        });
                        ui.text(format!(
                            "等级：{}（{}） · 发现 {} 条",
                            info.risk.level.label(),
                            info.risk.level.as_str(),
                            info.risk.findings.len()
                        ))
                        .font_medium();
                        if info.risk.findings.is_empty() {
                            ui.text("固定规则未发现中/高风险信号；低风险不等于安全保证。")
                                .muted()
                                .text_sm();
                        }
                        for finding in &info.risk.findings {
                            ui.text(format!(
                                "[{}] {} 第 {} 行：{}",
                                finding.severity.as_str(),
                                finding.rule,
                                finding.line,
                                finding.message
                            ))
                            .text_sm();
                            if !finding.excerpt.is_empty() {
                                ui.text(format!("  {}", finding.excerpt))
                                    .muted()
                                    .text_sm();
                            }
                        }
                        ui.text("仅按固定规则定级并引用 PKGBUILD 原文；不调用模型、不执行代码。")
                            .muted()
                            .text_sm();
                    });
                }
                ui.text("PKGBUILD（已审阅快照）").font_medium();
                if let Some(path) = &state.snapshot_path {
                    ui.text(path.display().to_string()).text_sm().muted();
                }
                ui.scroll().w_fill().h_fill().bordered().p(10).children(|ui| {
                    if state.lines.is_empty() {
                        ui.text("暂无快照文本").muted().text_sm();
                    } else {
                        for line in &state.lines {
                            ui.text(if line.is_empty() { " " } else { line })
                                .text_sm();
                        }
                    }
                });
            });
        });
    });
    action
}
