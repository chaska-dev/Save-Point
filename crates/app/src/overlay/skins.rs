//! The overlays folder: one sub-folder per skin, each with an
//! `overlay.slint` that exports `component Overlay`. Skins read the song
//! from the `NowPlaying` global in `savepoint.slint`, which the player keeps
//! in step with itself. Skins are compiled at run time by the Slint
//! interpreter, wrapped in a frameless, transparent, always-on-top window.
//!
//! A folder with an `overlay.html` instead is an HTML skin (`html.rs`), and
//! so is a loose `.html` file, whose name with the extension is the skin's.
//! Its window is an empty one of the size the page declares.

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use slint_interpreter::{Compiler, ComponentDefinition, DiagnosticLevel};

/// A text file stored compressed in the program (packed by `build.rs`), and
/// unpacked only when an HTML skin asks for it.
#[derive(Clone, Copy)]
pub struct Packed(&'static [u8]);

impl Packed {
    pub fn unpack(self) -> Vec<u8> {
        miniz_oxide::inflate::decompress_to_vec(self.0).unwrap_or_else(|e| {
            log::error!("cannot unpack an embedded file: {e}");
            Vec::new()
        })
    }
}

macro_rules! packed {
    ($name:literal) => {
        Packed(include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".z")))
    };
}

/// The API every skin imports. Rewritten at each start.
pub const API_FILE: &str = "savepoint.slint";
/// The file a skin folder must hold.
pub const SKIN_FILE: &str = "overlay.slint";
/// The file of an HTML skin folder, and the picture Settings shows for it.
pub const HTML_FILE: &str = "overlay.html";
const PICTURE_FILE: &str = "preview.png";
/// The API HTML skins load, and the folder of libraries next to it.
pub const HTML_API_FILE: &str = "savepoint.js";
pub const HTML_API: &str = include_str!("skins/html/savepoint.js");
pub const LIB_DIR: &str = "lib";
pub const LIB_FILES: &[(&str, Packed)] = &[
    ("three.js", packed!("three.js")),
    ("three.LICENSE", packed!("three.LICENSE")),
];
/// Largest side an HTML skin may declare, in logical pixels.
const MAX_HTML_SIDE: u32 = 2000;
/// For pages that do not declare a size.
const DEFAULT_HTML_SIZE: (u32, u32) = (480, 270);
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

/// HTML skins shipped with the app: folder name, page and picture.
const BUNDLED_HTML: &[(&str, Packed, &[u8])] = &[
    (
        "vinyl-3d",
        packed!("vinyl-3d-overlay.html"),
        include_bytes!("skins/html/vinyl-3d/preview.png"),
    ),
    (
        "cassette-3d",
        packed!("cassette-3d-overlay.html"),
        include_bytes!("skins/html/cassette-3d/preview.png"),
    ),
    (
        "floppy-3d",
        packed!("floppy-3d-overlay.html"),
        include_bytes!("skins/html/floppy-3d/preview.png"),
    ),
];

/// Writes what HTML skins need, and every bundled one whose folder is
/// missing. Only done once the user turns HTML skins on.
pub fn install_html(dir: &Path) -> io::Result<()> {
    let lib = dir.join(LIB_DIR);
    std::fs::create_dir_all(&lib)?;
    write_if_changed(&dir.join(HTML_API_FILE), HTML_API.as_bytes())?;
    for (name, text) in LIB_FILES {
        write_if_changed(&lib.join(name), &text.unpack())?;
    }
    for (name, page, picture) in BUNDLED_HTML {
        let folder = dir.join(name);
        if !folder.join(HTML_FILE).exists() {
            std::fs::create_dir_all(&folder)?;
            std::fs::write(folder.join(PICTURE_FILE), picture)?;
            std::fs::write(folder.join(HTML_FILE), page.unpack())?;
        }
    }
    Ok(())
}

/// It comes with the app, which writes it again when it is missing.
pub fn is_bundled(name: &str) -> bool {
    let mut names = BUNDLED
        .iter()
        .map(|(name, _)| *name)
        .chain(BUNDLED_HTML.iter().map(|(name, ..)| *name));
    names.any(|bundled| bundled.eq_ignore_ascii_case(name))
}

