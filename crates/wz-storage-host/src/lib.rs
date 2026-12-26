// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A storage hosted on a session of wz's Rust API.
//!
//! The storage service is [`wz_storage::storage_service::StorageService`], written once over the
//! [`StorageHost`] seam: a capture of what is put under the storage's key, an answer to what is
//! asked of it, the clock an unstamped sample is versioned with, and the reading of a refused
//! declaration. [`SessionHost`] is that seam on a [`Session`], as upstream's storage manager
//! hosts its storages on upstream's session
//! (`plugins/zenoh-plugin-storage-manager/src/storages_mgt/service.rs` @
//! `let storage_sub = match self.session.declare_subscriber(storage_key_expr).await {`), so a
//! program on the Rust API hosts a storage on whichever engine its session runs:
//! [`HostedStorage::declare`] over `SessionHost::new(&session)`.
//!
//! ## Why a crate of its own
//!
//! The host names both the Rust API and the storage plane, and neither can name the other:
//!
//! - wz-storage cannot name the API. The API's cooperative engine reaches the storage plane through
//!   its admin space (`zenoh` -> `wz-capi-coop` -> `wz-admin` -> `wz-storage`), so a dependency of
//!   wz-storage on `zenoh` closes a cycle.
//! - The API cannot carry it. The zenoh family's crates carry upstream's names and nothing wz-only
//!   (C10, `crates/wz/src/lib.rs`), and a storage hosted over a seam of wz's is wz-only.
//!
//! So it sits above both, at the layer of `wz-rest`, and like `wz-rest` it is handed a session and
//! names no engine.
//!
//! ## The drivers of a storage
//!
//! What a storage does on its own time is a driver beside it, each behind the feature of its name,
//! as upstream's storage manager runs them beside each storage: the sweep of its wildcard updates
//! (`garbage_collector`, `storage-mgr-garbage-collection`), the digest it publishes and reads
//! (`replication`, `storage-replication`), and the alignment it answers and asks (`aligner`,
//! `storage-aligner`). What each says and what the storage makes of it is wz-storage's
//! (`wz_storage::replica_exchange`); here are the session's declarations and queries and the
//! host's threads around it. A driver holds its storage weakly, so dropping the storage releases
//! its backend whatever driver is still alive.
//!
//! ## The volumes
//!
//! A storage's backend is created by the volume its config names. [`manager::HostedStorageManager`]
//! keeps volumes by id; [`volumes`] resolves a backend's name or a document's declaration to one of
//! this build's (the filesystem volume with `storage-backend-filesystem`, a volume loaded from a
//! library with `storage-mgr-dynamic-volume-loading`). They are the volumes every engine's host
//! resolves, not this host's own.

#[cfg(test)]
use wz_test_panics as _;

use std::sync::{Mutex, PoisonError};

use zenoh::bytes::{Encoding, ZBytes};
use zenoh::pubsub::Subscriber;
use zenoh::query::{Query, Queryable};
use zenoh::sample::{Sample, SampleKind};
use zenoh::time::{Timestamp, TimestampId, NTP64};
use zenoh::{Session, Wait};

use wz_session_core::byte_run::ReplyRun;
use wz_session_core::query_sink::{AnswerParts, ErrParts, QueryRef, ReplyError, ReplyOut};
use wz_session_core::sample::{EncodingHint, QosLevel, TimestampHint};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use wz_storage::storage_backend::MemoryStorage;
use wz_storage::storage_service::{StorageHost, StorageService, StorageServiceError};

// The thread a storage's periodic work runs on, which ends with its handle.
#[cfg(any(
    feature = "storage-replication",
    feature = "storage-mgr-garbage-collection"
))]
mod periodic;

pub mod manager;

#[cfg(feature = "plugins")]
pub mod plugin;

#[cfg(feature = "storage-mgr-garbage-collection")]
pub mod garbage_collector;

#[cfg(feature = "storage-replication")]
pub mod replication;

#[cfg(feature = "storage-aligner")]
pub mod aligner;

/// The volume a backend's name or a document's declaration resolves to.
pub use wz_storage_volumes as volumes;

/// A storage hosted on a [`Session`]: its data and the session's subscriber and queryable.
/// Dropping it undeclares both.
pub type HostedStorage<B = MemoryStorage> = StorageService<Subscriber<()>, Queryable<()>, B>;

/// Why a storage could not be hosted on a [`Session`].
pub type HostedStorageError = StorageServiceError<zenoh::Error, zenoh::Error>;

