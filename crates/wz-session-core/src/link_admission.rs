// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which of two links to one node a session keeps.
//!
//! A session holds one face for each remote zid, as zenoh's transport manager keeps one transport
//! for each (`max_links` is 1). A node that listens and dials can be reached by two links: one it
//! dialled and one it took off its port, or two that went the same way. This is the rule for the
//! second of them, and it is written once, here, so that every engine that decides the question
//! decides it the same way, because the question is asked at BOTH ends of the link and the two
//! answers must name one link:
//!
//! - Two links that went the same way (both dialled, or both taken off a port): the first up is
//!   kept. Each end saw the same two links in the same direction, and the one that completed
//!   first on this side is the one the peer completed first on its own, as the links are one pair.
//! - Two links that went opposite ways are two nodes that dialled each other at the same moment.
//!   "The first up" is then decided differently at the two ends (each keeps the link that
//!   completed first on ITS side, and each closes the link the other kept, which leaves none), so
//!   the rule reads only what both ends read alike: the two zids. The link kept is the one the
//!   node with the LOWER zid dialled, lower in the order the node's `link-tie-order` policy
//!   states (zenoh's number, or the order of the package the build links), which both ends must
//!   state alike.
//!
//! The function takes the zids and the directions and nothing of an engine, which is what lets the
//! cooperative engine's face table (`wz-capi-coop`) and a registry of another engine call the one
//! rule. Two links that both ran the multilink extension with the node (`transport-multilink`) are
//! not two links to choose between: they are links of one session, which the session's join takes
//! or closes, as upstream's transport adds a link to the one it holds to the node
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `async fn init_existing_transport_unicast(`).
//! The rule is ungated, because it allocates nothing; `LinkAdmission`, which asks it while
//! a link is still being established, is the heap profile's and so is not linked from here: a
//! build without a heap has no such item for a link to name.

use core::cmp::Ordering;
/// What a session hands its package and takes back when a link taken off a port may take the
/// place of one held to its node.
pub use wz_package_face::{HeldLink, TakesOver};
use wz_package_face::{Package, Zid};
#[cfg(feature = "alloc")]
use wz_runtime_core::Runtime;

#[cfg(feature = "alloc")]
use crate::bounded::{At, BoundedVec, Heap, Laid, Lent, SeqsGrow, Storage};
#[cfg(feature = "alloc")]
use crate::credential_identity::canonical_zid;
use crate::credential_identity::{zid_from_wire, CREDENTIAL_ZID_BYTES};
#[cfg(feature = "alloc")]
use crate::limit_binding::Quota;
#[cfg(feature = "alloc")]
use crate::limits::SessionLimits;
use crate::policy::{LinkTakeover, LinkTieOrder};
use crate::policy_binding::PolicyValue;

mod generated {
    // Emitted by the xtask (`regen_statecharts_and_pools`) into one directory, so each unit names
    // the others it uses as `super::<unit>`.
    macro_rules! generated {
        ($($name:ident),* $(,)?) => {
            $(
                #[allow(dead_code, clippy::all)]
                pub(super) mod $name {
                    include!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../out/wz-session-core/",
                        stringify!($name),
                        ".rs"
                    ));
                }
            )*
        };
    }
    generated!(
        second_link,
        link_state,
        link_rival_verdict,
        judge_second_link,
        link_rival,
    );
}

#[cfg(feature = "alloc")]
use generated::link_rival_verdict::LinkRivalVerdict;
#[cfg(feature = "alloc")]
use generated::link_state::LinkState;
/// What a session does with a link to a node it already holds a link to: `Refuse` closes the
/// new link and the held one stays; `Replace` closes the held link and the new one takes its
/// place. The answer of the SCE `algorithm` document `sources/algorithms/judge_second_link.scxml`,
/// declared by `sources/algorithms/second_link.scxml`.
pub use generated::second_link::SecondLink;

/// A zid in its sixteen-byte form, the wire's bytes followed by the zeros the wire trimmed
/// ([`zid_from_wire`]), so that every spelling of one zid is ranked alike. Zeros for bytes that
/// spell no zid.
fn zid_bytes(zid: &[u8]) -> [u8; CREDENTIAL_ZID_BYTES] {
    zid_from_wire(zid).unwrap_or([0; CREDENTIAL_ZID_BYTES])
}

/// The held link to the node `zid`, read in the sixteen-byte form every spelling of it shares,
/// which the session `dialled` or took off a port, its handshake done where `established`: what a
/// session hands its package's [`TakesOver`].
pub fn held_link(zid: &[u8], dialled: bool, established: bool) -> HeldLink {
    HeldLink::new(Zid::new(zid_bytes(zid)), dialled, established)
}

/// What answers, under `takeover`, whether a link taken off a port takes the place of a link held
/// to its node in this build, whose package is the slot's ([`takeover_by`]). The value is read by
/// the build's domain here and not in [`takeover_by`], whose package a test chooses: `package` is in
/// the domain only where the slot's package answers.
pub fn takeover(takeover: LinkTakeover) -> Option<TakesOver> {
    takeover_by::<wz_package_slot::Selected>(takeover.in_build())
}

/// What answers, under `takeover`, whether a link taken off a port takes the place of a link held
/// to its node in a build that links the package `P`: `P` under `package`, and nothing under
/// `keep-held`, which takes no held link's place. A build whose domain holds `package` links a
/// package that answers.
pub fn takeover_by<P: Package>(takeover: LinkTakeover) -> Option<TakesOver> {
    match takeover {
        LinkTakeover::KeepHeld => None,
        LinkTakeover::Package => P::TAKES_OVER,
    }
}

/// The ranks of a node's own zid and of a remote's, each in the two halves the SCE documents
/// compare, the high half first: what both ends of a link read alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ranks {
    local_high: u64,
    local_low: u64,
    remote_high: u64,
    remote_low: u64,
}

impl Ranks {
    /// The ranks under `order` in this build, whose package is the slot's: `order` read by the
    /// build's domain here, as [`takeover`] reads its value, and not in [`Self::by`].
    fn of(order: LinkTieOrder, local_zid: &[u8], remote_zid: &[u8]) -> Self {
        Self::by::<wz_package_slot::Selected>(order.in_build(), local_zid, remote_zid)
    }

    /// The ranks under `order` in a build that links the package `P`: the zids as zenoh's numbers,
    /// their first byte the least significant, or in the order `P` gives them. A build whose domain
    /// holds `package` links one that gives it, so a build that links none has the number alone.
    fn by<P: Package>(order: LinkTieOrder, local_zid: &[u8], remote_zid: &[u8]) -> Self {
        let local = zid_bytes(local_zid);
        let remote = zid_bytes(remote_zid);
        match (P::ZID_ORDER, order) {
            (Some(ordering_of), LinkTieOrder::Package) => {
                Self::ordered(ordering_of(&Zid::new(local), &Zid::new(remote)))
            }
            _ => Self::numbers(u128::from_le_bytes(local), u128::from_le_bytes(remote)),
        }
    }

    const fn numbers(local: u128, remote: u128) -> Self {
        // The shifts keep the high half and the casts the low one: no bit is lost between them.
        Self {
            local_high: (local >> 64) as u64,
            local_low: local as u64,
            remote_high: (remote >> 64) as u64,
            remote_low: remote as u64,
        }
    }

    /// Two ranks that stand to each other as the node's own zid stands to the remote's.
    const fn ordered(own_to_remote: Ordering) -> Self {
        match own_to_remote {
            Ordering::Less => Self::numbers(0, 1),
            Ordering::Equal => Self::numbers(0, 0),
            Ordering::Greater => Self::numbers(1, 0),
        }
    }
}

/// The fate of a NEW link to a node the session already holds a link to, the zids ordered by
/// `order`, the `link-tie-order` policy of the node's snapshot.
///
/// `held_dialled` and `new_dialled` say whether this session dialled each link (as opposed to
/// taking it off its port); `local_zid` is this session's own zid and `remote_zid` the node's.
/// The caller has established that both links reach `remote_zid`. A node's own tables order the
/// zids by the snapshot they were built with (`LinkBook::with_order`, the heap profile's).
pub fn judge_second_link_by(
    order: LinkTieOrder,
    held_dialled: bool,
    new_dialled: bool,
    local_zid: &[u8],
    remote_zid: &[u8],
) -> SecondLink {
    // The rule is `sources/algorithms/judge_second_link.scxml`: the first up of two links that
    // went the same way, else the link the lower zid dialled.
    let ranks = Ranks::of(order, local_zid, remote_zid);
    generated::judge_second_link::judge_second_link(
        held_dialled,
        new_dialled,
        ranks.local_high,
        ranks.local_low,
        ranks.remote_high,
        ranks.remote_low,
    )
}

/// The node's say, DURING a link's handshake, on whether the link may become a face.
///
/// [`judge_second_link_by`] decides which of two links to one node is kept. WHEN it is asked
/// decides what the application sees. Asked after both ends of a link have completed the
/// handshake, each end admits the link that came up first on its side, exchanges declarations
/// over it, and only then, when the rival comes up, closes the one the zid rule rejects: the
/// declarations that crossed the closed link were delivered and are delivered again over the kept
/// one.
///
/// Upstream asks only the acceptor: its OpenAck waits until the link is added to the transport
/// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
/// `Do not send the OpenAck right now since we might still incur in MAX_LINKS error`), which
/// refuses with `MAX_LINKS` an inbound link past the count it holds from the peer
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `// Check if we can add more inbound links`). Its initiator sends the OpenSyn on every InitAck
/// from the node it expected (`io/zenoh-transport/src/unicast/establishment/open.rs` @
/// `fsm.send_open_syn((&mut link_unicast, &mut state, osyn_in))`), and two links that crossed are
/// both kept, each the one inbound link of the one transport at its end
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `async fn init_existing_transport_unicast(`).
///
/// A node here holds one face for each remote zid, so two links that crossed are two faces, and
/// one goes. Which one is decided before either is a face, and the admission is asked three times
/// for it: the acceptor before it sends the OpenAck, as upstream; and, beyond upstream, the
/// initiator at the InitAck, before it sends the OpenSyn, and again before it takes the OpenAck.
/// The initiator's question at the InitAck is what keeps a link an acceptor admitted from being
/// closed by the other end afterwards. Of the twenty orders two crossing handshakes interleave
/// in, an initiator that only recorded its node there, leaving the judgement to the acceptors,
/// has an acceptor admit, in two orders, a link the other end's acceptor then supersedes: a face
/// up and closed at once. With the question, in none
/// (`book_tests::the_initiators_question_keeps_every_admitted_link_up`). It is this node's
/// extension, asked of every link where the session states the `link-admission` policy. Where
/// it leaves it off, as the zenoh-pico preset does, a session sends the OpenSyn on every InitAck,
/// as upstream, but on its dial role's: that one is asked whether an established link holds the
/// node the InitAck names, and closed there if one does ([`LinkAdmission::open_dial_role`]).
///
/// A link that a node refuses then carries nothing in either direction, because the acceptor
/// that admitted it is answered by an initiator that closes before it declares anything. The same
/// shape as a BGP session's collision detection, which is resolved before the session is
/// Established (RFC 4271 section 6.8), and as a TCP simultaneous open, which is merged before the
/// connection is.
///
/// One value is held for each link, through its [`LinkLease`], and it asks four things in the order
/// of the handshake:
///
/// 1. [`LinkAdmission::open`]: a link of this direction exists (before any zid is known).
/// 2. [`LinkAdmission::reserve`]: the zid of the node on the other end is known (the initiator at
///    the InitAck, the acceptor at the OpenSyn). `false` closes the link, but one that waits for
///    the end of this node's own dial to the same node ([`LinkAdmission::waits`]), which is asked
///    again then.
/// 3. [`LinkAdmission::confirm`]: the initiator is about to take the OpenAck. `false` closes the
///    link, which a rival that the rule prefers has superseded since the reservation. The acceptor
///    has nothing to confirm: its reservation is its admission.
/// 4. [`LinkAdmission::release`]: the link is gone, or never got further than it did.
///
/// What an implementation decides, with the rule above, is [`judge_second_link_by`]'s for two
/// links still in the handshake and the established one's for a link that has come up: a link
/// that has is kept, as BGP keeps its Established one, which both ends read alike once both have
/// it.
#[cfg(feature = "alloc")]
pub trait LinkAdmission: Send + Sync {
    /// A link `dialled` (or taken off a port) begins its handshake. The token names it in the
    /// calls below.
    fn open(&self, dialled: bool) -> u64;
    /// [`Self::open`] for the link the node's dial role dials, which yields to an established
    /// link to the node it reaches whatever else the admission judges: what the dial role dials
    /// for is a session with that node, and one that stands needs no second link. An admission
    /// that judges every link alike answers as [`Self::open`] does for a dialled link, the
    /// default.
    fn open_dial_role(&self) -> u64 {
        self.open(true)
    }
    /// The link `token` learned the zid of its remote. `true` admits it to the node.
    fn reserve(&self, token: u64, remote_zid: &[u8]) -> bool;
    /// [`Self::reserve`] for a link that ran the multilink extension with its remote: another
    /// link to the node that ran it too is no rival of this one, both being links of one session
    /// that its join judges. An admission that keeps one link to a node answers as
    /// [`Self::reserve`] does, the default.
    #[cfg(feature = "transport-multilink")]
    fn reserve_joining(&self, token: u64, remote_zid: &[u8]) -> bool {
        self.reserve(token, remote_zid)
    }
    /// The initiator of the link `token` is about to take the OpenAck. `true` lets it.
    fn confirm(&self, token: u64) -> bool;
    /// The link `token` is gone. Harmless for a token that holds nothing.
    fn release(&self, token: u64);
    /// Whether the node had room for the link `token` when it was opened. A link it had none
    /// for is refused at [`Self::reserve`] for the node being full, not for a second link to a
    /// node it holds, and its peer is told so as upstream tells the peer of a node past its
    /// `max_sessions`. An admission that bounds no links has room for each, the default.
    fn has_row(&self, _token: u64) -> bool {
        true
    }
    /// Whether the link `token`, which [`Self::reserve`] did not admit, waits for the end of a
    /// link this node dialled to the same node in place of being refused: it is answered nothing
    /// yet, and [`Self::reserve`] is asked of it again once that dial was confirmed or released.
    /// An admission that answers every link at once has none that waits, the default.
    fn waits(&self, _token: u64) -> bool {
        false
    }
    /// The link `token` was taken on the listened endpoint in row `port`, which holds at most
    /// `most` of the links taken on it at once: [`Self::arrives`] refuses one that finds as many of
    /// them established, and [`Self::reserve`] one that does by the end of its handshake. Told once the link is opened, before its handshake runs. An admission that
    /// counts no endpoint's links by themselves holds none to it, the default.
    #[cfg(feature = "link-capacity")]
    fn taken_on(&self, _token: u64, _port: u8, _most: u16) {}
    /// The link `token`, told by [`Self::taken_on`], named the node `remote_zid` in its InitSyn, and
    /// ran the multilink extension where `joining`: whether it goes on to its InitAck. `false` for
    /// one whose endpoint holds as many links as it states already, which [`Self::reserve`] would
    /// refuse at the OpenSyn. Nothing is reserved for a link let on: [`Self::reserve`] is asked of it
    /// in its turn. An admission that counts no endpoint's links lets each on, the default.
    #[cfg(feature = "link-capacity")]
    fn arrives(&self, _token: u64, _remote_zid: &[u8], _joining: bool) -> bool {
        true
    }
    /// The count [`Self::arrives`] or [`Self::reserve`] refused the link `token` for, that of its
    /// endpoint ([`Self::taken_on`]); `None` for a link let on, and for one refused for a link the
    /// node holds to the node it reaches. Never one in an admission that counts no endpoint's links,
    /// the default.
    #[cfg(feature = "link-capacity")]
    fn port_refused(&self, _token: u64) -> Option<PortFull> {
        None
    }
}

