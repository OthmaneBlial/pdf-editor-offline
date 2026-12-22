//! Starting points: the welcome page, recent files, dropped files and notices.

use super::EditorApp;
use eframe::egui;
use std::path::PathBuf;

const NOTICE_SECONDS: f64 = 4.0;

/// A short confirmation shown over the canvas.
pub(super) struct Notice {
    text: String,
    until: f64,
}

fn is_image(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            ["png", "jpg", "jpeg"].contains(&extension.to_ascii_lowercase().as_str())
        })
}

impl EditorApp {
    /// Queue files from the command line, a drop or the recent list.
    pub(super) fn open_files(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let (images, documents): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(|path| is_image(path));
        self.open_queue.extend(documents);
        if !images.is_empty() && !self.start_image_conversion(images) {
            self.message = "Images were not imported. Try again when the document is ready.".into();
        }
    }

    /// Open the next queued file once nothing else needs an answer.
    pub(super) fn open_queued(&mut self) {
        if self.busy
            || self.open_queue.is_empty()
            || self.password_dialog.is_some()
            || self.pending_open.is_some()
            || self.close_target.is_some()
            || self.recovery.open
        {
            return;
        }
        if self.tabs.len() >= crate::worker::MAX_TABS {
            self.open_queue.clear();
            self.message = "Close a document before opening another one.".into();
            return;
        }
        let Some(path) = self.open_queue.pop_front() else {
            return;
        };
        let path = std::path::absolute(&path).unwrap_or(path);
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.path == path && !tab.status.dirty)
        {
            self.active = Some(tab.id);
            return;
        }
        if !path.is_file() {
            self.message = format!("{} is no longer available.", path.display());
            self.settings.forget(&path);
            self.save_settings();
            return;
        }
        self.begin_open(path);
    }

    pub(super) fn save_settings(&mut self) {
        if let Some(file) = &self.settings_file
            && self.settings.save(file).is_err()
        {
            // Preferences are optional; losing them must not interrupt work.
            self.settings_file = None;
        }
    }

    pub(super) fn dropped_files(&mut self, context: &egui::Context) {
        let (dropped, hovering) = context.input(|input| {
            (
                input
                    .raw
                    .dropped_files
                    .iter()
                    .map(|file| file.path().to_owned())
                    .collect::<Vec<_>>(),
                !input.raw.hovered_files.is_empty(),
            )
        });
        self.open_files(dropped);
        if hovering {
            let screen = context.content_rect();
            let painter = context.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop-target"),
            ));
            let colors = crate::style::palette(context.global_style().visuals.dark_mode);
            painter.rect_filled(screen, 0.0, colors.chrome.gamma_multiply(0.9));
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                "Drop PDF files to open them\nDrop PNG or JPEG images to make a PDF",
                crate::style::medium(20.0),
                colors.on_chrome,
            );
        }
    }

    pub(super) fn welcome(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        let mut clear = false;
        let dark = ui.visuals().dark_mode;
        let colors = crate::style::palette(dark);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = 520.0_f32.min(ui.available_width() - 48.0);
                let recent = self.settings.recent.clone();
                let rows = recent.len() as f32;
                let content = 210.0 + if recent.is_empty() { 0.0 } else { 60.0 + rows * 52.0 };
                ui.add_space(((ui.available_height() - content) / 2.0).max(32.0));
                ui.vertical_centered(|ui| {
                    ui.set_max_width(width);
                    ui.heading("Open a PDF to start");
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(
                            "Read, edit, sign and organize documents. Everything stays on this computer.",
                        )
                        .color(colors.muted),
                    );
                    ui.add_space(20.0);
                    if ui
                        .add_enabled(
                            !self.busy,
                            crate::style::primary("Open PDF", dark)
                                .min_size(egui::vec2(180.0, 40.0)),
                        )
                        .clicked()
                    {
                        self.open();
                    }
                    ui.add_space(8.0);
                    if ui
                        .add_enabled(
                            !self.busy,
                            egui::Button::new("Make a PDF from images").frame(false),
                        )
                        .clicked()
                    {
                        self.import_images();
                    }
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("You can also drop files anywhere in this window.")
                            .small()
                            .color(colors.muted),
                    );
                });
                if recent.is_empty() {
                    return;
                }
                ui.add_space(28.0);
                let left = ((ui.available_width() - width) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(left);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Recent").font(crate::style::medium(14.0)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    clear = ui
                                        .add(egui::Button::new("Clear list").small().frame(false))
                                        .on_hover_text(
                                            "Forget these names. The files are not touched.",
                                        )
                                        .clicked();
                                },
                            );
                        });
                        for path in &recent {
                            if recent_row(ui, path, width, !self.busy) {
                                open = Some(path.clone());
                            }
                        }
                    });
                });
                ui.add_space(24.0);
            });
        if clear {
            self.settings.recent.clear();
            self.save_settings();
        }
        self.open_files(open);
    }

    /// Show each finished operation briefly, without covering progress text.
    pub(super) fn notices(&mut self, context: &egui::Context) {
        let now = context.input(|input| input.time);
        if self.message != self.last_message {
            self.last_message = self.message.clone();
            if !self.message.ends_with('…') && !self.message.is_empty() {
                self.notice = Some(Notice {
                    text: self.message.clone(),
                    until: now + NOTICE_SECONDS,
                });
            }
        }
        let Some(notice) = &self.notice else { return };
        if now >= notice.until {
            self.notice = None;
            return;
        }
        context.request_repaint_after_secs((notice.until - now) as f32);
        let colors = crate::style::palette(context.global_style().visuals.dark_mode);
        egui::Area::new("notice".into())
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -56.0))
            .interactable(false)
            .show(context, |ui| {
                egui::Frame::new()
                    .fill(colors.chrome)
                    .stroke(egui::Stroke::new(1.0, colors.border))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(520.0);
                        ui.label(egui::RichText::new(&notice.text).color(colors.on_chrome));
                    });
            });
    }
}

fn recent_row(ui: &mut egui::Ui, path: &std::path::Path, width: f32, enabled: bool) -> bool {
    let name = path
        .file_name()
        .map_or_else(|| "PDF".into(), |name| name.to_string_lossy());
    let folder = path
        .parent()
        .map_or_else(String::new, |parent| parent.display().to_string());
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rectangle, response) = ui.allocate_exact_size(egui::vec2(width, 44.0), sense);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, format!("Open {name}"))
    });
    let visuals = ui.visuals();
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rectangle, 5.0, visuals.widgets.hovered.bg_fill);
    }
    let text = |text: String, top: f32, font: egui::FontId, color: egui::Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width - 24.0);
        let galley = ui.painter().layout_job(job);
        ui.painter()
            .galley(rectangle.min + egui::vec2(12.0, top), galley, color);
    };
    text(
        name.into_owned(),
        5.0,
        crate::style::medium(14.0),
        visuals.text_color(),
    );
    text(
        folder,
        24.0,
        egui::FontId::proportional(12.0),
        visuals.weak_text_color(),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(path.display().to_string())
        .clicked()
}
