//! Adds skins the user got from someone else: a `.zip`, a folder, or a
//! loose `overlay.slint` / `overlay.html`.

use std::path::{Path, PathBuf};

use super::skins::{HTML_FILE, LIB_DIR, SKIN_FILE};
use crate::overlay_files::{
    ImportError, MAX_DEPTH, copy_files, files_below, free_name, has_extension, unzip,
};

/// Imports every skin found in `source` into the overlays folder `dir`.
/// Returns their names there; a skin that is already there is not replaced.
pub fn import(source: &Path, dir: &Path) -> Result<Vec<String>, ImportError> {
    if source.is_dir() {
        return import_folder(source, &file_name(source), dir);
    }
    if has_extension(source, "zip") {
        let unpacked = unzip(source)?;
        return import_folder(unpacked.path(), &file_stem(source), dir);
    }
    import_file(source, dir).map(|name| vec![name])
}

/// A single file: only it is copied, not what happens to be around it.
fn import_file(source: &Path, dir: &Path) -> Result<String, ImportError> {
    let is_page = has_extension(source, "html");
    if !is_page && !has_extension(source, "slint") {
        return Err(ImportError::Nothing);
    }
    let stem = file_stem(source);
    // `overlay` says nothing: the folder it comes from does.
    let name = if stem.eq_ignore_ascii_case("overlay") {
        source.parent().map(file_name).unwrap_or(stem)
    } else {
        stem
    };
    if is_page {
        // A page needs no folder.
        let name = new_page_name(&name, dir);
        std::fs::copy(source, dir.join(&name))?;
        return Ok(name);
    }
    let name = new_name(&name, dir);
    let folder = dir.join(&name);
    std::fs::create_dir_all(&folder)?;
    std::fs::copy(source, folder.join(SKIN_FILE))?;
    Ok(name)
}

fn import_folder(root: &Path, root_name: &str, dir: &Path) -> Result<Vec<String>, ImportError> {
    let mut found = Vec::new();
    find_skins(root, root_name, 0, &mut found);
    if found.is_empty() {
        return import_pages(root, root_name, dir);
    }
    // All are read before any is written.
    let skins = found
        .into_iter()
        .map(|(folder, name)| Ok((files_below(&folder)?, folder, name)))
        .collect::<Result<Vec<_>, ImportError>>()?;
    let mut names = Vec::new();
    for (files, folder, name) in skins {
        let name = new_name(&name, dir);
        copy_files(&folder, &files, &dir.join(&name))?;
        names.push(name);
    }
    Ok(names)
}

/// Pages with names of their own. A single one comes with what is around it,
/// which it may use; several are a skin each.
fn import_pages(root: &Path, root_name: &str, dir: &Path) -> Result<Vec<String>, ImportError> {
    let mut pages = files_below(root)?;
    pages.retain(|file| has_extension(file, "html"));
    let [page] = pages.as_slice() else {
        if pages.is_empty() {
            return Err(ImportError::Nothing);
        }
        return pages
            .iter()
            .map(|page| import_file(&root.join(page), dir))
            .collect();
    };
    let page = root.join(page);
    let folder = page.parent().unwrap_or(root);
    let files = files_below(folder)?;
    if files.len() == 1 {
        return import_file(&page, dir).map(|name| vec![name]);
    }
    let name = if folder == root {
        root_name.to_owned()
    } else {
        file_name(folder)
    };
    let name = new_name(&name, dir);
    let target = dir.join(&name);
    copy_files(folder, &files, &target)?;
    std::fs::rename(target.join(file_name(&page)), target.join(HTML_FILE))?;
    Ok(vec![name])
}

/// Folders at or below `folder` that hold a skin.
fn find_skins(folder: &Path, name: &str, depth: usize, found: &mut Vec<(PathBuf, String)>) {
    if folder.join(SKIN_FILE).is_file() || folder.join(HTML_FILE).is_file() {
        found.push((folder.to_path_buf(), name.to_owned()));
        return;
    }
    if depth == MAX_DEPTH {
        return;
    }
    let mut below: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    below.sort();
    for path in below {
        find_skins(&path, &file_name(&path), depth + 1, found);
    }
}

/// A folder name the list shows (no `.` or `_` in front) and nobody uses.
fn new_name(name: &str, dir: &Path) -> String {
    free_name(listed(name), |name| {
        name.eq_ignore_ascii_case(LIB_DIR) || dir.join(name).exists()
    })
}

/// The same for a loose page: the file's name with its extension.
fn new_page_name(name: &str, dir: &Path) -> String {
    let name = free_name(listed(name), |name| {
        dir.join(format!("{name}.html")).exists()
    });
    format!("{name}.html")
}

fn listed(name: &str) -> &str {
    let name = name.trim_start_matches(['.', '_']).trim();
    if name.is_empty() { "skin" } else { name }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, text).expect("write");
    }

    #[test]
    fn imports_files_and_folders_without_replacing() {
        let base = std::env::temp_dir().join(format!("savepoint-importing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (from, dir) = (base.join("from"), base.join("overlays"));
        std::fs::create_dir_all(&dir).expect("dir");
        write(&from.join("neon/overlay.slint"), "one");
        write(&from.join("neon/leaf.png"), "leaf");
        write(&from.join("pack/space/overlay.html"), "two");
        write(&from.join("lib/overlay.slint"), "three");
        write(&from.join("notes/readme.txt"), "nothing");

        let neon = import(&from.join("neon"), &dir).expect("folder");
        assert_eq!(neon, ["neon"]);
        assert!(dir.join("neon/leaf.png").is_file());
        // The same again gets its own name; only the loose file is copied.
        let again = import(&from.join("neon/overlay.slint"), &dir).expect("file");
        assert_eq!(again, ["neon 2"]);
        assert!(!dir.join("neon 2/leaf.png").exists());
        // Several at once, from any depth.
        let all = import(&from, &dir).expect("pack");
        assert_eq!(all, ["lib 2", "neon 3", "space"]);
        // A page needs no folder and keeps its name.
        write(&from.join("My page.HTML"), "page");
        assert_eq!(
            import(&from.join("My page.HTML"), &dir).expect("page"),
            ["My page.html"]
        );
        assert!(dir.join("My page.html").is_file());
        let space = import(&from.join("pack/space/overlay.html"), &dir).expect("page");
        assert_eq!(space, ["space.html"]);
        // In a folder: alone, with its pictures, or several together.
        write(&from.join("single/one.html"), "page");
        assert_eq!(
            import(&from.join("single"), &dir).expect("single"),
            ["one.html"]
        );
        write(&from.join("site/index.html"), "page");
        write(&from.join("site/img/a.png"), "a");
        assert_eq!(import(&from.join("site"), &dir).expect("site"), ["site"]);
        assert!(dir.join("site/overlay.html").is_file());
        assert!(dir.join("site/img/a.png").is_file());
        write(&from.join("many/one.html"), "page");
        write(&from.join("many/two.html"), "page");
        assert_eq!(
            import(&from.join("many"), &dir).expect("many"),
            ["one 2.html", "two.html"]
        );

        for nothing in ["notes", "notes/readme.txt"] {
            assert!(matches!(
                import(&from.join(nothing), &dir),
                Err(ImportError::Nothing)
            ));
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
