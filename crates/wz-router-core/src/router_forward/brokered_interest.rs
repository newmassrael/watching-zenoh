// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! §5.21 `routing-interest-pending-gc` on the region-hat forwarder: the interest a peer node
//! BROKERS for its client, to its gateways.
//!
//! zenoh's peer hat does not answer a client's interest from its own tables and close it: it
//! PROPAGATES the interest to the faces whose remote bound is south, the gateways, and holds
//! the client's `DeclareFinal` until the last of them has answered
//! (`zenoh/src/net/routing/hat/peer/interests.rs` @ `fn route_interest`). A gateway keeps its
//! other remotes' declarations to itself and tells a peer only what it is asked, so a peer that
//! answered a pico publisher's write-filter interest from its own tables alone would finalize an
//! empty filter, and the publisher would never send to a subscriber behind the gateway.
//!
//! The pieces, each the pin's:
//!
//! - WHERE: a `CurrentFuture` interest goes to every gateway, a `Current` one to at most one,
//!   so that a stateless answer is not duplicated
//!   (`zenoh/src/net/routing/hat/peer/interests.rs` @ `let dsts = if msg.mode == InterestMode::Current {`),
//!   and to every peer that has not ended its initial declarations. What such a peer holds may not
//!   be in this node's tables yet, so an answer read from them alone would end without it; a peer
//!   that has ended them is in the tables whole. A `CurrentFuture` interest leaves the peers out:
//!   what they declare after the answer reaches the client as declarations to come. A client may
//!   be told a token twice, by the tables and by the peer, as by the pin (`FIXME(regions)` there).
//! - THE TABLE: one pending entry for each propagated copy, kept in
//!   [`PendingCurrentInterests`](crate::interest_broker::PendingCurrentInterests), whose
//!   reference count is the pin's `Arc<CurrentInterest>` made explicit. The client's final is
//!   sent when the last copy has been answered, has died with its face, or has timed out.
//! - THE TIMEOUT: `routing.interests.timeout`, 10 s by default. zenoh-pico's CURRENT interest
//!   carries no timeout of its own (`vendor/zenoh-pico/src/net/liveliness.c` @
//!   `// Current interest in pico don't support timeout`), so without the
//!   sweep a foreign client waits for ever on a gateway that has gone silent.
//! - THE END: a client's `Interest(Final)`, or its departure, is passed on to every gateway
//!   still holding a `CurrentFuture` copy, under the id that gateway was given.
//!
//! - THE FINALIZED KEY (R2904): a gateway's `DeclareFinal` for a brokered CurrentFuture copy on a
//!   restricted keyexpr finalizes that resource for the planes the copy named, and a Put or a
//!   Query whose source lies south of this node, which is owed to every gateway
//!   ([`gateways_owed`](OnTables::gateways_owed)), leaves out a gateway that finalized exactly
//!   its key and declared nothing matching it (the pin's `subscriber_interest_finalized` and
//!   `queryable_interest_finalized`, `zenoh/src/net/routing/hat/peer/pubsub.rs` @
//!   `.is_some_and(|ctx| ctx.subscriber_interest_finalized);`).
//!
//! It acts for a node whose north hat is the peer hat or the client hat, for a client face and,
//! on a client node, for a face of a south peer region: the client hat sends every interest of
//! its south to its one north face (`zenoh/src/net/routing/hat/client/interests.rs` @
//! `fn route_interest`), and the face it is attached to is that node's one gateway. The pin's
//! router hat propagates by its own rules, which wz's router hats carry separately.

use super::answer_once::answers_once;
use super::*;
use crate::interest_broker::{CurrentInterest, PendingCurrentInterests};
use crate::router_engine::RouterEngine;
use crate::router_locks::{LockCell, RouterLocks};
#[cfg(feature = "routing-token-tables")]
use wz_session_core::interest_build::InterestAsk;
use wz_session_core::interest_build::{
    build_interest_final_propagated, build_interest_propagated, build_interest_propagated_as,
    InterestKinds,
};

/// The default interest deadline, zenoh's `routing.interests.timeout`.
const DEFAULT_INTEREST_TIMEOUT: Duration = Duration::from_millis(10_000);

/// R2903 — one brokered CurrentFuture copy a gateway holds as live: where it went and under
/// which id, which is what the client's Final is passed on under.
#[derive(Clone, Debug)]
pub(super) struct BrokeredCopy {
    upstream: FaceId,
    up_id: u64,
    /// R2904 — what the copy asked about: the resource of a restricted interest and the planes it
    /// named are what its `DeclareFinal` finalizes on the gateway.
    ask: FaceAsk,
    /// Whether the gateway's `DeclareFinal` for this copy set the flags it names: the pin's
    /// `InterestState::finalized`, which `unset_finalized` reads before it clears them.
    finalized: bool,
}

