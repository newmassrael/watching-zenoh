// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Wire-encode-time metadata bundles for Push (R237) and Query (R240).
//!
//! Both bundles are dispatch-boundary value types — the upper-layer
//! session API (`PublishOptions` / `QueryOptions`) converts caller
//! preferences into these and hands them to the codec layer. Keeping
//! the bundles in wz-session-core lets MCU profiles compose the same
//! API without dragging the tokio-bound session module.

use alloc::vec::Vec;

use crate::query_mode::{ConsolidationMode, QueryTarget};
use crate::sample::{EncodingHint, EncodingRef, QosLevel, SourceInfo, TimestampHint};

/// R237 — caller-supplied per-publish metadata routed through the
/// codec via `SessionLinkActions::send_push_with_meta` /
/// `send_undecl_push_with_meta`. Every field is optional so the empty
/// bundle reduces the wire shape to the metadata-stripped baseline
/// that `build_push_literal` / `build_push_aliased` /
/// `build_push_del_literal` / `build_push_del_aliased` emit.
///
/// Mirrors a subset of `PublishOptions` — the dispatch-time fields
/// (locality / reliability / kind) live on `PublishOptions`, the
/// wire-encode-time metadata lives here. The split keeps the wire
/// encoder boundary clean: session_glue stays oblivious to publisher
/// locality predicates, and the session module owns the conversion
/// via `PublishOptions::push_metadata`.
#[derive(Debug, Clone, Default)]
pub struct PushMetadata<'a> {
    /// Body-level timestamp (zenoh-pico `_z_m_push_commons_t._timestamp`,
    /// gated by `_Z_FLAG_Z_P_T` for Put / `_Z_FLAG_Z_D_T` for Del).
    pub timestamp: Option<&'a TimestampHint>,
    /// Body-level encoding (Put kind only; zenoh-pico `_z_msg_del_t`
    /// has no encoding slot so a `Del` build_push call ignores this
    /// field even when set). Read where the publish's holder keeps it, so no encoding is copied
    /// on its way to the wire.
    pub encoding: Option<EncodingRef<'a>>,
    /// Body-level source identification (ext_id=0x01 ENC_ZBUF).
    pub source_info: Option<&'a SourceInfo>,
    /// Body-level attachment blob (ext_id=0x03 ENC_ZBUF), borrowed from what the publish was
    /// handed: the encoder writes it where it lies.
    pub attachment: Option<&'a [u8]>,
    /// Outer-level QoS metadata (Push extension ext_id=0x01 ENC_ZINT).
    pub qos: Option<QosLevel>,
    /// Outer-level timestamp stack (Push extension ext_id=0x07 ENC_ZBUF), which the node that
    /// publishes starts and the nodes that route and receive add to.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<crate::ts_stack::TsStack>,
    /// Outer-level number of a publication its session sends both on a link and to a group (Push
    /// extension ext_id=0x0b ENC_ZINT, wz's own): the session's to give, once it knows both ways
    /// take it ([`crate::way_number`]).
    #[cfg(feature = "group-link-once")]
    pub way_number: Option<u32>,
}

impl PushMetadata<'_> {
    /// `true` when nothing rides the Push's outer chain but the QoS: no timestamp stack and no
    /// number, each of which a build without its feature has no slot for.
    pub(crate) fn outer_chain_is_qos_alone(&self) -> bool {
        #[cfg(feature = "group-link-once")]
        if self.way_number.is_some() {
            return false;
        }
        self.carries_no_ts_stack()
    }

    /// `true` when the metadata starts no timestamp stack, which a build without
    /// `pubsub-ts-stack` has no slot for.
    pub(crate) fn carries_no_ts_stack(&self) -> bool {
        #[cfg(feature = "pubsub-ts-stack")]
        {
            self.ts_stack.is_none()
        }
        #[cfg(not(feature = "pubsub-ts-stack"))]
        {
            true
        }
    }

    /// `true` when every metadata slot is `None` — callers can use
    /// this to short-circuit to the no-metadata `build_push_*` fast
    /// paths without paying the with-meta builder cost.
    pub fn is_empty(&self) -> bool {
        self.timestamp.is_none()
            && self.encoding.is_none()
            && self.source_info.is_none()
            && self.attachment.is_none()
            && self.qos.is_none()
            && self.outer_chain_is_qos_alone()
    }

    /// `true` when no slot but the QoS byte is set: a Put of this metadata is the bare Put
    /// header and the payload, with at most the outer QoS extension, which is the shape
    /// `lent_push::literal_put_with_qos` composes over the caller's own bytes. A timestamp,
    /// an encoding, a source info or an attachment takes the owned builder, which carries
    /// them.
    pub fn is_plain_apart_from_qos(&self) -> bool {
        self.has_no_body_field() && self.outer_chain_is_qos_alone()
    }

    /// `true` when no slot the body carries is set.
    fn has_no_body_field(&self) -> bool {
        self.timestamp.is_none()
            && self.encoding.is_none()
            && self.source_info.is_none()
            && self.attachment.is_none()
    }

    /// `true` when the QoS layer requests express delivery (the
    /// [`QosLevel::is_express`] projection of the optional `qos` slot).
    /// The single source for the "is this Push express" derivation the
    /// publish paths feed to the send seam's `express` arm (the
    /// `flush_if_express` batch-window drain). R311mv (session
    /// review) — both `Session::publish` and
    /// `Session::publish_aliased` consulted an inline copy of this
    /// derivation (introduced at R311ms / R311mt); centralised here so
    /// the projection has one home. The `transport-batching` gate stays
    /// at the seam (the flag is always computable; only its *effect* is
    /// batching-gated), so the publish call sites no longer fork on the
    /// feature.
    pub fn is_express(&self) -> bool {
        self.qos.as_ref().is_some_and(QosLevel::is_express)
    }
}

