use super::flow::{Flow, ViewMode, fit_scale};
use super::{Action, EditorApp};
use crate::state::{Anchor, Fit, PAGE_TOP, Tab};
use eframe::egui;

/// Last drawn view of a tab, kept to hold the reading position while it changes.
pub(super) struct Frame {
    flow: Flow,
    offset: egui::Vec2,
    viewport: egui::Vec2,
    scale: f32,
    mode: ViewMode,
    revision: u64,
}

/// A page drawn in this frame, in screen coordinates.
struct Drawn {
    page: usize,
    rectangle: egui::Rect,
}

impl EditorApp {
    pub(super) fn canvas(&mut self, ui: &mut egui::Ui) {
        let colors = crate::style::palette(ui.ctx().global_style().visuals.dark_mode);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(colors.canvas))
            .show(ui, |ui| {
                if self.selected().is_some() {
                    self.document_canvas(ui);
                } else {
                    self.visible_pages.clear();
                    self.welcome(ui);
                }
            });
    }

    /// Placement tools are tied to one page, so scrolling must not change it.
    pub(super) fn placing(&self) -> bool {
        self.overlay_dialog.is_some() || self.vector_dialog.is_some() || self.image_dialog.is_some()
    }

    /// Pages turned by the previous and next controls.
    pub(super) fn page_step(&self) -> usize {
        if self.view_mode == ViewMode::Spread {
            2
        } else {
            1
        }
    }

    fn document_canvas(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.active else { return };
        if let Some(error) = self.selected().and_then(|tab| tab.error.clone()) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().error_fg_color, error);
                if ui.small_button("Dismiss").clicked()
                    && let Some(tab) = self.selected_mut()
                {
                    tab.error = None;
                }
            });
        }
        let mode = self.view_mode;
        let viewport = ui.available_size();
        let canvas = ui.available_rect_before_wrap();
        let zoom = ui.input(|input| input.zoom_delta());
        let pointer = ui
            .input(|input| input.pointer.hover_pos())
            .filter(|_| zoom != 1.0 && ui.is_enabled() && ui.rect_contains_pointer(canvas));
        let previous = self.view_frames.remove(&id);
        let Some(tab) = self.selected_mut() else {
            return;
        };
        if let Some(pointer) = pointer {
            tab.set_scale(tab.scale * zoom);
            tab.zoom_focus = Some(pointer - canvas.min);
        }
        if tab.fit != Fit::Fixed
            && let Some(scale) = fit_scale(
                &tab.status.info.pages,
                tab.page,
                mode,
                tab.fit == Fit::Page,
                viewport,
            )
            && (scale / tab.scale - 1.0).abs() > 0.001
        {
            tab.apply_scale(scale);
        }
        let flow = Flow::new(&tab.status.info.pages, tab.page, mode, tab.scale, viewport);
        let focus = tab.zoom_focus.take();
        let anchor = tab.anchor.take().or_else(|| {
            let old = previous.as_ref().filter(|old| {
                old.scale != tab.scale
                    || old.mode != mode
                    || old.viewport != viewport
                    || old.revision != tab.status.revision
            })?;
            if old.mode != mode {
                return Some(Anchor {
                    page: tab.page,
                    fraction: egui::Vec2::ZERO,
                    at: egui::vec2(f32::NAN, PAGE_TOP),
                });
            }
            let at = focus.unwrap_or_else(|| {
                if old.viewport == viewport {
                    viewport / 2.0
                } else {
                    egui::vec2(viewport.x / 2.0, PAGE_TOP)
                }
            });
            let seen = focus.unwrap_or(egui::vec2(old.viewport.x / 2.0, at.y));
            let (page, fraction) = old.flow.locate((old.offset + seen).to_pos2())?;
            Some(Anchor { page, fraction, at })
        });
        let scroll = std::mem::take(&mut tab.scroll) * viewport.y;
        let mut offset = anchor.and_then(|anchor| flow.offset(anchor, viewport));
        if scroll != 0.0 {
            let current = offset
                .or(previous.as_ref().map(|old| old.offset))
                .unwrap_or_default();
            let limit = (flow.size.y - viewport.y).max(0.0);
            offset = Some(egui::vec2(
                current.x,
                (current.y + scroll).clamp(0.0, limit),
            ));
        }
        let mut area = egui::ScrollArea::both()
            .id_salt(("pdf-page", id))
            .auto_shrink([false, false]);
        if let Some(offset) = offset {
            area = area.scroll_offset(offset);
        }
        let mut drawn = Vec::new();
        let output = area.show_viewport(ui, |ui, view| {
            ui.set_min_size(flow.size);
            let origin = ui.min_rect().min.to_vec2();
            let pan = ui.input(|input| {
                input
                    .pointer
                    .button_down(egui::PointerButton::Middle)
                    .then(|| input.pointer.delta())
            });
            if let Some(delta) = pan.filter(|delta| *delta != egui::Vec2::ZERO)
                && ui.rect_contains_pointer(ui.clip_rect())
            {
                ui.scroll_with_delta(delta);
            }
            for (page, rectangle) in flow.visible(view) {
                let rectangle = self.draw_page(ui, page, rectangle.translate(origin));
                drawn.push(Drawn { page, rectangle });
            }
        });
        let offset = output.state.offset;
        let scrolled = previous
            .as_ref()
            .is_some_and(|old| old.offset != offset && anchor.is_none());
        if scrolled && !self.locked() && mode != ViewMode::Single {
            let reading = offset + egui::vec2(viewport.x / 2.0, viewport.y * 0.4);
            if let Some((page, _)) = flow.locate(reading.to_pos2())
                && let Some(tab) = self.selected_mut()
            {
                tab.note_page(page);
            }
        }
        self.visible_pages = drawn.iter().map(|drawn| drawn.page).collect();
        let (scale, revision) = self
            .selected()
            .map_or((1.0, 0), |tab| (tab.scale, tab.status.revision));
        self.view_frames.insert(
            id,
            Frame {
                flow,
                offset,
                viewport,
                scale,
                mode,
                revision,
            },
        );
        let old_clip = ui.clip_rect();
        ui.set_clip_rect(old_clip.intersect(output.inner_rect));
        self.text_canvas_edge(ui, drawn.iter().map(|drawn| drawn.rectangle));
        for Drawn { page, rectangle } in drawn {
            let Some(info) = self
                .selected()
                .and_then(|tab| tab.status.info.pages.get(page).cloned())
            else {
                continue;
            };
            self.selection_canvas(ui, page, &info, rectangle);
            self.links_canvas(ui, page, &info, rectangle);
            self.notes_canvas(ui, page, &info, rectangle);
            self.overlay_canvas(ui, id, revision, &info, rectangle);
            self.vector_canvas(ui, id, revision, &info, rectangle);
            self.image_canvas(ui, id, revision, &info, rectangle);
            self.text_canvas(ui, page, &info, rectangle);
            self.areas_canvas(ui, page, &info, rectangle);
            self.forms_canvas(ui, page, &info, rectangle);
        }
        ui.set_clip_rect(old_clip);
    }

    /// Draw one page and return the exact rectangle its pixels cover.
    fn draw_page(&self, ui: &mut egui::Ui, page: usize, rectangle: egui::Rect) -> egui::Rect {
        let Some(tab) = self.selected() else {
            return rectangle;
        };
        let dark = ui.visuals().dark_mode;
        let colors = crate::style::palette(dark);
        let plan = tab.page_plan(page);
        let rectangle = match plan {
            Ok(plan) => {
                // Whole device pixels keep text sharp.
                let ratio = ui.ctx().pixels_per_point();
                let min = (rectangle.min.to_vec2() * ratio).round() / ratio;
                egui::Rect::from_min_size(
                    min.to_pos2(),
                    egui::Vec2::from(plan.display_size(plan.pixel_size)),
                )
            }
            Err(_) => rectangle,
        };
        ui.painter().add(
            egui::epaint::Shadow {
                offset: [0, 2],
                blur: 10,
                spread: 0,
                color: egui::Color32::from_black_alpha(if dark { 70 } else { 28 }),
            }
            .as_shape(rectangle, 0.0),
        );
        ui.painter()
            .rect_filled(rectangle, 0.0, egui::Color32::WHITE);
        let entry = tab.page_key(page).ok().and_then(|key| self.pages.peek(key));
        let texture = entry
            .and_then(|entry| entry.texture.as_ref())
            .or_else(|| self.stand_in(tab, page));
        if let Some(texture) = texture {
            ui.put(
                rectangle,
                egui::Image::new((texture.id(), rectangle.size())).alt_text(format!(
                    "PDF page {}. Read its extracted text using the Text sidebar.",
                    page + 1
                )),
            );
        }
        let error = match plan {
            Err(message) => Some(message),
            Ok(_) => entry.and_then(|entry| entry.error.as_deref()),
        };
        let ink = egui::Color32::from_gray(90);
        if let Some(error) = error {
            ui.painter().text(
                rectangle.center(),
                egui::Align2::CENTER_CENTER,
                format!("Page {} cannot be shown\n{error}", page + 1),
                egui::FontId::proportional(13.0),
                ink,
            );
        } else if texture.is_none() {
            ui.painter().text(
                rectangle.center(),
                egui::Align2::CENTER_CENTER,
                format!("{}", page + 1),
                egui::FontId::proportional(28.0),
                egui::Color32::from_gray(200),
            );
        }
        ui.painter().rect_stroke(
            rectangle,
            0.0,
            egui::Stroke::new(1.0, colors.border),
            egui::StrokeKind::Outside,
        );
        rectangle
    }

    /// Any earlier picture of the page, shown until the exact one is ready.
    pub(super) fn stand_in(&self, tab: &Tab, page: usize) -> Option<&egui::TextureHandle> {
        self.pages
            .iter()
            .filter(|(key, entry)| key.tab == tab.id && key.page == page && entry.texture.is_some())
            .max_by_key(|(key, _)| (key.revision, key.pixel_size[0]))
            .and_then(|(_, entry)| entry.texture.as_ref())
            .or_else(|| {
                self.thumbnails
                    .iter()
                    .find(|(key, entry)| {
                        key.tab == tab.id
                            && key.page == page
                            && key.revision == tab.status.revision
                            && entry.texture.is_some()
                    })
                    .and_then(|(_, entry)| entry.texture.as_ref())
            })
    }

    /// The exact preview of the current page, when it is ready.
    #[cfg(test)]
    pub(super) fn page_preview(&self, tab: &Tab) -> Option<&egui::TextureHandle> {
        self.pages.peek(tab.key().ok()?)?.texture.as_ref()
    }

    /// Zoom and page layout commands shared by menus, footer and shortcuts.
    pub(super) fn change_view(&mut self, action: Action) {
        match action {
            Action::View(mode) => {
                self.view_mode = mode;
                self.settings.view = mode.name().into();
                self.save_settings();
            }
            Action::Fit(fit) => {
                if let Some(tab) = self.selected_mut() {
                    tab.fit = fit;
                }
            }
            Action::Scroll(amount) => {
                if self.view_mode == ViewMode::Single
                    && let Some(id) = self.active
                    && let Some(frame) = self.view_frames.get(&id)
                {
                    let end = (frame.flow.size.y - frame.viewport.y).max(0.0);
                    let step = if amount > 0.0 && frame.offset.y >= end - 1.0 {
                        1
                    } else if amount < 0.0 && frame.offset.y <= 1.0 {
                        -1
                    } else {
                        0
                    };
                    if step != 0 {
                        if let Some(tab) = self.selected_mut()
                            && let Some(page) = tab.page.checked_add_signed(step)
                        {
                            tab.set_page(page);
                        }
                        return;
                    }
                }
                if let Some(tab) = self.selected_mut() {
                    tab.scroll += amount;
                }
            }
            _ => {}
        }
    }
}
