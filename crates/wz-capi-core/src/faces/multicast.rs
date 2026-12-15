// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Open-debt item 913 — the MULTICAST faces of a C session: a group the session
//! joined, held as one face beside its unicast ones.
//!
//! ## Why a face of its own kind, and not a `FaceEntry`
//!
//! A unicast face is one peer over its own link, and the registry keeps a
//! session per face because a peer's keyexpr aliases are an id space of its
//! own. A group is the other shape: ONE session reaches every member with one
//! send, and a query on it expects one final from each member it holds when it
//! is sent (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_transport_get_peers_count`). Its replay, its publish leg and its query
//! leg each differ from a unicast face's, and an entry of its own makes each
//! difference a place in the code rather than a branch inside the unicast one.
//!
//! ## What a group face carries, and what it does not send
//!
//! The session's subscribers and queryables: a member's put reaches the C
//! subscriber, and a member's query the C queryable, whose replies and final
//! leave on the group. A put or a get names its key by the literal, because
//! zenoh-pico declares no keyexpr on a multicast transport unless its
//! `Z_FEATURE_MULTICAST_DECLARATIONS` is on, which it is not by default
//! (`vendor/zenoh-pico/src/session/keyexpr.c` @
//! `#if Z_FEATURE_MULTICAST_DECLARATIONS == 0`).
//!
//! What the face tells the group of the session's declarations, and what it asks
//! the group, is the ABI's ([`GroupDeclarations`]): for zenoh each subscriber
//! declared while the group is up, which zenoh announces on every group it holds;
//! for zenoh-pico at its default each subscriber, queryable and liveliness token on
//! its literal key, as zenoh-pico sends its declarations over whatever transport its
//! session holds (`_z_send_declare`, `vendor/zenoh-pico/src/net/primitives.c`); and
//! for zenoh-pico with its multicast declarations what a unicast face is told and
//! asked, keyexprs and write filters included. A member's put and query reach the
//! face whether or not it heard any declaration, which is what a group carries
//! without them. The session's own gets are asked on the group for zenoh-pico alone:
//! zenoh routes no query onto a group ([`GroupDeclarations::asks_queries`]).
//!
//! ## Who drives it
//!
//! The drive role, on the thread that runs the session's callbacks: the loop
//! that hears the group hands each event to [`dispatch_mcast_event`], and a
//! second arm, [`sweep_mcast_face`], expires the gets that wait on the group.

use std::collections::BTreeMap;
use std::sync::Arc;

use tokio::sync::Notify;

use wz_runtime_tokio::multicast_glue::{
    McastGroupMembership, MulticastMember, MulticastTxProducer,
};
use wz_runtime_tokio::observer::ApplicationLayerObserver;
#[cfg(feature = "queryable")]
use wz_runtime_tokio::session::Queryable;
#[cfg(feature = "queryable")]
use wz_runtime_tokio::session::TokioQueryHolder;
#[cfg(feature = "liveliness")]
use wz_runtime_tokio::session::{GroupLivelinessSubscriber, LivelinessSubscriberOptions};
use wz_runtime_tokio::session::{
    LocalDeliveryDrain, SubscribeOptions, Subscriber, TokioMulticastSession,
};
use wz_runtime_tokio::session_glue::IterationEvent;
use wz_runtime_tokio::sync::PlainMutex as WzMutex;

#[cfg(feature = "liveliness")]
use super::LivelinessSink;
#[cfg(feature = "liveliness")]
use super::TokenId;
#[cfg(feature = "queryable")]
use super::{queryable_options, QblEntry, QblId};
use super::{
    FaceEventKind, FaceSnapshot, FilterId, FilterPlane, Inner, SharedSession, SubEntry, SubId,
    WireKey,
};
use crate::drive::GroupDeclarations;
use wz_runtime_tokio::session::{GroupDeclaration, GroupKey, InterestKinds, RetractionKey};
use wz_session_core::face::GroupMemberLink;
#[cfg(feature = "liveliness")]
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::wire_id::EntityId;

/// One member of a group as the transport both upstreams report it as: the session core's
/// snapshot of a member (`FaceSnapshot::of_group_member`), which the cooperative engine's
/// group reports too, over the one link from this node's locator on the group (`src`) to the
/// member, labelled as every engine labels one (`GroupMemberLink::of_group`): a UDP datagram link,
/// or a raweth one.
fn member_snapshot(
    member: &MulticastMember,
    src: &str,
    group: &str,
    endpoint: &str,
    is_shm: bool,
) -> FaceSnapshot {
    FaceSnapshot::of_group_member(
        member,
        GroupMemberLink::of_group(src, member, group, endpoint),
        is_shm,
    )
}

