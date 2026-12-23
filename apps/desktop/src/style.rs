use eframe::egui;

/// Colors by role. The shell is signal blue, paper stays the brightest surface,
/// and yellow is kept for "you are here" and search results.
pub struct Palette {
    pub canvas: egui::Color32,
    pub panel: egui::Color32,
    pub inset: egui::Color32,
    pub text: egui::Color32,
    pub muted: egui::Color32,
    pub border: egui::Color32,
    pub chrome: egui::Color32,
    pub chrome_raised: egui::Color32,
    pub on_chrome: egui::Color32,
    pub on_chrome_muted: egui::Color32,
    /// Primary action, chosen tool and current page.
    pub selection: egui::Color32,
    pub on_selection: egui::Color32,
    /// Quiet background of a chosen or hovered item.
    pub tint: egui::Color32,
    pub on_tint: egui::Color32,
    pub signal: egui::Color32,
    pub danger: egui::Color32,
}

pub fn palette(dark: bool) -> Palette {
    use egui::Color32 as C;
    if dark {
        Palette {
            canvas: C::from_rgb(13, 17, 29),
            panel: C::from_rgb(24, 30, 48),
            inset: C::from_rgb(34, 42, 65),
            text: C::from_rgb(236, 239, 247),
            muted: C::from_rgb(163, 173, 197),
            border: C::from_rgb(50, 60, 89),
            chrome: C::from_rgb(20, 28, 60),
            chrome_raised: C::from_rgb(40, 52, 98),
            on_chrome: C::from_rgb(244, 246, 252),
            on_chrome_muted: C::from_rgb(178, 189, 222),
            selection: C::from_rgb(62, 91, 190),
            on_selection: C::WHITE,
            tint: C::from_rgb(43, 55, 94),
            on_tint: C::from_rgb(214, 224, 255),
            signal: C::from_rgb(255, 204, 41),
            danger: C::from_rgb(255, 172, 160),
        }
    } else {
        Palette {
            canvas: C::from_rgb(222, 227, 236),
            panel: C::from_rgb(247, 248, 251),
            inset: C::from_rgb(235, 239, 246),
            text: C::from_rgb(22, 28, 46),
            muted: C::from_rgb(84, 95, 120),
            border: C::from_rgb(209, 215, 227),
            chrome: C::from_rgb(30, 46, 104),
            chrome_raised: C::from_rgb(54, 73, 143),
            on_chrome: C::WHITE,
            on_chrome_muted: C::from_rgb(196, 206, 236),
            selection: C::from_rgb(42, 67, 152),
            on_selection: C::WHITE,
            tint: C::from_rgb(218, 226, 246),
            on_tint: C::from_rgb(30, 46, 104),
            signal: C::from_rgb(255, 201, 23),
            danger: C::from_rgb(163, 36, 28),
        }
    }
}

pub const TOP_BAR: f32 = 42.0;
pub const TOOLBAR: f32 = 46.0;
/// Width of the panel that holds the open tool, beside the page.
pub const TOOL_PANEL: f32 = 348.0;

pub fn medium(size: f32) -> egui::FontId {
    egui::FontId::new(
        size,
        egui::FontFamily::Name(crate::fonts::MEDIUM_FAMILY.into()),
    )
}

pub fn icon_font(size: f32) -> egui::FontId {
    egui::FontId::new(
        size,
        egui::FontFamily::Name(crate::fonts::ICON_FAMILY.into()),
    )
}

pub fn icon(glyph: char, size: f32) -> egui::RichText {
    egui::RichText::new(glyph).font(icon_font(size))
}

/// Square button with an icon. Its name is shown on hover and read aloud.
pub fn icon_button(
    ui: &mut egui::Ui,
    glyph: char,
    name: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let colors = palette(ui.ctx().global_style().visuals.dark_mode);
    ui.scope(|ui| {
        if !enabled {
            ui.disable();
        }
        let (area, response) = ui.allocate_exact_size(egui::vec2(32.0, 30.0), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, name)
        });
        let lit = selected || (enabled && (response.hovered() || response.has_focus()));
        let ink = if lit { colors.on_tint } else { colors.text };
        if lit {
            ui.painter().rect_filled(area, 4.0, colors.tint);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                area,
                4.0,
                egui::Stroke::new(2.0, colors.selection),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            icon_font(17.0),
            ink,
        );
        response.on_hover_text(name).on_disabled_hover_text(name)
    })
    .inner
}

