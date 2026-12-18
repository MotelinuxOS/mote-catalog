use crate::leftover;
use crate::tag;
use cpui::{Bitmap, IconName as Icon, Key, Tone, Ui};
use mote_catalog::{App as CatalogApp, PackageInfo, TransactionPreview, format_size};

pub struct CleanupState {
    pub candidates: Vec<leftover::Candidate>,
    pub selected: Vec<bool>,
}

impl CleanupState {
    pub fn new(candidates: Vec<leftover::Candidate>) -> Self {
        let selected = vec![false; candidates.len()];
        Self {
            candidates,
            selected,
        }
    }
}

pub struct DetailState {
    pub app: CatalogApp,
    pub preview: usize,
    pub images: Vec<Bitmap>,
    pub info: Option<Result<Vec<PackageInfo>, String>>,
    pub plan: Option<Result<TransactionPreview, String>>,
    pub confirm: Option<DetailAction>,
    pub leftover: Option<CleanupState>,
    pub remove_orphans: bool,
}

impl DetailState {
    pub fn new(app: CatalogApp) -> Self {
        let images = app
            .previews
            .iter()
            .filter_map(|name| preview_image(name))
            .collect();
        Self {
            app,
            preview: 0,
            images,
            info: None,
            plan: None,
            confirm: None,
            leftover: None,
            remove_orphans: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetailAction {
    Back,
    Install,
    Remove,
    TrashLeftovers,
    DismissLeftovers,
}

fn preview_image(name: &str) -> Option<Bitmap> {
    let bytes: &'static [u8] = match name {
        "foot-terminal" => include_bytes!("../assets/previews/foot-terminal.png"),
        "foot-config" => include_bytes!("../assets/previews/foot-config.png"),
        "kitty-terminal" => include_bytes!("../assets/previews/kitty-terminal.png"),
        "kitty-layout" => include_bytes!("../assets/previews/kitty-layout.png"),
        "thunar-files" => include_bytes!("../assets/previews/thunar-files.png"),
        "thunar-places" => include_bytes!("../assets/previews/thunar-places.png"),
        "restic-backup" => include_bytes!("../assets/previews/restic-backup.png"),
        "restic-restore" => include_bytes!("../assets/previews/restic-restore.png"),
        "vykar-overview" => include_bytes!("../assets/previews/vykar-overview.png"),
        "vykar-restore" => include_bytes!("../assets/previews/vykar-restore.png"),
        _ => return None,
    };
    Bitmap::from_png(bytes).ok()
}

fn source_label(source: &str) -> &str {
    match source {
        "core" => "Arch core 官方仓库",
        "extra" => "Arch extra 官方仓库",
        "mote" => "Mote 自建软件仓库",
        other => other,
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or(text)
}

fn metadata_card(ui: &mut Ui<'_>, state: &DetailState) {
    ui.card().w_fill().p(14).gap(6).children(|ui| {
        ui.text("软件包元数据").text_sm().muted();
        match &state.info {
            None => {
                ui.text("正在读取 pacman 元数据…").muted().text_sm();
            }
            Some(Err(err)) => {
                ui.text(format!("无法读取：{}", first_line(err)))
                    .muted()
                    .text_sm();
            }
            Some(Ok(list)) if list.is_empty() => {
                ui.text("暂无可显示的仓库元数据").muted().text_sm();
            }
            Some(Ok(list)) => {
                for info in list {
                    ui.text(format!("{} {}", info.name, info.version))
                        .font_medium();
                    let sizes = format!(
                        "{} · 下载 {} · 安装 {}",
                        info.repository,
                        info.download_size
                            .map(format_size)
                            .unwrap_or_else(|| "未知".into()),
                        info.installed_size
                            .map(format_size)
                            .unwrap_or_else(|| "未知".into())
                    );
                    ui.text(sizes).muted().text_sm();
                    if !info.licenses.is_empty() {
                        ui.text(format!("许可 {}", info.licenses.join(", ")))
                            .muted()
                            .text_sm();
                    }
                    if !info.depends.is_empty() {
                        let mut deps = info
                            .depends
                            .iter()
                            .take(6)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" ");
                        if info.depends.len() > 6 {
                            deps.push_str(&format!(" 等 {} 项", info.depends.len()));
                        }
                        ui.text(format!("依赖 {deps}")).muted().text_sm();
                    }
                }
            }
        }
    });
}

fn plan_card(ui: &mut Ui<'_>, state: &mut DetailState, installed: bool) {
    if state.app.pending {
        return;
    }
    ui.card().w_fill().p(14).gap(6).children(|ui| {
        ui.text(if installed {
            "移除计划"
        } else {
            "安装计划"
        })
        .text_sm()
        .muted();
        match &state.plan {
            None => {
                ui.text("正在生成事务预览…").muted().text_sm();
            }
            Some(Err(err)) => {
                ui.text(format!("无法生成预览：{}", first_line(err)))
                    .muted()
                    .text_sm();
            }
            Some(Ok(preview)) if preview.packages.is_empty() => {
                ui.text(if installed {
                    "没有需要移除的软件包。"
                } else {
                    "没有需要安装的软件包（可能已安装）。"
                })
                .muted()
                .text_sm();
            }
            Some(Ok(preview)) => {
                let summary = if preview.total_download_size > 0 {
                    format!(
                        "共 {} 个包 · 下载 {}",
                        preview.packages.len(),
                        format_size(preview.total_download_size)
                    )
                } else {
                    format!("共 {} 个包", preview.packages.len())
                };
                ui.text(summary).font_medium();
                for pkg in preview.packages.iter().take(5) {
                    ui.text(format!("{}/{} {}", pkg.repository, pkg.name, pkg.version))
                        .muted()
                        .text_sm();
                }
                if preview.packages.len() > 5 {
                    ui.text(format!("… 另有 {} 个", preview.packages.len() - 5))
                        .muted()
                        .text_sm();
                }
                if installed && !preview.orphans.is_empty() {
                    ui.text(format!(
                        "可一并清理的孤儿依赖：{} 个（未被其他包需要且非显式安装）",
                        preview.orphans.len()
                    ))
                    .muted()
                    .text_sm();
                    for pkg in preview.orphans.iter().take(5) {
                        ui.text(format!("孤儿 {} {}", pkg.name, pkg.version))
                            .muted()
                            .text_sm();
                    }
                    if preview.orphans.len() > 5 {
                        ui.text(format!("… 另有 {} 个孤儿", preview.orphans.len() - 5))
                            .muted()
                            .text_sm();
                    }
                    ui.checkbox(
                        &mut state.remove_orphans,
                        format!("同时移除 {} 个孤儿依赖", preview.orphans.len()),
                    );
                }
            }
        }
    });
}

pub fn view(
    ui: &mut Ui<'_>,
    state: &mut DetailState,
    installed: bool,
    partial: bool,
    busy: bool,
    preview: bool,
    message: &str,
    tone: Tone,
) -> Option<DetailAction> {
    let mut action = None;
    if ui.take_key(Key::Escape) {
        action = Some(DetailAction::Back);
    }
    let mut request_preview = None;
    ui.column().p(20).w_fill().h_fill().gap(12).children(|ui| {
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            if ui
                .button("返回软件列表")
                .outline()
                .small()
                .icon(Icon::ArrowLeft)
                .clicked()
            {
                action = Some(DetailAction::Back);
            }
            ui.text("Mote Software  /  软件详情").muted().text_sm();
            ui.spacer();
            if preview {
                tag(ui, "预览模式", true);
            }
        });

        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.heading(&state.app.name);
            if state.app.recommended {
                tag(ui, "推荐", true);
            }
            tag(ui, &state.app.provides, false);
            ui.text(&state.app.source).muted().text_sm();
            if state.app.pending {
                tag(ui, "待验证", false);
            }
            if installed {
                tag(ui, "已安装", true);
            } else if partial {
                tag(ui, "部分安装", false);
            }
        });
        ui.text(&state.app.description).muted();

