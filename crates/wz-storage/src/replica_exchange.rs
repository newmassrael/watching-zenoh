// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the replicas of a storage say to each other, read and written over any session: the
//! digest a replica publishes and the reading of a peer's, and the alignment exchange that pulls
//! what a digest found diverging.
//!
//! Upstream's replication runs four loops on its session
//! (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs` @
//! `pub(crate) fn spawn_digest_publisher(`): a digest publisher, a digest subscriber, an aligner
//! queryable and the aligner queries a divergence starts. What each loop does to a message, which
//! key it goes on and what the storage makes of it, is here and names no session; the loops are
//! each host's, so a host's driver is the timer, the declaration and the query of its session
//! around these.
//!
//! The alignment pull is a pass ([`AlignmentPass`]): it hands its host one query at a time and
//! takes the replies back, so a host that waits on a task and one that waits on a thread drive
//! the same request tree.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::storage_backend::StorageBackend;
use crate::storage_replication::{wire, zid_to_zenoh_hex, DigestDiff, ReplicationConfig};
use crate::storage_service::SharedState;

#[cfg(feature = "storage-aligner")]
pub use self::alignment::*;

/// The keyexpr a replica publishes its Digest on: `@-digest/<zid-hex>/<config-fp>`. zenoh
/// `digest_key_expr_formatter` `@-digest/${zid:*}/${hash_configuration:*}`
/// (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `pub digest_key_expr_formatter:`), filled with the replica zid and the configuration
/// fingerprint (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `zid = replication.zenoh_session.zid(),`).
///
/// Both components are rendered as upstream's `keformat` renders them, through their `Display`:
/// the zid as zenoh's `ZenohId` shows it ([`zid_to_zenoh_hex`]: the little-endian id read as a
/// `u128`, in big-endian hex, not a hex of each byte) and the fingerprint as the decimal `u64`.
pub fn digest_keyexpr(config: &ReplicationConfig, local_zid: &[u8]) -> String {
    format!(
        "@-digest/{}/{}",
        zid_to_zenoh_hex(local_zid),
        config.fingerprint().value()
    )
}

/// The `<zid-hex>` of a digest keyexpr `@-digest/<zid-hex>/<config-fp>`, the inverse of
/// [`digest_keyexpr`]'s zid: a digest carries no zid of its own, so the peer it came from is read
/// off its key (zenoh `digest_key_expr_formatter::parse`,
/// `plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `digest_key_expr_formatter::parse(sample.key_expr())`). `None` for a key that is not one.
///
/// The zid must be hex, which is all [`zid_to_zenoh_hex`] writes: a peer that put a wildcard there
/// (`@-digest/a$*/<fp>`) would otherwise have this replica's targeted pull, and its diff, fan out
/// to every replica the wildcard meets ([`aligner_keyexpr_for_hex`]).
pub fn digest_keyexpr_zid_hex(keyexpr: &str) -> Option<&str> {
    let (zid_hex, fp) = keyexpr.strip_prefix("@-digest/")?.split_once('/')?;
    if fp.is_empty()
        || fp.contains('/')
        || zid_hex.is_empty()
        || !zid_hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(zid_hex)
}

/// The keyexpr a replica hears its peers' Digests on: `@-digest/*/<config-fp>`, any zid but this
/// replica's own configuration, so only a compatibly configured replica's digest arrives (zenoh,
/// `plugins/zenoh-plugin-storage-manager/src/replication/core.rs` @ `zid = "*",`).
pub fn digest_subscribe_keyexpr(config: &ReplicationConfig) -> String {
    format!("@-digest/*/{}", config.fingerprint().value())
}

/// The key and the encoded Digest one publication carries, at the wall-clock NTP64 `now`: the
/// Hot era ends at the current interval, `config.classify(now).0` (zenoh `last_elapsed_interval`).
/// The host puts it on the wire with no locality filter, so it reaches the remote replicas; a
/// replica hears none of its own, its digest subscriber being remote-only.
pub fn digest_frame<B: StorageBackend>(
    state: &SharedState<B>,
    config: &ReplicationConfig,
    local_zid: &[u8],
    now: u64,
) -> (String, Vec<u8>) {
    let hot_upper = config.classify(now).0;
    let digest = state.with(|st| st.replication_digest(config, hot_upper));
    (digest_keyexpr(config, local_zid), wire::encode(&digest))
}

/// What this replica lacks against a peer whose encoded Digest is `peer_bytes`, at the wall-clock
/// NTP64 `now`: upstream's digest subscriber up to the point it asks the peer's aligner
/// (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
/// @ `if let Ok(sample) = subscriber.recv_async().await {`). `None` when the two agree, when the
/// payload is no Digest, or when the peer is on another configuration
/// ([`Digest::diff`](crate::storage_replication::Digest::diff) refuses a fingerprint that differs).
pub fn peer_divergence<B: StorageBackend>(
    state: &SharedState<B>,
    config: &ReplicationConfig,
    peer_bytes: &[u8],
    now: u64,
) -> Option<DigestDiff> {
    let peer = wire::decode(peer_bytes).ok()?;
    let hot_upper = config.classify(now).0;
    let local = state.with(|st| st.replication_digest(config, hot_upper));
    local.diff(peer)
}

