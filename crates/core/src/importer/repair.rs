//! Repairs the downloader when YouTube starts refusing it (HTTP 403): updates
//! yt-dlp and installs Deno, the JavaScript runtime recent yt-dlp versions
//! need to read YouTube's protected streams.
//!
//! Runs only when the user presses Repair; nothing here runs otherwise.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::tools::{self, DENO};

/// Command the user can run to install Deno on Windows.
pub const DENO_INSTALL_HINT: &str = "winget install DenoLand.Deno";

/// Command the user can run to update yt-dlp on Windows.
pub const YTDLP_UPDATE_HINT: &str = "winget upgrade yt-dlp.yt-dlp";

/// Longest a single repair step may run before it is stopped.
const STEP_TIMEOUT: Duration = Duration::from_secs(600);

/// How often a running step is checked.
const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// winget exit codes that mean "nothing to do": no newer version, or the
/// package is already installed.
const WINGET_NO_UPDATE: i32 = 0x8A15_002B_u32 as i32;
const WINGET_ALREADY_INSTALLED: i32 = 0x8A15_0061_u32 as i32;

/// Options every winget call gets so it never waits for input.
const WINGET_QUIET: &[&str] = &[
    "--exact",
    "--source",
    "winget",
    "--silent",
    "--disable-interactivity",
    "--accept-package-agreements",
    "--accept-source-agreements",
];

/// Windows: start child processes without a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Step being worked on, reported before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairStep {
    UpdatingYtdlp,
    InstallingDeno,
}

/// What a successful repair changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RepairReport {
    /// Deno was missing and is now installed.
    pub deno_installed: bool,
}

/// Updates yt-dlp (its own updater first, winget when that fails) and
/// installs Deno when it is missing. Blocks until done; call it from a
/// worker thread. The error names the step that failed and the command
/// the user can run instead.
pub fn repair(ytdlp: &Path, mut on_step: impl FnMut(RepairStep)) -> Result<RepairReport, String> {
    on_step(RepairStep::UpdatingYtdlp);
    update_ytdlp(ytdlp)?;

    let mut report = RepairReport::default();
    if tools::find_tool(DENO, None).is_none() {
        on_step(RepairStep::InstallingDeno);
        install_deno()?;
        report.deno_installed = true;
    }
    Ok(report)
}

fn update_ytdlp(ytdlp: &Path) -> Result<(), String> {
    let self_update = run(ytdlp, &["-U"]);
    match self_update {
        Ok(output) if output.code == 0 => return Ok(()),
        Ok(output) => log::warn!("yt-dlp -U failed ({}): {}", output.code, output.last_line),
        Err(e) => log::warn!("yt-dlp -U failed: {e}"),
    }
    if !cfg!(windows) {
        return Err("yt-dlp could not update itself".into());
    }
    let mut args = vec!["upgrade", "--id", "yt-dlp.yt-dlp"];
    args.extend_from_slice(WINGET_QUIET);
    winget(&args, YTDLP_UPDATE_HINT)
}

fn install_deno() -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Deno is missing. Install it from deno.com".into());
    }
    let mut args = vec!["install", "--id", "DenoLand.Deno"];
    args.extend_from_slice(WINGET_QUIET);
    winget(&args, DENO_INSTALL_HINT)
}

/// Runs winget; `hint` is the command offered to the user when it fails.
fn winget(args: &[&str], hint: &str) -> Result<(), String> {
    match run(Path::new("winget"), args) {
        Ok(output) if winget_succeeded(output.code) => Ok(()),
        Ok(output) => {
            log::warn!(
                "winget {} failed ({:#x}): {}",
                args[0],
                output.code,
                output.last_line
            );
            Err(format!("winget failed. Run: {hint}"))
        }
        Err(e) => {
            log::warn!("cannot run winget: {e}");
            Err(format!("winget is not available. Run: {hint}"))
        }
    }
}

fn winget_succeeded(code: i32) -> bool {
    matches!(code, 0 | WINGET_NO_UPDATE | WINGET_ALREADY_INSTALLED)
}

struct Output {
    code: i32,
    /// Last non-empty output line, for the log.
    last_line: String,
}

/// Runs a program to the end (or until [`STEP_TIMEOUT`]) and collects its
/// output.
fn run(program: &Path, args: &[&str]) -> Result<Output, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
    let readers = [
        child.stdout.take().map(read_all),
        child.stderr.take().map(read_all),
    ];

    let status = wait(&mut child, STEP_TIMEOUT)?;
    let text: String = readers
        .into_iter()
        .flatten()
        .filter_map(|reader| reader.join().ok())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Output {
        code: status.unwrap_or(-1),
        last_line: last_line(&text),
    })
}

fn read_all(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Waits for the child; kills it after `timeout`. Returns its exit code.
fn wait(child: &mut Child, timeout: Duration) -> Result<Option<i32>, String> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code()),
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out".into());
            }
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Last non-empty line, with winget's spinner characters and carriage
/// returns removed.
fn last_line(text: &str) -> String {
    text.rsplit(['\n', '\r'])
        .map(|line| line.trim_matches(|c: char| c.is_whitespace() || "-\\|/".contains(c)))
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winget_nothing_to_do_counts_as_success() {
        assert!(winget_succeeded(0));
        assert!(winget_succeeded(WINGET_NO_UPDATE));
        assert!(winget_succeeded(WINGET_ALREADY_INSTALLED));
        assert!(!winget_succeeded(1));
        assert!(!winget_succeeded(-1));
    }

    #[test]
    fn last_line_skips_spinner_and_blank_lines() {
        assert_eq!(
            last_line("Found yt-dlp\r  - \r \\ \nSuccessfully installed\n\n"),
            "Successfully installed"
        );
        assert_eq!(last_line(""), "");
    }

    #[test]
    fn missing_program_is_an_error() {
        let missing = std::env::temp_dir()
            .join("music-core-tests")
            .join("no-such-program");
        assert!(run(&missing, &["-U"]).is_err());
    }
}
