//! Standard per-user locations for config, data and cache files.

use std::path::{Path, PathBuf};

use crate::error::{CoreError, Result};

/// Folder name used under the platform config/data/cache directories.
pub const APP_DIR_NAME: &str = "SavePoint";

/// Folder name used before the app was renamed to Save Point. Found at
/// start-up, it is renamed to [`APP_DIR_NAME`] so nothing is lost.
pub const LEGACY_APP_DIR_NAME: &str = "MusicPlayer";

/// Environment variable that relocates all app files (portable mode).
pub const HOME_ENV_VAR: &str = "SAVE_POINT_HOME";

/// Older name of [`HOME_ENV_VAR`], still honored.
pub const LEGACY_HOME_ENV_VAR: &str = "MUSIC_PLAYER_HOME";

/// File name of the user-editable configuration.
pub const CONFIG_FILE_NAME: &str = "config.toml";

/// Resolved per-user directories of the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// User-editable TOML config file.
    pub config_file: PathBuf,
    /// Library database, session state and logs.
    pub data_dir: PathBuf,
    /// Disposable data such as cover thumbnails.
    pub cache_dir: PathBuf,
}

impl AppPaths {
    /// Resolves the standard directories for the current user.
    ///
    /// On Windows this maps to `%APPDATA%`, `%LOCALAPPDATA%` and
    /// `%LOCALAPPDATA%` respectively; on Linux to the XDG directories.
    /// When the `SAVE_POINT_HOME` (or older `MUSIC_PLAYER_HOME`) environment
    /// variable is set, everything lives below that folder instead (portable
    /// mode, testing). Folders left by the old `MusicPlayer` name are moved
    /// to the new one.
    pub fn resolve() -> Result<Self> {
        let home = [HOME_ENV_VAR, LEGACY_HOME_ENV_VAR]
            .into_iter()
            .find_map(|name| std::env::var_os(name).filter(|v| !v.is_empty()));
        if let Some(home) = home {
            let home = PathBuf::from(home);
            return Ok(Self::under(&home, &home, &home));
        }
        let config_dir = dirs::config_dir().ok_or(CoreError::MissingDirectory("config"))?;
        let data_dir = dirs::data_local_dir().ok_or(CoreError::MissingDirectory("data"))?;
        let cache_dir = dirs::cache_dir().ok_or(CoreError::MissingDirectory("cache"))?;
        Ok(Self::under(&config_dir, &data_dir, &cache_dir))
    }

    /// Builds the layout below explicit base directories, moving a legacy
    /// `MusicPlayer` folder to the new name first.
    pub fn under(config_base: &Path, data_base: &Path, cache_base: &Path) -> Self {
        Self {
            config_file: app_dir(config_base).join(CONFIG_FILE_NAME),
            data_dir: app_dir(data_base),
            cache_dir: app_dir(cache_base).join("cache"),
        }
    }

    /// Creates the data and cache directories if they are missing.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [&self.data_dir, &self.cache_dir] {
            std::fs::create_dir_all(dir).map_err(|e| CoreError::io(dir, e))?;
        }
        Ok(())
    }
}

/// The app's folder below `base`. A folder with the old name is renamed to
/// the new one when the new one does not exist yet; if that rename fails
/// (for example a file is locked), the old folder keeps being used.
fn app_dir(base: &Path) -> PathBuf {
    let current = base.join(APP_DIR_NAME);
    let legacy = base.join(LEGACY_APP_DIR_NAME);
    if current.exists() || !legacy.is_dir() {
        return current;
    }
    match std::fs::rename(&legacy, &current) {
        Ok(()) => {
            log::info!("moved {} to {}", legacy.display(), current.display());
            current
        }
        Err(e) => {
            log::warn!("cannot rename {}: {e}", legacy.display());
            legacy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_nested_under_app_dir() {
        let paths = AppPaths::under(Path::new("cfg"), Path::new("data"), Path::new("cache"));
        assert_eq!(
            paths.config_file,
            Path::new("cfg").join(APP_DIR_NAME).join(CONFIG_FILE_NAME)
        );
        assert_eq!(paths.data_dir, Path::new("data").join(APP_DIR_NAME));
        assert!(
            paths
                .cache_dir
                .starts_with(Path::new("cache").join(APP_DIR_NAME))
        );
    }

    #[test]
    fn legacy_folder_is_moved_to_the_new_name() {
        let base = std::env::temp_dir().join(format!("savepoint-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let legacy = base.join(LEGACY_APP_DIR_NAME);
        std::fs::create_dir_all(&legacy).expect("create legacy dir");
        std::fs::write(legacy.join(CONFIG_FILE_NAME), "x").expect("write");

        let paths = AppPaths::under(&base, &base, &base);

        assert_eq!(
            paths.config_file,
            base.join(APP_DIR_NAME).join(CONFIG_FILE_NAME)
        );
        assert!(paths.config_file.exists());
        assert!(!legacy.exists());
        // A second resolve leaves the moved folder alone.
        assert_eq!(AppPaths::under(&base, &base, &base), paths);
        let _ = std::fs::remove_dir_all(&base);
    }
}
