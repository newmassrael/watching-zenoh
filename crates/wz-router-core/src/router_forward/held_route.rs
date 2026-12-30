// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a client leg's route sends to its faces, and what a face keeps of the routes of its aliases.
//!
//! A route names its faces by their seats ([`FaceSeat`]), so that a delivery finds none of them by id
//! in the version's face table, a walk that cost it 7 to 15 times what reading a face does
//! (`docs/router-table-snapshots.md`, section 6.9). Upstream's route holds each face's state
//! (`zenoh/src/net/routing/dispatcher/resource.rs` @ `pub(crate) dst_face: Arc<FaceState>,`).
//! What lies in a seat is what the face is at run time ([`FaceRuntime`]): its id, tier and routing
//! zid, fixed while it is up, and what every version of the tables writes alike.
//!
//! The one fact of a face a send could read that changes while it is up is its aliases
//! (`RouterFaceState::keyexpr_table`, moved by the face's own alias declarations). A send reads
//! them only to resolve the message's key, for the egress interceptors and their verdict cache. A
//! route's send is only of a [`LiteralPush`], whose key is a literal by construction, so its key is
//! read off the message and no alias table is asked ([`HeldFaceContext`]), or the bytes of one
//! ([`SharedCarrier`]).

use crate::face_io::FaceIo;
use crate::router_engine::RouterEngine;
use std::cell::{Cell, OnceCell};
use std::sync::atomic::AtomicU64;
use std::sync::Weak;

#[cfg(feature = "shared-key-ids")]
use super::face_key_form::{HeadFor, NamedHead};
use super::face_runtime::FaceRuntime;
use super::*;
use wz_session_core::encoded_push::{EncodedPush, RelayPush, SplicedPush};
use wz_session_core::wireexpr_resolve::id_and_suffix;

/// The key of `push` when its key expression is a literal: id 0, the key in its suffix. Read
/// without any alias table, which a literal needs none of.
fn literal_key(push: &PushOwned) -> Option<&str> {
    match id_and_suffix(&push.keyexpr.body) {
        (0, suffix) => suffix,
        _ => None,
    }
}

/// A Push whose key expression is a literal, so that sending it to a face needs none of the face's
/// aliases. Made only by [`LiteralPush::new`] and [`LiteralPush::lent`], which refuse any other
/// Push, and lent again by [`LiteralPush::borrowed`]. A lent one is the message the router
/// received, or the copy a fan-out made of it, which is copied only when a face is to be sent a
/// message of its own.
#[derive(Clone)]
pub(super) struct LiteralPush<'a>(Cow<'a, PushOwned>);

impl LiteralPush<'static> {
    /// `push` as a literal Push, or `None` when its key expression names an alias or no key. The
    /// caller has no use for a Push refused, so it is dropped rather than handed back.
    pub(super) fn new(push: PushOwned) -> Option<Self> {
        literal_key(&push)
            .is_some()
            .then_some(Self(Cow::Owned(push)))
    }
}

impl<'a> LiteralPush<'a> {
    /// `push` itself as a literal Push, lent and not copied, or `None` as [`Self::new`] refuses.
    pub(super) fn lent(push: &'a PushOwned) -> Option<Self> {
        literal_key(push)
            .is_some()
            .then_some(Self(Cow::Borrowed(push)))
    }

    /// Whether this is a message the router holds as it was handed it, and not a copy.
    #[cfg(test)]
    pub(super) fn is_lent(&self) -> bool {
        matches!(self.0, Cow::Borrowed(_))
    }

    /// The key the Push names.
    #[cfg(test)]
    pub(super) fn keyexpr(&self) -> &str {
        literal_key(&self.0).expect("a literal Push names its key (LiteralPush::new)")
    }

    /// The Push lent, so that a send copies it only into the message it makes.
    pub(super) fn borrowed(&self) -> LiteralPush<'_> {
        LiteralPush(Cow::Borrowed(&*self.0))
    }

    /// The message to send: the Push itself when this holds it, a copy when it is lent.
    pub(super) fn into_message(self) -> NetworkMessage {
        NetworkMessage::Push(Box::new(self.0.into_owned()))
    }

    /// The Push itself, to be read.
    #[cfg(test)]
    pub(super) fn as_push(&self) -> &PushOwned {
        &self.0
    }
}