/// The zid of `session` as the session core spells it: the identity a storage on it stamps an
/// unstamped sample with, and the name a replica on it goes by.
pub fn session_zid(session: &Session) -> SessionZid {
    let zid = zenoh_protocol::core::ZenohIdProto::from(session.zid());
    SessionZid::new(&zid.to_le_bytes()[..zid.size()]).expect("a zid is one to sixteen bytes")
}

/// The [`StorageHost`] seam on a [`Session`]: what a storage declares, and the clock it versions
/// an unstamped sample with, are the session's.
#[derive(Clone, Copy)]
pub struct SessionHost<'s> {
    session: &'s Session,
}

impl<'s> SessionHost<'s> {
    /// The seam on `session`.
    pub fn new(session: &'s Session) -> Self {
        Self { session }
    }
}

impl StorageHost for SessionHost<'_> {
    type Capture = Subscriber<()>;
    type Answer = Queryable<()>;
    type CaptureError = zenoh::Error;
    type AnswerError = zenoh::Error;

    fn declare_capture<F>(&self, keyexpr: &str, on_sample: F) -> zenoh::Result<Subscriber<()>>
    where
        F: FnMut(&SampleRef<'_>) + Send + 'static,
    {
        // The session may call a callback from more than one thread; the storage's is called by
        // one at a time.
        let on_sample = Mutex::new(on_sample);
        self.session
            .declare_subscriber(keyexpr)
            .callback(move |sample: Sample| {
                let record = record_of(&sample);
                let mut on_sample = on_sample.lock().unwrap_or_else(PoisonError::into_inner);
                (*on_sample)(&record.record());
            })
            .wait()
    }

    fn declare_answer<F>(
        &self,
        keyexpr: &str,
        complete: bool,
        on_query: F,
    ) -> zenoh::Result<Queryable<()>>
    where
        F: FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
    {
        let on_query = Mutex::new(on_query);
        self.session
            .declare_queryable(keyexpr)
            .complete(complete)
            .callback(move |query: Query| {
                let mut on_query = on_query.lock().unwrap_or_else(PoisonError::into_inner);
                answer_through(&query, |view, out| (*on_query)(view, out));
            })
            .wait()
    }

    /// The session's clock, as upstream stamps an unstamped sample with
    /// `self.session.new_timestamp()`: it names the session's node, whatever `local_zid` is.
    fn fallback_stamp(
        &self,
        _local_zid: &SessionZid,
    ) -> impl FnMut() -> TimestampHint + Send + 'static {
        let session = self.session.clone();
        move || timestamp_hint_of(&session.new_timestamp())
    }

    /// Never: a declaration of the Rust API is the session's to keep, and the session declares it
    /// to every peer as the peer comes, so no refusal is one a later binding repairs.
    fn capture_unreachable(_error: &zenoh::Error) -> bool {
        false
    }

    fn answer_unreachable(_error: &zenoh::Error) -> bool {
        false
    }
}

/// Hand `query` to `on_query` as the session core's view of it, with the replies going through
/// the query.
pub(crate) fn answer_through(
    query: &Query,
    on_query: impl FnOnce(&QueryRef<'_>, &mut dyn ReplyOut),
) {
    let payload = query.payload().map(ZBytes::to_bytes);
    let encoding = query.encoding().and_then(encoding_hint_of);
    let attachment = query.attachment().map(ZBytes::to_bytes);
    let parameters = query.parameters().as_str();
    // The API lends no request id and no QoS of its query; the replies go through the query
    // itself, which answers on its own id and with its own QoS.
    let mut view = QueryRef::new(0, query.key_expr().as_str(), QosLevel::DEFAULT);
    view.parameters = (!parameters.is_empty()).then_some(parameters.as_bytes());
    view.payload = payload.as_deref();
    view.encoding = encoding
        .as_ref()
        .map(|hint| (hint.packed_id, hint.schema.as_deref()));
    view.attachment = attachment.as_deref();
    on_query(&view, &mut QueryReplies { query });
}

/// The replies of a storage to `query`, made through the query.
struct QueryReplies<'q> {
    query: &'q Query,
}