/// One joined group: its session and the wz entities each C declaration has on
/// it, keyed by the C id, as a unicast face keys its own.
pub(super) struct McastFaceEntry {
    pub(super) session: TokioMulticastSession,
    pub(super) subs: BTreeMap<SubId, Subscriber>,
    #[cfg(feature = "queryable")]
    pub(super) qbls: BTreeMap<QblId, Queryable>,
    /// The liveliness subscriptions, keyed by the C id they share with the ordinary ones. Each
    /// hears the tokens the group's members announce, and was asked of them by the interest it
    /// is keyed by when the group's declarations say so
    /// ([`GroupDeclarations::asks_for_liveliness`]).
    #[cfg(feature = "liveliness")]
    pub(super) live_subs: BTreeMap<SubId, GroupLivelinessSubscriber>,
    /// The group's re-arm signal, the twin of a unicast face's: a get that
    /// registers a pending query on the group wakes [`sweep_mcast_face`], so the
    /// sweep arms on the new deadline instead of the one it was parked on.
    pub(super) revised: Arc<Notify>,
    /// Who is on the group, as the face's loop keeps it.
    pub(super) membership: McastGroupMembership,
    /// The group's transmit seam, which a JOIN asked for on the session's word goes
    /// through.
    pub(super) producer: MulticastTxProducer,
    /// The endpoint the session joined the group by, as the session was given it.
    pub(super) endpoint: String,
    /// Whether the group's transports are reported as shared-memory ones.
    pub(super) is_shm: bool,
    /// What the session tells the group of the declarations made while it is up.
    pub(super) declarations: GroupDeclarations,
    /// The link slot a set of links names the group by (`GroupJoin::slot`).
    pub(super) slot: Option<LinkSlot>,
    /// The members announced as connected so far, each as it was announced, so a
    /// departure is announced as the arrival was even when the join that held it is gone.
    pub(super) announced: Vec<(MulticastMember, FaceSnapshot)>,
    /// The Interest each write filter asked the group by, keyed by the filter, so the filter's
    /// end ends it on the group ([`GroupDeclarations::asks_for_filters`]).
    pub(super) filters: BTreeMap<FilterId, u64>,
    /// `resource-snapshot` — what the group's face counts of the messages it delivers. The
    /// registry's reading adds it to the unicast faces' and retires it when the face leaves.
    #[cfg(feature = "resource-snapshot")]
    pub(super) messages: Arc<wz_session_core::interval_meter::BuildIntervalMeter>,
}

/// What a group face is made of when it comes up ([`SharedSession::mcast_face_up`]).
pub struct McastFaceParts<'a> {
    /// The group's session.
    pub session: &'a TokioMulticastSession,
    /// The group's re-arm signal, the one its [`sweep_mcast_face`] waits on.
    pub revised: &'a Arc<Notify>,
    /// Who is on the group.
    pub membership: &'a McastGroupMembership,
    /// The group's transmit seam.
    pub producer: &'a MulticastTxProducer,
    /// The endpoint the session joined the group by.
    pub endpoint: &'a str,
    /// Whether the calling ABI reports the group's transports as shared-memory ones
    /// (`GroupJoin::is_shm`).
    pub is_shm: bool,
    /// What the session tells the group of its declarations (`GroupJoin::declarations`).
    pub declarations: GroupDeclarations,
    /// The link slot a set of links names the group by (`GroupJoin::slot`).
    pub slot: Option<LinkSlot>,
    /// `resource-snapshot` — the meter of the transport messages the group delivers, which the
    /// face's task feeds and the registry reads for the node's snapshot and retires when the
    /// face leaves.
    #[cfg(feature = "resource-snapshot")]
    pub messages: &'a Arc<wz_session_core::interval_meter::BuildIntervalMeter>,
}

/// A group face as a sender takes it: the session and its re-arm signal, read
/// together so a get's leg and the wake it owes come from one step of the
/// registry.
#[derive(Clone)]
pub(super) struct McastLeg {
    pub(super) session: TokioMulticastSession,
    pub(super) revised: Arc<Notify>,
    /// What the session tells this group and asks it: whether a write filter asks it, so that
    /// what its members declare decides whether a put leaves
    /// ([`GroupDeclarations::asks_for_filters`]), whether a put names its key by a
    /// declaration the group holds ([`GroupDeclarations::declares_keyexprs`]), and whether a
    /// get is asked on it at all ([`GroupDeclarations::asks_queries`]).
    pub(super) declarations: GroupDeclarations,
    /// Whether the group's transports are shared-memory ones: a chunk of shared memory put on
    /// it goes as its descriptor, one send for every member.
    #[cfg(feature = "transport-shm")]
    pub(super) shm: bool,
    /// The link slot a set of links names the group by: a publish, a get or a declaration limited
    /// to some links reaches the group only when its set names it.
    pub(super) slot: Option<LinkSlot>,
}

impl Inner {
    /// Rebuild [`Inner::mcast_set`] from `mcast_faces`, with the lock held, as
    /// [`Inner::refresh_face_set`] does for the unicast faces. The groups a write filter asks
    /// are part of what its answer depends on, so their counters join the faces' and the
    /// rebuild moves the same generation.
    pub(super) fn refresh_mcast_set(&mut self) {
        self.mcast_set = Arc::new(
            self.mcast_faces
                .values()
                .map(|face| McastLeg {
                    session: face.session.clone(),
                    revised: face.revised.clone(),
                    declarations: face.declarations,
                    #[cfg(feature = "transport-shm")]
                    shm: face.is_shm,
                    slot: face.slot,
                })
                .collect(),
        );
        self.transports.set_groups(Arc::new(
            self.mcast_faces
                .values()
                .map(|face| face.membership.clone())
                .collect(),
        ));
        #[cfg(target_has_atomic = "64")]
        {
            self.mcast_epochs = Arc::new(
                self.mcast_faces
                    .values()
                    .filter(|face| face.declarations.asks_for_filters())
                    .map(|face| face.session.remote_declaration_epochs())
                    .collect(),
            );
        }
        self.face_set_generation = self.face_set_generation.wrapping_add(1);
    }
}

/// An entity as a group is told of it: its kind, its id, the key it is declared on and how
/// that key is named to the peers, the key its retraction names, and the traffic it takes.
struct Told<'a> {
    what: GroupDeclaration,
    id: EntityId,
    keyexpr: &'a str,
    wire: &'a WireKey,
    retraction: Option<&'a RetractionKey>,
    allowed_origin: wz_runtime_tokio::locality::Locality,
}

