//! The changes that [`Offline::update_region`](crate::Offline::update_region)
//! makes to an offline region.

use mln_engine::storage::offline::{OfflineRegionDownloadState, OfflineRegionMetadata};

use crate::event::EventMask;

/// Changes to an offline region. Each `None` keeps the region's current
/// setting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineRegionUpdate {
    /// Replaces the region's metadata.
    pub metadata: Option<OfflineRegionMetadata>,
    /// Starts or pauses the region's download. A download fetches the
    /// resources the region lacks, and revalidates those that are stale.
    pub download_state: Option<OfflineRegionDownloadState>,
    /// Selects the events that the runtime reports about the region's
    /// download, from [`EventMask::ALL_RUNTIME_EVENTS`]. It replaces the
    /// region's earlier selection, and [`EventMask::NONE`] stops them.
    pub observed_events: Option<EventMask>,
}
