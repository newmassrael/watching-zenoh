// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's query handed to the session's queryables one at a time, each call made with no lock of
//! the session held.
//!
//! A session whose read steps its one link itself hands each record out as it reads it. A query is
//! read off its Request under the session's lock into a [`PinnedQuery`] in the read's own frame
//! (`QueryPeer::pin_request_in_place`), nothing of it copied: its key is the frame's, the peer's
//! literal, or composed in a buffer of the read's frame where an alias and a suffix join, and every
//! other part lies in the frame, which the read holds throughout. A read that walks with the lock
//! let go of keeps the peer's tables unwritten for as long as it holds the query. The
//! queryables it reaches are found one at a time from the place after the last
//! (`SessionTables::next_queryable_reached`), each called with the lock let go of, so a callback
//! finds the session free and what the queryables before its own did. The match and the view are
//! those of the fan-out a dispatch makes under the lock (`fire_query`), so a queryable is shown the
//! same query whichever way it reaches it.
//!
//! A query the copying receive decoded is read off its owned Request the same way
//! (`QueryPeer::pin_request`), what the Request does not hold itself (a key composed past the
//! bounded buffer, a value read out of shared memory, the shared ranges of the frame) kept in a
//! `QueryRoom` of the read's frame.
//!
//! [`PinnedQuery`]: crate::query::pinned::PinnedQuery

use crate::keyexpr_match::KeyFacts;
use crate::query_mode::QueryTarget;
use crate::query_sink::QueryRef;
use crate::sample::{QosLevel, SourceInfo};
use crate::session_tables::PinPlace;
use crate::wire_id::RequestId;

use super::QueryableRef;
#[cfg(all(
    feature = "alloc",
    feature = "query-get",
    feature = "carries-local-queryable"
))]
use crate::query_parts::QueryAsk;

#[cfg(feature = "alloc")]
use super::{
    project_owned_query, request_past_bounds, DispatchOutcome, MappingSpaces, QueryPeer,
    RequestOwned, RequestOwnedVariant,
};
#[cfg(feature = "alloc")]
use crate::bounded::Storage;
#[cfg(feature = "alloc")]
use crate::reply_stage::{Arrival, RequestFinals};
#[cfg(feature = "alloc")]
use crate::wireexpr_resolve::{
    resolve_wireexpr_in, resolve_wireexpr_into, KeyexprBuf, KeyexprPastBound,
};

/// A peer's query read off its Request, or the session's own get read off what it asks
/// (`QueryAsk::own_query`), for a walk that hands it to each queryable it reaches, one at a time:
/// what each is shown of it, read where the Request's reader left it ([`AskedQuery`]), and the
/// place in the table after the last queryable the walk reached.
pub struct PinnedQuery<'q> {
    pub(super) rid: RequestId,
    pub(super) target: Option<QueryTarget>,
    pub(super) qos: QosLevel,
    /// The zid the link's key proved, as each queryable is shown it (decision D12).
    pub(super) requester: Option<[u8; 16]>,
    /// The key, where it lies: the frame, the peer's literal, or the walk's buffer.
    pub(super) keyexpr: &'q str,
    pub(super) facts: KeyFacts,
    /// What each queryable is shown of the query beside its key.
    pub(super) asked: &'q AskedQuery<'q>,
    /// The value as shareable bytes, which `asked` reads: out of shared memory, or the range
    /// of a frame the link lent.
    #[cfg(feature = "alloc")]
    pub(super) value: Option<&'q crate::link::RxBytes>,
    /// The attachment as shareable bytes, which `asked` reads.
    #[cfg(feature = "alloc")]
    pub(super) attachment_shared: Option<&'q crate::link::RxBytes>,
    /// The link of the face the query came over, which a queryable answers it through only when
    /// its links admit it ([`crate::link_restriction::RowLinks::admits`]).
    pub(super) face: crate::link_restriction::FaceLink,
    /// Whether the session itself asks the query, which a queryable hears by its origin and
    /// through no face.
    #[cfg(feature = "carries-local-queryable")]
    pub(super) own: bool,
    /// Where the walk of the queryables stands between its pins (`SessionTables::pin`).
    pub(super) place: PinPlace,
}