/// Tell the group `session` reaches of `entity` as `declarations` says, by the port's rules
/// (`GroupDeclarations::announced_id`, `names`), which the cooperative engine's groups follow too.
/// Best effort, as the group's put is: a key past the codec's bound is announced nowhere, and the
/// entity still serves the group.
fn announce_on(session: &TokioMulticastSession, declarations: GroupDeclarations, entity: &Told) {
    if let Some(announced) =
        declarations.announced_id(entity.what, entity.id, entity.allowed_origin)
    {
        // The token is held before it is announced, so that a member that asks right after it
        // hears the announcement finds it held. A group whose registry refuses to hold it is not
        // told of it, as a group that refuses a subscriber is not: the plane admitted the token,
        // and only this group goes without it.
        #[cfg(feature = "liveliness")]
        if entity.what == GroupDeclaration::Token {
            if let Err(refusal) = session.hold_token(announced, entity.keyexpr) {
                if std::env::var_os("WZ_CAPI_LOG").is_some() {
                    eprintln!(
                        "wz-capi: a group refused to hold the token on `{}`: {refusal}",
                        entity.keyexpr
                    );
                }
                return;
            }
        }
        let key = declarations.names(entity.keyexpr, entity.wire.names_in(entity.keyexpr));
        let _ = session.announce(entity.what, announced, key);
    }
}

/// The key the group is told `entity`'s retraction under: the key a link's retraction names
/// (`RetractionKey::names`, read against the entity's own key), or, for an entity a link is told
/// the retraction of by its id alone, the key it was announced on, as the group names a key
/// (`GroupDeclarations::names`). What a link and a group are told of one retraction is so one
/// key, which the cooperative engine's group reads off its row in the same way.
fn retraction_key<'a>(declarations: GroupDeclarations, entity: &Told<'a>) -> GroupKey<'a> {
    let told = match entity.retraction.map(|own| own.names(entity.keyexpr)) {
        Some((mapping_id, rest)) => (mapping_id, Some(rest)),
        None => entity.wire.names_in(entity.keyexpr),
    };
    declarations.names(entity.keyexpr, told)
}

/// Retract from the group the entity [`announce_on`] told it of. zenoh retracts nothing on a
/// group: its announcement is a subscriber the group keeps (`GroupDeclarations::retracts`).
fn retract_on(session: &TokioMulticastSession, declarations: GroupDeclarations, entity: &Told) {
    if !declarations.retracts() {
        return;
    }
    if let Some(announced) =
        declarations.announced_id(entity.what, entity.id, entity.allowed_origin)
    {
        #[cfg(feature = "liveliness")]
        if entity.what == GroupDeclaration::Token {
            session.release_token(announced);
        }
        let _ = session.retract(entity.what, announced, retraction_key(declarations, entity));
    }
}

impl SubEntry {
    /// The subscription as a group is told of it.
    fn told(&self) -> Told<'_> {
        Told {
            what: GroupDeclaration::Subscriber,
            id: self.id,
            keyexpr: &self.keyexpr,
            wire: &self.wire,
            retraction: self.retraction.as_ref(),
            allowed_origin: self.allowed_origin,
        }
    }
}

#[cfg(feature = "queryable")]
impl QblEntry {
    /// The queryable as a group is told of it.
    fn told(&self) -> Told<'_> {
        Told {
            what: GroupDeclaration::Queryable {
                complete: self.complete,
            },
            id: self.id,
            keyexpr: &self.keyexpr,
            wire: &self.wire,
            retraction: self.retraction.as_ref(),
            allowed_origin: self.allowed_origin,
        }
    }
}

/// Declare the C subscription `entry` on a group's session, and tell the group of it as
/// `declarations` says. `None` when the group's table refused it: the plane admitted it, and
/// the group's table is held to no tighter limit, so only a group that has spent its
/// declaration ids refuses. The subscription then hears nothing from that group, which is said
/// on stderr when `WZ_CAPI_LOG` is set, as an open's failure is, and the node's other links are
/// untouched.
fn subscribe_on(
    session: &TokioMulticastSession,
    entry: &SubEntry,
    declarations: GroupDeclarations,
) -> Option<Subscriber> {
    let subscriber = match session.declare_subscriber(
        entry.keyexpr.clone(),
        SubscribeOptions::default().with_allowed_origin(entry.allowed_origin),
        (entry.sink)(),
    ) {
        Ok(subscriber) => subscriber,
        Err(refusal) => {
            if std::env::var_os("WZ_CAPI_LOG").is_some() {
                std::eprintln!(
                    "[wz-capi] a group refused the subscription on `{}` the node admitted \
                     ({refusal}); it hears nothing from that group",
                    entry.keyexpr
                );
            }
            return None;
        }
    };
    announce_on(session, declarations, &entry.told());
    Some(subscriber)
}

/// Declare the C queryable `entry` on a group's session, and tell the group of it as
/// `declarations` says. Its handler is minted with the GROUP as the holder of an escaped query,
/// so a query that came over the group is answered on the group. `None` when the group's
/// registry refused it, as [`subscribe_on`] is: the group is told nothing of it and answers
/// nothing for it.
#[cfg(feature = "queryable")]
fn answer_on(
    session: &TokioMulticastSession,
    entry: &QblEntry,
    declarations: GroupDeclarations,
) -> Option<Queryable> {
    let queryable = match session.declare_queryable(
        entry.keyexpr.clone(),
        queryable_options(entry.complete, entry.allowed_origin),
        (entry.sink)(&TokioQueryHolder::Group(session.clone()), entry.id),
    ) {
        Ok(queryable) => queryable,
        Err(refusal) => {
            if std::env::var_os("WZ_CAPI_LOG").is_some() {
                std::eprintln!(
                    "[wz-capi] a group refused the queryable on `{}` the node admitted \
                     ({refusal}); it answers nothing from that group",
                    entry.keyexpr
                );
            }
            return None;
        }
    };
    announce_on(session, declarations, &entry.told());
    Some(queryable)
}

