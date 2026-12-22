//! Language of the interface. Texts written in `.slint` files are
//! translated by Slint from `lang/<code>/LC_MESSAGES/music-app.po`; texts
//! built in Rust (status lines, counts, dialog titles) go through [`tr`] and
//! [`trf`], which look them up in the table below.

use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};

use music_core::config::Language as Choice;

/// A language the interface is available in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    English,
    Spanish,
}

impl Lang {
    /// Folder name of the language's bundled Slint translation ("" is the
    /// English source text).
    fn slint_code(self) -> &'static str {
        match self {
            Lang::English => "",
            Lang::Spanish => "es",
        }
    }

    fn from_code(code: u8) -> Self {
        if code == 1 {
            Lang::Spanish
        } else {
            Lang::English
        }
    }

    fn code(self) -> u8 {
        match self {
            Lang::English => 0,
            Lang::Spanish => 1,
        }
    }
}

/// Read from worker threads too (cover loading formats album names).
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// The language in use.
pub fn current() -> Lang {
    Lang::from_code(CURRENT.load(Ordering::Relaxed))
}

/// Resolves the user's choice ("automatic" follows Windows) and switches
/// both Slint and the Rust texts to it. Call after the window exists.
pub fn apply(choice: Choice) {
    let lang = resolve(choice, sys_locale::get_locale().as_deref());
    CURRENT.store(lang.code(), Ordering::Relaxed);
    if let Err(e) = slint::select_bundled_translation(lang.slint_code()) {
        log::warn!("cannot switch the interface language: {e}");
    }
}

fn resolve(choice: Choice, system_locale: Option<&str>) -> Lang {
    match choice {
        Choice::English => Lang::English,
        Choice::Spanish => Lang::Spanish,
        Choice::Automatic => {
            let spanish =
                system_locale.is_some_and(|locale| locale.to_ascii_lowercase().starts_with("es"));
            if spanish {
                Lang::Spanish
            } else {
                Lang::English
            }
        }
    }
}

/// `text` in the current language (the English text itself when there is
/// no translation).
pub fn tr(text: &'static str) -> &'static str {
    match current() {
        Lang::English => text,
        Lang::Spanish => spanish(text).unwrap_or(text),
    }
}

/// [`tr`] of a template, with each `{}` replaced by the next argument.
pub fn trf(template: &'static str, args: &[&dyn Display]) -> String {
    fill(tr(template), args)
}

fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut args = args.iter();
    let mut parts = template.split("{}").peekable();
    while let Some(part) = parts.next() {
        out.push_str(part);
        if parts.peek().is_some()
            && let Some(arg) = args.next()
        {
            out.push_str(&arg.to_string());
        }
    }
    out
}

