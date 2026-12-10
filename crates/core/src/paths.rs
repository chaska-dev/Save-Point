//! Standard per-user locations for config, data and cache files.

use std::path::{Path, PathBuf};

use crate::error::{CoreError, Result};

/// Folder name used under the platform config/data/cache directories.
pub const APP_DIR_NAME: &str = "MusicPlayer";

/// Environment variable that relocates all app files (portable mode).
pub const HOME_ENV_VAR: &str = "MUSIC_PLAYER_HOME";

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
    /// When the `MUSIC_PLAYER_HOME` environment variable is set, everything
    /// lives below that folder instead (portable mode, testing).
    pub fn resolve() -> Result<Self> {
        if let Some(home) = std::env::var_os(HOME_ENV_VAR).filter(|v| !v.is_empty()) {
            let home = PathBuf::from(home);
            return Ok(Self::under(&home, &home, &home));
        }
        let config_dir = dirs::config_dir().ok_or(CoreError::MissingDirectory("config"))?;
        let data_dir = dirs::data_local_dir().ok_or(CoreError::MissingDirectory("data"))?;
        let cache_dir = dirs::cache_dir().ok_or(CoreError::MissingDirectory("cache"))?;
        Ok(Self::under(&config_dir, &data_dir, &cache_dir))
    }

    /// Builds the layout below explicit base directories (useful in tests).
    pub fn under(config_base: &Path, data_base: &Path, cache_base: &Path) -> Self {
        Self {
            config_file: config_base.join(APP_DIR_NAME).join(CONFIG_FILE_NAME),
            data_dir: data_base.join(APP_DIR_NAME),
            cache_dir: cache_base.join(APP_DIR_NAME).join("cache"),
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
}