/// Declare a liveliness subscription on a group's session, under its C id, and ask the group
/// for its members' tokens as `declarations` says: the current ones when `history` is set, and
/// the ones declared later in any case, as zenoh-pico's `Interest` asks. `None` when the
/// group's table refused it, as [`subscribe_on`] is: the group is not asked.
#[cfg(feature = "liveliness")]
fn listen_on(
    session: &TokioMulticastSession,
    id: SubId,
    keyexpr: &str,
    history: bool,
    wire: &WireKey,
    sink: &LivelinessSink,
    declarations: GroupDeclarations,
) -> Option<GroupLivelinessSubscriber> {
    let subscriber = match session.declare_group_liveliness_subscriber(
        u64::from(id),
        keyexpr,
        LivelinessSubscriberOptions::default().with_history(history),
        sink(),
    ) {
        Ok(subscriber) => subscriber,
        Err(refusal) => {
            if std::env::var_os("WZ_CAPI_LOG").is_some() {
                std::eprintln!(
                    "[wz-capi] a group refused the liveliness subscription on `{keyexpr}` the \
                     node admitted ({refusal}); it hears no token from that group"
                );
            }
            return None;
        }
    };
    if declarations.asks_for_liveliness() {
        let _ = session.ask(
            u64::from(id),
            InterestKinds::TOKENS,
            history,
            /*future=*/ true,
            Some(declarations.names(keyexpr, wire.names_in(keyexpr))),
        );
    }
    Some(subscriber)
}

impl SharedSession {
    /// Ask `answers` of the session of every group this node joined, and count the groups it
    /// answers `true` for: the group legs of a session-wide call, such as the batch window's
    /// (`Self::batch_start_all`), as the faces are counted beside them.
    pub(super) fn groups_answering(
        &self,
        answers: impl Fn(&TokioMulticastSession) -> bool,
    ) -> usize {
        let groups = self.lock().mcast_set.clone();
        groups.iter().filter(|leg| answers(&leg.session)).count()
    }

    /// A session for a group this node joins, sending through `producer`, the
    /// group's transmit seam, and counting the members `membership` holds when a
    /// get is sent on it.
    ///
    /// Its drain is the drive task's, as a unicast face's is: what a member
    /// sends is delivered on the thread that runs the session's callbacks.
    pub fn new_mcast_face_session(
        &self,
        producer: MulticastTxProducer,
        membership: &McastGroupMembership,
        is_shm: bool,
    ) -> TokioMulticastSession {
        // A mirror of the plane's entities, as a unicast face's observer is: the limits are the
        // plane's to hold.
        let observer = Arc::new(WzMutex::new(ApplicationLayerObserver::new()));
        // The node's snapshot, the one its group's parameters carry to the drive loop.
        let session = TokioMulticastSession::new_multicast(
            observer,
            Arc::new(self.clock),
            *self.session_policy(),
            producer,
        )
        .with_local_delivery_drain(LocalDeliveryDrain::DriveTask);
        // A group that is a shared-memory one reads what its members send through the node's
        // own reader, as a face does, and reads a descriptor where it finds one.
        #[cfg(feature = "transport-shm")]
        if is_shm {
            if let Some(resolver) = super::shm_resolver_of(&self.shm_clients) {
                session.set_shm_resolver(resolver);
            }
            session.enable_shm();
        }
        #[cfg(not(feature = "transport-shm"))]
        let _ = is_shm;
        // A fresh session holds no membership, so the attach cannot be refused. Without the
        // query plane nothing counts the members.
        #[cfg(feature = "query")]
        let _ = session.attach_group_membership(membership);
        #[cfg(not(feature = "query"))]
        let _ = membership;
        session
    }