/// The carrier of one fan-out of a Put the router relays: to the client faces, under its key as a
/// literal and naming no routing source, since a client is a leaf and refuses a Push that names a
/// source (`deliver_to_client_subscribers`); or to the faces of a mesh, naming the source and the
/// hops left the mesh's route gives it (`forward_push_tier`, `self_publish_into_tier`).
///
/// It is made of the bytes the Put arrived as, without making the Put whole. The bytes every face
/// that can be sent them is sent are written from them once, however many faces the fan-out
/// reaches, re-keyed, rewritten and stamped as they are written ([`RelayPush::encode`]);
/// upstream builds each destination's Push from the key form of the route's direction and a
/// reference to the payload (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
/// `payload: msg.payload.clone(),`). The message is made only for a face that must hold it, send
/// it another way, or have it read by an interceptor: the Put itself, lent, when it was held whole
/// and is already what it is relayed as, and otherwise the bytes read back, once for the fan-out.
///
/// What it holds of its own has no lifetime, so that a carrier made for a longer borrow can be
/// lent for a shorter one, as a fan-out lends it to one region's faces at a time.
pub(super) struct SharedCarrier<'a> {
    relay: RelayPush<'a>,
    copy: OnceCell<Option<LiteralPush<'static>>>,
    encoded: OnceCell<EncodedPush>,
    /// Whether the faces are sent the shared bytes, per channel (best effort, reliable).
    shared: [OnceCell<bool>; 2],
    /// Whether the faces no lane holds the Put for are sent the shared bytes all the same.
    unheld: OnceCell<bool>,
    /// The head of the carrier's key named by the dictionary, for the faces that name keys by
    /// it, made for the first of them.
    #[cfg(feature = "shared-key-ids")]
    named: OnceCell<NamedHead>,
    /// The number the fan-out is known by to the faces that hold its Put ([`Self::held_id`]), 0
    /// until the first of them asks. A number and not the held copy itself, so that a fan-out no
    /// face holds drops what it dropped before faces held a share of it.
    held_id: Cell<u64>,
}

/// The numbers [`SharedCarrier::held_id`] gives, one a fan-out that a face holds the Put of.
static NEXT_HELD_ID: AtomicU64 = AtomicU64::new(1);

impl<'a> SharedCarrier<'a> {
    /// The fan-out of `leaf`, the received Put as a leaf is sent it.
    pub(super) fn new(relay: RelayPush<'a>) -> Self {
        Self {
            relay,
            copy: OnceCell::new(),
            encoded: OnceCell::new(),
            shared: [OnceCell::new(), OnceCell::new()],
            unheld: OnceCell::new(),
            #[cfg(feature = "shared-key-ids")]
            named: OnceCell::new(),
            held_id: Cell::new(0),
        }
    }

    /// The number no other fan-out of this process is known by, given on the first call: what a
    /// face that holds the Put finds the fan-out's shared copy under ([`OnTables::held_share`]).
    pub(super) fn held_id(&self) -> u64 {
        if self.held_id.get() == 0 {
            self.held_id
                .set(NEXT_HELD_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        }
        self.held_id.get()
    }

    /// What a send reads of the carrier besides its bytes: its QoS, whether its payload may name
    /// shared memory, its timestamp.
    pub(super) fn relay(&self) -> &RelayPush<'a> {
        &self.relay
    }

