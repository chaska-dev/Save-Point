//! Update check: asks GitHub which release is the latest, downloads its
//! installer and starts it.
//!
//! Runs only when the user asks from Settings: nothing is sent at startup or
//! in the background. The network work goes through the `curl` that ships
//! with Windows 10 and 11, so the app needs no HTTP or TLS dependency. No
//! JSON either: `releases/latest` answers with a redirect to the tag of the
//! newest release, and installers follow a fixed naming scheme.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// GitHub repository that publishes the releases.
pub const REPOSITORY: &str = "chaska-dev/Save-Point";

/// End of this build's installer name (`SavePoint-<version>-<suffix>`).
/// The `main-obs` branch builds the installer with the OBS overlay.
pub const INSTALLER_SUFFIX: &str = "obs-setup.exe";

/// Longest time for the version check, in seconds.
const CHECK_TIMEOUT_SECS: &str = "20";
/// Longest time for the download, in seconds.
const DOWNLOAD_TIMEOUT_SECS: &str = "900";
/// Smallest believable installer: anything shorter is an error page.
const MIN_INSTALLER_BYTES: u64 = 1024 * 1024;

/// Windows: start curl without a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug)]
pub enum UpdateError {
    /// curl could not be started.
    NoCurl(std::io::Error),
    /// curl ran and failed (no network, timeout, HTTP error...).
    Network(String),
    /// GitHub answered, but not with a release tag.
    UnexpectedAnswer(String),
    /// The downloaded file is not an installer.
    BadDownload,
    Io(std::io::Error),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCurl(e) => write!(f, "cannot run curl: {e}"),
            Self::Network(message) => f.write_str(message),
            Self::UnexpectedAnswer(answer) => write!(f, "unexpected answer: {answer}"),
            Self::BadDownload => f.write_str("the download is not an installer"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// Page that redirects to the newest release.
pub fn latest_release_url() -> String {
    format!("https://github.com/{REPOSITORY}/releases/latest")
}

/// Page of one release, for the "see what's new" link.
pub fn release_page_url(version: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/tag/v{version}")
}

/// Download link of this build's installer for `version`.
pub fn installer_url(version: &str) -> String {
    format!(
        "https://github.com/{REPOSITORY}/releases/download/v{version}/{}",
        installer_name(version)
    )
}

pub fn installer_name(version: &str) -> String {
    format!("SavePoint-{version}-{INSTALLER_SUFFIX}")
}

/// Version in a release URL: `.../releases/tag/v0.2.3` gives `0.2.3`.
pub fn version_from_release_url(url: &str) -> Option<String> {
    let tag = url
        .trim()
        .trim_end_matches('/')
        .rsplit_once("/releases/tag/")?
        .1;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    parse_version(version).map(|_| version.to_owned())
}

/// `major.minor.patch` as numbers; anything else is rejected.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.').map(|part| part.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// Whether `candidate` is a later version than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// Asks GitHub for the newest release and returns its version.
pub fn latest_version() -> Result<String, UpdateError> {
    let url = latest_release_url();
    let answer = run_curl(&[
        "--silent",
        "--show-error",
        "--max-time",
        CHECK_TIMEOUT_SECS,
        "--output",
        null_device(),
        "--write-out",
        "%{redirect_url}",
        &url,
    ])?;
    version_from_release_url(&answer).ok_or(UpdateError::UnexpectedAnswer(answer))
}

/// Downloads the installer of `version` into `folder` and returns its path.
pub fn download_installer(version: &str, folder: &Path) -> Result<PathBuf, UpdateError> {
    std::fs::create_dir_all(folder).map_err(UpdateError::Io)?;
    let target = folder.join(installer_name(version));
    let partial = target.with_extension("part");
    let result = run_curl(&[
        "--silent",
        "--show-error",
        "--fail",
        "--location",
        "--max-time",
        DOWNLOAD_TIMEOUT_SECS,
        "--output",
        &partial.to_string_lossy(),
        &installer_url(version),
    ])
    .and_then(|_| check_installer(&partial))
    .and_then(|()| std::fs::rename(&partial, &target).map_err(UpdateError::Io));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map(|()| target)
}

/// Starts the installer in passive mode: it shows only its progress, skips
/// every question (the update keeps the current folder, library and
/// settings) and opens the app again when it is done.
pub fn start_installer(installer: &Path) -> Result<(), UpdateError> {
    Command::new(installer)
        .args(["/P", "/R"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(UpdateError::Io)
}

/// A Windows program starts with "MZ"; an HTML error page does not.
fn check_installer(path: &Path) -> Result<(), UpdateError> {
    use std::io::Read;
    let size = std::fs::metadata(path).map_err(UpdateError::Io)?.len();
    let mut magic = [0u8; 2];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .map_err(UpdateError::Io)?;
    if size < MIN_INSTALLER_BYTES || &magic != b"MZ" {
        return Err(UpdateError::BadDownload);
    }
    Ok(())
}

/// Runs curl and returns what it printed on stdout.
fn run_curl(args: &[&str]) -> Result<String, UpdateError> {
    let mut command = Command::new(curl_program());
    command.args(args).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().map_err(UpdateError::NoCurl)?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(UpdateError::Network(if message.is_empty() {
            format!("curl exited with {}", output.status)
        } else {
            message
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The system's own curl, by full path so that no other `curl.exe` on the
/// PATH or in the working folder is picked up.
fn curl_program() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("SystemRoot") {
            return Path::new(&root).join("System32").join("curl.exe");
        }
        PathBuf::from("curl.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("curl")
    }
}

fn null_device() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comes_from_the_release_tag() {
        let url = "https://github.com/chaska-dev/Save-Point/releases/tag/v0.2.3";
        assert_eq!(version_from_release_url(url).as_deref(), Some("0.2.3"));
        assert_eq!(
            version_from_release_url(&format!("{url}/\n")).as_deref(),
            Some("0.2.3")
        );
    }

    #[test]
    fn other_answers_are_rejected() {
        assert_eq!(version_from_release_url(""), None);
        assert_eq!(
            version_from_release_url("https://github.com/chaska-dev/Save-Point/releases"),
            None
        );
        assert_eq!(
            version_from_release_url("https://x/releases/tag/nightly"),
            None
        );
        assert_eq!(
            version_from_release_url("https://x/releases/tag/v1.2"),
            None
        );
        assert_eq!(
            version_from_release_url("https://x/releases/tag/v1.2.3.4"),
            None
        );
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.2.3", "0.2.2"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.2.2", "0.2.2"));
        assert!(!is_newer("0.2.1", "0.2.2"));
        assert!(!is_newer("garbage", "0.2.2"));
    }

    #[test]
    fn installer_link_follows_the_release_naming() {
        assert_eq!(
            installer_url("0.2.3"),
            format!(
                "https://github.com/{REPOSITORY}/releases/download/v0.2.3/SavePoint-0.2.3-{INSTALLER_SUFFIX}"
            )
        );
    }

    #[test]
    fn error_pages_are_not_installers() {
        let dir =
            std::env::temp_dir().join(format!("savepoint-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.part");
        std::fs::write(&page, b"<!DOCTYPE html>Not Found").unwrap();
        assert!(matches!(
            check_installer(&page),
            Err(UpdateError::BadDownload)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