    /// A group face came up: replay the session's subscribers and queryables onto
    /// its session and register it as face `id`.
    ///
    /// A face already registered under `id` is replaced, and its entities are
    /// dropped outside the registry lock, as a replaced unicast face's are.
    pub fn mcast_face_up(&self, id: u64, parts: McastFaceParts<'_>) {
        let McastFaceParts {
            session,
            revised,
            membership,
            producer,
            endpoint,
            is_shm,
            declarations,
            slot,
            #[cfg(feature = "resource-snapshot")]
            messages,
        } = parts;
        // Before the registry pushes anything onto the group under its lock (the replay below and
        // every announcement after): such a push is queued on the group's producer in the order
        // the registry decides it, and pushed once the lock is let go (`send_deferral`).
        super::send_deferral::defer_group_under_the_registry(producer);
        let mut guard = self.lock();
        // The replay announces nothing: zenoh tells a group that comes up of no subscriber the
        // session already holds (`zenoh/src/net/routing/gateway.rs` @
        // `tables.data.hats[region].mcast_groups.push(face);`, and no declaration beside it).
        // An entity limited to some links (policy `entity-link-restriction`) is put on the group
        // only when its set names the group's slot.
        let subs = guard
            .subs
            .iter()
            .filter(|entry| entry.links.allows(slot))
            .filter_map(|entry| {
                subscribe_on(session, entry, GroupDeclarations::None).map(|sub| (entry.id, sub))
            })
            .collect();
        #[cfg(feature = "queryable")]
        let qbls = guard
            .qbls
            .iter()
            .filter(|entry| entry.links.allows(slot))
            .filter_map(|entry| {
                answer_on(session, entry, GroupDeclarations::None).map(|qbl| (entry.id, qbl))
            })
            .collect();
        // The liveliness subscriptions ask the group as they would have had the group been
        // there when they were declared: zenoh-pico's session holds its transport from its
        // open, so the subscriber's `Interest` has always gone to it.
        #[cfg(feature = "liveliness")]
        let live_subs = guard
            .live_subs
            .iter()
            .filter(|entry| entry.links.allows(slot))
            .filter_map(|entry| {
                listen_on(
                    session,
                    entry.id,
                    &entry.keyexpr,
                    entry.history,
                    &entry.wire,
                    &entry.sink,
                    declarations,
                )
                .map(|sub| (entry.id, sub))
            })
            .collect();
        // A group told the session's keyexprs is asked for its members' at once, with the
        // session's next entity id, as zenoh-pico asks when it opens its multicast transport
        // (`vendor/zenoh-pico/src/session/interest.c` @
        // `z_result_t _z_interest_pull_resource_from_peers(_z_session_t *zn) {`). Best effort:
        // a member's own declarations reach the group later all the same, so a session with no
        // entity id left does not ask.
        if let Some(interest_id) = declarations
            .declares_keyexprs()
            .then(|| guard.take_entity_id())
            .flatten()
        {
            let _ = session.ask(
                u64::from(interest_id),
                InterestKinds::KEYEXPRS,
                /*current=*/ true,
                /*future=*/ false,
                None,
            );
        }
        let replaced = guard.mcast_faces.insert(
            id,
            McastFaceEntry {
                session: session.clone(),
                subs,
                #[cfg(feature = "queryable")]
                qbls,
                #[cfg(feature = "liveliness")]
                live_subs,
                revised: revised.clone(),
                membership: membership.clone(),
                producer: producer.clone(),
                endpoint: endpoint.to_owned(),
                is_shm,
                declarations,
                slot,
                announced: Vec::new(),
                filters: BTreeMap::new(),
                #[cfg(feature = "resource-snapshot")]
                messages: Arc::clone(messages),
            },
        );
        // A face replaced under the same id leaves with what it counted, unless it is the same
        // face and so the same meter, which is still counted live and must not be counted twice.
        #[cfg(feature = "resource-snapshot")]
        if let Some(old) = &replaced {
            if !Arc::ptr_eq(&old.messages, messages) {
                guard.receive_ledger.retire(&old.messages.reading());
            }
        }
        guard.refresh_mcast_set();
        drop(guard);
        drop(replaced);
    }

    /// Every member of every group the session joined, each as the multicast transport
    /// both upstreams report it as, with its one link: in pico's `z_info_transports` /
    /// `z_info_links` (`vendor/zenoh-pico/src/api/api.c` @
    /// `z_result_t z_info_transports(const z_loaned_session_t *zs, z_moved_closure_transport_t *callback) {`)
    /// and zenoh's
    /// peers of a multicast transport (`io/zenoh-transport/src/multicast/transport.rs` @
    /// `link.dst = p.locator.clone();`).
    ///
    /// Not among [`Self::face_snapshots`], which a caller that reports unicast faces
    /// alone reads: pico's admin space leaves a multicast transport out
    /// (`vendor/zenoh-pico/src/api/admin_space.c` @
    /// `if (transport == NULL || z_transport_is_multicast(transport)) {`).
    pub fn group_member_snapshots(&self) -> Vec<FaceSnapshot> {
        self.lock()
            .mcast_faces
            .values()
            .flat_map(|face| face.announced.iter().map(|(_, snapshot)| snapshot.clone()))
            .collect()
    }

    /// The row at cursor `at` of the links of [`Self::group_member_snapshots`], read where the
    /// group keeps its members, under the registry's lock, with its texts copied out: no member
    /// is copied to read one row. `None` past the last.
    pub fn group_member_link_at(
        &self,
        at: usize,
    ) -> Option<(
        wz_session_core::face::FaceLinkRow,
        wz_session_core::face::LinkTexts,
    )> {
        let guard = self.lock();
        let mut at = at;
        let members = guard
            .mcast_faces
            .values()
            .flat_map(|face| face.announced.iter().map(|(_, snapshot)| snapshot));
        for member in members {
            // Past this member's links the cursor moves on by them; within them it is the row.
            match at.checked_sub(member.links.len()) {
                Some(rest) => at = rest,
                None => return wz_session_core::face::FaceLinkRow::of_snapshot(member, at),
            }
        }
        None
    }

