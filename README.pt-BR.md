<p align="center">
  <img src="crates/app/assets/logo.svg" width="128" alt="Logotipo do Save Point: um disquete na frente de um disco de vinil">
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
  <a href="https://github.com/chaska-dev/Save-Point/releases/latest"><img src="https://img.shields.io/github/v/release/chaska-dev/Save-Point?label=release&color=f2c14e" alt="Versão mais recente"></a>
  <a href="https://github.com/chaska-dev/Save-Point/releases"><img src="https://img.shields.io/github/downloads/chaska-dev/Save-Point/total?color=4a5e9c" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows" alt="Windows 10 e 11">
  <img src="https://img.shields.io/badge/size-~26%20MB-2c3b70" alt="Cerca de 26 MB">
  <img src="https://img.shields.io/badge/RAM-%3C60%20MB%20idle-2c3b70" alt="Menos de 60 MB de RAM quando ocioso">
  <a href="https://slint.dev"><img src="https://img.shields.io/badge/Rust%20%2B%20Slint-native-dea584?logo=rust" alt="Rust e Slint nativos"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3da639" alt="Licença MIT"></a>
  <a href="https://discord.gg/Vw9HrA229u"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Entre no Discord"></a>
</p>

<p align="center"><b>Sua música local, como a sala de música de um jogo.</b></p>

<p align="center">
  Um player de música leve e nativo para Windows, com overlays para o OBS e a área de trabalho.<br>
  Sem Electron, sem navegador embutido: ele abre quase instantaneamente.
</p>

<p align="center">
  <a href="https://github.com/chaska-dev/Save-Point/releases/latest"><img src="docs/buttons/download.svg" height="56" alt="Baixar para Windows"></a>
  &nbsp;
  <a href="#overlay-para-o-obs"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/buttons/obs-dark.svg"><img src="docs/buttons/obs-light.svg" height="56" alt="Ver os overlays para o OBS"></picture></a>
  &nbsp;
  <a href="https://discord.gg/Vw9HrA229u"><img src="docs/buttons/discord.svg" height="56" alt="Entre no Discord"></a>
</p>

