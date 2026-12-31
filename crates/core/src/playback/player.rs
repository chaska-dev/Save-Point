//! The player thread: owns the queue and drives decode -> resample -> output.
//!
//! The UI talks to it through [`PlayerCommand`]s and hears back through
//! [`PlayerEvent`]s. The playback position is published through atomics so
//! the UI can poll it cheaply without any message traffic.
//!
//! Gapless playback: when the current file finishes decoding, the next one
//! is opened right away and its audio is appended to the same ring buffer.
//! Each file written to the ring is a [`Segment`]; the segment whose start
//! frame has been reached by the device is the one the listener hears.
//!
//! Crossfade (optional): instead of waiting for the end of the file, the
//! next one is opened some seconds earlier and the ring receives the mix of
//! both. The incoming song's segment starts where the mix does, so it counts
//! as the current one from then on. Only songs that end on their own fade;
//! skipping, seeking or picking another song changes at once.

use std::collections::VecDeque;
use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::audio::decoder::TrackDecoder;
use crate::audio::levels::SoundLevels;
use crate::audio::output::{AudioOutput, OutputShared};
use crate::audio::{AudioError, PIPELINE_CHANNELS};
use crate::model::TrackInfo;

use super::crossfade::{Fade, Source, fade_secs, same_album, secs_until_fade};
use super::queue::{Advance, Queue, RepeatMode};

/// Loop period while playing (keeps the ring topped up).
const PLAYING_TICK: Duration = Duration::from_millis(5);

/// Loop period while idle.
const IDLE_TICK: Duration = Duration::from_millis(100);

/// "Previous" restarts the current track when past this position.
const RESTART_THRESHOLD_SECS: f64 = 3.0;

/// Frames handed to the ring buffer at a time.
const BLOCK_FRAMES: usize = 1024;

/// Sentinel stored in the duration atomic when the duration is unknown.
const UNKNOWN_DURATION: u64 = u64::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackState {
    /// Nothing loaded.
    #[default]
    Stopped,
    Playing,
    /// A track is loaded but not playing.
    Paused,
}

/// The track being heard.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    pub index: usize,
    pub track: TrackInfo,
    pub duration_secs: Option<f64>,
}

/// Full queue contents, sent after structural edits.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueSnapshot {
    pub items: Vec<Arc<TrackInfo>>,
    pub current: Option<usize>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
}

#[derive(Debug, Clone)]
pub enum PlayerCommand {
    /// Replace the queue, select `start` and seek to `position_secs`.
    SetQueue {
        tracks: Vec<TrackInfo>,
        start: usize,
        position_secs: f64,
        play: bool,
        /// Keep the given order but treat it as shuffled (session restore).
        shuffled: bool,
        repeat: Option<RepeatMode>,
    },
    Append(Vec<TrackInfo>),
    InsertNext(Vec<TrackInfo>),
    Remove(usize),
    Move {
        from: usize,
        to: usize,
    },
    Clear,
    PlayIndex(usize),
    Play,
    Pause,
    TogglePlay,
    Stop,
    Next,
    Previous,
    Seek(f64),
    SeekBy(f64),
    /// Linear volume, 0.0..=1.0.
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    /// Seconds two songs overlap when one ends; 0 turns the crossfade off.
    SetCrossfade(f64),
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    State(PlaybackState),
    Track(Option<NowPlaying>),
    Queue(QueueSnapshot),
    /// A user-facing, non-fatal problem (bad file, missing device...).
    Error(String),
}

/// Position published by the player thread for lock-free polling.
#[derive(Debug, Default)]
struct PositionShared {
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
}

