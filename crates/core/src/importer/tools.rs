//! Finds the external programs the importer drives (yt-dlp, ffmpeg).
//! Nothing is downloaded or installed here; see `repair` for the one
//! user-started exception.

use std::path::{Path, PathBuf};

/// Program name of the downloader.
pub const YTDLP: &str = "yt-dlp";

/// Program name of the audio/thumbnail post-processor.
pub const FFMPEG: &str = "ffmpeg";

/// JavaScript runtime recent yt-dlp versions need for YouTube. Optional:
/// handed to yt-dlp when present.
pub const DENO: &str = "deno";

/// Command the user can run to install yt-dlp on Windows.
pub const YTDLP_INSTALL_HINT: &str = "winget install yt-dlp.yt-dlp";

/// Locates `name`: an explicitly configured path first, then the folder of
/// the running executable (portable setups), then `PATH`, then the folders
/// winget installs portable apps into. The last step finds a tool installed
/// while the app was already running (its `PATH` is not refreshed).
pub fn find_tool(name: &str, configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured.filter(|p| !p.as_os_str().is_empty()) {
        return path.is_file().then(|| path.to_path_buf());
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    if cfg!(windows)
        && let Some(local) = dirs::data_local_dir()
    {
        let winget = local.join("Microsoft").join("WinGet");
        dirs.push(winget.join("Links"));
        dirs.extend(package_dirs(&winget.join("Packages")));
    }
    find_in_dirs(name, &dirs)
}

/// Candidate executable folders inside a winget packages folder: each
/// package root, its `bin`, and `<version folder>/bin` (the ffmpeg layout).
fn package_dirs(packages: &Path) -> Vec<PathBuf> {
    let subdirs = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_dir())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut dirs = Vec::new();
    for package in subdirs(packages) {
        dirs.push(package.join("bin"));
        for nested in subdirs(&package) {
            dirs.push(nested.join("bin"));
        }
        dirs.push(package);
    }
    dirs
}

/// First `name` (with the platform's executable suffix) found in `dirs`.
pub fn find_in_dirs(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let file_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    dirs.iter()
        .map(|dir| dir.join(&file_name))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_found_in_listed_dirs() {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join(format!("fake-tool{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&file, b"").expect("write");

        let missing = dir.join("missing");
        assert_eq!(
            find_in_dirs("fake-tool", &[missing.clone(), dir.clone()]),
            Some(file.clone())
        );
        assert_eq!(find_in_dirs("other-tool", std::slice::from_ref(&dir)), None);
        assert_eq!(find_tool("anything", Some(&file)), Some(file));
        assert_eq!(find_tool("anything", Some(&missing)), None);
    }

    #[test]
    fn winget_layouts_are_searched() {
        let packages = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("winget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&packages);
        let flat = packages.join("yt-dlp.yt-dlp_source");
        let nested = packages
            .join("Gyan.FFmpeg_source")
            .join("ffmpeg-8.1-full_build");
        std::fs::create_dir_all(&flat).expect("dir");
        std::fs::create_dir_all(nested.join("bin")).expect("dir");
        let dirs = package_dirs(&packages);
        assert!(dirs.contains(&flat));
        assert!(dirs.contains(&nested.join("bin")));
    }
}
