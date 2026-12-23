//! Fonts written into documents when their own font lacks a character.
//!
//! Liberation Sans, Serif and Mono have the same widths as Arial, Times New
//! Roman and Courier New, so replaced text keeps its length.

use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    #[default]
    Sans,
    Serif,
    Mono,
}

/// One built-in font.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub struct Face {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

impl Face {
    pub const ALL: [Self; 12] = {
        let mut faces = [Self {
            family: Family::Sans,
            bold: false,
            italic: false,
        }; 12];
        let mut index = 0;
        while index < 12 {
            faces[index].family = match index / 4 {
                0 => Family::Sans,
                1 => Family::Serif,
                _ => Family::Mono,
            };
            faces[index].bold = index % 2 == 1;
            faces[index].italic = index % 4 >= 2;
            index += 1;
        }
        faces
    };

    /// The complete font file.
    pub fn bytes(self) -> &'static [u8] {
        macro_rules! font {
            ($name:literal) => {
                include_bytes!(concat!("../fonts/Liberation", $name, ".ttf"))
            };
        }
        match (self.family, self.bold, self.italic) {
            (Family::Sans, false, false) => font!("Sans-Regular"),
            (Family::Sans, true, false) => font!("Sans-Bold"),
            (Family::Sans, false, true) => font!("Sans-Italic"),
            (Family::Sans, true, true) => font!("Sans-BoldItalic"),
            (Family::Serif, false, false) => font!("Serif-Regular"),
            (Family::Serif, true, false) => font!("Serif-Bold"),
            (Family::Serif, false, true) => font!("Serif-Italic"),
            (Family::Serif, true, true) => font!("Serif-BoldItalic"),
            (Family::Mono, false, false) => font!("Mono-Regular"),
            (Family::Mono, true, false) => font!("Mono-Bold"),
            (Family::Mono, false, true) => font!("Mono-Italic"),
            (Family::Mono, true, true) => font!("Mono-BoldItalic"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_has_its_own_font() {
        let files: std::collections::BTreeSet<_> =
            Face::ALL.iter().map(|face| face.bytes().as_ptr()).collect();
        assert_eq!(files.len(), 12);
        for face in Face::ALL {
            assert!(face.bytes().starts_with(&[0, 1, 0, 0]), "{face:?}");
        }
    }
}
