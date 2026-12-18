// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a `get` asks, every field borrowed from whoever holds it: the description the session
//! writes a `Request(Query)` from (`lent_request::RequestWriter`) and, where the session sends
//! an owned message instead, builds that message from (`GetParts::owned_request`). The options a
//! program states (`QueryOptions::query_parts`) and the metadata a session API hands down
//! (`QueryParts::of_metadata`) are both read into it, so the wire a query takes does not depend
//! on which of them it came from. [`QueryAsk`] is that description with what the session itself
//! reads of the get, which is what an engine is asked.

use crate::query_mode::{ConsolidationMode, QueryTarget};
use crate::reply_stage::EncodingParts;
use crate::sample::{QosLevel, SourceInfo};
use crate::wire_key::WireKey;
use sce_forge_runtime::codec::CodecError;

/// What a query asks of the peers that answer it, apart from its request id and its key.
///
/// An empty slice states that there is none: the wire carries no empty parameters and no empty
/// attachment. Each field rides only in a build that composes it (`query-selector-parameters`,
/// `query-value`, `query-source-info`, `query-attachment`), as the owned builder reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryParts<'a> {
    /// The selector parameters.
    pub parameters: &'a [u8],
    /// Whether the reply-keyexpr-any flag is sent after the parameters
    /// ([`crate::selector_params::anyke_suffix`]): set by whoever read that the parameters do not
    /// carry it, so the flag is written where they are and nothing is copied.
    pub anyke: bool,
    /// The consolidation the asker states, or none for the default.
    pub consolidation: Option<ConsolidationMode>,
    /// The target of the query, or none for the default.
    pub target: Option<QueryTarget>,
    /// How long the peer may take, in milliseconds; zero states no bound.
    pub timeout_ms: u32,
    /// The QoS of the request; the default is not written.
    pub qos: QosLevel,
    /// The value the query carries: its encoding and its payload. A payload of no bytes under
    /// the zero encoding is no value.
    pub value: Option<(EncodingParts<'a>, &'a [u8])>,
    /// The source the query names.
    pub source_info: Option<&'a SourceInfo>,
    /// The attachment.
    pub attachment: &'a [u8],
    /// The timestamp stack the query starts.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
}

impl<'a> QueryParts<'a> {
    /// A query that states nothing beyond its key: every slot at the value the wire leaves out.
    pub const PLAIN: Self = Self {
        parameters: &[],
        anyke: false,
        consolidation: None,
        target: None,
        timeout_ms: 0,
        qos: QosLevel::DEFAULT,
        value: None,
        source_info: None,
        attachment: &[],
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: None,
    };

    /// The mode the asker's sink consolidates the replies with: the one the Request states, and
    /// [`ConsolidationMode::None`], which passes every reply, where it states none, as a build
    /// with no consolidation capability writes it. Read from the parts the Request is written
    /// from, so the parameters are read once and the sink and the wire cannot be told two modes.
    pub fn sink_consolidation(&self) -> ConsolidationMode {
        self.consolidation.unwrap_or(ConsolidationMode::None)
    }

    /// This query without the slots the build composes no reading of (`query-target`,
    /// `query-consolidation`, `query-timeout`), as a program's options are read
    /// (`QueryOptionsOf::query_parts`): what a door that fills the slots itself passes them
    /// through, its own crate having no name for those features.
    pub const fn composed(mut self) -> Self {
        if cfg!(not(feature = "query-target")) {
            self.target = None;
        }
        if cfg!(not(feature = "query-consolidation")) {
            self.consolidation = None;
        }
        if cfg!(not(feature = "query-timeout")) {
            self.timeout_ms = 0;
        }
        self
    }

    /// Which replies the query accepts, read in `dialect`, the one the session that asks it
    /// states: any key where the flag is sent, or where the parameters carry it already.
    pub fn accepts_in(
        &self,
        dialect: crate::reply_acceptance::ReplyKeyDialect,
    ) -> crate::reply_acceptance::ReplyKeyExpr {
        use crate::reply_acceptance::ReplyKeyExpr;
        if self.anyke {
            return ReplyKeyExpr::Any;
        }
        ReplyKeyExpr::from_parameter_bytes_in(dialect, Some(self.parameters))
    }
}

