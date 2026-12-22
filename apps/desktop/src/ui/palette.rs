use super::{Action, EditorApp};
use eframe::egui;

impl EditorApp {
    pub(super) fn command_palette(&mut self, context: &egui::Context) {
        if !self.palette_open || self.close_target.is_some() {
            return;
        }
        let mut execute: Option<Action> = None;
        let (up, down, enter) = context.input_mut(|input| {
            let none = egui::Modifiers::NONE;
            (
                input.consume_key(none, egui::Key::ArrowUp),
                input.consume_key(none, egui::Key::ArrowDown),
                input.key_pressed(egui::Key::Enter),
            )
        });
        let colors = crate::style::palette(context.global_style().visuals.dark_mode);
        let screen = context.content_rect();
        let width = 560.0_f32.min(screen.width() - 32.0);
        let id = egui::Id::new("palette");
        let response = egui::Modal::new(id)
            .area(
                egui::Area::new(id)
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 72.0)),
            )
            .backdrop_color(egui::Color32::from_black_alpha(90))
            .frame(
                egui::Frame::new()
                    .fill(colors.panel)
                    .corner_radius(8)
                    .inner_margin(8),
            )
            .show(context, |ui| {
                ui.set_width(width);
                let query = ui.add(
                    egui::TextEdit::singleline(&mut self.palette_query)
                        .hint_text("What do you want to do?")
                        .font(egui::FontId::proportional(16.0))
                        .margin(egui::Margin::symmetric(12, 10))
                        .desired_width(f32::INFINITY)
                        .char_limit(128),
                );
                if self.palette_focus {
                    query.request_focus();
                    self.palette_focus = false;
                    self.palette_choice = 0;
                }
                if query.changed() {
                    self.palette_choice = 0;
                }
                let mut found = super::commands::find(&self.palette_query)
                    .into_iter()
                    .map(|entry| (entry, self.available(entry.action)))
                    .collect::<Vec<_>>();
                // What can run now comes first; the rest shows what the app can do.
                found.sort_by_key(|(_, enabled)| !*enabled);
                let ready = found.iter().filter(|(_, enabled)| *enabled).count();
                if down && ready > 0 {
                    self.palette_choice = (self.palette_choice + 1) % ready;
                }
                if up && ready > 0 {
                    self.palette_choice = (self.palette_choice + ready - 1) % ready;
                }
                self.palette_choice = self.palette_choice.min(ready.saturating_sub(1));
                if found.is_empty() {
                    ui.add_space(4.0);
                    ui.weak(
                        "  No command found. Try a shorter word, such as \"page\" or \"sign\".",
                    );
                    ui.add_space(4.0);
                }
                let mut position = 0;
                egui::ScrollArea::vertical()
                    .max_height((screen.height() - 200.0).clamp(100.0, 416.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (entry, enabled) in found {
                            let current = enabled && position == self.palette_choice;
                            position += usize::from(enabled);
                            let hint = super::shortcuts::hint(context, entry.action);
                            let response = row(ui, entry, hint.as_deref(), enabled, current);
                            if current && (up || down) {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() || (current && enter) {
                                execute = Some(entry.action);
                            }
                        }
                    });
            });
        self.palette_open = !response.should_close();
        if let Some(action) = execute {
            self.palette_open = false;
            self.perform(action, context);
        }
    }
}

fn row(
    ui: &mut egui::Ui,
    entry: &super::commands::Entry,
    hint: Option<&str>,
    enabled: bool,
    current: bool,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, current, entry.label)
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let colors = crate::style::palette(ui.visuals().dark_mode);
    let painter = ui.painter();
    if current || (enabled && response.hovered()) {
        painter.rect_filled(rect, 5.0, colors.tint);
    }
    let fade = |color: egui::Color32| {
        if enabled {
            color
        } else {
            color.gamma_multiply(0.5)
        }
    };
    let color = fade(if current { colors.on_tint } else { colors.text });
    let muted = fade(if current {
        colors.on_tint
    } else {
        colors.muted
    });
    let middle = rect.center().y;
    if let Some(glyph) = entry.icon() {
        painter.text(
            egui::pos2(rect.left() + 22.0, middle),
            egui::Align2::CENTER_CENTER,
            glyph,
            crate::style::icon_font(16.0),
            muted,
        );
    }
    painter.text(
        egui::pos2(rect.left() + 44.0, middle),
        egui::Align2::LEFT_CENTER,
        entry.label,
        egui::FontId::proportional(14.0),
        color,
    );
    painter.text(
        egui::pos2(rect.right() - 14.0, middle),
        egui::Align2::RIGHT_CENTER,
        hint.unwrap_or_default(),
        egui::FontId::proportional(12.5),
        muted,
    );
    response
}
