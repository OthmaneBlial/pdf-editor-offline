//! Local interface preferences and the recent file list.
//!
//! This is a convenience file: when it is missing, damaged or unwritable the app
//! starts with defaults and keeps working. It never contains document content.

use std::path::{Path, PathBuf};

pub const MAX_RECENT: usize = 12;
const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Most recent first.
    pub recent: Vec<PathBuf>,
    pub dark: bool,
    pub sidebar: bool,
    pub inspector: bool,
    /// `continuous`, `single` or `spread`.
    pub view: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent: vec![],
            dark: false,
            sidebar: true,
            inspector: false,
            view: "continuous".into(),
        }
    }
}

impl Settings {
    pub fn remember(&mut self, path: &Path) {
        self.forget(path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(MAX_RECENT);
    }

    pub fn forget(&mut self, path: &Path) {
        self.recent.retain(|old| old != path);
    }

    pub fn load(file: &Path) -> Self {
        let defaults = Self::default();
        let small = std::fs::metadata(file)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= MAX_FILE_BYTES);
        let Some(value) = small
            .then(|| std::fs::read(file).ok())
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            return defaults;
        };
        let flag = |name: &str, default: bool| {
            value
                .get(name)
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(default)
        };
        Self {
            recent: value
                .get("recent")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .take(MAX_RECENT)
                .collect(),
            dark: flag("dark", defaults.dark),
            sidebar: flag("sidebar", defaults.sidebar),
            inspector: flag("inspector", defaults.inspector),
            view: value
                .get("view")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(&defaults.view)
                .to_owned(),
        }
    }

    /// Replace the file in one step, so an interruption leaves the old one.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let directory = file
            .parent()
            .ok_or_else(|| std::io::Error::other("settings need a directory"))?;
        std::fs::create_dir_all(directory)?;
        // Names that are not Unicode cannot be written to JSON and are left out.
        let recent = self
            .recent
            .iter()
            .filter_map(|path| path.to_str())
            .collect::<Vec<_>>();
        let value = serde_json::json!({
            "recent": recent,
            "dark": self.dark,
            "sidebar": self.sidebar,
            "inspector": self.inspector,
            "view": self.view,
        });
        // The temporary file is private to the user, and so is the published one.
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        std::io::Write::write_all(&mut temporary, &serde_json::to_vec_pretty(&value)?)?;
        temporary.persist(file).map_err(|error| error.error)?;
        Ok(())
    }
}

/// Where preferences live; tests never touch the real one.
#[cfg(test)]
pub fn default_file() -> Option<PathBuf> {
    None
}

#[cfg(not(test))]
pub fn default_file() -> Option<PathBuf> {
    let variable = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let directory = if cfg!(target_os = "macos") {
        variable("HOME")?.join("Library/Application Support/PDF Editor Offline")
    } else if cfg!(windows) {
        variable("LOCALAPPDATA")?.join("PDF Editor Offline")
    } else {
        variable("XDG_CONFIG_HOME")
            .or_else(|| Some(variable("HOME")?.join(".config")))?
            .join("pdf-editor-offline")
    };
    Some(directory.join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_and_recent_files_survive_a_restart() {
        let directory = tempfile::tempdir().expect("directory");
        let file = directory.path().join("nested/settings.json");
        let mut settings = Settings {
            dark: true,
            inspector: true,
            view: "spread".into(),
            ..Default::default()
        };
        for index in 0..20 {
            settings.remember(&directory.path().join(format!("{index}.pdf")));
        }
        settings.remember(&directory.path().join("15.pdf"));
        assert_eq!(settings.recent.len(), MAX_RECENT);
        assert_eq!(settings.recent[0], directory.path().join("15.pdf"));
        assert_eq!(settings.recent[1], directory.path().join("19.pdf"));
        settings.save(&file).expect("save");
        settings.save(&file).expect("replace");
        assert_eq!(Settings::load(&file), settings);
        assert_eq!(
            std::fs::read_dir(directory.path().join("nested"))
                .expect("files")
                .count(),
            1,
            "no temporary file is left behind"
        );
    }

    #[test]
    fn missing_damaged_or_foreign_files_fall_back_to_defaults() {
        let directory = tempfile::tempdir().expect("directory");
        let file = directory.path().join("settings.json");
        assert_eq!(Settings::load(&file), Settings::default());
        for content in ["", "not json", "[1,2]", r#"{"dark":"yes","recent":"x"}"#] {
            std::fs::write(&file, content).expect("write");
            assert_eq!(Settings::load(&file), Settings::default(), "{content}");
        }
        std::fs::write(&file, r#"{"recent":["relative.pdf",5]}"#).expect("write");
        assert!(Settings::load(&file).recent.is_empty());
        std::fs::write(&file, vec![b' '; MAX_FILE_BYTES as usize + 1]).expect("write");
        assert_eq!(Settings::load(&file), Settings::default());
    }
}
