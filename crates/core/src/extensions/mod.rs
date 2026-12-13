//! Hooks for optional, experimental modules.
//!
//! Nothing here is implemented yet and no extra dependencies are pulled in.
//! Both modules are disabled by default (see `ExtensionsConfig`); a future
//! implementation only needs to provide a type implementing the trait and
//! register it in [`Extensions::from_config`].

pub mod enrich;
pub mod nl_search;

pub use enrich::{EnrichRequest, EnrichedMetadata, MetadataEnricher, TrackHints};
pub use nl_search::NaturalLanguageSearch;

use crate::config::ExtensionsConfig;

/// Failure reported by an extension. Extensions must never panic.
#[derive(Debug, thiserror::Error)]
pub enum ExtensionError {
    #[error("extension is not available: {0}")]
    Unavailable(String),

    #[error("extension failed: {0}")]
    Failed(String),
}

/// The set of active extensions. Empty unless enabled and implemented.
#[derive(Default)]
pub struct Extensions {
    pub enricher: Option<Box<dyn MetadataEnricher>>,
    pub nl_search: Option<Box<dyn NaturalLanguageSearch>>,
}

impl Extensions {
    /// Builds the active extensions from the config.
    ///
    /// No implementations exist yet, so this always returns an empty set and
    /// logs when a flag is turned on.
    pub fn from_config(config: &ExtensionsConfig) -> Self {
        if config.metadata_enrichment {
            log::info!("metadata enrichment is enabled but not implemented yet");
        }
        if config.natural_language_search {
            log::info!("natural-language search is enabled but not implemented yet");
        }
        Self::default()
    }

    /// True when no extension is active.
    pub fn is_empty(&self) -> bool {
        self.enricher.is_none() && self.nl_search.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_off_by_default() {
        let extensions = Extensions::from_config(&ExtensionsConfig::default());
        assert!(extensions.is_empty());
    }
}