/// Whom a get is asked for: what an end of one owner's gets finds them by, compared whole and
/// never read through. An owner's place, by its address while the place stands
/// ([`Self::of_place`]), or an entity, by the id of its write filter ([`Self::of_filter`]), as
/// zenoh-pico ends a querier's pending queries by the querier's id
/// (`vendor/zenoh-pico/src/session/query.c` @
/// `void _z_unregister_pending_queries_from_querier(_z_session_t *zn, uint32_t querier_id) {`):
/// a filter's id is not handed to a later filter while its gets can stand, as the address of a
/// place given back can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetsOwner(Owner);

/// What a [`GetsOwner`] names, each whole on every target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Place(usize),
    Filter(u32),
}

impl GetsOwner {
    /// The owner that is the place at `place`, named by its address: a reference or a pointer
    /// to the place, which the name never reads.
    pub fn of_place<T: ?Sized>(place: *const T) -> Self {
        Self(Owner::Place(place.cast::<u8>() as usize))
    }

    /// The owner that is the entity whose write filter is `filter`, named by the filter's id.
    pub const fn of_filter(filter: u32) -> Self {
        Self(Owner::Filter(filter))
    }
}

/// One query as the engine that asks it reads it: what the peers are told
/// ([`QueryParts`]) and what the session reads of it itself, every slot borrowed from whoever
/// asks, for the call. A value with nothing to let go of, which the door that asks writes once
/// and the engine's one get reads where it lies; an engine that keeps the query past the call
/// makes options of its own of it (`QueryAsk::to_owned_options`).
#[derive(Debug, Clone, Copy)]
pub struct QueryAsk<'a> {
    /// What the query asks of the peers.
    pub parts: QueryParts<'a>,
    /// Whether the query is asked of the peers, of the session's own queryables, or of both.
    pub allowed_destination: crate::locality::Locality,
    /// The links the query may go out on (policy `entity-link-restriction`).
    pub links: crate::link_restriction::LinkRestriction,
    /// How a face is read against [`Self::links`] (`entity-link-rules`): a querier's rule.
    #[cfg(feature = "entity-link-rules")]
    pub link_rule: crate::link_restriction::LinkRule,
    /// The one node the query is addressed to (policy `targeted-query`).
    pub target_peer: Option<crate::session_zid::SessionZid>,
    /// How a query addressed to [`Self::target_peer`] is asked when no link reaches that node.
    pub node_fallback: crate::peer_target::NodeFallback,
    /// The caller's report of what became of each send of the query, link by link.
    #[cfg(feature = "link-report")]
    pub link_report: Option<&'a dyn crate::link_report::LinkReport>,
    /// Whether the callback sees the timestamp of the replies.
    pub expose_timestamp: crate::timestamp_visibility::ExposeTimestamp,
    /// How the get tells its caller that its deadline passed before its answer did.
    pub deadline_told: crate::reply_sink::DeadlineTold,
    /// The timestamp stack the session's own queryables are shown; the one a link carries is
    /// [`QueryParts::ts_stack`].
    #[cfg(feature = "pubsub-ts-stack")]
    pub own_ts_stack: Option<&'a crate::ts_stack::TsStack>,
    /// What the node records on the timestamp stack of each reply as it arrives.
    #[cfg(feature = "pubsub-ts-stack")]
    pub reply_arrival: Option<&'a crate::reply_sink::ReplyArrival>,
    /// Whom the get is asked for, which an end of that owner's gets finds it by; `None` for a
    /// get of no owner.
    pub owner: Option<GetsOwner>,
}