/// Handle to the player thread. Dropping it stops the thread.
pub struct Player {
    commands: Sender<PlayerCommand>,
    position: Arc<PositionShared>,
    levels: Arc<SoundLevels>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Starts the player thread. `on_event` runs on that thread and must
    /// return quickly (forward to the UI thread, do not block).
    pub fn spawn<F>(volume: f32, on_event: F) -> std::io::Result<Self>
    where
        F: FnMut(PlayerEvent) + Send + 'static,
    {
        let (commands, receiver) = mpsc::channel();
        let position = Arc::new(PositionShared::default());
        position
            .duration_ms
            .store(UNKNOWN_DURATION, Ordering::Relaxed);
        let thread_position = position.clone();
        let levels = Arc::new(SoundLevels::default());
        let thread_levels = levels.clone();
        let thread = std::thread::Builder::new()
            .name("player".into())
            .spawn(move || {
                let mut engine =
                    Engine::new(volume, thread_position, thread_levels, Box::new(on_event));
                engine.run(receiver);
            })?;
        Ok(Self {
            commands,
            position,
            levels,
            thread: Some(thread),
        })
    }

    /// Sound statistics of what is playing (off until enabled).
    pub fn sound_levels(&self) -> Arc<SoundLevels> {
        self.levels.clone()
    }

    /// A sender other threads (e.g. system media controls) can use.
    pub fn command_sender(&self) -> Sender<PlayerCommand> {
        self.commands.clone()
    }

    /// Sends a command; silently ignored if the thread is gone.
    pub fn send(&self, command: PlayerCommand) {
        if self.commands.send(command).is_err() {
            log::warn!("player thread is not running");
        }
    }

