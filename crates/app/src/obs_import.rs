//! Adds OBS widgets the user got from someone else: loose `.html` files, or
//! a `.zip` with a widget and the pictures it needs. OBS widgets share one
//! folder, so nothing that is already there is ever replaced.

use std::path::{Path, PathBuf};

use music_core::now_playing::{
    AGENT_GUIDE_FILE, ALBUM_FILE, ARTIST_FILE, COVER_FILE, JSON_FILE, LINE_FILE, SOUND_FILE,
    TITLE_FILE, WIDGETS,
};

use crate::overlay_files::{
    ImportError, MAX_DEPTH, copy_files, files_below, free_name, has_extension, unzip,
};

/// Imports `source` into the OBS folder; returns the names of its widgets.
pub fn import(source: &Path, folder: &Path) -> Result<Vec<String>, ImportError> {
    if has_extension(source, "html") {
        let (Some(from), Some(name)) = (source.parent(), source.file_name()) else {
            return Err(ImportError::Nothing);
        };
        return add(from, vec![PathBuf::from(name)], folder);
    }
    if !has_extension(source, "zip") {
        return Err(ImportError::Nothing);
    }
    let unpacked = unzip(source)?;
    let root = widget_folder(unpacked.path()).ok_or(ImportError::Nothing)?;
    let files = files_below(&root)?;
    add(&root, files, folder)
}

/// Copies `files` of `from`. Widgets whose name is in use get another one;
/// pictures cannot, since the widget asks for them by name.
fn add(from: &Path, files: Vec<PathBuf>, folder: &Path) -> Result<Vec<String>, ImportError> {
    let (widgets, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| is_widget(file));
    let mut extras = Vec::new();
    for file in others.into_iter().filter(|file| !is_players(file)) {
        let there = folder.join(&file);
        if !there.exists() {
            extras.push(file);
        } else if std::fs::read(&there)? != std::fs::read(from.join(&file))? {
            return Err(ImportError::Taken(file.display().to_string()));
        }
    }
    std::fs::create_dir_all(folder)?;
    copy_files(from, &extras, folder)?;
    let mut names = Vec::new();
    for widget in widgets {
        let stem = widget
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = free_name(&stem, |stem| {
            let name = format!("{stem}.html");
            is_bundled(&name) || folder.join(&name).exists()
        });
        let name = format!("{stem}.html");
        std::fs::copy(from.join(&widget), folder.join(&name))?;
        names.push(name);
    }
    Ok(names)
}

/// The first folder, going down, with a widget right in it.
fn widget_folder(root: &Path) -> Option<PathBuf> {
    let mut level = vec![root.to_path_buf()];
    for _ in 0..=MAX_DEPTH {
        let mut below = Vec::new();
        for folder in &level {
            for entry in std::fs::read_dir(folder).ok()?.flatten() {
                match entry.file_type() {
                    Ok(kind) if kind.is_file() && has_extension(&entry.path(), "html") => {
                        return Some(folder.clone());
                    }
                    Ok(kind) if kind.is_dir() => below.push(entry.path()),
                    _ => {}
                }
            }
        }
        below.sort();
        level = below;
    }
    None
}

/// Only pages at the top are widgets; deeper ones belong to them.
fn is_widget(file: &Path) -> bool {
    has_extension(file, "html") && file.components().count() == 1
}

pub fn is_bundled(name: &str) -> bool {
    WIDGETS
        .iter()
        .any(|(bundled, _)| bundled.eq_ignore_ascii_case(name))
}

/// Files the player writes itself: a shared copy of them is only a leftover.
fn is_players(file: &Path) -> bool {
    [
        AGENT_GUIDE_FILE,
        ALBUM_FILE,
        ARTIST_FILE,
        COVER_FILE,
        JSON_FILE,
        LINE_FILE,
        SOUND_FILE,
        TITLE_FILE,
    ]
    .iter()
    .any(|name| file.as_os_str().eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_widgets_without_replacing_anything() {
        let base = std::env::temp_dir().join(format!("savepoint-obs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (from, folder) = (base.join("from"), base.join("obs"));
        std::fs::create_dir_all(from.join("img")).expect("dir");
        for (name, text) in [
            ("neon.html", "neon"),
            ("widget.html", "mine"),
            ("img/a.png", "a"),
            ("cover.png", "old cover"),
        ] {
            std::fs::write(from.join(name), text).expect("write");
        }
        let all = || files_below(&from).expect("files");
        // The bundled name is kept for the bundled widget.
        let names = add(&from, all(), &folder).expect("first");
        assert_eq!(names, ["neon.html", "widget 2.html"]);
        assert!(folder.join("img/a.png").is_file());
        assert!(!folder.join("cover.png").exists());
        // Same pictures: fine. Different ones: nothing is touched.
        let names = add(&from, all(), &folder).expect("again");
        assert_eq!(names, ["neon 2.html", "widget 3.html"]);
        std::fs::write(folder.join("img/a.png"), "b").expect("write");
        assert!(matches!(
            add(&from, all(), &folder),
            Err(ImportError::Taken(_))
        ));
        assert!(!folder.join("neon 3.html").exists());

        assert_eq!(widget_folder(&base), Some(from.clone()));
        assert!(matches!(
            import(&from.join("cover.png"), &folder),
            Err(ImportError::Nothing)
        ));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The whole way with a real `.zip`, made by the same Windows tool.
    #[cfg(windows)]
    #[test]
    fn opens_zips() {
        let base = std::env::temp_dir().join(format!("savepoint-obs-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("in/My widget")).expect("dir");
        std::fs::write(base.join("in/My widget/ñandú.html"), "x").expect("write");
        std::fs::write(base.join("in/My widget/a.png"), "a").expect("write");
        let tar = Path::new(&std::env::var_os("SystemRoot").expect("root"))
            .join("System32")
            .join("tar.exe");
        let made = std::process::Command::new(tar)
            .args(["-a", "-cf"])
            .arg(base.join("w.zip"))
            .arg("-C")
            .arg(base.join("in"))
            .arg("My widget")
            .status()
            .expect("tar");
        assert!(made.success());
        let names = import(&base.join("w.zip"), &base.join("obs")).expect("import");
        assert_eq!(names, ["ñandú.html"]);
        assert!(base.join("obs/a.png").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }
}