/// A publication's metadata as one of its ways is sent it: whole, or without the number of one sent
/// both ways ([`crate::way_number`]). The way's own word lies beside the metadata, which its sender
/// lends every way, so a way that leaves the number out copies nothing.
#[derive(Clone, Copy, Debug)]
pub struct SentMeta<'m> {
    meta: &'m PushMetadata<'m>,
    #[cfg(feature = "group-link-once")]
    numbered: bool,
}

impl<'m> SentMeta<'m> {
    /// `meta` without its number.
    #[cfg(feature = "group-link-once")]
    pub const fn unnumbered(meta: &'m PushMetadata<'m>) -> Self {
        Self {
            meta,
            numbered: false,
        }
    }

    /// `meta`, with its number where `numbered`.
    #[cfg(feature = "group-link-once")]
    pub const fn of(meta: &'m PushMetadata<'m>, numbered: bool) -> Self {
        Self { meta, numbered }
    }

    /// Whether the number is left in, one there or none.
    #[cfg(feature = "group-link-once")]
    pub const fn is_numbered(self) -> bool {
        self.numbered
    }

    /// What the publisher gave, whose number is this way's only as [`Self::way_number`] says.
    pub const fn whole(self) -> &'m PushMetadata<'m> {
        self.meta
    }

    /// The number the way sends with it.
    #[cfg(feature = "group-link-once")]
    pub fn way_number(self) -> Option<u32> {
        self.meta.way_number.filter(|_| self.numbered)
    }

    /// [`PushMetadata::is_plain_apart_from_qos`] of what the way sends.
    pub fn is_plain_apart_from_qos(self) -> bool {
        #[cfg(feature = "group-link-once")]
        if self.way_number().is_some() {
            return false;
        }
        self.meta.has_no_body_field() && self.meta.carries_no_ts_stack()
    }
}

impl<'m> From<&'m PushMetadata<'m>> for SentMeta<'m> {
    fn from(meta: &'m PushMetadata<'m>) -> Self {
        Self {
            meta,
            #[cfg(feature = "group-link-once")]
            numbered: true,
        }
    }
}