/// What a queryable is shown of a query beside its key, each field under the gate the owned
/// projection reads it under, and none of the shareable forms, which only a query pinned off an
/// owned Request or the session's own get has ([`PinnedQuery`]). Read off the entries the Query's
/// view keeps of its chain, each the last of its identity, the bytes stay in the frame: it borrows
/// the frame and nothing of the view, so it outlives it.
pub struct AskedQuery<'f> {
    pub(super) parameters: Option<&'f [u8]>,
    pub(super) attachment: Option<&'f [u8]>,
    pub(super) source_info: Option<SourceInfo>,
    /// The value's payload and its encoding's parts, where they lie: the frame, or the room of a
    /// value read out of shared memory. None in a build with no heap, which projects no query's
    /// value (its encoding is an owned hint).
    #[cfg(feature = "alloc")]
    pub(super) plain_value: Option<crate::encoding::ValueParts<'f>>,
    /// Whether the value is a list of slices, which the lent form does not represent.
    pub(super) sliced: bool,
    /// The stack the nodes recorded on the Request, decoded off the entry its reader kept into a
    /// value of its own, as the owned path decodes it.
    #[cfg(feature = "pubsub-ts-stack")]
    pub(super) ts_stack: Option<crate::ts_stack::TsStack>,
}

impl PinnedQuery<'_> {
    /// The query's request id.
    pub fn rid(&self) -> RequestId {
        self.rid
    }

    /// The query's QoS, which its replies and its Final carry.
    pub fn qos(&self) -> QosLevel {
        self.qos
    }

    /// Whether the session itself asks the query: never in a build whose own gets ask none of its
    /// queryables.
    #[inline(always)]
    fn is_own(&self) -> bool {
        #[cfg(feature = "carries-local-queryable")]
        {
            self.own
        }
        #[cfg(not(feature = "carries-local-queryable"))]
        {
            false
        }
    }

    /// Whether the query reaches `row`, by the rule of every fan-out of a query, through the face
    /// it came over or as the session's own.
    pub(crate) fn reaches(&self, row: QueryableRef<'_>) -> bool {
        let heard = crate::pubsub::HeardFrom::remote_through(!self.is_own(), self.face);
        row.reaches(self.keyexpr, self.facts, heard, self.target)
    }

    /// Where the walk of the queryables stands.
    pub(crate) fn place(&mut self) -> &mut PinPlace {
        &mut self.place
    }

    /// The query as each queryable it reaches is shown it: the record the fan-out of a dispatch
    /// builds (`fire_query`), a value or an attachment held as shareable bytes lent as such and
    /// an instrumented query's stack beside the rest.
    pub fn record(&self) -> QueryRef<'_> {
        let asked = self.asked;
        QueryRef {
            parameters: asked.parameters,
            #[cfg(feature = "alloc")]
            payload: asked.plain_value.map(|parts| parts.payload),
            #[cfg(feature = "alloc")]
            encoding: asked
                .plain_value
                .map(|parts| (parts.packed_id, parts.schema)),
            attachment: asked.attachment,
            source_info: asked.source_info.as_ref(),
            is_local: self.is_own(),
            requester: self.requester,
            #[cfg(feature = "alloc")]
            payload_shared: self.value,
            #[cfg(feature = "alloc")]
            attachment_shared: self.attachment_shared,
            #[cfg(all(feature = "alloc", feature = "pubsub-ts-stack"))]
            ts_stack: asked.ts_stack.as_ref(),
            ..QueryRef::new(self.rid, self.keyexpr, self.qos)
        }
    }
}

/// What a query read off an owned Request keeps in the read's frame that the Request does not
/// hold itself: the key where an alias and a suffix join (past the bounded buffer, as a string of
/// its own), the value read out of shared memory or lent as a range of the frame, and the
/// attachment as such a range. One room serves one query.
#[cfg(feature = "alloc")]
#[derive(Default)]
pub struct QueryRoom {
    composed: KeyexprBuf,
    long: Option<alloc::string::String>,
    value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)>,
    attachment: Option<crate::link::RxBytes>,
}