    /// The members of group face `id` are now `members`: announce each that left as a
    /// departed transport and each that came as an arrived one, as pico announces a member
    /// connected at its JOIN and disconnected at its lease, its Close or a JOIN that
    /// changes it (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_z_connectivity_peer_connected(_z_transport_common_get_session(&ztm->_common), &connected_peer, true, mtu,`).
    ///
    /// A member is the same member while its zid, role and address are: a JOIN that moves
    /// any of them is a departure and an arrival. Departures are announced first, so a
    /// member that re-joined changed is never reported twice at once. The events run
    /// outside the registry lock ([`Self::fire_face_event`]), to the watches made when the
    /// members were listed or unlisted.
    pub(crate) fn group_members_moved(&self, id: u64, members: &[MulticastMember]) {
        let (departed, arrived, watched) = {
            let mut guard = self.lock();
            // In the step that lists and unlists the members: a watch made from here on finds
            // the group as it is after it.
            let watched = guard.watches_made();
            let Some(face) = guard.mcast_faces.get_mut(&id) else {
                return;
            };
            let labels = face.membership.link();
            let (kept, departed): (Vec<_>, Vec<_>) = std::mem::take(&mut face.announced)
                .into_iter()
                .partition(|(member, _)| members.contains(member));
            face.announced = kept;
            let mut arrived = Vec::new();
            for member in members {
                if face.announced.iter().any(|(held, _)| held == member) {
                    continue;
                }
                let Some((src, group)) = labels.as_ref() else {
                    continue;
                };
                let snapshot = member_snapshot(member, src, group, &face.endpoint, face.is_shm);
                face.announced.push((*member, snapshot.clone()));
                arrived.push(snapshot);
            }
            (departed, arrived, watched)
        };
        for (_, snapshot) in &departed {
            self.fire_face_event(FaceEventKind::Down, snapshot, watched);
        }
        for snapshot in &arrived {
            self.fire_face_event(FaceEventKind::Up, snapshot, watched);
        }
    }

    /// Ask every group face to send its JOIN now (pico's `zp_send_join`); how many were
    /// asked.
    pub fn send_join_on_groups(&self) -> usize {
        let guard = self.lock();
        for face in guard.mcast_faces.values() {
            face.producer.request_join();
        }
        guard.mcast_faces.len()
    }

    /// The zid of every member of every group the session joined, as each group's peer
    /// table holds it: what pico's `z_info_peers_zid` reports for a multicast transport,
    /// whatever role a member announced (`vendor/zenoh-pico/src/transport/multicast.c` @
    /// `void _zp_multicast_fetch_zid(`).
    pub fn group_member_zids(&self) -> Vec<Vec<u8>> {
        self.group_memberships()
            .iter()
            .flat_map(McastGroupMembership::members)
            .map(|member| member.peer.as_slice().to_vec())
            .collect()
    }

    /// The member table of every group the session joined, as handles that read the members
    /// when they are asked: what an admin space lists after the unicast transports, one row per
    /// member (upstream's `transport_multicast_peer_to_json`).
    ///
    /// Cloned out of the registry lock: each membership has a lock of its own, which its face's
    /// loop takes to write, so a reader never holds the two at once.
    pub fn group_memberships(&self) -> Vec<McastGroupMembership> {
        self.lock()
            .mcast_faces
            .values()
            .map(|face| face.membership.clone())
            .collect()
    }

    /// A group face left: the group's link is gone for good, or the session is
    /// closing. Its entities are dropped outside the registry lock, since the last
    /// of them may release a C closure.
    pub fn mcast_face_down(&self, id: u64) {
        let removed = {
            let mut guard = self.lock();
            let removed = guard.mcast_faces.remove(&id);
            // What the group delivered stays in the node's total, in the step that removes it.
            #[cfg(feature = "resource-snapshot")]
            if let Some(face) = &removed {
                guard.receive_ledger.retire(&face.messages.reading());
            }
            guard.group_locators.remove(&id);
            guard.refresh_mcast_set();
            removed
        };
        drop(removed);
    }

    /// Declare the C subscription `entry` on every group face its links allow.
    pub(super) fn subscribe_on_groups(guard: &mut Inner, entry: &SubEntry) {
        for face in guard
            .mcast_faces
            .values_mut()
            .filter(|face| entry.links.allows(face.slot))
        {
            if let Some(sub) = subscribe_on(&face.session, entry, face.declarations) {
                face.subs.insert(entry.id, sub);
            }
        }
    }

    /// Declare the C queryable `entry` on every group face its links allow.
    #[cfg(feature = "queryable")]
    pub(super) fn answer_on_groups(guard: &mut Inner, entry: &QblEntry) {
        for face in guard
            .mcast_faces
            .values_mut()
            .filter(|face| entry.links.allows(face.slot))
        {
            if let Some(qbl) = answer_on(&face.session, entry, face.declarations) {
                face.qbls.insert(entry.id, qbl);
            }
        }
    }

    /// Take subscription `id` off every group face, for the caller to drop
    /// outside the lock, retracting it from each group told of it. Called before the
    /// registry entry is removed, which is where its key is read.
    pub(super) fn unsubscribe_on_groups(guard: &mut Inner, id: SubId) -> Vec<Subscriber> {
        let Inner {
            subs, mcast_faces, ..
        } = guard;
        let entry = subs.iter().find(|entry| entry.id == id);
        mcast_faces
            .values_mut()
            .filter_map(|face| {
                let sub = face.subs.remove(&id)?;
                if let Some(entry) = entry {
                    retract_on(&face.session, face.declarations, &entry.told());
                }
                Some(sub)
            })
            .collect()
    }

    /// Declare liveliness subscription `id` on every group face, and ask each group for its
    /// members' tokens as its declarations say ([`listen_on`]).
    ///
    /// With `history`, the tokens a group's members declared before are replayed to the
    /// subscription as it is declared, staged on the group's session; the sessions that hold such
    /// a replay are returned, for the caller to drain once the lock is let go
    /// ([`TokioMulticastSession::drain_deferred_fires`]). A group's loop drains its session only
    /// when it hears something, which a quiet group does not.
    #[cfg(feature = "liveliness")]
    #[must_use]
    pub(super) fn listen_on_groups(
        guard: &mut Inner,
        id: SubId,
        keyexpr: &str,
        history: bool,
        wire: &WireKey,
        sink: &LivelinessSink,
        links: LinkRestriction,
    ) -> Vec<TokioMulticastSession> {
        let mut staged = Vec::new();
        for face in guard
            .mcast_faces
            .values_mut()
            .filter(|face| links.allows(face.slot))
        {
            let Some(sub) = listen_on(
                &face.session,
                id,
                keyexpr,
                history,
                wire,
                sink,
                face.declarations,
            ) else {
                continue;
            };
            face.live_subs.insert(id, sub);
            if history {
                staged.push(face.session.clone());
            }
        }
        staged
    }

