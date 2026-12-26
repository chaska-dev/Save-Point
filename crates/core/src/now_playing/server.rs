//! Serves the overlay folder to OBS on another PC of the home network.
//!
//! Off unless the user asks for it: without it nothing here runs and no port
//! is open. It is a small read-only HTTP server on the standard library:
//!
//! - it only answers `GET` and `HEAD`, only for files inside the folder, and
//!   only for the kinds of file an overlay is made of;
//! - it only talks to private addresses (this PC and its local network);
//! - it sleeps in the operating system until a request arrives.
//!
//! The overlays need no change. They compare the times in the files with
//! their own clock, and two PCs rarely agree on the time, so `at_ms` is moved
//! to the reader's clock on the way out (see [`to_reader_clock`]).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::{JSON_FILE, SOUND_FILE, state_json, wall_clock_ms};

/// Port used unless the config file says another one.
pub const DEFAULT_PORT: u16 = 8974;

/// Connections served at once. A Browser source keeps one or two open.
const MAX_CONNECTIONS: usize = 32;
/// An idle connection is closed after this long. Overlays ask every second.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest request accepted, headers included.
const MAX_REQUEST_BYTES: u64 = 16 * 1024;
/// Largest file served.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// How long [`Server::finish`] waits for the overlays to ask once more, a
/// little over the second they take.
const GOODBYE: Duration = Duration::from_millis(1300);
/// Attempts at reading a file that is being replaced at that moment.
const READ_ATTEMPTS: u32 = 4;
const READ_RETRY_DELAY: Duration = Duration::from_millis(5);

