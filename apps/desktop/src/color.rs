//! Choose a color: common ones first, then any other.
//!
//! Colors are the red, green and blue values written into the PDF, from 0 to 1. They
//! are not linear light, which egui's own picker expects.

use eframe::egui;
use egui::{Color32, Rect, Sense, Stroke, vec2};

const COMMON: [(&str, [u8; 3]); 12] = [
    ("Black", [0, 0, 0]),
    ("Dark gray", [75, 85, 99]),
    ("Gray", [156, 163, 175]),
    ("White", [255, 255, 255]),
    ("Red", [220, 38, 38]),
    ("Orange", [234, 88, 12]),
    ("Yellow", [250, 204, 21]),
    ("Green", [22, 163, 74]),
    ("Teal", [13, 148, 136]),
    ("Blue", [29, 78, 216]),
    ("Purple", [124, 58, 237]),
    ("Pink", [219, 39, 119]),
];
const SWATCH: f32 = 30.0;
const COLUMNS: usize = 6;
const GAP: f32 = 6.0;
const WIDTH: f32 = COLUMNS as f32 * (SWATCH + GAP) - GAP;

fn bytes(rgb: [f32; 3]) -> [u8; 3] {
    rgb.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The color as the page shows it.
pub fn screen(rgb: [f32; 3]) -> Color32 {
    let [r, g, b] = bytes(rgb);
    Color32::from_rgb(r, g, b)
}

fn name(rgb: [f32; 3]) -> String {
    let wanted = bytes(rgb);
    COMMON
        .iter()
        .find(|(_, color)| *color == wanted)
        .map_or_else(|| code(rgb), |(name, _)| (*name).to_owned())
}

fn code(rgb: [f32; 3]) -> String {
    let [r, g, b] = bytes(rgb);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Read `#1D4ED8`, `1d4ed8` or `#14d`.
fn parse(text: &str) -> Option<[f32; 3]> {
    let digits = text.trim().trim_start_matches('#');
    let digits: Vec<u32> = digits
        .chars()
        .map(|c| c.to_digit(16))
        .collect::<Option<_>>()?;
    let channel = |at: usize| match digits.len() {
        3 => Some(digits[at] * 17),
        6 => Some(digits[at * 2] * 16 + digits[at * 2 + 1]),
        _ => None,
    };
    Some([channel(0)?, channel(1)?, channel(2)?].map(|value| value as f32 / 255.0))
}

/// Hue, saturation and brightness, each from 0 to 1.
fn to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let high = r.max(g).max(b);
    let range = high - r.min(g).min(b);
    let hue = if range <= f32::EPSILON {
        0.0
    } else if high == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if high == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    let saturation = if high <= 0.0 { 0.0 } else { range / high };
    [hue / 6.0, saturation, high]
}

fn from_hsv([hue, saturation, value]: [f32; 3]) -> [f32; 3] {
    [5.0, 3.0, 1.0].map(|shift: f32| {
        let k = (shift + hue * 6.0).rem_euclid(6.0);
        value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

/// What an open picker remembers between frames.
#[derive(Clone, Default)]
struct Memory {
    /// Gray has no hue, but the picker keeps the last one.
    hsv: [f32; 3],
    code: String,
    seen: [u8; 3],
}

/// A button in the current color that opens the choices. Returns whether it changed.
pub fn button(ui: &mut egui::Ui, label: &str, rgb: &mut [f32; 3]) -> bool {
    let before = bytes(*rgb);
    let size = vec2(38.0, ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::ColorButton,
            true,
            format!("{label}: {}", name(*rgb)),
        )
    });
    let look = ui.style().interact(&response);
    let (stroke, corner) = (look.bg_stroke, look.corner_radius);
    ui.painter()
        .rect(rect, corner, screen(*rgb), stroke, egui::StrokeKind::Inside);
    let response = response.on_hover_text(name(*rgb));
    let id = response.id.with("color");
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| choices(ui, id, rgb));
    bytes(*rgb) != before
}

fn choices(ui: &mut egui::Ui, id: egui::Id, rgb: &mut [f32; 3]) {
    ui.set_width(WIDTH);
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    for row in COMMON.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            for (name, color) in row {
                swatch(ui, name, *color, rgb);
            }
        });
    }
    ui.add_space(4.0);
    let mut memory: Memory = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    if memory.code.is_empty() || memory.seen != bytes(*rgb) {
        let hue = memory.hsv[0];
        memory.hsv = to_hsv(*rgb);
        if memory.hsv[1] <= 0.0 {
            memory.hsv[0] = hue;
        }
        memory.code = code(*rgb);
    }
    let mut picked = shades(ui, &mut memory.hsv);
    picked |= hues(ui, &mut memory.hsv);
    if picked {
        *rgb = bytes(from_hsv(memory.hsv)).map(|value| f32::from(value) / 255.0);
        memory.code = code(*rgb);
    }
    ui.horizontal(|ui| {
        let label = ui.label(egui::RichText::new("Color code").weak());
        let edit = egui::TextEdit::singleline(&mut memory.code)
            .desired_width(80.0)
            .margin(crate::style::FIELD)
            .char_limit(9);
        if ui.add(edit).labelled_by(label.id).changed()
            && let Some(value) = parse(&memory.code)
        {
            *rgb = value;
            memory.hsv = to_hsv(value);
        }
    });
    memory.seen = bytes(*rgb);
    ui.data_mut(|data| data.insert_temp(id, memory));
}