    /// Take liveliness subscription `id` off every group face, for the caller to drop outside
    /// the lock, ending on each group the interest that asked it, as zenoh-pico does when it
    /// undeclares the subscriber.
    #[cfg(feature = "liveliness")]
    pub(super) fn unlisten_on_groups(
        guard: &mut Inner,
        id: SubId,
    ) -> Vec<GroupLivelinessSubscriber> {
        guard
            .mcast_faces
            .values_mut()
            .filter_map(|face| {
                let sub = face.live_subs.remove(&id)?;
                if face.declarations.asks_for_liveliness() {
                    let _ = face.session.ask_final(u64::from(id));
                }
                Some(sub)
            })
            .collect()
    }

    /// Take queryable `id` off every group face, for the caller to drop outside the
    /// lock, retracting it from each group told of it. Called before the registry
    /// entry is removed, which is where its key is read.
    #[cfg(feature = "queryable")]
    pub(super) fn unanswer_on_groups(guard: &mut Inner, id: QblId) -> Vec<Queryable> {
        let Inner {
            qbls, mcast_faces, ..
        } = guard;
        let entry = qbls.iter().find(|entry| entry.id == id);
        mcast_faces
            .values_mut()
            .filter_map(|face| {
                let qbl = face.qbls.remove(&id)?;
                if let Some(entry) = entry {
                    retract_on(&face.session, face.declarations, &entry.told());
                }
                Some(qbl)
            })
            .collect()
    }

    /// Tell every group of liveliness token `id` on `keyexpr`, named to the peers as `wire`, as
    /// each group's declarations say. A group carries no copy of a token: the token is the
    /// declaration, which the group's members read, and the session's own plane holds the
    /// local one. A token limited to some links is told to the groups its set names alone.
    #[cfg(feature = "liveliness")]
    pub(super) fn announce_token_on_groups(
        guard: &Inner,
        id: TokenId,
        keyexpr: &str,
        wire: &WireKey,
        links: LinkRestriction,
    ) {
        let entity = Told {
            what: GroupDeclaration::Token,
            id,
            keyexpr,
            wire,
            retraction: None,
            allowed_origin: wz_runtime_tokio::locality::Locality::Any,
        };
        for face in guard
            .mcast_faces
            .values()
            .filter(|face| links.allows(face.slot))
        {
            announce_on(&face.session, face.declarations, &entity);
        }
    }

    /// Whether a group the session holds was told liveliness token `id` as it was declared: one
    /// whose declarations announce a token (`Self::announce_token_on_groups`).
    #[cfg(feature = "liveliness")]
    pub(super) fn token_told_to_a_group(guard: &Inner, id: TokenId) -> bool {
        guard.mcast_faces.values().any(|face| {
            face.declarations
                .announced_id(
                    GroupDeclaration::Token,
                    id,
                    wz_runtime_tokio::locality::Locality::Any,
                )
                .is_some()
        })
    }

    /// Retract liveliness token `id` from every group told of it (those its `links` name),
    /// naming the key it was announced on.
    #[cfg(feature = "liveliness")]
    pub(super) fn retract_token_on_groups(
        guard: &Inner,
        id: TokenId,
        keyexpr: &str,
        wire: &WireKey,
        links: LinkRestriction,
    ) {
        let entity = Told {
            what: GroupDeclaration::Token,
            id,
            keyexpr,
            wire,
            retraction: None,
            allowed_origin: wz_runtime_tokio::locality::Locality::Any,
        };
        for face in guard
            .mcast_faces
            .values()
            .filter(|face| links.allows(face.slot))
        {
            retract_on(&face.session, face.declarations, &entity);
        }
    }

    /// Declare keyexpr `id` (`keyexpr`) to every group told the session's keyexprs, as a
    /// unicast face is told it ([`SharedSession::declare_keyexpr`]); a key declared again is
    /// declared again, as zenoh-pico sends a declaration whether or not the key was new.
    pub(super) fn announce_keyexpr_on_groups(
        guard: &Inner,
        id: wz_session_core::wire_id::ExprId,
        keyexpr: &str,
    ) {
        let Some(id) = core::num::NonZeroU16::new(id) else {
            return;
        };
        for face in guard.mcast_faces.values() {
            if face.declarations.declares_keyexprs() {
                let _ = face.session.announce_keyexpr(id, keyexpr);
            }
        }
    }

    /// Retract keyexpr `id` from every group told of it.
    pub(super) fn retract_keyexpr_on_groups(guard: &Inner, id: wz_session_core::wire_id::ExprId) {
        for face in guard.mcast_faces.values() {
            if face.declarations.declares_keyexprs() {
                let _ = face.session.retract_keyexpr(id);
            }
        }
    }

