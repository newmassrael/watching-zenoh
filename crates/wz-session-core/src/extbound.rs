// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! SSOT for the `0x7` REMOTE-BOUND extension on the OPEN messages, and for the
//! region a unicast session lands in — the `region` field of a node's
//! `sessions[]` entry.
//!
//! ## The extension, read at the pin
//!
//! `zenoh` @ `commons/zenoh-protocol/src/transport/open.rs`
//! @ `pub type RemoteBound = zextz64!(0x7, false);` — id `0x7`, Z64 encoding,
//! NOT mandatory, on BOTH `OpenSyn` and `OpenAck`
//! (@ `pub ext_remote_bound: Option<ext::RemoteBound>,`). The sender puts the
//! bound it computed for US; the value is a `Bound` as `u8`.
//!
//! ⚠ The id is `0x7` on the OPEN carrier and `0x7` is also the PATCH id on the
//! INIT carrier ([`crate::extpatch`]). They are different extensions: an id is
//! only meaningful together with the message it was read from, which is why
//! this reader is fed an Open's chain and never an Init's.
//!
//! ## Who sends it, and so what a wz node receives
//!
//! Upstream sends it only when its bound callback answers `Some`
//! (`io/zenoh-transport/src/unicast/establishment/open.rs`
//! @ `let ext_remote_bound = if let Some(callback) = self.ext_remote_bound.as_ref() {`),
//! and that callback is `compute_transient_bound_of`, which answers `None`
//! under the default `gateway/south` preset (`zenoh/src/net/runtime/region.rs`
//! @ `GatewaySouthConf::Preset(GatewayPresetConf::Auto) => Ok(None),`). So a
//! stock peer sends nothing, and a peer configured with south gateways may.
//!
//! A wz session sends it on the same rule
//! ([`encode_remote_bound_ext`]): the
//! bound its node's south partition gives the peer, decided once the peer's
//! facts are known and staged on the Open. A wz node on the `Auto` preset, which
//! is what a configuration without `gateway/south` gives, sends none, as
//! upstream's callback answers `None` there; a node whose `gateway/south` is a
//! custom partition sends one.
//!
//! ## What a present-but-invalid value does
//!
//! It FAILS the handshake. Both receive arms are
//! `Bound::try_from(ext.value as u8).map_err(|e| (e.into(), Some(close::reason::GENERIC)))?`
//! (`io/zenoh-transport/src/unicast/establishment/accept.rs`
//! @ `other_bound: match open_syn.ext_remote_bound {`, and the `open_ack` twin
//! in `open.rs`). The `as u8` TRUNCATES first, so `256` reads as `0` (north)
//! and is admitted; `2` and `257` are refused.

// R2859 — gated: only the rendered `admin_region` needs an allocator. The
// bound, its read and the region computation are allocation-free and compile
// on the no-alloc MCU profile, which is where this import broke the build.
use crate::transport_profile::{ExtEntryOwned, ExtEntryOwnedVariant};
#[cfg(feature = "alloc")]
use alloc::string::String;

use crate::policy_binding::in_build;
use crate::WhatAmI;

/// `open::ext::RemoteBound`'s header: id `0x7`, Z64, M clear.
pub const REMOTE_BOUND_EXT_HEADER: u8 = 0x07 | crate::ext_header::EXT_ENC_Z64;

/// Which side of a region boundary a remote sits on, as the pin's
/// `zenoh_protocol::core::Bound` (`commons/zenoh-protocol/src/core/region.rs`
/// @ `pub enum Bound {`). The discriminants are the wire values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Bound {
    North = 0,
    South = 1,
}

/// A `RemoteBound` value that is neither bound, after upstream's truncation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidBound(pub u8);

impl Bound {
    /// Upstream's `Bound::try_from(value as u8)`: truncate, then 0 or 1.
    pub fn from_wire(value: u64) -> Result<Self, InvalidBound> {
        match value as u8 {
            0 => Ok(Bound::North),
            1 => Ok(Bound::South),
            other => Err(InvalidBound(other)),
        }
    }

    /// Upstream's `Bound::is_north`.
    pub const fn is_north(self) -> bool {
        matches!(self, Bound::North)
    }

    /// Upstream's `Bound::is_south`.
    pub const fn is_south(self) -> bool {
        matches!(self, Bound::South)
    }
}

/// The bound the peer announced on its Open, `Ok(None)` when it announced
/// none, `Err` when the entry is present and invalid — which must refuse the
/// handshake.
///
/// Matched on the extension IDENTITY ([`crate::ext_header::ext_eid`]), so id
/// `0x7` in another encoding is an unknown extension and is skipped, as
/// upstream's codec skips it.
pub fn peer_remote_bound(extensions: &[ExtEntryOwned]) -> Result<Option<Bound>, InvalidBound> {
    peer_remote_bound_in(extensions)
}

/// [`peer_remote_bound`] over the entries a chain yields, held or read where its message lies
/// (`crate::inbound::ExtChainRead`).
///
/// A chain that carries the bound twice announces its last entry's, valid or not, as upstream's
/// decoder reads it: its arm for the extension assigns each entry it meets
/// (`commons/zenoh-codec/src/transport/open.rs` @ `ext_remote_bound = Some(q);`), and the
/// receive arm judges the one value left.
pub fn peer_remote_bound_in<E: crate::ext_view::ExtEntryView>(
    extensions: impl IntoIterator<Item = E>,
) -> Result<Option<Bound>, InvalidBound> {
    extensions
        .into_iter()
        .filter_map(|ext| bound_of_entry(&ext))
        .last()
        .transpose()
}

/// One entry's part in [`peer_remote_bound_in`]: the bound or its refusal when the entry is the
/// remote-bound extension with its z64 body, `None` otherwise (and the scan goes on).
pub fn bound_of_entry<E: crate::ext_view::ExtEntryView>(
    ext: &E,
) -> Option<Result<Bound, InvalidBound>> {
    if ext.eid() != crate::ext_header::ext_eid(REMOTE_BOUND_EXT_HEADER) {
        return None;
    }
    ext.zint().map(Bound::from_wire)
}

/// Item 751 — the entry a node puts on its Open when it announces a bound for
/// the peer: upstream's `RemoteBound::new(b as u8 as u64)`
/// (`io/zenoh-transport/src/unicast/establishment/open.rs`
/// @ `.map(|b| RemoteBound::new(b as u8 as u64))`), the bound's discriminant
/// as a Z64. [`peer_remote_bound`] reads it back.
pub fn encode_remote_bound_ext(bound: Bound) -> ExtEntryOwned {
    ExtEntryOwned {
        header: REMOTE_BOUND_EXT_HEADER,
        body: ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
            value: u64::from(bound as u8),
        }),
    }
}

/// The region a remote lands in, as the pin's `zenoh_protocol::core::Region`
/// (`commons/zenoh-protocol/src/core/region.rs` @ `pub enum Region {`).
///
/// `Local` is upstream's subregion of in-process sessions; a transport never
/// lands there, so nothing in wz constructs it, and it is kept so the type
/// renders every value upstream's does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Region {
    North,
    Local,
    South { id: usize, mode: WhatAmI },
}

impl Region {
    /// `Region::default_south(mode)`: subregion 0 of that mode.
    pub const fn default_south(mode: WhatAmI) -> Self {
        Region::South { id: 0, mode }
    }

    /// Upstream's `Region::bound`: `North` is the main region, and every
    /// subregion (`Local` included) lies south of it.
    pub const fn bound(&self) -> Bound {
        match self {
            Region::North => Bound::North,
            Region::Local | Region::South { .. } => Bound::South,
        }
    }

    /// Upstream's `Region::mode`: the mode of the nodes a subregion holds.
    /// `None` for `North`, whose hat takes the node's OWN mode instead.
    pub const fn mode(&self) -> Option<WhatAmI> {
        match self {
            Region::North => None,
            Region::Local => Some(WhatAmI::Client),
            Region::South { mode, .. } => Some(*mode),
        }
    }
}

