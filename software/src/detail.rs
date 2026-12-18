use crate::tag;
use cpui::{Bitmap, IconName as Icon, Key, Tone, Ui};
use mote_catalog::App as CatalogApp;

pub struct DetailState {
    pub app: CatalogApp,
    pub preview: usize,
    pub images: Vec<Bitmap>,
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
        }
    }
}

pub enum DetailAction {
    Back,
    Install,
    Remove,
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
                    if ui
                        .button("卸载")
                        .outline()
                        .w_fill()
                        .disabled(busy)
                        .aria_label(format!("卸载 {}", state.app.name))
                        .clicked()
                    {
                        action = Some(DetailAction::Remove);
                    }
                    ui.text("卸载使用原生 pacman；被其他包依赖时会被拒绝。")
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
                        action = Some(DetailAction::Install);
                    }
                    ui.text("安装使用原生 pacman 与 Arch 官方仓库；不修改仓库配置。")
                        .muted()
                        .text_sm();
                }
            });
        });
    });
    if let Some(index) = request_preview {
        state.preview = index;
    }
    action
}
