<p align="center">
  <img src="crates/app/assets/app-icon.png" width="128" alt="Logo de Save Point: un cursor dorado apuntando a un disco">
</p>

<h1 align="center">Save Point</h1>

<p align="center">Tu música local, como la sala de música de un juego.</p>

Save Point es un reproductor de música local para Windows, ligero y nativo. Está escrito en
Rust con la interfaz en [Slint]: sin Electron, sin navegador embebido. Abre
casi al instante, ocupa unos 16 MB y usa menos de 60 MB de RAM en reposo,
incluso con bibliotecas de miles de canciones.

Además de tu música, puede importar playlists de YouTube / YouTube Music como
archivos locales, con la mejor calidad de audio, tags limpios y portada.

**Esta es la rama `main-obs`:** el reproductor más un overlay "Now playing"
para OBS que muestra en tu stream la canción que suena (ver
[Overlay para OBS](#overlay-para-obs)).

[Slint]: https://slint.dev

## Instalar

1. Ve a la página de [**Releases**](../../releases/latest) del repositorio.
2. Descarga `SavePoint-<versión>-obs-setup.exe` (con overlay para OBS) o
   `SavePoint-<versión>-setup.exe` (solo el reproductor). Instala solo uno:
   los dos usan la misma instalación y el último reemplaza al otro.
3. Ábrelo y sigue el asistente. Se instala solo para tu usuario, así que no
   pide permisos de administrador.

> **Aviso de Windows SmartScreen.** El instalador no está firmado con un
> certificado de pago, así que la primera vez Windows puede mostrar
> "Windows protegió tu PC". Pulsa **Más información** y luego
> **Ejecutar de todas formas**.

Para actualizar, ejecuta el instalador de una versión más nueva encima. Tu
biblioteca, favoritos, playlists y ajustes se conservan.

Para desinstalar, usa **Configuración > Aplicaciones** de Windows. El
desinstalador te pregunta si quieres borrar también tus datos.

**Requisitos:** Windows 10 u 11 de 64 bits.

## Qué hace

- **Tu biblioteca local.** Elige tus carpetas de música en Ajustes; se
  escanean y se vigilan, así que los archivos nuevos, cambiados o borrados
  aparecen solos.
- **Formatos:** MP3, FLAC, OGG Vorbis, Opus, WAV, AAC / M4A y ALAC.
- **Secciones:** Inicio, Canciones, Álbumes, Artistas, Favoritos, Playlists,
  Cola, Importar y Ajustes, con páginas de álbum, artista y playlist y una
  búsqueda instantánea.
- **Vista "Reproduciendo"** ampliada con la portada grande y la cola.
- **Orden propio:** arrastra canciones para ordenar la lista a tu gusto.
- **Playlists con portada personalizada.**
- **Teclas multimedia** y el panel de medios de Windows (reproducir, pausar,
  siguiente, anterior).
- **Apariencia:** cuatro esquemas de color (Predeterminado, Claro, Oscuro y
  Negro), color de acento y color de controles elegidos por ti (de una
  paleta o con un código `#rrggbb`), y una barra de título propia con los
  colores del tema.
- La sesión (cola, canción, posición y volumen) se guarda y se restaura al
  volver a abrir.

### Atajos de teclado

| Tecla | Acción |
| --- | --- |
| `Espacio` | Reproducir / pausar |
| `Ctrl` + `→` | Siguiente canción |
| `Ctrl` + `←` | Canción anterior |
| `Esc` | Cerrar la vista ampliada o la página abierta |
| Doble clic en la barra de título | Maximizar / restaurar |

## Overlay para OBS

Mientras está activado (lo está por defecto, en **Ajustes > Stream (OBS)**),
la app escribe la canción actual en la carpeta `obs` junto a `savepoint.exe`:

| Archivo | Para qué |
| --- | --- |
| `widget.html` | Overlay estilo "Music Room", con los colores de la app. |
| `widget-glass.html`, `widget-vinyl.html`, `widget-pixel.html` | Tres estilos más: vidrio, vinilo y pixel. |
| `nowplaying.txt`, `title.txt`, `artist.txt`, `album.txt` | Texto plano para fuentes de Texto de OBS. |
| `cover.png` | Portada de la canción. |
| `nowplaying.json` | Los datos que leen los overlays. |
| `AGENTS.md` | Guía para diseñar tu propio overlay. |

Para ponerlo en OBS:

1. En Ajustes de la app, pulsa **Copy path** en la sección Stream (OBS).
2. En OBS, añade una fuente **Navegador** (Browser), marca
   **Archivo local** y pega la ruta. Para otro estilo, cambia el nombre del
   archivo por `widget-glass.html`, `widget-vinyl.html` o `widget-pixel.html`.
3. Tamaño de la fuente: **600 x 200**.

La barra de progreso avanza sola y se corrige tras saltar en la canción. Puedes
ocultar el overlay mientras está en pausa y cambiar el formato del texto
(por ejemplo `{title} — {artist}`). **Restore widgets** vuelve a poner los
estilos incluidos y borra los cambios hechos en ellos; un archivo con otro
nombre, como `widget-mio.html`, nunca se toca.

No hace falta servidor ni puerto: OBS lee archivos locales y la app solo los
escribe cuando cambia la canción, el estado o la posición.

## Importar playlists de YouTube (opcional)

La sección **Importar** convierte una playlist de YouTube o YouTube Music en
canciones locales: guarda el mejor audio disponible sin volver a
codificarlo, limpia los títulos y tags, añade una portada cuadrada, mantiene
el orden original y salta las canciones que ya tienes.

Para esto la app usa dos programas externos gratuitos, que no vienen
incluidos. Instálalos una vez desde una terminal (PowerShell):

```powershell
winget install yt-dlp.yt-dlp
```

```powershell
winget install Gyan.FFmpeg
```

La app los encuentra sola. Si los tienes en una carpeta poco común, indica
su ruta en `config.toml` (`ytdlp_path` y `ffmpeg_path`, sección `[import]`).
Solo se ejecutan mientras importas. La app no reproduce
nada en streaming: todo lo que suena son archivos en tu PC.

Usa la importación solo con contenido que tengas derecho a descargar.

## Dónde guarda tus datos

| Qué | Dónde |
| --- | --- |
| Ajustes (`config.toml`) | `%APPDATA%\SavePoint` |
| Biblioteca, favoritos, playlists, sesión y registro | `%LOCALAPPDATA%\SavePoint` |
| Canciones importadas | `Música\Imports` (se puede cambiar en la sección Importar) |

Si usaste una versión anterior llamada "Music Player", la app mueve sola tus
datos de las carpetas `MusicPlayer` a las nuevas la primera vez que abre.

La app nunca modifica tus archivos de música, salvo para limpiar los tags de
las canciones que ella misma importó.

## Compilar desde el código

Necesitas [Rust](https://rustup.rs) 1.96 o más nuevo.

```powershell
git clone https://github.com/chaska-dev/music.git
```

```powershell
cd music
```

```powershell
cargo run --release -p music-app
```

Para generar el instalador hace falta [cargo-packager] y luego el script de
release, que deja el instalador en `dist\`:

```powershell
cargo install cargo-packager --locked
```

```powershell
.\scripts\release.ps1
```

Con `-Version 0.2.0` el script sube antes la versión del proyecto. En esta
rama el instalador incluye la carpeta `obs` con los overlays.

[cargo-packager]: https://github.com/crabnebula-dev/cargo-packager

### Estructura

| Carpeta | Contenido |
| --- | --- |
| `crates/core` | Lógica sin interfaz: audio, biblioteca (SQLite), cola, importador, ajustes. |
| `crates/app` | La app: interfaz Slint (`ui/`), puentes con el núcleo (`src/`), icono e instalador. |
| `crates/app/ui/theme.slint` | Todos los colores, tamaños y tiempos de la interfaz. |
| `scripts` | Script de release y de medición de tamaño y memoria. |

Las pruebas se ejecutan con `cargo test --workspace`.

## Ramas

- `main`: el reproductor.
- `main-obs` (esta): el reproductor más el overlay "Now playing" para OBS.

## Créditos

Logo dibujado por código en `crates/core/examples/make_icon.rs`.
Interfaz hecha con [Slint](https://slint.dev), bajo su licencia libre de
regalías (por eso Ajustes muestra el distintivo "Made with Slint").
Decodificación de audio con [Symphonia](https://github.com/pdeljanov/Symphonia).

## Licencia

[MIT](LICENSE): puedes usar, copiar, modificar y distribuir el código
libremente, manteniendo el aviso de copyright.