// The door's frame holds one for the call with no glue to run at its returns.
const _: () = assert!(!core::mem::needs_drop::<QueryAsk<'static>>());

impl<'a> QueryAsk<'a> {
    /// A query that states nothing beyond its key, asked of every peer and of the session itself.
    pub const PLAIN: Self = Self {
        parts: QueryParts::PLAIN,
        allowed_destination: crate::locality::Locality::Any,
        links: crate::link_restriction::LinkRestriction::Any,
        #[cfg(feature = "entity-link-rules")]
        link_rule: crate::link_restriction::LinkRule::EITHER,
        target_peer: None,
        node_fallback: crate::peer_target::NodeFallback::Nothing,
        #[cfg(feature = "link-report")]
        link_report: None,
        expose_timestamp: crate::timestamp_visibility::ExposeTimestamp::OfSession,
        deadline_told: crate::reply_sink::DeadlineTold::Reply,
        #[cfg(feature = "pubsub-ts-stack")]
        own_ts_stack: None,
        #[cfg(feature = "pubsub-ts-stack")]
        reply_arrival: None,
        owner: None,
    };

    /// This query with `payload` as its value, under the encoding it states.
    #[must_use]
    pub const fn with_payload(mut self, payload: &'a [u8]) -> Self {
        let encoding = match self.parts.value {
            Some((encoding, _)) => encoding,
            None => EncodingParts {
                packed_id: 0,
                schema: None,
            },
        };
        self.parts.value = Some((encoding, payload));
        self
    }

    /// What the query states of its links: its set, read by its rule where the build reads one. A
    /// build whose rows keep no set reads [`Self::links`] alone, which no engine of it honours.
    #[cfg(feature = "link-sets")]
    pub const fn link_statement(&self) -> crate::link_restriction::EntityLinks {
        #[cfg(feature = "entity-link-rules")]
        {
            crate::link_restriction::EntityLinks::ruled(self.links, self.link_rule)
        }
        #[cfg(not(feature = "entity-link-rules"))]
        {
            crate::link_restriction::EntityLinks::of(self.links)
        }
    }

    /// Whether the query states a report of its sends, link by link: never in a build without
    /// `link-report`. What an engine that cannot say what became of a send link by link refuses
    /// by name.
    pub const fn states_link_report(&self) -> bool {
        #[cfg(feature = "link-report")]
        {
            self.link_report.is_some()
        }
        #[cfg(not(feature = "link-report"))]
        {
            false
        }
    }

    /// The Finals the peers' branch of the query owes: `remote_targets` when its destination
    /// admits a peer, none when it does not.
    pub fn remote_finals(&self, remote_targets: u32) -> u32 {
        if self.allowed_destination.allows_remote() {
            remote_targets
        } else {
            0
        }
    }
}

#[cfg(feature = "alloc")]
impl<'a> QueryParts<'a> {
    /// The query `meta` states, borrowed from it.
    pub fn of_metadata(meta: &'a crate::metadata::QueryMetadata) -> Self {
        Self {
            parameters: meta.parameters.as_deref().unwrap_or(&[]),
            anyke: false,
            consolidation: meta.consolidation,
            target: meta.target,
            timeout_ms: meta.timeout_ms,
            qos: meta.qos.unwrap_or(QosLevel::DEFAULT),
            value: meta
                .value
                .as_ref()
                .map(|(encoding, payload)| (EncodingParts::of(encoding), payload.as_slice())),
            source_info: meta.source_info.as_ref(),
            attachment: meta.attachment.as_deref().unwrap_or(&[]),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: meta.ts_stack.as_ref(),
        }
    }

    /// The parameters as they are sent, in one piece: those stated, followed by the flag when
    /// [`Self::anyke`] asks for it; none when that is nothing.
    fn sent_parameters(&self) -> Option<alloc::vec::Vec<u8>> {
        let suffix = if self.anyke {
            crate::selector_params::anyke_suffix(self.parameters)
        } else {
            &[]
        };
        let mut sent =
            alloc::vec::Vec::with_capacity(self.parameters.len().saturating_add(suffix.len()));
        sent.extend_from_slice(self.parameters);
        sent.extend_from_slice(suffix);
        (!sent.is_empty()).then_some(sent)
    }

    /// The same query as owned metadata: what the owned builder
    /// (`request_build::build_request_query_with_meta`) is handed.
    pub fn metadata(&self) -> crate::metadata::QueryMetadata {
        crate::metadata::QueryMetadata {
            target: self.target,
            consolidation: self.consolidation,
            attachment: (!self.attachment.is_empty()).then(|| self.attachment.to_vec()),
            parameters: self.sent_parameters(),
            source_info: self.source_info.cloned(),
            value: self.value.map(|(encoding, payload)| {
                (
                    crate::sample::EncodingHint {
                        packed_id: encoding.packed_id,
                        schema: encoding.schema.map(<[u8]>::to_vec),
                    },
                    payload.to_vec(),
                )
            }),
            timeout_ms: self.timeout_ms,
            qos: Some(self.qos),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.cloned(),
        }
    }
}

/// Whether the build composes each slot of the Query, as the owned builder's metadata path reads
/// them. Read as constants, so whatever reads what a Query carries is the same code in every build
/// and leaves out what the build does not compose.
pub(crate) const PARAMETERS_RIDE: bool = cfg!(feature = "query-selector-parameters");
pub(crate) const VALUE_RIDES: bool = cfg!(feature = "query-value");
pub(crate) const SOURCE_INFO_RIDES: bool = cfg!(feature = "query-source-info");
pub(crate) const ATTACHMENT_RIDES: bool = cfg!(feature = "query-attachment");

/// The most bytes the codec writes of an encoding's schema.
const SCHEMA_MAX_LEN: usize = 255;

/// What the Query body carries of a query ([`QueryParts::carried`]): each slot the build composes
/// and the query states, read as the wire carries it. The one reading of it, for the bytes a link's
/// get is written as (`lent_request::RequestWriter`) and for what the session's own queryables
/// are shown of the session's own get, so the two cannot be told two queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CarriedQuery<'a> {
    /// The parameters: the bytes stated and the flag written after them ([`QueryParts::anyke`]);
    /// none when both are empty.
    pub parameters: Option<(&'a [u8], &'static [u8])>,
    /// The value: its encoding, whose id word is the one the wire writes (the id, and in the low
    /// bit whether a schema follows), and its payload. A payload of no bytes under the zero
    /// encoding is none, as zenoh-pico's `.body` predicate reads it.
    pub value: Option<(EncodingParts<'a>, &'a [u8])>,
    /// The source the query names.
    pub source_info: Option<&'a SourceInfo>,
    /// The attachment; none when it is empty.
    pub attachment: Option<&'a [u8]>,
}

