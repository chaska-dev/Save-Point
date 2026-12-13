//! The line protocol spoken with yt-dlp: `--print` / `--progress-template`
//! templates that emit tagged, separator-delimited lines, and their parsers.
//!
//! Fields are separated by the ASCII unit separator, which never appears in
//! titles, so commas, tabs and quotes in song names are harmless.

use std::path::PathBuf;

use super::plan::PlaylistEntry;

/// Field separator inside protocol lines.
pub const SEPARATOR: char = '\u{1f}';

const ENTRY_TAG: &str = "MPXENTRY";
const START_TAG: &str = "MPXSTART";
const PROGRESS_TAG: &str = "MPXPROG";
const DONE_TAG: &str = "MPXDONE";

/// Builds a template line from a tag and yt-dlp output-template fields.
fn template(tag: &str, fields: &[&str]) -> String {
    let mut line = tag.to_string();
    for field in fields {
        line.push(SEPARATOR);
        line.push_str(field);
    }
    line
}

/// `--print` template listing one playlist entry (used with `--flat-playlist`).
pub fn entry_template() -> String {
    template(
        ENTRY_TAG,
        &[
            "%(id)s",
            "%(url,webpage_url|)s",
            "%(title)s",
            "%(uploader,channel|)s",
            "%(artist|)s",
            "%(duration|)s",
            "%(playlist_index|)s",
            "%(playlist_title|)s",
            "%(playlist_id|)s",
        ],
    )
}

/// `--print before_dl:` template announcing a download.
pub fn start_template() -> String {
    format!(
        "before_dl:{}",
        template(START_TAG, &["%(id)s", "%(title)s"])
    )
}

/// `--progress-template` for download progress.
pub fn progress_template() -> String {
    format!(
        "download:{}",
        template(
            PROGRESS_TAG,
            &[
                "%(info.id)s",
                "%(progress.downloaded_bytes|)s",
                "%(progress.total_bytes,progress.total_bytes_estimate|)s",
            ],
        )
    )
}

/// `--print after_move:` template reporting the finished file and metadata.
pub fn done_template() -> String {
    format!(
        "after_move:{}",
        template(
            DONE_TAG,
            &[
                "%(id)s",
                "%(filepath)s",
                "%(artist|)s",
                "%(track|)s",
                "%(album|)s",
                "%(title)s",
                "%(uploader,channel|)s",
                "%(release_year|)s",
                "%(upload_date|)s",
            ],
        )
    )
}

/// Metadata yt-dlp knows about a finished download.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DownloadedFile {
    pub id: String,
    pub path: PathBuf,
    pub artist: Option<String>,
    pub track: Option<String>,
    pub album: Option<String>,
    pub title: String,
    pub uploader: Option<String>,
    pub year: Option<i32>,
}

/// One understood line of yt-dlp output.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Entry(PlaylistEntry),
    Started { id: String, title: String },
    Progress { id: String, fraction: Option<f32> },
    Done(DownloadedFile),
    Error(String),
    Warning(String),
}

/// Parses one line of yt-dlp output (stdout or stderr). Unknown lines
/// return `None`.
pub fn parse_line(raw: &str) -> Option<Line> {
    let line = raw.trim_end_matches(['\r', '\n']);
    if let Some(message) = line.strip_prefix("ERROR:") {
        return Some(Line::Error(message.trim().to_string()));
    }
    if let Some(message) = line.strip_prefix("WARNING:") {
        return Some(Line::Warning(message.trim().to_string()));
    }
    let mut fields = line.split(SEPARATOR);
    let tag = fields.next()?;
    let fields: Vec<&str> = fields.collect();
    let field = |i: usize| fields.get(i).copied().unwrap_or_default().trim();
    let text = |i: usize| non_empty(field(i));
    match tag {
        ENTRY_TAG => Some(Line::Entry(PlaylistEntry {
            id: field(0).to_string(),
            url: field(1).to_string(),
            title: field(2).to_string(),
            uploader: text(3),
            artist: text(4),
            duration_secs: field(5)
                .parse::<f64>()
                .ok()
                .filter(|d| d.is_finite() && *d > 0.0),
            playlist_index: field(6).parse().ok(),
            playlist_title: text(7),
            playlist_id: text(8),
        })),
        START_TAG => Some(Line::Started {
            id: field(0).to_string(),
            title: field(1).to_string(),
        }),
        PROGRESS_TAG => {
            let done = field(1).parse::<f64>().ok();
            let total = field(2).parse::<f64>().ok().filter(|t| *t > 0.0);
            let fraction = done
                .zip(total)
                .map(|(done, total)| (done / total).clamp(0.0, 1.0) as f32);
            Some(Line::Progress {
                id: field(0).to_string(),
                fraction,
            })
        }
        DONE_TAG => Some(Line::Done(DownloadedFile {
            id: field(0).to_string(),
            path: PathBuf::from(field(1)),
            artist: text(2),
            track: text(3),
            album: text(4),
            title: field(5).to_string(),
            uploader: text(6),
            year: field(7)
                .parse()
                .ok()
                .or_else(|| field(8).get(..4).and_then(|y| y.parse().ok()))
                .filter(|y| *y > 0),
        })),
        _ => None,
    }
}

