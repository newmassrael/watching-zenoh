// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// GENERATED from deploy/wz-config.toml by scripts/lib/wz_config.py --emit rust-policies.
// Do not edit: `wz_config.py --check` fails when this file is stale.

//! The policies of a build as the code reads them: each is a field of [`SessionPolicy`], the
//! snapshot a creator hands each machine. Its build defaults ([`SessionPolicy::defaults`]) are
//! the values the build's environment states as `WZ_POLICY_<NAME>`, or the declared default,
//! zenoh-pico's own value, where it states none, and a test names another value with the
//! field's `select_*`.
//!
//! A reader that names a policy by its id, as the open-stage document does, dispatches on the
//! policy's row of [`POLICIES`]; [`PROFILES`] holds the named sets of policy values a document
//! starts from: those the declaration states (`[[profile]]`), the profile of each original the
//! build can behave as, and those the build declares (`crate::profile_table`).
//!
//! Each policy's value type, an `Off` and `On` enum of its own for a bool policy, implements
//! [`PolicyValue`]: the domain the build allows (`WZ_POLICY_<NAME>_ALLOWS_<VALUE>`, an unset name
//! taking the rule of `DEFAULTS_ONLY`), the build's default, which the domain must hold, and
//! where the policy is bound. A field of [`SessionPolicy`] holds no byte for a policy whose domain
//! is one value.

use super::{build_policy_defaults_only, policy_bool, policy_choice, policy_defaults_only};

use crate::policy_binding::{
    default_is_allowed, field_held, Binding, Bound, Domain, FieldAt, HeldAt, Mutability,
    OutsideDomain, PolicyEntry, PolicyField, PolicyValue, Scope, Wire,
};
use crate::policy_document::{PolicySet, Profile, Statement};
use crate::profile_table::{
    departure, held_count, joined, OriginalProfile, OwnValue, BUILD_PROFILES,
};

/// What `WZ_POLICY_DOMAINS` states: whether an allowance the build does not state keeps
/// only the build default, else whether the target has no operating system or nothing in
/// the build selects a policy after it (no `policy-selection`); `None` for a word
/// that is neither `full` nor `defaults`.
const STATED_DOMAINS: Option<bool> = policy_defaults_only(option_env!("WZ_POLICY_DOMAINS"));

/// Whether an allowance the build does not state keeps only the build default.
const DEFAULTS_ONLY: bool = match STATED_DOMAINS {
    Some(defaults_only) => defaults_only,
    None => false,
};

/// [`DEFAULTS_ONLY`] of a policy only the build decides, which nothing after the build
/// selects: the build default alone, unless `WZ_POLICY_DOMAINS` states `full`.
const BUILD_DEFAULTS_ONLY: bool = build_policy_defaults_only(option_env!("WZ_POLICY_DOMAINS"));

const _: () = assert!(
    STATED_DOMAINS.is_some(),
    "WZ_POLICY_DOMAINS is neither `full` nor `defaults`"
);

/// `multicast-loopback`: Whether a datagram a node sends to a multicast group is also
/// delivered to members of that group on the same host. `os-default` leaves the operating
/// system's setting alone. `on` and `off` set it on every multicast socket the node opens:
/// `on` is for nodes that share a host and must hear one another, `off` for a node that
/// must not hear its own host's traffic. A build without the multicast-loopback capability
/// has only os-default.
/// Upstream: Never sets IP_MULTICAST_LOOP on a multicast socket, so each sending socket
/// keeps the operating system's setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MulticastLoopback {
    /// `os-default`.
    OsDefault,
    /// `on`.
    On,
    /// `off`.
    Off,
}

impl MulticastLoopback {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::OsDefault => "os-default",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    const CHOICES: [&str; 3] = ["os-default", "on", "off"];
    const ALL: [Self; 3] = [Self::OsDefault, Self::On, Self::Off];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_MULTICAST_LOOPBACK");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::OsDefault)
    }
}

impl Default for MulticastLoopback {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `tcp-keepalive`: Whether each TCP socket a node dials, listens on or accepts asks the
/// operating system to probe an idle connection. `on` sets the keep-alive option on every
/// one, so a peer that vanished without closing (a powered-off host, a cut cable) is found
/// by the operating system as well as by the lease. `os-default` leaves the operating
/// system's setting alone, which on most systems is off.
/// Upstream: Never sets SO_KEEPALIVE on a TCP socket it dials, listens on or accepts. zenoh
/// and zenoh-c keep the operating system's setting there (`os-default`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TcpKeepalive {
    /// `on`.
    On,
    /// `os-default`.
    OsDefault,
}

impl TcpKeepalive {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::OsDefault => "os-default",
        }
    }

    const CHOICES: [&str; 2] = ["on", "os-default"];
    const ALL: [Self; 2] = [Self::On, Self::OsDefault];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_TCP_KEEPALIVE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::On)
    }
}

impl Default for TcpKeepalive {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `udp-interface-bind`: Where a UDP socket whose endpoint names an interface (#iface=) is
/// bound. `address`, as zenoh-pico does, binds a dial's socket to the interface's address
/// and sends its multicast out of it, on a stack whose zenoh-pico port reads the name, and
/// binds a listener's socket as one that names none. `device`, as zenoh does, binds the
/// socket of a dial and of a listener to the interface itself where the system can
/// (SO_BINDTODEVICE on Linux and Android), and passes the name over where it cannot.
/// Upstream: Binds a UDP socket whose endpoint names an interface to that device by its
/// name, a dial's socket bound on the unspecified address first, on Linux and Android, and
/// passes the name over on other systems; a listener's socket is bound to it as a dial's
/// is. zenoh and zenoh-c do so (`device`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UdpInterfaceBind {
    /// `address`.
    Address,
    /// `device`.
    Device,
}

impl UdpInterfaceBind {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Device => "device",
        }
    }

    const CHOICES: [&str; 2] = ["address", "device"];
    const ALL: [Self; 2] = [Self::Address, Self::Device];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_UDP_INTERFACE_BIND");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Address)
    }
}

impl Default for UdpInterfaceBind {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `send-without-link`: What a client's write tells its program where its link failed it: a
/// put, a delete, a publisher's put or a get whose link was gone or failed the write, and
/// the flush or the stop of a batch window whose link failed what it held, where no other
/// link or group took it. `refuse`, as zenoh-pico's client does, answers that the transport
/// did not send it, and hands the session's own subscribers nothing of the put. `accept`,
/// as zenoh does, answers it sent, and a get so answered reached nobody. A peer writes to
/// each of its peers and answers by none of their writes under either value.
/// Upstream: Answers a put or a get its transport did not send as sent: the session hands
/// the message to its primitives, a call that answers nothing (`zenoh/src/api/session.rs` @
/// `primitives.send_push_consume(`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendWithoutLink {
    /// `refuse`.
    Refuse,
    /// `accept`.
    Accept,
}

impl SendWithoutLink {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Refuse => "refuse",
            Self::Accept => "accept",
        }
    }

    const CHOICES: [&str; 2] = ["refuse", "accept"];
    const ALL: [Self; 2] = [Self::Refuse, Self::Accept];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_SEND_WITHOUT_LINK");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Refuse)
    }
}

impl Default for SendWithoutLink {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `reliable-gap-reconnect`: What a node does when a frame on the reliable channel of a
/// unicast link, one it dialled to a peer or one a listener accepted, arrives with a
/// sequence number that jumped forward, which means frames were lost on the way. `off`
/// accepts the jump, which is upstream's behaviour. `until-declarations-synced` treats the
/// jump as a lost link only while the peer has not yet sent the end of its initial
/// declarations, so a session whose declaration sync was cut short is reopened and the sync
/// is redone, and a jump after that is accepted. `always` treats every forward jump on the
/// reliable channel as a lost link. The frame that showed the jump is dropped, and the
/// supervisor of a reconnecting session opens the session again and redoes the declaration
/// sync. A frame that does not advance the number is dropped as before, and the best-effort
/// channels are not affected. Only the tokio engine reconnects, so another engine ends the
/// link and leaves it to the application. The tokio and cooperative engines report the end
/// of the peer's declarations; for any other engine `until-declarations-synced` is
/// `always`. The end is awaited on a link this node accepted and on one it dialled to a
/// peer; a link it dialled to a router or a client is settled from its start, and no jump
/// on it ends it. `until-declarations-synced-when-begun` is `until-declarations-synced` on
/// a link this node dialled; on a link it accepted, a peer that lets
/// DECLARATION_SYNC_RX_NO_PROGRESS_MS pass without sending any declaration of its initial
/// interest is taken to have none to send, which settles the sync, while a peer that began
/// them is held to their end as under `until-declarations-synced`. With that limit at 0
/// nothing settles an accepted link early. A multicast group has no link to reopen: under
/// every value a member whose reliable channel jumps is kept, the gap is skipped to the new
/// number and the member's later samples are delivered.
/// Upstream: Accepts a forward jump of the reliable channel's sequence number without a
/// word: the frames in between are lost, the session stays open and nothing is repaired, so
/// a peer's declaration lost that way is never noticed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReliableGapReconnect {
    /// `off`.
    Off,
    /// `until-declarations-synced`.
    UntilDeclarationsSynced,
    /// `always`.
    Always,
    /// `until-declarations-synced-when-begun`.
    UntilDeclarationsSyncedWhenBegun,
}

impl ReliableGapReconnect {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::UntilDeclarationsSynced => "until-declarations-synced",
            Self::Always => "always",
            Self::UntilDeclarationsSyncedWhenBegun => "until-declarations-synced-when-begun",
        }
    }

    const CHOICES: [&str; 4] = [
        "off",
        "until-declarations-synced",
        "always",
        "until-declarations-synced-when-begun",
    ];
    const ALL: [Self; 4] = [
        Self::Off,
        Self::UntilDeclarationsSynced,
        Self::Always,
        Self::UntilDeclarationsSyncedWhenBegun,
    ];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_RELIABLE_GAP_RECONNECT");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Off)
    }
}

impl Default for ReliableGapReconnect {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `subscriber-overload`: What a subscriber whose callback runs off the receive path does
/// when its delivery lane is full and its declaration says nothing. `block` makes the
/// session wait for room, outside the lock the receive path holds, so the transport's own
/// backpressure is the flow control and no sample is lost. `reject` refuses the sample at
/// once: the receive path is never held, the sample is lost, and it is counted by reason
/// and by whether it was sent reliably. `keep-latest` admits the new sample and takes out
/// the newest ones already queued behind the one being delivered until it fits: the receive
/// path is never held, the newest sample is never the one lost, and each one taken out is
/// counted by how it was sent. It is for a stream whose last value is the one that matters.
/// A sample longer than the whole lane can never wait for room, so it is refused under
/// every choice. Each declaration can still state its own choice; this sets the default for
/// the ones that do not.
/// Upstream: Hands a sample to a channel handler that blocks its sender when the handler is
/// full, so a slow consumer applies backpressure into the session and no sample is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriberOverload {
    /// `block`.
    Block,
    /// `reject`.
    Reject,
    /// `keep-latest`.
    KeepLatest,
}

impl SubscriberOverload {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Reject => "reject",
            Self::KeepLatest => "keep-latest",
        }
    }

    const CHOICES: [&str; 3] = ["block", "reject", "keep-latest"];
    const ALL: [Self; 3] = [Self::Block, Self::Reject, Self::KeepLatest];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_SUBSCRIBER_OVERLOAD");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Block)
    }
}

impl Default for SubscriberOverload {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `key-set`: Which keys the receive path takes a message on (the closed key set). `open`
/// takes any key a peer sends. `closed` takes only the keys the image declares as its key
/// set, which the build generates into a read-only table: a message on any other key is
/// dropped before a subscriber is looked up, and counted by reason. A closed build that is
/// given no table takes no key at all. The selectors a peer asks with, a query or an
/// interest, are patterns and not data keys, and are answered as in an open build. `closed`
/// needs the cargo feature `key-set-closed` of wz-session-core, which compiles the mode in;
/// a build that states it without the feature does not compile, and an open build has
/// neither the code nor its bytes.
/// Upstream: Takes a message on any key a peer sends, and finds the subscribers it reaches
/// by matching that key against each subscription's pattern as text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySet {
    /// `open`.
    Open,
    /// `closed`.
    Closed,
}

impl KeySet {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }

    const CHOICES: [&str; 2] = ["open", "closed"];
    const ALL: [Self; 2] = [Self::Open, Self::Closed];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_KEY_SET");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Open)
    }
}

impl Default for KeySet {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `sn-resolution`: The width of the sequence numbers the sessions of the C interfaces
/// advertise when their configuration states none: in the InitSyn of a unicast session,
/// where the two sides take the smaller of the two advertised widths, and in the Join of a
/// multicast group, where a member refuses a Join that states another width than its own,
/// so every member of a group states the same. `bits-32` is what zenoh advertises by
/// default and what zenoh-pico always advertises. `bits-8`, `bits-16` and `bits-64` state
/// that width instead, for a peer built with a sequence-number width of its own. A
/// configuration that states `transport/link/tx/sequence_number_resolution` with a width
/// other than 32 bits is followed instead of this policy, as zenoh follows the key. A
/// session that negotiates a width below its peer's runs the narrower ring of the two; a
/// ring of 8 bits wraps after 128 frames in flight, so a narrow width asks a deployment to
/// know its traffic. The request-id resolution is not part of this policy.
/// Upstream: Advertises the 32-bit sequence-number resolution in its InitSyn and in the
/// Join of a group unless its configuration states another: zenoh reads
/// `transport/link/tx/sequence_number_resolution`, whose default is 32 bits, and zenoh-pico
/// builds in `Z_SN_RESOLUTION 0x02` with no setting for another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SnResolution {
    /// `bits-32`.
    Bits32 = 2,
    /// `bits-8`.
    Bits8 = 0,
    /// `bits-16`.
    Bits16 = 1,
    /// `bits-64`.
    Bits64 = 3,
}

impl SnResolution {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Bits32 => "bits-32",
            Self::Bits8 => "bits-8",
            Self::Bits16 => "bits-16",
            Self::Bits64 => "bits-64",
        }
    }

    /// The value's place among the values (`PolicyValue::ALL`), the bit a domain keeps
    /// for it: apart from the discriminant, which is the value's code on the wire.
    pub const fn position(self) -> usize {
        match self {
            Self::Bits32 => 0,
            Self::Bits8 => 1,
            Self::Bits16 => 2,
            Self::Bits64 => 3,
        }
    }

    const CHOICES: [&str; 4] = ["bits-32", "bits-8", "bits-16", "bits-64"];
    const ALL: [Self; 4] = [Self::Bits32, Self::Bits8, Self::Bits16, Self::Bits64];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_SN_RESOLUTION");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Bits32)
    }
}

impl Default for SnResolution {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `join-sn-resolution`: Which sequence-number width the Join of a multicast group states.
/// `own`, as zenoh-pico does, states the width the group's session runs at, the one
/// `sn-resolution` or the configuration names. `default`, as zenoh does, states the 32-bit
/// default whatever width the session runs at. A member compares the width a Join states
/// with its own under either value, so under `default` a group whose width is not 32 bits
/// refuses every Join, its own members' as zenoh's. The two values write the same Join for
/// a group of 32 bits. A build without the zenoh-session-rules capability has only own.
/// Upstream: States the 32-bit default in every Join whatever width the group's sequence
/// numbers run at (`io/zenoh-transport/src/multicast/link.rs` @
/// `resolution: Resolution::default(),`), while a member refuses a Join that states another
/// width than the one its configuration names (`io/zenoh-transport/src/multicast/rx.rs` @
/// `if join.resolution != self.manager.config.resolution {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinSnResolution {
    /// `own`.
    Own,
    /// `default`.
    Default,
}

impl JoinSnResolution {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Default => "default",
        }
    }

    const CHOICES: [&str; 2] = ["own", "default"];
    const ALL: [Self; 2] = [Self::Own, Self::Default];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_JOIN_SN_RESOLUTION");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Own)
    }
}

impl Default for JoinSnResolution {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `open-initial-sn`: The first sequence number a unicast session announces in its Open,
/// from which its peer reads the frames it sends. `zero`, as zenoh-pico does, announces 0
/// on every link. `zid-hash`, as zenoh does, announces a hash of the session's own zid and
/// its peer's projected onto the negotiated ring, so the two ends of a session start apart
/// and every attempt of one pair starts at the same number. A peer reads the number it is
/// announced under either value. An origin stated for the link (`link-settings`) is
/// announced in place of either, and a group announces 0 in its Join under both. A build
/// without the zenoh-session-rules capability has only zero.
/// Upstream: Announces in its OpenSyn and its OpenAck an origin hashed from its own zid and
/// its peer's, the same for every attempt of one pair of nodes
/// (`io/zenoh-transport/src/unicast/establishment/mod.rs` @
/// `let mut hasher = Shake128::default();`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenInitialSn {
    /// `zero`.
    Zero,
    /// `zid-hash`.
    ZidHash,
}

impl OpenInitialSn {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::ZidHash => "zid-hash",
        }
    }

    const CHOICES: [&str; 2] = ["zero", "zid-hash"];
    const ALL: [Self; 2] = [Self::Zero, Self::ZidHash];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_OPEN_INITIAL_SN");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Zero)
    }
}

impl Default for OpenInitialSn {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `link-lease`: The lease a quiet peer is let go for. `peers`, as zenoh does, holds each
/// unicast link for the lease its peer advertised in its Open and each group member for the
/// lease its Join advertised, whether longer or shorter than the node's own.
/// `dialler-adopts`, as zenoh-pico does, holds a link the node dialled for the smaller of
/// its own lease and the one the OpenAck advertised, a link it accepted for its own lease
/// whatever the OpenSyn advertised, and a group member for at most the node's own lease.
/// The keepalives of a session that paces them by the lease it adopted (zenoh-pico's) are
/// paced by the same lease. A build without the zenoh-session-rules capability has only
/// dialler-adopts.
/// Upstream: Ends a unicast link that has been quiet for the lease its peer advertised in
/// its Open, longer or shorter than its own
/// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
/// `other_lease: open_ack.lease,`, `io/zenoh-transport/src/unicast/establishment/accept.rs`
/// @ `other_lease: open_syn.lease,`), and a group member that has been quiet for the lease
/// its Join advertised (`io/zenoh-transport/src/multicast/transport.rs` @
/// `tokio::time::interval_at(tokio::time::Instant::now() + join.lease, join.lease);`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkLease {
    /// `dialler-adopts`.
    DiallerAdopts,
    /// `peers`.
    Peers,
}

impl LinkLease {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::DiallerAdopts => "dialler-adopts",
            Self::Peers => "peers",
        }
    }

    const CHOICES: [&str; 2] = ["dialler-adopts", "peers"];
    const ALL: [Self; 2] = [Self::DiallerAdopts, Self::Peers];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LINK_LEASE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::DiallerAdopts)
    }
}

impl Default for LinkLease {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `droppable`: Which messages a session may drop when the link they would be sent on has
/// no room within their wait. `best-effort-or-drop`, as zenoh does, drops a best-effort
/// message and one whose congestion control is drop. `congestion-control`, as zenoh-pico
/// does, drops only a message whose congestion control is drop, so a best-effort message
/// whose congestion control blocks waits for room as a reliable one does. A session that
/// drops nothing for room drops nothing under either. A build without the
/// zenoh-session-rules capability has only congestion-control.
/// Upstream: Drops a message for want of room where it is best-effort or its congestion
/// control is drop (`commons/zenoh-protocol/src/network/mod.rs` @
/// `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Droppable {
    /// `congestion-control`.
    CongestionControl,
    /// `best-effort-or-drop`.
    BestEffortOrDrop,
}

impl Droppable {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::CongestionControl => "congestion-control",
            Self::BestEffortOrDrop => "best-effort-or-drop",
        }
    }

    const CHOICES: [&str; 2] = ["congestion-control", "best-effort-or-drop"];
    const ALL: [Self; 2] = [Self::CongestionControl, Self::BestEffortOrDrop];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_DROPPABLE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::CongestionControl)
    }
}

impl Default for Droppable {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `supervision-after-expiry`: What a checkpoint does when it is fed after its deadline was
/// missed. `latch` leaves it expired: the missed deadline stays visible, the node stays
/// unhealthy, and the checkpoint is supervised again only when it is stopped and started,
/// which is what a watchdog does. `rearm` supervises it again on that feed, so a checkpoint
/// that recovers makes the node healthy again. The expiry hook runs once per expiry either
/// way.
/// Upstream: Supervises nothing: an application that stops making progress is not noticed
/// by the library, so there is no expiry and nothing for a later feed to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisionAfterExpiry {
    /// `latch`.
    Latch,
    /// `rearm`.
    Rearm,
}

impl SupervisionAfterExpiry {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Latch => "latch",
            Self::Rearm => "rearm",
        }
    }

    const CHOICES: [&str; 2] = ["latch", "rearm"];
    const ALL: [Self; 2] = [Self::Latch, Self::Rearm];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_SUPERVISION_AFTER_EXPIRY");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Latch)
    }
}

impl Default for SupervisionAfterExpiry {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `e2e-supervision-notify`: What a reception supervisor tells the application when a
/// stream stops arriving. `status-only` tells the stream, its sender and the error counts,
/// and keeps no payload. `last-value` also hands back the payload the stream last carried,
/// which the supervisor keeps in a cell of the application's storage per stream, for an
/// application that delivers a value with every loss as it does with every sample. Decided
/// when the supervisor is made, and fixed for its life.
/// Upstream: Supervises no stream's reception: a periodic message that stops arriving is
/// not noticed by the library, so there is no loss to tell and no value to tell it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum E2eSupervisionNotify {
    /// `status-only`.
    StatusOnly,
    /// `last-value`.
    LastValue,
}

impl E2eSupervisionNotify {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::StatusOnly => "status-only",
            Self::LastValue => "last-value",
        }
    }

    const CHOICES: [&str; 2] = ["status-only", "last-value"];
    const ALL: [Self; 2] = [Self::StatusOnly, Self::LastValue];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_E2E_SUPERVISION_NOTIFY");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::StatusOnly)
    }
}

impl Default for E2eSupervisionNotify {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `replay-reply-shape`: How a publisher's replay cache answers a query. `frame-per-sample`
/// answers one reply per sample of the ring, each the frame exactly as it was sent, then
/// the final. `segmented` answers each sample as the pieces of the message's declared
/// segment profile, every sample under the next transfer number, for a message whose frames
/// are larger than a deployment puts in one sample; the cache's live sends go out as pieces
/// too, and a subscriber joins the pieces, live and replied, before it judges a frame,
/// giving up only a frame a piece of which never came. Decided when the cache or the
/// subscriber is made, and fixed for its life.
/// Upstream: Keeps no ring of sent frames, so there is no replay to answer and no shape to
/// give it; a queryable the application declares answers whatever it replies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayReplyShape {
    /// `frame-per-sample`.
    FramePerSample,
    /// `segmented`.
    Segmented,
}

impl ReplayReplyShape {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::FramePerSample => "frame-per-sample",
            Self::Segmented => "segmented",
        }
    }

    const CHOICES: [&str; 2] = ["frame-per-sample", "segmented"];
    const ALL: [Self; 2] = [Self::FramePerSample, Self::Segmented];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REPLAY_REPLY_SHAPE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::FramePerSample)
    }
}

impl Default for ReplayReplyShape {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `replay-live-before-answer`: How a subscriber that asks for a replay orders its live
/// samples against it. `deliver` hands each live sample on as it arrives, so live samples
/// and replies interleave and the receiving judge drops a reply that is behind what it has
/// seen. `hold-back` holds the live samples, in a store the application sizes, until the
/// first round of replies is over or abandoned by its deadline (or the store is full), then
/// hands them on after every reply of that round, so the application never sees a newer
/// sample before the replay that precedes it. Decided when the subscriber is made, and
/// fixed for its life.
/// Upstream: Asks no publisher for what it sent before, so a live sample is delivered as it
/// arrives and there is no replay to order it against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayLiveBeforeAnswer {
    /// `deliver`.
    Deliver,
    /// `hold-back`.
    HoldBack,
}

impl ReplayLiveBeforeAnswer {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Deliver => "deliver",
            Self::HoldBack => "hold-back",
        }
    }

    const CHOICES: [&str; 2] = ["deliver", "hold-back"];
    const ALL: [Self; 2] = [Self::Deliver, Self::HoldBack];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REPLAY_LIVE_BEFORE_ANSWER");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Deliver)
    }
}

impl Default for ReplayLiveBeforeAnswer {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `event-ring-full`: Which event a full event ring gives up. `overwrite-oldest` writes the
/// new event over the oldest, so the ring always holds the latest: it is what a post-mortem
/// wants, and needs no reader at all. `drop-newest` refuses the new event and counts the
/// refusals, so the ring holds the beginning until a reader frees it: it is what a boot
/// trace wants, and the events are lost whenever no reader is reading.
/// Upstream: Keeps no record of the events a node has: a log call with no logger installed
/// is dropped, so neither the oldest nor the newest of them survives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventRingFull {
    /// `overwrite-oldest`.
    OverwriteOldest,
    /// `drop-newest`.
    DropNewest,
}

impl EventRingFull {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::OverwriteOldest => "overwrite-oldest",
            Self::DropNewest => "drop-newest",
        }
    }

    const CHOICES: [&str; 2] = ["overwrite-oldest", "drop-newest"];
    const ALL: [Self; 2] = [Self::OverwriteOldest, Self::DropNewest];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_EVENT_RING_FULL");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::OverwriteOldest)
    }
}

impl Default for EventRingFull {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `clock-quality-stamping`: Whether a node stamps data with a time it does not trust.
/// `always` stamps with the clock's reading whatever its standing. `trusted-only` stamps
/// only while the clock is synchronised to a reference, or held over from one within the
/// bound the host keeps: before the host first reports a reference, and once that bound has
/// passed, the node stamps no data it forwards, takes no timestamp into its clock and
/// counts the data it passed on as it came. A storage that needs a time to order what it
/// keeps still takes one from the system clock. The host reports the clock's standing,
/// because only the host knows it: a time daemon, a satellite receiver, a fieldbus master.
/// Upstream: Stamps with whatever time the system clock reads, and has no notion of whether
/// that clock is set or follows a reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockQualityStamping {
    /// `always`.
    Always,
    /// `trusted-only`.
    TrustedOnly,
}

impl ClockQualityStamping {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::TrustedOnly => "trusted-only",
        }
    }

    const CHOICES: [&str; 2] = ["always", "trusted-only"];
    const ALL: [Self; 2] = [Self::Always, Self::TrustedOnly];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_CLOCK_QUALITY_STAMPING");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Always)
    }
}

impl Default for ClockQualityStamping {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `routing-face-drive`: How a node that routes for others serves its links.
/// `task-per-face` gives each link a task of its own on the node's worker threads: a node
/// with many peers uses more than one core, and a link that is slow to serve holds up only
/// itself. `one-task` serves every link from the node's one task, one message at a time, on
/// one core: the order in which the node handles what its links bring is then the order the
/// task polled them, which a run replayed for a test needs, and a host with one core loses
/// nothing by it. Neither changes what a peer is sent or in what order one link's messages
/// are routed.
/// Upstream: Reads each link of a node on a task of its own, spawned on the node's receive
/// runtime (two worker threads unless the runtime is configured otherwise), and routes what
/// that link brings on the same task under a read lock of the routing tables, so the links
/// of a node are served by several threads at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutingFaceDrive {
    /// `task-per-face`.
    TaskPerFace,
    /// `one-task`.
    OneTask,
}

impl RoutingFaceDrive {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::TaskPerFace => "task-per-face",
            Self::OneTask => "one-task",
        }
    }

    const CHOICES: [&str; 2] = ["task-per-face", "one-task"];
    const ALL: [Self; 2] = [Self::TaskPerFace, Self::OneTask];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_ROUTING_FACE_DRIVE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::TaskPerFace)
    }
}

impl Default for RoutingFaceDrive {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `routing-table-sharing`: How a node that routes for others shares its routing tables
/// between the links that route by them and the changes made to them. `rwlock` is
/// upstream's: one reader-writer lock, so a declaration, a link coming up or one leaving
/// waits for the messages being routed, and they wait for it. `snapshot` publishes each
/// change of the tables as a new version that the links route by without waiting: a change
/// copies only the part of the tables it touches, and a link that leaves is sent nothing
/// after its leaving has returned. What `snapshot` does not keep of `rwlock`: a message
/// being routed by the version before a change may reach a link after a declaration that
/// change sends to the same link, an order no rule of the protocol sets. `snapshot` is the
/// value to choose for a router whose sessions come and go while it routes: a change waits
/// for no message being routed, and a message costs what it costs under `rwlock`.
/// Upstream: Keeps a router's routing tables behind one reader-writer lock
/// (`RwLock<Tables>` in its `TablesLock`), so a declaration, a face coming up or one
/// leaving waits for the messages being routed, and they wait for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutingTableSharing {
    /// `rwlock`.
    Rwlock,
    /// `snapshot`.
    Snapshot,
}

impl RoutingTableSharing {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Rwlock => "rwlock",
            Self::Snapshot => "snapshot",
        }
    }

    const CHOICES: [&str; 2] = ["rwlock", "snapshot"];
    const ALL: [Self; 2] = [Self::Rwlock, Self::Snapshot];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_ROUTING_TABLE_SHARING");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Rwlock)
    }
}

impl Default for RoutingTableSharing {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `reassembly-pool-overflow`: What a node does with the first fragment of a new fragmented
/// message when every slot of its reassembly pool holds a message still arriving. The pool
/// is shared by all the node's peers and bounded, where upstream gives each peer and
/// channel a buffer of its own; sizing the pool at twice the peer table keeps the moment
/// from arising. `reject` drops the new message's fragments and keeps the messages already
/// arriving, which is what wz did before this policy. `diagnostic-event` does the same and
/// logs a warning, reassembly/slot-pool-full, at each such drop. `oldest-wins` ends the
/// message whose first fragment came earliest, of whichever peer, and gives its slot to the
/// new one: the ended message is reported as evicted and its later fragments are not joined
/// to it, so the newest traffic is kept and a peer that stalls mid-message loses that
/// message before its deadline. A peer already holding its quota of messages is refused
/// before the pool is looked at, whatever the value.
/// Upstream: Keeps one defragmentation buffer for each peer and channel, so a new
/// fragmented message never waits on another peer's and there is no shared pool to fill.
/// None of the three values is upstream's, since upstream has no such moment; `reject` is
/// what wz did before the policy existed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReassemblyPoolOverflow {
    /// `reject`.
    Reject,
    /// `diagnostic-event`.
    DiagnosticEvent,
    /// `oldest-wins`.
    OldestWins,
}

impl ReassemblyPoolOverflow {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Reject => "reject",
            Self::DiagnosticEvent => "diagnostic-event",
            Self::OldestWins => "oldest-wins",
        }
    }

    const CHOICES: [&str; 3] = ["reject", "diagnostic-event", "oldest-wins"];
    const ALL: [Self; 3] = [Self::Reject, Self::DiagnosticEvent, Self::OldestWins];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REASSEMBLY_POOL_OVERFLOW");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Reject)
    }
}

impl Default for ReassemblyPoolOverflow {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `fragment-first-after-gap`: What a node does with a fragment that carries the First
/// marker when a message is still open on the fragment's channel and the fragment's
/// sequence number does not follow the last fragment of that message: the message after a
/// lost final fragment, say. Read only where the peers negotiated the fragment markers.
/// `drop` drops the open message and the fragment with it, so the message the fragment
/// starts is lost too and the next message is read from its own First, as zenoh-pico judges
/// a fragment's sequence number before its markers. `restart` drops the open message and
/// starts a new one with the fragment, as zenoh judges the markers first. A First that does
/// follow the open message's last fragment starts a new message under either value, and a
/// fragment that carries no marker after a gap is dropped with the open message under both.
/// A build without the zenoh-session-rules capability has only drop.
/// Upstream: Starts a new message with a fragment that carries the First marker while a
/// message is open on its channel, the open message dropped, whatever sequence number the
/// fragment carries after the open message's last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentFirstAfterGap {
    /// `drop`.
    Drop,
    /// `restart`.
    Restart,
}

impl FragmentFirstAfterGap {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Drop => "drop",
            Self::Restart => "restart",
        }
    }

    const CHOICES: [&str; 2] = ["drop", "restart"];
    const ALL: [Self; 2] = [Self::Drop, Self::Restart];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Drop)
    }
}

impl Default for FragmentFirstAfterGap {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `stale-sn-chain`: What a node does with the message it is rejoining from fragments on a
/// channel when a Frame or a Fragment arrives on that channel whose sequence number does
/// not follow the channel's last: a duplicate, or one older than the last. The stale Frame
/// or Fragment is dropped under both values, unicast and in a group. `end` drops the
/// message being rejoined with it, as zenoh-pico clears its buffer on an out-of-order
/// message, so the fragments that follow it in order are dropped until the next First.
/// `keep` leaves the message as it was, as zenoh does, and the next fragment in order goes
/// on rejoining it. A build without the zenoh-session-rules capability has only end.
/// Upstream: Drops a Frame or a Fragment whose sequence number does not follow its
/// channel's last and leaves the message being rejoined on that channel as it was, so the
/// fragment that follows it in order completes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaleSnChain {
    /// `end`.
    End,
    /// `keep`.
    Keep,
}

impl StaleSnChain {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::End => "end",
            Self::Keep => "keep",
        }
    }

    const CHOICES: [&str; 2] = ["end", "keep"];
    const ALL: [Self; 2] = [Self::End, Self::Keep];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_STALE_SN_CHAIN");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::End)
    }
}

impl Default for StaleSnChain {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `link-tie-order`: How a node orders two zids when it and a peer dialled each other at
/// the same moment and both ends must keep the same one of the two links: the link the node
/// with the lower zid dialled is kept, and this says which zid is lower. `zid-number` reads
/// each zid as the 128-bit number zenoh reads, its first wire byte the least significant.
/// `package` takes the order the package's crate of the build states
/// (CONFIG_WZ_PACKAGE_SLOT), and only a build that links one may allow it. Both ends of a
/// link must order the two zids alike: a peer that keeps one link by another order closes
/// the link this node kept, and neither link survives.
/// Upstream: Two nodes that dial each other at once keep one transport; zenoh orders the
/// two zids as the 128-bit numbers they are, the wire carrying a zid's little-endian bytes.
/// zenoh-pico keeps no such rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkTieOrder {
    /// `zid-number`.
    ZidNumber,
    /// `package`.
    Package,
}

impl LinkTieOrder {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::ZidNumber => "zid-number",
            Self::Package => "package",
        }
    }

    const CHOICES: [&str; 2] = ["zid-number", "package"];
    const ALL: [Self; 2] = [Self::ZidNumber, Self::Package];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LINK_TIE_ORDER");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::ZidNumber)
    }
}

impl Default for LinkTieOrder {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `crossing-links`: What a session whose links ask no admission makes of two links to one
/// node that went opposite ways, the two nodes having dialled each other at once.
/// `tie-by-zid` keeps one of them at both ends, the one the node with the lower zid dialled
/// in the order of the link-tie-order policy, and ends the other; the dial role whose link
/// was ended stands by for the node and dials it again once no other link holds it.
/// `keep-each`, as zenoh-pico's peer, judges no link by the node it reached: each link that
/// ends its handshake is a face of its own, so two nodes that dial each other hold two
/// faces, a handshake that ends without coming up walks on as one to any node does, and no
/// dial role stands by for a node. Under link-admission on the admission settles every
/// second link in its handshake and this policy is not read.
/// Upstream: Two nodes that dial each other at once keep one transport between them: a node
/// hands a link to a node it holds a transport to to that transport
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrossingLinks {
    /// `tie-by-zid`.
    TieByZid,
    /// `keep-each`.
    KeepEach,
}

impl CrossingLinks {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::TieByZid => "tie-by-zid",
            Self::KeepEach => "keep-each",
        }
    }

    const CHOICES: [&str; 2] = ["tie-by-zid", "keep-each"];
    const ALL: [Self; 2] = [Self::TieByZid, Self::KeepEach];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_CROSSING_LINKS");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::KeepEach)
    }
}

impl Default for CrossingLinks {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `query-unanswerable-final`: How a node answers a query from a peer that it cannot run at
/// all because the query's key names an id the peer never declared to this node. `none`
/// sends nothing, as upstream does, and the asker's query ends only at its own timeout.
/// `empty-final` answers it at once with a RESPONSE_FINAL and no reply, the answer a query
/// that matched no queryable gets, so the asker learns now that nothing will come. A query
/// whose parameters or attachment are longer than the build allows is answered with that
/// final under either value, and a query that arrives while the node has no room left to
/// hold another final is refused and counted under either value, since the final it would
/// owe has nowhere to wait. A node that has refused an id a peer declared, for want of
/// room, answers that peer's queries whose key it cannot resolve with that final under
/// either value too, since the key may be one the peer did declare.
/// Upstream: Drops a query from a peer whose key it cannot resolve (an id the peer never
/// declared to it) before the query reaches any queryable, and sends nothing back, so the
/// asker waits out its own timeout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryUnanswerableFinal {
    /// `none`.
    None,
    /// `empty-final`.
    EmptyFinal,
}

impl QueryUnanswerableFinal {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::EmptyFinal => "empty-final",
        }
    }

    const CHOICES: [&str; 2] = ["none", "empty-final"];
    const ALL: [Self; 2] = [Self::None, Self::EmptyFinal];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_QUERY_UNANSWERABLE_FINAL");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::None)
    }
}

impl Default for QueryUnanswerableFinal {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `zid-derivation`: How a node makes its zid when the configuration states none. `random`
/// draws all sixteen bytes, as upstream does. `address-ports` derives the first eight from
/// where the node is reachable and draws the other eight: bytes 0 to 3 are the node's own
/// IPv4 address, the one its configuration states as `zext/owned-address` or else the
/// address of the first listen endpoint that binds an address of the node, bytes 4 and 5
/// the lowest port of its tcp listeners and bytes 6 and 7 the lowest port of its udp
/// listeners, each little-endian and 0 for a node with no listener of that protocol. A
/// wildcard, multicast or broadcast address names no node, and a node that states no
/// address of its own and whose listeners name none is refused at open rather than given a
/// random zid. A zid the configuration states is used under either value. Only the C ABIs'
/// open reads this policy.
/// Upstream: Draws every byte of a zid the configuration does not state from its random
/// source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZidDerivation {
    /// `random`.
    Random,
    /// `address-ports`.
    AddressPorts,
}

impl ZidDerivation {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Random => "random",
            Self::AddressPorts => "address-ports",
        }
    }

    const CHOICES: [&str; 2] = ["random", "address-ports"];
    const ALL: [Self; 2] = [Self::Random, Self::AddressPorts];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_ZID_DERIVATION");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Random)
    }
}

impl Default for ZidDerivation {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `handshake-stray-message`: What a unicast establishment does with an Init or an Open
/// that is not the message its current step awaits: an InitAck repeated after the OpenSyn
/// went out, an InitSyn repeated after the InitAck went out, or any other out of its step,
/// and an OpenSyn whose cookie the acceptor refuses (`handshake-cookie`), which is the
/// message its step awaits carrying what the step does not take. `fail` ends the attempt
/// and closes the link with INVALID, as upstream does. `ignore` drops the message before
/// anything is taken from it and the step goes on waiting, under the deadline it already
/// had: nothing a peer sends extends an establishment. Under `ignore` an Init or Open that
/// reaches an established session is dropped as well, and is not counted as a sign of the
/// peer's life for the lease, nor does it change anything the session negotiated.
/// `ignore-and-replay` is `ignore`, and in addition a peer that repeats the step this node
/// last answered (an InitSyn after the InitAck went out, an InitAck after the OpenSyn went
/// out) is sent that answer again, the very bytes first sent, so its cookie is the one
/// already issued. A build whose domain allows this value holds one answer per
/// establishment in flight, released when the establishment ends; an answer longer than the
/// hold is not sent again.
/// Upstream: Ends a unicast establishment, closing the link with INVALID, on any message
/// but the one its current step reads next and on an OpenSyn whose cookie its acceptor
/// refuses, and drops an Init or Open that reaches an established session while counting it
/// as traffic for the lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeStrayMessage {
    /// `fail`.
    Fail,
    /// `ignore`.
    Ignore,
    /// `ignore-and-replay`.
    IgnoreAndReplay,
}

impl HandshakeStrayMessage {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Fail => "fail",
            Self::Ignore => "ignore",
            Self::IgnoreAndReplay => "ignore-and-replay",
        }
    }

    const CHOICES: [&str; 3] = ["fail", "ignore", "ignore-and-replay"];
    const ALL: [Self; 3] = [Self::Fail, Self::Ignore, Self::IgnoreAndReplay];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_HANDSHAKE_STRAY_MESSAGE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Fail)
    }
}

impl Default for HandshakeStrayMessage {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `handshake-cookie`: What cookie a node puts in the InitAck of a link it accepts, and
/// what it takes back. `stateless` is zenoh's: the cookie carries what the acceptor
/// negotiated, sealed, the acceptor holds nothing of the accept until the OpenSyn, and only
/// an OpenSyn that echoes that cookie is admitted. `fixed` sends the session's configured
/// cookie (the session parameters' cookie, empty unless the configuration states one),
/// admits an OpenSyn only when its cookie is exactly that value (an empty cookie for an
/// empty value), and holds what it negotiated on its own side until the OpenSyn, so a peer
/// that echoes no cookie can open. `unchecked` is zenoh-pico's: it sends and holds as
/// `fixed` does and admits the OpenSyn of the accept it holds whatever cookie that OpenSyn
/// carries. A held accept is one handshake in flight, so it is bounded by the bound on
/// accepts in their handshake and is let go when the OpenAck goes out or the accept times
/// out; under either held value an OpenSyn with no accept held opens nothing. Under `fixed`
/// the cookie binds nothing to the handshake: a peer that knows the value can open, as one
/// that echoes the cookie can under `stateless`, and under `unchecked` any peer whose
/// InitSyn was answered can.
/// Upstream: Puts what an acceptor negotiated into its InitAck cookie, sealed and bound to
/// the handshake, keeps nothing of the accept until the OpenSyn, and admits an OpenSyn only
/// when it echoes that cookie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeCookie {
    /// `stateless`.
    Stateless,
    /// `fixed`.
    Fixed,
    /// `unchecked`.
    Unchecked,
}

impl HandshakeCookie {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Stateless => "stateless",
            Self::Fixed => "fixed",
            Self::Unchecked => "unchecked",
        }
    }

    const CHOICES: [&str; 3] = ["stateless", "fixed", "unchecked"];
    const ALL: [Self; 3] = [Self::Stateless, Self::Fixed, Self::Unchecked];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_HANDSHAKE_COOKIE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Unchecked)
    }
}

impl Default for HandshakeCookie {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `key-wire-form`: How a node names a key on the wire to the peer of a link. `declared` is
/// upstream's: the id of a key expression the node declared to that peer, or the whole key.
/// `literal` sends the whole key every time and declares nothing for it. `shared` uses the
/// key-id dictionary every node of the deployment holds (the shared-key-ids capability):
/// the key's own id when the dictionary holds it, the id of the longest entry that ends at
/// one of its slashes followed by the rest of the key, or the whole key, whichever takes
/// the fewest bytes, with no declaration first; a key with a wildcard goes by an id only
/// when the dictionary holds that exact pattern, a peer that announced itself a router is
/// sent the declared form, and a reply on the key of a query that came by an id of the
/// dictionary names it by that id and rest, its mapping bit turned. A peer that does not
/// hold the same dictionary cannot read what `shared` sends, so both ends of the link must
/// hold it. Every node that holds the dictionary reads an id only the dictionary names,
/// whatever its own value. The value is the session's, and an endpoint the configuration
/// dials or listens on may be stated a value of its own (zext/key-ids/links,
/// zext_config_set_key_wire_form), which every link to or from that endpoint takes. A
/// session opened with `shared`, for itself or an endpoint, and no dictionary is refused,
/// and so is one whose value is not `declared` in a build without the key-wire-forms
/// capability, and a router node, whose faces read no id of a dictionary, with any value
/// but `declared`. Interests and liveliness interests name their keys as under `declared`.
/// `on-use` (the keyexpr-declare-on-use capability) declares a key expression of the node
/// to a peer only just before the first message that names a key by it: a key expression no
/// message names is never sent nor retracted there, and a token, a get and an Interest name
/// their keys whole. A session opened with `on-use` in a build without that capability is
/// refused.
/// Upstream: Names a key on the wire by the id of a key expression it declared to that peer
/// first, or by the whole key; a peer reads an id only when it was declared to it, and
/// refuses one it never was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyWireForm {
    /// `declared`.
    Declared,
    /// `shared`.
    Shared,
    /// `literal`.
    Literal,
    /// `on-use`.
    OnUse,
}

impl KeyWireForm {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Shared => "shared",
            Self::Literal => "literal",
            Self::OnUse => "on-use",
        }
    }

    const CHOICES: [&str; 4] = ["declared", "shared", "literal", "on-use"];
    const ALL: [Self; 4] = [Self::Declared, Self::Shared, Self::Literal, Self::OnUse];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_KEY_WIRE_FORM");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Declared)
    }
}

impl Default for KeyWireForm {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `declaration-sync-timeout`: What a node does when the peer of a link has not ended its
/// initial declarations DECLARATION_SYNC_FINAL_TIMEOUT_MS after the link came up.
/// `give-up-interest` goes on with the link and counts the sync as given up, as zenoh does.
/// `lose-link` takes a peer whose first sync made no progress in that time as one that is
/// not alive: a link this node dialled is lost and dialled again as the session's reconnect
/// says, and a link it accepted is closed with a Close whose reason is generic. The time is
/// one with no progress: it is counted from the link's establishment, and each declaration
/// of the peer's, its end among them, restarts it, so a peer that goes on declaring keeps
/// its link however long its sync takes. The sync is awaited where the
/// reliable-gap-reconnect policy awaits it: on a link this node accepted and on one it
/// dialled to a peer; a link it dialled to a router or a client is settled from its start
/// and never lost this way. A build without the declaration-sync-lose-link capability has
/// only `give-up-interest`.
/// Upstream: zenoh gives up on an Interest its peer has not answered once
/// routing/interests/timeout passes, ends it as answered and goes on with the link
/// (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `_ = tokio::time::sleep(cleanup.interests_timeout) => { cleanup.run().await }`):
/// `give-up-interest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarationSyncTimeout {
    /// `give-up-interest`.
    GiveUpInterest,
    /// `lose-link`.
    LoseLink,
}

impl DeclarationSyncTimeout {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::GiveUpInterest => "give-up-interest",
            Self::LoseLink => "lose-link",
        }
    }

    const CHOICES: [&str; 2] = ["give-up-interest", "lose-link"];
    const ALL: [Self; 2] = [Self::GiveUpInterest, Self::LoseLink];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_DECLARATION_SYNC_TIMEOUT");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::GiveUpInterest)
    }
}

impl Default for DeclarationSyncTimeout {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `key-declaration-demand`: Which links a key expression the node declares is told to.
/// `every-link` tells every link, as zenoh-pico does. `south-on-interest` tells a link to a
/// node this one stands north of (a router's link to a peer or a client, a peer's link to a
/// client) a key expression only before the first message that names a key by it, and only
/// once the peer asked for key expressions matching it (an Interest with key expressions in
/// it, current and future or future only), as zenoh's and zenoh-c's sessions tell it: until
/// then that link is sent the key whole, and a token and a get name theirs whole on it. A
/// link to a node north of this one, or beside it, is told every key expression. The
/// Interests of a peer this keeps are MAX_INBOUND_KEY_INTERESTS at most, and one past them
/// is not kept. A build without the keyexpr-declare-on-interest capability has only
/// `every-link`.
/// Upstream: zenoh-pico declares a key expression to every peer when the program declares
/// it (`vendor/zenoh-pico/src/net/primitives.c` @
/// `z_result_t _z_declare_resource(_z_session_t *zn, const _z_string_t *key, uint16_t *out_id) {`):
/// `every-link`. zenoh declares one to a face its node stands north of only where that face
/// asked for key expressions matching it, and names the key whole there otherwise
/// (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `|| face.remote_key_interests.values().any(|res| {`): `south-on-interest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyDeclarationDemand {
    /// `every-link`.
    EveryLink,
    /// `south-on-interest`.
    SouthOnInterest,
}

impl KeyDeclarationDemand {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::EveryLink => "every-link",
            Self::SouthOnInterest => "south-on-interest",
        }
    }

    const CHOICES: [&str; 2] = ["every-link", "south-on-interest"];
    const ALL: [Self; 2] = [Self::EveryLink, Self::SouthOnInterest];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::EveryLink)
    }
}

impl Default for KeyDeclarationDemand {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `held-publish-drop`: What a droppable publish is dropped on when it finds the session
/// held by a send that waits on one of its faces, in a session that holds every face under
/// one lock. `held-faces` drops it on the faces the send waits on and keeps it, in
/// HANDED_LEG_BYTES of room the session reserves when it opens, until whoever holds the
/// session next sends it to the other faces, as each of zenoh's transports drops only on
/// its own queue. `every-face` drops it on every face at once and reserves no room, as
/// zenoh-pico, whose peers share one transmit lock, does.
/// Upstream: zenoh gives each transport a transmission queue of its own, so a droppable
/// message that one transport's full queue drops is still queued on the session's other
/// transports: `held-faces`. zenoh-pico's peers of one unicast transport share one transmit
/// lock, and a droppable message that finds it held is dropped for all of them
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`):
/// `every-face`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldPublishDrop {
    /// `held-faces`.
    HeldFaces,
    /// `every-face`.
    EveryFace,
}

impl HeldPublishDrop {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::HeldFaces => "held-faces",
            Self::EveryFace => "every-face",
        }
    }

    const CHOICES: [&str; 2] = ["held-faces", "every-face"];
    const ALL: [Self; 2] = [Self::HeldFaces, Self::EveryFace];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_HELD_PUBLISH_DROP");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::EveryFace)
    }
}

impl Default for HeldPublishDrop {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `write-filter-scope`: Where a publisher's or a querier's write filter sends a put, a
/// delete or a get. `session` is zenoh-pico's: one answer for the whole session, so once a
/// peer of any link or group declared a match the write goes to every link and every group,
/// and a multicast group whose members declare nothing to the session sends every write to
/// every link. `link` adds an answer per link: a unicast link is sent the write only when
/// its peer declared a matching subscriber (for a querier, a matching queryable), and a
/// group whose members are told the session's declarations only when a member of that group
/// did; a group whose members declare nothing is always sent the write, and it alone. The
/// filter's answer for the whole session, which a matching status reports, is the same
/// under every value. `off` asks no peer what it declared and holds no write back: every
/// write goes to every link its entity may use, for a deployment whose peers declare
/// nothing.
/// Upstream: Decides a publisher's or a querier's write filter once for the whole session,
/// open when a peer behind any of its transports declared a match, and then sends the put
/// or the query to every peer the session holds (`vendor/zenoh-pico/src/api/api.c` @
/// `!_z_write_filter_active(&pub->_filter)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteFilterScope {
    /// `session`.
    Session,
    /// `link`.
    Link,
    /// `off`.
    Off,
}

impl WriteFilterScope {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Link => "link",
            Self::Off => "off",
        }
    }

    const CHOICES: [&str; 3] = ["session", "link", "off"];
    const ALL: [Self; 3] = [Self::Session, Self::Link, Self::Off];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_WRITE_FILTER_SCOPE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Session)
    }
}

impl Default for WriteFilterScope {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `aggregate-filter-match`: Which of its peers' declarations open a write filter that
/// asked them for an aggregated answer, as the publisher and the querier of a zenoh-pico
/// client ask. `intersects`: every declaration whose key meets the filter's, as a filter
/// that asks no aggregated answer counts them, so a peer that declares a wider key and
/// answers no Interest opens it; an answer a router aggregated for another filter of the
/// session whose key meets this one's opens it too. `equals`, as zenoh-pico reads a
/// router's answer: of a peer that answers the session's Interests, only a declaration on
/// the filter's own key, which is the key a router's aggregated answer names; a peer that
/// answers no Interest aggregates nothing, so each declaration it pushes opens the filter
/// where its key meets the filter's, where zenoh-pico's filter stays closed and holds every
/// write back. A filter that asks no aggregated answer is counted the same under either
/// value.
/// Upstream: zenoh asks its peers for no aggregated answer: a publisher's and a querier's
/// Interest are never aggregate (`zenoh/src/api/session.rs` @
/// `options: InterestOptions::KEYEXPRS + InterestOptions::SUBSCRIBERS,`), so a declaration
/// counts for an entity wherever its key meets the entity's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AggregateFilterMatch {
    /// `intersects`.
    Intersects,
    /// `equals`.
    Equals,
}

impl AggregateFilterMatch {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Intersects => "intersects",
            Self::Equals => "equals",
        }
    }

    const CHOICES: [&str; 2] = ["intersects", "equals"];
    const ALL: [Self; 2] = [Self::Intersects, Self::Equals];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Equals)
    }
}

impl Default for AggregateFilterMatch {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `repeated-current-interest`: What a session answers when a peer asks again, under an id
/// whose answer is not done, for the declarations held now. `answer-each`, as zenoh-pico
/// and zenoh do, answers each Interest as it is read, with the declarations it reaches and
/// its DeclareFinal. `answer-once` puts the answers of a frame's Interests off to the
/// frame's end, so none of them is begun while the frame is read. One that asks what the
/// answer not done under its id asks, from the same peer and under the same key, is not
/// answered again; one that asks otherwise, or asks no current half, takes that answer's
/// place, so of two Interests of one id and two keys in a frame the last is answered. What
/// is put off is kept in the rows that keep a link's Interests while an answer is under
/// way, and an Interest no row could keep is answered as it is read; a group keeps the one
/// answer it keeps owed, so an Interest of another id in the frame first writes the answer
/// put off before it. Decided when the session opens, and fixed for its life.
/// Upstream: Answers each Interest a face sends as it handles it and keeps nothing of one
/// that asks for the declarations held now alone, so each of two such Interests of one id
/// that one frame carries is answered (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `pub(crate) fn interest(&self, msg: &mut Interest, send_declare: &mut SendDeclare) {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatedCurrentInterest {
    /// `answer-each`.
    AnswerEach,
    /// `answer-once`.
    AnswerOnce,
}

impl RepeatedCurrentInterest {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AnswerEach => "answer-each",
            Self::AnswerOnce => "answer-once",
        }
    }

    const CHOICES: [&str; 2] = ["answer-each", "answer-once"];
    const ALL: [Self; 2] = [Self::AnswerEach, Self::AnswerOnce];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REPEATED_CURRENT_INTEREST");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::AnswerEach)
    }
}

impl Default for RepeatedCurrentInterest {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `reconnect`: When a session dials again an endpoint its config connects to once the link
/// it had established there is lost. A link the session accepted is never dialled; a
/// multicast group is joined again at its own interval (multicast-reopen-interval-ms)
/// whatever the value. Every dial after a loss, and its handshake, is given
/// reconnect-attempt-timeout-ms, or the link's own open timeout where that is 0, and the
/// session dials until a link is up again or it is closed, with no count of tries. none: it
/// dials the endpoint no more and goes on with its other links and its listener; a client
/// left with no link ends. at-once-then-interval: it dials again at once, then every
/// reconnect-interval-ms while no endpoint answers, as zenoh-pico's client. fixed-interval:
/// it waits reconnect-interval-ms after the loss before the first dial, then every
/// reconnect-interval-ms. after-peer-lease: it waits the lease the session states in its
/// handshake before the first dial, then every reconnect-interval-ms. The peer ends the old
/// link once it has heard nothing for that lease, so the new link never meets the old one
/// at the peer where the loss could not be told to it (a reset link). Upstream has no such
/// value. immediate-backoff: it dials again at once, then after the connect schedule's
/// first wait, grown by its factor up to its longest (1, 2 and 4 seconds by default), as
/// zenoh's sessions do; a build without the retry-schedule capability has no schedule and
/// waits reconnect-interval-ms each round. as-mode: a client as at-once-then-interval and a
/// peer or a router as none, as zenoh-pico's client and peer behave. Values other than
/// as-mode apply to a session of any mode. The cooperative engine, which every C library
/// runs its sessions on, reads it, and a session of the zenoh or zenoh-c ABI opens at
/// immediate-backoff, its original's. A build without the reconnect-pace capability has
/// only as-mode.
/// Upstream: zenoh's sessions dial a lost session's endpoints again at once and then at the
/// connect/retry periods, the first doubled up to the longest
/// (`commons/zenoh-config/src/connection_retry.rs` @
/// `self.delay = (self.delay as f64 * self.conf.period_increase_factor) as i64;`), whatever
/// their mode. zenoh-pico's peer adds a connect locator once and dials a lost peer no more
/// (`vendor/zenoh-pico/src/transport/manager.c` @
/// `peer->_state = _Z_PENDING_PEER_STATE_DONE;`), and its client reopens at once when its
/// lease task reads the loss (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `f._fut_fn = _z_client_reopen_task_fn;`) and every second after while the reopen fails
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `return _z_fut_fn_result_wake_up_after(1000);`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconnect {
    /// `as-mode`.
    AsMode,
    /// `none`.
    None,
    /// `at-once-then-interval`.
    AtOnceThenInterval,
    /// `fixed-interval`.
    FixedInterval,
    /// `after-peer-lease`.
    AfterPeerLease,
    /// `immediate-backoff`.
    ImmediateBackoff,
}

impl Reconnect {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AsMode => "as-mode",
            Self::None => "none",
            Self::AtOnceThenInterval => "at-once-then-interval",
            Self::FixedInterval => "fixed-interval",
            Self::AfterPeerLease => "after-peer-lease",
            Self::ImmediateBackoff => "immediate-backoff",
        }
    }

    const CHOICES: [&str; 6] = [
        "as-mode",
        "none",
        "at-once-then-interval",
        "fixed-interval",
        "after-peer-lease",
        "immediate-backoff",
    ];
    const ALL: [Self; 6] = [
        Self::AsMode,
        Self::None,
        Self::AtOnceThenInterval,
        Self::FixedInterval,
        Self::AfterPeerLease,
        Self::ImmediateBackoff,
    ];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_RECONNECT");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::AsMode)
    }
}

impl Default for Reconnect {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `loss-close`: What a session writes on a link it lets go of while it can still write to
/// it: its own lease ran out, a send failed, the peer ended the stream, or the peer sent a
/// Close. client-sessions: a client writes a Close with the reason EXPIRED before it lets
/// the link go, as zenoh-pico's client does, so the peer ends the link at once rather than
/// at its own lease; a peer or a router writes nothing, as zenoh-pico's peer.
/// every-session: every session writes that Close, a peer's and a router's too, so the node
/// at the other end of any link learns at once that it ended. never: no session writes
/// anything, as zenoh's. A link the network reset is let go of with nothing written
/// whatever the value. The Close is code a build with the lease-expiry-close capability
/// carries; a build without it writes nothing whatever the value.
/// Upstream: zenoh-pico's client closes its transport with a Close carrying EXPIRED on
/// every failure its lease task reads, the lease's expiry, a keepalive it could not send
/// and a read that failed (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`), and its peer lets an expired peer
/// go with nothing sent (the same file @
/// `_Z_INFO("Deleting peer because it has expired after %zums", ztu->_common._lease);`).
/// zenoh closes a failed link with nothing on the wire
/// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `self.link.close(None).await`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossClose {
    /// `client-sessions`.
    ClientSessions,
    /// `never`.
    Never,
    /// `every-session`.
    EverySession,
}

impl LossClose {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::ClientSessions => "client-sessions",
            Self::Never => "never",
            Self::EverySession => "every-session",
        }
    }

    const CHOICES: [&str; 3] = ["client-sessions", "never", "every-session"];
    const ALL: [Self; 3] = [Self::ClientSessions, Self::Never, Self::EverySession];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LOSS_CLOSE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::ClientSessions)
    }
}

impl Default for LossClose {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `link-takeover`: What a listening session does with a link taken off its port from a
/// node it holds an established link from that it took off a port too: the node opened a
/// new session, its end of the held one having gone with no word that reached this end.
/// `keep-held`, as zenoh-pico, zenoh-c and zenoh, leaves the held link standing until its
/// lease ends it: the new link is a face of its own beside it, as zenoh-pico's peer keeps
/// each link, or is refused as link-admission says, as zenoh refuses an inbound link past
/// its one with MAX_LINKS. `package` asks the package's crate the build links whether the
/// new link takes the node's place (CONFIG_WZ_PACKAGE_SLOT, the item TAKES_OVER); where it
/// answers so, once the new link's handshake is done each held link goes, its face and what
/// it declared with it, and the new link is kept, before the held link's lease could end
/// it. The act is wz's and the decision the package's. Nothing more is written on the held
/// link, so no Close of it reaches whatever answers at the held link's address now. Under
/// link-admission on, the admission supersedes the held links in place of refusing the new
/// one. A link this session dialled to the node is no link to take over: two that went
/// opposite ways are judged by link-admission and crossing-links as before. A node that
/// dials one listener over two endpoints with no admission of its own would have each link
/// take the other's place; a wz node's dial role yields to a link that holds its node. A
/// behaviour of the cooperative engine, which the pico ABI runs on: the tokio engine keeps
/// the held link whatever is named. A build without the link-takeover capability has only
/// keep-held.
/// Upstream: A link taken off a port from a node held already keeps the held one standing
/// until its lease ends it: zenoh hands it to the transport it holds to the node
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`),
/// which refuses an inbound link past its one with MAX_LINKS
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`), and zenoh-pico's peer adds
/// it as a peer of its own beside the held one (`vendor/zenoh-pico/src/transport/peer.c` @
/// `z_result_t _z_transport_peer_unicast_add(`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkTakeover {
    /// `keep-held`.
    KeepHeld,
    /// `package`.
    Package,
}

impl LinkTakeover {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::KeepHeld => "keep-held",
            Self::Package => "package",
        }
    }

    const CHOICES: [&str; 2] = ["keep-held", "package"];
    const ALL: [Self; 2] = [Self::KeepHeld, Self::Package];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LINK_TAKEOVER");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::KeepHeld)
    }
}

impl Default for LinkTakeover {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `reply-ext-chain`: What a node does with a Reply whose own extension chain carries an
/// extension. No extension is declared on a Reply. `refuse` refuses the message for any
/// extension there, mandatory or not, as zenoh-pico's reader of a Reply does, so the query
/// is not handed that reply. `read-past` reads past one that is not mandatory, as zenoh
/// does, and refuses the message only for a mandatory one. A build without the
/// zenoh-session-rules capability has only refuse.
/// Upstream: Reads past an extension a Reply carries that is not mandatory, as every other
/// zenoh body's reader does, and refuses the Reply only for a mandatory one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyExtChain {
    /// `refuse`.
    Refuse,
    /// `read-past`.
    ReadPast,
}

impl ReplyExtChain {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Refuse => "refuse",
            Self::ReadPast => "read-past",
        }
    }

    const CHOICES: [&str; 2] = ["refuse", "read-past"];
    const ALL: [Self; 2] = [Self::Refuse, Self::ReadPast];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REPLY_EXT_CHAIN");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Refuse)
    }
}

impl Default for ReplyExtChain {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `declare-qos-ext`: How a session's Declares state their QoS. `stamped` is zenoh's: every
/// Declare the session writes carries the QoS extension of a declaration, control priority
/// and blocking, and a Declare that arrives without one is read at the default QoS.
/// `implied`, as zenoh-pico, writes no QoS extension on a Declare, so its bytes are
/// zenoh-pico's, and a Declare that arrives without one is read as a declaration's QoS, as
/// zenoh-pico sends its own. Either way the session sends its own Declares at control
/// priority and blocking.
/// Upstream: Makes each Declare with the QoS of a declaration, control priority and
/// blocking, which its codec writes as the QoS extension because it is not the default
/// (`commons/zenoh-codec/src/network/declare.rs` @
/// `if ext_qos != &declare::ext::QoSType::DEFAULT {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclareQosExt {
    /// `stamped`.
    Stamped,
    /// `implied`.
    Implied,
}

impl DeclareQosExt {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Stamped => "stamped",
            Self::Implied => "implied",
        }
    }

    const CHOICES: [&str; 2] = ["stamped", "implied"];
    const ALL: [Self; 2] = [Self::Stamped, Self::Implied];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_DECLARE_QOS_EXT");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Implied)
    }
}

impl Default for DeclareQosExt {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `held-replies-at-deadline`: What a get that asked for the latest reply of each key hands
/// its program when its deadline passes before its last final arrived. `deliver` hands the
/// replies it held back, then the timeout, as zenoh does. `discard` lets go of them unread
/// and hands the timeout alone, as zenoh-pico does, so a program hears a held reply only
/// when every final came. A get ended by its last final hands what it held under either
/// value, and a get of any other consolidation holds nothing back. The library is built
/// with one value, which no session or document chooses.
/// Upstream: Hands a get asked for the latest reply of each key the replies it held back
/// when its deadline passes before its last final, then the timeout reply
/// (`zenoh/src/api/session.rs` @ `Timeout on query {}! Send error and close.`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldRepliesAtDeadline {
    /// `deliver`.
    Deliver,
    /// `discard`.
    Discard,
}

impl HeldRepliesAtDeadline {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Deliver => "deliver",
            Self::Discard => "discard",
        }
    }

    const CHOICES: [&str; 2] = ["deliver", "discard"];
    const ALL: [Self; 2] = [Self::Deliver, Self::Discard];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Discard)
    }
}

impl Default for HeldRepliesAtDeadline {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `consolidation-tie`: Which of two replies of one key a get that consolidates keeps when
/// neither is newer. `first` reads a reply's time alone, an unstamped reply's as zero, and
/// keeps the reply it holds unless the new one's time is later, as zenoh-pico does: of
/// replies of one time, or of replies with no timestamp, the first to arrive is kept.
/// `last` orders replies by time and then by the source of the stamp, an unstamped reply
/// below every stamped one, and keeps a reply at least as recent as the one it holds, as
/// zenoh does: of two replies that tie, the later is kept. The rule decides the reply a get
/// that keeps the latest of each key hands, and the replies a monotonic get drops as stale.
/// Each get keeps by the value its session's policy holds. The build decides which values a
/// session may hold, its own value alone unless the build allows the other, and no document
/// chooses it.
/// Upstream: Orders the replies of one key by their timestamps, time and then the source of
/// the stamp, an unstamped reply below every stamped one, and keeps a reply at least as
/// recent as the one it holds, so of two replies that tie the later is kept
/// (`zenoh/src/api/session.rs` @ `>= reply.result.as_ref().unwrap().timestamp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsolidationTie {
    /// `first`.
    First,
    /// `last`.
    Last,
}

impl ConsolidationTie {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Last => "last",
        }
    }

    const CHOICES: [&str; 2] = ["first", "last"];
    const ALL: [Self; 2] = [Self::First, Self::Last];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_CONSOLIDATION_TIE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::First)
    }
}

impl Default for ConsolidationTie {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `held-payload-pieces`: How a payload the session lends out of several chunks of its own
/// store (a reply its own cache answers a get of the session with) is handed to the
/// program. `whole` lays it into one block held for the call, so it is one piece and the
/// contiguous view answers for it, as zenoh-pico's payload is one slice. `fragments` lends
/// it where it lies, a chain of its pieces read by the slice iterator and the reader, with
/// no copy, and the contiguous view refuses it. An attachment and an encoding's schema lent
/// in several pieces are laid whole under either value. The library is built with one
/// value, which no session or document chooses.
/// Upstream: Keeps no payload in several pieces of a store of its own: a payload a program
/// is handed lies in the one slice it was decoded into
/// (`vendor/zenoh-pico/src/protocol/codec.c` @ `_z_bytes_alias_arc_slice(bs, arcs);`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldPayloadPieces {
    /// `whole`.
    Whole,
    /// `fragments`.
    Fragments,
}

impl HeldPayloadPieces {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Whole => "whole",
            Self::Fragments => "fragments",
        }
    }

    const CHOICES: [&str; 2] = ["whole", "fragments"];
    const ALL: [Self; 2] = [Self::Whole, Self::Fragments];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_HELD_PAYLOAD_PIECES");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Whole)
    }
}

impl Default for HeldPayloadPieces {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `router-declared-key`: The text under which a node that routes for others holds a
/// declaration it received on a key not in canon form, and passes it on to its other links.
/// `as-given` is zenoh's router: the declaration is held under the text as it came and
/// passed on under it, so a peer is told what the declarer wrote. `canon` holds and passes
/// on the key's canon form, so one set of keys is told under one text and a peer that reads
/// keys in canon form alone reads it. Under either value a key in canon form is passed on
/// as it came, a text with no canon form is held nowhere and passed on to nobody, and the
/// inclusion of a held key is read on its canon form.
/// Upstream: A router holds a declaration under the resource it builds of the key's chunks
/// as they came, and passes it on under that resource's key
/// (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `let new = Arc::new(Resource::new(&from, chunk, None));`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouterDeclaredKey {
    /// `as-given`.
    AsGiven,
    /// `canon`.
    Canon,
}

impl RouterDeclaredKey {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AsGiven => "as-given",
            Self::Canon => "canon",
        }
    }

    const CHOICES: [&str; 2] = ["as-given", "canon"];
    const ALL: [Self; 2] = [Self::AsGiven, Self::Canon];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_ROUTER_DECLARED_KEY");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::AsGiven)
    }
}

impl Default for RouterDeclaredKey {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `redeclared-key-announce`: What a session sends when its program declares a key the
/// session declared already, for another publisher, subscriber, queryable or token, or for
/// a part of an advanced publisher or subscriber. `once` is zenoh's: the key's declaration
/// gains one more holder and nothing is sent. `again`, as zenoh-pico does, sends the key's
/// declaration once more under the id it already has, so a peer reads the bytes
/// zenoh-pico's session sends. Either way the key keeps one id and one declaration in the
/// session.
/// Upstream: Counts one more holder of a key expression the session declared already and
/// sends no declaration of it again (`zenoh/src/api/session.rs` @
/// `Some((expr_id, res)) if force || res.declared => {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedeclaredKeyAnnounce {
    /// `once`.
    Once,
    /// `again`.
    Again,
}

impl RedeclaredKeyAnnounce {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Again => "again",
        }
    }

    const CHOICES: [&str; 2] = ["once", "again"];
    const ALL: [Self; 2] = [Self::Once, Self::Again];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Again)
    }
}

impl Default for RedeclaredKeyAnnounce {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `reply-err-key`: Which key the Response that carries an Err names. `query-key` is
/// zenoh's: the key of the query it answers. `empty`, as zenoh-pico does, names no key: id
/// 0 and no text. Neither original reads the key of an Err it receives, which goes to its
/// query by the request id, so `empty` saves the key's bytes on every Err and changes
/// nothing a querier reads.
/// Upstream: Writes the query's key into the Response that carries an Err
/// (`zenoh/src/api/builders/reply.rs` @
/// `suffix: std::borrow::Cow::Owned(self.query.key_expr().as_str().to_owned()),`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyErrKey {
    /// `query-key`.
    QueryKey,
    /// `empty`.
    Empty,
}

impl ReplyErrKey {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::QueryKey => "query-key",
            Self::Empty => "empty",
        }
    }

    const CHOICES: [&str; 2] = ["query-key", "empty"];
    const ALL: [Self; 2] = [Self::QueryKey, Self::Empty];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REPLY_ERR_KEY");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Empty)
    }
}

impl Default for ReplyErrKey {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `reply-err-qos`: The QoS a session sends an Err at, in the Response that carries it and
/// on the link. `query` is zenoh's: the priority, congestion control and express of the
/// query it answers, as a reply goes. `data-block`, as zenoh-pico does, sends every Err at
/// the data priority, blocking and not express, whatever the query asked: an Err waits for
/// room on a full link rather than being dropped. A reply that is not an Err goes at the
/// query's QoS under either value. A build without the zenoh-session-rules capability has
/// only data-block.
/// Upstream: Sends an Err at the QoS of the query it answers
/// (`zenoh/src/api/builders/reply.rs` @ `ext_qos: self.query.inner.qos.into(),`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyErrQos {
    /// `data-block`.
    DataBlock,
    /// `query`.
    Query,
}

impl ReplyErrQos {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::DataBlock => "data-block",
            Self::Query => "query",
        }
    }

    const CHOICES: [&str; 2] = ["data-block", "query"];
    const ALL: [Self; 2] = [Self::DataBlock, Self::Query];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REPLY_ERR_QOS");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::DataBlock)
    }
}

impl Default for ReplyErrQos {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `request-target`: Whether the Request of a get carries the target its asker states.
/// `carry` is zenoh's: the target extension rides in every Request whose target is not the
/// default. `omit`, as zenoh-pico does, keeps the target with the asker and writes no
/// target into any Request, so a peer answers every query at its default target. A build
/// without the zenoh-session-rules capability has only omit.
/// Upstream: Writes the target the asker of a get states into its Request
/// (`zenoh/src/api/session.rs` @ `ext_target: target,`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestTarget {
    /// `omit`.
    Omit,
    /// `carry`.
    Carry,
}

impl RequestTarget {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Omit => "omit",
            Self::Carry => "carry",
        }
    }

    const CHOICES: [&str; 2] = ["omit", "carry"];
    const ALL: [Self; 2] = [Self::Omit, Self::Carry];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_REQUEST_TARGET");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Omit)
    }
}

impl Default for RequestTarget {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `consolidation-numbering`: How the Request of a get numbers the consolidation mode its
/// asker states. `auto-at-zero` is zenoh's: 0 is the mode left to the default, and `none`,
/// `monotonic` and `latest` are 1 to 3. `none-at-zero`, as zenoh-pico writes its own enum,
/// numbers `none`, `monotonic` and `latest` 0 to 2. Neither writes the field for a mode
/// left to the default. A peer reads the byte in its own numbering, so the sessions of one
/// deployment state the same. A build without the zenoh-session-rules capability has only
/// none-at-zero.
/// Upstream: Numbers the consolidation field of a Query `Auto` 0 and the modes `None`,
/// `Monotonic` and `Latest` 1 to 3 (`commons/zenoh-codec/src/zenoh/query.rs` @
/// `ConsolidationMode::Latest => 3,`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsolidationNumbering {
    /// `none-at-zero`.
    NoneAtZero,
    /// `auto-at-zero`.
    AutoAtZero,
}

impl ConsolidationNumbering {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::NoneAtZero => "none-at-zero",
            Self::AutoAtZero => "auto-at-zero",
        }
    }

    const CHOICES: [&str; 2] = ["none-at-zero", "auto-at-zero"];
    const ALL: [Self; 2] = [Self::NoneAtZero, Self::AutoAtZero];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::NoneAtZero)
    }
}

impl Default for ConsolidationNumbering {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `liveliness-interest-qos`: Whether the Interest of a liveliness subscriber carries the
/// QoS extension. `carry` is zenoh's: the extension states the control priority every
/// interest of zenoh's routing goes at, and the session sends it at that priority. `omit`,
/// as zenoh-pico does, writes no extension into any Interest, which is then sent and read
/// at the default QoS. A build without the zenoh-session-rules capability has only omit.
/// Upstream: Writes the QoS of an interest into the Interest of a liveliness subscriber
/// (`zenoh/src/api/session.rs` @ `ext_qos: interest::ext::QoSType::INTEREST,`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivelinessInterestQos {
    /// `omit`.
    Omit,
    /// `carry`.
    Carry,
}

impl LivelinessInterestQos {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Omit => "omit",
            Self::Carry => "carry",
        }
    }

    const CHOICES: [&str; 2] = ["omit", "carry"];
    const ALL: [Self; 2] = [Self::Omit, Self::Carry];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Omit)
    }
}

impl Default for LivelinessInterestQos {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `closed-entity-key`: What the close of a session leaves of the rows of its subscribers,
/// liveliness subscribers, liveliness tokens and queryables. `take`, as zenoh-pico does,
/// lets go of each row whole, its key with it, so the key accessor of a handle kept past
/// the close answers none. `keep`, as zenoh-c does, lets go of each row's callback and
/// tells no peer, as `take` does, while the row keeps its key and the words the handle's
/// accessor reads until the handle is undeclared or dropped, so the accessor answers the
/// key it was declared on after the close too. Either value lets go of every callback at
/// the close. A build without the zenoh-session-rules capability has only take.
/// Upstream: Takes the states of the subscribers and the queryables out of the session at
/// its close, each one's key staying with its handle (`zenoh/src/api/session.rs` @
/// `let _subscribers = std::mem::take(&mut state.subscribers);`), so an accessor of a
/// handle reads the key it was declared on after the close as before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosedEntityKey {
    /// `take`.
    Take,
    /// `keep`.
    Keep,
}

impl ClosedEntityKey {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Keep => "keep",
        }
    }

    const CHOICES: [&str; 2] = ["take", "keep"];
    const ALL: [Self; 2] = [Self::Take, Self::Keep];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_CLOSED_ENTITY_KEY");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Take)
    }
}

impl Default for ClosedEntityKey {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `liveliness-interest-keyexprs`: What the Interest of a liveliness subscriber and of a
/// liveliness get asks the peer for besides its tokens. `ask` is upstream's, and
/// zenoh-pico's: the peer's key expression declarations too, so the peer may declare an id
/// for a key before it names a token by it. `omit` asks for the tokens alone, for a
/// deployment whose nodes name keys by the key-id dictionary they all hold, where the peer
/// needs no declaration to shorten a key. A session of the cooperative engine opens under
/// `omit` whatever its `key-wire-form`: on a link that does not name keys by that
/// dictionary the peer, asked for no declaration, answers each token by its whole key,
/// which costs the key's bytes in every answer. The engine of the zenoh-c ABI keeps `omit`
/// to a session whose `key-wire-form` and the value stated for each of its endpoints are
/// all `shared`, and its router node refuses `omit` always.
/// Upstream: Asks the peer for its key expression declarations with its tokens in the
/// Interest of a liveliness subscriber and of a liveliness get (`zenoh/src/api/session.rs`
/// @ `options: InterestOptions::KEYEXPRS + InterestOptions::TOKENS,`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivelinessInterestKeyexprs {
    /// `ask`.
    Ask,
    /// `omit`.
    Omit,
}

impl LivelinessInterestKeyexprs {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Omit => "omit",
        }
    }

    const CHOICES: [&str; 2] = ["ask", "omit"];
    const ALL: [Self; 2] = [Self::Ask, Self::Omit];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LIVELINESS_INTEREST_KEYEXPRS");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Ask)
    }
}

impl Default for LivelinessInterestKeyexprs {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `declared-key-announce`: When a key the program declares goes on the wire. `at-declare`
/// is upstream's and zenoh-pico's: the declaration is sent as the program declares the key.
/// `at-first-entity` keeps it in the session until a publisher, subscriber, queryable,
/// querier, token or liveliness subscriber is declared on it, and sends it then, before
/// that entity; a put, a delete or a get on a key no entity named yet sends the key whole.
/// A key no entity ever named is never on the wire, and its undeclaration sends nothing.
/// What the session receives is read the same under either value.
/// Upstream: Sends a key expression's declaration as the program declares it
/// (`zenoh/src/api/session.rs` @ `body: DeclareBody::DeclareKeyExpr(DeclareKeyExpr {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclaredKeyAnnounce {
    /// `at-declare`.
    AtDeclare,
    /// `at-first-entity`.
    AtFirstEntity,
}

impl DeclaredKeyAnnounce {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AtDeclare => "at-declare",
            Self::AtFirstEntity => "at-first-entity",
        }
    }

    const CHOICES: [&str; 2] = ["at-declare", "at-first-entity"];
    const ALL: [Self; 2] = [Self::AtDeclare, Self::AtFirstEntity];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_DECLARED_KEY_ANNOUNCE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::AtDeclare)
    }
}

impl Default for DeclaredKeyAnnounce {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `declared-key-retire`: What a session sends when the last holder of a key it declared on
/// the wire lets go of it. `at-undeclare` is upstream's and zenoh-pico's: the key's
/// undeclaration is sent then. `at-close` sends nothing: the key stays declared to every
/// peer, under its id, until the session closes, and a later declaration of the same key
/// takes it back under that id with nothing sent. Such a key keeps its row; when the table
/// is full, one of them is undeclared on the wire to make room. A key that never went on
/// the wire sends nothing under either value.
/// Upstream: Sends a key expression's undeclaration when its last holder lets go of it
/// (`zenoh/src/api/session.rs` @
/// `body: DeclareBody::UndeclareKeyExpr(UndeclareKeyExpr { id: expr_id }),`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclaredKeyRetire {
    /// `at-undeclare`.
    AtUndeclare,
    /// `at-close`.
    AtClose,
}

impl DeclaredKeyRetire {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AtUndeclare => "at-undeclare",
            Self::AtClose => "at-close",
        }
    }

    const CHOICES: [&str; 2] = ["at-undeclare", "at-close"];
    const ALL: [Self; 2] = [Self::AtUndeclare, Self::AtClose];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_DECLARED_KEY_RETIRE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::AtUndeclare)
    }
}

impl Default for DeclaredKeyRetire {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `retraction-naming`: What a session's retraction of a subscriber, a queryable or a
/// liveliness token names beside the entity's id. `none` is zenoh's: no key, beside an
/// empty key for a subscriber and a queryable and the id alone for a token. `declared`, as
/// zenoh-pico, names the key as the declaring library names the entity's own key: the id of
/// the key expression declared for it and the rest of the key, or the whole key where none
/// was declared; an entity that library retracts by its id alone, as zenoh-pico does a
/// client's subscribers and queryables, is retracted so. `package` names what the package's
/// crate the build links answers for the entity's kind (CONFIG_WZ_PACKAGE_SLOT, the item
/// RETRACTION_NAME): no key, the key as `declared` names it, or the whole key as one text,
/// which a peer reads without the declaration. Every peer finds the entity by its id under
/// each value, and a key that cannot be composed within the bound of a key goes by the id
/// alone. The retraction of a key expression and the end of an Interest carry no key under
/// any value. A session opens at the value its document or profile states, else at the
/// build's; a build that keeps one value has no other.
/// Upstream: Retracts a liveliness token by its id alone (`zenoh/src/api/session.rs` @
/// `ext_wire_expr: WireExprType::null(),`), and a subscriber and a queryable by the id
/// beside an empty key, which every peer reads as no key (`zenoh/src/api/session.rs` @
/// `wire_expr: WireExpr::empty(),`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetractionNaming {
    /// `none`.
    None,
    /// `declared`.
    Declared,
    /// `package`.
    Package,
}

impl RetractionNaming {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Declared => "declared",
            Self::Package => "package",
        }
    }

    const CHOICES: [&str; 3] = ["none", "declared", "package"];
    const ALL: [Self; 3] = [Self::None, Self::Declared, Self::Package];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_RETRACTION_NAMING");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Declared)
    }
}

impl Default for RetractionNaming {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `entity-key-declaration`: Which key expression a session declares for an entity of its
/// own, and which key it announces the entity on. `zenoh` is zenoh's own: a subscriber and
/// a queryable declare their key up to its first wild chunk and are announced on that
/// declaration, by its id alone where the key has no wild chunk and by its id and the rest
/// of the key otherwise; a liveliness token and a liveliness subscriber's Interest declare
/// nothing and name the key the program handed, whole, or by its declaration where the
/// program declared it. `zenoh-pico` declares the same prefix for a subscriber but
/// announces it on the key the program handed, and declares the whole key for a token and
/// for a liveliness subscriber, announced on that declaration. A publisher, a querier, a
/// get and a queryable go as both libraries send them under either value. A session opens
/// at the value its document or profile states, else at the build's; a build that keeps one
/// value has no other.
/// Upstream: Declares a subscriber's and a queryable's key up to its first wild chunk and
/// announces the entity on that declaration (`zenoh/src/api/builders/subscriber.rs` @
/// `key_expr = self.session.declare_nonwild_prefix(key_expr)?;`), and announces a
/// liveliness token and asks a liveliness subscriber's Interest on the key the program
/// handed, declaring none (`zenoh/src/api/session.rs` @
/// `wire_expr: key_expr.to_wire(self).to_owned(),`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKeyDeclaration {
    /// `zenoh`.
    Zenoh,
    /// `zenoh-pico`.
    ZenohPico,
}

impl EntityKeyDeclaration {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Zenoh => "zenoh",
            Self::ZenohPico => "zenoh-pico",
        }
    }

    const CHOICES: [&str; 2] = ["zenoh", "zenoh-pico"];
    const ALL: [Self; 2] = [Self::Zenoh, Self::ZenohPico];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::ZenohPico)
    }
}

impl Default for EntityKeyDeclaration {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `initial-push-interest-id`: What interest id a peer session writes on the declarations
/// it pushes to a peer it meets, the push the DeclareFinal of the initial interest ends.
/// `zero`, as zenoh-pico, writes the initial interest's id, 0, on each of them. `none`, as
/// zenoh's peer, writes none. Either way a declaration sent to a router or to a node south
/// of the session, and one sent as it is made, carries no interest id, and an answer to a
/// peer's Interest carries that Interest's id.
/// Upstream: A peer pushes what it declares to a north-bound peer with no interest id, the
/// push being no answer to an interest on the wire
/// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
/// `it's not because of initial interest that we push subscribers to north-bound peers.`),
/// and ends that push with the DeclareFinal of the initial interest alone
/// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `interest_id: Some(INITIAL_INTEREST_ID),`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialPushInterestId {
    /// `none`.
    None,
    /// `zero`.
    Zero,
}

impl InitialPushInterestId {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Zero => "zero",
        }
    }

    const CHOICES: [&str; 2] = ["none", "zero"];
    const ALL: [Self; 2] = [Self::None, Self::Zero];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Zero)
    }
}

impl Default for InitialPushInterestId {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `initial-push-remote`: Which remotes a peer session pushes its declarations to as it
/// meets them, the push the DeclareFinal of the initial interest ends. `any-role`, as
/// zenoh-pico, pushes to every peer link it adds, whatever role the remote announced: a
/// router and a client too. `north-bound-peer`, as zenoh's peer, pushes only to a peer it
/// meets as a north-bound peer. Which of the session's links the push goes to at all is its
/// initial-final-every-peer-link policy; a client session pushes to none under either
/// value. A build without the zenoh-session-rules capability has only any-role.
/// Upstream: A peer pushes what it declares to a new face and ends the push with the
/// DeclareFinal of the initial interest only where it and the remote meet as two
/// north-bound peers (`zenoh/src/net/routing/hat/peer/mod.rs` @
/// `let do_initial_interest =`), so a router or a client it meets is told neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialPushRemote {
    /// `any-role`.
    AnyRole,
    /// `north-bound-peer`.
    NorthBoundPeer,
}

impl InitialPushRemote {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AnyRole => "any-role",
            Self::NorthBoundPeer => "north-bound-peer",
        }
    }

    const CHOICES: [&str; 2] = ["any-role", "north-bound-peer"];
    const ALL: [Self; 2] = [Self::AnyRole, Self::NorthBoundPeer];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::AnyRole)
    }
}

impl Default for InitialPushRemote {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `link-refusal`: What a listening session tells a peer whose connection it has no room
/// for: it holds as many links as max_faces admits, or no place or memory for another.
/// `close-with-reason` is zenoh's: the session reads what the peer sent, writes a Close of
/// the link with the reason MAX_LINKS, which the peer's handshake reads in place of its
/// answer, and closes the connection. `fin`, as zenoh-pico's accept task does, closes the
/// connection unread, and the peer reads the end of the stream. A link the link admission
/// refuses, a second link to a node the session holds, is told the same way at either end
/// of it: zenoh's refusal of a link past the count it holds is the same Close, and
/// zenoh-pico writes nothing on a link it refuses. A connection that arrives while as many
/// handshakes are under way as accept_pending admits is not refused here
/// (accept-pending-close).
/// Upstream: Closes a link past the count it holds with a Close that says why
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkRefusal {
    /// `close-with-reason`.
    CloseWithReason,
    /// `fin`.
    Fin,
}

impl LinkRefusal {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::CloseWithReason => "close-with-reason",
            Self::Fin => "fin",
        }
    }

    const CHOICES: [&str; 2] = ["close-with-reason", "fin"];
    const ALL: [Self; 2] = [Self::CloseWithReason, Self::Fin];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LINK_REFUSAL");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Fin)
    }
}

impl Default for LinkRefusal {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `establishment-failure`: What a session tells its peer when the establishment of a
/// unicast link fails: a message out of its step, sizes or extensions it refuses, or an
/// answer that does not come in time. `close-with-reason` is zenoh's: the peer is sent a
/// Close with the reason, then the link is closed. `fin`, as zenoh-pico's dial and accept
/// do, writes nothing and closes the link, and the peer reads the end of the stream. The
/// session's own record of why the link ended is the same under either value. An
/// established session that closes tells its peer under either value, and a peer a full
/// listener has no room for, or a link the link admission refuses for another to the same
/// node, is answered by link-refusal.
/// Upstream: Closes the link of a unicast establishment that fails with a Close that says
/// why, at either end (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
/// `let _ = link_unicast.close(reason).await;`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EstablishmentFailure {
    /// `close-with-reason`.
    CloseWithReason,
    /// `fin`.
    Fin,
}

impl EstablishmentFailure {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::CloseWithReason => "close-with-reason",
            Self::Fin => "fin",
        }
    }

    const CHOICES: [&str; 2] = ["close-with-reason", "fin"];
    const ALL: [Self; 2] = [Self::CloseWithReason, Self::Fin];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Fin)
    }
}

impl Default for EstablishmentFailure {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `link-activation`: When a session whose read task does not start with its open opens its
/// links: its listeners, its groups and its dials. `at-open` is upstream's and
/// zenoh-pico's: the open binds, joins and dials before it returns, and fails when the
/// session's links do not come up. `at-first-run` holds them back until the read task first
/// runs, and opens them on the thread that runs it: the program's run of a task it armed,
/// or the start of the library's read task, which then answers what the open would have. A
/// task withdrawn before it runs leaves the session with no link, and its close has none to
/// end. What the program declared meanwhile goes out in each link's first replay. A session
/// whose read task starts with its open, and one the application drives, open their links
/// at the open under either value.
/// Upstream: Opens the session's links in its open: the runtime's start binds its listeners
/// and dials its connect endpoints before the open returns (`zenoh/src/api/session.rs` @
/// `runtime.start().await?;`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkActivation {
    /// `at-open`.
    AtOpen,
    /// `at-first-run`.
    AtFirstRun,
}

impl LinkActivation {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AtOpen => "at-open",
            Self::AtFirstRun => "at-first-run",
        }
    }

    const CHOICES: [&str; 2] = ["at-open", "at-first-run"];
    const ALL: [Self; 2] = [Self::AtOpen, Self::AtFirstRun];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LINK_ACTIVATION");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::AtOpen)
    }
}

impl Default for LinkActivation {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `lease-expiry`: When a link whose peer has gone quiet is let go for its lease.
/// `after-last-receipt` is zenoh's: a message received stamps its time, the lease counts
/// from the later of the establishment and the last message, and ends once it has passed.
/// `once-a-lease` is zenoh-pico's: the lease is judged a lease after the judgment before,
/// the establishment standing for the first one before, and a judgment keeps a peer heard
/// since the one before and lets go of one that was not. A message received stamps its time
/// under either value. So a peer is let go after between one and two leases of quiet.
/// Either way the lease is the one the two ends adopted. A group member is let go a lease
/// after it was last heard under either value, its lease bounded as `link-lease` says, so
/// no member outlives its own. The library is built with one value, which no session or
/// document chooses.
/// Upstream: Ends a link whose peer has sent nothing for the lease since the last batch it
/// read: a link's reader restarts a tracker on each batch, and the tracker, woken at its
/// last restart plus the lease, finds no restart since and expires the link
/// (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `bail!("{link}: expired after {} milliseconds", lease_tracker.timeout().as_millis());`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseExpiry {
    /// `after-last-receipt`.
    AfterLastReceipt,
    /// `once-a-lease`.
    OnceALease,
}

impl LeaseExpiry {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AfterLastReceipt => "after-last-receipt",
            Self::OnceALease => "once-a-lease",
        }
    }

    const CHOICES: [&str; 2] = ["after-last-receipt", "once-a-lease"];
    const ALL: [Self; 2] = [Self::AfterLastReceipt, Self::OnceALease];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_LEASE_EXPIRY");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::OnceALease)
    }
}

impl Default for LeaseExpiry {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `endpoint-pair-rule`: How the pairs of an endpoint's `#config` span are read, by the
/// dial's reader of the text, the open's judgement of it and a group's or a scout's
/// endpoint alike. `pico` is zenoh-pico's: a key written twice keeps its last value, a key
/// the link does not read ends the reading and nothing after it is read, each key is the
/// text up to the next `=` over the rest of the span, so a pair with no `=` joins the next
/// pair's key, and a rest with no `=` at all refuses the endpoint. `zenoh` is zenoh's: a
/// key written twice keeps its first value, the span is cut at each `;` and a key the link
/// does not read is passed over.
/// Upstream: Takes the first value of a key an endpoint's config states twice and passes
/// over every key its link does not read (`commons/zenoh-protocol/src/core/parameters.rs` @
/// `iter(s).find(|(key, _)| *key == k).map(|(_, value)| value)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointPairRule {
    /// `pico`.
    Pico,
    /// `zenoh`.
    Zenoh,
}

impl EndpointPairRule {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Pico => "pico",
            Self::Zenoh => "zenoh",
        }
    }

    const CHOICES: [&str; 2] = ["pico", "zenoh"];
    const ALL: [Self; 2] = [Self::Pico, Self::Zenoh];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Pico)
    }
}

impl Default for EndpointPairRule {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `known-peer-mismatch`: What a group does when a member it admitted sends a JOIN whose
/// terms it can no longer read it by: which terms those are is the group's JOIN rule.
/// `end-transport` is zenoh's: the group's session ends, its members are released and its
/// link is closed, and nothing joins the group again. `forget-peer` is zenoh-pico's: the
/// member is let go, its departure told, and the group runs on; the member's next JOIN
/// admits it again under the terms it then states. Under zenoh's rule a member's JOIN of
/// another batch size is heard either way, as zenoh reads a member's batch size only at its
/// admission. The library is built with one value, which no session or document chooses.
/// Upstream: Ends the whole group transport when a member's JOIN states another version,
/// zid, role, resolution, lease or offer of conduits than the one that admitted it: the
/// JOIN's read fails (`io/zenoh-transport/src/multicast/rx.rs` @ `bail!("{}", e);`), and
/// the link's reader that sees the failure deletes its transport
/// (`io/zenoh-transport/src/multicast/link.rs` @
/// `zenoh_runtime::ZRuntime::Net.spawn(async move { c_transport.delete().await });`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownPeerMismatch {
    /// `end-transport`.
    EndTransport,
    /// `forget-peer`.
    ForgetPeer,
}

impl KnownPeerMismatch {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::EndTransport => "end-transport",
            Self::ForgetPeer => "forget-peer",
        }
    }

    const CHOICES: [&str; 2] = ["end-transport", "forget-peer"];
    const ALL: [Self; 2] = [Self::EndTransport, Self::ForgetPeer];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::ForgetPeer)
    }
}

impl Default for KnownPeerMismatch {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `group-join-rule`: Whose rule a group judges its members' JOINs by. `pico` is
/// zenoh-pico's: a member's JOIN gives the member its next sequence numbers and its lease,
/// a member whose resolutions or batch size changed is one the group can no longer read,
/// and the group sends a KeepAlive in each keep-alive tick it sent nothing in. `zenoh` is
/// zenoh's: a member's JOIN seeds nothing, another id, role, lease or offer of conduits
/// than its admission's is one the group can no longer read, another node's JOIN at a
/// member's address replaces the member, a full table turns a new node away before its
/// terms are read, a node that offers no per-priority conduits ignores a JOIN that does,
/// and the group sends only its JOINs. What becomes of a member the group can no longer
/// read is `known-peer-mismatch`. The library is built with one value, which no session or
/// document chooses.
/// Upstream: Reads a member's JOIN against the JOIN that admitted it, and another id, role,
/// lease or offer of conduits than the admission's fails the read
/// (`io/zenoh-transport/src/multicast/rx.rs` @
/// `TransportBody::Join(join) => self.handle_join_from_peer(join, peer)?,`); a node that
/// offers no per-priority conduits ignores a JOIN that does
/// (`io/zenoh-transport/src/multicast/rx.rs` @
/// `if !self.manager.config.multicast.is_qos && join.ext_qos.is_some() {`); the group sends
/// only its JOINs (`io/zenoh-transport/src/multicast/link.rs` @
/// `_ = join(last_join, config.join_interval) => {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupJoinRule {
    /// `zenoh`.
    Zenoh,
    /// `pico`.
    Pico,
}

impl GroupJoinRule {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Zenoh => "zenoh",
            Self::Pico => "pico",
        }
    }

    const CHOICES: [&str; 2] = ["zenoh", "pico"];
    const ALL: [Self; 2] = [Self::Zenoh, Self::Pico];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_GROUP_JOIN_RULE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Pico)
    }
}

impl Default for GroupJoinRule {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `peer-asks-peers-entities`: Whether a peer session asks the other peers it links to,
/// beside a router, for their subscribers and queryables: the Interest of a write filter, a
/// matching listener or a querier. `when-a-router`, as zenoh-pico's peer, asks every peer
/// it links to once it asks at all, which a zenoh-pico peer does only while a router is
/// among them. `never`, as zenoh's peer, asks a router and no peer, whose answer comes from
/// the declarations peers push to each other unasked. A client is asked nothing under
/// either value, and a router asks nothing.
/// Upstream: A peer asks for subscribers and queryables only the faces whose remote holds
/// it south (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `.filter(|f| f.remote_bound.is_south())`), never a peer beside it, whose peer hat
/// answers that question only to a face south of it
/// (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `debug_assert!(ctx.src_face.region.bound().is_south());`). zenoh and zenoh-c ask another
/// peer `never`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerAsksPeersEntities {
    /// `never`.
    Never,
    /// `when-a-router`.
    WhenARouter,
}

impl PeerAsksPeersEntities {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::WhenARouter => "when-a-router",
        }
    }

    const CHOICES: [&str; 2] = ["never", "when-a-router"];
    const ALL: [Self; 2] = [Self::Never, Self::WhenARouter];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::WhenARouter)
    }
}

impl Default for PeerAsksPeersEntities {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `peer-ends-asks-on-peers`: Whether a peer session ends on the other peers it links to
/// the Interests it asked them: a liveliness subscriber's, which asks for the tokens to
/// come, and any other that asks for what is declared later. `always`, as zenoh-pico's
/// peer, asks them and ends each with its Final. `never`, as zenoh's peer, sends another
/// peer no Final, and so asks it nothing for what is declared later, which nothing could
/// then end; the tokens it would have heard come in the declarations peers push to each
/// other unasked. A router and a client are asked and told as before under either value.
/// Upstream: A peer beside another holds no Interest of it to end: its north-bound peer hat
/// asserts it is not north-bound as it ends one
/// (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `debug_assert!(!self.region().bound().is_north());`), so a peer asks another nothing it
/// would have to end. zenoh and zenoh-c end an Interest on another peer `never`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerEndsAsksOnPeers {
    /// `never`.
    Never,
    /// `always`.
    Always,
}

impl PeerEndsAsksOnPeers {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Always => "always",
        }
    }

    const CHOICES: [&str; 2] = ["never", "always"];
    const ALL: [Self; 2] = [Self::Never, Self::Always];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Always)
    }
}

impl Default for PeerEndsAsksOnPeers {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `keep-alive-pace`: When a link sends a KeepAlive to keep its peer's lease of it. tick:
/// at the end of each keep-alive interval the link sent nothing in, as zenoh-pico does, so
/// a link that sent just after an interval began is silent for up to two intervals; that
/// stays within the peer's lease where the lease holds more than two. after-last-send: one
/// interval after the link last sent anything, as zenoh does, so the link is never silent
/// for longer than an interval, whatever the lease's division. A build without the
/// keep-alive-after-send capability has only tick.
/// Upstream: zenoh's link writer restarts its keep-alive at each batch it writes and sends
/// a KeepAlive when it runs out (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `keep_alive_tracker.reset();`), so the line is never silent for longer than an interval.
/// zenoh-pico's keep-alive task wakes every interval and sends one only where nothing was
/// sent since its last wake (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `if (!ztu->_common._transmitted) {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepAlivePace {
    /// `tick`.
    Tick,
    /// `after-last-send`.
    AfterLastSend,
}

impl KeepAlivePace {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Tick => "tick",
            Self::AfterLastSend => "after-last-send",
        }
    }

    const CHOICES: [&str; 2] = ["tick", "after-last-send"];
    const ALL: [Self; 2] = [Self::Tick, Self::AfterLastSend];

    const fn stated() -> Option<Self> {
        let stated = option_env!("WZ_POLICY_KEEP_ALIVE_PACE");
        policy_choice(stated, &Self::CHOICES, &Self::ALL, Self::Tick)
    }
}

impl Default for KeepAlivePace {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// An upstream implementation an ABI stands in for: the sessions that ABI opens start from
/// that implementation's own behaviour ([`SessionPolicy::of_original`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Original {
    /// `zenoh-pico`.
    ZenohPico,
    /// `zenoh-c`.
    ZenohC,
    /// `zenoh`.
    Zenoh,
}

impl Original {
    /// The original as the declaration names it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::ZenohPico => "zenoh-pico",
            Self::ZenohC => "zenoh-c",
            Self::Zenoh => "zenoh",
        }
    }
}

/// The original whose ABI the build serves alone, its `original-*` feature the only one on: a
/// policy only the build decides is built at that original's own value there.
const SERVED_ALONE: Option<Original> = match (
    cfg!(feature = "original-zenoh-pico"),
    cfg!(feature = "original-zenoh-c"),
    cfg!(feature = "original-zenoh"),
) {
    (true, false, false) => Some(Original::ZenohPico),
    (false, true, false) => Some(Original::ZenohC),
    (false, false, true) => Some(Original::Zenoh),
    _ => None,
};

/// Each policy whose value in an original's own build is not its declared default: the
/// policy, the original and that value.
pub const ORIGINAL_DEFAULTS: &[(&str, Original, &str)] = &[
    ("tcp-keepalive", Original::ZenohC, "os-default"),
    ("tcp-keepalive", Original::Zenoh, "os-default"),
    ("udp-interface-bind", Original::ZenohC, "device"),
    ("udp-interface-bind", Original::Zenoh, "device"),
    ("tx-expiry-keeps-session", Original::ZenohC, "off"),
    ("tx-expiry-keeps-session", Original::Zenoh, "off"),
    ("send-without-link", Original::ZenohC, "accept"),
    ("send-without-link", Original::Zenoh, "accept"),
    ("multicast-link-requires-iface", Original::ZenohC, "off"),
    ("multicast-link-requires-iface", Original::Zenoh, "off"),
    ("listen-port-zero", Original::ZenohC, "on"),
    ("listen-port-zero", Original::Zenoh, "on"),
    ("join-sn-resolution", Original::ZenohC, "default"),
    ("join-sn-resolution", Original::Zenoh, "default"),
    ("open-initial-sn", Original::ZenohC, "zid-hash"),
    ("open-initial-sn", Original::Zenoh, "zid-hash"),
    ("link-lease", Original::ZenohC, "peers"),
    ("link-lease", Original::Zenoh, "peers"),
    ("droppable", Original::ZenohC, "best-effort-or-drop"),
    ("droppable", Original::Zenoh, "best-effort-or-drop"),
    ("fragment-first-after-gap", Original::ZenohC, "restart"),
    ("fragment-first-after-gap", Original::Zenoh, "restart"),
    ("stale-sn-chain", Original::ZenohC, "keep"),
    ("stale-sn-chain", Original::Zenoh, "keep"),
    ("crossing-links", Original::ZenohC, "tie-by-zid"),
    ("crossing-links", Original::Zenoh, "tie-by-zid"),
    ("handshake-cookie", Original::ZenohC, "stateless"),
    ("handshake-cookie", Original::Zenoh, "stateless"),
    (
        "key-declaration-demand",
        Original::ZenohC,
        "south-on-interest",
    ),
    (
        "key-declaration-demand",
        Original::Zenoh,
        "south-on-interest",
    ),
    ("held-publish-drop", Original::ZenohC, "held-faces"),
    ("held-publish-drop", Original::Zenoh, "held-faces"),
    ("querier-matching-includes", Original::ZenohC, "on"),
    ("querier-matching-includes", Original::Zenoh, "on"),
    ("aggregate-filter-match", Original::ZenohC, "intersects"),
    ("aggregate-filter-match", Original::Zenoh, "intersects"),
    ("local-subscriber", Original::ZenohC, "on"),
    ("local-subscriber", Original::Zenoh, "on"),
    ("local-queryable", Original::ZenohC, "on"),
    ("local-queryable", Original::Zenoh, "on"),
    ("scout-wildcard-ask", Original::ZenohC, "on"),
    ("scout-wildcard-ask", Original::Zenoh, "on"),
    ("scout-multicast-interfaces", Original::ZenohC, "on"),
    ("scout-multicast-interfaces", Original::Zenoh, "on"),
    ("handshake-sieve", Original::ZenohC, "on"),
    ("handshake-sieve", Original::Zenoh, "on"),
    ("interest-future", Original::ZenohC, "on"),
    ("interest-future", Original::Zenoh, "on"),
    ("interest-answer", Original::ZenohC, "on"),
    ("interest-answer", Original::Zenoh, "on"),
    ("lookup-after-loss", Original::ZenohC, "off"),
    ("lookup-after-loss", Original::Zenoh, "off"),
    ("reconnect", Original::ZenohC, "immediate-backoff"),
    ("reconnect", Original::Zenoh, "immediate-backoff"),
    ("client-connect-holds-endpoint", Original::ZenohC, "on"),
    ("client-connect-holds-endpoint", Original::Zenoh, "on"),
    ("loss-close", Original::ZenohC, "never"),
    ("loss-close", Original::Zenoh, "never"),
    ("listen-in-background", Original::ZenohC, "on"),
    ("listen-in-background", Original::Zenoh, "on"),
    ("accept-pending-close", Original::ZenohC, "on"),
    ("accept-pending-close", Original::Zenoh, "on"),
    ("concurrent-reads", Original::ZenohC, "on"),
    ("concurrent-reads", Original::Zenoh, "on"),
    ("group-tx-coalesce", Original::Zenoh, "on"),
    ("link-admission", Original::ZenohC, "on"),
    ("link-admission", Original::Zenoh, "on"),
    ("reply-ext-chain", Original::ZenohC, "read-past"),
    ("reply-ext-chain", Original::Zenoh, "read-past"),
    ("tls-material-at-link", Original::ZenohC, "on"),
    ("tls-material-at-link", Original::Zenoh, "on"),
    ("tls-empty-roots-refused", Original::ZenohC, "off"),
    ("tls-empty-roots-refused", Original::Zenoh, "off"),
    ("declare-qos-ext", Original::ZenohC, "stamped"),
    ("declare-qos-ext", Original::Zenoh, "stamped"),
    ("held-replies-at-deadline", Original::ZenohC, "deliver"),
    ("held-replies-at-deadline", Original::Zenoh, "deliver"),
    ("consolidation-tie", Original::ZenohC, "last"),
    ("consolidation-tie", Original::Zenoh, "last"),
    ("keyexpr-canonical-only", Original::ZenohC, "on"),
    ("keyexpr-canonical-only", Original::Zenoh, "on"),
    ("redeclared-key-announce", Original::ZenohC, "once"),
    ("redeclared-key-announce", Original::Zenoh, "once"),
    ("reply-err-key", Original::ZenohC, "query-key"),
    ("reply-err-key", Original::Zenoh, "query-key"),
    ("reply-err-qos", Original::ZenohC, "query"),
    ("reply-err-qos", Original::Zenoh, "query"),
    ("request-target", Original::ZenohC, "carry"),
    ("request-target", Original::Zenoh, "carry"),
    ("consolidation-numbering", Original::ZenohC, "auto-at-zero"),
    ("consolidation-numbering", Original::Zenoh, "auto-at-zero"),
    ("liveliness-interest-qos", Original::ZenohC, "carry"),
    ("liveliness-interest-qos", Original::Zenoh, "carry"),
    ("closed-entity-key", Original::ZenohC, "keep"),
    ("retraction-naming", Original::ZenohC, "none"),
    ("retraction-naming", Original::Zenoh, "none"),
    ("entity-key-declaration", Original::ZenohC, "zenoh"),
    ("entity-key-declaration", Original::Zenoh, "zenoh"),
    ("initial-push-interest-id", Original::ZenohC, "none"),
    ("initial-push-interest-id", Original::Zenoh, "none"),
    ("initial-push-remote", Original::ZenohC, "north-bound-peer"),
    ("initial-push-remote", Original::Zenoh, "north-bound-peer"),
    ("link-refusal", Original::ZenohC, "close-with-reason"),
    ("link-refusal", Original::Zenoh, "close-with-reason"),
    (
        "establishment-failure",
        Original::ZenohC,
        "close-with-reason",
    ),
    (
        "establishment-failure",
        Original::Zenoh,
        "close-with-reason",
    ),
    ("lease-expiry", Original::ZenohC, "after-last-receipt"),
    ("lease-expiry", Original::Zenoh, "after-last-receipt"),
    ("endpoint-pair-rule", Original::ZenohC, "zenoh"),
    ("endpoint-pair-rule", Original::Zenoh, "zenoh"),
    ("known-peer-mismatch", Original::ZenohC, "end-transport"),
    ("known-peer-mismatch", Original::Zenoh, "end-transport"),
    ("group-join-rule", Original::ZenohC, "zenoh"),
    ("group-join-rule", Original::Zenoh, "zenoh"),
    ("peer-asks-peers-entities", Original::ZenohC, "never"),
    ("peer-asks-peers-entities", Original::Zenoh, "never"),
    ("peer-ends-asks-on-peers", Original::ZenohC, "never"),
    ("peer-ends-asks-on-peers", Original::Zenoh, "never"),
    ("keep-alive-pace", Original::ZenohC, "after-last-send"),
    ("keep-alive-pace", Original::Zenoh, "after-last-send"),
];

/// The value `original`'s own build gives the policy named `policy` where it is not the
/// policy's declared default; `None` where it is, or where no policy is so named.
pub fn original_default(policy: &str, original: Original) -> Option<&'static str> {
    ORIGINAL_DEFAULTS
        .iter()
        .find(|(id, of, _)| *id == policy && *of == original)
        .map(|(_, _, value)| *value)
}

/// The value of every policy, as one snapshot: what a creator resolved and handed the machines of
/// its scope. A machine reads a policy only through the accessor of its field, never from the
/// build. Each value lies inside the build's domain of its policy ([`PolicyValue::DOMAIN`]), and a
/// policy whose domain is one value reads as that value whatever was selected ([`Bound::get`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SessionPolicy {
    /// `multicast-loopback`. Upstream: Never sets IP_MULTICAST_LOOP on a multicast socket,
    /// so each sending socket keeps the operating system's setting.
    multicast_loopback: MulticastLoopbackBound,
    /// `tcp-keepalive`. Upstream: Never sets SO_KEEPALIVE on a TCP socket it dials, listens
    /// on or accepts. zenoh and zenoh-c keep the operating system's setting there
    /// (`os-default`).
    tcp_keepalive: TcpKeepaliveBound,
    /// `udp-interface-bind`. Upstream: Binds a UDP socket whose endpoint names an interface
    /// to that device by its name, a dial's socket bound on the unspecified address first,
    /// on Linux and Android, and passes the name over on other systems; a listener's socket
    /// is bound to it as a dial's is. zenoh and zenoh-c do so (`device`).
    udp_interface_bind: UdpInterfaceBindBound,
    /// `tx-no-progress-deadline`. Upstream: Gives a blocking message one wait_before_close
    /// for the whole of it, however many fragments go out: its deadline has no cap to
    /// extend by, so a fragment out leaves the deadline where it is.
    tx_no_progress_deadline: TxNoProgressDeadlineBound,
    /// `tx-expiry-keeps-session`. Upstream: Closes the session as unresponsive when a
    /// blocking message found no room in its deadline, and tells the sender nothing.
    tx_expiry_keeps_session: TxExpiryKeepsSessionBound,
    /// `send-without-link`. Upstream: Answers a put or a get its transport did not send as
    /// sent: the session hands the message to its primitives, a call that answers nothing
    /// (`zenoh/src/api/session.rs` @ `primitives.send_push_consume(`).
    send_without_link: SendWithoutLinkBound,
    /// `declaration-sync-pacing`. Upstream: Replays every declaration it holds to a new
    /// peer in one call, as soon as the session is open again.
    declaration_sync_pacing: DeclarationSyncPacingBound,
    /// `declaration-sync-final-in-burst`. Upstream: Sends no turns: ends what it tells a
    /// new peer with the DeclareFinal of the initial interest right after the last
    /// declaration, in the same call.
    declaration_sync_final_in_burst: DeclarationSyncFinalInBurstBound,
    /// `datagram-fragment-pacing`. Upstream: Writes the fragments of a large message to a
    /// datagram socket back to back, as fast as the socket takes them, however small the
    /// receiver's buffer.
    datagram_fragment_pacing: DatagramFragmentPacingBound,
    /// `multicast-link-requires-iface`. Upstream: Opens a multicast link whose locator
    /// names no interface on the first interface that can carry multicast, or on the
    /// kernel's choice when the host has none, so the link may sit on an interface nobody
    /// chose. zenoh-pico's listen has no link for a group that names no interface: `on`.
    multicast_link_requires_iface: MulticastLinkRequiresIfaceBound,
    /// `listen-port-zero`. Upstream: Binds a listener whose locator names port 0 on a port
    /// the system chooses (`io/zenoh-link-commons/src/tcp.rs` @
    /// `pub fn new_listener(&self, addr: &SocketAddr)`), and zenoh-c listens through it.
    /// zenoh-pico's listen has no link for a locator whose port is 0: `off`.
    listen_port_zero: ListenPortZeroBound,
    /// `reliable-gap-reconnect`. Upstream: Accepts a forward jump of the reliable channel's
    /// sequence number without a word: the frames in between are lost, the session stays
    /// open and nothing is repaired, so a peer's declaration lost that way is never
    /// noticed.
    reliable_gap_reconnect: ReliableGapReconnectBound,
    /// `entity-link-restriction`. Upstream: Lets every entity use every link of the
    /// session: a put reaches every link that wants it, a declaration is made to every
    /// link, a query goes to every link.
    entity_link_restriction: EntityLinkRestrictionBound,
    /// `targeted-query`. Upstream: Sends a query to every link whose peers declared a
    /// queryable it matches, and a caller cannot name the peer a query is for.
    targeted_query: TargetedQueryBound,
    /// `targeted-publication`. Upstream: Sends a put or a delete to every link whose peers
    /// declared a subscriber it matches, and a caller cannot name the node a write or a
    /// publisher is for.
    targeted_publication: TargetedPublicationBound,
    /// `publisher-admission-retry`. Upstream: Sends a put to every link at once and waits
    /// on each link for room in its queue; a put that finds none on a link is dropped there
    /// (or closes the session) and still reports success, and a caller cannot ask for it to
    /// be tried again.
    publisher_admission_retry: PublisherAdmissionRetryBound,
    /// `multi-route-atomic-tx`. Upstream: Sends a put to each link on its own terms: a link
    /// whose queue is full drops the frame or waits for room while the other links take it,
    /// so one put can reach some links and not others.
    multi_route_atomic_tx: MultiRouteAtomicTxBound,
    /// `entity-timestamp-opt-in`. Upstream: Hands every received sample's timestamp to the
    /// subscriber and every reply's to the querier, and lets any publisher attach the
    /// timestamp it is given.
    entity_timestamp_opt_in: EntityTimestampOptInBound,
    /// `reply-auto-timestamp`. Upstream: Sends a reply with the timestamp its handler gave
    /// it and with none when the handler gave none.
    reply_auto_timestamp: ReplyAutoTimestampBound,
    /// `subscriber-overload`. Upstream: Hands a sample to a channel handler that blocks its
    /// sender when the handler is full, so a slow consumer applies backpressure into the
    /// session and no sample is lost.
    subscriber_overload: SubscriberOverloadBound,
    /// `key-set`. Upstream: Takes a message on any key a peer sends, and finds the
    /// subscribers it reaches by matching that key against each subscription's pattern as
    /// text.
    key_set: KeySetBound,
    /// `sn-resolution`. Upstream: Advertises the 32-bit sequence-number resolution in its
    /// InitSyn and in the Join of a group unless its configuration states another: zenoh
    /// reads `transport/link/tx/sequence_number_resolution`, whose default is 32 bits, and
    /// zenoh-pico builds in `Z_SN_RESOLUTION 0x02` with no setting for another.
    sn_resolution: SnResolutionBound,
    /// `join-sn-resolution`. Upstream: States the 32-bit default in every Join whatever
    /// width the group's sequence numbers run at
    /// (`io/zenoh-transport/src/multicast/link.rs` @ `resolution: Resolution::default(),`),
    /// while a member refuses a Join that states another width than the one its
    /// configuration names (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if join.resolution != self.manager.config.resolution {`).
    join_sn_resolution: JoinSnResolutionBound,
    /// `open-initial-sn`. Upstream: Announces in its OpenSyn and its OpenAck an origin
    /// hashed from its own zid and its peer's, the same for every attempt of one pair of
    /// nodes (`io/zenoh-transport/src/unicast/establishment/mod.rs` @
    /// `let mut hasher = Shake128::default();`).
    open_initial_sn: OpenInitialSnBound,
    /// `link-lease`. Upstream: Ends a unicast link that has been quiet for the lease its
    /// peer advertised in its Open, longer or shorter than its own
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `other_lease: open_ack.lease,`,
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `other_lease: open_syn.lease,`), and a group member that has been quiet for the
    /// lease its Join advertised (`io/zenoh-transport/src/multicast/transport.rs` @
    /// `tokio::time::interval_at(tokio::time::Instant::now() + join.lease, join.lease);`).
    link_lease: LinkLeaseBound,
    /// `droppable`. Upstream: Drops a message for want of room where it is best-effort or
    /// its congestion control is drop (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`).
    droppable: DroppableBound,
    /// `supervision-after-expiry`. Upstream: Supervises nothing: an application that stops
    /// making progress is not noticed by the library, so there is no expiry and nothing for
    /// a later feed to do.
    supervision_after_expiry: SupervisionAfterExpiryBound,
    /// `e2e-supervision-notify`. Upstream: Supervises no stream's reception: a periodic
    /// message that stops arriving is not noticed by the library, so there is no loss to
    /// tell and no value to tell it with.
    e2e_supervision_notify: E2eSupervisionNotifyBound,
    /// `replay-reply-shape`. Upstream: Keeps no ring of sent frames, so there is no replay
    /// to answer and no shape to give it; a queryable the application declares answers
    /// whatever it replies.
    replay_reply_shape: ReplayReplyShapeBound,
    /// `replay-serve-holds-sends`. Upstream: Keeps no ring of sent frames and answers no
    /// replay, so a send is never held back for one.
    replay_serve_holds_sends: ReplayServeHoldsSendsBound,
    /// `replay-live-before-answer`. Upstream: Asks no publisher for what it sent before, so
    /// a live sample is delivered as it arrives and there is no replay to order it against.
    replay_live_before_answer: ReplayLiveBeforeAnswerBound,
    /// `event-ring-full`. Upstream: Keeps no record of the events a node has: a log call
    /// with no logger installed is dropped, so neither the oldest nor the newest of them
    /// survives.
    event_ring_full: EventRingFullBound,
    /// `clock-quality-stamping`. Upstream: Stamps with whatever time the system clock
    /// reads, and has no notion of whether that clock is set or follows a reference.
    clock_quality_stamping: ClockQualityStampingBound,
    /// `routing-face-drive`. Upstream: Reads each link of a node on a task of its own,
    /// spawned on the node's receive runtime (two worker threads unless the runtime is
    /// configured otherwise), and routes what that link brings on the same task under a
    /// read lock of the routing tables, so the links of a node are served by several
    /// threads at once.
    routing_face_drive: RoutingFaceDriveBound,
    /// `routing-table-sharing`. Upstream: Keeps a router's routing tables behind one
    /// reader-writer lock (`RwLock<Tables>` in its `TablesLock`), so a declaration, a face
    /// coming up or one leaving waits for the messages being routed, and they wait for it.
    routing_table_sharing: RoutingTableSharingBound,
    /// `reassembly-pool-overflow`. Upstream: Keeps one defragmentation buffer for each peer
    /// and channel, so a new fragmented message never waits on another peer's and there is
    /// no shared pool to fill. None of the three values is upstream's, since upstream has
    /// no such moment; `reject` is what wz did before the policy existed.
    reassembly_pool_overflow: ReassemblyPoolOverflowBound,
    /// `fragment-first-after-gap`. Upstream: Starts a new message with a fragment that
    /// carries the First marker while a message is open on its channel, the open message
    /// dropped, whatever sequence number the fragment carries after the open message's
    /// last.
    fragment_first_after_gap: FragmentFirstAfterGapBound,
    /// `stale-sn-chain`. Upstream: Drops a Frame or a Fragment whose sequence number does
    /// not follow its channel's last and leaves the message being rejoined on that channel
    /// as it was, so the fragment that follows it in order completes it.
    stale_sn_chain: StaleSnChainBound,
    /// `link-tie-order`. Upstream: Two nodes that dial each other at once keep one
    /// transport; zenoh orders the two zids as the 128-bit numbers they are, the wire
    /// carrying a zid's little-endian bytes. zenoh-pico keeps no such rule.
    link_tie_order: LinkTieOrderBound,
    /// `crossing-links`. Upstream: Two nodes that dial each other at once keep one
    /// transport between them: a node hands a link to a node it holds a transport to to
    /// that transport (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `self.init_existing_transport_unicast(`).
    crossing_links: CrossingLinksBound,
    /// `query-unanswerable-final`. Upstream: Drops a query from a peer whose key it cannot
    /// resolve (an id the peer never declared to it) before the query reaches any
    /// queryable, and sends nothing back, so the asker waits out its own timeout.
    query_unanswerable_final: QueryUnanswerableFinalBound,
    /// `zid-derivation`. Upstream: Draws every byte of a zid the configuration does not
    /// state from its random source.
    zid_derivation: ZidDerivationBound,
    /// `handshake-stray-message`. Upstream: Ends a unicast establishment, closing the link
    /// with INVALID, on any message but the one its current step reads next and on an
    /// OpenSyn whose cookie its acceptor refuses, and drops an Init or Open that reaches an
    /// established session while counting it as traffic for the lease.
    handshake_stray_message: HandshakeStrayMessageBound,
    /// `handshake-cookie`. Upstream: Puts what an acceptor negotiated into its InitAck
    /// cookie, sealed and bound to the handshake, keeps nothing of the accept until the
    /// OpenSyn, and admits an OpenSyn only when it echoes that cookie.
    handshake_cookie: HandshakeCookieBound,
    /// `key-wire-form`. Upstream: Names a key on the wire by the id of a key expression it
    /// declared to that peer first, or by the whole key; a peer reads an id only when it
    /// was declared to it, and refuses one it never was.
    key_wire_form: KeyWireFormBound,
    /// `declaration-sync-timeout`. Upstream: zenoh gives up on an Interest its peer has not
    /// answered once routing/interests/timeout passes, ends it as answered and goes on with
    /// the link (`zenoh/src/net/routing/dispatcher/interests.rs` @
    /// `_ = tokio::time::sleep(cleanup.interests_timeout) => { cleanup.run().await }`):
    /// `give-up-interest`.
    declaration_sync_timeout: DeclarationSyncTimeoutBound,
    /// `key-declaration-demand`. Upstream: zenoh-pico declares a key expression to every
    /// peer when the program declares it (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `z_result_t _z_declare_resource(_z_session_t *zn, const _z_string_t *key, uint16_t *out_id) {`):
    /// `every-link`. zenoh declares one to a face its node stands north of only where that
    /// face asked for key expressions matching it, and names the key whole there otherwise
    /// (`zenoh/src/net/routing/dispatcher/resource.rs` @
    /// `|| face.remote_key_interests.values().any(|res| {`): `south-on-interest`.
    key_declaration_demand: KeyDeclarationDemandBound,
    /// `held-publish-drop`. Upstream: zenoh gives each transport a transmission queue of
    /// its own, so a droppable message that one transport's full queue drops is still
    /// queued on the session's other transports: `held-faces`. zenoh-pico's peers of one
    /// unicast transport share one transmit lock, and a droppable message that finds it
    /// held is dropped for all of them (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`):
    /// `every-face`.
    held_publish_drop: HeldPublishDropBound,
    /// `write-filter-scope`. Upstream: Decides a publisher's or a querier's write filter
    /// once for the whole session, open when a peer behind any of its transports declared a
    /// match, and then sends the put or the query to every peer the session holds
    /// (`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`).
    write_filter_scope: WriteFilterScopeBound,
    /// `querier-matching-includes`. Upstream: zenoh-pico counts a peer's queryable toward a
    /// querier's matching status when the peer declared it in answer to the querier's
    /// Interest on its key, which a queryable whose key meets the querier's is, a complete
    /// one only where the querier asks for complete ones
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `(!ctx->is_complete ||`).
    querier_matching_includes: QuerierMatchingIncludesBound,
    /// `aggregate-filter-match`. Upstream: zenoh asks its peers for no aggregated answer: a
    /// publisher's and a querier's Interest are never aggregate (`zenoh/src/api/session.rs`
    /// @ `options: InterestOptions::KEYEXPRS + InterestOptions::SUBSCRIBERS,`), so a
    /// declaration counts for an entity wherever its key meets the entity's.
    aggregate_filter_match: AggregateFilterMatchBound,
    /// `multicast-declarations`. Upstream: zenoh-pico's default build sends a multicast
    /// group no Interest and no keyexpr declaration, and its write filter holds no write
    /// back for a group (`vendor/zenoh-pico/cmake/feature_config.cmake` @
    /// `set(Z_FEATURE_MULTICAST_DECLARATIONS 0`).
    multicast_declarations: MulticastDeclarationsBound,
    /// `local-subscriber`. Upstream: zenoh-pico's default build delivers a session's own
    /// put and delete to no subscriber of that session
    /// (`vendor/zenoh-pico/cmake/feature_config.cmake` @
    /// `set(Z_FEATURE_LOCAL_SUBSCRIBER 0`).
    local_subscriber: LocalSubscriberBound,
    /// `local-queryable`. Upstream: zenoh-pico's default build asks a session's own get of
    /// no queryable of that session (`vendor/zenoh-pico/cmake/feature_config.cmake` @
    /// `set(Z_FEATURE_LOCAL_QUERYABLE 0`).
    local_queryable: LocalQueryableBound,
    /// `advanced-source-retention`. Upstream: zenoh-pico's advanced subscriber keeps each
    /// source until the subscriber goes and runs no sweep of the sources that went away.
    advanced_source_retention: AdvancedSourceRetentionBound,
    /// `advanced-node-clock`. Upstream: zenoh-pico's advanced publisher stamps each sample
    /// with `z_timestamp_new`, the system clock, and holds no clock of the node's.
    advanced_node_clock: AdvancedNodeClockBound,
    /// `advanced-time-grammar`. Upstream: zenoh-pico's advanced cache reads a query's
    /// `_time` range by `now(...)` bounds alone, with the number C's `strtod` reads at a
    /// duration's head (`vendor/zenoh-pico/src/utils/time_range.c` @
    /// `bool _z_time_range_from_str(const char *str, size_t len, _z_time_range_t *range) {`).
    advanced_time_grammar: AdvancedTimeGrammarBound,
    /// `scout-group-socket`. Upstream: zenoh-pico's scout opens a link per interface, reads
    /// on those alone and fails with none (`vendor/zenoh-pico/src/session/scout.c` @
    /// `return _z_scout_links_size(&scout->_links) > 0 ? _Z_RES_OK : _Z_ERR_TRANSPORT_OPEN_FAILED;`).
    scout_group_socket: ScoutGroupSocketBound,
    /// `scout-wildcard-ask`. Upstream: zenoh-pico's scout opens a link per interface and
    /// fails with none (`vendor/zenoh-pico/src/session/scout.c` @
    /// `return _z_scout_links_size(&scout->_links) > 0 ? _Z_RES_OK : _Z_ERR_TRANSPORT_OPEN_FAILED;`).
    scout_wildcard_ask: ScoutWildcardAskBound,
    /// `scout-multicast-interfaces`. Upstream: zenoh-pico's scout opens a link on every
    /// interface its iterator walks, which takes an interface of the group's family that is
    /// up and asks nothing of its carrier or its multicast flag
    /// (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
    /// `((iter->_current->ifa_flags & IFF_UP) == 0U) ||`), a loopback among them.
    scout_multicast_interfaces: ScoutMulticastInterfacesBound,
    /// `scout-rx-verdicts`. Upstream: zenoh-pico's scout answers one error code for a
    /// datagram it does not take as a Hello and logs one line
    /// (`vendor/zenoh-pico/src/session/scout.c` @ `ret = _Z_ERR_MESSAGE_UNEXPECTED;`).
    scout_rx_verdicts: ScoutRxVerdictsBound,
    /// `scouting-ext-read-past`. Upstream: zenoh-pico's scouting decode refuses a Scout or
    /// a Hello whose extension chain carries a mandatory extension
    /// (`vendor/zenoh-pico/src/protocol/codec/message.c` @
    /// `ret |= _z_msg_ext_skip_non_mandatories(zbf, 0x06);`).
    scouting_ext_read_past: ScoutingExtReadPastBound,
    /// `tx-fragment-credit`. Upstream: zenoh-pico's chain of fragments draws on no budget.
    tx_fragment_credit: TxFragmentCreditBound,
    /// `tx-held-wait`. Upstream: zenoh-pico's dropping send tries its transmit lock and
    /// drops the message when another send holds it.
    tx_held_wait: TxHeldWaitBound,
    /// `dial-in-flight`. Upstream: zenoh-pico's open connects and waits in one call,
    /// walking the resolver's addresses there.
    dial_in_flight: DialInFlightBound,
    /// `dial-address-reader`. Upstream: zenoh-pico hands every endpoint's host to
    /// getaddrinfo, an address as well as a name, so an address is read by the C library's
    /// grammar.
    dial_address_reader: DialAddressReaderBound,
    /// `handshake-sieve`. Upstream: zenoh-pico reads each handshake message into one buffer
    /// of its unicast batch and refuses a stream length that buffer cannot take
    /// (`vendor/zenoh-pico/src/transport/common/rx.c` @
    /// `return _Z_ERR_TRANSPORT_NO_SPACE;`), so a longer message ends the handshake.
    handshake_sieve: HandshakeSieveBound,
    /// `interest-future`. Upstream: zenoh-pico's answer to an Interest on its multicast
    /// transport reads neither the FUTURE nor the AGGREGATE flag and keeps nothing of it
    /// (`vendor/zenoh-pico/src/session/interest.c` @
    /// `z_result_t _z_interest_process_interest(`).
    interest_future: InterestFutureBound,
    /// `interest-answer`. Upstream: zenoh-pico's unicast session answers no Interest a peer
    /// sends (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`)
    /// and tells a new peer its declarations once, ended by the DeclareFinal of interest 0.
    interest_answer: InterestAnswerBound,
    /// `repeated-current-interest`. Upstream: Answers each Interest a face sends as it
    /// handles it and keeps nothing of one that asks for the declarations held now alone,
    /// so each of two such Interests of one id that one frame carries is answered
    /// (`zenoh/src/net/routing/dispatcher/interests.rs` @
    /// `pub(crate) fn interest(&self, msg: &mut Interest, send_declare: &mut SendDeclare) {`).
    repeated_current_interest: RepeatedCurrentInterestBound,
    /// `lookup-after-loss`. Upstream: A client that found its node by scouting does not
    /// look for one again once it loses it: a lost session is dialled again only at the
    /// endpoints the config connects to (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `pub(super) fn closed_session(session: &RuntimeSession) {`), so a client that states
    /// none stays without a node.
    lookup_after_loss: LookupAfterLossBound,
    /// `reconnect`. Upstream: zenoh's sessions dial a lost session's endpoints again at
    /// once and then at the connect/retry periods, the first doubled up to the longest
    /// (`commons/zenoh-config/src/connection_retry.rs` @
    /// `self.delay = (self.delay as f64 * self.conf.period_increase_factor) as i64;`),
    /// whatever their mode. zenoh-pico's peer adds a connect locator once and dials a lost
    /// peer no more (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `peer->_state = _Z_PENDING_PEER_STATE_DONE;`), and its client reopens at once when
    /// its lease task reads the loss (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `f._fut_fn = _z_client_reopen_task_fn;`) and every second after while the reopen
    /// fails (`vendor/zenoh-pico/src/net/session.c` @
    /// `return _z_fut_fn_result_wake_up_after(1000);`).
    reconnect: ReconnectBound,
    /// `client-connect-holds-endpoint`. Upstream: zenoh's client connect walks its
    /// endpoints in order, each its own group, and an endpoint it retries is retried alone
    /// until the connect's timeout ends the open (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `async fn connect_peers_single_link(&self, peers: &[EndPoints]) -> ZResult<()> {`),
    /// while zenoh-pico's open dials each pending connect locator in every round of its
    /// retry (`vendor/zenoh-pico/src/net/session.c` @
    /// `for (size_t i = 0; i < connect_len; i++) {`).
    client_connect_holds_endpoint: ClientConnectHoldsEndpointBound,
    /// `peer-close-is-final`. Upstream: zenoh-pico's client reads its peer's Close as a
    /// failure of its read (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `// Peer will be dropped thanks to the error`), which reopens the session as every
    /// failure does (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `f._fut_fn = _z_client_reopen_task_fn;`), and zenoh's runtime dials a closed
    /// session's endpoints again whatever closed it
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `pub(super) fn closed_session(session: &RuntimeSession) {`).
    peer_close_is_final: PeerCloseIsFinalBound,
    /// `loss-close`. Upstream: zenoh-pico's client closes its transport with a Close
    /// carrying EXPIRED on every failure its lease task reads, the lease's expiry, a
    /// keepalive it could not send and a read that failed
    /// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`), and its peer lets an expired
    /// peer go with nothing sent (the same file @
    /// `_Z_INFO("Deleting peer because it has expired after %zums", ztu->_common._lease);`).
    /// zenoh closes a failed link with nothing on the wire
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `self.link.close(None).await`).
    loss_close: LossCloseBound,
    /// `listen-in-background`. Upstream: zenoh-pico's open retries a listen locator in the
    /// call and fails when it is left with nothing to open
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`).
    listen_in_background: ListenInBackgroundBound,
    /// `accept-pending-close`. Upstream: zenoh-pico's accept task takes no connection while
    /// it runs the handshake of the one it took
    /// (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
    /// `ret = _z_unicast_handshake_listen(&param, ztu->_common._link,`).
    accept_pending_close: AcceptPendingCloseBound,
    /// `concurrent-reads`. Upstream: zenoh-pico runs one read task a session and reads its
    /// transport's buffer under no lock (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `z_result_t _zp_unicast_read(`), so a program's read beside the task is the
    /// program's to order.
    concurrent_reads: ConcurrentReadsBound,
    /// `query-replies-with-final`. Upstream: zenoh-pico sends each reply as its queryable's
    /// callback makes it and the Final after the callbacks, each a send of its own.
    query_replies_with_final: QueryRepliesWithFinalBound,
    /// `reassembly-router`. Upstream: zenoh-pico rejoins a peer's fragmented messages in
    /// one buffer for each reliability, allocated at a message's first fragment, with no
    /// quota, no deadline and no wait for a buffer, and drops the peer whose buffer it
    /// cannot allocate (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `static z_result_t _z_unicast_handle_fragment_inner(`).
    reassembly_router: ReassemblyRouterBound,
    /// `multicast-send-hold`. Upstream: zenoh-pico's group send writes each datagram on its
    /// blocking socket and returns once the socket took it
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_send_n_msg_inner(`).
    multicast_send_hold: MulticastSendHoldBound,
    /// `group-tx-coalesce`. Upstream: zenoh-pico writes each message into a datagram of its
    /// own unless its program opened a batch window
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_flush_or_incr_batch(`): off. zenoh's group link
    /// is handed what its transmit queue holds by a task of its own, which takes the batch
    /// once nothing was written into it since its last look, so messages put in a row share
    /// a datagram (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `fn try_pull_deep(&mut self) -> Pull {`): on.
    group_tx_coalesce: GroupTxCoalesceBound,
    /// `connect-joins-group`. Upstream: zenoh-pico joins a group only from its listen
    /// locator: its connect opens a link of `_z_open_link`, which has no multicast link, so
    /// a group's locator is dialled as a unicast UDP endpoint whose handshake no member
    /// answers (`vendor/zenoh-pico/src/link/link.c` @
    /// `z_result_t _z_open_link(_z_link_t *zl, const _z_string_t *locator, const _z_config_t *session_cfg) {`).
    /// zenoh refuses a multicast endpoint in its connect list
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `bail!("Forbidden multicast endpoint in connect list!")`).
    connect_joins_group: ConnectJoinsGroupBound,
    /// `govern-multicast`. Upstream: Installs no access control, downsampling, low-pass or
    /// QoS overwrite on a multicast group, in either direction
    /// (`zenoh/src/net/routing/interceptor/access_control.rs` @
    /// `fn new_transport_multicast`), so a policy written for a node's unicast sessions
    /// leaves its groups alone.
    govern_multicast: GovernMulticastBound,
    /// `link-admission`. Upstream: Each link zenoh-pico's peer accepts or dials is a peer
    /// of its own (`vendor/zenoh-pico/src/transport/peer.c` @
    /// `z_result_t _z_transport_peer_unicast_add(`), so two of its peers that dial each
    /// other hold two links.
    link_admission: LinkAdmissionBound,
    /// `link-takeover`. Upstream: A link taken off a port from a node held already keeps
    /// the held one standing until its lease ends it: zenoh hands it to the transport it
    /// holds to the node (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `self.init_existing_transport_unicast(`), which refuses an inbound link past its one
    /// with MAX_LINKS (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`), and zenoh-pico's peer
    /// adds it as a peer of its own beside the held one
    /// (`vendor/zenoh-pico/src/transport/peer.c` @
    /// `z_result_t _z_transport_peer_unicast_add(`).
    link_takeover: LinkTakeoverBound,
    /// `handshake-regions`. Upstream: zenoh-pico's transport has no region extension: its
    /// Init and Open decoders skip an extension that is not mandatory
    /// (`vendor/zenoh-pico/src/protocol/codec/transport.c` @
    /// `z_result_t _z_init_decode_ext(`), so it reads no peer's region name or bound and
    /// announces no bound.
    handshake_regions: HandshakeRegionsBound,
    /// `ext-body-rules`. Upstream: zenoh-pico reads an extension entry of the reserved
    /// encoding as one with no body (`vendor/zenoh-pico/src/protocol/codec/ext.c` @
    /// `z_result_t _z_msg_ext_unknown_body_decode(_z_msg_ext_body_t *body, uint8_t enc, _z_zbuf_t *zbf) {`),
    /// has no reader of a timestamp stack, and leaves unread the bytes a body's fields do
    /// not read.
    ext_body_rules: ExtBodyRulesBound,
    /// `reply-ext-chain`. Upstream: Reads past an extension a Reply carries that is not
    /// mandatory, as every other zenoh body's reader does, and refuses the Reply only for a
    /// mandatory one.
    reply_ext_chain: ReplyExtChainBound,
    /// `outbound-key-canon`. Upstream: zenoh-pico sends the text its key holds
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_wireexpr_t wireexpr = _z_declared_keyexpr_alias_to_wire(keyexpr, zn);`) and
    /// checks canon form only where its view of a key is made.
    outbound_key_canon: OutboundKeyCanonBound,
    /// `tls-material-at-link`. Upstream: zenoh reads a TLS link's files as it makes the
    /// link: a listener's as it is added, failing the open where the listener must be added
    /// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
    /// `let tls_server_config = TlsServerConfig::new(&epconf)`), a dial's as it dials,
    /// failing that dial alone (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
    /// `let client_config = TlsClientConfig::new(&epconf)`).
    tls_material_at_link: TlsMaterialAtLinkBound,
    /// `tls-empty-roots-refused`. Upstream: zenoh's dial verifies a server against the
    /// public authorities and the certificates its roots hold, so roots that hold none
    /// leave it the public authorities alone (`io/zenoh-links/zenoh-link-tls/src/utils.rs`
    /// @ `roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),`).
    tls_empty_roots_refused: TlsEmptyRootsRefusedBound,
    /// `declare-qos-ext`. Upstream: Makes each Declare with the QoS of a declaration,
    /// control priority and blocking, which its codec writes as the QoS extension because
    /// it is not the default (`commons/zenoh-codec/src/network/declare.rs` @
    /// `if ext_qos != &declare::ext::QoSType::DEFAULT {`).
    declare_qos_ext: DeclareQosExtBound,
    /// `held-replies-at-deadline`. Upstream: Hands a get asked for the latest reply of each
    /// key the replies it held back when its deadline passes before its last final, then
    /// the timeout reply (`zenoh/src/api/session.rs` @
    /// `Timeout on query {}! Send error and close.`).
    held_replies_at_deadline: HeldRepliesAtDeadlineBound,
    /// `consolidation-tie`. Upstream: Orders the replies of one key by their timestamps,
    /// time and then the source of the stamp, an unstamped reply below every stamped one,
    /// and keeps a reply at least as recent as the one it holds, so of two replies that tie
    /// the later is kept (`zenoh/src/api/session.rs` @
    /// `>= reply.result.as_ref().unwrap().timestamp`).
    consolidation_tie: ConsolidationTieBound,
    /// `held-payload-pieces`. Upstream: Keeps no payload in several pieces of a store of
    /// its own: a payload a program is handed lies in the one slice it was decoded into
    /// (`vendor/zenoh-pico/src/protocol/codec.c` @ `_z_bytes_alias_arc_slice(bs, arcs);`).
    held_payload_pieces: HeldPayloadPiecesBound,
    /// `keyexpr-canonical-only`. Upstream: zenoh makes a key of text only where the text is
    /// in canon form, refusing any other where the key is made
    /// (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
    /// `fn try_from(value: &'a str) -> Result<Self, Self::Error> {`).
    keyexpr_canonical_only: KeyexprCanonicalOnlyBound,
    /// `router-declared-key`. Upstream: A router holds a declaration under the resource it
    /// builds of the key's chunks as they came, and passes it on under that resource's key
    /// (`zenoh/src/net/routing/dispatcher/resource.rs` @
    /// `let new = Arc::new(Resource::new(&from, chunk, None));`).
    router_declared_key: RouterDeclaredKeyBound,
    /// `redeclared-key-announce`. Upstream: Counts one more holder of a key expression the
    /// session declared already and sends no declaration of it again
    /// (`zenoh/src/api/session.rs` @ `Some((expr_id, res)) if force || res.declared => {`).
    redeclared_key_announce: RedeclaredKeyAnnounceBound,
    /// `reply-err-key`. Upstream: Writes the query's key into the Response that carries an
    /// Err (`zenoh/src/api/builders/reply.rs` @
    /// `suffix: std::borrow::Cow::Owned(self.query.key_expr().as_str().to_owned()),`).
    reply_err_key: ReplyErrKeyBound,
    /// `reply-err-qos`. Upstream: Sends an Err at the QoS of the query it answers
    /// (`zenoh/src/api/builders/reply.rs` @ `ext_qos: self.query.inner.qos.into(),`).
    reply_err_qos: ReplyErrQosBound,
    /// `request-target`. Upstream: Writes the target the asker of a get states into its
    /// Request (`zenoh/src/api/session.rs` @ `ext_target: target,`).
    request_target: RequestTargetBound,
    /// `consolidation-numbering`. Upstream: Numbers the consolidation field of a Query
    /// `Auto` 0 and the modes `None`, `Monotonic` and `Latest` 1 to 3
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @ `ConsolidationMode::Latest => 3,`).
    consolidation_numbering: ConsolidationNumberingBound,
    /// `liveliness-interest-qos`. Upstream: Writes the QoS of an interest into the Interest
    /// of a liveliness subscriber (`zenoh/src/api/session.rs` @
    /// `ext_qos: interest::ext::QoSType::INTEREST,`).
    liveliness_interest_qos: LivelinessInterestQosBound,
    /// `closed-entity-key`. Upstream: Takes the states of the subscribers and the
    /// queryables out of the session at its close, each one's key staying with its handle
    /// (`zenoh/src/api/session.rs` @
    /// `let _subscribers = std::mem::take(&mut state.subscribers);`), so an accessor of a
    /// handle reads the key it was declared on after the close as before.
    closed_entity_key: ClosedEntityKeyBound,
    /// `liveliness-interest-keyexprs`. Upstream: Asks the peer for its key expression
    /// declarations with its tokens in the Interest of a liveliness subscriber and of a
    /// liveliness get (`zenoh/src/api/session.rs` @
    /// `options: InterestOptions::KEYEXPRS + InterestOptions::TOKENS,`).
    liveliness_interest_keyexprs: LivelinessInterestKeyexprsBound,
    /// `declared-key-announce`. Upstream: Sends a key expression's declaration as the
    /// program declares it (`zenoh/src/api/session.rs` @
    /// `body: DeclareBody::DeclareKeyExpr(DeclareKeyExpr {`).
    declared_key_announce: DeclaredKeyAnnounceBound,
    /// `declared-key-retire`. Upstream: Sends a key expression's undeclaration when its
    /// last holder lets go of it (`zenoh/src/api/session.rs` @
    /// `body: DeclareBody::UndeclareKeyExpr(UndeclareKeyExpr { id: expr_id }),`).
    declared_key_retire: DeclaredKeyRetireBound,
    /// `retraction-naming`. Upstream: Retracts a liveliness token by its id alone
    /// (`zenoh/src/api/session.rs` @ `ext_wire_expr: WireExprType::null(),`), and a
    /// subscriber and a queryable by the id beside an empty key, which every peer reads as
    /// no key (`zenoh/src/api/session.rs` @ `wire_expr: WireExpr::empty(),`).
    retraction_naming: RetractionNamingBound,
    /// `entity-key-declaration`. Upstream: Declares a subscriber's and a queryable's key up
    /// to its first wild chunk and announces the entity on that declaration
    /// (`zenoh/src/api/builders/subscriber.rs` @
    /// `key_expr = self.session.declare_nonwild_prefix(key_expr)?;`), and announces a
    /// liveliness token and asks a liveliness subscriber's Interest on the key the program
    /// handed, declaring none (`zenoh/src/api/session.rs` @
    /// `wire_expr: key_expr.to_wire(self).to_owned(),`).
    entity_key_declaration: EntityKeyDeclarationBound,
    /// `close-tells-peers`. Upstream: zenoh-pico's close writes nothing on its transport
    /// and its peer reads the end of the link alone
    /// (`vendor/zenoh-pico/src/session/utils.c` @
    /// `z_result_t _z_session_close(_z_session_t *zn) {`).
    close_tells_peers: CloseTellsPeersBound,
    /// `initial-final-every-peer-link`. Upstream: zenoh-pico pushes nothing to its first
    /// transport and ends its push to every other peer link with the DeclareFinal of the
    /// initial interest (`vendor/zenoh-pico/src/session/interest.c` @
    /// `_Z_RETURN_IF_ERR(_z_interest_send_declare_final(zn, 0, peer));`).
    initial_final_every_peer_link: InitialFinalEveryPeerLinkBound,
    /// `congestion-control-check`. Upstream: zenoh-pico judges no congestion control a
    /// program states: a value its enum does not name is sent as DROP
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_qos_t qos = _z_n_qos_make(is_express, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK, priority);`).
    congestion_control_check: CongestionControlCheckBound,
    /// `initial-push-interest-id`. Upstream: A peer pushes what it declares to a
    /// north-bound peer with no interest id, the push being no answer to an interest on the
    /// wire (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `it's not because of initial interest that we push subscribers to north-bound peers.`),
    /// and ends that push with the DeclareFinal of the initial interest alone
    /// (`zenoh/src/net/routing/hat/peer/mod.rs` @
    /// `interest_id: Some(INITIAL_INTEREST_ID),`).
    initial_push_interest_id: InitialPushInterestIdBound,
    /// `initial-push-remote`. Upstream: A peer pushes what it declares to a new face and
    /// ends the push with the DeclareFinal of the initial interest only where it and the
    /// remote meet as two north-bound peers (`zenoh/src/net/routing/hat/peer/mod.rs` @
    /// `let do_initial_interest =`), so a router or a client it meets is told neither.
    initial_push_remote: InitialPushRemoteBound,
    /// `link-refusal`. Upstream: Closes a link past the count it holds with a Close that
    /// says why (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`).
    link_refusal: LinkRefusalBound,
    /// `establishment-failure`. Upstream: Closes the link of a unicast establishment that
    /// fails with a Close that says why, at either end
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `let _ = link_unicast.close(reason).await;`).
    establishment_failure: EstablishmentFailureBound,
    /// `link-activation`. Upstream: Opens the session's links in its open: the runtime's
    /// start binds its listeners and dials its connect endpoints before the open returns
    /// (`zenoh/src/api/session.rs` @ `runtime.start().await?;`).
    link_activation: LinkActivationBound,
    /// `lease-expiry`. Upstream: Ends a link whose peer has sent nothing for the lease
    /// since the last batch it read: a link's reader restarts a tracker on each batch, and
    /// the tracker, woken at its last restart plus the lease, finds no restart since and
    /// expires the link (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `bail!("{link}: expired after {} milliseconds", lease_tracker.timeout().as_millis());`).
    lease_expiry: LeaseExpiryBound,
    /// `endpoint-pair-rule`. Upstream: Takes the first value of a key an endpoint's config
    /// states twice and passes over every key its link does not read
    /// (`commons/zenoh-protocol/src/core/parameters.rs` @
    /// `iter(s).find(|(key, _)| *key == k).map(|(_, value)| value)`).
    endpoint_pair_rule: EndpointPairRuleBound,
    /// `known-peer-mismatch`. Upstream: Ends the whole group transport when a member's JOIN
    /// states another version, zid, role, resolution, lease or offer of conduits than the
    /// one that admitted it: the JOIN's read fails
    /// (`io/zenoh-transport/src/multicast/rx.rs` @ `bail!("{}", e);`), and the link's
    /// reader that sees the failure deletes its transport
    /// (`io/zenoh-transport/src/multicast/link.rs` @
    /// `zenoh_runtime::ZRuntime::Net.spawn(async move { c_transport.delete().await });`).
    known_peer_mismatch: KnownPeerMismatchBound,
    /// `group-join-rule`. Upstream: Reads a member's JOIN against the JOIN that admitted
    /// it, and another id, role, lease or offer of conduits than the admission's fails the
    /// read (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `TransportBody::Join(join) => self.handle_join_from_peer(join, peer)?,`); a node
    /// that offers no per-priority conduits ignores a JOIN that does
    /// (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if !self.manager.config.multicast.is_qos && join.ext_qos.is_some() {`); the group
    /// sends only its JOINs (`io/zenoh-transport/src/multicast/link.rs` @
    /// `_ = join(last_join, config.join_interval) => {`).
    group_join_rule: GroupJoinRuleBound,
    /// `peer-asks-peers-entities`. Upstream: A peer asks for subscribers and queryables
    /// only the faces whose remote holds it south
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `.filter(|f| f.remote_bound.is_south())`), never a peer beside it, whose peer hat
    /// answers that question only to a face south of it
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `debug_assert!(ctx.src_face.region.bound().is_south());`). zenoh and zenoh-c ask
    /// another peer `never`.
    peer_asks_peers_entities: PeerAsksPeersEntitiesBound,
    /// `peer-ends-asks-on-peers`. Upstream: A peer beside another holds no Interest of it
    /// to end: its north-bound peer hat asserts it is not north-bound as it ends one
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `debug_assert!(!self.region().bound().is_north());`), so a peer asks another nothing
    /// it would have to end. zenoh and zenoh-c end an Interest on another peer `never`.
    peer_ends_asks_on_peers: PeerEndsAsksOnPeersBound,
    /// `keep-alive-pace`. Upstream: zenoh's link writer restarts its keep-alive at each
    /// batch it writes and sends a KeepAlive when it runs out
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `keep_alive_tracker.reset();`), so the line is never silent for longer than an
    /// interval. zenoh-pico's keep-alive task wakes every interval and sends one only where
    /// nothing was sent since its last wake
    /// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `if (!ztu->_common._transmitted) {`).
    keep_alive_pace: KeepAlivePaceBound,
}

impl SessionPolicy {
    /// The build defaults: each policy's value as the build's environment states it
    /// (`WZ_POLICY_<NAME>`), else its declared default.
    pub const fn from_build() -> Self {
        Self {
            multicast_loopback: Bound::build_default(),
            tcp_keepalive: Bound::build_default(),
            udp_interface_bind: Bound::build_default(),
            tx_no_progress_deadline: Bound::build_default(),
            tx_expiry_keeps_session: Bound::build_default(),
            send_without_link: Bound::build_default(),
            declaration_sync_pacing: Bound::build_default(),
            declaration_sync_final_in_burst: Bound::build_default(),
            datagram_fragment_pacing: Bound::build_default(),
            multicast_link_requires_iface: Bound::build_default(),
            listen_port_zero: Bound::build_default(),
            reliable_gap_reconnect: Bound::build_default(),
            entity_link_restriction: Bound::build_default(),
            targeted_query: Bound::build_default(),
            targeted_publication: Bound::build_default(),
            publisher_admission_retry: Bound::build_default(),
            multi_route_atomic_tx: Bound::build_default(),
            entity_timestamp_opt_in: Bound::build_default(),
            reply_auto_timestamp: Bound::build_default(),
            subscriber_overload: Bound::build_default(),
            key_set: Bound::build_default(),
            sn_resolution: Bound::build_default(),
            join_sn_resolution: Bound::build_default(),
            open_initial_sn: Bound::build_default(),
            link_lease: Bound::build_default(),
            droppable: Bound::build_default(),
            supervision_after_expiry: Bound::build_default(),
            e2e_supervision_notify: Bound::build_default(),
            replay_reply_shape: Bound::build_default(),
            replay_serve_holds_sends: Bound::build_default(),
            replay_live_before_answer: Bound::build_default(),
            event_ring_full: Bound::build_default(),
            clock_quality_stamping: Bound::build_default(),
            routing_face_drive: Bound::build_default(),
            routing_table_sharing: Bound::build_default(),
            reassembly_pool_overflow: Bound::build_default(),
            fragment_first_after_gap: Bound::build_default(),
            stale_sn_chain: Bound::build_default(),
            link_tie_order: Bound::build_default(),
            crossing_links: Bound::build_default(),
            query_unanswerable_final: Bound::build_default(),
            zid_derivation: Bound::build_default(),
            handshake_stray_message: Bound::build_default(),
            handshake_cookie: Bound::build_default(),
            key_wire_form: Bound::build_default(),
            declaration_sync_timeout: Bound::build_default(),
            key_declaration_demand: Bound::build_default(),
            held_publish_drop: Bound::build_default(),
            write_filter_scope: Bound::build_default(),
            querier_matching_includes: Bound::build_default(),
            aggregate_filter_match: Bound::build_default(),
            multicast_declarations: Bound::build_default(),
            local_subscriber: Bound::build_default(),
            local_queryable: Bound::build_default(),
            advanced_source_retention: Bound::build_default(),
            advanced_node_clock: Bound::build_default(),
            advanced_time_grammar: Bound::build_default(),
            scout_group_socket: Bound::build_default(),
            scout_wildcard_ask: Bound::build_default(),
            scout_multicast_interfaces: Bound::build_default(),
            scout_rx_verdicts: Bound::build_default(),
            scouting_ext_read_past: Bound::build_default(),
            tx_fragment_credit: Bound::build_default(),
            tx_held_wait: Bound::build_default(),
            dial_in_flight: Bound::build_default(),
            dial_address_reader: Bound::build_default(),
            handshake_sieve: Bound::build_default(),
            interest_future: Bound::build_default(),
            interest_answer: Bound::build_default(),
            repeated_current_interest: Bound::build_default(),
            lookup_after_loss: Bound::build_default(),
            reconnect: Bound::build_default(),
            client_connect_holds_endpoint: Bound::build_default(),
            peer_close_is_final: Bound::build_default(),
            loss_close: Bound::build_default(),
            listen_in_background: Bound::build_default(),
            accept_pending_close: Bound::build_default(),
            concurrent_reads: Bound::build_default(),
            query_replies_with_final: Bound::build_default(),
            reassembly_router: Bound::build_default(),
            multicast_send_hold: Bound::build_default(),
            group_tx_coalesce: Bound::build_default(),
            connect_joins_group: Bound::build_default(),
            govern_multicast: Bound::build_default(),
            link_admission: Bound::build_default(),
            link_takeover: Bound::build_default(),
            handshake_regions: Bound::build_default(),
            ext_body_rules: Bound::build_default(),
            reply_ext_chain: Bound::build_default(),
            outbound_key_canon: Bound::build_default(),
            tls_material_at_link: Bound::build_default(),
            tls_empty_roots_refused: Bound::build_default(),
            declare_qos_ext: Bound::build_default(),
            held_replies_at_deadline: Bound::build_default(),
            consolidation_tie: Bound::build_default(),
            held_payload_pieces: Bound::build_default(),
            keyexpr_canonical_only: Bound::build_default(),
            router_declared_key: Bound::build_default(),
            redeclared_key_announce: Bound::build_default(),
            reply_err_key: Bound::build_default(),
            reply_err_qos: Bound::build_default(),
            request_target: Bound::build_default(),
            consolidation_numbering: Bound::build_default(),
            liveliness_interest_qos: Bound::build_default(),
            closed_entity_key: Bound::build_default(),
            liveliness_interest_keyexprs: Bound::build_default(),
            declared_key_announce: Bound::build_default(),
            declared_key_retire: Bound::build_default(),
            retraction_naming: Bound::build_default(),
            entity_key_declaration: Bound::build_default(),
            close_tells_peers: Bound::build_default(),
            initial_final_every_peer_link: Bound::build_default(),
            congestion_control_check: Bound::build_default(),
            initial_push_interest_id: Bound::build_default(),
            initial_push_remote: Bound::build_default(),
            link_refusal: Bound::build_default(),
            establishment_failure: Bound::build_default(),
            link_activation: Bound::build_default(),
            lease_expiry: Bound::build_default(),
            endpoint_pair_rule: Bound::build_default(),
            known_peer_mismatch: Bound::build_default(),
            group_join_rule: Bound::build_default(),
            peer_asks_peers_entities: Bound::build_default(),
            peer_ends_asks_on_peers: Bound::build_default(),
            keep_alive_pace: Bound::build_default(),
        }
    }

    /// The build defaults ([`Self::from_build`]): the snapshot a creator starts from. A machine
    /// does not call it; it reads the snapshot its creator handed it.
    pub const fn defaults() -> Self {
        Self::from_build()
    }

    /// The snapshot an ABI that stands in for `original` opens its sessions from: each policy
    /// at that original's own value where it has one the build's domain holds and the build's
    /// environment states none (the policy's `of_original`), else the build default.
    pub const fn of_original(original: Original) -> Self {
        Self {
            tcp_keepalive: Bound::inside(TcpKeepalive::of_original(original)),
            udp_interface_bind: Bound::inside(UdpInterfaceBind::of_original(original)),
            tx_expiry_keeps_session: Bound::inside(TxExpiryKeepsSession::of_original(original)),
            send_without_link: Bound::inside(SendWithoutLink::of_original(original)),
            multicast_link_requires_iface: Bound::inside(MulticastLinkRequiresIface::of_original(
                original,
            )),
            listen_port_zero: Bound::inside(ListenPortZero::of_original(original)),
            join_sn_resolution: Bound::inside(JoinSnResolution::of_original(original)),
            open_initial_sn: Bound::inside(OpenInitialSn::of_original(original)),
            link_lease: Bound::inside(LinkLease::of_original(original)),
            droppable: Bound::inside(Droppable::of_original(original)),
            fragment_first_after_gap: Bound::inside(FragmentFirstAfterGap::of_original(original)),
            stale_sn_chain: Bound::inside(StaleSnChain::of_original(original)),
            crossing_links: Bound::inside(CrossingLinks::of_original(original)),
            handshake_cookie: Bound::inside(HandshakeCookie::of_original(original)),
            key_declaration_demand: Bound::inside(KeyDeclarationDemand::of_original(original)),
            held_publish_drop: Bound::inside(HeldPublishDrop::of_original(original)),
            querier_matching_includes: Bound::inside(QuerierMatchingIncludes::of_original(
                original,
            )),
            aggregate_filter_match: Bound::inside(AggregateFilterMatch::of_original(original)),
            local_subscriber: Bound::inside(LocalSubscriber::of_original(original)),
            local_queryable: Bound::inside(LocalQueryable::of_original(original)),
            scout_wildcard_ask: Bound::inside(ScoutWildcardAsk::of_original(original)),
            scout_multicast_interfaces: Bound::inside(ScoutMulticastInterfaces::of_original(
                original,
            )),
            handshake_sieve: Bound::inside(HandshakeSieve::of_original(original)),
            interest_future: Bound::inside(InterestFuture::of_original(original)),
            interest_answer: Bound::inside(InterestAnswer::of_original(original)),
            lookup_after_loss: Bound::inside(LookupAfterLoss::of_original(original)),
            reconnect: Bound::inside(Reconnect::of_original(original)),
            client_connect_holds_endpoint: Bound::inside(ClientConnectHoldsEndpoint::of_original(
                original,
            )),
            loss_close: Bound::inside(LossClose::of_original(original)),
            listen_in_background: Bound::inside(ListenInBackground::of_original(original)),
            accept_pending_close: Bound::inside(AcceptPendingClose::of_original(original)),
            concurrent_reads: Bound::inside(ConcurrentReads::of_original(original)),
            group_tx_coalesce: Bound::inside(GroupTxCoalesce::of_original(original)),
            link_admission: Bound::inside(LinkAdmission::of_original(original)),
            reply_ext_chain: Bound::inside(ReplyExtChain::of_original(original)),
            tls_material_at_link: Bound::inside(TlsMaterialAtLink::of_original(original)),
            tls_empty_roots_refused: Bound::inside(TlsEmptyRootsRefused::of_original(original)),
            declare_qos_ext: Bound::inside(DeclareQosExt::of_original(original)),
            held_replies_at_deadline: Bound::inside(HeldRepliesAtDeadline::of_original(original)),
            consolidation_tie: Bound::inside(ConsolidationTie::of_original(original)),
            keyexpr_canonical_only: Bound::inside(KeyexprCanonicalOnly::of_original(original)),
            redeclared_key_announce: Bound::inside(RedeclaredKeyAnnounce::of_original(original)),
            reply_err_key: Bound::inside(ReplyErrKey::of_original(original)),
            reply_err_qos: Bound::inside(ReplyErrQos::of_original(original)),
            request_target: Bound::inside(RequestTarget::of_original(original)),
            consolidation_numbering: Bound::inside(ConsolidationNumbering::of_original(original)),
            liveliness_interest_qos: Bound::inside(LivelinessInterestQos::of_original(original)),
            closed_entity_key: Bound::inside(ClosedEntityKey::of_original(original)),
            retraction_naming: Bound::inside(RetractionNaming::of_original(original)),
            entity_key_declaration: Bound::inside(EntityKeyDeclaration::of_original(original)),
            initial_push_interest_id: Bound::inside(InitialPushInterestId::of_original(original)),
            initial_push_remote: Bound::inside(InitialPushRemote::of_original(original)),
            link_refusal: Bound::inside(LinkRefusal::of_original(original)),
            establishment_failure: Bound::inside(EstablishmentFailure::of_original(original)),
            lease_expiry: Bound::inside(LeaseExpiry::of_original(original)),
            endpoint_pair_rule: Bound::inside(EndpointPairRule::of_original(original)),
            known_peer_mismatch: Bound::inside(KnownPeerMismatch::of_original(original)),
            group_join_rule: Bound::inside(GroupJoinRule::of_original(original)),
            peer_asks_peers_entities: Bound::inside(PeerAsksPeersEntities::of_original(original)),
            peer_ends_asks_on_peers: Bound::inside(PeerEndsAsksOnPeers::of_original(original)),
            keep_alive_pace: Bound::inside(KeepAlivePace::of_original(original)),
            ..Self::from_build()
        }
    }

    /// Selects each policy an original's own build gives a value of its own (`ORIGINAL_DEFAULTS`),
    /// the policies [`Self::of_original`] opens at that value, at the value `pick` gives it: a
    /// test's road to the snapshot of an original other than `of_original`'s, over the same
    /// rows of the declaration. `Err` names the first policy whose value the build's domain
    /// does not hold.
    #[cfg(test)]
    pub(crate) fn select_original_values(
        &mut self,
        pick: &mut impl super::OriginalPick,
    ) -> Result<(), &'static str> {
        pick.select(self, Self::select_tcp_keepalive, TcpKeepalive::STATED)?;
        pick.select(
            self,
            Self::select_udp_interface_bind,
            UdpInterfaceBind::STATED,
        )?;
        pick.select(
            self,
            Self::select_tx_expiry_keeps_session,
            TxExpiryKeepsSession::STATED,
        )?;
        pick.select(
            self,
            Self::select_send_without_link,
            SendWithoutLink::STATED,
        )?;
        pick.select(
            self,
            Self::select_multicast_link_requires_iface,
            MulticastLinkRequiresIface::STATED,
        )?;
        pick.select(self, Self::select_listen_port_zero, ListenPortZero::STATED)?;
        pick.select(
            self,
            Self::select_join_sn_resolution,
            JoinSnResolution::STATED,
        )?;
        pick.select(self, Self::select_open_initial_sn, OpenInitialSn::STATED)?;
        pick.select(self, Self::select_link_lease, LinkLease::STATED)?;
        pick.select(self, Self::select_droppable, Droppable::STATED)?;
        pick.select(
            self,
            Self::select_fragment_first_after_gap,
            FragmentFirstAfterGap::STATED,
        )?;
        pick.select(self, Self::select_stale_sn_chain, StaleSnChain::STATED)?;
        pick.select(self, Self::select_crossing_links, CrossingLinks::STATED)?;
        pick.select(self, Self::select_handshake_cookie, HandshakeCookie::STATED)?;
        pick.select(
            self,
            Self::select_key_declaration_demand,
            KeyDeclarationDemand::STATED,
        )?;
        pick.select(
            self,
            Self::select_held_publish_drop,
            HeldPublishDrop::STATED,
        )?;
        pick.select(
            self,
            Self::select_querier_matching_includes,
            QuerierMatchingIncludes::STATED,
        )?;
        pick.select(
            self,
            Self::select_aggregate_filter_match,
            AggregateFilterMatch::STATED,
        )?;
        pick.select(self, Self::select_local_subscriber, LocalSubscriber::STATED)?;
        pick.select(self, Self::select_local_queryable, LocalQueryable::STATED)?;
        pick.select(
            self,
            Self::select_scout_wildcard_ask,
            ScoutWildcardAsk::STATED,
        )?;
        pick.select(
            self,
            Self::select_scout_multicast_interfaces,
            ScoutMulticastInterfaces::STATED,
        )?;
        pick.select(self, Self::select_handshake_sieve, HandshakeSieve::STATED)?;
        pick.select(self, Self::select_interest_future, InterestFuture::STATED)?;
        pick.select(self, Self::select_interest_answer, InterestAnswer::STATED)?;
        pick.select(
            self,
            Self::select_lookup_after_loss,
            LookupAfterLoss::STATED,
        )?;
        pick.select(self, Self::select_reconnect, Reconnect::STATED)?;
        pick.select(
            self,
            Self::select_client_connect_holds_endpoint,
            ClientConnectHoldsEndpoint::STATED,
        )?;
        pick.select(self, Self::select_loss_close, LossClose::STATED)?;
        pick.select(
            self,
            Self::select_listen_in_background,
            ListenInBackground::STATED,
        )?;
        pick.select(
            self,
            Self::select_accept_pending_close,
            AcceptPendingClose::STATED,
        )?;
        pick.select(self, Self::select_concurrent_reads, ConcurrentReads::STATED)?;
        pick.select(
            self,
            Self::select_group_tx_coalesce,
            GroupTxCoalesce::STATED,
        )?;
        pick.select(self, Self::select_link_admission, LinkAdmission::STATED)?;
        pick.select(self, Self::select_reply_ext_chain, ReplyExtChain::STATED)?;
        pick.select(
            self,
            Self::select_tls_material_at_link,
            TlsMaterialAtLink::STATED,
        )?;
        pick.select(
            self,
            Self::select_tls_empty_roots_refused,
            TlsEmptyRootsRefused::STATED,
        )?;
        pick.select(self, Self::select_declare_qos_ext, DeclareQosExt::STATED)?;
        pick.select(
            self,
            Self::select_held_replies_at_deadline,
            HeldRepliesAtDeadline::STATED,
        )?;
        pick.select(
            self,
            Self::select_consolidation_tie,
            ConsolidationTie::STATED,
        )?;
        pick.select(
            self,
            Self::select_keyexpr_canonical_only,
            KeyexprCanonicalOnly::STATED,
        )?;
        pick.select(
            self,
            Self::select_redeclared_key_announce,
            RedeclaredKeyAnnounce::STATED,
        )?;
        pick.select(self, Self::select_reply_err_key, ReplyErrKey::STATED)?;
        pick.select(self, Self::select_reply_err_qos, ReplyErrQos::STATED)?;
        pick.select(self, Self::select_request_target, RequestTarget::STATED)?;
        pick.select(
            self,
            Self::select_consolidation_numbering,
            ConsolidationNumbering::STATED,
        )?;
        pick.select(
            self,
            Self::select_liveliness_interest_qos,
            LivelinessInterestQos::STATED,
        )?;
        pick.select(
            self,
            Self::select_closed_entity_key,
            ClosedEntityKey::STATED,
        )?;
        pick.select(
            self,
            Self::select_retraction_naming,
            RetractionNaming::STATED,
        )?;
        pick.select(
            self,
            Self::select_entity_key_declaration,
            EntityKeyDeclaration::STATED,
        )?;
        pick.select(
            self,
            Self::select_initial_push_interest_id,
            InitialPushInterestId::STATED,
        )?;
        pick.select(
            self,
            Self::select_initial_push_remote,
            InitialPushRemote::STATED,
        )?;
        pick.select(self, Self::select_link_refusal, LinkRefusal::STATED)?;
        pick.select(
            self,
            Self::select_establishment_failure,
            EstablishmentFailure::STATED,
        )?;
        pick.select(self, Self::select_lease_expiry, LeaseExpiry::STATED)?;
        pick.select(
            self,
            Self::select_endpoint_pair_rule,
            EndpointPairRule::STATED,
        )?;
        pick.select(
            self,
            Self::select_known_peer_mismatch,
            KnownPeerMismatch::STATED,
        )?;
        pick.select(self, Self::select_group_join_rule, GroupJoinRule::STATED)?;
        pick.select(
            self,
            Self::select_peer_asks_peers_entities,
            PeerAsksPeersEntities::STATED,
        )?;
        pick.select(
            self,
            Self::select_peer_ends_asks_on_peers,
            PeerEndsAsksOnPeers::STATED,
        )?;
        pick.select(self, Self::select_keep_alive_pace, KeepAlivePace::STATED)?;
        Ok(())
    }

    /// `multicast-loopback` as this snapshot holds it.
    pub const fn multicast_loopback(&self) -> MulticastLoopback {
        self.multicast_loopback.get()
    }

    /// Selects `multicast-loopback`, when the build's domain holds `value`.
    pub fn select_multicast_loopback(
        &mut self,
        value: MulticastLoopback,
    ) -> Result<(), OutsideDomain<MulticastLoopback>> {
        self.multicast_loopback = Bound::select(value)?;
        Ok(())
    }

    /// `tcp-keepalive` as this snapshot holds it.
    pub const fn tcp_keepalive(&self) -> TcpKeepalive {
        self.tcp_keepalive.get()
    }

    /// Selects `tcp-keepalive`, when the build's domain holds `value`.
    pub fn select_tcp_keepalive(
        &mut self,
        value: TcpKeepalive,
    ) -> Result<(), OutsideDomain<TcpKeepalive>> {
        self.tcp_keepalive = Bound::select(value)?;
        Ok(())
    }

    /// `udp-interface-bind` as this snapshot holds it.
    pub const fn udp_interface_bind(&self) -> UdpInterfaceBind {
        self.udp_interface_bind.get()
    }

    /// Selects `udp-interface-bind`, when the build's domain holds `value`.
    pub fn select_udp_interface_bind(
        &mut self,
        value: UdpInterfaceBind,
    ) -> Result<(), OutsideDomain<UdpInterfaceBind>> {
        self.udp_interface_bind = Bound::select(value)?;
        Ok(())
    }

    /// `tx-no-progress-deadline` as this snapshot holds it: `true` for `on`.
    pub const fn tx_no_progress_deadline(&self) -> bool {
        self.tx_no_progress_deadline.get().is_on()
    }

    /// Selects `tx-no-progress-deadline`, when the build's domain holds `value`.
    pub fn select_tx_no_progress_deadline(
        &mut self,
        value: TxNoProgressDeadline,
    ) -> Result<(), OutsideDomain<TxNoProgressDeadline>> {
        self.tx_no_progress_deadline = Bound::select(value)?;
        Ok(())
    }

    /// `tx-expiry-keeps-session` as this snapshot holds it: `true` for `on`.
    pub const fn tx_expiry_keeps_session(&self) -> bool {
        self.tx_expiry_keeps_session.get().is_on()
    }

    /// Selects `tx-expiry-keeps-session`, when the build's domain holds `value`.
    pub fn select_tx_expiry_keeps_session(
        &mut self,
        value: TxExpiryKeepsSession,
    ) -> Result<(), OutsideDomain<TxExpiryKeepsSession>> {
        self.tx_expiry_keeps_session = Bound::select(value)?;
        Ok(())
    }

    /// `send-without-link` as this snapshot holds it.
    pub const fn send_without_link(&self) -> SendWithoutLink {
        self.send_without_link.get()
    }

    /// Selects `send-without-link`, when the build's domain holds `value`.
    pub fn select_send_without_link(
        &mut self,
        value: SendWithoutLink,
    ) -> Result<(), OutsideDomain<SendWithoutLink>> {
        self.send_without_link = Bound::select(value)?;
        Ok(())
    }

    /// `declaration-sync-pacing` as this snapshot holds it: `true` for `on`.
    pub const fn declaration_sync_pacing(&self) -> bool {
        self.declaration_sync_pacing.get().is_on()
    }

    /// Selects `declaration-sync-pacing`, when the build's domain holds `value`.
    pub fn select_declaration_sync_pacing(
        &mut self,
        value: DeclarationSyncPacing,
    ) -> Result<(), OutsideDomain<DeclarationSyncPacing>> {
        self.declaration_sync_pacing = Bound::select(value)?;
        Ok(())
    }

    /// `declaration-sync-final-in-burst` as this snapshot holds it: `true` for `on`.
    pub const fn declaration_sync_final_in_burst(&self) -> bool {
        self.declaration_sync_final_in_burst.get().is_on()
    }

    /// Selects `declaration-sync-final-in-burst`, when the build's domain holds `value`.
    pub fn select_declaration_sync_final_in_burst(
        &mut self,
        value: DeclarationSyncFinalInBurst,
    ) -> Result<(), OutsideDomain<DeclarationSyncFinalInBurst>> {
        self.declaration_sync_final_in_burst = Bound::select(value)?;
        Ok(())
    }

    /// `datagram-fragment-pacing` as this snapshot holds it: `true` for `on`.
    pub const fn datagram_fragment_pacing(&self) -> bool {
        self.datagram_fragment_pacing.get().is_on()
    }

    /// Selects `datagram-fragment-pacing`, when the build's domain holds `value`.
    pub fn select_datagram_fragment_pacing(
        &mut self,
        value: DatagramFragmentPacing,
    ) -> Result<(), OutsideDomain<DatagramFragmentPacing>> {
        self.datagram_fragment_pacing = Bound::select(value)?;
        Ok(())
    }

    /// `multicast-link-requires-iface` as this snapshot holds it: `true` for `on`.
    pub const fn multicast_link_requires_iface(&self) -> bool {
        self.multicast_link_requires_iface.get().is_on()
    }

    /// Selects `multicast-link-requires-iface`, when the build's domain holds `value`.
    pub fn select_multicast_link_requires_iface(
        &mut self,
        value: MulticastLinkRequiresIface,
    ) -> Result<(), OutsideDomain<MulticastLinkRequiresIface>> {
        self.multicast_link_requires_iface = Bound::select(value)?;
        Ok(())
    }

    /// `listen-port-zero` as this snapshot holds it: `true` for `on`.
    pub const fn listen_port_zero(&self) -> bool {
        self.listen_port_zero.get().is_on()
    }

    /// Selects `listen-port-zero`, when the build's domain holds `value`.
    pub fn select_listen_port_zero(
        &mut self,
        value: ListenPortZero,
    ) -> Result<(), OutsideDomain<ListenPortZero>> {
        self.listen_port_zero = Bound::select(value)?;
        Ok(())
    }

    /// `reliable-gap-reconnect` as this snapshot holds it.
    pub const fn reliable_gap_reconnect(&self) -> ReliableGapReconnect {
        self.reliable_gap_reconnect.get()
    }

    /// Selects `reliable-gap-reconnect`, when the build's domain holds `value`.
    pub fn select_reliable_gap_reconnect(
        &mut self,
        value: ReliableGapReconnect,
    ) -> Result<(), OutsideDomain<ReliableGapReconnect>> {
        self.reliable_gap_reconnect = Bound::select(value)?;
        Ok(())
    }

    /// `entity-link-restriction` as this snapshot holds it: `true` for `on`.
    pub const fn entity_link_restriction(&self) -> bool {
        self.entity_link_restriction.get().is_on()
    }

    /// Selects `entity-link-restriction`, when the build's domain holds `value`.
    pub fn select_entity_link_restriction(
        &mut self,
        value: EntityLinkRestriction,
    ) -> Result<(), OutsideDomain<EntityLinkRestriction>> {
        self.entity_link_restriction = Bound::select(value)?;
        Ok(())
    }

    /// `targeted-query` as this snapshot holds it: `true` for `on`.
    pub const fn targeted_query(&self) -> bool {
        self.targeted_query.get().is_on()
    }

    /// Selects `targeted-query`, when the build's domain holds `value`.
    pub fn select_targeted_query(
        &mut self,
        value: TargetedQuery,
    ) -> Result<(), OutsideDomain<TargetedQuery>> {
        self.targeted_query = Bound::select(value)?;
        Ok(())
    }

    /// `targeted-publication` as this snapshot holds it: `true` for `on`.
    pub const fn targeted_publication(&self) -> bool {
        self.targeted_publication.get().is_on()
    }

    /// Selects `targeted-publication`, when the build's domain holds `value`.
    pub fn select_targeted_publication(
        &mut self,
        value: TargetedPublication,
    ) -> Result<(), OutsideDomain<TargetedPublication>> {
        self.targeted_publication = Bound::select(value)?;
        Ok(())
    }

    /// `publisher-admission-retry` as this snapshot holds it: `true` for `on`.
    pub const fn publisher_admission_retry(&self) -> bool {
        self.publisher_admission_retry.get().is_on()
    }

    /// Selects `publisher-admission-retry`, when the build's domain holds `value`.
    pub fn select_publisher_admission_retry(
        &mut self,
        value: PublisherAdmissionRetry,
    ) -> Result<(), OutsideDomain<PublisherAdmissionRetry>> {
        self.publisher_admission_retry = Bound::select(value)?;
        Ok(())
    }

    /// `multi-route-atomic-tx` as this snapshot holds it: `true` for `on`.
    pub const fn multi_route_atomic_tx(&self) -> bool {
        self.multi_route_atomic_tx.get().is_on()
    }

    /// Selects `multi-route-atomic-tx`, when the build's domain holds `value`.
    pub fn select_multi_route_atomic_tx(
        &mut self,
        value: MultiRouteAtomicTx,
    ) -> Result<(), OutsideDomain<MultiRouteAtomicTx>> {
        self.multi_route_atomic_tx = Bound::select(value)?;
        Ok(())
    }

    /// `entity-timestamp-opt-in` as this snapshot holds it: `true` for `on`.
    pub const fn entity_timestamp_opt_in(&self) -> bool {
        self.entity_timestamp_opt_in.get().is_on()
    }

    /// Selects `entity-timestamp-opt-in`, when the build's domain holds `value`.
    pub fn select_entity_timestamp_opt_in(
        &mut self,
        value: EntityTimestampOptIn,
    ) -> Result<(), OutsideDomain<EntityTimestampOptIn>> {
        self.entity_timestamp_opt_in = Bound::select(value)?;
        Ok(())
    }

    /// `reply-auto-timestamp` as this snapshot holds it: `true` for `on`.
    pub const fn reply_auto_timestamp(&self) -> bool {
        self.reply_auto_timestamp.get().is_on()
    }

    /// Selects `reply-auto-timestamp`, when the build's domain holds `value`.
    pub fn select_reply_auto_timestamp(
        &mut self,
        value: ReplyAutoTimestamp,
    ) -> Result<(), OutsideDomain<ReplyAutoTimestamp>> {
        self.reply_auto_timestamp = Bound::select(value)?;
        Ok(())
    }

    /// `subscriber-overload` as this snapshot holds it.
    pub const fn subscriber_overload(&self) -> SubscriberOverload {
        self.subscriber_overload.get()
    }

    /// Selects `subscriber-overload`, when the build's domain holds `value`.
    pub fn select_subscriber_overload(
        &mut self,
        value: SubscriberOverload,
    ) -> Result<(), OutsideDomain<SubscriberOverload>> {
        self.subscriber_overload = Bound::select(value)?;
        Ok(())
    }

    /// `key-set` as this snapshot holds it.
    pub const fn key_set(&self) -> KeySet {
        self.key_set.get()
    }

    /// Selects `key-set`, when the build's domain holds `value`.
    pub fn select_key_set(&mut self, value: KeySet) -> Result<(), OutsideDomain<KeySet>> {
        self.key_set = Bound::select(value)?;
        Ok(())
    }

    /// `sn-resolution` as this snapshot holds it.
    pub const fn sn_resolution(&self) -> SnResolution {
        self.sn_resolution.get()
    }

    /// Selects `sn-resolution`, when the build's domain holds `value`.
    pub fn select_sn_resolution(
        &mut self,
        value: SnResolution,
    ) -> Result<(), OutsideDomain<SnResolution>> {
        self.sn_resolution = Bound::select(value)?;
        Ok(())
    }

    /// `join-sn-resolution` as this snapshot holds it.
    pub const fn join_sn_resolution(&self) -> JoinSnResolution {
        self.join_sn_resolution.get()
    }

    /// Selects `join-sn-resolution`, when the build's domain holds `value`.
    pub fn select_join_sn_resolution(
        &mut self,
        value: JoinSnResolution,
    ) -> Result<(), OutsideDomain<JoinSnResolution>> {
        self.join_sn_resolution = Bound::select(value)?;
        Ok(())
    }

    /// `open-initial-sn` as this snapshot holds it.
    pub const fn open_initial_sn(&self) -> OpenInitialSn {
        self.open_initial_sn.get()
    }

    /// Selects `open-initial-sn`, when the build's domain holds `value`.
    pub fn select_open_initial_sn(
        &mut self,
        value: OpenInitialSn,
    ) -> Result<(), OutsideDomain<OpenInitialSn>> {
        self.open_initial_sn = Bound::select(value)?;
        Ok(())
    }

    /// `link-lease` as this snapshot holds it.
    pub const fn link_lease(&self) -> LinkLease {
        self.link_lease.get()
    }

    /// Selects `link-lease`, when the build's domain holds `value`.
    pub fn select_link_lease(&mut self, value: LinkLease) -> Result<(), OutsideDomain<LinkLease>> {
        self.link_lease = Bound::select(value)?;
        Ok(())
    }

    /// `droppable` as this snapshot holds it.
    pub const fn droppable(&self) -> Droppable {
        self.droppable.get()
    }

    /// Selects `droppable`, when the build's domain holds `value`.
    pub fn select_droppable(&mut self, value: Droppable) -> Result<(), OutsideDomain<Droppable>> {
        self.droppable = Bound::select(value)?;
        Ok(())
    }

    /// `supervision-after-expiry` as this snapshot holds it.
    pub const fn supervision_after_expiry(&self) -> SupervisionAfterExpiry {
        self.supervision_after_expiry.get()
    }

    /// Selects `supervision-after-expiry`, when the build's domain holds `value`.
    pub fn select_supervision_after_expiry(
        &mut self,
        value: SupervisionAfterExpiry,
    ) -> Result<(), OutsideDomain<SupervisionAfterExpiry>> {
        self.supervision_after_expiry = Bound::select(value)?;
        Ok(())
    }

    /// `e2e-supervision-notify` as this snapshot holds it.
    pub const fn e2e_supervision_notify(&self) -> E2eSupervisionNotify {
        self.e2e_supervision_notify.get()
    }

    /// Selects `e2e-supervision-notify`, when the build's domain holds `value`.
    pub fn select_e2e_supervision_notify(
        &mut self,
        value: E2eSupervisionNotify,
    ) -> Result<(), OutsideDomain<E2eSupervisionNotify>> {
        self.e2e_supervision_notify = Bound::select(value)?;
        Ok(())
    }

    /// `replay-reply-shape` as this snapshot holds it.
    pub const fn replay_reply_shape(&self) -> ReplayReplyShape {
        self.replay_reply_shape.get()
    }

    /// Selects `replay-reply-shape`, when the build's domain holds `value`.
    pub fn select_replay_reply_shape(
        &mut self,
        value: ReplayReplyShape,
    ) -> Result<(), OutsideDomain<ReplayReplyShape>> {
        self.replay_reply_shape = Bound::select(value)?;
        Ok(())
    }

    /// `replay-serve-holds-sends` as this snapshot holds it: `true` for `on`.
    pub const fn replay_serve_holds_sends(&self) -> bool {
        self.replay_serve_holds_sends.get().is_on()
    }

    /// Selects `replay-serve-holds-sends`, when the build's domain holds `value`.
    pub fn select_replay_serve_holds_sends(
        &mut self,
        value: ReplayServeHoldsSends,
    ) -> Result<(), OutsideDomain<ReplayServeHoldsSends>> {
        self.replay_serve_holds_sends = Bound::select(value)?;
        Ok(())
    }

    /// `replay-live-before-answer` as this snapshot holds it.
    pub const fn replay_live_before_answer(&self) -> ReplayLiveBeforeAnswer {
        self.replay_live_before_answer.get()
    }

    /// Selects `replay-live-before-answer`, when the build's domain holds `value`.
    pub fn select_replay_live_before_answer(
        &mut self,
        value: ReplayLiveBeforeAnswer,
    ) -> Result<(), OutsideDomain<ReplayLiveBeforeAnswer>> {
        self.replay_live_before_answer = Bound::select(value)?;
        Ok(())
    }

    /// `event-ring-full` as this snapshot holds it.
    pub const fn event_ring_full(&self) -> EventRingFull {
        self.event_ring_full.get()
    }

    /// Selects `event-ring-full`, when the build's domain holds `value`.
    pub fn select_event_ring_full(
        &mut self,
        value: EventRingFull,
    ) -> Result<(), OutsideDomain<EventRingFull>> {
        self.event_ring_full = Bound::select(value)?;
        Ok(())
    }

    /// `clock-quality-stamping` as this snapshot holds it.
    pub const fn clock_quality_stamping(&self) -> ClockQualityStamping {
        self.clock_quality_stamping.get()
    }

    /// Selects `clock-quality-stamping`, when the build's domain holds `value`.
    pub fn select_clock_quality_stamping(
        &mut self,
        value: ClockQualityStamping,
    ) -> Result<(), OutsideDomain<ClockQualityStamping>> {
        self.clock_quality_stamping = Bound::select(value)?;
        Ok(())
    }

    /// `routing-face-drive` as this snapshot holds it.
    pub const fn routing_face_drive(&self) -> RoutingFaceDrive {
        self.routing_face_drive.get()
    }

    /// Selects `routing-face-drive`, when the build's domain holds `value`.
    pub fn select_routing_face_drive(
        &mut self,
        value: RoutingFaceDrive,
    ) -> Result<(), OutsideDomain<RoutingFaceDrive>> {
        self.routing_face_drive = Bound::select(value)?;
        Ok(())
    }

    /// `routing-table-sharing` as this snapshot holds it.
    pub const fn routing_table_sharing(&self) -> RoutingTableSharing {
        self.routing_table_sharing.get()
    }

    /// Selects `routing-table-sharing`, when the build's domain holds `value`.
    pub fn select_routing_table_sharing(
        &mut self,
        value: RoutingTableSharing,
    ) -> Result<(), OutsideDomain<RoutingTableSharing>> {
        self.routing_table_sharing = Bound::select(value)?;
        Ok(())
    }

    /// `reassembly-pool-overflow` as this snapshot holds it.
    pub const fn reassembly_pool_overflow(&self) -> ReassemblyPoolOverflow {
        self.reassembly_pool_overflow.get()
    }

    /// Selects `reassembly-pool-overflow`, when the build's domain holds `value`.
    pub fn select_reassembly_pool_overflow(
        &mut self,
        value: ReassemblyPoolOverflow,
    ) -> Result<(), OutsideDomain<ReassemblyPoolOverflow>> {
        self.reassembly_pool_overflow = Bound::select(value)?;
        Ok(())
    }

    /// `fragment-first-after-gap` as this snapshot holds it.
    pub const fn fragment_first_after_gap(&self) -> FragmentFirstAfterGap {
        self.fragment_first_after_gap.get()
    }

    /// Selects `fragment-first-after-gap`, when the build's domain holds `value`.
    pub fn select_fragment_first_after_gap(
        &mut self,
        value: FragmentFirstAfterGap,
    ) -> Result<(), OutsideDomain<FragmentFirstAfterGap>> {
        self.fragment_first_after_gap = Bound::select(value)?;
        Ok(())
    }

    /// `stale-sn-chain` as this snapshot holds it.
    pub const fn stale_sn_chain(&self) -> StaleSnChain {
        self.stale_sn_chain.get()
    }

    /// Selects `stale-sn-chain`, when the build's domain holds `value`.
    pub fn select_stale_sn_chain(
        &mut self,
        value: StaleSnChain,
    ) -> Result<(), OutsideDomain<StaleSnChain>> {
        self.stale_sn_chain = Bound::select(value)?;
        Ok(())
    }

    /// `link-tie-order` as this snapshot holds it.
    pub const fn link_tie_order(&self) -> LinkTieOrder {
        self.link_tie_order.get()
    }

    /// Selects `link-tie-order`, when the build's domain holds `value`.
    pub fn select_link_tie_order(
        &mut self,
        value: LinkTieOrder,
    ) -> Result<(), OutsideDomain<LinkTieOrder>> {
        self.link_tie_order = Bound::select(value)?;
        Ok(())
    }

    /// `crossing-links` as this snapshot holds it.
    pub const fn crossing_links(&self) -> CrossingLinks {
        self.crossing_links.get()
    }

    /// Selects `crossing-links`, when the build's domain holds `value`.
    pub fn select_crossing_links(
        &mut self,
        value: CrossingLinks,
    ) -> Result<(), OutsideDomain<CrossingLinks>> {
        self.crossing_links = Bound::select(value)?;
        Ok(())
    }

    /// `query-unanswerable-final` as this snapshot holds it.
    pub const fn query_unanswerable_final(&self) -> QueryUnanswerableFinal {
        self.query_unanswerable_final.get()
    }

    /// Selects `query-unanswerable-final`, when the build's domain holds `value`.
    pub fn select_query_unanswerable_final(
        &mut self,
        value: QueryUnanswerableFinal,
    ) -> Result<(), OutsideDomain<QueryUnanswerableFinal>> {
        self.query_unanswerable_final = Bound::select(value)?;
        Ok(())
    }

    /// `zid-derivation` as this snapshot holds it.
    pub const fn zid_derivation(&self) -> ZidDerivation {
        self.zid_derivation.get()
    }

    /// Selects `zid-derivation`, when the build's domain holds `value`.
    pub fn select_zid_derivation(
        &mut self,
        value: ZidDerivation,
    ) -> Result<(), OutsideDomain<ZidDerivation>> {
        self.zid_derivation = Bound::select(value)?;
        Ok(())
    }

    /// `handshake-stray-message` as this snapshot holds it.
    pub const fn handshake_stray_message(&self) -> HandshakeStrayMessage {
        self.handshake_stray_message.get()
    }

    /// Selects `handshake-stray-message`, when the build's domain holds `value`.
    pub fn select_handshake_stray_message(
        &mut self,
        value: HandshakeStrayMessage,
    ) -> Result<(), OutsideDomain<HandshakeStrayMessage>> {
        self.handshake_stray_message = Bound::select(value)?;
        Ok(())
    }

    /// `handshake-cookie` as this snapshot holds it.
    pub const fn handshake_cookie(&self) -> HandshakeCookie {
        self.handshake_cookie.get()
    }

    /// Selects `handshake-cookie`, when the build's domain holds `value`.
    pub fn select_handshake_cookie(
        &mut self,
        value: HandshakeCookie,
    ) -> Result<(), OutsideDomain<HandshakeCookie>> {
        self.handshake_cookie = Bound::select(value)?;
        Ok(())
    }

    /// `key-wire-form` as this snapshot holds it.
    pub const fn key_wire_form(&self) -> KeyWireForm {
        self.key_wire_form.get()
    }

    /// Selects `key-wire-form`, when the build's domain holds `value`.
    pub fn select_key_wire_form(
        &mut self,
        value: KeyWireForm,
    ) -> Result<(), OutsideDomain<KeyWireForm>> {
        self.key_wire_form = Bound::select(value)?;
        Ok(())
    }

    /// `declaration-sync-timeout` as this snapshot holds it.
    pub const fn declaration_sync_timeout(&self) -> DeclarationSyncTimeout {
        self.declaration_sync_timeout.get()
    }

    /// Selects `declaration-sync-timeout`, when the build's domain holds `value`.
    pub fn select_declaration_sync_timeout(
        &mut self,
        value: DeclarationSyncTimeout,
    ) -> Result<(), OutsideDomain<DeclarationSyncTimeout>> {
        self.declaration_sync_timeout = Bound::select(value)?;
        Ok(())
    }

    /// `key-declaration-demand` as this snapshot holds it.
    pub const fn key_declaration_demand(&self) -> KeyDeclarationDemand {
        self.key_declaration_demand.get()
    }

    /// Selects `key-declaration-demand`, when the build's domain holds `value`.
    pub fn select_key_declaration_demand(
        &mut self,
        value: KeyDeclarationDemand,
    ) -> Result<(), OutsideDomain<KeyDeclarationDemand>> {
        self.key_declaration_demand = Bound::select(value)?;
        Ok(())
    }

    /// `held-publish-drop` as this snapshot holds it.
    pub const fn held_publish_drop(&self) -> HeldPublishDrop {
        self.held_publish_drop.get()
    }

    /// Selects `held-publish-drop`, when the build's domain holds `value`.
    pub fn select_held_publish_drop(
        &mut self,
        value: HeldPublishDrop,
    ) -> Result<(), OutsideDomain<HeldPublishDrop>> {
        self.held_publish_drop = Bound::select(value)?;
        Ok(())
    }

    /// `write-filter-scope` as this snapshot holds it.
    pub const fn write_filter_scope(&self) -> WriteFilterScope {
        self.write_filter_scope.get()
    }

    /// Selects `write-filter-scope`, when the build's domain holds `value`.
    pub fn select_write_filter_scope(
        &mut self,
        value: WriteFilterScope,
    ) -> Result<(), OutsideDomain<WriteFilterScope>> {
        self.write_filter_scope = Bound::select(value)?;
        Ok(())
    }

    /// `querier-matching-includes` as this snapshot holds it: `true` for `on`.
    pub const fn querier_matching_includes(&self) -> bool {
        self.querier_matching_includes.get().is_on()
    }

    /// Selects `querier-matching-includes`, when the build's domain holds `value`.
    pub fn select_querier_matching_includes(
        &mut self,
        value: QuerierMatchingIncludes,
    ) -> Result<(), OutsideDomain<QuerierMatchingIncludes>> {
        self.querier_matching_includes = Bound::select(value)?;
        Ok(())
    }

    /// `aggregate-filter-match` as this snapshot holds it.
    pub const fn aggregate_filter_match(&self) -> AggregateFilterMatch {
        self.aggregate_filter_match.get()
    }

    /// Selects `aggregate-filter-match`, when the build's domain holds `value`.
    pub fn select_aggregate_filter_match(
        &mut self,
        value: AggregateFilterMatch,
    ) -> Result<(), OutsideDomain<AggregateFilterMatch>> {
        self.aggregate_filter_match = Bound::select(value)?;
        Ok(())
    }

    /// `multicast-declarations` as this snapshot holds it: `true` for `on`.
    pub const fn multicast_declarations(&self) -> bool {
        self.multicast_declarations.get().is_on()
    }

    /// Selects `multicast-declarations`, when the build's domain holds `value`.
    pub fn select_multicast_declarations(
        &mut self,
        value: MulticastDeclarations,
    ) -> Result<(), OutsideDomain<MulticastDeclarations>> {
        self.multicast_declarations = Bound::select(value)?;
        Ok(())
    }

    /// `local-subscriber` as this snapshot holds it: `true` for `on`.
    pub const fn local_subscriber(&self) -> bool {
        self.local_subscriber.get().is_on()
    }

    /// Selects `local-subscriber`, when the build's domain holds `value`.
    pub fn select_local_subscriber(
        &mut self,
        value: LocalSubscriber,
    ) -> Result<(), OutsideDomain<LocalSubscriber>> {
        self.local_subscriber = Bound::select(value)?;
        Ok(())
    }

    /// `local-queryable` as this snapshot holds it: `true` for `on`.
    pub const fn local_queryable(&self) -> bool {
        self.local_queryable.get().is_on()
    }

    /// Selects `local-queryable`, when the build's domain holds `value`.
    pub fn select_local_queryable(
        &mut self,
        value: LocalQueryable,
    ) -> Result<(), OutsideDomain<LocalQueryable>> {
        self.local_queryable = Bound::select(value)?;
        Ok(())
    }

    /// `advanced-source-retention` as this snapshot holds it: `true` for `on`.
    pub const fn advanced_source_retention(&self) -> bool {
        self.advanced_source_retention.get().is_on()
    }

    /// Selects `advanced-source-retention`, when the build's domain holds `value`.
    pub fn select_advanced_source_retention(
        &mut self,
        value: AdvancedSourceRetention,
    ) -> Result<(), OutsideDomain<AdvancedSourceRetention>> {
        self.advanced_source_retention = Bound::select(value)?;
        Ok(())
    }

    /// `advanced-node-clock` as this snapshot holds it: `true` for `on`.
    pub const fn advanced_node_clock(&self) -> bool {
        self.advanced_node_clock.get().is_on()
    }

    /// Selects `advanced-node-clock`, when the build's domain holds `value`.
    pub fn select_advanced_node_clock(
        &mut self,
        value: AdvancedNodeClock,
    ) -> Result<(), OutsideDomain<AdvancedNodeClock>> {
        self.advanced_node_clock = Bound::select(value)?;
        Ok(())
    }

    /// `advanced-time-grammar` as this snapshot holds it: `true` for `on`.
    pub const fn advanced_time_grammar(&self) -> bool {
        self.advanced_time_grammar.get().is_on()
    }

    /// Selects `advanced-time-grammar`, when the build's domain holds `value`.
    pub fn select_advanced_time_grammar(
        &mut self,
        value: AdvancedTimeGrammar,
    ) -> Result<(), OutsideDomain<AdvancedTimeGrammar>> {
        self.advanced_time_grammar = Bound::select(value)?;
        Ok(())
    }

    /// `scout-group-socket` as this snapshot holds it: `true` for `on`.
    pub const fn scout_group_socket(&self) -> bool {
        self.scout_group_socket.get().is_on()
    }

    /// Selects `scout-group-socket`, when the build's domain holds `value`.
    pub fn select_scout_group_socket(
        &mut self,
        value: ScoutGroupSocket,
    ) -> Result<(), OutsideDomain<ScoutGroupSocket>> {
        self.scout_group_socket = Bound::select(value)?;
        Ok(())
    }

    /// `scout-wildcard-ask` as this snapshot holds it: `true` for `on`.
    pub const fn scout_wildcard_ask(&self) -> bool {
        self.scout_wildcard_ask.get().is_on()
    }

    /// Selects `scout-wildcard-ask`, when the build's domain holds `value`.
    pub fn select_scout_wildcard_ask(
        &mut self,
        value: ScoutWildcardAsk,
    ) -> Result<(), OutsideDomain<ScoutWildcardAsk>> {
        self.scout_wildcard_ask = Bound::select(value)?;
        Ok(())
    }

    /// `scout-multicast-interfaces` as this snapshot holds it: `true` for `on`.
    pub const fn scout_multicast_interfaces(&self) -> bool {
        self.scout_multicast_interfaces.get().is_on()
    }

    /// Selects `scout-multicast-interfaces`, when the build's domain holds `value`.
    pub fn select_scout_multicast_interfaces(
        &mut self,
        value: ScoutMulticastInterfaces,
    ) -> Result<(), OutsideDomain<ScoutMulticastInterfaces>> {
        self.scout_multicast_interfaces = Bound::select(value)?;
        Ok(())
    }

    /// `scout-rx-verdicts` as this snapshot holds it: `true` for `on`.
    pub const fn scout_rx_verdicts(&self) -> bool {
        self.scout_rx_verdicts.get().is_on()
    }

    /// Selects `scout-rx-verdicts`, when the build's domain holds `value`.
    pub fn select_scout_rx_verdicts(
        &mut self,
        value: ScoutRxVerdicts,
    ) -> Result<(), OutsideDomain<ScoutRxVerdicts>> {
        self.scout_rx_verdicts = Bound::select(value)?;
        Ok(())
    }

    /// `scouting-ext-read-past` as this snapshot holds it: `true` for `on`.
    pub const fn scouting_ext_read_past(&self) -> bool {
        self.scouting_ext_read_past.get().is_on()
    }

    /// Selects `scouting-ext-read-past`, when the build's domain holds `value`.
    pub fn select_scouting_ext_read_past(
        &mut self,
        value: ScoutingExtReadPast,
    ) -> Result<(), OutsideDomain<ScoutingExtReadPast>> {
        self.scouting_ext_read_past = Bound::select(value)?;
        Ok(())
    }

    /// `tx-fragment-credit` as this snapshot holds it: `true` for `on`.
    pub const fn tx_fragment_credit(&self) -> bool {
        self.tx_fragment_credit.get().is_on()
    }

    /// Selects `tx-fragment-credit`, when the build's domain holds `value`.
    pub fn select_tx_fragment_credit(
        &mut self,
        value: TxFragmentCredit,
    ) -> Result<(), OutsideDomain<TxFragmentCredit>> {
        self.tx_fragment_credit = Bound::select(value)?;
        Ok(())
    }

    /// `tx-held-wait` as this snapshot holds it: `true` for `on`.
    pub const fn tx_held_wait(&self) -> bool {
        self.tx_held_wait.get().is_on()
    }

    /// Selects `tx-held-wait`, when the build's domain holds `value`.
    pub fn select_tx_held_wait(
        &mut self,
        value: TxHeldWait,
    ) -> Result<(), OutsideDomain<TxHeldWait>> {
        self.tx_held_wait = Bound::select(value)?;
        Ok(())
    }

    /// `dial-in-flight` as this snapshot holds it: `true` for `on`.
    pub const fn dial_in_flight(&self) -> bool {
        self.dial_in_flight.get().is_on()
    }

    /// Selects `dial-in-flight`, when the build's domain holds `value`.
    pub fn select_dial_in_flight(
        &mut self,
        value: DialInFlight,
    ) -> Result<(), OutsideDomain<DialInFlight>> {
        self.dial_in_flight = Bound::select(value)?;
        Ok(())
    }

    /// `dial-address-reader` as this snapshot holds it: `true` for `on`.
    pub const fn dial_address_reader(&self) -> bool {
        self.dial_address_reader.get().is_on()
    }

    /// Selects `dial-address-reader`, when the build's domain holds `value`.
    pub fn select_dial_address_reader(
        &mut self,
        value: DialAddressReader,
    ) -> Result<(), OutsideDomain<DialAddressReader>> {
        self.dial_address_reader = Bound::select(value)?;
        Ok(())
    }

    /// `handshake-sieve` as this snapshot holds it: `true` for `on`.
    pub const fn handshake_sieve(&self) -> bool {
        self.handshake_sieve.get().is_on()
    }

    /// Selects `handshake-sieve`, when the build's domain holds `value`.
    pub fn select_handshake_sieve(
        &mut self,
        value: HandshakeSieve,
    ) -> Result<(), OutsideDomain<HandshakeSieve>> {
        self.handshake_sieve = Bound::select(value)?;
        Ok(())
    }

    /// `interest-future` as this snapshot holds it: `true` for `on`.
    pub const fn interest_future(&self) -> bool {
        self.interest_future.get().is_on()
    }

    /// Selects `interest-future`, when the build's domain holds `value`.
    pub fn select_interest_future(
        &mut self,
        value: InterestFuture,
    ) -> Result<(), OutsideDomain<InterestFuture>> {
        self.interest_future = Bound::select(value)?;
        Ok(())
    }

    /// `interest-answer` as this snapshot holds it: `true` for `on`.
    pub const fn interest_answer(&self) -> bool {
        self.interest_answer.get().is_on()
    }

    /// Selects `interest-answer`, when the build's domain holds `value`.
    pub fn select_interest_answer(
        &mut self,
        value: InterestAnswer,
    ) -> Result<(), OutsideDomain<InterestAnswer>> {
        self.interest_answer = Bound::select(value)?;
        Ok(())
    }

    /// `repeated-current-interest` as this snapshot holds it.
    pub const fn repeated_current_interest(&self) -> RepeatedCurrentInterest {
        self.repeated_current_interest.get()
    }

    /// Selects `repeated-current-interest`, when the build's domain holds `value`.
    pub fn select_repeated_current_interest(
        &mut self,
        value: RepeatedCurrentInterest,
    ) -> Result<(), OutsideDomain<RepeatedCurrentInterest>> {
        self.repeated_current_interest = Bound::select(value)?;
        Ok(())
    }

    /// `lookup-after-loss` as this snapshot holds it: `true` for `on`.
    pub const fn lookup_after_loss(&self) -> bool {
        self.lookup_after_loss.get().is_on()
    }

    /// Selects `lookup-after-loss`, when the build's domain holds `value`.
    pub fn select_lookup_after_loss(
        &mut self,
        value: LookupAfterLoss,
    ) -> Result<(), OutsideDomain<LookupAfterLoss>> {
        self.lookup_after_loss = Bound::select(value)?;
        Ok(())
    }

    /// `reconnect` as this snapshot holds it.
    pub const fn reconnect(&self) -> Reconnect {
        self.reconnect.get()
    }

    /// Selects `reconnect`, when the build's domain holds `value`.
    pub fn select_reconnect(&mut self, value: Reconnect) -> Result<(), OutsideDomain<Reconnect>> {
        self.reconnect = Bound::select(value)?;
        Ok(())
    }

    /// `client-connect-holds-endpoint` as this snapshot holds it: `true` for `on`.
    pub const fn client_connect_holds_endpoint(&self) -> bool {
        self.client_connect_holds_endpoint.get().is_on()
    }

    /// Selects `client-connect-holds-endpoint`, when the build's domain holds `value`.
    pub fn select_client_connect_holds_endpoint(
        &mut self,
        value: ClientConnectHoldsEndpoint,
    ) -> Result<(), OutsideDomain<ClientConnectHoldsEndpoint>> {
        self.client_connect_holds_endpoint = Bound::select(value)?;
        Ok(())
    }

    /// `peer-close-is-final` as this snapshot holds it: `true` for `on`.
    pub const fn peer_close_is_final(&self) -> bool {
        self.peer_close_is_final.get().is_on()
    }

    /// Selects `peer-close-is-final`, when the build's domain holds `value`.
    pub fn select_peer_close_is_final(
        &mut self,
        value: PeerCloseIsFinal,
    ) -> Result<(), OutsideDomain<PeerCloseIsFinal>> {
        self.peer_close_is_final = Bound::select(value)?;
        Ok(())
    }

    /// `loss-close` as this snapshot holds it.
    pub const fn loss_close(&self) -> LossClose {
        self.loss_close.get()
    }

    /// Selects `loss-close`, when the build's domain holds `value`.
    pub fn select_loss_close(&mut self, value: LossClose) -> Result<(), OutsideDomain<LossClose>> {
        self.loss_close = Bound::select(value)?;
        Ok(())
    }

    /// `listen-in-background` as this snapshot holds it: `true` for `on`.
    pub const fn listen_in_background(&self) -> bool {
        self.listen_in_background.get().is_on()
    }

    /// Selects `listen-in-background`, when the build's domain holds `value`.
    pub fn select_listen_in_background(
        &mut self,
        value: ListenInBackground,
    ) -> Result<(), OutsideDomain<ListenInBackground>> {
        self.listen_in_background = Bound::select(value)?;
        Ok(())
    }

    /// `accept-pending-close` as this snapshot holds it: `true` for `on`.
    pub const fn accept_pending_close(&self) -> bool {
        self.accept_pending_close.get().is_on()
    }

    /// Selects `accept-pending-close`, when the build's domain holds `value`.
    pub fn select_accept_pending_close(
        &mut self,
        value: AcceptPendingClose,
    ) -> Result<(), OutsideDomain<AcceptPendingClose>> {
        self.accept_pending_close = Bound::select(value)?;
        Ok(())
    }

    /// `concurrent-reads` as this snapshot holds it: `true` for `on`.
    pub const fn concurrent_reads(&self) -> bool {
        self.concurrent_reads.get().is_on()
    }

    /// Selects `concurrent-reads`, when the build's domain holds `value`.
    pub fn select_concurrent_reads(
        &mut self,
        value: ConcurrentReads,
    ) -> Result<(), OutsideDomain<ConcurrentReads>> {
        self.concurrent_reads = Bound::select(value)?;
        Ok(())
    }

    /// `query-replies-with-final` as this snapshot holds it: `true` for `on`.
    pub const fn query_replies_with_final(&self) -> bool {
        self.query_replies_with_final.get().is_on()
    }

    /// Selects `query-replies-with-final`, when the build's domain holds `value`.
    pub fn select_query_replies_with_final(
        &mut self,
        value: QueryRepliesWithFinal,
    ) -> Result<(), OutsideDomain<QueryRepliesWithFinal>> {
        self.query_replies_with_final = Bound::select(value)?;
        Ok(())
    }

    /// `reassembly-router` as this snapshot holds it: `true` for `on`.
    pub const fn reassembly_router(&self) -> bool {
        self.reassembly_router.get().is_on()
    }

    /// Selects `reassembly-router`, when the build's domain holds `value`.
    pub fn select_reassembly_router(
        &mut self,
        value: ReassemblyRouter,
    ) -> Result<(), OutsideDomain<ReassemblyRouter>> {
        self.reassembly_router = Bound::select(value)?;
        Ok(())
    }

    /// `multicast-send-hold` as this snapshot holds it: `true` for `on`.
    pub const fn multicast_send_hold(&self) -> bool {
        self.multicast_send_hold.get().is_on()
    }

    /// Selects `multicast-send-hold`, when the build's domain holds `value`.
    pub fn select_multicast_send_hold(
        &mut self,
        value: MulticastSendHold,
    ) -> Result<(), OutsideDomain<MulticastSendHold>> {
        self.multicast_send_hold = Bound::select(value)?;
        Ok(())
    }

    /// `group-tx-coalesce` as this snapshot holds it: `true` for `on`.
    pub const fn group_tx_coalesce(&self) -> bool {
        self.group_tx_coalesce.get().is_on()
    }

    /// Selects `group-tx-coalesce`, when the build's domain holds `value`.
    pub fn select_group_tx_coalesce(
        &mut self,
        value: GroupTxCoalesce,
    ) -> Result<(), OutsideDomain<GroupTxCoalesce>> {
        self.group_tx_coalesce = Bound::select(value)?;
        Ok(())
    }

    /// `connect-joins-group` as this snapshot holds it: `true` for `on`.
    pub const fn connect_joins_group(&self) -> bool {
        self.connect_joins_group.get().is_on()
    }

    /// Selects `connect-joins-group`, when the build's domain holds `value`.
    pub fn select_connect_joins_group(
        &mut self,
        value: ConnectJoinsGroup,
    ) -> Result<(), OutsideDomain<ConnectJoinsGroup>> {
        self.connect_joins_group = Bound::select(value)?;
        Ok(())
    }

    /// `govern-multicast` as this snapshot holds it: `true` for `on`.
    pub const fn govern_multicast(&self) -> bool {
        self.govern_multicast.get().is_on()
    }

    /// Selects `govern-multicast`, when the build's domain holds `value`.
    pub fn select_govern_multicast(
        &mut self,
        value: GovernMulticast,
    ) -> Result<(), OutsideDomain<GovernMulticast>> {
        self.govern_multicast = Bound::select(value)?;
        Ok(())
    }

    /// `link-admission` as this snapshot holds it: `true` for `on`.
    pub const fn link_admission(&self) -> bool {
        self.link_admission.get().is_on()
    }

    /// Selects `link-admission`, when the build's domain holds `value`.
    pub fn select_link_admission(
        &mut self,
        value: LinkAdmission,
    ) -> Result<(), OutsideDomain<LinkAdmission>> {
        self.link_admission = Bound::select(value)?;
        Ok(())
    }

    /// `link-takeover` as this snapshot holds it.
    pub const fn link_takeover(&self) -> LinkTakeover {
        self.link_takeover.get()
    }

    /// Selects `link-takeover`, when the build's domain holds `value`.
    pub fn select_link_takeover(
        &mut self,
        value: LinkTakeover,
    ) -> Result<(), OutsideDomain<LinkTakeover>> {
        self.link_takeover = Bound::select(value)?;
        Ok(())
    }

    /// `handshake-regions` as this snapshot holds it: `true` for `on`.
    pub const fn handshake_regions(&self) -> bool {
        self.handshake_regions.get().is_on()
    }

    /// Selects `handshake-regions`, when the build's domain holds `value`.
    pub fn select_handshake_regions(
        &mut self,
        value: HandshakeRegions,
    ) -> Result<(), OutsideDomain<HandshakeRegions>> {
        self.handshake_regions = Bound::select(value)?;
        Ok(())
    }

    /// `ext-body-rules` as this snapshot holds it: `true` for `on`.
    pub const fn ext_body_rules(&self) -> bool {
        self.ext_body_rules.get().is_on()
    }

    /// Selects `ext-body-rules`, when the build's domain holds `value`.
    pub fn select_ext_body_rules(
        &mut self,
        value: ExtBodyRules,
    ) -> Result<(), OutsideDomain<ExtBodyRules>> {
        self.ext_body_rules = Bound::select(value)?;
        Ok(())
    }

    /// `reply-ext-chain` as this snapshot holds it.
    pub const fn reply_ext_chain(&self) -> ReplyExtChain {
        self.reply_ext_chain.get()
    }

    /// Selects `reply-ext-chain`, when the build's domain holds `value`.
    pub fn select_reply_ext_chain(
        &mut self,
        value: ReplyExtChain,
    ) -> Result<(), OutsideDomain<ReplyExtChain>> {
        self.reply_ext_chain = Bound::select(value)?;
        Ok(())
    }

    /// `outbound-key-canon` as this snapshot holds it: `true` for `on`.
    pub const fn outbound_key_canon(&self) -> bool {
        self.outbound_key_canon.get().is_on()
    }

    /// Selects `outbound-key-canon`, when the build's domain holds `value`.
    pub fn select_outbound_key_canon(
        &mut self,
        value: OutboundKeyCanon,
    ) -> Result<(), OutsideDomain<OutboundKeyCanon>> {
        self.outbound_key_canon = Bound::select(value)?;
        Ok(())
    }

    /// `tls-material-at-link` as this snapshot holds it: `true` for `on`.
    pub const fn tls_material_at_link(&self) -> bool {
        self.tls_material_at_link.get().is_on()
    }

    /// Selects `tls-material-at-link`, when the build's domain holds `value`.
    pub fn select_tls_material_at_link(
        &mut self,
        value: TlsMaterialAtLink,
    ) -> Result<(), OutsideDomain<TlsMaterialAtLink>> {
        self.tls_material_at_link = Bound::select(value)?;
        Ok(())
    }

    /// `tls-empty-roots-refused` as this snapshot holds it: `true` for `on`.
    pub const fn tls_empty_roots_refused(&self) -> bool {
        self.tls_empty_roots_refused.get().is_on()
    }

    /// Selects `tls-empty-roots-refused`, when the build's domain holds `value`.
    pub fn select_tls_empty_roots_refused(
        &mut self,
        value: TlsEmptyRootsRefused,
    ) -> Result<(), OutsideDomain<TlsEmptyRootsRefused>> {
        self.tls_empty_roots_refused = Bound::select(value)?;
        Ok(())
    }

    /// `declare-qos-ext` as this snapshot holds it.
    pub const fn declare_qos_ext(&self) -> DeclareQosExt {
        self.declare_qos_ext.get()
    }

    /// Selects `declare-qos-ext`, when the build's domain holds `value`.
    pub fn select_declare_qos_ext(
        &mut self,
        value: DeclareQosExt,
    ) -> Result<(), OutsideDomain<DeclareQosExt>> {
        self.declare_qos_ext = Bound::select(value)?;
        Ok(())
    }

    /// `held-replies-at-deadline` as this snapshot holds it.
    pub const fn held_replies_at_deadline(&self) -> HeldRepliesAtDeadline {
        self.held_replies_at_deadline.get()
    }

    /// Selects `held-replies-at-deadline`, when the build's domain holds `value`.
    pub fn select_held_replies_at_deadline(
        &mut self,
        value: HeldRepliesAtDeadline,
    ) -> Result<(), OutsideDomain<HeldRepliesAtDeadline>> {
        self.held_replies_at_deadline = Bound::select(value)?;
        Ok(())
    }

    /// `consolidation-tie` as this snapshot holds it.
    pub const fn consolidation_tie(&self) -> ConsolidationTie {
        self.consolidation_tie.get()
    }

    /// Selects `consolidation-tie`, when the build's domain holds `value`.
    pub fn select_consolidation_tie(
        &mut self,
        value: ConsolidationTie,
    ) -> Result<(), OutsideDomain<ConsolidationTie>> {
        self.consolidation_tie = Bound::select(value)?;
        Ok(())
    }

    /// `held-payload-pieces` as this snapshot holds it.
    pub const fn held_payload_pieces(&self) -> HeldPayloadPieces {
        self.held_payload_pieces.get()
    }

    /// Selects `held-payload-pieces`, when the build's domain holds `value`.
    pub fn select_held_payload_pieces(
        &mut self,
        value: HeldPayloadPieces,
    ) -> Result<(), OutsideDomain<HeldPayloadPieces>> {
        self.held_payload_pieces = Bound::select(value)?;
        Ok(())
    }

    /// `keyexpr-canonical-only` as this snapshot holds it: `true` for `on`.
    pub const fn keyexpr_canonical_only(&self) -> bool {
        self.keyexpr_canonical_only.get().is_on()
    }

    /// Selects `keyexpr-canonical-only`, when the build's domain holds `value`.
    pub fn select_keyexpr_canonical_only(
        &mut self,
        value: KeyexprCanonicalOnly,
    ) -> Result<(), OutsideDomain<KeyexprCanonicalOnly>> {
        self.keyexpr_canonical_only = Bound::select(value)?;
        Ok(())
    }

    /// `router-declared-key` as this snapshot holds it.
    pub const fn router_declared_key(&self) -> RouterDeclaredKey {
        self.router_declared_key.get()
    }

    /// Selects `router-declared-key`, when the build's domain holds `value`.
    pub fn select_router_declared_key(
        &mut self,
        value: RouterDeclaredKey,
    ) -> Result<(), OutsideDomain<RouterDeclaredKey>> {
        self.router_declared_key = Bound::select(value)?;
        Ok(())
    }

    /// `redeclared-key-announce` as this snapshot holds it.
    pub const fn redeclared_key_announce(&self) -> RedeclaredKeyAnnounce {
        self.redeclared_key_announce.get()
    }

    /// Selects `redeclared-key-announce`, when the build's domain holds `value`.
    pub fn select_redeclared_key_announce(
        &mut self,
        value: RedeclaredKeyAnnounce,
    ) -> Result<(), OutsideDomain<RedeclaredKeyAnnounce>> {
        self.redeclared_key_announce = Bound::select(value)?;
        Ok(())
    }

    /// `reply-err-key` as this snapshot holds it.
    pub const fn reply_err_key(&self) -> ReplyErrKey {
        self.reply_err_key.get()
    }

    /// Selects `reply-err-key`, when the build's domain holds `value`.
    pub fn select_reply_err_key(
        &mut self,
        value: ReplyErrKey,
    ) -> Result<(), OutsideDomain<ReplyErrKey>> {
        self.reply_err_key = Bound::select(value)?;
        Ok(())
    }

    /// `reply-err-qos` as this snapshot holds it.
    pub const fn reply_err_qos(&self) -> ReplyErrQos {
        self.reply_err_qos.get()
    }

    /// Selects `reply-err-qos`, when the build's domain holds `value`.
    pub fn select_reply_err_qos(
        &mut self,
        value: ReplyErrQos,
    ) -> Result<(), OutsideDomain<ReplyErrQos>> {
        self.reply_err_qos = Bound::select(value)?;
        Ok(())
    }

    /// `request-target` as this snapshot holds it.
    pub const fn request_target(&self) -> RequestTarget {
        self.request_target.get()
    }

    /// Selects `request-target`, when the build's domain holds `value`.
    pub fn select_request_target(
        &mut self,
        value: RequestTarget,
    ) -> Result<(), OutsideDomain<RequestTarget>> {
        self.request_target = Bound::select(value)?;
        Ok(())
    }

    /// `consolidation-numbering` as this snapshot holds it.
    pub const fn consolidation_numbering(&self) -> ConsolidationNumbering {
        self.consolidation_numbering.get()
    }

    /// Selects `consolidation-numbering`, when the build's domain holds `value`.
    pub fn select_consolidation_numbering(
        &mut self,
        value: ConsolidationNumbering,
    ) -> Result<(), OutsideDomain<ConsolidationNumbering>> {
        self.consolidation_numbering = Bound::select(value)?;
        Ok(())
    }

    /// `liveliness-interest-qos` as this snapshot holds it.
    pub const fn liveliness_interest_qos(&self) -> LivelinessInterestQos {
        self.liveliness_interest_qos.get()
    }

    /// Selects `liveliness-interest-qos`, when the build's domain holds `value`.
    pub fn select_liveliness_interest_qos(
        &mut self,
        value: LivelinessInterestQos,
    ) -> Result<(), OutsideDomain<LivelinessInterestQos>> {
        self.liveliness_interest_qos = Bound::select(value)?;
        Ok(())
    }

    /// `closed-entity-key` as this snapshot holds it.
    pub const fn closed_entity_key(&self) -> ClosedEntityKey {
        self.closed_entity_key.get()
    }

    /// Selects `closed-entity-key`, when the build's domain holds `value`.
    pub fn select_closed_entity_key(
        &mut self,
        value: ClosedEntityKey,
    ) -> Result<(), OutsideDomain<ClosedEntityKey>> {
        self.closed_entity_key = Bound::select(value)?;
        Ok(())
    }

    /// `liveliness-interest-keyexprs` as this snapshot holds it.
    pub const fn liveliness_interest_keyexprs(&self) -> LivelinessInterestKeyexprs {
        self.liveliness_interest_keyexprs.get()
    }

    /// Selects `liveliness-interest-keyexprs`, when the build's domain holds `value`.
    pub fn select_liveliness_interest_keyexprs(
        &mut self,
        value: LivelinessInterestKeyexprs,
    ) -> Result<(), OutsideDomain<LivelinessInterestKeyexprs>> {
        self.liveliness_interest_keyexprs = Bound::select(value)?;
        Ok(())
    }

    /// `declared-key-announce` as this snapshot holds it.
    pub const fn declared_key_announce(&self) -> DeclaredKeyAnnounce {
        self.declared_key_announce.get()
    }

    /// Selects `declared-key-announce`, when the build's domain holds `value`.
    pub fn select_declared_key_announce(
        &mut self,
        value: DeclaredKeyAnnounce,
    ) -> Result<(), OutsideDomain<DeclaredKeyAnnounce>> {
        self.declared_key_announce = Bound::select(value)?;
        Ok(())
    }

    /// `declared-key-retire` as this snapshot holds it.
    pub const fn declared_key_retire(&self) -> DeclaredKeyRetire {
        self.declared_key_retire.get()
    }

    /// Selects `declared-key-retire`, when the build's domain holds `value`.
    pub fn select_declared_key_retire(
        &mut self,
        value: DeclaredKeyRetire,
    ) -> Result<(), OutsideDomain<DeclaredKeyRetire>> {
        self.declared_key_retire = Bound::select(value)?;
        Ok(())
    }

    /// `retraction-naming` as this snapshot holds it.
    pub const fn retraction_naming(&self) -> RetractionNaming {
        self.retraction_naming.get()
    }

    /// Selects `retraction-naming`, when the build's domain holds `value`.
    pub fn select_retraction_naming(
        &mut self,
        value: RetractionNaming,
    ) -> Result<(), OutsideDomain<RetractionNaming>> {
        self.retraction_naming = Bound::select(value)?;
        Ok(())
    }

    /// `entity-key-declaration` as this snapshot holds it.
    pub const fn entity_key_declaration(&self) -> EntityKeyDeclaration {
        self.entity_key_declaration.get()
    }

    /// Selects `entity-key-declaration`, when the build's domain holds `value`.
    pub fn select_entity_key_declaration(
        &mut self,
        value: EntityKeyDeclaration,
    ) -> Result<(), OutsideDomain<EntityKeyDeclaration>> {
        self.entity_key_declaration = Bound::select(value)?;
        Ok(())
    }

    /// `close-tells-peers` as this snapshot holds it: `true` for `on`.
    pub const fn close_tells_peers(&self) -> bool {
        self.close_tells_peers.get().is_on()
    }

    /// Selects `close-tells-peers`, when the build's domain holds `value`.
    pub fn select_close_tells_peers(
        &mut self,
        value: CloseTellsPeers,
    ) -> Result<(), OutsideDomain<CloseTellsPeers>> {
        self.close_tells_peers = Bound::select(value)?;
        Ok(())
    }

    /// `initial-final-every-peer-link` as this snapshot holds it: `true` for `on`.
    pub const fn initial_final_every_peer_link(&self) -> bool {
        self.initial_final_every_peer_link.get().is_on()
    }

    /// Selects `initial-final-every-peer-link`, when the build's domain holds `value`.
    pub fn select_initial_final_every_peer_link(
        &mut self,
        value: InitialFinalEveryPeerLink,
    ) -> Result<(), OutsideDomain<InitialFinalEveryPeerLink>> {
        self.initial_final_every_peer_link = Bound::select(value)?;
        Ok(())
    }

    /// `congestion-control-check` as this snapshot holds it: `true` for `on`.
    pub const fn congestion_control_check(&self) -> bool {
        self.congestion_control_check.get().is_on()
    }

    /// Selects `congestion-control-check`, when the build's domain holds `value`.
    pub fn select_congestion_control_check(
        &mut self,
        value: CongestionControlCheck,
    ) -> Result<(), OutsideDomain<CongestionControlCheck>> {
        self.congestion_control_check = Bound::select(value)?;
        Ok(())
    }

    /// `initial-push-interest-id` as this snapshot holds it.
    pub const fn initial_push_interest_id(&self) -> InitialPushInterestId {
        self.initial_push_interest_id.get()
    }

    /// Selects `initial-push-interest-id`, when the build's domain holds `value`.
    pub fn select_initial_push_interest_id(
        &mut self,
        value: InitialPushInterestId,
    ) -> Result<(), OutsideDomain<InitialPushInterestId>> {
        self.initial_push_interest_id = Bound::select(value)?;
        Ok(())
    }

    /// `initial-push-remote` as this snapshot holds it.
    pub const fn initial_push_remote(&self) -> InitialPushRemote {
        self.initial_push_remote.get()
    }

    /// Selects `initial-push-remote`, when the build's domain holds `value`.
    pub fn select_initial_push_remote(
        &mut self,
        value: InitialPushRemote,
    ) -> Result<(), OutsideDomain<InitialPushRemote>> {
        self.initial_push_remote = Bound::select(value)?;
        Ok(())
    }

    /// `link-refusal` as this snapshot holds it.
    pub const fn link_refusal(&self) -> LinkRefusal {
        self.link_refusal.get()
    }

    /// Selects `link-refusal`, when the build's domain holds `value`.
    pub fn select_link_refusal(
        &mut self,
        value: LinkRefusal,
    ) -> Result<(), OutsideDomain<LinkRefusal>> {
        self.link_refusal = Bound::select(value)?;
        Ok(())
    }

    /// `establishment-failure` as this snapshot holds it.
    pub const fn establishment_failure(&self) -> EstablishmentFailure {
        self.establishment_failure.get()
    }

    /// Selects `establishment-failure`, when the build's domain holds `value`.
    pub fn select_establishment_failure(
        &mut self,
        value: EstablishmentFailure,
    ) -> Result<(), OutsideDomain<EstablishmentFailure>> {
        self.establishment_failure = Bound::select(value)?;
        Ok(())
    }

    /// `link-activation` as this snapshot holds it.
    pub const fn link_activation(&self) -> LinkActivation {
        self.link_activation.get()
    }

    /// Selects `link-activation`, when the build's domain holds `value`.
    pub fn select_link_activation(
        &mut self,
        value: LinkActivation,
    ) -> Result<(), OutsideDomain<LinkActivation>> {
        self.link_activation = Bound::select(value)?;
        Ok(())
    }

    /// `lease-expiry` as this snapshot holds it.
    pub const fn lease_expiry(&self) -> LeaseExpiry {
        self.lease_expiry.get()
    }

    /// Selects `lease-expiry`, when the build's domain holds `value`.
    pub fn select_lease_expiry(
        &mut self,
        value: LeaseExpiry,
    ) -> Result<(), OutsideDomain<LeaseExpiry>> {
        self.lease_expiry = Bound::select(value)?;
        Ok(())
    }

    /// `endpoint-pair-rule` as this snapshot holds it.
    pub const fn endpoint_pair_rule(&self) -> EndpointPairRule {
        self.endpoint_pair_rule.get()
    }

    /// Selects `endpoint-pair-rule`, when the build's domain holds `value`.
    pub fn select_endpoint_pair_rule(
        &mut self,
        value: EndpointPairRule,
    ) -> Result<(), OutsideDomain<EndpointPairRule>> {
        self.endpoint_pair_rule = Bound::select(value)?;
        Ok(())
    }

    /// `known-peer-mismatch` as this snapshot holds it.
    pub const fn known_peer_mismatch(&self) -> KnownPeerMismatch {
        self.known_peer_mismatch.get()
    }

    /// Selects `known-peer-mismatch`, when the build's domain holds `value`.
    pub fn select_known_peer_mismatch(
        &mut self,
        value: KnownPeerMismatch,
    ) -> Result<(), OutsideDomain<KnownPeerMismatch>> {
        self.known_peer_mismatch = Bound::select(value)?;
        Ok(())
    }

    /// `group-join-rule` as this snapshot holds it.
    pub const fn group_join_rule(&self) -> GroupJoinRule {
        self.group_join_rule.get()
    }

    /// Selects `group-join-rule`, when the build's domain holds `value`.
    pub fn select_group_join_rule(
        &mut self,
        value: GroupJoinRule,
    ) -> Result<(), OutsideDomain<GroupJoinRule>> {
        self.group_join_rule = Bound::select(value)?;
        Ok(())
    }

    /// `peer-asks-peers-entities` as this snapshot holds it.
    pub const fn peer_asks_peers_entities(&self) -> PeerAsksPeersEntities {
        self.peer_asks_peers_entities.get()
    }

    /// Selects `peer-asks-peers-entities`, when the build's domain holds `value`.
    pub fn select_peer_asks_peers_entities(
        &mut self,
        value: PeerAsksPeersEntities,
    ) -> Result<(), OutsideDomain<PeerAsksPeersEntities>> {
        self.peer_asks_peers_entities = Bound::select(value)?;
        Ok(())
    }

    /// `peer-ends-asks-on-peers` as this snapshot holds it.
    pub const fn peer_ends_asks_on_peers(&self) -> PeerEndsAsksOnPeers {
        self.peer_ends_asks_on_peers.get()
    }

    /// Selects `peer-ends-asks-on-peers`, when the build's domain holds `value`.
    pub fn select_peer_ends_asks_on_peers(
        &mut self,
        value: PeerEndsAsksOnPeers,
    ) -> Result<(), OutsideDomain<PeerEndsAsksOnPeers>> {
        self.peer_ends_asks_on_peers = Bound::select(value)?;
        Ok(())
    }

    /// `keep-alive-pace` as this snapshot holds it.
    pub const fn keep_alive_pace(&self) -> KeepAlivePace {
        self.keep_alive_pace.get()
    }

    /// Selects `keep-alive-pace`, when the build's domain holds `value`.
    pub fn select_keep_alive_pace(
        &mut self,
        value: KeepAlivePace,
    ) -> Result<(), OutsideDomain<KeepAlivePace>> {
        self.keep_alive_pace = Bound::select(value)?;
        Ok(())
    }
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self::from_build()
    }
}

/// How `multicast-loopback` is held: in no byte when its domain is one value.
type MulticastLoopbackBound = Bound<MulticastLoopback, { MulticastLoopback::HELD }>;

impl PolicyValue for MulticastLoopback {
    const POLICY: &'static str = "multicast-loopback";
    const ALL: &'static [Self] = &[Self::OsDefault, Self::On, Self::Off];
    const IDS: &'static [&'static str] = &["os-default", "on", "off"];
    const NAMES: &'static str = "multicast-loopback\0os-default\0on\0off";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_MULTICAST_LOOPBACK_ALLOWS_OS_DEFAULT"),
            option_env!("WZ_POLICY_MULTICAST_LOOPBACK_ALLOWS_ON"),
            option_env!("WZ_POLICY_MULTICAST_LOOPBACK_ALLOWS_OFF"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-multicast-loopback"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::OsDefault,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl MulticastLoopback {
    /// The domain the build states of `multicast-loopback`, read as though it carried
    /// `carries-multicast-loopback`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_MULTICAST_LOOPBACK_ALLOWS_OS_DEFAULT"),
            option_env!("WZ_POLICY_MULTICAST_LOOPBACK_ALLOWS_ON"),
            option_env!("WZ_POLICY_MULTICAST_LOOPBACK_ALLOWS_OFF"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    MulticastLoopback::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<MulticastLoopback>(MulticastLoopback::DEFAULT as usize),
    "the default of multicast-loopback is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-multicast-loopback")]
impl PolicyField for MulticastLoopback {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::MulticastLoopback);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_multicast_loopback(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.multicast_loopback.get()
    }
}

/// How `tcp-keepalive` is held: in no byte when its domain is one value.
type TcpKeepaliveBound = Bound<TcpKeepalive, { TcpKeepalive::HELD }>;

impl PolicyValue for TcpKeepalive {
    const POLICY: &'static str = "tcp-keepalive";
    const ALL: &'static [Self] = &[Self::On, Self::OsDefault];
    const IDS: &'static [&'static str] = &["on", "os-default"];
    const NAMES: &'static str = "tcp-keepalive\0on\0os-default";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TCP_KEEPALIVE_ALLOWS_ON"),
            option_env!("WZ_POLICY_TCP_KEEPALIVE_ALLOWS_OS_DEFAULT"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_TCP_KEEPALIVE_ALLOWS_OS_DEFAULT"),
        Self::OsDefault as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_TCP_KEEPALIVE_ALLOWS_OS_DEFAULT"),
        Self::OsDefault as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::On,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl TcpKeepalive {
    /// Whether the build's environment states `tcp-keepalive` (`WZ_POLICY_TCP_KEEPALIVE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_TCP_KEEPALIVE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::OsDefault,
            Original::Zenoh => Self::OsDefault,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_TCP_KEEPALIVE_ALLOWS_OS_DEFAULT"),
            Original::Zenoh => option_env!("WZ_POLICY_TCP_KEEPALIVE_ALLOWS_OS_DEFAULT"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    TcpKeepalive::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<TcpKeepalive>(TcpKeepalive::DEFAULT as usize),
    "the default of tcp-keepalive is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for TcpKeepalive {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TcpKeepalive);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_tcp_keepalive(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.tcp_keepalive.get()
    }
}

/// How `udp-interface-bind` is held: in no byte when its domain is one value.
type UdpInterfaceBindBound = Bound<UdpInterfaceBind, { UdpInterfaceBind::HELD }>;

impl PolicyValue for UdpInterfaceBind {
    const POLICY: &'static str = "udp-interface-bind";
    const ALL: &'static [Self] = &[Self::Address, Self::Device];
    const IDS: &'static [&'static str] = &["address", "device"];
    const NAMES: &'static str = "udp-interface-bind\0address\0device";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_UDP_INTERFACE_BIND_ALLOWS_ADDRESS"),
            option_env!("WZ_POLICY_UDP_INTERFACE_BIND_ALLOWS_DEVICE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_UDP_INTERFACE_BIND_ALLOWS_DEVICE"),
        Self::Device as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_UDP_INTERFACE_BIND_ALLOWS_DEVICE"),
        Self::Device as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Address,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl UdpInterfaceBind {
    /// Whether the build's environment states `udp-interface-bind` (`WZ_POLICY_UDP_INTERFACE_BIND`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_UDP_INTERFACE_BIND").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Device,
            Original::Zenoh => Self::Device,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_UDP_INTERFACE_BIND_ALLOWS_DEVICE"),
            Original::Zenoh => option_env!("WZ_POLICY_UDP_INTERFACE_BIND_ALLOWS_DEVICE"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    UdpInterfaceBind::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<UdpInterfaceBind>(UdpInterfaceBind::DEFAULT as usize),
    "the default of udp-interface-bind is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for UdpInterfaceBind {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::UdpInterfaceBind);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_udp_interface_bind(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.udp_interface_bind.get()
    }
}

/// `tx-no-progress-deadline` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxNoProgressDeadline {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TxNoProgressDeadline {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TX_NO_PROGRESS_DEADLINE");
        policy_bool(stated, false)
    }
}

impl From<bool> for TxNoProgressDeadline {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TxNoProgressDeadline> for bool {
    fn from(value: TxNoProgressDeadline) -> Self {
        value.is_on()
    }
}

impl Default for TxNoProgressDeadline {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `tx-no-progress-deadline` is held: in no byte when its domain is one value.
type TxNoProgressDeadlineBound = Bound<TxNoProgressDeadline, { TxNoProgressDeadline::HELD }>;

impl PolicyValue for TxNoProgressDeadline {
    const POLICY: &'static str = "tx-no-progress-deadline";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "tx-no-progress-deadline\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TX_NO_PROGRESS_DEADLINE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TX_NO_PROGRESS_DEADLINE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    TxNoProgressDeadline::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TxNoProgressDeadline>(TxNoProgressDeadline::DEFAULT as usize),
    "the default of tx-no-progress-deadline is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for TxNoProgressDeadline {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TxNoProgressDeadline);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_tx_no_progress_deadline(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.tx_no_progress_deadline.get()
    }
}

/// `tx-expiry-keeps-session` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxExpiryKeepsSession {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TxExpiryKeepsSession {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION");
        policy_bool(stated, true)
    }
}

impl From<bool> for TxExpiryKeepsSession {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TxExpiryKeepsSession> for bool {
    fn from(value: TxExpiryKeepsSession) -> Self {
        value.is_on()
    }
}

impl Default for TxExpiryKeepsSession {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `tx-expiry-keeps-session` is held: in no byte when its domain is one value.
type TxExpiryKeepsSessionBound = Bound<TxExpiryKeepsSession, { TxExpiryKeepsSession::HELD }>;

impl PolicyValue for TxExpiryKeepsSession {
    const POLICY: &'static str = "tx-expiry-keeps-session";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "tx-expiry-keeps-session\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::On,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl TxExpiryKeepsSession {
    /// Whether the build's environment states `tx-expiry-keeps-session` (`WZ_POLICY_TX_EXPIRY_KEEPS_SESSION`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Off,
            Original::Zenoh => Self::Off,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION_ALLOWS_OFF"),
            Original::Zenoh => option_env!("WZ_POLICY_TX_EXPIRY_KEEPS_SESSION_ALLOWS_OFF"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    TxExpiryKeepsSession::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TxExpiryKeepsSession>(TxExpiryKeepsSession::DEFAULT as usize),
    "the default of tx-expiry-keeps-session is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for TxExpiryKeepsSession {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TxExpiryKeepsSession);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_tx_expiry_keeps_session(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.tx_expiry_keeps_session.get()
    }
}

/// How `send-without-link` is held: in no byte when its domain is one value.
type SendWithoutLinkBound = Bound<SendWithoutLink, { SendWithoutLink::HELD }>;

impl PolicyValue for SendWithoutLink {
    const POLICY: &'static str = "send-without-link";
    const ALL: &'static [Self] = &[Self::Refuse, Self::Accept];
    const IDS: &'static [&'static str] = &["refuse", "accept"];
    const NAMES: &'static str = "send-without-link\0refuse\0accept";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SEND_WITHOUT_LINK_ALLOWS_REFUSE"),
            option_env!("WZ_POLICY_SEND_WITHOUT_LINK_ALLOWS_ACCEPT"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_SEND_WITHOUT_LINK_ALLOWS_ACCEPT"),
        Self::Accept as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_SEND_WITHOUT_LINK_ALLOWS_ACCEPT"),
        Self::Accept as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Refuse,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl SendWithoutLink {
    /// Whether the build's environment states `send-without-link` (`WZ_POLICY_SEND_WITHOUT_LINK`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_SEND_WITHOUT_LINK").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Accept,
            Original::Zenoh => Self::Accept,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_SEND_WITHOUT_LINK_ALLOWS_ACCEPT"),
            Original::Zenoh => option_env!("WZ_POLICY_SEND_WITHOUT_LINK_ALLOWS_ACCEPT"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    SendWithoutLink::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<SendWithoutLink>(SendWithoutLink::DEFAULT as usize),
    "the default of send-without-link is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for SendWithoutLink {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::SendWithoutLink);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_send_without_link(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.send_without_link.get()
    }
}

/// `declaration-sync-pacing` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarationSyncPacing {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl DeclarationSyncPacing {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_DECLARATION_SYNC_PACING");
        policy_bool(stated, false)
    }
}

impl From<bool> for DeclarationSyncPacing {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<DeclarationSyncPacing> for bool {
    fn from(value: DeclarationSyncPacing) -> Self {
        value.is_on()
    }
}

impl Default for DeclarationSyncPacing {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `declaration-sync-pacing` is held: in no byte when its domain is one value.
type DeclarationSyncPacingBound = Bound<DeclarationSyncPacing, { DeclarationSyncPacing::HELD }>;

impl PolicyValue for DeclarationSyncPacing {
    const POLICY: &'static str = "declaration-sync-pacing";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "declaration-sync-pacing\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DECLARATION_SYNC_PACING_ALLOWS_OFF"),
            option_env!("WZ_POLICY_DECLARATION_SYNC_PACING_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Quiescent;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = Some("the start of the next replay of declarations");

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    DeclarationSyncPacing::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<DeclarationSyncPacing>(DeclarationSyncPacing::DEFAULT as usize),
    "the default of declaration-sync-pacing is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for DeclarationSyncPacing {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DeclarationSyncPacing);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_declaration_sync_pacing(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.declaration_sync_pacing.get()
    }
}

/// `declaration-sync-final-in-burst` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarationSyncFinalInBurst {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl DeclarationSyncFinalInBurst {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_DECLARATION_SYNC_FINAL_IN_BURST");
        policy_bool(stated, false)
    }
}

impl From<bool> for DeclarationSyncFinalInBurst {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<DeclarationSyncFinalInBurst> for bool {
    fn from(value: DeclarationSyncFinalInBurst) -> Self {
        value.is_on()
    }
}

impl Default for DeclarationSyncFinalInBurst {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `declaration-sync-final-in-burst` is held: in no byte when its domain is one value.
type DeclarationSyncFinalInBurstBound =
    Bound<DeclarationSyncFinalInBurst, { DeclarationSyncFinalInBurst::HELD }>;

impl PolicyValue for DeclarationSyncFinalInBurst {
    const POLICY: &'static str = "declaration-sync-final-in-burst";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "declaration-sync-final-in-burst\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DECLARATION_SYNC_FINAL_IN_BURST_ALLOWS_OFF"),
            option_env!("WZ_POLICY_DECLARATION_SYNC_FINAL_IN_BURST_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Quiescent;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = Some("the start of the next replay of declarations");

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    DeclarationSyncFinalInBurst::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<DeclarationSyncFinalInBurst>(
        DeclarationSyncFinalInBurst::DEFAULT as usize,
    ),
    "the default of declaration-sync-final-in-burst is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for DeclarationSyncFinalInBurst {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DeclarationSyncFinalInBurst);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_declaration_sync_final_in_burst(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.declaration_sync_final_in_burst.get()
    }
}

/// `datagram-fragment-pacing` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatagramFragmentPacing {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl DatagramFragmentPacing {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_DATAGRAM_FRAGMENT_PACING");
        policy_bool(stated, false)
    }
}

impl From<bool> for DatagramFragmentPacing {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<DatagramFragmentPacing> for bool {
    fn from(value: DatagramFragmentPacing) -> Self {
        value.is_on()
    }
}

impl Default for DatagramFragmentPacing {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `datagram-fragment-pacing` is held: in no byte when its domain is one value.
type DatagramFragmentPacingBound = Bound<DatagramFragmentPacing, { DatagramFragmentPacing::HELD }>;

impl PolicyValue for DatagramFragmentPacing {
    const POLICY: &'static str = "datagram-fragment-pacing";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "datagram-fragment-pacing\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DATAGRAM_FRAGMENT_PACING_ALLOWS_OFF"),
            option_env!("WZ_POLICY_DATAGRAM_FRAGMENT_PACING_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    DatagramFragmentPacing::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<DatagramFragmentPacing>(DatagramFragmentPacing::DEFAULT as usize),
    "the default of datagram-fragment-pacing is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for DatagramFragmentPacing {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DatagramFragmentPacing);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_datagram_fragment_pacing(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.datagram_fragment_pacing.get()
    }
}

/// `multicast-link-requires-iface` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MulticastLinkRequiresIface {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl MulticastLinkRequiresIface {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE");
        policy_bool(stated, true)
    }
}

impl From<bool> for MulticastLinkRequiresIface {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<MulticastLinkRequiresIface> for bool {
    fn from(value: MulticastLinkRequiresIface) -> Self {
        value.is_on()
    }
}

impl Default for MulticastLinkRequiresIface {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `multicast-link-requires-iface` is held: in no byte when its domain is one value.
type MulticastLinkRequiresIfaceBound =
    Bound<MulticastLinkRequiresIface, { MulticastLinkRequiresIface::HELD }>;

impl PolicyValue for MulticastLinkRequiresIface {
    const POLICY: &'static str = "multicast-link-requires-iface";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "multicast-link-requires-iface\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::On,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl MulticastLinkRequiresIface {
    /// Whether the build's environment states `multicast-link-requires-iface` (`WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Off,
            Original::Zenoh => Self::Off,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE_ALLOWS_OFF"),
            Original::Zenoh => option_env!("WZ_POLICY_MULTICAST_LINK_REQUIRES_IFACE_ALLOWS_OFF"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    MulticastLinkRequiresIface::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<MulticastLinkRequiresIface>(MulticastLinkRequiresIface::DEFAULT as usize),
    "the default of multicast-link-requires-iface is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for MulticastLinkRequiresIface {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::MulticastLinkRequiresIface);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_multicast_link_requires_iface(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.multicast_link_requires_iface.get()
    }
}

/// `listen-port-zero` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenPortZero {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ListenPortZero {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_LISTEN_PORT_ZERO");
        policy_bool(stated, false)
    }
}

impl From<bool> for ListenPortZero {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ListenPortZero> for bool {
    fn from(value: ListenPortZero) -> Self {
        value.is_on()
    }
}

impl Default for ListenPortZero {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `listen-port-zero` is held: in no byte when its domain is one value.
type ListenPortZeroBound = Bound<ListenPortZero, { ListenPortZero::HELD }>;

impl PolicyValue for ListenPortZero {
    const POLICY: &'static str = "listen-port-zero";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "listen-port-zero\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LISTEN_PORT_ZERO_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LISTEN_PORT_ZERO_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_LISTEN_PORT_ZERO_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_LISTEN_PORT_ZERO_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ListenPortZero {
    /// Whether the build's environment states `listen-port-zero` (`WZ_POLICY_LISTEN_PORT_ZERO`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LISTEN_PORT_ZERO").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LISTEN_PORT_ZERO_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_LISTEN_PORT_ZERO_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ListenPortZero::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ListenPortZero>(ListenPortZero::DEFAULT as usize),
    "the default of listen-port-zero is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ListenPortZero {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ListenPortZero);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_listen_port_zero(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.listen_port_zero.get()
    }
}

/// How `reliable-gap-reconnect` is held: in no byte when its domain is one value.
type ReliableGapReconnectBound = Bound<ReliableGapReconnect, { ReliableGapReconnect::HELD }>;

impl PolicyValue for ReliableGapReconnect {
    const POLICY: &'static str = "reliable-gap-reconnect";
    const ALL: &'static [Self] = &[
        Self::Off,
        Self::UntilDeclarationsSynced,
        Self::Always,
        Self::UntilDeclarationsSyncedWhenBegun,
    ];
    const IDS: &'static [&'static str] = &[
        "off",
        "until-declarations-synced",
        "always",
        "until-declarations-synced-when-begun",
    ];
    const NAMES: &'static str =
        "reliable-gap-reconnect\0off\0until-declarations-synced\0always\0until-declarations-synced-when-begun";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_RELIABLE_GAP_RECONNECT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_RELIABLE_GAP_RECONNECT_ALLOWS_UNTIL_DECLARATIONS_SYNCED"),
            option_env!("WZ_POLICY_RELIABLE_GAP_RECONNECT_ALLOWS_ALWAYS"),
            option_env!(
                "WZ_POLICY_RELIABLE_GAP_RECONNECT_ALLOWS_UNTIL_DECLARATIONS_SYNCED_WHEN_BEGUN"
            ),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ReliableGapReconnect::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ReliableGapReconnect>(ReliableGapReconnect::DEFAULT as usize),
    "the default of reliable-gap-reconnect is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ReliableGapReconnect {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReliableGapReconnect);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reliable_gap_reconnect(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reliable_gap_reconnect.get()
    }
}

/// `entity-link-restriction` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityLinkRestriction {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl EntityLinkRestriction {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_ENTITY_LINK_RESTRICTION");
        policy_bool(stated, false)
    }
}

impl From<bool> for EntityLinkRestriction {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<EntityLinkRestriction> for bool {
    fn from(value: EntityLinkRestriction) -> Self {
        value.is_on()
    }
}

impl Default for EntityLinkRestriction {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `entity-link-restriction` is held: in no byte when its domain is one value.
type EntityLinkRestrictionBound = Bound<EntityLinkRestriction, { EntityLinkRestriction::HELD }>;

impl PolicyValue for EntityLinkRestriction {
    const POLICY: &'static str = "entity-link-restriction";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "entity-link-restriction\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_ENTITY_LINK_RESTRICTION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ENTITY_LINK_RESTRICTION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-switch-doors"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Entity;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl EntityLinkRestriction {
    /// The domain the build states of `entity-link-restriction`, read as though it carried
    /// `carries-switch-doors`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ENTITY_LINK_RESTRICTION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ENTITY_LINK_RESTRICTION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    EntityLinkRestriction::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<EntityLinkRestriction>(EntityLinkRestriction::DEFAULT as usize),
    "the default of entity-link-restriction is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-switch-doors")]
impl PolicyField for EntityLinkRestriction {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::EntityLinkRestriction);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_entity_link_restriction(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.entity_link_restriction.get()
    }
}

/// `targeted-query` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetedQuery {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TargetedQuery {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TARGETED_QUERY");
        policy_bool(stated, false)
    }
}

impl From<bool> for TargetedQuery {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TargetedQuery> for bool {
    fn from(value: TargetedQuery) -> Self {
        value.is_on()
    }
}

impl Default for TargetedQuery {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `targeted-query` is held: in no byte when its domain is one value.
type TargetedQueryBound = Bound<TargetedQuery, { TargetedQuery::HELD }>;

impl PolicyValue for TargetedQuery {
    const POLICY: &'static str = "targeted-query";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "targeted-query\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TARGETED_QUERY_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TARGETED_QUERY_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Message;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    TargetedQuery::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TargetedQuery>(TargetedQuery::DEFAULT as usize),
    "the default of targeted-query is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for TargetedQuery {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TargetedQuery);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_targeted_query(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.targeted_query.get()
    }
}

/// `targeted-publication` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetedPublication {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TargetedPublication {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TARGETED_PUBLICATION");
        policy_bool(stated, false)
    }
}

impl From<bool> for TargetedPublication {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TargetedPublication> for bool {
    fn from(value: TargetedPublication) -> Self {
        value.is_on()
    }
}

impl Default for TargetedPublication {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `targeted-publication` is held: in no byte when its domain is one value.
type TargetedPublicationBound = Bound<TargetedPublication, { TargetedPublication::HELD }>;

impl PolicyValue for TargetedPublication {
    const POLICY: &'static str = "targeted-publication";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "targeted-publication\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TARGETED_PUBLICATION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TARGETED_PUBLICATION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Message;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    TargetedPublication::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TargetedPublication>(TargetedPublication::DEFAULT as usize),
    "the default of targeted-publication is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for TargetedPublication {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TargetedPublication);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_targeted_publication(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.targeted_publication.get()
    }
}

/// `publisher-admission-retry` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublisherAdmissionRetry {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl PublisherAdmissionRetry {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_PUBLISHER_ADMISSION_RETRY");
        policy_bool(stated, false)
    }
}

impl From<bool> for PublisherAdmissionRetry {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<PublisherAdmissionRetry> for bool {
    fn from(value: PublisherAdmissionRetry) -> Self {
        value.is_on()
    }
}

impl Default for PublisherAdmissionRetry {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `publisher-admission-retry` is held: in no byte when its domain is one value.
type PublisherAdmissionRetryBound =
    Bound<PublisherAdmissionRetry, { PublisherAdmissionRetry::HELD }>;

impl PolicyValue for PublisherAdmissionRetry {
    const POLICY: &'static str = "publisher-admission-retry";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "publisher-admission-retry\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_PUBLISHER_ADMISSION_RETRY_ALLOWS_OFF"),
            option_env!("WZ_POLICY_PUBLISHER_ADMISSION_RETRY_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Message;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    PublisherAdmissionRetry::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<PublisherAdmissionRetry>(PublisherAdmissionRetry::DEFAULT as usize),
    "the default of publisher-admission-retry is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for PublisherAdmissionRetry {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::PublisherAdmissionRetry);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_publisher_admission_retry(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.publisher_admission_retry.get()
    }
}

/// `multi-route-atomic-tx` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiRouteAtomicTx {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl MultiRouteAtomicTx {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_MULTI_ROUTE_ATOMIC_TX");
        policy_bool(stated, false)
    }
}

impl From<bool> for MultiRouteAtomicTx {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<MultiRouteAtomicTx> for bool {
    fn from(value: MultiRouteAtomicTx) -> Self {
        value.is_on()
    }
}

impl Default for MultiRouteAtomicTx {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `multi-route-atomic-tx` is held: in no byte when its domain is one value.
type MultiRouteAtomicTxBound = Bound<MultiRouteAtomicTx, { MultiRouteAtomicTx::HELD }>;

impl PolicyValue for MultiRouteAtomicTx {
    const POLICY: &'static str = "multi-route-atomic-tx";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "multi-route-atomic-tx\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_MULTI_ROUTE_ATOMIC_TX_ALLOWS_OFF"),
            option_env!("WZ_POLICY_MULTI_ROUTE_ATOMIC_TX_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Message;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    MultiRouteAtomicTx::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<MultiRouteAtomicTx>(MultiRouteAtomicTx::DEFAULT as usize),
    "the default of multi-route-atomic-tx is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for MultiRouteAtomicTx {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::MultiRouteAtomicTx);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_multi_route_atomic_tx(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.multi_route_atomic_tx.get()
    }
}

/// `entity-timestamp-opt-in` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityTimestampOptIn {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl EntityTimestampOptIn {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_ENTITY_TIMESTAMP_OPT_IN");
        policy_bool(stated, false)
    }
}

impl From<bool> for EntityTimestampOptIn {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<EntityTimestampOptIn> for bool {
    fn from(value: EntityTimestampOptIn) -> Self {
        value.is_on()
    }
}

impl Default for EntityTimestampOptIn {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `entity-timestamp-opt-in` is held: in no byte when its domain is one value.
type EntityTimestampOptInBound = Bound<EntityTimestampOptIn, { EntityTimestampOptIn::HELD }>;

impl PolicyValue for EntityTimestampOptIn {
    const POLICY: &'static str = "entity-timestamp-opt-in";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "entity-timestamp-opt-in\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ENTITY_TIMESTAMP_OPT_IN_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ENTITY_TIMESTAMP_OPT_IN_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Entity;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    EntityTimestampOptIn::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<EntityTimestampOptIn>(EntityTimestampOptIn::DEFAULT as usize),
    "the default of entity-timestamp-opt-in is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for EntityTimestampOptIn {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::EntityTimestampOptIn);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_entity_timestamp_opt_in(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.entity_timestamp_opt_in.get()
    }
}

/// `reply-auto-timestamp` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyAutoTimestamp {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ReplyAutoTimestamp {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_REPLY_AUTO_TIMESTAMP");
        policy_bool(stated, false)
    }
}

impl From<bool> for ReplyAutoTimestamp {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ReplyAutoTimestamp> for bool {
    fn from(value: ReplyAutoTimestamp) -> Self {
        value.is_on()
    }
}

impl Default for ReplyAutoTimestamp {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `reply-auto-timestamp` is held: in no byte when its domain is one value.
type ReplyAutoTimestampBound = Bound<ReplyAutoTimestamp, { ReplyAutoTimestamp::HELD }>;

impl PolicyValue for ReplyAutoTimestamp {
    const POLICY: &'static str = "reply-auto-timestamp";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "reply-auto-timestamp\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPLY_AUTO_TIMESTAMP_ALLOWS_OFF"),
            option_env!("WZ_POLICY_REPLY_AUTO_TIMESTAMP_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Entity;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ReplyAutoTimestamp::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ReplyAutoTimestamp>(ReplyAutoTimestamp::DEFAULT as usize),
    "the default of reply-auto-timestamp is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ReplyAutoTimestamp {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReplyAutoTimestamp);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reply_auto_timestamp(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reply_auto_timestamp.get()
    }
}

/// How `subscriber-overload` is held: in no byte when its domain is one value.
type SubscriberOverloadBound = Bound<SubscriberOverload, { SubscriberOverload::HELD }>;

impl PolicyValue for SubscriberOverload {
    const POLICY: &'static str = "subscriber-overload";
    const ALL: &'static [Self] = &[Self::Block, Self::Reject, Self::KeepLatest];
    const IDS: &'static [&'static str] = &["block", "reject", "keep-latest"];
    const NAMES: &'static str = "subscriber-overload\0block\0reject\0keep-latest";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SUBSCRIBER_OVERLOAD_ALLOWS_BLOCK"),
            option_env!("WZ_POLICY_SUBSCRIBER_OVERLOAD_ALLOWS_REJECT"),
            option_env!("WZ_POLICY_SUBSCRIBER_OVERLOAD_ALLOWS_KEEP_LATEST"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Block,
    };
    const SCOPE: Scope = Scope::Entity;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    SubscriberOverload::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<SubscriberOverload>(SubscriberOverload::DEFAULT as usize),
    "the default of subscriber-overload is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for SubscriberOverload {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::SubscriberOverload);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_subscriber_overload(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.subscriber_overload.get()
    }
}

/// How `key-set` is held: in no byte when its domain is one value.
type KeySetBound = Bound<KeySet, { KeySet::HELD }>;

impl PolicyValue for KeySet {
    const POLICY: &'static str = "key-set";
    const ALL: &'static [Self] = &[Self::Open, Self::Closed];
    const IDS: &'static [&'static str] = &["open", "closed"];
    const NAMES: &'static str = "key-set\0open\0closed";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_KEY_SET_ALLOWS_OPEN"),
            option_env!("WZ_POLICY_KEY_SET_ALLOWS_CLOSED"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Open,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    KeySet::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<KeySet>(KeySet::DEFAULT as usize),
    "the default of key-set is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for KeySet {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::KeySet);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_key_set(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.key_set.get()
    }
}

/// How `sn-resolution` is held: in no byte when its domain is one value.
type SnResolutionBound = Bound<SnResolution, { SnResolution::HELD }>;

impl PolicyValue for SnResolution {
    const POLICY: &'static str = "sn-resolution";
    const ALL: &'static [Self] = &[Self::Bits32, Self::Bits8, Self::Bits16, Self::Bits64];
    const IDS: &'static [&'static str] = &["bits-32", "bits-8", "bits-16", "bits-64"];
    const NAMES: &'static str = "sn-resolution\0bits-32\0bits-8\0bits-16\0bits-64";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SN_RESOLUTION_ALLOWS_BITS_32"),
            option_env!("WZ_POLICY_SN_RESOLUTION_ALLOWS_BITS_8"),
            option_env!("WZ_POLICY_SN_RESOLUTION_ALLOWS_BITS_16"),
            option_env!("WZ_POLICY_SN_RESOLUTION_ALLOWS_BITS_64"),
        ],
        Self::DEFAULT.position(),
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Bits32,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Negotiated;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self.position()
    }
}

const _: () = assert!(
    SnResolution::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<SnResolution>(SnResolution::DEFAULT.position()),
    "the default of sn-resolution is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for SnResolution {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::SnResolution);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_sn_resolution(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.sn_resolution.get()
    }
}

/// How `join-sn-resolution` is held: in no byte when its domain is one value.
type JoinSnResolutionBound = Bound<JoinSnResolution, { JoinSnResolution::HELD }>;

impl PolicyValue for JoinSnResolution {
    const POLICY: &'static str = "join-sn-resolution";
    const ALL: &'static [Self] = &[Self::Own, Self::Default];
    const IDS: &'static [&'static str] = &["own", "default"];
    const NAMES: &'static str = "join-sn-resolution\0own\0default";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_OWN"),
            option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_DEFAULT"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_DEFAULT"),
        Self::Default as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_DEFAULT"),
        Self::Default as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Own,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl JoinSnResolution {
    /// The domain the build states of `join-sn-resolution`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_OWN"),
            option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_DEFAULT"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl JoinSnResolution {
    /// Whether the build's environment states `join-sn-resolution` (`WZ_POLICY_JOIN_SN_RESOLUTION`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_JOIN_SN_RESOLUTION").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Default,
            Original::Zenoh => Self::Default,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_DEFAULT"),
            Original::Zenoh => option_env!("WZ_POLICY_JOIN_SN_RESOLUTION_ALLOWS_DEFAULT"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    JoinSnResolution::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<JoinSnResolution>(JoinSnResolution::DEFAULT as usize),
    "the default of join-sn-resolution is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for JoinSnResolution {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::JoinSnResolution);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_join_sn_resolution(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.join_sn_resolution.get()
    }
}

/// How `open-initial-sn` is held: in no byte when its domain is one value.
type OpenInitialSnBound = Bound<OpenInitialSn, { OpenInitialSn::HELD }>;

impl PolicyValue for OpenInitialSn {
    const POLICY: &'static str = "open-initial-sn";
    const ALL: &'static [Self] = &[Self::Zero, Self::ZidHash];
    const IDS: &'static [&'static str] = &["zero", "zid-hash"];
    const NAMES: &'static str = "open-initial-sn\0zero\0zid-hash";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZERO"),
            option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZID_HASH"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZID_HASH"),
        Self::ZidHash as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZID_HASH"),
        Self::ZidHash as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Zero,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl OpenInitialSn {
    /// The domain the build states of `open-initial-sn`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZERO"),
            option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZID_HASH"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl OpenInitialSn {
    /// Whether the build's environment states `open-initial-sn` (`WZ_POLICY_OPEN_INITIAL_SN`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_OPEN_INITIAL_SN").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::ZidHash,
            Original::Zenoh => Self::ZidHash,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZID_HASH"),
            Original::Zenoh => option_env!("WZ_POLICY_OPEN_INITIAL_SN_ALLOWS_ZID_HASH"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    OpenInitialSn::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<OpenInitialSn>(OpenInitialSn::DEFAULT as usize),
    "the default of open-initial-sn is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for OpenInitialSn {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::OpenInitialSn);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_open_initial_sn(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.open_initial_sn.get()
    }
}

/// How `link-lease` is held: in no byte when its domain is one value.
type LinkLeaseBound = Bound<LinkLease, { LinkLease::HELD }>;

impl PolicyValue for LinkLease {
    const POLICY: &'static str = "link-lease";
    const ALL: &'static [Self] = &[Self::DiallerAdopts, Self::Peers];
    const IDS: &'static [&'static str] = &["dialler-adopts", "peers"];
    const NAMES: &'static str = "link-lease\0dialler-adopts\0peers";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_DIALLER_ADOPTS"),
            option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_PEERS"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_PEERS"),
        Self::Peers as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_PEERS"),
        Self::Peers as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::DiallerAdopts,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LinkLease {
    /// The domain the build states of `link-lease`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_DIALLER_ADOPTS"),
            option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_PEERS"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl LinkLease {
    /// Whether the build's environment states `link-lease` (`WZ_POLICY_LINK_LEASE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LINK_LEASE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Peers,
            Original::Zenoh => Self::Peers,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_PEERS"),
            Original::Zenoh => option_env!("WZ_POLICY_LINK_LEASE_ALLOWS_PEERS"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LinkLease::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LinkLease>(LinkLease::DEFAULT as usize),
    "the default of link-lease is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for LinkLease {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LinkLease);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_link_lease(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.link_lease.get()
    }
}

/// How `droppable` is held: in no byte when its domain is one value.
type DroppableBound = Bound<Droppable, { Droppable::HELD }>;

impl PolicyValue for Droppable {
    const POLICY: &'static str = "droppable";
    const ALL: &'static [Self] = &[Self::CongestionControl, Self::BestEffortOrDrop];
    const IDS: &'static [&'static str] = &["congestion-control", "best-effort-or-drop"];
    const NAMES: &'static str = "droppable\0congestion-control\0best-effort-or-drop";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_DROPPABLE_ALLOWS_CONGESTION_CONTROL"),
            option_env!("WZ_POLICY_DROPPABLE_ALLOWS_BEST_EFFORT_OR_DROP"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_DROPPABLE_ALLOWS_BEST_EFFORT_OR_DROP"),
        Self::BestEffortOrDrop as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_DROPPABLE_ALLOWS_BEST_EFFORT_OR_DROP"),
        Self::BestEffortOrDrop as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::CongestionControl,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl Droppable {
    /// The domain the build states of `droppable`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DROPPABLE_ALLOWS_CONGESTION_CONTROL"),
            option_env!("WZ_POLICY_DROPPABLE_ALLOWS_BEST_EFFORT_OR_DROP"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl Droppable {
    /// Whether the build's environment states `droppable` (`WZ_POLICY_DROPPABLE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_DROPPABLE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::BestEffortOrDrop,
            Original::Zenoh => Self::BestEffortOrDrop,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_DROPPABLE_ALLOWS_BEST_EFFORT_OR_DROP"),
            Original::Zenoh => option_env!("WZ_POLICY_DROPPABLE_ALLOWS_BEST_EFFORT_OR_DROP"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    Droppable::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<Droppable>(Droppable::DEFAULT as usize),
    "the default of droppable is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for Droppable {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::Droppable);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_droppable(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.droppable.get()
    }
}

/// How `supervision-after-expiry` is held: in no byte when its domain is one value.
type SupervisionAfterExpiryBound = Bound<SupervisionAfterExpiry, { SupervisionAfterExpiry::HELD }>;

impl PolicyValue for SupervisionAfterExpiry {
    const POLICY: &'static str = "supervision-after-expiry";
    const ALL: &'static [Self] = &[Self::Latch, Self::Rearm];
    const IDS: &'static [&'static str] = &["latch", "rearm"];
    const NAMES: &'static str = "supervision-after-expiry\0latch\0rearm";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SUPERVISION_AFTER_EXPIRY_ALLOWS_LATCH"),
            option_env!("WZ_POLICY_SUPERVISION_AFTER_EXPIRY_ALLOWS_REARM"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Latch,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    SupervisionAfterExpiry::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<SupervisionAfterExpiry>(SupervisionAfterExpiry::DEFAULT as usize),
    "the default of supervision-after-expiry is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for SupervisionAfterExpiry {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::SupervisionAfterExpiry);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_supervision_after_expiry(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.supervision_after_expiry.get()
    }
}

/// How `e2e-supervision-notify` is held: in no byte when its domain is one value.
type E2eSupervisionNotifyBound = Bound<E2eSupervisionNotify, { E2eSupervisionNotify::HELD }>;

impl PolicyValue for E2eSupervisionNotify {
    const POLICY: &'static str = "e2e-supervision-notify";
    const ALL: &'static [Self] = &[Self::StatusOnly, Self::LastValue];
    const IDS: &'static [&'static str] = &["status-only", "last-value"];
    const NAMES: &'static str = "e2e-supervision-notify\0status-only\0last-value";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_E2E_SUPERVISION_NOTIFY_ALLOWS_STATUS_ONLY"),
            option_env!("WZ_POLICY_E2E_SUPERVISION_NOTIFY_ALLOWS_LAST_VALUE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::StatusOnly,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    E2eSupervisionNotify::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<E2eSupervisionNotify>(E2eSupervisionNotify::DEFAULT as usize),
    "the default of e2e-supervision-notify is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for E2eSupervisionNotify {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::E2eSupervisionNotify);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_e2e_supervision_notify(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.e2e_supervision_notify.get()
    }
}

/// How `replay-reply-shape` is held: in no byte when its domain is one value.
type ReplayReplyShapeBound = Bound<ReplayReplyShape, { ReplayReplyShape::HELD }>;

impl PolicyValue for ReplayReplyShape {
    const POLICY: &'static str = "replay-reply-shape";
    const ALL: &'static [Self] = &[Self::FramePerSample, Self::Segmented];
    const IDS: &'static [&'static str] = &["frame-per-sample", "segmented"];
    const NAMES: &'static str = "replay-reply-shape\0frame-per-sample\0segmented";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPLAY_REPLY_SHAPE_ALLOWS_FRAME_PER_SAMPLE"),
            option_env!("WZ_POLICY_REPLAY_REPLY_SHAPE_ALLOWS_SEGMENTED"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::FramePerSample,
    };
    const SCOPE: Scope = Scope::Message;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ReplayReplyShape::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ReplayReplyShape>(ReplayReplyShape::DEFAULT as usize),
    "the default of replay-reply-shape is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ReplayReplyShape {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReplayReplyShape);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_replay_reply_shape(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.replay_reply_shape.get()
    }
}

/// `replay-serve-holds-sends` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayServeHoldsSends {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ReplayServeHoldsSends {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_REPLAY_SERVE_HOLDS_SENDS");
        policy_bool(stated, false)
    }
}

impl From<bool> for ReplayServeHoldsSends {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ReplayServeHoldsSends> for bool {
    fn from(value: ReplayServeHoldsSends) -> Self {
        value.is_on()
    }
}

impl Default for ReplayServeHoldsSends {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `replay-serve-holds-sends` is held: in no byte when its domain is one value.
type ReplayServeHoldsSendsBound = Bound<ReplayServeHoldsSends, { ReplayServeHoldsSends::HELD }>;

impl PolicyValue for ReplayServeHoldsSends {
    const POLICY: &'static str = "replay-serve-holds-sends";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "replay-serve-holds-sends\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPLAY_SERVE_HOLDS_SENDS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_REPLAY_SERVE_HOLDS_SENDS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Message;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ReplayServeHoldsSends::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ReplayServeHoldsSends>(ReplayServeHoldsSends::DEFAULT as usize),
    "the default of replay-serve-holds-sends is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ReplayServeHoldsSends {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReplayServeHoldsSends);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_replay_serve_holds_sends(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.replay_serve_holds_sends.get()
    }
}

/// How `replay-live-before-answer` is held: in no byte when its domain is one value.
type ReplayLiveBeforeAnswerBound = Bound<ReplayLiveBeforeAnswer, { ReplayLiveBeforeAnswer::HELD }>;

impl PolicyValue for ReplayLiveBeforeAnswer {
    const POLICY: &'static str = "replay-live-before-answer";
    const ALL: &'static [Self] = &[Self::Deliver, Self::HoldBack];
    const IDS: &'static [&'static str] = &["deliver", "hold-back"];
    const NAMES: &'static str = "replay-live-before-answer\0deliver\0hold-back";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPLAY_LIVE_BEFORE_ANSWER_ALLOWS_DELIVER"),
            option_env!("WZ_POLICY_REPLAY_LIVE_BEFORE_ANSWER_ALLOWS_HOLD_BACK"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Deliver,
    };
    const SCOPE: Scope = Scope::Message;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ReplayLiveBeforeAnswer::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ReplayLiveBeforeAnswer>(ReplayLiveBeforeAnswer::DEFAULT as usize),
    "the default of replay-live-before-answer is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ReplayLiveBeforeAnswer {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReplayLiveBeforeAnswer);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_replay_live_before_answer(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.replay_live_before_answer.get()
    }
}

/// How `event-ring-full` is held: in no byte when its domain is one value.
type EventRingFullBound = Bound<EventRingFull, { EventRingFull::HELD }>;

impl PolicyValue for EventRingFull {
    const POLICY: &'static str = "event-ring-full";
    const ALL: &'static [Self] = &[Self::OverwriteOldest, Self::DropNewest];
    const IDS: &'static [&'static str] = &["overwrite-oldest", "drop-newest"];
    const NAMES: &'static str = "event-ring-full\0overwrite-oldest\0drop-newest";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_EVENT_RING_FULL_ALLOWS_OVERWRITE_OLDEST"),
            option_env!("WZ_POLICY_EVENT_RING_FULL_ALLOWS_DROP_NEWEST"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::OverwriteOldest,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Quiescent;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = Some("after the consumer has read every record");

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    EventRingFull::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<EventRingFull>(EventRingFull::DEFAULT as usize),
    "the default of event-ring-full is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for EventRingFull {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::EventRingFull);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_event_ring_full(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.event_ring_full.get()
    }
}

/// How `clock-quality-stamping` is held: in no byte when its domain is one value.
type ClockQualityStampingBound = Bound<ClockQualityStamping, { ClockQualityStamping::HELD }>;

impl PolicyValue for ClockQualityStamping {
    const POLICY: &'static str = "clock-quality-stamping";
    const ALL: &'static [Self] = &[Self::Always, Self::TrustedOnly];
    const IDS: &'static [&'static str] = &["always", "trusted-only"];
    const NAMES: &'static str = "clock-quality-stamping\0always\0trusted-only";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CLOCK_QUALITY_STAMPING_ALLOWS_ALWAYS"),
            option_env!("WZ_POLICY_CLOCK_QUALITY_STAMPING_ALLOWS_TRUSTED_ONLY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Always,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ClockQualityStamping::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ClockQualityStamping>(ClockQualityStamping::DEFAULT as usize),
    "the default of clock-quality-stamping is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ClockQualityStamping {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ClockQualityStamping);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_clock_quality_stamping(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.clock_quality_stamping.get()
    }
}

/// How `routing-face-drive` is held: in no byte when its domain is one value.
type RoutingFaceDriveBound = Bound<RoutingFaceDrive, { RoutingFaceDrive::HELD }>;

impl PolicyValue for RoutingFaceDrive {
    const POLICY: &'static str = "routing-face-drive";
    const ALL: &'static [Self] = &[Self::TaskPerFace, Self::OneTask];
    const IDS: &'static [&'static str] = &["task-per-face", "one-task"];
    const NAMES: &'static str = "routing-face-drive\0task-per-face\0one-task";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ROUTING_FACE_DRIVE_ALLOWS_TASK_PER_FACE"),
            option_env!("WZ_POLICY_ROUTING_FACE_DRIVE_ALLOWS_ONE_TASK"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::TaskPerFace,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    RoutingFaceDrive::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<RoutingFaceDrive>(RoutingFaceDrive::DEFAULT as usize),
    "the default of routing-face-drive is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for RoutingFaceDrive {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::RoutingFaceDrive);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_routing_face_drive(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.routing_face_drive.get()
    }
}

/// How `routing-table-sharing` is held: in no byte when its domain is one value.
type RoutingTableSharingBound = Bound<RoutingTableSharing, { RoutingTableSharing::HELD }>;

impl PolicyValue for RoutingTableSharing {
    const POLICY: &'static str = "routing-table-sharing";
    const ALL: &'static [Self] = &[Self::Rwlock, Self::Snapshot];
    const IDS: &'static [&'static str] = &["rwlock", "snapshot"];
    const NAMES: &'static str = "routing-table-sharing\0rwlock\0snapshot";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ROUTING_TABLE_SHARING_ALLOWS_RWLOCK"),
            option_env!("WZ_POLICY_ROUTING_TABLE_SHARING_ALLOWS_SNAPSHOT"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Rwlock,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    RoutingTableSharing::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<RoutingTableSharing>(RoutingTableSharing::DEFAULT as usize),
    "the default of routing-table-sharing is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for RoutingTableSharing {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::RoutingTableSharing);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_routing_table_sharing(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.routing_table_sharing.get()
    }
}

/// How `reassembly-pool-overflow` is held: in no byte when its domain is one value.
type ReassemblyPoolOverflowBound = Bound<ReassemblyPoolOverflow, { ReassemblyPoolOverflow::HELD }>;

impl PolicyValue for ReassemblyPoolOverflow {
    const POLICY: &'static str = "reassembly-pool-overflow";
    const ALL: &'static [Self] = &[Self::Reject, Self::DiagnosticEvent, Self::OldestWins];
    const IDS: &'static [&'static str] = &["reject", "diagnostic-event", "oldest-wins"];
    const NAMES: &'static str = "reassembly-pool-overflow\0reject\0diagnostic-event\0oldest-wins";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REASSEMBLY_POOL_OVERFLOW_ALLOWS_REJECT"),
            option_env!("WZ_POLICY_REASSEMBLY_POOL_OVERFLOW_ALLOWS_DIAGNOSTIC_EVENT"),
            option_env!("WZ_POLICY_REASSEMBLY_POOL_OVERFLOW_ALLOWS_OLDEST_WINS"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Reject,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Live;
    const MUTABILITY: Mutability = Mutability::Hot;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ReassemblyPoolOverflow::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ReassemblyPoolOverflow>(ReassemblyPoolOverflow::DEFAULT as usize),
    "the default of reassembly-pool-overflow is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ReassemblyPoolOverflow {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReassemblyPoolOverflow);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reassembly_pool_overflow(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reassembly_pool_overflow.get()
    }
}

/// How `fragment-first-after-gap` is held: in no byte when its domain is one value.
type FragmentFirstAfterGapBound = Bound<FragmentFirstAfterGap, { FragmentFirstAfterGap::HELD }>;

impl PolicyValue for FragmentFirstAfterGap {
    const POLICY: &'static str = "fragment-first-after-gap";
    const ALL: &'static [Self] = &[Self::Drop, Self::Restart];
    const IDS: &'static [&'static str] = &["drop", "restart"];
    const NAMES: &'static str = "fragment-first-after-gap\0drop\0restart";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_DROP"),
            option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_RESTART"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_RESTART"),
        Self::Restart as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_RESTART"),
        Self::Restart as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Drop,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl FragmentFirstAfterGap {
    /// The domain the build states of `fragment-first-after-gap`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_DROP"),
            option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_RESTART"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl FragmentFirstAfterGap {
    /// Whether the build's environment states `fragment-first-after-gap` (`WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Restart,
            Original::Zenoh => Self::Restart,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_RESTART"),
            Original::Zenoh => option_env!("WZ_POLICY_FRAGMENT_FIRST_AFTER_GAP_ALLOWS_RESTART"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    FragmentFirstAfterGap::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<FragmentFirstAfterGap>(FragmentFirstAfterGap::DEFAULT as usize),
    "the default of fragment-first-after-gap is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for FragmentFirstAfterGap {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::FragmentFirstAfterGap);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_fragment_first_after_gap(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.fragment_first_after_gap.get()
    }
}

/// How `stale-sn-chain` is held: in no byte when its domain is one value.
type StaleSnChainBound = Bound<StaleSnChain, { StaleSnChain::HELD }>;

impl PolicyValue for StaleSnChain {
    const POLICY: &'static str = "stale-sn-chain";
    const ALL: &'static [Self] = &[Self::End, Self::Keep];
    const IDS: &'static [&'static str] = &["end", "keep"];
    const NAMES: &'static str = "stale-sn-chain\0end\0keep";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_END"),
            option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_KEEP"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_KEEP"),
        Self::Keep as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_KEEP"),
        Self::Keep as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::End,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl StaleSnChain {
    /// The domain the build states of `stale-sn-chain`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_END"),
            option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_KEEP"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl StaleSnChain {
    /// Whether the build's environment states `stale-sn-chain` (`WZ_POLICY_STALE_SN_CHAIN`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_STALE_SN_CHAIN").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Keep,
            Original::Zenoh => Self::Keep,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_KEEP"),
            Original::Zenoh => option_env!("WZ_POLICY_STALE_SN_CHAIN_ALLOWS_KEEP"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    StaleSnChain::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<StaleSnChain>(StaleSnChain::DEFAULT as usize),
    "the default of stale-sn-chain is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for StaleSnChain {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::StaleSnChain);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_stale_sn_chain(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.stale_sn_chain.get()
    }
}

/// How `link-tie-order` is held: in no byte when its domain is one value.
type LinkTieOrderBound = Bound<LinkTieOrder, { LinkTieOrder::HELD }>;

impl PolicyValue for LinkTieOrder {
    const POLICY: &'static str = "link-tie-order";
    const ALL: &'static [Self] = &[Self::ZidNumber, Self::Package];
    const IDS: &'static [&'static str] = &["zid-number", "package"];
    const NAMES: &'static str = "link-tie-order\0zid-number\0package";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LINK_TIE_ORDER_ALLOWS_ZID_NUMBER"),
            option_env!("WZ_POLICY_LINK_TIE_ORDER_ALLOWS_PACKAGE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .only_if_asked(
        option_env!("WZ_POLICY_LINK_TIE_ORDER_ALLOWS_PACKAGE"),
        Self::Package as usize,
        Self::DEFAULT as usize,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::ZidNumber,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    LinkTieOrder::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LinkTieOrder>(LinkTieOrder::DEFAULT as usize),
    "the default of link-tie-order is outside its WZ_POLICY_*_ALLOWS_*"
);

const _: () = assert!(
    crate::policy_binding::package_answers::<LinkTieOrder>(
        LinkTieOrder::Package as usize,
        <wz_package_slot::Selected as wz_package_face::Package>::ZID_ORDER.is_some(),
    ),
    "link-tie-order allows `package`, and the package crate of this build states no ZID_ORDER"
);

impl PolicyField for LinkTieOrder {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LinkTieOrder);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_link_tie_order(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.link_tie_order.get()
    }
}

/// How `crossing-links` is held: in no byte when its domain is one value.
type CrossingLinksBound = Bound<CrossingLinks, { CrossingLinks::HELD }>;

impl PolicyValue for CrossingLinks {
    const POLICY: &'static str = "crossing-links";
    const ALL: &'static [Self] = &[Self::TieByZid, Self::KeepEach];
    const IDS: &'static [&'static str] = &["tie-by-zid", "keep-each"];
    const NAMES: &'static str = "crossing-links\0tie-by-zid\0keep-each";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CROSSING_LINKS_ALLOWS_TIE_BY_ZID"),
            option_env!("WZ_POLICY_CROSSING_LINKS_ALLOWS_KEEP_EACH"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_CROSSING_LINKS_ALLOWS_TIE_BY_ZID"),
        Self::TieByZid as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_CROSSING_LINKS_ALLOWS_TIE_BY_ZID"),
        Self::TieByZid as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::KeepEach,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl CrossingLinks {
    /// Whether the build's environment states `crossing-links` (`WZ_POLICY_CROSSING_LINKS`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_CROSSING_LINKS").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::TieByZid,
            Original::Zenoh => Self::TieByZid,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_CROSSING_LINKS_ALLOWS_TIE_BY_ZID"),
            Original::Zenoh => option_env!("WZ_POLICY_CROSSING_LINKS_ALLOWS_TIE_BY_ZID"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    CrossingLinks::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<CrossingLinks>(CrossingLinks::DEFAULT as usize),
    "the default of crossing-links is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for CrossingLinks {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::CrossingLinks);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_crossing_links(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.crossing_links.get()
    }
}

/// How `query-unanswerable-final` is held: in no byte when its domain is one value.
type QueryUnanswerableFinalBound = Bound<QueryUnanswerableFinal, { QueryUnanswerableFinal::HELD }>;

impl PolicyValue for QueryUnanswerableFinal {
    const POLICY: &'static str = "query-unanswerable-final";
    const ALL: &'static [Self] = &[Self::None, Self::EmptyFinal];
    const IDS: &'static [&'static str] = &["none", "empty-final"];
    const NAMES: &'static str = "query-unanswerable-final\0none\0empty-final";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_QUERY_UNANSWERABLE_FINAL_ALLOWS_NONE"),
            option_env!("WZ_POLICY_QUERY_UNANSWERABLE_FINAL_ALLOWS_EMPTY_FINAL"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::None,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    QueryUnanswerableFinal::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<QueryUnanswerableFinal>(QueryUnanswerableFinal::DEFAULT as usize),
    "the default of query-unanswerable-final is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for QueryUnanswerableFinal {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::QueryUnanswerableFinal);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_query_unanswerable_final(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.query_unanswerable_final.get()
    }
}

/// How `zid-derivation` is held: in no byte when its domain is one value.
type ZidDerivationBound = Bound<ZidDerivation, { ZidDerivation::HELD }>;

impl PolicyValue for ZidDerivation {
    const POLICY: &'static str = "zid-derivation";
    const ALL: &'static [Self] = &[Self::Random, Self::AddressPorts];
    const IDS: &'static [&'static str] = &["random", "address-ports"];
    const NAMES: &'static str = "zid-derivation\0random\0address-ports";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ZID_DERIVATION_ALLOWS_RANDOM"),
            option_env!("WZ_POLICY_ZID_DERIVATION_ALLOWS_ADDRESS_PORTS"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Random,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    ZidDerivation::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ZidDerivation>(ZidDerivation::DEFAULT as usize),
    "the default of zid-derivation is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ZidDerivation {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ZidDerivation);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_zid_derivation(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.zid_derivation.get()
    }
}

/// How `handshake-stray-message` is held: in no byte when its domain is one value.
type HandshakeStrayMessageBound = Bound<HandshakeStrayMessage, { HandshakeStrayMessage::HELD }>;

impl PolicyValue for HandshakeStrayMessage {
    const POLICY: &'static str = "handshake-stray-message";
    const ALL: &'static [Self] = &[Self::Fail, Self::Ignore, Self::IgnoreAndReplay];
    const IDS: &'static [&'static str] = &["fail", "ignore", "ignore-and-replay"];
    const NAMES: &'static str = "handshake-stray-message\0fail\0ignore\0ignore-and-replay";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_HANDSHAKE_STRAY_MESSAGE_ALLOWS_FAIL"),
            option_env!("WZ_POLICY_HANDSHAKE_STRAY_MESSAGE_ALLOWS_IGNORE"),
            option_env!("WZ_POLICY_HANDSHAKE_STRAY_MESSAGE_ALLOWS_IGNORE_AND_REPLAY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Fail,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    HandshakeStrayMessage::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<HandshakeStrayMessage>(HandshakeStrayMessage::DEFAULT as usize),
    "the default of handshake-stray-message is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for HandshakeStrayMessage {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::HandshakeStrayMessage);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_handshake_stray_message(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.handshake_stray_message.get()
    }
}

/// How `handshake-cookie` is held: in no byte when its domain is one value.
type HandshakeCookieBound = Bound<HandshakeCookie, { HandshakeCookie::HELD }>;

impl PolicyValue for HandshakeCookie {
    const POLICY: &'static str = "handshake-cookie";
    const ALL: &'static [Self] = &[Self::Stateless, Self::Fixed, Self::Unchecked];
    const IDS: &'static [&'static str] = &["stateless", "fixed", "unchecked"];
    const NAMES: &'static str = "handshake-cookie\0stateless\0fixed\0unchecked";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_HANDSHAKE_COOKIE_ALLOWS_STATELESS"),
            option_env!("WZ_POLICY_HANDSHAKE_COOKIE_ALLOWS_FIXED"),
            option_env!("WZ_POLICY_HANDSHAKE_COOKIE_ALLOWS_UNCHECKED"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_HANDSHAKE_COOKIE_ALLOWS_STATELESS"),
        Self::Stateless as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_HANDSHAKE_COOKIE_ALLOWS_STATELESS"),
        Self::Stateless as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Unchecked,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl HandshakeCookie {
    /// Whether the build's environment states `handshake-cookie` (`WZ_POLICY_HANDSHAKE_COOKIE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_HANDSHAKE_COOKIE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Stateless,
            Original::Zenoh => Self::Stateless,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_HANDSHAKE_COOKIE_ALLOWS_STATELESS"),
            Original::Zenoh => option_env!("WZ_POLICY_HANDSHAKE_COOKIE_ALLOWS_STATELESS"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    HandshakeCookie::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<HandshakeCookie>(HandshakeCookie::DEFAULT as usize),
    "the default of handshake-cookie is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for HandshakeCookie {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::HandshakeCookie);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_handshake_cookie(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.handshake_cookie.get()
    }
}

/// How `key-wire-form` is held: in no byte when its domain is one value.
type KeyWireFormBound = Bound<KeyWireForm, { KeyWireForm::HELD }>;

impl PolicyValue for KeyWireForm {
    const POLICY: &'static str = "key-wire-form";
    const ALL: &'static [Self] = &[Self::Declared, Self::Shared, Self::Literal, Self::OnUse];
    const IDS: &'static [&'static str] = &["declared", "shared", "literal", "on-use"];
    const NAMES: &'static str = "key-wire-form\0declared\0shared\0literal\0on-use";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_KEY_WIRE_FORM_ALLOWS_DECLARED"),
            option_env!("WZ_POLICY_KEY_WIRE_FORM_ALLOWS_SHARED"),
            option_env!("WZ_POLICY_KEY_WIRE_FORM_ALLOWS_LITERAL"),
            option_env!("WZ_POLICY_KEY_WIRE_FORM_ALLOWS_ON_USE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Declared,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    KeyWireForm::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<KeyWireForm>(KeyWireForm::DEFAULT as usize),
    "the default of key-wire-form is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for KeyWireForm {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::KeyWireForm);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_key_wire_form(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.key_wire_form.get()
    }
}

/// How `declaration-sync-timeout` is held: in no byte when its domain is one value.
type DeclarationSyncTimeoutBound = Bound<DeclarationSyncTimeout, { DeclarationSyncTimeout::HELD }>;

impl PolicyValue for DeclarationSyncTimeout {
    const POLICY: &'static str = "declaration-sync-timeout";
    const ALL: &'static [Self] = &[Self::GiveUpInterest, Self::LoseLink];
    const IDS: &'static [&'static str] = &["give-up-interest", "lose-link"];
    const NAMES: &'static str = "declaration-sync-timeout\0give-up-interest\0lose-link";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_DECLARATION_SYNC_TIMEOUT_ALLOWS_GIVE_UP_INTEREST"),
            option_env!("WZ_POLICY_DECLARATION_SYNC_TIMEOUT_ALLOWS_LOSE_LINK"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-declaration-sync-lose-link"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::GiveUpInterest,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl DeclarationSyncTimeout {
    /// The domain the build states of `declaration-sync-timeout`, read as though it carried
    /// `carries-declaration-sync-lose-link`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DECLARATION_SYNC_TIMEOUT_ALLOWS_GIVE_UP_INTEREST"),
            option_env!("WZ_POLICY_DECLARATION_SYNC_TIMEOUT_ALLOWS_LOSE_LINK"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    DeclarationSyncTimeout::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<DeclarationSyncTimeout>(DeclarationSyncTimeout::DEFAULT as usize),
    "the default of declaration-sync-timeout is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-declaration-sync-lose-link")]
impl PolicyField for DeclarationSyncTimeout {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DeclarationSyncTimeout);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_declaration_sync_timeout(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.declaration_sync_timeout.get()
    }
}

/// How `key-declaration-demand` is held: in no byte when its domain is one value.
type KeyDeclarationDemandBound = Bound<KeyDeclarationDemand, { KeyDeclarationDemand::HELD }>;

impl PolicyValue for KeyDeclarationDemand {
    const POLICY: &'static str = "key-declaration-demand";
    const ALL: &'static [Self] = &[Self::EveryLink, Self::SouthOnInterest];
    const IDS: &'static [&'static str] = &["every-link", "south-on-interest"];
    const NAMES: &'static str = "key-declaration-demand\0every-link\0south-on-interest";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_EVERY_LINK"),
            option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_SOUTH_ON_INTEREST"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-keyexpr-declare-on-interest"),
    )
    .keeping(
        option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_SOUTH_ON_INTEREST"),
        Self::SouthOnInterest as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-keyexpr-declare-on-interest"),
    )
    .keeping(
        option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_SOUTH_ON_INTEREST"),
        Self::SouthOnInterest as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-keyexpr-declare-on-interest"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::EveryLink,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl KeyDeclarationDemand {
    /// The domain the build states of `key-declaration-demand`, read as though it carried
    /// `carries-keyexpr-declare-on-interest`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_EVERY_LINK"),
            option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_SOUTH_ON_INTEREST"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl KeyDeclarationDemand {
    /// Whether the build's environment states `key-declaration-demand` (`WZ_POLICY_KEY_DECLARATION_DEMAND`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::SouthOnInterest,
            Original::Zenoh => Self::SouthOnInterest,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => {
                option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_SOUTH_ON_INTEREST")
            }
            Original::Zenoh => {
                option_env!("WZ_POLICY_KEY_DECLARATION_DEMAND_ALLOWS_SOUTH_ON_INTEREST")
            }
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    KeyDeclarationDemand::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<KeyDeclarationDemand>(KeyDeclarationDemand::DEFAULT as usize),
    "the default of key-declaration-demand is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-keyexpr-declare-on-interest")]
impl PolicyField for KeyDeclarationDemand {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::KeyDeclarationDemand);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_key_declaration_demand(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.key_declaration_demand.get()
    }
}

/// How `held-publish-drop` is held: in no byte when its domain is one value.
type HeldPublishDropBound = Bound<HeldPublishDrop, { HeldPublishDrop::HELD }>;

impl PolicyValue for HeldPublishDrop {
    const POLICY: &'static str = "held-publish-drop";
    const ALL: &'static [Self] = &[Self::HeldFaces, Self::EveryFace];
    const IDS: &'static [&'static str] = &["held-faces", "every-face"];
    const NAMES: &'static str = "held-publish-drop\0held-faces\0every-face";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_HELD_PUBLISH_DROP_ALLOWS_HELD_FACES"),
            option_env!("WZ_POLICY_HELD_PUBLISH_DROP_ALLOWS_EVERY_FACE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_HELD_PUBLISH_DROP_ALLOWS_HELD_FACES"),
        Self::HeldFaces as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_HELD_PUBLISH_DROP_ALLOWS_HELD_FACES"),
        Self::HeldFaces as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::EveryFace,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl HeldPublishDrop {
    /// Whether the build's environment states `held-publish-drop` (`WZ_POLICY_HELD_PUBLISH_DROP`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_HELD_PUBLISH_DROP").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::HeldFaces,
            Original::Zenoh => Self::HeldFaces,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_HELD_PUBLISH_DROP_ALLOWS_HELD_FACES"),
            Original::Zenoh => option_env!("WZ_POLICY_HELD_PUBLISH_DROP_ALLOWS_HELD_FACES"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    HeldPublishDrop::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<HeldPublishDrop>(HeldPublishDrop::DEFAULT as usize),
    "the default of held-publish-drop is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for HeldPublishDrop {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::HeldPublishDrop);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_held_publish_drop(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.held_publish_drop.get()
    }
}

/// How `write-filter-scope` is held: in no byte when its domain is one value.
type WriteFilterScopeBound = Bound<WriteFilterScope, { WriteFilterScope::HELD }>;

impl PolicyValue for WriteFilterScope {
    const POLICY: &'static str = "write-filter-scope";
    const ALL: &'static [Self] = &[Self::Session, Self::Link, Self::Off];
    const IDS: &'static [&'static str] = &["session", "link", "off"];
    const NAMES: &'static str = "write-filter-scope\0session\0link\0off";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_WRITE_FILTER_SCOPE_ALLOWS_SESSION"),
            option_env!("WZ_POLICY_WRITE_FILTER_SCOPE_ALLOWS_LINK"),
            option_env!("WZ_POLICY_WRITE_FILTER_SCOPE_ALLOWS_OFF"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Session,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    WriteFilterScope::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<WriteFilterScope>(WriteFilterScope::DEFAULT as usize),
    "the default of write-filter-scope is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for WriteFilterScope {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::WriteFilterScope);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_write_filter_scope(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.write_filter_scope.get()
    }
}

/// `querier-matching-includes` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuerierMatchingIncludes {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl QuerierMatchingIncludes {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES");
        policy_bool(stated, false)
    }
}

impl From<bool> for QuerierMatchingIncludes {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<QuerierMatchingIncludes> for bool {
    fn from(value: QuerierMatchingIncludes) -> Self {
        value.is_on()
    }
}

impl Default for QuerierMatchingIncludes {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `querier-matching-includes` is held: in no byte when its domain is one value.
type QuerierMatchingIncludesBound =
    Bound<QuerierMatchingIncludes, { QuerierMatchingIncludes::HELD }>;

impl PolicyValue for QuerierMatchingIncludes {
    const POLICY: &'static str = "querier-matching-includes";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "querier-matching-includes\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES_ALLOWS_OFF"),
            option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl QuerierMatchingIncludes {
    /// Whether the build's environment states `querier-matching-includes` (`WZ_POLICY_QUERIER_MATCHING_INCLUDES`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_QUERIER_MATCHING_INCLUDES_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    QuerierMatchingIncludes::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<QuerierMatchingIncludes>(QuerierMatchingIncludes::DEFAULT as usize),
    "the default of querier-matching-includes is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for QuerierMatchingIncludes {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::QuerierMatchingIncludes);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_querier_matching_includes(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.querier_matching_includes.get()
    }
}

/// How `aggregate-filter-match` is held: in no byte when its domain is one value.
type AggregateFilterMatchBound = Bound<AggregateFilterMatch, { AggregateFilterMatch::HELD }>;

impl PolicyValue for AggregateFilterMatch {
    const POLICY: &'static str = "aggregate-filter-match";
    const ALL: &'static [Self] = &[Self::Intersects, Self::Equals];
    const IDS: &'static [&'static str] = &["intersects", "equals"];
    const NAMES: &'static str = "aggregate-filter-match\0intersects\0equals";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH_ALLOWS_INTERSECTS"),
            option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH_ALLOWS_EQUALS"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH_ALLOWS_INTERSECTS"),
        Self::Intersects as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH_ALLOWS_INTERSECTS"),
        Self::Intersects as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Equals,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl AggregateFilterMatch {
    /// Whether the build's environment states `aggregate-filter-match` (`WZ_POLICY_AGGREGATE_FILTER_MATCH`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Intersects,
            Original::Zenoh => Self::Intersects,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH_ALLOWS_INTERSECTS"),
            Original::Zenoh => option_env!("WZ_POLICY_AGGREGATE_FILTER_MATCH_ALLOWS_INTERSECTS"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    AggregateFilterMatch::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<AggregateFilterMatch>(AggregateFilterMatch::DEFAULT as usize),
    "the default of aggregate-filter-match is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for AggregateFilterMatch {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::AggregateFilterMatch);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_aggregate_filter_match(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.aggregate_filter_match.get()
    }
}

/// `multicast-declarations` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MulticastDeclarations {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl MulticastDeclarations {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_MULTICAST_DECLARATIONS");
        policy_bool(stated, false)
    }
}

impl From<bool> for MulticastDeclarations {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<MulticastDeclarations> for bool {
    fn from(value: MulticastDeclarations) -> Self {
        value.is_on()
    }
}

impl Default for MulticastDeclarations {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `multicast-declarations` is held: in no byte when its domain is one value.
type MulticastDeclarationsBound = Bound<MulticastDeclarations, { MulticastDeclarations::HELD }>;

impl PolicyValue for MulticastDeclarations {
    const POLICY: &'static str = "multicast-declarations";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "multicast-declarations\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_MULTICAST_DECLARATIONS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_MULTICAST_DECLARATIONS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-multicast-declarations"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl MulticastDeclarations {
    /// The domain the build states of `multicast-declarations`, read as though it carried
    /// `carries-multicast-declarations`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_MULTICAST_DECLARATIONS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_MULTICAST_DECLARATIONS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    MulticastDeclarations::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<MulticastDeclarations>(MulticastDeclarations::DEFAULT as usize),
    "the default of multicast-declarations is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-multicast-declarations")]
impl PolicyField for MulticastDeclarations {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::MulticastDeclarations);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_multicast_declarations(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.multicast_declarations.get()
    }
}

/// `local-subscriber` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalSubscriber {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl LocalSubscriber {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_LOCAL_SUBSCRIBER");
        policy_bool(stated, false)
    }
}

impl From<bool> for LocalSubscriber {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<LocalSubscriber> for bool {
    fn from(value: LocalSubscriber) -> Self {
        value.is_on()
    }
}

impl Default for LocalSubscriber {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `local-subscriber` is held: in no byte when its domain is one value.
type LocalSubscriberBound = Bound<LocalSubscriber, { LocalSubscriber::HELD }>;

impl PolicyValue for LocalSubscriber {
    const POLICY: &'static str = "local-subscriber";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "local-subscriber\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-local-subscriber"),
    )
    .keeping(
        option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-local-subscriber"),
    )
    .keeping(
        option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-local-subscriber"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LocalSubscriber {
    /// The domain the build states of `local-subscriber`, read as though it carried
    /// `carries-local-subscriber`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl LocalSubscriber {
    /// Whether the build's environment states `local-subscriber` (`WZ_POLICY_LOCAL_SUBSCRIBER`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LOCAL_SUBSCRIBER").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_LOCAL_SUBSCRIBER_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LocalSubscriber::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<LocalSubscriber>(LocalSubscriber::DEFAULT as usize),
    "the default of local-subscriber is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-local-subscriber")]
impl PolicyField for LocalSubscriber {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LocalSubscriber);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_local_subscriber(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.local_subscriber.get()
    }
}

/// `local-queryable` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalQueryable {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl LocalQueryable {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_LOCAL_QUERYABLE");
        policy_bool(stated, false)
    }
}

impl From<bool> for LocalQueryable {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<LocalQueryable> for bool {
    fn from(value: LocalQueryable) -> Self {
        value.is_on()
    }
}

impl Default for LocalQueryable {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `local-queryable` is held: in no byte when its domain is one value.
type LocalQueryableBound = Bound<LocalQueryable, { LocalQueryable::HELD }>;

impl PolicyValue for LocalQueryable {
    const POLICY: &'static str = "local-queryable";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "local-queryable\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-local-queryable"),
    )
    .keeping(
        option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-local-queryable"),
    )
    .keeping(
        option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-local-queryable"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LocalQueryable {
    /// The domain the build states of `local-queryable`, read as though it carried
    /// `carries-local-queryable`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl LocalQueryable {
    /// Whether the build's environment states `local-queryable` (`WZ_POLICY_LOCAL_QUERYABLE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LOCAL_QUERYABLE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_LOCAL_QUERYABLE_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LocalQueryable::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<LocalQueryable>(LocalQueryable::DEFAULT as usize),
    "the default of local-queryable is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-local-queryable")]
impl PolicyField for LocalQueryable {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LocalQueryable);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_local_queryable(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.local_queryable.get()
    }
}

/// `advanced-source-retention` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvancedSourceRetention {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl AdvancedSourceRetention {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_ADVANCED_SOURCE_RETENTION");
        policy_bool(stated, false)
    }
}

impl From<bool> for AdvancedSourceRetention {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<AdvancedSourceRetention> for bool {
    fn from(value: AdvancedSourceRetention) -> Self {
        value.is_on()
    }
}

impl Default for AdvancedSourceRetention {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `advanced-source-retention` is held: in no byte when its domain is one value.
type AdvancedSourceRetentionBound =
    Bound<AdvancedSourceRetention, { AdvancedSourceRetention::HELD }>;

impl PolicyValue for AdvancedSourceRetention {
    const POLICY: &'static str = "advanced-source-retention";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "advanced-source-retention\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_ADVANCED_SOURCE_RETENTION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ADVANCED_SOURCE_RETENTION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-advanced-source-retention"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl AdvancedSourceRetention {
    /// The domain the build states of `advanced-source-retention`, read as though it carried
    /// `carries-advanced-source-retention`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ADVANCED_SOURCE_RETENTION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ADVANCED_SOURCE_RETENTION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    AdvancedSourceRetention::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<AdvancedSourceRetention>(AdvancedSourceRetention::DEFAULT as usize),
    "the default of advanced-source-retention is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-advanced-source-retention")]
impl PolicyField for AdvancedSourceRetention {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::AdvancedSourceRetention);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_advanced_source_retention(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.advanced_source_retention.get()
    }
}

/// `advanced-node-clock` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvancedNodeClock {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl AdvancedNodeClock {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_ADVANCED_NODE_CLOCK");
        policy_bool(stated, false)
    }
}

impl From<bool> for AdvancedNodeClock {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<AdvancedNodeClock> for bool {
    fn from(value: AdvancedNodeClock) -> Self {
        value.is_on()
    }
}

impl Default for AdvancedNodeClock {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `advanced-node-clock` is held: in no byte when its domain is one value.
type AdvancedNodeClockBound = Bound<AdvancedNodeClock, { AdvancedNodeClock::HELD }>;

impl PolicyValue for AdvancedNodeClock {
    const POLICY: &'static str = "advanced-node-clock";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "advanced-node-clock\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_ADVANCED_NODE_CLOCK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ADVANCED_NODE_CLOCK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-advanced-node-clock"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl AdvancedNodeClock {
    /// The domain the build states of `advanced-node-clock`, read as though it carried
    /// `carries-advanced-node-clock`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ADVANCED_NODE_CLOCK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ADVANCED_NODE_CLOCK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    AdvancedNodeClock::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<AdvancedNodeClock>(AdvancedNodeClock::DEFAULT as usize),
    "the default of advanced-node-clock is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-advanced-node-clock")]
impl PolicyField for AdvancedNodeClock {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::AdvancedNodeClock);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_advanced_node_clock(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.advanced_node_clock.get()
    }
}

/// `advanced-time-grammar` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvancedTimeGrammar {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl AdvancedTimeGrammar {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_ADVANCED_TIME_GRAMMAR");
        policy_bool(stated, false)
    }
}

impl From<bool> for AdvancedTimeGrammar {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<AdvancedTimeGrammar> for bool {
    fn from(value: AdvancedTimeGrammar) -> Self {
        value.is_on()
    }
}

impl Default for AdvancedTimeGrammar {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `advanced-time-grammar` is held: in no byte when its domain is one value.
type AdvancedTimeGrammarBound = Bound<AdvancedTimeGrammar, { AdvancedTimeGrammar::HELD }>;

impl PolicyValue for AdvancedTimeGrammar {
    const POLICY: &'static str = "advanced-time-grammar";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "advanced-time-grammar\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_ADVANCED_TIME_GRAMMAR_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ADVANCED_TIME_GRAMMAR_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-advanced-time-grammar"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl AdvancedTimeGrammar {
    /// The domain the build states of `advanced-time-grammar`, read as though it carried
    /// `carries-advanced-time-grammar`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ADVANCED_TIME_GRAMMAR_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ADVANCED_TIME_GRAMMAR_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    AdvancedTimeGrammar::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<AdvancedTimeGrammar>(AdvancedTimeGrammar::DEFAULT as usize),
    "the default of advanced-time-grammar is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-advanced-time-grammar")]
impl PolicyField for AdvancedTimeGrammar {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::AdvancedTimeGrammar);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_advanced_time_grammar(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.advanced_time_grammar.get()
    }
}

/// `scout-group-socket` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutGroupSocket {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ScoutGroupSocket {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_SCOUT_GROUP_SOCKET");
        policy_bool(stated, false)
    }
}

impl From<bool> for ScoutGroupSocket {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ScoutGroupSocket> for bool {
    fn from(value: ScoutGroupSocket) -> Self {
        value.is_on()
    }
}

impl Default for ScoutGroupSocket {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `scout-group-socket` is held: in no byte when its domain is one value.
type ScoutGroupSocketBound = Bound<ScoutGroupSocket, { ScoutGroupSocket::HELD }>;

impl PolicyValue for ScoutGroupSocket {
    const POLICY: &'static str = "scout-group-socket";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "scout-group-socket\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_SCOUT_GROUP_SOCKET_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUT_GROUP_SOCKET_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-scout-group-socket"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ScoutGroupSocket {
    /// The domain the build states of `scout-group-socket`, read as though it carried
    /// `carries-scout-group-socket`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SCOUT_GROUP_SOCKET_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUT_GROUP_SOCKET_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    ScoutGroupSocket::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ScoutGroupSocket>(ScoutGroupSocket::DEFAULT as usize),
    "the default of scout-group-socket is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-scout-group-socket")]
impl PolicyField for ScoutGroupSocket {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ScoutGroupSocket);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_scout_group_socket(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.scout_group_socket.get()
    }
}

/// `scout-wildcard-ask` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutWildcardAsk {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ScoutWildcardAsk {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK");
        policy_bool(stated, false)
    }
}

impl From<bool> for ScoutWildcardAsk {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ScoutWildcardAsk> for bool {
    fn from(value: ScoutWildcardAsk) -> Self {
        value.is_on()
    }
}

impl Default for ScoutWildcardAsk {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `scout-wildcard-ask` is held: in no byte when its domain is one value.
type ScoutWildcardAskBound = Bound<ScoutWildcardAsk, { ScoutWildcardAsk::HELD }>;

impl PolicyValue for ScoutWildcardAsk {
    const POLICY: &'static str = "scout-wildcard-ask";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "scout-wildcard-ask\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-scout-wildcard-ask"),
    )
    .keeping(
        option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-scout-wildcard-ask"),
    )
    .keeping(
        option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-scout-wildcard-ask"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ScoutWildcardAsk {
    /// The domain the build states of `scout-wildcard-ask`, read as though it carried
    /// `carries-scout-wildcard-ask`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ScoutWildcardAsk {
    /// Whether the build's environment states `scout-wildcard-ask` (`WZ_POLICY_SCOUT_WILDCARD_ASK`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_SCOUT_WILDCARD_ASK_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ScoutWildcardAsk::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ScoutWildcardAsk>(ScoutWildcardAsk::DEFAULT as usize),
    "the default of scout-wildcard-ask is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-scout-wildcard-ask")]
impl PolicyField for ScoutWildcardAsk {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ScoutWildcardAsk);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_scout_wildcard_ask(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.scout_wildcard_ask.get()
    }
}

/// `scout-multicast-interfaces` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutMulticastInterfaces {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ScoutMulticastInterfaces {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES");
        policy_bool(stated, false)
    }
}

impl From<bool> for ScoutMulticastInterfaces {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ScoutMulticastInterfaces> for bool {
    fn from(value: ScoutMulticastInterfaces) -> Self {
        value.is_on()
    }
}

impl Default for ScoutMulticastInterfaces {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `scout-multicast-interfaces` is held: in no byte when its domain is one value.
type ScoutMulticastInterfacesBound =
    Bound<ScoutMulticastInterfaces, { ScoutMulticastInterfaces::HELD }>;

impl PolicyValue for ScoutMulticastInterfaces {
    const POLICY: &'static str = "scout-multicast-interfaces";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "scout-multicast-interfaces\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ScoutMulticastInterfaces {
    /// Whether the build's environment states `scout-multicast-interfaces` (`WZ_POLICY_SCOUT_MULTICAST_INTERFACES`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_SCOUT_MULTICAST_INTERFACES_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ScoutMulticastInterfaces::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ScoutMulticastInterfaces>(ScoutMulticastInterfaces::DEFAULT as usize),
    "the default of scout-multicast-interfaces is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ScoutMulticastInterfaces {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ScoutMulticastInterfaces);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_scout_multicast_interfaces(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.scout_multicast_interfaces.get()
    }
}

/// `scout-rx-verdicts` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutRxVerdicts {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ScoutRxVerdicts {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_SCOUT_RX_VERDICTS");
        policy_bool(stated, false)
    }
}

impl From<bool> for ScoutRxVerdicts {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ScoutRxVerdicts> for bool {
    fn from(value: ScoutRxVerdicts) -> Self {
        value.is_on()
    }
}

impl Default for ScoutRxVerdicts {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `scout-rx-verdicts` is held: in no byte when its domain is one value.
type ScoutRxVerdictsBound = Bound<ScoutRxVerdicts, { ScoutRxVerdicts::HELD }>;

impl PolicyValue for ScoutRxVerdicts {
    const POLICY: &'static str = "scout-rx-verdicts";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "scout-rx-verdicts\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_SCOUT_RX_VERDICTS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUT_RX_VERDICTS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-scout-rx-verdicts"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ScoutRxVerdicts {
    /// The domain the build states of `scout-rx-verdicts`, read as though it carried
    /// `carries-scout-rx-verdicts`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SCOUT_RX_VERDICTS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUT_RX_VERDICTS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    ScoutRxVerdicts::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ScoutRxVerdicts>(ScoutRxVerdicts::DEFAULT as usize),
    "the default of scout-rx-verdicts is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-scout-rx-verdicts")]
impl PolicyField for ScoutRxVerdicts {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ScoutRxVerdicts);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_scout_rx_verdicts(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.scout_rx_verdicts.get()
    }
}

/// `scouting-ext-read-past` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutingExtReadPast {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ScoutingExtReadPast {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_SCOUTING_EXT_READ_PAST");
        policy_bool(stated, false)
    }
}

impl From<bool> for ScoutingExtReadPast {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ScoutingExtReadPast> for bool {
    fn from(value: ScoutingExtReadPast) -> Self {
        value.is_on()
    }
}

impl Default for ScoutingExtReadPast {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `scouting-ext-read-past` is held: in no byte when its domain is one value.
type ScoutingExtReadPastBound = Bound<ScoutingExtReadPast, { ScoutingExtReadPast::HELD }>;

impl PolicyValue for ScoutingExtReadPast {
    const POLICY: &'static str = "scouting-ext-read-past";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "scouting-ext-read-past\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_SCOUTING_EXT_READ_PAST_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUTING_EXT_READ_PAST_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-scouting-ext-read-past"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ScoutingExtReadPast {
    /// The domain the build states of `scouting-ext-read-past`, read as though it carried
    /// `carries-scouting-ext-read-past`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_SCOUTING_EXT_READ_PAST_ALLOWS_OFF"),
            option_env!("WZ_POLICY_SCOUTING_EXT_READ_PAST_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    ScoutingExtReadPast::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ScoutingExtReadPast>(ScoutingExtReadPast::DEFAULT as usize),
    "the default of scouting-ext-read-past is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-scouting-ext-read-past")]
impl PolicyField for ScoutingExtReadPast {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ScoutingExtReadPast);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_scouting_ext_read_past(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.scouting_ext_read_past.get()
    }
}

/// `tx-fragment-credit` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxFragmentCredit {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TxFragmentCredit {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TX_FRAGMENT_CREDIT");
        policy_bool(stated, false)
    }
}

impl From<bool> for TxFragmentCredit {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TxFragmentCredit> for bool {
    fn from(value: TxFragmentCredit) -> Self {
        value.is_on()
    }
}

impl Default for TxFragmentCredit {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `tx-fragment-credit` is held: in no byte when its domain is one value.
type TxFragmentCreditBound = Bound<TxFragmentCredit, { TxFragmentCredit::HELD }>;

impl PolicyValue for TxFragmentCredit {
    const POLICY: &'static str = "tx-fragment-credit";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "tx-fragment-credit\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_TX_FRAGMENT_CREDIT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TX_FRAGMENT_CREDIT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-tx-fragment-credit"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl TxFragmentCredit {
    /// The domain the build states of `tx-fragment-credit`, read as though it carried
    /// `carries-tx-fragment-credit`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TX_FRAGMENT_CREDIT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TX_FRAGMENT_CREDIT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    TxFragmentCredit::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TxFragmentCredit>(TxFragmentCredit::DEFAULT as usize),
    "the default of tx-fragment-credit is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-tx-fragment-credit")]
impl PolicyField for TxFragmentCredit {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TxFragmentCredit);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_tx_fragment_credit(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.tx_fragment_credit.get()
    }
}

/// `tx-held-wait` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxHeldWait {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TxHeldWait {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TX_HELD_WAIT");
        policy_bool(stated, false)
    }
}

impl From<bool> for TxHeldWait {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TxHeldWait> for bool {
    fn from(value: TxHeldWait) -> Self {
        value.is_on()
    }
}

impl Default for TxHeldWait {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `tx-held-wait` is held: in no byte when its domain is one value.
type TxHeldWaitBound = Bound<TxHeldWait, { TxHeldWait::HELD }>;

impl PolicyValue for TxHeldWait {
    const POLICY: &'static str = "tx-held-wait";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "tx-held-wait\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_TX_HELD_WAIT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TX_HELD_WAIT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-tx-held-wait"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl TxHeldWait {
    /// The domain the build states of `tx-held-wait`, read as though it carried
    /// `carries-tx-held-wait`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TX_HELD_WAIT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TX_HELD_WAIT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    TxHeldWait::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TxHeldWait>(TxHeldWait::DEFAULT as usize),
    "the default of tx-held-wait is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-tx-held-wait")]
impl PolicyField for TxHeldWait {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TxHeldWait);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_tx_held_wait(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.tx_held_wait.get()
    }
}

/// `dial-in-flight` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialInFlight {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl DialInFlight {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_DIAL_IN_FLIGHT");
        policy_bool(stated, false)
    }
}

impl From<bool> for DialInFlight {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<DialInFlight> for bool {
    fn from(value: DialInFlight) -> Self {
        value.is_on()
    }
}

impl Default for DialInFlight {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `dial-in-flight` is held: in no byte when its domain is one value.
type DialInFlightBound = Bound<DialInFlight, { DialInFlight::HELD }>;

impl PolicyValue for DialInFlight {
    const POLICY: &'static str = "dial-in-flight";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "dial-in-flight\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_DIAL_IN_FLIGHT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_DIAL_IN_FLIGHT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-dial-in-flight"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl DialInFlight {
    /// The domain the build states of `dial-in-flight`, read as though it carried
    /// `carries-dial-in-flight`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DIAL_IN_FLIGHT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_DIAL_IN_FLIGHT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    DialInFlight::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<DialInFlight>(DialInFlight::DEFAULT as usize),
    "the default of dial-in-flight is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-dial-in-flight")]
impl PolicyField for DialInFlight {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DialInFlight);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_dial_in_flight(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.dial_in_flight.get()
    }
}

/// `dial-address-reader` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialAddressReader {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl DialAddressReader {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_DIAL_ADDRESS_READER");
        policy_bool(stated, false)
    }
}

impl From<bool> for DialAddressReader {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<DialAddressReader> for bool {
    fn from(value: DialAddressReader) -> Self {
        value.is_on()
    }
}

impl Default for DialAddressReader {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `dial-address-reader` is held: in no byte when its domain is one value.
type DialAddressReaderBound = Bound<DialAddressReader, { DialAddressReader::HELD }>;

impl PolicyValue for DialAddressReader {
    const POLICY: &'static str = "dial-address-reader";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "dial-address-reader\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_DIAL_ADDRESS_READER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_DIAL_ADDRESS_READER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-dial-address-reader"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl DialAddressReader {
    /// The domain the build states of `dial-address-reader`, read as though it carried
    /// `carries-dial-address-reader`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DIAL_ADDRESS_READER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_DIAL_ADDRESS_READER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    DialAddressReader::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<DialAddressReader>(DialAddressReader::DEFAULT as usize),
    "the default of dial-address-reader is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-dial-address-reader")]
impl PolicyField for DialAddressReader {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DialAddressReader);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_dial_address_reader(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.dial_address_reader.get()
    }
}

/// `handshake-sieve` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeSieve {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl HandshakeSieve {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_HANDSHAKE_SIEVE");
        policy_bool(stated, false)
    }
}

impl From<bool> for HandshakeSieve {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<HandshakeSieve> for bool {
    fn from(value: HandshakeSieve) -> Self {
        value.is_on()
    }
}

impl Default for HandshakeSieve {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `handshake-sieve` is held: in no byte when its domain is one value.
type HandshakeSieveBound = Bound<HandshakeSieve, { HandshakeSieve::HELD }>;

impl PolicyValue for HandshakeSieve {
    const POLICY: &'static str = "handshake-sieve";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "handshake-sieve\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-handshake-sieve"),
    )
    .keeping(
        option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-handshake-sieve"),
    )
    .keeping(
        option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-handshake-sieve"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl HandshakeSieve {
    /// The domain the build states of `handshake-sieve`, read as though it carried
    /// `carries-handshake-sieve`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl HandshakeSieve {
    /// Whether the build's environment states `handshake-sieve` (`WZ_POLICY_HANDSHAKE_SIEVE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_HANDSHAKE_SIEVE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_HANDSHAKE_SIEVE_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    HandshakeSieve::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<HandshakeSieve>(HandshakeSieve::DEFAULT as usize),
    "the default of handshake-sieve is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-handshake-sieve")]
impl PolicyField for HandshakeSieve {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::HandshakeSieve);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_handshake_sieve(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.handshake_sieve.get()
    }
}

/// `interest-future` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterestFuture {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl InterestFuture {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_INTEREST_FUTURE");
        policy_bool(stated, false)
    }
}

impl From<bool> for InterestFuture {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<InterestFuture> for bool {
    fn from(value: InterestFuture) -> Self {
        value.is_on()
    }
}

impl Default for InterestFuture {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `interest-future` is held: in no byte when its domain is one value.
type InterestFutureBound = Bound<InterestFuture, { InterestFuture::HELD }>;

impl PolicyValue for InterestFuture {
    const POLICY: &'static str = "interest-future";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "interest-future\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-interest-future"),
    )
    .keeping(
        option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-interest-future"),
    )
    .keeping(
        option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-interest-future"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl InterestFuture {
    /// The domain the build states of `interest-future`, read as though it carried
    /// `carries-interest-future`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl InterestFuture {
    /// Whether the build's environment states `interest-future` (`WZ_POLICY_INTEREST_FUTURE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_INTEREST_FUTURE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_INTEREST_FUTURE_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    InterestFuture::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<InterestFuture>(InterestFuture::DEFAULT as usize),
    "the default of interest-future is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-interest-future")]
impl PolicyField for InterestFuture {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::InterestFuture);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_interest_future(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.interest_future.get()
    }
}

/// `interest-answer` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterestAnswer {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl InterestAnswer {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_INTEREST_ANSWER");
        policy_bool(stated, false)
    }
}

impl From<bool> for InterestAnswer {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<InterestAnswer> for bool {
    fn from(value: InterestAnswer) -> Self {
        value.is_on()
    }
}

impl Default for InterestAnswer {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `interest-answer` is held: in no byte when its domain is one value.
type InterestAnswerBound = Bound<InterestAnswer, { InterestAnswer::HELD }>;

impl PolicyValue for InterestAnswer {
    const POLICY: &'static str = "interest-answer";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "interest-answer\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-interest-answer"),
    )
    .keeping(
        option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-interest-answer"),
    )
    .keeping(
        option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-interest-answer"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl InterestAnswer {
    /// The domain the build states of `interest-answer`, read as though it carried
    /// `carries-interest-answer`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl InterestAnswer {
    /// Whether the build's environment states `interest-answer` (`WZ_POLICY_INTEREST_ANSWER`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_INTEREST_ANSWER").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_INTEREST_ANSWER_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    InterestAnswer::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<InterestAnswer>(InterestAnswer::DEFAULT as usize),
    "the default of interest-answer is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-interest-answer")]
impl PolicyField for InterestAnswer {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::InterestAnswer);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_interest_answer(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.interest_answer.get()
    }
}

/// How `repeated-current-interest` is held: in no byte when its domain is one value.
type RepeatedCurrentInterestBound =
    Bound<RepeatedCurrentInterest, { RepeatedCurrentInterest::HELD }>;

impl PolicyValue for RepeatedCurrentInterest {
    const POLICY: &'static str = "repeated-current-interest";
    const ALL: &'static [Self] = &[Self::AnswerEach, Self::AnswerOnce];
    const IDS: &'static [&'static str] = &["answer-each", "answer-once"];
    const NAMES: &'static str = "repeated-current-interest\0answer-each\0answer-once";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPEATED_CURRENT_INTEREST_ALLOWS_ANSWER_EACH"),
            option_env!("WZ_POLICY_REPEATED_CURRENT_INTEREST_ALLOWS_ANSWER_ONCE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::AnswerEach,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    RepeatedCurrentInterest::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<RepeatedCurrentInterest>(RepeatedCurrentInterest::DEFAULT as usize),
    "the default of repeated-current-interest is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for RepeatedCurrentInterest {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::RepeatedCurrentInterest);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_repeated_current_interest(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.repeated_current_interest.get()
    }
}

/// `lookup-after-loss` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupAfterLoss {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl LookupAfterLoss {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS");
        policy_bool(stated, true)
    }
}

impl From<bool> for LookupAfterLoss {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<LookupAfterLoss> for bool {
    fn from(value: LookupAfterLoss) -> Self {
        value.is_on()
    }
}

impl Default for LookupAfterLoss {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `lookup-after-loss` is held: in no byte when its domain is one value.
type LookupAfterLossBound = Bound<LookupAfterLoss, { LookupAfterLoss::HELD }>;

impl PolicyValue for LookupAfterLoss {
    const POLICY: &'static str = "lookup-after-loss";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "lookup-after-loss\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::On,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LookupAfterLoss {
    /// Whether the build's environment states `lookup-after-loss` (`WZ_POLICY_LOOKUP_AFTER_LOSS`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Off,
            Original::Zenoh => Self::Off,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS_ALLOWS_OFF"),
            Original::Zenoh => option_env!("WZ_POLICY_LOOKUP_AFTER_LOSS_ALLOWS_OFF"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LookupAfterLoss::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<LookupAfterLoss>(LookupAfterLoss::DEFAULT as usize),
    "the default of lookup-after-loss is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for LookupAfterLoss {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LookupAfterLoss);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_lookup_after_loss(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.lookup_after_loss.get()
    }
}

/// How `reconnect` is held: in no byte when its domain is one value.
type ReconnectBound = Bound<Reconnect, { Reconnect::HELD }>;

impl PolicyValue for Reconnect {
    const POLICY: &'static str = "reconnect";
    const ALL: &'static [Self] = &[
        Self::AsMode,
        Self::None,
        Self::AtOnceThenInterval,
        Self::FixedInterval,
        Self::AfterPeerLease,
        Self::ImmediateBackoff,
    ];
    const IDS: &'static [&'static str] = &[
        "as-mode",
        "none",
        "at-once-then-interval",
        "fixed-interval",
        "after-peer-lease",
        "immediate-backoff",
    ];
    const NAMES: &'static str =
        "reconnect\0as-mode\0none\0at-once-then-interval\0fixed-interval\0after-peer-lease\0immediate-backoff";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_AS_MODE"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_NONE"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_AT_ONCE_THEN_INTERVAL"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_FIXED_INTERVAL"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_AFTER_PEER_LEASE"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_IMMEDIATE_BACKOFF"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-reconnect-pace"),
    )
    .keeping(
        option_env!("WZ_POLICY_RECONNECT_ALLOWS_IMMEDIATE_BACKOFF"),
        Self::ImmediateBackoff as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-reconnect-pace"),
    )
    .keeping(
        option_env!("WZ_POLICY_RECONNECT_ALLOWS_IMMEDIATE_BACKOFF"),
        Self::ImmediateBackoff as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-reconnect-pace"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::AsMode,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl Reconnect {
    /// The domain the build states of `reconnect`, read as though it carried
    /// `carries-reconnect-pace`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_AS_MODE"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_NONE"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_AT_ONCE_THEN_INTERVAL"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_FIXED_INTERVAL"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_AFTER_PEER_LEASE"),
            option_env!("WZ_POLICY_RECONNECT_ALLOWS_IMMEDIATE_BACKOFF"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl Reconnect {
    /// Whether the build's environment states `reconnect` (`WZ_POLICY_RECONNECT`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_RECONNECT").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::ImmediateBackoff,
            Original::Zenoh => Self::ImmediateBackoff,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_RECONNECT_ALLOWS_IMMEDIATE_BACKOFF"),
            Original::Zenoh => option_env!("WZ_POLICY_RECONNECT_ALLOWS_IMMEDIATE_BACKOFF"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    Reconnect::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<Reconnect>(Reconnect::DEFAULT as usize),
    "the default of reconnect is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-reconnect-pace")]
impl PolicyField for Reconnect {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::Reconnect);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reconnect(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reconnect.get()
    }
}

/// `client-connect-holds-endpoint` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientConnectHoldsEndpoint {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ClientConnectHoldsEndpoint {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT");
        policy_bool(stated, false)
    }
}

impl From<bool> for ClientConnectHoldsEndpoint {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ClientConnectHoldsEndpoint> for bool {
    fn from(value: ClientConnectHoldsEndpoint) -> Self {
        value.is_on()
    }
}

impl Default for ClientConnectHoldsEndpoint {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `client-connect-holds-endpoint` is held: in no byte when its domain is one value.
type ClientConnectHoldsEndpointBound =
    Bound<ClientConnectHoldsEndpoint, { ClientConnectHoldsEndpoint::HELD }>;

impl PolicyValue for ClientConnectHoldsEndpoint {
    const POLICY: &'static str = "client-connect-holds-endpoint";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "client-connect-holds-endpoint\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-connect-holds-endpoint"),
    )
    .keeping(
        option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-connect-holds-endpoint"),
    )
    .keeping(
        option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-connect-holds-endpoint"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ClientConnectHoldsEndpoint {
    /// The domain the build states of `client-connect-holds-endpoint`, read as though it carried
    /// `carries-connect-holds-endpoint`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ClientConnectHoldsEndpoint {
    /// Whether the build's environment states `client-connect-holds-endpoint` (`WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_CLIENT_CONNECT_HOLDS_ENDPOINT_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ClientConnectHoldsEndpoint::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ClientConnectHoldsEndpoint>(ClientConnectHoldsEndpoint::DEFAULT as usize),
    "the default of client-connect-holds-endpoint is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-connect-holds-endpoint")]
impl PolicyField for ClientConnectHoldsEndpoint {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ClientConnectHoldsEndpoint);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_client_connect_holds_endpoint(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.client_connect_holds_endpoint.get()
    }
}

/// `peer-close-is-final` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerCloseIsFinal {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl PeerCloseIsFinal {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_PEER_CLOSE_IS_FINAL");
        policy_bool(stated, false)
    }
}

impl From<bool> for PeerCloseIsFinal {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<PeerCloseIsFinal> for bool {
    fn from(value: PeerCloseIsFinal) -> Self {
        value.is_on()
    }
}

impl Default for PeerCloseIsFinal {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `peer-close-is-final` is held: in no byte when its domain is one value.
type PeerCloseIsFinalBound = Bound<PeerCloseIsFinal, { PeerCloseIsFinal::HELD }>;

impl PolicyValue for PeerCloseIsFinal {
    const POLICY: &'static str = "peer-close-is-final";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "peer-close-is-final\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_PEER_CLOSE_IS_FINAL_ALLOWS_OFF"),
            option_env!("WZ_POLICY_PEER_CLOSE_IS_FINAL_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-peer-close-final"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl PeerCloseIsFinal {
    /// The domain the build states of `peer-close-is-final`, read as though it carried
    /// `carries-peer-close-final`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_PEER_CLOSE_IS_FINAL_ALLOWS_OFF"),
            option_env!("WZ_POLICY_PEER_CLOSE_IS_FINAL_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    PeerCloseIsFinal::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<PeerCloseIsFinal>(PeerCloseIsFinal::DEFAULT as usize),
    "the default of peer-close-is-final is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-peer-close-final")]
impl PolicyField for PeerCloseIsFinal {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::PeerCloseIsFinal);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_peer_close_is_final(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.peer_close_is_final.get()
    }
}

/// How `loss-close` is held: in no byte when its domain is one value.
type LossCloseBound = Bound<LossClose, { LossClose::HELD }>;

impl PolicyValue for LossClose {
    const POLICY: &'static str = "loss-close";
    const ALL: &'static [Self] = &[Self::ClientSessions, Self::Never, Self::EverySession];
    const IDS: &'static [&'static str] = &["client-sessions", "never", "every-session"];
    const NAMES: &'static str = "loss-close\0client-sessions\0never\0every-session";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LOSS_CLOSE_ALLOWS_CLIENT_SESSIONS"),
            option_env!("WZ_POLICY_LOSS_CLOSE_ALLOWS_NEVER"),
            option_env!("WZ_POLICY_LOSS_CLOSE_ALLOWS_EVERY_SESSION"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_LOSS_CLOSE_ALLOWS_NEVER"),
        Self::Never as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_LOSS_CLOSE_ALLOWS_NEVER"),
        Self::Never as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::ClientSessions,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LossClose {
    /// Whether the build's environment states `loss-close` (`WZ_POLICY_LOSS_CLOSE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LOSS_CLOSE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Never,
            Original::Zenoh => Self::Never,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LOSS_CLOSE_ALLOWS_NEVER"),
            Original::Zenoh => option_env!("WZ_POLICY_LOSS_CLOSE_ALLOWS_NEVER"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LossClose::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LossClose>(LossClose::DEFAULT as usize),
    "the default of loss-close is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for LossClose {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LossClose);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_loss_close(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.loss_close.get()
    }
}

/// `listen-in-background` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenInBackground {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ListenInBackground {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND");
        policy_bool(stated, false)
    }
}

impl From<bool> for ListenInBackground {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ListenInBackground> for bool {
    fn from(value: ListenInBackground) -> Self {
        value.is_on()
    }
}

impl Default for ListenInBackground {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `listen-in-background` is held: in no byte when its domain is one value.
type ListenInBackgroundBound = Bound<ListenInBackground, { ListenInBackground::HELD }>;

impl PolicyValue for ListenInBackground {
    const POLICY: &'static str = "listen-in-background";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "listen-in-background\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-listen-in-background"),
    )
    .keeping(
        option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-listen-in-background"),
    )
    .keeping(
        option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-listen-in-background"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ListenInBackground {
    /// The domain the build states of `listen-in-background`, read as though it carried
    /// `carries-listen-in-background`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ListenInBackground {
    /// Whether the build's environment states `listen-in-background` (`WZ_POLICY_LISTEN_IN_BACKGROUND`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_LISTEN_IN_BACKGROUND_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ListenInBackground::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ListenInBackground>(ListenInBackground::DEFAULT as usize),
    "the default of listen-in-background is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-listen-in-background")]
impl PolicyField for ListenInBackground {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ListenInBackground);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_listen_in_background(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.listen_in_background.get()
    }
}

/// `accept-pending-close` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcceptPendingClose {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl AcceptPendingClose {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE");
        policy_bool(stated, false)
    }
}

impl From<bool> for AcceptPendingClose {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<AcceptPendingClose> for bool {
    fn from(value: AcceptPendingClose) -> Self {
        value.is_on()
    }
}

impl Default for AcceptPendingClose {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `accept-pending-close` is held: in no byte when its domain is one value.
type AcceptPendingCloseBound = Bound<AcceptPendingClose, { AcceptPendingClose::HELD }>;

impl PolicyValue for AcceptPendingClose {
    const POLICY: &'static str = "accept-pending-close";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "accept-pending-close\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-accept-pending-close"),
    )
    .keeping(
        option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-accept-pending-close"),
    )
    .keeping(
        option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-accept-pending-close"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl AcceptPendingClose {
    /// The domain the build states of `accept-pending-close`, read as though it carried
    /// `carries-accept-pending-close`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl AcceptPendingClose {
    /// Whether the build's environment states `accept-pending-close` (`WZ_POLICY_ACCEPT_PENDING_CLOSE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_ACCEPT_PENDING_CLOSE_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    AcceptPendingClose::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<AcceptPendingClose>(AcceptPendingClose::DEFAULT as usize),
    "the default of accept-pending-close is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-accept-pending-close")]
impl PolicyField for AcceptPendingClose {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::AcceptPendingClose);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_accept_pending_close(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.accept_pending_close.get()
    }
}

/// `concurrent-reads` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConcurrentReads {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ConcurrentReads {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_CONCURRENT_READS");
        policy_bool(stated, false)
    }
}

impl From<bool> for ConcurrentReads {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ConcurrentReads> for bool {
    fn from(value: ConcurrentReads) -> Self {
        value.is_on()
    }
}

impl Default for ConcurrentReads {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `concurrent-reads` is held: in no byte when its domain is one value.
type ConcurrentReadsBound = Bound<ConcurrentReads, { ConcurrentReads::HELD }>;

impl PolicyValue for ConcurrentReads {
    const POLICY: &'static str = "concurrent-reads";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "concurrent-reads\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-concurrent-reads"),
    )
    .keeping(
        option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-concurrent-reads"),
    )
    .keeping(
        option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-concurrent-reads"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ConcurrentReads {
    /// The domain the build states of `concurrent-reads`, read as though it carried
    /// `carries-concurrent-reads`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ConcurrentReads {
    /// Whether the build's environment states `concurrent-reads` (`WZ_POLICY_CONCURRENT_READS`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_CONCURRENT_READS").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_CONCURRENT_READS_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ConcurrentReads::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ConcurrentReads>(ConcurrentReads::DEFAULT as usize),
    "the default of concurrent-reads is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-concurrent-reads")]
impl PolicyField for ConcurrentReads {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ConcurrentReads);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_concurrent_reads(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.concurrent_reads.get()
    }
}

/// `query-replies-with-final` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryRepliesWithFinal {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl QueryRepliesWithFinal {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_QUERY_REPLIES_WITH_FINAL");
        policy_bool(stated, false)
    }
}

impl From<bool> for QueryRepliesWithFinal {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<QueryRepliesWithFinal> for bool {
    fn from(value: QueryRepliesWithFinal) -> Self {
        value.is_on()
    }
}

impl Default for QueryRepliesWithFinal {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `query-replies-with-final` is held: in no byte when its domain is one value.
type QueryRepliesWithFinalBound = Bound<QueryRepliesWithFinal, { QueryRepliesWithFinal::HELD }>;

impl PolicyValue for QueryRepliesWithFinal {
    const POLICY: &'static str = "query-replies-with-final";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "query-replies-with-final\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_QUERY_REPLIES_WITH_FINAL_ALLOWS_OFF"),
            option_env!("WZ_POLICY_QUERY_REPLIES_WITH_FINAL_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-query-replies-with-final"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl QueryRepliesWithFinal {
    /// The domain the build states of `query-replies-with-final`, read as though it carried
    /// `carries-query-replies-with-final`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_QUERY_REPLIES_WITH_FINAL_ALLOWS_OFF"),
            option_env!("WZ_POLICY_QUERY_REPLIES_WITH_FINAL_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    QueryRepliesWithFinal::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<QueryRepliesWithFinal>(QueryRepliesWithFinal::DEFAULT as usize),
    "the default of query-replies-with-final is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-query-replies-with-final")]
impl PolicyField for QueryRepliesWithFinal {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::QueryRepliesWithFinal);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_query_replies_with_final(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.query_replies_with_final.get()
    }
}

/// `reassembly-router` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReassemblyRouter {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ReassemblyRouter {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_REASSEMBLY_ROUTER");
        policy_bool(stated, false)
    }
}

impl From<bool> for ReassemblyRouter {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ReassemblyRouter> for bool {
    fn from(value: ReassemblyRouter) -> Self {
        value.is_on()
    }
}

impl Default for ReassemblyRouter {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `reassembly-router` is held: in no byte when its domain is one value.
type ReassemblyRouterBound = Bound<ReassemblyRouter, { ReassemblyRouter::HELD }>;

impl PolicyValue for ReassemblyRouter {
    const POLICY: &'static str = "reassembly-router";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "reassembly-router\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_REASSEMBLY_ROUTER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_REASSEMBLY_ROUTER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-reassembly-router"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ReassemblyRouter {
    /// The domain the build states of `reassembly-router`, read as though it carried
    /// `carries-reassembly-router`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REASSEMBLY_ROUTER_ALLOWS_OFF"),
            option_env!("WZ_POLICY_REASSEMBLY_ROUTER_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    ReassemblyRouter::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ReassemblyRouter>(ReassemblyRouter::DEFAULT as usize),
    "the default of reassembly-router is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-reassembly-router")]
impl PolicyField for ReassemblyRouter {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReassemblyRouter);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reassembly_router(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reassembly_router.get()
    }
}

/// `multicast-send-hold` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MulticastSendHold {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl MulticastSendHold {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_MULTICAST_SEND_HOLD");
        policy_bool(stated, false)
    }
}

impl From<bool> for MulticastSendHold {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<MulticastSendHold> for bool {
    fn from(value: MulticastSendHold) -> Self {
        value.is_on()
    }
}

impl Default for MulticastSendHold {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `multicast-send-hold` is held: in no byte when its domain is one value.
type MulticastSendHoldBound = Bound<MulticastSendHold, { MulticastSendHold::HELD }>;

impl PolicyValue for MulticastSendHold {
    const POLICY: &'static str = "multicast-send-hold";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "multicast-send-hold\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_MULTICAST_SEND_HOLD_ALLOWS_OFF"),
            option_env!("WZ_POLICY_MULTICAST_SEND_HOLD_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-multicast-send-hold"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl MulticastSendHold {
    /// The domain the build states of `multicast-send-hold`, read as though it carried
    /// `carries-multicast-send-hold`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_MULTICAST_SEND_HOLD_ALLOWS_OFF"),
            option_env!("WZ_POLICY_MULTICAST_SEND_HOLD_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    MulticastSendHold::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<MulticastSendHold>(MulticastSendHold::DEFAULT as usize),
    "the default of multicast-send-hold is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-multicast-send-hold")]
impl PolicyField for MulticastSendHold {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::MulticastSendHold);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_multicast_send_hold(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.multicast_send_hold.get()
    }
}

/// `group-tx-coalesce` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupTxCoalesce {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl GroupTxCoalesce {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_GROUP_TX_COALESCE");
        policy_bool(stated, false)
    }
}

impl From<bool> for GroupTxCoalesce {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<GroupTxCoalesce> for bool {
    fn from(value: GroupTxCoalesce) -> Self {
        value.is_on()
    }
}

impl Default for GroupTxCoalesce {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `group-tx-coalesce` is held: in no byte when its domain is one value.
type GroupTxCoalesceBound = Bound<GroupTxCoalesce, { GroupTxCoalesce::HELD }>;

impl PolicyValue for GroupTxCoalesce {
    const POLICY: &'static str = "group-tx-coalesce";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "group-tx-coalesce\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_GROUP_TX_COALESCE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_GROUP_TX_COALESCE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-group-tx-coalesce"),
    )
    .keeping(
        option_env!("WZ_POLICY_GROUP_TX_COALESCE_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-group-tx-coalesce"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl GroupTxCoalesce {
    /// The domain the build states of `group-tx-coalesce`, read as though it carried
    /// `carries-group-tx-coalesce`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_GROUP_TX_COALESCE_ALLOWS_OFF"),
            option_env!("WZ_POLICY_GROUP_TX_COALESCE_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl GroupTxCoalesce {
    /// Whether the build's environment states `group-tx-coalesce` (`WZ_POLICY_GROUP_TX_COALESCE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_GROUP_TX_COALESCE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::Zenoh => option_env!("WZ_POLICY_GROUP_TX_COALESCE_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    GroupTxCoalesce::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<GroupTxCoalesce>(GroupTxCoalesce::DEFAULT as usize),
    "the default of group-tx-coalesce is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-group-tx-coalesce")]
impl PolicyField for GroupTxCoalesce {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::GroupTxCoalesce);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_group_tx_coalesce(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.group_tx_coalesce.get()
    }
}

/// `connect-joins-group` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectJoinsGroup {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ConnectJoinsGroup {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_CONNECT_JOINS_GROUP");
        policy_bool(stated, false)
    }
}

impl From<bool> for ConnectJoinsGroup {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ConnectJoinsGroup> for bool {
    fn from(value: ConnectJoinsGroup) -> Self {
        value.is_on()
    }
}

impl Default for ConnectJoinsGroup {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `connect-joins-group` is held: in no byte when its domain is one value.
type ConnectJoinsGroupBound = Bound<ConnectJoinsGroup, { ConnectJoinsGroup::HELD }>;

impl PolicyValue for ConnectJoinsGroup {
    const POLICY: &'static str = "connect-joins-group";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "connect-joins-group\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_CONNECT_JOINS_GROUP_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CONNECT_JOINS_GROUP_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-connect-joins-group"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ConnectJoinsGroup {
    /// The domain the build states of `connect-joins-group`, read as though it carried
    /// `carries-connect-joins-group`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CONNECT_JOINS_GROUP_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CONNECT_JOINS_GROUP_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    ConnectJoinsGroup::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ConnectJoinsGroup>(ConnectJoinsGroup::DEFAULT as usize),
    "the default of connect-joins-group is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-connect-joins-group")]
impl PolicyField for ConnectJoinsGroup {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ConnectJoinsGroup);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_connect_joins_group(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.connect_joins_group.get()
    }
}

/// `govern-multicast` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GovernMulticast {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl GovernMulticast {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_GOVERN_MULTICAST");
        policy_bool(stated, false)
    }
}

impl From<bool> for GovernMulticast {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<GovernMulticast> for bool {
    fn from(value: GovernMulticast) -> Self {
        value.is_on()
    }
}

impl Default for GovernMulticast {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `govern-multicast` is held: in no byte when its domain is one value.
type GovernMulticastBound = Bound<GovernMulticast, { GovernMulticast::HELD }>;

impl PolicyValue for GovernMulticast {
    const POLICY: &'static str = "govern-multicast";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "govern-multicast\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_GOVERN_MULTICAST_ALLOWS_OFF"),
            option_env!("WZ_POLICY_GOVERN_MULTICAST_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-access-acl-multicast"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl GovernMulticast {
    /// The domain the build states of `govern-multicast`, read as though it carried
    /// `carries-access-acl-multicast`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_GOVERN_MULTICAST_ALLOWS_OFF"),
            option_env!("WZ_POLICY_GOVERN_MULTICAST_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    GovernMulticast::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<GovernMulticast>(GovernMulticast::DEFAULT as usize),
    "the default of govern-multicast is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-access-acl-multicast")]
impl PolicyField for GovernMulticast {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::GovernMulticast);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_govern_multicast(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.govern_multicast.get()
    }
}

/// `link-admission` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAdmission {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl LinkAdmission {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_LINK_ADMISSION");
        policy_bool(stated, false)
    }
}

impl From<bool> for LinkAdmission {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<LinkAdmission> for bool {
    fn from(value: LinkAdmission) -> Self {
        value.is_on()
    }
}

impl Default for LinkAdmission {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `link-admission` is held: in no byte when its domain is one value.
type LinkAdmissionBound = Bound<LinkAdmission, { LinkAdmission::HELD }>;

impl PolicyValue for LinkAdmission {
    const POLICY: &'static str = "link-admission";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "link-admission\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-link-admission"),
    )
    .keeping(
        option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-link-admission"),
    )
    .keeping(
        option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-link-admission"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LinkAdmission {
    /// The domain the build states of `link-admission`, read as though it carried
    /// `carries-link-admission`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_OFF"),
            option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl LinkAdmission {
    /// Whether the build's environment states `link-admission` (`WZ_POLICY_LINK_ADMISSION`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LINK_ADMISSION").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_LINK_ADMISSION_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LinkAdmission::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<LinkAdmission>(LinkAdmission::DEFAULT as usize),
    "the default of link-admission is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-link-admission")]
impl PolicyField for LinkAdmission {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LinkAdmission);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_link_admission(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.link_admission.get()
    }
}

/// How `link-takeover` is held: in no byte when its domain is one value.
type LinkTakeoverBound = Bound<LinkTakeover, { LinkTakeover::HELD }>;

impl PolicyValue for LinkTakeover {
    const POLICY: &'static str = "link-takeover";
    const ALL: &'static [Self] = &[Self::KeepHeld, Self::Package];
    const IDS: &'static [&'static str] = &["keep-held", "package"];
    const NAMES: &'static str = "link-takeover\0keep-held\0package";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_LINK_TAKEOVER_ALLOWS_KEEP_HELD"),
            option_env!("WZ_POLICY_LINK_TAKEOVER_ALLOWS_PACKAGE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-link-takeover"),
    )
    .only_if_asked(
        option_env!("WZ_POLICY_LINK_TAKEOVER_ALLOWS_PACKAGE"),
        Self::Package as usize,
        Self::DEFAULT as usize,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::KeepHeld,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LinkTakeover {
    /// The domain the build states of `link-takeover`, read as though it carried
    /// `carries-link-takeover`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LINK_TAKEOVER_ALLOWS_KEEP_HELD"),
            option_env!("WZ_POLICY_LINK_TAKEOVER_ALLOWS_PACKAGE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .only_if_asked(
        option_env!("WZ_POLICY_LINK_TAKEOVER_ALLOWS_PACKAGE"),
        Self::Package as usize,
        Self::DEFAULT as usize,
    );
}

const _: () = assert!(
    LinkTakeover::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LinkTakeover>(LinkTakeover::DEFAULT as usize),
    "the default of link-takeover is outside its WZ_POLICY_*_ALLOWS_*"
);

const _: () = assert!(
    crate::policy_binding::package_answers::<LinkTakeover>(
        LinkTakeover::Package as usize,
        <wz_package_slot::Selected as wz_package_face::Package>::TAKES_OVER.is_some(),
    ),
    "link-takeover allows `package`, and the package crate of this build states no TAKES_OVER"
);

#[cfg(feature = "carries-link-takeover")]
impl PolicyField for LinkTakeover {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LinkTakeover);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_link_takeover(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.link_takeover.get()
    }
}

/// `handshake-regions` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeRegions {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl HandshakeRegions {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_HANDSHAKE_REGIONS");
        policy_bool(stated, false)
    }
}

impl From<bool> for HandshakeRegions {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<HandshakeRegions> for bool {
    fn from(value: HandshakeRegions) -> Self {
        value.is_on()
    }
}

impl Default for HandshakeRegions {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `handshake-regions` is held: in no byte when its domain is one value.
type HandshakeRegionsBound = Bound<HandshakeRegions, { HandshakeRegions::HELD }>;

impl PolicyValue for HandshakeRegions {
    const POLICY: &'static str = "handshake-regions";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "handshake-regions\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_HANDSHAKE_REGIONS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_HANDSHAKE_REGIONS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-handshake-regions"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl HandshakeRegions {
    /// The domain the build states of `handshake-regions`, read as though it carried
    /// `carries-handshake-regions`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_HANDSHAKE_REGIONS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_HANDSHAKE_REGIONS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    HandshakeRegions::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<HandshakeRegions>(HandshakeRegions::DEFAULT as usize),
    "the default of handshake-regions is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-handshake-regions")]
impl PolicyField for HandshakeRegions {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::HandshakeRegions);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_handshake_regions(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.handshake_regions.get()
    }
}

/// `ext-body-rules` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtBodyRules {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl ExtBodyRules {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_EXT_BODY_RULES");
        policy_bool(stated, false)
    }
}

impl From<bool> for ExtBodyRules {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<ExtBodyRules> for bool {
    fn from(value: ExtBodyRules) -> Self {
        value.is_on()
    }
}

impl Default for ExtBodyRules {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `ext-body-rules` is held: in no byte when its domain is one value.
type ExtBodyRulesBound = Bound<ExtBodyRules, { ExtBodyRules::HELD }>;

impl PolicyValue for ExtBodyRules {
    const POLICY: &'static str = "ext-body-rules";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "ext-body-rules\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_EXT_BODY_RULES_ALLOWS_OFF"),
            option_env!("WZ_POLICY_EXT_BODY_RULES_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-ext-body-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ExtBodyRules {
    /// The domain the build states of `ext-body-rules`, read as though it carried
    /// `carries-ext-body-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_EXT_BODY_RULES_ALLOWS_OFF"),
            option_env!("WZ_POLICY_EXT_BODY_RULES_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    ExtBodyRules::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<ExtBodyRules>(ExtBodyRules::DEFAULT as usize),
    "the default of ext-body-rules is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-ext-body-rules")]
impl PolicyField for ExtBodyRules {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ExtBodyRules);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_ext_body_rules(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.ext_body_rules.get()
    }
}

/// How `reply-ext-chain` is held: in no byte when its domain is one value.
type ReplyExtChainBound = Bound<ReplyExtChain, { ReplyExtChain::HELD }>;

impl PolicyValue for ReplyExtChain {
    const POLICY: &'static str = "reply-ext-chain";
    const ALL: &'static [Self] = &[Self::Refuse, Self::ReadPast];
    const IDS: &'static [&'static str] = &["refuse", "read-past"];
    const NAMES: &'static str = "reply-ext-chain\0refuse\0read-past";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_REFUSE"),
            option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_READ_PAST"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_READ_PAST"),
        Self::ReadPast as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_READ_PAST"),
        Self::ReadPast as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Refuse,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ReplyExtChain {
    /// The domain the build states of `reply-ext-chain`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_REFUSE"),
            option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_READ_PAST"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ReplyExtChain {
    /// Whether the build's environment states `reply-ext-chain` (`WZ_POLICY_REPLY_EXT_CHAIN`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_REPLY_EXT_CHAIN").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::ReadPast,
            Original::Zenoh => Self::ReadPast,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_READ_PAST"),
            Original::Zenoh => option_env!("WZ_POLICY_REPLY_EXT_CHAIN_ALLOWS_READ_PAST"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ReplyExtChain::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ReplyExtChain>(ReplyExtChain::DEFAULT as usize),
    "the default of reply-ext-chain is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for ReplyExtChain {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReplyExtChain);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reply_ext_chain(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reply_ext_chain.get()
    }
}

/// `outbound-key-canon` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutboundKeyCanon {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl OutboundKeyCanon {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_OUTBOUND_KEY_CANON");
        policy_bool(stated, false)
    }
}

impl From<bool> for OutboundKeyCanon {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<OutboundKeyCanon> for bool {
    fn from(value: OutboundKeyCanon) -> Self {
        value.is_on()
    }
}

impl Default for OutboundKeyCanon {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `outbound-key-canon` is held: in no byte when its domain is one value.
type OutboundKeyCanonBound = Bound<OutboundKeyCanon, { OutboundKeyCanon::HELD }>;

impl PolicyValue for OutboundKeyCanon {
    const POLICY: &'static str = "outbound-key-canon";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "outbound-key-canon\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_OUTBOUND_KEY_CANON_ALLOWS_OFF"),
            option_env!("WZ_POLICY_OUTBOUND_KEY_CANON_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-outbound-key-canon"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl OutboundKeyCanon {
    /// The domain the build states of `outbound-key-canon`, read as though it carried
    /// `carries-outbound-key-canon`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_OUTBOUND_KEY_CANON_ALLOWS_OFF"),
            option_env!("WZ_POLICY_OUTBOUND_KEY_CANON_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    OutboundKeyCanon::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<OutboundKeyCanon>(OutboundKeyCanon::DEFAULT as usize),
    "the default of outbound-key-canon is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-outbound-key-canon")]
impl PolicyField for OutboundKeyCanon {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::OutboundKeyCanon);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_outbound_key_canon(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.outbound_key_canon.get()
    }
}

/// `tls-material-at-link` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsMaterialAtLink {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TlsMaterialAtLink {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK");
        policy_bool(stated, false)
    }
}

impl From<bool> for TlsMaterialAtLink {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TlsMaterialAtLink> for bool {
    fn from(value: TlsMaterialAtLink) -> Self {
        value.is_on()
    }
}

impl Default for TlsMaterialAtLink {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `tls-material-at-link` is held: in no byte when its domain is one value.
type TlsMaterialAtLinkBound = Bound<TlsMaterialAtLink, { TlsMaterialAtLink::HELD }>;

impl PolicyValue for TlsMaterialAtLink {
    const POLICY: &'static str = "tls-material-at-link";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "tls-material-at-link\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-tls-material-at-link"),
    )
    .keeping(
        option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-tls-material-at-link"),
    )
    .keeping(
        option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-tls-material-at-link"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl TlsMaterialAtLink {
    /// The domain the build states of `tls-material-at-link`, read as though it carried
    /// `carries-tls-material-at-link`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl TlsMaterialAtLink {
    /// Whether the build's environment states `tls-material-at-link` (`WZ_POLICY_TLS_MATERIAL_AT_LINK`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_TLS_MATERIAL_AT_LINK_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    TlsMaterialAtLink::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TlsMaterialAtLink>(TlsMaterialAtLink::DEFAULT as usize),
    "the default of tls-material-at-link is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-tls-material-at-link")]
impl PolicyField for TlsMaterialAtLink {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TlsMaterialAtLink);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_tls_material_at_link(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.tls_material_at_link.get()
    }
}

/// `tls-empty-roots-refused` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsEmptyRootsRefused {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl TlsEmptyRootsRefused {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED");
        policy_bool(stated, cfg!(feature = "carries-tls-empty-roots-refused"))
    }
}

impl From<bool> for TlsEmptyRootsRefused {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<TlsEmptyRootsRefused> for bool {
    fn from(value: TlsEmptyRootsRefused) -> Self {
        value.is_on()
    }
}

impl Default for TlsEmptyRootsRefused {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `tls-empty-roots-refused` is held: in no byte when its domain is one value.
type TlsEmptyRootsRefusedBound = Bound<TlsEmptyRootsRefused, { TlsEmptyRootsRefused::HELD }>;

impl PolicyValue for TlsEmptyRootsRefused {
    const POLICY: &'static str = "tls-empty-roots-refused";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "tls-empty-roots-refused\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-tls-empty-roots-refused"),
    )
    .keeping(
        option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-tls-empty-roots-refused"),
    )
    .keeping(
        option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_OFF"),
        Self::Off as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-tls-empty-roots-refused"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::On,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl TlsEmptyRootsRefused {
    /// The domain the build states of `tls-empty-roots-refused`, read as though it carried
    /// `carries-tls-empty-roots-refused`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_OFF"),
            option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl TlsEmptyRootsRefused {
    /// Whether the build's environment states `tls-empty-roots-refused` (`WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Off,
            Original::Zenoh => Self::Off,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_OFF"),
            Original::Zenoh => option_env!("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED_ALLOWS_OFF"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    TlsEmptyRootsRefused::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<TlsEmptyRootsRefused>(TlsEmptyRootsRefused::DEFAULT as usize),
    "the default of tls-empty-roots-refused is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-tls-empty-roots-refused")]
impl PolicyField for TlsEmptyRootsRefused {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::TlsEmptyRootsRefused);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_tls_empty_roots_refused(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.tls_empty_roots_refused.get()
    }
}

/// How `declare-qos-ext` is held: in no byte when its domain is one value.
type DeclareQosExtBound = Bound<DeclareQosExt, { DeclareQosExt::HELD }>;

impl PolicyValue for DeclareQosExt {
    const POLICY: &'static str = "declare-qos-ext";
    const ALL: &'static [Self] = &[Self::Stamped, Self::Implied];
    const IDS: &'static [&'static str] = &["stamped", "implied"];
    const NAMES: &'static str = "declare-qos-ext\0stamped\0implied";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DECLARE_QOS_EXT_ALLOWS_STAMPED"),
            option_env!("WZ_POLICY_DECLARE_QOS_EXT_ALLOWS_IMPLIED"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_DECLARE_QOS_EXT_ALLOWS_STAMPED"),
        Self::Stamped as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_DECLARE_QOS_EXT_ALLOWS_STAMPED"),
        Self::Stamped as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Implied,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl DeclareQosExt {
    /// Whether the build's environment states `declare-qos-ext` (`WZ_POLICY_DECLARE_QOS_EXT`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_DECLARE_QOS_EXT").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Stamped,
            Original::Zenoh => Self::Stamped,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_DECLARE_QOS_EXT_ALLOWS_STAMPED"),
            Original::Zenoh => option_env!("WZ_POLICY_DECLARE_QOS_EXT_ALLOWS_STAMPED"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    DeclareQosExt::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<DeclareQosExt>(DeclareQosExt::DEFAULT as usize),
    "the default of declare-qos-ext is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for DeclareQosExt {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DeclareQosExt);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_declare_qos_ext(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.declare_qos_ext.get()
    }
}

/// How `held-replies-at-deadline` is held: in no byte when its domain is one value.
type HeldRepliesAtDeadlineBound = Bound<HeldRepliesAtDeadline, { HeldRepliesAtDeadline::HELD }>;

impl PolicyValue for HeldRepliesAtDeadline {
    const POLICY: &'static str = "held-replies-at-deadline";
    const ALL: &'static [Self] = &[Self::Deliver, Self::Discard];
    const IDS: &'static [&'static str] = &["deliver", "discard"];
    const NAMES: &'static str = "held-replies-at-deadline\0deliver\0discard";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE_ALLOWS_DELIVER"),
            option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE_ALLOWS_DISCARD"),
        ],
        Self::DEFAULT as usize,
        BUILD_DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE_ALLOWS_DELIVER"),
        Self::Deliver as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE_ALLOWS_DELIVER"),
        Self::Deliver as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(_) if !Self::STATED => Self::unstated(),
        Some(value) => value,
        None => Self::Discard,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Build;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl HeldRepliesAtDeadline {
    /// Whether the build's environment states `held-replies-at-deadline` (`WZ_POLICY_HELD_REPLIES_AT_DEADLINE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Deliver,
            Original::Zenoh => Self::Deliver,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE_ALLOWS_DELIVER"),
            Original::Zenoh => option_env!("WZ_POLICY_HELD_REPLIES_AT_DEADLINE_ALLOWS_DELIVER"),
            _ => None,
        };
        stated.is_some()
    }

    /// The value the build runs where its environment states no value of the policy: the own
    /// value of the original whose ABI it serves alone (`SERVED_ALONE`), where it states
    /// nothing of that value's allowance, as a policy only the build decides is built at one
    /// value; else the declared default.
    const fn unstated() -> Self {
        let Some(original) = SERVED_ALONE else {
            return Self::Discard;
        };
        let own = match original {
            Original::ZenohC => Self::Deliver,
            Original::Zenoh => Self::Deliver,
            _ => Self::Discard,
        };
        if Self::own_allowance_stated(original) {
            Self::Discard
        } else {
            own
        }
    }
}

const _: () = assert!(
    HeldRepliesAtDeadline::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<HeldRepliesAtDeadline>(HeldRepliesAtDeadline::DEFAULT as usize),
    "the default of held-replies-at-deadline is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for HeldRepliesAtDeadline {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::HeldRepliesAtDeadline);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_held_replies_at_deadline(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.held_replies_at_deadline.get()
    }
}

/// How `consolidation-tie` is held: in no byte when its domain is one value.
type ConsolidationTieBound = Bound<ConsolidationTie, { ConsolidationTie::HELD }>;

impl PolicyValue for ConsolidationTie {
    const POLICY: &'static str = "consolidation-tie";
    const ALL: &'static [Self] = &[Self::First, Self::Last];
    const IDS: &'static [&'static str] = &["first", "last"];
    const NAMES: &'static str = "consolidation-tie\0first\0last";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CONSOLIDATION_TIE_ALLOWS_FIRST"),
            option_env!("WZ_POLICY_CONSOLIDATION_TIE_ALLOWS_LAST"),
        ],
        Self::DEFAULT as usize,
        BUILD_DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_CONSOLIDATION_TIE_ALLOWS_LAST"),
        Self::Last as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_CONSOLIDATION_TIE_ALLOWS_LAST"),
        Self::Last as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(_) if !Self::STATED => Self::unstated(),
        Some(value) => value,
        None => Self::First,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Build;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ConsolidationTie {
    /// Whether the build's environment states `consolidation-tie` (`WZ_POLICY_CONSOLIDATION_TIE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_CONSOLIDATION_TIE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Last,
            Original::Zenoh => Self::Last,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_CONSOLIDATION_TIE_ALLOWS_LAST"),
            Original::Zenoh => option_env!("WZ_POLICY_CONSOLIDATION_TIE_ALLOWS_LAST"),
            _ => None,
        };
        stated.is_some()
    }

    /// The value the build runs where its environment states no value of the policy: the own
    /// value of the original whose ABI it serves alone (`SERVED_ALONE`), where it states
    /// nothing of that value's allowance, as a policy only the build decides is built at one
    /// value; else the declared default.
    const fn unstated() -> Self {
        let Some(original) = SERVED_ALONE else {
            return Self::First;
        };
        let own = match original {
            Original::ZenohC => Self::Last,
            Original::Zenoh => Self::Last,
            _ => Self::First,
        };
        if Self::own_allowance_stated(original) {
            Self::First
        } else {
            own
        }
    }
}

const _: () = assert!(
    ConsolidationTie::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ConsolidationTie>(ConsolidationTie::DEFAULT as usize),
    "the default of consolidation-tie is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ConsolidationTie {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ConsolidationTie);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_consolidation_tie(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.consolidation_tie.get()
    }
}

/// How `held-payload-pieces` is held: in no byte when its domain is one value.
type HeldPayloadPiecesBound = Bound<HeldPayloadPieces, { HeldPayloadPieces::HELD }>;

impl PolicyValue for HeldPayloadPieces {
    const POLICY: &'static str = "held-payload-pieces";
    const ALL: &'static [Self] = &[Self::Whole, Self::Fragments];
    const IDS: &'static [&'static str] = &["whole", "fragments"];
    const NAMES: &'static str = "held-payload-pieces\0whole\0fragments";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_HELD_PAYLOAD_PIECES_ALLOWS_WHOLE"),
            option_env!("WZ_POLICY_HELD_PAYLOAD_PIECES_ALLOWS_FRAGMENTS"),
        ],
        Self::DEFAULT as usize,
        BUILD_DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Whole,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Build;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    HeldPayloadPieces::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<HeldPayloadPieces>(HeldPayloadPieces::DEFAULT as usize),
    "the default of held-payload-pieces is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for HeldPayloadPieces {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::HeldPayloadPieces);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_held_payload_pieces(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.held_payload_pieces.get()
    }
}

/// `keyexpr-canonical-only` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyexprCanonicalOnly {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl KeyexprCanonicalOnly {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY");
        policy_bool(stated, false)
    }
}

impl From<bool> for KeyexprCanonicalOnly {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<KeyexprCanonicalOnly> for bool {
    fn from(value: KeyexprCanonicalOnly) -> Self {
        value.is_on()
    }
}

impl Default for KeyexprCanonicalOnly {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `keyexpr-canonical-only` is held: in no byte when its domain is one value.
type KeyexprCanonicalOnlyBound = Bound<KeyexprCanonicalOnly, { KeyexprCanonicalOnly::HELD }>;

impl PolicyValue for KeyexprCanonicalOnly {
    const POLICY: &'static str = "keyexpr-canonical-only";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "keyexpr-canonical-only\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY_ALLOWS_OFF"),
            option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        BUILD_DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY_ALLOWS_ON"),
        Self::On as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(_) if !Self::STATED => Self::unstated(),
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Build;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl KeyexprCanonicalOnly {
    /// Whether the build's environment states `keyexpr-canonical-only` (`WZ_POLICY_KEYEXPR_CANONICAL_ONLY`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY_ALLOWS_ON"),
            Original::Zenoh => option_env!("WZ_POLICY_KEYEXPR_CANONICAL_ONLY_ALLOWS_ON"),
            _ => None,
        };
        stated.is_some()
    }

    /// The value the build runs where its environment states no value of the policy: the own
    /// value of the original whose ABI it serves alone (`SERVED_ALONE`), where it states
    /// nothing of that value's allowance, as a policy only the build decides is built at one
    /// value; else the declared default.
    const fn unstated() -> Self {
        let Some(original) = SERVED_ALONE else {
            return Self::Off;
        };
        let own = match original {
            Original::ZenohC => Self::On,
            Original::Zenoh => Self::On,
            _ => Self::Off,
        };
        if Self::own_allowance_stated(original) {
            Self::Off
        } else {
            own
        }
    }
}

const _: () = assert!(
    KeyexprCanonicalOnly::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<KeyexprCanonicalOnly>(KeyexprCanonicalOnly::DEFAULT as usize),
    "the default of keyexpr-canonical-only is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for KeyexprCanonicalOnly {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::KeyexprCanonicalOnly);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_keyexpr_canonical_only(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.keyexpr_canonical_only.get()
    }
}

/// How `router-declared-key` is held: in no byte when its domain is one value.
type RouterDeclaredKeyBound = Bound<RouterDeclaredKey, { RouterDeclaredKey::HELD }>;

impl PolicyValue for RouterDeclaredKey {
    const POLICY: &'static str = "router-declared-key";
    const ALL: &'static [Self] = &[Self::AsGiven, Self::Canon];
    const IDS: &'static [&'static str] = &["as-given", "canon"];
    const NAMES: &'static str = "router-declared-key\0as-given\0canon";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ROUTER_DECLARED_KEY_ALLOWS_AS_GIVEN"),
            option_env!("WZ_POLICY_ROUTER_DECLARED_KEY_ALLOWS_CANON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::AsGiven,
    };
    const SCOPE: Scope = Scope::Runtime;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    RouterDeclaredKey::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<RouterDeclaredKey>(RouterDeclaredKey::DEFAULT as usize),
    "the default of router-declared-key is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for RouterDeclaredKey {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::RouterDeclaredKey);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_router_declared_key(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.router_declared_key.get()
    }
}

/// How `redeclared-key-announce` is held: in no byte when its domain is one value.
type RedeclaredKeyAnnounceBound = Bound<RedeclaredKeyAnnounce, { RedeclaredKeyAnnounce::HELD }>;

impl PolicyValue for RedeclaredKeyAnnounce {
    const POLICY: &'static str = "redeclared-key-announce";
    const ALL: &'static [Self] = &[Self::Once, Self::Again];
    const IDS: &'static [&'static str] = &["once", "again"];
    const NAMES: &'static str = "redeclared-key-announce\0once\0again";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE_ALLOWS_ONCE"),
            option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE_ALLOWS_AGAIN"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE_ALLOWS_ONCE"),
        Self::Once as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE_ALLOWS_ONCE"),
        Self::Once as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Again,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl RedeclaredKeyAnnounce {
    /// Whether the build's environment states `redeclared-key-announce` (`WZ_POLICY_REDECLARED_KEY_ANNOUNCE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Once,
            Original::Zenoh => Self::Once,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE_ALLOWS_ONCE"),
            Original::Zenoh => option_env!("WZ_POLICY_REDECLARED_KEY_ANNOUNCE_ALLOWS_ONCE"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    RedeclaredKeyAnnounce::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<RedeclaredKeyAnnounce>(RedeclaredKeyAnnounce::DEFAULT as usize),
    "the default of redeclared-key-announce is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for RedeclaredKeyAnnounce {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::RedeclaredKeyAnnounce);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_redeclared_key_announce(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.redeclared_key_announce.get()
    }
}

/// How `reply-err-key` is held: in no byte when its domain is one value.
type ReplyErrKeyBound = Bound<ReplyErrKey, { ReplyErrKey::HELD }>;

impl PolicyValue for ReplyErrKey {
    const POLICY: &'static str = "reply-err-key";
    const ALL: &'static [Self] = &[Self::QueryKey, Self::Empty];
    const IDS: &'static [&'static str] = &["query-key", "empty"];
    const NAMES: &'static str = "reply-err-key\0query-key\0empty";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPLY_ERR_KEY_ALLOWS_QUERY_KEY"),
            option_env!("WZ_POLICY_REPLY_ERR_KEY_ALLOWS_EMPTY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_REPLY_ERR_KEY_ALLOWS_QUERY_KEY"),
        Self::QueryKey as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_REPLY_ERR_KEY_ALLOWS_QUERY_KEY"),
        Self::QueryKey as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Empty,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ReplyErrKey {
    /// Whether the build's environment states `reply-err-key` (`WZ_POLICY_REPLY_ERR_KEY`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_REPLY_ERR_KEY").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::QueryKey,
            Original::Zenoh => Self::QueryKey,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_REPLY_ERR_KEY_ALLOWS_QUERY_KEY"),
            Original::Zenoh => option_env!("WZ_POLICY_REPLY_ERR_KEY_ALLOWS_QUERY_KEY"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ReplyErrKey::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ReplyErrKey>(ReplyErrKey::DEFAULT as usize),
    "the default of reply-err-key is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for ReplyErrKey {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReplyErrKey);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reply_err_key(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reply_err_key.get()
    }
}

/// How `reply-err-qos` is held: in no byte when its domain is one value.
type ReplyErrQosBound = Bound<ReplyErrQos, { ReplyErrQos::HELD }>;

impl PolicyValue for ReplyErrQos {
    const POLICY: &'static str = "reply-err-qos";
    const ALL: &'static [Self] = &[Self::DataBlock, Self::Query];
    const IDS: &'static [&'static str] = &["data-block", "query"];
    const NAMES: &'static str = "reply-err-qos\0data-block\0query";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_DATA_BLOCK"),
            option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_QUERY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_QUERY"),
        Self::Query as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_QUERY"),
        Self::Query as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::DataBlock,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ReplyErrQos {
    /// The domain the build states of `reply-err-qos`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_DATA_BLOCK"),
            option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_QUERY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ReplyErrQos {
    /// Whether the build's environment states `reply-err-qos` (`WZ_POLICY_REPLY_ERR_QOS`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_REPLY_ERR_QOS").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Query,
            Original::Zenoh => Self::Query,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_QUERY"),
            Original::Zenoh => option_env!("WZ_POLICY_REPLY_ERR_QOS_ALLOWS_QUERY"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ReplyErrQos::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ReplyErrQos>(ReplyErrQos::DEFAULT as usize),
    "the default of reply-err-qos is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for ReplyErrQos {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ReplyErrQos);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_reply_err_qos(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.reply_err_qos.get()
    }
}

/// How `request-target` is held: in no byte when its domain is one value.
type RequestTargetBound = Bound<RequestTarget, { RequestTarget::HELD }>;

impl PolicyValue for RequestTarget {
    const POLICY: &'static str = "request-target";
    const ALL: &'static [Self] = &[Self::Omit, Self::Carry];
    const IDS: &'static [&'static str] = &["omit", "carry"];
    const NAMES: &'static str = "request-target\0omit\0carry";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_OMIT"),
            option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_CARRY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_CARRY"),
        Self::Carry as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_CARRY"),
        Self::Carry as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Omit,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl RequestTarget {
    /// The domain the build states of `request-target`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_OMIT"),
            option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_CARRY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl RequestTarget {
    /// Whether the build's environment states `request-target` (`WZ_POLICY_REQUEST_TARGET`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_REQUEST_TARGET").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Carry,
            Original::Zenoh => Self::Carry,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_CARRY"),
            Original::Zenoh => option_env!("WZ_POLICY_REQUEST_TARGET_ALLOWS_CARRY"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    RequestTarget::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<RequestTarget>(RequestTarget::DEFAULT as usize),
    "the default of request-target is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for RequestTarget {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::RequestTarget);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_request_target(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.request_target.get()
    }
}

/// How `consolidation-numbering` is held: in no byte when its domain is one value.
type ConsolidationNumberingBound = Bound<ConsolidationNumbering, { ConsolidationNumbering::HELD }>;

impl PolicyValue for ConsolidationNumbering {
    const POLICY: &'static str = "consolidation-numbering";
    const ALL: &'static [Self] = &[Self::NoneAtZero, Self::AutoAtZero];
    const IDS: &'static [&'static str] = &["none-at-zero", "auto-at-zero"];
    const NAMES: &'static str = "consolidation-numbering\0none-at-zero\0auto-at-zero";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_NONE_AT_ZERO"),
            option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_AUTO_AT_ZERO"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_AUTO_AT_ZERO"),
        Self::AutoAtZero as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_AUTO_AT_ZERO"),
        Self::AutoAtZero as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::NoneAtZero,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ConsolidationNumbering {
    /// The domain the build states of `consolidation-numbering`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_NONE_AT_ZERO"),
            option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_AUTO_AT_ZERO"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ConsolidationNumbering {
    /// Whether the build's environment states `consolidation-numbering` (`WZ_POLICY_CONSOLIDATION_NUMBERING`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::AutoAtZero,
            Original::Zenoh => Self::AutoAtZero,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => {
                option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_AUTO_AT_ZERO")
            }
            Original::Zenoh => option_env!("WZ_POLICY_CONSOLIDATION_NUMBERING_ALLOWS_AUTO_AT_ZERO"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ConsolidationNumbering::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ConsolidationNumbering>(ConsolidationNumbering::DEFAULT as usize),
    "the default of consolidation-numbering is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for ConsolidationNumbering {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ConsolidationNumbering);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_consolidation_numbering(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.consolidation_numbering.get()
    }
}

/// How `liveliness-interest-qos` is held: in no byte when its domain is one value.
type LivelinessInterestQosBound = Bound<LivelinessInterestQos, { LivelinessInterestQos::HELD }>;

impl PolicyValue for LivelinessInterestQos {
    const POLICY: &'static str = "liveliness-interest-qos";
    const ALL: &'static [Self] = &[Self::Omit, Self::Carry];
    const IDS: &'static [&'static str] = &["omit", "carry"];
    const NAMES: &'static str = "liveliness-interest-qos\0omit\0carry";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_OMIT"),
            option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_CARRY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_CARRY"),
        Self::Carry as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_CARRY"),
        Self::Carry as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Omit,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LivelinessInterestQos {
    /// The domain the build states of `liveliness-interest-qos`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_OMIT"),
            option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_CARRY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl LivelinessInterestQos {
    /// Whether the build's environment states `liveliness-interest-qos` (`WZ_POLICY_LIVELINESS_INTEREST_QOS`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Carry,
            Original::Zenoh => Self::Carry,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_CARRY"),
            Original::Zenoh => option_env!("WZ_POLICY_LIVELINESS_INTEREST_QOS_ALLOWS_CARRY"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LivelinessInterestQos::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LivelinessInterestQos>(LivelinessInterestQos::DEFAULT as usize),
    "the default of liveliness-interest-qos is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for LivelinessInterestQos {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LivelinessInterestQos);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_liveliness_interest_qos(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.liveliness_interest_qos.get()
    }
}

/// How `closed-entity-key` is held: in no byte when its domain is one value.
type ClosedEntityKeyBound = Bound<ClosedEntityKey, { ClosedEntityKey::HELD }>;

impl PolicyValue for ClosedEntityKey {
    const POLICY: &'static str = "closed-entity-key";
    const ALL: &'static [Self] = &[Self::Take, Self::Keep];
    const IDS: &'static [&'static str] = &["take", "keep"];
    const NAMES: &'static str = "closed-entity-key\0take\0keep";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_CLOSED_ENTITY_KEY_ALLOWS_TAKE"),
            option_env!("WZ_POLICY_CLOSED_ENTITY_KEY_ALLOWS_KEEP"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_CLOSED_ENTITY_KEY_ALLOWS_KEEP"),
        Self::Keep as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Take,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl ClosedEntityKey {
    /// The domain the build states of `closed-entity-key`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CLOSED_ENTITY_KEY_ALLOWS_TAKE"),
            option_env!("WZ_POLICY_CLOSED_ENTITY_KEY_ALLOWS_KEEP"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl ClosedEntityKey {
    /// Whether the build's environment states `closed-entity-key` (`WZ_POLICY_CLOSED_ENTITY_KEY`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_CLOSED_ENTITY_KEY").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Keep,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_CLOSED_ENTITY_KEY_ALLOWS_KEEP"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    ClosedEntityKey::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<ClosedEntityKey>(ClosedEntityKey::DEFAULT as usize),
    "the default of closed-entity-key is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for ClosedEntityKey {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::ClosedEntityKey);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_closed_entity_key(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.closed_entity_key.get()
    }
}

/// How `liveliness-interest-keyexprs` is held: in no byte when its domain is one value.
type LivelinessInterestKeyexprsBound =
    Bound<LivelinessInterestKeyexprs, { LivelinessInterestKeyexprs::HELD }>;

impl PolicyValue for LivelinessInterestKeyexprs {
    const POLICY: &'static str = "liveliness-interest-keyexprs";
    const ALL: &'static [Self] = &[Self::Ask, Self::Omit];
    const IDS: &'static [&'static str] = &["ask", "omit"];
    const NAMES: &'static str = "liveliness-interest-keyexprs\0ask\0omit";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LIVELINESS_INTEREST_KEYEXPRS_ALLOWS_ASK"),
            option_env!("WZ_POLICY_LIVELINESS_INTEREST_KEYEXPRS_ALLOWS_OMIT"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Ask,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    LivelinessInterestKeyexprs::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LivelinessInterestKeyexprs>(LivelinessInterestKeyexprs::DEFAULT as usize),
    "the default of liveliness-interest-keyexprs is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for LivelinessInterestKeyexprs {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LivelinessInterestKeyexprs);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_liveliness_interest_keyexprs(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.liveliness_interest_keyexprs.get()
    }
}

/// How `declared-key-announce` is held: in no byte when its domain is one value.
type DeclaredKeyAnnounceBound = Bound<DeclaredKeyAnnounce, { DeclaredKeyAnnounce::HELD }>;

impl PolicyValue for DeclaredKeyAnnounce {
    const POLICY: &'static str = "declared-key-announce";
    const ALL: &'static [Self] = &[Self::AtDeclare, Self::AtFirstEntity];
    const IDS: &'static [&'static str] = &["at-declare", "at-first-entity"];
    const NAMES: &'static str = "declared-key-announce\0at-declare\0at-first-entity";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DECLARED_KEY_ANNOUNCE_ALLOWS_AT_DECLARE"),
            option_env!("WZ_POLICY_DECLARED_KEY_ANNOUNCE_ALLOWS_AT_FIRST_ENTITY"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::AtDeclare,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    DeclaredKeyAnnounce::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<DeclaredKeyAnnounce>(DeclaredKeyAnnounce::DEFAULT as usize),
    "the default of declared-key-announce is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for DeclaredKeyAnnounce {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DeclaredKeyAnnounce);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_declared_key_announce(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.declared_key_announce.get()
    }
}

/// How `declared-key-retire` is held: in no byte when its domain is one value.
type DeclaredKeyRetireBound = Bound<DeclaredKeyRetire, { DeclaredKeyRetire::HELD }>;

impl PolicyValue for DeclaredKeyRetire {
    const POLICY: &'static str = "declared-key-retire";
    const ALL: &'static [Self] = &[Self::AtUndeclare, Self::AtClose];
    const IDS: &'static [&'static str] = &["at-undeclare", "at-close"];
    const NAMES: &'static str = "declared-key-retire\0at-undeclare\0at-close";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_DECLARED_KEY_RETIRE_ALLOWS_AT_UNDECLARE"),
            option_env!("WZ_POLICY_DECLARED_KEY_RETIRE_ALLOWS_AT_CLOSE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::AtUndeclare,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    DeclaredKeyRetire::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<DeclaredKeyRetire>(DeclaredKeyRetire::DEFAULT as usize),
    "the default of declared-key-retire is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for DeclaredKeyRetire {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::DeclaredKeyRetire);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_declared_key_retire(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.declared_key_retire.get()
    }
}

/// How `retraction-naming` is held: in no byte when its domain is one value.
type RetractionNamingBound = Bound<RetractionNaming, { RetractionNaming::HELD }>;

impl PolicyValue for RetractionNaming {
    const POLICY: &'static str = "retraction-naming";
    const ALL: &'static [Self] = &[Self::None, Self::Declared, Self::Package];
    const IDS: &'static [&'static str] = &["none", "declared", "package"];
    const NAMES: &'static str = "retraction-naming\0none\0declared\0package";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_NONE"),
            option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_DECLARED"),
            option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_PACKAGE"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_NONE"),
        Self::None as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_NONE"),
        Self::None as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    )
    .only_if_asked(
        option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_PACKAGE"),
        Self::Package as usize,
        Self::DEFAULT as usize,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Declared,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl RetractionNaming {
    /// Whether the build's environment states `retraction-naming` (`WZ_POLICY_RETRACTION_NAMING`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_RETRACTION_NAMING").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::None,
            Original::Zenoh => Self::None,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_NONE"),
            Original::Zenoh => option_env!("WZ_POLICY_RETRACTION_NAMING_ALLOWS_NONE"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    RetractionNaming::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<RetractionNaming>(RetractionNaming::DEFAULT as usize),
    "the default of retraction-naming is outside its WZ_POLICY_*_ALLOWS_*"
);

const _: () = assert!(
    crate::policy_binding::package_answers::<RetractionNaming>(
        RetractionNaming::Package as usize,
        <wz_package_slot::Selected as wz_package_face::Package>::RETRACTION_NAME.is_some(),
    ),
    "retraction-naming allows `package`, and the package crate of this build states no RETRACTION_NAME"
);

impl PolicyField for RetractionNaming {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::RetractionNaming);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_retraction_naming(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.retraction_naming.get()
    }
}

/// How `entity-key-declaration` is held: in no byte when its domain is one value.
type EntityKeyDeclarationBound = Bound<EntityKeyDeclaration, { EntityKeyDeclaration::HELD }>;

impl PolicyValue for EntityKeyDeclaration {
    const POLICY: &'static str = "entity-key-declaration";
    const ALL: &'static [Self] = &[Self::Zenoh, Self::ZenohPico];
    const IDS: &'static [&'static str] = &["zenoh", "zenoh-pico"];
    const NAMES: &'static str = "entity-key-declaration\0zenoh\0zenoh-pico";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION_ALLOWS_ZENOH"),
            option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION_ALLOWS_ZENOH_PICO"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION_ALLOWS_ZENOH"),
        Self::Zenoh as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION_ALLOWS_ZENOH"),
        Self::Zenoh as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::ZenohPico,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl EntityKeyDeclaration {
    /// Whether the build's environment states `entity-key-declaration` (`WZ_POLICY_ENTITY_KEY_DECLARATION`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Zenoh,
            Original::Zenoh => Self::Zenoh,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION_ALLOWS_ZENOH"),
            Original::Zenoh => option_env!("WZ_POLICY_ENTITY_KEY_DECLARATION_ALLOWS_ZENOH"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    EntityKeyDeclaration::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<EntityKeyDeclaration>(EntityKeyDeclaration::DEFAULT as usize),
    "the default of entity-key-declaration is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for EntityKeyDeclaration {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::EntityKeyDeclaration);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_entity_key_declaration(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.entity_key_declaration.get()
    }
}

/// `close-tells-peers` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseTellsPeers {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl CloseTellsPeers {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_CLOSE_TELLS_PEERS");
        policy_bool(stated, false)
    }
}

impl From<bool> for CloseTellsPeers {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<CloseTellsPeers> for bool {
    fn from(value: CloseTellsPeers) -> Self {
        value.is_on()
    }
}

impl Default for CloseTellsPeers {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `close-tells-peers` is held: in no byte when its domain is one value.
type CloseTellsPeersBound = Bound<CloseTellsPeers, { CloseTellsPeers::HELD }>;

impl PolicyValue for CloseTellsPeers {
    const POLICY: &'static str = "close-tells-peers";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "close-tells-peers\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_CLOSE_TELLS_PEERS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CLOSE_TELLS_PEERS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-close-tells-peers"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl CloseTellsPeers {
    /// The domain the build states of `close-tells-peers`, read as though it carried
    /// `carries-close-tells-peers`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CLOSE_TELLS_PEERS_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CLOSE_TELLS_PEERS_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    CloseTellsPeers::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<CloseTellsPeers>(CloseTellsPeers::DEFAULT as usize),
    "the default of close-tells-peers is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-close-tells-peers")]
impl PolicyField for CloseTellsPeers {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::CloseTellsPeers);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_close_tells_peers(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.close_tells_peers.get()
    }
}

/// `initial-final-every-peer-link` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialFinalEveryPeerLink {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl InitialFinalEveryPeerLink {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_INITIAL_FINAL_EVERY_PEER_LINK");
        policy_bool(stated, false)
    }
}

impl From<bool> for InitialFinalEveryPeerLink {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<InitialFinalEveryPeerLink> for bool {
    fn from(value: InitialFinalEveryPeerLink) -> Self {
        value.is_on()
    }
}

impl Default for InitialFinalEveryPeerLink {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `initial-final-every-peer-link` is held: in no byte when its domain is one value.
type InitialFinalEveryPeerLinkBound =
    Bound<InitialFinalEveryPeerLink, { InitialFinalEveryPeerLink::HELD }>;

impl PolicyValue for InitialFinalEveryPeerLink {
    const POLICY: &'static str = "initial-final-every-peer-link";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "initial-final-every-peer-link\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_INITIAL_FINAL_EVERY_PEER_LINK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_INITIAL_FINAL_EVERY_PEER_LINK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-initial-final-every-peer-link"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl InitialFinalEveryPeerLink {
    /// The domain the build states of `initial-final-every-peer-link`, read as though it carried
    /// `carries-initial-final-every-peer-link`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_INITIAL_FINAL_EVERY_PEER_LINK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_INITIAL_FINAL_EVERY_PEER_LINK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    InitialFinalEveryPeerLink::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<InitialFinalEveryPeerLink>(InitialFinalEveryPeerLink::DEFAULT as usize),
    "the default of initial-final-every-peer-link is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-initial-final-every-peer-link")]
impl PolicyField for InitialFinalEveryPeerLink {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::InitialFinalEveryPeerLink);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_initial_final_every_peer_link(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.initial_final_every_peer_link.get()
    }
}

/// `congestion-control-check` as a value; [`SessionPolicy`] reads it as a `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CongestionControlCheck {
    /// `off`.
    Off,
    /// `on`.
    On,
}

impl CongestionControlCheck {
    /// The value as the declaration, the Kconfig and the environment spell it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The value as the `bool` the accessor of [`SessionPolicy`] reads.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    const fn from_bool(on: bool) -> Self {
        if on {
            Self::On
        } else {
            Self::Off
        }
    }

    const fn stated() -> Option<bool> {
        let stated = option_env!("WZ_POLICY_CONGESTION_CONTROL_CHECK");
        policy_bool(stated, false)
    }
}

impl From<bool> for CongestionControlCheck {
    fn from(on: bool) -> Self {
        Self::from_bool(on)
    }
}

impl From<CongestionControlCheck> for bool {
    fn from(value: CongestionControlCheck) -> Self {
        value.is_on()
    }
}

impl Default for CongestionControlCheck {
    /// The build default; a machine reads the value of the snapshot it is handed instead.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How `congestion-control-check` is held: in no byte when its domain is one value.
type CongestionControlCheckBound = Bound<CongestionControlCheck, { CongestionControlCheck::HELD }>;

impl PolicyValue for CongestionControlCheck {
    const POLICY: &'static str = "congestion-control-check";
    const ALL: &'static [Self] = &[Self::Off, Self::On];
    const IDS: &'static [&'static str] = &["off", "on"];
    const NAMES: &'static str = "congestion-control-check\0off\0on";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_CONGESTION_CONTROL_CHECK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CONGESTION_CONTROL_CHECK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-congestion-control-check"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(on) => Self::from_bool(on),
        None => Self::Off,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl CongestionControlCheck {
    /// The domain the build states of `congestion-control-check`, read as though it carried
    /// `carries-congestion-control-check`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_CONGESTION_CONTROL_CHECK_ALLOWS_OFF"),
            option_env!("WZ_POLICY_CONGESTION_CONTROL_CHECK_ALLOWS_ON"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

const _: () = assert!(
    CongestionControlCheck::stated().is_some(),
    "a WZ_POLICY_* value of a bool policy is neither `on` nor `off`"
);

const _: () = assert!(
    default_is_allowed::<CongestionControlCheck>(CongestionControlCheck::DEFAULT as usize),
    "the default of congestion-control-check is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-congestion-control-check")]
impl PolicyField for CongestionControlCheck {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::CongestionControlCheck);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_congestion_control_check(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.congestion_control_check.get()
    }
}

/// How `initial-push-interest-id` is held: in no byte when its domain is one value.
type InitialPushInterestIdBound = Bound<InitialPushInterestId, { InitialPushInterestId::HELD }>;

impl PolicyValue for InitialPushInterestId {
    const POLICY: &'static str = "initial-push-interest-id";
    const ALL: &'static [Self] = &[Self::None, Self::Zero];
    const IDS: &'static [&'static str] = &["none", "zero"];
    const NAMES: &'static str = "initial-push-interest-id\0none\0zero";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID_ALLOWS_NONE"),
            option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID_ALLOWS_ZERO"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID_ALLOWS_NONE"),
        Self::None as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID_ALLOWS_NONE"),
        Self::None as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Zero,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl InitialPushInterestId {
    /// Whether the build's environment states `initial-push-interest-id` (`WZ_POLICY_INITIAL_PUSH_INTEREST_ID`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::None,
            Original::Zenoh => Self::None,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID_ALLOWS_NONE"),
            Original::Zenoh => option_env!("WZ_POLICY_INITIAL_PUSH_INTEREST_ID_ALLOWS_NONE"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    InitialPushInterestId::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<InitialPushInterestId>(InitialPushInterestId::DEFAULT as usize),
    "the default of initial-push-interest-id is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for InitialPushInterestId {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::InitialPushInterestId);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_initial_push_interest_id(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.initial_push_interest_id.get()
    }
}

/// How `initial-push-remote` is held: in no byte when its domain is one value.
type InitialPushRemoteBound = Bound<InitialPushRemote, { InitialPushRemote::HELD }>;

impl PolicyValue for InitialPushRemote {
    const POLICY: &'static str = "initial-push-remote";
    const ALL: &'static [Self] = &[Self::AnyRole, Self::NorthBoundPeer];
    const IDS: &'static [&'static str] = &["any-role", "north-bound-peer"];
    const NAMES: &'static str = "initial-push-remote\0any-role\0north-bound-peer";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_ANY_ROLE"),
            option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_NORTH_BOUND_PEER"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_NORTH_BOUND_PEER"),
        Self::NorthBoundPeer as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-zenoh-session-rules"),
    )
    .keeping(
        option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_NORTH_BOUND_PEER"),
        Self::NorthBoundPeer as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-zenoh-session-rules"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::AnyRole,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl InitialPushRemote {
    /// The domain the build states of `initial-push-remote`, read as though it carried
    /// `carries-zenoh-session-rules`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_ANY_ROLE"),
            option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_NORTH_BOUND_PEER"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl InitialPushRemote {
    /// Whether the build's environment states `initial-push-remote` (`WZ_POLICY_INITIAL_PUSH_REMOTE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::NorthBoundPeer,
            Original::Zenoh => Self::NorthBoundPeer,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => {
                option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_NORTH_BOUND_PEER")
            }
            Original::Zenoh => option_env!("WZ_POLICY_INITIAL_PUSH_REMOTE_ALLOWS_NORTH_BOUND_PEER"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    InitialPushRemote::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<InitialPushRemote>(InitialPushRemote::DEFAULT as usize),
    "the default of initial-push-remote is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-zenoh-session-rules")]
impl PolicyField for InitialPushRemote {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::InitialPushRemote);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_initial_push_remote(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.initial_push_remote.get()
    }
}

/// How `link-refusal` is held: in no byte when its domain is one value.
type LinkRefusalBound = Bound<LinkRefusal, { LinkRefusal::HELD }>;

impl PolicyValue for LinkRefusal {
    const POLICY: &'static str = "link-refusal";
    const ALL: &'static [Self] = &[Self::CloseWithReason, Self::Fin];
    const IDS: &'static [&'static str] = &["close-with-reason", "fin"];
    const NAMES: &'static str = "link-refusal\0close-with-reason\0fin";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LINK_REFUSAL_ALLOWS_CLOSE_WITH_REASON"),
            option_env!("WZ_POLICY_LINK_REFUSAL_ALLOWS_FIN"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_LINK_REFUSAL_ALLOWS_CLOSE_WITH_REASON"),
        Self::CloseWithReason as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_LINK_REFUSAL_ALLOWS_CLOSE_WITH_REASON"),
        Self::CloseWithReason as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Fin,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LinkRefusal {
    /// Whether the build's environment states `link-refusal` (`WZ_POLICY_LINK_REFUSAL`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LINK_REFUSAL").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::CloseWithReason,
            Original::Zenoh => Self::CloseWithReason,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LINK_REFUSAL_ALLOWS_CLOSE_WITH_REASON"),
            Original::Zenoh => option_env!("WZ_POLICY_LINK_REFUSAL_ALLOWS_CLOSE_WITH_REASON"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    LinkRefusal::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LinkRefusal>(LinkRefusal::DEFAULT as usize),
    "the default of link-refusal is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for LinkRefusal {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LinkRefusal);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_link_refusal(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.link_refusal.get()
    }
}

/// How `establishment-failure` is held: in no byte when its domain is one value.
type EstablishmentFailureBound = Bound<EstablishmentFailure, { EstablishmentFailure::HELD }>;

impl PolicyValue for EstablishmentFailure {
    const POLICY: &'static str = "establishment-failure";
    const ALL: &'static [Self] = &[Self::CloseWithReason, Self::Fin];
    const IDS: &'static [&'static str] = &["close-with-reason", "fin"];
    const NAMES: &'static str = "establishment-failure\0close-with-reason\0fin";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE_ALLOWS_CLOSE_WITH_REASON"),
            option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE_ALLOWS_FIN"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE_ALLOWS_CLOSE_WITH_REASON"),
        Self::CloseWithReason as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE_ALLOWS_CLOSE_WITH_REASON"),
        Self::CloseWithReason as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Fin,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl EstablishmentFailure {
    /// Whether the build's environment states `establishment-failure` (`WZ_POLICY_ESTABLISHMENT_FAILURE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::CloseWithReason,
            Original::Zenoh => Self::CloseWithReason,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => {
                option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE_ALLOWS_CLOSE_WITH_REASON")
            }
            Original::Zenoh => {
                option_env!("WZ_POLICY_ESTABLISHMENT_FAILURE_ALLOWS_CLOSE_WITH_REASON")
            }
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    EstablishmentFailure::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<EstablishmentFailure>(EstablishmentFailure::DEFAULT as usize),
    "the default of establishment-failure is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for EstablishmentFailure {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::EstablishmentFailure);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_establishment_failure(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.establishment_failure.get()
    }
}

/// How `link-activation` is held: in no byte when its domain is one value.
type LinkActivationBound = Bound<LinkActivation, { LinkActivation::HELD }>;

impl PolicyValue for LinkActivation {
    const POLICY: &'static str = "link-activation";
    const ALL: &'static [Self] = &[Self::AtOpen, Self::AtFirstRun];
    const IDS: &'static [&'static str] = &["at-open", "at-first-run"];
    const NAMES: &'static str = "link-activation\0at-open\0at-first-run";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LINK_ACTIVATION_ALLOWS_AT_OPEN"),
            option_env!("WZ_POLICY_LINK_ACTIVATION_ALLOWS_AT_FIRST_RUN"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::AtOpen,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

const _: () = assert!(
    LinkActivation::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LinkActivation>(LinkActivation::DEFAULT as usize),
    "the default of link-activation is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for LinkActivation {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LinkActivation);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_link_activation(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.link_activation.get()
    }
}

/// How `lease-expiry` is held: in no byte when its domain is one value.
type LeaseExpiryBound = Bound<LeaseExpiry, { LeaseExpiry::HELD }>;

impl PolicyValue for LeaseExpiry {
    const POLICY: &'static str = "lease-expiry";
    const ALL: &'static [Self] = &[Self::AfterLastReceipt, Self::OnceALease];
    const IDS: &'static [&'static str] = &["after-last-receipt", "once-a-lease"];
    const NAMES: &'static str = "lease-expiry\0after-last-receipt\0once-a-lease";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_LEASE_EXPIRY_ALLOWS_AFTER_LAST_RECEIPT"),
            option_env!("WZ_POLICY_LEASE_EXPIRY_ALLOWS_ONCE_A_LEASE"),
        ],
        Self::DEFAULT as usize,
        BUILD_DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_LEASE_EXPIRY_ALLOWS_AFTER_LAST_RECEIPT"),
        Self::AfterLastReceipt as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_LEASE_EXPIRY_ALLOWS_AFTER_LAST_RECEIPT"),
        Self::AfterLastReceipt as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(_) if !Self::STATED => Self::unstated(),
        Some(value) => value,
        None => Self::OnceALease,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Build;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl LeaseExpiry {
    /// Whether the build's environment states `lease-expiry` (`WZ_POLICY_LEASE_EXPIRY`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_LEASE_EXPIRY").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::AfterLastReceipt,
            Original::Zenoh => Self::AfterLastReceipt,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_LEASE_EXPIRY_ALLOWS_AFTER_LAST_RECEIPT"),
            Original::Zenoh => option_env!("WZ_POLICY_LEASE_EXPIRY_ALLOWS_AFTER_LAST_RECEIPT"),
            _ => None,
        };
        stated.is_some()
    }

    /// The value the build runs where its environment states no value of the policy: the own
    /// value of the original whose ABI it serves alone (`SERVED_ALONE`), where it states
    /// nothing of that value's allowance, as a policy only the build decides is built at one
    /// value; else the declared default.
    const fn unstated() -> Self {
        let Some(original) = SERVED_ALONE else {
            return Self::OnceALease;
        };
        let own = match original {
            Original::ZenohC => Self::AfterLastReceipt,
            Original::Zenoh => Self::AfterLastReceipt,
            _ => Self::OnceALease,
        };
        if Self::own_allowance_stated(original) {
            Self::OnceALease
        } else {
            own
        }
    }
}

const _: () = assert!(
    LeaseExpiry::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<LeaseExpiry>(LeaseExpiry::DEFAULT as usize),
    "the default of lease-expiry is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for LeaseExpiry {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::LeaseExpiry);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_lease_expiry(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.lease_expiry.get()
    }
}

/// How `endpoint-pair-rule` is held: in no byte when its domain is one value.
type EndpointPairRuleBound = Bound<EndpointPairRule, { EndpointPairRule::HELD }>;

impl PolicyValue for EndpointPairRule {
    const POLICY: &'static str = "endpoint-pair-rule";
    const ALL: &'static [Self] = &[Self::Pico, Self::Zenoh];
    const IDS: &'static [&'static str] = &["pico", "zenoh"];
    const NAMES: &'static str = "endpoint-pair-rule\0pico\0zenoh";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE_ALLOWS_PICO"),
            option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE_ALLOWS_ZENOH"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE_ALLOWS_ZENOH"),
        Self::Zenoh as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE_ALLOWS_ZENOH"),
        Self::Zenoh as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Pico,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::None;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl EndpointPairRule {
    /// Whether the build's environment states `endpoint-pair-rule` (`WZ_POLICY_ENDPOINT_PAIR_RULE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Zenoh,
            Original::Zenoh => Self::Zenoh,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE_ALLOWS_ZENOH"),
            Original::Zenoh => option_env!("WZ_POLICY_ENDPOINT_PAIR_RULE_ALLOWS_ZENOH"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    EndpointPairRule::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<EndpointPairRule>(EndpointPairRule::DEFAULT as usize),
    "the default of endpoint-pair-rule is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for EndpointPairRule {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::EndpointPairRule);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_endpoint_pair_rule(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.endpoint_pair_rule.get()
    }
}

/// How `known-peer-mismatch` is held: in no byte when its domain is one value.
type KnownPeerMismatchBound = Bound<KnownPeerMismatch, { KnownPeerMismatch::HELD }>;

impl PolicyValue for KnownPeerMismatch {
    const POLICY: &'static str = "known-peer-mismatch";
    const ALL: &'static [Self] = &[Self::EndTransport, Self::ForgetPeer];
    const IDS: &'static [&'static str] = &["end-transport", "forget-peer"];
    const NAMES: &'static str = "known-peer-mismatch\0end-transport\0forget-peer";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH_ALLOWS_END_TRANSPORT"),
            option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH_ALLOWS_FORGET_PEER"),
        ],
        Self::DEFAULT as usize,
        BUILD_DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH_ALLOWS_END_TRANSPORT"),
        Self::EndTransport as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH_ALLOWS_END_TRANSPORT"),
        Self::EndTransport as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(_) if !Self::STATED => Self::unstated(),
        Some(value) => value,
        None => Self::ForgetPeer,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Build;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl KnownPeerMismatch {
    /// Whether the build's environment states `known-peer-mismatch` (`WZ_POLICY_KNOWN_PEER_MISMATCH`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::EndTransport,
            Original::Zenoh => Self::EndTransport,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH_ALLOWS_END_TRANSPORT"),
            Original::Zenoh => option_env!("WZ_POLICY_KNOWN_PEER_MISMATCH_ALLOWS_END_TRANSPORT"),
            _ => None,
        };
        stated.is_some()
    }

    /// The value the build runs where its environment states no value of the policy: the own
    /// value of the original whose ABI it serves alone (`SERVED_ALONE`), where it states
    /// nothing of that value's allowance, as a policy only the build decides is built at one
    /// value; else the declared default.
    const fn unstated() -> Self {
        let Some(original) = SERVED_ALONE else {
            return Self::ForgetPeer;
        };
        let own = match original {
            Original::ZenohC => Self::EndTransport,
            Original::Zenoh => Self::EndTransport,
            _ => Self::ForgetPeer,
        };
        if Self::own_allowance_stated(original) {
            Self::ForgetPeer
        } else {
            own
        }
    }
}

const _: () = assert!(
    KnownPeerMismatch::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<KnownPeerMismatch>(KnownPeerMismatch::DEFAULT as usize),
    "the default of known-peer-mismatch is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for KnownPeerMismatch {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::KnownPeerMismatch);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_known_peer_mismatch(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.known_peer_mismatch.get()
    }
}

/// How `group-join-rule` is held: in no byte when its domain is one value.
type GroupJoinRuleBound = Bound<GroupJoinRule, { GroupJoinRule::HELD }>;

impl PolicyValue for GroupJoinRule {
    const POLICY: &'static str = "group-join-rule";
    const ALL: &'static [Self] = &[Self::Zenoh, Self::Pico];
    const IDS: &'static [&'static str] = &["zenoh", "pico"];
    const NAMES: &'static str = "group-join-rule\0zenoh\0pico";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_GROUP_JOIN_RULE_ALLOWS_ZENOH"),
            option_env!("WZ_POLICY_GROUP_JOIN_RULE_ALLOWS_PICO"),
        ],
        Self::DEFAULT as usize,
        BUILD_DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_GROUP_JOIN_RULE_ALLOWS_ZENOH"),
        Self::Zenoh as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_GROUP_JOIN_RULE_ALLOWS_ZENOH"),
        Self::Zenoh as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(_) if !Self::STATED => Self::unstated(),
        Some(value) => value,
        None => Self::Pico,
    };
    const SCOPE: Scope = Scope::Link;
    const BINDING: Binding = Binding::Build;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl GroupJoinRule {
    /// Whether the build's environment states `group-join-rule` (`WZ_POLICY_GROUP_JOIN_RULE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_GROUP_JOIN_RULE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Zenoh,
            Original::Zenoh => Self::Zenoh,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_GROUP_JOIN_RULE_ALLOWS_ZENOH"),
            Original::Zenoh => option_env!("WZ_POLICY_GROUP_JOIN_RULE_ALLOWS_ZENOH"),
            _ => None,
        };
        stated.is_some()
    }

    /// The value the build runs where its environment states no value of the policy: the own
    /// value of the original whose ABI it serves alone (`SERVED_ALONE`), where it states
    /// nothing of that value's allowance, as a policy only the build decides is built at one
    /// value; else the declared default.
    const fn unstated() -> Self {
        let Some(original) = SERVED_ALONE else {
            return Self::Pico;
        };
        let own = match original {
            Original::ZenohC => Self::Zenoh,
            Original::Zenoh => Self::Zenoh,
            _ => Self::Pico,
        };
        if Self::own_allowance_stated(original) {
            Self::Pico
        } else {
            own
        }
    }
}

const _: () = assert!(
    GroupJoinRule::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<GroupJoinRule>(GroupJoinRule::DEFAULT as usize),
    "the default of group-join-rule is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for GroupJoinRule {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::GroupJoinRule);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_group_join_rule(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.group_join_rule.get()
    }
}

/// How `peer-asks-peers-entities` is held: in no byte when its domain is one value.
type PeerAsksPeersEntitiesBound = Bound<PeerAsksPeersEntities, { PeerAsksPeersEntities::HELD }>;

impl PolicyValue for PeerAsksPeersEntities {
    const POLICY: &'static str = "peer-asks-peers-entities";
    const ALL: &'static [Self] = &[Self::Never, Self::WhenARouter];
    const IDS: &'static [&'static str] = &["never", "when-a-router"];
    const NAMES: &'static str = "peer-asks-peers-entities\0never\0when-a-router";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES_ALLOWS_NEVER"),
            option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES_ALLOWS_WHEN_A_ROUTER"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES_ALLOWS_NEVER"),
        Self::Never as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES_ALLOWS_NEVER"),
        Self::Never as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::WhenARouter,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl PeerAsksPeersEntities {
    /// Whether the build's environment states `peer-asks-peers-entities` (`WZ_POLICY_PEER_ASKS_PEERS_ENTITIES`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Never,
            Original::Zenoh => Self::Never,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES_ALLOWS_NEVER"),
            Original::Zenoh => option_env!("WZ_POLICY_PEER_ASKS_PEERS_ENTITIES_ALLOWS_NEVER"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    PeerAsksPeersEntities::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<PeerAsksPeersEntities>(PeerAsksPeersEntities::DEFAULT as usize),
    "the default of peer-asks-peers-entities is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for PeerAsksPeersEntities {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::PeerAsksPeersEntities);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_peer_asks_peers_entities(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.peer_asks_peers_entities.get()
    }
}

/// How `peer-ends-asks-on-peers` is held: in no byte when its domain is one value.
type PeerEndsAsksOnPeersBound = Bound<PeerEndsAsksOnPeers, { PeerEndsAsksOnPeers::HELD }>;

impl PolicyValue for PeerEndsAsksOnPeers {
    const POLICY: &'static str = "peer-ends-asks-on-peers";
    const ALL: &'static [Self] = &[Self::Never, Self::Always];
    const IDS: &'static [&'static str] = &["never", "always"];
    const NAMES: &'static str = "peer-ends-asks-on-peers\0never\0always";
    const DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS_ALLOWS_NEVER"),
            option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS_ALLOWS_ALWAYS"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    )
    .keeping(
        option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS_ALLOWS_NEVER"),
        Self::Never as usize,
        !Self::STATED && cfg!(feature = "original-zenoh-c"),
    )
    .keeping(
        option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS_ALLOWS_NEVER"),
        Self::Never as usize,
        !Self::STATED && cfg!(feature = "original-zenoh"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Always,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Visible;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl PeerEndsAsksOnPeers {
    /// Whether the build's environment states `peer-ends-asks-on-peers` (`WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::Never,
            Original::Zenoh => Self::Never,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS_ALLOWS_NEVER"),
            Original::Zenoh => option_env!("WZ_POLICY_PEER_ENDS_ASKS_ON_PEERS_ALLOWS_NEVER"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    PeerEndsAsksOnPeers::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<PeerEndsAsksOnPeers>(PeerEndsAsksOnPeers::DEFAULT as usize),
    "the default of peer-ends-asks-on-peers is outside its WZ_POLICY_*_ALLOWS_*"
);

impl PolicyField for PeerEndsAsksOnPeers {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::PeerEndsAsksOnPeers);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_peer_ends_asks_on_peers(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.peer_ends_asks_on_peers.get()
    }
}

/// How `keep-alive-pace` is held: in no byte when its domain is one value.
type KeepAlivePaceBound = Bound<KeepAlivePace, { KeepAlivePace::HELD }>;

impl PolicyValue for KeepAlivePace {
    const POLICY: &'static str = "keep-alive-pace";
    const ALL: &'static [Self] = &[Self::Tick, Self::AfterLastSend];
    const IDS: &'static [&'static str] = &["tick", "after-last-send"];
    const NAMES: &'static str = "keep-alive-pace\0tick\0after-last-send";
    const DOMAIN: Domain<Self> = Domain::from_stated_carried(
        &[
            option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_TICK"),
            option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_AFTER_LAST_SEND"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
        cfg!(feature = "carries-keep-alive-after-send"),
    )
    .keeping(
        option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_AFTER_LAST_SEND"),
        Self::AfterLastSend as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh-c")
            && cfg!(feature = "carries-keep-alive-after-send"),
    )
    .keeping(
        option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_AFTER_LAST_SEND"),
        Self::AfterLastSend as usize,
        !Self::STATED
            && cfg!(feature = "original-zenoh")
            && cfg!(feature = "carries-keep-alive-after-send"),
    );
    const DEFAULT: Self = match Self::stated() {
        Some(value) => value,
        None => Self::Tick,
    };
    const SCOPE: Scope = Scope::Session;
    const BINDING: Binding = Binding::Open;
    const MUTABILITY: Mutability = Mutability::Fixed;
    const WIRE: Wire = Wire::Timing;
    const BOUNDARY: Option<&'static str> = None;

    fn index(self) -> usize {
        self as usize
    }
}

impl KeepAlivePace {
    /// The domain the build states of `keep-alive-pace`, read as though it carried
    /// `carries-keep-alive-after-send`: [`PolicyValue::DOMAIN`] where it does; where it does not,
    /// that domain is the first value, which runs none of that code, alone.
    pub const STATED_DOMAIN: Domain<Self> = Domain::from_stated(
        &[
            option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_TICK"),
            option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_AFTER_LAST_SEND"),
        ],
        Self::DEFAULT as usize,
        DEFAULTS_ONLY,
    );
}

impl KeepAlivePace {
    /// Whether the build's environment states `keep-alive-pace` (`WZ_POLICY_KEEP_ALIVE_PACE`), which
    /// then holds over every original's own value.
    pub const STATED: bool = option_env!("WZ_POLICY_KEEP_ALIVE_PACE").is_some();

    /// The value a session of an ABI that stands in for `original` opens at: what the
    /// build's environment states, else that original's own where the build's domain
    /// holds it, else the build default.
    pub const fn of_original(original: Original) -> Self {
        let own = match original {
            Original::ZenohC => Self::AfterLastSend,
            Original::Zenoh => Self::AfterLastSend,
            _ => Self::DEFAULT,
        };
        if !Self::STATED && Self::DOMAIN.contains_index(own as usize) {
            own
        } else {
            Self::DEFAULT
        }
    }

    /// Whether the build's environment states the allowance of `original`'s own value, which
    /// then decides alone whether the domain holds it.
    pub const fn own_allowance_stated(original: Original) -> bool {
        let stated = match original {
            Original::ZenohC => option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_AFTER_LAST_SEND"),
            Original::Zenoh => option_env!("WZ_POLICY_KEEP_ALIVE_PACE_ALLOWS_AFTER_LAST_SEND"),
            _ => None,
        };
        stated.is_some()
    }
}

const _: () = assert!(
    KeepAlivePace::stated().is_some(),
    "a WZ_POLICY_* value is not one of its policy's choices"
);

const _: () = assert!(
    default_is_allowed::<KeepAlivePace>(KeepAlivePace::DEFAULT as usize),
    "the default of keep-alive-pace is outside its WZ_POLICY_*_ALLOWS_*"
);

#[cfg(feature = "carries-keep-alive-after-send")]
impl PolicyField for KeepAlivePace {
    const FIELD: FieldAt = FieldAt::Snapshot(SnapshotField::KeepAlivePace);

    fn select_in(policy: &mut SessionPolicy, value: Self) -> Result<(), OutsideDomain<Self>> {
        policy.select_keep_alive_pace(value)
    }

    fn held_in(policy: &SessionPolicy) -> Self {
        policy.keep_alive_pace.get()
    }
}

/// Whether the build carries the capability of each policy one turns on, in the order of
/// [`POLICIES`]: a policy it does not carry has no row there.
const CARRIED: [bool; 57] = [
    cfg!(feature = "carries-multicast-loopback"),
    cfg!(feature = "carries-switch-doors"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-declaration-sync-lose-link"),
    cfg!(feature = "carries-keyexpr-declare-on-interest"),
    cfg!(feature = "carries-multicast-declarations"),
    cfg!(feature = "carries-local-subscriber"),
    cfg!(feature = "carries-local-queryable"),
    cfg!(feature = "carries-advanced-source-retention"),
    cfg!(feature = "carries-advanced-node-clock"),
    cfg!(feature = "carries-advanced-time-grammar"),
    cfg!(feature = "carries-scout-group-socket"),
    cfg!(feature = "carries-scout-wildcard-ask"),
    cfg!(feature = "carries-scout-rx-verdicts"),
    cfg!(feature = "carries-scouting-ext-read-past"),
    cfg!(feature = "carries-tx-fragment-credit"),
    cfg!(feature = "carries-tx-held-wait"),
    cfg!(feature = "carries-dial-in-flight"),
    cfg!(feature = "carries-dial-address-reader"),
    cfg!(feature = "carries-handshake-sieve"),
    cfg!(feature = "carries-interest-future"),
    cfg!(feature = "carries-interest-answer"),
    cfg!(feature = "carries-reconnect-pace"),
    cfg!(feature = "carries-connect-holds-endpoint"),
    cfg!(feature = "carries-peer-close-final"),
    cfg!(feature = "carries-listen-in-background"),
    cfg!(feature = "carries-accept-pending-close"),
    cfg!(feature = "carries-concurrent-reads"),
    cfg!(feature = "carries-query-replies-with-final"),
    cfg!(feature = "carries-reassembly-router"),
    cfg!(feature = "carries-multicast-send-hold"),
    cfg!(feature = "carries-group-tx-coalesce"),
    cfg!(feature = "carries-connect-joins-group"),
    cfg!(feature = "carries-access-acl-multicast"),
    cfg!(feature = "carries-link-admission"),
    cfg!(feature = "carries-link-takeover"),
    cfg!(feature = "carries-handshake-regions"),
    cfg!(feature = "carries-ext-body-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-outbound-key-canon"),
    cfg!(feature = "carries-tls-material-at-link"),
    cfg!(feature = "carries-tls-empty-roots-refused"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-close-tells-peers"),
    cfg!(feature = "carries-initial-final-every-peer-link"),
    cfg!(feature = "carries-congestion-control-check"),
    cfg!(feature = "carries-zenoh-session-rules"),
    cfg!(feature = "carries-keep-alive-after-send"),
];

/// How many of `flags` are set.
const fn count_set(flags: &[bool]) -> usize {
    let mut count: usize = 0;
    let mut rest = flags;
    while let [flag, tail @ ..] = rest {
        if *flag {
            // At most `flags.len()`, so the sum never meets the bound.
            count = count.saturating_add(1);
        }
        rest = tail;
    }
    count
}

/// The field of [`SessionPolicy`] each policy of the build selects into, in the order of
/// [`POLICIES`]: what a row of the table reaches the field and the policy's names through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotField {
    #[cfg(feature = "carries-multicast-loopback")]
    MulticastLoopback,
    TcpKeepalive,
    UdpInterfaceBind,
    TxNoProgressDeadline,
    TxExpiryKeepsSession,
    SendWithoutLink,
    DeclarationSyncPacing,
    DeclarationSyncFinalInBurst,
    DatagramFragmentPacing,
    MulticastLinkRequiresIface,
    ListenPortZero,
    ReliableGapReconnect,
    #[cfg(feature = "carries-switch-doors")]
    EntityLinkRestriction,
    TargetedQuery,
    TargetedPublication,
    PublisherAdmissionRetry,
    MultiRouteAtomicTx,
    EntityTimestampOptIn,
    ReplyAutoTimestamp,
    SubscriberOverload,
    KeySet,
    SnResolution,
    #[cfg(feature = "carries-zenoh-session-rules")]
    JoinSnResolution,
    #[cfg(feature = "carries-zenoh-session-rules")]
    OpenInitialSn,
    #[cfg(feature = "carries-zenoh-session-rules")]
    LinkLease,
    #[cfg(feature = "carries-zenoh-session-rules")]
    Droppable,
    SupervisionAfterExpiry,
    E2eSupervisionNotify,
    ReplayReplyShape,
    ReplayServeHoldsSends,
    ReplayLiveBeforeAnswer,
    EventRingFull,
    ClockQualityStamping,
    RoutingFaceDrive,
    RoutingTableSharing,
    ReassemblyPoolOverflow,
    #[cfg(feature = "carries-zenoh-session-rules")]
    FragmentFirstAfterGap,
    #[cfg(feature = "carries-zenoh-session-rules")]
    StaleSnChain,
    LinkTieOrder,
    CrossingLinks,
    QueryUnanswerableFinal,
    ZidDerivation,
    HandshakeStrayMessage,
    HandshakeCookie,
    KeyWireForm,
    #[cfg(feature = "carries-declaration-sync-lose-link")]
    DeclarationSyncTimeout,
    #[cfg(feature = "carries-keyexpr-declare-on-interest")]
    KeyDeclarationDemand,
    HeldPublishDrop,
    WriteFilterScope,
    QuerierMatchingIncludes,
    AggregateFilterMatch,
    #[cfg(feature = "carries-multicast-declarations")]
    MulticastDeclarations,
    #[cfg(feature = "carries-local-subscriber")]
    LocalSubscriber,
    #[cfg(feature = "carries-local-queryable")]
    LocalQueryable,
    #[cfg(feature = "carries-advanced-source-retention")]
    AdvancedSourceRetention,
    #[cfg(feature = "carries-advanced-node-clock")]
    AdvancedNodeClock,
    #[cfg(feature = "carries-advanced-time-grammar")]
    AdvancedTimeGrammar,
    #[cfg(feature = "carries-scout-group-socket")]
    ScoutGroupSocket,
    #[cfg(feature = "carries-scout-wildcard-ask")]
    ScoutWildcardAsk,
    ScoutMulticastInterfaces,
    #[cfg(feature = "carries-scout-rx-verdicts")]
    ScoutRxVerdicts,
    #[cfg(feature = "carries-scouting-ext-read-past")]
    ScoutingExtReadPast,
    #[cfg(feature = "carries-tx-fragment-credit")]
    TxFragmentCredit,
    #[cfg(feature = "carries-tx-held-wait")]
    TxHeldWait,
    #[cfg(feature = "carries-dial-in-flight")]
    DialInFlight,
    #[cfg(feature = "carries-dial-address-reader")]
    DialAddressReader,
    #[cfg(feature = "carries-handshake-sieve")]
    HandshakeSieve,
    #[cfg(feature = "carries-interest-future")]
    InterestFuture,
    #[cfg(feature = "carries-interest-answer")]
    InterestAnswer,
    RepeatedCurrentInterest,
    LookupAfterLoss,
    #[cfg(feature = "carries-reconnect-pace")]
    Reconnect,
    #[cfg(feature = "carries-connect-holds-endpoint")]
    ClientConnectHoldsEndpoint,
    #[cfg(feature = "carries-peer-close-final")]
    PeerCloseIsFinal,
    LossClose,
    #[cfg(feature = "carries-listen-in-background")]
    ListenInBackground,
    #[cfg(feature = "carries-accept-pending-close")]
    AcceptPendingClose,
    #[cfg(feature = "carries-concurrent-reads")]
    ConcurrentReads,
    #[cfg(feature = "carries-query-replies-with-final")]
    QueryRepliesWithFinal,
    #[cfg(feature = "carries-reassembly-router")]
    ReassemblyRouter,
    #[cfg(feature = "carries-multicast-send-hold")]
    MulticastSendHold,
    #[cfg(feature = "carries-group-tx-coalesce")]
    GroupTxCoalesce,
    #[cfg(feature = "carries-connect-joins-group")]
    ConnectJoinsGroup,
    #[cfg(feature = "carries-access-acl-multicast")]
    GovernMulticast,
    #[cfg(feature = "carries-link-admission")]
    LinkAdmission,
    #[cfg(feature = "carries-link-takeover")]
    LinkTakeover,
    #[cfg(feature = "carries-handshake-regions")]
    HandshakeRegions,
    #[cfg(feature = "carries-ext-body-rules")]
    ExtBodyRules,
    #[cfg(feature = "carries-zenoh-session-rules")]
    ReplyExtChain,
    #[cfg(feature = "carries-outbound-key-canon")]
    OutboundKeyCanon,
    #[cfg(feature = "carries-tls-material-at-link")]
    TlsMaterialAtLink,
    #[cfg(feature = "carries-tls-empty-roots-refused")]
    TlsEmptyRootsRefused,
    DeclareQosExt,
    HeldRepliesAtDeadline,
    ConsolidationTie,
    HeldPayloadPieces,
    KeyexprCanonicalOnly,
    RouterDeclaredKey,
    RedeclaredKeyAnnounce,
    ReplyErrKey,
    #[cfg(feature = "carries-zenoh-session-rules")]
    ReplyErrQos,
    #[cfg(feature = "carries-zenoh-session-rules")]
    RequestTarget,
    #[cfg(feature = "carries-zenoh-session-rules")]
    ConsolidationNumbering,
    #[cfg(feature = "carries-zenoh-session-rules")]
    LivelinessInterestQos,
    #[cfg(feature = "carries-zenoh-session-rules")]
    ClosedEntityKey,
    LivelinessInterestKeyexprs,
    DeclaredKeyAnnounce,
    DeclaredKeyRetire,
    RetractionNaming,
    EntityKeyDeclaration,
    #[cfg(feature = "carries-close-tells-peers")]
    CloseTellsPeers,
    #[cfg(feature = "carries-initial-final-every-peer-link")]
    InitialFinalEveryPeerLink,
    #[cfg(feature = "carries-congestion-control-check")]
    CongestionControlCheck,
    InitialPushInterestId,
    #[cfg(feature = "carries-zenoh-session-rules")]
    InitialPushRemote,
    LinkRefusal,
    EstablishmentFailure,
    LinkActivation,
    LeaseExpiry,
    EndpointPairRule,
    KnownPeerMismatch,
    GroupJoinRule,
    PeerAsksPeersEntities,
    PeerEndsAsksOnPeers,
    #[cfg(feature = "carries-keep-alive-after-send")]
    KeepAlivePace,
}

impl SnapshotField {
    /// The policy's id, then each value's after a NUL.
    pub(crate) const fn names(self) -> &'static str {
        match self {
            #[cfg(feature = "carries-multicast-loopback")]
            Self::MulticastLoopback => MulticastLoopback::NAMES,
            Self::TcpKeepalive => TcpKeepalive::NAMES,
            Self::UdpInterfaceBind => UdpInterfaceBind::NAMES,
            Self::TxNoProgressDeadline => TxNoProgressDeadline::NAMES,
            Self::TxExpiryKeepsSession => TxExpiryKeepsSession::NAMES,
            Self::SendWithoutLink => SendWithoutLink::NAMES,
            Self::DeclarationSyncPacing => DeclarationSyncPacing::NAMES,
            Self::DeclarationSyncFinalInBurst => DeclarationSyncFinalInBurst::NAMES,
            Self::DatagramFragmentPacing => DatagramFragmentPacing::NAMES,
            Self::MulticastLinkRequiresIface => MulticastLinkRequiresIface::NAMES,
            Self::ListenPortZero => ListenPortZero::NAMES,
            Self::ReliableGapReconnect => ReliableGapReconnect::NAMES,
            #[cfg(feature = "carries-switch-doors")]
            Self::EntityLinkRestriction => EntityLinkRestriction::NAMES,
            Self::TargetedQuery => TargetedQuery::NAMES,
            Self::TargetedPublication => TargetedPublication::NAMES,
            Self::PublisherAdmissionRetry => PublisherAdmissionRetry::NAMES,
            Self::MultiRouteAtomicTx => MultiRouteAtomicTx::NAMES,
            Self::EntityTimestampOptIn => EntityTimestampOptIn::NAMES,
            Self::ReplyAutoTimestamp => ReplyAutoTimestamp::NAMES,
            Self::SubscriberOverload => SubscriberOverload::NAMES,
            Self::KeySet => KeySet::NAMES,
            Self::SnResolution => SnResolution::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::JoinSnResolution => JoinSnResolution::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::OpenInitialSn => OpenInitialSn::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::LinkLease => LinkLease::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::Droppable => Droppable::NAMES,
            Self::SupervisionAfterExpiry => SupervisionAfterExpiry::NAMES,
            Self::E2eSupervisionNotify => E2eSupervisionNotify::NAMES,
            Self::ReplayReplyShape => ReplayReplyShape::NAMES,
            Self::ReplayServeHoldsSends => ReplayServeHoldsSends::NAMES,
            Self::ReplayLiveBeforeAnswer => ReplayLiveBeforeAnswer::NAMES,
            Self::EventRingFull => EventRingFull::NAMES,
            Self::ClockQualityStamping => ClockQualityStamping::NAMES,
            Self::RoutingFaceDrive => RoutingFaceDrive::NAMES,
            Self::RoutingTableSharing => RoutingTableSharing::NAMES,
            Self::ReassemblyPoolOverflow => ReassemblyPoolOverflow::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::FragmentFirstAfterGap => FragmentFirstAfterGap::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::StaleSnChain => StaleSnChain::NAMES,
            Self::LinkTieOrder => LinkTieOrder::NAMES,
            Self::CrossingLinks => CrossingLinks::NAMES,
            Self::QueryUnanswerableFinal => QueryUnanswerableFinal::NAMES,
            Self::ZidDerivation => ZidDerivation::NAMES,
            Self::HandshakeStrayMessage => HandshakeStrayMessage::NAMES,
            Self::HandshakeCookie => HandshakeCookie::NAMES,
            Self::KeyWireForm => KeyWireForm::NAMES,
            #[cfg(feature = "carries-declaration-sync-lose-link")]
            Self::DeclarationSyncTimeout => DeclarationSyncTimeout::NAMES,
            #[cfg(feature = "carries-keyexpr-declare-on-interest")]
            Self::KeyDeclarationDemand => KeyDeclarationDemand::NAMES,
            Self::HeldPublishDrop => HeldPublishDrop::NAMES,
            Self::WriteFilterScope => WriteFilterScope::NAMES,
            Self::QuerierMatchingIncludes => QuerierMatchingIncludes::NAMES,
            Self::AggregateFilterMatch => AggregateFilterMatch::NAMES,
            #[cfg(feature = "carries-multicast-declarations")]
            Self::MulticastDeclarations => MulticastDeclarations::NAMES,
            #[cfg(feature = "carries-local-subscriber")]
            Self::LocalSubscriber => LocalSubscriber::NAMES,
            #[cfg(feature = "carries-local-queryable")]
            Self::LocalQueryable => LocalQueryable::NAMES,
            #[cfg(feature = "carries-advanced-source-retention")]
            Self::AdvancedSourceRetention => AdvancedSourceRetention::NAMES,
            #[cfg(feature = "carries-advanced-node-clock")]
            Self::AdvancedNodeClock => AdvancedNodeClock::NAMES,
            #[cfg(feature = "carries-advanced-time-grammar")]
            Self::AdvancedTimeGrammar => AdvancedTimeGrammar::NAMES,
            #[cfg(feature = "carries-scout-group-socket")]
            Self::ScoutGroupSocket => ScoutGroupSocket::NAMES,
            #[cfg(feature = "carries-scout-wildcard-ask")]
            Self::ScoutWildcardAsk => ScoutWildcardAsk::NAMES,
            Self::ScoutMulticastInterfaces => ScoutMulticastInterfaces::NAMES,
            #[cfg(feature = "carries-scout-rx-verdicts")]
            Self::ScoutRxVerdicts => ScoutRxVerdicts::NAMES,
            #[cfg(feature = "carries-scouting-ext-read-past")]
            Self::ScoutingExtReadPast => ScoutingExtReadPast::NAMES,
            #[cfg(feature = "carries-tx-fragment-credit")]
            Self::TxFragmentCredit => TxFragmentCredit::NAMES,
            #[cfg(feature = "carries-tx-held-wait")]
            Self::TxHeldWait => TxHeldWait::NAMES,
            #[cfg(feature = "carries-dial-in-flight")]
            Self::DialInFlight => DialInFlight::NAMES,
            #[cfg(feature = "carries-dial-address-reader")]
            Self::DialAddressReader => DialAddressReader::NAMES,
            #[cfg(feature = "carries-handshake-sieve")]
            Self::HandshakeSieve => HandshakeSieve::NAMES,
            #[cfg(feature = "carries-interest-future")]
            Self::InterestFuture => InterestFuture::NAMES,
            #[cfg(feature = "carries-interest-answer")]
            Self::InterestAnswer => InterestAnswer::NAMES,
            Self::RepeatedCurrentInterest => RepeatedCurrentInterest::NAMES,
            Self::LookupAfterLoss => LookupAfterLoss::NAMES,
            #[cfg(feature = "carries-reconnect-pace")]
            Self::Reconnect => Reconnect::NAMES,
            #[cfg(feature = "carries-connect-holds-endpoint")]
            Self::ClientConnectHoldsEndpoint => ClientConnectHoldsEndpoint::NAMES,
            #[cfg(feature = "carries-peer-close-final")]
            Self::PeerCloseIsFinal => PeerCloseIsFinal::NAMES,
            Self::LossClose => LossClose::NAMES,
            #[cfg(feature = "carries-listen-in-background")]
            Self::ListenInBackground => ListenInBackground::NAMES,
            #[cfg(feature = "carries-accept-pending-close")]
            Self::AcceptPendingClose => AcceptPendingClose::NAMES,
            #[cfg(feature = "carries-concurrent-reads")]
            Self::ConcurrentReads => ConcurrentReads::NAMES,
            #[cfg(feature = "carries-query-replies-with-final")]
            Self::QueryRepliesWithFinal => QueryRepliesWithFinal::NAMES,
            #[cfg(feature = "carries-reassembly-router")]
            Self::ReassemblyRouter => ReassemblyRouter::NAMES,
            #[cfg(feature = "carries-multicast-send-hold")]
            Self::MulticastSendHold => MulticastSendHold::NAMES,
            #[cfg(feature = "carries-group-tx-coalesce")]
            Self::GroupTxCoalesce => GroupTxCoalesce::NAMES,
            #[cfg(feature = "carries-connect-joins-group")]
            Self::ConnectJoinsGroup => ConnectJoinsGroup::NAMES,
            #[cfg(feature = "carries-access-acl-multicast")]
            Self::GovernMulticast => GovernMulticast::NAMES,
            #[cfg(feature = "carries-link-admission")]
            Self::LinkAdmission => LinkAdmission::NAMES,
            #[cfg(feature = "carries-link-takeover")]
            Self::LinkTakeover => LinkTakeover::NAMES,
            #[cfg(feature = "carries-handshake-regions")]
            Self::HandshakeRegions => HandshakeRegions::NAMES,
            #[cfg(feature = "carries-ext-body-rules")]
            Self::ExtBodyRules => ExtBodyRules::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::ReplyExtChain => ReplyExtChain::NAMES,
            #[cfg(feature = "carries-outbound-key-canon")]
            Self::OutboundKeyCanon => OutboundKeyCanon::NAMES,
            #[cfg(feature = "carries-tls-material-at-link")]
            Self::TlsMaterialAtLink => TlsMaterialAtLink::NAMES,
            #[cfg(feature = "carries-tls-empty-roots-refused")]
            Self::TlsEmptyRootsRefused => TlsEmptyRootsRefused::NAMES,
            Self::DeclareQosExt => DeclareQosExt::NAMES,
            Self::HeldRepliesAtDeadline => HeldRepliesAtDeadline::NAMES,
            Self::ConsolidationTie => ConsolidationTie::NAMES,
            Self::HeldPayloadPieces => HeldPayloadPieces::NAMES,
            Self::KeyexprCanonicalOnly => KeyexprCanonicalOnly::NAMES,
            Self::RouterDeclaredKey => RouterDeclaredKey::NAMES,
            Self::RedeclaredKeyAnnounce => RedeclaredKeyAnnounce::NAMES,
            Self::ReplyErrKey => ReplyErrKey::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::ReplyErrQos => ReplyErrQos::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::RequestTarget => RequestTarget::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::ConsolidationNumbering => ConsolidationNumbering::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::LivelinessInterestQos => LivelinessInterestQos::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::ClosedEntityKey => ClosedEntityKey::NAMES,
            Self::LivelinessInterestKeyexprs => LivelinessInterestKeyexprs::NAMES,
            Self::DeclaredKeyAnnounce => DeclaredKeyAnnounce::NAMES,
            Self::DeclaredKeyRetire => DeclaredKeyRetire::NAMES,
            Self::RetractionNaming => RetractionNaming::NAMES,
            Self::EntityKeyDeclaration => EntityKeyDeclaration::NAMES,
            #[cfg(feature = "carries-close-tells-peers")]
            Self::CloseTellsPeers => CloseTellsPeers::NAMES,
            #[cfg(feature = "carries-initial-final-every-peer-link")]
            Self::InitialFinalEveryPeerLink => InitialFinalEveryPeerLink::NAMES,
            #[cfg(feature = "carries-congestion-control-check")]
            Self::CongestionControlCheck => CongestionControlCheck::NAMES,
            Self::InitialPushInterestId => InitialPushInterestId::NAMES,
            #[cfg(feature = "carries-zenoh-session-rules")]
            Self::InitialPushRemote => InitialPushRemote::NAMES,
            Self::LinkRefusal => LinkRefusal::NAMES,
            Self::EstablishmentFailure => EstablishmentFailure::NAMES,
            Self::LinkActivation => LinkActivation::NAMES,
            Self::LeaseExpiry => LeaseExpiry::NAMES,
            Self::EndpointPairRule => EndpointPairRule::NAMES,
            Self::KnownPeerMismatch => KnownPeerMismatch::NAMES,
            Self::GroupJoinRule => GroupJoinRule::NAMES,
            Self::PeerAsksPeersEntities => PeerAsksPeersEntities::NAMES,
            Self::PeerEndsAsksOnPeers => PeerEndsAsksOnPeers::NAMES,
            #[cfg(feature = "carries-keep-alive-after-send")]
            Self::KeepAlivePace => KeepAlivePace::NAMES,
        }
    }

    /// Where the snapshot holds the policy's value: the field's row of `HELD_AT`.
    pub(crate) fn held_at(self) -> HeldAt {
        HELD_AT.get(self as usize).copied().unwrap_or(HeldAt::NONE)
    }
}

/// Where the snapshot holds each policy's value, in the order of [`SnapshotField`]: a row of
/// numbers made when the build is compiled, which the one reader and writer of every policy's
/// field reads. A table, not a match over the fields: the arms of a match are constants the
/// compiler specializes that reader and writer into, a body of code for each policy.
static HELD_AT: [HeldAt; POLICY_COUNT] = [
    #[cfg(feature = "carries-multicast-loopback")]
    field_held!(MulticastLoopback, multicast_loopback),
    field_held!(TcpKeepalive, tcp_keepalive),
    field_held!(UdpInterfaceBind, udp_interface_bind),
    field_held!(TxNoProgressDeadline, tx_no_progress_deadline),
    field_held!(TxExpiryKeepsSession, tx_expiry_keeps_session),
    field_held!(SendWithoutLink, send_without_link),
    field_held!(DeclarationSyncPacing, declaration_sync_pacing),
    field_held!(DeclarationSyncFinalInBurst, declaration_sync_final_in_burst),
    field_held!(DatagramFragmentPacing, datagram_fragment_pacing),
    field_held!(MulticastLinkRequiresIface, multicast_link_requires_iface),
    field_held!(ListenPortZero, listen_port_zero),
    field_held!(ReliableGapReconnect, reliable_gap_reconnect),
    #[cfg(feature = "carries-switch-doors")]
    field_held!(EntityLinkRestriction, entity_link_restriction),
    field_held!(TargetedQuery, targeted_query),
    field_held!(TargetedPublication, targeted_publication),
    field_held!(PublisherAdmissionRetry, publisher_admission_retry),
    field_held!(MultiRouteAtomicTx, multi_route_atomic_tx),
    field_held!(EntityTimestampOptIn, entity_timestamp_opt_in),
    field_held!(ReplyAutoTimestamp, reply_auto_timestamp),
    field_held!(SubscriberOverload, subscriber_overload),
    field_held!(KeySet, key_set),
    field_held!(SnResolution, sn_resolution),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(JoinSnResolution, join_sn_resolution),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(OpenInitialSn, open_initial_sn),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(LinkLease, link_lease),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(Droppable, droppable),
    field_held!(SupervisionAfterExpiry, supervision_after_expiry),
    field_held!(E2eSupervisionNotify, e2e_supervision_notify),
    field_held!(ReplayReplyShape, replay_reply_shape),
    field_held!(ReplayServeHoldsSends, replay_serve_holds_sends),
    field_held!(ReplayLiveBeforeAnswer, replay_live_before_answer),
    field_held!(EventRingFull, event_ring_full),
    field_held!(ClockQualityStamping, clock_quality_stamping),
    field_held!(RoutingFaceDrive, routing_face_drive),
    field_held!(RoutingTableSharing, routing_table_sharing),
    field_held!(ReassemblyPoolOverflow, reassembly_pool_overflow),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(FragmentFirstAfterGap, fragment_first_after_gap),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(StaleSnChain, stale_sn_chain),
    field_held!(LinkTieOrder, link_tie_order),
    field_held!(CrossingLinks, crossing_links),
    field_held!(QueryUnanswerableFinal, query_unanswerable_final),
    field_held!(ZidDerivation, zid_derivation),
    field_held!(HandshakeStrayMessage, handshake_stray_message),
    field_held!(HandshakeCookie, handshake_cookie),
    field_held!(KeyWireForm, key_wire_form),
    #[cfg(feature = "carries-declaration-sync-lose-link")]
    field_held!(DeclarationSyncTimeout, declaration_sync_timeout),
    #[cfg(feature = "carries-keyexpr-declare-on-interest")]
    field_held!(KeyDeclarationDemand, key_declaration_demand),
    field_held!(HeldPublishDrop, held_publish_drop),
    field_held!(WriteFilterScope, write_filter_scope),
    field_held!(QuerierMatchingIncludes, querier_matching_includes),
    field_held!(AggregateFilterMatch, aggregate_filter_match),
    #[cfg(feature = "carries-multicast-declarations")]
    field_held!(MulticastDeclarations, multicast_declarations),
    #[cfg(feature = "carries-local-subscriber")]
    field_held!(LocalSubscriber, local_subscriber),
    #[cfg(feature = "carries-local-queryable")]
    field_held!(LocalQueryable, local_queryable),
    #[cfg(feature = "carries-advanced-source-retention")]
    field_held!(AdvancedSourceRetention, advanced_source_retention),
    #[cfg(feature = "carries-advanced-node-clock")]
    field_held!(AdvancedNodeClock, advanced_node_clock),
    #[cfg(feature = "carries-advanced-time-grammar")]
    field_held!(AdvancedTimeGrammar, advanced_time_grammar),
    #[cfg(feature = "carries-scout-group-socket")]
    field_held!(ScoutGroupSocket, scout_group_socket),
    #[cfg(feature = "carries-scout-wildcard-ask")]
    field_held!(ScoutWildcardAsk, scout_wildcard_ask),
    field_held!(ScoutMulticastInterfaces, scout_multicast_interfaces),
    #[cfg(feature = "carries-scout-rx-verdicts")]
    field_held!(ScoutRxVerdicts, scout_rx_verdicts),
    #[cfg(feature = "carries-scouting-ext-read-past")]
    field_held!(ScoutingExtReadPast, scouting_ext_read_past),
    #[cfg(feature = "carries-tx-fragment-credit")]
    field_held!(TxFragmentCredit, tx_fragment_credit),
    #[cfg(feature = "carries-tx-held-wait")]
    field_held!(TxHeldWait, tx_held_wait),
    #[cfg(feature = "carries-dial-in-flight")]
    field_held!(DialInFlight, dial_in_flight),
    #[cfg(feature = "carries-dial-address-reader")]
    field_held!(DialAddressReader, dial_address_reader),
    #[cfg(feature = "carries-handshake-sieve")]
    field_held!(HandshakeSieve, handshake_sieve),
    #[cfg(feature = "carries-interest-future")]
    field_held!(InterestFuture, interest_future),
    #[cfg(feature = "carries-interest-answer")]
    field_held!(InterestAnswer, interest_answer),
    field_held!(RepeatedCurrentInterest, repeated_current_interest),
    field_held!(LookupAfterLoss, lookup_after_loss),
    #[cfg(feature = "carries-reconnect-pace")]
    field_held!(Reconnect, reconnect),
    #[cfg(feature = "carries-connect-holds-endpoint")]
    field_held!(ClientConnectHoldsEndpoint, client_connect_holds_endpoint),
    #[cfg(feature = "carries-peer-close-final")]
    field_held!(PeerCloseIsFinal, peer_close_is_final),
    field_held!(LossClose, loss_close),
    #[cfg(feature = "carries-listen-in-background")]
    field_held!(ListenInBackground, listen_in_background),
    #[cfg(feature = "carries-accept-pending-close")]
    field_held!(AcceptPendingClose, accept_pending_close),
    #[cfg(feature = "carries-concurrent-reads")]
    field_held!(ConcurrentReads, concurrent_reads),
    #[cfg(feature = "carries-query-replies-with-final")]
    field_held!(QueryRepliesWithFinal, query_replies_with_final),
    #[cfg(feature = "carries-reassembly-router")]
    field_held!(ReassemblyRouter, reassembly_router),
    #[cfg(feature = "carries-multicast-send-hold")]
    field_held!(MulticastSendHold, multicast_send_hold),
    #[cfg(feature = "carries-group-tx-coalesce")]
    field_held!(GroupTxCoalesce, group_tx_coalesce),
    #[cfg(feature = "carries-connect-joins-group")]
    field_held!(ConnectJoinsGroup, connect_joins_group),
    #[cfg(feature = "carries-access-acl-multicast")]
    field_held!(GovernMulticast, govern_multicast),
    #[cfg(feature = "carries-link-admission")]
    field_held!(LinkAdmission, link_admission),
    #[cfg(feature = "carries-link-takeover")]
    field_held!(LinkTakeover, link_takeover),
    #[cfg(feature = "carries-handshake-regions")]
    field_held!(HandshakeRegions, handshake_regions),
    #[cfg(feature = "carries-ext-body-rules")]
    field_held!(ExtBodyRules, ext_body_rules),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(ReplyExtChain, reply_ext_chain),
    #[cfg(feature = "carries-outbound-key-canon")]
    field_held!(OutboundKeyCanon, outbound_key_canon),
    #[cfg(feature = "carries-tls-material-at-link")]
    field_held!(TlsMaterialAtLink, tls_material_at_link),
    #[cfg(feature = "carries-tls-empty-roots-refused")]
    field_held!(TlsEmptyRootsRefused, tls_empty_roots_refused),
    field_held!(DeclareQosExt, declare_qos_ext),
    field_held!(HeldRepliesAtDeadline, held_replies_at_deadline),
    field_held!(ConsolidationTie, consolidation_tie),
    field_held!(HeldPayloadPieces, held_payload_pieces),
    field_held!(KeyexprCanonicalOnly, keyexpr_canonical_only),
    field_held!(RouterDeclaredKey, router_declared_key),
    field_held!(RedeclaredKeyAnnounce, redeclared_key_announce),
    field_held!(ReplyErrKey, reply_err_key),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(ReplyErrQos, reply_err_qos),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(RequestTarget, request_target),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(ConsolidationNumbering, consolidation_numbering),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(LivelinessInterestQos, liveliness_interest_qos),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(ClosedEntityKey, closed_entity_key),
    field_held!(LivelinessInterestKeyexprs, liveliness_interest_keyexprs),
    field_held!(DeclaredKeyAnnounce, declared_key_announce),
    field_held!(DeclaredKeyRetire, declared_key_retire),
    field_held!(RetractionNaming, retraction_naming),
    field_held!(EntityKeyDeclaration, entity_key_declaration),
    #[cfg(feature = "carries-close-tells-peers")]
    field_held!(CloseTellsPeers, close_tells_peers),
    #[cfg(feature = "carries-initial-final-every-peer-link")]
    field_held!(InitialFinalEveryPeerLink, initial_final_every_peer_link),
    #[cfg(feature = "carries-congestion-control-check")]
    field_held!(CongestionControlCheck, congestion_control_check),
    field_held!(InitialPushInterestId, initial_push_interest_id),
    #[cfg(feature = "carries-zenoh-session-rules")]
    field_held!(InitialPushRemote, initial_push_remote),
    field_held!(LinkRefusal, link_refusal),
    field_held!(EstablishmentFailure, establishment_failure),
    field_held!(LinkActivation, link_activation),
    field_held!(LeaseExpiry, lease_expiry),
    field_held!(EndpointPairRule, endpoint_pair_rule),
    field_held!(KnownPeerMismatch, known_peer_mismatch),
    field_held!(GroupJoinRule, group_join_rule),
    field_held!(PeerAsksPeersEntities, peer_asks_peers_entities),
    field_held!(PeerEndsAsksOnPeers, peer_ends_asks_on_peers),
    #[cfg(feature = "carries-keep-alive-after-send")]
    field_held!(KeepAlivePace, keep_alive_pace),
];

/// How many policies the build has: those the declaration states, but one whose capability the
/// build does not carry. The length of [`POLICIES`] and of every table kept per policy.
pub const POLICY_COUNT: usize = 68 + count_set(&CARRIED);

/// Every policy of the build as a reader that names it by its id sees it, in the order of the
/// fields of [`SessionPolicy`].
pub static POLICIES: [PolicyEntry; POLICY_COUNT] = [
    #[cfg(feature = "carries-multicast-loopback")]
    PolicyEntry::of::<MulticastLoopback>(),
    PolicyEntry::of::<TcpKeepalive>(),
    PolicyEntry::of::<UdpInterfaceBind>(),
    PolicyEntry::of::<TxNoProgressDeadline>(),
    PolicyEntry::of::<TxExpiryKeepsSession>(),
    PolicyEntry::of::<SendWithoutLink>(),
    PolicyEntry::of::<DeclarationSyncPacing>(),
    PolicyEntry::of::<DeclarationSyncFinalInBurst>(),
    PolicyEntry::of::<DatagramFragmentPacing>(),
    PolicyEntry::of::<MulticastLinkRequiresIface>(),
    PolicyEntry::of::<ListenPortZero>(),
    PolicyEntry::of::<ReliableGapReconnect>(),
    #[cfg(feature = "carries-switch-doors")]
    PolicyEntry::of::<EntityLinkRestriction>(),
    PolicyEntry::of::<TargetedQuery>(),
    PolicyEntry::of::<TargetedPublication>(),
    PolicyEntry::of::<PublisherAdmissionRetry>(),
    PolicyEntry::of::<MultiRouteAtomicTx>(),
    PolicyEntry::of::<EntityTimestampOptIn>(),
    PolicyEntry::of::<ReplyAutoTimestamp>(),
    PolicyEntry::of::<SubscriberOverload>(),
    PolicyEntry::of::<KeySet>(),
    PolicyEntry::of::<SnResolution>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<JoinSnResolution>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<OpenInitialSn>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<LinkLease>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<Droppable>(),
    PolicyEntry::of::<SupervisionAfterExpiry>(),
    PolicyEntry::of::<E2eSupervisionNotify>(),
    PolicyEntry::of::<ReplayReplyShape>(),
    PolicyEntry::of::<ReplayServeHoldsSends>(),
    PolicyEntry::of::<ReplayLiveBeforeAnswer>(),
    PolicyEntry::of::<EventRingFull>(),
    PolicyEntry::of::<ClockQualityStamping>(),
    PolicyEntry::of::<RoutingFaceDrive>(),
    PolicyEntry::of::<RoutingTableSharing>(),
    PolicyEntry::of::<ReassemblyPoolOverflow>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<FragmentFirstAfterGap>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<StaleSnChain>(),
    PolicyEntry::of::<LinkTieOrder>(),
    PolicyEntry::of::<CrossingLinks>(),
    PolicyEntry::of::<QueryUnanswerableFinal>(),
    PolicyEntry::of::<ZidDerivation>(),
    PolicyEntry::of::<HandshakeStrayMessage>(),
    PolicyEntry::of::<HandshakeCookie>(),
    PolicyEntry::of::<KeyWireForm>(),
    #[cfg(feature = "carries-declaration-sync-lose-link")]
    PolicyEntry::of::<DeclarationSyncTimeout>(),
    #[cfg(feature = "carries-keyexpr-declare-on-interest")]
    PolicyEntry::of::<KeyDeclarationDemand>(),
    PolicyEntry::of::<HeldPublishDrop>(),
    PolicyEntry::of::<WriteFilterScope>(),
    PolicyEntry::of::<QuerierMatchingIncludes>(),
    PolicyEntry::of::<AggregateFilterMatch>(),
    #[cfg(feature = "carries-multicast-declarations")]
    PolicyEntry::of::<MulticastDeclarations>(),
    #[cfg(feature = "carries-local-subscriber")]
    PolicyEntry::of::<LocalSubscriber>(),
    #[cfg(feature = "carries-local-queryable")]
    PolicyEntry::of::<LocalQueryable>(),
    #[cfg(feature = "carries-advanced-source-retention")]
    PolicyEntry::of::<AdvancedSourceRetention>(),
    #[cfg(feature = "carries-advanced-node-clock")]
    PolicyEntry::of::<AdvancedNodeClock>(),
    #[cfg(feature = "carries-advanced-time-grammar")]
    PolicyEntry::of::<AdvancedTimeGrammar>(),
    #[cfg(feature = "carries-scout-group-socket")]
    PolicyEntry::of::<ScoutGroupSocket>(),
    #[cfg(feature = "carries-scout-wildcard-ask")]
    PolicyEntry::of::<ScoutWildcardAsk>(),
    PolicyEntry::of::<ScoutMulticastInterfaces>(),
    #[cfg(feature = "carries-scout-rx-verdicts")]
    PolicyEntry::of::<ScoutRxVerdicts>(),
    #[cfg(feature = "carries-scouting-ext-read-past")]
    PolicyEntry::of::<ScoutingExtReadPast>(),
    #[cfg(feature = "carries-tx-fragment-credit")]
    PolicyEntry::of::<TxFragmentCredit>(),
    #[cfg(feature = "carries-tx-held-wait")]
    PolicyEntry::of::<TxHeldWait>(),
    #[cfg(feature = "carries-dial-in-flight")]
    PolicyEntry::of::<DialInFlight>(),
    #[cfg(feature = "carries-dial-address-reader")]
    PolicyEntry::of::<DialAddressReader>(),
    #[cfg(feature = "carries-handshake-sieve")]
    PolicyEntry::of::<HandshakeSieve>(),
    #[cfg(feature = "carries-interest-future")]
    PolicyEntry::of::<InterestFuture>(),
    #[cfg(feature = "carries-interest-answer")]
    PolicyEntry::of::<InterestAnswer>(),
    PolicyEntry::of::<RepeatedCurrentInterest>(),
    PolicyEntry::of::<LookupAfterLoss>(),
    #[cfg(feature = "carries-reconnect-pace")]
    PolicyEntry::of::<Reconnect>(),
    #[cfg(feature = "carries-connect-holds-endpoint")]
    PolicyEntry::of::<ClientConnectHoldsEndpoint>(),
    #[cfg(feature = "carries-peer-close-final")]
    PolicyEntry::of::<PeerCloseIsFinal>(),
    PolicyEntry::of::<LossClose>(),
    #[cfg(feature = "carries-listen-in-background")]
    PolicyEntry::of::<ListenInBackground>(),
    #[cfg(feature = "carries-accept-pending-close")]
    PolicyEntry::of::<AcceptPendingClose>(),
    #[cfg(feature = "carries-concurrent-reads")]
    PolicyEntry::of::<ConcurrentReads>(),
    #[cfg(feature = "carries-query-replies-with-final")]
    PolicyEntry::of::<QueryRepliesWithFinal>(),
    #[cfg(feature = "carries-reassembly-router")]
    PolicyEntry::of::<ReassemblyRouter>(),
    #[cfg(feature = "carries-multicast-send-hold")]
    PolicyEntry::of::<MulticastSendHold>(),
    #[cfg(feature = "carries-group-tx-coalesce")]
    PolicyEntry::of::<GroupTxCoalesce>(),
    #[cfg(feature = "carries-connect-joins-group")]
    PolicyEntry::of::<ConnectJoinsGroup>(),
    #[cfg(feature = "carries-access-acl-multicast")]
    PolicyEntry::of::<GovernMulticast>(),
    #[cfg(feature = "carries-link-admission")]
    PolicyEntry::of::<LinkAdmission>(),
    #[cfg(feature = "carries-link-takeover")]
    PolicyEntry::of::<LinkTakeover>(),
    #[cfg(feature = "carries-handshake-regions")]
    PolicyEntry::of::<HandshakeRegions>(),
    #[cfg(feature = "carries-ext-body-rules")]
    PolicyEntry::of::<ExtBodyRules>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<ReplyExtChain>(),
    #[cfg(feature = "carries-outbound-key-canon")]
    PolicyEntry::of::<OutboundKeyCanon>(),
    #[cfg(feature = "carries-tls-material-at-link")]
    PolicyEntry::of::<TlsMaterialAtLink>(),
    #[cfg(feature = "carries-tls-empty-roots-refused")]
    PolicyEntry::of::<TlsEmptyRootsRefused>(),
    PolicyEntry::of::<DeclareQosExt>(),
    PolicyEntry::of::<HeldRepliesAtDeadline>(),
    PolicyEntry::of::<ConsolidationTie>(),
    PolicyEntry::of::<HeldPayloadPieces>(),
    PolicyEntry::of::<KeyexprCanonicalOnly>(),
    PolicyEntry::of::<RouterDeclaredKey>(),
    PolicyEntry::of::<RedeclaredKeyAnnounce>(),
    PolicyEntry::of::<ReplyErrKey>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<ReplyErrQos>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<RequestTarget>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<ConsolidationNumbering>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<LivelinessInterestQos>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<ClosedEntityKey>(),
    PolicyEntry::of::<LivelinessInterestKeyexprs>(),
    PolicyEntry::of::<DeclaredKeyAnnounce>(),
    PolicyEntry::of::<DeclaredKeyRetire>(),
    PolicyEntry::of::<RetractionNaming>(),
    PolicyEntry::of::<EntityKeyDeclaration>(),
    #[cfg(feature = "carries-close-tells-peers")]
    PolicyEntry::of::<CloseTellsPeers>(),
    #[cfg(feature = "carries-initial-final-every-peer-link")]
    PolicyEntry::of::<InitialFinalEveryPeerLink>(),
    #[cfg(feature = "carries-congestion-control-check")]
    PolicyEntry::of::<CongestionControlCheck>(),
    PolicyEntry::of::<InitialPushInterestId>(),
    #[cfg(feature = "carries-zenoh-session-rules")]
    PolicyEntry::of::<InitialPushRemote>(),
    PolicyEntry::of::<LinkRefusal>(),
    PolicyEntry::of::<EstablishmentFailure>(),
    PolicyEntry::of::<LinkActivation>(),
    PolicyEntry::of::<LeaseExpiry>(),
    PolicyEntry::of::<EndpointPairRule>(),
    PolicyEntry::of::<KnownPeerMismatch>(),
    PolicyEntry::of::<GroupJoinRule>(),
    PolicyEntry::of::<PeerAsksPeersEntities>(),
    PolicyEntry::of::<PeerEndsAsksOnPeers>(),
    #[cfg(feature = "carries-keep-alive-after-send")]
    PolicyEntry::of::<KeepAlivePace>(),
];

/// The names of every policy a profile or a document may state, whether or not the build
/// carries its capability: its id, then each of its values after a NUL, as its value type
/// keeps them (`NAMES`). What a profile the build declares may state for a build that has the
/// policy (`crate::profile_table::check_when_built`); read as the build compiles.
pub const STATABLE_POLICY_NAMES: [&str; 118] = [
    MulticastLoopback::NAMES,
    TcpKeepalive::NAMES,
    UdpInterfaceBind::NAMES,
    TxNoProgressDeadline::NAMES,
    TxExpiryKeepsSession::NAMES,
    SendWithoutLink::NAMES,
    DeclarationSyncPacing::NAMES,
    DeclarationSyncFinalInBurst::NAMES,
    DatagramFragmentPacing::NAMES,
    MulticastLinkRequiresIface::NAMES,
    ListenPortZero::NAMES,
    ReliableGapReconnect::NAMES,
    EntityLinkRestriction::NAMES,
    TargetedQuery::NAMES,
    TargetedPublication::NAMES,
    PublisherAdmissionRetry::NAMES,
    MultiRouteAtomicTx::NAMES,
    EntityTimestampOptIn::NAMES,
    ReplyAutoTimestamp::NAMES,
    SubscriberOverload::NAMES,
    KeySet::NAMES,
    SnResolution::NAMES,
    JoinSnResolution::NAMES,
    OpenInitialSn::NAMES,
    LinkLease::NAMES,
    Droppable::NAMES,
    SupervisionAfterExpiry::NAMES,
    E2eSupervisionNotify::NAMES,
    ReplayReplyShape::NAMES,
    ReplayServeHoldsSends::NAMES,
    ReplayLiveBeforeAnswer::NAMES,
    EventRingFull::NAMES,
    ClockQualityStamping::NAMES,
    RoutingFaceDrive::NAMES,
    RoutingTableSharing::NAMES,
    ReassemblyPoolOverflow::NAMES,
    FragmentFirstAfterGap::NAMES,
    StaleSnChain::NAMES,
    LinkTieOrder::NAMES,
    CrossingLinks::NAMES,
    QueryUnanswerableFinal::NAMES,
    ZidDerivation::NAMES,
    HandshakeStrayMessage::NAMES,
    HandshakeCookie::NAMES,
    KeyWireForm::NAMES,
    DeclarationSyncTimeout::NAMES,
    KeyDeclarationDemand::NAMES,
    HeldPublishDrop::NAMES,
    WriteFilterScope::NAMES,
    QuerierMatchingIncludes::NAMES,
    AggregateFilterMatch::NAMES,
    MulticastDeclarations::NAMES,
    LocalSubscriber::NAMES,
    LocalQueryable::NAMES,
    AdvancedSourceRetention::NAMES,
    AdvancedNodeClock::NAMES,
    AdvancedTimeGrammar::NAMES,
    ScoutGroupSocket::NAMES,
    ScoutWildcardAsk::NAMES,
    ScoutMulticastInterfaces::NAMES,
    ScoutRxVerdicts::NAMES,
    ScoutingExtReadPast::NAMES,
    TxFragmentCredit::NAMES,
    TxHeldWait::NAMES,
    DialInFlight::NAMES,
    DialAddressReader::NAMES,
    HandshakeSieve::NAMES,
    InterestFuture::NAMES,
    InterestAnswer::NAMES,
    RepeatedCurrentInterest::NAMES,
    LookupAfterLoss::NAMES,
    Reconnect::NAMES,
    ClientConnectHoldsEndpoint::NAMES,
    PeerCloseIsFinal::NAMES,
    LossClose::NAMES,
    ListenInBackground::NAMES,
    AcceptPendingClose::NAMES,
    ConcurrentReads::NAMES,
    QueryRepliesWithFinal::NAMES,
    ReassemblyRouter::NAMES,
    MulticastSendHold::NAMES,
    GroupTxCoalesce::NAMES,
    ConnectJoinsGroup::NAMES,
    GovernMulticast::NAMES,
    LinkAdmission::NAMES,
    LinkTakeover::NAMES,
    HandshakeRegions::NAMES,
    ExtBodyRules::NAMES,
    ReplyExtChain::NAMES,
    OutboundKeyCanon::NAMES,
    TlsMaterialAtLink::NAMES,
    TlsEmptyRootsRefused::NAMES,
    DeclareQosExt::NAMES,
    RouterDeclaredKey::NAMES,
    RedeclaredKeyAnnounce::NAMES,
    ReplyErrKey::NAMES,
    ReplyErrQos::NAMES,
    RequestTarget::NAMES,
    ConsolidationNumbering::NAMES,
    LivelinessInterestQos::NAMES,
    ClosedEntityKey::NAMES,
    LivelinessInterestKeyexprs::NAMES,
    DeclaredKeyAnnounce::NAMES,
    DeclaredKeyRetire::NAMES,
    RetractionNaming::NAMES,
    EntityKeyDeclaration::NAMES,
    CloseTellsPeers::NAMES,
    InitialFinalEveryPeerLink::NAMES,
    CongestionControlCheck::NAMES,
    InitialPushInterestId::NAMES,
    InitialPushRemote::NAMES,
    LinkRefusal::NAMES,
    EstablishmentFailure::NAMES,
    LinkActivation::NAMES,
    EndpointPairRule::NAMES,
    PeerAsksPeersEntities::NAMES,
    PeerEndsAsksOnPeers::NAMES,
    KeepAlivePace::NAMES,
];

/// The profile `standard`: Every policy at its default, zenoh-pico's own value, stated
/// explicitly, so a document that names it behaves as the core's default build whatever the
/// build states as its defaults. Where zenoh-pico has no such behaviour, the value is the
/// one wz had before the policy existed.
const PROFILE_STANDARD: Profile = Profile {
    id: "standard",
    statements: PolicySet::declared(&[
        #[cfg(feature = "carries-multicast-loopback")]
        Statement::new("multicast-loopback", "os-default"),
        Statement::new("tcp-keepalive", "on"),
        Statement::new("udp-interface-bind", "address"),
        Statement::new("tx-no-progress-deadline", "off"),
        Statement::new("tx-expiry-keeps-session", "on"),
        Statement::new("send-without-link", "refuse"),
        Statement::new("declaration-sync-pacing", "off"),
        Statement::new("declaration-sync-final-in-burst", "off"),
        Statement::new("datagram-fragment-pacing", "off"),
        Statement::new("multicast-link-requires-iface", "on"),
        Statement::new("listen-port-zero", "off"),
        Statement::new("reliable-gap-reconnect", "off"),
        #[cfg(feature = "carries-switch-doors")]
        Statement::new("entity-link-restriction", "off"),
        Statement::new("targeted-query", "off"),
        Statement::new("targeted-publication", "off"),
        Statement::new("publisher-admission-retry", "off"),
        Statement::new("multi-route-atomic-tx", "off"),
        Statement::new("entity-timestamp-opt-in", "off"),
        Statement::new("reply-auto-timestamp", "off"),
        Statement::new("subscriber-overload", "block"),
        Statement::new("key-set", "open"),
        Statement::new("sn-resolution", "bits-32"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("join-sn-resolution", "own"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("open-initial-sn", "zero"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("link-lease", "dialler-adopts"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("droppable", "congestion-control"),
        Statement::new("supervision-after-expiry", "latch"),
        Statement::new("e2e-supervision-notify", "status-only"),
        Statement::new("replay-reply-shape", "frame-per-sample"),
        Statement::new("replay-serve-holds-sends", "off"),
        Statement::new("replay-live-before-answer", "deliver"),
        Statement::new("event-ring-full", "overwrite-oldest"),
        Statement::new("clock-quality-stamping", "always"),
        Statement::new("routing-face-drive", "task-per-face"),
        Statement::new("routing-table-sharing", "rwlock"),
        Statement::new("reassembly-pool-overflow", "reject"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("fragment-first-after-gap", "drop"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("stale-sn-chain", "end"),
        Statement::new("link-tie-order", "zid-number"),
        Statement::new("crossing-links", "keep-each"),
        Statement::new("query-unanswerable-final", "none"),
        Statement::new("zid-derivation", "random"),
        Statement::new("handshake-stray-message", "fail"),
        Statement::new("handshake-cookie", "unchecked"),
        Statement::new("key-wire-form", "declared"),
        #[cfg(feature = "carries-declaration-sync-lose-link")]
        Statement::new("declaration-sync-timeout", "give-up-interest"),
        #[cfg(feature = "carries-keyexpr-declare-on-interest")]
        Statement::new("key-declaration-demand", "every-link"),
        Statement::new("held-publish-drop", "every-face"),
        Statement::new("write-filter-scope", "session"),
        Statement::new("querier-matching-includes", "off"),
        Statement::new("aggregate-filter-match", "equals"),
        #[cfg(feature = "carries-multicast-declarations")]
        Statement::new("multicast-declarations", "off"),
        #[cfg(feature = "carries-local-subscriber")]
        Statement::new("local-subscriber", "off"),
        #[cfg(feature = "carries-local-queryable")]
        Statement::new("local-queryable", "off"),
        #[cfg(feature = "carries-advanced-source-retention")]
        Statement::new("advanced-source-retention", "off"),
        #[cfg(feature = "carries-advanced-node-clock")]
        Statement::new("advanced-node-clock", "off"),
        #[cfg(feature = "carries-advanced-time-grammar")]
        Statement::new("advanced-time-grammar", "off"),
        #[cfg(feature = "carries-scout-group-socket")]
        Statement::new("scout-group-socket", "off"),
        #[cfg(feature = "carries-scout-wildcard-ask")]
        Statement::new("scout-wildcard-ask", "off"),
        Statement::new("scout-multicast-interfaces", "off"),
        #[cfg(feature = "carries-scout-rx-verdicts")]
        Statement::new("scout-rx-verdicts", "off"),
        #[cfg(feature = "carries-scouting-ext-read-past")]
        Statement::new("scouting-ext-read-past", "off"),
        #[cfg(feature = "carries-tx-fragment-credit")]
        Statement::new("tx-fragment-credit", "off"),
        #[cfg(feature = "carries-tx-held-wait")]
        Statement::new("tx-held-wait", "off"),
        #[cfg(feature = "carries-dial-in-flight")]
        Statement::new("dial-in-flight", "off"),
        #[cfg(feature = "carries-dial-address-reader")]
        Statement::new("dial-address-reader", "off"),
        #[cfg(feature = "carries-handshake-sieve")]
        Statement::new("handshake-sieve", "off"),
        #[cfg(feature = "carries-interest-future")]
        Statement::new("interest-future", "off"),
        #[cfg(feature = "carries-interest-answer")]
        Statement::new("interest-answer", "off"),
        Statement::new("repeated-current-interest", "answer-each"),
        Statement::new("lookup-after-loss", "on"),
        #[cfg(feature = "carries-reconnect-pace")]
        Statement::new("reconnect", "as-mode"),
        #[cfg(feature = "carries-connect-holds-endpoint")]
        Statement::new("client-connect-holds-endpoint", "off"),
        #[cfg(feature = "carries-peer-close-final")]
        Statement::new("peer-close-is-final", "off"),
        Statement::new("loss-close", "client-sessions"),
        #[cfg(feature = "carries-listen-in-background")]
        Statement::new("listen-in-background", "off"),
        #[cfg(feature = "carries-accept-pending-close")]
        Statement::new("accept-pending-close", "off"),
        #[cfg(feature = "carries-concurrent-reads")]
        Statement::new("concurrent-reads", "off"),
        #[cfg(feature = "carries-query-replies-with-final")]
        Statement::new("query-replies-with-final", "off"),
        #[cfg(feature = "carries-reassembly-router")]
        Statement::new("reassembly-router", "off"),
        #[cfg(feature = "carries-multicast-send-hold")]
        Statement::new("multicast-send-hold", "off"),
        #[cfg(feature = "carries-group-tx-coalesce")]
        Statement::new("group-tx-coalesce", "off"),
        #[cfg(feature = "carries-connect-joins-group")]
        Statement::new("connect-joins-group", "off"),
        #[cfg(feature = "carries-access-acl-multicast")]
        Statement::new("govern-multicast", "off"),
        #[cfg(feature = "carries-link-admission")]
        Statement::new("link-admission", "off"),
        #[cfg(feature = "carries-link-takeover")]
        Statement::new("link-takeover", "keep-held"),
        #[cfg(feature = "carries-handshake-regions")]
        Statement::new("handshake-regions", "off"),
        #[cfg(feature = "carries-ext-body-rules")]
        Statement::new("ext-body-rules", "off"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("reply-ext-chain", "refuse"),
        #[cfg(feature = "carries-outbound-key-canon")]
        Statement::new("outbound-key-canon", "off"),
        #[cfg(feature = "carries-tls-material-at-link")]
        Statement::new("tls-material-at-link", "off"),
        #[cfg(feature = "carries-tls-empty-roots-refused")]
        Statement::new("tls-empty-roots-refused", "on"),
        Statement::new("declare-qos-ext", "implied"),
        Statement::new("router-declared-key", "as-given"),
        Statement::new("redeclared-key-announce", "again"),
        Statement::new("reply-err-key", "empty"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("reply-err-qos", "data-block"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("request-target", "omit"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("consolidation-numbering", "none-at-zero"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("liveliness-interest-qos", "omit"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("closed-entity-key", "take"),
        Statement::new("liveliness-interest-keyexprs", "ask"),
        Statement::new("declared-key-announce", "at-declare"),
        Statement::new("declared-key-retire", "at-undeclare"),
        Statement::new("retraction-naming", "declared"),
        Statement::new("entity-key-declaration", "zenoh-pico"),
        #[cfg(feature = "carries-close-tells-peers")]
        Statement::new("close-tells-peers", "off"),
        #[cfg(feature = "carries-initial-final-every-peer-link")]
        Statement::new("initial-final-every-peer-link", "off"),
        #[cfg(feature = "carries-congestion-control-check")]
        Statement::new("congestion-control-check", "off"),
        Statement::new("initial-push-interest-id", "zero"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("initial-push-remote", "any-role"),
        Statement::new("link-refusal", "fin"),
        Statement::new("establishment-failure", "fin"),
        Statement::new("link-activation", "at-open"),
        Statement::new("endpoint-pair-rule", "pico"),
        Statement::new("peer-asks-peers-entities", "when-a-router"),
        Statement::new("peer-ends-asks-on-peers", "always"),
        #[cfg(feature = "carries-keep-alive-after-send")]
        Statement::new("keep-alive-pace", "tick"),
    ]),
};

// The set holds a statement only when the build has its policy and value, once.
const _: () = assert!(PROFILE_STANDARD.statements.len() == 61 + count_set(&CARRIED));

/// The profile `extended`: Every behaviour of wz's own that a capability carries turned on,
/// each as its policy's help says, and every other policy at its default, as in standard. A
/// build without one of those capabilities refuses the profile.
const PROFILE_EXTENDED: Profile = Profile {
    id: "extended",
    statements: PolicySet::declared(&[
        #[cfg(feature = "carries-multicast-loopback")]
        Statement::new("multicast-loopback", "os-default"),
        Statement::new("tcp-keepalive", "on"),
        Statement::new("udp-interface-bind", "address"),
        Statement::new("tx-no-progress-deadline", "off"),
        Statement::new("tx-expiry-keeps-session", "on"),
        Statement::new("send-without-link", "refuse"),
        Statement::new("declaration-sync-pacing", "off"),
        Statement::new("declaration-sync-final-in-burst", "off"),
        Statement::new("datagram-fragment-pacing", "off"),
        Statement::new("multicast-link-requires-iface", "on"),
        Statement::new("listen-port-zero", "off"),
        Statement::new("reliable-gap-reconnect", "off"),
        #[cfg(feature = "carries-switch-doors")]
        Statement::new("entity-link-restriction", "off"),
        Statement::new("targeted-query", "off"),
        Statement::new("targeted-publication", "off"),
        Statement::new("publisher-admission-retry", "off"),
        Statement::new("multi-route-atomic-tx", "off"),
        Statement::new("entity-timestamp-opt-in", "off"),
        Statement::new("reply-auto-timestamp", "off"),
        Statement::new("subscriber-overload", "block"),
        Statement::new("key-set", "open"),
        Statement::new("sn-resolution", "bits-32"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("join-sn-resolution", "own"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("open-initial-sn", "zero"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("link-lease", "dialler-adopts"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("droppable", "congestion-control"),
        Statement::new("supervision-after-expiry", "latch"),
        Statement::new("e2e-supervision-notify", "status-only"),
        Statement::new("replay-reply-shape", "frame-per-sample"),
        Statement::new("replay-serve-holds-sends", "off"),
        Statement::new("replay-live-before-answer", "deliver"),
        Statement::new("event-ring-full", "overwrite-oldest"),
        Statement::new("clock-quality-stamping", "always"),
        Statement::new("routing-face-drive", "task-per-face"),
        Statement::new("routing-table-sharing", "rwlock"),
        Statement::new("reassembly-pool-overflow", "reject"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("fragment-first-after-gap", "drop"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("stale-sn-chain", "end"),
        Statement::new("link-tie-order", "zid-number"),
        Statement::new("crossing-links", "keep-each"),
        Statement::new("query-unanswerable-final", "none"),
        Statement::new("zid-derivation", "random"),
        Statement::new("handshake-stray-message", "fail"),
        Statement::new("handshake-cookie", "unchecked"),
        Statement::new("key-wire-form", "declared"),
        #[cfg(feature = "carries-declaration-sync-lose-link")]
        Statement::new("declaration-sync-timeout", "give-up-interest"),
        #[cfg(feature = "carries-keyexpr-declare-on-interest")]
        Statement::new("key-declaration-demand", "every-link"),
        Statement::new("held-publish-drop", "every-face"),
        Statement::new("write-filter-scope", "session"),
        Statement::new("querier-matching-includes", "off"),
        Statement::new("aggregate-filter-match", "equals"),
        #[cfg(feature = "carries-multicast-declarations")]
        Statement::new("multicast-declarations", "on"),
        #[cfg(feature = "carries-local-subscriber")]
        Statement::new("local-subscriber", "on"),
        #[cfg(feature = "carries-local-queryable")]
        Statement::new("local-queryable", "on"),
        #[cfg(feature = "carries-advanced-source-retention")]
        Statement::new("advanced-source-retention", "on"),
        #[cfg(feature = "carries-advanced-node-clock")]
        Statement::new("advanced-node-clock", "on"),
        #[cfg(feature = "carries-advanced-time-grammar")]
        Statement::new("advanced-time-grammar", "on"),
        #[cfg(feature = "carries-scout-group-socket")]
        Statement::new("scout-group-socket", "on"),
        #[cfg(feature = "carries-scout-wildcard-ask")]
        Statement::new("scout-wildcard-ask", "on"),
        Statement::new("scout-multicast-interfaces", "off"),
        #[cfg(feature = "carries-scout-rx-verdicts")]
        Statement::new("scout-rx-verdicts", "on"),
        #[cfg(feature = "carries-scouting-ext-read-past")]
        Statement::new("scouting-ext-read-past", "on"),
        #[cfg(feature = "carries-tx-fragment-credit")]
        Statement::new("tx-fragment-credit", "on"),
        #[cfg(feature = "carries-tx-held-wait")]
        Statement::new("tx-held-wait", "on"),
        #[cfg(feature = "carries-dial-in-flight")]
        Statement::new("dial-in-flight", "on"),
        #[cfg(feature = "carries-dial-address-reader")]
        Statement::new("dial-address-reader", "on"),
        #[cfg(feature = "carries-handshake-sieve")]
        Statement::new("handshake-sieve", "on"),
        #[cfg(feature = "carries-interest-future")]
        Statement::new("interest-future", "on"),
        #[cfg(feature = "carries-interest-answer")]
        Statement::new("interest-answer", "on"),
        Statement::new("repeated-current-interest", "answer-each"),
        Statement::new("lookup-after-loss", "on"),
        #[cfg(feature = "carries-reconnect-pace")]
        Statement::new("reconnect", "as-mode"),
        #[cfg(feature = "carries-connect-holds-endpoint")]
        Statement::new("client-connect-holds-endpoint", "off"),
        #[cfg(feature = "carries-peer-close-final")]
        Statement::new("peer-close-is-final", "off"),
        Statement::new("loss-close", "client-sessions"),
        #[cfg(feature = "carries-listen-in-background")]
        Statement::new("listen-in-background", "on"),
        #[cfg(feature = "carries-accept-pending-close")]
        Statement::new("accept-pending-close", "on"),
        #[cfg(feature = "carries-concurrent-reads")]
        Statement::new("concurrent-reads", "on"),
        #[cfg(feature = "carries-query-replies-with-final")]
        Statement::new("query-replies-with-final", "on"),
        #[cfg(feature = "carries-reassembly-router")]
        Statement::new("reassembly-router", "on"),
        #[cfg(feature = "carries-multicast-send-hold")]
        Statement::new("multicast-send-hold", "on"),
        #[cfg(feature = "carries-group-tx-coalesce")]
        Statement::new("group-tx-coalesce", "off"),
        #[cfg(feature = "carries-connect-joins-group")]
        Statement::new("connect-joins-group", "on"),
        #[cfg(feature = "carries-access-acl-multicast")]
        Statement::new("govern-multicast", "on"),
        #[cfg(feature = "carries-link-admission")]
        Statement::new("link-admission", "on"),
        #[cfg(feature = "carries-link-takeover")]
        Statement::new("link-takeover", "keep-held"),
        #[cfg(feature = "carries-handshake-regions")]
        Statement::new("handshake-regions", "on"),
        #[cfg(feature = "carries-ext-body-rules")]
        Statement::new("ext-body-rules", "on"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("reply-ext-chain", "refuse"),
        #[cfg(feature = "carries-outbound-key-canon")]
        Statement::new("outbound-key-canon", "on"),
        #[cfg(feature = "carries-tls-material-at-link")]
        Statement::new("tls-material-at-link", "off"),
        #[cfg(feature = "carries-tls-empty-roots-refused")]
        Statement::new("tls-empty-roots-refused", "on"),
        Statement::new("declare-qos-ext", "implied"),
        Statement::new("router-declared-key", "as-given"),
        Statement::new("redeclared-key-announce", "again"),
        Statement::new("reply-err-key", "empty"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("reply-err-qos", "data-block"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("request-target", "omit"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("consolidation-numbering", "none-at-zero"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("liveliness-interest-qos", "omit"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("closed-entity-key", "take"),
        Statement::new("liveliness-interest-keyexprs", "ask"),
        Statement::new("declared-key-announce", "at-first-entity"),
        Statement::new("declared-key-retire", "at-close"),
        Statement::new("retraction-naming", "declared"),
        Statement::new("entity-key-declaration", "zenoh-pico"),
        #[cfg(feature = "carries-close-tells-peers")]
        Statement::new("close-tells-peers", "on"),
        #[cfg(feature = "carries-initial-final-every-peer-link")]
        Statement::new("initial-final-every-peer-link", "on"),
        #[cfg(feature = "carries-congestion-control-check")]
        Statement::new("congestion-control-check", "on"),
        Statement::new("initial-push-interest-id", "zero"),
        #[cfg(feature = "carries-zenoh-session-rules")]
        Statement::new("initial-push-remote", "any-role"),
        Statement::new("link-refusal", "fin"),
        Statement::new("establishment-failure", "fin"),
        Statement::new("link-activation", "at-open"),
        Statement::new("endpoint-pair-rule", "pico"),
        Statement::new("peer-asks-peers-entities", "when-a-router"),
        Statement::new("peer-ends-asks-on-peers", "always"),
        #[cfg(feature = "carries-keep-alive-after-send")]
        Statement::new("keep-alive-pace", "tick"),
    ]),
};

// The set holds a statement only when the build has its policy and value, once.
const _: () = assert!(PROFILE_EXTENDED.statements.len() == 61 + count_set(&CARRIED));

/// Every profile the declaration states, which a document names by its id (`zext/profile`).
pub const DECLARED_PROFILES: [Profile; 2] = [PROFILE_STANDARD, PROFILE_EXTENDED];

/// The value `zenoh-pico`'s own build gives each policy, and the place of this build's
/// default among the policy's values.
const OWN_ZENOH_PICO: [OwnValue; 125] = [
    OwnValue::new(
        "multicast-loopback",
        "os-default",
        <MulticastLoopback as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tcp-keepalive",
        "on",
        <TcpKeepalive as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "udp-interface-bind",
        "address",
        <UdpInterfaceBind as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-no-progress-deadline",
        "off",
        <TxNoProgressDeadline as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-expiry-keeps-session",
        "on",
        <TxExpiryKeepsSession as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "send-without-link",
        "refuse",
        <SendWithoutLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-pacing",
        "off",
        <DeclarationSyncPacing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-final-in-burst",
        "off",
        <DeclarationSyncFinalInBurst as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "datagram-fragment-pacing",
        "off",
        <DatagramFragmentPacing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-link-requires-iface",
        "on",
        <MulticastLinkRequiresIface as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "listen-port-zero",
        "off",
        <ListenPortZero as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reliable-gap-reconnect",
        "off",
        <ReliableGapReconnect as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-link-restriction",
        "off",
        <EntityLinkRestriction as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "targeted-query",
        "off",
        <TargetedQuery as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "targeted-publication",
        "off",
        <TargetedPublication as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "publisher-admission-retry",
        "off",
        <PublisherAdmissionRetry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multi-route-atomic-tx",
        "off",
        <MultiRouteAtomicTx as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-timestamp-opt-in",
        "off",
        <EntityTimestampOptIn as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-auto-timestamp",
        "off",
        <ReplyAutoTimestamp as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "subscriber-overload",
        "block",
        <SubscriberOverload as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new("key-set", "open", <KeySet as PolicyValue>::DEFAULT as usize),
    OwnValue::new(
        "sn-resolution",
        "bits-32",
        <SnResolution as PolicyValue>::DEFAULT.position(),
    ),
    OwnValue::new(
        "join-sn-resolution",
        "own",
        <JoinSnResolution as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "open-initial-sn",
        "zero",
        <OpenInitialSn as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-lease",
        "dialler-adopts",
        <LinkLease as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "droppable",
        "congestion-control",
        <Droppable as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "supervision-after-expiry",
        "latch",
        <SupervisionAfterExpiry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "e2e-supervision-notify",
        "status-only",
        <E2eSupervisionNotify as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-reply-shape",
        "frame-per-sample",
        <ReplayReplyShape as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-serve-holds-sends",
        "off",
        <ReplayServeHoldsSends as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-live-before-answer",
        "deliver",
        <ReplayLiveBeforeAnswer as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "event-ring-full",
        "overwrite-oldest",
        <EventRingFull as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "clock-quality-stamping",
        "always",
        <ClockQualityStamping as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "routing-face-drive",
        "task-per-face",
        <RoutingFaceDrive as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "routing-table-sharing",
        "rwlock",
        <RoutingTableSharing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reassembly-pool-overflow",
        "reject",
        <ReassemblyPoolOverflow as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "fragment-first-after-gap",
        "drop",
        <FragmentFirstAfterGap as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "stale-sn-chain",
        "end",
        <StaleSnChain as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-tie-order",
        "zid-number",
        <LinkTieOrder as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "crossing-links",
        "keep-each",
        <CrossingLinks as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "query-unanswerable-final",
        "none",
        <QueryUnanswerableFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "zid-derivation",
        "random",
        <ZidDerivation as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-stray-message",
        "fail",
        <HandshakeStrayMessage as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-cookie",
        "unchecked",
        <HandshakeCookie as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "key-wire-form",
        "declared",
        <KeyWireForm as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-timeout",
        "give-up-interest",
        <DeclarationSyncTimeout as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "key-declaration-demand",
        "every-link",
        <KeyDeclarationDemand as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-publish-drop",
        "every-face",
        <HeldPublishDrop as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "write-filter-scope",
        "session",
        <WriteFilterScope as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "querier-matching-includes",
        "off",
        <QuerierMatchingIncludes as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "aggregate-filter-match",
        "equals",
        <AggregateFilterMatch as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-declarations",
        "off",
        <MulticastDeclarations as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "local-subscriber",
        "off",
        <LocalSubscriber as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "local-queryable",
        "off",
        <LocalQueryable as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-source-retention",
        "off",
        <AdvancedSourceRetention as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-node-clock",
        "off",
        <AdvancedNodeClock as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-time-grammar",
        "off",
        <AdvancedTimeGrammar as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-group-socket",
        "off",
        <ScoutGroupSocket as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-wildcard-ask",
        "off",
        <ScoutWildcardAsk as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-multicast-interfaces",
        "off",
        <ScoutMulticastInterfaces as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-rx-verdicts",
        "off",
        <ScoutRxVerdicts as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scouting-ext-read-past",
        "off",
        <ScoutingExtReadPast as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-fragment-credit",
        "off",
        <TxFragmentCredit as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-held-wait",
        "off",
        <TxHeldWait as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "dial-in-flight",
        "off",
        <DialInFlight as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "dial-address-reader",
        "off",
        <DialAddressReader as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-sieve",
        "off",
        <HandshakeSieve as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "interest-future",
        "off",
        <InterestFuture as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "interest-answer",
        "off",
        <InterestAnswer as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "repeated-current-interest",
        "answer-each",
        <RepeatedCurrentInterest as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "lookup-after-loss",
        "on",
        <LookupAfterLoss as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reconnect",
        "as-mode",
        <Reconnect as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "client-connect-holds-endpoint",
        "off",
        <ClientConnectHoldsEndpoint as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-close-is-final",
        "off",
        <PeerCloseIsFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "loss-close",
        "client-sessions",
        <LossClose as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "listen-in-background",
        "off",
        <ListenInBackground as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "accept-pending-close",
        "off",
        <AcceptPendingClose as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "concurrent-reads",
        "off",
        <ConcurrentReads as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "query-replies-with-final",
        "off",
        <QueryRepliesWithFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reassembly-router",
        "off",
        <ReassemblyRouter as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-send-hold",
        "off",
        <MulticastSendHold as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "group-tx-coalesce",
        "off",
        <GroupTxCoalesce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "connect-joins-group",
        "off",
        <ConnectJoinsGroup as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "govern-multicast",
        "off",
        <GovernMulticast as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-admission",
        "off",
        <LinkAdmission as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-takeover",
        "keep-held",
        <LinkTakeover as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-regions",
        "off",
        <HandshakeRegions as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "ext-body-rules",
        "off",
        <ExtBodyRules as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-ext-chain",
        "refuse",
        <ReplyExtChain as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "outbound-key-canon",
        "off",
        <OutboundKeyCanon as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tls-material-at-link",
        "off",
        <TlsMaterialAtLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tls-empty-roots-refused",
        "on",
        <TlsEmptyRootsRefused as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declare-qos-ext",
        "implied",
        <DeclareQosExt as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-replies-at-deadline",
        "discard",
        <HeldRepliesAtDeadline as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "consolidation-tie",
        "first",
        <ConsolidationTie as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-payload-pieces",
        "whole",
        <HeldPayloadPieces as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "keyexpr-canonical-only",
        "off",
        <KeyexprCanonicalOnly as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "router-declared-key",
        "as-given",
        <RouterDeclaredKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "redeclared-key-announce",
        "again",
        <RedeclaredKeyAnnounce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-err-key",
        "empty",
        <ReplyErrKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-err-qos",
        "data-block",
        <ReplyErrQos as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "request-target",
        "omit",
        <RequestTarget as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "consolidation-numbering",
        "none-at-zero",
        <ConsolidationNumbering as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "liveliness-interest-qos",
        "omit",
        <LivelinessInterestQos as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "closed-entity-key",
        "take",
        <ClosedEntityKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "liveliness-interest-keyexprs",
        "ask",
        <LivelinessInterestKeyexprs as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declared-key-announce",
        "at-declare",
        <DeclaredKeyAnnounce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declared-key-retire",
        "at-undeclare",
        <DeclaredKeyRetire as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "retraction-naming",
        "declared",
        <RetractionNaming as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-key-declaration",
        "zenoh-pico",
        <EntityKeyDeclaration as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "close-tells-peers",
        "off",
        <CloseTellsPeers as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-final-every-peer-link",
        "off",
        <InitialFinalEveryPeerLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "congestion-control-check",
        "off",
        <CongestionControlCheck as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-push-interest-id",
        "zero",
        <InitialPushInterestId as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-push-remote",
        "any-role",
        <InitialPushRemote as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-refusal",
        "fin",
        <LinkRefusal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "establishment-failure",
        "fin",
        <EstablishmentFailure as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-activation",
        "at-open",
        <LinkActivation as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "lease-expiry",
        "once-a-lease",
        <LeaseExpiry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "endpoint-pair-rule",
        "pico",
        <EndpointPairRule as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "known-peer-mismatch",
        "forget-peer",
        <KnownPeerMismatch as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "group-join-rule",
        "pico",
        <GroupJoinRule as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-asks-peers-entities",
        "when-a-router",
        <PeerAsksPeersEntities as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-ends-asks-on-peers",
        "always",
        <PeerEndsAsksOnPeers as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "keep-alive-pace",
        "tick",
        <KeepAlivePace as PolicyValue>::DEFAULT as usize,
    ),
];

/// The profile `zenoh-pico`: every policy a document may state at `zenoh-pico`'s own value,
/// so a session opened under it behaves as `zenoh-pico` whatever the build's defaults are.
const PROFILE_OF_ZENOH_PICO: Profile = Profile {
    id: "zenoh-pico",
    statements: PolicySet::declared(&[
        Statement::new("multicast-loopback", "os-default"),
        Statement::new("tcp-keepalive", "on"),
        Statement::new("udp-interface-bind", "address"),
        Statement::new("tx-no-progress-deadline", "off"),
        Statement::new("tx-expiry-keeps-session", "on"),
        Statement::new("send-without-link", "refuse"),
        Statement::new("declaration-sync-pacing", "off"),
        Statement::new("declaration-sync-final-in-burst", "off"),
        Statement::new("datagram-fragment-pacing", "off"),
        Statement::new("multicast-link-requires-iface", "on"),
        Statement::new("listen-port-zero", "off"),
        Statement::new("reliable-gap-reconnect", "off"),
        Statement::new("entity-link-restriction", "off"),
        Statement::new("targeted-query", "off"),
        Statement::new("targeted-publication", "off"),
        Statement::new("publisher-admission-retry", "off"),
        Statement::new("multi-route-atomic-tx", "off"),
        Statement::new("entity-timestamp-opt-in", "off"),
        Statement::new("reply-auto-timestamp", "off"),
        Statement::new("subscriber-overload", "block"),
        Statement::new("key-set", "open"),
        Statement::new("sn-resolution", "bits-32"),
        Statement::new("join-sn-resolution", "own"),
        Statement::new("open-initial-sn", "zero"),
        Statement::new("link-lease", "dialler-adopts"),
        Statement::new("droppable", "congestion-control"),
        Statement::new("supervision-after-expiry", "latch"),
        Statement::new("e2e-supervision-notify", "status-only"),
        Statement::new("replay-reply-shape", "frame-per-sample"),
        Statement::new("replay-serve-holds-sends", "off"),
        Statement::new("replay-live-before-answer", "deliver"),
        Statement::new("event-ring-full", "overwrite-oldest"),
        Statement::new("clock-quality-stamping", "always"),
        Statement::new("routing-face-drive", "task-per-face"),
        Statement::new("routing-table-sharing", "rwlock"),
        Statement::new("reassembly-pool-overflow", "reject"),
        Statement::new("fragment-first-after-gap", "drop"),
        Statement::new("stale-sn-chain", "end"),
        Statement::new("link-tie-order", "zid-number"),
        Statement::new("crossing-links", "keep-each"),
        Statement::new("query-unanswerable-final", "none"),
        Statement::new("zid-derivation", "random"),
        Statement::new("handshake-stray-message", "fail"),
        Statement::new("handshake-cookie", "unchecked"),
        Statement::new("key-wire-form", "declared"),
        Statement::new("declaration-sync-timeout", "give-up-interest"),
        Statement::new("key-declaration-demand", "every-link"),
        Statement::new("held-publish-drop", "every-face"),
        Statement::new("write-filter-scope", "session"),
        Statement::new("querier-matching-includes", "off"),
        Statement::new("aggregate-filter-match", "equals"),
        Statement::new("multicast-declarations", "off"),
        Statement::new("local-subscriber", "off"),
        Statement::new("local-queryable", "off"),
        Statement::new("advanced-source-retention", "off"),
        Statement::new("advanced-node-clock", "off"),
        Statement::new("advanced-time-grammar", "off"),
        Statement::new("scout-group-socket", "off"),
        Statement::new("scout-wildcard-ask", "off"),
        Statement::new("scout-multicast-interfaces", "off"),
        Statement::new("scout-rx-verdicts", "off"),
        Statement::new("scouting-ext-read-past", "off"),
        Statement::new("tx-fragment-credit", "off"),
        Statement::new("tx-held-wait", "off"),
        Statement::new("dial-in-flight", "off"),
        Statement::new("dial-address-reader", "off"),
        Statement::new("handshake-sieve", "off"),
        Statement::new("interest-future", "off"),
        Statement::new("interest-answer", "off"),
        Statement::new("repeated-current-interest", "answer-each"),
        Statement::new("lookup-after-loss", "on"),
        Statement::new("reconnect", "as-mode"),
        Statement::new("client-connect-holds-endpoint", "off"),
        Statement::new("peer-close-is-final", "off"),
        Statement::new("loss-close", "client-sessions"),
        Statement::new("listen-in-background", "off"),
        Statement::new("accept-pending-close", "off"),
        Statement::new("concurrent-reads", "off"),
        Statement::new("query-replies-with-final", "off"),
        Statement::new("reassembly-router", "off"),
        Statement::new("multicast-send-hold", "off"),
        Statement::new("group-tx-coalesce", "off"),
        Statement::new("connect-joins-group", "off"),
        Statement::new("govern-multicast", "off"),
        Statement::new("link-admission", "off"),
        Statement::new("link-takeover", "keep-held"),
        Statement::new("handshake-regions", "off"),
        Statement::new("ext-body-rules", "off"),
        Statement::new("reply-ext-chain", "refuse"),
        Statement::new("outbound-key-canon", "off"),
        Statement::new("tls-material-at-link", "off"),
        Statement::new("tls-empty-roots-refused", "on"),
        Statement::new("declare-qos-ext", "implied"),
        Statement::new("router-declared-key", "as-given"),
        Statement::new("redeclared-key-announce", "again"),
        Statement::new("reply-err-key", "empty"),
        Statement::new("reply-err-qos", "data-block"),
        Statement::new("request-target", "omit"),
        Statement::new("consolidation-numbering", "none-at-zero"),
        Statement::new("liveliness-interest-qos", "omit"),
        Statement::new("closed-entity-key", "take"),
        Statement::new("liveliness-interest-keyexprs", "ask"),
        Statement::new("declared-key-announce", "at-declare"),
        Statement::new("declared-key-retire", "at-undeclare"),
        Statement::new("retraction-naming", "declared"),
        Statement::new("entity-key-declaration", "zenoh-pico"),
        Statement::new("close-tells-peers", "off"),
        Statement::new("initial-final-every-peer-link", "off"),
        Statement::new("congestion-control-check", "off"),
        Statement::new("initial-push-interest-id", "zero"),
        Statement::new("initial-push-remote", "any-role"),
        Statement::new("link-refusal", "fin"),
        Statement::new("establishment-failure", "fin"),
        Statement::new("link-activation", "at-open"),
        Statement::new("endpoint-pair-rule", "pico"),
        Statement::new("peer-asks-peers-entities", "when-a-router"),
        Statement::new("peer-ends-asks-on-peers", "always"),
        Statement::new("keep-alive-pace", "tick"),
    ]),
};

/// The value `zenoh-c`'s own build gives each policy, and the place of this build's default
/// among the policy's values.
const OWN_ZENOH_C: [OwnValue; 125] = [
    OwnValue::new(
        "multicast-loopback",
        "os-default",
        <MulticastLoopback as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tcp-keepalive",
        "os-default",
        <TcpKeepalive as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "udp-interface-bind",
        "device",
        <UdpInterfaceBind as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-no-progress-deadline",
        "off",
        <TxNoProgressDeadline as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-expiry-keeps-session",
        "off",
        <TxExpiryKeepsSession as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "send-without-link",
        "accept",
        <SendWithoutLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-pacing",
        "off",
        <DeclarationSyncPacing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-final-in-burst",
        "off",
        <DeclarationSyncFinalInBurst as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "datagram-fragment-pacing",
        "off",
        <DatagramFragmentPacing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-link-requires-iface",
        "off",
        <MulticastLinkRequiresIface as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "listen-port-zero",
        "on",
        <ListenPortZero as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reliable-gap-reconnect",
        "off",
        <ReliableGapReconnect as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-link-restriction",
        "off",
        <EntityLinkRestriction as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "targeted-query",
        "off",
        <TargetedQuery as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "targeted-publication",
        "off",
        <TargetedPublication as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "publisher-admission-retry",
        "off",
        <PublisherAdmissionRetry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multi-route-atomic-tx",
        "off",
        <MultiRouteAtomicTx as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-timestamp-opt-in",
        "off",
        <EntityTimestampOptIn as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-auto-timestamp",
        "off",
        <ReplyAutoTimestamp as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "subscriber-overload",
        "block",
        <SubscriberOverload as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new("key-set", "open", <KeySet as PolicyValue>::DEFAULT as usize),
    OwnValue::new(
        "sn-resolution",
        "bits-32",
        <SnResolution as PolicyValue>::DEFAULT.position(),
    ),
    OwnValue::new(
        "join-sn-resolution",
        "default",
        <JoinSnResolution as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "open-initial-sn",
        "zid-hash",
        <OpenInitialSn as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-lease",
        "peers",
        <LinkLease as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "droppable",
        "best-effort-or-drop",
        <Droppable as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "supervision-after-expiry",
        "latch",
        <SupervisionAfterExpiry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "e2e-supervision-notify",
        "status-only",
        <E2eSupervisionNotify as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-reply-shape",
        "frame-per-sample",
        <ReplayReplyShape as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-serve-holds-sends",
        "off",
        <ReplayServeHoldsSends as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-live-before-answer",
        "deliver",
        <ReplayLiveBeforeAnswer as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "event-ring-full",
        "overwrite-oldest",
        <EventRingFull as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "clock-quality-stamping",
        "always",
        <ClockQualityStamping as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "routing-face-drive",
        "task-per-face",
        <RoutingFaceDrive as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "routing-table-sharing",
        "rwlock",
        <RoutingTableSharing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reassembly-pool-overflow",
        "reject",
        <ReassemblyPoolOverflow as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "fragment-first-after-gap",
        "restart",
        <FragmentFirstAfterGap as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "stale-sn-chain",
        "keep",
        <StaleSnChain as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-tie-order",
        "zid-number",
        <LinkTieOrder as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "crossing-links",
        "tie-by-zid",
        <CrossingLinks as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "query-unanswerable-final",
        "none",
        <QueryUnanswerableFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "zid-derivation",
        "random",
        <ZidDerivation as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-stray-message",
        "fail",
        <HandshakeStrayMessage as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-cookie",
        "stateless",
        <HandshakeCookie as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "key-wire-form",
        "declared",
        <KeyWireForm as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-timeout",
        "give-up-interest",
        <DeclarationSyncTimeout as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "key-declaration-demand",
        "south-on-interest",
        <KeyDeclarationDemand as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-publish-drop",
        "held-faces",
        <HeldPublishDrop as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "write-filter-scope",
        "session",
        <WriteFilterScope as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "querier-matching-includes",
        "on",
        <QuerierMatchingIncludes as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "aggregate-filter-match",
        "intersects",
        <AggregateFilterMatch as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-declarations",
        "off",
        <MulticastDeclarations as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "local-subscriber",
        "on",
        <LocalSubscriber as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "local-queryable",
        "on",
        <LocalQueryable as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-source-retention",
        "off",
        <AdvancedSourceRetention as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-node-clock",
        "off",
        <AdvancedNodeClock as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-time-grammar",
        "off",
        <AdvancedTimeGrammar as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-group-socket",
        "off",
        <ScoutGroupSocket as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-wildcard-ask",
        "on",
        <ScoutWildcardAsk as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-multicast-interfaces",
        "on",
        <ScoutMulticastInterfaces as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-rx-verdicts",
        "off",
        <ScoutRxVerdicts as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scouting-ext-read-past",
        "off",
        <ScoutingExtReadPast as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-fragment-credit",
        "off",
        <TxFragmentCredit as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-held-wait",
        "off",
        <TxHeldWait as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "dial-in-flight",
        "off",
        <DialInFlight as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "dial-address-reader",
        "off",
        <DialAddressReader as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-sieve",
        "on",
        <HandshakeSieve as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "interest-future",
        "on",
        <InterestFuture as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "interest-answer",
        "on",
        <InterestAnswer as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "repeated-current-interest",
        "answer-each",
        <RepeatedCurrentInterest as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "lookup-after-loss",
        "off",
        <LookupAfterLoss as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reconnect",
        "immediate-backoff",
        <Reconnect as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "client-connect-holds-endpoint",
        "on",
        <ClientConnectHoldsEndpoint as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-close-is-final",
        "off",
        <PeerCloseIsFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "loss-close",
        "never",
        <LossClose as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "listen-in-background",
        "on",
        <ListenInBackground as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "accept-pending-close",
        "on",
        <AcceptPendingClose as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "concurrent-reads",
        "on",
        <ConcurrentReads as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "query-replies-with-final",
        "off",
        <QueryRepliesWithFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reassembly-router",
        "off",
        <ReassemblyRouter as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-send-hold",
        "off",
        <MulticastSendHold as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "group-tx-coalesce",
        "off",
        <GroupTxCoalesce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "connect-joins-group",
        "off",
        <ConnectJoinsGroup as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "govern-multicast",
        "off",
        <GovernMulticast as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-admission",
        "on",
        <LinkAdmission as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-takeover",
        "keep-held",
        <LinkTakeover as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-regions",
        "off",
        <HandshakeRegions as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "ext-body-rules",
        "off",
        <ExtBodyRules as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-ext-chain",
        "read-past",
        <ReplyExtChain as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "outbound-key-canon",
        "off",
        <OutboundKeyCanon as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tls-material-at-link",
        "on",
        <TlsMaterialAtLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tls-empty-roots-refused",
        "off",
        <TlsEmptyRootsRefused as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declare-qos-ext",
        "stamped",
        <DeclareQosExt as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-replies-at-deadline",
        "deliver",
        <HeldRepliesAtDeadline as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "consolidation-tie",
        "last",
        <ConsolidationTie as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-payload-pieces",
        "whole",
        <HeldPayloadPieces as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "keyexpr-canonical-only",
        "on",
        <KeyexprCanonicalOnly as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "router-declared-key",
        "as-given",
        <RouterDeclaredKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "redeclared-key-announce",
        "once",
        <RedeclaredKeyAnnounce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-err-key",
        "query-key",
        <ReplyErrKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-err-qos",
        "query",
        <ReplyErrQos as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "request-target",
        "carry",
        <RequestTarget as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "consolidation-numbering",
        "auto-at-zero",
        <ConsolidationNumbering as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "liveliness-interest-qos",
        "carry",
        <LivelinessInterestQos as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "closed-entity-key",
        "keep",
        <ClosedEntityKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "liveliness-interest-keyexprs",
        "ask",
        <LivelinessInterestKeyexprs as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declared-key-announce",
        "at-declare",
        <DeclaredKeyAnnounce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declared-key-retire",
        "at-undeclare",
        <DeclaredKeyRetire as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "retraction-naming",
        "none",
        <RetractionNaming as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-key-declaration",
        "zenoh",
        <EntityKeyDeclaration as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "close-tells-peers",
        "off",
        <CloseTellsPeers as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-final-every-peer-link",
        "off",
        <InitialFinalEveryPeerLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "congestion-control-check",
        "off",
        <CongestionControlCheck as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-push-interest-id",
        "none",
        <InitialPushInterestId as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-push-remote",
        "north-bound-peer",
        <InitialPushRemote as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-refusal",
        "close-with-reason",
        <LinkRefusal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "establishment-failure",
        "close-with-reason",
        <EstablishmentFailure as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-activation",
        "at-open",
        <LinkActivation as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "lease-expiry",
        "after-last-receipt",
        <LeaseExpiry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "endpoint-pair-rule",
        "zenoh",
        <EndpointPairRule as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "known-peer-mismatch",
        "end-transport",
        <KnownPeerMismatch as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "group-join-rule",
        "zenoh",
        <GroupJoinRule as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-asks-peers-entities",
        "never",
        <PeerAsksPeersEntities as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-ends-asks-on-peers",
        "never",
        <PeerEndsAsksOnPeers as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "keep-alive-pace",
        "after-last-send",
        <KeepAlivePace as PolicyValue>::DEFAULT as usize,
    ),
];

/// The profile `zenoh-c`: every policy a document may state at `zenoh-c`'s own value, so a
/// session opened under it behaves as `zenoh-c` whatever the build's defaults are.
const PROFILE_OF_ZENOH_C: Profile = Profile {
    id: "zenoh-c",
    statements: PolicySet::declared(&[
        Statement::new("multicast-loopback", "os-default"),
        Statement::new("tcp-keepalive", "os-default"),
        Statement::new("udp-interface-bind", "device"),
        Statement::new("tx-no-progress-deadline", "off"),
        Statement::new("tx-expiry-keeps-session", "off"),
        Statement::new("send-without-link", "accept"),
        Statement::new("declaration-sync-pacing", "off"),
        Statement::new("declaration-sync-final-in-burst", "off"),
        Statement::new("datagram-fragment-pacing", "off"),
        Statement::new("multicast-link-requires-iface", "off"),
        Statement::new("listen-port-zero", "on"),
        Statement::new("reliable-gap-reconnect", "off"),
        Statement::new("entity-link-restriction", "off"),
        Statement::new("targeted-query", "off"),
        Statement::new("targeted-publication", "off"),
        Statement::new("publisher-admission-retry", "off"),
        Statement::new("multi-route-atomic-tx", "off"),
        Statement::new("entity-timestamp-opt-in", "off"),
        Statement::new("reply-auto-timestamp", "off"),
        Statement::new("subscriber-overload", "block"),
        Statement::new("key-set", "open"),
        Statement::new("sn-resolution", "bits-32"),
        Statement::new("join-sn-resolution", "default"),
        Statement::new("open-initial-sn", "zid-hash"),
        Statement::new("link-lease", "peers"),
        Statement::new("droppable", "best-effort-or-drop"),
        Statement::new("supervision-after-expiry", "latch"),
        Statement::new("e2e-supervision-notify", "status-only"),
        Statement::new("replay-reply-shape", "frame-per-sample"),
        Statement::new("replay-serve-holds-sends", "off"),
        Statement::new("replay-live-before-answer", "deliver"),
        Statement::new("event-ring-full", "overwrite-oldest"),
        Statement::new("clock-quality-stamping", "always"),
        Statement::new("routing-face-drive", "task-per-face"),
        Statement::new("routing-table-sharing", "rwlock"),
        Statement::new("reassembly-pool-overflow", "reject"),
        Statement::new("fragment-first-after-gap", "restart"),
        Statement::new("stale-sn-chain", "keep"),
        Statement::new("link-tie-order", "zid-number"),
        Statement::new("crossing-links", "tie-by-zid"),
        Statement::new("query-unanswerable-final", "none"),
        Statement::new("zid-derivation", "random"),
        Statement::new("handshake-stray-message", "fail"),
        Statement::new("handshake-cookie", "stateless"),
        Statement::new("key-wire-form", "declared"),
        Statement::new("declaration-sync-timeout", "give-up-interest"),
        Statement::new("key-declaration-demand", "south-on-interest"),
        Statement::new("held-publish-drop", "held-faces"),
        Statement::new("write-filter-scope", "session"),
        Statement::new("querier-matching-includes", "on"),
        Statement::new("aggregate-filter-match", "intersects"),
        Statement::new("multicast-declarations", "off"),
        Statement::new("local-subscriber", "on"),
        Statement::new("local-queryable", "on"),
        Statement::new("advanced-source-retention", "off"),
        Statement::new("advanced-node-clock", "off"),
        Statement::new("advanced-time-grammar", "off"),
        Statement::new("scout-group-socket", "off"),
        Statement::new("scout-wildcard-ask", "on"),
        Statement::new("scout-multicast-interfaces", "on"),
        Statement::new("scout-rx-verdicts", "off"),
        Statement::new("scouting-ext-read-past", "off"),
        Statement::new("tx-fragment-credit", "off"),
        Statement::new("tx-held-wait", "off"),
        Statement::new("dial-in-flight", "off"),
        Statement::new("dial-address-reader", "off"),
        Statement::new("handshake-sieve", "on"),
        Statement::new("interest-future", "on"),
        Statement::new("interest-answer", "on"),
        Statement::new("repeated-current-interest", "answer-each"),
        Statement::new("lookup-after-loss", "off"),
        Statement::new("reconnect", "immediate-backoff"),
        Statement::new("client-connect-holds-endpoint", "on"),
        Statement::new("peer-close-is-final", "off"),
        Statement::new("loss-close", "never"),
        Statement::new("listen-in-background", "on"),
        Statement::new("accept-pending-close", "on"),
        Statement::new("concurrent-reads", "on"),
        Statement::new("query-replies-with-final", "off"),
        Statement::new("reassembly-router", "off"),
        Statement::new("multicast-send-hold", "off"),
        Statement::new("group-tx-coalesce", "off"),
        Statement::new("connect-joins-group", "off"),
        Statement::new("govern-multicast", "off"),
        Statement::new("link-admission", "on"),
        Statement::new("link-takeover", "keep-held"),
        Statement::new("handshake-regions", "off"),
        Statement::new("ext-body-rules", "off"),
        Statement::new("reply-ext-chain", "read-past"),
        Statement::new("outbound-key-canon", "off"),
        Statement::new("tls-material-at-link", "on"),
        Statement::new("tls-empty-roots-refused", "off"),
        Statement::new("declare-qos-ext", "stamped"),
        Statement::new("router-declared-key", "as-given"),
        Statement::new("redeclared-key-announce", "once"),
        Statement::new("reply-err-key", "query-key"),
        Statement::new("reply-err-qos", "query"),
        Statement::new("request-target", "carry"),
        Statement::new("consolidation-numbering", "auto-at-zero"),
        Statement::new("liveliness-interest-qos", "carry"),
        Statement::new("closed-entity-key", "keep"),
        Statement::new("liveliness-interest-keyexprs", "ask"),
        Statement::new("declared-key-announce", "at-declare"),
        Statement::new("declared-key-retire", "at-undeclare"),
        Statement::new("retraction-naming", "none"),
        Statement::new("entity-key-declaration", "zenoh"),
        Statement::new("close-tells-peers", "off"),
        Statement::new("initial-final-every-peer-link", "off"),
        Statement::new("congestion-control-check", "off"),
        Statement::new("initial-push-interest-id", "none"),
        Statement::new("initial-push-remote", "north-bound-peer"),
        Statement::new("link-refusal", "close-with-reason"),
        Statement::new("establishment-failure", "close-with-reason"),
        Statement::new("link-activation", "at-open"),
        Statement::new("endpoint-pair-rule", "zenoh"),
        Statement::new("peer-asks-peers-entities", "never"),
        Statement::new("peer-ends-asks-on-peers", "never"),
        Statement::new("keep-alive-pace", "after-last-send"),
    ]),
};

/// The value `zenoh`'s own build gives each policy, and the place of this build's default
/// among the policy's values.
const OWN_ZENOH: [OwnValue; 125] = [
    OwnValue::new(
        "multicast-loopback",
        "os-default",
        <MulticastLoopback as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tcp-keepalive",
        "os-default",
        <TcpKeepalive as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "udp-interface-bind",
        "device",
        <UdpInterfaceBind as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-no-progress-deadline",
        "off",
        <TxNoProgressDeadline as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-expiry-keeps-session",
        "off",
        <TxExpiryKeepsSession as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "send-without-link",
        "accept",
        <SendWithoutLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-pacing",
        "off",
        <DeclarationSyncPacing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-final-in-burst",
        "off",
        <DeclarationSyncFinalInBurst as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "datagram-fragment-pacing",
        "off",
        <DatagramFragmentPacing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-link-requires-iface",
        "off",
        <MulticastLinkRequiresIface as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "listen-port-zero",
        "on",
        <ListenPortZero as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reliable-gap-reconnect",
        "off",
        <ReliableGapReconnect as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-link-restriction",
        "off",
        <EntityLinkRestriction as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "targeted-query",
        "off",
        <TargetedQuery as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "targeted-publication",
        "off",
        <TargetedPublication as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "publisher-admission-retry",
        "off",
        <PublisherAdmissionRetry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multi-route-atomic-tx",
        "off",
        <MultiRouteAtomicTx as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-timestamp-opt-in",
        "off",
        <EntityTimestampOptIn as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-auto-timestamp",
        "off",
        <ReplyAutoTimestamp as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "subscriber-overload",
        "block",
        <SubscriberOverload as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new("key-set", "open", <KeySet as PolicyValue>::DEFAULT as usize),
    OwnValue::new(
        "sn-resolution",
        "bits-32",
        <SnResolution as PolicyValue>::DEFAULT.position(),
    ),
    OwnValue::new(
        "join-sn-resolution",
        "default",
        <JoinSnResolution as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "open-initial-sn",
        "zid-hash",
        <OpenInitialSn as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-lease",
        "peers",
        <LinkLease as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "droppable",
        "best-effort-or-drop",
        <Droppable as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "supervision-after-expiry",
        "latch",
        <SupervisionAfterExpiry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "e2e-supervision-notify",
        "status-only",
        <E2eSupervisionNotify as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-reply-shape",
        "frame-per-sample",
        <ReplayReplyShape as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-serve-holds-sends",
        "off",
        <ReplayServeHoldsSends as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "replay-live-before-answer",
        "deliver",
        <ReplayLiveBeforeAnswer as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "event-ring-full",
        "overwrite-oldest",
        <EventRingFull as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "clock-quality-stamping",
        "always",
        <ClockQualityStamping as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "routing-face-drive",
        "task-per-face",
        <RoutingFaceDrive as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "routing-table-sharing",
        "rwlock",
        <RoutingTableSharing as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reassembly-pool-overflow",
        "reject",
        <ReassemblyPoolOverflow as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "fragment-first-after-gap",
        "restart",
        <FragmentFirstAfterGap as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "stale-sn-chain",
        "keep",
        <StaleSnChain as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-tie-order",
        "zid-number",
        <LinkTieOrder as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "crossing-links",
        "tie-by-zid",
        <CrossingLinks as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "query-unanswerable-final",
        "none",
        <QueryUnanswerableFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "zid-derivation",
        "random",
        <ZidDerivation as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-stray-message",
        "fail",
        <HandshakeStrayMessage as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-cookie",
        "stateless",
        <HandshakeCookie as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "key-wire-form",
        "declared",
        <KeyWireForm as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declaration-sync-timeout",
        "give-up-interest",
        <DeclarationSyncTimeout as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "key-declaration-demand",
        "south-on-interest",
        <KeyDeclarationDemand as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-publish-drop",
        "held-faces",
        <HeldPublishDrop as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "write-filter-scope",
        "session",
        <WriteFilterScope as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "querier-matching-includes",
        "on",
        <QuerierMatchingIncludes as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "aggregate-filter-match",
        "intersects",
        <AggregateFilterMatch as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-declarations",
        "off",
        <MulticastDeclarations as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "local-subscriber",
        "on",
        <LocalSubscriber as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "local-queryable",
        "on",
        <LocalQueryable as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-source-retention",
        "off",
        <AdvancedSourceRetention as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-node-clock",
        "off",
        <AdvancedNodeClock as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "advanced-time-grammar",
        "off",
        <AdvancedTimeGrammar as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-group-socket",
        "off",
        <ScoutGroupSocket as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-wildcard-ask",
        "on",
        <ScoutWildcardAsk as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-multicast-interfaces",
        "on",
        <ScoutMulticastInterfaces as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scout-rx-verdicts",
        "off",
        <ScoutRxVerdicts as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "scouting-ext-read-past",
        "off",
        <ScoutingExtReadPast as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-fragment-credit",
        "off",
        <TxFragmentCredit as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tx-held-wait",
        "off",
        <TxHeldWait as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "dial-in-flight",
        "off",
        <DialInFlight as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "dial-address-reader",
        "off",
        <DialAddressReader as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-sieve",
        "on",
        <HandshakeSieve as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "interest-future",
        "on",
        <InterestFuture as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "interest-answer",
        "on",
        <InterestAnswer as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "repeated-current-interest",
        "answer-each",
        <RepeatedCurrentInterest as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "lookup-after-loss",
        "off",
        <LookupAfterLoss as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reconnect",
        "immediate-backoff",
        <Reconnect as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "client-connect-holds-endpoint",
        "on",
        <ClientConnectHoldsEndpoint as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-close-is-final",
        "off",
        <PeerCloseIsFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "loss-close",
        "never",
        <LossClose as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "listen-in-background",
        "on",
        <ListenInBackground as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "accept-pending-close",
        "on",
        <AcceptPendingClose as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "concurrent-reads",
        "on",
        <ConcurrentReads as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "query-replies-with-final",
        "off",
        <QueryRepliesWithFinal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reassembly-router",
        "off",
        <ReassemblyRouter as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "multicast-send-hold",
        "off",
        <MulticastSendHold as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "group-tx-coalesce",
        "on",
        <GroupTxCoalesce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "connect-joins-group",
        "off",
        <ConnectJoinsGroup as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "govern-multicast",
        "off",
        <GovernMulticast as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-admission",
        "on",
        <LinkAdmission as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-takeover",
        "keep-held",
        <LinkTakeover as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "handshake-regions",
        "off",
        <HandshakeRegions as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "ext-body-rules",
        "off",
        <ExtBodyRules as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-ext-chain",
        "read-past",
        <ReplyExtChain as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "outbound-key-canon",
        "off",
        <OutboundKeyCanon as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tls-material-at-link",
        "on",
        <TlsMaterialAtLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "tls-empty-roots-refused",
        "off",
        <TlsEmptyRootsRefused as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declare-qos-ext",
        "stamped",
        <DeclareQosExt as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-replies-at-deadline",
        "deliver",
        <HeldRepliesAtDeadline as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "consolidation-tie",
        "last",
        <ConsolidationTie as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "held-payload-pieces",
        "whole",
        <HeldPayloadPieces as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "keyexpr-canonical-only",
        "on",
        <KeyexprCanonicalOnly as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "router-declared-key",
        "as-given",
        <RouterDeclaredKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "redeclared-key-announce",
        "once",
        <RedeclaredKeyAnnounce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-err-key",
        "query-key",
        <ReplyErrKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "reply-err-qos",
        "query",
        <ReplyErrQos as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "request-target",
        "carry",
        <RequestTarget as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "consolidation-numbering",
        "auto-at-zero",
        <ConsolidationNumbering as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "liveliness-interest-qos",
        "carry",
        <LivelinessInterestQos as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "closed-entity-key",
        "take",
        <ClosedEntityKey as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "liveliness-interest-keyexprs",
        "ask",
        <LivelinessInterestKeyexprs as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declared-key-announce",
        "at-declare",
        <DeclaredKeyAnnounce as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "declared-key-retire",
        "at-undeclare",
        <DeclaredKeyRetire as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "retraction-naming",
        "none",
        <RetractionNaming as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "entity-key-declaration",
        "zenoh",
        <EntityKeyDeclaration as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "close-tells-peers",
        "off",
        <CloseTellsPeers as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-final-every-peer-link",
        "off",
        <InitialFinalEveryPeerLink as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "congestion-control-check",
        "off",
        <CongestionControlCheck as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-push-interest-id",
        "none",
        <InitialPushInterestId as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "initial-push-remote",
        "north-bound-peer",
        <InitialPushRemote as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-refusal",
        "close-with-reason",
        <LinkRefusal as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "establishment-failure",
        "close-with-reason",
        <EstablishmentFailure as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "link-activation",
        "at-open",
        <LinkActivation as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "lease-expiry",
        "after-last-receipt",
        <LeaseExpiry as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "endpoint-pair-rule",
        "zenoh",
        <EndpointPairRule as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "known-peer-mismatch",
        "end-transport",
        <KnownPeerMismatch as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "group-join-rule",
        "zenoh",
        <GroupJoinRule as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-asks-peers-entities",
        "never",
        <PeerAsksPeersEntities as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "peer-ends-asks-on-peers",
        "never",
        <PeerEndsAsksOnPeers as PolicyValue>::DEFAULT as usize,
    ),
    OwnValue::new(
        "keep-alive-pace",
        "after-last-send",
        <KeepAlivePace as PolicyValue>::DEFAULT as usize,
    ),
];

/// The profile `zenoh`: every policy a document may state at `zenoh`'s own value, so a
/// session opened under it behaves as `zenoh` whatever the build's defaults are.
const PROFILE_OF_ZENOH: Profile = Profile {
    id: "zenoh",
    statements: PolicySet::declared(&[
        Statement::new("multicast-loopback", "os-default"),
        Statement::new("tcp-keepalive", "os-default"),
        Statement::new("udp-interface-bind", "device"),
        Statement::new("tx-no-progress-deadline", "off"),
        Statement::new("tx-expiry-keeps-session", "off"),
        Statement::new("send-without-link", "accept"),
        Statement::new("declaration-sync-pacing", "off"),
        Statement::new("declaration-sync-final-in-burst", "off"),
        Statement::new("datagram-fragment-pacing", "off"),
        Statement::new("multicast-link-requires-iface", "off"),
        Statement::new("listen-port-zero", "on"),
        Statement::new("reliable-gap-reconnect", "off"),
        Statement::new("entity-link-restriction", "off"),
        Statement::new("targeted-query", "off"),
        Statement::new("targeted-publication", "off"),
        Statement::new("publisher-admission-retry", "off"),
        Statement::new("multi-route-atomic-tx", "off"),
        Statement::new("entity-timestamp-opt-in", "off"),
        Statement::new("reply-auto-timestamp", "off"),
        Statement::new("subscriber-overload", "block"),
        Statement::new("key-set", "open"),
        Statement::new("sn-resolution", "bits-32"),
        Statement::new("join-sn-resolution", "default"),
        Statement::new("open-initial-sn", "zid-hash"),
        Statement::new("link-lease", "peers"),
        Statement::new("droppable", "best-effort-or-drop"),
        Statement::new("supervision-after-expiry", "latch"),
        Statement::new("e2e-supervision-notify", "status-only"),
        Statement::new("replay-reply-shape", "frame-per-sample"),
        Statement::new("replay-serve-holds-sends", "off"),
        Statement::new("replay-live-before-answer", "deliver"),
        Statement::new("event-ring-full", "overwrite-oldest"),
        Statement::new("clock-quality-stamping", "always"),
        Statement::new("routing-face-drive", "task-per-face"),
        Statement::new("routing-table-sharing", "rwlock"),
        Statement::new("reassembly-pool-overflow", "reject"),
        Statement::new("fragment-first-after-gap", "restart"),
        Statement::new("stale-sn-chain", "keep"),
        Statement::new("link-tie-order", "zid-number"),
        Statement::new("crossing-links", "tie-by-zid"),
        Statement::new("query-unanswerable-final", "none"),
        Statement::new("zid-derivation", "random"),
        Statement::new("handshake-stray-message", "fail"),
        Statement::new("handshake-cookie", "stateless"),
        Statement::new("key-wire-form", "declared"),
        Statement::new("declaration-sync-timeout", "give-up-interest"),
        Statement::new("key-declaration-demand", "south-on-interest"),
        Statement::new("held-publish-drop", "held-faces"),
        Statement::new("write-filter-scope", "session"),
        Statement::new("querier-matching-includes", "on"),
        Statement::new("aggregate-filter-match", "intersects"),
        Statement::new("multicast-declarations", "off"),
        Statement::new("local-subscriber", "on"),
        Statement::new("local-queryable", "on"),
        Statement::new("advanced-source-retention", "off"),
        Statement::new("advanced-node-clock", "off"),
        Statement::new("advanced-time-grammar", "off"),
        Statement::new("scout-group-socket", "off"),
        Statement::new("scout-wildcard-ask", "on"),
        Statement::new("scout-multicast-interfaces", "on"),
        Statement::new("scout-rx-verdicts", "off"),
        Statement::new("scouting-ext-read-past", "off"),
        Statement::new("tx-fragment-credit", "off"),
        Statement::new("tx-held-wait", "off"),
        Statement::new("dial-in-flight", "off"),
        Statement::new("dial-address-reader", "off"),
        Statement::new("handshake-sieve", "on"),
        Statement::new("interest-future", "on"),
        Statement::new("interest-answer", "on"),
        Statement::new("repeated-current-interest", "answer-each"),
        Statement::new("lookup-after-loss", "off"),
        Statement::new("reconnect", "immediate-backoff"),
        Statement::new("client-connect-holds-endpoint", "on"),
        Statement::new("peer-close-is-final", "off"),
        Statement::new("loss-close", "never"),
        Statement::new("listen-in-background", "on"),
        Statement::new("accept-pending-close", "on"),
        Statement::new("concurrent-reads", "on"),
        Statement::new("query-replies-with-final", "off"),
        Statement::new("reassembly-router", "off"),
        Statement::new("multicast-send-hold", "off"),
        Statement::new("group-tx-coalesce", "on"),
        Statement::new("connect-joins-group", "off"),
        Statement::new("govern-multicast", "off"),
        Statement::new("link-admission", "on"),
        Statement::new("link-takeover", "keep-held"),
        Statement::new("handshake-regions", "off"),
        Statement::new("ext-body-rules", "off"),
        Statement::new("reply-ext-chain", "read-past"),
        Statement::new("outbound-key-canon", "off"),
        Statement::new("tls-material-at-link", "on"),
        Statement::new("tls-empty-roots-refused", "off"),
        Statement::new("declare-qos-ext", "stamped"),
        Statement::new("router-declared-key", "as-given"),
        Statement::new("redeclared-key-announce", "once"),
        Statement::new("reply-err-key", "query-key"),
        Statement::new("reply-err-qos", "query"),
        Statement::new("request-target", "carry"),
        Statement::new("consolidation-numbering", "auto-at-zero"),
        Statement::new("liveliness-interest-qos", "carry"),
        Statement::new("closed-entity-key", "take"),
        Statement::new("liveliness-interest-keyexprs", "ask"),
        Statement::new("declared-key-announce", "at-declare"),
        Statement::new("declared-key-retire", "at-undeclare"),
        Statement::new("retraction-naming", "none"),
        Statement::new("entity-key-declaration", "zenoh"),
        Statement::new("close-tells-peers", "off"),
        Statement::new("initial-final-every-peer-link", "off"),
        Statement::new("congestion-control-check", "off"),
        Statement::new("initial-push-interest-id", "none"),
        Statement::new("initial-push-remote", "north-bound-peer"),
        Statement::new("link-refusal", "close-with-reason"),
        Statement::new("establishment-failure", "close-with-reason"),
        Statement::new("link-activation", "at-open"),
        Statement::new("endpoint-pair-rule", "zenoh"),
        Statement::new("peer-asks-peers-entities", "never"),
        Statement::new("peer-ends-asks-on-peers", "never"),
        Statement::new("keep-alive-pace", "after-last-send"),
    ]),
};

/// The profile of each original, and why the build leaves it out where it does: the first
/// policy whose value in that original's own build this build cannot give a session.
pub const ORIGINAL_PROFILES: [OriginalProfile; 3] = [
    OriginalProfile {
        original: Original::ZenohPico,
        profile: PROFILE_OF_ZENOH_PICO,
        departure: departure(&OWN_ZENOH_PICO),
    },
    OriginalProfile {
        original: Original::ZenohC,
        profile: PROFILE_OF_ZENOH_C,
        departure: departure(&OWN_ZENOH_C),
    },
    OriginalProfile {
        original: Original::Zenoh,
        profile: PROFILE_OF_ZENOH,
        departure: departure(&OWN_ZENOH),
    },
];

/// How many profiles the build holds: those the declaration states, the profile of each
/// original the build holds, and those the build declares.
pub const PROFILE_COUNT: usize =
    DECLARED_PROFILES.len() + held_count(&ORIGINAL_PROFILES) + BUILD_PROFILES.len();

/// Every profile the build holds, which a document names by its id (`zext/profile`):
/// those the declaration states, the profile of each original the build holds
/// ([`ORIGINAL_PROFILES`]), and those the build declares (`crate::profile_table`).
pub static PROFILES: [Profile; PROFILE_COUNT] =
    joined(&DECLARED_PROFILES, &ORIGINAL_PROFILES, &BUILD_PROFILES);