/// What an overlay is made of, with its content type. Nothing else in the
/// folder is served.
const KINDS: &[(&str, &str)] = &[
    ("html", "text/html; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("json", "application/json; charset=utf-8"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
];

struct Shared {
    folder: PathBuf,
    /// Set when the server stops: open connections are told that nothing
    /// plays, then closed.
    closing: AtomicBool,
    connections: AtomicUsize,
}

/// The running server. Dropping it closes the port.
pub struct Server {
    shared: Arc<Shared>,
    port: u16,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Opens `port` (0: any free one) and serves `folder` from it.
    pub fn start(folder: PathBuf, port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            folder,
            closing: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
        });
        let for_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("obs-server".into())
            .spawn(move || accept(&listener, &for_thread))?;
        Ok(Self {
            shared,
            port,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Closes the port, then gives the overlays a moment to learn that
    /// nothing plays any more: one that cannot reach the player keeps showing
    /// the last song. For when the program is about to end.
    pub fn finish(mut self) {
        self.close();
        let end = Instant::now() + GOODBYE;
        while self.shared.connections.load(Ordering::Acquire) > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn close(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        self.shared.closing.store(true, Ordering::Release);
        // The thread sleeps until someone connects.
        let local = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        match TcpStream::connect_timeout(&local, Duration::from_secs(1)) {
            Ok(_) => {
                if thread.join().is_err() {
                    log::warn!("the OBS server stopped with a panic");
                }
            }
            Err(e) => log::warn!("cannot wake the OBS server to stop it: {e}"),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.close();
    }
}

/// This PC's addresses in its local networks: a PC on cable and Wi-Fi has
/// one in each, and only the user knows which one the other PC is on. The one
/// the system uses by default comes first. Empty without a network.
pub fn local_addresses() -> Vec<Ipv4Addr> {
    // On Windows an empty name stands for every address of this PC. Elsewhere
    // it is an error, and the default address is enough.
    let all = ("", 0_u16)
        .to_socket_addrs()
        .into_iter()
        .flatten()
        .map(|address| address.ip());
    usable_addresses(default_address(), all)
}

/// `default`, then the rest of `all` in order, without repeats or addresses
/// another PC cannot use.
fn usable_addresses(default: Option<Ipv4Addr>, all: impl Iterator<Item = IpAddr>) -> Vec<Ipv4Addr> {
    let mut rest: Vec<Ipv4Addr> = all
        .filter_map(|ip| match ip {
            IpAddr::V4(ip) if ip.is_private() && Some(ip) != default => Some(ip),
            _ => None,
        })
        .collect();
    rest.sort_unstable();
    rest.dedup();
    let default = default.filter(Ipv4Addr::is_private);
    default.into_iter().chain(rest).collect()
}

fn default_address() -> Option<Ipv4Addr> {
    // Connecting a UDP socket sends nothing: it only makes the system pick
    // the network card it would use. The address is one reserved for examples.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Address of the overlay `file`, to paste into OBS on the other PC.
pub fn overlay_url(address: Ipv4Addr, port: u16, file: &str) -> String {
    let mut url = format!("http://{address}:{port}/");
    for byte in file.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

fn accept(listener: &TcpListener, shared: &Arc<Shared>) {
    loop {
        let accepted = listener.accept();
        if shared.closing.load(Ordering::Acquire) {
            return;
        }
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(e) => {
                log::debug!("OBS server: {e}");
                // Do not spin if the error stays.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        if !is_local(peer.ip()) {
            log::warn!(
                "OBS server: refused {}, not in the local network",
                peer.ip()
            );
            continue;
        }
        if shared.connections.load(Ordering::Acquire) >= MAX_CONNECTIONS {
            continue;
        }
        let guard = Connection::open(shared.clone());
        let spawned = std::thread::Builder::new()
            .name("obs-client".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                if let Err(e) = serve(&stream, &guard.0) {
                    log::debug!("OBS server: {e}");
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot answer OBS: {e}");
        }
    }
}

/// Counts an open connection for as long as it lives.
struct Connection(Arc<Shared>);

impl Connection {
    fn open(shared: Arc<Shared>) -> Self {
        shared.connections.fetch_add(1, Ordering::AcqRel);
        Self(shared)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::AcqRel);
    }
}

fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(_) => false,
    }
}

/// Answers the requests of one connection until it closes or goes idle.
fn serve(stream: &TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_read_timeout(Some(IDLE_TIMEOUT))?;
    stream.set_write_timeout(Some(IDLE_TIMEOUT))?;
    stream.set_nodelay(true)?;
    let mut reader = BufReader::new(stream);
    while let Some(request) = read_request(&mut reader)? {
        let closing = shared.closing.load(Ordering::Acquire);
        let keep = request.keep_alive && !closing;
        let reply = if closing {
            goodbye(&request)
        } else {
            answer(&request, &shared.folder)
        };
        send(stream, &request, &reply, keep)?;
        if !keep {
            break;
        }
    }
    Ok(())
}

struct Request {
    method: String,
    /// Path and query, as sent.
    target: String,
    keep_alive: bool,
}

/// Reads one request; `None` when the other side closed the connection.
fn read_request(reader: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut reader = reader.take(MAX_REQUEST_BYTES);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut words = line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (words.next(), words.next(), words.next())
    else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let (method, target) = (method.to_owned(), target.to_owned());
    let mut keep_alive = version == "HTTP/1.1";
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            // Cut off, or too long.
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("connection") && value.eq_ignore_ascii_case("close") {
            keep_alive = false;
        }
        // A body is never read, so what follows it could not be told apart.
        if name.eq_ignore_ascii_case("transfer-encoding")
            || (name.eq_ignore_ascii_case("content-length") && value != "0")
        {
            keep_alive = false;
        }
    }
    Ok(Some(Request {
        method,
        target,
        keep_alive,
    }))
}

struct Reply {
    status: &'static str,
    kind: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn error(status: &'static str) -> Self {
        Self {
            status,
            kind: "text/plain; charset=utf-8",
            body: status.into(),
        }
    }
}

fn answer(request: &Request, folder: &Path) -> Reply {
    if request.method != "GET" && request.method != "HEAD" {
        return Reply::error("405 Method Not Allowed");
    }
    let (path, query) = split_target(&request.target);
    let Some((file, kind)) = find(folder, path) else {
        return Reply::error("404 Not Found");
    };
    let mut body = match read_file(&file) {
        Ok(body) => body,
        Err(e) => {
            log::debug!("OBS server: cannot read {}: {e}", file.display());
            return Reply::error("404 Not Found");
        }
    };
    if (is_file(path, JSON_FILE) || is_file(path, SOUND_FILE))
        && let Some(reader_ms) = reader_clock(query)
        && let Ok(json) = std::str::from_utf8(&body)
    {
        body = to_reader_clock(json, reader_ms, wall_clock_ms()).into_bytes();
    }
    Reply {
        status: "200 OK",
        kind,
        body,
    }
}

/// The answer while the server stops: nothing plays.
fn goodbye(request: &Request) -> Reply {
    if is_file(split_target(&request.target).0, JSON_FILE) {
        Reply {
            status: "200 OK",
            kind: "application/json; charset=utf-8",
            body: state_json(None, "", false, None, false, wall_clock_ms()).into_bytes(),
        }
    } else {
        Reply::error("503 Service Unavailable")
    }
}

fn send(mut stream: &TcpStream, request: &Request, reply: &Reply, keep: bool) -> io::Result<()> {
    let mut out = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: {}\r\n\r\n",
        reply.status,
        reply.kind,
        reply.body.len(),
        if keep { "keep-alive" } else { "close" },
    )
    .into_bytes();
    if request.method != "HEAD" {
        out.extend_from_slice(&reply.body);
    }
    stream.write_all(&out)
}

fn split_target(target: &str) -> (&str, &str) {
    target.split_once('?').unwrap_or((target, ""))
}

fn is_file(path: &str, name: &str) -> bool {
    path.strip_prefix('/') == Some(name)
}

/// The file a request asks for and its content type, or `None` when there is
/// no such file or it is not one to serve.
fn find(folder: &Path, path: &str) -> Option<(PathBuf, &'static str)> {
    let path = percent_decode(path.strip_prefix('/')?)?;
    let mut file = folder.to_path_buf();
    for part in path.split('/') {
        // Hidden files, "..", drive letters and other streams of a file.
        if part.is_empty() || part.starts_with('.') || part.contains(['\\', ':', '\0']) {
            return None;
        }
        file.push(part);
    }
    let extension = file.extension()?.to_str()?;
    let (_, kind) = KINDS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension))?;
    // A link may still lead out of the folder.
    let real = file.canonicalize().ok()?;
    let inside = real.starts_with(folder.canonicalize().ok()?);
    (inside && real.is_file()).then_some((real, *kind))
}