impl<'a> QueryParts<'a> {
    /// What the Query body carries of this query. `LengthOutOfRange` for what the wire cannot
    /// carry, as the owned builder refuses it: parameters, a value or an attachment past the
    /// `u32` length upstream reads each with, a schema past the codec's 255 bytes, and a source
    /// info whose id is not 1 to 16 bytes, the lengths the wire's nibble writes.
    pub fn carried(&self) -> Result<CarriedQuery<'a>, CodecError> {
        let carried = self.slots();
        let past_u32 = |len: usize| u32::try_from(len).is_err();
        let refused = carried.parameters.is_some_and(|(stated, flag)| {
            stated.len().checked_add(flag.len()).is_none_or(past_u32)
        }) || carried.value.is_some_and(|(encoding, payload)| {
            past_u32(payload.len())
                || encoding
                    .schema
                    .is_some_and(|schema| schema.len() > SCHEMA_MAX_LEN)
        }) || carried
            .attachment
            .is_some_and(|attachment| past_u32(attachment.len()))
            || carried
                .source_info
                .is_some_and(|info| !(1..=16).contains(&info.zid_prefix().len()));
        if refused {
            return Err(CodecError::LengthOutOfRange);
        }
        Ok(carried)
    }

    /// The slots [`Self::carried`] reads, with no bound applied.
    pub(crate) fn slots(&self) -> CarriedQuery<'a> {
        let flag = if self.anyke {
            crate::selector_params::anyke_suffix(self.parameters)
        } else {
            &[]
        };
        CarriedQuery {
            parameters: Some((self.parameters, flag)).filter(|(stated, flag)| {
                PARAMETERS_RIDE && !(stated.is_empty() && flag.is_empty())
            }),
            value: self
                .value
                .filter(|(encoding, payload)| {
                    VALUE_RIDES
                        && (!payload.is_empty()
                            || encoding.packed_id > 1
                            || encoding.schema.is_some())
                })
                .map(|(encoding, payload)| {
                    let schema_follows = u32::from(encoding.schema.is_some());
                    let word = (encoding.packed_id & !1) | schema_follows;
                    (
                        EncodingParts {
                            packed_id: word,
                            schema: encoding.schema,
                        },
                        payload,
                    )
                }),
            source_info: self.source_info.filter(|_| SOURCE_INFO_RIDES),
            attachment: Some(self.attachment)
                .filter(|attachment| ATTACHMENT_RIDES && !attachment.is_empty()),
        }
    }
}

