#![allow(clippy::unwrap_used)]
//! The whole window, driven by the mouse and keyboard, with the real worker process.
use super::*;
use eframe::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use std::time::{Duration, Instant};

const BASIC: &str = "../../examples/sample_pdfs/demo-basic.pdf";

struct Robot {
    app: EditorApp,
    context: egui::Context,
    frame: eframe::Frame,
    time: f64,
    pointer: Pos2,
    shapes: Vec<egui::epaint::ClippedShape>,
}

impl Robot {
    fn open(path: &str) -> Self {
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
            shapes: vec![],
        };
        robot.wait("the document", |app| app.selected().is_some());
        robot.app.recovery.open = false;
        robot
            .app
            .perform(Action::ContentText, &robot.context.clone());
        assert!(robot.app.text_tool.is_some());
        robot.wait_for_text();
        robot
    }

    fn step(&mut self, events: Vec<Event>) {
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

    fn wait(&mut self, what: &str, done: impl Fn(&EditorApp) -> bool) {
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

    fn wait_for_text(&mut self) {
        self.wait("page text", |app| {
            let tab = app.selected().unwrap();
            !app.busy && tab.blocks(tab.page).is_some()
        });
        self.step(vec![]);
    }

    fn texts(&self) -> Vec<TextBlock> {
        let tab = self.app.selected().unwrap();
        tab.blocks(tab.page)
            .unwrap()
            .as_ref()
            .unwrap()
            .blocks
            .clone()
    }

    fn text(&self, part: &str) -> TextBlock {
        let found = self
            .texts()
            .into_iter()
            .find(|block| block.text().contains(part));
        found.unwrap_or_else(|| panic!("{part:?} is not on the page"))
    }

    fn map(&self) -> PageMap {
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

    fn place(&self, block: &TextBlock) -> Pos2 {
        let line = corners(&self.map(), &block.lines[0].quad);
        egui::Rect::from_points(&line).center()
    }

    fn move_to(&mut self, place: Pos2) {
        self.pointer = place;
        self.step(vec![Event::PointerMoved(place)]);
    }

    fn button(&mut self, pressed: bool) {
        self.step(vec![Event::PointerButton {
            pos: self.pointer,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn click(&mut self, place: Pos2) {
        self.move_to(place);
        self.button(true);
        self.button(false);
        self.step(vec![]);
        self.step(vec![]);
    }

    fn click_text(&mut self, part: &str) {
        let place = self.place(&self.text(part));
        self.click(place);
    }

    fn click_label(&mut self, label: &str) {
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

    fn shows(&self, part: &str) -> bool {
        self.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains(part))
        })
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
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

    fn write(&mut self, text: &str) {
        self.step(vec![Event::Text(text.into())]);
    }

    fn draft(&self) -> Option<&Draft> {
        self.app.text_tool.as_ref()?.draft.as_ref()
    }

    /// Wait until the change is in the document and its text was read again.
    fn applied(&mut self, revision: u64) {
        self.wait("the change", |app| {
            app.selected().unwrap().status.revision == revision && !app.busy
        });
        self.wait_for_text();
    }
}

#[test]
fn a_word_is_typed_on_the_page_and_saved_with_the_next_click() {
    let mut robot = Robot::open(BASIC);
    let texts = robot.texts();
    let (first, second) = (texts[0].text(), texts[1].text());
    robot.click_text(&first);
    assert_eq!(robot.draft().unwrap().text, first);
    robot.key(Key::End, Modifiers::COMMAND);
    robot.write(" changed");
    let line = robot
        .draft()
        .unwrap()
        .text
        .lines()
        .last()
        .unwrap()
        .to_owned();
    assert!(line.ends_with(" changed"), "{line}");
    assert!(robot.app.needs_exit_guard());
    // Clicking another text writes this one and selects the other.
    robot.click_text(&second);
    robot.applied(1);
    assert!(
        robot
            .text("changed")
            .text()
            .replace('\n', " ")
            .ends_with(" changed")
    );
    assert_eq!(robot.draft().unwrap().block.text(), second);
    assert!(!robot.draft().unwrap().changed());

    // Escape gives up a change, then leaves the tool.
    robot.write("Oops");
    assert!(robot.draft().unwrap().changed());
    robot.key(Key::Escape, Modifiers::NONE);
    assert!(robot.draft().is_none() && robot.app.text_tool.is_some());
    robot.key(Key::Escape, Modifiers::NONE);
    assert!(robot.app.text_tool.is_none());
    assert_eq!(robot.app.selected().unwrap().status.revision, 1);
}

#[test]
fn look_and_place_change_and_can_be_undone() {
    let mut robot = Robot::open(BASIC);
    let block = robot.texts()[0].clone();
    robot.click_text(&block.text());
    robot.click_label("Italic");
    assert_eq!(robot.draft().unwrap().style.italic, Some(!block.italic));

    // Drag the border by its lower edge.
    let map = robot.map();
    let draft = robot.draft().unwrap();
    let place = Preview::new(&robot.context, &map, draft)
        .set(&robot.context, &draft.text)
        .rect;
    let grip = place.center_bottom() + vec2(0.0, EDGE - 2.0);
    robot.move_to(grip);
    robot.button(true);
    for part in 1..=5 {
        robot.move_to(grip + vec2(4.0, 6.0) * part as f32);
    }
    robot.button(false);
    let zoom = (map.point([1.0, 0.0]) - map.point([0.0, 0.0])).x;
    let [right, up] = robot.draft().unwrap().offset;
    assert!((right as f32 * zoom - 20.0).abs() < 7.0, "{right}");
    assert!((up as f32 * zoom + 30.0).abs() < 9.0, "{up}");
    robot.key(Key::Enter, Modifiers::COMMAND);
    robot.applied(1);
    let moved = robot.text(&block.text());
    assert_eq!(moved.italic, !block.italic);
    let baseline = moved.lines[0].baseline;
    assert!((baseline[0] - block.lines[0].baseline[0] - right).abs() < 0.2);
    assert!((baseline[1] - block.lines[0].baseline[1] - up).abs() < 0.2);

    robot.key(Key::Z, Modifiers::COMMAND);
    robot.wait("undo", |app| {
        !app.busy && !app.selected().unwrap().status.can_undo
    });
    robot.wait_for_text();
    assert_eq!(robot.text(&block.text()), block);
}

#[test]
fn a_command_waits_for_the_text_being_changed() {
    let mut robot = Robot::open(BASIC);
    let block = robot.texts()[0].clone();
    robot.click_text(&block.text());
    robot.write("X");
    let context = robot.context.clone();
    robot.app.perform(Action::Rotate(90), &context);
    robot.applied(2);
    // The page was turned after the text was written.
    let tab = robot.app.selected().unwrap();
    assert_eq!(tab.status.info.pages[0].rotation, 90);

    // Text on a turned page is edited where it is shown.
    let shown = robot.texts();
    let turned = &shown[0];
    assert!(turned.text().contains('X'));
    robot.click_text(&turned.text());
    assert!(robot.draft().is_some());
    robot.click_label("Cancel");
    assert!(robot.draft().is_none());
    // Another tool takes the place of this one.
    robot.app.perform(Action::VectorOverlay, &context);
    assert!(robot.app.text_tool.is_none() && robot.app.vector_dialog.is_some());
}

#[test]
fn a_letter_no_font_has_keeps_the_draft_and_explains() {
    let mut robot = Robot::open(BASIC);
    robot.click_text(&robot.texts()[0].text());
    robot.write("漢");
    robot.click_label("Apply");
    robot.wait("the refusal", |app| {
        app.text_tool.as_ref().unwrap().message.is_some()
    });
    assert!(robot.draft().unwrap().text.contains('漢'));
    let message = robot
        .app
        .text_tool
        .as_ref()
        .unwrap()
        .message
        .clone()
        .unwrap();
    assert!(
        !message.contains("refused") && message.ends_with('.'),
        "{message}"
    );
    assert!(robot.shows(&message));
    assert_eq!(robot.app.selected().unwrap().status.revision, 0);
}

#[test]
fn a_text_is_deleted_or_replaced_everywhere() {
    let mut robot = Robot::open(BASIC);
    let texts = robot.texts();
    let gone = texts.last().unwrap().text();
    // The panel reaches every text without the mouse on the page.
    robot.app.step_text(-1);
    robot.step(vec![]);
    assert_eq!(robot.draft().unwrap().block.text(), gone);
    robot.app.step_text(1);
    assert_eq!(robot.draft().unwrap().block.text(), texts[0].text());
    robot.app.step_text(-1);
    let tool = robot.app.text_tool.as_mut().unwrap();
    tool.draft.as_mut().unwrap().text.clear();
    robot.key(Key::Enter, Modifiers::COMMAND);
    robot.applied(1);
    assert!(robot.texts().iter().all(|block| block.text() != gone));

    let word = texts[0]
        .text()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    let tool = robot.app.text_tool.as_mut().unwrap();
    tool.replacement.find = word.to_uppercase();
    tool.replacement.replace = "Something".into();
    robot.click_label("Replace all");
    robot.applied(2);
    assert!(robot.text("Something").text().starts_with("Something"));
    assert!(robot.shows("Changed "));
    let tool = robot.app.text_tool.as_mut().unwrap();
    tool.replacement.find = "not in the document".into();
    robot.click_label("Replace all");
    robot.wait("the answer", |app| {
        app.text_tool.as_ref().unwrap().outcome.as_deref() == Some("This text was not found.")
    });
    assert_eq!(robot.app.selected().unwrap().status.revision, 2);
}

/// Rows on the screen while typing, with blanks where the page breaks lines.
fn preview_rows(robot: &Robot, draft: &Draft) -> Vec<String> {
    let preview = Preview::new(&robot.context, &robot.map(), draft);
    let galley = preview.galley(&robot.context, &draft.text);
    assert_eq!(
        galley.text().chars().count(),
        draft.text.chars().count(),
        "the cursor would jump"
    );
    let rows: Vec<String> = galley.text().split('\n').map(str::to_owned).collect();
    assert_eq!(rows.len(), galley.rows.len());
    rows
}

#[test]
fn typing_shows_the_lines_the_page_will_have() {
    let mut robot = Robot::open("../../examples/sample_pdfs/letter.pdf");
    let long = |block: &TextBlock| block.text().starts_with("This year");
    for (from, to) in [
        ("two tables", "two large wooden tables"),
        ("the ", ""),
        (", ", ",\n"),
    ] {
        let block = robot.texts().into_iter().find(long).unwrap();
        robot.click_text(&block.text());
        let draft = robot.draft().unwrap();
        assert_eq!(preview_rows(&robot, draft).join("\n"), draft.text);
        let mut changed = draft.clone();
        changed.text = changed.text.replacen(from, to, 1);
        assert_ne!(changed.text, block.text());
        let expected = preview_rows(&robot, &changed);
        let revision = changed.revision;
        robot.app.text_tool.as_mut().unwrap().draft = Some(changed);
        robot.key(Key::Enter, Modifiers::COMMAND);
        robot.applied(revision + 1);
        let shown: Vec<String> = robot
            .texts()
            .into_iter()
            .flat_map(|block| block.lines)
            .map(|line| line.text)
            .collect();
        for row in expected {
            assert!(
                shown.iter().any(|line| line == row.trim()),
                "{row:?} is not a line of {shown:#?}"
            );
        }
    }
}

/// White words on a dark band stay on that band, and take another color when asked.
#[test]
fn words_keep_the_background_and_get_the_color_that_was_clicked() {
    let mut robot = Robot::open("../../examples/sample_pdfs/invoice.pdf");
    let tab = robot.app.selected().unwrap().id;
    robot.wait("the page", |app| {
        app.pages
            .iter()
            .any(|(key, entry)| key.tab == tab && entry.backdrop.is_some())
    });
    let block = robot.text("Price");
    assert_eq!(block.color, Some([1.0; 3]));
    robot.click_text("Price");
    let band = robot.draft().unwrap().paper();
    let [r, g, b, _] = band.to_array();
    assert!(b > r && b > g && r < 60, "{band:?}");
    assert!(
        robot.shapes.iter().any(
            |shape| matches!(&shape.shape, egui::Shape::Rect(shape) if shape.fill == band && shape.stroke.width == 1.5)
        ),
        "the text field has another color"
    );
    let label = robot
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "Color" => {
                Some(text.pos + text.galley.rect.right_center().to_vec2())
            }
            _ => None,
        })
        .unwrap();
    robot.click(label + vec2(25.0, 0.0));
    for _ in 0..8 {
        robot.step(vec![]);
    }
    let yellow = egui::Color32::from_rgb(250, 204, 21);
    let swatch = robot
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(shape) if shape.fill == yellow => Some(shape.rect.center()),
            _ => None,
        })
        .unwrap();
    robot.click(swatch);
    assert_eq!(robot.draft().unwrap().ink(), yellow);
    robot.key(Key::Enter, Modifiers::COMMAND);
    robot.applied(1);
    let color = robot.text("Price").color.unwrap();
    assert_eq!(crate::color::screen(color), yellow);
}

#[test]
fn error_text_is_written_for_people() {
    assert_eq!(
        plain("operation refused: the text is unchanged"),
        "The text is unchanged."
    );
    assert_eq!(plain("Page 3: no text."), "Page 3: no text.");
}