/// Buttons without a resting background, for bars and lists.
pub fn flat(ui: &mut egui::Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    widgets.inactive.bg_stroke = egui::Stroke::NONE;
    widgets.hovered.bg_stroke = egui::Stroke::NONE;
    widgets.active.bg_stroke = egui::Stroke::NONE;
    widgets.open.bg_stroke = egui::Stroke::NONE;
}

/// A tool docked at the right edge, over the space the workstation reserves for it.
pub struct ToolPanel<'open> {
    title: String,
    open: Option<&'open mut bool>,
}

pub fn tool_panel<'open>(_context: &egui::Context, title: &str) -> ToolPanel<'open> {
    ToolPanel {
        title: title.into(),
        open: None,
    }
}

impl<'open> ToolPanel<'open> {
    /// Show a close button that clears the flag.
    pub fn open(mut self, open: &'open mut bool) -> Self {
        self.open = Some(open);
        self
    }

    pub fn show(self, context: &egui::Context, content: impl FnOnce(&mut egui::Ui)) {
        let colors = palette(context.global_style().visuals.dark_mode);
        let screen = context.content_rect();
        let width = tool_width(screen.width());
        let top = (TOP_BAR + TOOLBAR).min(screen.height() * 0.2);
        egui::Window::new(&self.title)
            .id(egui::Id::new(("tool-panel", &self.title)))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .vscroll(false)
            .frame(egui::Frame::new().fill(colors.panel).inner_margin(16))
            .fixed_pos(egui::pos2(screen.right() - width + 1.0, screen.top() + top))
            .fixed_size(egui::vec2(width - 1.0, screen.height() - top))
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&self.title)
                            .text_style(egui::TextStyle::Button)
                            .size(16.0),
                    );
                    if let Some(open) = self.open {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, crate::icons::X, "Close", true, false).clicked() {
                                *open = false;
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                let id = footer_id();
                context.data_mut(|data| data.remove_temp::<f32>(id.with("start")));
                content(ui);
                // The actions below the scrolled controls keep their place, so the
                // next frame needs their height.
                let start = context.data(|data| data.get_temp::<f32>(id.with("start")));
                if let Some(start) = start {
                    let height = ui.min_rect().bottom() - start;
                    let before = context.data(|data| data.get_temp::<f32>(id));
                    if before.is_none_or(|before| (before - height).abs() > 0.5) {
                        context.data_mut(|data| data.insert_temp(id, height));
                        context.request_repaint();
                    }
                }
            });
    }
}

fn footer_id() -> egui::Id {
    egui::Id::new("tool-panel-footer")
}

/// Controls of a tool. They scroll in a short window while the actions that follow
/// stay in view.
pub fn body(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    let id = footer_id();
    let footer = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(48.0);
    let bottom = ui.ctx().content_rect().bottom() - 16.0;
    let height = (bottom - ui.cursor().top() - footer).max(60.0);
    egui::ScrollArea::vertical()
        .id_salt("tool-body")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, content);
    let start = ui.min_rect().bottom();
    ui.data_mut(|data| data.insert_temp(id.with("start"), start));
    ui.add_space(8.0);
}

/// A question or panel over the whole window. Returns true when the reader dismisses it
/// with Escape or a click outside; the caller decides whether that is allowed.
pub fn modal(
    context: &egui::Context,
    title: &str,
    width: f32,
    content: impl FnOnce(&mut egui::Ui),
) -> bool {
    let colors = palette(context.global_style().visuals.dark_mode);
    let screen = context.content_rect();
    egui::Modal::new(egui::Id::new(("modal", title)))
        .backdrop_color(egui::Color32::from_black_alpha(110))
        .frame(
            egui::Frame::new()
                .fill(colors.panel)
                .corner_radius(8)
                .inner_margin(24),
        )
        .show(context, |ui| {
            ui.set_width(width.min(screen.width() - 80.0));
            ui.label(
                egui::RichText::new(title)
                    .text_style(egui::TextStyle::Button)
                    .size(18.0),
            );
            ui.add_space(8.0);
            let height = (screen.height() - 150.0).max(80.0);
            egui::ScrollArea::vertical()
                .max_height(height)
                // The first layout pass offers too little room and would keep it.
                .min_scrolled_height(height)
                .auto_shrink([false, true])
                .show(ui, content);
        })
        .should_close()
}