/// R2904 — the exact resources whose brokered interest one gateway has FINALIZED, by plane: the
/// pin's per-resource, per-face `subscriber_interest_finalized` / `queryable_interest_finalized`.
#[derive(Default)]
struct FinalizedResources {
    subscribers: HashSet<String>,
    queryables: HashSet<String>,
}

/// What the broker keeps: the pending table, its deadline, the live CurrentFuture copies and
/// what each gateway has finalized. State of the node and not of any one region, so it is the
/// forwarder's and not the tables'.
pub(super) struct InterestBroker<L: RouterLocks> {
    pending: L::Lock<PendingCurrentInterests>,
    timeout: LockCell<L, Duration>,
    future: L::Lock<HashMap<(FaceId, u64), Vec<BrokeredCopy>>>,
    /// The future interests of the faces this node brokers for that no store of the tables keeps,
    /// by face and the id the face gave them: one that names no key, and one for tokens in a build
    /// without their tables. What a face is told with nothing asked is on the face's row alone
    /// ([`FaceTable::told_unasked`]).
    beside_the_stores: L::Lock<HashMap<(FaceId, u64), FaceAsk>>,
    /// Lives as long as the gateway's face, as the pin's face context does.
    finalized: L::Lock<HashMap<FaceId, FinalizedResources>>,
}

impl<L: RouterLocks> InterestBroker<L> {
    /// The broker of a router whose table keys are `keys`: a client's interest id is its own.
    pub(super) fn new(keys: RemoteKeyHasher) -> Self {
        Self {
            pending: L::mutex(PendingCurrentInterests::new(keys)),
            timeout: LockCell::new(DEFAULT_INTEREST_TIMEOUT),
            future: L::mutex(HashMap::new()),
            beside_the_stores: L::mutex(HashMap::new()),
            finalized: L::mutex(HashMap::new()),
        }
    }
}

/// Whether a gateway could answer something of `ask`: nothing of one for key expressions alone.
fn asks_a_gateway(ask: &FaceAsk) -> bool {
    ask.kinds != InterestKinds::KEYEXPRS
}