/// R240 — Query-side counterpart of [`PushMetadata`]. Bundles the
/// caller-set `QueryOptions` fields that route through the layered
/// `RequestQueryBuilder` so a `Session::query` call can hand them to
/// `SessionLinkActions::send_request_query_with_meta` without the
/// glue layer learning about `QueryOptions` directly.
///
/// Field coverage vs `QueryOptions` (R311y250 — every wire-propagatable
/// field now threads; `QueryOptions::allowed_destination` stays a
/// dispatch-time knob, not a wire field, so it is the only excluded slot):
///
/// | QueryOptions field | Wire propagation slot |
/// |--------------------|-----------------------|
/// | `target`           | `RequestQueryBuilder::request_target` |
/// | `consolidation`    | `RequestQueryBuilder::consolidation` |
/// | `attachment`       | `RequestQueryBuilder::query_attachment` |
/// | `parameters`       | `RequestQueryBuilder::parameters` (`Q_P` 0x40) |
/// | `timeout_ms`       | `RequestQueryBuilder::request_timeout_ms` |
/// | `payload`+`encoding` | `RequestQueryBuilder::query_value` (value ext 0x03), via the `value` slot below (threaded R311y250) |
///
/// R311y250 closed the last gap: `QueryOptions`' `payload` / `encoding`
/// now collapse into the [`Self::value`] slot (an `(encoding, payload)`
/// unit — the wire `_z_value_t` shape), which
/// `build_request_query_with_meta` threads onto
/// `RequestQueryBuilder::query_value` behind the `query-value` gate. The
/// codec extension itself landed R311y248 (the value ext `0x03`, via
/// `crate::query_value_ext`), correcting the R241+ carry that presumed an
/// inline slot was needed — the value rides the generic Query ext chain.
#[derive(Debug, Clone, Default)]
pub struct QueryMetadata {
    /// Reply target hint (`Q_T` flag on the outbound Query). `None`
    /// elides the target byte → peer decodes
    /// `Z_QUERY_TARGET_DEFAULT` = `BEST_MATCHING`.
    pub target: Option<QueryTarget>,
    /// Reply consolidation hint (`Q_C` flag + consolidation byte).
    /// `None` elides → peer decodes `Z_CONSOLIDATION_MODE_AUTO`.
    pub consolidation: Option<ConsolidationMode>,
    /// Query-level attachment blob (ext_id=0x05 ZBUF on the Query
    /// ext chain). `None` elides the ext.
    pub attachment: Option<Vec<u8>>,
    /// Query selector parameters (the `_sn=START..&_max=N` URL-style
    /// selector after `?`; the `Q_P` flag 0x40 + the params slice on the
    /// Query body). `None` (or empty) elides the flag + slice. What a
    /// recovery / history GET carries so the advanced cache's
    /// `answer_from_ring` filters its ring.
    pub parameters: Option<Vec<u8>>,
    /// Query-level source-info (querier identity: zid / eid / sn;
    /// ext_id=0x01 ZBUF on the Query ext chain). `None` elides the ext.
    pub source_info: Option<SourceInfo>,
    /// Query-level VALUE — the querier's attached `(encoding, payload)`
    /// pair (the wire `_z_value_t`; ext_id=0x03 ENC_ZBUF on the Query
    /// body chain, emitted FIRST — before source_info 0x01 and
    /// attachment 0x05 — per zenoh-pico's `_z_query_encode` order).
    /// `None` elides the ext. Threaded onto
    /// `crate::request_build::RequestQueryBuilder::query_value` by
    /// `build_request_query_with_meta` behind the `query-value` gate
    /// (R311y250); the codec landed R311y248. The tuple mirrors the
    /// builder's internal storage: `(encoding, payload)`.
    ///
    /// A fully-empty value (empty payload AND the zero encoding
    /// `EncodingHint::default()`) still emits NO ext — the builder's
    /// `build()` applies zenoh-pico's `.body` predicate, so a
    /// `Some((default, empty))` here is wire-equivalent to `None`
    /// (it only differs by taking the with-meta build path, exactly
    /// as `attachment = Some(empty)` does).
    pub value: Option<(EncodingHint, Vec<u8>)>,
    /// Request-level timeout in milliseconds. `0` elides the ext
    /// per zenoh-pico's `_z_n_msg_request_needed_exts` predicate
    /// (`msg->_ext_timeout_ms != 0`).
    pub timeout_ms: u32,
    /// Request-level QoS metadata — priority + congestion-control +
    /// express packed into the one `_z_n_qos_create` byte, carried as
    /// the Request outer extension `_Z_MSG_EXT_ENC_ZINT | 0x01`
    /// (zenoh-pico `_z_request_encode`, `src/protocol/codec/network.c`;
    /// zenoh `QoSType` on `Request`).
    ///
    /// The Request-side twin of [`PushMetadata::qos`]. Before this slot
    /// existed the packer ([`crate::sample::QosLevel::from_parts`]) and
    /// the emitter
    /// (`crate::request_build::RequestQueryBuilder::request_qos_typed`)
    /// were both built and both reachable only by hand-assembling a
    /// builder — no `QueryOptions` field fed them, so a `z_get` that set
    /// congestion control, priority or express was correct about the API
    /// and wrong about the wire.
    ///
    /// `None` elides the ext. A caller-set QoS equal to
    /// [`QosLevel::DEFAULT`] also elides it at the builder, mirroring the
    /// Push side's DEFAULT suppression, so "set it to the default" and
    /// "do not set it" produce the same bytes.
    pub qos: Option<QosLevel>,
    /// The timestamp stack of the Request (extension `0x7` of the Request, after the others),
    /// which the node that asks starts and the nodes that route and receive add to.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<crate::ts_stack::TsStack>,
}

impl QueryMetadata {
    /// `true` when the metadata starts no timestamp stack, which a build without
    /// `pubsub-ts-stack` has no slot for.
    fn carries_no_ts_stack(&self) -> bool {
        #[cfg(feature = "pubsub-ts-stack")]
        {
            self.ts_stack.is_none()
        }
        #[cfg(not(feature = "pubsub-ts-stack"))]
        {
            true
        }
    }