/// "1 page" or "3 pages".
pub fn count(count: usize, unit: &str) -> String {
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// Room around typed text.
pub const FIELD: egui::Margin = egui::Margin::symmetric(8, 6);

/// Width of the open tool in a window this wide.
pub fn tool_width(window: f32) -> f32 {
    TOOL_PANEL.min(window * 0.6)
}

/// Precise limits, folded so that they never bury the controls.
pub fn limits(ui: &mut egui::Ui, text: &str) {
    egui::CollapsingHeader::new("Limits")
        .id_salt(("limits", text))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).small().weak());
        });
}

/// Label above its field, tied together for screen readers.
pub fn field(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> egui::Response) {
    ui.add_space(2.0);
    let label = ui.label(egui::RichText::new(label).weak());
    add(ui).labelled_by(label.id);
}

/// Built-in font by default, any covering font file on request.
pub fn font_picker(ui: &mut egui::Ui, font: &mut Option<std::path::PathBuf>, extensions: &[&str]) {
    let name = font
        .as_deref()
        .map_or_else(|| "Choose a font".into(), crate::fonts::title);
    egui::ComboBox::from_id_salt("text-font")
        .selected_text(name)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            use pdf_fonts::{Face, Family};
            let current = font.as_deref().and_then(crate::fonts::page_face);
            for family in [Family::Sans, Family::Serif, Family::Mono] {
                let chosen = current.is_some_and(|face| face.family == family);
                let title = crate::fonts::family_title(family);
                if ui.selectable_label(chosen, title).clicked() {
                    let face = Face {
                        family,
                        ..current.unwrap_or_default()
                    };
                    *font = Some(crate::fonts::page_font(face));
                }
            }
            let built_in = crate::fonts::built_in();
            if ui
                .selectable_label(font.as_ref() == Some(&built_in), "IBM Plex Sans")
                .clicked()
            {
                *font = Some(built_in);
            }
            if ui.selectable_label(false, "Choose a font file…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Font", extensions)
                    .pick_file()
            {
                *font = Some(path);
            }
        });
    if let Some(mut face) = font.as_deref().and_then(crate::fonts::page_face) {
        ui.horizontal(|ui| {
            for (name, on) in [("Bold", &mut face.bold), ("Italic", &mut face.italic)] {
                ui.toggle_value(on, name);
            }
        });
        *font = Some(crate::fonts::page_font(face));
    }
}

/// Left, center or right, as one row of buttons.
pub fn alignment(ui: &mut egui::Ui, value: &mut pdf_core::TextAlignment) {
    use pdf_core::TextAlignment as A;
    ui.horizontal(|ui| {
        for (name, wanted) in [
            ("Left", A::Left),
            ("Center", A::Center),
            ("Right", A::Right),
        ] {
            let current = std::mem::discriminant(value) == std::mem::discriminant(&wanted);
            if ui.selectable_label(current, name).clicked() {
                *value = wanted;
            }
        }
    });
}