impl core::fmt::Display for Region {
    /// Upstream's `Display`: `north`, `local`, `south:<id>:<mode>`.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Region::North => f.write_str("north"),
            Region::Local => f.write_str("local"),
            Region::South { id, mode } => write!(f, "south:{id}:{}", mode.to_str()),
        }
    }
}

/// `compute_auto_region` (`zenoh/src/net/runtime/region.rs`
/// @ `fn compute_auto_region(mode: WhatAmI, remote_mode: WhatAmI) -> ZResult<(Region, Bound)> {`):
/// the region of the remote and the remote's bound, from the two modes alone.
/// `None` is upstream's `bail!` for client-client.
pub(crate) fn auto_region(mode: WhatAmI, remote: WhatAmI) -> Option<(Region, Bound)> {
    use WhatAmI::{Client, Peer, Router};
    match (mode, remote) {
        (Router, Peer | Client) | (Peer, Client) => {
            Some((Region::default_south(remote), Bound::North))
        }
        (Router, Router) | (Peer, Peer) => Some((Region::North, Bound::North)),
        (Peer | Client, Router) | (Client, Peer) => Some((Region::North, Bound::South)),
        (Client, Client) => None,
    }
}

/// The region this node places a unicast remote in: `compute_region_of`
/// (`zenoh/src/net/runtime/region.rs` @ `pub(crate) fn compute_region_of(`)
/// for a node on the `Auto` gateway preset, which is every wz node — its
/// transient region is `None`, so only the first three arms of upstream's
/// match are reachable. `None` is each arm's `bail!`, which upstream's
/// `local_data` renders as `"unknown"`.
pub fn region_of(mode: WhatAmI, remote: WhatAmI, remote_bound: Option<Bound>) -> Option<Region> {
    region_and_bound_of(mode, remote, remote_bound).map(|(region, _)| region)
}

/// `compute_region_of` WHOLE, as its return type is: the region this node
/// places the remote in AND the remote's own bound, which is what the pin's
/// `Gateway::new_transport_unicast` stores on the face
/// (`zenoh/src/net/routing/gateway.rs` @ `pub fn new_transport_unicast(`).
/// R2864 (open-debt item 751) — the routing half of the region model reads
/// both; the adminspace row reads only the first, through [`region_of`].
///
/// Only the three arms an `Auto`-preset node reaches are here, as in
/// [`region_of`]; `None` is each arm's `bail!`.
pub fn region_and_bound_of(
    mode: WhatAmI,
    remote: WhatAmI,
    remote_bound: Option<Bound>,
) -> Option<(Region, Bound)> {
    match remote_bound {
        None => auto_region(mode, remote),
        Some(Bound::South) => Some((Region::North, Bound::South)),
        Some(Bound::North) => match auto_region(mode, remote)? {
            (region, Bound::North) => Some((region, Bound::North)),
            (_, Bound::South) => None,
        },
    }
}

/// The region a node of `mode` puts its multicast transport in:
/// `compute_multicast_region` (`zenoh/src/net/runtime/region.rs`
/// @ `pub(crate) fn compute_multicast_region(`). A peer's group is in its own
/// north region and a router's is in the default south PEER region, where the
/// router's unicast peers are too. `None` is the pin's `bail!` for a client,
/// which has no multicast transport.
pub fn multicast_region(mode: WhatAmI) -> Option<Region> {
    match mode {
        WhatAmI::Peer => Some(Region::North),
        WhatAmI::Router => Some(Region::default_south(WhatAmI::Peer)),
        WhatAmI::Client => None,
    }
}

/// The region a node of `mode` places a MEMBER of its multicast group in, and
/// that member's bound: `compute_multicast_region_of`
/// (`zenoh/src/net/runtime/region.rs` @ `pub(crate) fn compute_multicast_region_of(`).
/// Only the three pairs the pin names are placed; every other pair is its
/// `bail!`, which is `None` here, so a router does not take a router on its
/// group as a member at all.
///
/// A router places a peer member in the same region as [`multicast_region`],
/// and a unicast peer lands there too ([`region_of`]). The routing hat of that
/// region relays to its own faces only what came from another region, so a
/// Put that arrives from a group member is not relayed to the router's
/// unicast peers.
pub fn multicast_region_and_bound_of(mode: WhatAmI, remote: WhatAmI) -> Option<(Region, Bound)> {
    match (mode, remote) {
        (WhatAmI::Peer, WhatAmI::Peer) => Some((Region::North, Bound::North)),
        (WhatAmI::Router, WhatAmI::Peer) => {
            Some((Region::default_south(WhatAmI::Peer), Bound::North))
        }
        (WhatAmI::Peer, WhatAmI::Router) => Some((Region::North, Bound::South)),
        _ => None,
    }
}

/// The interest id a node's peer hat acts as if a new face had sent it
/// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `pub(crate) const INITIAL_INTEREST_ID: u32 = 0;`).
///
/// Nothing is sent: upstream's own comment is that "while no interest is sent on the network,
/// peers act as if they received an interest `CurrentFuture` with id `0` and send back a
/// `DeclareFinal` with interest id `0`". That `DeclareFinal` is what the other end's open waits
/// for: a zenoh peer's open holds until the peer connector this message terminates has done so,
/// which wz does not do for its own open (it does not wait on the node it dialled), and
/// zenoh-pico ends its push to an accepted peer with the same message
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `_Z_RETURN_IF_ERR(_z_interest_send_declare_final(zn, 0, peer));`).
pub const INITIAL_INTEREST_ID: u64 = 0;

/// The interest id of a declaration said for its end's sake alone: the highest an interest has on the
/// wire, which no node asks by, as each counts its ids up from 1, or from a place in the lower half of
/// them where it joins a group (`crate::wire_id::RequestNames::entities_from`).
///
/// A group's sender says an entity again ahead of its end, as one that held no such entity would end
/// its transport at the end alone. Said as the answer to an interest nobody asked, it is no news of an
/// entity come alive to a member that never held it: zenoh tells such a token to no subscriber without
/// history (`zenoh/src/api/session.rs` @ `&& (!historical || sub.history)`), and zenoh-pico tells such
/// a declaration to no write filter (`vendor/zenoh-pico/src/session/interest.c` @
/// `ignore 0 id, since it is the one initially used by peers for declarations propagation`).
pub const UNASKED_INTEREST_ID: u64 = u32::MAX as u64;

/// Whether a declaration whose envelope carries `interest_id` answers a CURRENT interest a
/// session sent, which only its subscribers that asked for history are told.
///
/// A peer's declarations of the initial interest carry [`INITIAL_INTEREST_ID`] although no
/// session sent it: they are what the peer holds as it meets a new face, which a subscriber with
/// no history is owed as news. zenoh-pico reads them so
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `ignore 0 id, since it is the one initially used by peers for declarations propagation`) and
/// hands every token to every liveliness subscriber whatever the id
/// (`vendor/zenoh-pico/src/session/liveliness.c` @ `_z_liveliness_process_remote_token_declare(`);
/// zenoh's peer hat answers them on the session's behalf, so its session is told them as live
/// declarations. No session of a node numbers an interest of its own 0: the node's ids start at 1
/// (`crate::session_tables::SessionTables::take_entity_id`).
pub const fn answers_current_interest(interest_id: Option<u64>) -> bool {
    match interest_id {
        Some(id) => id != INITIAL_INTEREST_ID,
        None => false,
    }
}

