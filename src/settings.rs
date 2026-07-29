use std::{
    fs::{self, File},
    io::{self, BufReader, BufWriter},
    path::{Path, PathBuf},
};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use thiserror::Error;

const SETTINGS_FILE: &str = "settings.json";

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self, SettingsError> {
        let dirs = ProjectDirs::from("com", "goghle", "photos")
            .ok_or(SettingsError::ProjectDirectoriesUnavailable)?;
        let paths = Self {
            config_dir: dirs.config_dir().to_owned(),
            data_dir: dirs.data_dir().to_owned(),
            cache_dir: dirs.cache_dir().to_owned(),
        };

        // Prefer newer Amberglass dirs over the original Viewer codename.
        for (qualifier, organization, application) in [
            ("com", "amberglass", "photos"),
            ("com", "viewer", "Viewer"),
        ] {
            if let Some(legacy) = ProjectDirs::from(qualifier, organization, application) {
                migrate_legacy_directory(legacy.config_dir(), &paths.config_dir)?;
                migrate_legacy_directory(legacy.data_dir(), &paths.data_dir)?;
                migrate_legacy_directory(legacy.cache_dir(), &paths.cache_dir)?;
            }
        }

        Ok(paths)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join(SETTINGS_FILE)
    }
}

/// Moves an untouched legacy directory to the Goghle location. If a new
/// directory already exists, copy only missing entries and retain the legacy
/// directory so migration can never overwrite or discard user data.
fn migrate_legacy_directory(legacy: &Path, current: &Path) -> Result<(), SettingsError> {
    if legacy == current || !legacy.exists() {
        return Ok(());
    }

    if !current.exists() {
        if let Some(parent) = current.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::rename(legacy, current).is_ok() {
            return Ok(());
        }
    }

    copy_missing_entries(legacy, current)
}

fn copy_missing_entries(source: &Path, destination: &Path) -> Result<(), SettingsError> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            copy_missing_entries(&source_path, &destination_path)?;
        } else if file_type.is_file() && !destination_path.exists() {
            fs::copy(source_path, destination_path)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    pub window: WindowSettings,
    pub library_roots: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            width: 1_200.0,
            height: 800.0,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            path: paths.settings_file(),
        }
    }

    pub fn load(&self) -> Result<UserSettings, SettingsError> {
        match File::open(&self.path) {
            Ok(file) => Ok(serde_json::from_reader(BufReader::new(file))?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(UserSettings::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self, settings: &UserSettings) -> Result<(), SettingsError> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| SettingsError::MissingParent(self.path.clone()))?;
        fs::create_dir_all(parent)?;

        let mut temporary = NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(BufWriter::new(temporary.as_file_mut()), settings)?;
        temporary.as_file_mut().sync_all()?;
        temporary
            .persist(&self.path)
            .map_err(|error| SettingsError::Io(error.error))?;

        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("portable application directories are unavailable")]
    ProjectDirectoriesUnavailable,
    #[error("settings path has no parent: {0}")]
    MissingParent(PathBuf),
    #[error("could not read or write settings: {0}")]
    Io(#[from] io::Error),
    #[error("settings JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_merges_without_overwriting_current_data() {
        let temp = tempfile::tempdir().unwrap();
        let legacy = temp.path().join("Amberglass");
        let current = temp.path().join("Goghle");
        fs::create_dir_all(&legacy).unwrap();
        fs::create_dir_all(&current).unwrap();
        fs::write(legacy.join("settings.json"), "legacy").unwrap();
        fs::write(legacy.join("catalog.sqlite3"), "catalog").unwrap();
        fs::write(current.join("settings.json"), "current").unwrap();

        migrate_legacy_directory(&legacy, &current).unwrap();

        assert_eq!(
            fs::read_to_string(current.join("settings.json")).unwrap(),
            "current"
        );
        assert_eq!(
            fs::read_to_string(current.join("catalog.sqlite3")).unwrap(),
            "catalog"
        );
        assert!(legacy.exists(), "a merged legacy directory is retained");
    }
}