/// A link's place in a node's [`LinkAdmission`], released when the link's session is dropped.
///
/// A node whose loops outlive one another shares its admission among the links it holds as an
/// `alloc::sync::Arc`, which a target without atomics (ARMv6-M) has no type for: such a target
/// holds at most the link its single task drives, has no second link to admit, and has no lease
/// either. An `Rc` is not the answer: the session a link belongs to is `Send`, and a lease inside
/// it must be too. A session that owns its admission and outlives every link of it lends it
/// instead ([`Self::placed`]).
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub struct LinkLease {
    authority: Authority,
    token: u64,
    /// The node the authority was last asked about, whatever it answered: what a link that was
    /// refused can still say of the node it was refused for. Held in place, so that asking takes
    /// no memory after the session opened; bytes that spell no zid name no node.
    node: Option<crate::session_zid::SessionZid>,
}

/// Who answers a [`LinkLease`]: an admission the node's loops share by count, or one a session
/// owns where its arena lent it, which the session drops after every link of it.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
enum Authority {
    Shared(alloc::sync::Arc<dyn LinkAdmission>),
    Placed(PlacedAdmission),
}

/// What a [`LinkLease`] asks of its admission, each a method of [`LinkAdmission`].
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
enum LeaseAsk<'z> {
    Open(bool),
    OpenDialRole,
    Reserve(u64, &'z [u8]),
    #[cfg(feature = "transport-multilink")]
    ReserveJoining(u64, &'z [u8]),
    Confirm(u64),
    Release(u64),
    HasRow(u64),
    Waits(u64),
    #[cfg(feature = "link-capacity")]
    TakenOn(u64, u8, u16),
    #[cfg(feature = "link-capacity")]
    Arrives(u64, &'z [u8], bool),
    #[cfg(feature = "link-capacity")]
    PortRefused(u64),
}

/// `ask` put to `admission`: a token as it is, a verdict as 0 or 1, and 0 for what is told.
// Not written into its callers: the one body every lease of an admission asks through.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
#[inline(never)]
fn answer_lease<A: LinkAdmission + ?Sized>(admission: &A, ask: LeaseAsk<'_>) -> u64 {
    match ask {
        LeaseAsk::Open(dialled) => admission.open(dialled),
        LeaseAsk::OpenDialRole => admission.open_dial_role(),
        LeaseAsk::Reserve(token, zid) => u64::from(admission.reserve(token, zid)),
        #[cfg(feature = "transport-multilink")]
        LeaseAsk::ReserveJoining(token, zid) => u64::from(admission.reserve_joining(token, zid)),
        LeaseAsk::Confirm(token) => u64::from(admission.confirm(token)),
        LeaseAsk::Release(token) => {
            admission.release(token);
            0
        }
        LeaseAsk::HasRow(token) => u64::from(admission.has_row(token)),
        LeaseAsk::Waits(token) => u64::from(admission.waits(token)),
        #[cfg(feature = "link-capacity")]
        LeaseAsk::TakenOn(token, port, most) => {
            admission.taken_on(token, port, most);
            0
        }
        #[cfg(feature = "link-capacity")]
        LeaseAsk::Arrives(token, zid, joining) => u64::from(admission.arrives(token, zid, joining)),
        #[cfg(feature = "link-capacity")]
        LeaseAsk::PortRefused(token) => PortFull::to_word(admission.port_refused(token)),
    }
}

/// An admission its session owns, as the leases of the session's links ask it
/// ([`LinkLease::placed`]): where it lies and the one function that asks it, so no table of its
/// methods stands in the image's data.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
#[derive(Clone, Copy)]
pub struct PlacedAdmission {
    at: core::ptr::NonNull<()>,
    ask: unsafe fn(core::ptr::NonNull<()>, LeaseAsk<'_>) -> u64,
}

// SAFETY: made of a handle of a `LinkAdmission` alone (`Self::of`), which is `Send` and `Sync`,
// and reaches it by shared reference, as the handle does.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
unsafe impl Send for PlacedAdmission {}
// SAFETY: as `Send`.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
unsafe impl Sync for PlacedAdmission {}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl PlacedAdmission {
    /// The admission `authority` is a handle of: its owner is dropped after every lease of it, as
    /// the handle's maker answered for ([`crate::placed::Placed::share`]).
    pub fn of<A: LinkAdmission + 'static>(authority: crate::placed::PlacedRef<A>) -> Self {
        /// # Safety
        /// `at` holds an `A` its owner keeps for the call.
        unsafe fn ask<A: LinkAdmission>(at: core::ptr::NonNull<()>, ask: LeaseAsk<'_>) -> u64 {
            // SAFETY: the caller's contract.
            answer_lease(unsafe { at.cast::<A>().as_ref() }, ask)
        }
        Self {
            at: core::ptr::NonNull::from(&*authority).cast(),
            ask: ask::<A>,
        }
    }

    /// Where the admission lies.
    pub fn place(&self) -> *const u8 {
        self.at.as_ptr().cast_const().cast()
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl Authority {
    fn asked(&self, ask: LeaseAsk<'_>) -> u64 {
        match self {
            Self::Shared(shared) => answer_lease(&**shared, ask),
            // SAFETY: `at` and `ask` were made together of one handle (`PlacedAdmission::of`),
            // whose owner outlives the lease.
            Self::Placed(placed) => unsafe { (placed.ask)(placed.at, ask) },
        }
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl LinkLease {
    /// The lease of a link `dialled` (or not), opened with `authority`.
    pub fn new(authority: alloc::sync::Arc<dyn LinkAdmission>, dialled: bool) -> Self {
        Self::opened(Authority::Shared(authority), dialled)
    }

    /// The lease of a link `dialled` (or not), opened with the admission `authority` is a handle
    /// of: its owner is dropped after the lease, as the handle's maker answered for
    /// ([`crate::placed::Placed::share`]), since the lease's drop asks it.
    pub fn placed(authority: PlacedAdmission, dialled: bool) -> Self {
        Self::opened(Authority::Placed(authority), dialled)
    }

    /// [`Self::placed`], opened for the link the node's dial role dials where `dial_role`
    /// ([`LinkAdmission::open_dial_role`]), which this node dialled whatever `dialled` says.
    pub fn placed_as(authority: PlacedAdmission, dialled: bool, dial_role: bool) -> Self {
        let authority = Authority::Placed(authority);
        let token = if dial_role {
            authority.asked(LeaseAsk::OpenDialRole)
        } else {
            authority.asked(LeaseAsk::Open(dialled))
        };
        Self::with_token(authority, token)
    }

    fn opened(authority: Authority, dialled: bool) -> Self {
        let token = authority.asked(LeaseAsk::Open(dialled));
        Self::with_token(authority, token)
    }

    fn with_token(authority: Authority, token: u64) -> Self {
        Self {
            authority,
            token,
            node: None,
        }
    }

    /// See [`LinkAdmission::reserve`]. The node is kept, admitted or not. A handshake that named
    /// no zid names no node, and the authority is asked with no bytes, which collide with none.
    /// The zid comes made: a lease judges no bytes the handshake read has judged already.
    pub fn reserve(&mut self, remote_zid: Option<&crate::session_zid::SessionZid>) -> bool {
        self.node = remote_zid.copied();
        let bytes = remote_zid.map_or(&[][..], crate::session_zid::SessionZid::as_slice);
        self.authority.asked(LeaseAsk::Reserve(self.token, bytes)) != 0
    }

    /// [`Self::reserve`] for a link that ran the multilink extension with its remote
    /// ([`LinkAdmission::reserve_joining`]).
    #[cfg(feature = "transport-multilink")]
    pub fn reserve_joining(&mut self, remote_zid: Option<&crate::session_zid::SessionZid>) -> bool {
        self.node = remote_zid.copied();
        let bytes = remote_zid.map_or(&[][..], crate::session_zid::SessionZid::as_slice);
        self.authority
            .asked(LeaseAsk::ReserveJoining(self.token, bytes))
            != 0
    }

    /// The node the authority was last asked about ([`Self::reserve`]), or `None` before it was
    /// and for bytes that spell no zid.
    pub fn node(&self) -> Option<crate::session_zid::SessionZid> {
        self.node
    }

    /// See [`LinkAdmission::confirm`].
    pub fn confirm(&self) -> bool {
        self.authority.asked(LeaseAsk::Confirm(self.token)) != 0
    }

    /// See [`LinkAdmission::has_row`].
    pub fn has_row(&self) -> bool {
        self.authority.asked(LeaseAsk::HasRow(self.token)) != 0
    }

    /// See [`LinkAdmission::waits`].
    pub fn waits(&self) -> bool {
        self.authority.asked(LeaseAsk::Waits(self.token)) != 0
    }

    /// See [`LinkAdmission::taken_on`].
    #[cfg(feature = "link-capacity")]
    pub fn taken_on(&self, port: u8, most: u16) {
        self.authority
            .asked(LeaseAsk::TakenOn(self.token, port, most));
    }

    /// See [`LinkAdmission::arrives`].
    #[cfg(feature = "link-capacity")]
    pub fn arrives(&self, remote_zid: &crate::session_zid::SessionZid, joining: bool) -> bool {
        self.authority.asked(LeaseAsk::Arrives(
            self.token,
            remote_zid.as_slice_apart(),
            joining,
        )) != 0
    }

    /// See [`LinkAdmission::port_refused`].
    #[cfg(feature = "link-capacity")]
    pub fn port_refused(&self) -> Option<PortFull> {
        PortFull::from_word(self.authority.asked(LeaseAsk::PortRefused(self.token)))
    }

    /// See [`LinkAdmission::release`]. Called by the node when the link's face leaves, and by the
    /// drop of the lease when the session goes.
    pub fn release(&self) {
        self.authority.asked(LeaseAsk::Release(self.token));
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl Drop for LinkLease {
    fn drop(&mut self) {
        self.release();
    }
}

/// The count of links a link was refused for: that of the listened endpoint it was taken on.
#[cfg(feature = "link-capacity")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortFull {
    /// The endpoint's row of the list the session listens on.
    pub port: u8,
    /// The most links taken on it that stand at once, all of which stood.
    pub most: u16,
}

#[cfg(all(
    feature = "link-capacity",
    feature = "alloc",
    target_has_atomic = "ptr"
))]
impl PortFull {
    /// Above the port and the count, so an endpoint in row 0 that states none is told from no
    /// refusal, whose word is 0.
    const REFUSED: u64 = 1 << 24;

    /// `full` as the one word an admission's answer is ([`answer_lease`]).
    fn to_word(full: Option<Self>) -> u64 {
        full.map_or(0, |full| {
            Self::REFUSED | (u64::from(full.port) << 16) | u64::from(full.most)
        })
    }

    /// What [`Self::to_word`] wrote as `word`.
    fn from_word(word: u64) -> Option<Self> {
        let [.., _, port, high, low] = word.to_be_bytes();
        (word & Self::REFUSED != 0).then_some(Self {
            port,
            most: u16::from_be_bytes([high, low]),
        })
    }
}

/// The listened endpoint a link was taken on, where that states how many links it holds at once.
#[cfg(all(feature = "alloc", feature = "link-capacity"))]
#[derive(Clone, Copy, Debug)]
struct PortCapacity {
    /// The endpoint's row of the list the session listens on.
    port: u8,
    /// The most links taken on it that stand at once.
    most: u16,
    /// Whether the link was refused for that count.
    refused: bool,
}

/// One link's row in a [`LinkBook`].
#[cfg(feature = "alloc")]
#[derive(Debug)]
struct LinkRow {
    /// The token [`LinkBook::open`] gave the link.
    token: u64,
    /// Whether this node dialled the link.
    dialled: bool,
    /// Whether the link yields to an established link to its node whatever the table judges:
    /// the dial role's ([`LinkBook::open_dial_role`]).
    yields: bool,
    /// The remote's zid as [`row_key`] keys it, once the handshake has named it and the link was
    /// admitted.
    zid: Option<[u8; CREDENTIAL_ZID_BYTES]>,
    /// Where the link is in its life with the node (`sources/algorithms/link_state.scxml`).
    state: LinkState,
    /// Whether the link ran the multilink extension with its remote, told as it is reserved
    /// ([`LinkBook::reserve_joining`]).
    #[cfg(feature = "transport-multilink")]
    joins: bool,
    /// What the endpoint the link was taken on holds, where it states that
    /// ([`LinkBook::taken_on`]).
    #[cfg(feature = "link-capacity")]
    taken_on: Option<PortCapacity>,
}

/// Whether the link of `row` ran the multilink extension with its remote: never, in a build
/// without the extension.
#[cfg(feature = "alloc")]
#[inline(always)]
fn joins(row: &LinkRow) -> bool {
    #[cfg(feature = "transport-multilink")]
    {
        row.joins
    }
    #[cfg(not(feature = "transport-multilink"))]
    {
        let _ = row;
        false
    }
}

/// The key every spelling of one zid shares in a [`LinkBook`]: its bytes up to the last that is
/// not zero ([`canonical_zid`]), padded with zeros to sixteen, so that a row holds it in place and
/// two keys are equal exactly when the zids are. `None` for bytes still longer than sixteen once
/// trimmed, which no handshake carries: its zid field is one to sixteen bytes.
#[cfg(feature = "alloc")]
fn row_key(zid: &[u8]) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
    let canonical = canonical_zid(zid);
    if canonical.len() > CREDENTIAL_ZID_BYTES {
        return None;
    }
    let mut key = [0u8; CREDENTIAL_ZID_BYTES];
    for (into, byte) in key.iter_mut().zip(canonical) {
        *into = *byte;
    }
    Some(key)
}

/// The token [`LinkBook::open`] gives a link it has no row for: the table is full. Never the
/// token of a row, as the tokens of rows start at 1 and skip it when they wrap.
#[cfg(feature = "alloc")]
const NO_ROW: u64 = 0;

/// The links a node whose sessions hold `limits` keeps in its [`LinkBook`] at once, the rows
/// the table reserves when it is made: the link it dials, each face `MAX_FACES` admits besides,
/// and each link `MAX_ACCEPT_PENDING` admits in its handshake (zenoh's
/// `transport/unicast/max_sessions` and `accept_pending`).
///
/// No bound when the snapshot leaves either of the two open, as a heap build's defaults do: the
/// node then states its bounds where it holds them (the tokio runtime's accept loop holds
/// `max_sessions` at each face it admits and `accept_pending` at each link it takes off a port,
/// as upstream's transport manager does), and a table that read the open bound as the build's
/// value of it would be a third bound nobody stated, under the two that were.
#[cfg(feature = "alloc")]
pub fn admitted_links(limits: &SessionLimits) -> Quota {
    match (
        limits.max_faces().most(),
        limits.max_accept_pending().most(),
    ) {
        (Some(faces), Some(pending)) => {
            Quota::at_most(faces.saturating_add(pending).saturating_add(1))
        }
        _ => Quota::UNBOUNDED,
    }
}

/// What `rival` says of the link `token`, `dialled` or not and `joining` or not, being admitted
/// to the node keyed `key`, the zids of this node and of that one ranked as `ranks`: `None`
/// when it is no rival of the link (the link itself, one superseded, one to another node, or one
/// that ran the multilink extension beside a link that ran it too). The rule is
/// `sources/algorithms/link_rival.scxml`.
#[cfg(feature = "alloc")]
fn rival_says(
    ranks: Ranks,
    rival: &LinkRow,
    token: u64,
    (dialled, joining): (bool, bool),
    key: &[u8; CREDENTIAL_ZID_BYTES],
) -> Option<SecondLink> {
    let verdict = generated::link_rival::link_rival(
        rival.token == token,
        rival.zid.as_ref() == Some(key),
        joining && joins(rival),
        rival.state,
        rival.dialled,
        dialled,
        ranks.local_high,
        ranks.local_low,
        ranks.remote_high,
        ranks.remote_low,
    );
    match verdict {
        LinkRivalVerdict::None => None,
        LinkRivalVerdict::Refuse => Some(SecondLink::Refuse),
        LinkRivalVerdict::Replace => Some(SecondLink::Replace),
    }
}

/// A link the table judges against the others to the node it names, and what each of them is to it.
#[cfg(feature = "alloc")]
struct Judged<'z> {
    token: u64,
    dialled: bool,
    /// Whether the link ran the multilink extension with its remote.
    joining: bool,
    zid: &'z [u8],
    key: [u8; CREDENTIAL_ZID_BYTES],
    ranks: Ranks,
    /// What answers whether the link takes the place of one held to its node: only of a link taken
    /// off a port, where the node takes over.
    takes_over: Option<TakesOver>,
}

#[cfg(feature = "alloc")]
impl Judged<'_> {
    /// Whether the link takes the place of `rival`, which then refuses it nothing.
    fn takes_place_of(&self, rival: &LinkRow) -> bool {
        rival.token != self.token
            && rival.zid.as_ref() == Some(&self.key)
            && rival.state != LinkState::Superseded
            && !(self.joining && joins(rival))
            && self.takes_over.is_some_and(|takes_over| {
                takes_over(held_link(
                    self.zid,
                    rival.dialled,
                    rival.state == LinkState::Established,
                ))
            })
    }

    /// What `rival`, whose place the link does not take, says of it.
    fn told_by(&self, rival: &LinkRow) -> Option<SecondLink> {
        if self.takes_place_of(rival) {
            return None;
        }
        let way = (self.dialled, self.joining);
        rival_says(self.ranks, rival, self.token, way, &self.key)
    }
}

/// A node's links to each remote node, from the moment the handshake names the remote until the
/// link is gone: the table behind [`LinkAdmission`], with no lock and no engine in it.
///
/// A node that listens and dials meets a node that does the same twice at once: it dials the
/// node it scouted while the node dials it. Two links to one node would deliver every
/// declaration and sample twice, so one is kept. Which one, and WHEN it is decided, is the
/// subject of this table, and it is written once here so that every engine that asks it (the
/// tokio runtime's nodes, the cooperative engine's face table) asks the same table.
///
/// # The rule
///
/// For the link being admitted, the other links to the same node that are still alive:
///
/// - One that is already ESTABLISHED keeps its place and the new link is refused, as a BGP
///   session that is Established is not replaced by a connection that collides with it
///   (RFC 4271 section 6.8). Upstream refuses only a second link that went the same way, an
///   inbound one past the one it holds from the peer
///   (`io/zenoh-transport/src/unicast/universal/transport.rs` @
///   `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`), and keeps one that went the
///   other way beside the first, in one transport, which a node of one face per zid cannot.
/// - One that is still in its HANDSHAKE and went the same way as the new link keeps its place:
///   the first reservation is kept.
/// - One that is still in its handshake and went the other way is two nodes that dialled each
///   other at the same moment. Each end sees the two reservations in an order of its own, so the
///   rule reads only what both ends read alike, the zids ([`judge_second_link_by`]): the link the
///   lower zid dialled is kept. A new link the rule keeps over the node's own dial, whose OpenSyn
///   is sent, WAITS for that dial's end where the engine asks for it again then
///   ([`LinkBook::wait_for_own_dials`]); elsewhere the dial is SUPERSEDED, which it learns at
///   [`LinkBook::confirm`] and closes on before it has declared anything.
///
/// # A peer that does not know the rule
///
/// Upstream's node asks none of this of its own dial: it answers every OpenSyn it has room for,
/// holds the link as established from there, and keeps two links that crossed in one transport. An
/// OpenSyn sent to it cannot be taken back. A dial closed after it, at the OpenAck, is a transport
/// that node had up and saw closed, the link it dialled itself with it
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `pub(crate) async fn del_link(&self, link: Link) -> ZResult<()> {`).
/// So the node's own dial is let end first and the peer's link is answered by how it ended: refused
/// as a second link is, before any OpenAck, where the peer took the dial, and admitted where the dial was
/// refused, closed or not answered in time. The peer sees one link established and none closed after.
/// Two nodes of this rule end as before: the one whose dial the rule keeps refuses the other's at
/// its OpenSyn, waiting for nothing, so the two never wait for each other.
///
/// Only a link whose acceptor admitted it and whose initiator confirmed it carries a declaration
/// in either direction, because the acceptor answers the OpenSyn it admitted and the initiator
/// sends nothing before the OpenAck it took. A link that either end refused therefore carries
/// none, which is why two nodes that dial each other at once end with one link and the
/// application of neither sees a declaration twice.
///
/// The acceptor's reservation is its admission: it sends the OpenAck next, and its link is
/// established from then on. The initiator's reservation (at the InitAck) is a claim that the
/// rival acceptor of the same node respects, and it is established at [`LinkBook::confirm`].
///
/// A node whose `link-takeover` is `package` admits a link taken off a port over the links it
/// holds to its node that its package answers it takes the place of, and supersedes them
/// (`LinkBook::take_over_links`, in a build that carries the capability): the node opened a new
/// session, its end of the held one gone with no word that reached this one.
///
/// A node whose `link-admission` policy is off judges none of this ([`LinkBook::judge_links`]):
/// each link is admitted as it comes, but the one its dial role dials, which is refused at its
/// InitAck where a link to the same node is established. The dial role dials for a session with
/// the node; one that stands is not dialled a second link, which a node that keeps one link to
/// each node would cut and the dial role dial again for as long as the session stood.
///
/// Whether or not it judges the links of one node, a link taken on an endpoint that states how many
/// it holds at once (`LinkBook::taken_on`, `link-capacity`) is refused where as many taken on it
/// are established, as one past the links the session holds is.
///
/// # Its rows
///
/// A table made with a bound reserves its rows when it is made, as many as the node may hold
/// links at once ([`admitted_links`], or the engine's own count of its links), and takes no
/// memory after: a link is admitted, superseded and let go in rows that never move. A link opened
/// while every row is held has none, and is refused when it asks, as a link past the node's faces
/// is.
///
/// A table made with no bound holds a row for every link opened, as upstream's table of
/// transports does: the node's bounds on its links are then the ones its loop holds, and the
/// table adds none of its own.
///
/// The rows are a table of the policy `P` ([`LinkBookRows`]): the heap's, reserved when the book is
/// made, or a span of the session's arena its plan laid out, which the book takes nothing of the
/// heap for.
#[cfg(feature = "alloc")]
#[derive(Debug)]
pub struct LinkBook<P: Storage = Heap> {
    /// The node's own zid in its sixteen-byte form, ranked as the bytes it was made of are
    /// (`zid_bytes`).
    local_zid: [u8; CREDENTIAL_ZID_BYTES],
    /// How two zids are ordered when two links in their handshakes cross: the node's
    /// `link-tie-order`, fixed when the table is made.
    order: LinkTieOrder,
    next_token: u64,
    /// The rows the table was made with: `links` never holds more, so a bounded table never
    /// grows. An unbounded one holds every link opened.
    rows: Quota,
    links: BoundedVec<LinkRow, { usize::MAX }, P>,
    /// Whether every link is judged by the rule above, the node's `link-admission` policy on;
    /// off, only the dial role's link is asked about, and refused by an established link to its
    /// node alone ([`Self::judge_links`]).
    judges: bool,
    /// Whether a link the rule keeps over a dial of this node still in its handshake waits for the
    /// dial's end ([`Self::wait_for_own_dials`]).
    waits: bool,
    /// Whether a link taken off a port takes the place of each link held to the same node: the
    /// answer of the node's package where its `link-takeover` is `package`, else none
    /// ([`Self::take_over_links`]).
    #[cfg(feature = "carries-link-takeover")]
    takes_over: Option<TakesOver>,
}

