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

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::audio::decoder::TrackDecoder;
use crate::audio::levels::SoundLevels;
use crate::audio::output::{AudioOutput, OutputShared};
use crate::audio::resampler::StreamResampler;
use crate::audio::{AudioError, PIPELINE_CHANNELS};
use crate::model::TrackInfo;

use super::queue::{Advance, Queue, RepeatMode};

/// Loop period while playing (keeps the ring topped up).
const PLAYING_TICK: Duration = Duration::from_millis(5);

/// Loop period while idle.
const IDLE_TICK: Duration = Duration::from_millis(100);

/// "Previous" restarts the current track when past this position.
const RESTART_THRESHOLD_SECS: f64 = 3.0;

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

/// A file being decoded into the ring buffer.
struct Source {
    decoder: TrackDecoder,
    resampler: Option<StreamResampler>,
    ended: bool,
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
    source: Option<Source>,
    segments: VecDeque<Segment>,
    decoded: Vec<f32>,
    /// Resampled audio waiting for room in the ring buffer.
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
            segments: VecDeque::new(),
            decoded: Vec::new(),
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
                    let start_frame = self.output.as_ref().map_or(0, |o| o.written_frames());
                    self.segments.push_back(Segment {
                        uid: item.uid,
                        start_frame,
                        base_secs,
                        duration_secs,
                    });
                    self.source = Some(Source {
                        decoder,
                        resampler: None,
                        ended: false,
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

            let Some(source) = self.source.as_mut() else {
                return;
            };
            if source.ended {
                return;
            }

            self.decoded.clear();
            let decoded = &mut self.decoded;
            let result = catch_unwind(AssertUnwindSafe(|| source.decoder.next_chunk(decoded)))
                .unwrap_or_else(|_| Err(AudioError::Decode("decoder panicked".into())));

            let mut finished = false;
            match result {
                Ok(Some(rate)) => {
                    if source.resampler.as_ref().map(|r| r.input_rate()) != Some(rate) {
                        if let Some(old) = &mut source.resampler {
                            let _ = old.flush(&mut self.pending);
                        }
                        match StreamResampler::new(rate, output_rate) {
                            Ok(resampler) => source.resampler = Some(resampler),
                            Err(e) => {
                                log::warn!("resampler: {e}");
                                source.ended = true;
                                continue;
                            }
                        }
                    }
                    if let Some(resampler) = &mut source.resampler
                        && let Err(e) = resampler.process(&self.decoded, &mut self.pending)
                    {
                        log::warn!("resampling failed: {e}");
                        source.ended = true;
                    }
                }
                Ok(None) | Err(_) => {
                    if let Err(e) = &result {
                        log::warn!("decoding stopped early: {e}");
                    }
                    if let Some(resampler) = &mut source.resampler {
                        let _ = resampler.flush(&mut self.pending);
                    }
                    source.ended = true;
                    finished = true;
                }
            }
            if finished {
                self.prebuffer_next();
            }
        }
    }

    /// Opens the next queue entry right after the current one, so its audio
    /// follows without a gap.
    fn prebuffer_next(&mut self) {
        let Some(next_index) = self.queue.peek_next(Advance::Auto) else {
            return;
        };
        let Some(item) = self.queue.items().get(next_index).cloned() else {
            return;
        };
        let opened = catch_unwind(|| TrackDecoder::open(&item.track.path))
            .unwrap_or_else(|_| Err(AudioError::Decode("decoder panicked".into())));
        match opened {
            Ok(decoder) => {
                let written = self.output.as_ref().map_or(0, |o| o.written_frames());
                let not_yet_written =
                    (self.pending.len() - self.pending_offset) / PIPELINE_CHANNELS;
                self.segments.push_back(Segment {
                    uid: item.uid,
                    start_frame: written + not_yet_written as u64,
                    base_secs: 0.0,
                    duration_secs: decoder.duration_secs().or(item.track.duration_secs),
                });
                self.source = Some(Source {
                    decoder,
                    resampler: None,
                    ended: false,
                });
            }
            Err(error) => {
                // Not fatal: the gap-filling path in `update_segments`
                // will skip it when the current track finishes.
                log::warn!("cannot prebuffer {}: {error}", item.track.path.display());
            }
        }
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

        let decoding_done = self.source.as_ref().is_none_or(|s| s.ended);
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
}