/// The owned record of the Request `record` lends where the lent form does not represent it
/// (`QueryPeer::pin_request_in_place` refused it with `OwedToProjection`), for a read that pins
/// it with [`QueryPeer::pin_request`]: the record the copying receive decodes for it. `None` for
/// a record that is no Request and one the codec refuses, and in a build that lends only, which
/// refuses no Request to the projection.
#[cfg(feature = "alloc")]
pub fn project_request(record: &crate::driver_loop::InPlaceRecord<'_, '_>) -> Option<RequestOwned> {
    #[cfg(not(feature = "rx-lent-only"))]
    {
        #[cfg(wz_asked_requests)]
        if let Some(ask) = record.asked() {
            return super::in_place::project_request(&ask.read_again()?.view);
        }
        super::in_place::project_request(record.request()?)
    }
    #[cfg(feature = "rx-lent-only")]
    {
        let _ = record;
        None
    }
}

#[cfg(feature = "alloc")]
impl QueryPeer {
    /// Read the query of `request`, which the copying receive decoded, for a walk that hands it to
    /// each queryable it reaches with no lock held ([`PinnedQuery`]), by the rules of its dispatch
    /// (`Self::dispatch_messages`): a value that arrived in shared memory read and acknowledged
    /// first, the key resolved through `peer_keyexpr_table` and borrowed where it lies, and what
    /// the Request does not hold kept in `room`, an empty one, what a queryable is shown of the query
    /// left in `asked`. The query so borrows the peer's
    /// space: a caller that walks with the session's lock let go of keeps the peer's tables
    /// unwritten while it holds the query. `None`, with what the Request owes staged in
    /// `pending_final_rids` as its dispatch stages it, for a record that is no Query (a
    /// publication's Final staged where its key resolves), a value
    /// that cannot be read (owed nothing), one the table has no room to owe a Final for, one
    /// whose key does not resolve and one past the bounds the face holds queries to. The query
    /// handed back owes its Final once the walk is over, which stages nothing here.
    pub fn pin_request<'q, PS: Storage, OS: Storage, F: RequestFinals>(
        &mut self,
        request: &'q RequestOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'q, PS, OS>>,
        room: &'q mut QueryRoom,
        asked: &'q mut Option<AskedQuery<'q>>,
        pending_final_rids: &mut F,
    ) -> Option<PinnedQuery<'q>> {
        let spaces: MappingSpaces<'q, PS, OS> = peer_keyexpr_table.into();
        let RequestOwnedVariant::CodecZenohQuery(query) = &request.body else {
            // A publication reaches no queryable: it owes its Final as its key reads, staged here.
            #[cfg(feature = "request-put-del")]
            if matches!(
                request.body,
                RequestOwnedVariant::CodecZenohMsgPut(_) | RequestOwnedVariant::CodecZenohMsgDel(_)
            ) {
                let qos = crate::declare_ext_qos::read_request_qos(request);
                let arrival = Arrival::answering(&mut *pending_final_rids, request.rid, qos)?;
                if super::owned_publication_outcome(request, spaces)
                    .owes_final(self.owes_unresolved_final(&spaces))
                {
                    arrival.owe_final(qos);
                } else {
                    arrival.close();
                }
            }
            return None;
        };
        let qos = crate::declare_ext_qos::read_request_qos(request);
        // Taken with the replies the query accepts, which its row keeps in the hold that takes it.
        let accept = crate::reply_acceptance::ReplyKeyExpr::from_parameter_bytes_in(
            self.reply_keys,
            super::query_parameters(query),
        );
        let arrival = Arrival::asked(&mut *pending_final_rids, request.rid, Some(accept), qos)?;
        // Read and acknowledged before the query is routed, and a value that cannot be read
        // drops the whole query with no Final, as its dispatch does.
        #[cfg(feature = "transport-shm")]
        let unswapped = match self.unswap_query_value(query, qos.priority().wire_byte() as usize) {
            Ok(value) => value,
            Err(()) => {
                arrival.close();
                return None;
            }
        };
        #[cfg(not(feature = "transport-shm"))]
        let unswapped = None;
        let QueryRoom {
            composed,
            long,
            value,
            attachment,
        } = room;
        let keyexpr = match resolve_wireexpr_into(&request.keyexpr.body, spaces, composed.into()) {
            Ok(keyexpr) => keyexpr,
            // Past the bounded buffer the key is still routed, composed as a string of its own.
            Err(KeyexprPastBound) => {
                *long = resolve_wireexpr_in(&request.keyexpr.body, spaces);
                long.as_deref()
            }
        };
        let Some(keyexpr) = keyexpr else {
            if DispatchOutcome::UNRESOLVED.owes_final(self.owes_unresolved_final(&spaces)) {
                arrival.owe_final(qos);
            } else {
                arrival.close();
            }
            return None;
        };
        #[cfg(feature = "pubsub-ts-stack")]
        let ts_stack = crate::ts_stack::read_ts_stack(
            crate::held_list::HeldList::entries(&request.extensions)
                .unwrap_or(&[])
                .iter(),
        );
        let projection = project_owned_query(
            query,
            unswapped,
            #[cfg(feature = "pubsub-ts-stack")]
            None,
        );
        let (max_parameters, max_attachment) = self.query_size_bounds();
        if request_past_bounds(
            projection.parameters,
            projection.attachment,
            max_parameters,
            max_attachment,
        ) {
            self.oversize_refused = self.oversize_refused.saturating_add(1);
            arrival.owe_final(qos);
            return None;
        }
        *value = projection.shared_value;
        *attachment = projection.attachment_shared;
        let value: &'q Option<_> = value;
        let attachment: &'q Option<_> = attachment;
        // The value's bytes and encoding as the fan-out reads them (`fire_query`): the shareable
        // value's where there is one, the plain one's where the Request holds it.
        #[cfg(feature = "query-value")]
        let plain_value = match value {
            Some((hint, bytes)) => Some(crate::encoding::ValueParts {
                packed_id: hint.packed_id,
                schema: hint.schema.as_deref(),
                payload: bytes.as_slice(),
            }),
            None => projection.plain_value,
        };
        #[cfg(not(feature = "query-value"))]
        let plain_value = {
            let _ = projection.plain_value;
            None
        };
        // The walk of the query owes its Final once it is over.
        arrival.hand_on();
        Some(PinnedQuery {
            rid: request.rid,
            target: crate::request_routing_context::read_request_target(request),
            qos,
            requester: self.requester(),
            keyexpr,
            facts: crate::keyexpr_match::KeyFacts::of(keyexpr),
            asked: asked.insert(AskedQuery {
                parameters: projection.parameters,
                attachment: projection.attachment,
                source_info: projection.source_info,
                plain_value,
                sliced: false,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack,
            }),
            value: value.as_ref().map(|(_, bytes)| bytes),
            attachment_shared: attachment.as_ref(),
            face: self.face,
            #[cfg(feature = "carries-local-queryable")]
            own: false,
            place: PinPlace::START,
        })
    }
}

