use super::{Action, EditorApp, SidebarMode};
use crate::icons;
use crate::state::Fit;
use crate::style::{icon, icon_button};
use eframe::egui;

const RAIL: f32 = 48.0;

/// Tools that act on the page being read: icon, short name, full name, command.
const PAGE_TOOLS: [(char, &str, &str, Action); 7] = [
    (
        icons::TEXT_CURSOR_INPUT,
        "Edit text",
        "Edit existing text",
        Action::ContentText,
    ),
    (icons::TYPE, "Add text", "Add text", Action::TextOverlay),
    (
        icons::PENCIL,
        "Draw",
        "Draw shapes and freehand",
        Action::VectorOverlay,
    ),
    (
        icons::IMAGE,
        "Image",
        "Insert an image",
        Action::ImageOverlay,
    ),
    (
        icons::HIGHLIGHTER,
        "Highlight",
        "Highlight words",
        Action::Mark(pdf_core::NoteKind::Highlight),
    ),
    (
        icons::MESSAGE_SQUARE_TEXT,
        "Note",
        "Notes and marks on this page",
        Action::Notes,
    ),
    (
        icons::SIGNATURE,
        "Sign",
        "Draw a visual signature",
        Action::VisualSignature,
    ),
];

impl EditorApp {
    /// Whether a docked tool is open. The page stays visible and scrolls beside it.
    pub(super) fn tool_open(&self) -> bool {
        self.placing()
            || self.organizer_dialog.is_some()
            || self.metadata_dialog.is_some()
            || self.notes_dialog.is_some()
            || self.numbering_dialog.is_some()
            || self.text_tool.is_some()
            || self.forms_dialog.is_some()
            || self.pages_dialog.is_some()
            || self.sanitize_dialog.is_some()
            || self.shrink_dialog.is_some()
            || self.export_dialog.is_some()
            || self.protect_dialog.is_some()
            || self.redaction_dialog.is_some()
            || self.areas_dialog.is_some()
            || self.ocr_dialog.is_some()
            || self.merge_dialog.is_some()
            || self.split_dialog.is_some()
    }

    /// Whether the open tool keeps the rest of the window waiting. Text editing is a way
    /// of working on the page, so everything else stays at hand.
    pub(super) fn locked(&self) -> bool {
        self.tool_open() && self.text_tool.is_none()
    }

