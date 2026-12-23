use eframe::egui;
use std::path::{Path, PathBuf};

const SYMBOL_FONT: &str = "Noto Sans Symbols 2";
const BODY_FONT: &str = "IBM Plex Sans Regular";
const CJK_FONT: &str = "Noto Sans CJK SC";
pub const ICON_FAMILY: &str = "Lucide Subset";
pub const MEDIUM_FAMILY: &str = "IBM Plex Sans Medium";

/// Stands for the bundled text font. Files come from a dialog as absolute paths,
/// so this relative name cannot be mistaken for one.
const BUILT_IN: &str = "built-in/IBM Plex Sans";

pub fn built_in() -> PathBuf {
    BUILT_IN.into()
}

fn is_built_in(font: &Path) -> bool {
    font == Path::new(BUILT_IN)
}

/// Stands for one of the bundled document fonts, like the name above.
pub fn page_font(face: pdf_fonts::Face) -> PathBuf {
    Path::new("built-in").join(page_name(face))
}

/// The bundled document font a choice stands for.
pub fn page_face(font: &Path) -> Option<pdf_fonts::Face> {
    pdf_fonts::Face::ALL
        .into_iter()
        .find(|face| page_font(*face) == font)
}

/// Name of a bundled document font family.
pub fn family_title(family: pdf_fonts::Family) -> &'static str {
    match family {
        pdf_fonts::Family::Sans => "Sans, like Arial",
        pdf_fonts::Family::Serif => "Serif, like Times",
        pdf_fonts::Family::Mono => "Mono, like Courier",
    }
}

/// Interface font closest to a chosen document font.
pub fn preview_family(font: Option<&Path>) -> egui::FontFamily {
    font.and_then(page_face)
        .map_or(egui::FontFamily::Proportional, page_family)
}

/// Name shown for a chosen font.
pub fn title(font: &Path) -> String {
    if is_built_in(font) {
        "IBM Plex Sans".into()
    } else if let Some(face) = page_face(font) {
        family_title(face.family).into()
    } else {
        font.file_name()
            .unwrap_or(font.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

/// Bytes of a chosen font, from the app itself or from a bounded file read.
pub fn read(font: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let bytes: Option<&[u8]> = if is_built_in(font) {
        Some(include_bytes!(
            "../assets/fonts/ibm-plex/IBMPlexSans-Regular.ttf"
        ))
    } else {
        page_face(font).map(pdf_fonts::Face::bytes)
    };
    if let Some(bytes) = bytes {
        return if bytes.len() <= limit {
            Ok(bytes.to_vec())
        } else {
            Err("No input budget remains for the font".into())
        };
    }
    pdf_core::read_input_bytes(font, limit).map_err(|error| error.to_string())
}

fn page_name(face: pdf_fonts::Face) -> String {
    format!(
        "Page {:?}{}{}",
        face.family,
        if face.bold { " bold" } else { "" },
        if face.italic { " italic" } else { "" }
    )
}

/// Interface font that looks like the built-in font for documents.
pub fn page_family(face: pdf_fonts::Face) -> egui::FontFamily {
    egui::FontFamily::Name(page_name(face).into())
}

fn definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        BODY_FONT.into(),
        egui::FontData::from_static(include_bytes!(
            "../assets/fonts/ibm-plex/IBMPlexSans-Regular.ttf"
        ))
        .into(),
    );
    fonts.font_data.insert(
        MEDIUM_FAMILY.into(),
        egui::FontData::from_static(include_bytes!(
            "../assets/fonts/ibm-plex/IBMPlexSans-Medium.ttf"
        ))
        .into(),
    );
    fonts.font_data.insert(
        SYMBOL_FONT.into(),
        egui::FontData::from_static(include_bytes!(
            "../assets/fonts/NotoSansSymbols2-Regular.ttf"
        ))
        .into(),
    );
    fonts.font_data.insert(
        CJK_FONT.into(),
        egui::FontData::from_static(include_bytes!(
            "../assets/fonts/noto-cjk/NotoSansCJKsc-Regular.otf"
        ))
        .into(),
    );
    fonts.font_data.insert(
        ICON_FAMILY.into(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/lucide/Lucide-subset.ttf"))
            .into(),
    );
    fonts.families.insert(
        egui::FontFamily::Name(ICON_FAMILY.into()),
        vec![ICON_FAMILY.into()],
    );
    let mut medium = fonts.families[&egui::FontFamily::Proportional].clone();
    medium.insert(0, MEDIUM_FAMILY.into());
    medium.push(SYMBOL_FONT.into());
    medium.push(CJK_FONT.into());
    fonts
        .families
        .insert(egui::FontFamily::Name(MEDIUM_FAMILY.into()), medium);
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, BODY_FONT.into());
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .extend([SYMBOL_FONT.into(), CJK_FONT.into()]);
    }
    for face in pdf_fonts::Face::ALL {
        let name = page_name(face);
        fonts.font_data.insert(
            name.clone(),
            egui::FontData::from_static(face.bytes()).into(),
        );
        fonts.families.insert(
            page_family(face),
            vec![name, SYMBOL_FONT.into(), CJK_FONT.into()],
        );
    }
    fonts
}