#[cfg(all(
    feature = "alloc",
    feature = "query-get",
    feature = "carries-local-queryable"
))]
impl QueryAsk<'_> {
    /// The get `rid` of this query on `keyexpr`, as the walk of the session's own queryables hands
    /// it: what a Query of the same options carries (`QueryParts::carried`), read where the options
    /// and the key lie, with no body built and none read back. Refused as the wire refuses the
    /// Query, so a get no link could carry asks none of them. `shared` is the value as a buffer of
    /// shared memory a queryable may keep a share of; `joined` is the room of the parameters, which
    /// lie apart only where the `_anyke` flag follows stated ones, and `asked` that of what the
    /// queryables are shown.
    pub fn own_query<'q>(
        &'q self,
        rid: RequestId,
        keyexpr: &'q str,
        shared: Option<&'q crate::link::RxBytes>,
        joined: &'q mut alloc::vec::Vec<u8>,
        asked: &'q mut Option<AskedQuery<'q>>,
    ) -> Result<PinnedQuery<'q>, sce_forge_runtime::codec::CodecError> {
        let carried = self.parts.carried()?;
        Ok(PinnedQuery {
            rid,
            target: self.parts.target,
            qos: self.parts.qos,
            requester: None,
            keyexpr,
            facts: KeyFacts::of(keyexpr),
            asked: asked.insert(AskedQuery {
                parameters: carried.parameters.map(|(stated, flag)| {
                    if flag.is_empty() {
                        stated
                    } else if stated.is_empty() {
                        flag
                    } else {
                        joined.extend_from_slice(stated);
                        joined.extend_from_slice(flag);
                        joined.as_slice()
                    }
                }),
                attachment: carried.attachment,
                source_info: carried.source_info.cloned(),
                plain_value: carried
                    .value
                    .map(|(encoding, payload)| crate::encoding::ValueParts {
                        packed_id: encoding.packed_id,
                        schema: encoding.schema,
                        payload,
                    }),
                sliced: false,
                // The stack of the loopback leg: the node's own queryables are shown the query as
                // it left the asker, and not the stack it leaves on a link with.
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: self.own_ts_stack.cloned(),
            }),
            value: shared,
            attachment_shared: None,
            face: crate::link_restriction::FaceLink::UNNAMED,
            own: true,
            place: PinPlace::START,
        })
    }
}