/// The rows of a [`LinkBook`], none holding a link yet, and how many links they hold at most: a
/// table of the policy `P`, the heap's ([`Self::reserved`]) or a span an arena's plan laid out
/// ([`Self::laid`]).
#[cfg(feature = "alloc")]
pub struct LinkBookRows<P: Storage = Heap> {
    most: Quota,
    links: BoundedVec<LinkRow, { usize::MAX }, P>,
}

#[cfg(feature = "alloc")]
impl LinkBookRows<Heap> {
    /// A row of the heap reserved for each of the `rows` links the node may hold at once, or none
    /// reserved and none refused when `rows` is no bound.
    pub fn reserved(rows: Quota) -> Self {
        let mut links = alloc::vec::Vec::new();
        links.reserve_exact(rows.most().unwrap_or(0));
        Self::over(rows, links)
    }

    /// [`Self::reserved`], or `None` when the heap refuses the rows: what an engine that answers a
    /// full heap at its open with a refusal makes.
    pub fn try_reserved(rows: Quota) -> Option<Self> {
        let mut links = alloc::vec::Vec::new();
        links.try_reserve_exact(rows.most().unwrap_or(0)).ok()?;
        Some(Self::over(rows, links))
    }

    /// The rows of `links`, the heap's room for them, for at most `rows` links.
    fn over(rows: Quota, links: alloc::vec::Vec<LinkRow>) -> Self {
        Self {
            most: rows,
            links: BoundedVec::from_heap(links),
        }
    }
}

#[cfg(feature = "alloc")]
impl LinkBookRows<Lent> {
    /// The `rows` rows at `at` of `laid`, where the arena's plan laid them out, each of
    /// [`LinkBook::row_bytes`] on an arena's alignment: the book takes nothing of the heap, and a
    /// link opened while every row is held has none.
    pub fn laid(laid: &Laid, at: At, rows: usize) -> Self {
        Self {
            most: Quota::at_most(rows),
            links: laid.table(at, rows),
        }
    }
}

#[cfg(feature = "alloc")]
impl LinkBook {
    /// The table of the node `local_zid`, whose two crossing links are judged by `order`, the
    /// `link-tie-order` of the node's snapshot, with a row reserved for each of the `rows` links
    /// the node may hold at once, or none reserved and none refused when `rows` is no bound.
    pub fn with_order(local_zid: &[u8], order: LinkTieOrder, rows: Quota) -> Self {
        Self::over(local_zid, order, LinkBookRows::reserved(rows))
    }

    /// [`Self::with_order`], or `None` when the heap refuses the rows: what an engine that answers
    /// a full heap at its open with a refusal makes.
    pub fn try_with_order(local_zid: &[u8], order: LinkTieOrder, rows: Quota) -> Option<Self> {
        LinkBookRows::try_reserved(rows).map(|rows| Self::over(local_zid, order, rows))
    }

    /// The bytes each row of the table takes.
    pub const fn row_bytes() -> usize {
        core::mem::size_of::<LinkRow>()
    }

    /// Whether `token` is one [`Self::open`] gave a link it had a row for, and not the token of
    /// a link opened while every row was held.
    pub const fn has_row(token: u64) -> bool {
        token != NO_ROW
    }
}

#[cfg(feature = "alloc")]
impl<P: SeqsGrow> LinkBook<P> {
    /// The table of the node `local_zid`, whose two crossing links are judged by `order`, the
    /// `link-tie-order` of the node's snapshot, holding its links in `rows`.
    pub fn over(local_zid: &[u8], order: LinkTieOrder, rows: LinkBookRows<P>) -> Self {
        Self {
            local_zid: zid_bytes(local_zid),
            order,
            next_token: 1,
            rows: rows.most,
            links: rows.links,
            judges: true,
            waits: false,
            #[cfg(feature = "carries-link-takeover")]
            takes_over: None,
        }
    }

    /// Judge every link by the rule above where `judges`, the node's `link-admission` policy;
    /// otherwise each link is admitted as it comes, as each link zenoh-pico's peer accepts or
    /// dials is a peer of its own, but the dial role's, which yields to an established link to the
    /// node it reaches ([`Self::open_dial_role`]). A table judges every link until told.
    pub fn judge_links(&mut self, judges: bool) {
        self.judges = judges;
    }

    /// Have a link the rule keeps over a dial of this node still in its handshake wait for the
    /// dial's end where `waits`, in place of superseding the dial: the peer may have taken the
    /// dial's OpenSyn already (the table's own documentation). Stated by an engine that asks the
    /// table for each link that waits ([`Self::waits`]) again once a dial of the node ended or was
    /// confirmed; a table whose engine asks once supersedes, as it does until told.
    pub fn wait_for_own_dials(&mut self, waits: bool) {
        self.waits = waits;
    }