        if !message.is_empty() {
            ui.alert(message).tone(tone);
        }
        if let Some(busy) = busy.then(|| state.app.name.clone()) {
            ui.row().items_center().gap(8).children(|ui| {
                ui.spinner();
                ui.text(format!("正在处理 {busy}…"));
            });
        }

        ui.row().w_fill().gap(16).children(|ui| {
            ui.column().w_fill().gap(10).children(|ui| {
                if let Some(image) = state.images.get(state.preview) {
                    ui.image(image).size(560, 315);
                } else {
                    ui.column()
                        .w(560)
                        .h(315)
                        .p(16)
                        .bordered()
                        .bg_muted()
                        .children(|ui| {
                            ui.text("暂无预览图片").muted();
                        });
                }
                if !state.images.is_empty() {
                    ui.row().gap(8).items_center().children(|ui| {
                        for i in 0..state.images.len() {
                            let btn = ui
                                .button(format!("预览 {}", i + 1))
                                .small()
                                .aria_label(format!("预览 {} {}", i + 1, state.app.name));
                            let clicked = if i == state.preview {
                                btn.primary()
                            } else {
                                btn.outline()
                            }
                            .clicked();
                            if clicked {
                                request_preview = Some(i);
                            }
                        }
                        ui.text(format!("{} / {}", state.preview + 1, state.images.len()))
                            .muted()
                            .text_sm();
                    });
                }
                ui.text("界面示意预览 · 实际界面以安装版本为准")
                    .muted()
                    .text_sm();
            });

            ui.column().w(280).gap(10).children(|ui| {
                ui.card().w_fill().p(14).gap(8).children(|ui| {
                    ui.text("软件包").text_sm().muted();
                    ui.text(state.app.packages.join("、")).font_medium();
                    ui.text("来源").text_sm().muted();
                    ui.text(source_label(&state.app.source)).font_medium();
                    ui.text("分类").text_sm().muted();
                    ui.text(&state.app.provides).font_medium();
                });
                metadata_card(ui, state);
                plan_card(ui, state, installed);
                if state.app.pending {
                    ui.button("暂不可装")
                        .outline()
                        .w_fill()
                        .disabled(true)
                        .aria_label(format!("暂不可装 {}", state.app.name));
                    ui.text("待验证条目需先完成上游核实、打包、签名与审核。")
                        .muted()
                        .text_sm();
                } else if installed {
                    let confirming = state.confirm == Some(DetailAction::Remove);
                    if confirming {
                        if ui
                            .button("确认卸载")
                            .primary()
                            .w_fill()
                            .disabled(busy)
                            .aria_label(format!("确认卸载 {}", state.app.name))
                            .clicked()
                        {
                            state.confirm = None;
                            action = Some(DetailAction::Remove);
                        }
                        if ui
                            .button("取消")
                            .outline()
                            .w_fill()
                            .disabled(busy)
                            .aria_label("取消")
                            .clicked()
                        {
                            state.confirm = None;
                        }
                        ui.text("确认后通过 polkit 授权调用原生 pacman 卸载；勾选孤儿依赖时使用递归移除。")
                            .muted()
                            .text_sm();
                    } else {
                        if ui
                            .button("卸载")
                            .outline()
                            .w_fill()
                            .disabled(busy)
                            .aria_label(format!("卸载 {}", state.app.name))
                            .clicked()
                        {
                            state.confirm = Some(DetailAction::Remove);
                        }
                        ui.text("先查看上方移除计划与可清理的孤儿依赖，确认后才会执行。")
                            .muted()
                            .text_sm();
                    }
                } else {
                    let confirming = state.confirm == Some(DetailAction::Install);
                    if confirming {
                        if ui
                            .button("确认安装")
                            .primary()
                            .w_fill()
                            .disabled(busy)
                            .aria_label(format!("确认安装 {}", state.app.name))
                            .clicked()
                        {
                            state.confirm = None;
                            action = Some(DetailAction::Install);
                        }
                        if ui
                            .button("取消")
                            .outline()
                            .w_fill()
                            .disabled(busy)
                            .aria_label("取消")
                            .clicked()
                        {
                            state.confirm = None;
                        }
                        ui.text("确认后通过 polkit 授权调用原生 pacman 安装。")
                            .muted()
                            .text_sm();
                    } else {
                        if ui
                            .button("安装")
                            .primary()
                            .w_fill()
                            .disabled(busy)
                            .aria_label(format!("安装 {}", state.app.name))
                            .clicked()
                        {
                            state.confirm = Some(DetailAction::Install);
                        }
                        ui.text("先查看上方安装计划，确认后才会执行。")
                            .muted()
                            .text_sm();
                    }
                }
            });
        });