#[cfg(feature = "storage-aligner")]
mod alignment {
    use alloc::format;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;

    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyOut};
    use wz_session_core::sample::EncodingHint;

    use crate::storage_aligner::wire::{
        decode_alignment_query, decode_alignment_reply, encode_alignment_query,
        encode_alignment_reply,
    };
    use crate::storage_aligner::{
        Action, AlignmentFollowup, AlignmentQuery, AlignmentReply, RetrievedValue,
    };
    use crate::storage_backend::StorageBackend;
    use crate::storage_replication::{zid_to_zenoh_hex, ReplicationConfig};
    use crate::storage_service::SharedState;

    /// How long an alignment query waits for its replies: upstream's session default for a get,
    /// 10 s (zenoh-config `queries_default_timeout`), which its aligner queries inherit.
    pub const ALIGNER_QUERY_TIMEOUT_MS: u32 = 10_000;

    /// The most queries one [`AlignmentPass`] asks. A conformant peer's request tree is shallow
    /// (Cold, Intervals, SubIntervals, Events, Retrieval), but a peer that answers every query with
    /// fresh `Discovery` replies grows it without bound (upstream spawns a task for each,
    /// `aligner_reply.rs`). A pass that reaches the bound ends; the next digest that still
    /// diverges starts another, so a deep alignment converges over several passes.
    pub const MAX_ALIGNMENT_QUERIES: usize = 100_000;

    /// One aligner reply as the storage takes it: the [`AlignmentReply`], and the value a Put
    /// `Retrieval` carries.
    pub type DecodedReply = (AlignmentReply, Option<RetrievedValue>);

    /// The keyexpr a replica's aligner answers on: `@zid/<zid-hex>/<config-fp>/aligner`, zenoh
    /// `aligner_key_expr_formatter` (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
    /// @ `pub aligner_key_expr_formatter:`), the same two values the digest keyexpr carries.
    pub fn aligner_keyexpr(config: &ReplicationConfig, local_zid: &[u8]) -> String {
        aligner_keyexpr_for_hex(config, &zid_to_zenoh_hex(local_zid))
    }

    /// [`aligner_keyexpr`] for a peer whose zid is known as the hex its digest keyexpr carries
    /// ([`super::digest_keyexpr_zid_hex`]).
    pub fn aligner_keyexpr_for_hex(config: &ReplicationConfig, zid_hex: &str) -> String {
        format!("@zid/{}/{}/aligner", zid_hex, config.fingerprint().value())
    }

    /// The keyexpr an initial alignment asks: `@zid/*/<config-fp>/aligner`, every replica on this
    /// configuration; the `Monotonic` consolidation keeps the first to answer.
    pub fn discovery_keyexpr(config: &ReplicationConfig) -> String {
        format!("@zid/*/{}/aligner", config.fingerprint().value())
    }

    /// Answer one alignment query `view` into `out`, from the shared state at the wall-clock
    /// NTP64 `now`: the query is the attachment, each answer goes back under the query's key with
    /// the serialized [`AlignmentReply`] as its attachment and, for a Put `Retrieval`, the stored
    /// value as its payload (`plugins/zenoh-plugin-storage-manager/src/replication/core/aligner_query.rs`
    /// @ `fn reply_to_query`). A query with no attachment, or one that is no query, is answered
    /// with nothing, as upstream skips it
    /// (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
    /// @ `if query.attachment().is_none() {`).
    pub fn answer_alignment_into<B: StorageBackend>(
        state: &SharedState<B>,
        config: &ReplicationConfig,
        local_zid: &[u8],
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now: u64,
    ) {
        let Some(query) = view
            .attachment
            .and_then(|bytes| decode_alignment_query(bytes).ok())
        else {
            return;
        };
        let responses = state.with(|st| st.answer_alignment_query(config, &query, local_zid, now));
        for response in responses {
            let attachment = encode_alignment_reply(&response.reply);
            let (payload, encoding) = match &response.value {
                Some(value) => (
                    value.payload.as_slice(),
                    value.encoding.as_ref().map(Into::into),
                ),
                None => (&[][..], None),
            };
            // Under the query's own key, so a refusal of the key is impossible; upstream logs a
            // refusal anyway (`aligner_query.rs` @ `Failed to reply to Query`).
            if let Err(e) = out.send(AnswerParts::keyed_attached(
                view.keyexpr,
                payload,
                encoding,
                &attachment,
            )) {
                log::error!("Failed to reply to Query: {e:?}");
            }
        }
    }

    /// The consolidation `query` is asked with: `Discovery` wants the one replica that answers
    /// first (`Monotonic`, `plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
    /// @ `consolidation = ConsolidationMode::Monotonic;`); every other query is answered once per
    /// event and keeps them all (`None`).
    pub fn consolidation_for(query: &AlignmentQuery) -> ConsolidationMode {
        match query {
            AlignmentQuery::Discovery => ConsolidationMode::Monotonic,
            _ => ConsolidationMode::None,
        }
    }

    /// One aligner reply read from its parts: the attachment that carries the [`AlignmentReply`],
    /// and the payload and encoding of a reply that is a Put (`put_encoding` is the encoding a Put
    /// names, never an error's). `None` for a reply with no attachment, or one that is no reply,
    /// which upstream skips (`Skipping reply without attachment`).
    ///
    /// Only a `Retrieval` of a Put or of a wildcard Put carries a value, which is the answer side's
    /// rule and the storage's: a `Delete` or a wildcard `Delete` is applied from its metadata
    /// alone, and the storage registers a wildcard Put only with its value.
    pub fn decode_alignment_reply_parts(
        attachment: Option<&[u8]>,
        payload: &[u8],
        put_encoding: Option<(u32, Option<&[u8]>)>,
    ) -> Option<DecodedReply> {
        let reply = decode_alignment_reply(attachment?).ok()?;
        let value = match &reply {
            AlignmentReply::Retrieval(meta)
                if matches!(meta.action(), Action::Put | Action::WildcardPut(_)) =>
            {
                Some(RetrievedValue {
                    payload: payload.to_vec(),
                    encoding: put_encoding.map(|(packed_id, schema)| EncodingHint {
                        packed_id,
                        schema: schema.map(<[u8]>::to_vec),
                    }),
                })
            }
            _ => None,
        };
        Some((reply, value))
    }

    /// One query of an [`AlignmentPass`]: the keyexpr it goes to, the attachment it carries and the
    /// consolidation it is asked with.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AlignmentAsk {
        /// The aligner keyexpr the query goes to.
        pub keyexpr: String,
        /// The encoded [`AlignmentQuery`], the query's attachment.
        pub attachment: Vec<u8>,
        /// The consolidation the query is asked with.
        pub consolidation: ConsolidationMode,
        discovery: bool,
    }

    /// One alignment against a peer, from its first query to the end of the request tree it grows:
    /// upstream's `spawn_query_replica_aligner` and the queries each reply's processing starts
    /// (`plugins/zenoh-plugin-storage-manager/src/replication/core.rs`
    /// @ `pub(crate) fn spawn_query_replica_aligner(`). Upstream spawns a task per query; a pass
    /// asks them one after another, so the host's driver is a loop of [`Self::next_ask`], the
    /// session's query, and [`Self::answered`].
    pub struct AlignmentPass {
        pending: Vec<(String, AlignmentQuery)>,
        asked: usize,
    }

    impl AlignmentPass {
        /// A pass that asks `first` of the aligner on `peer_aligner_ke` (a `Diff` of a peer whose
        /// digest diverged, or a `Discovery` on [`discovery_keyexpr`]).
        pub fn new(peer_aligner_ke: String, first: AlignmentQuery) -> Self {
            Self {
                pending: vec![(peer_aligner_ke, first)],
                asked: 0,
            }
        }

        /// The next query to ask, or `None` when the tree is exhausted or the pass has asked
        /// [`MAX_ALIGNMENT_QUERIES`].
        pub fn next_ask(&mut self) -> Option<AlignmentAsk> {
            if self.asked >= MAX_ALIGNMENT_QUERIES {
                return None;
            }
            let (keyexpr, query) = self.pending.pop()?;
            self.asked += 1;
            Some(AlignmentAsk {
                attachment: encode_alignment_query(&query),
                consolidation: consolidation_for(&query),
                discovery: matches!(query, AlignmentQuery::Discovery),
                keyexpr,
            })
        }

        /// Hand the storage the replies `ask` was given, and queue the queries they lead to.
        ///
        /// A `Discovery` takes its first reply alone, as upstream does
        /// (`to discover / align with a single Replica so we break here.`): several would start
        /// several full pulls. The lock is taken for the replies alone, never across a query.
        pub fn answered<B: StorageBackend>(
            &mut self,
            ask: &AlignmentAsk,
            mut replies: Vec<DecodedReply>,
            state: &SharedState<B>,
            config: &ReplicationConfig,
        ) {
            if ask.discovery {
                replies.truncate(1);
            }
            let mut followups = Vec::new();
            state.with(|st| {
                for (reply, value) in replies {
                    let followup = st.process_alignment_reply(config, reply, value);
                    if let Some(step) = next_query(followup, &ask.keyexpr, config) {
                        followups.push(step);
                    }
                }
            });
            self.pending.extend(followups);
        }
    }

    /// The query a followup asks next: a finer one of the same peer, or `All` of a replica a
    /// `Discovery` found, on its own aligner keyexpr (`aligner_reply.rs`).
    pub(super) fn next_query(
        followup: AlignmentFollowup,
        current_ke: &str,
        config: &ReplicationConfig,
    ) -> Option<(String, AlignmentQuery)> {
        match followup {
            AlignmentFollowup::Done => None,
            AlignmentFollowup::Query(query) => Some((current_ke.to_string(), query)),
            AlignmentFollowup::DiscoveredReplica(zid) => {
                Some((aligner_keyexpr(config, &zid), AlignmentQuery::All))
            }
        }
    }
}

#[cfg(test)]
mod tests;