    /// Have a link taken off a port take the place of each link held to the same node that
    /// `takes_over` answers it does, the node's `link-takeover` ([`takeover`]): where the table
    /// judges every link, those are no rivals of it, and are superseded once it is admitted
    /// ([`Self::reserve`]), their faces ended by the engine as the new link comes up. A link the
    /// multilink extension joins to the new one is not asked of. A table takes nothing over until
    /// told.
    #[cfg(feature = "carries-link-takeover")]
    pub fn take_over_links(&mut self, takes_over: Option<TakesOver>) {
        self.takes_over = takes_over;
    }

    /// See [`LinkAdmission::open`]. A link opened while every row is held is given a token of no
    /// row, which [`Self::reserve`] and [`Self::confirm`] refuse. A bounded table writes the row in
    /// the room it was made with, never past it, and is not grown here; a table of the heap with no
    /// bound grows by the row, and gives no row when the heap refuses it.
    pub fn open(&mut self, dialled: bool) -> u64 {
        self.open_row(dialled, false)
    }

    /// See [`LinkAdmission::open_dial_role`]: a dialled link that yields to an established link
    /// to its node, whether or not the table judges every link.
    pub fn open_dial_role(&mut self) -> u64 {
        self.open_row(true, true)
    }

    /// The row of a link `dialled` (or not) that `yields` (or not), as [`Self::open`] writes it.
    fn open_row(&mut self, dialled: bool, yields: bool) -> u64 {
        if !self.rows.admits(self.links.len().saturating_add(1)) {
            return NO_ROW;
        }
        let token = self.next_token;
        let written = self.links.push_with(|| LinkRow {
            token,
            dialled,
            yields,
            zid: None,
            state: LinkState::Handshaking,
            #[cfg(feature = "transport-multilink")]
            joins: false,
            #[cfg(feature = "link-capacity")]
            taken_on: None,
        });
        if !written {
            return NO_ROW;
        }
        self.next_token = self.next_token.wrapping_add(1).max(1);
        token
    }

    /// The row of the link `token`.
    fn row_mut(&mut self, token: u64) -> Option<&mut LinkRow> {
        self.links.iter_mut().find(|link| link.token == token)
    }

    /// See [`LinkAdmission::taken_on`].
    #[cfg(feature = "link-capacity")]
    pub fn taken_on(&mut self, token: u64, port: u8, most: u16) {
        if let Some(link) = self.row_mut(token) {
            link.taken_on = Some(PortCapacity {
                port,
                most,
                refused: false,
            });
        }
    }

    /// See [`LinkAdmission::port_refused`].
    #[cfg(feature = "link-capacity")]
    pub fn port_refused(&self, token: u64) -> Option<PortFull> {
        let on = self
            .links
            .iter()
            .find(|link| link.token == token)?
            .taken_on?;
        on.refused.then_some(PortFull {
            port: on.port,
            most: on.most,
        })
    }

    /// See [`LinkAdmission::arrives`]. Refused for the node where that is held by another link, as
    /// [`Self::reserve`] has it.
    #[cfg(feature = "link-capacity")]
    pub fn arrives(&mut self, token: u64, remote_zid: &[u8], joining: bool) -> bool {
        let Some(key) = row_key(remote_zid) else {
            return true;
        };
        let judged = self
            .judges
            .then(|| self.judged(token, remote_zid, key, (false, joining)));
        let leaves = |held: &LinkRow| {
            judged
                .as_ref()
                .is_some_and(|link| link.takes_place_of(held))
        };
        if !self.port_is_full(token, leaves) {
            return true;
        }
        if !judged.is_some_and(|link| self.holds_node(&link)) {
            self.refuse_for_port(token);
        }
        false
    }

    /// The link `token` is refused for the count of the endpoint it was taken on.
    #[cfg(feature = "link-capacity")]
    fn refuse_for_port(&mut self, token: u64) {
        if let Some(on) = self.row_mut(token).and_then(|link| link.taken_on.as_mut()) {
            on.refused = true;
        }
    }

    /// Whether the endpoint the link `token` was taken on holds as many links beside it as it
    /// states, those that `leave` for it not counted. One still in its handshake is not either: a
    /// peer that never ends its own keeps no other out.
    #[cfg(feature = "link-capacity")]
    fn port_is_full(&self, token: u64, leaves: impl Fn(&LinkRow) -> bool) -> bool {
        let Some(on) = self
            .links
            .iter()
            .find(|link| link.token == token)
            .and_then(|link| link.taken_on)
        else {
            return false;
        };
        let standing = self.links.iter().filter(|held| {
            held.token != token
                && held.state == LinkState::Established
                && held.taken_on.is_some_and(|held| held.port == on.port)
                && !leaves(held)
        });
        standing.count() >= usize::from(on.most)
    }

    /// See [`LinkAdmission::waits`]: a link taken off a port that has named its node and is
    /// neither let through nor refused.
    pub fn waits(&self, token: u64) -> bool {
        self.links.iter().any(|link| {
            link.token == token
                && !link.dialled
                && link.zid.is_some()
                && link.state == LinkState::Handshaking
        })
    }

    /// The link `token` to the node `zid` keyed `key`, as the table judges it against the others:
    /// `way` says whether this node dialled it and whether it ran the multilink extension.
    fn judged<'z>(
        &self,
        token: u64,
        zid: &'z [u8],
        key: [u8; CREDENTIAL_ZID_BYTES],
        (dialled, joining): (bool, bool),
    ) -> Judged<'z> {
        #[cfg(feature = "carries-link-takeover")]
        let takes_over = self.takes_over.filter(|_| !dialled);
        #[cfg(not(feature = "carries-link-takeover"))]
        let takes_over = None;
        Judged {
            token,
            dialled,
            joining,
            zid,
            key,
            ranks: Ranks::of(self.order, &self.local_zid, zid),
            takes_over,
        }
    }

    /// Whether another link of the node refuses the link `judged` its own.
    fn holds_node(&self, judged: &Judged<'_>) -> bool {
        self.links
            .iter()
            .any(|rival| judged.told_by(rival) == Some(SecondLink::Refuse))
    }

    /// See [`LinkAdmission::reserve`].
    pub fn reserve(&mut self, token: u64, remote_zid: &[u8]) -> bool {
        // A link with no row has no place to hold a node in.
        if token == NO_ROW {
            return false;
        }
        // A link that names no node cannot collide with another.
        if remote_zid.is_empty() {
            return true;
        }
        let Some((way, yields)) = self
            .links
            .iter()
            .find(|link| link.token == token)
            .map(|link| ((link.dialled, joins(link)), link.yields))
        else {
            return true;
        };
        let dialled = way.0;
        let Some(key) = row_key(remote_zid) else {
            return true;
        };
        if self.judges {
            let judged = self.judged(token, remote_zid, key, way);
            // Every rival is read before any is superseded: a link that is refused changes
            // nothing.
            let refused = self.holds_node(&judged);
            #[cfg(feature = "link-capacity")]
            let refused =
                if !refused && self.port_is_full(token, |held| judged.takes_place_of(held)) {
                    self.refuse_for_port(token);
                    true
                } else {
                    refused
                };
            if refused {
                // A link that waited is refused by the dial it waited for, and waits no more.
                if let Some(link) = self.row_mut(token) {
                    link.zid = None;
                }
                return false;
            }
            if self.waits
                && self
                    .links
                    .iter()
                    .any(|rival| judged.told_by(rival) == Some(SecondLink::Replace))
            {
                if let Some(link) = self.row_mut(token) {
                    link.zid = Some(key);
                }
                return false;
            }
            for rival in self.links.iter_mut() {
                if judged.takes_place_of(rival)
                    || judged.told_by(rival) == Some(SecondLink::Replace)
                {
                    rival.state = LinkState::Superseded;
                }
            }
        } else if yields
            && self.links.iter().any(|held| {
                held.token != token
                    && held.zid.as_ref() == Some(&key)
                    && held.state == LinkState::Established
                    // A link of the session the multilink extension joins holds no rival.
                    && !(way.1 && joins(held))
            })
        {
            return false;
        }
        #[cfg(feature = "link-capacity")]
        if !self.judges && self.port_is_full(token, |_| false) {
            self.refuse_for_port(token);
            return false;
        }
        if let Some(link) = self.row_mut(token) {
            link.zid = Some(key);
            // An acceptor sends its OpenAck next: from here the link is established at its end.
            link.state = if dialled {
                LinkState::Handshaking
            } else {
                LinkState::Established
            };
        }
        true
    }

    /// See [`LinkAdmission::reserve_joining`]: the link is told it ran the extension, then
    /// reserved.
    #[cfg(feature = "transport-multilink")]
    pub fn reserve_joining(&mut self, token: u64, remote_zid: &[u8]) -> bool {
        if let Some(link) = self.row_mut(token) {
            link.joins = true;
        }
        self.reserve(token, remote_zid)
    }

    /// See [`LinkAdmission::confirm`].
    pub fn confirm(&mut self, token: u64) -> bool {
        if token == NO_ROW {
            return false;
        }
        match self.row_mut(token) {
            None => true,
            // A link that was never reserved names no node: nothing to confirm against.
            Some(link) if link.zid.is_none() => true,
            Some(link) if link.state == LinkState::Superseded => false,
            Some(link) => {
                link.state = LinkState::Established;
                true
            }
        }
    }

    /// See [`LinkAdmission::release`].
    pub fn release(&mut self, token: u64) {
        if let Some(at) = self.links.iter().position(|link| link.token == token) {
            self.links.remove(at);
        }
    }

    /// How many links the table holds, in every state.
    pub fn len(&self) -> usize {
        self.links.len()
    }

    /// Whether the table holds no link.
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// How many links the table holds at most: the rows it was made with, or no bound.
    pub fn rows(&self) -> Quota {
        self.rows
    }
}

/// A node's [`LinkAdmission`]: a [`LinkBook`] behind the lock the runtime `R` lends the session.
/// One per node, shared as an `Arc` by every loop that opens a link of it.
///
/// The lock is the runtime's own (`Runtime::Mutex`), so the tokio runtime's nodes take a
/// `std::sync::Mutex` and the cooperative engine the cell it lends its sessions, and the table
/// is the same in both. Its rows are of the policy `P`, as the book's are.
#[cfg(feature = "alloc")]
pub struct LinkRegistry<R: Runtime, P: Storage = Heap>
where
    LinkBook<P>: Send + 'static,
{
    book: R::Mutex<LinkBook<P>>,
}

#[cfg(feature = "alloc")]
impl<R: Runtime> LinkRegistry<R> {
    /// The admission of the node `local_zid`, judging crossing links by `order`, the
    /// `link-tie-order` of the node's snapshot, with a row reserved for each of the `rows` links
    /// the node may hold at once, or with no bound of its own ([`LinkBook::with_order`]).
    pub fn with_order(local_zid: &[u8], order: LinkTieOrder, rows: Quota) -> Self {
        Self {
            book: R::new_mutex(LinkBook::with_order(local_zid, order, rows)),
        }
    }

    /// [`Self::with_order`], or `None` when the heap refuses the rows
    /// ([`LinkBook::try_with_order`]).
    pub fn try_with_order(local_zid: &[u8], order: LinkTieOrder, rows: Quota) -> Option<Self> {
        LinkBook::try_with_order(local_zid, order, rows).map(|book| Self {
            book: R::new_mutex(book),
        })
    }
}

#[cfg(feature = "alloc")]
impl<R: Runtime, P: SeqsGrow> LinkRegistry<R, P>
where
    LinkBook<P>: Send + 'static,
{
    /// The admission of the node `local_zid`, judging crossing links by `order`, the
    /// `link-tie-order` of the node's snapshot, holding its links in `rows` ([`LinkBook::over`]).
    pub fn over(local_zid: &[u8], order: LinkTieOrder, rows: LinkBookRows<P>) -> Self {
        Self {
            book: R::new_mutex(LinkBook::over(local_zid, order, rows)),
        }
    }

    /// The admission judging every link where `judges`, the node's `link-admission` policy, and
    /// otherwise asking only the dial role's link ([`LinkBook::judge_links`]).
    pub fn judging(self, judges: bool) -> Self {
        R::with_mutex_mut(&self.book, |book| book.judge_links(judges));
        self
    }

    /// The admission with a link the rule keeps over a dial of this node waiting for the dial's end
    /// ([`LinkBook::wait_for_own_dials`]): of an engine that asks for it again then.
    pub fn waiting_for_own_dials(self) -> Self {
        R::with_mutex_mut(&self.book, |book| book.wait_for_own_dials(true));
        self
    }

    /// The admission with a link taken off a port taking the place of each link held to the same
    /// node that `takes_over` answers it does, the node's `link-takeover`
    /// ([`LinkBook::take_over_links`]).
    #[cfg(feature = "carries-link-takeover")]
    pub fn taking_over(self, takes_over: Option<TakesOver>) -> Self {
        R::with_mutex_mut(&self.book, |book| book.take_over_links(takes_over));
        self
    }

    /// How many links the table holds, in every state.
    pub fn len(&self) -> usize {
        R::with_mutex_mut(&self.book, |book| book.len())
    }

    /// Whether the table holds no link.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(feature = "alloc")]
impl<R: Runtime, P: SeqsGrow> core::fmt::Debug for LinkRegistry<R, P>
where
    LinkBook<P>: Send + 'static,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LinkRegistry")
            .field("links", &self.len())
            .finish()
    }
}

