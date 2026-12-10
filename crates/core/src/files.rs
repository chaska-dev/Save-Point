//! Turning user-provided paths (files and folders) into playable files.

use std::path::{Path, PathBuf};

use crate::model::is_supported_audio;

/// Maximum folder depth followed when expanding folders (guards against
/// pathological trees and symlink loops).
const MAX_DEPTH: usize = 32;

/// Expands files and folders into a list of supported audio files.
///
/// Files are kept in the given order; each folder is walked recursively and
/// its files are sorted by path. Unreadable entries are skipped silently.
pub fn collect_audio_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut found = Vec::new();
            walk(path, 0, &mut found);
            found.sort();
            out.extend(found);
        } else if is_supported_audio(path) && path.is_file() {
            out.push(path.clone());
        }
    }
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            walk(&path, depth + 1, out);
        } else if file_type.is_file() && is_supported_audio(&path) {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_folders_and_filters_extensions() {
        let root = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("collect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("b")).expect("dirs");
        for name in ["b/2.flac", "a.mp3", "notes.txt", "b/1.MP3"] {
            std::fs::write(root.join(name), b"x").expect("write");
        }
        let files = collect_audio_files(std::slice::from_ref(&root));
        let names: Vec<String> = files
            .iter()
            .map(|p| {
                p.strip_prefix(&root)
                    .expect("prefix")
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(names, ["a.mp3", "b/1.MP3", "b/2.flac"]);
    }

    #[test]
    fn missing_paths_are_ignored() {
        let files = collect_audio_files(&[PathBuf::from("Z:/nope/missing.mp3")]);
        assert!(files.is_empty());
    }
}
