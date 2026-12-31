//! Helpers shared by the tests.

use std::path::PathBuf;

/// Creates a fresh, empty directory under the system temp folder. `name`
/// must differ between tests, which run at the same time.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("music-core-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