    /// The carrier as a message, lent, for a face that is sent one of its own: the received Put,
    /// or the copy made on the first call, when `on_copy` runs, and lent on every later one.
    /// `None` when the copy cannot be made, which bytes the carrier was made of leave no cause for.
    pub(super) fn message(&self, on_copy: impl FnOnce()) -> Option<LiteralPush<'_>> {
        if let Some(received) = self.relay.as_received() {
            return LiteralPush::lent(received);
        }
        let copy = self.copy.get_or_init(|| {
            on_copy();
            let made = self.relay.to_push();
            if let Err(err) = &made {
                wz_session_core::diag_debug!(
                    "forward: DROP a Push for a client face, its copy failed: {err:?}"
                );
            }
            LiteralPush::new(made.ok()?)
        });
        copy.as_ref().map(LiteralPush::borrowed)
    }

    /// Whether the faces of this fan-out on the `reliable` channel are sent the shared bytes,
    /// decided by `decide` on the first ask for that channel and kept for every later face: what
    /// the decision reads (the relay's lane, whether an egress interceptor is installed) is the
    /// fan-out's and not a face's, and reading it per face takes the egress chain's lock once per
    /// destination.
    pub(super) fn sends_shared_on(&self, reliable: bool, decide: impl FnOnce() -> bool) -> bool {
        *self.shared[usize::from(reliable)].get_or_init(decide)
    }

    /// Whether the faces of this fan-out whose Put no lane holds (one its QoS lets the router
    /// drop) are sent the shared bytes without a wait, decided by `decide` on the first ask and
    /// kept for every later face, as [`Self::sends_shared_on`] keeps its decision. Never of a put
    /// offered to each face apart ([`super::local_publish::sends_apart`]).
    pub(super) fn sends_unheld(&self, decide: impl FnOnce() -> bool) -> bool {
        *self
            .unheld
            .get_or_init(|| decide() && !super::local_publish::sends_apart())
    }

    /// The carrier's bytes, encoded on the first call; `on_encode` runs then and on no other call.
    pub(super) fn encoded(&self, on_encode: impl FnOnce()) -> &EncodedPush {
        self.encoded.get_or_init(|| {
            on_encode();
            self.relay.encode()
        })
    }

    /// `encoded`, the carrier's bytes, as the face of `runtime` is sent them: under the head of
    /// the key named by the dictionary where the face names keys by one (`shared-key-ids`), made
    /// for the first such face and kept for the fan-out, so that no face is encoded for; `on_make`
    /// runs when it is made. `None` where no head was made for the face's dictionary: the face is
    /// sent a message of its own.
    #[cfg(feature = "shared-key-ids")]
    pub(super) fn spliced_to<'e, F: FaceIo, L: RouterEngine>(
        &'e self,
        encoded: &'e EncodedPush,
        runtime: &FaceRuntime<F, L>,
        on_make: impl FnOnce(),
    ) -> Option<SplicedPush<'e>> {
        let Some(ids) = runtime.key_form.naming_ids() else {
            return Some(encoded.spliced());
        };
        let named = self.named.get_or_init(|| {
            on_make();
            NamedHead::of(ids, encoded, self.relay.keyexpr())
        });
        match named.for_ids(ids) {
            HeadFor::Literal => Some(encoded.spliced()),
            HeadFor::Named(head) => Some(encoded.spliced_under(head)),
            HeadFor::Foreign => None,
        }
    }

    /// A build without the key ids sends every face the bytes as they were encoded.
    #[cfg(not(feature = "shared-key-ids"))]
    #[inline(always)]
    pub(super) fn spliced_to<'e, F: FaceIo, L: RouterEngine>(
        &'e self,
        encoded: &'e EncodedPush,
        _runtime: &FaceRuntime<F, L>,
        _on_make: impl FnOnce(),
    ) -> Option<SplicedPush<'e>> {
        Some(encoded.spliced())
    }
}

/// The client legs a face's Puts that named one of its aliases with no suffix were routed by, kept
/// on the face by the alias's id: a Put that names the alias again is routed by them without its
/// key being looked up by its text, as upstream reaches the route of a Put through the resource
/// its mapping names (`zenoh/src/net/routing/dispatcher/face.rs` @
/// `Mapping::Sender => self.remote_mappings.get(prefixid),`). The legs are the face's at run time and
/// its aliases a version's of the tables, so the legs held are those of one count of the aliases'
/// changes ([`NamedAlias`]): a leg is served and kept only for the key its alias names in the tables
/// the Put is routed by.
///
/// A leg is kept with the memo of the client routes it was read from, and served only while the
/// tables hold that same memo: every change that can move the leg (a subscriber of the region
/// declared or withdrawn, a face that leaves) gives the tables another memo
/// ([`bring_client_routes`](crate::linkstate_routes::bring_client_routes)). The memo is held
/// weakly, so a leg keeps none of its routes alive, and its address cannot be another memo's
/// while the leg is kept.
///
/// Only the face's own thread routes its Puts, so the lock is not contended.
pub(super) struct AliasRoutes<L: RouterEngine> {
    kept: L::Lock<KeptLegs<L>>,
}

