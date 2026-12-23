use super::{Action, EditorApp, SidebarMode};
use crate::search::{MAX_QUERY_CHARS, MAX_SEARCH_PAGES};
use crate::state::Tab;
use eframe::egui;

impl EditorApp {
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let count = self.selected().map_or(0, |tab| tab.status.info.page_count);
        let (title, detail) = match self.sidebar_mode {
            SidebarMode::Pages => ("Pages", format!("{count}")),
            SidebarMode::Bookmarks => ("Bookmarks", String::new()),
            SidebarMode::Comments => ("Comments", String::new()),
            SidebarMode::Search => ("Search", String::new()),
            SidebarMode::Text => (
                "Page text",
                self.selected()
                    .map_or_else(String::new, |tab| format!("Page {}", tab.page + 1)),
            ),
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(crate::style::medium(15.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(detail);
            });
        });
        ui.add_space(6.0);
        match self.sidebar_mode {
            SidebarMode::Pages => self.page_list(ui),
            SidebarMode::Bookmarks => self.bookmarks_panel(ui),
            SidebarMode::Comments => self.comments_panel(ui),
            SidebarMode::Search => self.search_panel(ui),
            SidebarMode::Text => {
                if let Some(tab) = self.selected() {
                    page_text(ui, tab);
                }
            }
        }
    }

    /// The document drawn as a line: every page is a stop, the current one is lit.
    fn page_list(&mut self, ui: &mut egui::Ui) {
        const ROW: f32 = 152.0;
        const LINE: f32 = 10.0;
        let mut select = None;
        self.visible_thumbnails.clear();
        let colors = crate::style::palette(ui.visuals().dark_mode);
        let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active) else {
            return;
        };
        let count = tab.status.info.page_count;
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("page-list", tab.id))
            .auto_shrink([false, false]);
        // Follow the reader, but leave the list alone while it is being browsed.
        if self.listed_page != Some((tab.id, tab.page)) {
            let height = ui.available_height();
            let pointer = ui.rect_contains_pointer(ui.available_rect_before_wrap());
            if !pointer {
                let top = (tab.page as f32 + 0.5).mul_add(ROW, -height / 2.0);
                area = area
                    .vertical_scroll_offset(top.clamp(0.0, (count as f32 * ROW - height).max(0.0)));
            }
        }
        let listed = Some((tab.id, tab.page));
        ui.spacing_mut().item_spacing.y = 0.0;
        area.show_rows(ui, ROW, count, |ui, pages| {
            for page in pages {
                let info = tab.status.info.pages.get(page);
                let key = info.and_then(|info| {
                    crate::thumbnails::ThumbnailKey::new(
                        tab.id,
                        tab.status.revision,
                        page,
                        info,
                        tab.device_ratio,
                    )
                    .ok()
                });
                if let Some(key) = key
                    && self.visible_thumbnails.len() < crate::thumbnails::MAX_VISIBLE
                {
                    self.visible_thumbnails.push(key);
                }
                let current = page == tab.page;
                let (row, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), ROW),
                    egui::Sense::click(),
                );
                let name = format!("Page {}", page + 1);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        current,
                        &name,
                    )
                });
                let painter = ui.painter();
                if current || response.hovered() || response.has_focus() {
                    let fill = if current { colors.tint } else { colors.inset };
                    let tile = egui::Rect::from_min_max(
                        egui::pos2(row.left() + LINE * 2.0 + 2.0, row.top() + 3.0),
                        egui::pos2(row.right() - 6.0, row.bottom() - 3.0),
                    );
                    painter.rect_filled(tile, 4.0, fill);
                    if response.has_focus() {
                        painter.rect_stroke(
                            tile,
                            4.0,
                            egui::Stroke::new(2.0, colors.selection),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                let stop = egui::pos2(row.left() + LINE, row.center().y);
                let track = egui::Stroke::new(2.0, colors.selection);
                let from = if page == 0 { stop.y } else { row.top() };
                let to = if page + 1 == count {
                    stop.y
                } else {
                    row.bottom()
                };
                painter.vline(stop.x, from..=to, track);
                if current {
                    painter.circle(
                        stop,
                        6.5,
                        colors.signal,
                        egui::Stroke::new(2.0, colors.selection),
                    );
                } else {
                    painter.circle(stop, 4.0, colors.panel, track);
                }
                painter.text(
                    egui::pos2(row.left() + LINE * 2.0 + 10.0, stop.y),
                    egui::Align2::LEFT_CENTER,
                    page + 1,
                    crate::style::medium(13.0),
                    if current {
                        colors.on_tint
                    } else {
                        colors.muted
                    },
                );
                let size = key.map_or(egui::vec2(96.0, 128.0), |key| key.display_size());
                let middle = egui::pos2(
                    (row.left() + LINE * 2.0 + 40.0 + row.right() - 6.0) / 2.0,
                    stop.y,
                );
                let sheet = egui::Rect::from_center_size(middle, size);
                painter.rect_filled(sheet, 0.0, egui::Color32::WHITE);
                let entry = key.and_then(|key| self.thumbnails.get(key));
                if let Some(texture) = entry.and_then(|entry| entry.texture.as_ref()) {
                    painter.image(
                        texture.id(),
                        sheet,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                painter.rect_stroke(
                    sheet,
                    0.0,
                    egui::Stroke::new(1.0, colors.border),
                    egui::StrokeKind::Outside,
                );
                let failure = entry.and_then(|entry| entry.error.clone());
                if response.clicked() {
                    select = Some(page);
                }
                if let Some(failure) = failure {
                    response.on_hover_text(format!("Preview unavailable: {failure}"));
                }
            }
        });
        self.listed_page = listed;
        if let Some(page) = select {
            self.perform(Action::Page(page), ui.ctx());
        }
    }

    fn search_panel(&mut self, ui: &mut egui::Ui) {
        let mut selected_page = None;
        let mut stopped = false;
        let request_focus = self.search_focus;
        if self.selected().is_some() {
            self.search_focus = false;
        }
        if let Some(tab) = self.selected_mut() {
            let response = ui.add(
                egui::TextEdit::singleline(&mut tab.search.draft)
                    .char_limit(MAX_QUERY_CHARS)
                    .hint_text("Search this document…")
                    .desired_width(f32::INFINITY)
                    .margin(crate::style::FIELD)
                    .id_salt(("search-query", tab.id)),
            );
            if request_focus {
                response.request_focus();
            }
            ui.checkbox(&mut tab.search.match_case, "Match case");
            let mut start =
                response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                start |= ui
                    .add_enabled(
                        !tab.search.draft.is_empty(),
                        crate::style::primary("Search", ui.visuals().dark_mode),
                    )
                    .clicked();
                if ui
                    .add_enabled(tab.search.running, egui::Button::new("Stop"))
                    .clicked()
                {
                    tab.search.cancel();
                    stopped = true;
                }
            });
            if start {
                tab.search.start(tab.id, tab.status.revision);
                response.request_focus();
            }
            ui.small(format!(
                "{} matching page(s) · scanned {} / {}",
                tab.search.hits.len(),
                tab.search.next_page,
                tab.status.info.page_count
            ));
            if tab.search.limited {
                ui.small(format!("Stopped at {MAX_SEARCH_PAGES} matching pages. Refine the query to search further."));
            }
            if tab.search.text_was_truncated {
                ui.small("Some page text exceeded 1 MiB; only the retained prefix was searched.");
            }
            if let Some(error) = &tab.search.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt(("search-hits", tab.id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for hit in &tab.search.hits {
                        let colors = crate::style::palette(ui.visuals().dark_mode);
                        egui::Frame::new()
                            .fill(colors.inset)
                            .corner_radius(5)
                            .inner_margin(10)
                            .show(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        tab.page == hit.page,
                                        format!("Page {}", hit.page + 1),
                                    )
                                    .clicked()
                                {
                                    selected_page = Some(hit.page);
                                }
                                ui.label(egui::RichText::new(&hit.excerpt).small());
                            });
                        ui.add_space(6.0);
                    }
                    if !tab.search.running && tab.search.key.is_some() && tab.search.hits.is_empty()
                    {
                        ui.label("No literal matches in extractable text.");
                    }
                });
        }
        if let Some(page) = selected_page {
            self.perform(Action::Page(page), ui.ctx());
            self.words.reveal = Some(page);
        }
        if stopped {
            self.message = "Search stopped.".into();
        }
    }

    pub(super) fn inspector(&mut self, ui: &mut egui::Ui) {
        let colors = crate::style::palette(ui.visuals().dark_mode);
        ui.label(egui::RichText::new("Document").font(crate::style::medium(16.0)));
        ui.separator();
        ui.add_space(8.0);
        if let Some(tab) = self.selected() {
            ui.add(
                egui::Label::new(egui::RichText::new(tab.title()).font(crate::style::medium(14.0)))
                    .truncate(),
            )
            .on_hover_text(tab.path.display().to_string());
            ui.label(
                egui::RichText::new(if tab.status.dirty {
                    "Unsaved changes"
                } else {
                    "No unsaved changes"
                })
                .small()
                .color(if tab.status.dirty {
                    colors.selection
                } else {
                    colors.muted
                }),
            );
            ui.add_space(16.0);
            egui::Grid::new("document-details")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("PDF version");
                    ui.label(&tab.status.info.version);
                    ui.end_row();
                    ui.label("Pages");
                    ui.label(tab.status.info.page_count.to_string());
                    ui.end_row();
                    ui.label("Encrypted");
                    ui.label(if tab.status.info.encrypted {
                        "Yes"
                    } else {
                        "No"
                    });
                    ui.end_row();
                    ui.label("Signature fields");
                    ui.label(tab.status.info.signature_fields.to_string());
                    ui.end_row();
                });
            ui.add_space(20.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(format!("Page {}", tab.page + 1))
                    .font(crate::style::medium(16.0)),
            );
            if let Some(page) = tab.status.info.pages.get(tab.page) {
                ui.label(format!(
                    "{:.1} × {:.1} pt · media size",
                    page.media_box[2] - page.media_box[0],
                    page.media_box[3] - page.media_box[1]
                ));
                ui.label(format!(
                    "{:.1} × {:.1} pt · crop size",
                    page.crop_box[2] - page.crop_box[0],
                    page.crop_box[3] - page.crop_box[1]
                ));
                ui.label(format!("Rotation: {}°", page.rotation));
                ui.add_space(8.0);
                egui::CollapsingHeader::new("Page boxes and file details").show(ui, |ui| {
                    ui.small(format!(
                        "MediaBox: [{:.1}, {:.1}, {:.1}, {:.1}]",
                        page.media_box[0], page.media_box[1], page.media_box[2], page.media_box[3]
                    ));
                    ui.small(format!(
                        "CropBox: [{:.1}, {:.1}, {:.1}, {:.1}]",
                        page.crop_box[0], page.crop_box[1], page.crop_box[2], page.crop_box[3]
                    ));
                    ui.small(format!("{} PDF objects", tab.status.info.object_count));
                });
            }
            if !tab.editable() {
                ui.label("Read only: protected or signed documents are preserved.");
            }
            ui.add_space(12.0);
            egui::CollapsingHeader::new("About previews").show(ui, |ui| {
                ui.small("Preview may omit unsupported PDF features. Search results are marked on the page.");
            });
        }
    }
}

fn page_text(ui: &mut egui::Ui, tab: &Tab) {
    if let Some(error) = &tab.text_error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    } else if let Some(page) = &tab.text {
        if page.truncated {
            ui.small("Displaying the first 1 MiB of page text.");
        }
        if page.text.trim().is_empty() {
            ui.label("No extractable text on this page. Scanned content needs OCR, which is not available here yet.");
        } else {
            let mut text = page.text.as_str();
            egui::ScrollArea::vertical()
                .id_salt(("page-text", tab.id, tab.page))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .margin(crate::style::FIELD)
                            .desired_rows(16)
                            .id_salt(("accessible-page-text", tab.id, tab.page)),
                    );
                });
        }
    } else {
        ui.label("Extracting text locally…");
    }
}