/// Reads a file the player may be replacing at this moment.
fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut attempt = 1;
    loop {
        let result = std::fs::File::open(path).and_then(|file| {
            if file.metadata()?.len() > MAX_FILE_BYTES {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            let mut bytes = Vec::new();
            file.take(MAX_FILE_BYTES).read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        match result {
            Err(e) if attempt < READ_ATTEMPTS && e.kind() != io::ErrorKind::FileTooLarge => {
                attempt += 1;
                std::thread::sleep(READ_RETRY_DELAY);
            }
            result => return result,
        }
    }
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            out.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

/// The reader's own time, which overlays send as `?t=<ms>`.
fn reader_clock(query: &str) -> Option<u64> {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("t="))
        .and_then(|value| value.parse().ok())
}

/// Moves `at_ms` from this PC's clock to the reader's, so the progress bar
/// is right, and the sound does not look old, when their clocks differ.
fn to_reader_clock(json: &str, reader_ms: u64, now_ms: u64) -> String {
    const FIELD: &str = "\"at_ms\":";
    // The last one: a song title cannot hold it, as its quotes are escaped.
    let Some(start) = json.rfind(FIELD).map(|at| at + FIELD.len()) else {
        return json.to_owned();
    };
    let digits = json[start..]
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(json.len() - start);
    let (value, rest) = json[start..].split_at(digits);
    let Ok(at_ms) = value.parse::<u64>() else {
        return json.to_owned();
    };
    let age = now_ms.saturating_sub(at_ms);
    format!("{}{}{rest}", &json[..start], reader_ms.saturating_sub(age))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::now_playing::{NowPlaying, NowPlayingWriter, Timing};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("obs-server-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn connect(server: &Server) -> BufReader<TcpStream> {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        BufReader::new(stream)
    }

    /// Sends one request on an open connection; returns the head and body.
    fn ask(connection: &mut BufReader<TcpStream>, method: &str, target: &str) -> (String, Vec<u8>) {
        let request = format!("{method} {target} HTTP/1.1\r\nHost: test\r\n\r\n");
        connection
            .get_mut()
            .write_all(request.as_bytes())
            .expect("send");
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert_ne!(connection.read_line(&mut head).expect("head"), 0, "closed");
        }
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .and_then(|value| value.parse().ok())
            .expect("length");
        let mut body = vec![0; if method == "HEAD" { 0 } else { length }];
        connection.read_exact(&mut body).expect("body");
        (head, body)
    }

    fn status(server: &Server, target: &str) -> String {
        let (head, _) = ask(&mut connect(server), "GET", target);
        head[9..12].to_owned()
    }

    #[test]
    fn serves_the_overlay_and_its_data_on_one_connection() {
        let dir = temp_dir("serves");
        let mut writer = NowPlayingWriter::new(dir.clone());
        writer.install_widgets(false).expect("widgets");
        let song = NowPlaying {
            title: "Lluvia de Neón".into(),
            ..NowPlaying::default()
        };
        writer.write(Some(&song), "", None).expect("write");
        let server = Server::start(dir, 0).expect("start");
        let mut connection = connect(&server);

        let (head, body) = ask(&mut connection, "GET", "/widget.html");
        assert!(head.starts_with("HTTP/1.1 200 OK"));
        assert!(head.contains("Content-Type: text/html"));
        assert_eq!(body, crate::now_playing::WIDGET_HTML.as_bytes());

        let (_, body) = ask(&mut connection, "GET", "/nowplaying.json?t=5");
        assert!(
            String::from_utf8(body)
                .expect("utf-8")
                .contains("Lluvia de Neón")
        );

        let (head, body) = ask(&mut connection, "HEAD", "/cover.png?v=1");
        assert!(head.contains("Content-Type: image/png"));
        assert!(body.is_empty());

        let (head, _) = ask(&mut connection, "POST", "/widget.html");
        assert!(head.starts_with("HTTP/1.1 405"));
    }

    #[test]
    fn only_overlay_files_inside_the_folder_are_served() {
        let root = temp_dir("inside");
        let dir = root.join("obs");
        std::fs::create_dir_all(dir.join("mine")).expect("folder");
        std::fs::write(root.join("secret.json"), "{}").expect("write");
        std::fs::write(dir.join("notes.txt"), "x").expect("write");
        std::fs::write(dir.join(".hidden.html"), "x").expect("write");
        std::fs::write(dir.join("mi overlay.html"), "x").expect("write");
        std::fs::write(dir.join("mine/leaf.PNG"), "x").expect("write");
        let server = Server::start(dir, 0).expect("start");
        assert_eq!(status(&server, "/mi%20overlay.html"), "200");
        assert_eq!(status(&server, "/mine/leaf.PNG"), "200");
        for target in [
            "/",
            "/mine",
            "/missing.html",
            "/notes.txt",
            "/.hidden.html",
            "/../secret.json",
            "/%2e%2e/secret.json",
            "/mine/..%2f..%2fsecret.json",
            "/..%5csecret.json",
            "//etc/x.json",
            "/%zz.html",
        ] {
            assert_eq!(status(&server, target), "404", "{target}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_folder_are_not_followed() {
        let root = temp_dir("links");
        let dir = root.join("obs");
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(root.join("secret.json"), "{}").expect("write");
        std::os::unix::fs::symlink(root.join("secret.json"), dir.join("a.json")).expect("link");
        let server = Server::start(dir, 0).expect("start");
        assert_eq!(status(&server, "/a.json"), "404");
    }

    #[test]
    fn times_move_to_the_clock_of_the_reader() {
        // Written 2 s ago here; the reader's clock is far behind.
        let json = r#"{"title":"\"at_ms\":7","at_ms":10000,"sound":false}"#;
        assert_eq!(
            to_reader_clock(json, 5000, 12000),
            r#"{"title":"\"at_ms\":7","at_ms":3000,"sound":false}"#
        );
        // sound.json ends with it.
        assert_eq!(
            to_reader_clock(r#"{"at_ms":10000}"#, 90000, 10040),
            r#"{"at_ms":89960}"#
        );
        assert_eq!(to_reader_clock("{}", 1, 2), "{}");
        assert_eq!(reader_clock("t=123"), Some(123));
        assert_eq!(reader_clock("v=1&t=9"), Some(9));
        assert_eq!(reader_clock("t=x"), None);
    }

    #[test]
    fn stopping_hides_the_song_and_frees_the_port() {
        let dir = temp_dir("stop");
        let mut writer = NowPlayingWriter::new(dir.clone());
        let song = NowPlaying {
            title: "Intro".into(),
            ..NowPlaying::default()
        };
        writer
            .write(Some(&song), "", Some(&Timing::default()))
            .expect("write");
        let server = Server::start(dir.clone(), 0).expect("start");
        let port = server.port();
        let mut connection = connect(&server);
        let (_, body) = ask(&mut connection, "GET", "/nowplaying.json");
        assert!(body.starts_with(b"{\"visible\":true"));

        drop(server);
        let (head, body) = ask(&mut connection, "GET", "/nowplaying.json");
        assert!(body.starts_with(b"{\"visible\":false"));
        assert!(head.contains("Connection: close"));
        drop(connection);
        // At once, as when the user turns it off and on again.
        Server::start(dir, port).expect("start again").finish();
    }

    #[test]
    fn a_port_in_use_is_an_error() {
        let dir = temp_dir("port");
        let server = Server::start(dir.clone(), 0).expect("start");
        assert!(Server::start(dir, server.port()).is_err());
    }

    #[test]
    fn only_the_local_network_is_answered() {
        for ip in ["127.0.0.1", "192.168.1.20", "10.0.0.4", "169.254.3.3"] {
            assert!(is_local(ip.parse().expect("ip")), "{ip}");
        }
        for ip in ["8.8.8.8", "203.0.113.9", "2001:db8::1"] {
            assert!(!is_local(ip.parse().expect("ip")), "{ip}");
        }
    }

    #[test]
    fn every_network_of_this_pc_is_offered_once() {
        let ip = |text: &str| text.parse::<IpAddr>().expect("ip");
        let cable = Ipv4Addr::new(192, 168, 1, 6);
        let wifi = Ipv4Addr::new(192, 168, 4, 41);
        let all = [
            ip("fe80::1"),
            ip("192.168.4.41"),
            ip("127.0.0.1"),
            ip("169.254.8.8"),
            ip("192.168.1.6"),
            ip("192.168.4.41"),
        ];
        assert_eq!(
            usable_addresses(Some(cable), all.into_iter()),
            [cable, wifi]
        );
        assert_eq!(usable_addresses(Some(wifi), all.into_iter()), [wifi, cable]);
        assert!(usable_addresses(None, std::iter::empty()).is_empty());
    }

    #[test]
    fn addresses_are_escaped() {
        assert_eq!(
            overlay_url(Ipv4Addr::new(192, 168, 1, 20), 8974, "mi canción.html"),
            "http://192.168.1.20:8974/mi%20canci%C3%B3n.html"
        );
    }
}
