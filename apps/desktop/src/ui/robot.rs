#![allow(clippy::unwrap_used)]
//! The whole window, driven by the mouse and keyboard, with the real worker process.
use super::{EditorApp, text_overlay::placement::PageMap};
use eframe::{App, egui};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use std::time::{Duration, Instant};

pub struct Robot {
    pub app: EditorApp,
    pub context: egui::Context,
    pub frame: eframe::Frame,
    pub time: f64,
    pub pointer: Pos2,
    /// Keys held down while the mouse is used.
    pub held: Modifiers,
    pub shapes: Vec<egui::epaint::ClippedShape>,
}

impl Robot {
    pub fn open(path: &str) -> Self {
        let context = egui::Context::default();
        let mut app = EditorApp::new(&eframe::CreationContext::_new_kittest(context.clone()));
        app.settings_file = None;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
        let mut robot = Self {
            app: app.with_files(vec![path]),
            context,
            frame: eframe::Frame::_new_kittest(),
            time: 0.0,
            pointer: Pos2::ZERO,
            held: Modifiers::NONE,
            shapes: vec![],
        };
        robot.wait("the document", |app| app.selected().is_some());
        robot.app.recovery.open = false;
        robot
    }

    pub fn step(&mut self, mut events: Vec<Event>) {
        events.insert(0, Event::ModifiersChanged(self.held));
        self.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.context.run_ui(input, |ui| {
            app.logic(&ui.ctx().clone(), frame);
            app.ui(ui, frame);
        });
        output.textures_delta.clear();
        self.shapes = output.shapes;
    }

    pub fn wait(&mut self, what: &str, done: impl Fn(&EditorApp) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(&self.app) {
            assert!(
                Instant::now() < end,
                "waited too long for {what}: {}",
                self.app.message
            );
            std::thread::sleep(Duration::from_millis(5));
            self.step(vec![]);
        }
        self.step(vec![]);
    }

    pub fn map(&self) -> PageMap {
        let tab = self.app.selected().unwrap();
        // The paper is the largest white rectangle.
        let paper = self
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(shape) if shape.fill == egui::Color32::WHITE => Some(shape.rect),
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .unwrap();
        PageMap::new(&tab.status.info.pages[tab.page], paper).unwrap()
    }

    pub fn move_to(&mut self, place: Pos2) {
        self.pointer = place;
        self.step(vec![Event::PointerMoved(place)]);
    }

    pub fn button(&mut self, pressed: bool) {
        self.step(vec![Event::PointerButton {
            pos: self.pointer,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }

    pub fn click(&mut self, place: Pos2) {
        self.move_to(place);
        self.button(true);
        self.button(false);
        self.step(vec![]);
        self.step(vec![]);
    }

    pub fn click_label(&mut self, label: &str) {
        self.step(vec![]);
        let place = self
            .shapes
            .iter()
            .rev()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            });
        self.click(place.unwrap_or_else(|| panic!("{label:?} is not on screen")));
    }

    pub fn shows(&self, part: &str) -> bool {
        self.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains(part))
        })
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.step(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }

    /// The document of the open tab as it is written to a file.
    pub fn saved(&mut self) -> Vec<u8> {
        let place = tempfile::tempdir().unwrap();
        let path = place.path().join("saved.pdf");
        let id = self.app.selected().unwrap().id;
        assert!(self.app.send(
            crate::worker::Command::Save {
                id,
                path: path.clone()
            },
            "Saving"
        ));
        self.wait("saving", |app| !app.busy);
        std::fs::read(path).unwrap()
    }

    pub fn write(&mut self, text: &str) {
        self.step(vec![Event::Text(text.into())]);
    }
}