#[cfg(feature = "alloc")]
impl<R: Runtime, P: SeqsGrow> LinkAdmission for LinkRegistry<R, P>
where
    LinkBook<P>: Send + 'static,
{
    fn open(&self, dialled: bool) -> u64 {
        R::with_mutex_mut(&self.book, |book| book.open(dialled))
    }

    fn open_dial_role(&self) -> u64 {
        R::with_mutex_mut(&self.book, |book| book.open_dial_role())
    }

    fn reserve(&self, token: u64, remote_zid: &[u8]) -> bool {
        R::with_mutex_mut(&self.book, |book| book.reserve(token, remote_zid))
    }

    #[cfg(feature = "transport-multilink")]
    fn reserve_joining(&self, token: u64, remote_zid: &[u8]) -> bool {
        R::with_mutex_mut(&self.book, |book| book.reserve_joining(token, remote_zid))
    }

    fn confirm(&self, token: u64) -> bool {
        R::with_mutex_mut(&self.book, |book| book.confirm(token))
    }

    fn release(&self, token: u64) {
        R::with_mutex_mut(&self.book, |book| book.release(token));
    }

    fn has_row(&self, token: u64) -> bool {
        LinkBook::has_row(token)
    }

    fn waits(&self, token: u64) -> bool {
        R::with_mutex_mut(&self.book, |book| book.waits(token))
    }

    #[cfg(feature = "link-capacity")]
    fn taken_on(&self, token: u64, port: u8, most: u16) {
        R::with_mutex_mut(&self.book, |book| book.taken_on(token, port, most));
    }

    #[cfg(feature = "link-capacity")]
    fn arrives(&self, token: u64, remote_zid: &[u8], joining: bool) -> bool {
        R::with_mutex_mut(&self.book, |book| book.arrives(token, remote_zid, joining))
    }

    #[cfg(feature = "link-capacity")]
    fn port_refused(&self, token: u64) -> Option<PortFull> {
        R::with_mutex_mut(&self.book, |book| book.port_refused(token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::SessionPolicy;

    /// The order of the build defaults, which is what a node that selected none judges by.
    const DEFAULT_ORDER: LinkTieOrder = SessionPolicy::defaults().link_tie_order();

    /// Two nodes `a` and `b` and two links between them, `x` dialled by `a` and `y` by `b`. Each
    /// end decides when its second link comes up; `first_at_a` and `first_at_b` say which of the
    /// two links completed first at that end. The link each end keeps is named by who dialled it.
    fn kept_at(first_is_x: bool, local: &[u8], remote: &[u8], local_dialled_x: bool) -> bool {
        // At this end, link x is `dialled` when this end is the one that dialled it.
        let x_dialled_here = local_dialled_x;
        let (held_dialled, new_dialled) = if first_is_x {
            (x_dialled_here, !x_dialled_here)
        } else {
            (!x_dialled_here, x_dialled_here)
        };
        match judge_second_link_by(DEFAULT_ORDER, held_dialled, new_dialled, local, remote) {
            // The new link is `y` when the first was `x`.
            SecondLink::Replace => !first_is_x,
            SecondLink::Refuse => first_is_x,
        }
    }

    #[test]
    fn two_links_that_went_the_same_way_keep_the_first() {
        for dialled in [true, false] {
            for (local, remote) in [([1u8], [2u8]), ([2], [1])] {
                assert_eq!(
                    judge_second_link_by(DEFAULT_ORDER, dialled, dialled, &local, &remote),
                    SecondLink::Refuse,
                    "the first up stays whichever zid is lower"
                );
            }
        }
    }

    #[test]
    fn both_ends_keep_the_same_link_whichever_completed_first_at_each() {
        // `a` dialled `x` and `b` dialled `y`. The zids are spelled the way they arrive (trimmed
        // and padded), so the order is read from the value, not the bytes.
        let zids: [(&[u8], &[u8]); 4] = [
            (&[0x10], &[0xa0]),
            (&[0xa0], &[0x10]),
            (&[0x01], &[0x01, 0x01]),
            (&[0x00, 0x01], &[0xff]),
        ];
        for (a, b) in zids {
            for first_at_a_is_x in [true, false] {
                for first_at_b_is_x in [true, false] {
                    // True when the end keeps `x`.
                    let a_keeps_x = kept_at(first_at_a_is_x, a, b, true);
                    let b_keeps_x = kept_at(first_at_b_is_x, b, a, false);
                    assert_eq!(
                        a_keeps_x, b_keeps_x,
                        "a={a:?} b={b:?} first at a {first_at_a_is_x} first at b {first_at_b_is_x}: \
                         the two ends keep different links"
                    );
                }
            }
        }
    }

    #[test]
    fn the_link_the_lower_zid_dialled_is_the_one_kept() {
        // `a` has the lower zid and dialled `x`: every ordering keeps `x`.
        for first_is_x in [true, false] {
            assert!(kept_at(first_is_x, &[0x10], &[0xa0], true));
            assert!(kept_at(first_is_x, &[0xa0], &[0x10], false));
        }
        // And with `b` the lower one, `y` is kept.
        for first_is_x in [true, false] {
            assert!(!kept_at(first_is_x, &[0xa0], &[0x10], true));
            assert!(!kept_at(first_is_x, &[0x10], &[0xa0], false));
        }
    }

    /// Two zids that a number and a comparison from the first byte rank oppositely: `[0x01, 0x02]`
    /// is the number 0x0201 and `[0x02]` the number 0x02, so by number the second is lower, but
    /// from the first byte the first is. The second spelling is trimmed, as the wire trims trailing
    /// zeros.
    const BY_NUMBER_HIGHER: &[u8] = &[0x01, 0x02];
    const BY_NUMBER_LOWER: &[u8] = &[0x02];

    /// Whether the node `local` keeps the link it dialled when `remote` dialled it at the same
    /// moment, the dialled link being the held one.
    fn keeps_its_own_dial(order: LinkTieOrder, local: &[u8], remote: &[u8]) -> bool {
        judge_second_link_by(order, true, false, local, remote) == SecondLink::Refuse
    }

    #[test]
    fn zid_number_keeps_the_link_of_the_zid_that_is_the_lower_number() {
        let order = LinkTieOrder::ZidNumber;
        assert_eq!(order.id(), "zid-number");
        assert!(keeps_its_own_dial(order, BY_NUMBER_LOWER, BY_NUMBER_HIGHER));
        assert!(!keeps_its_own_dial(
            order,
            BY_NUMBER_HIGHER,
            BY_NUMBER_LOWER
        ));
    }

    /// Two zids whose ranks agree in their high half are ordered by their low half, and two that
    /// differ in it by the high half alone, whatever their low halves say. Turned red by halves
    /// compared low first, or by a low half read where the high halves differ.
    #[test]
    fn ranks_compare_the_high_half_first() {
        let order = LinkTieOrder::ZidNumber;
        // By number the first byte is the lowest of the low half and the ninth the lowest of the
        // high half.
        let a: [u8; 9] = [2, 0, 0, 0, 0, 0, 0, 0, 1];
        let b: [u8; 9] = [1, 0, 0, 0, 0, 0, 0, 0, 1];
        let c: [u8; 9] = [1, 0, 0, 0, 0, 0, 0, 0, 2];
        assert!(
            keeps_its_own_dial(order, &b, &a),
            "high halves equal: low 1 < low 2"
        );
        assert!(!keeps_its_own_dial(order, &a, &b));
        assert!(
            keeps_its_own_dial(order, &a, &c),
            "high 1 < high 2, though the low halves are 2 and 1"
        );
        assert!(!keeps_its_own_dial(order, &c, &a));
    }

    /// A package whose order is the comparison of two zids' bytes from the first.
    struct FromTheFirstByte;
    impl Package for FromTheFirstByte {
        const FACE_MAJOR: u16 = wz_package_face::MAJOR;
        const FACE_REVISION: u32 = wz_package_face::REVISION;
        const ZID_ORDER: Option<wz_package_face::ZidOrder> =
            Some(|own, remote| own.bytes().cmp(remote.bytes()));
    }

    /// The ranks of `local` and `remote` under `order` in a build that links `P`, as the order they
    /// stand in.
    fn ranked<P: Package>(order: LinkTieOrder, local: &[u8], remote: &[u8]) -> Ordering {
        let ranks = Ranks::by::<P>(order, local, remote);
        (ranks.local_high, ranks.local_low).cmp(&(ranks.remote_high, ranks.remote_low))
    }

    /// Under `package` the zids stand as the package's item orders them, at each end the reverse of
    /// the other, and every spelling of a zid alike. Turned red by an answer ranked the wrong way
    /// round, by the number read under `package`, or by the item handed the wire's trimmed bytes.
    #[test]
    fn package_ranks_two_zids_as_the_packages_item_orders_them() {
        type Linked = FromTheFirstByte;
        let order = LinkTieOrder::Package;
        assert_eq!(order.id(), "package");
        assert_eq!(
            ranked::<Linked>(order, BY_NUMBER_HIGHER, BY_NUMBER_LOWER),
            Ordering::Less
        );
        assert_eq!(
            ranked::<Linked>(order, BY_NUMBER_LOWER, BY_NUMBER_HIGHER),
            Ordering::Greater
        );
        // One zid spelled with the zeros the wire trims and without them.
        assert_eq!(
            ranked::<Linked>(order, &[0x02, 0x00, 0x00], BY_NUMBER_LOWER),
            Ordering::Equal
        );
        // Bytes that spell no zid are its zeros, below every zid in this order.
        assert_eq!(
            ranked::<Linked>(order, &[], BY_NUMBER_HIGHER),
            Ordering::Less
        );
    }

    /// The package's item is asked for by the value alone: a session at `zid-number` in a build
    /// that links one reads the number, and so does a build whose package states no order.
    #[test]
    fn the_packages_order_is_read_for_the_value_package_alone() {
        let number = Ordering::Greater;
        assert_eq!(
            ranked::<FromTheFirstByte>(LinkTieOrder::ZidNumber, BY_NUMBER_HIGHER, BY_NUMBER_LOWER),
            number
        );
        for order in [LinkTieOrder::ZidNumber, LinkTieOrder::Package] {
            assert_eq!(
                ranked::<wz_package_slot::Selected>(order, BY_NUMBER_HIGHER, BY_NUMBER_LOWER),
                number,
                "{}",
                order.id()
            );
        }
    }
}

/// The table's own rules, one node's table at a time, and the two nodes' tables together over every
/// order their handshakes can interleave in.
// `test` in an attribute of its own: cargo-mutants (docs/mutation-testing.md) reads `cfg(test)` as
// code that is not to be mutated, and no `cfg(all(test, ..))`.
#[cfg(test)]
#[cfg(feature = "alloc")]
mod book_tests {
    use super::*;
    use crate::policy::SessionPolicy;
    use alloc::vec::Vec;

    const LOW: [u8; 2] = [0x01, 0x00];
    const HIGH: [u8; 2] = [0x02, 0x00];

    /// The rows a test's table reserves: more than any test below holds at once.
    const ROWS: usize = 8;

    /// The table of the node `local_zid` under the order of the build defaults, which is what a
    /// node that selected none holds.
    fn book(local_zid: &[u8]) -> LinkBook {
        LinkBook::with_order(
            local_zid,
            SessionPolicy::defaults().link_tie_order(),
            Quota::at_most(ROWS),
        )
    }

    #[test]
    fn a_link_with_no_rival_is_admitted_and_confirmed() {
        let mut node = book(&LOW);
        let link = node.open(true);
        assert!(node.reserve(link, &HIGH));
        assert!(node.confirm(link));
    }

    #[test]
    fn a_link_that_names_no_node_is_admitted() {
        let mut node = book(&LOW);
        let link = node.open(false);
        assert!(node.reserve(link, &[]));
        assert!(node.confirm(link));
    }

    #[test]
    fn an_established_link_keeps_its_place_whichever_way_the_new_one_went() {
        for new_dialled in [true, false] {
            for held_dialled in [true, false] {
                let mut node = book(&LOW);
                let held = node.open(held_dialled);
                assert!(node.reserve(held, &HIGH));
                assert!(node.confirm(held));
                let new = node.open(new_dialled);
                assert!(
                    !node.reserve(new, &HIGH),
                    "held dialled={held_dialled}, new dialled={new_dialled}: the established link stays"
                );
            }
        }
    }

    /// A link taken on `port`, which holds `most` at once.
    #[cfg(feature = "link-capacity")]
    fn taken(node: &mut LinkBook, port: u8, most: u16) -> u64 {
        let link = node.open(false);
        node.taken_on(link, port, most);
        link
    }

    /// A port holds as many links as its endpoint states, whether or not the table judges two links
    /// of one node: the link past them is refused for good, waiting for nothing, until one of them
    /// goes. A link counts once it is admitted and not while its handshake runs, and neither
    /// another port's links, one of a port that states no count, nor a dialled one counts. Turned
    /// red by a count that takes in a handshake or another port, one kept for a link that went, or
    /// one read in one of the two tables alone (`LinkBook::port_is_full`).
    #[cfg(feature = "link-capacity")]
    #[test]
    fn a_port_holds_as_many_links_as_its_endpoint_states() {
        for judges in [true, false] {
            let mut node = book(&[0x10]);
            node.judge_links(judges);
            let others = [node.open(false), node.open(true), taken(&mut node, 1, 1)];
            for (link, zid) in others.into_iter().zip([0x21u8, 0x22, 0x23]) {
                assert!(node.reserve(link, &[zid]) && node.confirm(link), "{judges}");
            }
            let [first, second, past] = [(); 3].map(|()| taken(&mut node, 0, 2));
            assert!(node.reserve(first, &[0x01]), "{judges}");
            assert!(node.reserve(second, &[0x02]), "{judges}: one stands");
            assert!(!node.reserve(past, &[0x03]), "{judges}: two stand");
            assert!(!node.waits(past), "{judges}: refused for good");
            node.release(past);
            let next = taken(&mut node, 0, 2);
            node.release(first);
            assert!(node.reserve(next, &[0x03]), "{judges}: one went");
        }
    }

    /// A link refused is told apart by what refused it: the count of its port, or the link the node
    /// holds to its node, which is the reason where both stand against it. The CONTROLs are a link
    /// admitted and one of a port that states no count. Turned red by a port's refusal not kept
    /// (`LinkBook::refuse_for_port`), or one told of a second link to a node held.
    #[cfg(feature = "link-capacity")]
    #[test]
    fn a_link_its_port_refused_is_told_from_a_second_link_to_a_node() {
        for judges in [true, false] {
            let mut node = book(&[0x10]);
            node.judge_links(judges);
            let held = taken(&mut node, 0, 1);
            assert!(node.reserve(held, &[0x01]), "{judges}");
            assert_eq!(node.port_refused(held), None, "CONTROL: {judges}: admitted");
            let past = taken(&mut node, 0, 1);
            assert!(!node.reserve(past, &[0x02]), "{judges}");
            assert_eq!(
                node.port_refused(past),
                Some(PortFull { port: 0, most: 1 }),
                "{judges}: past the count"
            );
        }
        let mut node = book(&[0x10]);
        let held = taken(&mut node, 0, 1);
        assert!(node.reserve(held, &[0x01]));
        for second in [taken(&mut node, 0, 1), node.open(false)] {
            assert!(!node.reserve(second, &[0x01]));
            assert_eq!(node.port_refused(second), None, "the node is held");
        }
    }

    /// A link to a full port is refused as it names its node, before it has an answer, and for the
    /// reason [`LinkBook::reserve`] refuses it by, which stays for the port that fills behind the
    /// answer: two links in their handshakes are both let on, and the second is refused at its end.
    /// Letting a link on reserves nothing for it. A link of an endpoint that states no count is let
    /// on, the CONTROL. Turned red by a port asked at the OpenSyn alone, or an arrival that counts.
    #[cfg(feature = "link-capacity")]
    #[test]
    fn a_link_to_a_full_port_is_refused_as_it_names_its_node() {
        for judges in [true, false] {
            let mut node = book(&[0x10]);
            node.judge_links(judges);
            let [first, beside] = [(); 2].map(|()| taken(&mut node, 0, 1));
            assert!(node.arrives(first, &[0x01], false), "{judges}: empty");
            assert!(
                node.arrives(beside, &[0x02], false),
                "{judges}: none stands"
            );
            assert!(node.reserve(first, &[0x01]), "{judges}");
            assert!(!node.reserve(beside, &[0x02]), "{judges}: filled meanwhile");
            assert!(node.port_refused(beside).is_some(), "{judges}");
            for (zid, by_port) in [([0x03], true), ([0x01], !judges)] {
                let past = taken(&mut node, 0, 1);
                assert!(!node.arrives(past, &zid, false), "{judges}: full");
                assert!(!node.waits(past), "{judges}: refused for good");
                assert_eq!(
                    node.port_refused(past).is_some(),
                    by_port,
                    "{judges}, {zid:?}"
                );
            }
            let uncounted = node.open(false);
            assert!(node.arrives(uncounted, &[0x04], false), "CONTROL: {judges}");
            node.release(first);
            let next = taken(&mut node, 0, 1);
            assert!(node.arrives(next, &[0x03], false), "{judges}: one went");
        }
    }

    /// A link the table would have wait for this node's own dial is refused at once by a full port,
    /// which its wait would not empty; with room it waits, the CONTROL. Turned red by a table that
    /// asks the port only of a link it admits.
    #[cfg(feature = "link-capacity")]
    #[test]
    fn a_full_port_refuses_a_link_that_would_wait_for_a_dial() {
        for (most, waits) in [(1, false), (2, true)] {
            let mut node = book(&HIGH);
            node.wait_for_own_dials(true);
            let held = taken(&mut node, 0, most);
            assert!(node.reserve(held, &[0x07]));
            let dial = node.open(true);
            assert!(node.reserve(dial, &LOW));
            let crossing = taken(&mut node, 0, most);
            assert!(!node.reserve(crossing, &LOW), "at most {most}");
            assert_eq!(node.waits(crossing), waits, "at most {most}");
        }
    }

    /// A link that takes the place of the one held to its node takes its place on the port too, and
    /// the superseded one counts there no more. Turned red by a port that counts the link the new
    /// one replaces.
    #[cfg(all(feature = "link-capacity", feature = "carries-link-takeover"))]
    #[test]
    fn a_link_that_takes_over_takes_the_held_ones_place_on_a_full_port() {
        let mut node = book(&LOW);
        node.take_over_links(Some(every_held));
        let held = taken(&mut node, 0, 1);
        assert!(node.reserve(held, &HIGH));
        let new = taken(&mut node, 0, 1);
        assert!(node.arrives(new, &HIGH, false), "its InitSyn too");
        assert!(node.reserve(new, &HIGH));
        let past = taken(&mut node, 0, 1);
        assert!(!node.reserve(past, &[0x03]), "CONTROL: another node's");
    }

    /// What retire-held was: the held link taken off a port and established is taken over.
    fn retire_held(held: HeldLink) -> bool {
        !held.dialled() && held.established()
    }

    /// Takes the place of every link held to the node.
    #[cfg(feature = "carries-link-takeover")]
    fn every_held(_: HeldLink) -> bool {
        true
    }

    /// Takes the place of a link to any node but `HIGH`.
    #[cfg(feature = "carries-link-takeover")]
    fn not_high(held: HeldLink) -> bool {
        *held.zid() != Zid::new(zid_bytes(&HIGH))
    }

    /// Where the table takes over, a link taken off a port is admitted over each link held to its
    /// node that the package answers it takes the place of, which is superseded, the package handed
    /// the held link as it is. Refused as before, superseding nothing: a new link this node dialled,
    /// whatever the package answers; a new link taken off a port where the node holds an
    /// established link it dialled that the package leaves; and, the CONTROLs, every new link of a
    /// table that takes nothing over, or whose package answers no link to the node. Turned red by a
    /// reserve that reads no takeover, one that hands the package another node's zid or another
    /// link's way, or one that supersedes a link before another refuses the new one.
    #[cfg(feature = "carries-link-takeover")]
    #[test]
    fn taking_over_a_link_taken_off_a_port_supersedes_the_one_its_node_held() {
        let state = |node: &LinkBook, token: u64| {
            node.links
                .iter()
                .find(|link| link.token == token)
                .map(|link| link.state)
        };
        let retire: TakesOver = retire_held;
        let none_here: TakesOver = not_high;
        for (takes_over, retires) in [
            (Some(retire), true),
            (None, false),
            (Some(none_here), false),
        ] {
            let mut node = book(&LOW);
            node.take_over_links(takes_over);
            let held = node.open(false);
            assert!(node.reserve(held, &HIGH));
            let dialled = node.open(true);
            assert!(
                !node.reserve(dialled, &HIGH),
                "taking over {}: a link this node dialled takes nothing over",
                takes_over.is_some()
            );
            let new = node.open(false);
            let want = if retires {
                (
                    true,
                    Some(LinkState::Superseded),
                    Some(LinkState::Established),
                )
            } else {
                (
                    false,
                    Some(LinkState::Established),
                    Some(LinkState::Handshaking),
                )
            };
            assert_eq!(
                (
                    node.reserve(new, &HIGH),
                    state(&node, held),
                    state(&node, new)
                ),
                want,
                "taking over {}: a link taken off a port after the held one",
                takes_over.is_some()
            );
        }
        // A node that holds an established link it dialled beside the one it took, as one whose
        // admission judged neither: where the package leaves the dialled one, it refuses the new
        // link, which supersedes nothing; where the package takes every link's place, both go.
        let all: TakesOver = every_held;
        for (takes_over, want) in [
            (
                retire,
                (
                    false,
                    Some(LinkState::Established),
                    Some(LinkState::Established),
                ),
            ),
            (
                all,
                (
                    true,
                    Some(LinkState::Superseded),
                    Some(LinkState::Superseded),
                ),
            ),
        ] {
            let mut node = book(&LOW);
            node.take_over_links(Some(takes_over));
            let held = node.open(false);
            assert!(node.reserve(held, &HIGH));
            node.judge_links(false);
            let mine = node.open(true);
            assert!(node.reserve(mine, &HIGH));
            assert!(node.confirm(mine));
            node.judge_links(true);
            let new = node.open(false);
            assert_eq!(
                (
                    node.reserve(new, &HIGH),
                    state(&node, held),
                    state(&node, mine)
                ),
                want,
                "an established link this node dialled stands as the package answers"
            );
        }
    }

    /// The package answers under `package` alone, and a package that states no answer takes no
    /// link's place. Turned red by `takeover_by` that reads the package under `keep-held`.
    #[test]
    fn a_link_takes_a_held_ones_place_only_as_the_package_answers() {
        struct Retires;
        impl Package for Retires {
            const FACE_MAJOR: u16 = wz_package_face::MAJOR;
            const FACE_REVISION: u32 = wz_package_face::REVISION;
            const TAKES_OVER: Option<TakesOver> = Some(retire_held);
        }
        struct Stamp;
        impl Package for Stamp {
            const FACE_MAJOR: u16 = wz_package_face::MAJOR;
            const FACE_REVISION: u32 = wz_package_face::REVISION;
        }
        let held = held_link(&[0x02], false, true);
        assert_eq!(
            *held.zid(),
            Zid::new(zid_bytes(&HIGH)),
            "every spelling alike"
        );
        let mine = held_link(&HIGH, true, true);
        let answers = takeover_by::<Retires>(LinkTakeover::Package);
        assert!(answers.is_some_and(|takes_over| takes_over(held) && !takes_over(mine)));
        assert!(takeover_by::<Retires>(LinkTakeover::KeepHeld).is_none());
        assert!(takeover_by::<Stamp>(LinkTakeover::Package).is_none());
        assert!(takeover_by::<Stamp>(LinkTakeover::KeepHeld).is_none());
    }

    #[test]
    fn two_links_in_handshake_that_went_the_same_way_keep_the_first() {
        for dialled in [true, false] {
            let mut node = book(&LOW);
            let first = node.open(dialled);
            assert!(node.reserve(first, &HIGH));
            let second = node.open(dialled);
            assert!(!node.reserve(second, &HIGH));
            assert!(node.confirm(first), "the first is not disturbed");
        }
    }

    /// A table ranks this node's zid against the other's as the rule does: by number `[0x01, 0x02]`
    /// is 0x0201, above `[0x02]`, so the link the other node dialled is the one kept, though the
    /// first byte alone says otherwise.
    #[test]
    fn a_table_judges_crossing_links_by_the_number_of_the_two_zids() {
        let mut node =
            LinkBook::with_order(&[0x01, 0x02], LinkTieOrder::ZidNumber, Quota::at_most(ROWS));
        let own_dial = node.open(true);
        assert!(node.reserve(own_dial, &[0x02]));
        let inbound = node.open(false);
        assert!(node.reserve(inbound, &[0x02]), "the inbound link is kept");
        assert!(!node.confirm(own_dial), "this node's own dial is not");
    }

    #[test]
    fn the_link_the_lower_zid_dialled_supersedes_one_in_handshake_that_the_higher_dialled() {
        // This node is the lower: its own dial is the one to keep.
        let mut node = book(&LOW);
        let taken_off_the_port = node.open(false);
        // An acceptor's reservation is established at once, so make the held link the
        // initiator's: this node dialled `held` and the node it dialled dialled it back.
        let held = node.open(true);
        assert!(node.reserve(held, &HIGH));
        assert!(
            !node.reserve(taken_off_the_port, &HIGH),
            "the lower node's own dial is the link to keep, the inbound one is refused"
        );
        assert!(node.confirm(held));

        // This node is the higher: the inbound link, which the lower dialled, wins.
        let mut node = book(&HIGH);
        let held = node.open(true);
        assert!(node.reserve(held, &LOW));
        let inbound = node.open(false);
        assert!(
            node.reserve(inbound, &LOW),
            "the link the lower zid dialled is admitted over this node's own dial"
        );
        assert!(
            !node.confirm(held),
            "and the dial it superseded is refused when its OpenAck is about to be taken"
        );
    }

    #[test]
    fn a_released_link_leaves_room() {
        let mut node = book(&LOW);
        let held = node.open(false);
        assert!(node.reserve(held, &HIGH));
        let new = node.open(true);
        assert!(!node.reserve(new, &HIGH));
        node.release(held);
        assert!(node.reserve(new, &HIGH));
        node.release(new);
        assert!(node.is_empty(), "both links are gone from the table");
    }

    #[test]
    fn a_zid_is_the_same_node_trimmed_or_padded() {
        let mut node = book(&LOW);
        let held = node.open(false);
        assert!(node.reserve(held, &[0x02]));
        let new = node.open(false);
        assert!(!node.reserve(new, &[0x02, 0x00, 0x00]));
    }

    /// A row keys a zid by its bytes once trimmed, so a spelling padded past sixteen bytes is the
    /// node it spells. Turned red by a key that refuses the length before it trims.
    #[test]
    fn a_zid_padded_past_sixteen_bytes_is_still_the_node_it_spells() {
        let mut node = book(&LOW);
        let held = node.open(false);
        assert!(node.reserve(held, &[0x02]));
        let mut padded = [0u8; 20];
        padded[0] = 0x02;
        let new = node.open(false);
        assert!(
            !node.reserve(new, &padded),
            "the padded spelling names the node the held link reaches"
        );
    }

    /// A link opened while every row is held is refused when it asks, at its reservation and its
    /// confirmation, and holds no row; a row let go is taken by the next link. Turned red by an
    /// `open` that gives a link past the rows a row of its own.
    #[test]
    fn a_link_past_the_rows_is_refused_and_a_row_let_go_is_taken_again() {
        let mut node = LinkBook::with_order(
            &LOW,
            SessionPolicy::defaults().link_tie_order(),
            Quota::at_most(2),
        );
        assert_eq!(node.rows(), Quota::at_most(2));
        let first = node.open(false);
        let second = node.open(true);
        let past = node.open(false);
        assert!(
            LinkBook::has_row(first) && LinkBook::has_row(second) && !LinkBook::has_row(past),
            "the two links with rows are told apart from the one past them"
        );
        assert!(
            !node.reserve(past, &[0x03]),
            "a link with no row is refused, to a node no other link reaches"
        );
        assert!(!node.confirm(past), "and is refused its confirmation");
        assert_eq!(node.len(), 2, "the refused link holds no row");
        node.release(past);
        assert_eq!(node.len(), 2, "letting go of it lets go of no row");
        assert!(
            node.reserve(first, &HIGH),
            "the links with rows are judged as before"
        );
        node.release(second);
        let again = node.open(false);
        assert!(
            node.reserve(again, &[0x03]),
            "the row the second link let go is the next link's"
        );
    }

    /// The table reserves its rows when it is made and never grows past them, however often its
    /// links come and go and however many more are opened. Turned red by a table that takes a row
    /// past the ones it was made with, which grows its storage.
    #[test]
    fn the_rows_are_reserved_when_the_table_is_made_and_never_grow() {
        let mut node = book(&LOW);
        let reserved = node.links.heap_room();
        assert!(reserved >= ROWS, "the rows are reserved up front");
        for _ in 0..3 {
            let tokens: Vec<u64> = (0..ROWS + 2).map(|at| node.open(at % 2 == 0)).collect();
            for (at, token) in tokens.iter().enumerate() {
                let zid = [u8::try_from(at + 1).expect("a few links"), 0x10];
                node.reserve(*token, &zid);
            }
            assert_eq!(node.len(), ROWS, "the links past the rows hold none");
            assert_eq!(node.links.heap_room(), reserved, "the storage never grew");
            for token in tokens {
                node.release(token);
            }
            assert!(node.is_empty());
        }
    }

    /// A node reserves a row for the link it dials, each face its sessions' `MAX_FACES` admits
    /// and each handshake their `MAX_ACCEPT_PENDING` admits, and no bound at all when either is
    /// left open. Turned red by a count that leaves out any of the three, or that reads a bound
    /// left open as a number.
    #[test]
    fn a_node_reserves_its_dial_its_faces_and_its_handshakes() {
        use crate::limits::SessionLimits;

        let mut limits = SessionLimits::defaults();
        if limits.select_max_faces(Quota::at_most(3)).is_ok()
            && limits.select_max_accept_pending(Quota::at_most(2)).is_ok()
        {
            assert_eq!(admitted_links(&limits), Quota::at_most(1 + 3 + 2));
        }
        let mut open = SessionLimits::defaults();
        if open.select_max_faces(Quota::UNBOUNDED).is_ok()
            && open.select_max_accept_pending(Quota::at_most(2)).is_ok()
        {
            assert_eq!(
                admitted_links(&open),
                Quota::UNBOUNDED,
                "faces left open bound no links"
            );
        }
        let mut open_pending = SessionLimits::defaults();
        if open_pending.select_max_faces(Quota::at_most(3)).is_ok()
            && open_pending
                .select_max_accept_pending(Quota::UNBOUNDED)
                .is_ok()
        {
            assert_eq!(
                admitted_links(&open_pending),
                Quota::UNBOUNDED,
                "handshakes left open bound no links"
            );
        }
        assert!(
            admitted_links(&SessionLimits::BUILD).admits(1),
            "the dial has its row whatever the faces"
        );
    }

    /// A table with no bound of its own admits a link from each of as many nodes as open one,
    /// past the build's values of `MAX_FACES` and `MAX_ACCEPT_PENDING`, and refuses none for
    /// want of a row. Turned red by a table that reads the bound its limits leave open as the
    /// build's value of it: a router told to hold 20000 sessions then refused every link past
    /// 1101 (1000 faces, 100 handshakes and its dial) as a second link, and its peers, told
    /// their link was superseded, dialled again for ever (Layer E7s).
    #[test]
    fn a_table_with_no_bound_admits_past_the_builds_values() {
        use crate::caps;

        let links = caps::MAX_FACES
            .saturating_add(caps::MAX_ACCEPT_PENDING)
            .saturating_add(2);
        let mut node = LinkBook::with_order(
            &LOW,
            SessionPolicy::defaults().link_tie_order(),
            Quota::UNBOUNDED,
        );
        for at in 0..links {
            // A second byte that is not zero: no node is `LOW`, and each is its own.
            let zid = u32::try_from(at)
                .expect("a few thousand links")
                .saturating_add(0x100)
                .to_le_bytes();
            let link = node.open(at % 2 == 0);
            assert!(node.reserve(link, &zid), "link {at} of {links} is admitted");
            assert!(node.confirm(link), "link {at} of {links} is confirmed");
        }
        assert_eq!(node.len(), links, "every link holds a row");
    }

    /// An admission that refuses every link it is asked about.
    #[cfg(target_has_atomic = "ptr")]
    struct RefusesEverything;

    #[cfg(target_has_atomic = "ptr")]
    impl LinkAdmission for RefusesEverything {
        fn open(&self, _dialled: bool) -> u64 {
            1
        }

        fn reserve(&self, _token: u64, _remote_zid: &[u8]) -> bool {
            false
        }

        fn confirm(&self, _token: u64) -> bool {
            false
        }

        fn release(&self, _token: u64) {}
    }

    /// A lease names the node it was last asked about, refused or not, and no node once a
    /// question named none. Turned red by a lease that forgets a refused node, or keeps the node
    /// of an earlier question when the last named none.
    #[cfg(target_has_atomic = "ptr")]
    #[test]
    fn a_lease_names_the_node_it_was_refused_for_and_none_for_a_question_naming_none() {
        use crate::session_zid::SessionZid;

        let high = SessionZid::new(&HIGH).expect("a zid");
        let mut lease = LinkLease::new(alloc::sync::Arc::new(RefusesEverything), true);
        assert_eq!(lease.node(), None, "no node before the question");
        assert!(!lease.reserve(Some(&high)));
        assert_eq!(lease.node(), Some(high));
        assert!(!lease.reserve(None));
        assert_eq!(lease.node(), None, "a question naming no zid names no node");
    }

    /// A table made with its rows reserved takes links in them and none past them, never growing;
    /// one whose rows no allocation can hold is not made. Turned red by an open that grows the
    /// rows, or a try that ends the program on rows past the address space.
    #[test]
    fn a_book_takes_links_in_the_rows_it_reserved_and_none_past_them() {
        let order = SessionPolicy::defaults().link_tie_order();
        assert!(
            LinkBook::try_with_order(&LOW, order, Quota::at_most(usize::MAX - 1)).is_none(),
            "rows past the address space are refused"
        );
        let mut book = LinkBook::try_with_order(&LOW, order, Quota::at_most(2)).expect("two rows");
        let room = book.links.heap_room();
        assert_ne!(book.open(true), NO_ROW);
        assert_ne!(book.open(false), NO_ROW);
        assert_eq!(book.open(true), NO_ROW, "past its rows");
        assert_eq!(book.links.heap_room(), room, "never grown");
    }

    /// A book over rows an arena's plan laid out takes links in them and none past them, a row let
    /// go being the next link's, and takes nothing of the heap. Turned red by an open that writes a
    /// row anywhere but the span, or a book that counts another room than the rows it was laid.
    #[test]
    fn a_book_over_laid_rows_takes_links_in_them_and_none_past_them() {
        use crate::bounded::{Arena, ARENA_ALIGN};
        use core::ptr::NonNull;

        /// One block of an arena's memory, aligned as an arena's spans start.
        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block {
            _bytes: [u8; ARENA_ALIGN],
        }

        let mut memory = [Block {
            _bytes: [0; ARENA_ALIGN],
        }; 8];
        let bytes = core::mem::size_of_val(&memory);
        assert!(
            2 * LinkBook::row_bytes() <= bytes,
            "two rows fit the memory"
        );
        let base = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: the blocks are aligned to `ARENA_ALIGN`, hold `bytes` zero bytes and outlive the
        // arena and the book, which nothing else uses.
        let arena = unsafe { Arena::over_zeroed(base, bytes) };
        // SAFETY: the one table asked lies at the arena's start, inside its bytes.
        let laid = unsafe { Laid::over(&arena, bytes) };
        let order = SessionPolicy::defaults().link_tie_order();
        let mut book = LinkBook::over(&LOW, order, LinkBookRows::laid(&laid, At::START, 2));
        assert_eq!(book.rows(), Quota::at_most(2));
        let first = book.open(true);
        let second = book.open(false);
        assert!(LinkBook::has_row(first) && LinkBook::has_row(second));
        assert_eq!(book.open(true), NO_ROW, "past its rows");
        assert_eq!(
            book.links.as_ptr().cast::<u8>(),
            base.as_ptr().cast_const(),
            "the rows lie where the plan laid them"
        );
        book.release(first);
        assert_ne!(book.open(true), NO_ROW, "a row let go is the next link's");
        assert!(
            book.reserve(second, &HIGH),
            "the links held are judged as before"
        );
    }

    /// An admission that admits every link and counts what it is asked.
    #[cfg(target_has_atomic = "ptr")]
    struct Counting {
        opened: core::sync::atomic::AtomicUsize,
        released: core::sync::atomic::AtomicUsize,
    }

    /// The token [`Counting`] hands every link.
    #[cfg(target_has_atomic = "ptr")]
    const COUNTED_TOKEN: u64 = 7;

    #[cfg(target_has_atomic = "ptr")]
    impl LinkAdmission for Counting {
        fn open(&self, _dialled: bool) -> u64 {
            self.opened
                .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            COUNTED_TOKEN
        }

        fn reserve(&self, _token: u64, _remote_zid: &[u8]) -> bool {
            true
        }

        fn confirm(&self, _token: u64) -> bool {
            true
        }

        fn release(&self, token: u64) {
            if token == COUNTED_TOKEN {
                self.released
                    .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    /// A lease over an admission it borrows asks that admission, and gives its token back to it
    /// when it is dropped, as a lease over a shared one does. Turned red by a borrowed lease that
    /// asks another admission, or whose drop releases nothing.
    #[cfg(target_has_atomic = "ptr")]
    #[test]
    fn a_lease_over_a_borrowed_admission_asks_it_and_releases_its_token_when_dropped() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        static COUNTING: Counting = Counting {
            opened: AtomicUsize::new(0),
            released: AtomicUsize::new(0),
        };
        let authority = PlacedAdmission::of(crate::placed::PlacedRef::of_static(&COUNTING));
        let mut lease = LinkLease::placed(authority, false);
        assert_eq!(COUNTING.opened.load(Ordering::Relaxed), 1, "opened once");
        assert!(lease.reserve(None));
        assert!(lease.confirm());
        assert_eq!(COUNTING.released.load(Ordering::Relaxed), 0);
        drop(lease);
        assert_eq!(
            COUNTING.released.load(Ordering::Relaxed),
            1,
            "the drop gave back the token the admission handed out"
        );
    }

    /// Each question a lease puts to an admission it borrows is answered by the method of its
    /// name. Turned red by two questions answered by one method (`answer_lease`).
    #[cfg(target_has_atomic = "ptr")]
    #[test]
    fn a_borrowed_admission_answers_each_question_by_its_own_method() {
        struct Named;
        impl LinkAdmission for Named {
            fn open(&self, dialled: bool) -> u64 {
                10 + u64::from(dialled)
            }
            fn open_dial_role(&self) -> u64 {
                20
            }
            fn reserve(&self, token: u64, zid: &[u8]) -> bool {
                token == 1 && zid == [7]
            }
            #[cfg(feature = "transport-multilink")]
            fn reserve_joining(&self, token: u64, zid: &[u8]) -> bool {
                token == 2 && zid == [8]
            }
            fn confirm(&self, token: u64) -> bool {
                token == 3
            }
            fn release(&self, _token: u64) {}
            fn has_row(&self, token: u64) -> bool {
                token == 4
            }
            fn waits(&self, token: u64) -> bool {
                token == 5
            }
            #[cfg(feature = "link-capacity")]
            fn arrives(&self, token: u64, zid: &[u8], joining: bool) -> bool {
                token == 7 && zid == [9] && joining
            }
            #[cfg(feature = "link-capacity")]
            fn port_refused(&self, token: u64) -> Option<PortFull> {
                (token == 6).then_some(PortFull { port: 0, most: 0 })
            }
        }
        static NAMED: Named = Named;
        let asked = Authority::Placed(PlacedAdmission::of(crate::placed::PlacedRef::of_static(
            &NAMED,
        )));
        assert_eq!(asked.asked(LeaseAsk::Open(false)), 10);
        assert_eq!(asked.asked(LeaseAsk::Open(true)), 11);
        assert_eq!(asked.asked(LeaseAsk::OpenDialRole), 20);
        for token in 1..=7 {
            assert_eq!(
                asked.asked(LeaseAsk::Reserve(token, &[7])),
                u64::from(token == 1)
            );
            #[cfg(feature = "transport-multilink")]
            assert_eq!(
                asked.asked(LeaseAsk::ReserveJoining(token, &[8])),
                u64::from(token == 2)
            );
            assert_eq!(asked.asked(LeaseAsk::Confirm(token)), u64::from(token == 3));
            assert_eq!(asked.asked(LeaseAsk::HasRow(token)), u64::from(token == 4));
            assert_eq!(asked.asked(LeaseAsk::Waits(token)), u64::from(token == 5));
            #[cfg(feature = "link-capacity")]
            assert_eq!(
                asked.asked(LeaseAsk::Arrives(token, &[9], true)),
                u64::from(token == 7)
            );
            #[cfg(feature = "link-capacity")]
            assert_eq!(
                PortFull::from_word(asked.asked(LeaseAsk::PortRefused(token))),
                (token == 6).then_some(PortFull { port: 0, most: 0 })
            );
            assert_eq!(asked.asked(LeaseAsk::Release(token)), 0);
        }
    }

    /// A step of the two links' handshakes: link 0 is dialled by A and accepted by B, link 1 is
    /// dialled by B and accepted by A.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// The initiator reserves at the InitAck, or only records its node there in the control
        /// of [`cross`].
        InitiatorReserve(usize),
        /// The acceptor reserves at the OpenSyn.
        AcceptorReserve(usize),
        /// The initiator confirms before it takes the OpenAck.
        InitiatorConfirm(usize),
    }

    /// Every order in which the six steps can happen, each link's three in the order of its
    /// handshake: the OpenSyn is sent after the initiator's InitAck reservation and the OpenAck
    /// after the acceptor's.
    fn interleavings() -> Vec<Vec<Step>> {
        fn go(next: [usize; 2], done: &mut Vec<Step>, out: &mut Vec<Vec<Step>>) {
            if next == [3, 3] {
                out.push(done.clone());
                return;
            }
            for link in 0..2 {
                let step = match next[link] {
                    0 => Step::InitiatorReserve(link),
                    1 => Step::AcceptorReserve(link),
                    2 => Step::InitiatorConfirm(link),
                    _ => continue,
                };
                let mut advanced = next;
                advanced[link] += 1;
                done.push(step);
                go(advanced, done, out);
                done.pop();
            }
        }
        let mut out = Vec::new();
        go([0, 0], &mut Vec::new(), &mut out);
        out
    }

    /// Two nodes that dial each other at the same moment end with exactly one link that both
    /// ends took up, whatever the order their handshakes interleave in, and no link that one end
    /// took up is closed by the other after it carried a declaration.
    /// Two links to one node that both ran the multilink extension are each admitted, whichever
    /// way each went and whether the other is up or still in its handshake, and neither is
    /// superseded: they are links of one session, which its join judges. A link beside one that
    /// did not run it is judged as before. Turned red by a book that refuses or supersedes a
    /// joining link for another joining one, or lets a link through beside an up rival that did
    /// not run the extension.
    #[cfg(feature = "transport-multilink")]
    #[test]
    fn links_that_both_ran_the_multilink_extension_are_no_rivals() {
        // Up, either way: an acceptor's reservation is its admission, an initiator's confirm.
        for (first, second) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut node = book(&HIGH);
            let held = node.open(first);
            assert!(node.reserve_joining(held, &LOW));
            assert!(node.confirm(held));
            let new = node.open(second);
            assert!(
                node.reserve_joining(new, &LOW),
                "a joining link beside an up joining one ({first}, {second})"
            );
            assert!(node.confirm(new));
            assert!(node.confirm(held), "the first is not superseded");
        }
        // Crossing in their handshakes, where the zids would supersede the dialled one: the node
        // HIGH orders above LOW, so the link LOW dialled (taken here) is the one the rule keeps.
        let mut node = book(&HIGH);
        let dialled = node.open(true);
        assert!(node.reserve_joining(dialled, &LOW));
        let taken = node.open(false);
        assert!(node.reserve_joining(taken, &LOW));
        assert!(
            node.confirm(dialled),
            "a joining crossing link is not superseded"
        );
        // CONTROL: the same crossing without the extension supersedes the dialled link.
        let mut node = book(&HIGH);
        let dialled = node.open(true);
        assert!(node.reserve(dialled, &LOW));
        let taken = node.open(false);
        assert!(node.reserve(taken, &LOW));
        assert!(
            !node.confirm(dialled),
            "CONTROL: the rule supersedes the dialled link"
        );
        // A joining link beside an up link that did not run the extension, and the reverse, are
        // refused as a second link is.
        for (held_joins, new_joins) in [(false, true), (true, false)] {
            let mut node = book(&HIGH);
            let held = node.open(false);
            let reserve = |node: &mut LinkBook, token, joins| {
                if joins {
                    node.reserve_joining(token, &LOW)
                } else {
                    node.reserve(token, &LOW)
                }
            };
            assert!(reserve(&mut node, held, held_joins));
            let new = node.open(false);
            assert!(
                !reserve(&mut node, new, new_joins),
                "held joins {held_joins}, new joins {new_joins}: refused"
            );
        }
    }

    /// The node a link's initiator records at the InitAck without asking its book: what an
    /// initiator would do that left the judgement to the acceptors alone.
    fn record_only(node: &mut LinkBook, token: u64, remote_zid: &[u8]) {
        let key = row_key(remote_zid);
        if let Some(link) = node.row_mut(token) {
            link.zid = key;
        }
    }

    /// The two crossing links of `order` between A (`LOW`) and B (`HIGH`), each initiator asking
    /// its book at the InitAck when `initiator_asks`, and only recording its node there
    /// otherwise: how many links both ends took up, and how many an acceptor admitted that the
    /// initiator at the other end then refused.
    fn cross(order: &[Step], initiator_asks: bool) -> (usize, usize) {
        let a_zid = LOW;
        let b_zid = HIGH;
        let mut a = book(&a_zid);
        let mut b = book(&b_zid);
        // link 0: A initiates, B accepts. link 1: B initiates, A accepts.
        let tokens = [(a.open(true), b.open(false)), (a.open(false), b.open(true))];
        // A link that either end refused takes no further step.
        let mut dead = [false, false];
        // The links an acceptor admitted, which it answered with its OpenAck.
        let mut admitted = [false, false];
        // The links each end confirmed or admitted as acceptor: what carries declarations.
        let mut carried = [false, false];
        for step in order {
            match *step {
                Step::InitiatorReserve(link) if !dead[link] => {
                    let (node, token, remote) = if link == 0 {
                        (&mut a, tokens[0].0, &b_zid)
                    } else {
                        (&mut b, tokens[1].1, &a_zid)
                    };
                    if initiator_asks {
                        dead[link] = !node.reserve(token, remote);
                    } else {
                        record_only(node, token, remote);
                    }
                }
                Step::AcceptorReserve(link) if !dead[link] => {
                    dead[link] = if link == 0 {
                        !b.reserve(tokens[0].1, &a_zid)
                    } else {
                        !a.reserve(tokens[1].0, &b_zid)
                    };
                    admitted[link] = !dead[link];
                }
                Step::InitiatorConfirm(link) if !dead[link] => {
                    let confirmed = if link == 0 {
                        a.confirm(tokens[0].0)
                    } else {
                        b.confirm(tokens[1].1)
                    };
                    if confirmed {
                        carried[link] = true;
                    } else {
                        dead[link] = true;
                    }
                }
                _ => {}
            }
        }
        let up = carried.iter().filter(|up| **up).count();
        let closed_after_admission = (0..2)
            .filter(|&link| admitted[link] && !carried[link])
            .count();
        (up, closed_after_admission)
    }

    #[test]
    fn two_nodes_that_dial_each_other_at_once_end_with_one_link() {
        let mut orders = 0;
        for order in interleavings() {
            orders += 1;
            let (up, _) = cross(&order, true);
            assert_eq!(up, 1, "order {order:?}: {up} links carried declarations");
        }
        assert_eq!(
            orders, 20,
            "six steps in two chains of three: C(6,3) orders"
        );
    }

    /// The initiator's question at the InitAck, which upstream's open does not ask, is what keeps
    /// every link an acceptor admitted up: in none of the twenty orders is one closed by its
    /// initiator afterwards. The CONTROL is the same twenty orders with each initiator only
    /// recording its node at the InitAck and the acceptors judging alone: one link still ends up
    /// in each, but in two an acceptor admits a link, a face at its end, that the other end then
    /// refuses. Turned red by an initiator that no longer asks at the InitAck.
    #[test]
    fn the_initiators_question_keeps_every_admitted_link_up() {
        let orders = interleavings();
        let asked: usize = orders.iter().map(|order| cross(order, true).1).sum();
        assert_eq!(asked, 0, "no admitted link is closed after its admission");
        let mut recorded = 0;
        for order in &orders {
            let (up, closed) = cross(order, false);
            assert_eq!(up, 1, "CONTROL: order {order:?} still ends with one link");
            recorded += closed;
        }
        assert_eq!(
            recorded, 2,
            "CONTROL: acceptors judging alone close an admitted link in two orders"
        );
    }

    /// The table of the node `local_zid` whose links wait for the end of its own dials.
    fn waiting(local_zid: &[u8]) -> LinkBook {
        let mut node = book(local_zid);
        node.wait_for_own_dials(true);
        node
    }

    /// The node with the higher zid holds a dial past its OpenSyn when the node it dialled asks to
    /// be let in: the link waits, asked however often, and the dial's end answers it, refused once
    /// the dial was confirmed and admitted once it was released. The dial is never superseded, as
    /// its confirm says. Turned red by a table that supersedes the dial, one that refuses the link
    /// while the dial's end is open, or a refused link that reads as waiting still.
    #[test]
    fn a_link_kept_over_this_nodes_own_dial_waits_for_the_dials_end() {
        for taken_by_the_peer in [true, false] {
            let mut node = waiting(&HIGH);
            let dial = node.open(true);
            assert!(node.reserve(dial, &LOW));
            let link = node.open(false);
            assert!(!node.waits(link), "nothing asked of it yet");
            for _ in 0..2 {
                assert!(!node.reserve(link, &LOW), "not let through beside the dial");
                assert!(node.waits(link), "and not refused");
            }
            if taken_by_the_peer {
                assert!(node.confirm(dial), "the dial is not superseded");
                assert!(!node.reserve(link, &LOW), "refused by the dial's link");
            } else {
                node.release(dial);
                assert!(node.reserve(link, &LOW), "admitted with the dial gone");
            }
            assert!(!node.waits(link), "answered: taken {taken_by_the_peer}");
        }
    }

    /// What waits is the one link the rule keeps over a dial of the node: the node with the lower
    /// zid refuses the crossing link at once; a second link of the peer beside one that waits, and
    /// a new dial to the peer, are refused; and a node whose engine asks once supersedes its dial,
    /// the CONTROL. Turned red by a table where both nodes wait for each other, by one that lets a
    /// dial past the link that waits, or by a table that waits untold.
    #[test]
    fn only_the_link_the_rule_keeps_waits() {
        let mut low = waiting(&LOW);
        let dial = low.open(true);
        assert!(low.reserve(dial, &HIGH));
        let link = low.open(false);
        assert!(!low.reserve(link, &HIGH) && !low.waits(link));
        assert!(low.confirm(dial));

        let mut high = waiting(&HIGH);
        let dial = high.open(true);
        assert!(high.reserve(dial, &LOW));
        let link = high.open(false);
        assert!(!high.reserve(link, &LOW) && high.waits(link));
        let second = high.open(false);
        assert!(!high.reserve(second, &LOW) && !high.waits(second));
        high.release(dial);
        let again = high.open(true);
        assert!(!high.reserve(again, &LOW) && !high.waits(again));
        assert!(high.reserve(link, &LOW), "the link that waited is let in");

        let mut once = book(&HIGH);
        let dial = once.open(true);
        assert!(once.reserve(dial, &LOW));
        let link = once.open(false);
        assert!(once.reserve(link, &LOW), "CONTROL: admitted at once");
        assert!(!once.confirm(dial), "CONTROL: the dial is superseded");
    }

    /// The two crossing links of `order` between A (`LOW`) and B (`HIGH`), B's table waiting for
    /// its own dial where `b_waits` and A's judging its links where `a_judges`, else taking each as
    /// upstream's node does. A link that waits is asked again after every step, and its initiator
    /// reads the OpenAck once the acceptor sent it: how many links both ends took up, and how many
    /// an acceptor answered with its OpenAck that were closed after.
    fn cross_waiting(order: &[Step], a_judges: bool, b_waits: bool) -> (usize, usize) {
        let zids = [LOW, HIGH];
        let mut nodes = [waiting(&LOW), book(&HIGH)];
        nodes[0].judge_links(a_judges);
        nodes[1].wait_for_own_dials(b_waits);
        // Link `at` is dialled by node `at` and accepted by the other.
        let tokens = [
            [nodes[0].open(true), nodes[1].open(false)],
            [nodes[1].open(true), nodes[0].open(false)],
        ];
        let mut dead = [false; 2];
        let mut asked = [false; 2];
        let mut admitted = [false; 2];
        let mut reads = [false; 2];
        let mut carried = [false; 2];
        for step in order {
            match *step {
                Step::InitiatorReserve(at) => {
                    dead[at] = !nodes[at].reserve(tokens[at][0], &zids[1 - at]);
                }
                Step::AcceptorReserve(at) => asked[at] = !dead[at],
                Step::InitiatorConfirm(at) => reads[at] = !dead[at],
            }
            // What ends one link may answer the other, so each is looked at twice.
            for at in [0, 1, 0, 1] {
                if !dead[at] && asked[at] && !admitted[at] {
                    admitted[at] = nodes[1 - at].reserve(tokens[at][1], &zids[at]);
                    dead[at] = !admitted[at] && !nodes[1 - at].waits(tokens[at][1]);
                }
                if !dead[at] && admitted[at] && reads[at] && !carried[at] {
                    carried[at] = nodes[at].confirm(tokens[at][0]);
                    dead[at] = !carried[at];
                }
                if dead[at] {
                    nodes[at].release(tokens[at][0]);
                    nodes[1 - at].release(tokens[at][1]);
                }
            }
        }
        (
            carried.iter().filter(|up| **up).count(),
            (0..2).filter(|&at| admitted[at] && !carried[at]).count(),
        )
    }

    /// In every order two crossing handshakes interleave in, a node that waits for its own dial
    /// ends with one link and closes none its peer had up, whether the peer knows the rule or
    /// takes each link as upstream's node does. The CONTROL is the same node superseding its dial
    /// beside the peer that takes each: in some order it closes a link the peer had up, which
    /// upstream's node ends the whole session with. Turned red by a wait nothing ends (no link
    /// left), or by a dial superseded under the wait.
    #[test]
    fn a_node_that_waits_for_its_own_dial_closes_no_link_its_peer_had_up() {
        for order in interleavings() {
            for a_judges in [true, false] {
                assert_eq!(
                    cross_waiting(&order, a_judges, true),
                    (1, 0),
                    "order {order:?}, the peer judges {a_judges}"
                );
            }
        }
        let closed: usize = interleavings()
            .iter()
            .map(|order| cross_waiting(order, false, false).1)
            .sum();
        assert!(
            closed > 0,
            "CONTROL: a superseded dial is closed at the peer"
        );
    }

    /// The table of the node `local_zid` whose `link-admission` policy is off.
    fn judging_none(local_zid: &[u8]) -> LinkBook {
        let mut node = book(local_zid);
        node.judge_links(false);
        node
    }

    /// With its policy off a node refuses its dial role's link at the InitAck where a link to the
    /// same node is established, whichever way that link went, and admits every other link beside
    /// it, dialled or taken, as each link of zenoh-pico's peer is a peer of its own. Turned red by
    /// a dial role's link admitted beside an established one, or by a table that judges every link
    /// with the policy off (`LinkBook::reserve`).
    #[test]
    fn judging_none_only_the_dial_role_yields_to_an_established_link() {
        for held_dialled in [true, false] {
            let mut node = judging_none(&LOW);
            let held = node.open(held_dialled);
            assert!(node.reserve(held, &HIGH));
            assert!(node.confirm(held));
            let dial_role = node.open_dial_role();
            assert!(
                !node.reserve(dial_role, &HIGH),
                "held dialled={held_dialled}: the dial role yields to the established link"
            );
            for dialled in [true, false] {
                let other = node.open(dialled);
                assert!(
                    node.reserve(other, &HIGH) && node.confirm(other),
                    "held dialled={held_dialled}, dialled={dialled}: admitted beside it"
                );
            }
        }
    }

    /// With its policy off the dial role's link is refused by an established link to its node
    /// alone: it is admitted beside a link to the node still in its handshake, whose crossing the
    /// faces settle once both are up, and neither is superseded; beside a link to the node that
    /// was let go of; and beside a link established to another node. Turned red by a dial role
    /// that yields to a link in its handshake, which leaves two nodes that dialled each other at
    /// once with a link closed at each end, or by a released or foreign link read as holding the
    /// node.
    #[test]
    fn judging_none_the_dial_role_is_refused_by_an_established_link_alone() {
        let mut node = judging_none(&LOW);
        let crossing = node.open(true);
        assert!(node.reserve(crossing, &HIGH));
        let dial_role = node.open_dial_role();
        assert!(
            node.reserve(dial_role, &HIGH),
            "beside a link in its handshake"
        );
        assert!(node.confirm(dial_role));
        assert!(node.confirm(crossing), "nothing is superseded");

        let mut node = judging_none(&LOW);
        let held = node.open(false);
        assert!(node.reserve(held, &HIGH));
        node.release(held);
        let dial_role = node.open_dial_role();
        assert!(node.reserve(dial_role, &HIGH), "beside a link let go of");

        let mut node = judging_none(&LOW);
        let held = node.open(false);
        assert!(node.reserve(held, &[0x03, 0x00]));
        let dial_role = node.open_dial_role();
        assert!(
            node.reserve(dial_role, &HIGH),
            "beside a link to another node"
        );
    }

    /// CONTROL of the two above: a table that judges every link, its policy on, judges the dial
    /// role's link as any link it dialled, in each order of a link it holds or crosses. Turned red
    /// by a dial role's link judged apart under the policy on.
    #[test]
    fn judging_every_link_the_dial_roles_is_judged_as_any_dialled_link() {
        // What the table answers a link that comes after one `rival_dialled` (or taken), which
        // is established where `established`, the node's zid `local` and the remote's `remote`.
        let answer = |dial_role: bool,
                      rival_dialled: bool,
                      established: bool,
                      local: &[u8],
                      remote: &[u8]| {
            let mut node = book(local);
            let rival = node.open(rival_dialled);
            assert!(node.reserve(rival, remote));
            if established {
                assert!(node.confirm(rival));
            }
            let link = if dial_role {
                node.open_dial_role()
            } else {
                node.open(true)
            };
            node.reserve(link, remote) && node.confirm(link)
        };
        for rival_dialled in [true, false] {
            for established in [true, false] {
                for (local, remote) in [(&LOW, &HIGH), (&HIGH, &LOW)] {
                    assert_eq!(
                        answer(true, rival_dialled, established, local, remote),
                        answer(false, rival_dialled, established, local, remote),
                        "rival dialled={rival_dialled}, established={established}, \
                         local {local:?}: the dial role's link is judged apart"
                    );
                }
            }
        }
    }
}
