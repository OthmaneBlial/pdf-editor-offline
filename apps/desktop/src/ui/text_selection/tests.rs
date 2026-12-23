#![allow(clippy::unwrap_used)]
use super::super::robot::Robot;
use super::*;
use egui::{Key, Modifiers, Pos2, vec2};

const LETTER: &str = "../../examples/sample_pdfs/letter.pdf";
const REPORT: &str = "../../examples/sample_pdfs/report.pdf";

fn ready(robot: &mut Robot) {
    robot.wait("page words", |app| {
        let tab = app.selected().unwrap();
        !app.busy && tab.layout(tab.page).is_some()
    });
    robot.step(vec![]);
}

/// Screen positions of the first and last glyph of some words.
fn ends(robot: &Robot, words: &str) -> [Pos2; 2] {
    let tab = robot.app.selected().unwrap();
    let layout = tab.layout(tab.page).unwrap().as_ref().unwrap();
    let range = layout.find(words, true).first().unwrap().clone();
    let map = robot.map();
    let middle = |index: usize, side: f32| {
        let quad = layout.glyphs[index].quad;
        let at = |axis: usize| {
            quad[0][axis]
                + (quad[1][axis] - quad[0][axis]) * side
                + (quad[3][axis] - quad[0][axis]) / 2.0
        };
        map.point([f64::from(at(0)), f64::from(at(1))])
    };
    [middle(range.start, 0.2), middle(range.end - 1, 0.8)]
}

fn drag(robot: &mut Robot, from: Pos2, to: Pos2) {
    robot.move_to(from);
    robot.button(true);
    for part in 1..=6 {
        robot.move_to(from + (to - from) * part as f32 / 6.0);
    }
    robot.button(false);
}

fn notes(robot: &Robot) -> Vec<pdf_core::Note> {
    robot
        .app
        .notes_dialog
        .as_ref()
        .unwrap()
        .listed()
        .into_iter()
        .cloned()
        .collect()
}

#[test]
fn words_are_selected_marked_and_listed() {
    let mut robot = Robot::open(LETTER);
    ready(&mut robot);
    let [from, to] = ends(&robot, "stall for us at");
    drag(&mut robot, from, to);
    assert_eq!(
        robot.app.selected_words().as_deref(),
        Some("stall for us at")
    );
    robot.app.mark(NoteKind::Underline);
    robot.wait("the mark", |app| {
        app.selected().unwrap().status.revision == 1 && !app.busy
    });
    assert!(!robot.app.has_words());
    ready(&mut robot);

    // The marker takes whole words and stays on until Escape.
    robot
        .app
        .perform(Action::Mark(NoteKind::Highlight), &robot.context.clone());
    let [from, to] = ends(&robot, "wo tables inste");
    drag(&mut robot, from, to);
    robot.wait("the highlight", |app| {
        app.selected().unwrap().status.revision == 2 && !app.busy
    });
    ready(&mut robot);
    assert_eq!(robot.app.words.marker, Some(NoteKind::Highlight));
    robot.key(Key::Escape, Modifiers::NONE);
    assert_eq!(robot.app.words.marker, None);

    robot.app.perform(Action::Notes, &robot.context.clone());
    robot.wait("the notes", |app| {
        !app.busy && app.notes_dialog.as_ref().unwrap().read()
    });
    assert_eq!(
        notes(&robot)
            .iter()
            .map(|note| note.kind)
            .collect::<Vec<_>>(),
        [NoteKind::Underline, NoteKind::Highlight]
    );
    assert!(robot.shows("Underline: stall for us at"));
    assert!(robot.shows("Highlight: two tables instead"));
}

#[test]
fn clicks_select_words_and_lines_and_keys_work() {
    let mut robot = Robot::open(LETTER);
    ready(&mut robot);
    let [place, _] = ends(&robot, "volunteers");
    robot.click(place);
    assert!(!robot.app.has_words());
    for _ in 0..2 {
        robot.button(true);
        robot.button(false);
    }
    // Three quick clicks in all.
    assert!(
        robot
            .app
            .selected_words()
            .unwrap()
            .starts_with("flowers. At the second")
    );
    robot.key(Key::Escape, Modifiers::NONE);
    assert!(!robot.app.has_words());
    robot.key(Key::A, Modifiers::COMMAND);
    let all = robot.app.selected_words().unwrap();
    assert!(all.starts_with("Riverside") && all.trim_end().ends_with("coordinator"));
    robot.step(vec![egui::Event::Copy]);
    assert_eq!(robot.app.message, "Text copied.");
    // A tool on the page drops the selection.
    robot
        .app
        .perform(Action::ContentText, &robot.context.clone());
    robot.step(vec![]);
    assert!(!robot.app.has_words());
}

#[test]
fn a_note_is_placed_by_a_click_and_marks_are_removed() {
    let mut robot = Robot::open(LETTER);
    ready(&mut robot);
    robot.app.perform(Action::Notes, &robot.context.clone());
    let listed = |app: &EditorApp| !app.busy && app.notes_dialog.as_ref().is_some_and(|d| d.read());
    robot.wait("the notes", listed);
    let place = robot.map().point([300.0, 500.0]);
    robot.click(place);
    robot.write("Call Sam");
    robot.click_label("Add note");
    robot.wait("the note", |app| {
        app.selected().unwrap().status.revision == 1 && !app.busy
    });
    robot.app.perform(Action::Notes, &robot.context.clone());
    robot.wait("the notes", listed);
    let note = notes(&robot).remove(0);
    assert_eq!(note.contents, "Call Sam");
    assert!((note.rectangle[0] - 288.0).abs() < 1.0 && (note.rectangle[1] - 488.0).abs() < 1.0);
    // Clicking the note on the page selects it.
    let place = robot.map().point([300.0, 500.0]);
    robot.click(place + vec2(3.0, 3.0));
    robot.click_label("Remove note…");
    robot.click_label("Confirm removal");
    robot.wait("the removal", |app| {
        app.selected().unwrap().status.revision == 2 && !app.busy
    });
}

#[test]
fn search_results_are_marked_and_come_into_view() {
    let mut robot = Robot::open(REPORT);
    ready(&mut robot);
    let words = {
        let layout = robot.app.selected().unwrap().layout(0).unwrap();
        let text = layout.as_ref().unwrap().text();
        text.split_whitespace().last().unwrap().to_owned()
    };
    robot.app.tabs[0].search.draft = words;
    let (id, revision) = (robot.app.tabs[0].id, robot.app.tabs[0].status.revision);
    robot.app.tabs[0].search.start(id, revision);
    robot.wait("the search", |app| !app.tabs[0].search.running);
    let found = robot.app.words.found.as_ref().unwrap();
    assert!(!found.pages[&0].is_empty());
    robot.app.words.reveal = Some(0);
    robot.step(vec![]);
    assert!(robot.app.words.reveal.is_none());
}