/// Whether a node of role `mode` ends the declarations it sends a new face with the
/// `DeclareFinal` of [`INITIAL_INTEREST_ID`]: upstream's
/// `let do_initial_interest = ctx.src_face.region.bound().is_north() && ctx.src_face.remote_bound.is_north();`
/// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`), in the PEER hat only,
/// so a router's north hat and a client's never do, whatever the pair.
///
/// "Mutually north-bound" is [`region_and_bound_of`] answering `(North, North)`, which for an
/// `Auto`-preset node is exactly a peer meeting a peer: a peer meeting a router lands north but
/// the router's bound toward it is south (a router holds peers in a south region), and a peer
/// meeting a client holds it in a south region. Every other pair is pull mode, where the face
/// asks with an Interest it puts on the wire and is answered to that.
pub fn sends_initial_interest_final(
    mode: WhatAmI,
    remote: WhatAmI,
    remote_bound: Option<Bound>,
) -> bool {
    mode == WhatAmI::Peer
        && matches!(
            region_and_bound_of(mode, remote, remote_bound),
            Some((Region::North, Bound::North))
        )
}

/// Why a session sends a declaration: what the envelope of its `Declare` is written for
/// ([`declaration_interest`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarationCause {
    /// Sent as the session's program makes it, or told again to a peer outside the push that
    /// meets it: no answer to an interest.
    Spontaneous,
    /// Part of what the session pushes to a peer it meets, which the `DeclareFinal` of the
    /// initial interest ends ([`INITIAL_INTEREST_ID`]).
    InitialPush,
    /// An answer to the Interest of this id.
    InterestReply(u64),
}

/// Where the peer of a face stands to this node, as the envelope of a declaration sent over the
/// face reads it ([`declaration_interest`]): read off the two roles and the bound the peer
/// announced, by upstream's placing of a face ([`region_and_bound_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclaredFace {
    /// The peer hat's two north-bound peers, which push what they declare to each other.
    PeerHat,
    /// A face this node places in a south region: a router's peer or client, a peer's client.
    SouthBound,
    /// A face whose peer holds this node south of it: a client or a peer meeting a router, a
    /// client meeting a peer. Upstream refuses a token with an interest id that arrives from such
    /// a face (`zenoh/src/net/routing/dispatcher/token.rs` @
    /// `Received token with interest id from south-bound face.`).
    NorthBound,
    /// Two routers, which meet in the north region by the router hat and push nothing.
    RouterMesh,
    /// A face upstream places nowhere (two clients), or one whose peer's role has not arrived.
    Unplaced,
}

impl DeclaredFace {
    /// The face a node of role `mode` meets a peer of role `remote` on, which announced
    /// `remote_bound`; `remote` is `None` while the handshake has not told it.
    pub fn of(mode: WhatAmI, remote: Option<WhatAmI>, remote_bound: Option<Bound>) -> Self {
        let Some(remote) = remote else {
            return Self::Unplaced;
        };
        match region_and_bound_of(mode, remote, remote_bound) {
            Some((Region::North, Bound::North)) if mode == WhatAmI::Peer => Self::PeerHat,
            Some((Region::North, Bound::North)) => Self::RouterMesh,
            Some((Region::North, Bound::South)) => Self::NorthBound,
            Some((Region::South { .. }, _)) => Self::SouthBound,
            Some((Region::Local, _)) | None => Self::Unplaced,
        }
    }
}

/// The two ends of a link as the handshake told this node of them: this node's role and the bound
/// it announced for the peer on its Open, and the peer's role and the bound the peer announced for
/// this node. A node whose south partition places the peer announces the bound of the region it
/// places it in (`zenoh/src/net/runtime/region.rs` @
/// `pub(crate) fn compute_transient_bound_of(`); one on the `Auto` preset announces none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkEnds {
    /// This node's role.
    pub own: WhatAmI,
    /// The bound this node announced for the peer.
    pub own_bound: Option<Bound>,
    /// The peer's role, `None` while the handshake has not told it.
    pub peer: Option<WhatAmI>,
    /// The bound the peer announced for this node.
    pub peer_bound: Option<Bound>,
}

impl LinkEnds {
    /// A link whose two ends announced no bound, as two nodes on the `Auto` preset meet.
    pub const fn auto(own: WhatAmI, peer: Option<WhatAmI>) -> Self {
        Self {
            own,
            own_bound: None,
            peer,
            peer_bound: None,
        }
    }

    /// Whether this node stands north of the peer: it places the peer's face in a region of its
    /// south, as upstream places a remote by the two roles and the two bounds
    /// (`zenoh/src/net/runtime/region.rs` @ `pub(crate) fn compute_region_of(`). The bound this
    /// node announced decides where it announced one, the peer's where only the peer did: a peer
    /// south of a client gateway is told so and stands north of nobody there. Where neither did,
    /// the roles decide: a router stands north of a peer and a client, a peer of a client, which
    /// [`DeclaredFace::SouthBound`] names. A placing upstream refuses (two south bounds, two
    /// clients) and a peer whose role has not arrived put nobody south.
    ///
    /// Such a peer is asked for nothing and told the end of nothing: the hat of a south region sends
    /// no Interest, and a client sent one gives up (`zenoh/src/net/routing/hat/client/interests.rs` @
    /// `unreachable!("south-bound client hat")`). Nothing is lost by it, as a node south of another
    /// pushes what it declares north unasked (`zenoh/src/net/routing/hat/client/pubsub.rs` @
    /// `fn propagate_subscriber(`).
    pub const fn stands_north(self) -> bool {
        match self.peer {
            Some(peer) => places_south(self.own, self.own_bound, peer, self.peer_bound),
            None => false,
        }
    }

    /// Whether the peer stands north of this node ([`Self::stands_north`] of the link as the peer
    /// sees it). The node a peer asks is one that holds it south
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `.filter(|f| f.remote_bound.is_south())`), a client gateway among them.
    pub const fn stands_south(self) -> bool {
        match self.peer {
            Some(peer) => places_south(peer, self.peer_bound, self.own, self.own_bound),
            None => false,
        }
    }
}

/// Whether `placer`, which announced `placer_bound` for `placed`, places it in a region of its
/// south, `placed` having announced `placed_bound` for it ([`LinkEnds::stands_north`]). A placed
/// node that says it holds the placer south is placed north, or not at all where the placer says
/// the same; otherwise the placer's own bound decides, and without one the roles, numbered from
/// the north down, compare.
const fn places_south(
    placer: WhatAmI,
    placer_bound: Option<Bound>,
    placed: WhatAmI,
    placed_bound: Option<Bound>,
) -> bool {
    !matches!(placed_bound, Some(Bound::South))
        && match placer_bound {
            Some(bound) => bound.is_south(),
            None => placer.to_api() < placed.to_api(),
        }
}

/// An Interest a node sends, as the rules of its receiver read it ([`wire_legality`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterestSent {
    /// An Interest that asks: for what is declared now (`current`), for what is declared later
    /// (`future`), for subscribers or queryables (`entities`) and for tokens (`tokens`).
    Ask {
        current: bool,
        future: bool,
        entities: bool,
        tokens: bool,
    },
    /// The Final that ends an Interest.
    Final,
}

/// What a peer session asks the peers beside it, by the session's two policies of it: whether it
/// asks them for subscribers and queryables (`peer-asks-peers-entities`), and whether it ends on
/// them the Interests it asked (`peer-ends-asks-on-peers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerAsks {
    pub entities: crate::policy::PeerAsksPeersEntities,
    pub ends: crate::policy::PeerEndsAsksOnPeers,
}

impl PeerAsks {
    /// The two policies as the session's snapshot `policy` holds them.
    pub const fn of(policy: &crate::policy::SessionPolicy) -> Self {
        Self {
            entities: policy.peer_asks_peers_entities(),
            ends: policy.peer_ends_asks_on_peers(),
        }
    }
}

/// What the receiver of a message does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireVerdict {
    /// Taken.
    Legal,
    /// Refused with a log, and nothing else.
    Dropped,
    /// A `debug_assert!` of the receiver fails: a build with debug assertions aborts, any other
    /// goes on with its tables out of step.
    DebugAbort,
    /// An `unreachable!` of the receiver: it aborts in every build.
    Abort,
}

