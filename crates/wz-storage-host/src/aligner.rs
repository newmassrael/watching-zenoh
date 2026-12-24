// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The alignment of a replicated storage (`storage-aligner`) on a session of the Rust API: the
//! answer to a peer's alignment query, the pull of a peer's entries, and the pull a diverging
//! digest starts.
//!
//! What each message says and what the storage makes of it, and the pass a pull asks its queries
//! as, are [`wz_storage::replica_exchange`]'s; this is upstream's `spawn_aligner_queryable` and
//! `spawn_query_replica_aligner` (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
//! @ `pub(crate) fn spawn_query_replica_aligner(`) around them, on a queryable of the session
//! and on threads of the host.
//!
//! Upstream starts a task per query of a pull; a pull here asks its queries one after another
//! ([`AlignmentPass`]), and the pulls a digest subscriber starts run one at a time, the latest
//! divergence of each peer waiting its turn ([`DigestAligner`]).

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use zenoh::bytes::ZBytes;
use zenoh::handlers::FifoChannelHandler;
use zenoh::query::{Query, Queryable, Reply};
use zenoh::sample::{Locality, SampleKind};
use zenoh::{Session, Wait};

use wz_host_sync::{Condvar, Mutex, ThreadRole};
use wz_node_time::timestamp_source::wall_clock_ntp64;
use wz_session_core::query_mode::ConsolidationMode;
use wz_storage::replica_exchange::{
    aligner_keyexpr, aligner_keyexpr_for_hex, answer_alignment_into, decode_alignment_reply_parts,
    AlignmentAsk, AlignmentPass, DecodedReply, ALIGNER_QUERY_TIMEOUT_MS,
};
use wz_storage::storage_aligner::AlignmentQuery;
use wz_storage::storage_backend::StorageBackend;
use wz_storage::storage_replication::{DigestDiff, ReplicationConfig};
use wz_storage::storage_service::{Lock, SharedState};
use wz_storage::storage_state::StorageState;

use crate::replication::DigestSubscriber;
use crate::{answer_through, encoding_hint_of, session_zid};

/// The threads that pull a storage's differences from its peers.
static PULL: ThreadRole = ThreadRole::new("zext-align");

/// The answer to the alignment queries of a storage's peers: a queryable of the session on this
/// replica's aligner key. Dropping it undeclares the queryable.
///
/// It answers a remote replica alone and is not complete, as upstream's
/// (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `.declare_queryable(&aligner_ke)`): an asker names this replica's key, so completeness
/// tells it nothing.
pub struct AlignerService {
    _queryable: Queryable<()>,
}

impl AlignerService {
    /// Answer the alignment queries of the storage whose data is `state` on `session`, under
    /// the aligner key of `config` and of the session's zid, the key the replica's digest leads
    /// a peer to. The storage is held weakly.
    pub fn declare<B>(
        session: &Session,
        state: SharedState<B>,
        config: ReplicationConfig,
    ) -> zenoh::Result<Self>
    where
        B: StorageBackend + Send + 'static,
    {
        let zid = session_zid(session);
        let keyexpr = aligner_keyexpr(&config, zid.as_slice());
        let storage = Arc::downgrade(&state);
        drop(state);
        let queryable = session
            .declare_queryable(keyexpr)
            .allowed_origin(Locality::Remote)
            .callback(move |query: Query| {
                let Some(state) = storage.upgrade() else {
                    return;
                };
                answer_through(&query, |view, out| {
                    answer_alignment_into(
                        &state,
                        &config,
                        zid.as_slice(),
                        view,
                        out,
                        wall_clock_ntp64(),
                    );
                });
            })
            .wait()?;
        Ok(Self {
            _queryable: queryable,
        })
    }
}

