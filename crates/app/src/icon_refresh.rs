//! Makes Windows show the app's current icon after an update.
//!
//! Explorer keeps its own copy of every icon and does not notice that an
//! update replaced the program, so shortcuts could go on showing an old
//! logo. The first start of each version asks it to read the icons again.

use std::path::Path;

/// File in the cache folder with the version that last asked for it.
const MARKER_FILE: &str = "icon-version";

/// Asks for a refresh when this version has not done so yet.
pub fn after_update(cache_dir: &Path) {
    let version = env!("CARGO_PKG_VERSION");
    if !is_due(cache_dir, version) {
        return;
    }
    refresh();
    if let Err(e) = std::fs::write(cache_dir.join(MARKER_FILE), version) {
        log::warn!("cannot note the icon refresh: {e}");
    }
}

fn is_due(cache_dir: &Path, version: &str) -> bool {
    std::fs::read_to_string(cache_dir.join(MARKER_FILE)).map_or(true, |seen| seen.trim() != version)
}

#[cfg(windows)]
fn refresh() {
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    log::info!("asking Windows to refresh its icons");
    // SAFETY: this event takes no items, so both pointers are null.
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

#[cfg(not(windows))]
fn refresh() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refresh_is_due_once_per_version() {
        let dir = std::env::temp_dir().join(format!("savepoint-icon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        assert!(is_due(&dir, "1.0.0"));
        std::fs::write(dir.join(MARKER_FILE), "1.0.0").expect("write");
        assert!(!is_due(&dir, "1.0.0"));
        assert!(is_due(&dir, "1.0.1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