/// R2903 — a gateway's relayed TOKEN answer, re-expressed for the CLIENT's link.
///
/// A keyexpr on the wire is only meaningful on the link it was sent on: an answer to an interest
/// that asked for KEYEXPRS names its resource by an id the gateway declared on THAT link
/// (`zenoh/src/net/routing/dispatcher/resource.rs` @ `pub fn decl_key(`, which declares one
/// whenever the face's interests asked for keyexprs), and the same id means nothing, or
/// something else, on the link to the client. So the token is resolved in the gateway face's
/// key spaces ([`Face::key_spaces`]) and rebuilt as a literal reply under the client's own interest id.
///
/// Subscriber and queryable answers never reach this: they are ingested rather than relayed.
///
/// The reply is written in `form`, the node's own. `None` is a token whose keyexpr cannot be resolved; it is dropped rather than forwarded with
/// a scope the client would resolve wrongly. A body with no keyexpr of its own is relayed as it
/// came, under the client's id.
fn relay_answer_for_client(
    form: wz_session_core::policy::DeclareQosExt,
    declare: &DeclareOwned,
    upstream: MappingSpaces<'_, wz_session_core::bounded::Heap>,
    client_interest_id: u64,
) -> Option<DeclareOwned> {
    let rebuilt = match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclToken(t) => {
            let keyexpr = resolve_wireexpr_in(&t.keyexpr.body, upstream)?;
            LentDeclaration::Token {
                id: t.id,
                mapping_id: 0,
                suffix: Some(&keyexpr),
            }
            .written_as(form)
            .in_interest(Some(client_interest_id))
            .read_back()
        }
        _ => {
            let mut relayed = declare.clone();
            relayed.interest_id = Some(client_interest_id).into();
            return Some(relayed);
        }
    };
    rebuilt.ok()
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// zenoh's `routing.interests.timeout`: how long an interest this node brokered waits for its
    /// gateway's `DeclareFinal` before the sweep abandons it and finalizes the client anyway.
    /// Takes effect for interests brokered after the call.
    pub fn set_interest_timeout(&self, timeout: Duration) {
        self.broker.timeout.set(timeout);
    }

    /// How many brokered copies are outstanding: the pending-table witness.
    pub fn pending_interests_len(&self) -> usize {
        L::with(&self.broker.pending, |pending| pending.len())
    }

    /// How many brokered copies the timeout sweep has abandoned: the GC witness.
    pub fn pending_interests_timed_out(&self) -> usize {
        L::with(&self.broker.pending, |pending| pending.timed_out())
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// R2903 — WHERE a client's interest is brokered: every gateway for a `CurrentFuture`
    /// interest, one for a `Current` one (`let dsts = if msg.mode == InterestMode::Current {`),
    /// never the face it came from. A `Current` one for tokens goes to the peers that owe the end
    /// of their initial declarations as well ([`Self::owes_initial_end`]); one that names another
    /// kind does not, since the pin answers none
    /// (`zenoh/src/net/routing/dispatcher/interests.rs` @
    /// `Current interests may only refer to tokens (illegal)`) and the client would wait it out.
    fn interest_upstreams(
        &self,
        inbound: FaceId,
        kinds: InterestKinds,
        future: bool,
    ) -> Vec<FaceId> {
        let mut upstreams = self.gateway_faces();
        upstreams.retain(|up| *up != inbound);
        if future {
            return upstreams;
        }
        upstreams.truncate(1);
        if kinds.contains(InterestKinds::TOKENS)
            && !kinds.contains(InterestKinds::SUBSCRIBERS)
            && !kinds.contains(InterestKinds::QUERYABLES)
        {
            upstreams.extend(
                self.tables
                    .faces
                    .of_tier(NORTH_REGION)
                    .filter(|(id, face)| *id != inbound && self.owes_initial_end(face))
                    .map(|(id, _)| id),
            );
        }
        upstreams
    }

    /// PROPAGATE a client's interest to `upstreams`, recording one pending entry per copy.
    /// Returns how many copies were sent; `0` means there was no gateway and the caller still
    /// owes the client its `DeclareFinal` inline (the pin's `Arc::into_inner` succeeding at
    /// once when the loop placed no copy).
    ///
    /// The propagated copy is a fresh `Interest` with an id THIS node minted, not the client's:
    /// two clients may legally choose the same id, and the gateway answers against the id it
    /// was given. The id rewrite back to the client's own is [`Self::relay_brokered_declare`]'s
    /// job. The client's options are forwarded as the pin forwards `options: msg.options`: its
    /// kind set, and its AGGREGATE bit (`aggregate`, as admitted: cleared where the pin's
    /// dispatcher clears it before routing), by which the client matches the answer it gets back.
    /// An unrestricted interest (`target == None`) is propagated unrestricted, because upstream's
    /// matcher admits the whole table for an absent resource
    /// (`zenoh/src/net/routing/hat/peer/token.rs` @ `res.is_none_or`).
    fn propagate_current_interest(
        &self,
        inbound: FaceId,
        asked: &AskedNow,
        upstreams: Vec<FaceId>,
    ) -> usize {
        let ask = &asked.ask;
        if !asks_a_gateway(ask) {
            return 0;
        }
        self.propagate_current_kinds(
            inbound,
            asked.interest_id,
            ask.kinds,
            ask.aggregate,
            asked.future,
            ask.target.as_deref(),
            upstreams,
        )
    }

    /// [`Self::propagate_current_interest`] for an interest named by its kinds rather than read
    /// off one a face sent: the node's own ([`Self::ask_routers_current_tokens`]).
    #[allow(clippy::too_many_arguments)]
    fn propagate_current_kinds(
        &self,
        inbound: FaceId,
        src_interest_id: u64,
        kinds: InterestKinds,
        aggregate: bool,
        current_future: bool,
        target: Option<&str>,
        upstreams: Vec<FaceId>,
    ) -> usize {
        if upstreams.is_empty() {
            return 0;
        }
        let deadline = self.tick_at(self.deadline_after(self.broker.timeout.get()));
        let mut sent = 0usize;
        for up in upstreams {
            let up_id = self.mint_interest_id();
            // CurrentFuture is propagated as CurrentFuture, Current as Current: the pin's
            // propagated mode only ever WIDENS Future to CurrentFuture, and every hat
            // propagation site stamps `ext_qos` in both modes, so the router-plane builder is
            // the one that does (`scripts/lib/router_interest_qos_gate.py`).
            let Ok(msg) = build_interest_propagated(
                up_id,
                kinds,
                aggregate,
                current_future,
                target.map(|t| (0, Some(t))),
            ) else {
                continue; // a keyexpr this node cannot re-encode is not brokered
            };
            // SEND FIRST, and record the pending entry only for a copy that actually left: a
            // copy that never reached the wire must not create a pending entry, or the client's
            // final would be withheld for a whole window on account of a gateway never asked.
            let mut carrier = Some(NetworkMessage::Interest(msg));
            if !self.send_to_face(up, true, || carrier.take().expect("built once")) {
                continue;
            }
            L::with(&self.broker.pending, |pending| {
                pending.insert(
                    up,
                    up_id,
                    CurrentInterest {
                        src_face: inbound,
                        src_interest_id,
                        current_future,
                    },
                    deadline,
                )
            });
            // A CurrentFuture copy stays live upstream after its current answer: remember it so
            // the client's Final can be passed on.
            if current_future {
                L::with(&self.broker.future, |future| {
                    future
                        .entry((inbound, src_interest_id))
                        .or_default()
                        .push(BrokeredCopy {
                            upstream: up,
                            up_id,
                            ask: FaceAsk {
                                kinds,
                                aggregate,
                                target: target.map(str::to_owned),
                            },
                            finalized: false,
                        })
                });
            }
            sent += 1;
        }
        sent
    }

    /// Ask the nodes an answer read from this node's tables alone could miss for the liveliness
    /// tokens alive on `target`, for the node's own face under `interest_id`: one gateway, and
    /// every peer that owes the end of its initial declarations ([`Self::interest_upstreams`]), as
    /// upstream's peer hat sends its session's `Current` interest (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `if msg.mode == InterestMode::Current {`): the answers are relayed to the face under that
    /// id, and the last end of them, or the deadline, ends it there
    /// ([`super::LocalFaceEvent::InterestFinal`]). A router tells a peer below it no token it was
    /// not asked for, so a node that only read its own tables would not see a token beyond its
    /// router. It asks for the key expressions too where the node's liveliness interests do
    /// (`liveliness-interest-keyexprs`). Answers how many nodes were asked.
    #[cfg(feature = "routing-token-tables")]
    pub(super) fn ask_upstreams_current_tokens(&self, interest_id: u64, target: &str) -> usize {
        if !self.tables.routes_interest_north() {
            return 0;
        }
        let upstreams = self.interest_upstreams(super::LOCAL_FACE, InterestKinds::TOKENS, false);
        let asked =
            InterestAsk::tokens(true, false).wire_kinds(self.policy.liveliness_interest_keyexprs());
        self.propagate_current_kinds(
            super::LOCAL_FACE,
            interest_id,
            asked,
            false,
            false,
            Some(target),
            upstreams,
        )
    }

    /// Hold the interest `id` the node's session asked `faces` for the tokens alive now before this
    /// router was made, as a copy sent to each under that id (`FaceRouter::take_over_interest`).
    pub(super) fn hold_asked(&self, id: u64, left: Duration, faces: &[FaceId]) {
        let deadline = self.tick_at(self.deadline_after(left));
        L::with(&self.broker.pending, |pending| {
            for &face in faces {
                let interest = CurrentInterest {
                    src_face: super::LOCAL_FACE,
                    src_interest_id: id,
                    current_future: false,
                };
                pending.insert(face, id, interest, deadline);
            }
        });
    }

    /// Whether the interests of `face` are brokered. A client's are. So are those of a face south
    /// of a node that is a client of its north: the node it is attached to tells it only what it
    /// asked for, and a south peer that asks the node has no other way to reach it. The node's own
    /// face is neither: what it asks is asked again on its own (`OwnInterest`).
    fn brokers_for(&self, face: FaceId) -> bool {
        self.is_client_face(face)
            || (self.tables.north_is_client() && self.asks_for_declarations(face))
    }

    /// Brokering as an answer reaches it (`answer_now`): the upstreams for a CURRENT interest from a
    /// client of a peer node, and the copies sent. `0` when this is not that case.
    pub(super) fn broker_current_interest(&self, inbound: FaceId, asked: &AskedNow) -> usize {
        if !self.tables.routes_interest_north() {
            return 0;
        }
        if !self.brokers_for(inbound) {
            return 0;
        }
        if asked.future {
            self.hold_beside_the_stores(inbound, asked.interest_id, &asked.ask);
        }
        let upstreams = self.interest_upstreams(inbound, asked.ask.kinds, asked.future);
        let sent = self.propagate_current_interest(inbound, asked, upstreams);
        if sent > 0 && answers_once(&self.policy) {
            L::with(&self.broker.pending, |pending| pending.note(inbound, asked));
        }
        sent
    }

    /// Whether the answer to `asked`, asked by `inbound` again, is one that waits for a gateway
    /// already and goes on, where the node answers once what is asked again under an id whose
    /// answer is not done. One of that id that answers otherwise is let go of, and `asked` is
    /// answered in its place.
    pub(super) fn answer_goes_on(&self, inbound: FaceId, asked: &AskedNow) -> bool {
        answers_once(&self.policy)
            && L::with(&self.broker.pending, |pending| {
                pending.goes_on(inbound, asked)
            })
    }

    /// `inbound` sent the interest `id` asking nothing now: an answer under that id that waits for
    /// a gateway is let go of, where the node answers an id once.
    pub(super) fn let_go_answer(&self, inbound: FaceId, id: u64) {
        if answers_once(&self.policy) {
            L::with(&self.broker.pending, |pending| pending.let_go(inbound, id));
        }
    }

    /// Brokering a FUTURE-only interest of the faces [`Self::broker_current_interest`] brokers
    /// for: the pin's peer hat routes it to every gateway in its own mode, `Future`, and keeps it
    /// there until the client's Final (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `mode: msg.mode,`); a `Future` copy has no current answer to wait for, so it is finalized
    /// at once (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `let is_finalized = msg.mode == InterestMode::Future;`) and holds no pending entry. Without
    /// it a client of a peer node under a router is told no declaration the router holds
    /// beyond what it asked for at the open: a router tells a south peer what it asked for and no
    /// more. Answers how many copies were sent.
    pub(super) fn broker_future_interest(
        &self,
        inbound: FaceId,
        src_interest_id: u64,
        ask: &FaceAsk,
    ) -> usize {
        if !self.tables.routes_interest_north() {
            return 0;
        }
        if !self.brokers_for(inbound) {
            return 0;
        }
        if !asks_a_gateway(ask) {
            return 0;
        }
        self.hold_beside_the_stores(inbound, src_interest_id, ask);
        let target = ask.target.as_deref();
        let mut sent = 0usize;
        for up in self.interest_upstreams(inbound, ask.kinds, true) {
            let up_id = self.mint_interest_id();
            let Ok(msg) = build_interest_propagated_as(
                up_id,
                ask.kinds,
                ask.aggregate,
                false,
                true,
                target.map(|t| (0, Some(t))),
            ) else {
                continue; // a keyexpr this node cannot re-encode is not brokered
            };
            let mut carrier = Some(NetworkMessage::Interest(msg));
            if !self.send_to_face(up, true, || carrier.take().expect("built once")) {
                continue;
            }
            L::with(&self.broker.future, |future| {
                future
                    .entry((inbound, src_interest_id))
                    .or_default()
                    .push(BrokeredCopy {
                        upstream: up,
                        up_id,
                        ask: ask.clone(),
                        finalized: true,
                    })
            });
            sent += 1;
        }
        sent
    }

    /// R2903 — pass a client's end-of-interest on to every gateway still holding a brokered copy
    /// of it: the client sent `Interest(Final)` for `client_id`, or (`client_id == None`) the
    /// client left and every interest of its goes. The pin's `route_interest_final` sends the
    /// Final under the id the gateway was given (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `mode: InterestMode::Final,`), which is the minted one, not the client's.
    pub(super) fn finalize_brokered_future(&self, client: FaceId, client_id: Option<u64>) {
        L::with(&self.broker.beside_the_stores, |held| {
            held.retain(|(face, id), _| *face != client || client_id.is_some_and(|c| c != *id))
        });
        let copies: Vec<BrokeredCopy> = L::with(&self.broker.future, |table| {
            let keys: Vec<(FaceId, u64)> = table
                .keys()
                .filter(|(face, id)| *face == client && client_id.is_none_or(|c| c == *id))
                .copied()
                .collect();
            keys.into_iter()
                .filter_map(|k| table.remove(&k))
                .flatten()
                .collect()
        });
        for copy in copies {
            self.send_one_to_face(
                copy.upstream,
                NetworkMessage::Interest(build_interest_final_propagated(copy.up_id)),
            );
            self.unset_brokered_finalized(&copy);
        }
    }

    /// Hold a future interest of `face` if no store of the tables does, in place of what the face
    /// asked for under the same id before.
    fn hold_beside_the_stores(&self, face: FaceId, id: u64, ask: &FaceAsk) {
        if !asks_a_gateway(ask) {
            return;
        }
        let told_all = |face: Face<'_, F, L>| face.facts.told_unasked.is_some();
        let stored = self.tables.faces.get(&face).is_some_and(told_all)
            || (ask.target.is_some()
                && (cfg!(feature = "routing-token-tables")
                    || !ask.kinds.contains(InterestKinds::TOKENS)));
        L::with(&self.broker.beside_the_stores, |held| {
            if stored {
                held.remove(&(face, id));
            } else {
                held.insert((face, id), ask.clone());
            }
        });
    }

    /// The future interests of the faces this node brokers for, each once and whole, by face and
    /// id: what the stores of the planes hold under one id for one key is one interest. They are
    /// what the node re-sends to a gateway that comes up after they were made, the pin's
    /// `RemoteInterest`s of the south hat, which `repropagate_interests` reads on a new north face
    /// (`zenoh/src/net/routing/hat/client/interests.rs` @ `fn repropagate_interests`).
    fn brokered_future_interests(&self) -> Vec<((FaceId, u64), FaceAsk)> {
        let mut held: Vec<((FaceId, u64), FaceAsk)> =
            L::with(&self.broker.beside_the_stores, |held| {
                held.iter()
                    .map(|(key, interest)| (*key, interest.clone()))
                    .collect()
            });
        let told_all = self.tables.faces.told_unasked(self.answers_interests());
        held.extend(
            told_all
                .filter(|(face, _)| self.brokers_for(*face))
                .map(|(face, _)| ((face, INITIAL_INTEREST_ID), told_unasked::everything())),
        );
        held.sort_unstable_by_key(|(key, _)| *key);
        let beside = held.len();
        let tables = &self.tables;
        let subscribers = tables.future_subs.asked(&tables.keys);
        let queryables = tables.future_qabls.asked(&tables.keys);
        let asked = subscribers
            .map(|asked| (InterestKinds::SUBSCRIBERS, asked))
            .chain(queryables.map(|asked| (InterestKinds::QUERYABLES, asked)));
        #[cfg(feature = "routing-token-tables")]
        let asked = asked.chain(
            tables
                .future_tokens
                .asked(&tables.keys)
                .map(|asked| (InterestKinds::TOKENS, asked)),
        );
        for (plane, (face, id, target, asked)) in asked {
            let key = (face, id);
            let told_beside = held[..beside].binary_search_by_key(&key, |(key, _)| *key);
            if self.brokers_for(face) && told_beside.is_err() {
                let kinds = match asked.keyexprs {
                    true => InterestKinds::KEYEXPRS | plane,
                    false => plane,
                };
                held.push((
                    key,
                    FaceAsk {
                        kinds,
                        aggregate: asked.aggregate,
                        target: Some(target.to_owned()),
                    },
                ));
            }
        }
        held.sort_unstable_by(|(a, one), (b, other)| (a, &one.target).cmp(&(b, &other.target)));
        held.dedup_by(|(again, plane), (key, interest)| {
            let same = again == key && plane.target == interest.target;
            if same {
                interest.kinds = interest.kinds | plane.kinds;
                interest.aggregate |= plane.aggregate;
            }
            same
        });
        held
    }

    /// A gateway has come up: send it the future interests the faces south of this node already
    /// hold, as the pin's hat does on a new north face
    /// (`zenoh/src/net/routing/hat/client/interests.rs` @ `fn repropagate_interests`, and the
    /// peer hat's). Each goes as `CurrentFuture` under a fresh id and with no pending entry: the
    /// face that made the interest was answered when it asked, and what the gateway holds reaches
    /// it as declarations, which the ordinary ingest pushes to the faces whose interest matches.
    pub(super) fn repropagate_brokered_interests(&self, gateway: FaceId) {
        for ((face, id), interest) in self.brokered_future_interests() {
            if face == gateway {
                continue;
            }
            let up_id = self.mint_interest_id();
            let Ok(msg) = build_interest_propagated(
                up_id,
                interest.kinds,
                interest.aggregate,
                true,
                interest.target.as_deref().map(|t| (0, Some(t))),
            ) else {
                continue;
            };
            let mut carrier = Some(NetworkMessage::Interest(msg));
            if !self.send_to_face(gateway, true, || carrier.take().expect("built once")) {
                continue;
            }
            L::with(&self.broker.future, |future| {
                future.entry((face, id)).or_default().push(BrokeredCopy {
                    upstream: gateway,
                    up_id,
                    ask: interest,
                    finalized: false,
                })
            });
        }
    }

    /// The interest goes away, so the flags its `DeclareFinal` set go with it: the gateway stops
    /// sending declarations for the resource, and a flag that kept claiming they were complete
    /// would withhold data that should reach it. zenoh 1.10.2's `InterestState::unset_finalized`
    /// (`zenoh/src/net/routing/dispatcher/face.rs` @ `ctx.subscriber_interest_finalized = false;`)
    /// does it when the interest is undeclared, and only for an interest that was finalized.
    fn unset_brokered_finalized(&self, copy: &BrokeredCopy) {
        let (true, Some(target)) = (copy.finalized, copy.ask.target.as_ref()) else {
            return;
        };
        L::with(&self.broker.finalized, |finalized| {
            let Some(entry) = finalized.get_mut(&copy.upstream) else {
                return;
            };
            if copy.ask.kinds.contains(InterestKinds::SUBSCRIBERS) {
                entry.subscribers.remove(target);
            }
            if copy.ask.kinds.contains(InterestKinds::QUERYABLES) {
                entry.queryables.remove(target);
            }
        });
    }

    /// Whether `declare`, a token on the gateway face `upstream` answering an interest this node
    /// brokered for a client, answers one the client asked `CurrentFuture`: the node then holds the
    /// token as well as relaying it, as the pin's dispatcher registers a relayed token for a
    /// future interest and not for a current one (`zenoh/src/net/routing/dispatcher/token.rs` @
    /// `if interest.mode.is_future() {`), so that the gateway's later withdrawal of it, which
    /// names it by the id it was answered under, is one the node can resolve and pass on. A face
    /// south of the node that asks for declarations is not counted here: its answers are ingested
    /// whole ([`Self::relay_brokered_declare`]).
    #[cfg(feature = "routing-token-tables")]
    pub(super) fn holds_brokered_token_answer(
        &self,
        upstream: FaceId,
        declare: &DeclareOwned,
    ) -> bool {
        let (DeclareOwnedVariant::CodecZenohDeclToken(_), Some(up_id)) =
            (&declare.body, declare.interest_id.as_option().copied())
        else {
            return false;
        };
        let interest = L::with(&self.broker.pending, |pending| {
            pending.lookup(upstream, up_id).cloned()
        });
        interest.is_some_and(|interest| {
            interest.current_future && !self.asks_for_declarations(interest.src_face)
        })
    }

    /// An inbound `Declare` on a gateway face carrying an interest id THIS node minted: relay it
    /// DOWN to the client that is waiting, rewriting the id to the client's own
    /// (`zenoh/src/net/routing/hat/peer/token.rs` @ `interest_id`). `true` when the declare was
    /// consumed, so the caller does not ALSO run it through the ordinary ingest: a solicited reply
    /// is addressed to one client, not a topology change to re-flood.
    fn relay_brokered_declare(&self, upstream: FaceId, declare: &DeclareOwned) -> bool {
        let Some(up_id) = declare.interest_id.as_option().copied() else {
            return false;
        };
        let Some(interest) = L::with(&self.broker.pending, |pending| {
            pending.lookup(upstream, up_id).cloned()
        }) else {
            return false;
        };
        // Rebuilt for the client's link, not cloned (see `relay_answer_for_client`). Consumed
        // either way, since an answer addressed to a client is never a topology change.
        let relayed = self.tables.faces.get(&upstream).and_then(|state| {
            relay_answer_for_client(
                self.declare_form(),
                declare,
                state.key_spaces().in_declarations(),
                interest.src_interest_id,
            )
        });
        if let Some(relayed) = relayed {
            self.send_one_to_face(
                interest.src_face,
                NetworkMessage::Declare(Box::new(relayed)),
            );
        }
        // A face of a south region the peer hat serves is told this token again when it is
        // withdrawn, and the node can only withdraw what it holds: the token is also registered
        // as the gateway's declaration, as a subscriber or a queryable answer is. The face holds
        // it once, since a token has one id on a face ([`OnTables::number_declaration`]),
        // whether it is sent as the answer or in the flood of the registration. One that asked for
        // the tokens of now alone is told no withdrawal, and the gateway sends the node none: a
        // token held for it would stand for ever (`zenoh/src/net/routing/dispatcher/token.rs` @
        // `if interest.mode.is_future() {`).
        !(interest.current_future && self.asks_for_declarations(interest.src_face))
    }

    /// The UNWIND: a gateway answered (or died, or timed out), so its pending entry is dropped
    /// and, when it was the last one for that client, the client is sent the single
    /// `DeclareFinal` it has been waiting for (`dispatcher/interests.rs`
    /// `finalize_pending_interest`).
    fn finish_brokered_interest(&self, interest: &CurrentInterest) {
        let close = LentDeclaration::FinalReply {
            interest_id: interest.src_interest_id,
        };
        if let Some(message) = keyless_declaration(self.declare_form(), &close) {
            self.send_one_to_face(interest.src_face, message);
        }
    }

    /// THE GC, driven from the tick: abandon every brokered interest past its deadline and
    /// finalize the clients that are now fully unwound. A cheap empty sweep when nothing is
    /// pending.
    pub(super) fn reap_timed_out_interests(&self) {
        let reaped = L::with(&self.broker.pending, |pending| {
            pending.expired(self.tick_at(self.now_us()))
        });
        for interest in &reaped {
            self.finish_brokered_interest(interest);
        }
    }

    /// The single INGRESS gate for a solicited answer on a gateway face. `true` means the broker
    /// consumed the `Declare` and the ordinary ingest must not also see it.
    ///
    /// Two shapes, in the order zenoh takes them:
    /// - a `DeclFinal` stamped with a propagated id: the gateway is DONE. The entry is retired,
    ///   and when it was this client's last gateway the client is sent its own final.
    /// - a `DeclToken` stamped with a propagated id: relayed down with the client's id.
    ///
    /// R2903 — a `DeclSubscriber` / `DeclQueryable` answer is NOT consumed. It falls through to
    /// the ordinary ingest, which registers it as the gateway's declaration and pushes it to
    /// every client whose stored future interest matches, in that client's own reply shape. That
    /// is the pin's shape: the answer lands in the node's tables, the client-facing side answers
    /// the client from them, and only the final is brokered.
    ///
    /// An id this node never minted falls through to `false`: an unsolicited declaration on a
    /// mesh face is an ordinary topology change, and a stale final for an entry the GC already
    /// abandoned must not disturb anything.
    pub(super) fn absorb_brokered_declare(&self, upstream: FaceId, declare: &DeclareOwned) -> bool {
        let Some(up_id) = declare.interest_id.as_option().copied() else {
            return false;
        };
        // The node asks no client of its own: one was asked by the node's session, before the
        // router was made (`Self::hold_asked`), or answers nothing of this node's.
        if self.is_client_face(upstream)
            && L::with(&self.broker.pending, |pending| {
                pending.lookup(upstream, up_id).is_none()
            })
        {
            return false;
        }
        if matches!(declare.body, DeclareOwnedVariant::CodecZenohDeclFinal(_)) {
            if L::with(&self.broker.pending, |pending| {
                pending.lookup(upstream, up_id).is_none()
            }) {
                // A copy re-sent to a gateway that came up later holds no pending entry, no face
                // waits for its final; the final still finalizes the resource on that gateway.
                let resent = L::with(&self.broker.future, |future| {
                    future
                        .values()
                        .flatten()
                        .any(|c| c.upstream == upstream && c.up_id == up_id)
                });
                if resent {
                    self.mark_brokered_finalized(upstream, up_id);
                }
                return resent;
            }
            self.mark_brokered_finalized(upstream, up_id);
            let finished = L::with(&self.broker.pending, |pending| {
                pending.resolve(upstream, up_id)
            });
            if let Some(interest) = finished {
                self.finish_brokered_interest(&interest);
            }
            return true;
        }
        if matches!(
            declare.body,
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_)
                | DeclareOwnedVariant::CodecZenohDeclQueryable(_)
        ) {
            return false;
        }
        self.relay_brokered_declare(upstream, declare)
    }

    /// The interest twin of the pending-query drain at a face's departure (zenoh's
    /// `finalize_pending_interests` on face close): a gateway that dies before answering
    /// finalizes every client whose LAST outstanding copy it held, so the client terminates now
    /// instead of waiting out the whole window for a node that is already gone; entries where the
    /// DEPARTED face is the client are dropped silently, there being nobody to send a final to.
    /// The FUTURE half: a departing client's live copies are finalized at their gateways (the pin
    /// undeclares a closed face's interests the same way), and a departing gateway simply stops
    /// holding any.
    pub(super) fn drain_brokered_interests(&self, departed: FaceId) {
        let orphaned = L::with(&self.broker.pending, |pending| pending.drain_face(departed));
        for interest in &orphaned {
            self.finish_brokered_interest(interest);
        }
        self.finalize_brokered_future(departed, None);
        L::with(&self.broker.future, |future| {
            future.retain(|_, copies| {
                copies.retain(|c| c.upstream != departed);
                !copies.is_empty()
            })
        });
        L::with(&self.broker.finalized, |finalized| {
            finalized.remove(&departed)
        });
    }

    /// R2904 — a gateway has sent the `DeclareFinal` for the brokered copy it knows as `up_id`:
    /// when that copy was a CurrentFuture interest on a restricted keyexpr, the gateway has now
    /// told this node everything it holds there, and the resource is FINALIZED on that face for
    /// each plane the copy asked about. The pin sets the same flags when a local interest is
    /// finalized (`zenoh/src/net/routing/dispatcher/face.rs` @ `ctx.subscriber_interest_finalized = true;`),
    /// on the interest's own resource and no other.
    fn mark_brokered_finalized(&self, upstream: FaceId, up_id: u64) {
        let copy = L::with(&self.broker.future, |future| {
            future
                .values_mut()
                .flatten()
                .find(|c| c.upstream == upstream && c.up_id == up_id)
                .map(|c| {
                    // Read by `unset_brokered_finalized` when the interest goes away.
                    c.finalized = c.ask.target.is_some();
                    c.ask.clone()
                })
        });
        let Some(FaceAsk {
            kinds,
            target: Some(target),
            ..
        }) = copy
        else {
            return;
        };
        L::with(&self.broker.finalized, |finalized| {
            let entry = finalized.entry(upstream).or_default();
            if kinds.contains(InterestKinds::SUBSCRIBERS) {
                entry.subscribers.insert(target.clone());
            }
            if kinds.contains(InterestKinds::QUERYABLES) {
                entry.queryables.insert(target);
            }
        });
    }

    /// R2904 — whether `face` is a gateway this node must NOT send `keyexpr` to, on the
    /// subscriber plane (`queryables == false`) or the queryable plane: the gateway has FINALIZED
    /// its interest on exactly that resource AND declared no entity matching it. The pin reads
    /// the flag of the data's own resource (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `.is_some_and(|ctx| ctx.subscriber_interest_finalized);`), so a key the interest merely
    /// matched, or a wildcard, is not withheld.
    ///
    /// The declaration half is part of the rule, and the pin's route inserts a face that
    /// declared a subscriber before it consults the flag
    /// (`route.insert(..)` then `route.try_insert(..)` in the same function).
    pub(super) fn gateway_withholds(&self, face: FaceId, keyexpr: &str, queryables: bool) -> bool {
        let finalized = L::with(&self.broker.finalized, |finalized| {
            finalized.get(&face).is_some_and(|f| {
                if queryables {
                    f.queryables.contains(keyexpr)
                } else {
                    f.subscribers.contains(keyexpr)
                }
            })
        });
        if !finalized {
            return false;
        }
        let Some(zid) = self
            .tables
            .faces
            .get(&face)
            .and_then(|s| s.runtime.peer_zid)
        else {
            return true;
        };
        let Some(hat) = self.mesh_hat(NORTH_REGION) else {
            return true;
        };
        let declared = if queryables {
            hat.qabls
                .on(&self.tables.keys)
                .interested(keyexpr)
                .contains(&zid)
        } else {
            hat.subs
                .on(&self.tables.keys)
                .interested(keyexpr)
                .contains(&zid)
        };
        !declared
    }
}