/// Pull from the aligner on `peer_aligner_ke` what the storage whose data is `state` lacks,
/// starting with `first` (a `Diff` for a peer whose digest diverged on its aligner key, a
/// `Discovery` on [`discovery_keyexpr`](wz_storage::replica_exchange::discovery_keyexpr)), on a
/// thread of the host that ends with the pull. The storage is held weakly, borrowed for the
/// replies of each query.
pub fn query_replica_aligner<B>(
    session: &Session,
    state: SharedState<B>,
    config: ReplicationConfig,
    peer_aligner_ke: String,
    first: AlignmentQuery,
) -> io::Result<JoinHandle<()>>
where
    B: StorageBackend + Send + 'static,
{
    let session = session.clone();
    let storage = Arc::downgrade(&state);
    drop(state);
    PULL.builder().spawn(move || {
        pull(
            &session,
            &storage,
            &config,
            peer_aligner_ke,
            first,
            next_reply,
            || true,
        );
    })
}

/// The pulls a storage's diverging peers start: a [`DigestSubscriber`] whose divergences a
/// thread of the host pulls, one peer at a time. Dropping it undeclares the subscriber and ends
/// the thread; a pull under way ends at its next query.
pub struct DigestAligner {
    _subscriber: DigestSubscriber,
    _puller: Puller<DigestDiff>,
}

impl DigestAligner {
    /// Read the peers' digests for the storage whose data is `state` and pull from each peer
    /// that diverges what this replica lacks, on the peer's aligner key. A peer that diverges
    /// again before its pull starts is pulled once, by its latest divergence. The storage is held
    /// weakly.
    pub fn declare<B>(
        session: &Session,
        state: SharedState<B>,
        config: ReplicationConfig,
    ) -> zenoh::Result<Self>
    where
        B: StorageBackend + Send + 'static,
    {
        let pending = Arc::new(Pending::default());
        let puller = {
            let pending = Arc::clone(&pending);
            let session = session.clone();
            let storage = Arc::downgrade(&state);
            let config = config.clone();
            Puller::spawn(Arc::clone(&pending), move || {
                while let Some((peer_zid_hex, diff)) = pending.next() {
                    pull(
                        &session,
                        &storage,
                        &config,
                        aligner_keyexpr_for_hex(&config, &peer_zid_hex),
                        AlignmentQuery::Diff(diff),
                        next_reply,
                        || !pending.stopped(),
                    );
                }
            })?
        };
        let subscriber = DigestSubscriber::declare(
            session,
            state,
            config,
            move |peer_zid_hex: &str, diff: DigestDiff| pending.push(peer_zid_hex, diff),
        )?;
        Ok(Self {
            _subscriber: subscriber,
            _puller: puller,
        })
    }
}

/// The thread a [`DigestAligner`] pulls on. Dropping it stops the thread without waiting for
/// it: a query under way runs to its end, at most its timeout, and the thread holds the storage
/// only weakly meanwhile.
struct Puller<T> {
    pending: Arc<Pending<T>>,
}

impl<T> Puller<T> {
    fn spawn(pending: Arc<Pending<T>>, work: impl FnOnce() + Send + 'static) -> io::Result<Self> {
        PULL.spawn(work)?;
        Ok(Self { pending })
    }
}

impl<T> Drop for Puller<T> {
    fn drop(&mut self) {
        self.pending.stop();
    }
}

/// The divergences waiting to be pulled, the latest of each peer, and whether the pulls are to
/// stop.
struct Pending<T> {
    queue: Mutex<Queue<T>>,
    ready: Condvar,
}

struct Queue<T> {
    by_peer: BTreeMap<String, T>,
    stopped: bool,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self {
            queue: Mutex::new(Queue {
                by_peer: BTreeMap::new(),
                stopped: false,
            }),
            ready: Condvar::new(),
        }
    }
}

impl<T> Pending<T> {
    /// Queue `item` for `peer`, in place of what waited for it.
    fn push(&self, peer: &str, item: T) {
        let mut queue = self.queue.lock();
        if queue.stopped {
            return;
        }
        queue.by_peer.insert(peer.to_string(), item);
        self.ready.notify_one();
    }

