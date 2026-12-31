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

<p align="center">Tu música local, como la sala de música de un juego.</p>

<p align="center">
  <a href="https://discord.gg/Vw9HrA229u"><img src="docs/buttons/discord.svg" height="56" alt="Únete al Discord"></a>
</p>

> [!TIP]
> **Comparte tus overlays en [nuestro Discord](https://discord.gg/Vw9HrA229u).** ¿Hiciste una skin para
> el overlay de escritorio (un archivo `overlay.slint`) o un overlay para OBS
> (un archivo `.html`)? Publícalo ahí para que cualquiera pueda descargarlo y
> usarlo en un minuto, o llévate uno que haya hecho otra persona. Las preguntas
> y las ideas también son bienvenidas.

Save Point es un reproductor de música ligero y nativo para Windows. Está
escrito en Rust con una interfaz en [Slint]: sin Electron y sin navegador
integrado. Abre casi al instante, el programa pesa unos 25 MB y usa menos de
60 MB de RAM en reposo, incluso con bibliotecas de miles de canciones.

Además de tu propia música, puede importar playlists de YouTube / YouTube Music
como archivos locales, con el mejor audio disponible, etiquetas limpias y
portada.

**Esta es la rama `without-obs`:** solo el reproductor. La rama `main` tiene el
mismo reproductor más un overlay de "Reproduciendo" para OBS.

[Slint]: https://slint.dev

<p align="center">
  <img src="docs/screenshots/home.png" width="880" alt="Inicio de Save Point en el esquema oscuro: la última playlist reproducida, sus canciones y el estante de colecciones">
</p>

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
    <td width="50%"><img src="docs/screenshots/settings.es.png" alt="Ajustes en un solo tablero: apariencia, biblioteca, overlay en el escritorio y acerca de, cada uno en su tarjeta"></td>
  </tr>
  <tr>
    <td align="center">Álbumes</td>
    <td align="center">Ajustes en un solo tablero, esquema claro</td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/mini.png" width="240" alt="Mini reproductor: portada, canción, progreso y controles en una ventana pequeña"><br>
  Encoge la ventana y se convierte en un mini reproductor de bolsillo.
</p>

## Instalación

1. Abre la [**última versión**](../../releases/latest).
2. Descarga `SavePoint-<version>-setup.exe`.
3. Ejecútalo y sigue los pasos. Se instala solo para tu usuario, así que no
   pide permisos de administrador. También instala con `winget` los programas
   gratuitos que necesita la importación de YouTube (`yt-dlp`, `ffmpeg` y
   `Deno`), lo que puede tardar unos minutos.

> **Avisos de Windows SmartScreen o del antivirus.** El instalador todavía no
> tiene firma digital, así que Windows puede mostrar "Windows protegió su PC"
> la primera vez: haz clic en **Más información** y luego en **Ejecutar de todas
> formas**. Algunos antivirus marcan por heurística los programas nuevos y sin
> firma (por ejemplo `Wacatac.B!ml`); es un falso positivo. Siempre puedes
> compilar la app tú mismo a partir de este código (consulta
> [Compilar desde el código fuente](#compilar-desde-el-código-fuente)).

Para actualizar desde la versión 0.2.3 en adelante, abre **Ajustes > Acerca
de** y pulsa **Buscar actualizaciones**: si hay una versión más nueva,
**Actualizar** descarga su instalador desde los Releases de este repositorio,
cierra la app, instala encima y la vuelve a abrir. Save Point también busca una
versión nueva al abrirse y te avisa en una ventana pequeña; **No volver a
mostrar**, o el interruptor de **Acerca de**, lo desactiva para siempre, y
desde entonces solo consulta GitHub cuando pulsas el botón. Al actualizar, tus
accesos directos quedan como estaban. También puedes ejecutar el instalador de
una versión más nueva sobre la anterior. En ambos casos se conservan tu
biblioteca, favoritos, playlists y ajustes.

Para desinstalar, usa **Configuración > Aplicaciones** en Windows. El
desinstalador pregunta si también quieres borrar tus datos.

**Requisitos:** Windows 10 u 11 de 64 bits.

## Características

- **Tu biblioteca local.** Elige tus carpetas de música en Ajustes; la app las
  escanea y las vigila, así que los archivos nuevos, modificados y borrados se
  reflejan solos.
- **Formatos:** MP3, FLAC, OGG Vorbis, Opus, WAV, AAC / M4A y ALAC.
- **Secciones:** Inicio, Canciones, Álbumes, Artistas, Favoritos, Playlists,
  Cola, Importar y Ajustes, con páginas de álbum, artista y playlist y búsqueda
  instantánea.
- **Cuadrícula o lista:** mira los álbumes y artistas como carátulas o en lista,
  con carátulas cuadradas o redondas.
- **Vista ampliada "Reproduciendo"** con una portada grande y la cola.
- **Orden:** la vista Canciones y las páginas de playlist se ordenan por título,
  artista, álbum, fecha en que se añadió o duración, o mantienen tu propio
  orden: arrastra las canciones para acomodarlas (la playlist guarda el nuevo
  orden).
- **Transición suave:** el final de una canción se puede mezclar con el
  comienzo de la siguiente. Actívala en Ajustes y elige cuánto dura, de 1 a 12
  segundos. Las canciones seguidas del mismo álbum suenan sin mezclarse.
- **Tus propias playlists:** crea una desde la vista Playlists, o añade
  cualquier canción con su botón **+** (el botón de cola que está al lado la
  añade a la cola). Un aviso breve confirma adónde fue.
- **Renombra canciones, álbumes y playlists** con el botón del lápiz. Los
  nombres de canciones y álbumes se escriben en las etiquetas de los archivos de
  música, así que otros reproductores también los ven; el archivo de la canción
  que está sonando se actualiza cuando se detiene.
- **Playlists con portadas personalizadas.**
- **Teclas multimedia** y el panel multimedia de Windows (reproducir, pausar,
  siguiente, anterior).
- **Mini reproductor:** haz pequeña la ventana (hasta 300 x 240) y se convierte
  en un reproductor compacto con la portada, la canción, el progreso y los
  controles.
- **Overlay de escritorio:** una ventana pequeña por encima de todas las demás
  apps con la canción que está sonando, en una esquina o donde la arrastres, con
  su propia opacidad, clics que la atraviesan y un atajo global
  (`Ctrl` + `Alt` + `O` por defecto). Su aspecto es una skin que puedes cambiar o
  crear tú mismo (ver más abajo).
- **Español, inglés y portugués de Brasil:** elige el idioma en Ajustes, o deja que siga el de
  Windows.
- **Apariencia:** cuatro esquemas de color (Oscuro por defecto, Índigo, Claro y
  Negro), un color de acento y un color de controles a tu gusto (de una paleta o
  como código `#rrggbb`), y una barra de título propia con los colores del tema.
- La sesión (cola, canción, posición y volumen) se guarda y se restaura la
  próxima vez que abres la app.

### Atajos de teclado

| Tecla | Acción |
| --- | --- |
| `Space` | Reproducir / pausar |
| `Ctrl` + `→` | Canción siguiente |
| `Ctrl` + `←` | Canción anterior |
| `Esc` | Cerrar la vista ampliada o la página abierta |
| Doble clic en la barra de título | Maximizar / restaurar |

## Overlay de escritorio

Una ventana pequeña que se queda por encima de todas las demás apps (un juego,
un video, tu navegador) y muestra la canción que está sonando. Actívala en
**Ajustes > Overlay en el escritorio** y luego muéstrala u ocúltala con
`Ctrl` + `Alt` + `O`. Arrástrala adonde quieras o ajústala a una esquina, elige
su opacidad y haz que los clics la atraviesen para que nunca estorbe.

Su aspecto es una **skin**. La app trae dos:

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

Cualquiera puede hacer una. No hay que instalar ni compilar nada:

1. Abre `%APPDATA%\SavePoint\overlays` (pégalo en la barra de direcciones del
   Explorador de archivos).
2. Copia la carpeta `save-point` o `minimal` y ponle un nombre nuevo a la copia,
   por ejemplo `neon`.
3. Edita `neon\overlay.slint`, un archivo de texto corto en el lenguaje
   [Slint](https://slint.dev): colores, tamaños, fuentes y distribución.
4. En **Ajustes > Overlay en el escritorio**, pulsa **Configurar**, luego
   **Recargar**, y elige `neon`.

El archivo `AGENTS.md` de esa carpeta tiene las reglas y los datos que recibe una
skin (título, artista, álbum, portada, progreso y tiempos). También puedes dárselo
a un agente de IA y pedirle: "Lee AGENTS.md y haz una skin que se vea como X". Si
una skin tiene un error, Ajustes muestra el archivo, la línea y el problema, y
mientras tanto el overlay conserva la skin por defecto. Para recuperar una skin
incluida después de editarla, borra su carpeta y reinicia Save Point.

### Importar, eliminar y compartir

En **Ajustes > Overlay en el escritorio > Configurar**, **Importar** agrega
skins desde un `.zip`, un `.html` o un `overlay.slint`. Para agregar una carpeta
entera, pégala con **Abrir carpeta** y pulsa **Recargar**. Nunca reemplaza las que ya tienes. **Eliminar**
manda la skin elegida a la Papelera; las que trae la app no se pueden eliminar.

¿Hiciste una que te gusta? Comparte su carpeta en un `.zip` en [Discord](https://discord.gg/Vw9HrA229u), o encuentra
más ahí.

## Importar playlists de YouTube (opcional)

La sección **Importar** convierte una playlist de YouTube o YouTube Music en
canciones locales: conserva el mejor audio disponible sin recodificarlo, limpia
títulos y etiquetas, añade una portada cuadrada, mantiene el orden original y
omite las canciones que ya tienes.

Usa tres programas externos gratuitos: `yt-dlp`, `ffmpeg` y `Deno` (el entorno de
JavaScript que las versiones recientes de `yt-dlp` necesitan para leer YouTube).
El instalador los configura por ti con `winget` y actualiza el `yt-dlp` que ya
tengas. Si ese paso falló (por ejemplo, sin internet durante la instalación), la
sección Importar dice qué falta, y puedes instalarlos desde una terminal
(PowerShell):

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
falla en todas las descargas con `HTTP Error 403: Forbidden`. Cuando eso pasa, la
sección Importar ofrece **Reparar ahora**, que actualiza `yt-dlp` e instala
`Deno` si falta.

La app los encuentra sola. Si están en una carpeta poco común, indica sus rutas
en `config.toml` (`ytdlp_path` y `ffmpeg_path`, en la sección `[import]`). Solo se
ejecutan mientras importas. La app nunca reproduce en streaming: todo lo que
suena es un archivo en tu PC.

Importa solo contenido que tengas derecho a descargar.

## Dónde están tus datos

| Qué | Dónde |
| --- | --- |
| Ajustes (`config.toml`) | `%APPDATA%\SavePoint` |
| Skins del overlay de escritorio | `%APPDATA%\SavePoint\overlays` |
| Biblioteca, favoritos, playlists, sesión y registro | `%LOCALAPPDATA%\SavePoint` |
| Canciones importadas | `Music\Imports` (se puede cambiar en la sección Importar) |

Si usaste una versión anterior llamada "Music Player", la app mueve tus datos
desde las antiguas carpetas `MusicPlayer` la primera vez que se abre.

La app nunca modifica tus archivos de música, excepto para limpiar las etiquetas
de las canciones que importó ella misma.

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

Para crear el instalador, instala [cargo-packager] una sola vez y ejecútalo desde
el crate de la app. El instalador queda en `target\release\`.

```powershell
cargo install cargo-packager --locked
```

```powershell
cd crates\app
```

```powershell
cargo packager --release
```

Ejecuta las pruebas con `cargo test --workspace`.

[cargo-packager]: https://github.com/crabnebula-dev/cargo-packager

### Estructura del proyecto

| Carpeta | Contenido |
| --- | --- |
| `crates/core` | Lógica sin interfaz: audio, biblioteca (SQLite), cola, importador, ajustes. |
| `crates/app` | La app: interfaz en Slint (`ui/`), puentes con el núcleo (`src/`), traducciones (`lang/`), icono y configuración del instalador. |
| `docs/screenshots` | Las imágenes de este README. |
| `crates/app/ui/theme.slint` | Todos los colores, tamaños y tiempos de la interfaz. |

## Ramas

- `main`: el reproductor más un overlay de "Reproduciendo" para OBS (muestra en
  un stream la canción que está sonando).
- `without-obs` (esta rama): solo el reproductor, sin el overlay para OBS.

## Créditos

Hecho con ❤️ por [chaska](https://github.com/chaska-dev).

El logo es `crates/app/assets/logo.svg`; los iconos PNG e ICO se exportan a partir
de él. La interfaz está hecha con [Slint](https://slint.dev) bajo su licencia libre de
regalías (por eso Ajustes muestra la insignia "Made with Slint"). Decodificación
de audio con [Symphonia](https://github.com/pdeljanov/Symphonia).

## Licencia

[MIT](LICENSE): puedes usar, copiar, modificar y distribuir el código libremente,
siempre que se conserve el aviso de copyright.