/// A `get` as it goes out on one link: the request id its answers name, the key as that link
/// names it, and what it asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetParts<'a> {
    /// The request id the peer echoes in its replies and its final.
    pub rid: crate::wire_id::RequestId,
    /// The key the query asks about, as the wire names it.
    pub key: WireKey<'a>,
    /// What the query asks.
    pub query: QueryParts<'a>,
}

#[cfg(all(feature = "alloc", feature = "request-query"))]
impl GetParts<'_> {
    /// The owned `Request` of this description: what a session sends where it does not write the
    /// query from its parts (a key it rewrites, a timestamp stack). Refused as the owned builder
    /// refuses, and parameters past
    /// [`crate::request_build::REQUEST_QUERY_PARAMETERS_MAX_LEN`] are `LengthOutOfRange` here
    /// where the builder would stop.
    pub fn owned_request(
        &self,
        form: crate::policy::QueryForm,
    ) -> Result<crate::wire::RequestOwned, sce_forge_runtime::codec::CodecError> {
        let suffix = if self.query.anyke {
            crate::selector_params::anyke_suffix(self.query.parameters)
        } else {
            &[]
        };
        if self.query.parameters.len().saturating_add(suffix.len())
            > crate::request_build::REQUEST_QUERY_PARAMETERS_MAX_LEN
        {
            return Err(sce_forge_runtime::codec::CodecError::LengthOutOfRange);
        }
        crate::request_build::build_request_query_with_meta(
            self.rid,
            self.key,
            &self.query.metadata(),
            form,
        )
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::metadata::QueryMetadata;
    use crate::sample::EncodingHint;

    /// An owner's name is the place or the filter it was made of, whole: two names are equal only
    /// when both are, a place and a filter of the same number never, and a place's address keeps
    /// its top bit. A plain query is asked for no owner. Turned red by a name that folds the two
    /// kinds into one word or drops a bit, or a plain query that names an owner.
    #[test]
    fn an_owners_name_is_its_place_or_its_filter_whole() {
        assert_eq!(GetsOwner::of_filter(3), GetsOwner::of_filter(3));
        assert_ne!(GetsOwner::of_filter(3), GetsOwner::of_filter(4));
        assert_ne!(
            GetsOwner::of_place(3usize as *const u8),
            GetsOwner::of_filter(3),
            "a place and a filter of the same number"
        );
        let top = 1usize << (usize::BITS - 1);
        assert_ne!(
            GetsOwner::of_place((top | 0x10) as *const u8),
            GetsOwner::of_place(0x10usize as *const u8),
            "an address with its top bit"
        );
        let place = 7u32;
        assert_eq!(
            GetsOwner::of_place(&place),
            GetsOwner::of_place(core::ptr::from_ref(&place).cast::<u8>())
        );
        assert_eq!(QueryAsk::PLAIN.owner, None, "a plain query has no owner");
    }

    /// Metadata read into parts and back is the metadata it was, slot for slot, apart from an
    /// unstated QoS, which the parts state as the default the wire leaves out.
    #[test]
    fn metadata_reads_into_parts_and_back() {
        let meta = QueryMetadata {
            target: Some(QueryTarget::AllComplete),
            consolidation: Some(ConsolidationMode::Latest),
            attachment: Some(alloc::vec![1, 2, 3]),
            parameters: Some(b"_time=[..]".to_vec()),
            source_info: Some(SourceInfo::new(&[7; 4], 9, 11)),
            value: Some((
                EncodingHint {
                    packed_id: 0x0B,
                    schema: Some(b"json".to_vec()),
                },
                b"payload".to_vec(),
            )),
            timeout_ms: 1_500,
            qos: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let parts = QueryParts::of_metadata(&meta);
        assert_eq!(parts.qos, QosLevel::DEFAULT, "no QoS stated is the default");
        let back = parts.metadata();
        assert_eq!(back.target, meta.target);
        assert_eq!(back.consolidation, meta.consolidation);
        assert_eq!(back.attachment, meta.attachment);
        assert_eq!(back.parameters, meta.parameters);
        assert_eq!(back.source_info, meta.source_info);
        assert_eq!(back.value, meta.value);
        assert_eq!(back.timeout_ms, meta.timeout_ms);
        assert_eq!(back.qos, Some(QosLevel::DEFAULT));
    }

    /// Empty parameters and an empty attachment are none on the way back: the wire has no empty
    /// one to carry.
    #[test]
    fn empty_slices_read_back_as_none() {
        let back = QueryParts::PLAIN.metadata();
        assert_eq!(back.parameters, None);
        assert_eq!(back.attachment, None);
        assert_eq!(back.value, None);
        assert_eq!(back.source_info, None);
    }

    /// What a Query carries of each slot, in a build that composes it: an empty slot and a value of
    /// no bytes under the zero encoding are none, the flag rides after the parameters (alone after
    /// none), and the encoding's id word says whether a schema follows whatever the low bit stated.
    /// Turned red by `slots` keeping an empty slot, by the `.body` predicate reading the id word
    /// whole, or by a word that does not follow the schema.
    #[test]
    fn carried_reads_each_slot_as_the_wire_carries_it() {
        let plain = QueryParts::PLAIN
            .carried()
            .expect("a plain query is carried");
        assert_eq!(plain.parameters, None);
        assert_eq!(plain.value, None);
        assert_eq!(plain.source_info, None);
        assert_eq!(plain.attachment, None);
        let flagged = QueryParts {
            anyke: true,
            ..QueryParts::PLAIN
        };
        let flag = crate::selector_params::anyke_suffix(&[]);
        assert_eq!(
            flagged.carried().expect("carried").parameters,
            PARAMETERS_RIDE.then_some((&[][..], flag))
        );
        let zero = EncodingParts {
            packed_id: 1,
            schema: None,
        };
        let empty_value = QueryParts {
            value: Some((zero, b"")),
            ..QueryParts::PLAIN
        };
        assert_eq!(empty_value.carried().expect("carried").value, None);
        let info = SourceInfo::new(&[7; 4], 9, 11);
        let full = QueryParts {
            parameters: b"a=1",
            value: Some((zero, b"v")),
            source_info: Some(&info),
            attachment: b"att",
            ..QueryParts::PLAIN
        };
        let carried = full.carried().expect("carried");
        assert_eq!(
            carried.parameters,
            PARAMETERS_RIDE.then_some((&b"a=1"[..], &[][..]))
        );
        let no_schema = EncodingParts {
            packed_id: 0,
            schema: None,
        };
        assert_eq!(
            carried.value,
            VALUE_RIDES.then_some((no_schema, &b"v"[..])),
            "the low bit stated with no schema is not written"
        );
        assert_eq!(carried.source_info, SOURCE_INFO_RIDES.then_some(&info));
        assert_eq!(carried.attachment, ATTACHMENT_RIDES.then_some(&b"att"[..]));
        let schema = QueryParts {
            value: Some((
                EncodingParts {
                    packed_id: 0x0A,
                    schema: Some(b"json"),
                },
                b"",
            )),
            ..QueryParts::PLAIN
        };
        let word = EncodingParts {
            packed_id: 0x0B,
            schema: Some(&b"json"[..]),
        };
        assert_eq!(
            schema.carried().expect("carried").value,
            VALUE_RIDES.then_some((word, &b""[..]))
        );
    }

    /// What the wire cannot carry is refused, in a build that composes the slot, and only there:
    /// a source info naming no id and a schema past 255 bytes; a schema of 255 bytes is carried.
    /// Turned red by a bound off by one, or by a refusal of a slot the build leaves out.
    #[test]
    fn carried_refuses_what_the_wire_cannot_carry() {
        let nobody = SourceInfo::default();
        let unnamed = QueryParts {
            source_info: Some(&nobody),
            ..QueryParts::PLAIN
        };
        assert_eq!(
            unnamed.carried().err(),
            SOURCE_INFO_RIDES.then_some(CodecError::LengthOutOfRange)
        );
        let schema = [b's'; SCHEMA_MAX_LEN + 1];
        let with_schema = |len: usize| QueryParts {
            value: Some((
                EncodingParts {
                    packed_id: 1,
                    schema: Some(&schema[..len]),
                },
                b"",
            )),
            ..QueryParts::PLAIN
        };
        assert_eq!(
            with_schema(SCHEMA_MAX_LEN + 1).carried().err(),
            VALUE_RIDES.then_some(CodecError::LengthOutOfRange)
        );
        assert!(with_schema(SCHEMA_MAX_LEN).carried().is_ok());
    }
}