pub fn configure(context: &egui::Context, dark: bool) {
    context.set_theme(if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    let colors = palette(dark);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = colors.panel;
    visuals.window_fill = colors.panel;
    visuals.faint_bg_color = colors.inset;
    visuals.extreme_bg_color = colors.canvas;
    visuals.text_edit_bg_color = Some(colors.inset);
    visuals.weak_text_color = Some(colors.muted);
    visuals.hyperlink_color = colors.selection;
    visuals.error_fg_color = colors.danger;
    visuals.warn_fg_color = colors.danger;
    visuals.window_corner_radius = egui::CornerRadius::same(6);
    visuals.window_stroke = egui::Stroke::new(1.0, colors.border);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 5],
        blur: 20,
        spread: 0,
        color: egui::Color32::from_black_alpha(if dark { 55 } else { 24 }),
    };
    // Selected rows and toggles are tinted, so a list never competes with the page.
    visuals.selection.bg_fill = colors.tint;
    visuals.selection.stroke = egui::Stroke::new(1.0, colors.on_tint);
    visuals.widgets.noninteractive.fg_stroke.color = colors.text;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, colors.border);
    visuals.widgets.inactive.bg_fill = colors.inset;
    visuals.widgets.inactive.weak_bg_fill = colors.inset;
    visuals.widgets.inactive.fg_stroke.color = colors.text;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, colors.border);
    visuals.widgets.hovered.bg_fill = colors.tint;
    visuals.widgets.hovered.weak_bg_fill = colors.tint;
    visuals.widgets.hovered.fg_stroke.color = colors.on_tint;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, colors.selection);
    visuals.widgets.active.bg_fill = colors.tint;
    visuals.widgets.active.weak_bg_fill = colors.tint;
    // Also the color of strong text, so it must read on every surface.
    visuals.widgets.active.fg_stroke.color = colors.text;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.5, colors.selection);
    visuals.widgets.open.bg_fill = colors.inset;
    visuals.widgets.open.weak_bg_fill = colors.inset;
    visuals.widgets.open.fg_stroke.color = colors.text;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, colors.border);
    for widget in [
        &mut visuals.widgets.open,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        widget.corner_radius = egui::CornerRadius::same(4);
    }
    context.set_visuals(visuals);
    context.global_style_mut(|style| {
        // Scroll handles stay in the surface tones instead of looking like a border.
        style.spacing.scroll.foreground_color = false;
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size = egui::vec2(36.0, 28.0);
        style.spacing.window_margin = egui::Margin::same(16);
        style.spacing.menu_margin = egui::Margin::same(6);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(13.5));
        style
            .text_styles
            .insert(egui::TextStyle::Button, medium(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Heading, medium(22.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.5));
    });
}

/// The blue bar: white text on the shell color, menus keep the normal look.
pub fn chrome(ui: &mut egui::Ui) {
    let p = palette(ui.ctx().global_style().visuals.dark_mode);
    let visuals = ui.visuals_mut();
    visuals.weak_text_color = Some(p.on_chrome_muted);
    visuals.widgets.noninteractive.fg_stroke.color = p.on_chrome;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.chrome_raised);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.fg_stroke.color = p.on_chrome;
        widget.bg_fill = p.chrome_raised;
        widget.weak_bg_fill = p.chrome_raised;
        widget.bg_stroke = egui::Stroke::NONE;
    }
    visuals.widgets.inactive.bg_fill = p.chrome;
    visuals.widgets.inactive.weak_bg_fill = p.chrome;
}

pub fn primary(label: &str, dark: bool) -> egui::Button<'_> {
    let p = palette(dark);
    egui::Button::new(egui::RichText::new(label).color(p.on_selection))
        .fill(p.selection)
        .stroke(egui::Stroke::NONE)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn contrast(a: egui::Color32, b: egui::Color32) -> f64 {
        let luminance = |color: egui::Color32| {
            let [r, g, b, _] = color.to_array();
            let linear = |channel: u8| {
                let c = f64::from(channel) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let a = luminance(a);
        let b = luminance(b);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn both_themes_keep_critical_text_above_normal_text_contrast() {
        for dark in [false, true] {
            let p = palette(dark);
            for (foreground, background) in [
                (p.text, p.panel),
                (p.muted, p.panel),
                (p.on_selection, p.selection),
                (p.on_chrome, p.chrome),
                (p.muted, p.inset),
                (p.text, p.canvas),
                (p.on_tint, p.tint),
                (p.on_chrome, p.chrome_raised),
                (p.on_chrome_muted, p.chrome),
                (p.danger, p.panel),
            ] {
                assert!(
                    contrast(foreground, background) >= 4.5,
                    "theme {dark}: {foreground:?} on {background:?}"
                );
            }
        }
    }

    #[test]
    fn theme_application_keeps_widgets_type_and_colors_consistent() {
        let context = egui::Context::default();
        for dark in [false, true, false] {
            configure(&context, dark);
            let style = context.global_style();
            let p = palette(dark);
            assert_eq!(style.visuals.dark_mode, dark);
            assert_eq!(style.visuals.panel_fill, p.panel);
            assert_eq!(style.visuals.selection.bg_fill, p.tint);
            assert_eq!(style.visuals.strong_text_color(), p.text);
            assert_eq!(
                style.text_styles[&egui::TextStyle::Button].family,
                egui::FontFamily::Name(crate::fonts::MEDIUM_FAMILY.into())
            );
        }
    }
}