/// yt-dlp prints `NA` for missing fields that have no default.
fn non_empty(value: &str) -> Option<String> {
    (!value.is_empty() && value != "NA").then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(parts: &[&str]) -> String {
        parts.join(&SEPARATOR.to_string())
    }

    #[test]
    fn entry_lines_are_parsed() {
        let line = join(&[
            "MPXENTRY",
            "abc",
            "https://www.youtube.com/watch?v=abc",
            "Song, with \"quotes\"",
            "Channel",
            "",
            "213.0",
            "7",
            "My Playlist",
        ]);
        let Some(Line::Entry(entry)) = parse_line(&line) else {
            panic!("not an entry");
        };
        assert_eq!(entry.id, "abc");
        assert_eq!(entry.title, "Song, with \"quotes\"");
        assert_eq!(entry.uploader.as_deref(), Some("Channel"));
        assert_eq!(entry.artist, None);
        assert_eq!(entry.duration_secs, Some(213.0));
        assert_eq!(entry.playlist_index, Some(7));
        assert_eq!(entry.playlist_title.as_deref(), Some("My Playlist"));
    }

    #[test]
    fn progress_lines_give_fractions() {
        let line = join(&["MPXPROG", "abc", "500", "2000"]);
        assert_eq!(
            parse_line(&line),
            Some(Line::Progress {
                id: "abc".into(),
                fraction: Some(0.25)
            })
        );
        let unknown_total = join(&["MPXPROG", "abc", "500", "NA"]);
        assert!(matches!(
            parse_line(&unknown_total),
            Some(Line::Progress { fraction: None, .. })
        ));
    }

    #[test]
    fn done_lines_fall_back_to_upload_year() {
        let line = join(&[
            "MPXDONE",
            "abc",
            "C:\\Music\\Imports\\x.opus",
            "NA",
            "NA",
            "NA",
            "Title",
            "Uploader",
            "NA",
            "20190315",
        ]);
        let Some(Line::Done(done)) = parse_line(&line) else {
            panic!("not done");
        };
        assert_eq!(done.path, PathBuf::from("C:\\Music\\Imports\\x.opus"));
        assert_eq!(done.artist, None);
        assert_eq!(done.year, Some(2019));
    }

    #[test]
    fn errors_and_noise_are_classified() {
        assert_eq!(
            parse_line("ERROR: [youtube] abc: Video unavailable\r"),
            Some(Line::Error("[youtube] abc: Video unavailable".into()))
        );
        assert!(matches!(
            parse_line("WARNING: slow"),
            Some(Line::Warning(_))
        ));
        assert_eq!(parse_line("[download] Destination: x.webm"), None);
        assert_eq!(parse_line(""), None);
    }

    #[test]
    fn templates_carry_their_tags() {
        assert!(entry_template().starts_with("MPXENTRY\u{1f}%(id)s"));
        assert!(start_template().starts_with("before_dl:MPXSTART"));
        assert!(progress_template().starts_with("download:MPXPROG"));
        assert!(done_template().starts_with("after_move:MPXDONE"));
    }
}
