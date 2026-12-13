//! Compiles the Slint UI into Rust code and, on Windows, embeds the app
//! icon and version information into the executable.

fn main() {
    // Only the built-in elements and our own components are used, so the
    // widget style barely matters; the dark variant keeps native popups dark.
    // Translations live in lang/<code>/LC_MESSAGES/music-app.po and are
    // compiled into the program (switched at runtime by i18n.rs).
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations("lang")
        // One translation per text, wherever it appears (no per-component
        // context), so the .po file stays a plain list.
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    println!("cargo:rerun-if-changed=lang");
    if let Err(error) = slint_build::compile_with_config("ui/app.slint", config) {
        // Build scripts report failures by exiting non-zero.
        eprintln!("failed to compile Slint UI: {error}");
        std::process::exit(1);
    }

    #[cfg(windows)]
    embed_windows_resources();
}

/// Icon for Explorer/taskbar and the file properties shown by Windows.
#[cfg(windows)]
fn embed_windows_resources() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/app-icon.ico")
        .set("ProductName", "Save Point")
        .set("FileDescription", "Save Point")
        .set("InternalName", "savepoint");
    if let Err(error) = resource.compile() {
        // Not fatal: the app works without an embedded icon.
        println!("cargo:warning=cannot embed Windows resources: {error}");
    }
}
