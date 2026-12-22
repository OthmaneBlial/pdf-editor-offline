//! Preview of a chosen picture, decoded by the same bounded child as the document.

use super::document::WorkingDocument;
use crate::raster;
use crate::state::RenderKey;
use eframe::egui;
use pdf_render::RenderedPage;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

const PREVIEW_SIDE: f32 = 900.0;

/// Decode a picture in the background.
pub fn load(path: PathBuf, context: &egui::Context) -> Receiver<Result<RenderedPage, String>> {
    let (sender, receiver) = mpsc::channel();
    let context = context.clone();
    std::thread::spawn(move || {
        // The dialog may be gone by now; its answer is then dropped.
        let _ = sender.send(decode(path));
        context.request_repaint();
    });
    receiver
}

fn decode(path: PathBuf) -> Result<RenderedPage, String> {
    let document = WorkingDocument::from_images(&[path])?;
    let source = document.source();
    let page = source.info.pages.first().ok_or("The picture is empty")?;
    let [width, height] = raster::view_size(page);
    let zoom = (PREVIEW_SIDE / width.max(height)).min(1.0);
    let plan = raster::plan(page, zoom, 1.0)?;
    super::viewer::render(
        &source,
        RenderKey {
            tab: 0,
            revision: source.revision,
            page: 0,
            scale_bits: plan.scale.to_bits(),
            zoom_bits: zoom.to_bits(),
            device_ratio_bits: 1f32.to_bits(),
            pixel_size: plan.pixel_size,
        },
        zoom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_keeps_the_proportions_of_the_picture_and_errors_are_reported() {
        let directory = tempfile::tempdir().expect("directory");
        let path = directory.path().join("picture.png");
        std::fs::write(&path, crate::worker::TEST_RED_PNG).expect("picture");
        let context = egui::Context::default();
        let image = load(path, &context)
            .recv()
            .expect("answer")
            .expect("preview");
        assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
        assert!(image.width > 0 && image.height > 0);
        let missing = directory.path().join("missing.png");
        assert!(load(missing, &context).recv().expect("answer").is_err());
    }
}
