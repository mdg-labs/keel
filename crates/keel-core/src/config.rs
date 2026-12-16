//! What a [`Core`](crate::Core) is built from: the sources it takes time and IDs from, who the
//! process writes as, and when it compacts.

use std::sync::{Arc, Mutex, PoisonError};

use keel_domain::{AuthorContext, Clock, IdSource, PeerId, SystemClock, SystemIdSource, Timestamp};
use uuid::Uuid;

/// Who this process writes as. A peer ID belongs to one person and one client for its whole
/// life, so the document's map of peers never credits an agent's changes to a human.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerPolicy {
    pub author: AuthorContext,
}

impl PeerPolicy {
    #[must_use]
    pub const fn new(author: AuthorContext) -> Self {
        Self { author }
    }
}

/// Where the peer ID of a new writer slot is proposed from. The default is random; tests
/// inject [`SeededPeerIds`] so that the same seed gives the same document, since the peer ID
/// breaks ties between concurrent writes. A proposal that is already taken in the workspace is
/// skipped and the source asked again.
pub trait PeerIdSource: Send + Sync {
    fn next_peer_id(&self) -> PeerId;
}

/// A deterministic [`PeerIdSource`]: the same seed proposes the same sequence.
#[derive(Debug)]
pub struct SeededPeerIds(Mutex<u64>);

impl SeededPeerIds {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(Mutex::new(seed))
    }
}

impl PeerIdSource for SeededPeerIds {
    fn next_peer_id(&self) -> PeerId {
        // splitmix64
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        PeerId::new(z ^ (z >> 31))
    }
}

struct SharedPeerIds(Arc<dyn PeerIdSource>);

impl keel_store::PeerIdSource for SharedPeerIds {
    fn next_peer_id(&self) -> PeerId {
        self.0.next_peer_id()
    }
}

/// When the core writes a new snapshot and drops the update records it holds (ADR-0014, point
/// 4). The log is compacted after an acknowledged command once it holds this many records or
/// this many bytes of updates, as far as the process knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactionPolicy {
    pub max_records: usize,
    pub max_bytes: u64,
}

impl CompactionPolicy {
    /// A policy under which the core never starts a compaction, for a process that runs one
    /// command and ends: another process that has the workspace open makes a compaction wait for
    /// its lock and fail, and the process would pay that wait on every call.
    #[must_use]
    pub const fn never() -> Self {
        Self {
            max_records: usize::MAX,
            max_bytes: u64::MAX,
        }
    }
}

impl Default for CompactionPolicy {
    fn default() -> Self {
        Self {
            max_records: 1_000,
            max_bytes: 8 * 1024 * 1024,
        }
    }
}

/// The sources and settings of a [`Core`](crate::Core). Tests replace the clock and the ID
/// source with seeded ones, so equal inputs give equal documents.
#[derive(Clone)]
pub struct CoreConfig {
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdSource>,
    pub peer_policy: PeerPolicy,
    /// Where new writer slots take their peer ID from; `None` draws it at random.
    pub peer_ids: Option<Arc<dyn PeerIdSource>>,
    /// What the document's peer row calls this device.
    pub device_label: String,
    pub compaction: CompactionPolicy,
}

impl CoreConfig {
    /// The system clock and ID source, and the default compaction thresholds, for a process that
    /// writes as `author`.
    #[must_use]
    pub fn new(author: AuthorContext) -> Self {
        Self {
            clock: Arc::new(SystemClock),
            ids: Arc::new(SystemIdSource::new()),
            peer_policy: PeerPolicy::new(author),
            peer_ids: None,
            device_label: "local".to_owned(),
            compaction: CompactionPolicy::default(),
        }
    }

    #[must_use]
    pub fn with_clock(mut self, clock: impl Clock + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    #[must_use]
    pub fn with_ids(mut self, ids: impl IdSource + 'static) -> Self {
        self.ids = Arc::new(ids);
        self
    }

    #[must_use]
    pub fn with_peer_ids(mut self, peer_ids: impl PeerIdSource + 'static) -> Self {
        self.peer_ids = Some(Arc::new(peer_ids));
        self
    }

    #[must_use]
    pub const fn with_compaction(mut self, compaction: CompactionPolicy) -> Self {
        self.compaction = compaction;
        self
    }
}

impl CoreConfig {
    pub(crate) fn store_policy(&self) -> keel_store::PeerPolicy {
        let policy = keel_store::PeerPolicy::new(self.peer_policy.author);
        match &self.peer_ids {
            Some(source) => policy.with_peer_ids(Arc::new(SharedPeerIds(source.clone()))),
            None => policy,
        }
    }
}

impl std::fmt::Debug for CoreConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreConfig")
            .field("peer_policy", &self.peer_policy)
            .field("device_label", &self.device_label)
            .field("compaction", &self.compaction)
            .finish_non_exhaustive()
    }
}

/// The shared clock as the store's `impl Clock`.
pub(crate) struct SharedClock(pub Arc<dyn Clock>);

impl Clock for SharedClock {
    fn now(&self) -> Timestamp {
        self.0.now()
    }
}

/// The shared ID source as the store's `impl IdSource`.
pub(crate) struct SharedIds(pub Arc<dyn IdSource>);

impl IdSource for SharedIds {
    fn next_v7(&self) -> Uuid {
        self.0.next_v7()
    }
}