fn spanish(text: &str) -> Option<&'static str> {
    Some(match text {
        // Counts and fallbacks
        "song" => "canción",
        "songs" => "canciones",
        "album" => "álbum",
        "albums" => "álbumes",
        "Unknown album" => "Álbum desconocido",
        "No album" => "Sin álbum",
        "Move to an album" => "Mover a un álbum",
        "Change artist" => "Cambiar artista",
        "Moved to {}" => "Movida a {}",
        "Credited to {}" => "Ahora de {}",
        "Unknown artist" => "Artista desconocido",

        // Library
        "Played last" => "Lo último que sonó",
        "Artist" => "Artista",
        "Playlist" => "Playlist",
        "Choose a cover" => "Elige una portada",
        "Rename song" => "Renombrar canción",
        "New playlist" => "Nueva playlist",
        "Added to queue" => "Añadida a la cola",
        "Added to {}" => "Añadida a {}",
        "Playlist {} created" => "Playlist {} creada",
        "Rename album" => "Renombrar álbum",
        "Rename playlist" => "Renombrar playlist",
        "Could not save the new name in {}: {}" => "No se pudo guardar el nombre nuevo en {}: {}",
        "Images" => "Imágenes",
        "Add music" => "Añadir música",
        "Audio" => "Audio",
        "Looking for music…" => "Buscando música…",
        "Reading tags {} / {}" => "Leyendo etiquetas {} / {}",
        "Scan cancelled" => "Escaneo cancelado",
        "{} in your library" => "{} en tu biblioteca",
        "Scan failed: {}" => "Falló el escaneo: {}",
        "Library scan failed: {}" => "Falló el escaneo de la biblioteca: {}",
        "That image can't be used as a cover: {}" => "Esa imagen no se puede usar como portada: {}",

        // Import
        "That does not look like a link. Copy the playlist address from YouTube." => {
            "Eso no parece un enlace. Copia la dirección de la playlist desde YouTube."
        }
        "No folder to save imported music. Choose one first." => {
            "No hay carpeta para guardar la música importada. Elige una primero."
        }
        "Cannot create {}: {}" => "No se puede crear {}: {}",
        "Reading the playlist…" => "Leyendo la playlist…",
        "Cannot start the import: {}" => "No se puede iniciar la importación: {}",
        "Cancelling…" => "Cancelando…",
        "Link" => "Enlace",
        "{}: {} to download, {} already here" => "{}: {} por descargar, {} ya están aquí",
        "Downloading {} of {}: {}" => "Descargando {} de {}: {}",
        "Blocked video, looking for another copy: {}" => "Video bloqueado, buscando otra copia: {}",
        "Updating yt-dlp…" => "Actualizando yt-dlp…",
        "Installing Deno… this can take a minute" => "Instalando Deno… puede tardar un minuto",
        "Could not repair: {}" => "No se pudo reparar: {}",
        "Repaired. Press Download to try again." => {
            "Reparado. Presiona Descargar para intentarlo de nuevo."
        }
        "Download failed" => "Falló la descarga",
        "Nothing to import." => "Nada que importar.",
        "An import is already running." => "Ya hay una importación en curso.",
        "from another copy on YouTube Music" => "de otra copia en YouTube Music",
        "From another copy on YouTube Music" => "De otra copia en YouTube Music",
        "from a YouTube upload" => "de una subida a YouTube",
        "From a YouTube upload" => "De una subida a YouTube",
        "Skipped: imported before" => "Omitida: importada antes",
        "Skipped: repeated in this playlist" => "Omitida: repetida en esta playlist",
        "Skipped: already in your library as \"{}\"" => {
            "Omitida: ya está en tu biblioteca como \"{}\""
        }
        "Skipped: already in your library as \"{}\" by {}" => {
            "Omitida: ya está en tu biblioteca como \"{}\" de {}"
        }
        "Skipped: video deleted or private" => "Omitida: video borrado o privado",
        "Could not import: {}" => "No se pudo importar: {}",
        "{} saved, {} skipped, {} failed" => "{} guardadas, {} omitidas, {} fallidas",
        " ({} from another copy)" => " ({} de otra copia)",
        ". YouTube hides {} deleted or private videos" => {
            ". YouTube oculta {} videos borrados o privados"
        }
        ". Playlist \"{}\" has {}" => ". La playlist \"{}\" tiene {}",
        "Cancelled. {}." => "Cancelado. {}.",

        // OBS overlay
        "Cannot write to {}: {}" => "No se puede escribir en {}: {}",
        "Folder for OBS files" => "Carpeta para los archivos de OBS",
        "Song title" => "Título de la canción",
        "The picture needs Edge, Chrome or Brave, and none is installed." => {
            "Para la foto hace falta Edge, Chrome o Brave, y no hay ninguno instalado."
        }
        "This style drew nothing." => "Este estilo no dibujó nada.",
        "Could not take the picture: {}" => "No se pudo sacar la foto: {}",
        "Widgets restored." => "Widgets restaurados.",
        "Done. {}." => "Listo. {}.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_follows_the_system_language() {
        assert_eq!(resolve(Choice::Automatic, Some("es-CL")), Lang::Spanish);
        assert_eq!(resolve(Choice::Automatic, Some("ES")), Lang::Spanish);
        assert_eq!(resolve(Choice::Automatic, Some("en-US")), Lang::English);
        assert_eq!(resolve(Choice::Automatic, None), Lang::English);
        assert_eq!(resolve(Choice::English, Some("es-ES")), Lang::English);
        assert_eq!(resolve(Choice::Spanish, Some("en-US")), Lang::Spanish);
    }

    // The language is process-wide, so these tests use the table directly
    // instead of switching it under other tests.
    #[test]
    fn templates_fill_their_placeholders() {
        let spanish_template = spanish("Downloading {} of {}: {}").expect("translated");
        assert_eq!(
            fill(spanish_template, &[&2, &5, &"Song"]),
            "Descargando 2 de 5: Song"
        );
        assert_eq!(
            fill("{} in your library", &[&"3 songs"]),
            "3 songs in your library"
        );
        assert_eq!(spanish("Not in the table"), None);
    }
}