/// R311y740 (N37) -- the own-space witness pair of the pinned query plane: a query pinned off its
/// owned Request reads an `M=0` alias in OUR space.
#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use crate::wire_id::ExprId;
    use alloc::string::String;
    use hashbrown::HashMap;

    /// A Request whose key is id 7 in the receiver's space (`M=0`), and the two spaces that
    /// collide on that id: `demo/ours` in ours, `demo/theirs` in the peer's.
    fn fixture() -> (RequestOwned, HashMap<u64, String>, HashMap<ExprId, String>) {
        use wz_codecs::lent::{
            Query, Request, RequestVariant, Wireexpr, WireexprNonlocal, WireexprVariant,
        };
        let request = Request {
            header: 0x1c,
            rid: 7,
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: 7,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .expect("an owned Request");
        let mut peer = HashMap::new();
        peer.insert(7, String::from("demo/theirs"));
        let mut own = HashMap::new();
        own.insert(7, String::from("demo/ours"));
        (request, peer, own)
    }

    /// The pin reads the `M=0` alias in our space, so the query is shown under `demo/ours`.
    /// Turned red by a pin that reads it in the peer's space, which shows `demo/theirs`.
    #[test]
    fn an_own_space_alias_pins_the_query_under_our_key() {
        let (request, peer, own) = fixture();
        let (mut room, mut asked) = (QueryRoom::default(), None);
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let query = QueryPeer::default()
            .pin_request(
                &request,
                MappingSpaces::with_own(&peer, &own),
                &mut room,
                &mut asked,
                &mut finals.of_link(1, 0),
            )
            .expect("an M=0 alias resolves in our space");
        assert_eq!(query.record().keyexpr, "demo/ours");
    }

    /// A queryable's callback numbered for a test of the queryables' pin, which no call outlives.
    struct Numbered(u32);

    impl crate::row_callback::RowCallback for Numbered {
        const CALLED: bool = false;
    }

    /// Tables of numbered queryables and no other kind with a callback.
    enum NumberedRows {}

    impl crate::session_tables::RowCallbacks for NumberedRows {
        type Subscriber = ();
        type Queryable = Numbered;
        type LivelinessSubscriber = ();
        type Matching = ();
        type Reply = ();
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Absent;
        type FilterPresence = crate::session_tables::Absent;
        type GetPresence = crate::session_tables::Absent;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<0, 0>;
        type Published<Row> = crate::session_tables::Unpublished;
    }

    /// A queryable's callback that keeps the id its tables numbered its row by.
    struct Told(crate::wire_id::EntityId);

    impl crate::row_callback::RowCallback for Told {
        const CALLED: bool = false;
        fn numbered(&mut self, id: crate::wire_id::EntityId) {
            self.0 = id;
        }
    }

    /// Tables of queryables told their ids and no other kind with a callback.
    enum ToldRows {}

    impl crate::session_tables::RowCallbacks for ToldRows {
        type Subscriber = ();
        type Queryable = Told;
        type LivelinessSubscriber = ();
        type Matching = ();
        type Reply = ();
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Absent;
        type FilterPresence = crate::session_tables::Absent;
        type GetPresence = crate::session_tables::Absent;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<0, 0>;
        type Published<Row> = crate::session_tables::Unpublished;
    }

    /// The callback of each queryable a query's pin takes holds the id its declaration returned,
    /// told before its row was written: the one id a call hands the program, as upstream's
    /// dispatch hands each queryable its own (`zenoh/src/api/session.rs` @ `query.eid = eid;`).
    /// The queryable reached is the second declared, so an id counted from zero or from the first
    /// is not it. Turned red by a row written with no word to its callback (`write_listener` in
    /// `session_tables`).
    #[test]
    fn a_pinned_queryables_callback_holds_the_id_its_declaration_returned() {
        use crate::bounded::{BoundedVec, Static};
        use crate::locality::Locality;
        use crate::session_tables::{KeyForm, PinReach};
        let (request, peer, _) = fixture();
        let mut own = HashMap::new();
        own.insert(7, String::from("q/a"));
        let mut tables = crate::built_tables::of_build::<ToldRows>();
        let mut declare = |key: &str| {
            tables
                .declare_queryable(key, Locality::Any, false, KeyForm::default(), Told(0))
                .expect("the tables have room for two queryables")
                .id
        };
        let passed = declare("q/b");
        let reached = declare("q/a");
        assert_ne!(passed, reached);
        let (mut room, mut asked) = (QueryRoom::default(), None);
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let mut query = QueryPeer::default()
            .pin_request(
                &request,
                MappingSpaces::with_own(&peer, &own),
                &mut room,
                &mut asked,
                &mut finals.of_link(1, 0),
            )
            .expect("an M=0 alias resolves in our space");
        let mut told = BoundedVec::<u32, 2, Static>::new_static();
        assert!(
            tables.pin(PinReach::Query(&mut query), &mut told, |callback| {
                callback.queries().map(|row| row.0)
            })
        );
        assert_eq!(
            told.iter().copied().collect::<alloc::vec::Vec<_>>(),
            [reached],
            "the reached queryable's callback holds its declared id"
        );
    }

    /// The pins of one query's walk take, in the table's order, every queryable the query reached
    /// where the first pin stopped: with room for two calls of the three rows on its key that pin
    /// takes the first two and leaves the walk at the third, which the next pin takes, passing a
    /// row declared since; a pin from the table's end takes nothing. The CONTROL is the row on
    /// another key, which no pin takes. Turned red by a pin that stops at the first row reached
    /// (the walk of one call at a time), by one that leaves the walk past the row it had no room
    /// for, by one that takes a row the query does not reach, or by a walk not fenced where its
    /// first pin stopped (`SessionTables::pin`). The last pin is made into rows written only as
    /// calls are put (`bounded::PinnedCalls`), the engine's room: it takes the same rows.
    #[test]
    fn a_walk_of_pins_takes_every_queryable_the_first_saw_and_none_declared_since() {
        use crate::bounded::{BoundedVec, Static};
        use crate::locality::Locality;
        use crate::session_tables::{KeyForm, PinReach};
        let (request, peer, _) = fixture();
        let mut own = HashMap::new();
        own.insert(7, String::from("q/a"));
        let mut tables = crate::built_tables::of_build::<NumberedRows>();
        for (n, key) in [(1, "q/a"), (2, "q/b"), (3, "q/a"), (4, "q/a")] {
            assert!(tables
                .declare_queryable(key, Locality::Any, false, KeyForm::default(), Numbered(n))
                .is_ok());
        }
        let (mut room, mut asked) = (QueryRoom::default(), None);
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let mut query = QueryPeer::default()
            .pin_request(
                &request,
                MappingSpaces::with_own(&peer, &own),
                &mut room,
                &mut asked,
                &mut finals.of_link(1, 0),
            )
            .expect("an M=0 alias resolves in our space");
        let mut first = BoundedVec::<u32, 2, Static>::new_static();
        assert!(
            !tables.pin(PinReach::Query(&mut query), &mut first, |callback| {
                callback.queries().map(|row| row.0)
            }),
            "room for two calls of three"
        );
        assert_eq!(
            first.iter().copied().collect::<alloc::vec::Vec<_>>(),
            [1, 3],
            "CONTROL: the row on another key is passed"
        );
        assert!(tables
            .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), Numbered(5))
            .is_ok());
        let mut rest = BoundedVec::<u32, 4, Static>::new_static();
        assert!(
            tables.pin(PinReach::Query(&mut query), &mut rest, |callback| {
                callback.queries().map(|row| row.0)
            })
        );
        assert_eq!(
            rest.iter().copied().collect::<alloc::vec::Vec<_>>(),
            [4],
            "the next pin takes the row the first had no room for and passes the one declared since"
        );
        let mut none = BoundedVec::<u32, 4, Static>::new_static();
        assert!(
            tables.pin(PinReach::Query(&mut query), &mut none, |callback| {
                callback.queries().map(|row| row.0)
            })
        );
        assert!(none.is_empty(), "a walk that ended stays ended");
        let mut asked_again = None;
        let mut again = QueryPeer::default()
            .pin_request(
                &request,
                MappingSpaces::with_own(&peer, &own),
                &mut room,
                &mut asked_again,
                &mut finals.of_link(1, 0),
            )
            .expect("the same Request pins again");
        let mut unwritten = crate::bounded::PinnedCalls::<u32, 2>::new();
        assert!(
            !tables.pin(PinReach::Query(&mut again), &mut unwritten, |callback| {
                callback.queries().map(|row| row.0)
            }),
            "room for two calls of four"
        );
        assert_eq!(
            (unwritten.take(), unwritten.take(), unwritten.take()),
            (Some(1), Some(3), None),
            "the first two rows on the key, in the table's order"
        );
    }

    /// A query's pin takes the queryables of the one table of entities and passes a subscriber's
    /// row on the key between them, though its pattern meets the key. The CONTROL is the
    /// subscriber's row standing in the table. Turned red by a pin that matches a row by its
    /// pattern alone (`KindFacts::record` unread in `SessionTables::pin`).
    #[test]
    fn a_querys_pin_passes_a_subscribers_row_on_its_key() {
        use crate::bounded::{BoundedVec, Static};
        use crate::locality::Locality;
        use crate::row_callback::ListenerKind;
        use crate::session_tables::{KeyForm, PinReach};
        let (request, peer, _) = fixture();
        let mut own = HashMap::new();
        own.insert(7, String::from("q/a"));
        let mut tables = crate::built_tables::of_build::<NumberedRows>();
        assert!(tables
            .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), Numbered(1))
            .is_ok());
        assert!(tables
            .declare_subscriber("q/a", Locality::Any, KeyForm::default(), ())
            .is_ok());
        assert!(tables
            .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), Numbered(3))
            .is_ok());
        assert_eq!(
            tables.entity_rows().count(),
            3,
            "CONTROL: the subscriber's row stands between the queryables"
        );
        let (mut room, mut asked) = (QueryRoom::default(), None);
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let mut query = QueryPeer::default()
            .pin_request(
                &request,
                MappingSpaces::with_own(&peer, &own),
                &mut room,
                &mut asked,
                &mut finals.of_link(1, 0),
            )
            .expect("an M=0 alias resolves in our space");
        let mut calls = BoundedVec::<ListenerKind, 4, Static>::new_static();
        assert!(
            tables.pin(PinReach::Query(&mut query), &mut calls, |callback| {
                Some(callback.kind())
            })
        );
        assert_eq!(
            calls.iter().copied().collect::<alloc::vec::Vec<_>>(),
            [ListenerKind::Queries, ListenerKind::Queries],
            "the two queryables alone"
        );
    }

    /// ANTI-VACUITY twin: with the peer's space alone the same Request pins no query, so the
    /// witness above reads the space the M bit named and not whichever space holds the id.
    #[test]
    fn without_an_own_space_the_same_alias_pins_no_query() {
        let (request, peer, _) = fixture();
        let (mut room, mut asked) = (QueryRoom::default(), None);
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let pinned = QueryPeer::default().pin_request(
            &request,
            MappingSpaces::peer_only(&peer),
            &mut room,
            &mut asked,
            &mut finals.of_link(1, 0),
        );
        assert!(pinned.is_none());
    }
}