pub fn configure(context: &egui::Context) {
    context.set_fonts(definitions());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_document_font_is_found_by_its_name() {
        for face in pdf_fonts::Face::ALL {
            let font = page_font(face);
            assert_eq!(page_face(&font), Some(face));
            assert_eq!(read(&font, 1 << 24).as_deref(), Ok(face.bytes()));
            assert_eq!(preview_family(Some(&font)), page_family(face));
        }
        assert_eq!(page_face(&built_in()), None);
        assert_eq!(page_face(Path::new("/tmp/Sans.ttf")), None);
    }

    #[test]
    fn plex_leads_ui_families_and_symbol_fallback_renders_a_real_checkmark() {
        let defaults = egui::FontDefinitions::default();
        let mut fonts = definitions();
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let list = &fonts.families[&family];
            let skip = usize::from(family == egui::FontFamily::Proportional);
            assert_eq!(&list[skip..list.len() - 2], defaults.families[&family]);
            assert_eq!(list[list.len() - 2], SYMBOL_FONT);
            assert_eq!(list.last().map(String::as_str), Some(CJK_FONT));
        }
        assert_eq!(
            fonts.families[&egui::FontFamily::Proportional][0],
            BODY_FONT
        );
        assert_eq!(
            fonts.families[&egui::FontFamily::Name(MEDIUM_FAMILY.into())][0],
            MEDIUM_FAMILY
        );
        let symbols_only = egui::FontFamily::Name("symbols-fallback-test".into());
        let replacement = defaults.families[&egui::FontFamily::Proportional][0].clone();
        fonts
            .families
            .insert(symbols_only.clone(), vec![replacement, SYMBOL_FONT.into()]);
        let context = egui::Context::default();
        context.set_fonts(fonts);
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                for font in [
                    egui::FontId::new(14.0, symbols_only.clone()),
                    egui::FontId::proportional(14.0),
                    egui::FontId::monospace(14.0),
                    egui::FontId::new(14.0, egui::FontFamily::Name(MEDIUM_FAMILY.into())),
                ] {
                    let check =
                        fonts.layout_no_wrap("✓".into(), font.clone(), egui::Color32::WHITE);
                    let missing =
                        fonts.layout_no_wrap("\u{10ffff}".into(), font, egui::Color32::WHITE);
                    assert_ne!(
                        check.rows[0].row.glyphs[0].uv_rect.min,
                        missing.rows[0].row.glyphs[0].uv_rect.min
                    );
                }
            });
        });
        output.textures_delta.clear();
    }

    #[test]
    fn cjk_names_and_properties_use_real_glyphs_in_all_ui_families() {
        let context = egui::Context::default();
        configure(&context);
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                for font in [
                    egui::FontId::proportional(14.0),
                    egui::FontId::monospace(14.0),
                    egui::FontId::new(14.0, egui::FontFamily::Name(MEDIUM_FAMILY.into())),
                ] {
                    let missing = fonts.layout_no_wrap(
                        "\u{10ffff}".into(),
                        font.clone(),
                        egui::Color32::WHITE,
                    );
                    for character in "中文東京かなカナ한국".chars() {
                        let glyph = fonts.layout_no_wrap(
                            character.to_string(),
                            font.clone(),
                            egui::Color32::WHITE,
                        );
                        assert_ne!(
                            glyph.rows[0].row.glyphs[0].uv_rect.min,
                            missing.rows[0].row.glyphs[0].uv_rect.min,
                            "missing {character} in {font:?}"
                        );
                    }
                }
            });
        });
        assert!(
            !output.textures_delta.set.is_empty(),
            "glyphs must upload actual atlas pixels"
        );
        output.textures_delta.clear();
    }
}