/// What the peer at the far end of `ends` does with `sent`, sent by a node whose policies say
/// what it asks the peers beside it (`asks`): the one table of which Interests a link may carry
/// (docs/design/wire-legality.md). The link's direction is read each way, by
/// [`LinkEnds::stands_north`] and [`LinkEnds::stands_south`], and a peer whose role has not
/// arrived is judged by nothing.
///
/// - An Interest from a router is refused by every receiver
///   (`zenoh/src/net/routing/dispatcher/interests.rs` @
///   `"Ignoring interest from router (unsupported)"`).
/// - A node south of the sender is asked nothing and told no Final: a client's north face is the
///   client hat, which handles neither (`zenoh/src/net/routing/hat/client/interests.rs` @
///   `unreachable!("south-bound client hat")`), and nothing is lost by it, as a client pushes
///   its declarations north unasked (`zenoh/src/net/routing/hat/client/pubsub.rs` @
///   `fn propagate_subscriber(`, and zenoh-pico's `vendor/zenoh-pico/src/net/primitives.c`
///   @ `z_result_t _z_send_declare(_z_session_t *zn, const _z_network_message_t *n_msg) {`).
/// - A node north of the sender takes either, but for an Interest asking only for the current for
///   anything but tokens (`zenoh/src/net/routing/dispatcher/interests.rs` @
///   `"Current interests may only refer to tokens (illegal)"`).
/// - A peer beside the sender is one of the original its policies name. zenoh's north-bound peer
///   hat answers current subscribers and queryables only to a face south of it
///   (`zenoh/src/net/routing/hat/peer/interests.rs` @
///   `debug_assert!(ctx.src_face.region.bound().is_south());`) and ends no Interest
///   (@ `debug_assert!(!self.region().bound().is_north());`); zenoh-pico's takes both. Two
///   routers end none either (`zenoh/src/net/routing/hat/router/interests.rs` @
///   `fn unregister_interest(`).
pub fn wire_legality(ends: LinkEnds, sent: InterestSent, asks: PeerAsks) -> WireVerdict {
    use crate::policy::{PeerAsksPeersEntities, PeerEndsAsksOnPeers};
    let LinkEnds { own, peer, .. } = ends;
    let Some(remote) = peer else {
        return WireVerdict::Legal;
    };
    let south = ends.stands_north();
    let north = ends.stands_south();
    let beside_peer = own == WhatAmI::Peer && remote == WhatAmI::Peer && !south && !north;
    match sent {
        InterestSent::Ask { .. } if own == WhatAmI::Router => WireVerdict::Dropped,
        InterestSent::Ask { .. } if south && remote == WhatAmI::Client => WireVerdict::Abort,
        InterestSent::Ask { .. } if south => WireVerdict::Dropped,
        InterestSent::Ask {
            current,
            future,
            entities,
            ..
        } if beside_peer && entities => match in_build(asks.entities) {
            PeerAsksPeersEntities::WhenARouter => WireVerdict::Legal,
            // zenoh's dispatcher drops an Interest asking only for the current before its hat reads it.
            PeerAsksPeersEntities::Never if current && !future => WireVerdict::Dropped,
            PeerAsksPeersEntities::Never if current => WireVerdict::DebugAbort,
            PeerAsksPeersEntities::Never => WireVerdict::Legal,
        },
        InterestSent::Ask {
            current,
            future,
            entities,
            tokens,
        } if current && !future && (entities || !tokens) => WireVerdict::Dropped,
        InterestSent::Ask { .. } => WireVerdict::Legal,
        InterestSent::Final if north => WireVerdict::Legal,
        InterestSent::Final if south && remote == WhatAmI::Client => WireVerdict::Abort,
        InterestSent::Final
            if beside_peer && in_build(asks.ends) == PeerEndsAsksOnPeers::Always =>
        {
            WireVerdict::Legal
        }
        // Two clients meet nowhere: the link has no receiver's rule to break.
        InterestSent::Final if own == WhatAmI::Client && remote == WhatAmI::Client => {
            WireVerdict::Legal
        }
        InterestSent::Final => WireVerdict::DebugAbort,
    }
}

/// Whether the link `ends` carries the Interest or Final `sent` from this node to its peer,
/// under the node's policies `asks`: the one question every Interest and Final a
/// link would send is asked. A node south of this one is asked nothing and told no end, whatever
/// it would make of either, as it pushes north what it declares unasked. Any other peer is sent
/// only what its receiver takes ([`wire_legality`] reads it legal): one it would drop goes
/// unanswered, and a sender waiting on it would wait for nothing. An Interest that asks for what
/// is declared later goes only where its Final is taken too, since an Interest whose end the peer
/// cannot take would stand there for good. Every one is carried while the peer's role has not
/// arrived.
///
/// Read as that table by pairs of roles: a router carries nothing to any peer, which stands south
/// of it or, a router, ignores what it asks; a peer beside a peer, which neither holds south,
/// carries what the two policies say; any other pair carries all but an Interest for what stands
/// now that asks for more than tokens, which every receiver drops. A send reads one word of it, the pair's mask of the 17
/// things a link may be sent ([`InterestSent::place`]), worked out when the crate is built
/// (`carried_by`).
pub const fn carries_interest(ends: LinkEnds, sent: InterestSent, asks: PeerAsks) -> bool {
    let Some(remote) = ends.peer else {
        return true;
    };
    if matches!(ends.own, WhatAmI::Router) || ends.stands_north() {
        return false;
    }
    let beside =
        matches!((ends.own, remote), (WhatAmI::Peer, WhatAmI::Peer)) && !ends.stands_south();
    let mask = if beside {
        use crate::policy::{PeerAsksPeersEntities as E, PeerEndsAsksOnPeers as F};
        match (asks.entities, asks.ends) {
            (E::Never, F::Never) => BESIDE_PEER[0],
            (E::Never, F::Always) => BESIDE_PEER[1],
            (E::WhenARouter, F::Never) => BESIDE_PEER[2],
            (E::WhenARouter, F::Always) => BESIDE_PEER[3],
        }
    } else {
        ELSEWHERE
    };
    mask >> sent.place() & 1 != 0
}

impl InterestSent {
    /// Its place among the 17 things a link may be sent, the bit of it in a mask of them
    /// ([`carries_interest`]): an Interest by its four answers, `current` lowest, and the Final
    /// last.
    pub const fn place(self) -> u32 {
        match self {
            Self::Ask {
                current,
                future,
                entities,
                tokens,
            } => {
                current as u32
                    | (future as u32) << 1
                    | (entities as u32) << 2
                    | (tokens as u32) << 3
            }
            Self::Final => 16,
        }
    }

    /// The one at `place` ([`Self::place`]), the Final for every place past the Interests'.
    pub const fn at(place: u32) -> Self {
        if place >= 16 {
            return Self::Final;
        }
        Self::Ask {
            current: place & 1 != 0,
            future: place & 2 != 0,
            entities: place & 4 != 0,
            tokens: place & 8 != 0,
        }
    }
}

/// Whether a link from a peer or a client that does not stand north of its peer carries `sent`:
/// beside a peer (`beside_peer`) as the session's policies `asks` say, elsewhere all but what
/// every receiver drops. An Interest for what is declared later goes only where its Final is taken.
const fn carried_by(beside_peer: bool, asks: PeerAsks, sent: InterestSent) -> bool {
    use crate::policy::{PeerAsksPeersEntities, PeerEndsAsksOnPeers};
    let end_taken = !beside_peer || matches!(in_build(asks.ends), PeerEndsAsksOnPeers::Always);
    match sent {
        InterestSent::Final => end_taken,
        InterestSent::Ask {
            current,
            future,
            entities,
            tokens,
        } => {
            let taken = if beside_peer && entities {
                !current || matches!(in_build(asks.entities), PeerAsksPeersEntities::WhenARouter)
            } else {
                !(current && !future && (entities || !tokens))
            };
            taken && (!future || end_taken)
        }
    }
}

