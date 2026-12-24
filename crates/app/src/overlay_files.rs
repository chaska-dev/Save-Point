//! Importing and removing overlays (desktop skins and OBS widgets): opens
//! shared `.zip` files, copies folders within limits, and sends what the
//! user deletes to the Recycle Bin.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::i18n::{tr, trf};

/// Most an imported overlay may hold. Far above any real one: it stops a
/// whole Downloads folder from being copied by mistake.
const MAX_FILES: usize = 500;
const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// How deep inside a folder or a `.zip` overlays are looked for.
pub const MAX_DEPTH: usize = 3;

#[derive(Debug)]
pub enum ImportError {
    /// No overlay in what was picked.
    Nothing,
    TooLarge,
    /// A different file with this name is already there. Only OBS widgets,
    /// which share a folder, can run into this.
    #[allow(dead_code)]
    Taken(String),
    Failed(String),
}

impl ImportError {
    /// For Settings, in the user's language.
    pub fn text(&self) -> String {
        match self {
            Self::Nothing => tr("No overlay found in there.").into(),
            Self::TooLarge => tr("That is too large to be an overlay.").into(),
            Self::Taken(name) => trf(
                "Another overlay already uses a different file named {}.",
                &[name],
            ),
            Self::Failed(reason) => trf("Could not import it: {}", &[reason]),
        }
    }
}

impl From<std::io::Error> for ImportError {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

/// A folder of our own in the temporary folder, removed when dropped.
pub struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("savepoint-import-{}-{number}", std::process::id()));
        // Fails if it exists: never someone else's folder.
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            log::debug!("cannot remove {}: {e}", self.0.display());
        }
    }
}

/// Unpacks a `.zip` with the `tar` that comes with Windows 10 and later,
/// which refuses entries that would land outside the target folder.
pub fn unzip(zip: &Path) -> Result<Scratch, ImportError> {
    let scratch = Scratch::new()?;
    let mut command = std::process::Command::new(tar_program());
    command.arg("-xf").arg(zip).arg("-C").arg(scratch.path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output()?;
    if output.status.success() {
        return Ok(scratch);
    }
    let reason = String::from_utf8_lossy(&output.stderr);
    let reason = reason.lines().next().unwrap_or("invalid .zip").to_owned();
    Err(ImportError::Failed(reason))
}

/// The full path, so a `tar` elsewhere in PATH is never picked up.
fn tar_program() -> PathBuf {
    match std::env::var_os("SystemRoot") {
        Some(root) if cfg!(windows) => Path::new(&root).join("System32").join("tar.exe"),
        _ => PathBuf::from("bsdtar"),
    }
}

pub fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Every file below `folder`, as paths relative to it. Links are left out:
/// they could point anywhere.
pub fn files_below(folder: &Path) -> Result<Vec<PathBuf>, ImportError> {
    let mut files = Vec::new();
    let mut bytes = 0;
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        for entry in std::fs::read_dir(folder.join(&relative))? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = relative.join(entry.file_name());
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                bytes += entry.metadata()?.len();
                files.push(path);
            }
            if files.len() + pending.len() > MAX_FILES || bytes > MAX_BYTES {
                return Err(ImportError::TooLarge);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Copies `files` (relative to `from`) into `to`, making its folders.
pub fn copy_files(from: &Path, files: &[PathBuf], to: &Path) -> Result<(), ImportError> {
    for file in files {
        let target = to.join(file);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from.join(file), target)?;
    }
    Ok(())
}

/// `name`, or `name 2`, `name 3`... until `taken` says it is free.
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    let mut number = 2_u32;
    loop {
        let candidate = format!("{name} {number}");
        if !taken(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

/// Sends a file or folder to the Recycle Bin.
#[cfg(windows)]
pub fn recycle(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
    };

    if !path.is_absolute() {
        return Err("not a full path".into());
    }
    // A list of paths: each ends in a zero, and one more ends the list.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: all-zero is a valid value for this plain C struct.
    let mut operation: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    operation.wFunc = FO_DELETE;
    operation.pFrom = from.as_ptr();
    // Windows still asks when the drive has no Recycle Bin.
    operation.fFlags =
        (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING)
            as u16;
    // SAFETY: `from` outlives the call and is ended as it must be.
    let code = unsafe { SHFileOperationW(&mut operation) };
    if code != 0 {
        return Err(format!("Windows error {code}"));
    }
    if operation.fAnyOperationsAborted != 0 {
        return Err("cancelled".into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn recycle(path: &Path) -> Result<(), String> {
    let status = std::process::Command::new("gio")
        .arg("trash")
        .arg(path)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("gio trash failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_never_reused() {
        let used = ["neon", "neon 2"];
        assert_eq!(free_name("aurora", |n| used.contains(&n)), "aurora");
        assert_eq!(free_name("neon", |n| used.contains(&n)), "neon 3");
    }

    #[test]
    fn copies_folders_and_stops_at_the_limit() {
        let from = Scratch::new().expect("from");
        let to = Scratch::new().expect("to");
        std::fs::create_dir_all(from.path().join("img")).expect("dir");
        std::fs::write(from.path().join("img/a.png"), "a").expect("write");
        std::fs::write(from.path().join("overlay.html"), "b").expect("write");
        let files = files_below(from.path()).expect("files");
        assert_eq!(files.len(), 2);
        copy_files(from.path(), &files, to.path()).expect("copy");
        assert!(to.path().join("img/a.png").is_file());
        for number in 0..=MAX_FILES {
            std::fs::write(from.path().join(number.to_string()), "").expect("write");
        }
        assert!(matches!(
            files_below(from.path()),
            Err(ImportError::TooLarge)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn a_broken_zip_is_an_error() {
        let folder = Scratch::new().expect("folder");
        let zip = folder.path().join("bad.zip");
        std::fs::write(&zip, "not a zip").expect("write");
        assert!(matches!(unzip(&zip), Err(ImportError::Failed(_))));
    }
}
