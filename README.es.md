<p align="center">
  <img src="crates/app/assets/logo.svg" width="128" alt="Logo de Save Point: un disquete delante de un disco de vinilo">
</p>

<h1 align="center">Save Point</h1>

<p align="center">
  <a href="README.md"><img src="docs/buttons/lang-en.svg" height="36" alt="English"></a>
  &nbsp;
  <a href="README.es.md"><img src="docs/buttons/lang-es.svg" height="36" alt="Español"></a>
  &nbsp;
  <a href="README.pt-BR.md"><img src="docs/buttons/lang-pt-br.svg" height="36" alt="Português"></a>
</p>

<p align="center">
  <a href="https://github.com/chaska-dev/Save-Point/releases/latest"><img src="https://img.shields.io/github/v/release/chaska-dev/Save-Point?label=release&color=f2c14e" alt="Última versión"></a>
  <a href="https://github.com/chaska-dev/Save-Point/releases"><img src="https://img.shields.io/github/downloads/chaska-dev/Save-Point/total?color=4a5e9c" alt="Descargas"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows" alt="Windows 10 y 11">
  <img src="https://img.shields.io/badge/size-~26%20MB-2c3b70" alt="Unos 26 MB">
  <img src="https://img.shields.io/badge/RAM-%3C60%20MB%20idle-2c3b70" alt="Menos de 60 MB de RAM en reposo">
  <a href="https://slint.dev"><img src="https://img.shields.io/badge/Rust%20%2B%20Slint-native-dea584?logo=rust" alt="Rust y Slint nativos"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3da639" alt="Licencia MIT"></a>
  <a href="https://discord.gg/Vw9HrA229u"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Únete al Discord"></a>
</p>

<p align="center"><b>Tu música local, como la sala de música de un juego.</b></p>

<p align="center">
  Un reproductor de música ligero y nativo para Windows, con overlays para OBS y tu escritorio.<br>
  Sin Electron y sin navegador dentro: abre casi al instante.
</p>

<p align="center">
  <a href="https://github.com/chaska-dev/Save-Point/releases/latest"><img src="docs/buttons/download.svg" height="56" alt="Descargar para Windows"></a>
  &nbsp;
  <a href="#overlay-para-obs"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/buttons/obs-dark.svg"><img src="docs/buttons/obs-light.svg" height="56" alt="Ver los overlays para OBS"></picture></a>
  &nbsp;
  <a href="https://discord.gg/Vw9HrA229u"><img src="docs/buttons/discord.svg" height="56" alt="Únete al Discord"></a>
</p>

