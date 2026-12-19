//! Connects the Import view to the core importer: finds yt-dlp/ffmpeg,
//! starts and cancels imports, and turns importer events into UI state.
//!
//! Nothing here runs until the user presses Download; the worker thread and
//! the yt-dlp process exist only while an import is in progress.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use music_core::Config;
use music_core::importer::repair::{self, RepairStep};
use music_core::importer::tools::{self, DENO, FFMPEG, YTDLP, YTDLP_INSTALL_HINT};
use music_core::importer::{
    ImportEvent, ImportHandle, ImportRequest, ImportSummary, SkipReason, SkippedEntry, Source,
    start_import,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::format::count_label;
use crate::i18n::{tr, trf};
use crate::library_bridge::LibraryBridge;
use crate::{AppWindow, ImportPhase, ImportRow, ImportRowKind, ImportState};

/// yt-dlp download archive inside the data directory.
const ARCHIVE_FILE: &str = "import-archive.txt";

/// Command that installs ffmpeg on Windows.
const FFMPEG_INSTALL_HINT: &str = "winget install Gyan.FFmpeg";

/// Longest error message shown in a result row.
const MAX_MESSAGE_CHARS: usize = 160;

thread_local! {
    static IMPORT: RefCell<Option<Rc<ImportBridge>>> = const { RefCell::new(None) };
}

fn with_import(action: impl FnOnce(&Rc<ImportBridge>)) {
    let bridge = IMPORT.with(|cell| cell.borrow().clone());
    if let Some(bridge) = bridge {
        action(&bridge);
    }
}

pub struct ImportBridge {
    window: slint::Weak<AppWindow>,
    config: Rc<RefCell<Config>>,
    config_path: PathBuf,
    archive_file: PathBuf,
    library: Weak<LibraryBridge>,
    job: RefCell<Option<ImportHandle>>,
    results: Rc<VecModel<ImportRow>>,
    /// Found programs: (yt-dlp, ffmpeg).
    tools: RefCell<Option<(PathBuf, PathBuf)>>,
}

impl ImportBridge {
    pub fn install(
        window: &AppWindow,
        config: Rc<RefCell<Config>>,
        config_path: PathBuf,
        data_dir: &Path,
        library: &Rc<LibraryBridge>,
    ) -> Rc<Self> {
        let bridge = Rc::new(Self {
            window: window.as_weak(),
            config,
            config_path,
            archive_file: data_dir.join(ARCHIVE_FILE),
            library: Rc::downgrade(library),
            job: RefCell::new(None),
            results: Rc::new(VecModel::default()),
            tools: RefCell::new(None),
        });

        let state = window.global::<ImportState>();
        state.set_results(ModelRc::from(bridge.results.clone()));
        state.set_phase(ImportPhase::Idle);
        bridge.show_folder();
        bridge.check_tools();

        let weak = Rc::downgrade(&bridge);
        let w = weak.clone();
        state.on_start(move |url| call(&w, |b| b.start(url.as_str())));
        let w = weak.clone();
        state.on_cancel(move || call(&w, |b| b.cancel()));
        let w = weak.clone();
        state.on_choose_folder(move || call(&w, |b| b.choose_folder()));
        let w = weak.clone();
        state.on_check_tools(move || call(&w, |b| b.check_tools()));
        let w = weak;
        state.on_repair(move || call(&w, |b| b.repair()));

        IMPORT.with(|cell| *cell.borrow_mut() = Some(bridge.clone()));
        bridge
    }

    /// Cancels a running import and waits for it to stop.
    pub fn shutdown(&self) {
        if let Some(job) = self.job.borrow_mut().take() {
            job.cancel();
            drop(job);
        }
        IMPORT.with(|cell| cell.borrow_mut().take());
    }

    fn check_tools(&self) {
        let config = self.config.borrow();
        let ytdlp = tools::find_tool(YTDLP, config.import.ytdlp_path.as_deref());
        let ffmpeg = tools::find_tool(FFMPEG, config.import.ffmpeg_path.as_deref());
        drop(config);

        let mut missing = Vec::new();
        let mut commands = Vec::new();
        if ytdlp.is_none() {
            missing.push(YTDLP);
            commands.push(YTDLP_INSTALL_HINT);
        }
        if ffmpeg.is_none() {
            missing.push(FFMPEG);
            commands.push(FFMPEG_INSTALL_HINT);
        }
        *self.tools.borrow_mut() = ytdlp.zip(ffmpeg);

        if let Some(window) = self.window.upgrade() {
            let state = window.global::<ImportState>();
            state.set_tools_ready(missing.is_empty());
            state.set_missing_tools(missing.join(", ").into());
            state.set_install_commands(commands.join("\n").into());
        }
    }

    fn import_folder(&self) -> Option<PathBuf> {
        self.config.borrow().import.resolved_folder()
    }

    fn show_folder(&self) {
        let folder = self
            .import_folder()
            .map(|f| f.display().to_string())
            .unwrap_or_default();
        if let Some(window) = self.window.upgrade() {
            window.global::<ImportState>().set_folder(folder.into());
        }
    }

    fn choose_folder(&self) {
        let mut dialog = rfd::FileDialog::new().set_title("Folder for imported music");
        if let Some(folder) = self.import_folder() {
            dialog = dialog.set_directory(folder);
        }
        if let Some(window) = self.window.upgrade() {
            dialog = dialog.set_parent(&window.window().window_handle());
        }
        let Some(folder) = dialog.pick_folder() else {
            return;
        };
        self.config.borrow_mut().import.folder = Some(folder);
        if let Err(e) = self.config.borrow().save(&self.config_path) {
            log::warn!("cannot save config: {e}");
        }
        self.show_folder();
    }

    fn start(&self, url: &str) {
        let url = url.trim();
        if self.job.borrow().is_some() || url.is_empty() {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<ImportState>();
        if !is_link(url) {
            self.results.set_vec(Vec::new());
            state.set_phase(ImportPhase::Finished);
            state.set_status(
                tr("That does not look like a link. Copy the playlist address from YouTube.")
                    .into(),
            );
            return;
        }
        self.check_tools();
        let Some((ytdlp, ffmpeg)) = self.tools.borrow().clone() else {
            return;
        };
        let Some(dest_dir) = self.import_folder() else {
            state.set_phase(ImportPhase::Finished);
            state.set_status(tr("No folder to save imported music. Choose one first.").into());
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dest_dir) {
            state.set_phase(ImportPhase::Finished);
            state.set_status(trf("Cannot create {}: {}", &[&dest_dir.display(), &e]).into());
            return;
        }

        // The folder joins the library first so the watcher picks songs up
        // as they arrive.
        let (known, known_videos) = match self.library.upgrade() {
            Some(library) => {
                library.include_folder(&dest_dir);
                (library.known_tracks(), library.imported_videos())
            }
            None => Default::default(),
        };

        let request = ImportRequest {
            url: url.to_string(),
            ytdlp,
            ffmpeg,
            deno: tools::find_tool(DENO, None),
            dest_dir,
            archive_file: self.archive_file.clone(),
            library: known,
            known_videos,
        };
        let started = start_import(request, |event| {
            let _ = slint::invoke_from_event_loop(move || with_import(|b| b.on_event(event)));
        });
        match started {
            Ok(handle) => {
                *self.job.borrow_mut() = Some(handle);
                self.results.set_vec(Vec::new());
                state.set_saved_count(0);
                state.set_skipped_count(0);
                state.set_failed_count(0);
                state.set_progress(-1.0);
                state.set_needs_repair(false);
                state.set_phase(ImportPhase::Listing);
                state.set_status(tr("Reading the playlist…").into());
            }
            Err(e) => {
                state.set_phase(ImportPhase::Finished);
                state.set_status(trf("Cannot start the import: {}", &[&e]).into());
            }
        }
    }

    fn cancel(&self) {
        if let Some(job) = self.job.borrow().as_ref() {
            job.cancel();
            if let Some(window) = self.window.upgrade() {
                window
                    .global::<ImportState>()
                    .set_status(tr("Cancelling…").into());
            }
        }
    }

    /// Updates yt-dlp and installs Deno on a worker thread, after YouTube
    /// refused the downloads. The thread ends with the repair.
    fn repair(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<ImportState>();
        if state.get_repairing() || self.job.borrow().is_some() {
            return;
        }
        let ytdlp = self.tools.borrow().as_ref().map(|(ytdlp, _)| ytdlp.clone());
        let Some(ytdlp) = ytdlp else {
            self.check_tools();
            return;
        };
        state.set_repairing(true);
        state.set_repair_message(repair_step_label(RepairStep::UpdatingYtdlp));
        let spawned = std::thread::Builder::new()
            .name("repair".into())
            .spawn(move || {
                let result = repair::repair(&ytdlp, |step| {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_import(|b| b.on_repair_step(step));
                    });
                });
                let _ = slint::invoke_from_event_loop(move || {
                    with_import(|b| b.on_repaired(result));
                });
            });
        if let Err(e) = spawned {
            state.set_repairing(false);
            state.set_repair_message(trf("Could not repair: {}", &[&e]).into());
        }
    }

    fn on_repair_step(&self, step: RepairStep) {
        if let Some(window) = self.window.upgrade() {
            window
                .global::<ImportState>()
                .set_repair_message(repair_step_label(step));
        }
    }

    fn on_repaired(&self, result: Result<repair::RepairReport, String>) {
        self.check_tools();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<ImportState>();
        state.set_repairing(false);
        match result {
            Ok(_) => {
                state.set_needs_repair(false);
                state.set_repair_message("".into());
                state.set_status(tr("Repaired. Press Download to try again.").into());
            }
            Err(e) => {
                log::warn!("repair failed: {e}");
                state.set_repair_message(trf("Could not repair: {}", &[&e]).into());
            }
        }
    }

    fn on_event(&self, event: ImportEvent) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = window.global::<ImportState>();
        match event {
            ImportEvent::Listing => {
                state.set_phase(ImportPhase::Listing);
                state.set_status(tr("Reading the playlist…").into());
            }
            ImportEvent::Planned {
                playlist,
                to_download,
                skipped,
            } => {
                state.set_skipped_count(count(skipped));
                state.set_progress(0.0);
                state.set_phase(ImportPhase::Downloading);
                let name = playlist.unwrap_or_else(|| tr("Link").into());
                state.set_status(
                    trf(
                        "{}: {} to download, {} already here",
                        &[&name, &to_download, &skipped],
                    )
                    .into(),
                );
            }
            ImportEvent::Started {
                index,
                total,
                title,
            } => {
                state.set_progress(overall(index, total, 0.0));
                state.set_status(trf("Downloading {} of {}: {}", &[&index, &total, &title]).into());
            }
            ImportEvent::Progress {
                index,
                total,
                fraction,
            } => state.set_progress(overall(index, total, fraction)),
            ImportEvent::Saved {
                index,
                total,
                title,
                artist,
                alternative,
            } => {
                state.set_progress(overall(index, total, 1.0));
                state.set_saved_count(state.get_saved_count() + 1);
                self.results.push(ImportRow {
                    title: title.into(),
                    detail: saved_detail(artist, alternative).into(),
                    kind: ImportRowKind::Saved,
                });
            }
            ImportEvent::Searching {
                index,
                total,
                title,
            } => {
                state.set_progress(overall(index, total, 0.0));
                state.set_status(
                    trf("Blocked video, looking for another copy: {}", &[&title]).into(),
                );
            }
            ImportEvent::Failed { title, message } => {
                state.set_failed_count(state.get_failed_count() + 1);
                let title = if title.is_empty() {
                    tr("Download failed").to_string()
                } else {
                    title
                };
                self.results.push(ImportRow {
                    title: title.into(),
                    detail: shorten(&message).into(),
                    kind: ImportRowKind::Failed,
                });
            }
            ImportEvent::Finished(summary) => self.on_finished(&state, summary),
        }
    }

    fn on_finished(&self, state: &ImportState<'_>, mut summary: ImportSummary) {
        // The worker sent its last event; joining is immediate.
        self.job.borrow_mut().take();
        for skipped in &summary.skipped {
            self.results.push(skipped_row(skipped));
        }
        state.set_skipped_count(count(summary.skipped.len()));
        state.set_failed_count(count(summary.failed.len()));
        state.set_saved_count(count(summary.downloaded.len()));
        if let Some(library) = self.library.upgrade() {
            // A playlist imported before keeps the name the user gave it:
            // the report uses that name too.
            if let Some(name) = library.save_import(summary.playlist.as_ref(), &summary.videos)
                && let Some(playlist) = summary.playlist.as_mut()
            {
                playlist.name = name;
            }
            if !summary.downloaded.is_empty()
                && let Some(folder) = self.import_folder()
            {
                library.include_folder(&folder);
            }
        }
        // Most downloads refused: offer the repair, and keep the link so
        // the import can run again right after it.
        let blocked = summary.downloader_blocked();
        state.set_needs_repair(blocked);
        state.set_repair_message("".into());
        state.set_phase(ImportPhase::Finished);
        state.set_status(finished_status(&summary).into());
        if summary.error.is_none() && self.results.row_count() == 0 {
            state.set_status(tr("Nothing to import.").into());
        }
        // Keep the link after errors or a cancel so the import can resume.
        if summary.error.is_none() && !summary.cancelled && !blocked {
            state.set_url("".into());
        }
    }
}