/// The mask of what [`carried_by`] carries, one bit at each place ([`InterestSent::place`]).
const fn carried_mask(beside_peer: bool, asks: PeerAsks) -> u32 {
    let mut mask = 0;
    let mut place = 0;
    while place <= 16 {
        if carried_by(beside_peer, asks, InterestSent::at(place)) {
            mask |= 1 << place;
        }
        place = place.wrapping_add(1);
    }
    mask
}

/// The masks of a peer beside a peer, by `peer-asks-peers-entities` and then
/// `peer-ends-asks-on-peers`, `never` first in each.
const BESIDE_PEER: [u32; 4] = {
    use crate::policy::{PeerAsksPeersEntities as E, PeerEndsAsksOnPeers as F};
    const fn beside(entities: E, ends: F) -> u32 {
        carried_mask(true, PeerAsks { entities, ends })
    }
    [
        beside(E::Never, F::Never),
        beside(E::Never, F::Always),
        beside(E::WhenARouter, F::Never),
        beside(E::WhenARouter, F::Always),
    ]
};

/// The mask of every other pair a link may carry an Interest on, which no policy moves.
const ELSEWHERE: u32 = carried_mask(
    false,
    PeerAsks {
        entities: crate::policy::PeerAsksPeersEntities::Never,
        ends: crate::policy::PeerEndsAsksOnPeers::Never,
    },
);

/// The interest id the envelope of a declaration sent for `cause` over `face` carries, under
/// the session's `initial-push-interest-id` `policy`: the one rule of it.
///
/// An answer carries the id of the Interest it answers, and a declaration sent as it is made
/// carries none. The push to a peer the session meets carries the initial interest's id where
/// the policy is `zero` and the face is the peer hat's, as zenoh-pico writes it
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `_Z_RETURN_IF_ERR(_z_interest_send_decl_subscriber(zn, 0, peer, NULL));`), and none under
/// `none`, as zenoh's peer writes it (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
/// `it's not because of initial interest that we push subscribers to north-bound peers.`).
/// On every other face the push carries none whatever the policy: a router refuses a token
/// with one from a node south of it ([`DeclaredFace::NorthBound`]), and no other face is
/// ended by the initial interest's `DeclareFinal`.
pub const fn declaration_interest(
    cause: DeclarationCause,
    face: DeclaredFace,
    policy: crate::policy::InitialPushInterestId,
) -> Option<u64> {
    match cause {
        DeclarationCause::InterestReply(id) => Some(id),
        DeclarationCause::Spontaneous => None,
        DeclarationCause::InitialPush => match (face, in_build(policy)) {
            (DeclaredFace::PeerHat, crate::policy::InitialPushInterestId::Zero) => {
                Some(INITIAL_INTEREST_ID)
            }
            _ => None,
        },
    }
}

/// The `sessions[].region` string upstream writes: the region, or
/// `"unknown"` where it cannot be computed
/// (`zenoh/src/net/runtime/adminspace.rs`
/// @ `"region": transport_unicast_to_region(transport).map_or_else(|| "unknown".to_string(), |r| r.to_string())`).
///
/// `alloc`-gated with its only caller (`SessionLinkActions::admin_region`,
/// whose module is itself `alloc`-only).
#[cfg(feature = "alloc")]
pub fn admin_region(mode: WhatAmI, remote: Option<WhatAmI>, remote_bound: Option<Bound>) -> String {
    let mut out = String::new();
    // A `String` takes every write.
    let _ = write_admin_region(&mut out, mode, remote, remote_bound);
    out
}