> [!TIP]
> **Comparte tus overlays en [nuestro Discord](https://discord.gg/Vw9HrA229u).** ¿Hiciste un overlay para
> OBS (un archivo `.html`) o una skin para el overlay de escritorio (un archivo
> `overlay.slint`)? Publícalo ahí para que cualquiera pueda descargarlo y usarlo
> en un minuto, o llévate uno que haya hecho otra persona. Las preguntas y las
> ideas también son bienvenidas.

<p align="center">
  <a href="#overlay-para-obs">Overlay para OBS</a> ·
  <a href="#overlay-de-escritorio">Overlay de escritorio</a> ·
  <a href="#características">Características</a> ·
  <a href="#instalación">Instalación</a> ·
  <a href="#compilar-desde-el-código-fuente">Compilar</a> ·
  <a href="https://github.com/chaska-dev/Save-Point/releases">Releases</a> ·
  <a href="https://discord.gg/Vw9HrA229u">Discord</a>
</p>

<p align="center">
  <img src="docs/screenshots/home.png" width="880" alt="Inicio de Save Point en el esquema oscuro: la última playlist reproducida, sus canciones y el estante de colecciones">
</p>

## Overlay para OBS

Muestra en tu stream la canción que estás escuchando. La app trae cuatro estilos:

| Music Room (`widget.html`) | Glass (`widget-glass.html`) |
| --- | --- |
| <img src="docs/screenshots/obs-music-room.gif" width="400" alt="Overlay Music Room: portada en un marco dorado, título y artista sobre un panel índigo que entra deslizándose"> | <img src="docs/screenshots/obs-glass.gif" width="400" alt="Overlay Glass: panel translúcido redondeado con portada, título, artista, ecualizador y barra de progreso"> |
| **Vinyl (`widget-vinyl.html`)** | **Pixel (`widget-pixel.html`)** |
| <img src="docs/screenshots/obs-vinyl.gif" width="400" alt="Overlay Vinyl: un disco sale de la portada y gira junto al título, el artista y la barra de progreso"> | <img src="docs/screenshots/obs-pixel.gif" width="400" alt="Overlay Pixel: marco retro de píxeles con portada, título, artista y una barra de progreso de bloques"> |

**Añádelo a OBS:**

1. En Save Point, abre **Ajustes > Stream (OBS)**, elige un estilo y pulsa
   **Copiar ruta**.
2. En OBS, añade una fuente **Navegador**, marca **Archivo local** y pega la ruta.
3. Pon el tamaño en **600 x 200**.

<p align="center">
  <img src="docs/screenshots/obs-settings.es.png" width="880" alt="Página Stream (OBS) en Ajustes: los estilos incluidos y los tuyos a la izquierda, una vista previa grande, la ruta para copiar y las opciones">
</p>

**¿OBS en otro PC?** Activa **OBS en otro PC** en la misma página, pulsa
**Copiar dirección** y pégala en la **URL** de la fuente Navegador, con
**Archivo local** sin marcar. Los dos PCs deben estar en la misma red.

Si no, no hay servidor ni puertos: OBS lee archivos locales de la carpeta `obs` que está
junto a `savepoint.exe`. Ahí también están `nowplaying.txt` y `cover.png` para
fuentes simples de Texto e Imagen.

### Crea el tuyo

Cada estilo es un solo archivo HTML. Copia uno en la carpeta `obs` con un nombre
nuevo (por ejemplo `widget-mine.html`) y cambia sus colores y su distribución.
Aparece en **Ajustes > Stream (OBS)** con una foto que le saca Save Point (hace
falta tener Edge, Chrome o Brave). `AGENTS.md`, en la misma carpeta, tiene las reglas, así que
también puedes pedirle a un agente de IA: *"Lee AGENTS.md y haz que
widget-mine.html se vea como X"*. Compártelo en
[Discord](https://discord.gg/Vw9HrA229u) cuando esté listo.

**Importar**, en la misma página, agrega estilos que otros comparten (`.html` o
`.zip`) sin reemplazar los tuyos, y **Eliminar** manda el elegido a la Papelera.

Esta es **Lily**, un overlay personal hecho así (no viene incluido en la app):

<p align="center">
  <img src="docs/screenshots/obs-lily.gif" width="600" alt="Lily, un overlay personalizado: una portada grande sobre un marco de pergamino con lirios blancos, engranajes oxidados que giran y una barra de progreso de enredadera que termina en un lirio">
</p>

## Overlay de escritorio

Una ventana pequeña que flota por encima de todas las demás apps con la canción
que está sonando. Actívala en **Ajustes > Overlay en el escritorio** y muéstrala
u ocúltala con `Ctrl` + `Alt` + `O`. Arrástrala adonde quieras, elige su opacidad
o haz que los clics la atraviesen.

| `save-point` | `minimal` |
| --- | --- |
| <img src="docs/screenshots/overlay-save-point.png" width="360" alt="Skin save-point: tarjeta azul oscuro con la portada, un rótulo amarillo NOW PLAYING, título, artista y una barra de progreso con tiempos"> | <img src="docs/screenshots/overlay-minimal.png" width="320" alt="Skin minimal: píldora oscura con una portada redonda y el título y el artista en una línea"> |

### Skins 3D (opcional)

Activa **Skins HTML y 3D** en **Ajustes > Overlay en el escritorio >
Configurar** para tener tres más, modeladas en 3D y que se mueven con la
música. Gratis, como todo lo demás:

<p align="center">
  <img src="docs/screenshots/overlay-floppy-3d.webp" width="460" alt="Skin floppy-3d, grabada: con cada canción nueva el disquete 3D sale de la disquetera, se gira para mostrar la portada nueva y vuelve a entrar"><br>
  <code>floppy-3d</code>: el disquete sale y vuelve a entrar con cada canción nueva.
</p>

| `vinyl-3d` | `cassette-3d` |
| --- | --- |
| <img src="docs/screenshots/overlay-vinyl-3d.png" width="280" alt="Skin vinyl-3d: un vinilo 3D con la portada en la etiqueta y su brazo, junto a una tarjeta oscura con título, artista y progreso"> | <img src="docs/screenshots/overlay-cassette-3d.png" width="240" alt="Skin cassette-3d: un casete 3D con el título y el artista en su etiqueta de papel y una cinta que avanza con la canción"> |

Vienen apagadas, y así no gastan nada. Con una en el escritorio se usan de
100 a 150 MB más de memoria y algo de la tarjeta gráfica. Necesitan Windows con
**WebView2**, un componente gratuito de Microsoft que Windows 11 y los
Windows 10 actualizados ya traen; sin él, el resto de la app funciona igual y
Ajustes tiene un botón para obtenerlo. Toda skin, tuya o
importada, se limita a 60 cuadros por segundo, por rápida que sea la pantalla.

También puedes crear las tuyas con HTML, CSS y Three.js: suelta un archivo
`.html` en la carpeta de overlays (la imagen de Ajustes se crea sola) o copia una de las
carpetas y edita su `overlay.html`. Una skin no puede entrar a internet ni
leer tus otros archivos. `AGENTS.md` explica los datos que recibe y todos los
límites.

### Crea tu propia skin

Abre `%APPDATA%\SavePoint\overlays`, copia la carpeta `save-point` o `minimal`
con un nombre nuevo y edita su `overlay.slint`. Luego pulsa **Recargar** en
**Ajustes > Overlay en el escritorio > Configurar** y elígela. El `AGENTS.md` de esa carpeta tiene las reglas, para ti o para
un agente de IA. Si una skin tiene un error, Ajustes muestra la línea y mientras
tanto conserva la skin por defecto. Comparte la carpeta de tu skin en
[Discord](https://discord.gg/Vw9HrA229u), o encuentra más ahí.

### Importar, eliminar y compartir

En **Ajustes > Overlay en el escritorio > Configurar**, **Importar** agrega
skins desde un `.zip`, un `.html` o un `overlay.slint`. Para agregar una carpeta
entera, pégala con **Abrir carpeta** y pulsa **Recargar**. Nunca reemplaza las que ya tienes. **Eliminar**
manda la skin elegida a la Papelera; las que trae la app no se pueden eliminar.

## Características

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/now-playing.png" alt="Vista ampliada de reproducción con una portada grande y la cola"></td>
    <td width="50%"><img src="docs/screenshots/playlist.png" alt="Página de una playlist con sus canciones y el menú de orden"></td>
  </tr>
  <tr>
    <td align="center">Reproduciendo, con la cola</td>
    <td align="center">Página de una playlist, con su menú de orden</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/albums.png" alt="Cuadrícula de álbumes con portadas, y el botón para verlos en lista"></td>
    <td width="50%"><img src="docs/screenshots/settings-obs.es.png" alt="Ajustes en un solo tablero: apariencia, biblioteca, overlay en el escritorio y OBS, cada uno en su tarjeta"></td>
  </tr>
  <tr>
    <td align="center">Álbumes</td>
    <td align="center">Ajustes en un solo tablero, esquema claro</td>
  </tr>
</table>

- **Tu biblioteca, siempre al día:** elige tus carpetas de música y los archivos
  nuevos, modificados o borrados se reflejan solos.
- **Formatos:** MP3, FLAC, OGG Vorbis, Opus, WAV, AAC / M4A y ALAC.
- **Canciones, álbumes, artistas, favoritos y playlists**, con búsqueda
  instantánea. Mira los álbumes y artistas en cuadrícula o en lista, con
  carátulas cuadradas o redondas.
- **Playlists** con tu propio orden (arrastra las canciones) y portadas
  personalizadas.
- **Transición suave** entre canciones, de 1 a 12 segundos (desactivada por
  defecto). Los álbumes en orden suenan sin mezclarse.
- **Renombra canciones, álbumes y playlists**; los nombres de canciones y álbumes
  se guardan en las etiquetas de los archivos.
- **Playlists de YouTube a archivos locales** (opcional, ver
  [más abajo](#importar-playlists-de-youtube)).
- **Mini reproductor:** encoge la ventana y se convierte en un reproductor
  compacto.
- **Teclas multimedia** y los controles multimedia de Windows.
- **Apariencia:** esquemas Oscuro, Índigo, Claro y Negro, tu propio color de
  acento.
- **Idiomas:** español, inglés y portugués de Brasil.
- **Sigue donde lo dejaste:** cola, canción, posición y volumen.

<p align="center">
  <img src="docs/screenshots/mini.png" width="240" alt="Mini reproductor: portada, canción, progreso y controles en una ventana pequeña">
</p>

**Atajos:** `Space` reproducir / pausar · `Ctrl` + `→` / `←` siguiente / anterior ·
`Esc` cerrar la vista abierta.

## Instalación

1. Descarga el instalador desde la
   [**última versión**](https://github.com/chaska-dev/Save-Point/releases/latest):
   `SavePoint-<version>-obs-setup.exe` (con el overlay para OBS) o
   `SavePoint-<version>-setup.exe` (solo el reproductor). Instala solo uno.
2. Ejecútalo. Se instala solo para tu usuario, sin permisos de administrador.

Requiere Windows 10 u 11 de 64 bits. Para actualizar, pulsa **Buscar
actualizaciones** en **Ajustes**; tu biblioteca y tus ajustes se conservan.
Save Point te avisa cuando hay una versión nueva; puedes desactivar ese aviso
para siempre. Para desinstalar, usa **Configuración > Aplicaciones** en
Windows.

> **¿"Windows protegió su PC"?** El instalador todavía no está firmado: haz clic
> en **Más información** y luego en **Ejecutar de todas formas**. Algunos
> antivirus marcan por error las apps nuevas sin firma (por ejemplo
> `Wacatac.B!ml`). También puedes
> [compilarla tú mismo](#compilar-desde-el-código-fuente).

## Importar playlists de YouTube

La sección **Importar** convierte una playlist de YouTube o YouTube Music en
canciones locales, con el mejor audio, etiquetas limpias y portada, y omite las
canciones que ya tienes. Usa `yt-dlp`, `ffmpeg` y `Deno` (el entorno de
JavaScript que `yt-dlp` necesita para YouTube), que el instalador configura. Si
faltan, instálalos en PowerShell:

```powershell
winget install yt-dlp.yt-dlp
```

```powershell
winget install Gyan.FFmpeg
```

```powershell
winget install DenoLand.Deno
```

YouTube cambia su protección cada pocas semanas, y entonces un `yt-dlp` antiguo
falla en todas las descargas con `HTTP Error 403: Forbidden`. En ese caso, la
sección Importar ofrece **Reparar ahora**, que actualiza `yt-dlp` e instala
`Deno`.

La app nunca reproduce en streaming: todo lo que suena es un archivo en tu PC.
Importa solo contenido que tengas derecho a descargar.

## Dónde están tus datos

| Qué | Dónde |
| --- | --- |
| Ajustes (`config.toml`) y skins del overlay de escritorio | `%APPDATA%\SavePoint` |
| Biblioteca, playlists, sesión y registro | `%LOCALAPPDATA%\SavePoint` |
| Canciones importadas | `Music\Imports` (se puede cambiar) |

La app nunca cambia tus archivos de música, excepto las etiquetas que renombras y
las canciones que importó.

## Compilar desde el código fuente

Necesitas [Rust](https://rustup.rs) 1.96 o posterior.

```powershell
git clone https://github.com/chaska-dev/Save-Point.git
```

```powershell
cd Save-Point
```

```powershell
cargo run --release -p music-app
```

Para el instalador, instala [cargo-packager](https://github.com/crabnebula-dev/cargo-packager)
una sola vez (`cargo install cargo-packager --locked`) y luego ejecuta
`cargo packager --release` dentro de `crates\app`. Pruebas:
`cargo test --workspace`.

| Carpeta | Contenido |
| --- | --- |
| `crates/core` | Lógica sin interfaz: audio, biblioteca (SQLite), cola, importador, ajustes. |
| `crates/app` | La app: interfaz en Slint, traducciones, icono y configuración del instalador. |

**Ramas:** `main` es el reproductor con el overlay para OBS; `without-obs` es solo
el reproductor.

## Créditos y licencia

Hecho con ❤️ por [chaska](https://github.com/chaska-dev). Creado con
[Slint](https://slint.dev) (licencia libre de regalías) y
[Symphonia](https://github.com/pdeljanov/Symphonia) para el audio.
Licencia [MIT](LICENSE).