> [!TIP]
> **Compartilhe seus overlays no [nosso Discord](https://discord.gg/Vw9HrA229u).**
> Fez um overlay para o OBS (um arquivo `.html`) ou uma skin de overlay para a
> área de trabalho (um arquivo `overlay.slint`)? Poste lá para que qualquer
> pessoa possa baixar e usar em um minuto, ou pegue um que outra pessoa fez.
> Dúvidas e ideias também são bem-vindas.

<p align="center">
  <a href="#overlay-para-o-obs">Overlay para o OBS</a> ·
  <a href="#overlay-na-área-de-trabalho">Overlay na área de trabalho</a> ·
  <a href="#recursos">Recursos</a> ·
  <a href="#instalação">Instalação</a> ·
  <a href="#compilar-a-partir-do-código-fonte">Compilar</a> ·
  <a href="https://github.com/chaska-dev/Save-Point/releases">Releases</a> ·
  <a href="https://discord.gg/Vw9HrA229u">Discord</a>
</p>

<p align="center">
  <img src="docs/screenshots/home.png" width="880" alt="Tela inicial do Save Point no esquema escuro: a última playlist tocada, suas músicas e a prateleira de coleções">
</p>

## Overlay para o OBS

Mostre na sua transmissão a música que você está ouvindo. O app vem com quatro
estilos:

| Music Room (`widget.html`) | Glass (`widget-glass.html`) |
| --- | --- |
| <img src="docs/screenshots/obs-music-room.gif" width="400" alt="Overlay Music Room: capa em uma moldura dourada, título e artista em um painel índigo, entrando deslizando"> | <img src="docs/screenshots/obs-glass.gif" width="400" alt="Overlay Glass: painel translúcido arredondado com capa, título, artista, equalizador e barra de progresso"> |
| **Vinyl (`widget-vinyl.html`)** | **Pixel (`widget-pixel.html`)** |
| <img src="docs/screenshots/obs-vinyl.gif" width="400" alt="Overlay Vinyl: um disco desliza para fora da capa e gira ao lado do título, do artista e da barra de progresso"> | <img src="docs/screenshots/obs-pixel.gif" width="400" alt="Overlay Pixel: moldura retrô em pixel art com capa, título, artista e uma barra de progresso em blocos"> |

**Adicione ao OBS:**

1. No Save Point, abra **Configurações > Transmissão (OBS)**, escolha um estilo
   e clique em **Copiar caminho**.
2. No OBS, adicione uma fonte **Navegador**, marque **Arquivo local** e cole o
   caminho.
3. Defina o tamanho como **600 x 200**.

<p align="center">
  <img src="docs/screenshots/obs-settings.pt-BR.png" width="880" alt="Página Transmissão (OBS) nas Configurações: os estilos incluídos e os seus à esquerda, uma prévia grande, o caminho para copiar e as opções">
</p>

**OBS em outro PC?** Ative **OBS em outro PC** na mesma página, clique em
**Copiar endereço** e cole na **URL** da fonte Navegador, com **Arquivo
local** desmarcado. Os dois PCs precisam estar na mesma rede.

Caso contrário, não há servidor nem porta: o OBS lê arquivos locais da pasta `obs` ao lado do
`savepoint.exe`. Ela também tem `nowplaying.txt` e `cover.png` para fontes
simples de texto e imagem.

### Crie o seu

Cada estilo é um único arquivo HTML. Copie um deles na pasta `obs` com um novo
nome (por exemplo `widget-mine.html`) e mude as cores e o layout. Ele aparece em
**Configurações > Transmissão (OBS)** com uma foto que o Save Point tira dele (é
preciso ter o Edge, o Chrome ou o Brave). O `AGENTS.md`, na mesma pasta, tem as regras, então você também pode
pedir a um agente de IA: *"Leia o AGENTS.md e faça o widget-mine.html ficar
parecido com X"*. Compartilhe no [Discord](https://discord.gg/Vw9HrA229u)
quando estiver pronto.

**Importar**, na mesma página, adiciona estilos que outras pessoas compartilham
(`.html` ou `.zip`) sem substituir os seus, e **Excluir** envia o escolhido
para a Lixeira.

Este é o **Lily**, um overlay pessoal feito dessa forma (não incluído no app):

<p align="center">
  <img src="docs/screenshots/obs-lily.gif" width="600" alt="Lily, um overlay personalizado: uma capa grande sobre uma moldura de pergaminho com lírios brancos, engrenagens enferrujadas girando e uma barra de progresso em forma de ramo que termina em um lírio">
</p>

## Overlay na área de trabalho

Uma janela pequena que fica por cima de todos os outros apps com a música que
está tocando. Ative em **Configurações > Overlay na área de trabalho** e mostre ou esconda com `Ctrl` + `Alt` + `O`. Arraste para
qualquer lugar, ajuste a opacidade ou ative o clique através dela.

| `save-point` | `minimal` |
| --- | --- |
| <img src="docs/screenshots/overlay-save-point.png" width="360" alt="skin save-point: cartão azul-escuro com a capa, um rótulo NOW PLAYING amarelo, título, artista e uma barra de progresso com os tempos"> | <img src="docs/screenshots/overlay-minimal.png" width="320" alt="skin minimal: pílula escura com uma capa redonda e o título e o artista em uma linha"> |

### Skins 3D (opcional)

Ative **Skins HTML e 3D** em **Configurações > Overlay na área de trabalho >
Configurar** para ter mais três, modeladas em 3D e que se movem com a música.
Grátis, como todo o resto:

<p align="center">
  <img src="docs/screenshots/overlay-floppy-3d.webp" width="460" alt="Skin floppy-3d, gravada: a cada música nova o disquete 3D sai do drive, gira para mostrar a capa nova e volta a entrar"><br>
  <code>floppy-3d</code>: o disquete sai e volta a entrar a cada música nova.
</p>

| `vinyl-3d` | `cassette-3d` |
| --- | --- |
| <img src="docs/screenshots/overlay-vinyl-3d.png" width="280" alt="skin vinyl-3d: um disco de vinil 3D com a capa no rótulo e o braço, ao lado de um cartão escuro com título, artista e progresso"> | <img src="docs/screenshots/overlay-cassette-3d.png" width="240" alt="skin cassette-3d: uma fita cassete 3D com o título e o artista na etiqueta de papel e a fita que avança com a música"> |

Elas vêm desligadas, e assim não gastam nada. Com uma na área de trabalho,
usam de 100 a 150 MB a mais de memória e um pouco da placa de vídeo. Precisam
do Windows com o **WebView2**, um componente gratuito da Microsoft que o
Windows 11 e o Windows 10 atualizado já têm; sem ele, o resto do app funciona
igual e as Configurações têm um botão para obtê-lo. Toda skin, sua ou
importada, é limitada a 60 quadros por segundo, por mais rápida que seja a tela.

Você também pode criar as suas com HTML, CSS e Three.js: solte um arquivo
`.html` na pasta de overlays (a imagem das Configurações é criada sozinha) ou copie uma das pastas
e edite o `overlay.html` dela. Uma skin não pode acessar a internet nem seus
outros arquivos. O `AGENTS.md` lista os dados que ela recebe e todos os
limites.

### Crie sua própria skin

Abra `%APPDATA%\SavePoint\overlays`, copie a pasta `save-point` ou `minimal`
com um novo nome e edite o `overlay.slint` dela. Depois clique em
**Recarregar** em **Configurações > Overlay na área de trabalho > Configurar** e
escolha essa skin. O `AGENTS.md`
nessa pasta tem as regras, para você ou para um agente de IA. Se uma skin tiver
um erro, o app mostra a linha, e enquanto isso o overlay mantém a skin
padrão. Compartilhe a pasta da sua skin no
[Discord](https://discord.gg/Vw9HrA229u), ou encontre mais lá.

### Importar, excluir e compartilhar

Em **Configurações > Overlay na área de trabalho > Configurar**, **Importar**
adiciona skins de um `.zip`, um `.html` ou um `overlay.slint`. Para adicionar uma
pasta inteira, cole-a com **Abrir pasta** e clique em **Recarregar**. Nada do que você já tem é substituído.
**Excluir** envia a skin escolhida para a Lixeira; as que vêm com o app não
podem ser excluídas.

## Recursos

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/now-playing.png" alt="Visualização expandida de tocando agora, com uma capa grande e a fila"></td>
    <td width="50%"><img src="docs/screenshots/playlist.png" alt="Página de playlist com suas músicas e o menu de ordenação"></td>
  </tr>
  <tr>
    <td align="center">Tocando agora, com a fila</td>
    <td align="center">Página de playlist, com seu menu de ordenação</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/albums.png" alt="Grade de álbuns com capas e o botão para vê-los em lista"></td>
    <td width="50%"><img src="docs/screenshots/settings-obs.pt-BR.png" alt="Configurações em um só painel: aparência, biblioteca, overlay na área de trabalho e OBS, cada um em seu cartão"></td>
  </tr>
  <tr>
    <td align="center">Álbuns</td>
    <td align="center">Configurações em um só painel, esquema claro</td>
  </tr>
</table>

- **Sua biblioteca, sempre em dia:** escolha suas pastas de música, e arquivos
  novos, alterados ou excluídos aparecem sozinhos.
- **Formatos:** MP3, FLAC, OGG Vorbis, Opus, WAV, AAC / M4A e ALAC.
- **Músicas, álbuns, artistas, favoritos e playlists**, com busca instantânea.
  Veja álbuns e artistas em grade ou em lista, com capas quadradas ou redondas.
- **Playlists** com a sua própria ordem (arraste as músicas) e capas
  personalizadas.
- **Transição suave** entre músicas, de 1 a 12 segundos (desativada por
  padrão). Álbuns tocados em ordem não se misturam.
- **Renomeie músicas, álbuns e playlists**; os nomes de músicas e álbuns são
  gravados nas tags dos arquivos.
- **Playlists do YouTube como arquivos locais** (opcional, veja
  [abaixo](#importar-playlists-do-youtube)).
- **Mini player:** encolha a janela e ela vira um player compacto.
- **Teclas de mídia** e os controles de mídia do Windows.
- **Aparência:** esquemas Escuro, Índigo, Claro e Preto, com a sua própria cor de
  destaque.
- **Idiomas:** português do Brasil, inglês e espanhol.
- **Continua de onde você parou:** fila, música, posição e volume.

<p align="center">
  <img src="docs/screenshots/mini.png" width="240" alt="Mini player: capa, música, progresso e controles em uma janela pequena">
</p>

**Atalhos:** `Space` tocar / pausar · `Ctrl` + `→` / `←` próxima / anterior ·
`Esc` fechar a visualização aberta.

## Instalação

1. Baixe o instalador na
   [**versão mais recente**](https://github.com/chaska-dev/Save-Point/releases/latest):
   `SavePoint-<version>-obs-setup.exe` (com o overlay para o OBS) ou
   `SavePoint-<version>-setup.exe` (só o player). Instale apenas um.
2. Execute-o. Ele instala só para o seu usuário, sem direitos de administrador.

Requer Windows 10 ou 11 de 64 bits. Para atualizar, clique em **Procurar
atualizações** em **Configurações**; sua biblioteca e suas configurações são
mantidas. O Save Point avisa quando há uma versão nova; você pode desativar
esse aviso de vez. Para desinstalar, use **Configurações > Aplicativos** no
Windows.

> **"O Windows protegeu o computador"?** O instalador ainda não tem assinatura:
> clique em **Mais informações** e depois em **Executar assim mesmo**. Alguns
> antivírus sinalizam por engano apps novos e sem assinatura (por exemplo
> `Wacatac.B!ml`). Você também pode
> [compilá-lo por conta própria](#compilar-a-partir-do-código-fonte).

## Importar playlists do YouTube

A seção **Importar** transforma uma playlist do YouTube ou do YouTube
Music em músicas locais, com o melhor áudio, tags limpas e uma capa, pulando as
músicas que você já tem. Ela usa `yt-dlp`, `ffmpeg` e `Deno` (o runtime de
JavaScript que o `yt-dlp` precisa para o YouTube), que o instalador configura.
Se estiverem faltando, instale-os no PowerShell:

```powershell
winget install yt-dlp.yt-dlp
```

```powershell
winget install Gyan.FFmpeg
```

```powershell
winget install DenoLand.Deno
```

O YouTube muda a proteção dele a cada poucas semanas, e aí um `yt-dlp` antigo
falha em todos os downloads com `HTTP Error 403: Forbidden`. A seção Importar
então oferece **Reparar agora**, que atualiza o `yt-dlp` e instala
o `Deno`.

O app nunca faz streaming: tudo o que ele toca é um arquivo no seu PC. Importe
apenas conteúdo que você tem o direito de baixar.

## Onde seus dados ficam

| O quê | Onde |
| --- | --- |
| Configurações (`config.toml`) e skins do overlay na área de trabalho | `%APPDATA%\SavePoint` |
| Biblioteca, playlists, sessão e log | `%LOCALAPPDATA%\SavePoint` |
| Músicas importadas | `Music\Imports` (pode ser alterado) |

O app nunca modifica seus arquivos de música, exceto as tags que você renomeia e
as músicas que ele importou.

## Compilar a partir do código-fonte

Você precisa do [Rust](https://rustup.rs) 1.96 ou mais recente.

```powershell
git clone https://github.com/chaska-dev/Save-Point.git
```

```powershell
cd Save-Point
```

```powershell
cargo run --release -p music-app
```

Para o instalador, instale o
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager) uma vez
(`cargo install cargo-packager --locked`) e depois execute
`cargo packager --release` dentro de `crates\app`. Testes:
`cargo test --workspace`.

| Pasta | Conteúdo |
| --- | --- |
| `crates/core` | Lógica sem UI: áudio, biblioteca (SQLite), fila, importador, configurações. |
| `crates/app` | O app: UI em Slint, traduções, ícone e configurações do instalador. |

**Branches:** `main` é o player com o overlay para o OBS; `without-obs` é só o
player.

## Créditos e licença

Feito com ❤️ por [chaska](https://github.com/chaska-dev). Construído com
[Slint](https://slint.dev) (licença livre de royalties) e
[Symphonia](https://github.com/pdeljanov/Symphonia) para o áudio.
Licenciado sob [MIT](LICENSE).