        if let Some(cleanup) = &mut state.leftover {
            ui.card().w_fill().p(14).gap(8).children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text("清理卸载残留").font_medium();
                    ui.spacer();
                    tag(ui, "仅扫描家目录 · 仅移入回收站", false);
                });
                if cleanup.candidates.is_empty() {
                    ui.text("未发现明显的用户目录残留。").muted().text_sm();
                    if ui
                        .button("关闭")
                        .outline()
                        .small()
                        .disabled(busy)
                        .aria_label("关闭残留清理")
                        .clicked()
                    {
                        action = Some(DetailAction::DismissLeftovers);
                    }
                } else {
                    for i in 0..cleanup.candidates.len() {
                        let candidate = &cleanup.candidates[i];
                        let label = format!(
                            "{}  {}  —  {}",
                            candidate.confidence.as_str(),
                            candidate.path.display(),
                            candidate.reason
                        );
                        ui.checkbox(&mut cleanup.selected[i], label).disabled(busy);
                    }
                    let selected = cleanup.selected.iter().filter(|on| **on).count();
                    if ui
                        .button(format!("移入回收站（{selected}）"))
                        .primary()
                        .small()
                        .disabled(busy || selected == 0)
                        .aria_label(format!("移入回收站 {selected} 项"))
                        .clicked()
                    {
                        action = Some(DetailAction::TrashLeftovers);
                    }
                    if ui
                        .button("跳过")
                        .outline()
                        .small()
                        .disabled(busy)
                        .aria_label("跳过残留清理")
                        .clicked()
                    {
                        action = Some(DetailAction::DismissLeftovers);
                    }
                    ui.text("默认不选中任何项；执行前会再次校验路径，受保护目录、符号链接和家目录外路径一律拒绝，不做永久删除。")
                        .muted()
                        .text_sm();
                }
            });
        }
    });
    if let Some(index) = request_preview {
        state.preview = index;
    }
    action
}
