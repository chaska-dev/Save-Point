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
    /// Brazilian Portuguese.
    Portuguese,
}

impl Lang {
    /// Folder name of the language's bundled Slint translation ("" is the
    /// English source text).
    fn slint_code(self) -> &'static str {
        match self {
            Lang::English => "",
            Lang::Spanish => "es",
            Lang::Portuguese => "pt-BR",
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Lang::Spanish,
            2 => Lang::Portuguese,
            _ => Lang::English,
        }
    }

    fn code(self) -> u8 {
        match self {
            Lang::English => 0,
            Lang::Spanish => 1,
            Lang::Portuguese => 2,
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
        Choice::Portuguese => Lang::Portuguese,
        Choice::Automatic => {
            let locale = system_locale.unwrap_or_default().to_ascii_lowercase();
            // Any variant of a language gets the one the app has.
            match locale.split(['-', '_']).next() {
                Some("es") => Lang::Spanish,
                Some("pt") => Lang::Portuguese,
                _ => Lang::English,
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
        Lang::Portuguese => portuguese(text).unwrap_or(text),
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
        // Importing and deleting overlays
        "Import skins" => "Importar skins",
        "Skins" => "Skins",
        "Imported: {}" => "Importado: {}",
        "Imported. Turn on HTML and 3D skins to use it." => {
            "Importado. Activa Skins HTML y 3D para usarlo."
        }
        "{} is in the Recycle Bin." => "{} está en la Papelera.",
        "Could not delete {}: {}" => "No se pudo eliminar {}: {}",
        "No overlay found in there." => "No hay ningún overlay ahí.",
        "That is too large to be an overlay." => "Eso es demasiado grande para ser un overlay.",
        "Another overlay already uses a different file named {}." => {
            "Otro overlay ya usa un archivo distinto llamado {}."
        }
        "Could not import it: {}" => "No se pudo importar: {}",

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
        "Import OBS overlays" => "Importar overlays de OBS",
        "OBS overlays" => "Overlays de OBS",
        "Song title" => "Título de la canción",
        "The picture needs Edge, Chrome or Brave, and none is installed." => {
            "Para la foto hace falta Edge, Chrome o Brave, y no hay ninguno instalado."
        }
        "This style drew nothing." => "Este estilo no dibujó nada.",
        "Could not take the picture: {}" => "No se pudo sacar la foto: {}",
        "Widgets restored." => "Widgets restaurados.",
        "Cannot open port {}: {}" => "No se puede abrir el puerto {}: {}",
        "Done. {}." => "Listo. {}.",
        _ => return None,
    })
}

/// Brazilian Portuguese.
fn portuguese(text: &str) -> Option<&'static str> {
    Some(match text {
        // Importing and deleting overlays
        "Import skins" => "Importar skins",
        "Skins" => "Skins",
        "Imported: {}" => "Importado: {}",
        "Imported. Turn on HTML and 3D skins to use it." => {
            "Importado. Ative Skins HTML e 3D para usar."
        }
        "{} is in the Recycle Bin." => "{} está na Lixeira.",
        "Could not delete {}: {}" => "Não foi possível excluir {}: {}",
        "No overlay found in there." => "Nenhum overlay encontrado ali.",
        "That is too large to be an overlay." => "Isso é grande demais para ser um overlay.",
        "Another overlay already uses a different file named {}." => {
            "Outro overlay já usa um arquivo diferente chamado {}."
        }
        "Could not import it: {}" => "Não foi possível importar: {}",

        // Counts and fallbacks
        "song" => "música",
        "songs" => "músicas",
        "album" => "álbum",
        "albums" => "álbuns",
        "Unknown album" => "Álbum desconhecido",
        "No album" => "Sem álbum",
        "Move to an album" => "Mover para um álbum",
        "Change artist" => "Mudar artista",
        "Moved to {}" => "Movida para {}",
        "Credited to {}" => "Agora de {}",
        "Unknown artist" => "Artista desconhecido",

        // Library
        "Played last" => "Última que tocou",
        "Artist" => "Artista",
        "Playlist" => "Playlist",
        "Choose a cover" => "Escolha uma capa",
        "Rename song" => "Renomear música",
        "New playlist" => "Nova playlist",
        "Added to queue" => "Adicionada à fila",
        "Added to {}" => "Adicionada a {}",
        "Playlist {} created" => "Playlist {} criada",
        "Rename album" => "Renomear álbum",
        "Rename playlist" => "Renomear playlist",
        "Could not save the new name in {}: {}" => "Não foi possível salvar o novo nome em {}: {}",
        "Images" => "Imagens",
        "Add music" => "Adicionar música",
        "Audio" => "Áudio",
        "Looking for music…" => "Procurando músicas…",
        "Reading tags {} / {}" => "Lendo tags {} / {}",
        "Scan cancelled" => "Escaneamento cancelado",
        "{} in your library" => "{} na sua biblioteca",
        "Scan failed: {}" => "O escaneamento falhou: {}",
        "Library scan failed: {}" => "O escaneamento da biblioteca falhou: {}",
        "That image can't be used as a cover: {}" => "Essa imagem não pode ser usada como capa: {}",

        // Import
        "That does not look like a link. Copy the playlist address from YouTube." => {
            "Isso não parece um link. Copie o endereço da playlist no YouTube."
        }
        "No folder to save imported music. Choose one first." => {
            "Não há pasta para salvar as músicas importadas. Escolha uma primeiro."
        }
        "Cannot create {}: {}" => "Não é possível criar {}: {}",
        "Reading the playlist…" => "Lendo a playlist…",
        "Cannot start the import: {}" => "Não é possível iniciar a importação: {}",
        "Cancelling…" => "Cancelando…",
        "Link" => "Link",
        "{}: {} to download, {} already here" => "{}: {} para baixar, {} já estão aqui",
        "Downloading {} of {}: {}" => "Baixando {} de {}: {}",
        "Blocked video, looking for another copy: {}" => {
            "Vídeo bloqueado, procurando outra cópia: {}"
        }
        "Updating yt-dlp…" => "Atualizando o yt-dlp…",
        "Installing Deno… this can take a minute" => "Instalando o Deno… pode levar um minuto",
        "Could not repair: {}" => "Não foi possível reparar: {}",
        "Repaired. Press Download to try again." => {
            "Reparado. Clique em Baixar para tentar de novo."
        }
        "Download failed" => "O download falhou",
        "Nothing to import." => "Nada para importar.",
        "An import is already running." => "Já há uma importação em andamento.",
        "from another copy on YouTube Music" => "de outra cópia no YouTube Music",
        "From another copy on YouTube Music" => "De outra cópia no YouTube Music",
        "from a YouTube upload" => "de um envio ao YouTube",
        "From a YouTube upload" => "De um envio ao YouTube",
        "Skipped: imported before" => "Pulada: já importada antes",
        "Skipped: repeated in this playlist" => "Pulada: repetida nesta playlist",
        "Skipped: already in your library as \"{}\"" => {
            "Pulada: já está na sua biblioteca como \"{}\""
        }
        "Skipped: already in your library as \"{}\" by {}" => {
            "Pulada: já está na sua biblioteca como \"{}\" de {}"
        }
        "Skipped: video deleted or private" => "Pulada: vídeo excluído ou privado",
        "Could not import: {}" => "Não foi possível importar: {}",
        "{} saved, {} skipped, {} failed" => "{} salvas, {} puladas, {} com falha",
        " ({} from another copy)" => " ({} de outra cópia)",
        ". YouTube hides {} deleted or private videos" => {
            ". O YouTube oculta {} vídeos excluídos ou privados"
        }
        ". Playlist \"{}\" has {}" => ". A playlist \"{}\" tem {}",
        "Cancelled. {}." => "Cancelado. {}.",

        // OBS overlay
        "Cannot write to {}: {}" => "Não é possível gravar em {}: {}",
        "Folder for OBS files" => "Pasta para os arquivos do OBS",
        "Import OBS overlays" => "Importar overlays do OBS",
        "OBS overlays" => "Overlays do OBS",
        "Song title" => "Título da música",
        "The picture needs Edge, Chrome or Brave, and none is installed." => {
            "A foto precisa do Edge, Chrome ou Brave, e nenhum está instalado."
        }
        "This style drew nothing." => "Este estilo não desenhou nada.",
        "Could not take the picture: {}" => "Não foi possível tirar a foto: {}",
        "Widgets restored." => "Widgets restaurados.",
        "Cannot open port {}: {}" => "Não é possível abrir a porta {}: {}",
        "Done. {}." => "Pronto. {}.",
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
        assert_eq!(resolve(Choice::Automatic, Some("pt-BR")), Lang::Portuguese);
        assert_eq!(resolve(Choice::Portuguese, Some("en-US")), Lang::Portuguese);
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