/// The skin is a single page, not a folder.
pub fn is_loose(dir: &Path, name: &str) -> bool {
    let path = dir.join(name);
    crate::overlay_files::has_extension(&path, "html") && path.is_file()
}

/// The page of an HTML skin.
pub fn page_file(dir: &Path, name: &str) -> PathBuf {
    if is_loose(dir, name) {
        dir.join(name)
    } else {
        dir.join(name).join(HTML_FILE)
    }
}

/// The skin is a page. A folder with both files is a Slint skin.
pub fn is_html(dir: &Path, name: &str) -> bool {
    if is_loose(dir, name) {
        return true;
    }
    let folder = dir.join(name);
    !folder.join(SKIN_FILE).is_file() && folder.join(HTML_FILE).is_file()
}

/// Writes the API file and the guide, plus every bundled skin whose folder
/// is missing (deleting a bundled skin's folder restores it next start).
pub fn install(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    write_if_changed(&dir.join(API_FILE), API.as_bytes())?;
    write_if_changed(&dir.join(GUIDE_FILE), GUIDE.as_bytes())?;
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

fn write_if_changed(path: &Path, text: &[u8]) -> io::Result<()> {
    if std::fs::read(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    std::fs::write(path, text)
}

/// A skin's name as one part of an address or a file name.
pub fn encode(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// Where the picture taken of a page is kept in `pictures`. The name changes
/// when the page does, so an old picture is never shown for a new page.
/// `None` when the skin brings its own picture or is not a page.
pub fn taken_picture(dir: &Path, pictures: &Path, name: &str) -> Option<PathBuf> {
    if !is_html(dir, name) || dir.join(name).join(PICTURE_FILE).is_file() {
        return None;
    }
    let page = std::fs::metadata(page_file(dir, name)).ok()?;
    let changed = page
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(pictures.join(format!(
        "{}@{}-{}.png",
        encode(name),
        changed.as_millis(),
        page.len()
    )))
}

/// Removes every picture taken of a skin.
pub fn forget_pictures(pictures: &Path, name: &str) {
    let prefix = format!("{}@", encode(name));
    for entry in std::fs::read_dir(pictures).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix)
            && let Err(e) = std::fs::remove_file(entry.path())
        {
            log::debug!("cannot remove an old skin picture: {e}");
        }
    }
}

/// Skins found in `dir`, sorted, bundled ones first. HTML skins are
/// left out unless `html` is on.
pub fn list(dir: &Path, html: bool) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| dir.join(name).join(SKIN_FILE).is_file() || (html && is_html(dir, name)))
        .filter(|name| !name.starts_with(['.', '_']))
        .collect();
    found.sort_by_key(|name| name.to_lowercase());
    let mut skins: Vec<String> = BUNDLED
        .iter()
        .map(|(name, _)| *name)
        .chain(BUNDLED_HTML.iter().map(|(name, ..)| *name))
        .map(str::to_owned)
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
    if is_html(dir, name) {
        let (width, height) = html_size(dir, name)?;
        return build(dir.to_path_buf(), name, &empty_skin(width, height, ""));
    }
    build(dir.to_path_buf(), name, &skin_import(name))
}

/// Like `compile`, for the picture in Settings: an HTML skin shows its
/// `preview.png`, else the picture taken the last time it was on the
/// desktop, else its name.
pub fn compile_picture(
    dir: &Path,
    pictures: &Path,
    name: &str,
) -> Result<ComponentDefinition, String> {
    if !is_html(dir, name) {
        return compile(dir, name);
    }
    let (width, height) = html_size(dir, name)?;
    let taken = taken_picture(dir, pictures, name);
    let picture = match &taken {
        None => Some(format!("{name}/{PICTURE_FILE}")),
        Some(file) => file
            .is_file()
            .then(|| file.to_string_lossy().replace('\\', "/")),
    };
    let content = if let Some(picture) = picture {
        format!(
            r#"Image {{ width: 100%; height: 100%; source: @image-url("{picture}"); image-fit: contain; }}"#
        )
    } else {
        format!(
            r##"Rectangle {{ background: #101820; border-radius: 12px;
                Text {{ text: "{name}"; color: white; font-size: 18px; overflow: elide; width: 90%; horizontal-alignment: center; }} }}"##
        )
    };
    build(
        dir.to_path_buf(),
        name,
        &empty_skin(width, height, &content),
    )
}