    /// Ask every group a write filter asks ([`GroupDeclarations::asks_for_filters`]) for its
    /// members' declarations on `plane` and `keyexpr`, named as the group was told it
    /// ([`group_key`] of `wire`), with interest id `interest_id`: the current
    /// ones, and the kind alone, as a zenoh-pico peer with no router among its peers puts its
    /// filter's Interest (`vendor/zenoh-pico/src/net/filtering.c` @
    /// `uint8_t flags = interest_flag | _Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT;`).
    /// zenoh-pico's router check reads the peers of its multicast transport too
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `_z_transport_peer_multicast_t *peer = _z_transport_peer_multicast_slist_value(peers);`) and
    /// adds the keyexprs and the declarations to come where a router member stands; this engine
    /// reads no member's role here, so it asks as zenoh-pico does beside peers alone, where the
    /// cooperative engine reads its group's table. Each group keeps the id, for
    /// [`Self::end_filter_on_groups`].
    pub(super) fn ask_filter_on_groups(
        guard: &mut Inner,
        filter: FilterId,
        interest_id: u64,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
    ) {
        let kinds = match plane {
            FilterPlane::Subscribers => InterestKinds::SUBSCRIBERS,
            FilterPlane::Queryables { .. } => InterestKinds::QUERYABLES,
        };
        for face in guard.mcast_faces.values_mut() {
            if face.declarations.asks_for_filters() {
                let _ = face.session.ask(
                    interest_id,
                    kinds,
                    /*current=*/ true,
                    /*future=*/ false,
                    Some(face.declarations.names(keyexpr, wire.names_in(keyexpr))),
                );
                face.filters.insert(filter, interest_id);
            }
        }
    }

    /// End on every group the Interest write filter `filter` asked it by: its
    /// `Interest(Final)`, as zenoh-pico ends an interest on its multicast transport.
    pub(super) fn end_filter_on_groups(guard: &mut Inner, filter: FilterId) {
        for face in guard.mcast_faces.values_mut() {
            if let Some(interest_id) = face.filters.remove(&filter) {
                let _ = face.session.ask_final(interest_id);
            }
        }
    }
}

/// One event the loop of a group face heard: dispatched into the face's session,
/// whose subscribers and queryables run, and then the gets that expired on it
/// are ended, on the thread that runs the session's callbacks, as
/// [`SharedSession::dispatch`] ends a unicast face's.
pub fn dispatch_mcast_event(session: &TokioMulticastSession, event: IterationEvent<'_, '_>) {
    session.dispatch_multicast_iteration_event(event);
    #[cfg(feature = "query")]
    if session.sweep_expired_queries_staged() > 0 {
        session.drain_deferred_fires();
    }
}

/// The arm that ends the gets waiting on a group when their deadline passes.
/// Never returns.
///
/// A unicast face's drive loop arms its own wake on its earliest deadline; a
/// group's loop ticks on its own schedule and knows nothing of the gets, so this
/// arm waits for the earliest deadline the session holds, or for `revised`, which
/// a get that registers on the group notifies, and sweeps. A group with no get
/// pending waits on `revised` alone.
#[cfg(feature = "query")]
pub async fn sweep_mcast_face(session: &TokioMulticastSession, revised: &Notify) {
    use wz_runtime_core::TimeSource as _;

    loop {
        match session.next_reply_deadline_ms() {
            Some(due) => {
                let wait = due.saturating_sub(session.clock().now_monotonic_ms());
                // On the session's clock, which the deadline is of.
                tokio::select! {
                    _ = session.clock().sleep(wait) => {}
                    _ = revised.notified() => {}
                }
            }
            None => revised.notified().await,
        }
        if session.sweep_expired_queries_staged() > 0 {
            session.drain_deferred_fires();
        }
    }
}

/// Without the query plane there is no get to end: the arm waits forever, as a
/// group with no get pending does.
#[cfg(not(feature = "query"))]
pub async fn sweep_mcast_face(_session: &TokioMulticastSession, _revised: &Notify) {
    std::future::pending::<()>().await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group's retraction names the key a link's retraction names, as the group names a key:
    /// the entity's own declaration on a group told the keyexprs, the whole key on one that is
    /// not, and the whole key where a link's retraction names it whole although the entity was
    /// announced by a declaration. An entity a link retracts by its id alone is retracted under
    /// the key it was announced on. Turned red by a group that keeps a key of its own for a
    /// retraction (the key it was announced on, for every entity).
    #[test]
    fn a_groups_retraction_names_the_key_a_links_retraction_names() {
        let wire = WireKey::aliased_tail(3, "/a".len());
        let own = RetractionKey::declared(5, "/a");
        let whole = RetractionKey::literal();
        let told = |retraction| Told {
            what: GroupDeclaration::Subscriber,
            id: 7,
            keyexpr: "demo/a",
            wire: &wire,
            retraction,
            allowed_origin: wz_runtime_tokio::locality::Locality::Any,
        };
        assert_eq!(
            retraction_key(GroupDeclarations::Mapped, &told(Some(&own))),
            GroupKey {
                mapping_id: 5,
                suffix: Some("/a")
            },
            "the entity's own declaration"
        );
        assert_eq!(
            retraction_key(GroupDeclarations::Mapped, &told(Some(&whole))),
            GroupKey::literal("demo/a"),
            "a link's retraction names it whole, and so does the group's"
        );
        assert_eq!(
            retraction_key(GroupDeclarations::Mapped, &told(None)),
            GroupKey {
                mapping_id: 3,
                suffix: Some("/a")
            },
            "CONTROL: by its id alone on a link, under the announced key on the group"
        );
        assert_eq!(
            retraction_key(GroupDeclarations::Entities, &told(Some(&own))),
            GroupKey::literal("demo/a"),
            "a group told no keyexpr names every key whole"
        );
    }
}
