//! Hook: natural-language search ("calm piano from the 90s") backed by a
//! small local model.

use super::ExtensionError;
use crate::model::TrackId;

/// Resolves a free-form query to library tracks, best match first.
pub trait NaturalLanguageSearch: Send + Sync {
    /// Human-readable name shown in settings.
    fn name(&self) -> &str;

    /// Returns at most `limit` track ids.
    fn search(&self, query: &str, limit: usize) -> Result<Vec<TrackId>, ExtensionError>;
}