/// The legs an [`AliasRoutes`] holds.
struct KeptLegs<L: RouterEngine> {
    /// The count of the changes the aliases of these legs are of.
    aliases_changed: u64,
    by_alias: hashbrown::HashMap<u64, Vec<AliasLeg<L>>>,
}

/// An alias a Put named, as the tables the Put is routed by hold it.
#[derive(Clone, Copy)]
pub(super) struct NamedAlias {
    /// The key the face's alias table holds it under.
    pub(super) id: u64,
    /// How often the face's aliases had changed in those tables.
    pub(super) aliases_changed: u64,
}

impl<L: RouterEngine> Default for AliasRoutes<L> {
    fn default() -> Self {
        Self {
            kept: L::mutex(KeptLegs {
                aliases_changed: 0,
                by_alias: hashbrown::HashMap::new(),
            }),
        }
    }
}

/// The leg of one client region kept for an alias ([`AliasRoutes`]).
struct AliasLeg<L: RouterEngine> {
    region: Region,
    memo: Weak<HeldClientRoutes<L>>,
    route: Arc<[FaceSeat]>,
}

impl<L: RouterEngine> AliasRoutes<L> {
    /// The leg of `region` kept for `alias`, when it was read from `memo`.
    pub(super) fn get(
        &self,
        alias: NamedAlias,
        region: Region,
        memo: &Arc<HeldClientRoutes<L>>,
    ) -> Option<Arc<[FaceSeat]>> {
        L::with(&self.kept, |kept| {
            if kept.aliases_changed != alias.aliases_changed {
                return None;
            }
            kept.by_alias
                .get(&alias.id)?
                .iter()
                .find(|leg| {
                    leg.region == region && std::ptr::eq(leg.memo.as_ptr(), Arc::as_ptr(memo))
                })
                .map(|leg| Arc::clone(&leg.route))
        })
    }

    /// Keep `route`, read from `memo`, as the leg of `region` for `alias`, in place of the one it
    /// held for that region. The legs of aliases that changed since go; one of tables older than the
    /// legs held is not kept.
    pub(super) fn keep(
        &self,
        alias: NamedAlias,
        region: Region,
        memo: &Arc<HeldClientRoutes<L>>,
        route: &Arc<[FaceSeat]>,
    ) {
        let leg = AliasLeg {
            region,
            memo: Arc::downgrade(memo),
            route: Arc::clone(route),
        };
        L::with(&self.kept, |kept| {
            if kept.aliases_changed > alias.aliases_changed {
                return;
            }
            if kept.aliases_changed < alias.aliases_changed {
                kept.by_alias.clear();
                kept.aliases_changed = alias.aliases_changed;
            }
            let legs = kept.by_alias.entry(alias.id).or_default();
            match legs.iter_mut().find(|held| held.region == region) {
                Some(held) => *held = leg,
                None => legs.push(leg),
            }
        })
    }
}

/// The egress interceptors' view of a face reached through a route: what it is at run time, and the
/// key of the message read off the message itself, which a route's send is only of as a literal.
pub(super) struct HeldFaceContext<'a, F: FaceIo, L: RouterEngine> {
    face: &'a FaceRuntime<F, L>,
    /// The router's clock, read only when an interceptor times the message.
    clock: &'a (dyn Fn() -> u64 + Send + Sync),
}

impl<'a, F: FaceIo, L: RouterEngine> HeldFaceContext<'a, F, L> {
    pub(super) fn new(
        face: &'a FaceRuntime<F, L>,
        clock: &'a (dyn Fn() -> u64 + Send + Sync),
    ) -> Self {
        Self { face, clock }
    }
}