/// The size a page declares: `<meta name="overlay-size" content="460x200">`,
/// else the one its styles give the page (OBS widgets do that), else the
/// default one.
fn html_size(dir: &Path, name: &str) -> Result<(u32, u32), String> {
    let page = std::fs::read(page_file(dir, name)).map_err(|e| format!("{name}: {e}"))?;
    let page = String::from_utf8_lossy(&page);
    if !page.contains("overlay-size") {
        return Ok(styled_size(&page).unwrap_or(DEFAULT_HTML_SIZE));
    }
    parse_size(&page).ok_or_else(|| {
        format!(
            "{name}: write the size as <meta name=\"overlay-size\" content=\"WIDTHxHEIGHT\"> \
             (at most {MAX_HTML_SIDE}x{MAX_HTML_SIDE})"
        )
    })
}

/// The size in a rule such as `html, body { width: 600px; height: 200px; }`.
fn styled_size(page: &str) -> Option<(u32, u32)> {
    let mut before = "";
    for part in page.split('{') {
        let selector = before.rsplit(['}', '>', '/']).next().unwrap_or_default();
        before = part;
        if !selector
            .split(',')
            .any(|name| matches!(name.trim(), "html" | "body"))
        {
            continue;
        }
        let rule = part.split('}').next().unwrap_or_default();
        let side = |wanted: &str| {
            rule.split(';')
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.trim() == wanted)
                .and_then(|(_, value)| value.trim().strip_suffix("px")?.parse::<f32>().ok())
                .map(|side| side.round() as u32)
                .filter(|side| (1..=MAX_HTML_SIDE).contains(side))
        };
        if let (Some(width), Some(height)) = (side("width"), side("height")) {
            return Some((width, height));
        }
    }
    None
}

fn parse_size(page: &str) -> Option<(u32, u32)> {
    let tag = page
        .split('<')
        .find(|tag| tag.starts_with("meta") && tag.contains("overlay-size"))?;
    let tag = tag.split('>').next()?;
    let value = tag
        .split("content=")
        .nth(1)?
        .trim_start_matches(['"', '\'']);
    let value = value.split(['"', '\'', ' ', '/']).next()?;
    let (width, height) = value.split_once(['x', 'X'])?;
    let side = |text: &str| {
        text.parse::<u32>()
            .ok()
            .filter(|side| (1..=MAX_HTML_SIDE).contains(side))
    };
    Some((side(width)?, side(height)?))
}

