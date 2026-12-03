//! Compiles the Slint UI into Rust code at build time.

fn main() {
    // Only the built-in elements and our own components are used, so the
    // widget style barely matters; the dark variant keeps native popups dark.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    if let Err(error) = slint_build::compile_with_config("ui/app.slint", config) {
        // Build scripts report failures by exiting non-zero.
        eprintln!("failed to compile Slint UI: {error}");
        std::process::exit(1);
    }
}
