#![forbid(unsafe_code)]
// No console window beside the program.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod backdrop;
mod brand;
mod color;
mod fonts;
mod icons;
mod raster;
mod search;
mod settings;
mod signatures;
mod state;
mod style;
mod thumbnails;
mod ui;
mod worker;

fn main() -> eframe::Result {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--pdf-worker")) {
        if let Err(error) = pdf_worker::serve_once(pdf_worker::document::execute_document) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    // File managers pass the documents to open as plain arguments.
    let files = std::env::args_os()
        .skip(1)
        .filter(|argument| !argument.as_encoded_bytes().starts_with(b"-"))
        .map(std::path::PathBuf::from)
        .collect::<Vec<_>>();
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/icons/icon-256.png"))
            .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_app_id("io.github.othmaneblial.PdfEditorOffline")
            .with_title("PDF Editor Offline")
            .with_inner_size([1260.0, 860.0])
            .with_min_inner_size([640.0, 420.0]),
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    let options = {
        let mut options = options;
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            // Winit's default Quit menu terminates directly, bypassing our unsaved-change guard.
            builder.with_default_menu(false);
        }));
        options
    };
    eframe::run_native(
        "PDF Editor Offline",
        options,
        Box::new(|context| Ok(Box::new(ui::EditorApp::new(context).with_files(files)))),
    )
}
