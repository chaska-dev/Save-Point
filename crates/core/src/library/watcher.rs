//! Watches music folders and reports (debounced) changes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use notify_debouncer_full::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};

use super::LibraryError;
use crate::model::is_supported_audio;

/// Quiet period before a burst of file events is reported (copying an
/// album produces many events; one rescan is enough).
const DEBOUNCE: Duration = Duration::from_secs(2);

/// Keeps the folder watch alive; dropping it stops watching.
pub struct LibraryWatcher {
    _debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
}

impl LibraryWatcher {
    /// Watches `folders` recursively. `on_change` runs on a background
    /// thread whenever audio files or folders changed.
    pub fn start<F>(folders: &[PathBuf], on_change: F) -> Result<Self, LibraryError>
    where
        F: Fn() + Send + 'static,
    {
        let mut debouncer =
            new_debouncer(
                DEBOUNCE,
                None,
                move |result: DebounceEventResult| match result {
                    Ok(events) => {
                        if events
                            .iter()
                            .flat_map(|event| event.paths.iter())
                            .any(|path| is_relevant(path))
                        {
                            on_change();
                        }
                    }
                    Err(errors) => {
                        for error in errors {
                            log::warn!("folder watch error: {error}");
                        }
                    }
                },
            )
            .map_err(|e| LibraryError::Watch(e.to_string()))?;

        for folder in folders {
            if let Err(e) = debouncer.watch(folder, RecursiveMode::Recursive) {
                log::warn!("cannot watch {}: {e}", folder.display());
            }
        }
        Ok(Self {
            _debouncer: debouncer,
        })
    }
}

/// Audio files, or paths without an extension (likely folders, which may
/// have been moved or deleted with their contents).
fn is_relevant(path: &Path) -> bool {
    is_supported_audio(path) || path.extension().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relevance_filter() {
        assert!(is_relevant(Path::new("C:/m/a.flac")));
        assert!(is_relevant(Path::new("C:/m/New Album")));
        assert!(!is_relevant(Path::new("C:/m/cover.jpg")));
        assert!(!is_relevant(Path::new("C:/m/notes.txt")));
    }
}