    /// The next peer and its item, waiting for one; `None` once stopped.
    fn next(&self) -> Option<(String, T)> {
        let mut queue = self.queue.lock();
        loop {
            if queue.stopped {
                return None;
            }
            if let Some(next) = queue.by_peer.pop_first() {
                return Some(next);
            }
            queue = self.ready.wait(queue);
        }
    }

    fn stop(&self) {
        let mut queue = self.queue.lock();
        queue.stopped = true;
        queue.by_peer.clear();
        self.ready.notify_all();
    }

    fn stopped(&self) -> bool {
        self.queue.lock().stopped
    }
}

/// The replies to one alignment query, as the session hands them.
type Replies = FifoChannelHandler<Reply>;

/// The next of `replies`, waited for; `None` once the session ended the query, at its last reply
/// or at its timeout.
fn next_reply(replies: &Replies) -> Option<Reply> {
    replies.recv().ok()
}

/// One pull: the queries of an [`AlignmentPass`] asked on `session` one after another, while
/// `go_on` holds and the storage lives, the replies of each read by `next_reply` to their end.
fn pull<B: StorageBackend>(
    session: &Session,
    storage: &Weak<Lock<StorageState<B>>>,
    config: &ReplicationConfig,
    peer_aligner_ke: String,
    first: AlignmentQuery,
    next_reply: impl Fn(&Replies) -> Option<Reply>,
    go_on: impl Fn() -> bool,
) {
    let mut pass = AlignmentPass::new(peer_aligner_ke, first);
    while go_on() {
        let Some(ask) = pass.next_ask() else {
            return;
        };
        let replies = ask_aligner(session, &ask, &next_reply);
        let Some(state) = storage.upgrade() else {
            return;
        };
        pass.answered(&ask, replies, &state, config);
    }
}

/// The replies to `ask`, read by `next_reply` until it has no more. A query the session refuses has
/// none.
fn ask_aligner(
    session: &Session,
    ask: &AlignmentAsk,
    next_reply: impl Fn(&Replies) -> Option<Reply>,
) -> Vec<DecodedReply> {
    let Ok(replies) = session
        .get(ask.keyexpr.as_str())
        .attachment(ask.attachment.clone())
        .consolidation(consolidation_of(ask.consolidation))
        .timeout(Duration::from_millis(u64::from(ALIGNER_QUERY_TIMEOUT_MS)))
        .wait()
    else {
        return Vec::new();
    };
    let mut decoded = Vec::new();
    while let Some(reply) = next_reply(&replies) {
        decoded.extend(decode_reply(&reply));
    }
    decoded
}

/// The aligner reply `reply` carries; an error reply carries none, and upstream skips it.
fn decode_reply(reply: &Reply) -> Option<DecodedReply> {
    let sample = reply.result().ok()?;
    let attachment = sample.attachment().map(ZBytes::to_bytes);
    let payload = sample.payload().to_bytes();
    let encoding = match sample.kind() {
        SampleKind::Put => encoding_hint_of(sample.encoding()),
        SampleKind::Delete => None,
    };
    decode_alignment_reply_parts(
        attachment.as_deref(),
        &payload,
        encoding
            .as_ref()
            .map(|hint| (hint.packed_id, hint.schema.as_deref())),
    )
}

/// The API's consolidation mode for the session core's.
fn consolidation_of(mode: ConsolidationMode) -> zenoh::query::ConsolidationMode {
    match mode {
        ConsolidationMode::None => zenoh::query::ConsolidationMode::None,
        ConsolidationMode::Monotonic => zenoh::query::ConsolidationMode::Monotonic,
        ConsolidationMode::Latest => zenoh::query::ConsolidationMode::Latest,
    }
}

#[cfg(test)]
mod tests;
