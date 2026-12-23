//! Starting points: the welcome page, recent files, dropped files and notices.

use super::{Action, EditorApp};
use crate::icons;
use eframe::egui;
use std::path::PathBuf;

const NOTICE_SECONDS: f64 = 4.0;
const ROW: f32 = 44.0;

/// What people come to do, each leading from the file dialog to the right tool.
const TASKS: [(char, &str, Action); 7] = [
    (icons::TYPE, "Add text to a PDF", Action::TextOverlay),
    (icons::PEN_LINE, "Fill in a form", Action::Forms),
    (icons::SIGNATURE, "Sign a document", Action::VisualSignature),
    (icons::COMBINE, "Merge several PDF files", Action::Merge),
    (icons::FILE_OUTPUT, "Extract pages", Action::ExtractPages),
    (icons::IMAGES, "Make a PDF from images", Action::Images),
    (icons::SHIELD, "Remove hidden data", Action::Sanitize),
];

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
        let mut task = None;
        let mut browse = false;
        let dark = ui.visuals().dark_mode;
        let colors = crate::style::palette(dark);
        let recent = self.settings.recent.clone();
        let available = ui.available_size();
        let wide = !recent.is_empty() && available.x > 860.0;
        let column = 380.0_f32.min(available.x - 48.0);
        let gap = 56.0;
        let width = if wide { column * 2.0 + gap } else { column };
        let rows = |count: usize| count as f32 * ROW;
        let tasks = rows(TASKS.len()) + 34.0;
        let files = rows(recent.len()) + 34.0;
        let content = 176.0 + if wide { tasks.max(files) } else { tasks };
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(((available.y - content) * 0.42).max(32.0));
                ui.horizontal(|ui| {
                    ui.add_space(((available.x - width) / 2.0).max(16.0));
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.heading("Open a PDF to start");
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new("Everything stays on this computer.")
                                .size(15.0)
                                .color(colors.muted),
                        );
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            browse = ui
                                .add_enabled(
                                    !self.busy,
                                    crate::style::primary("Open PDF", dark)
                                        .min_size(egui::vec2(150.0, 40.0)),
                                )
                                .clicked();
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new("or drop files in this window")
                                    .color(colors.muted),
                            );
                        });
                        ui.add_space(30.0);
                        let list = |ui: &mut egui::Ui, task: &mut Option<Action>| {
                            ui.vertical(|ui| {
                                ui.set_width(column);
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("Or start with a task")
                                            .font(crate::style::medium(14.0)),
                                    );
                                });
                                ui.add_space(8.0);
                                for (icon, label, action) in TASKS {
                                    if task_row(ui, icon, label, column, !self.busy) {
                                        *task = Some(action);
                                    }
                                }
                            });
                        };
                        let documents = |ui: &mut egui::Ui, open: &mut Option<PathBuf>| {
                            let mut clear = false;
                            ui.vertical(|ui| {
                                ui.set_width(column);
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("Recent").font(crate::style::medium(14.0)),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            clear = ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Clear list")
                                                            .small()
                                                            .color(colors.muted),
                                                    )
                                                    .small()
                                                    .frame(false),
                                                )
                                                .on_hover_text(
                                                    "Forget these names. The files are not touched.",
                                                )
                                                .clicked();
                                        },
                                    );
                                });
                                ui.add_space(8.0);
                                for path in &recent {
                                    if recent_row(ui, path, column, !self.busy) {
                                        *open = Some(path.clone());
                                    }
                                }
                            });
                            clear
                        };
                        if wide {
                            ui.horizontal_top(|ui| {
                                clear = documents(ui, &mut open);
                                ui.add_space(gap - 8.0);
                                list(ui, &mut task);
                            });
                        } else {
                            if !recent.is_empty() {
                                clear = documents(ui, &mut open);
                                ui.add_space(26.0);
                            }
                            list(ui, &mut task);
                        }
                    });
                });
                ui.add_space(32.0);
            });
        if clear {
            self.settings.recent.clear();
            self.save_settings();
        }
        if browse {
            self.open();
        }
        if let Some(task) = task {
            self.start_task(task);
        }
        self.open_files(open);
    }

    /// Ask for the files a task needs, then go straight to its tool.
    fn start_task(&mut self, task: Action) {
        if task == Action::Images {
            self.import_images();
            return;
        }
        if self.busy || self.tabs.len() >= crate::worker::MAX_TABS {
            return;
        }
        let dialog = rfd::FileDialog::new().add_filter("PDF document", &["pdf"]);
        let mut paths = if task == Action::Merge {
            dialog
                .set_title("Choose the PDF files to merge")
                .pick_files()
                .unwrap_or_default()
        } else {
            dialog.pick_file().into_iter().collect()
        };
        if paths.is_empty() {
            return;
        }
        let first = paths.remove(0);
        let id = self.next_id;
        if self.begin_open(first) {
            self.task = Some((id, task, paths));
        }
    }

    /// Continue the chosen task once its document is open.
    pub(super) fn continue_task(&mut self, context: &egui::Context) {
        let Some((id, action, _)) = self.task else {
            return;
        };
        if self.busy || self.password_dialog.is_some() || self.pending_open.is_some() {
            return;
        }
        let Some((_, _, files)) = self.task.take() else {
            return;
        };
        if self.active != Some(id) {
            return;
        }
        if !self.available(action) {
            self.message = "This document is read only, so this task cannot be done here.".into();
            return;
        }
        self.perform(action, context);
        if action == Action::Merge {
            self.add_merge_files(files);
        }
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

/// One clickable line of the welcome page: a picture, a name and an optional detail.
fn line(
    ui: &mut egui::Ui,
    icon: char,
    (name, detail): (&str, &str),
    width: f32,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW), sense);
    let colors = crate::style::palette(ui.visuals().dark_mode);
    let hot = enabled && (response.hovered() || response.has_focus());
    let painter = ui.painter();
    if hot {
        painter.rect_filled(rect, 5.0, colors.tint);
    } else {
        painter.hline(
            rect.x_range(),
            rect.bottom(),
            egui::Stroke::new(1.0, colors.border),
        );
    }
    painter.text(
        egui::pos2(rect.left() + 20.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon,
        crate::style::icon_font(18.0),
        if hot || ui.visuals().dark_mode {
            colors.on_tint
        } else {
            colors.selection
        },
    );
    let left = 46.0;
    let text = |text: &str, center: f32, font: egui::FontId, color: egui::Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width - left - 12.0);
        let galley = painter.layout_job(job);
        let top = center - galley.size().y / 2.0;
        painter.galley(egui::pos2(rect.left() + left, top), galley, color);
    };
    let color = if hot { colors.on_tint } else { colors.text };
    let name_font = egui::FontId::proportional(14.5);
    if detail.is_empty() {
        text(name, rect.center().y, name_font, color);
    } else {
        text(name, rect.top() + 15.0, name_font, color);
        text(
            detail,
            rect.top() + 32.0,
            egui::FontId::proportional(11.5),
            colors.muted,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn task_row(ui: &mut egui::Ui, icon: char, label: &str, width: f32, enabled: bool) -> bool {
    let response = line(ui, icon, (label, ""), width, enabled);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    response.clicked()
}

fn recent_row(ui: &mut egui::Ui, path: &std::path::Path, width: f32, enabled: bool) -> bool {
    let name = path
        .file_name()
        .map_or_else(|| "PDF".into(), |name| name.to_string_lossy());
    let folder = path
        .parent()
        .map_or_else(String::new, |parent| parent.display().to_string());
    let response = line(ui, icons::FILE_TEXT, (&name, &folder), width, enabled);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, format!("Open {name}"))
    });
    response.on_hover_text(path.display().to_string()).clicked()
}