impl<F: FaceIo, L: RouterEngine> InterceptorContext for HeldFaceContext<'_, F, L> {
    fn subject(&self) -> Option<Zid> {
        self.face.peer_zid
    }

    fn with_link_subject(&self, read: &mut dyn FnMut(Option<&LinkSubject>)) {
        self.face.actions.with_link_subject(read);
    }

    fn username(&self) -> Option<String> {
        peer_acl_username(&self.face.actions)
    }

    /// A literal Push's key, and `None` for anything else, which a governed kind is denied on: no
    /// alias table is read, because none of this face's aliases can name what a route sends.
    fn full_keyexpr(&self, facts: &JudgedFacts<'_>) -> Option<String> {
        use wz_session_core::judged::{JudgedKey, JudgedKind};
        match (facts.kind(), facts.key()) {
            (JudgedKind::Push(_), Some(JudgedKey::Wire { id: 0, suffix, .. })) => {
                suffix.map(str::to_owned)
            }
            _ => None,
        }
    }

    fn now(&self) -> core::time::Duration {
        super::interceptor_now(self.clock)
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_engine::TestLocks;
    use super::super::test_session::TestFace;
    use super::*;
    use wz_session_core::push_build::{build_push_aliased, build_push_literal};

    /// A Push that names an alias is refused; a literal one is taken and names its key. Turned red
    /// by a `LiteralPush` made of a Push whose key needs an alias table.
    #[test]
    fn a_literal_push_is_only_made_of_a_push_with_a_literal_key() {
        let aliased = build_push_aliased(5, None, b"x").expect("build aliased push");
        assert_eq!(id_and_suffix(&aliased.keyexpr.body), (5, None));
        assert!(
            LiteralPush::new(aliased).is_none(),
            "a Push naming an alias is refused"
        );
        let literal = build_push_literal("demo/a", b"x").expect("build literal push");
        let Some(taken) = LiteralPush::new(literal) else {
            panic!("a literal Push is taken");
        };
        assert_eq!(taken.keyexpr(), "demo/a");
    }

    /// The held context reads a literal Push's key off the message, and answers no key for a Push
    /// whose key would need the face's aliases, which a governed kind is denied on: it reads no
    /// alias table. Its subject is the zid it holds. Turned red by a held context that resolves an
    /// alias, or that loses a literal's key.
    #[test]
    fn the_held_context_reads_a_literal_key_and_no_alias() {
        let (actions, _sink) = super::super::test_session::recording_actions();
        let peer = Zid::from_slice(&[7, 7, 7, 7]);
        actions.fact_remote_peer_zid(|s| {
            *s = wz_session_core::session_zid::SessionZid::new(peer.as_slice()).ok();
        });
        let marks = crate::face_marks::MarkRun::new(1, <TestLocks as RouterEngine>::wake_new);
        let face = FaceRuntime::<_, TestLocks>::new(
            super::super::face_table::FaceRowRef {
                id: FaceId(0),
                row: crate::rows::Rows::<()>::new().next_place(),
            },
            Region::Local,
            TestFace::new(actions),
            marks.of(0),
        );
        let context = HeldFaceContext::new(&face, &|| 0u64);
        let message = |push: PushOwned| NetworkMessage::Push(Box::new(push));
        let literal = message(build_push_literal("demo/a", b"x").expect("build literal push"));
        let aliased = message(build_push_aliased(5, None, b"x").expect("build aliased push"));
        assert_eq!(
            context
                .full_keyexpr(&JudgedFacts::of_message(&literal, true))
                .as_deref(),
            Some("demo/a")
        );
        assert_eq!(
            context.full_keyexpr(&JudgedFacts::of_message(&aliased, true)),
            None
        );
        assert_eq!(context.subject(), Some(peer));
    }

    /// A literal Push is lent as it is, and is copied only into the message a face is sent; a Push
    /// that names an alias is not lent. Turned red by a lent carrier that is a copy, or one made of
    /// a Push whose key needs an alias table.
    #[test]
    fn a_literal_push_is_lent_and_copied_only_into_a_message() {
        let literal = build_push_literal("demo/a", b"x").expect("build literal push");
        let lent = LiteralPush::lent(&literal).expect("a literal Push is lent");
        assert!(lent.is_lent());
        assert!(std::ptr::eq(lent.as_push(), &literal), "the Push itself");
        let NetworkMessage::Push(sent) = lent.clone().into_message() else {
            panic!("a lent Push is sent as a Push");
        };
        assert_eq!(sent.encode_to_vec(), literal.encode_to_vec());
        let owned = LiteralPush::new(literal.clone()).expect("a literal Push is taken");
        assert!(!owned.is_lent());
        let aliased = build_push_aliased(5, None, b"x").expect("build aliased push");
        assert!(LiteralPush::lent(&aliased).is_none());
    }

    /// A leg kept for an alias is served for that alias and region only while it is asked with the
    /// memo it was read from, and a leg kept again for the region takes the place of the one
    /// before. Turned red by a leg served from another memo, region or alias.
    #[test]
    fn an_alias_leg_is_served_only_with_the_memo_it_was_read_from() {
        let routes = AliasRoutes::<TestLocks>::default();
        let alias = |id| NamedAlias {
            id,
            aliases_changed: 0,
        };
        let memo = HeldClientRoutes::indexed(crate::route_cache::TEST_KEYS);
        let other = HeldClientRoutes::indexed(crate::route_cache::TEST_KEYS);
        let first: Arc<[FaceSeat]> = Arc::from([]);
        let second: Arc<[FaceSeat]> = Arc::from([]);
        assert!(
            routes.get(alias(5), Region::Local, &memo).is_none(),
            "nothing kept"
        );
        routes.keep(alias(5), Region::Local, &memo, &first);
        let served = routes
            .get(alias(5), Region::Local, &memo)
            .expect("the leg kept");
        assert!(Arc::ptr_eq(&served, &first));
        assert!(
            routes.get(alias(5), Region::Local, &other).is_none(),
            "another memo"
        );
        assert!(
            routes.get(alias(5), NORTH_REGION, &memo).is_none(),
            "another region"
        );
        assert!(
            routes.get(alias(6), Region::Local, &memo).is_none(),
            "another alias"
        );
        routes.keep(alias(5), Region::Local, &other, &second);
        assert!(
            routes.get(alias(5), Region::Local, &memo).is_none(),
            "the leg read from the memo before was replaced"
        );
        let served = routes
            .get(alias(5), Region::Local, &other)
            .expect("the leg kept");
        assert!(Arc::ptr_eq(&served, &second));
    }

    /// Once a face's aliases changed, no leg kept before is served: the alias may name another key.
    /// A Put routed by the tables before the change is served by none of the legs kept since, and
    /// keeps none among them. Turned red by legs served or kept with no look at the count.
    #[test]
    fn a_leg_is_of_the_aliases_as_the_tables_held_them() {
        let routes = AliasRoutes::<TestLocks>::default();
        let memo = HeldClientRoutes::indexed(crate::route_cache::TEST_KEYS);
        let alias = |aliases_changed| NamedAlias {
            id: 5,
            aliases_changed,
        };
        let get = |changed| routes.get(alias(changed), Region::Local, &memo);
        let (first, second): (Arc<[FaceSeat]>, Arc<[FaceSeat]>) = (Arc::from([]), Arc::from([]));
        routes.keep(alias(1), Region::Local, &memo, &first);
        assert!(get(1).is_some_and(|leg| Arc::ptr_eq(&leg, &first)));
        assert!(get(2).is_none(), "the aliases changed since it was kept");
        routes.keep(alias(2), Region::Local, &memo, &second);
        routes.keep(alias(1), Region::Local, &memo, &first);
        assert!(
            get(1).is_none(),
            "the tables before the change are not served"
        );
        assert!(
            get(2).is_some_and(|leg| Arc::ptr_eq(&leg, &second)),
            "nor is their leg kept in place of one kept since"
        );
    }

    /// The carrier is encoded on the first ask and on no other, and what every ask is handed is
    /// the encoding of the Push a client is sent. Turned red by a carrier that encodes again for
    /// each face.
    #[test]
    fn a_shared_carrier_is_encoded_once_however_often_it_is_asked() {
        let push = build_push_literal("demo/a", b"x").expect("build literal push");
        let carrier = SharedCarrier::new(RelayPush::leaf(&push, "demo/a").expect("a literal key"));
        let encodes = std::cell::Cell::new(0usize);
        for _ in 0..3 {
            assert_eq!(
                carrier
                    .encoded(|| encodes.set(encodes.get() + 1))
                    .as_bytes(),
                &push.encode_to_vec()[..]
            );
        }
        assert_eq!(encodes.get(), 1, "one encode for three asks");
    }

    /// A fan-out is given its number once, on the first ask, and no other fan-out is given it.
    /// Turned red by a number given again on each ask, or one two fan-outs share.
    #[test]
    fn a_fan_out_is_numbered_once_and_alone() {
        let push = build_push_literal("demo/a", b"x").expect("build literal push");
        let carrier = SharedCarrier::new(RelayPush::leaf(&push, "demo/a").expect("a literal key"));
        let other = SharedCarrier::new(RelayPush::leaf(&push, "demo/a").expect("a literal key"));
        let id = carrier.held_id();
        assert_ne!(id, 0, "0 is the number of a fan-out no face holds");
        assert_eq!(carrier.held_id(), id, "asked again, the same number");
        assert_ne!(other.held_id(), id, "another fan-out, another number");
    }

    /// A carrier asks whether its faces share its bytes once per channel however many faces ask,
    /// and keeps the two channels' answers apart. Turned red by a carrier that asks again for each
    /// face, or that gives one channel's answer to the other.
    #[test]
    fn a_carrier_decides_once_per_channel_whether_its_faces_share_its_bytes() {
        let push = build_push_literal("demo/a", b"x").expect("build literal push");
        let carrier = SharedCarrier::new(RelayPush::leaf(&push, "demo/a").expect("a literal key"));
        let asked = std::cell::Cell::new(0usize);
        for _ in 0..3 {
            assert!(carrier.sends_shared_on(true, || {
                asked.set(asked.get() + 1);
                true
            }));
        }
        assert_eq!(asked.get(), 1, "one decision for three reliable faces");
        for _ in 0..2 {
            assert!(!carrier.sends_shared_on(false, || {
                asked.set(asked.get() + 1);
                false
            }));
        }
        assert_eq!(
            asked.get(),
            2,
            "the best-effort channel decides once, apart"
        );
        assert!(
            carrier.sends_shared_on(true, || unreachable!("the reliable channel decided")),
            "the reliable answer is kept"
        );
    }

    /// An aliased Put's carrier is encoded under the key it was given, as a literal, without a copy
    /// of the Put; the message is copied, re-keyed, only when a face asks for one, and once for
    /// every face that asks. A literal that names no source is lent as it came and never copied.
    /// Turned red by a carrier that copies the Put to encode it, copies it again for a second face,
    /// or copies a Put that needs no change.
    #[test]
    fn an_aliased_carrier_is_copied_only_for_a_face_sent_a_message_of_its_own() {
        let aliased = build_push_aliased(5, None, b"x").expect("build aliased push");
        let expected = build_push_literal("demo/a", b"x").expect("build literal push");
        let carrier =
            SharedCarrier::new(RelayPush::leaf(&aliased, "demo/a").expect("a literal key"));
        let copies = std::cell::Cell::new(0usize);
        assert_eq!(
            carrier.encoded(|| {}).as_bytes(),
            &expected.encode_to_vec()[..],
            "the bytes are the literal's"
        );
        assert_eq!(copies.get(), 0, "no copy to encode");
        for _ in 0..3 {
            let message = carrier
                .message(|| copies.set(copies.get() + 1))
                .expect("a message");
            assert_eq!(message.keyexpr(), "demo/a");
            assert!(!std::ptr::eq(message.as_push(), &aliased), "a copy");
        }
        assert_eq!(copies.get(), 1, "one copy for three faces");
        let literal = build_push_literal("demo/a", b"x").expect("build literal push");
        let lent = SharedCarrier::new(RelayPush::leaf(&literal, "demo/a").expect("a literal key"));
        let message = lent
            .message(|| copies.set(copies.get() + 1))
            .expect("a message");
        assert!(message.is_lent());
        assert!(std::ptr::eq(message.as_push(), &literal), "the Put itself");
        assert_eq!(copies.get(), 1, "no copy of a literal");
    }
}