fn call(weak: &Weak<ImportBridge>, action: impl FnOnce(&ImportBridge)) {
    if let Some(bridge) = weak.upgrade() {
        action(&bridge);
    }
}

fn is_link(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://"))
        && !text.contains(char::is_whitespace)
}

fn overall(index: usize, total: usize, fraction: f32) -> f32 {
    if total == 0 {
        return 1.0;
    }
    ((index.saturating_sub(1)) as f32 + fraction.clamp(0.0, 1.0)) / total as f32
}

fn count(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn shorten(message: &str) -> String {
    let message = message.trim();
    if message.chars().count() <= MAX_MESSAGE_CHARS {
        return message.to_string();
    }
    let cut: String = message.chars().take(MAX_MESSAGE_CHARS).collect();
    format!("{cut}…")
}

fn saved_detail(artist: Option<String>, alternative: Option<Source>) -> String {
    let (origin, capitalized) = match alternative {
        None => return artist.unwrap_or_default(),
        Some(Source::Music) => (
            tr("from another copy on YouTube Music"),
            tr("From another copy on YouTube Music"),
        ),
        Some(Source::Videos) => (tr("from a YouTube upload"), tr("From a YouTube upload")),
    };
    match artist {
        Some(artist) => format!("{artist} · {origin}"),
        None => capitalized.to_string(),
    }
}

fn repair_step_label(step: RepairStep) -> slint::SharedString {
    match step {
        RepairStep::UpdatingYtdlp => tr("Updating yt-dlp…"),
        RepairStep::InstallingDeno => tr("Installing Deno… this can take a minute"),
    }
    .into()
}

fn skipped_row(skipped: &SkippedEntry) -> ImportRow {
    let detail = match &skipped.reason {
        SkipReason::AlreadyDownloaded => tr("Skipped: imported before").to_string(),
        SkipReason::DuplicateInPlaylist => tr("Skipped: repeated in this playlist").to_string(),
        SkipReason::InLibrary { artist, title } if artist.is_empty() => {
            trf("Skipped: already in your library as \"{}\"", &[title])
        }
        SkipReason::InLibrary { artist, title } => trf(
            "Skipped: already in your library as \"{}\" by {}",
            &[title, artist],
        ),
        SkipReason::Unavailable => tr("Skipped: video deleted or private").to_string(),
    };
    ImportRow {
        title: skipped.title.clone().into(),
        detail: detail.into(),
        kind: ImportRowKind::Skipped,
    }
}

fn finished_status(summary: &ImportSummary) -> String {
    if let Some(error) = &summary.error {
        return trf("Could not import: {}", &[&shorten(error)]);
    }
    let mut counts = trf(
        "{} saved, {} skipped, {} failed",
        &[
            &summary.downloaded.len(),
            &summary.skipped.len(),
            &summary.failed.len(),
        ],
    );
    if summary.alternatives > 0 {
        counts.push_str(&trf(" ({} from another copy)", &[&summary.alternatives]));
    }
    if summary.hidden > 0 {
        counts.push_str(&trf(
            ". YouTube hides {} deleted or private videos",
            &[&summary.hidden],
        ));
    }
    if let Some(playlist) = &summary.playlist {
        let songs = u32::try_from(playlist.tracks.len()).unwrap_or(u32::MAX);
        counts.push_str(&trf(
            ". Playlist \"{}\" has {}",
            &[&playlist.name, &count_label(songs, "song", "songs")],
        ));
    }
    if summary.cancelled {
        trf("Cancelled. {}.", &[&counts])
    } else {
        trf("Done. {}.", &[&counts])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use music_core::importer::ImportedPlaylist;

    #[test]
    fn overall_progress_spans_all_songs() {
        assert_eq!(overall(1, 4, 0.0), 0.0);
        assert_eq!(overall(2, 4, 0.5), 0.375);
        assert_eq!(overall(4, 4, 1.0), 1.0);
        assert_eq!(overall(1, 0, 0.0), 1.0);
    }

    #[test]
    fn links_are_recognized() {
        assert!(is_link("https://www.youtube.com/playlist?list=PL123"));
        assert!(is_link("https://music.youtube.com/playlist?list=OLAK5uy"));
        assert!(!is_link("lose yourself"));
        assert!(!is_link("https://youtube.com/a b"));
    }

    #[test]
    fn status_mentions_alternatives_and_hidden_videos() {
        let summary = ImportSummary {
            downloaded: vec!["a".into(), "b".into()],
            alternatives: 1,
            hidden: 17,
            ..ImportSummary::default()
        };
        assert_eq!(
            finished_status(&summary),
            "Done. 2 saved, 0 skipped, 0 failed (1 from another copy). \
             YouTube hides 17 deleted or private videos."
        );
        assert_eq!(
            saved_detail(Some("Marcus King".into()), Some(Source::Music)),
            "Marcus King · from another copy on YouTube Music"
        );
        assert_eq!(
            saved_detail(None, Some(Source::Videos)),
            "From a YouTube upload"
        );
        assert_eq!(saved_detail(None, None), "");
    }

    #[test]
    fn status_names_the_saved_playlist() {
        let summary = ImportSummary {
            skipped: vec![SkippedEntry {
                title: "a".into(),
                reason: SkipReason::AlreadyDownloaded,
            }],
            playlist: Some(ImportedPlaylist {
                source: "PL1".into(),
                name: "Games".into(),
                tracks: vec![PathBuf::from("a.opus"), PathBuf::from("a.opus")],
                missing: 0,
            }),
            ..ImportSummary::default()
        };
        assert_eq!(
            finished_status(&summary),
            "Done. 0 saved, 1 skipped, 0 failed. Playlist \"Games\" has 2 songs."
        );
    }

    #[test]
    fn long_messages_are_shortened() {
        let long = "x".repeat(500);
        assert_eq!(shorten(&long).chars().count(), MAX_MESSAGE_CHARS + 1);
        assert_eq!(shorten("  short "), "short");
    }
}
