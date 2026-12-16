//! The overlays folder: one sub-folder per skin, each with an
//! `overlay.slint` that exports `component Overlay`. Skins read the song
//! from the `NowPlaying` global in `savepoint.slint`, which the player keeps
//! in step with itself. Skins are compiled at run time by the Slint
//! interpreter, wrapped in a frameless, transparent, always-on-top window.

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use slint_interpreter::{Compiler, ComponentDefinition, DiagnosticLevel};

/// The API every skin imports. Rewritten at each start.
pub const API_FILE: &str = "savepoint.slint";
/// The file a skin folder must hold.
pub const SKIN_FILE: &str = "overlay.slint";
/// Rules for people and AI agents writing skins. Rewritten at each start.
const GUIDE_FILE: &str = "AGENTS.md";
/// Name of the window component the wrapper exports.
pub const WINDOW_COMPONENT: &str = "OverlayWindow";
/// Name of the global the player fills.
pub const GLOBAL: &str = "NowPlaying";
/// Virtual folder that serves the bundled skins from the program itself,
/// used when the chosen skin cannot be loaded.
const BUILTIN_DIR: &str = "__builtin__";
/// Virtual file name of the wrapper window (never written to disk).
const WRAPPER_FILE: &str = "__overlay_window.slint";

const API: &str = include_str!("skins/savepoint.slint");
const GUIDE: &str = include_str!("skins/AGENTS.md");

/// Skins shipped with the app: folder name and source.
pub const BUNDLED: &[(&str, &str)] = &[
    ("save-point", include_str!("skins/save-point.slint")),
    ("minimal", include_str!("skins/minimal.slint")),
];

/// Writes the API file and the guide, plus every bundled skin whose folder
/// is missing (deleting a bundled skin's folder restores it next start).
pub fn install(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    write_if_changed(&dir.join(API_FILE), API)?;
    write_if_changed(&dir.join(GUIDE_FILE), GUIDE)?;
    for (name, source) in BUNDLED {
        let folder = dir.join(name);
        let file = folder.join(SKIN_FILE);
        if !file.exists() {
            std::fs::create_dir_all(&folder)?;
            std::fs::write(&file, source)?;
        } else if let Ok(current) = std::fs::read_to_string(&file)
            && is_outdated_copy(&current, source)
        {
            std::fs::write(&file, source)?;
        }
    }
    Ok(())
}

/// Lines older bundled skins had and the current ones dropped. 0.6.0 and
/// earlier animated the progress bar, which kept the overlay redrawing.
const DROPPED_LINES: &[&str] = &["animate width { duration: 250ms; }"];

/// `current` is an untouched copy of an older version of `source`: the
/// same text once the dropped lines are taken out. Copies the user edited
/// are never replaced.
fn is_outdated_copy(current: &str, source: &str) -> bool {
    if current == source {
        return false;
    }
    let kept: Vec<&str> = current
        .lines()
        .filter(|line| !DROPPED_LINES.contains(&line.trim()))
        .collect();
    kept.len() < current.lines().count() && kept.into_iter().eq(source.lines())
}

fn write_if_changed(path: &Path, text: &str) -> io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    std::fs::write(path, text)
}

/// Skin folders found in `dir`, sorted, bundled ones first.
pub fn list(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join(SKIN_FILE).is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with(['.', '_']))
        .collect();
    found.sort_by_key(|name| name.to_lowercase());
    let mut skins: Vec<String> = BUNDLED
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .filter(|name| found.contains(name))
        .collect();
    let rest: Vec<String> = found
        .into_iter()
        .filter(|name| !skins.contains(name))
        .collect();
    skins.extend(rest);
    skins
}

/// Compiles the skin in `dir/<name>`. The error lists what is wrong with
/// it, one problem per line.
pub fn compile(dir: &Path, name: &str) -> Result<ComponentDefinition, String> {
    build(dir.to_path_buf(), name)
}

/// Compiles a bundled skin from the copy inside the program, whatever the
/// overlays folder holds.
pub fn compile_builtin(dir: &Path, name: &str) -> Result<ComponentDefinition, String> {
    build(dir.join(BUILTIN_DIR), name)
}

fn build(root: PathBuf, name: &str) -> Result<ComponentDefinition, String> {
    let mut compiler = Compiler::default();
    compiler.set_file_loader(|path: &Path| {
        let text = serve(path).map(|text| Ok(text.to_owned()));
        Box::pin(async move { text }) as Pin<Box<dyn Future<Output = Option<io::Result<String>>>>>
    });
    // The wrapper sits next to the skin folders, so it and the skin import
    // the very same `savepoint.slint` (one global, not two).
    let source = wrapper_source(name);
    let result = block_on(compiler.build_from_source(source, root.join(WRAPPER_FILE)));
    let errors: Vec<String> = result
        .diagnostics()
        .filter(|d| d.level() == DiagnosticLevel::Error)
        .map(|d| {
            let file = d
                .source_file()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (line, _) = d.line_column();
            format!("{file}:{line}: {}", d.message())
        })
        .collect();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    result
        .component(WINDOW_COMPONENT)
        .ok_or_else(|| format!("{name}/{SKIN_FILE}: no component named Overlay"))
}

