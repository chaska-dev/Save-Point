//! Playback control: the play queue and the player thread that drives the
//! audio pipeline.

mod crossfade;
pub mod player;
pub mod queue;

pub use player::{NowPlaying, PlaybackState, Player, PlayerCommand, PlayerEvent, QueueSnapshot};
pub use queue::{Advance, Queue, QueueItem, RepeatMode};
