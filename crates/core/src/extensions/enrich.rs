//! Hook: fix title, artist, album and cover through audio fingerprinting
//! (e.g. AcoustID lookup followed by MusicBrainz / Cover Art Archive).

use std::path::PathBuf;

use super::ExtensionError;

/// What the library already knows about a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackHints {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
}

/// Input for one enrichment lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrichRequest {
    pub path: PathBuf,
    pub hints: TrackHints,
}

/// Corrected metadata proposed by an enricher. `None` fields mean "no change".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnrichedMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Encoded cover image (JPEG or PNG).
    pub cover_image: Option<Vec<u8>>,
    pub musicbrainz_recording_id: Option<String>,
}

/// Proposes corrected metadata for a track. Results are suggestions; the
/// caller decides whether to apply them.
pub trait MetadataEnricher: Send + Sync {
    /// Human-readable name shown in settings.
    fn name(&self) -> &str;

    /// Returns `Ok(None)` when no confident match was found.
    fn enrich(&self, request: &EnrichRequest) -> Result<Option<EnrichedMetadata>, ExtensionError>;
}