fn swatch(ui: &mut egui::Ui, name: &str, color: [u8; 3], rgb: &mut [f32; 3]) {
    let (rect, response) = ui.allocate_exact_size(vec2(SWATCH, SWATCH), Sense::click());
    let chosen = bytes(*rgb) == color;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen, name)
    });
    let visuals = ui.visuals();
    let mark = visuals.selection.stroke.color;
    let border = if chosen || response.hovered() || response.has_focus() {
        Stroke::new(2.0, mark)
    } else {
        Stroke::new(1.0, visuals.widgets.inactive.bg_stroke.color)
    };
    let fill = if chosen { rect.shrink(4.0) } else { rect };
    ui.painter()
        .rect_filled(fill, 3.0, Color32::from_rgb(color[0], color[1], color[2]));
    ui.painter()
        .rect_stroke(rect, 4.0, border, egui::StrokeKind::Inside);
    if response.on_hover_text(name).clicked() {
        *rgb = color.map(|value| f32::from(value) / 255.0);
    }
}

/// A rectangle whose corners have the given colors.
fn blend(painter: &egui::Painter, rect: Rect, corners: [Color32; 4]) {
    let mut mesh = egui::Mesh::default();
    let places = [
        rect.left_top(),
        rect.right_top(),
        rect.left_bottom(),
        rect.right_bottom(),
    ];
    for (place, color) in places.into_iter().zip(corners) {
        mesh.colored_vertex(place, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(mesh);
}

/// Saturation from left to right, brightness from bottom to top.
fn shades(ui: &mut egui::Ui, hsv: &mut [f32; 3]) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(WIDTH, 116.0), Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Shades of the color")
    });
    let mut changed = false;
    if let Some(place) = response.interact_pointer_pos() {
        hsv[1] = ((place.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((place.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        changed = true;
    }
    let painter = ui.painter_at(rect);
    let cells = 16;
    for x in 0..cells {
        for y in 0..cells {
            let at = |x: usize, y: usize| {
                let (u, v) = (x as f32 / cells as f32, y as f32 / cells as f32);
                (
                    rect.lerp_inside(vec2(u, v)),
                    screen(from_hsv([hsv[0], u, 1.0 - v])),
                )
            };
            let corners = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            blend(
                &painter,
                Rect::from_two_pos(corners[0].0, corners[3].0),
                corners.map(|(_, color)| color),
            );
        }
    }
    let mark = rect.lerp_inside(vec2(hsv[1], 1.0 - hsv[2]));
    let ink = if hsv[2] > 0.6 && hsv[1] < 0.6 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    painter.circle_stroke(mark, 6.0, Stroke::new(2.0, ink));
    changed
}

fn hues(ui: &mut egui::Ui, hsv: &mut [f32; 3]) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(WIDTH, 16.0), Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::slider(true, f64::from(hsv[0] * 360.0), "Hue in degrees")
    });
    let mut changed = false;
    if let Some(place) = response.interact_pointer_pos() {
        hsv[0] = ((place.x - rect.left()) / rect.width()).clamp(0.0, 0.999);
        changed = true;
    }
    let painter = ui.painter_at(rect);
    for step in 0..6 {
        let part = |step: usize| step as f32 / 6.0;
        let color = |step: usize| screen(from_hsv([part(step), 1.0, 1.0]));
        let slice = Rect::from_x_y_ranges(
            egui::lerp(rect.x_range(), part(step))..=egui::lerp(rect.x_range(), part(step + 1)),
            rect.y_range(),
        );
        let (from, to) = (color(step), color(step + 1));
        blend(&painter, slice, [from, to, from, to]);
    }
    let x = egui::lerp(rect.x_range(), hsv[0]).clamp(rect.left() + 3.0, rect.right() - 3.0);
    let mark = Rect::from_center_size(egui::pos2(x, rect.center().y), vec2(6.0, 16.0));
    painter.rect(
        mark,
        2.0,
        Color32::WHITE,
        Stroke::new(1.0, Color32::BLACK),
        egui::StrokeKind::Inside,
    );
    changed
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_names_are_read_and_written() {
        for (name_, color) in COMMON {
            let rgb = color.map(|value| f32::from(value) / 255.0);
            assert_eq!(name(rgb), name_);
            assert_eq!(bytes(parse(&code(rgb)).unwrap()), color);
        }
        assert_eq!(name([1.0, 0.5, 0.0]), "#FF8000");
        assert_eq!(parse("#14d").map(bytes), Some([0x11, 0x44, 0xDD]));
        assert_eq!(parse(" 1d4ed8 ").map(bytes), Some([0x1D, 0x4E, 0xD8]));
        for wrong in ["", "#", "#12", "#12345", "blue", "#1D4ED8F", "ééé"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn colors_survive_the_way_through_the_picker() {
        for r in (0..=255u8).step_by(15) {
            for g in (0..=255u8).step_by(17) {
                for b in (0..=255u8).step_by(51) {
                    let rgb = [r, g, b].map(|value| f32::from(value) / 255.0);
                    assert_eq!(bytes(from_hsv(to_hsv(rgb))), [r, g, b]);
                }
            }
        }
    }

    /// The page must get the very color that was clicked.
    #[test]
    fn a_click_chooses_the_color_shown() {
        let context = egui::Context::default();
        crate::fonts::configure(&context);
        crate::style::configure(&context, false);
        let mut rgb = [0.0; 3];
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>, rgb: &mut [f32; 3]| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 500.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut place = None;
            let mut output = context.run_ui(input, |ui| {
                ui.horizontal(|ui| {
                    place = Some(ui.cursor().min + vec2(10.0, 10.0));
                    button(ui, "Color", rgb)
                });
            });
            output.textures_delta.clear();
            (place.unwrap(), output.shapes)
        };
        let press = |place, pressed| egui::Event::PointerButton {
            pos: place,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (place, _) = frame(vec![], &mut rgb);
        frame(vec![egui::Event::PointerMoved(place)], &mut rgb);
        frame(vec![press(place, true)], &mut rgb);
        frame(vec![press(place, false)], &mut rgb);
        // The choices fade in.
        for _ in 0..8 {
            frame(vec![], &mut rgb);
        }
        let (_, shapes) = frame(vec![], &mut rgb);
        let blue = Color32::from_rgb(29, 78, 216);
        let swatch = shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(shape) if shape.fill == blue => Some(shape.rect),
                _ => None,
            })
            .unwrap();
        let place = swatch.center();
        frame(vec![egui::Event::PointerMoved(place)], &mut rgb);
        frame(vec![press(place, true)], &mut rgb);
        frame(vec![press(place, false)], &mut rgb);
        assert_eq!(bytes(rgb), [29, 78, 216]);
        assert_eq!(screen(rgb), blue);
    }
}