    /// Current playback position in seconds.
    pub fn position_secs(&self) -> f64 {
        self.position.position_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    /// Duration of the current track, if known.
    pub fn duration_secs(&self) -> Option<f64> {
        match self.position.duration_ms.load(Ordering::Relaxed) {
            UNKNOWN_DURATION => None,
            ms => Some(ms as f64 / 1000.0),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.commands.send(PlayerCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Perceptual volume curve: linear slider value to amplitude gain.
fn volume_to_gain(volume: f32) -> f32 {
    let v = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    v * v * v
}

/// The next queue entry, opened ahead of its crossfade.
struct Upcoming {
    uid: u64,
    /// `None` when the file cannot be opened (so it is tried only once).
    decoder: Option<TrackDecoder>,
}

/// Opens the file of a queue entry that is not the current one yet.
fn open_ahead(track: &TrackInfo) -> Option<TrackDecoder> {
    catch_unwind(|| TrackDecoder::open(&track.path))
        .unwrap_or_else(|_| Err(AudioError::Decode("decoder panicked".into())))
        .inspect_err(|error| log::warn!("cannot prebuffer {}: {error}", track.path.display()))
        .ok()
}

/// A file's audio inside the ring buffer.
#[derive(Debug, Clone)]
struct Segment {
    uid: u64,
    /// Output frame counter value at which this file starts playing.
    start_frame: u64,
    /// Track position (seconds) at `start_frame` (non-zero after a seek).
    base_secs: f64,
    duration_secs: Option<f64>,
}

type EventSink = Box<dyn FnMut(PlayerEvent) + Send>;

struct Engine {
    queue: Queue,
    state: PlaybackState,
    volume: f32,
    output_shared: Arc<OutputShared>,
    output: Option<AudioOutput>,
    /// The file being decoded; during a crossfade, the incoming one.
    source: Option<Source>,
    fade: Option<Fade>,
    upcoming: Option<Upcoming>,
    crossfade_secs: f64,
    segments: VecDeque<Segment>,
    /// Finished audio waiting for room in the ring buffer.
    pending: Vec<f32>,
    pending_offset: usize,
    position: Arc<PositionShared>,
    events: EventSink,
}

impl Engine {
    fn new(
        volume: f32,
        position: Arc<PositionShared>,
        levels: Arc<SoundLevels>,
        events: EventSink,
    ) -> Self {
        Self {
            queue: Queue::new(),
            state: PlaybackState::Stopped,
            volume,
            output_shared: OutputShared::new(volume_to_gain(volume), levels),
            output: None,
            source: None,
            fade: None,
            upcoming: None,
            crossfade_secs: 0.0,
            segments: VecDeque::new(),
            pending: Vec::new(),
            pending_offset: 0,
            position,
            events,
        }
    }

    fn run(&mut self, receiver: Receiver<PlayerCommand>) {
        loop {
            let tick = if self.state == PlaybackState::Playing {
                PLAYING_TICK
            } else {
                IDLE_TICK
            };
            match receiver.recv_timeout(tick) {
                Ok(command) => {
                    if !self.handle(command) {
                        break;
                    }
                    while let Ok(command) = receiver.try_recv() {
                        if !self.handle(command) {
                            return;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            self.check_output_health();
            if self.state == PlaybackState::Playing {
                self.pump();
                self.update_segments();
            } else if let Some(output) = &mut self.output {
                // Stop the device once a pause fade-out has finished.
                if output.is_running() && self.output_shared.is_silent() {
                    output.set_running(false);
                }
            }
            self.publish_position();
        }
    }

    /// Handles one command. Returns false on shutdown.
    fn handle(&mut self, command: PlayerCommand) -> bool {
        match command {
            PlayerCommand::SetQueue {
                tracks,
                start,
                position_secs,
                play,
                shuffled,
                repeat,
            } => {
                self.queue.set_tracks(tracks, start);
                if shuffled {
                    self.queue.mark_shuffled();
                }
                if let Some(repeat) = repeat {
                    self.queue.set_repeat(repeat);
                }
                self.emit_queue();
                if self.queue.is_empty() {
                    self.stop();
                } else {
                    self.load_current(position_secs, play);
                }
            }
            PlayerCommand::Append(tracks) => {
                let was_empty = self.queue.is_empty();
                self.queue.append(tracks);
                self.emit_queue();
                if was_empty && !self.queue.is_empty() {
                    self.load_current(0.0, false);
                }
            }
            PlayerCommand::InsertNext(tracks) => {
                let was_empty = self.queue.is_empty();
                self.queue.insert_next(tracks);
                self.emit_queue();
                if was_empty && !self.queue.is_empty() {
                    self.load_current(0.0, false);
                }
            }
            PlayerCommand::Remove(index) => {
                let was_current = self.queue.remove(index);
                self.emit_queue();
                if was_current {
                    if self.queue.is_empty() {
                        self.stop();
                    } else {
                        let play = self.state == PlaybackState::Playing;
                        self.load_current(0.0, play);
                    }
                }
            }
            PlayerCommand::Move { from, to } => {
                self.queue.move_item(from, to);
                self.emit_queue();
            }
            PlayerCommand::Clear => {
                self.queue.clear();
                self.emit_queue();
                self.stop();
            }
            PlayerCommand::PlayIndex(index) => {
                if self.queue.select(index) {
                    self.load_current(0.0, true);
                }
            }
            PlayerCommand::Play => self.play(),
            PlayerCommand::Pause => self.pause(),
            PlayerCommand::TogglePlay => {
                if self.state == PlaybackState::Playing {
                    self.pause();
                } else {
                    self.play();
                }
            }
            PlayerCommand::Stop => self.stop(),
            PlayerCommand::Next => {
                if self.queue.advance(Advance::Manual).is_some() {
                    let play = self.state == PlaybackState::Playing;
                    self.load_current(0.0, play);
                }
            }
            PlayerCommand::Previous => {
                if self.current_position() > RESTART_THRESHOLD_SECS {
                    self.seek(0.0);
                } else if self.queue.previous().is_some() {
                    let play = self.state == PlaybackState::Playing;
                    self.load_current(0.0, play);
                }
            }
            PlayerCommand::Seek(secs) => self.seek(secs),
            PlayerCommand::SeekBy(delta) => {
                let target = self.current_position() + delta;
                self.seek(target);
            }
            PlayerCommand::SetVolume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.output_shared.set_gain(volume_to_gain(self.volume));
            }
            PlayerCommand::SetShuffle(enabled) => {
                self.queue.set_shuffle(enabled);
                self.emit_queue();
                self.emit_track();
            }
            PlayerCommand::SetRepeat(repeat) => {
                self.queue.set_repeat(repeat);
                self.emit_queue();
            }
            PlayerCommand::SetCrossfade(secs) => {
                self.crossfade_secs = if secs.is_finite() { secs.max(0.0) } else { 0.0 };
                self.upcoming = None;
            }
            PlayerCommand::Shutdown => {
                self.reset_pipeline();
                return false;
            }
        }
        true
    }

    fn play(&mut self) {
        match self.state {
            PlaybackState::Playing => {}
            PlaybackState::Paused if self.source.is_some() || !self.segments.is_empty() => {
                if self.ensure_output() {
                    self.output_shared.set_paused(false);
                    if let Some(output) = &mut self.output {
                        output.set_running(true);
                    }
                    self.set_state(PlaybackState::Playing);
                }
            }
            _ => {
                if self.queue.current().is_some() {
                    let position = self.current_position();
                    self.load_current(position, true);
                }
            }
        }
    }

    fn pause(&mut self) {
        if self.state == PlaybackState::Playing {
            self.output_shared.set_paused(true);
            self.set_state(PlaybackState::Paused);
        }
    }

    fn stop(&mut self) {
        self.reset_pipeline();
        self.output_shared.set_paused(true);
        if let Some(output) = &mut self.output {
            output.set_running(false);
        }
        self.position.position_ms.store(0, Ordering::Relaxed);
        self.position
            .duration_ms
            .store(UNKNOWN_DURATION, Ordering::Relaxed);
        self.set_state(PlaybackState::Stopped);
        (self.events)(PlayerEvent::Track(None));
    }

    fn seek(&mut self, secs: f64) {
        if self.queue.current().is_none() {
            return;
        }
        let max = self
            .segments
            .front()
            .and_then(|segment| segment.duration_secs)
            .unwrap_or(f64::MAX);
        let target = secs.clamp(0.0, max);
        let play = self.state == PlaybackState::Playing;
        self.load_current_inner(target, play, false);
    }

    /// Loads the queue's current track at `position_secs`.
    fn load_current(&mut self, position_secs: f64, play: bool) {
        self.load_current_inner(position_secs, play, true);
    }

    fn load_current_inner(&mut self, position_secs: f64, play: bool, announce: bool) {
        self.reset_pipeline();
        if !self.ensure_output() {
            self.set_state(PlaybackState::Stopped);
            return;
        }

        // Skip unplayable files, trying each queue entry at most once.
        for _ in 0..self.queue.len().max(1) {
            let Some(item) = self.queue.current().cloned() else {
                break;
            };
            let opened = catch_unwind(|| {
                let mut decoder = TrackDecoder::open(&item.track.path)?;
                let base = if position_secs > 0.0 {
                    decoder.seek(position_secs).unwrap_or_else(|e| {
                        log::warn!("seek failed in {}: {e}", item.track.path.display());
                        0.0
                    })
                } else {
                    0.0
                };
                Ok::<_, AudioError>((decoder, base))
            })
            .unwrap_or_else(|_| Err(AudioError::Decode("decoder panicked".into())));

            match opened {
                Ok((decoder, base_secs)) => {
                    let duration_secs = decoder.duration_secs().or(item.track.duration_secs);
                    let Some(output) = &self.output else {
                        break;
                    };
                    let start_frame = output.written_frames();
                    self.source = Some(Source::new(
                        item.uid,
                        decoder,
                        base_secs,
                        item.track.duration_secs,
                        output.sample_rate(),
                    ));
                    self.segments.push_back(Segment {
                        uid: item.uid,
                        start_frame,
                        base_secs,
                        duration_secs,
                    });
                    if announce {
                        self.emit_track();
                    }
                    if play {
                        self.output_shared.set_paused(false);
                        if let Some(output) = &mut self.output {
                            output.set_running(true);
                        }
                        self.set_state(PlaybackState::Playing);
                    } else {
                        self.output_shared.set_paused(true);
                        self.set_state(PlaybackState::Paused);
                    }
                    self.publish_position();
                    return;
                }
                Err(error) => {
                    log::warn!("cannot play {}: {error}", item.track.path.display());
                    (self.events)(PlayerEvent::Error(format!(
                        "Cannot play \"{}\": {error}",
                        item.track.title
                    )));
                    if self.queue.advance(Advance::Manual).is_none() {
                        break;
                    }
                }
            }
        }
        self.stop();
    }

    /// Fills the ring buffer as far as it goes.
    fn pump(&mut self) {
        let Some(output_rate) = self.output.as_ref().map(|o| o.sample_rate()) else {
            return;
        };
        loop {
            if self.pending_offset < self.pending.len() {
                let Some(output) = self.output.as_mut() else {
                    return;
                };
                let written = output.write(&self.pending[self.pending_offset..]);
                self.pending_offset += written * PIPELINE_CHANNELS;
                if self.pending_offset < self.pending.len() {
                    return; // ring full
                }
                self.pending.clear();
                self.pending_offset = 0;
            }

            if !self.produce_block(output_rate) {
                return;
            }
        }
    }

    /// Puts the next stretch of audio in `pending`. Returns false when there
    /// is nothing left to play.
    fn produce_block(&mut self, output_rate: u32) -> bool {
        if let (Some(fade), Some(incoming)) = (&mut self.fade, &mut self.source)
            && !fade.is_finished()
            && fade.mix(incoming, BLOCK_FRAMES, &mut self.pending)
        {
            return true;
        }
        self.fade = None;

        let until_fade = self.frames_until_fade(output_rate);
        if until_fade == Some(0) {
            return self.start_fade();
        }
        let Some(source) = self.source.as_mut() else {
            return false;
        };
        // Stop exactly where the crossfade is due.
        let frames = until_fade.map_or(BLOCK_FRAMES, |until| until.min(BLOCK_FRAMES));
        source.fill(frames);
        self.pending.extend_from_slice(source.take(frames));
        if !self.pending.is_empty() {
            return true;
        }
        // The file is over: let the next one follow without a gap.
        self.prebuffer_next()
    }

    /// Frames of the current song left before its crossfade, 0 when it is
    /// due (`upcoming` then holds the next song). `None` when the current
    /// song is to be played to its end.
    fn frames_until_fade(&mut self, output_rate: u32) -> Option<usize> {
        // With two segments the source is not the song being heard yet, and
        // what follows it is only known once it is.
        if self.crossfade_secs <= 0.0 || self.segments.len() != 1 {
            return None;
        }
        let source = self.source.as_ref()?;
        let current = self.queue.current().filter(|item| item.uid == source.uid)?;
        let next = self
            .queue
            .peek_next(Advance::Auto)
            .and_then(|index| self.queue.items().get(index))?;
        // A repeated song starts over, and an album played in order sounds
        // the way it was made (live records, concept albums).
        if next.uid == current.uid
            || (!self.queue.shuffle() && same_album(&current.track, &next.track))
        {
            return None;
        }
        let (position, end) = (source.position_secs(), source.end_secs()?);
        let to_frames = |secs: f64| (secs * f64::from(output_rate)).ceil() as usize;

        // The next file is opened only when its fade could be due.
        let longest = fade_secs(self.crossfade_secs, end, f64::MAX);
        let until = secs_until_fade(position, end, longest)?;
        if until > 0.0 {
            return Some(to_frames(until));
        }
        if self.upcoming.as_ref().map(|upcoming| upcoming.uid) != Some(next.uid) {
            self.upcoming = Some(Upcoming {
                uid: next.uid,
                decoder: open_ahead(&next.track),
            });
        }
        let decoder = self.upcoming.as_ref()?.decoder.as_ref()?;
        let incoming = decoder.duration_secs().or(next.track.duration_secs)?;
        let fade = fade_secs(self.crossfade_secs, end, incoming);
        secs_until_fade(position, end, fade).map(to_frames)
    }

    /// Turns the current song into the outgoing one of a crossfade.
    fn start_fade(&mut self) -> bool {
        let Some(outgoing) = self.source.take() else {
            return false;
        };
        self.fade = Some(Fade::new(outgoing));
        self.prebuffer_next()
    }

    /// Opens the next queue entry; its audio starts at the next frame
    /// written. Returns false, leaving `source` as it is, if there is none.
    fn prebuffer_next(&mut self) -> bool {
        let upcoming = self.upcoming.take();
        // Tried already: the gap-filling path takes over at the end.
        if self.source.as_ref().is_some_and(|source| source.followed) {
            return false;
        }
        if let Some(source) = &mut self.source {
            source.followed = true;
        }
        let Some(item) = self
            .queue
            .peek_next(Advance::Auto)
            .and_then(|index| self.queue.items().get(index))
        else {
            return false;
        };
        let decoder = match upcoming {
            Some(upcoming) if upcoming.uid == item.uid => upcoming.decoder,
            _ => open_ahead(&item.track),
        };
        let (Some(decoder), Some(output)) = (decoder, &self.output) else {
            // Not fatal: the gap-filling path in `update_segments` will skip
            // it when the current track finishes.
            return false;
        };
        let not_yet_written = (self.pending.len() - self.pending_offset) / PIPELINE_CHANNELS;
        self.segments.push_back(Segment {
            uid: item.uid,
            start_frame: output.written_frames() + not_yet_written as u64,
            base_secs: 0.0,
            duration_secs: decoder.duration_secs().or(item.track.duration_secs),
        });
        self.source = Some(Source::new(
            item.uid,
            decoder,
            0.0,
            item.track.duration_secs,
            output.sample_rate(),
        ));
        true
    }

    /// Advances the audible segment and handles the end of the queue.
    fn update_segments(&mut self) {
        if self.output.is_none() {
            return;
        }
        let consumed = self.output_shared.consumed_frames();

        while self.segments.len() > 1 && self.segments[1].start_frame <= consumed {
            self.segments.pop_front();
            self.on_segment_started();
        }

        let decoding_done = self.source.as_ref().is_none_or(|s| s.is_finished());
        let buffered = self.output.as_ref().map_or(0, |o| o.buffered_frames());
        let drained = self.pending_offset >= self.pending.len() && buffered == 0;
        if self.segments.len() <= 1 && decoding_done && drained {
            self.on_queue_exhausted_or_gap();
        }
    }

    /// A prebuffered track just became audible.
    fn on_segment_started(&mut self) {
        let Some(segment) = self.segments.front().cloned() else {
            return;
        };
        let expected_uid = self
            .queue
            .peek_next(Advance::Auto)
            .and_then(|index| self.queue.items().get(index))
            .map(|item| item.uid);
        self.queue.advance(Advance::Auto);
        if expected_uid == Some(segment.uid) {
            self.emit_track();
        } else {
            // The queue was edited after prebuffering; play what it says now.
            self.load_current(0.0, true);
        }
    }

    /// Current track finished and nothing follows in the ring.
    fn on_queue_exhausted_or_gap(&mut self) {
        if self.queue.advance(Advance::Auto).is_some() {
            // Next track could not be prebuffered: load it (and skip bad ones).
            self.load_current(0.0, true);
        } else {
            // End of the queue: rewind to the first track, paused.
            self.queue.select(0);
            self.load_current(0.0, false);
        }
    }

    /// Makes sure an output device is open. Emits an error if none exists.
    fn ensure_output(&mut self) -> bool {
        if self.output.is_some() {
            return true;
        }
        match AudioOutput::open(self.output_shared.clone()) {
            Ok(output) => {
                self.output = Some(output);
                true
            }
            Err(error) => {
                log::warn!("cannot open audio output: {error}");
                (self.events)(PlayerEvent::Error(error.to_string()));
                false
            }
        }
    }

    /// Re-opens the device after it failed (unplugged, default changed...)
    /// and resumes where playback was.
    fn check_output_health(&mut self) {
        if !self.output.as_ref().is_some_and(|o| o.has_failed()) {
            return;
        }
        log::info!("audio output failed; re-opening");
        let position = self.current_position();
        let play = self.state == PlaybackState::Playing;
        let had_track = self.state != PlaybackState::Stopped;
        self.source = None;
        self.fade = None;
        self.upcoming = None;
        self.segments.clear();
        self.pending.clear();
        self.pending_offset = 0;
        self.output = None;
        if had_track {
            self.load_current_inner(position, play, false);
        }
    }

    /// Clears decoder state and buffered audio.
    fn reset_pipeline(&mut self) {
        self.source = None;
        self.fade = None;
        self.upcoming = None;
        self.segments.clear();
        self.pending.clear();
        self.pending_offset = 0;
        if let Some(output) = &mut self.output
            && !output.flush()
        {
            log::warn!("audio output did not flush; re-opening");
            self.output = None;
        }
    }

    fn current_position(&self) -> f64 {
        let (Some(segment), Some(output)) = (self.segments.front(), &self.output) else {
            return self.position.position_ms.load(Ordering::Relaxed) as f64 / 1000.0;
        };
        let consumed = self.output_shared.consumed_frames();
        let played = consumed.saturating_sub(segment.start_frame);
        let secs = segment.base_secs + played as f64 / f64::from(output.sample_rate());
        match segment.duration_secs {
            Some(duration) => secs.min(duration),
            None => secs,
        }
    }

    fn publish_position(&self) {
        if self.segments.is_empty() {
            return;
        }
        let position = self.current_position();
        self.position
            .position_ms
            .store((position * 1000.0) as u64, Ordering::Relaxed);
        let duration = self
            .segments
            .front()
            .and_then(|segment| segment.duration_secs)
            .map_or(UNKNOWN_DURATION, |secs| (secs * 1000.0) as u64);
        self.position.duration_ms.store(duration, Ordering::Relaxed);
    }

    fn set_state(&mut self, state: PlaybackState) {
        if self.state != state {
            self.state = state;
            (self.events)(PlayerEvent::State(state));
        }
    }

    fn emit_track(&mut self) {
        let now_playing = self.queue.current_index().and_then(|index| {
            let item = self.queue.items().get(index)?;
            let duration_secs = self
                .segments
                .front()
                .filter(|segment| segment.uid == item.uid)
                .and_then(|segment| segment.duration_secs)
                .or(item.track.duration_secs);
            Some(NowPlaying {
                index,
                track: TrackInfo::clone(&item.track),
                duration_secs,
            })
        });
        if let Some(now) = &now_playing {
            log::info!("now playing [{}] {}", now.index, now.track.path.display());
        }
        (self.events)(PlayerEvent::Track(now_playing));
    }

    fn emit_queue(&mut self) {
        let snapshot = QueueSnapshot {
            items: self.queue.items().iter().map(|i| i.track.clone()).collect(),
            current: self.queue.current_index(),
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
        };
        (self.events)(PlayerEvent::Queue(snapshot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_curve_is_monotonic_and_bounded() {
        assert_eq!(volume_to_gain(0.0), 0.0);
        assert_eq!(volume_to_gain(1.0), 1.0);
        assert_eq!(volume_to_gain(2.0), 1.0);
        assert_eq!(volume_to_gain(f32::NAN), 0.0);
        assert!(volume_to_gain(0.5) < 0.5);
        assert!(volume_to_gain(0.6) > volume_to_gain(0.5));
    }

    use super::super::crossfade::tests::write_wav;
    use crate::test_util::temp_dir;
    use std::time::Instant;

    /// Plays generated songs, muted, on the real output device.
    struct Rig {
        player: Player,
        events: Receiver<PlayerEvent>,
        tracks: Vec<TrackInfo>,
    }

    impl Rig {
        fn start(name: &str, lengths: &[f64], crossfade: f64, album: Option<&str>) -> Self {
            let dir = temp_dir(name);
            let tracks: Vec<_> = lengths
                .iter()
                .enumerate()
                .map(|(index, secs)| {
                    let path = dir.join(format!("{index}.wav"));
                    write_wav(&path, 44_100, *secs, 0.5);
                    TrackInfo {
                        album: album.map(Into::into),
                        ..TrackInfo::from_path(path)
                    }
                })
                .collect();
            let (sender, events) = mpsc::channel();
            let player = Player::spawn(0.0, move |event| {
                let _ = sender.send(event);
            })
            .expect("spawn");
            player.send(PlayerCommand::SetCrossfade(crossfade));
            let rig = Self {
                player,
                events,
                tracks,
            };
            rig.player.send(PlayerCommand::SetQueue {
                tracks: rig.tracks.clone(),
                start: 0,
                position_secs: 0.0,
                play: true,
                shuffled: false,
                repeat: None,
            });
            assert_eq!(rig.next_track().0, "0");
            rig
        }

        /// Title of the next song announced and the seconds it took.
        fn next_track(&self) -> (String, f64) {
            let start = Instant::now();
            while let Ok(event) = self.events.recv_timeout(Duration::from_secs(10)) {
                if let PlayerEvent::Track(Some(now)) = event {
                    return (now.track.title, start.elapsed().as_secs_f64());
                }
            }
            panic!("no track was announced");
        }

        fn expect_track(&self, title: &str, after: f64) {
            let (heard, secs) = self.next_track();
            assert_eq!(heard, title);
            assert!((secs - after).abs() < 0.5, "{title} came after {secs} s");
        }
    }

    fn sleep(secs: f64) {
        std::thread::sleep(Duration::from_secs_f64(secs));
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn device_next_song_starts_before_the_end() {
        let rig = Rig::start("dev-auto", &[5.0, 5.0], 2.0, None);
        rig.expect_track("1", 3.0);
        // The second song plays whole: 5 s, then the queue rewinds.
        rig.expect_track("0", 5.0);
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn device_off_and_album_play_to_the_end() {
        let off = Rig::start("dev-off", &[3.0, 3.0], 0.0, None);
        let album = Rig::start("dev-album", &[3.0, 3.0], 1.5, Some("Live"));
        off.expect_track("1", 3.0);
        // Both ran at the same time, so this one is already waiting.
        album.expect_track("1", 0.0);
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn device_skip_during_the_fade_goes_to_the_song_after() {
        let rig = Rig::start("dev-skip", &[5.0, 5.0, 5.0], 2.0, None);
        rig.expect_track("1", 3.0);
        sleep(0.5);
        rig.player.send(PlayerCommand::Next);
        rig.expect_track("2", 0.0);
        sleep(0.5);
        assert!(rig.player.position_secs() < 1.0);
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn device_pause_holds_the_fade() {
        let rig = Rig::start("dev-pause", &[5.0, 5.0], 2.0, None);
        rig.expect_track("1", 3.0);
        sleep(0.5);
        rig.player.send(PlayerCommand::Pause);
        sleep(0.3);
        let held = rig.player.position_secs();
        sleep(1.0);
        assert!((rig.player.position_secs() - held).abs() < 0.05);
        rig.player.send(PlayerCommand::Play);
        rig.expect_track("0", 5.0 - held);
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn device_queue_edits_before_and_during_the_fade() {
        let rig = Rig::start("dev-edit", &[5.0, 5.0, 5.0], 2.0, None);
        sleep(1.0);
        rig.player.send(PlayerCommand::Move { from: 2, to: 1 });
        rig.expect_track("2", 2.0);
        // Removing the outgoing song does not disturb the incoming one.
        rig.player.send(PlayerCommand::Remove(0));
        rig.expect_track("1", 3.0);
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn device_seek_into_the_last_seconds_fades_what_is_left() {
        let rig = Rig::start("dev-seek", &[6.0, 6.0], 2.0, None);
        rig.player.send(PlayerCommand::Seek(5.0));
        rig.expect_track("1", 0.0);
        rig.expect_track("0", 6.0);
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn device_repeated_song_and_missing_file_do_not_fade() {
        let rig = Rig::start("dev-repeat", &[3.0, 3.0, 3.0], 1.0, None);
        rig.player.send(PlayerCommand::SetRepeat(RepeatMode::One));
        rig.expect_track("0", 3.0);
        rig.player.send(PlayerCommand::SetRepeat(RepeatMode::Off));
        std::fs::remove_file(&rig.tracks[1].path).expect("remove");
        // The missing song is skipped once this one is over.
        rig.expect_track("2", 3.0);
    }
}