fn skin_import(name: &str) -> String {
    format!(r#"import {{ Overlay }} from "{name}/{SKIN_FILE}";"#)
}

/// A see-through skin of a fixed size with `content` in it.
fn empty_skin(width: u32, height: u32, content: &str) -> String {
    format!(
        "component Overlay inherits Rectangle {{ width: {width}px; height: {height}px; {content} }}"
    )
}

/// Compiles a bundled skin from the copy inside the program, whatever the
/// overlays folder holds.
pub fn compile_builtin(dir: &Path, name: &str) -> Result<ComponentDefinition, String> {
    build(dir.join(BUILTIN_DIR), name, &skin_import(name))
}

fn build(root: PathBuf, name: &str, overlay: &str) -> Result<ComponentDefinition, String> {
    let mut compiler = Compiler::default();
    compiler.set_file_loader(|path: &Path| {
        let text = serve(path).map(|text| Ok(text.to_owned()));
        Box::pin(async move { text }) as Pin<Box<dyn Future<Output = Option<io::Result<String>>>>>
    });
    // The wrapper sits next to the skin folders, so it and the skin import
    // the very same `savepoint.slint` (one global, not two).
    let source = wrapper_source(overlay);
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
fn wrapper_source(overlay: &str) -> String {
    format!(
        r#"import {{ NowPlaying }} from "{API_FILE}";
{overlay}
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
    fn html_skins_declare_their_size() {
        let page =
            r#"<head><meta charset="utf-8"><meta name="overlay-size" content="460x200"></head>"#;
        assert_eq!(parse_size(page), Some((460, 200)));
        assert_eq!(
            parse_size("<meta name='overlay-size' content='40x30' />"),
            Some((40, 30))
        );
        for bad in ["", "460", "0x20", "99999x20", "-4x20", "axb"] {
            let page = format!(r#"<meta name="overlay-size" content="{bad}">"#);
            assert_eq!(parse_size(&page), None, "{bad}");
        }
        assert_eq!(parse_size("<p>overlay-size</p>"), None);
    }

    #[test]
    fn the_styles_of_an_obs_widget_give_its_size() {
        let page = "<style>/* a */ .box { width: 5px; height: 5px } \
            html, body { margin: 0; width: 980px; height: 450px; } body { padding: 4px }";
        assert_eq!(styled_size(page), Some((980, 450)));
        assert_eq!(
            styled_size("<style>body{height:9px;width:8px}"),
            Some((8, 9))
        );
        for none in [
            "",
            "body { width: 100%; height: 100% }",
            "body { max-width: 9px; height: 9px }",
            ".body { width: 9px; height: 9px }",
        ] {
            assert_eq!(styled_size(none), None, "{none}");
        }
    }

    #[test]
    fn packed_files_match_their_sources() {
        let html = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/skins/html");
        for (name, text) in LIB_FILES {
            assert_eq!(text.unpack(), std::fs::read(html.join(name)).expect("read"));
        }
        for (name, page, _) in BUNDLED_HTML {
            let source = html.join(name).join(HTML_FILE);
            assert_eq!(page.unpack(), std::fs::read(source).expect("read"));
        }
    }

    #[test]
    fn bundled_html_skins_compile() {
        let dir = temp_dir("html");
        install(&dir).expect("install");
        install_html(&dir).expect("install html");
        for (name, ..) in BUNDLED_HTML {
            assert!(is_html(&dir, name));
            compile(&dir, name).expect("window");
            compile_picture(&dir, &dir, name).expect("picture");
            std::fs::remove_file(dir.join(name).join(PICTURE_FILE)).expect("remove");
            compile_picture(&dir, &dir, name).expect("name instead of the picture");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_loose_page_is_a_skin() {
        let dir = temp_dir("loose");
        let pictures = dir.join("taken");
        std::fs::create_dir_all(&pictures).expect("dir");
        let name = "Mi skin ñ.html";
        std::fs::write(dir.join(name), "<p>hi</p>").expect("write");
        assert_eq!(list(&dir, true), [name]);
        assert!(list(&dir, false).is_empty());
        assert_eq!(html_size(&dir, name), Ok(DEFAULT_HTML_SIZE));
        compile(&dir, name).expect("window");
        compile_picture(&dir, &pictures, name).expect("its name");

        let taken = taken_picture(&dir, &pictures, name).expect("path");
        std::fs::write(&taken, BUNDLED_HTML[0].2).expect("write");
        compile_picture(&dir, &pictures, name).expect("the picture taken");
        std::fs::write(dir.join(name), "<p>changed</p>").expect("write");
        assert_ne!(taken_picture(&dir, &pictures, name), Some(taken.clone()));
        forget_pictures(&pictures, name);
        assert!(!taken.exists());

        std::fs::write(
            dir.join(name),
            r#"<meta name="overlay-size" content="big">"#,
        )
        .expect("write");
        assert!(html_size(&dir, name).is_err());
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
        assert_eq!(
            list(&dir, true),
            ["save-point", "minimal", "aurora", "Bubbles"]
        );
        install_html(&dir).expect("install html");
        assert_eq!(
            list(&dir, false),
            ["save-point", "minimal", "aurora", "Bubbles"]
        );
        let with_html = list(&dir, true);
        assert_eq!(
            with_html[2..5],
            ["vinyl-3d", "cassette-3d", "floppy-3d"].map(str::to_owned)
        );
        assert_eq!(with_html.len(), 7);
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