    /// `true` when every wire-propagatable slot is empty — callers
    /// can use this to short-circuit
    /// `SessionLinkActions::send_request_query`'s no-metadata fast
    /// path. Symmetric to [`PushMetadata::is_empty`].
    pub fn is_empty(&self) -> bool {
        self.target.is_none()
            && self.consolidation.is_none()
            && self.attachment.is_none()
            && self.parameters.is_none()
            && self.source_info.is_none()
            && self.value.is_none()
            && self.timeout_ms == 0
            && self.qos.is_none()
            && self.carries_no_ts_stack()
    }
}

// R311fs — QueryMetadata is_empty() tests, relocated from
// wz-runtime-tokio::session_glue to their SSOT home (this struct lives
// here). QueryMetadata + its query_mode field types are unconditionally
// compiled (no codec gate on this module), so the tests are
// `#[cfg(test)]`-only: the old session_glue `codec-request` gate was
// incidental to that cluster's location, not to this type's domain.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_metadata_default_is_empty() {
        let meta = QueryMetadata::default();
        assert!(meta.is_empty());
    }

    #[test]
    fn query_metadata_with_target_is_not_empty() {
        let meta = QueryMetadata {
            target: Some(QueryTarget::All),
            ..Default::default()
        };
        assert!(!meta.is_empty());
    }

    #[test]
    fn query_metadata_with_consolidation_is_not_empty() {
        let meta = QueryMetadata {
            consolidation: Some(ConsolidationMode::Latest),
            ..Default::default()
        };
        assert!(!meta.is_empty());
    }

    #[test]
    fn query_metadata_with_attachment_is_not_empty() {
        let meta = QueryMetadata {
            attachment: Some(b"q-att".to_vec()),
            ..Default::default()
        };
        assert!(!meta.is_empty());
    }

    #[test]
    fn query_metadata_with_timeout_ms_nonzero_is_not_empty() {
        let meta = QueryMetadata {
            timeout_ms: 5_000,
            ..Default::default()
        };
        assert!(!meta.is_empty());
    }

    #[test]
    fn query_metadata_with_value_is_not_empty() {
        // A payload-bearing value (zero encoding) makes the bundle
        // non-empty so `Session::query` takes the with-meta build path
        // that threads it onto `RequestQueryBuilder::query_value`.
        let meta = QueryMetadata {
            value: Some((EncodingHint::default(), b"q-value".to_vec())),
            ..Default::default()
        };
        assert!(!meta.is_empty());
    }

    /// A query that holds only a timestamp stack is not empty, or the sender would take the
    /// no-metadata path and drop the stack.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn query_metadata_with_a_timestamp_stack_is_not_empty() {
        let meta = QueryMetadata {
            ts_stack: Some(crate::ts_stack::TsStack::new(crate::ts_stack::point::SEND)),
            ..Default::default()
        };
        assert!(!meta.is_empty());
    }

    /// The Request that leaves has the wire's stack and the loopback leg has the other: a stack of
    /// the options for the session's own queryables, and one for the Request, which has one more
    /// record of routing.
    #[cfg(all(feature = "pubsub-ts-stack", feature = "query-get"))]
    #[test]
    fn the_request_and_the_loopback_leg_of_a_query_each_have_their_own_timestamp_stack() {
        use crate::query_options::QueryOptions;
        use crate::ts_stack::{point, TsStack};

        let mut local = TsStack::new(point::SEND | point::ROUTE);
        local.record(point::SEND, alloc::vec![1], false);
        let mut wire = local.clone();
        wire.record(point::ROUTE, alloc::vec![2], false);

        let both = QueryOptions::get().with_ts_stack(Some(local.clone()), Some(wire.clone()));
        assert_eq!(both.query_metadata().ts_stack, Some(wire));
        assert_eq!(both.ts_stack, Some(local.clone()));

        // With no stack of its own the Request has the loopback leg's.
        let same = QueryOptions::get().with_ts_stack(Some(local.clone()), None);
        assert_eq!(same.query_metadata().ts_stack, Some(local));

        // A query that is not instrumented has none. Whether the rest of its metadata is empty
        // depends on the fields the build carries (a default timeout is one), so this says only
        // that the stack adds nothing: dropping it from an instrumented query's metadata leaves
        // what a plain query has.
        let plain = QueryOptions::get();
        assert_eq!(plain.query_metadata().ts_stack, None);
        let mut without = QueryOptions::get()
            .with_ts_stack(Some(TsStack::new(point::SEND)), None)
            .query_metadata();
        without.ts_stack = None;
        assert_eq!(without.is_empty(), plain.query_metadata().is_empty());
    }
}