impl ReplyOut for QueryReplies<'_> {
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        let key = parts.key.unwrap_or(self.query.key_expr().as_str());
        let timestamp = parts
            .timestamp
            .and_then(|stamp| timestamp_of_parts(stamp.time, stamp.zid));
        let attachment = parts
            .attachment
            .map(|attachment| ZBytes::from(attachment.as_cow()));
        // A Put's payload in whichever form its storage lends it: one read as a single slice
        // would take a payload lent in several for a Del.
        let sent = match parts.body.payload() {
            Some(payload) => self
                .query
                .reply(key, payload.as_cow())
                .encoding(encoding_of_parts(
                    parts.encoding.map(|e| (e.packed_id, e.schema)),
                ))
                .timestamp(timestamp)
                .attachment(attachment)
                .wait(),
            None => self
                .query
                .reply_del(key)
                .timestamp(timestamp)
                .attachment(attachment)
                .wait(),
        };
        sent.map_err(|error| refusal_of(&error))
    }

    fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError> {
        // An Err's encoding names the id itself, not the packed word.
        let encoding = encoding_of_parts(parts.encoding.map(|(id, schema)| {
            (
                (id << 1) | u32::from(schema.is_some()),
                schema.map(ReplyRun::of),
            )
        }));
        self.query
            .reply_err(parts.payload)
            .encoding(encoding)
            .wait()
            .map_err(|error| refusal_of(&error))
    }

    // The session names the queryable that answers each reply itself.
    fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}

    fn clear_responder(&mut self) {}

    fn responder(&self) -> Option<(&[u8], u32)> {
        None
    }
}

/// The refusal `error` reports: the session's engine carries it as the error's source. An error
/// that carries none is the query's own refusal of the key, made before the engine is reached.
fn refusal_of(error: &zenoh::Error) -> ReplyError {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&**error);
    while let Some(current) = cause {
        if let Some(refusal) = current.downcast_ref::<ReplyError>() {
            return *refusal;
        }
        cause = current.source();
    }
    ReplyError::KeyExprNotMatch
}

/// The sample as the session core's record of it.
fn record_of(sample: &Sample) -> wz_session_core::sample::Sample {
    let key = sample.key_expr().as_str();
    let mut record = match sample.kind() {
        SampleKind::Put => {
            wz_session_core::sample::Sample::new_put(key, sample.payload().to_bytes().into_owned())
        }
        SampleKind::Delete => wz_session_core::sample::Sample::new_del(key),
    };
    if let Some(encoding) = encoding_hint_of(sample.encoding()) {
        record = record.with_encoding(encoding);
    }
    if let Some(timestamp) = sample.timestamp() {
        record = record.with_timestamp(timestamp_hint_of(timestamp));
    }
    if let Some(attachment) = sample.attachment() {
        record = record.with_attachment(attachment.to_bytes().into_owned());
    }
    record
}

/// The session core's hint for `encoding`, or `None` for the default one, which is the absence of
/// an encoding on the wire.
pub(crate) fn encoding_hint_of(encoding: &Encoding) -> Option<EncodingHint> {
    let encoding: zenoh_protocol::core::Encoding = encoding.clone().into();
    if encoding == zenoh_protocol::core::Encoding::default() {
        return None;
    }
    let schema = encoding
        .schema
        .as_ref()
        .map(|schema| schema.as_slice().to_vec());
    Some(EncodingHint {
        packed_id: (u32::from(encoding.id) << 1) | u32::from(schema.is_some()),
        schema,
    })
}

/// The encoding its packed id and schema say; none, or an id wider than an encoding's, is the
/// default one.
fn encoding_of_parts(parts: Option<(u32, Option<ReplyRun<'_>>)>) -> Encoding {
    parts
        .and_then(|(packed_id, schema)| {
            let id = u16::try_from(packed_id >> 1).ok()?;
            let schema = schema
                .filter(|_| packed_id & 1 == 1)
                .map(|schema| zenoh_buffers::ZSlice::from(schema.to_vec()));
            Some(zenoh_protocol::core::Encoding { id, schema })
        })
        .map(Encoding::from)
        .unwrap_or_default()
}

/// The session core's hint for `timestamp`.
fn timestamp_hint_of(timestamp: &Timestamp) -> TimestampHint {
    let id = timestamp.get_id();
    TimestampHint::new(
        timestamp.get_time().as_u64(),
        &id.to_le_bytes()[..id.size()],
    )
    .expect("a timestamp's id is at most sixteen bytes")
}

/// The timestamp its time and its clock's id say, when the id is one.
fn timestamp_of_parts(time: u64, id: &[u8]) -> Option<Timestamp> {
    let id = TimestampId::try_from(id).ok()?;
    Some(Timestamp::new(NTP64(time), id))
}

#[cfg(test)]
mod tests;
