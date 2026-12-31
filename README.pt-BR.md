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

<p align="center">Sua música local, como a sala de música de um jogo.</p>

<p align="center">
  <a href="https://discord.gg/Vw9HrA229u"><img src="docs/buttons/discord.svg" height="56" alt="Entre no Discord"></a>
</p>

> [!TIP]
> **Compartilhe seus overlays no [nosso Discord](https://discord.gg/Vw9HrA229u).**
> Fez uma skin de overlay para a área de trabalho (um arquivo `overlay.slint`)
> ou um overlay para o OBS (um arquivo `.html`)? Poste lá para que qualquer
> pessoa possa baixar e usar em um minuto, ou pegue um que outra pessoa fez.
> Dúvidas e ideias também são bem-vindas.

O Save Point é um player de música leve e nativo para Windows. Ele é escrito em
Rust com uma interface em [Slint]: sem Electron, sem navegador embutido. Ele
abre quase instantaneamente, o programa tem cerca de 25 MB e fica abaixo de
60 MB de RAM quando ocioso, mesmo com bibliotecas de milhares de músicas.

Além das suas próprias músicas, ele pode importar playlists do YouTube /
YouTube Music como arquivos locais, com o melhor áudio disponível, tags limpas
e uma capa.

**Esta é a branch `without-obs`:** só o player. A branch `main` tem o mesmo
player mais um overlay "Now playing" (tocando agora) para o OBS.

[Slint]: https://slint.dev

<p align="center">
  <img src="docs/screenshots/home.png" width="880" alt="Tela inicial do Save Point no esquema escuro: a última playlist tocada, suas músicas e a prateleira de coleções">
</p>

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
    <td width="50%"><img src="docs/screenshots/settings.pt-BR.png" alt="Configurações em um só painel: aparência, biblioteca, overlay na área de trabalho e sobre, cada um em seu cartão"></td>
  </tr>
  <tr>
    <td align="center">Álbuns</td>
    <td align="center">Configurações em um só painel, esquema claro</td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/mini.png" width="240" alt="Mini player: capa, música, progresso e controles em uma janela pequena"><br>
  Encolha a janela e ela vira um mini player de bolso.
</p>

## Instalação

1. Abra a [**versão mais recente**](../../releases/latest).
2. Baixe o `SavePoint-<version>-setup.exe`.
3. Execute-o e siga os passos. Ele instala só para o seu usuário, então não
   pede direitos de administrador. Ele também instala com o `winget` os
   programas gratuitos de que a importação do YouTube precisa (`yt-dlp`,
   `ffmpeg` e `Deno`), o que pode levar alguns minutos.

> **Avisos do Windows SmartScreen ou do antivírus.** O instalador ainda não tem
> assinatura de código, então o Windows pode mostrar "O Windows protegeu o
> computador" na primeira vez: clique em **Mais informações** e depois em
> **Executar assim mesmo**. Alguns antivírus sinalizam programas novos e sem
> assinatura por heurística (por exemplo `Wacatac.B!ml`); isso é um falso
> positivo. Você sempre pode compilar o app por conta própria a partir deste
> código-fonte (veja
> [Compilar a partir do código-fonte](#compilar-a-partir-do-código-fonte)).

Para atualizar a partir da versão 0.2.3, abra **Configurações > Sobre** e
clique em **Procurar atualizações**: se houver uma versão mais nova,
**Atualizar** baixa o instalador dela nas Releases deste repositório, fecha o
app, instala por cima e o abre de novo. O Save Point também procura uma versão
nova ao abrir e avisa em uma janela pequena; **Não mostrar novamente**, ou o
botão em **Sobre**, desativa isso de vez, e então ele só consulta o GitHub
quando você clica no botão. Ao atualizar, seus atalhos ficam como estavam. Você
também pode executar o instalador de uma versão mais nova por cima da antiga.
De qualquer forma, sua biblioteca, favoritos, playlists e configurações são
mantidos.

Para desinstalar, use **Configurações > Aplicativos** no Windows. O
desinstalador pergunta se você quer apagar seus dados também.

**Requisitos:** Windows 10 ou 11 de 64 bits.

## Recursos

- **Sua biblioteca local.** Escolha suas pastas de música nas
  Configurações; elas são escaneadas e monitoradas, então arquivos novos,
  alterados e excluídos aparecem sozinhos.
- **Formatos:** MP3, FLAC, OGG Vorbis, Opus, WAV, AAC / M4A e ALAC.
- **Seções:** Início, Músicas, Álbuns, Artistas, Favoritos, Playlists, Fila,
  Importar e Configurações, com páginas de álbum, artista e playlist e busca
  instantânea.
- **Grade ou lista:** veja álbuns e artistas como capas ou em lista, com capas
  quadradas ou redondas.
- **Visualização expandida "Tocando agora"** com uma capa grande e a fila.
- **Ordenação:** a visualização Músicas e as páginas de playlist ordenam por
  título, artista, álbum, data de adição ou duração, ou mantêm a sua própria
  ordem: arraste as músicas para organizá-las (a playlist guarda a nova ordem).
- **Transição suave:** o final de uma música pode se misturar com o começo da
  próxima. Ative nas Configurações e escolha a duração, de 1 a 12 segundos. As
  músicas seguidas do mesmo álbum tocam sem se misturar.
- **Suas próprias playlists:** crie uma na visualização Playlists, ou adicione
  qualquer música com o botão **+** dela (o botão de fila ao lado a adiciona à
  fila). Um aviso curto confirma para onde ela foi.
- **Renomeie músicas, álbuns e playlists** com o botão de lápis. Os nomes de
  músicas e álbuns são gravados nas tags dos arquivos de música, então outros
  players também os veem; a música que está tocando tem o arquivo atualizado
  assim que parar.
- **Playlists com capas personalizadas.**
- **Teclas de mídia** e o overlay de mídia do Windows (tocar, pausar, próxima,
  anterior).
- **Mini player:** deixe a janela pequena (até 300 x 240) e ela vira um player
  compacto com a capa, a música, o progresso e os controles.
- **Overlay na área de trabalho:** uma janela pequena por cima de todos os
  outros apps com a música que está tocando, em um canto ou onde você a
  arrastar, com opacidade própria, modo de clique através dela e um atalho
  global (`Ctrl` + `Alt` + `O` por padrão). A aparência é uma skin que você
  pode trocar ou criar (veja abaixo).
- **Português do Brasil, inglês e espanhol:** escolha o idioma nas
  Configurações, ou deixe seguir o do
  Windows.
- **Aparência:** quatro esquemas de cores (Escuro por padrão, Índigo, Claro
  e Preto), uma cor de destaque e uma cor dos controles à
  sua escolha (de uma paleta ou como um código `#rrggbb`) e uma barra de título
  personalizada nas cores do tema.
- A sessão (fila, música, posição e volume) é salva e restaurada na próxima vez
  que você abrir o app.

### Atalhos de teclado

| Tecla | Ação |
| --- | --- |
| `Space` | Tocar / pausar |
| `Ctrl` + `→` | Próxima música |
| `Ctrl` + `←` | Música anterior |
| `Esc` | Fechar a visualização expandida ou a página aberta |
| Clique duplo na barra de título | Maximizar / restaurar |

## Overlay na área de trabalho

Uma janela pequena que fica por cima de todos os outros apps (um jogo, um
vídeo, seu navegador) e mostra a música que está tocando. Ative em
**Configurações > Overlay na área de trabalho** e depois mostre ou esconda com `Ctrl` + `Alt` + `O`. Arraste para qualquer lugar
ou encaixe em um canto, ajuste a opacidade e ative o clique através dela para
que nunca atrapalhe.

A aparência é uma **skin**. Duas vêm com o app:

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

Qualquer pessoa pode criar uma. Não há nada para instalar ou compilar:

1. Abra `%APPDATA%\SavePoint\overlays` (cole na barra de endereços do
   Explorador de Arquivos).
2. Copie a pasta `save-point` ou `minimal` e dê um novo nome à cópia, por
   exemplo `neon`.
3. Edite `neon\overlay.slint`, um arquivo de texto curto na linguagem
   [Slint](https://slint.dev): cores, tamanhos, fontes e layout.
4. Em **Configurações > Overlay na área de trabalho**, clique em **Configurar**,
   depois em **Recarregar**, e escolha `neon`.

O arquivo `AGENTS.md` nessa pasta tem as regras e os dados que uma skin recebe
(título, artista, álbum, capa, progresso e tempos). Você também pode entregá-lo
a um agente de IA e pedir: "Leia o AGENTS.md e faça uma skin que pareça com X".
Se uma skin tiver um erro, o app mostra o arquivo, a linha e o problema, e
enquanto isso o overlay mantém a skin padrão. Para recuperar uma skin incluída
depois de editá-la, apague a pasta dela e reinicie o Save Point.

### Importar, excluir e compartilhar

Em **Configurações > Overlay na área de trabalho > Configurar**, **Importar**
adiciona skins de um `.zip`, um `.html` ou um `overlay.slint`. Para adicionar uma
pasta inteira, cole-a com **Abrir pasta** e clique em **Recarregar**. Nada do que você já tem é substituído.
**Excluir** envia a skin escolhida para a Lixeira; as que vêm com o app não
podem ser excluídas.

Fez uma de que gostou? Compartilhe a pasta dela em um `.zip` no
[Discord](https://discord.gg/Vw9HrA229u), ou encontre mais lá.

## Importação de playlists do YouTube (opcional)

A seção **Importar** transforma uma playlist do YouTube ou do YouTube
Music em músicas locais: ela mantém o melhor áudio disponível sem recodificar,
limpa títulos e tags, adiciona uma capa quadrada, preserva a ordem original e
pula as músicas que você já tem.

Isso usa três programas externos gratuitos: `yt-dlp`, `ffmpeg` e `Deno` (o
runtime de JavaScript que as versões recentes do `yt-dlp` precisam para ler o
YouTube). O instalador os configura para você com o `winget` e atualiza um
`yt-dlp` que você já tenha. Se essa etapa falhou (por exemplo, sem internet
durante a instalação), a seção Importar diz o que está faltando, e você pode
instalá-los em um terminal (PowerShell):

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
falha em todos os downloads com `HTTP Error 403: Forbidden`. Quando isso
acontece, a seção Importar oferece **Reparar agora**, que atualiza o
`yt-dlp` e instala o `Deno` se ele estiver faltando.

O app os encontra sozinho. Se eles estiverem em uma pasta incomum, defina os
caminhos no `config.toml` (`ytdlp_path` e `ffmpeg_path`, na seção `[import]`).
Eles só rodam enquanto você importa. O app nunca faz streaming de nada: tudo o
que ele toca é um arquivo no seu PC.

Importe apenas conteúdo que você tem o direito de baixar.

## Onde seus dados ficam

| O quê | Onde |
| --- | --- |
| Configurações (`config.toml`) | `%APPDATA%\SavePoint` |
| Skins do overlay na área de trabalho | `%APPDATA%\SavePoint\overlays` |
| Biblioteca, favoritos, playlists, sessão e log | `%LOCALAPPDATA%\SavePoint` |
| Músicas importadas | `Music\Imports` (pode ser alterado na seção Importar) |

Se você usou uma versão anterior chamada "Music Player", o app move seus dados
das antigas pastas `MusicPlayer` na primeira vez que iniciar.

O app nunca modifica seus arquivos de música, exceto para limpar as tags das
músicas que ele mesmo importou.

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

Para gerar o instalador, instale o [cargo-packager] uma vez e depois execute-o
a partir do crate do app. O instalador vai para `target\release\`.

```powershell
cargo install cargo-packager --locked
```

```powershell
cd crates\app
```

```powershell
cargo packager --release
```

Rode os testes com `cargo test --workspace`.

[cargo-packager]: https://github.com/crabnebula-dev/cargo-packager

### Estrutura do projeto

| Pasta | Conteúdo |
| --- | --- |
| `crates/core` | Lógica sem UI: áudio, biblioteca (SQLite), fila, importador, configurações. |
| `crates/app` | O app: UI em Slint (`ui/`), pontes para o core (`src/`), traduções (`lang/`), ícone e configurações do instalador. |
| `docs/screenshots` | As imagens deste README. |
| `crates/app/ui/theme.slint` | Todas as cores, tamanhos e tempos da interface. |

## Branches

- `main`: o player mais um overlay "Now playing" para o OBS (mostra em uma
  transmissão a música que está tocando).
- `without-obs` (esta branch): só o player, sem o overlay do OBS.

## Créditos

Feito com ❤️ por [chaska](https://github.com/chaska-dev).

O logotipo é `crates/app/assets/logo.svg`; os ícones PNG e ICO são exportados
dele. A interface é construída com [Slint](https://slint.dev) sob sua licença
livre de royalties (é por isso que as Configurações mostram o selo "Made with Slint").
Decodificação de áudio por
[Symphonia](https://github.com/pdeljanov/Symphonia).

## Licença

[MIT](LICENSE): você pode usar, copiar, modificar e distribuir o código
livremente, desde que o aviso de copyright seja mantido.