/// `admin_region` written into `out`, with no allocation of its own (fixed-memory
/// step S9c): the one derivation of the string, for a node that writes a session row
/// into fixed text. `admin_region` is this over a `String`.
pub fn write_admin_region(
    out: &mut dyn core::fmt::Write,
    mode: WhatAmI,
    remote: Option<WhatAmI>,
    remote_bound: Option<Bound>,
) -> core::fmt::Result {
    match remote.and_then(|r| region_of(mode, r, remote_bound)) {
        Some(region) => write!(out, "{region}"),
        None => out.write_str("unknown"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_codecs::ext_zint::ExtZint;
    use WhatAmI::{Client, Peer, Router};

    /// A node stands north of the peers whose face it places in a region of its south, for every
    /// pair of roles and every bound the peer announced, and of none whose role has not arrived.
    /// The bound the node announced places the peer by itself, but for a placing upstream refuses.
    /// Turned red by a compare that takes equal roles, one written the other way round, or a bound
    /// either end announced read as none.
    #[test]
    fn a_node_stands_north_of_the_peers_it_places_south() {
        for own in [Router, Peer, Client] {
            for peer in [Router, Peer, Client] {
                for peer_bound in [None, Some(Bound::North), Some(Bound::South)] {
                    let ends = LinkEnds {
                        own,
                        own_bound: None,
                        peer: Some(peer),
                        peer_bound,
                    };
                    assert_eq!(
                        ends.stands_north(),
                        DeclaredFace::of(own, Some(peer), peer_bound) == DeclaredFace::SouthBound,
                        "{own:?} meeting {peer:?}, told {peer_bound:?}"
                    );
                }
            }
            assert!(
                !LinkEnds::auto(own, None).stands_north(),
                "{own:?} meeting no role"
            );
            assert!(
                !LinkEnds::auto(own, None).stands_south(),
                "no role north of {own:?}"
            );
        }
        // (own, own_bound, peer, peer_bound, own north of peer)
        for (own, own_bound, peer, peer_bound, north) in [
            (Client, Some(Bound::South), Peer, None, true),
            (Peer, Some(Bound::South), Peer, Some(Bound::North), true),
            (Router, Some(Bound::North), Peer, None, false),
            (Peer, Some(Bound::South), Peer, Some(Bound::South), false),
        ] {
            let ends = LinkEnds {
                own,
                own_bound,
                peer: Some(peer),
                peer_bound,
            };
            assert_eq!(ends.stands_north(), north, "{ends:?}");
        }
    }

    /// A peer that a client gateway holds in its south is told so on the gateway's Open and
    /// stands south of it, so it asks the gateway for what its publisher's write filter needs and
    /// tells it the end, as upstream's peer asks the faces whose remote holds it south. The
    /// gateway, which places the peer south by its own partition, asks it nothing, and a peer
    /// gateway is no peer beside the peer it holds south. CONTROL: on the `Auto` preset a peer
    /// stands north of a client and asks it nothing. Turned red by `LinkEnds::stands_north`
    /// reading the two roles alone, which leaves a peer behind a client gateway unanswered, or by
    /// `LinkEnds::stands_south` not reading the link from the peer's end.
    #[test]
    fn a_peer_south_of_a_client_gateway_asks_it() {
        use crate::policy::{PeerAsksPeersEntities as E, PeerEndsAsksOnPeers as F};
        let filter = InterestSent::Ask {
            current: true,
            future: true,
            entities: true,
            tokens: false,
        };
        let peer = LinkEnds {
            own: Peer,
            own_bound: None,
            peer: Some(Client),
            peer_bound: Some(Bound::South),
        };
        let gateway = LinkEnds {
            own: Client,
            own_bound: Some(Bound::South),
            peer: Some(Peer),
            peer_bound: None,
        };
        assert!(!peer.stands_north() && peer.stands_south(), "{peer:?}");
        assert!(
            gateway.stands_north() && !gateway.stands_south(),
            "{gateway:?}"
        );
        let zenoh = PeerAsks {
            entities: E::Never,
            ends: F::Never,
        };
        let pico = PeerAsks {
            entities: E::WhenARouter,
            ends: F::Always,
        };
        for asks in [zenoh, pico] {
            for sent in [filter, InterestSent::Final] {
                assert!(
                    carries_interest(peer, sent, asks),
                    "to the gateway, {sent:?}"
                );
                assert_eq!(
                    wire_legality(peer, sent, asks),
                    WireVerdict::Legal,
                    "{sent:?}"
                );
                assert!(
                    !carries_interest(gateway, sent, asks),
                    "to its south, {sent:?}"
                );
                assert!(
                    !carries_interest(LinkEnds::auto(Peer, Some(Client)), sent, asks),
                    "CONTROL: a client on the Auto preset, {sent:?}"
                );
            }
        }
        let held = LinkEnds {
            own: Peer,
            own_bound: None,
            peer: Some(Peer),
            peer_bound: Some(Bound::South),
        };
        assert!(held.stands_south(), "{held:?}");
        assert!(
            carries_interest(held, filter, zenoh),
            "a peer gateway is asked as a node north, not as a peer beside"
        );
    }

    /// Each pair of roles lands on the face its placing gives it, and a peer whose role has not
    /// arrived on none. Turned red by a router meeting a router read as the peer hat (the guard
    /// `if mode == WhatAmI::Peer` dropped), or a client meeting a router read as south-bound.
    #[test]
    fn each_pair_of_roles_meets_on_its_face() {
        for (mode, remote, face) in [
            (Peer, Peer, DeclaredFace::PeerHat),
            (Router, Peer, DeclaredFace::SouthBound),
            (Router, Client, DeclaredFace::SouthBound),
            (Peer, Client, DeclaredFace::SouthBound),
            (Client, Router, DeclaredFace::NorthBound),
            (Peer, Router, DeclaredFace::NorthBound),
            (Client, Peer, DeclaredFace::NorthBound),
            (Router, Router, DeclaredFace::RouterMesh),
            (Client, Client, DeclaredFace::Unplaced),
        ] {
            assert_eq!(
                DeclaredFace::of(mode, Some(remote), None),
                face,
                "{mode:?} meeting {remote:?}"
            );
            assert_eq!(
                sends_initial_interest_final(mode, remote, None),
                face == DeclaredFace::PeerHat,
                "{mode:?} meeting {remote:?}: the face the initial interest's Final ends"
            );
        }
        assert_eq!(DeclaredFace::of(Peer, None, None), DeclaredFace::Unplaced);
        // A peer that announced it holds this node south of it is no peer hat's.
        assert_eq!(
            DeclaredFace::of(Peer, Some(Peer), Some(Bound::South)),
            DeclaredFace::NorthBound
        );
    }

    /// Every pair of roles and every kind of Interest against the table of
    /// docs/design/wire-legality.md, under zenoh's values of the two policies and zenoh-pico's.
    /// A node south of the sender is asked and ended nothing under either; a peer beside it is
    /// asked for entities and ended on only under zenoh-pico's values; a router asks nothing.
    /// Turned red by the south arms (`south && remote == WhatAmI::Client`) dropped, by a policy
    /// value read the other way round, or by a Future Interest carried where its Final is not.
    #[test]
    fn each_role_carries_the_interests_its_peer_takes() {
        use crate::policy::{PeerAsksPeersEntities as E, PeerEndsAsksOnPeers as F};
        let zenoh = PeerAsks {
            entities: E::Never,
            ends: F::Never,
        };
        let pico = PeerAsks {
            entities: E::WhenARouter,
            ends: F::Always,
        };
        let filter = InterestSent::Ask {
            current: true,
            future: true,
            entities: true,
            tokens: false,
        };
        let subscriber = InterestSent::Ask {
            current: false,
            future: true,
            entities: false,
            tokens: true,
        };
        let get = InterestSent::Ask {
            current: true,
            future: false,
            entities: false,
            tokens: true,
        };
        let only_now = InterestSent::Ask {
            current: true,
            future: false,
            entities: true,
            tokens: false,
        };
        // (own, peer, sent, zenoh's verdict, zenoh-pico's verdict)
        use WireVerdict::{Abort, DebugAbort, Dropped, Legal};
        let rows = [
            (Peer, Client, filter, Abort, Abort),
            (Peer, Client, subscriber, Abort, Abort),
            (Peer, Client, get, Abort, Abort),
            (Peer, Client, InterestSent::Final, Abort, Abort),
            (Router, Client, filter, Dropped, Dropped),
            (Router, Client, InterestSent::Final, Abort, Abort),
            (Router, Peer, subscriber, Dropped, Dropped),
            (Router, Peer, InterestSent::Final, DebugAbort, DebugAbort),
            (Router, Router, filter, Dropped, Dropped),
            (Router, Router, InterestSent::Final, DebugAbort, DebugAbort),
            (Peer, Peer, filter, DebugAbort, Legal),
            (Peer, Peer, only_now, Dropped, Legal),
            (Peer, Peer, subscriber, Legal, Legal),
            (Peer, Peer, get, Legal, Legal),
            (Peer, Peer, InterestSent::Final, DebugAbort, Legal),
            (Peer, Router, filter, Legal, Legal),
            (Peer, Router, only_now, Dropped, Dropped),
            (Peer, Router, InterestSent::Final, Legal, Legal),
            (Client, Peer, filter, Legal, Legal),
            (Client, Router, subscriber, Legal, Legal),
            (Client, Router, InterestSent::Final, Legal, Legal),
            (Client, Client, InterestSent::Final, Legal, Legal),
        ];
        for (own, peer, sent, under_zenoh, under_pico) in rows {
            assert_eq!(
                wire_legality(LinkEnds::auto(own, Some(peer)), sent, zenoh),
                under_zenoh,
                "{own:?} to {peer:?}, {sent:?}, zenoh's values"
            );
            assert_eq!(
                wire_legality(LinkEnds::auto(own, Some(peer)), sent, pico),
                under_pico,
                "{own:?} to {peer:?}, {sent:?}, zenoh-pico's values"
            );
        }
        for sent in [filter, subscriber, get, InterestSent::Final] {
            assert_eq!(
                wire_legality(LinkEnds::auto(Peer, None), sent, zenoh),
                Legal,
                "a peer whose role has not arrived is judged by nothing"
            );
        }
    }

    /// A link carries an Interest only where its peer takes it and, for one that asks for what is
    /// declared later, its Final too: a peer beside the sender is asked a liveliness
    /// subscriber's Interest under zenoh-pico's values and not under zenoh's, though zenoh's peer
    /// takes the Interest itself, as it would not take its end; a liveliness get, which has no
    /// Final, is carried under both. A node south of the sender is carried nothing, though a
    /// peer south of a router would only drop the router's Interest, and neither is an Interest
    /// its receiver drops: a router's get to a router, or what asks a peer for key expressions
    /// alone. CONTROL: a router north of the sender is carried both. Turned red by
    /// `carries_interest` judging the Interest alone, reading no direction itself, or carrying
    /// what its receiver drops.
    #[test]
    fn a_link_carries_an_interest_only_where_its_end_is_taken_too() {
        use crate::policy::{PeerAsksPeersEntities as E, PeerEndsAsksOnPeers as F};
        let subscriber = InterestSent::Ask {
            current: false,
            future: true,
            entities: false,
            tokens: true,
        };
        let get = InterestSent::Ask {
            current: true,
            future: false,
            entities: false,
            tokens: true,
        };
        let zenoh = PeerAsks {
            entities: E::Never,
            ends: F::Never,
        };
        let pico = PeerAsks {
            entities: E::WhenARouter,
            ends: F::Always,
        };
        assert!(!carries_interest(
            LinkEnds::auto(Peer, Some(Peer)),
            subscriber,
            zenoh
        ));
        assert!(carries_interest(
            LinkEnds::auto(Peer, Some(Peer)),
            subscriber,
            pico
        ));
        assert!(carries_interest(
            LinkEnds::auto(Peer, Some(Peer)),
            get,
            zenoh
        ));
        assert!(!carries_interest(
            LinkEnds::auto(Peer, Some(Client)),
            get,
            pico
        ));
        let keyexprs_now = InterestSent::Ask {
            current: true,
            future: false,
            entities: false,
            tokens: false,
        };
        for asks in [zenoh, pico] {
            assert!(!carries_interest(
                LinkEnds::auto(Router, Some(Peer)),
                keyexprs_now,
                asks
            ));
            assert!(
                !carries_interest(LinkEnds::auto(Peer, Some(Peer)), keyexprs_now, asks),
                "dropped by its receiver, so not carried"
            );
            assert!(
                !carries_interest(LinkEnds::auto(Router, Some(Router)), get, asks),
                "a router ignores a router's Interest, so its get goes nowhere"
            );
        }
        for asks in [zenoh, pico] {
            assert!(
                carries_interest(LinkEnds::auto(Peer, Some(Router)), subscriber, asks),
                "CONTROL: a router north of the peer"
            );
        }
    }
    /// Each of the 17 things a link may be sent has a place of its own, and the one at a place is
    /// the one that has it, so a mask read at a place reads what was sent. Turned red by a place
    /// two answers share, or by `InterestSent::at` reading a bit `place` does not write.
    #[test]
    fn each_thing_sent_has_a_place_of_its_own() {
        for place in 0..=16 {
            assert_eq!(InterestSent::at(place).place(), place, "{place}");
        }
        assert_eq!(InterestSent::at(17), InterestSent::Final);
    }

    /// The rule a link reads is the table's, for every pair of roles, a peer whose role has not
    /// arrived, each end placing the other south by its own partition, every Interest and Final
    /// and every value of the two policies: carried where the sender does not stand north of the
    /// peer and its receiver takes what is sent, and an Interest that asks for what is declared
    /// later goes only where its Final is taken too. A router asks nothing, so it tells no end
    /// either. Turned red by an arm of `carries_interest` the table does not bear out, such as a
    /// router's get to a router carried, a peer's Interest for entities to come carried to a peer
    /// under `never`, or a peer gateway's south peer judged as a peer beside it.
    #[test]
    fn a_link_carries_only_what_its_receiver_takes() {
        use crate::policy::{PeerAsksPeersEntities as E, PeerEndsAsksOnPeers as F};
        let asked = (0..16u8).map(|bits| InterestSent::Ask {
            current: bits & 1 != 0,
            future: bits & 2 != 0,
            entities: bits & 4 != 0,
            tokens: bits & 8 != 0,
        });
        let sents: alloc::vec::Vec<InterestSent> = asked.chain([InterestSent::Final]).collect();
        // Only a router places a router south (`zenoh/src/net/runtime/region.rs` @
        // `"Router regions cannot be subregions of non-router regions (unsupported)"`).
        let refused =
            |placer: WhatAmI, placed: Option<WhatAmI>| placed == Some(Router) && placer != Router;
        let mut excluded = 0;
        for own in [Router, Peer, Client] {
            for peer in [None, Some(Router), Some(Peer), Some(Client)] {
                for (own_bound, peer_bound) in [
                    (None, None),
                    (Some(Bound::South), None),
                    (None, Some(Bound::South)),
                ] {
                    if (own_bound.is_some() && refused(own, peer))
                        || (peer_bound.is_some() && peer.is_some_and(|p| refused(p, Some(own))))
                    {
                        continue;
                    }
                    let ends = LinkEnds {
                        own,
                        own_bound,
                        peer,
                        peer_bound,
                    };
                    for (entities, ends_on) in [
                        (E::Never, F::Never),
                        (E::Never, F::Always),
                        (E::WhenARouter, F::Never),
                        (E::WhenARouter, F::Always),
                    ] {
                        let asks = PeerAsks {
                            entities,
                            ends: ends_on,
                        };
                        let taken = |sent| wire_legality(ends, sent, asks) == WireVerdict::Legal;
                        let router_asks = own == Router && peer.is_some();
                        for &sent in &sents {
                            let to_come = matches!(sent, InterestSent::Ask { future: true, .. });
                            let table = !router_asks
                                && !ends.stands_north()
                                && taken(sent)
                                && (!to_come || taken(InterestSent::Final));
                            excluded += usize::from(!table);
                            assert_eq!(
                                carries_interest(ends, sent, asks),
                                table,
                                "{ends:?}, {sent:?}, {asks:?}"
                            );
                        }
                    }
                }
            }
        }
        assert!(excluded > 0, "CONTROL: the table excludes some sends");
    }

    /// The envelope's rule over the policy's two values and the three faces a declaration is
    /// sent to: the push carries the initial interest's id on the peer hat's face under `zero`
    /// alone; a router's south-bound face and a client's face to a router carry none under
    /// either value; an answer carries its Interest's id and a declaration sent as it is made
    /// none, on every face under every value. Turned red by the arm
    /// `(DeclaredFace::PeerHat, crate::policy::InitialPushInterestId::Zero)` widened to any
    /// face or any value, or by an answer written without its id.
    #[test]
    fn the_envelope_marks_the_push_to_a_peer_hat_alone_and_under_zero_alone() {
        use crate::policy::InitialPushInterestId::{None as Unmarked, Zero};
        for policy in [Unmarked, Zero] {
            for face in [
                DeclaredFace::PeerHat,
                DeclaredFace::SouthBound,
                DeclaredFace::NorthBound,
                DeclaredFace::RouterMesh,
                DeclaredFace::Unplaced,
            ] {
                let pushed = declaration_interest(DeclarationCause::InitialPush, face, policy);
                let marked = face == DeclaredFace::PeerHat && policy == Zero;
                assert_eq!(
                    pushed,
                    marked.then_some(INITIAL_INTEREST_ID),
                    "the push over {face:?} under {policy:?}"
                );
                assert_eq!(
                    declaration_interest(DeclarationCause::Spontaneous, face, policy),
                    None,
                    "a declaration as it is made over {face:?} under {policy:?}"
                );
                assert_eq!(
                    declaration_interest(DeclarationCause::InterestReply(9), face, policy),
                    Some(9),
                    "an answer over {face:?} under {policy:?}"
                );
            }
        }
    }

    fn z64(header: u8, value: u64) -> ExtEntryOwned {
        ExtEntryOwned {
            header,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value }),
        }
    }

    /// Every (mode, remote) pair with no bound announced, against
    /// `compute_auto_region`'s table read at the pin.
    #[test]
    fn with_no_bound_the_region_is_the_auto_table() {
        let south = |m| Some(Region::default_south(m));
        let cases = [
            (Router, Router, Some(Region::North)),
            (Router, Peer, south(Peer)),
            (Router, Client, south(Client)),
            (Peer, Router, Some(Region::North)),
            (Peer, Peer, Some(Region::North)),
            (Peer, Client, south(Client)),
            (Client, Router, Some(Region::North)),
            (Client, Peer, Some(Region::North)),
            (Client, Client, None),
        ];
        for (mode, remote, want) in cases {
            assert_eq!(
                region_of(mode, remote, None),
                want,
                "{mode:?} <- {remote:?}"
            );
        }
    }

    /// A remote that calls us south is in our north, whatever the modes:
    /// `(None, Some(Bound::South)) => Ok((Region::North, Bound::South))`.
    #[test]
    fn a_remote_that_calls_us_south_is_north() {
        for mode in [Router, Peer, Client] {
            for remote in [Router, Peer, Client] {
                assert_eq!(
                    region_of(mode, remote, Some(Bound::South)),
                    Some(Region::North)
                );
            }
        }
    }

    /// A remote that calls us north keeps the auto region only where the auto
    /// preset also calls it north; elsewhere upstream bails.
    #[test]
    fn a_remote_that_calls_us_north_must_agree_with_the_auto_preset() {
        assert_eq!(
            region_of(Router, Client, Some(Bound::North)),
            Some(Region::default_south(Client))
        );
        assert_eq!(
            region_of(Peer, Peer, Some(Bound::North)),
            Some(Region::North)
        );
        assert_eq!(region_of(Client, Router, Some(Bound::North)), None);
        assert_eq!(region_of(Client, Client, Some(Bound::North)), None);
    }

    /// `compute_multicast_region`, one line per mode: a peer's group is north,
    /// a router's is the default south peer region, a client has none.
    #[test]
    fn a_nodes_multicast_group_is_in_the_pins_region() {
        assert_eq!(multicast_region(Peer), Some(Region::North));
        assert_eq!(multicast_region(Router), Some(Region::default_south(Peer)));
        assert_eq!(multicast_region(Client), None);
    }

    /// `compute_multicast_region_of`, every pair: three are placed, the other
    /// six are the pin's `bail!`.
    #[test]
    fn a_multicast_member_is_placed_by_the_pins_three_pairs() {
        let placed = multicast_region_and_bound_of;
        assert_eq!(
            placed(Peer, Peer),
            Some((Region::North, Bound::North)),
            "peer-peer"
        );
        assert_eq!(
            placed(Router, Peer),
            Some((Region::default_south(Peer), Bound::North)),
            "a router's group member is a peer in its south peer region"
        );
        assert_eq!(
            placed(Peer, Router),
            Some((Region::North, Bound::South)),
            "peer-router"
        );
        for (mode, remote) in [
            (Router, Router),
            (Router, Client),
            (Peer, Client),
            (Client, Router),
            (Client, Peer),
            (Client, Client),
        ] {
            assert_eq!(placed(mode, remote), None, "{mode:?} <- {remote:?}");
        }
    }

    /// The group's own region and the region of the member a router places in
    /// it are one region, which is why a member's Put is a Put from the region
    /// the router's unicast peers are in.
    #[test]
    fn a_routers_group_member_shares_the_region_of_its_unicast_peers() {
        let group = multicast_region(Router).expect("a router has a group");
        let (member, _) = multicast_region_and_bound_of(Router, Peer).expect("a peer member");
        let unicast_peer = region_of(Router, Peer, None).expect("a unicast peer");
        assert_eq!(group, member);
        assert_eq!(member, unicast_peer);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn regions_render_as_upstream_displays_them() {
        assert_eq!(admin_region(Peer, Some(Client), None), "south:0:client");
        assert_eq!(admin_region(Router, Some(Peer), None), "south:0:peer");
        assert_eq!(admin_region(Peer, Some(Peer), None), "north");
        assert_eq!(admin_region(Client, Some(Client), None), "unknown");
        assert_eq!(admin_region(Peer, None, None), "unknown");
        assert_eq!(alloc::format!("{}", Region::Local), "local");
    }

    /// Absent, both bounds, upstream's truncation, and the refusal.
    #[test]
    fn the_bound_is_read_as_upstream_reads_it() {
        assert_eq!(peer_remote_bound(&[]), Ok(None));
        assert_eq!(
            peer_remote_bound(&[z64(REMOTE_BOUND_EXT_HEADER, 0)]),
            Ok(Some(Bound::North))
        );
        assert_eq!(
            peer_remote_bound(&[z64(REMOTE_BOUND_EXT_HEADER, 1)]),
            Ok(Some(Bound::South))
        );
        assert_eq!(
            peer_remote_bound(&[z64(REMOTE_BOUND_EXT_HEADER, 256)]),
            Ok(Some(Bound::North)),
            "`ext.value as u8` truncates 256 to 0"
        );
        assert_eq!(
            peer_remote_bound(&[z64(REMOTE_BOUND_EXT_HEADER, 2)]),
            Err(InvalidBound(2))
        );
    }

    /// Id `0x7` in another encoding is a different extension.
    #[test]
    fn another_encoding_on_id_seven_is_not_the_bound() {
        let unit = ExtEntryOwned {
            header: 0x07,
            body: ExtEntryOwnedVariant::CodecZenohExtUnit(Default::default()),
        };
        assert_eq!(peer_remote_bound(&[unit]), Ok(None));
    }

    #[test]
    fn the_header_is_id_seven_z64_and_not_mandatory() {
        assert_eq!(crate::ext_header::ext_id(REMOTE_BOUND_EXT_HEADER), 0x07);
        assert!(!crate::ext_header::ext_mandatory(REMOTE_BOUND_EXT_HEADER));
    }

    /// R2864 — `Region::bound` / `Region::mode` as the pin writes them: only
    /// `North` is north, and `Local` is a CLIENT subregion.
    #[test]
    fn a_region_knows_its_bound_and_mode_as_upstream_does() {
        assert_eq!(Region::North.bound(), Bound::North);
        assert_eq!(Region::Local.bound(), Bound::South);
        assert_eq!(Region::default_south(Router).bound(), Bound::South);
        assert_eq!(Region::North.mode(), None);
        assert_eq!(Region::Local.mode(), Some(Client));
        assert_eq!(Region::South { id: 3, mode: Peer }.mode(), Some(Peer));
        assert!(Bound::North.is_north() && !Bound::North.is_south());
        assert!(Bound::South.is_south() && !Bound::South.is_north());
    }

    /// R2864 — the remote bound `compute_region_of` returns alongside the
    /// region, for every pair of modes and every announced bound, and the
    /// region half is exactly [`region_of`].
    #[test]
    fn the_remote_bound_is_returned_with_the_region() {
        // The Auto table's bound column (`compute_auto_region`).
        assert_eq!(
            region_and_bound_of(Router, Peer, None),
            Some((Region::default_south(Peer), Bound::North))
        );
        assert_eq!(
            region_and_bound_of(Router, Router, None),
            Some((Region::North, Bound::North))
        );
        assert_eq!(
            region_and_bound_of(Peer, Router, None),
            Some((Region::North, Bound::South))
        );
        assert_eq!(
            region_and_bound_of(Client, Peer, None),
            Some((Region::North, Bound::South))
        );
        // A remote that calls us south is north of us, and says so.
        assert_eq!(
            region_and_bound_of(Router, Peer, Some(Bound::South)),
            Some((Region::North, Bound::South))
        );
        for mode in [Router, Peer, Client] {
            for remote in [Router, Peer, Client] {
                for bound in [None, Some(Bound::North), Some(Bound::South)] {
                    assert_eq!(
                        region_and_bound_of(mode, remote, bound).map(|(r, _)| r),
                        region_of(mode, remote, bound),
                        "{mode:?} placing {remote:?} announcing {bound:?}"
                    );
                }
            }
        }
    }

    /// R3073 -- the initial interest is the PEER hat's, and only between two north-bound nodes.
    /// Written as the whole table of nine pairs for each of the three bounds a remote can
    /// announce, so a pair that gained the message by accident is a failing row and not a
    /// silent addition.
    #[test]
    fn only_a_peer_meeting_a_north_bound_peer_ends_its_declarations_with_the_final() {
        for mode in [Router, Peer, Client] {
            for remote in [Router, Peer, Client] {
                for bound in [None, Some(Bound::North), Some(Bound::South)] {
                    let want = mode == Peer && remote == Peer && bound != Some(Bound::South);
                    assert_eq!(
                        sends_initial_interest_final(mode, remote, bound),
                        want,
                        "{mode:?} meeting {remote:?} announcing {bound:?}"
                    );
                }
            }
        }
        assert_eq!(INITIAL_INTEREST_ID, 0, "upstream's `INITIAL_INTEREST_ID`");
    }

    /// A declaration answers a CURRENT interest only when its envelope names an interest other
    /// than the initial one: a live declaration names none, and a peer's initial declarations
    /// name the initial interest, which no session asked.
    #[test]
    fn only_an_asked_interest_makes_a_declaration_historical() {
        assert!(!answers_current_interest(None));
        assert!(!answers_current_interest(Some(INITIAL_INTEREST_ID)));
        assert!(answers_current_interest(Some(1)));
        assert!(answers_current_interest(Some(u64::from(u32::MAX))));
    }
}
