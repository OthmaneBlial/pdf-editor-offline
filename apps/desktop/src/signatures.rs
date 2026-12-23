//! Drawn signatures the user chose to keep, in a private file beside the preferences.
//!
//! Nothing is kept without being asked for, and the file never leaves the computer.

use pdf_core::{MAX_VECTOR_POINTS, MAX_VECTOR_STROKES};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_SIGNATURES: usize = 8;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Pen strokes in points, as seen on the screen: from the top left corner, y downwards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    pub strokes: Vec<Vec<[f32; 2]>>,
    pub color: [f32; 3],
    pub width: f32,
}

impl Signature {
    /// Move the strokes to the corner and round them to a hundredth of a point.
    pub fn new(mut strokes: Vec<Vec<[f32; 2]>>, color: [f32; 3], width: f32) -> Option<Self> {
        let mut corner = [f32::INFINITY; 2];
        for point in strokes.iter().flatten() {
            corner = [corner[0].min(point[0]), corner[1].min(point[1])];
        }
        for point in strokes.iter_mut().flatten() {
            for (value, corner) in point.iter_mut().zip(corner) {
                *value = ((*value - corner) * 100.0).round() / 100.0;
            }
        }
        let signature = Self {
            strokes,
            color,
            width,
        };
        signature.sound().then_some(signature)
    }

    pub fn size(&self) -> [f32; 2] {
        self.strokes.iter().flatten().fold([0.0; 2], |size, point| {
            [size[0].max(point[0]), size[1].max(point[1])]
        })
    }

    fn sound(&self) -> bool {
        let points = self.strokes.iter().map(Vec::len).sum::<usize>();
        (1..=MAX_VECTOR_POINTS).contains(&points)
            && self.strokes.len() <= MAX_VECTOR_STROKES
            && self.strokes.iter().all(|stroke| !stroke.is_empty())
            && self
                .strokes
                .iter()
                .flatten()
                .flatten()
                .all(|value| (0.0..=100_000.0).contains(value))
            && self.color.iter().all(|part| (0.0..=1.0).contains(part))
            && (0.01..=1024.0).contains(&self.width)
    }
}

/// A missing or damaged file is an empty list.
pub fn load(file: &Path) -> Vec<Signature> {
    let small = std::fs::metadata(file)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= MAX_FILE_BYTES);
    let mut signatures: Vec<Signature> = small
        .then(|| std::fs::read(file).ok())
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    signatures.retain(Signature::sound);
    signatures.truncate(MAX_SIGNATURES);
    signatures
}

/// Replace the file in one step. Without signatures there is no file.
pub fn save(file: &Path, signatures: &[Signature]) -> std::io::Result<()> {
    if signatures.is_empty() {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let directory = file
        .parent()
        .ok_or_else(|| std::io::Error::other("signatures need a directory"))?;
    std::fs::create_dir_all(directory)?;
    // The temporary file is private to the user, and so is the published one.
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    std::io::Write::write_all(&mut temporary, &serde_json::to_vec(signatures)?)?;
    temporary.persist(file).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn signature(shift: f32) -> Signature {
        let strokes = vec![
            vec![[shift, 5.0], [shift + 40.0, 20.004]],
            vec![[shift + 9.0, 7.0]],
        ];
        Signature::new(strokes, [0.1, 0.1, 0.2], 2.0).unwrap()
    }

    #[test]
    fn signatures_survive_a_restart_and_leave_no_file_when_forgotten() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("nested/signatures.json");
        assert!(load(&file).is_empty());
        let kept = vec![signature(100.0), signature(3.0)];
        assert_eq!(kept[0], kept[1], "the place on the page does not matter");
        assert_eq!(kept[0].size(), [40.0, 15.0]);
        save(&file, &kept).unwrap();
        assert_eq!(load(&file), kept);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "nobody else can read it");
        }
        save(&file, &[]).unwrap();
        assert!(!file.exists());
        save(&file, &[]).unwrap();
    }

    #[test]
    fn damaged_files_and_impossible_strokes_are_ignored() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("signatures.json");
        let good = serde_json::to_string(&signature(0.0)).unwrap();
        for content in ["", "{}", "[1]", "[{\"strokes\":[]}]"] {
            std::fs::write(&file, content).unwrap();
            assert!(load(&file).is_empty(), "{content}");
        }
        let empty = r#"{"strokes":[[]],"color":[0,0,0],"width":1}"#;
        let far = r#"{"strokes":[[[1e9,0]]],"color":[0,0,0],"width":1}"#;
        std::fs::write(&file, format!("[{empty},{good},{far}]")).unwrap();
        assert_eq!(load(&file), [signature(0.0)]);
        std::fs::write(&file, format!("[{}]", vec![good; 20].join(","))).unwrap();
        assert_eq!(load(&file).len(), MAX_SIGNATURES);
        assert!(Signature::new(vec![], [0.0; 3], 1.0).is_none());
        assert!(Signature::new(vec![vec![[f32::NAN, 0.0]]], [0.0; 3], 1.0).is_none());
    }
}