/// Files served from the program instead of the disk: the API (always the
/// app's own version, even if the file on disk was edited) and the bundled
/// skins under the virtual folder.
fn serve(path: &Path) -> Option<&'static str> {
    let file = path.file_name()?.to_str()?;
    if file == API_FILE {
        return Some(API);
    }
    let in_builtin = path
        .components()
        .any(|part| part.as_os_str() == BUILTIN_DIR);
    if in_builtin && file == SKIN_FILE {
        let skin = path.parent()?.file_name()?.to_str()?;
        return BUNDLED
            .iter()
            .find(|(name, _)| *name == skin)
            .map(|(_, source)| *source);
    }
    None
}

/// The window every skin is shown in: no frame, see-through, above other
/// windows, sized by the skin. Dragging it moves the overlay.
fn wrapper_source(skin: &str) -> String {
    format!(
        r#"import {{ NowPlaying }} from "{API_FILE}";
import {{ Overlay }} from "{skin}/{SKIN_FILE}";
export {{ NowPlaying }}

export component {WINDOW_COMPONENT} inherits Window {{
    in property <float> skin-opacity: 1;
    in property <bool> movable: true;
    callback drag();
    // The skin's own size, before any scaling: the overlay's Size setting
    // multiplies it.
    out property <length> natural-width: skin-layout.preferred-width;
    out property <length> natural-height: skin-layout.preferred-height;

    title: "Save Point overlay";
    no-frame: true;
    always-on-top: true;
    background: transparent;

    skin-layout := HorizontalLayout {{
        Overlay {{ opacity: root.skin-opacity; }}
    }}
    TouchArea {{
        enabled: root.movable;
        mouse-cursor: root.movable ? MouseCursor.move : MouseCursor.default;
        pointer-event(event) => {{
            if event.kind == PointerEventKind.down && event.button == PointerEventButton.left {{
                root.drag();
            }}
        }}
    }}
}}
"#
    )
}

/// Runs a future that never waits: the compiler's files come from the
/// disk or from memory, both ready at once.
fn block_on<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::yield_now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("savepoint-skins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn only_untouched_old_copies_are_upgraded() {
        let source = "a\n  b\nc\n";
        let old = "a\n  b\n    animate width { duration: 250ms; }\nc\n";
        assert!(is_outdated_copy(old, source));
        assert!(!is_outdated_copy(source, source));
        // Edited by the user: kept as it is.
        let edited = "a\n  b changed\n    animate width { duration: 250ms; }\nc\n";
        assert!(!is_outdated_copy(edited, source));
        assert!(!is_outdated_copy("a\n  b\nc\nmore\n", source));
    }

    #[test]
    fn bundled_skins_compile() {
        let dir = temp_dir("bundled");
        install(&dir).expect("install");
        for (name, _) in BUNDLED {
            if let Err(e) = compile(&dir, name) {
                panic!("{name}: {e}");
            }
            compile_builtin(&dir, name).expect("builtin");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_skin_folders_bundled_first() {
        let dir = temp_dir("list");
        install(&dir).expect("install");
        for extra in ["aurora", "_hidden", "Bubbles"] {
            std::fs::create_dir_all(dir.join(extra)).expect("dir");
            std::fs::write(dir.join(extra).join(SKIN_FILE), "").expect("write");
        }
        std::fs::create_dir_all(dir.join("empty")).expect("dir");
        assert_eq!(list(&dir), ["save-point", "minimal", "aurora", "Bubbles"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_skin_reports_its_errors_and_keeps_user_edits() {
        let dir = temp_dir("broken");
        install(&dir).expect("install");
        let broken = dir.join("broken");
        std::fs::create_dir_all(&broken).expect("dir");
        std::fs::write(
            broken.join(SKIN_FILE),
            "export component Overlay inherits Rectangle { width: oops; }",
        )
        .expect("write");
        let error = compile(&dir, "broken").err().expect("must fail");
        assert!(error.contains("overlay.slint:1:"), "{error}");
        let missing = compile(&dir, "nothing-here").err().expect("must fail");
        assert!(!missing.is_empty());

        let mine = dir.join("save-point").join(SKIN_FILE);
        std::fs::write(&mine, "edited").expect("write");
        install(&dir).expect("install again");
        assert_eq!(std::fs::read_to_string(&mine).expect("read"), "edited");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