    pub(super) fn workstation(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let colors = crate::style::palette(ui.ctx().global_style().visuals.dark_mode);
        let free = !self.locked();
        let bar = |fill, side| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(side, 0))
        };
        egui::Panel::top("navigation")
            .resizable(false)
            .exact_size(crate::style::TOP_BAR)
            .show_separator_line(false)
            .frame(bar(colors.chrome, 12))
            .show(ui, |ui| {
                crate::style::chrome(ui);
                ui.add_enabled_ui(free, |ui| self.navigation(ui));
            });
        if self.selected().is_none() {
            self.canvas(ui);
            return;
        }
        egui::Panel::top("toolbar")
            .resizable(false)
            .exact_size(crate::style::TOOLBAR)
            .frame(bar(colors.panel, 8))
            .show(ui, |ui| self.toolbar(ui, free));
        egui::Panel::left("panel-rail")
            .resizable(false)
            .exact_size(RAIL)
            .frame(bar(colors.panel, 8))
            .show(ui, |ui| {
                ui.add_enabled_ui(free, |ui| self.rail(ui));
            });
        if self.grid_tab().is_some() {
            self.grid_ui(ui);
            return;
        }
        if self.show_sidebar {
            egui::Panel::left("document-sidebar")
                .default_size(248.0)
                .min_size(200.0)
                .max_size((width * 0.38).clamp(200.0, 380.0))
                .frame(egui::Frame::new().fill(colors.panel).inner_margin(12))
                .show(ui, |ui| {
                    ui.add_enabled_ui(free, |ui| self.sidebar(ui));
                });
        }
        if self.tool_open() {
            // The open tool draws over this empty panel, so it never hides the page.
            egui::Panel::right("tool-space")
                .resizable(false)
                .exact_size(crate::style::tool_width(width))
                .frame(egui::Frame::new().fill(colors.panel))
                .show(ui, |_| {});
        } else if self.show_inspector && width >= 960.0 {
            egui::Panel::right("document-inspector")
                .default_size(264.0)
                .min_size(232.0)
                .max_size(340.0)
                .frame(egui::Frame::new().fill(colors.panel).inner_margin(16))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("inspector-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.inspector(ui));
                });
        }
        self.canvas(ui);
    }

    fn navigation(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        let dark = ui.ctx().global_style().visuals.dark_mode;
        let colors = crate::style::palette(dark);
        let wide = ui.available_width() >= 1000.0;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            crate::brand::logo(ui);
            ui.add_space(8.0);
            // A menu bar claims all the width it is given, so it gets last frame's own.
            let width_id = egui::Id::new("menu-bar-width");
            let menus = ui
                .ctx()
                .data(|data| data.get_temp(width_id))
                .unwrap_or(380.0);
            let height = ui.available_height();
            ui.allocate_ui_with_layout(
                egui::vec2(menus, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    egui::MenuBar::new().ui(ui, |ui| {
                        ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let start = ui.cursor().left();
                        action = self.command_menus(ui);
                        let used = ui.cursor().left() - start;
                        ui.ctx().data_mut(|data| data.insert_temp(width_id, used));
                    });
                },
            );
            ui.add_space(10.0);
            let reserve = if wide { 214.0 } else { 76.0 };
            let tabs = (ui.available_width() - reserve).max(60.0);
            ui.allocate_ui_with_layout(
                egui::vec2(tabs, crate::style::TOP_BAR),
                egui::Layout::left_to_right(egui::Align::Max),
                |ui| self.document_tabs(ui, tabs),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (glyph, name) = if dark {
                    (icons::SUN, "Use the light theme")
                } else {
                    (icons::MOON, "Use the dark theme")
                };
                if ui
                    .add(egui::Button::new(icon(glyph, 16.0)).min_size(egui::vec2(32.0, 28.0)))
                    .on_hover_text(name)
                    .clicked()
                {
                    action = Some(Action::Theme);
                }
                let label = if wide { "Find a command" } else { "" };
                let mut search = egui::Button::new((icon(icons::COMMAND, 14.0), label))
                    .fill(colors.chrome_raised);
                if wide && let Some(hint) = super::shortcuts::hint(ui.ctx(), Action::Palette) {
                    search = search.shortcut_text(hint);
                }
                if ui.add(search).on_hover_text("Find a command").clicked() {
                    action = Some(Action::Palette);
                }
            });
        });
        if let Some(action) = action {
            self.perform(action, ui.ctx());
        }
    }

    fn document_tabs(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut close = None;
        let mut activate = None;
        let colors = crate::style::palette(ui.ctx().global_style().visuals.dark_mode);
        let each = (width / self.tabs.len().max(1) as f32 - 4.0).clamp(120.0, 210.0);
        egui::ScrollArea::horizontal()
            .id_salt("document-tabs")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for tab in &self.tabs {
                        let selected = self.active == Some(tab.id);
                        let (rectangle, response) = ui.allocate_exact_size(
                            egui::vec2(each, crate::style::TOP_BAR - 7.0),
                            egui::Sense::click(),
                        );
                        let title = tab.title();
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                ui.is_enabled(),
                                selected,
                                &title,
                            )
                        });
                        // The open document joins the toolbar below it.
                        let (fill, ink) = if selected {
                            (colors.panel, colors.text)
                        } else if response.hovered() {
                            (colors.chrome_raised, colors.on_chrome)
                        } else {
                            (egui::Color32::TRANSPARENT, colors.on_chrome_muted)
                        };
                        let round = egui::CornerRadius {
                            nw: 5,
                            ne: 5,
                            sw: 0,
                            se: 0,
                        };
                        ui.painter().rect_filled(rectangle, round, fill);
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                rectangle.shrink(1.0),
                                round,
                                egui::Stroke::new(2.0, colors.signal),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let mut left = rectangle.left() + 12.0;
                        if tab.status.dirty {
                            // Unsaved work: a dot, also said in the tooltip.
                            let mark = if selected {
                                colors.selection
                            } else {
                                colors.on_chrome
                            };
                            ui.painter().circle_filled(
                                egui::pos2(left + 2.0, rectangle.center().y),
                                3.5,
                                mark,
                            );
                            left += 12.0;
                        }
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            title.clone(),
                            crate::style::medium(13.0),
                            ink,
                        );
                        job.wrap = egui::text::TextWrapping::truncate_at_width(
                            rectangle.right() - 34.0 - left,
                        );
                        let galley = ui.painter().layout_job(job);
                        let top = rectangle.center().y - galley.size().y / 2.0;
                        ui.painter().galley(egui::pos2(left, top), galley, ink);
                        let cross = egui::Rect::from_center_size(
                            egui::pos2(rectangle.right() - 18.0, rectangle.center().y),
                            egui::vec2(22.0, 22.0),
                        );
                        let closing = ui
                            .interact(cross, response.id.with("close"), egui::Sense::click())
                            .on_hover_text(format!("Close {title}"));
                        closing.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                !self.busy,
                                format!("Close {title}"),
                            )
                        });
                        if closing.hovered() || closing.has_focus() {
                            let fill = if selected {
                                colors.inset
                            } else {
                                colors.chrome
                            };
                            ui.painter().rect_filled(cross, 4.0, fill);
                        }
                        ui.painter().text(
                            cross.center(),
                            egui::Align2::CENTER_CENTER,
                            icons::X,
                            crate::style::icon_font(13.0),
                            ink,
                        );
                        if (closing.clicked() || response.middle_clicked()) && !self.busy {
                            close = Some(tab.id);
                        } else if response.clicked() {
                            activate = Some(tab.id);
                        }
                        if selected {
                            // Only when it changes: a request in every frame would keep
                            // the window drawing for ever.
                            let id = egui::Id::new("shown-document-tab");
                            let shown = (tab.id, self.tabs.len(), width.to_bits());
                            if ui.data(|data| data.get_temp(id)) != Some(shown) {
                                ui.data_mut(|data| data.insert_temp(id, shown));
                                response.scroll_to_me(None);
                            }
                        } else {
                            response.on_hover_text(format!(
                                "{}{}",
                                tab.path.display(),
                                if tab.status.dirty {
                                    "\nUnsaved changes"
                                } else {
                                    ""
                                }
                            ));
                        }
                    }
                });
            });
        if activate.is_some() {
            self.active = activate;
        }
        if let Some(id) = close {
            self.request_close(id);
        }
    }

    fn rail(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        for (glyph, name, mode) in [
            (icons::FILES, "Pages", SidebarMode::Pages),
            (icons::LIST_TREE, "Bookmarks", SidebarMode::Bookmarks),
            (
                icons::MESSAGE_SQUARE_TEXT,
                "Comments",
                SidebarMode::Comments,
            ),
            (icons::SEARCH, "Search", SidebarMode::Search),
            (icons::FILE_TEXT, "Page text", SidebarMode::Text),
        ] {
            let arranging = self.grid_tab().is_some();
            let current = self.show_sidebar && self.sidebar_mode == mode && !arranging;
            if icon_button(ui, glyph, name, true, current).clicked() {
                if arranging {
                    self.grid = None;
                }
                if current {
                    self.perform(Action::ToggleSidebar, ui.ctx());
                    continue;
                }
                self.sidebar_mode = mode;
                self.search_focus = mode == SidebarMode::Search;
                if !self.show_sidebar {
                    self.perform(Action::ToggleSidebar, ui.ctx());
                }
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(8.0);
            for (glyph, name, action, on) in [
                (
                    icons::KEYBOARD,
                    "Keyboard shortcuts",
                    Action::Shortcuts,
                    false,
                ),
                (
                    icons::INFO,
                    "Page details",
                    Action::ToggleInspector,
                    self.show_inspector,
                ),
            ] {
                if icon_button(ui, glyph, name, true, on).clicked() {
                    self.perform(action, ui.ctx());
                }
            }
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, free: bool) {
        let mut action = None;
        let width = ui.available_width();
        let dark = ui.ctx().global_style().visuals.dark_mode;
        let labels = width >= 1330.0;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_enabled_ui(free, |ui| {
                for (glyph, name, step) in [
                    (icons::UNDO_2, "Undo", Action::Undo),
                    (icons::REDO_2, "Redo", Action::Redo),
                ] {
                    if icon_button(ui, glyph, name, self.available(step), false).clicked() {
                        action = Some(step);
                    }
                }
                divider(ui);
                for (glyph, short, name, tool) in PAGE_TOOLS {
                    let enabled = self.available(tool);
                    let open = tool == Action::ContentText && self.text_tool.is_some()
                        || matches!(tool, Action::Mark(kind) if self.words.marker == Some(kind));
                    let clicked = if labels {
                        ui.scope(|ui| {
                            crate::style::flat(ui);
                            ui.add_enabled(
                                enabled,
                                egui::Button::new((icon(glyph, 16.0), short))
                                    .selected(open)
                                    .min_size(egui::vec2(0.0, 30.0)),
                            )
                            .on_hover_text(name)
                            .clicked()
                        })
                        .inner
                    } else {
                        icon_button(ui, glyph, name, enabled, open).clicked()
                    };
                    if clicked {
                        action = Some(tool);
                    }
                }
                divider(ui);
                let open = self.grid_tab().is_some();
                let name = "Arrange pages";
                let clicked = if labels {
                    ui.scope(|ui| {
                        crate::style::flat(ui);
                        ui.add(
                            egui::Button::new((icon(icons::GRID_2X2, 16.0), "Arrange"))
                                .selected(open)
                                .min_size(egui::vec2(0.0, 30.0)),
                        )
                        .on_hover_text(name)
                        .clicked()
                    })
                    .inner
                } else {
                    icon_button(ui, icons::GRID_2X2, name, true, open).clicked()
                };
                if clicked {
                    action = Some(Action::Arrange);
                }
                let rotate = Action::Rotate(90);
                if icon_button(
                    ui,
                    icons::ROTATE_CW,
                    "Rotate this page right",
                    self.available(rotate),
                    false,
                )
                .clicked()
                {
                    action = Some(rotate);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let save = crate::style::primary("Save as…", dark).min_size(egui::vec2(0.0, 30.0));
                if ui
                    .add_enabled(free && self.available(Action::Save), save)
                    .on_hover_text("Save a checked copy. The original file is never overwritten.")
                    .clicked()
                {
                    action = Some(Action::Save);
                }
                divider(ui);
                action = action.or(self.view_controls(ui, free));
            });
        });
        // One thin line says that work is in progress, without moving anything.
        if self.busy || self.selected().is_some_and(|tab| tab.search.running) {
            self.progress_line(ui);
        }
        if let Some(action) = action {
            self.perform(action, ui.ctx());
        }
    }

    /// Zoom, fit and page number, laid out from the right.
    fn view_controls(&self, ui: &mut egui::Ui, free: bool) -> Option<Action> {
        let tab = self.selected()?;
        let mut action = None;
        let (page, count) = (tab.page, tab.status.info.page_count);
        for (glyph, name, fit) in [
            (icons::EXPAND, "Fit the whole page", Fit::Page),
            (icons::MOVE_HORIZONTAL, "Fit the width", Fit::Width),
        ] {
            if icon_button(ui, glyph, name, true, tab.fit == fit).clicked() {
                action = Some(Action::Fit(fit));
            }
        }
        if icon_button(ui, icons::PLUS, "Zoom in", true, false).clicked() {
            action = Some(Action::ZoomBy(1.25));
        }
        let mut percent = tab.scale * 100.0;
        let zoom = ui
            .add_sized(
                [54.0, 28.0],
                egui::DragValue::new(&mut percent)
                    .range(crate::state::MIN_SCALE * 100.0..=crate::state::MAX_SCALE * 100.0)
                    .fixed_decimals(0)
                    .speed(1.0)
                    .suffix("%"),
            )
            .on_hover_text("Click to type a zoom level");
        if zoom.changed() {
            action = Some(Action::Zoom(percent / 100.0));
        }
        if icon_button(ui, icons::MINUS, "Zoom out", true, false).clicked() {
            action = Some(Action::ZoomBy(0.8));
        }
        divider(ui);
        ui.add_enabled_ui(free, |ui| {
            if icon_button(
                ui,
                icons::CHEVRON_DOWN,
                "Next page",
                page + 1 < count,
                false,
            )
            .clicked()
            {
                action = Some(Action::Next);
            }
            if icon_button(ui, icons::CHEVRON_UP, "Previous page", page > 0, false).clicked() {
                action = Some(Action::Previous);
            }
            ui.label(egui::RichText::new(format!("of {count}")).weak());
            let mut number = page + 1;
            let field = ui
                .add_sized(
                    [46.0, 28.0],
                    egui::DragValue::new(&mut number)
                        .range(1..=count.max(1))
                        .speed(0.2),
                )
                .on_hover_text("Click to type a page number");
            if field.changed() {
                action = Some(Action::Page(number - 1));
            }
        });
        action
    }

    fn progress_line(&self, ui: &egui::Ui) {
        let colors = crate::style::palette(ui.ctx().global_style().visuals.dark_mode);
        let bar = ui.max_rect();
        let line = egui::Rect::from_min_max(
            egui::pos2(bar.left() - 8.0, bar.bottom() - 2.0),
            egui::pos2(bar.right() + 8.0, bar.bottom()),
        );
        let search = self
            .selected()
            .filter(|tab| tab.search.running)
            .map(|tab| tab.search.next_page as f32 / tab.status.info.page_count.max(1) as f32);
        let (from, to) = if let Some(done) = search {
            (0.0, done)
        } else {
            let time = ui.input(|input| input.time) as f32;
            let start = (time * 0.7).fract() * 1.3 - 0.3;
            ui.ctx().request_repaint();
            (start.max(0.0), (start + 0.3).min(1.0))
        };
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(egui::lerp(line.x_range(), from), line.top()),
                egui::pos2(egui::lerp(line.x_range(), to), line.bottom()),
            ),
            0.0,
            colors.selection,
        );
    }
}

fn divider(ui: &mut egui::Ui) {
    let (rectangle, _) = ui.allocate_exact_size(egui::vec2(13.0, 20.0), egui::Sense::hover());
    ui.painter().vline(
        rectangle.center().x,
        rectangle.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}
