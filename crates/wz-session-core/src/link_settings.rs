// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one link of a session is opened with apart from the session's (`link-settings`): the
//! width of the sequence numbers it offers, its first sequence number, the stack that carries it,
//! its batch, its lease, its keep-alive and how long its handshake may take, what is made of a
//! link to the same node that crossed it, and of a group its beacon interval and its member
//! capacity (`docs/design/zext-link-settings.md`, `docs/design/link-settings-pace.md`,
//! `docs/design/link-paths.md`).
//!
//! A link reads four layers, each member from the innermost layer that states it: the session's
//! own, its path's (a named bundle of endpoints, [`LinkPath`]), its endpoint's (one the
//! configuration dials, listens on or joins) and its node's, once the link names the node it
//! reached ([`RowStatements::of_node`]). One rule resolves them ([`LinkSettings::within`]), so a
//! member an inner layer leaves unstated is never read as the session's while an outer one states
//! it.
//!
//! The rules every engine and every ABI reads here, so a statement is judged once and alike:
//!
//! * A statement is kept whole or not at all ([`LinkStatements::state`]): every member is judged
//!   before it replaces the one stated for the same endpoint, and no member of an earlier
//!   statement survives it.
//! * A width is one the build's `sn-resolution` domain holds ([`crate::sn::sn_resolution_admitted`]),
//!   and an origin lies on the ring of the width the same statement states.
//! * An origin of a statement that leaves the width to the session lies on the session's ring,
//!   judged at the open, once the session's width is known ([`RowStatements::admit_under`]).
//! * A value that sizes memory or the wire (a batch, a group's member capacity) is at most the
//!   layer outside it ([`OuterLayer`]), whose buffers and tables the open sized; a value of time
//!   (a lease, a keep-alive count, a beacon interval) is any but zero, as the session's own is.
//! * A keep-alive count leaves the link silent for less than its lease under the session's pace,
//!   judged at the open ([`crate::lease::pace_keeps_lease`]), as the session's own is.
//! * A member of a group's kind is stated for a group, and one of a link's kind for a link: a group
//!   has no keep-alive, no handshake and no crossing link, and a link no beacon and no members.
//! * A node's statement is a link's and names no carrier: the stack a link rides is chosen before
//!   the link names its node.
//! * An endpoint belongs to one path at most, and a path names one endpoint at least.
//! * The origin a link announces is the stated one projected onto the ring its handshake
//!   negotiated, as zenoh projects its derived one (`SessionLinkActions::state_initial_sn`): a
//!   peer may narrow the ring the statement was judged against.
//!
//! The statements are data an open is handed by the text of each endpoint and binds once to where
//! its config lists it ([`LinkStatements::bind`]), on the heap; a link made after the open reads
//! them where they lie, by its endpoint's row, and takes no memory.

use alloc::string::String;
use alloc::vec::Vec;
use core::num::NonZeroUsize;

use crate::credential_identity::{zid_from_wire, CREDENTIAL_ZID_BYTES};
use crate::policy::{CrossingLinks, KeepAlivePace, SnResolution, SubscriberOverload};
use crate::policy_binding::PolicyValue;
use crate::transport_refusal::EndpointAt;

/// The stack a link rides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkCarrier {
    /// The configuration's: the program's transport when the session is handed one, the system's
    /// sockets otherwise.
    #[default]
    Config,
    /// The system's sockets, whether or not the session is handed a transport of the program's.
    System,
    /// The transport the program supplies.
    Program,
}

impl LinkCarrier {
    /// Whether a link stated this carrier rides the program's transport, in a session that is
    /// handed one (`has_transport`) or not.
    pub const fn rides_program(self, has_transport: bool) -> bool {
        match self {
            Self::Config => has_transport,
            Self::System => false,
            Self::Program => true,
        }
    }
}

/// What a write filter answers of one link, whatever the session's `write-filter-scope` says
/// ([`LinkSettings::write_filter`]).
#[cfg(feature = "link-write-filter")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LinkWriteFilter {
    /// A write is held back from the link by what its own peer declared, once that peer told all
    /// it holds.
    On = 1,
    /// No write is held back from the link, whatever its peer declared.
    Off = 2,
}

/// What one link is opened with apart from the session's. Every member's default is the session's
/// own (its width, its derived origin, the configuration's carrier, its batch, lease and pace), so
/// a statement that sets none opens the link as no statement does.
///
/// Every member is one value of one table, in the order of [`LinkMember`], so what reads, judges
/// or merges a statement goes over the table once, and a member more is a row and no code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkSettings {
    /// The members stated, a bit each ([`LinkMember::bit`]).
    stated: u32,
    /// The value of each member, 0 for one not stated.
    values: [u64; MEMBERS],
}

/// The members of a statement that are numbers, each read and stated by its name.
macro_rules! numbers {
    ($($(#[doc = $doc:literal])* $(#[cfg($on:meta)])? $read:ident, $state:ident: $kind:ty = $member:ident;)*) => {
        $(
            $(#[doc = $doc])*
            $(#[cfg($on)])?
            pub fn $read(&self) -> Option<$kind> {
                self.get(LinkMember::$member)
                    .map(|value| <$kind>::try_from(value).unwrap_or(<$kind>::MAX))
            }

            #[doc = concat!("This statement with [`Self::", stringify!($read), "`] as `stated`.")]
            $(#[cfg($on)])?
            pub fn $state(mut self, stated: Option<$kind>) -> Self {
                self.put(LinkMember::$member, stated.map(|value| value as u64));
                self
            }
        )*
    };
}

/// The waits between the tries of one endpoint ([`LinkSettings::retry`]): the first, each next
/// grown from the last by the session's rule (twice it, as zenoh-pico's backoff grows them, where
/// the session states no schedule), up to the longest. One whose longest is its first waits the
/// same before every try.
#[cfg(feature = "link-times")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkRetry {
    /// The first wait, in milliseconds.
    pub first_ms: u64,
    /// The longest wait, in milliseconds: one below the first holds every wait at the first.
    pub most_ms: u64,
}

/// What a statement states of the waits between the tries of its endpoint, each apart: the first,
/// the longest and what each next is the last one times, as an `f64`'s bits. A wait it leaves out
/// is its session's, as upstream lays an endpoint's `#retry_period_*` over its session's
/// `connect/retry` (`commons/zenoh-config/src/connection_retry.rs` @ `pub fn get_retry_config(`);
/// [`LinkSettings::with_retry`] states the first and the longest, grown by the session's rule.
#[cfg(feature = "link-times")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetryStated {
    /// The first wait, in milliseconds.
    pub first_ms: Option<u64>,
    /// The longest wait, in milliseconds.
    pub most_ms: Option<u64>,
    /// The bits of the `f64` each next wait is the last one times.
    pub factor_bits: Option<u64>,
}

#[cfg(feature = "link-times")]
impl RetryStated {
    /// Whether it states any wait.
    pub const fn states(self) -> bool {
        self.first_ms.is_some() || self.most_ms.is_some() || self.factor_bits.is_some()
    }
}

/// What the life of an endpoint's link reads of its statement: its times that differ from the
/// session's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LifeTimes {
    /// [`LinkSettings::handshake_ms`].
    pub handshake_ms: Option<u64>,
    /// [`LinkSettings::retry_stated`].
    #[cfg(feature = "link-times")]
    pub retry: RetryStated,
    /// [`LinkSettings::attempt_ms`].
    #[cfg(feature = "link-times")]
    pub attempt_ms: Option<u64>,
}

/// A member of a statement: its place in the statement's table, and how a refusal names it. The
/// first [`LinkSettings::COUNTS`] are those a value of 0 leaves to the layer around.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LinkMember {
    /// [`LinkSettings::batch_size`].
    Batch,
    /// [`LinkSettings::lease_ms`].
    Lease,
    /// [`LinkSettings::keep_alive`].
    KeepAlive,
    /// [`LinkSettings::join_interval_ms`].
    JoinInterval,
    /// [`LinkSettings::max_members`].
    Members,
    /// [`LinkSettings::handshake_ms`].
    Handshake,
    /// [`LinkSettings::send_ms`].
    #[cfg(feature = "link-times")]
    Send,
    /// [`LinkSettings::retry`], its first wait.
    #[cfg(feature = "link-times")]
    Retry,
    /// [`LinkSettings::retry`], its longest wait.
    #[cfg(feature = "link-times")]
    RetryMost,
    /// [`LinkSettings::init_phase_ms`].
    #[cfg(feature = "link-times")]
    InitPhase,
    /// [`LinkSettings::open_phase_ms`].
    #[cfg(feature = "link-times")]
    OpenPhase,
    /// [`LinkSettings::group_keep_alive`].
    #[cfg(feature = "link-times")]
    GroupKeepAlive,
    /// [`LinkSettings::max_links`].
    #[cfg(feature = "link-capacity")]
    MaxLinks,
    /// [`LinkSettings::sn_resolution`].
    Width,
    /// [`LinkSettings::initial_sn`].
    Origin,
    /// [`LinkSettings::carrier`].
    Carrier,
    /// [`LinkSettings::crossing`].
    Crossing,
    /// [`LinkSettings::unbatched`].
    Unbatched,
    /// [`LinkSettings::first_open_ms`].
    #[cfg(feature = "link-times")]
    FirstOpen,
    /// [`LinkSettings::attempt_ms`].
    #[cfg(feature = "link-times")]
    Attempt,
    /// [`LinkSettings::no_progress_us`].
    #[cfg(feature = "link-times")]
    NoProgress,
    /// [`LinkSettings::retry_factor_bits`].
    #[cfg(feature = "link-times")]
    RetryFactor,
    /// [`LinkSettings::write_filter`].
    #[cfg(feature = "link-write-filter")]
    WriteFilter,
}

/// How many members a statement has.
const MEMBERS: usize = LinkMember::ALL.len();

/// How many keys of an endpoint's config a link's statement reads
/// ([`LinkSettings::read_endpoint_config`]).
const ENDPOINT_WORDS: usize = LinkSettings::ENDPOINT_KEYS.count();

/// Those keys as the bits of their set, the form the words' type keeps it in.
const ENDPOINT_BITS: u64 = LinkSettings::ENDPOINT_KEYS.bits();

impl LinkMember {
    /// The member as a program's log names it.
    const fn name(self) -> &'static str {
        match self {
            Self::Batch => "batch size",
            Self::Lease => "lease",
            Self::KeepAlive => "count of keepalives",
            Self::JoinInterval => "interval between Joins",
            Self::Members => "count of members",
            Self::Handshake => "time for a handshake",
            #[cfg(feature = "link-times")]
            Self::Send => "time for a send",
            #[cfg(feature = "link-times")]
            Self::Retry => "first wait between tries",
            #[cfg(feature = "link-times")]
            Self::RetryMost => "longest wait between tries",
            #[cfg(feature = "link-times")]
            Self::InitPhase => "time for the Init of a handshake",
            #[cfg(feature = "link-times")]
            Self::OpenPhase => "time for the Open of a handshake",
            #[cfg(feature = "link-times")]
            Self::GroupKeepAlive => "count of a group's keepalives",
            #[cfg(feature = "link-capacity")]
            Self::MaxLinks => "count of links taken",
            Self::Width => "width of sequence numbers",
            Self::Origin => "first sequence number",
            Self::Carrier => "carrier",
            Self::Crossing => "answer to crossing links",
            Self::Unbatched => "choice to send with no batch",
            #[cfg(feature = "link-times")]
            Self::FirstOpen => "time for the first link",
            #[cfg(feature = "link-times")]
            Self::Attempt => "time for a try",
            #[cfg(feature = "link-times")]
            Self::NoProgress => "time with no progress",
            #[cfg(feature = "link-times")]
            Self::RetryFactor => "factor of the wait between tries",
            #[cfg(feature = "link-write-filter")]
            Self::WriteFilter => "write filter",
        }
    }

    /// Every member, in the order of the table.
    const ALL: &'static [Self] = &[
        Self::Batch,
        Self::Lease,
        Self::KeepAlive,
        Self::JoinInterval,
        Self::Members,
        Self::Handshake,
        #[cfg(feature = "link-times")]
        Self::Send,
        #[cfg(feature = "link-times")]
        Self::Retry,
        #[cfg(feature = "link-times")]
        Self::RetryMost,
        #[cfg(feature = "link-times")]
        Self::InitPhase,
        #[cfg(feature = "link-times")]
        Self::OpenPhase,
        #[cfg(feature = "link-times")]
        Self::GroupKeepAlive,
        #[cfg(feature = "link-capacity")]
        Self::MaxLinks,
        Self::Width,
        Self::Origin,
        Self::Carrier,
        Self::Crossing,
        Self::Unbatched,
        #[cfg(feature = "link-times")]
        Self::FirstOpen,
        #[cfg(feature = "link-times")]
        Self::Attempt,
        #[cfg(feature = "link-times")]
        Self::NoProgress,
        #[cfg(feature = "link-times")]
        Self::RetryFactor,
        #[cfg(feature = "link-write-filter")]
        Self::WriteFilter,
    ];

    /// The members of a link's kind, which no group states.
    const OF_A_LINK: u32 = Self::bits(&[
        Self::KeepAlive,
        Self::Handshake,
        #[cfg(feature = "link-capacity")]
        Self::MaxLinks,
        Self::Crossing,
        Self::Unbatched,
        #[cfg(feature = "link-times")]
        Self::InitPhase,
        #[cfg(feature = "link-times")]
        Self::OpenPhase,
        #[cfg(feature = "link-times")]
        Self::FirstOpen,
        #[cfg(feature = "link-times")]
        Self::Attempt,
    ]);

    /// The members of a group's kind, which no link states.
    const OF_A_GROUP: u32 = Self::bits(&[
        Self::JoinInterval,
        Self::Members,
        #[cfg(feature = "link-times")]
        Self::GroupKeepAlive,
    ]);

    /// The members no node's statement states: a group's, and those read before a link names its
    /// node.
    const OF_NO_NODE: u32 = Self::OF_A_GROUP
        | Self::bits(&[
            Self::Carrier,
            Self::Unbatched,
            #[cfg(feature = "link-capacity")]
            Self::MaxLinks,
            #[cfg(feature = "link-times")]
            Self::FirstOpen,
        ]);

    /// The members a value of 0 states none of ([`LinkSettings::COUNTS`]).
    const COUNTED: u32 = Self::Width.bit() - 1;

    /// The member's bit of [`LinkSettings`]'s stated members.
    const fn bit(self) -> u32 {
        1 << self as u32
    }

    /// The members whose bits `bits` holds, in the order of the table. What goes over a statement
    /// goes over the bits it is about and not over the table, whose fixed length a compiler
    /// unrolls into a copy of the loop for each member.
    fn of_bits(mut bits: u32) -> impl Iterator<Item = Self> {
        core::iter::from_fn(move || {
            let member = Self::ALL.get(bits.trailing_zeros() as usize).copied()?;
            bits &= bits.wrapping_sub(1);
            Some(member)
        })
    }

    /// The bits of `members`.
    const fn bits(mut members: &[Self]) -> u32 {
        let mut bits = 0;
        while let [member, rest @ ..] = members {
            bits |= member.bit();
            members = rest;
        }
        bits
    }
}

// A member's place in the table is its place among the members.
const _: () = {
    let (mut members, mut at) = (LinkMember::ALL, 0u32);
    while let [member, rest @ ..] = members {
        assert!(*member as u32 == at);
        members = rest;
        at = at.wrapping_add(1);
    }
};

/// The numbers the members are written by outside the library, in a table that states a config
/// (`wz-capi-pico`'s `open_table`). A member's number is its own for good: one that goes takes its
/// number with it, and a new one takes the next that no member ever had.
impl LinkMember {
    /// The member's number.
    pub const fn number(self) -> u8 {
        match self {
            Self::Batch => 1,
            Self::Lease => 2,
            Self::KeepAlive => 3,
            Self::JoinInterval => 4,
            Self::Members => 5,
            Self::Handshake => 6,
            #[cfg(feature = "link-times")]
            Self::Send => 7,
            #[cfg(feature = "link-times")]
            Self::Retry => 8,
            #[cfg(feature = "link-times")]
            Self::RetryMost => 9,
            #[cfg(feature = "link-times")]
            Self::InitPhase => 10,
            #[cfg(feature = "link-times")]
            Self::OpenPhase => 11,
            #[cfg(feature = "link-times")]
            Self::GroupKeepAlive => 12,
            #[cfg(feature = "link-capacity")]
            Self::MaxLinks => 13,
            Self::Width => 14,
            Self::Origin => 15,
            Self::Carrier => 16,
            Self::Crossing => 17,
            Self::Unbatched => 18,
            #[cfg(feature = "link-times")]
            Self::FirstOpen => 19,
            #[cfg(feature = "link-times")]
            Self::Attempt => 20,
            #[cfg(feature = "link-times")]
            Self::NoProgress => 21,
            #[cfg(feature = "link-times")]
            Self::RetryFactor => 22,
            #[cfg(feature = "link-write-filter")]
            Self::WriteFilter => 23,
        }
    }

    /// The largest value the member is written as.
    const fn most(self) -> u64 {
        match self {
            Self::Batch => u16::MAX as u64,
            #[cfg(feature = "link-capacity")]
            Self::MaxLinks => u16::MAX as u64,
            Self::KeepAlive => u32::MAX as u64,
            #[cfg(feature = "link-times")]
            Self::GroupKeepAlive => u32::MAX as u64,
            Self::Members => usize::MAX as u64,
            Self::Width => 3,
            Self::Carrier | Self::Crossing => 2,
            #[cfg(feature = "link-write-filter")]
            Self::WriteFilter => 2,
            Self::Unbatched => 1,
            _ => u64::MAX,
        }
    }
}

/// What an endpoint's statement is judged against at the open: the layer outside it, a session's
/// link or one of its groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OuterLayer {
    /// The width the link offers where the statement states none.
    pub sn_resolution: SnResolution,
    /// The batch the outer layer offers, which bounds the statement's.
    pub batch_size: u16,
    /// Whether the endpoint is a group's.
    pub group: bool,
    /// The member cap of the group, which bounds the statement's; `None` for none of its own.
    pub max_members: Option<usize>,
    /// How the session paces its keepalives, which the statement's count of them is judged under.
    pub pace: KeepAlivePace,
    /// How many links the session holds at once, which bounds the count stated for an endpoint it
    /// listens on; `None` for one it takes no link on, which states no count.
    #[cfg(feature = "link-capacity")]
    pub session_links: Option<usize>,
}

/// Why a statement of a link was refused.
///
/// `Display` is the refusal as a log tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSettingsRefused {
    /// A width the build's `sn-resolution` domain leaves out.
    WidthOutsideDomain {
        /// The width stated.
        width: SnResolution,
    },
    /// An origin past the ring of the width it is judged against.
    OriginPastRing {
        /// The origin stated.
        origin: u64,
        /// The largest number of the ring.
        ring: u64,
    },
    /// A crossing the build's `crossing-links` domain leaves out.
    CrossingOutsideDomain {
        /// The crossing stated.
        crossing: CrossingLinks,
    },
    /// The heap had no room to keep the statement.
    NoRoom,
    /// A zid that names no node: no byte, more than 16, or every byte zero.
    NoNode,
    /// A member stated as zero, which names no value: a lease, a keep-alive count, a beacon
    /// interval, a handshake, an exchange of it, a send's wait, a first wait between tries, a
    /// batch and a member cap are each at least 1.
    Zero(LinkMember),
    /// A member of a group's kind stated for a link, one of a link's kind for a group, a carrier
    /// for a node, or a count of the links taken on an endpoint for one that takes none.
    NotOfItsKind(LinkMember),
    /// A batch or a member cap past the outer layer's, whose memory the open sized.
    PastOuter {
        /// The member.
        member: LinkMember,
        /// The value stated.
        stated: u64,
        /// The outer layer's.
        outer: u64,
    },
    /// A write filter's rule stated for a link of a session that routes for other nodes, whose
    /// router sends its writes by its own tables and reads no link's.
    #[cfg(feature = "link-write-filter")]
    RoutedWriteFilter,
    /// A count of keepalives in a lease that leaves the link or the group silent for all of it
    /// under the session's pace ([`crate::lease::pace_keeps_lease`]).
    LeaseSpentSilent {
        /// The count stated.
        per_lease: u32,
    },
}

/// The refusal as a program's log tells it, after what the statement is of.
impl core::fmt::Display for LinkSettingsRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::WidthOutsideDomain { width } => {
                write!(f, "the build carries no sequence numbers of {}", width.id())
            }
            Self::OriginPastRing { origin, ring } => write!(
                f,
                "its first sequence number, {origin}, is past the largest of its width, {ring}"
            ),
            Self::CrossingOutsideDomain { crossing } => {
                write!(f, "the build has no {} for crossing links", crossing.id())
            }
            Self::NoRoom => f.write_str("the heap has no room for it"),
            Self::NoNode => f.write_str("its zid names no node"),
            Self::Zero(member) => write!(f, "its {} is 0", member.name()),
            Self::NotOfItsKind(member) => {
                write!(
                    f,
                    "it states the {}, which is not for it to state",
                    member.name()
                )
            }
            Self::PastOuter {
                member,
                stated,
                outer,
            } => write!(
                f,
                "its {}, {stated}, is past the session's, {outer}",
                member.name()
            ),
            #[cfg(feature = "link-write-filter")]
            Self::RoutedWriteFilter => {
                f.write_str("a session that routes for other nodes reads no link's write filter")
            }
            Self::LeaseSpentSilent { per_lease } => write!(
                f,
                "{per_lease} keepalives in a lease leave the link silent for all of it"
            ),
        }
    }
}

/// The largest sequence number of the ring `width` names, in the wire's word.
pub const fn ring_of(width: SnResolution) -> u64 {
    crate::sn::wire::mask_from_res(width as u8)
}

impl LinkSettings {
    /// How many members are counts, spans and waits, of which a program that states a value of 0
    /// states none: the first of the table ([`LinkMember`]).
    pub const COUNTS: usize = LinkMember::Width as usize;

    /// The statement of `counts`, the value of each of the first members in the order of
    /// [`LinkMember`], 0 for one that is the session's or the group's.
    pub fn of_counts(counts: [u64; Self::COUNTS]) -> Self {
        let mut settings = Self::default();
        for ((member, held), count) in LinkMember::ALL.iter().zip(&mut settings.values).zip(counts)
        {
            if count != 0 {
                settings.stated |= member.bit();
                *held = count;
            }
        }
        settings
    }

    /// The value the table holds for `member`: 0 where it is not stated.
    fn value(&self, member: LinkMember) -> u64 {
        self.values.get(member as usize).copied().unwrap_or(0)
    }

    /// The value of `member`, where it is stated.
    fn get(&self, member: LinkMember) -> Option<u64> {
        (self.stated & member.bit() != 0).then(|| self.value(member))
    }

    /// State `value` for `member`, or nothing for `None`.
    fn put(&mut self, member: LinkMember, value: Option<u64>) {
        match value {
            Some(_) => self.stated |= member.bit(),
            None => self.stated &= !member.bit(),
        }
        if let Some(held) = self.values.get_mut(member as usize) {
            *held = value.unwrap_or(0);
        }
    }

    numbers! {
        /// The batch the link offers, at most the outer layer's; `None` for the session's, or the
        /// group's.
        batch_size, with_batch_size: u16 = Batch;
        /// The lease the link or the group advertises, in milliseconds; `None` for the session's.
        lease_ms, with_lease_ms: u64 = Lease;
        /// The keepalives a link sends in one lease; `None` for the session's. A link's alone.
        keep_alive, with_keep_alive: u32 = KeepAlive;
        /// How often the session beacons on a group, in milliseconds; `None` for the group's. A
        /// group's alone.
        join_interval_ms, with_join_interval_ms: u64 = JoinInterval;
        /// How many members the session holds on a group, at most the group's own cap; `None` for
        /// the group's. A group's alone.
        max_members, with_max_members: usize = Members;
        /// How long the link's handshake may take, in milliseconds: a dialled link's dial and
        /// handshake, a link taken on a listener its handshake; `None` for the session's. A link's
        /// alone.
        handshake_ms, with_handshake_ms: u64 = Handshake;
        /// How long a message that may not be dropped waits for room on the link or the group, in
        /// milliseconds; `None` for the session's `wait_before_close`. On a link it ends no later
        /// than the lease the link advertises, as the session's does at the session's. A reply made
        /// outside its callback by a thread of the program counts it from the last byte the link's
        /// peer acknowledged.
        #[cfg(feature = "link-times")]
        send_ms, with_send_ms: u64 = Send;
        /// How long the link's Init exchange may take within `handshake_ms`, in milliseconds: from
        /// its InitSyn to the InitAck, or on a link taken on a listener to the InitSyn; `None`
        /// leaves it to the whole handshake's bound. A link's alone.
        #[cfg(feature = "link-times")]
        init_phase_ms, with_init_phase_ms: u64 = InitPhase;
        /// How long the link's Open exchange may take within `handshake_ms`, in milliseconds: from
        /// its OpenSyn to the OpenAck, or on a link taken on a listener from its InitAck to the
        /// OpenSyn; `None` leaves it to the whole handshake's bound. A link's alone.
        #[cfg(feature = "link-times")]
        open_phase_ms, with_open_phase_ms: u64 = OpenPhase;
        /// The keepalives a group sends in one lease, whatever its preset; `None` for the group's
        /// preset's. A group's alone.
        #[cfg(feature = "link-times")]
        group_keep_alive, with_group_keep_alive: u32 = GroupKeepAlive;
        /// How many links taken on the endpoint the session holds at once, at most those it holds
        /// in all; `None` for its own bound alone. A link counts from the end of its handshake
        /// until it is gone. An address the session listens on alone, each counting by itself.
        #[cfg(feature = "link-capacity")]
        max_links, with_max_links: u16 = MaxLinks;
        /// The link's first sequence number; `None` for the one the session derives.
        initial_sn, with_initial_sn: u64 = Origin;
        /// How long the session's open waits for its first link where it dials the endpoint, in
        /// milliseconds, the longest of the endpoints it dials: 0 waits for none, the open
        /// returning once its first dial is begun and the session dialling on behind it; `None` for
        /// the session's. A dialled link's alone, read before any link names its node.
        #[cfg(feature = "link-times")]
        first_open_ms, with_first_open_ms: u64 = FirstOpen;
        /// How long each dial of the endpoint after its link was lost may take with its
        /// handshake, in milliseconds; `None` for the session's `RECONNECT_ATTEMPT_TIMEOUT_MS`.
        /// A dialled link's alone.
        #[cfg(feature = "link-times")]
        attempt_ms, with_attempt_ms: u64 = Attempt;
        /// How long, in microseconds, a message that may not be dropped waits on the link or the
        /// group with nothing of it going out; `None` for the session's window, which its
        /// `tx-no-progress-deadline` turns on. A window stated here bounds the link's messages
        /// whatever that policy.
        #[cfg(feature = "link-times")]
        no_progress_us, with_no_progress_us: u64 = NoProgress;
        /// What each wait between the tries of the endpoint is the last one times, as an `f64`'s
        /// bits; `None` for the session's rule.
        #[cfg(feature = "link-times")]
        retry_factor_bits, with_retry_factor_bits: u64 = RetryFactor;
    }

    /// Each member stated, by its number ([`LinkMember::number`]) and as the value it is written as:
    /// a width as its code on the wire, a carrier 1 for the system's sockets and 2 for the program's
    /// transport, a crossing 1 for `tie-by-zid` and 2 for `keep-each`, a write filter 1 for on and 2
    /// for off, and every other member its own number.
    pub fn numbered(&self) -> impl Iterator<Item = (u8, u64)> + '_ {
        LinkMember::of_bits(self.stated).map(|member| {
            let value = match member {
                LinkMember::Carrier => match self.carrier() {
                    LinkCarrier::Program => 2,
                    LinkCarrier::System | LinkCarrier::Config => 1,
                },
                LinkMember::Crossing => match self.crossing() {
                    Some(CrossingLinks::KeepEach) => 2,
                    Some(CrossingLinks::TieByZid) | None => 1,
                },
                #[cfg(feature = "link-write-filter")]
                LinkMember::WriteFilter => match self.write_filter() {
                    Some(LinkWriteFilter::Off) => 2,
                    Some(LinkWriteFilter::On) | None => 1,
                },
                _ => self.value(member),
            };
            (member.number(), value)
        })
    }

    /// The member numbered `number` stated as `value` names it ([`Self::numbered`]): `false`, and
    /// nothing stated, for a number this build has no member of, a member stated already and a value
    /// that names none of the member's.
    pub fn state_numbered(&mut self, number: u8, value: u64) -> bool {
        let Some(member) = LinkMember::ALL
            .iter()
            .copied()
            .find(|member| member.number() == number)
        else {
            return false;
        };
        let names = matches!(
            member,
            LinkMember::Carrier | LinkMember::Crossing | LinkMember::Unbatched
        );
        #[cfg(feature = "link-write-filter")]
        let names = names || member == LinkMember::WriteFilter;
        if self.get(member).is_some() || value > member.most() || (names && value == 0) {
            return false;
        }
        match member {
            LinkMember::Carrier => {
                *self = self.with_carrier(match value {
                    2 => LinkCarrier::Program,
                    _ => LinkCarrier::System,
                });
            }
            LinkMember::Crossing => {
                *self = self.with_crossing(Some(match value {
                    2 => CrossingLinks::KeepEach,
                    _ => CrossingLinks::TieByZid,
                }));
            }
            #[cfg(feature = "link-write-filter")]
            LinkMember::WriteFilter => {
                *self = self.with_write_filter(Some(match value {
                    2 => LinkWriteFilter::Off,
                    _ => LinkWriteFilter::On,
                }));
            }
            _ => self.put(member, Some(value)),
        }
        true
    }

    /// The width of the sequence numbers the link offers; `None` for the session's.
    pub fn sn_resolution(&self) -> Option<SnResolution> {
        self.get(LinkMember::Width)
            .map(|code| SnResolution::from_wire_code(code as u8))
    }

    /// This statement with [`Self::sn_resolution`] as `stated`.
    pub fn with_sn_resolution(mut self, stated: Option<SnResolution>) -> Self {
        self.put(
            LinkMember::Width,
            stated.map(|width| u64::from(width.wire_code())),
        );
        self
    }

    /// The stack the link rides, stated when it is not [`LinkCarrier::Config`].
    pub fn carrier(&self) -> LinkCarrier {
        match self.get(LinkMember::Carrier) {
            None => LinkCarrier::Config,
            Some(code) if code == LinkCarrier::Program as u64 => LinkCarrier::Program,
            Some(_) => LinkCarrier::System,
        }
    }

    /// This statement with [`Self::carrier`] as `carrier`.
    pub fn with_carrier(mut self, carrier: LinkCarrier) -> Self {
        let stated = (carrier != LinkCarrier::Config).then_some(carrier as u64);
        self.put(LinkMember::Carrier, stated);
        self
    }

    /// What is made of a link to the node this link reaches that went the other way, the two
    /// nodes having dialled each other at once; `None` for the session's `crossing-links`. A
    /// link's alone.
    pub fn crossing(&self) -> Option<CrossingLinks> {
        self.get(LinkMember::Crossing).map(|code| {
            if code == CrossingLinks::TieByZid as u64 {
                CrossingLinks::TieByZid
            } else {
                CrossingLinks::KeepEach
            }
        })
    }

    /// This statement with [`Self::crossing`] as `stated`.
    pub fn with_crossing(mut self, stated: Option<CrossingLinks>) -> Self {
        self.put(LinkMember::Crossing, stated.map(|rule| rule as u64));
        self
    }

    /// What a write filter answers of the link: whether a put, a delete or a get of an entity with
    /// one is held back from it while its peer declared no match. `None` for the session's
    /// `write-filter-scope`. An entity's matching status is the same under each. A group is held
    /// back from under none, as no member speaks for the others.
    #[cfg(feature = "link-write-filter")]
    pub fn write_filter(&self) -> Option<LinkWriteFilter> {
        self.get(LinkMember::WriteFilter).map(|code| {
            if code == LinkWriteFilter::On as u64 {
                LinkWriteFilter::On
            } else {
                LinkWriteFilter::Off
            }
        })
    }

    /// This statement with [`Self::write_filter`] as `stated`.
    #[cfg(feature = "link-write-filter")]
    pub fn with_write_filter(mut self, stated: Option<LinkWriteFilter>) -> Self {
        self.put(LinkMember::WriteFilter, stated.map(|rule| rule as u64));
        self
    }

    /// Whether the link writes each message as a frame of its own, at once, opening none of the
    /// windows the session batches in; `false` for the session's batching. A link's alone, read
    /// as its endpoint names it, before the link names its node.
    pub fn unbatched(&self) -> bool {
        self.get(LinkMember::Unbatched).is_some()
    }

    /// This statement with [`Self::unbatched`] as `unbatched`.
    pub fn with_unbatched(mut self, unbatched: bool) -> Self {
        self.put(LinkMember::Unbatched, unbatched.then_some(1));
        self
    }

    /// How long the session waits between its tries of the endpoint; `None` for the session's
    /// own pace. Whether it tries again, and until when, stays the session's.
    #[cfg(feature = "link-times")]
    pub fn retry(&self) -> Option<LinkRetry> {
        let first_ms = self.get(LinkMember::Retry)?;
        Some(LinkRetry {
            first_ms,
            most_ms: self.get(LinkMember::RetryMost).unwrap_or(first_ms),
        })
    }

    /// This statement with [`Self::retry`] as `stated`, both its waits or neither: a longest below
    /// the first is kept as the first, which holds every wait there.
    #[cfg(feature = "link-times")]
    pub fn with_retry(mut self, stated: Option<LinkRetry>) -> Self {
        self.put(LinkMember::Retry, stated.map(|retry| retry.first_ms));
        self.put(
            LinkMember::RetryMost,
            stated.map(|retry| retry.most_ms.max(retry.first_ms)),
        );
        self
    }

    /// What the statement states of the waits between the tries of its endpoint, each apart.
    #[cfg(feature = "link-times")]
    pub fn retry_stated(&self) -> RetryStated {
        RetryStated {
            first_ms: self.get(LinkMember::Retry),
            most_ms: self.get(LinkMember::RetryMost),
            factor_bits: self.get(LinkMember::RetryFactor),
        }
    }

    /// Take the times `words` states of the endpoint's links where this statement states none of
    /// its own: the waits between the dials of the endpoint upstream reads off its config, laid
    /// over the session's as upstream lays them (`commons/zenoh-config/src/connection_retry.rs` @
    /// `pub fn get_retry_config(`), each a value upstream parses or none, as its
    /// `zparse_default!` leaves the session's; and wz's own bound of a dial after a loss, total
    /// wait for room and window with no progress, each refused at the open where it is no number
    /// ([`Self::admit_endpoint_config`]). A statement that states any wait of its own keeps all
    /// of its own.
    #[cfg(feature = "link-times")]
    fn read_endpoint_times(
        &mut self,
        words: &crate::locator_grammar::PickedWords<'_, ENDPOINT_BITS, ENDPOINT_WORDS>,
    ) {
        use crate::locator_grammar::LinkKey;
        let retry_stated = self.retry_stated().states();
        // Only a schedule grows a wait by a factor other than two.
        #[cfg(feature = "retry-schedule")]
        {
            if !retry_stated {
                let factor = words
                    .get(LinkKey::RetryPeriodIncreaseFactor)
                    .and_then(|word| word.parse::<f64>().ok());
                self.put(LinkMember::RetryFactor, factor.map(f64::to_bits));
            }
        }
        // One loop, so the parse of a number is one copy of its code; a wait of a schedule may be
        // zero, a bound may not.
        for (member, key, schedule) in [
            (LinkMember::Retry, LinkKey::RetryPeriodInitMs, true),
            (LinkMember::RetryMost, LinkKey::RetryPeriodMaxMs, true),
            (
                LinkMember::Attempt,
                LinkKey::ReconnectAttemptTimeoutMs,
                false,
            ),
            (LinkMember::Send, LinkKey::WaitBeforeCloseMs, false),
            (LinkMember::NoProgress, LinkKey::TxNoProgressWindowUs, false),
        ] {
            let stated = if schedule {
                retry_stated
            } else {
                self.get(member).is_some()
            };
            if !stated {
                let number = words.get(key).and_then(|word| word.parse::<u64>().ok());
                self.put(member, number.filter(|value| schedule || *value != 0));
            }
        }
    }

    /// The width the link offers in a session of width `session`.
    pub fn width(&self, session: SnResolution) -> SnResolution {
        self.sn_resolution().unwrap_or(session)
    }

    /// The statement, judged on its own (`Self::judge`).
    pub fn judged(self) -> Result<Self, LinkSettingsRefused> {
        self.judge().map(|()| self)
    }

    /// Whether the statement may be kept, on its own: no member stated as zero, no longest wait
    /// between tries with no first, a width and a crossing the build's domains hold, and an origin
    /// on the ring of the width it states. What it is judged by against the layer outside it is
    /// judged at the open ([`Self::admit_under`]).
    fn judge(&self) -> Result<(), LinkSettingsRefused> {
        if let Some(member) = LinkMember::of_bits(self.stated & LinkMember::COUNTED)
            .find(|member| self.value(*member) == 0)
        {
            return Err(LinkSettingsRefused::Zero(member));
        }
        #[cfg(feature = "link-times")]
        if self.stated & (LinkMember::Retry.bit() | LinkMember::RetryMost.bit())
            == LinkMember::RetryMost.bit()
        {
            return Err(LinkSettingsRefused::Zero(LinkMember::Retry));
        }
        if let Some(crossing) = self
            .crossing()
            .filter(|crossing| !CrossingLinks::DOMAIN.contains(*crossing))
        {
            return Err(LinkSettingsRefused::CrossingOutsideDomain { crossing });
        }
        if let Some(width) = self.sn_resolution() {
            if crate::sn::sn_resolution_admitted(width).is_err() {
                return Err(LinkSettingsRefused::WidthOutsideDomain { width });
            }
            self.judge_origin(width)?;
        }
        Ok(())
    }

    /// Whether the origin stated lies on the ring of `width`.
    fn judge_origin(&self, width: SnResolution) -> Result<(), LinkSettingsRefused> {
        let ring = ring_of(width);
        match self.initial_sn() {
            Some(origin) if origin > ring => {
                Err(LinkSettingsRefused::OriginPastRing { origin, ring })
            }
            _ => Ok(()),
        }
    }

    /// Whether the statement states none of the members `foreign`, the bits of those of another
    /// kind.
    fn states_none_of(&self, foreign: u32) -> Result<(), LinkSettingsRefused> {
        match LinkMember::of_bits(self.stated & foreign).next() {
            Some(member) => Err(LinkSettingsRefused::NotOfItsKind(member)),
            None => Ok(()),
        }
    }

    /// Whether the statement may open the link or the group `outer` describes: each member of
    /// its endpoint's kind, its origin on the ring of the width the link offers, its batch and
    /// member cap within the outer layer's, and its keepalives enough for its lease under the
    /// session's pace.
    pub fn admit_under(&self, outer: OuterLayer) -> Result<(), LinkSettingsRefused> {
        self.states_none_of(if outer.group {
            LinkMember::OF_A_LINK
        } else {
            LinkMember::OF_A_GROUP
        })?;
        self.judge_origin(self.width(outer.sn_resolution))?;
        #[cfg(feature = "link-capacity")]
        if outer.session_links.is_none() && self.max_links().is_some() {
            return Err(LinkSettingsRefused::NotOfItsKind(LinkMember::MaxLinks));
        }
        for (member, most) in [
            (LinkMember::Batch, Some(u64::from(outer.batch_size))),
            (
                LinkMember::Members,
                outer.max_members.map(|members| members as u64),
            ),
            #[cfg(feature = "link-capacity")]
            (
                LinkMember::MaxLinks,
                outer.session_links.map(|links| links as u64),
            ),
        ] {
            if let Some((stated, outer)) = self
                .get(member)
                .zip(most)
                .filter(|(stated, most)| stated > most)
            {
                return Err(LinkSettingsRefused::PastOuter {
                    member,
                    stated,
                    outer,
                });
            }
        }
        // One of the two at most: the other kind's was refused above.
        let per_lease = self.keep_alive();
        #[cfg(feature = "link-times")]
        let per_lease = per_lease.or(self.group_keep_alive());
        match per_lease {
            Some(per_lease) if !crate::lease::pace_keeps_lease(per_lease, outer.pace) => {
                Err(LinkSettingsRefused::LeaseSpentSilent { per_lease })
            }
            _ => Ok(()),
        }
    }

    /// The batch the link offers under an outer layer that offers `outer`.
    pub fn batch(&self, outer: u16) -> u16 {
        self.batch_size().unwrap_or(outer)
    }

    /// Take what the config of `endpoint`, the text a link is made by, states of the members this
    /// statement leaves to the session: its batch
    /// (`crate::locator_grammar::BATCH_SIZE`) and whether it batches at all
    /// (`crate::locator_grammar::BATCHING`). Read here, with the rest of what the link reads of
    /// its endpoint; a member the statement made for the endpoint through the door states keeps
    /// the statement's value, and a value the open refused states nothing.
    ///
    /// Read into the statement where it lies: a link's making holds one of it, not one before and
    /// one after its endpoint's.
    pub fn read_endpoint_config(&mut self, endpoint: &str) {
        use crate::locator_grammar::{endpoint_config, PairRule, PickedWords};
        let config = endpoint_config(endpoint);
        if config.is_empty() {
            return;
        }
        // The words of the keys read alone: the frame of a link's open holds no room for the
        // reading of every key of the build.
        let mut words = PickedWords::<ENDPOINT_BITS, ENDPOINT_WORDS>::new();
        let (written, _) = words.read_in(config, PairRule::OF_THE_BUILD);
        if let (None, Some(batch)) = (self.batch_size(), written.batch) {
            self.put(LinkMember::Batch, Some(u64::from(batch)));
        }
        if written.unbatched {
            self.put(LinkMember::Unbatched, Some(1));
        }
        #[cfg(feature = "link-times")]
        self.read_endpoint_times(&words);
    }

    /// The keys of an endpoint's config a link's statement reads ([`Self::read_endpoint_config`]):
    /// its batch, and where the build states the times of a link (`link-times`) its waits.
    #[cfg(feature = "link-times")]
    const ENDPOINT_KEYS: crate::locator_grammar::LinkKeys = crate::locator_grammar::BATCH_KEYS
        .and(crate::locator_grammar::RETRY_KEYS)
        .and(crate::locator_grammar::LINK_TIME_KEYS);
    #[cfg(not(feature = "link-times"))]
    const ENDPOINT_KEYS: crate::locator_grammar::LinkKeys = crate::locator_grammar::BATCH_KEYS;

    /// The first value the config of `endpoint` states that a link of a session whose links are
    /// lent `session` bytes may not read, with its key: a batch outside 1 to `session`, or a
    /// word none of its key's, or where the build states the times of a link (`link-times`) a
    /// time of wz's own that is no number above 0. The open judges each endpoint by it before anything is
    /// bound or dialled, so a link never offers a batch past the buffers it was lent, a value is
    /// never cut to fit, and none is read as the session's.
    #[inline(always)]
    pub fn admit_endpoint_config(
        endpoint: &str,
        session: u16,
    ) -> Result<(), crate::locator_grammar::BadStreamBuffer<'_>> {
        let config = crate::locator_grammar::endpoint_config(endpoint);
        if config.is_empty() {
            return Ok(());
        }
        Self::admit_stated_config(config, session)
    }

    /// [`Self::admit_endpoint_config`] of `config`, the span an endpoint states.
    // Out of line: most endpoints state none, and the reading's room would stand in the frame that
    // judges each of them.
    #[inline(never)]
    fn admit_stated_config(
        config: &str,
        session: u16,
    ) -> Result<(), crate::locator_grammar::BadStreamBuffer<'_>> {
        use crate::locator_grammar::{
            read_link_config, BadStreamBuffer, LinkKey, PairRule, BATCH_SIZE_KEY,
        };
        let read = read_link_config(config, Self::ENDPOINT_KEYS, PairRule::OF_THE_BUILD);
        if let Some(bad) = read.bad {
            return Err(bad);
        }
        #[cfg(feature = "link-times")]
        for key in [
            LinkKey::ReconnectAttemptTimeoutMs,
            LinkKey::WaitBeforeCloseMs,
            LinkKey::TxNoProgressWindowUs,
        ] {
            if let Some(value) = read.words.get(key) {
                if !matches!(value.parse::<u64>(), Ok(1..)) {
                    return Err(BadStreamBuffer {
                        key: key.name(),
                        value,
                    });
                }
            }
        }
        match (read.row.batch, read.words.get(LinkKey::BatchSize)) {
            (Some(batch), Some(value)) if batch > session => Err(BadStreamBuffer {
                key: BATCH_SIZE_KEY,
                value,
            }),
            _ => Ok(()),
        }
    }

    /// The lease the link or the group advertises under an outer layer that advertises `outer`.
    pub fn lease(&self, outer: u64) -> u64 {
        self.lease_ms().unwrap_or(outer)
    }

    /// How long the link's handshake may take under an outer layer that gives it `outer`
    /// milliseconds.
    pub fn handshake(&self, outer: u64) -> u64 {
        self.handshake_ms().unwrap_or(outer)
    }

    /// What the life of the link reads of the statement.
    pub fn life_times(&self) -> LifeTimes {
        LifeTimes {
            handshake_ms: self.handshake_ms(),
            #[cfg(feature = "link-times")]
            retry: self.retry_stated(),
            #[cfg(feature = "link-times")]
            attempt_ms: self.attempt_ms(),
        }
    }

    /// How long, in microseconds, a message that may not be dropped waits for room on a link that
    /// advertises the lease `lease_ms`, and one that may be dropped at most, where the statement
    /// states a wait of the link's own: never
    /// past that lease, by the end of which a link whose peer reads nothing is ended anyway.
    #[cfg(feature = "link-times")]
    pub fn send_wait_us(&self, lease_ms: u64) -> Option<u64> {
        self.send_ms()
            .map(|send_ms| send_ms.min(lease_ms).saturating_mul(1_000))
    }

    /// This statement read inside `outer`, the layer around it: each member this one states, and
    /// `outer`'s where this one leaves it to the layer around.
    pub fn within(mut self, outer: Self) -> Self {
        self.read_within(&outer);
        self
    }

    /// Take each member this statement leaves to the layer around it from `outer`, that layer.
    fn read_within(&mut self, outer: &Self) {
        for member in LinkMember::of_bits(outer.stated & !self.stated) {
            self.put(member, outer.get(member));
        }
    }

    /// This statement read inside `outer` ([`Self::within`]), its width and its batch the narrower
    /// of the two where both state one: a node's statement is judged against the session's layer
    /// alone, a node being reached through any endpoint, so read inside an endpoint's it offers no
    /// more than the endpoint's layer sized.
    fn narrowed_within(mut self, outer: &Self) -> Self {
        for member in [LinkMember::Width, LinkMember::Batch] {
            let most = outer.get(member);
            if most
                .zip(self.get(member))
                .is_some_and(|(most, own)| most < own)
            {
                self.put(member, most);
            }
        }
        self.read_within(outer);
        self
    }
}

/// The statement made for the node whose zid on the wire is `node` among `nodes`.
fn stated_for_node(
    nodes: &[([u8; CREDENTIAL_ZID_BYTES], LinkSettings)],
    node: &[u8],
) -> Option<LinkSettings> {
    let node = zid_from_wire(node)?;
    nodes
        .iter()
        .find(|(stated, _)| *stated == node)
        .map(|(_, settings)| *settings)
}

/// The statements made for nodes, as a link taken on a listener holds them while its handshake
/// runs (`SessionLinkActions::answer_nodes_with`): once its InitSyn names a node one is made for,
/// the link answers that node by it, over what its listener's statement opened it with. A
/// handshake that names its node again from the cookie its OpenSyn echoes reads it again, so the
/// link holds the copy until it is established.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeAnswers {
    nodes: Vec<([u8; CREDENTIAL_ZID_BYTES], LinkSettings)>,
}

impl NodeAnswers {
    /// The statement made for the node whose zid on the wire is `node`, alone.
    pub fn of(&self, node: &[u8]) -> Option<LinkSettings> {
        stated_for_node(&self.nodes, node)
    }

    /// Whether a statement is made for any node.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// The longest name of a path, in bytes: a task of the path is named by it and a suffix
/// (`<path>/lease`), which a C program reads into a buffer of its own.
pub const PATH_NAME_MAX: usize = 32;

/// The tasks a path runs apart from the session's read (`docs/design/link-paths.md`). None is the
/// default ([`Self::NONE`]): a path that runs none is a name and a layer of statements, its links
/// read by the session's read as every other link is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathTasks {
    /// The path's links are read by a task of the path's own, named as the path is, and no other
    /// reader of the session reads them.
    pub receive: bool,
    /// The keep-alives of the path's links are sent by a task of the path's own (`<path>/lease`),
    /// apart from the reads, so a callback that blocks the path's read does not cost the path its
    /// links; their peers' leases stay the read's to judge.
    pub lease_apart: bool,
    /// What the path's links deliver is handed to a task of the path's own (`<path>/dispatch`)
    /// that runs the callbacks, at most this many bytes waiting for it; past them the path's
    /// links are not read until it caught up. A path that asks it asks `receive` too, whose read
    /// is the one held back. `None` runs the callbacks where the links are read.
    pub dispatch_bytes: Option<NonZeroUsize>,
    /// The most samples that wait in the dispatch task's lane at once, at most the build's event
    /// slots (`caps::DELIVERY_LANE_EVENTS`); `None` is the session's `DELIVERY_LANE_EVENTS`.
    pub dispatch_events: Option<NonZeroUsize>,
    /// The most callbacks the samples waiting in the lane owe at once, one a sample; `None` is
    /// the session's `DELIVERY_LANE_CALLBACKS`.
    pub dispatch_callbacks: Option<NonZeroUsize>,
    /// What the lane does with a sample it has no room for: `Block` holds it, the path's read
    /// waiting until it went in, and loses nothing; `Reject` refuses it and `KeepLatest` takes
    /// the newest samples queued behind the head out for it, each lost sample counted, and the
    /// read never waits.
    pub dispatch_overload: SubscriberOverload,
}

impl Default for PathTasks {
    fn default() -> Self {
        Self::NONE
    }
}

impl PathTasks {
    /// No task: the path's links read by the session's read, their callbacks run where they are
    /// read.
    pub const NONE: Self = Self {
        receive: false,
        lease_apart: false,
        dispatch_bytes: None,
        dispatch_events: None,
        dispatch_callbacks: None,
        dispatch_overload: SubscriberOverload::Block,
    };

    /// Whether the path states a bound or an answer of a dispatch task's lane.
    const fn states_dispatch_lane(&self) -> bool {
        self.dispatch_events.is_some()
            || self.dispatch_callbacks.is_some()
            || !matches!(
                crate::policy_binding::in_build(self.dispatch_overload),
                SubscriberOverload::Block
            )
    }

    /// Whether the path runs any task apart from the session's read.
    pub const fn any(&self) -> bool {
        self.receive || self.lease_apart || self.dispatch_bytes.is_some()
    }
}

/// A named bundle of a session's endpoints (`docs/design/link-paths.md`): its links read the
/// path's statement as the layer between the session's and their endpoint's, a set of links may
/// name the path, and the path may run tasks of its own for them ([`PathTasks`]). `E` names an
/// endpoint, as in the statements that hold the path ([`StatementsOf`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathOf<E> {
    name: String,
    members: Vec<E>,
    settings: LinkSettings,
    tasks: PathTasks,
}

/// A path as a config states it, of endpoints named by their texts.
pub type LinkPath = PathOf<String>;

/// A path of an open's statements, of endpoints named by where the config lists them, in the order
/// it lists them; what the path states is read into each endpoint's own already.
pub type RowPath = PathOf<EndpointAt>;

impl<E> PathOf<E> {
    /// The path's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The endpoints the path bundles, in the order they were named.
    pub fn members(&self) -> &[E] {
        &self.members
    }

    /// The statement the path's links read between the session's and their endpoint's.
    pub fn settings(&self) -> LinkSettings {
        self.settings
    }

    /// The tasks the path runs.
    pub fn tasks(&self) -> PathTasks {
        self.tasks
    }
}

impl LinkPath {
    /// Whether the path bundles `locator`.
    pub fn holds(&self, locator: &str) -> bool {
        self.members.iter().any(|member| member == locator)
    }
}

/// Why a path was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathRefused {
    /// A name that is empty, longer than [`PATH_NAME_MAX`], holds a `/` or a NUL, or is `read`,
    /// the name of the session's own read: a task of the path is named by it.
    Name,
    /// A path with no endpoint.
    NoMembers,
    /// An endpoint that is empty, or named twice by the path.
    Member,
    /// An endpoint another path bundles.
    MemberOfAnother,
    /// The path's statement, refused on its own.
    Settings(LinkSettingsRefused),
    /// A dispatch task (`dispatch_bytes`) on a path whose links no task of its own reads
    /// (`receive`): its bound holds back the read of the path's links, which only the path's own
    /// read may wait on, the session's reading every other link too.
    UnreadDispatch,
    /// A bound or an answer of a dispatch task's lane (`dispatch_events`, `dispatch_callbacks`,
    /// `dispatch_overload`) on a path that asks no dispatch task: a lane no task has.
    DispatchLaneUnasked,
    /// A lane of more events than the build sizes a lane's event slots for
    /// (`caps::DELIVERY_LANE_EVENTS`).
    DispatchEventsPastSlots,
    /// A lane's answer (`dispatch_overload`) the build's `subscriber-overload` domain leaves out,
    /// as a subscriber's own is held to it: a build of one answer keeps no code of another.
    OverloadOutsideDomain {
        /// The answer stated.
        overload: SubscriberOverload,
    },
    /// The heap had no room to keep the path.
    NoRoom,
}

/// What a refusal of the statements at the open names: the endpoint, or the node, whose statement
/// it judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatedFor {
    /// An endpoint's statement, read inside its path's.
    Endpoint(EndpointAt),
    /// A node's statement, in the sixteen-byte form of its zid.
    Node([u8; CREDENTIAL_ZID_BYTES]),
}

/// `text`, copied onto the heap, or `None` when the heap has no room for it.
fn owned(text: &str) -> Option<String> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len()).ok()?;
    copy.push_str(text);
    Some(copy)
}

/// The statements of a session's links: each endpoint's, named by `E`, each node's, named by its
/// zid, and the paths that bundle endpoints under one name. A link accepted on a listener takes its
/// listener's statement until its handshake names its node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementsOf<E> {
    links: Vec<(E, LinkSettings)>,
    nodes: Vec<([u8; CREDENTIAL_ZID_BYTES], LinkSettings)>,
    paths: Vec<PathOf<E>>,
}

/// The statements a config makes, each endpoint named as the configuration writes it: the locator a
/// link is dialled to, listened for or joined on.
pub type LinkStatements = StatementsOf<String>;

/// The statements as a session's open holds them ([`LinkStatements::bind`]): each endpoint's by
/// where the config lists it, read inside its path's. A link made on an endpoint named apart from
/// the config reads its node's alone.
pub type RowStatements = StatementsOf<EndpointAt>;

impl<E> Default for StatementsOf<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E> StatementsOf<E> {
    /// No link stated apart.
    pub const fn new() -> Self {
        Self {
            links: Vec::new(),
            nodes: Vec::new(),
            paths: Vec::new(),
        }
    }

    /// Each path, in the order they were first stated.
    pub fn paths(&self) -> impl Iterator<Item = &PathOf<E>> {
        self.paths.iter()
    }

    /// Whether no link, node or path is stated apart.
    pub fn is_empty(&self) -> bool {
        self.links.is_empty() && self.nodes.is_empty() && self.paths.is_empty()
    }
}

impl LinkStatements {
    /// These statements again, or `None` where the heap has no room for them.
    pub fn try_copy(&self) -> Option<Self> {
        let mut copy = Self::new();
        copy.links.try_reserve_exact(self.links.len()).ok()?;
        for (locator, settings) in &self.links {
            copy.links.push((owned(locator)?, *settings));
        }
        copy.nodes.try_reserve_exact(self.nodes.len()).ok()?;
        copy.nodes.extend_from_slice(&self.nodes);
        copy.paths.try_reserve_exact(self.paths.len()).ok()?;
        for path in &self.paths {
            let mut members = Vec::new();
            members.try_reserve_exact(path.members.len()).ok()?;
            for member in &path.members {
                members.push(owned(member)?);
            }
            copy.paths.push(PathOf {
                name: owned(&path.name)?,
                members,
                settings: path.settings,
                tasks: path.tasks,
            });
        }
        Some(copy)
    }

    /// State `settings` for the link to `locator`, in place of whatever was stated for it before,
    /// once every member is judged ([`LinkSettings::judged`]). A refused statement leaves the
    /// statements as they were, the earlier one for `locator` included; so does a heap with no
    /// room for a new endpoint ([`LinkSettingsRefused::NoRoom`]).
    pub fn state(
        &mut self,
        locator: &str,
        settings: LinkSettings,
    ) -> Result<(), LinkSettingsRefused> {
        settings.judge()?;
        if let Some((_, held)) = self.links.iter_mut().find(|(stated, _)| stated == locator) {
            *held = settings;
            return Ok(());
        }
        // Taken fallibly: a door of a C library answers a full heap rather than ending the
        // program.
        let named = owned(locator).ok_or(LinkSettingsRefused::NoRoom)?;
        self.links
            .try_reserve(1)
            .map_err(|_| LinkSettingsRefused::NoRoom)?;
        self.links.push((named, settings));
        Ok(())
    }

    /// State `settings` for every link to the node whose zid is `zid` (its bytes on the wire), in
    /// place of whatever was stated for it before, judged as a node's
    /// ([`LinkSettingsRefused::NotOfItsKind`] for a carrier, a beacon interval or a member cap). A
    /// refused statement leaves the statements as they were.
    pub fn state_node(
        &mut self,
        zid: &[u8],
        settings: LinkSettings,
    ) -> Result<(), LinkSettingsRefused> {
        let node = zid_from_wire(zid).ok_or(LinkSettingsRefused::NoNode)?;
        settings.judge()?;
        settings.states_none_of(LinkMember::OF_NO_NODE)?;
        if let Some((_, held)) = self.nodes.iter_mut().find(|(stated, _)| *stated == node) {
            *held = settings;
            return Ok(());
        }
        self.nodes
            .try_reserve(1)
            .map_err(|_| LinkSettingsRefused::NoRoom)?;
        self.nodes.push((node, settings));
        Ok(())
    }

    /// Bundle `members` under the path `name` with the statement `settings` and the tasks `tasks`,
    /// in place of the path stated under `name` before. Every member is an endpoint no other path
    /// bundles. A refused path leaves the statements as they were, the earlier path of the name
    /// included.
    pub fn state_path(
        &mut self,
        name: &str,
        members: &[&str],
        settings: LinkSettings,
        tasks: PathTasks,
    ) -> Result<(), PathRefused> {
        if name.is_empty()
            || name.len() > PATH_NAME_MAX
            || name.contains(['/', '\0'])
            || name == "read"
        {
            return Err(PathRefused::Name);
        }
        if members.is_empty() {
            return Err(PathRefused::NoMembers);
        }
        if tasks.dispatch_bytes.is_some() && !tasks.receive {
            return Err(PathRefused::UnreadDispatch);
        }
        if !SubscriberOverload::DOMAIN.contains(tasks.dispatch_overload) {
            return Err(PathRefused::OverloadOutsideDomain {
                overload: tasks.dispatch_overload,
            });
        }
        if tasks.dispatch_bytes.is_none() && tasks.states_dispatch_lane() {
            return Err(PathRefused::DispatchLaneUnasked);
        }
        if tasks
            .dispatch_events
            .is_some_and(|events| events.get() > crate::caps::DELIVERY_LANE_EVENTS)
        {
            return Err(PathRefused::DispatchEventsPastSlots);
        }
        for (at, member) in members.iter().enumerate() {
            if member.is_empty() || members.iter().take(at).any(|other| other == member) {
                return Err(PathRefused::Member);
            }
            if self
                .paths
                .iter()
                .any(|path| path.name != name && path.holds(member))
            {
                return Err(PathRefused::MemberOfAnother);
            }
        }
        settings.judge().map_err(PathRefused::Settings)?;
        let mut held = Vec::new();
        held.try_reserve_exact(members.len())
            .map_err(|_| PathRefused::NoRoom)?;
        for member in members {
            held.push(owned(member).ok_or(PathRefused::NoRoom)?);
        }
        if let Some(path) = self.paths.iter_mut().find(|path| path.name == name) {
            path.members = held;
            path.settings = settings;
            path.tasks = tasks;
            return Ok(());
        }
        let path = LinkPath {
            name: owned(name).ok_or(PathRefused::NoRoom)?,
            members: held,
            settings,
            tasks,
        };
        self.paths.try_reserve(1).map_err(|_| PathRefused::NoRoom)?;
        self.paths.push(path);
        Ok(())
    }

    /// The statements as an open holds them: each endpoint of `rows`, where the config lists it and
    /// its text as the config writes it, read once here, its own statement inside the one of the path
    /// that bundles it, and kept by where it is listed. A link reads what is stated for its endpoint
    /// by that alone, whatever part of the text the session keeps. A dial
    /// beside a group the session joins is no row, so no link reads its statement; two rows of one
    /// text read the same one. Taken fallibly as [`Self::state`] takes one.
    // Out of line: the open that asks it is the frame every later step of the open stands on.
    #[inline(never)]
    pub fn bind<'e>(
        &self,
        rows: impl Iterator<Item = (EndpointAt, &'e str)>,
    ) -> Result<RowStatements, LinkSettingsRefused> {
        const NO_ROOM: LinkSettingsRefused = LinkSettingsRefused::NoRoom;
        let mut bound = RowStatements::new();
        if self.is_empty() {
            return Ok(bound);
        }
        bound
            .nodes
            .try_reserve_exact(self.nodes.len())
            .map_err(|_| NO_ROOM)?;
        bound.nodes.extend_from_slice(&self.nodes);
        bound
            .paths
            .try_reserve_exact(self.paths.len())
            .map_err(|_| NO_ROOM)?;
        for path in &self.paths {
            bound.paths.push(RowPath {
                name: owned(&path.name).ok_or(NO_ROOM)?,
                members: Vec::new(),
                settings: path.settings,
                tasks: path.tasks,
            });
        }
        for (at, text) in rows {
            let own = self.links.iter().find(|(stated, _)| stated == text);
            let path = self.paths.iter().position(|path| path.holds(text));
            if own.is_none() && path.is_none() {
                continue;
            }
            let mut read = own.map(|(_, settings)| *settings).unwrap_or_default();
            if let Some(path) = path.and_then(|path| self.paths.get(path)) {
                read.read_within(&path.settings);
            }
            bound.links.try_reserve(1).map_err(|_| NO_ROOM)?;
            bound.links.push((at, read));
            if let Some(path) = path.and_then(|path| bound.paths.get_mut(path)) {
                path.members.try_reserve(1).map_err(|_| NO_ROOM)?;
                path.members.push(at);
            }
        }
        Ok(bound)
    }

    /// The stack the link to `locator`, as the config writes it, rides: its endpoint's, or the path's
    /// where the endpoint leaves it to the path. Asked of the config itself, before an open has a row
    /// for any endpoint of it; a session's links read it of their rows ([`RowStatements::carrier_of`]).
    #[inline(always)]
    pub fn carrier_of(&self, locator: &str) -> LinkCarrier {
        if self.is_empty() {
            return LinkCarrier::Config;
        }
        self.carrier_among(locator)
    }

    /// Whether an endpoint's statement or a path's puts its links on `carrier`.
    pub fn states_carrier(&self, carrier: LinkCarrier) -> bool {
        self.links
            .iter()
            .any(|(_, settings)| settings.carrier() == carrier)
            || self
                .paths
                .iter()
                .any(|path| path.settings.carrier() == carrier)
    }

    /// [`Self::carrier_of`] of a session that makes a statement.
    // Out of line: a session that makes none, which most are, runs none of the search.
    #[inline(never)]
    fn carrier_among(&self, locator: &str) -> LinkCarrier {
        let endpoint = self.links.iter().find(|(stated, _)| stated == locator);
        match endpoint.map(|(_, settings)| settings.carrier()) {
            None | Some(LinkCarrier::Config) => self
                .path_of(locator)
                .map_or(LinkCarrier::Config, |path| path.settings.carrier()),
            Some(own) => own,
        }
    }

    /// The statement made for the node whose zid on the wire is `node`, alone.
    pub fn node(&self, node: &[u8]) -> Option<LinkSettings> {
        stated_for_node(&self.nodes, node)
    }

    /// Each endpoint stated, by its locator with its statement, in the order they were first stated.
    pub fn links(&self) -> impl Iterator<Item = (&str, &LinkSettings)> {
        self.links
            .iter()
            .map(|(locator, settings)| (locator.as_str(), settings))
    }

    /// Each node stated, by its zid with its statement, in the order they were first stated.
    pub fn nodes(&self) -> impl Iterator<Item = (&[u8; CREDENTIAL_ZID_BYTES], &LinkSettings)> {
        self.nodes.iter().map(|(zid, settings)| (zid, settings))
    }

    /// The path that bundles `locator`, when one does.
    fn path_of(&self, locator: &str) -> Option<&LinkPath> {
        self.paths.iter().find(|path| path.holds(locator))
    }

    /// The path named `name`, when one is.
    pub fn path(&self, name: &str) -> Option<&LinkPath> {
        self.paths.iter().find(|path| path.name == name)
    }

    /// Each endpoint stated, with its statement, in the order they were first stated.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &LinkSettings)> {
        self.links
            .iter()
            .map(|(locator, settings)| (locator.as_str(), settings))
    }

    /// Every endpoint a statement or a path names, each once.
    fn endpoints(&self) -> impl Iterator<Item = &str> {
        let stated = self.links.iter().map(|(locator, _)| locator.as_str());
        let bundled = self
            .paths
            .iter()
            .flat_map(LinkPath::members)
            .map(String::as_str)
            .filter(|member| {
                !self
                    .links
                    .iter()
                    .any(|(locator, _)| locator.as_str() == *member)
            });
        stated.chain(bundled)
    }

    /// The first endpoint stated or bundled that `names` does not hold: a statement no link of the
    /// session would read.
    pub fn first_unnamed(&self, names: impl Fn(&str) -> bool) -> Option<&str> {
        self.endpoints().find(|locator| !names(locator))
    }
}

impl RowStatements {
    /// The statement read for the endpoint `at`, where one is made.
    fn stated(&self, at: EndpointAt) -> Option<&LinkSettings> {
        self.links
            .iter()
            .find(|(stated, _)| *stated == at)
            .map(|(_, settings)| settings)
    }

    /// The statement the link to the endpoint `at` opens with, and one that states nothing where
    /// none is made.
    pub fn of(&self, at: Option<EndpointAt>) -> LinkSettings {
        self.of_node(at, &[])
    }

    /// The stack the link to the endpoint `at` rides, as [`Self::of`] says it.
    pub fn carrier_of(&self, at: EndpointAt) -> LinkCarrier {
        self.stated(at)
            .map_or(LinkCarrier::Config, LinkSettings::carrier)
    }

    /// The statement a link to the endpoint `at` reads once it names its node `node` (its zid on
    /// the wire, or no byte before it names one): the node's, read inside the endpoint's
    /// ([`Self::of`]), its width and its batch no wider than the endpoint's; one that states
    /// nothing where no layer does.
    // Out of line: every reader of a link's statement reads its layers through this one body.
    #[inline(never)]
    pub fn of_node(&self, at: Option<EndpointAt>, node: &[u8]) -> LinkSettings {
        let read = at
            .and_then(|at| self.stated(at))
            .copied()
            .unwrap_or_default();
        match stated_for_node(&self.nodes, node) {
            Some(own) => own.narrowed_within(&read),
            None => read,
        }
    }

    /// The rule each endpoint and each node states for the write filters on its links
    /// ([`LinkSettings::write_filter`]): none in a session whose links all follow its
    /// `write-filter-scope`.
    #[cfg(feature = "link-write-filter")]
    pub fn write_filters(&self) -> impl Iterator<Item = LinkWriteFilter> + '_ {
        let links = self.links.iter().map(|(_, settings)| settings);
        let nodes = self.nodes.iter().map(|(_, settings)| settings);
        links.chain(nodes).filter_map(LinkSettings::write_filter)
    }

    /// The statements made for nodes, copied for a link taken on a listener ([`NodeAnswers`]):
    /// empty when none is made, and [`LinkSettingsRefused::NoRoom`] when the heap has no room for
    /// the copy.
    pub fn node_answers(&self) -> Result<NodeAnswers, LinkSettingsRefused> {
        let mut nodes = Vec::new();
        nodes
            .try_reserve_exact(self.nodes.len())
            .map_err(|_| LinkSettingsRefused::NoRoom)?;
        nodes.extend_from_slice(&self.nodes);
        Ok(NodeAnswers { nodes })
    }

    /// Whether a statement is made for any node: what a link taken on a listener reads its node's
    /// statement for once its handshake names it.
    pub fn states_nodes(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// Whether a session may open its links under these statements: each endpoint's judged against
    /// the layer `outer_of` gives the endpoint, and each node's against the layer `outer_of` gives
    /// `None`, the session's links' own ([`LinkSettings::admit_under`]). The refusal names the
    /// endpoint or the node whose statement it judged.
    pub fn admit_under(
        &self,
        outer_of: impl Fn(Option<EndpointAt>) -> OuterLayer,
    ) -> Result<(), (StatedFor, LinkSettingsRefused)> {
        self.links.iter().try_for_each(|(at, settings)| {
            settings
                .admit_under(outer_of(Some(*at)))
                .map_err(|refused| (StatedFor::Endpoint(*at), refused))
        })?;
        let session = outer_of(None);
        self.nodes.iter().try_for_each(|(node, settings)| {
            settings
                .admit_under(session)
                .map_err(|refused| (StatedFor::Node(*node), refused))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIAL: &str = "tcp/192.0.2.7:7447";
    const LISTEN: &str = "udp/0.0.0.0:7448";

    /// Where the config of [`bound`] lists each of the tests' endpoints.
    const AT_DIAL: EndpointAt = EndpointAt::Dial(0);
    const AT_LISTEN: EndpointAt = EndpointAt::Listen(0);
    const AT_OTHER: EndpointAt = EndpointAt::Dial(1);

    /// `statements` as the open of a config that dials [`DIAL`] and then [`OTHER`] and listens on
    /// [`LISTEN`] holds them.
    fn bound(statements: &LinkStatements) -> RowStatements {
        statements
            .bind([(AT_DIAL, DIAL), (AT_OTHER, OTHER), (AT_LISTEN, LISTEN)].into_iter())
            .expect("the heap has room")
    }

    const BATCH: u16 = 2048;

    /// A refused statement reads as what is wrong with which member, with the two numbers where the
    /// outer layer's is the bound. Turned red by a member left out or two of one name.
    #[test]
    fn a_refused_statement_reads_as_its_member_and_its_numbers() {
        use std::string::ToString;
        let past = LinkSettingsRefused::PastOuter {
            member: LinkMember::Batch,
            stated: 9000,
            outer: u64::from(BATCH),
        };
        assert_eq!(
            past.to_string(),
            "its batch size, 9000, is past the session's, 2048"
        );
        assert_eq!(
            LinkSettingsRefused::NotOfItsKind(LinkMember::JoinInterval).to_string(),
            "it states the interval between Joins, which is not for it to state"
        );
        for (at, member) in LinkMember::ALL.iter().enumerate() {
            assert!(
                LinkMember::ALL[..at]
                    .iter()
                    .all(|before| before.name() != member.name()),
                "{member:?}"
            );
        }
    }

    /// Every member keeps the number it was given, whatever the members around it a build leaves
    /// out, and is stated again by it as it was. Turned red by a member's number moved or given to
    /// another, and by a value written under a member's place among a build's.
    #[test]
    fn a_member_is_written_by_a_number_of_its_own_and_stated_again_by_it() {
        let numbers: std::vec::Vec<u8> = LinkMember::ALL
            .iter()
            .map(|member| member.number())
            .collect();
        let mut given = std::vec![1u8, 2, 3, 4, 5, 6];
        if cfg!(feature = "link-times") {
            given.extend(7..=12);
        }
        if cfg!(feature = "link-capacity") {
            given.push(13);
        }
        given.extend(14..=18);
        if cfg!(feature = "link-times") {
            given.extend(19..=22);
        }
        if cfg!(feature = "link-write-filter") {
            given.push(23);
        }
        assert_eq!(numbers, given);
        for member in LinkMember::ALL {
            for value in [1, member.most()] {
                let mut stated = LinkSettings::default();
                assert!(stated.state_numbered(member.number(), value), "{member:?}");
                assert_eq!(
                    stated.numbered().collect::<std::vec::Vec<_>>(),
                    [(member.number(), value)],
                    "{member:?}"
                );
                let once = stated;
                assert!(!stated.state_numbered(member.number(), value), "twice");
                assert_eq!(stated, once);
            }
        }
        let mut read = LinkSettings::default();
        assert!(read.state_numbered(LinkMember::Crossing.number(), 2));
        assert!(read.state_numbered(LinkMember::Carrier.number(), 2));
        assert!(read.state_numbered(LinkMember::Width.number(), 1));
        assert_eq!(read.crossing(), Some(CrossingLinks::KeepEach));
        assert_eq!(read.carrier(), LinkCarrier::Program);
        assert_eq!(read.sn_resolution(), Some(SnResolution::Bits16));
    }

    /// A number no member of the build has, and a value past what the member holds or that names
    /// none of its values, state nothing. Turned red by a value cut to its member's width.
    #[test]
    fn a_number_or_a_value_no_member_has_is_refused() {
        let mut stated = LinkSettings::default();
        for (number, value) in [
            (0, 1),
            (u8::MAX, 1),
            (LinkMember::Batch.number(), 1 << 16),
            (LinkMember::KeepAlive.number(), 1 << 32),
            (LinkMember::Width.number(), 4),
            (LinkMember::Carrier.number(), 0),
            (LinkMember::Carrier.number(), 3),
            (LinkMember::Crossing.number(), 0),
            (LinkMember::Unbatched.number(), 2),
        ] {
            assert!(!stated.state_numbered(number, value), "{number}: {value}");
        }
        assert_eq!(stated, LinkSettings::default());
    }

    /// A link of a session of width `width` and batch [`BATCH`].
    fn link_under(width: SnResolution) -> OuterLayer {
        OuterLayer {
            sn_resolution: width,
            batch_size: BATCH,
            group: false,
            max_members: None,
            pace: KeepAlivePace::Tick,
            #[cfg(feature = "link-capacity")]
            session_links: None,
        }
    }

    /// A group of batch [`BATCH`] and member cap `cap`.
    fn group_under(cap: Option<usize>) -> OuterLayer {
        OuterLayer {
            group: true,
            max_members: cap,
            ..link_under(SnResolution::Bits32)
        }
    }

    fn width_of(width: SnResolution) -> LinkSettings {
        LinkSettings::default().with_sn_resolution(Some(width))
    }

    /// The rings are zenoh's. Turned red by a ring read off another width's code.
    #[test]
    fn each_width_has_the_ring_zenoh_masks_with() {
        assert_eq!(ring_of(SnResolution::Bits8), 0x7F);
        assert_eq!(ring_of(SnResolution::Bits16), 0x3FFF);
        assert_eq!(ring_of(SnResolution::Bits32), 0x0FFF_FFFF);
        assert_eq!(ring_of(SnResolution::Bits64), u64::MAX >> 1);
    }

    /// A statement that sets nothing is the session's: its width, the configuration's carrier.
    #[test]
    fn a_statement_of_nothing_opens_the_link_as_the_session_does() {
        let settings = LinkSettings::default();
        assert_eq!(settings.width(SnResolution::Bits16), SnResolution::Bits16);
        assert_eq!(settings.initial_sn(), None);
        assert!(settings.carrier().rides_program(true));
        assert!(!settings.carrier().rides_program(false));
        assert!(!LinkCarrier::System.rides_program(true));
        assert!(LinkCarrier::Program.rides_program(false));
    }

    /// An origin is judged against the ring of the width the same statement states: its last
    /// number is admitted, the one past it refused. Turned red by a check against the session's
    /// ring, or by `>=` where the ring's last number is a valid origin.
    #[test]
    fn an_origin_past_the_stated_ring_is_refused() {
        let at_end = width_of(SnResolution::Bits16).with_initial_sn(Some(0x3FFF));
        assert_eq!(at_end.judged(), Ok(at_end));
        let past = width_of(SnResolution::Bits16).with_initial_sn(Some(0x4000));
        assert_eq!(
            past.judged(),
            Err(LinkSettingsRefused::OriginPastRing {
                origin: 0x4000,
                ring: 0x3FFF
            })
        );
        // With no width of its own, the origin waits for the session's.
        let session_width = LinkSettings::default().with_initial_sn(Some(0x4000));
        assert_eq!(session_width.judged(), Ok(session_width));
        assert_eq!(
            session_width.admit_under(link_under(SnResolution::Bits32)),
            Ok(())
        );
        assert_eq!(
            session_width.admit_under(link_under(SnResolution::Bits16)),
            Err(LinkSettingsRefused::OriginPastRing {
                origin: 0x4000,
                ring: 0x3FFF
            })
        );
        assert_eq!(
            past.admit_under(link_under(SnResolution::Bits32)),
            Err(LinkSettingsRefused::OriginPastRing {
                origin: 0x4000,
                ring: 0x3FFF
            }),
            "a stated width is the ring, whatever the session's"
        );
    }

    /// A width outside the build's domain is refused by the domain's own test.
    #[test]
    fn a_width_the_domain_leaves_out_is_refused() {
        for width in [
            SnResolution::Bits8,
            SnResolution::Bits16,
            SnResolution::Bits32,
            SnResolution::Bits64,
        ] {
            let judged = width_of(width).judged();
            if crate::sn::sn_resolution_admitted(width).is_ok() {
                assert_eq!(judged, Ok(width_of(width)));
            } else {
                assert_eq!(
                    judged,
                    Err(LinkSettingsRefused::WidthOutsideDomain { width })
                );
            }
        }
    }

    /// `stated` with what the config of `endpoint` states read into it.
    fn read_of(mut stated: LinkSettings, endpoint: &str) -> LinkSettings {
        stated.read_endpoint_config(endpoint);
        stated
    }

    /// A link reads the batch its endpoint's config states where the statement made for the
    /// endpoint states none, and the statement's own where it does; an endpoint that states none,
    /// or one the open refused, leaves the statement as it is. Turned red by an endpoint's batch
    /// read over the statement's, or one not read at all.
    #[test]
    fn a_link_reads_its_endpoints_batch_where_its_statement_states_none() {
        let none = LinkSettings::default();
        assert_eq!(
            read_of(none, "tcp/192.0.2.7:7447#batch_size=1024"),
            none.with_batch_size(Some(1024))
        );
        let stated = none.with_batch_size(Some(512));
        assert_eq!(
            read_of(stated, "tcp/192.0.2.7:7447#batch_size=1024"),
            stated
        );
        for endpoint in [
            DIAL,
            "tcp/192.0.2.7:7447#tout=5",
            "tcp/192.0.2.7:7447#batch_size=0",
        ] {
            assert_eq!(read_of(none, endpoint), none, "{endpoint}");
        }
    }

    /// Two links of one session, one whose endpoint states its retry waits and its total send wait
    /// and one whose endpoint states none, each read its own: the first the endpoint's values and
    /// the second the session's, so neither is run under the other's. A value upstream's parse
    /// refuses states nothing (`zparse_default!`), and a member the statement made for the
    /// endpoint keeps the statement's. Turned red by a link that reads no time of its endpoint's,
    /// one read off another endpoint's text, or a bound of zero read as one.
    #[cfg(feature = "link-times")]
    #[test]
    fn two_links_each_read_the_times_their_own_endpoint_states() {
        let none = LinkSettings::default();
        let stated = "tcp/192.0.2.7:7447#retry_period_init_ms=250;retry_period_max_ms=4000;wait_before_close_ms=300";
        let own = read_of(none, stated);
        assert_eq!(
            own.retry(),
            Some(LinkRetry {
                first_ms: 250,
                most_ms: 4000,
            })
        );
        assert_eq!(own.send_ms(), Some(300));
        let plain = read_of(none, "tcp/192.0.2.7:7448");
        assert_eq!((plain.retry(), plain.send_ms()), (None, None));
        let unread = read_of(none, "tcp/192.0.2.7:7447#retry_period_init_ms=soon");
        assert_eq!(unread.retry(), None);
        let made = none.with_send_ms(Some(90));
        assert_eq!(read_of(made, stated).send_ms(), Some(90));
        let most = read_of(none, "tcp/192.0.2.7:7447#retry_period_max_ms=4000");
        assert_eq!(
            most.retry_stated(),
            RetryStated {
                most_ms: Some(4000),
                ..RetryStated::default()
            },
            "one wait stated, the others the session's"
        );
        let own = read_of(
            none,
            "tcp/192.0.2.7:7447#reconnect_attempt_timeout_ms=40;tx_no_progress_window_us=900",
        );
        assert_eq!(
            (own.attempt_ms(), own.no_progress_us()),
            (Some(40), Some(900))
        );
        assert_eq!(own.life_times().attempt_ms, Some(40));
        let zeros = read_of(none, "tcp/192.0.2.7:7447#retry_period_init_ms=0;wait_before_close_ms=0;tx_no_progress_window_us=0",
        );
        assert_eq!(
            (
                zeros.retry_stated().first_ms,
                zeros.send_ms(),
                zeros.no_progress_us()
            ),
            (Some(0), None, None),
            "a wait of a schedule may be zero, a bound may not"
        );
    }

    /// The open refuses an endpoint whose config states a time of wz's own that is no number above
    /// 0, by its key, and admits one that states a number; an upstream wait that is no number is
    /// admitted, as upstream's parse leaves it unread. Turned red by a time of wz's own read as the
    /// session's, or an upstream wait refused.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_open_refuses_a_time_of_wz_own_that_is_no_number() {
        use crate::locator_grammar::BadStreamBuffer;
        for (endpoint, key, value) in [
            (
                "tcp/192.0.2.7:7447#reconnect_attempt_timeout_ms=soon",
                "reconnect_attempt_timeout_ms",
                "soon",
            ),
            (
                "tcp/192.0.2.7:7447#wait_before_close_ms=0",
                "wait_before_close_ms",
                "0",
            ),
            (
                "tcp/192.0.2.7:7447#tx_no_progress_window_us=-1",
                "tx_no_progress_window_us",
                "-1",
            ),
        ] {
            assert_eq!(
                LinkSettings::admit_endpoint_config(endpoint, 2048),
                Err(BadStreamBuffer { key, value }),
                "{endpoint}"
            );
        }
        for endpoint in [
            "tcp/192.0.2.7:7447#wait_before_close_ms=300;tx_no_progress_window_us=900",
            "tcp/192.0.2.7:7447#retry_period_init_ms=soon",
        ] {
            assert_eq!(
                LinkSettings::admit_endpoint_config(endpoint, 2048),
                Ok(()),
                "CONTROL: {endpoint}"
            );
        }
    }

    /// A link whose endpoint's config says `batching=off` is unbatched, beside the batch the same
    /// config states; one whose config says nothing of it, or a word the open refused, batches as
    /// the session does; a statement already unbatched stays so. Turned red by a key read off
    /// another name, a refused word read as `off`, or an endpoint read over a statement.
    #[test]
    fn a_link_whose_endpoint_says_batching_off_is_unbatched() {
        let none = LinkSettings::default();
        assert!(!none.unbatched());
        let off = read_of(none, "udp/192.0.2.7:7447#batching=off");
        assert!(off.unbatched());
        assert_eq!(off, none.with_unbatched(true));
        let both = read_of(none, "tcp/192.0.2.7:7447#batch_size=1024;batching=off");
        assert_eq!(both, none.with_batch_size(Some(1024)).with_unbatched(true));
        for endpoint in [
            DIAL,
            "tcp/192.0.2.7:7447#batching=on",
            "tcp/192.0.2.7:7447#xbatching=off",
            "tcp/192.0.2.7:7447#batching",
        ] {
            assert!(!read_of(none, endpoint).unbatched(), "{endpoint}");
        }
        let stated = none.with_unbatched(true);
        assert_eq!(read_of(stated, DIAL), stated);
        assert!(!stated.with_unbatched(false).unbatched(), "cleared");
    }

    /// An unbatched link is a link's alone, read as its endpoint names it: a group refuses it and
    /// so does a statement made for a node. Turned red by `Unbatched` left out of `OF_A_LINK` or
    /// of `OF_NO_NODE`.
    #[test]
    fn an_unbatched_link_is_a_links_alone_and_no_nodes() {
        let unbatched = LinkSettings::default().with_unbatched(true);
        assert_eq!(
            unbatched.admit_under(link_under(SnResolution::Bits32)),
            Ok(())
        );
        assert_eq!(
            unbatched.admit_under(group_under(None)),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::Unbatched))
        );
        let mut statements = LinkStatements::new();
        assert_eq!(
            statements.state_node(&NODE, unbatched),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::Unbatched))
        );
    }

    /// The open admits an endpoint whose config states a batch from 1 to the session's, or none,
    /// and `batching=off` or none, and refuses with the key and the value a batch past the
    /// session's, 0, one that is no number, and a batching word other than `off`. Turned red by a
    /// bound that lets the session's batch plus one through, a value that is no number read as
    /// none, or a batching word left unjudged.
    #[test]
    fn the_open_admits_an_endpoints_batch_up_to_the_sessions() {
        use crate::locator_grammar::{BadStreamBuffer, BATCHING_KEY, BATCH_SIZE_KEY};
        for endpoint in [
            DIAL,
            "tcp/192.0.2.7:7447#tout=5",
            "tcp/192.0.2.7:7447#batch_size=1",
            "tcp/192.0.2.7:7447#batch_size=2048",
            "tcp/192.0.2.7:7447#batching=off",
            "udp/192.0.2.7:7447#batch_size=2048;batching=off",
        ] {
            assert_eq!(
                LinkSettings::admit_endpoint_config(endpoint, BATCH),
                Ok(()),
                "{endpoint}"
            );
        }
        for (endpoint, key, value) in [
            ("tcp/192.0.2.7:7447#batch_size=2049", BATCH_SIZE_KEY, "2049"),
            ("tcp/192.0.2.7:7447#batch_size=0", BATCH_SIZE_KEY, "0"),
            ("tcp/192.0.2.7:7447#batch_size=2k", BATCH_SIZE_KEY, "2k"),
            ("tcp/192.0.2.7:7447#batching=on", BATCHING_KEY, "on"),
            ("tcp/192.0.2.7:7447#batching=", BATCHING_KEY, ""),
        ] {
            assert_eq!(
                LinkSettings::admit_endpoint_config(endpoint, BATCH),
                Err(BadStreamBuffer { key, value }),
                "{endpoint}"
            );
        }
    }

    /// A statement replaces the one for its endpoint whole, and a refused one leaves the earlier
    /// in force. Turned red by a merge of members, or by a refusal that clears the endpoint.
    #[test]
    fn a_statement_replaces_the_earlier_whole_and_a_refused_one_nothing() {
        let mut statements = LinkStatements::new();
        let first = width_of(SnResolution::Bits16)
            .with_initial_sn(Some(9))
            .with_carrier(LinkCarrier::System);
        assert_eq!(statements.state(DIAL, first), Ok(()));
        let refused = width_of(SnResolution::Bits8).with_initial_sn(Some(0x80));
        assert!(statements.state(DIAL, refused).is_err());
        assert_eq!(
            bound(&statements).of(Some(AT_DIAL)),
            first,
            "the refused left none"
        );
        let second = width_of(SnResolution::Bits8);
        assert_eq!(statements.state(DIAL, second), Ok(()));
        assert_eq!(
            bound(&statements).of(Some(AT_DIAL)),
            second,
            "neither the origin nor the carrier of the first survives"
        );
        assert_eq!(statements.iter().count(), 1);
        assert_eq!(
            bound(&statements).of(Some(AT_LISTEN)),
            LinkSettings::default()
        );
        assert_eq!(bound(&statements).of(None), LinkSettings::default());
    }

    /// The open's two checks: the origin of each statement on its link's ring, and an endpoint no
    /// link of the session names, each refusal naming the endpoint.
    #[test]
    fn the_open_names_the_endpoint_it_refuses() {
        let mut statements = LinkStatements::new();
        assert!(statements.is_empty());
        let origin = LinkSettings::default().with_initial_sn(Some(0x200));
        assert_eq!(statements.state(DIAL, LinkSettings::default()), Ok(()));
        assert_eq!(statements.state(LISTEN, origin), Ok(()));
        assert_eq!(
            bound(&statements).admit_under(|_| link_under(SnResolution::Bits16)),
            Ok(())
        );
        assert_eq!(
            bound(&statements).admit_under(|_| link_under(SnResolution::Bits8)),
            Err((
                StatedFor::Endpoint(AT_LISTEN),
                LinkSettingsRefused::OriginPastRing {
                    origin: 0x200,
                    ring: 0x7F
                }
            ))
        );
        assert_eq!(
            statements.first_unnamed(|locator| locator == DIAL),
            Some(LISTEN)
        );
        assert_eq!(
            statements.first_unnamed(|locator| locator == DIAL || locator == LISTEN),
            None
        );
    }
    /// A statement of one member at a value.
    type StatedAs = fn(u8) -> LinkSettings;

    /// Every member that names a count or a span is at least 1. Turned red by dropping a member
    /// from the zero check, or by a check of `>= 1` read as `> 1`.
    #[test]
    fn a_member_stated_as_zero_is_refused() {
        let cases: &[(LinkMember, StatedAs)] = &[
            (LinkMember::Batch, |n| {
                LinkSettings::default().with_batch_size(Some(u16::from(n)))
            }),
            (LinkMember::Lease, |n| {
                LinkSettings::default().with_lease_ms(Some(u64::from(n)))
            }),
            (LinkMember::KeepAlive, |n| {
                LinkSettings::default().with_keep_alive(Some(u32::from(n)))
            }),
            (LinkMember::JoinInterval, |n| {
                LinkSettings::default().with_join_interval_ms(Some(u64::from(n)))
            }),
            (LinkMember::Members, |n| {
                LinkSettings::default().with_max_members(Some(usize::from(n)))
            }),
            (LinkMember::Handshake, |n| {
                LinkSettings::default().with_handshake_ms(Some(u64::from(n)))
            }),
            #[cfg(feature = "link-times")]
            (LinkMember::Send, |n| {
                LinkSettings::default().with_send_ms(Some(u64::from(n)))
            }),
            #[cfg(feature = "link-times")]
            (LinkMember::Retry, |n| {
                LinkSettings::default().with_retry(Some(LinkRetry {
                    first_ms: u64::from(n),
                    most_ms: 0,
                }))
            }),
            #[cfg(feature = "link-times")]
            (LinkMember::InitPhase, |n| {
                LinkSettings::default().with_init_phase_ms(Some(u64::from(n)))
            }),
            #[cfg(feature = "link-times")]
            (LinkMember::OpenPhase, |n| {
                LinkSettings::default().with_open_phase_ms(Some(u64::from(n)))
            }),
            #[cfg(feature = "link-times")]
            (LinkMember::GroupKeepAlive, |n| {
                LinkSettings::default().with_group_keep_alive(Some(u32::from(n)))
            }),
        ];
        for &(member, stated) in cases {
            assert_eq!(
                stated(0).judged(),
                Err(LinkSettingsRefused::Zero(member)),
                "{member:?} of zero"
            );
            assert_eq!(stated(1).judged(), Ok(stated(1)), "{member:?} of one");
        }
        let mut statements = LinkStatements::new();
        assert_eq!(
            statements.state(DIAL, cases[1].1(0)),
            Err(LinkSettingsRefused::Zero(LinkMember::Lease)),
            "the door's statement is judged whole"
        );
        assert!(statements.is_empty());
    }

    /// A batch and a member cap are at most the outer layer's, whose memory the open sized; the
    /// outer layer's own value is admitted. Turned red by `>=` in place of `>`, or by a cap
    /// judged where the group states none of its own.
    #[test]
    fn a_batch_or_a_member_cap_past_the_outer_layer_is_refused() {
        let batch = |batch| LinkSettings::default().with_batch_size(Some(batch));
        let under = link_under(SnResolution::Bits32);
        assert_eq!(batch(BATCH).admit_under(under), Ok(()));
        assert_eq!(batch(BATCH).admit_under(group_under(None)), Ok(()));
        assert_eq!(
            batch(BATCH + 1).admit_under(under),
            Err(LinkSettingsRefused::PastOuter {
                member: LinkMember::Batch,
                stated: u64::from(BATCH + 1),
                outer: u64::from(BATCH),
            })
        );
        let members = |members| LinkSettings::default().with_max_members(Some(members));
        assert_eq!(members(8).admit_under(group_under(Some(8))), Ok(()));
        assert_eq!(
            members(9).admit_under(group_under(Some(8))),
            Err(LinkSettingsRefused::PastOuter {
                member: LinkMember::Members,
                stated: 9,
                outer: 8,
            })
        );
        assert_eq!(
            members(9).admit_under(group_under(None)),
            Ok(()),
            "a group with no cap of its own bounds no statement"
        );
    }

    /// A keep-alive is a link's, a beacon interval and a member cap a group's; a lease and a batch
    /// are both's. Turned red by a kind check that reads the wrong side, or that lets a member
    /// through.
    #[test]
    fn a_member_of_the_other_kind_is_refused() {
        let keep_alive = LinkSettings::default().with_keep_alive(Some(3));
        let join = LinkSettings::default().with_join_interval_ms(Some(500));
        let members = LinkSettings::default().with_max_members(Some(4));
        let link = link_under(SnResolution::Bits32);
        let group = group_under(None);
        assert_eq!(keep_alive.admit_under(link), Ok(()));
        assert_eq!(
            keep_alive.admit_under(group),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::KeepAlive))
        );
        assert_eq!(join.admit_under(group), Ok(()));
        assert_eq!(
            join.admit_under(link),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::JoinInterval))
        );
        assert_eq!(members.admit_under(group), Ok(()));
        assert_eq!(
            members.admit_under(link),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::Members))
        );
        let both = LinkSettings::default()
            .with_lease_ms(Some(30_000))
            .with_batch_size(Some(512));
        assert_eq!(both.admit_under(link), Ok(()));
        assert_eq!(both.admit_under(group), Ok(()));
    }

    /// A link's count of keepalives, and a group's, that a tick would leave silent for the whole
    /// lease is refused at the open under that pace alone: two are, three are not. Turned red by a
    /// count not judged, by a group's left out, and by the pace not read. A build that holds one
    /// pace is judged under that one.
    #[test]
    fn a_count_of_keepalives_a_tick_spends_the_lease_with_is_refused() {
        type Counted = fn(u32) -> LinkSettings;
        let of_a_link: Counted = |count| LinkSettings::default().with_keep_alive(Some(count));
        #[cfg(feature = "link-times")]
        let of_a_group: Counted =
            |count| LinkSettings::default().with_group_keep_alive(Some(count));
        let kinds: &[(bool, Counted)] = &[
            (false, of_a_link),
            #[cfg(feature = "link-times")]
            (true, of_a_group),
        ];
        for &(group, counted) in kinds {
            for pace in [KeepAlivePace::Tick, KeepAlivePace::AfterLastSend] {
                let outer = OuterLayer {
                    group,
                    pace,
                    ..link_under(SnResolution::Bits32)
                };
                for per_lease in 1..=4 {
                    let want = if crate::lease::pace_keeps_lease(per_lease, pace) {
                        Ok(())
                    } else {
                        Err(LinkSettingsRefused::LeaseSpentSilent { per_lease })
                    };
                    assert_eq!(
                        counted(per_lease).admit_under(outer),
                        want,
                        "{per_lease} under {pace:?}, a group's: {group}"
                    );
                }
            }
        }
    }

    /// An unstated batch or lease is the outer layer's, a stated one the link's. Turned red by a
    /// stated value that does not replace the outer, or an unstated one that is not it.
    #[test]
    fn an_unstated_batch_or_lease_is_the_outer_layers() {
        let unstated = LinkSettings::default();
        assert_eq!(unstated.batch(BATCH), BATCH);
        assert_eq!(unstated.lease(10_000), 10_000);
        let stated = LinkSettings::default()
            .with_batch_size(Some(256))
            .with_lease_ms(Some(1_500));
        assert_eq!(stated.batch(BATCH), 256);
        assert_eq!(stated.lease(10_000), 1_500);
    }

    /// The open judges each endpoint against its own layer: a group's endpoint as a group's.
    /// Turned red by one layer for every endpoint.
    #[test]
    fn the_open_judges_each_endpoint_against_its_own_layer() {
        let mut statements = LinkStatements::new();
        let join = LinkSettings::default().with_join_interval_ms(Some(500));
        assert_eq!(statements.state(LISTEN, join), Ok(()));
        let outer_of = |at: Option<EndpointAt>| {
            if at == Some(AT_LISTEN) {
                group_under(None)
            } else {
                link_under(SnResolution::Bits32)
            }
        };
        assert_eq!(bound(&statements).admit_under(outer_of), Ok(()));
        assert_eq!(
            bound(&statements).admit_under(|_| link_under(SnResolution::Bits32)),
            Err((
                StatedFor::Endpoint(AT_LISTEN),
                LinkSettingsRefused::NotOfItsKind(LinkMember::JoinInterval)
            ))
        );
    }
    /// A handshake and a crossing are a link's: a group has neither. Turned red by a kind check
    /// that leaves either out of the group's list.
    #[test]
    fn a_handshake_and_a_crossing_are_a_links_alone() {
        let handshake = LinkSettings::default().with_handshake_ms(Some(2_000));
        let crossing = LinkSettings::default().with_crossing(Some(CrossingLinks::DEFAULT));
        let link = link_under(SnResolution::Bits32);
        let group = group_under(None);
        assert_eq!(handshake.admit_under(link), Ok(()));
        assert_eq!(crossing.admit_under(link), Ok(()));
        assert_eq!(
            handshake.admit_under(group),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::Handshake))
        );
        assert_eq!(
            crossing.admit_under(group),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::Crossing))
        );
        assert_eq!(handshake.handshake(10_000), 2_000);
        assert_eq!(LinkSettings::default().handshake(10_000), 10_000);
    }

    /// The counts a program hands in one table are each read back as its own member, 0 as none
    /// stated. Turned red by a member out of its place in the table, or by a 0 kept as stated.
    #[test]
    fn counts_are_read_in_the_order_of_the_members_and_zero_states_none() {
        let mut counts = [0; LinkSettings::COUNTS];
        for (at, count) in (1..).zip(&mut counts) {
            *count = at;
        }
        let stated = LinkSettings::default()
            .with_batch_size(Some(1))
            .with_lease_ms(Some(2))
            .with_keep_alive(Some(3))
            .with_join_interval_ms(Some(4))
            .with_max_members(Some(5))
            .with_handshake_ms(Some(6));
        #[cfg(feature = "link-times")]
        let stated = stated
            .with_send_ms(Some(7))
            .with_retry(Some(LinkRetry {
                first_ms: 8,
                most_ms: 9,
            }))
            .with_init_phase_ms(Some(10))
            .with_open_phase_ms(Some(11))
            .with_group_keep_alive(Some(12));
        #[cfg(feature = "link-capacity")]
        let stated = stated.with_max_links(Some(LinkMember::MaxLinks as u16 + 1));
        assert_eq!(LinkSettings::of_counts(counts), stated);
        assert_eq!(
            LinkSettings::of_counts([0; LinkSettings::COUNTS]),
            LinkSettings::default()
        );
    }

    /// A longest wait between tries with no first one to grow from states no waits. Turned red by
    /// a statement that keeps it, which the layer around it would be read over.
    #[cfg(feature = "link-times")]
    #[test]
    fn a_longest_wait_with_no_first_is_refused() {
        let mut counts = [0; LinkSettings::COUNTS];
        counts[LinkMember::RetryMost as usize] = 320;
        assert_eq!(
            LinkSettings::of_counts(counts).judged(),
            Err(LinkSettingsRefused::Zero(LinkMember::Retry))
        );
    }

    /// The exchanges of a handshake and the open's wait for its first link are a link's, a group's
    /// count of keepalives a group's, and the open's wait is neither a node's nor refused at 0,
    /// which is a wait for none. Turned red by a kind check that leaves one out of its list, or by
    /// a first open of 0 refused as a member of zero.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_exchanges_and_the_first_open_are_a_links_and_the_groups_count_a_groups() {
        let link = link_under(SnResolution::Bits32);
        let group = group_under(None);
        for (member, settings) in [
            (
                LinkMember::InitPhase,
                LinkSettings::default().with_init_phase_ms(Some(5)),
            ),
            (
                LinkMember::OpenPhase,
                LinkSettings::default().with_open_phase_ms(Some(5)),
            ),
            (
                LinkMember::FirstOpen,
                LinkSettings::default().with_first_open_ms(Some(0)),
            ),
        ] {
            assert_eq!(settings.judged(), Ok(settings), "{member:?}");
            assert_eq!(settings.admit_under(link), Ok(()));
            assert_eq!(
                settings.admit_under(group),
                Err(LinkSettingsRefused::NotOfItsKind(member))
            );
        }
        let count = LinkSettings::default().with_group_keep_alive(Some(5));
        assert_eq!(count.admit_under(group), Ok(()));
        assert_eq!(
            count.admit_under(link),
            Err(LinkSettingsRefused::NotOfItsKind(
                LinkMember::GroupKeepAlive
            ))
        );
        for (member, settings) in [
            (
                LinkMember::FirstOpen,
                LinkSettings::default().with_first_open_ms(Some(0)),
            ),
            (LinkMember::GroupKeepAlive, count),
        ] {
            assert_eq!(
                LinkStatements::new().state_node(&[7], settings),
                Err(LinkSettingsRefused::NotOfItsKind(member))
            );
        }
        let phase = LinkSettings::default().with_init_phase_ms(Some(5));
        assert_eq!(LinkStatements::new().state_node(&[7], phase), Ok(()));
    }

    /// A send's wait is a link's and a group's, in microseconds where it is read, and on a link it
    /// ends no later than the link's lease. Turned red by a kind check that names it of one kind,
    /// a wait read as milliseconds, or one past the lease.
    #[cfg(feature = "link-times")]
    #[test]
    fn a_sends_wait_is_either_kinds_and_ends_within_the_lease() {
        let send = LinkSettings::default().with_send_ms(Some(400));
        assert_eq!(send.admit_under(link_under(SnResolution::Bits32)), Ok(()));
        assert_eq!(send.admit_under(group_under(None)), Ok(()));
        assert_eq!(send.send_wait_us(10_000), Some(400_000));
        assert_eq!(send.send_wait_us(300), Some(300_000));
        assert_eq!(LinkSettings::default().send_wait_us(10_000), None);
    }

    /// A statement of an endpoint's waits states its first and its longest, never below the
    /// first, and leaves the rule they grow by to the session's; either kind states them, and none
    /// clears them. Turned red by a longest kept below the first, or a wait left stated by none.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_waits_between_tries_grow_to_the_longest_and_hold_there() {
        let grown = LinkRetry {
            first_ms: 100,
            most_ms: 1_000,
        };
        let stated = LinkSettings::default().with_retry(Some(grown));
        assert_eq!(stated.admit_under(link_under(SnResolution::Bits32)), Ok(()));
        assert_eq!(stated.admit_under(group_under(None)), Ok(()));
        assert_eq!(
            stated.life_times().retry,
            RetryStated {
                first_ms: Some(100),
                most_ms: Some(1_000),
                factor_bits: None,
            }
        );
        assert_eq!(stated.retry(), Some(grown));
        let held = LinkSettings::default().with_retry(Some(LinkRetry {
            first_ms: 250,
            most_ms: 0,
        }));
        assert_eq!(held.retry_stated().most_ms, Some(250), "held at the first");
        assert_eq!(
            stated.with_retry(None).retry_stated(),
            RetryStated::default()
        );
    }

    /// A path's lane answer is one the build's `subscriber-overload` domain holds, as a
    /// subscriber's own is, and a refused path leaves the statements as they were. Turned red by
    /// a path that keeps an answer the build cannot honour.
    #[test]
    fn a_lane_answer_the_domain_leaves_out_is_refused() {
        for overload in [
            SubscriberOverload::Block,
            SubscriberOverload::Reject,
            SubscriberOverload::KeepLatest,
        ] {
            let mut statements = LinkStatements::new();
            let tasks = PathTasks {
                receive: true,
                dispatch_bytes: NonZeroUsize::new(4096),
                dispatch_overload: overload,
                ..PathTasks::NONE
            };
            let stated = statements.state_path(PATH, &[LISTEN], LinkSettings::default(), tasks);
            if SubscriberOverload::DOMAIN.contains(overload) {
                assert_eq!(stated, Ok(()), "{overload:?}");
            } else {
                assert_eq!(
                    stated,
                    Err(PathRefused::OverloadOutsideDomain { overload }),
                    "{overload:?}"
                );
                assert_eq!(statements, LinkStatements::new());
            }
        }
    }

    /// A crossing is one the build's `crossing-links` domain holds, as the session's own is.
    /// Turned red by a judge that admits every value.
    #[test]
    fn a_crossing_the_domain_leaves_out_is_refused() {
        for crossing in [CrossingLinks::TieByZid, CrossingLinks::KeepEach] {
            let stated = LinkSettings::default().with_crossing(Some(crossing));
            if CrossingLinks::DOMAIN.contains(crossing) {
                assert_eq!(stated.judged(), Ok(stated));
            } else {
                assert_eq!(
                    stated.judged(),
                    Err(LinkSettingsRefused::CrossingOutsideDomain { crossing })
                );
            }
        }
    }

    /// An inner layer's member is read where it states one, the outer's where it does not, and a
    /// carrier left to the config is the outer's. Turned red by a member the merge forgets, or
    /// read from the wrong side.
    #[test]
    fn an_inner_layer_states_its_members_and_leaves_the_rest_to_the_outer() {
        let outer = LinkSettings::default()
            .with_sn_resolution(Some(SnResolution::Bits16))
            .with_initial_sn(Some(5))
            .with_carrier(LinkCarrier::System)
            .with_batch_size(Some(512))
            .with_lease_ms(Some(3_000))
            .with_keep_alive(Some(3))
            .with_join_interval_ms(Some(700))
            .with_max_members(Some(4))
            .with_handshake_ms(Some(1_000))
            .with_crossing(Some(CrossingLinks::TieByZid));
        #[cfg(feature = "link-times")]
        let outer = outer
            .with_send_ms(Some(900))
            .with_retry(Some(LinkRetry {
                first_ms: 100,
                most_ms: 800,
            }))
            .with_init_phase_ms(Some(400))
            .with_open_phase_ms(Some(600))
            .with_first_open_ms(Some(2_000))
            .with_group_keep_alive(Some(6));
        assert_eq!(LinkSettings::default().within(outer), outer);
        assert_eq!(outer.within(LinkSettings::default()), outer);
        let inner = LinkSettings::default()
            .with_sn_resolution(Some(SnResolution::Bits8))
            .with_initial_sn(Some(9))
            .with_carrier(LinkCarrier::Program)
            .with_batch_size(Some(256))
            .with_lease_ms(Some(1_500))
            .with_keep_alive(Some(5))
            .with_join_interval_ms(Some(300))
            .with_max_members(Some(2))
            .with_handshake_ms(Some(400))
            .with_crossing(Some(CrossingLinks::KeepEach));
        #[cfg(feature = "link-times")]
        let inner = inner
            .with_send_ms(Some(200))
            .with_retry(Some(LinkRetry {
                first_ms: 50,
                most_ms: 50,
            }))
            .with_init_phase_ms(Some(100))
            .with_open_phase_ms(Some(300))
            .with_first_open_ms(Some(0))
            .with_group_keep_alive(Some(2));
        assert_eq!(
            inner.within(outer),
            inner,
            "every member the inner states wins"
        );
        let config_carrier = LinkSettings::default().with_lease_ms(Some(1_500));
        assert_eq!(
            config_carrier.within(outer),
            outer.with_lease_ms(Some(1_500))
        );
    }

    /// A rule for the write filters is read back as stated, stated for a link, a group, a node and
    /// a path's endpoints alike, and the session reads each rule its endpoints and its nodes state:
    /// none where none does. An endpoint's own rule stands over its path's. Turned red by a rule
    /// read as the other, a kind refused, or a walk that leaves out the nodes
    /// (`RowStatements::write_filters`).
    #[cfg(feature = "link-write-filter")]
    #[test]
    fn a_rule_for_the_write_filters_is_read_of_each_endpoint_and_node() {
        let ruling = |rule| LinkSettings::default().with_write_filter(Some(rule));
        let (on, off) = (
            ruling(super::LinkWriteFilter::On),
            ruling(super::LinkWriteFilter::Off),
        );
        assert_eq!(on.write_filter(), Some(super::LinkWriteFilter::On));
        assert_eq!(off.write_filter(), Some(super::LinkWriteFilter::Off));
        assert_eq!(LinkSettings::default().write_filter(), None);
        assert_eq!(on.with_write_filter(None), LinkSettings::default());
        for outer in [link_under(SnResolution::Bits32), group_under(None)] {
            assert_eq!(on.admit_under(outer), Ok(()), "a group's: {}", outer.group);
        }

        let stated = |statements: &LinkStatements| {
            bound(statements)
                .write_filters()
                .collect::<alloc::vec::Vec<_>>()
        };
        let mut statements = LinkStatements::new();
        assert_eq!(statements.state(DIAL, lease_of(900)), Ok(()));
        assert!(
            stated(&statements).is_empty(),
            "a statement of another member"
        );
        assert_eq!(statements.state_node(&[7], on), Ok(()));
        assert_eq!(stated(&statements), [super::LinkWriteFilter::On]);
        assert_eq!(
            statements.state_path(PATH, &[DIAL, LISTEN], off, PathTasks::default()),
            Ok(())
        );
        assert_eq!(statements.state(LISTEN, on), Ok(()));
        let held = bound(&statements);
        assert_eq!(
            [AT_DIAL, AT_LISTEN].map(|at| held.of(Some(at)).write_filter()),
            [super::LinkWriteFilter::Off, super::LinkWriteFilter::On].map(Some)
        );
        assert_eq!(held.write_filters().count(), 3);
    }

    /// A count of links is an address's the session listens on, at most what the session holds and
    /// never 0; a dialled link, a group and a node state none. Read inside a path's as every member
    /// is. Turned red by a count past the session's admitted, one an endpoint that takes no link
    /// keeps, or one left out of the counts a value of 0 leaves to the session.
    #[cfg(feature = "link-capacity")]
    #[test]
    fn a_count_of_links_is_a_listeners_and_within_the_sessions() {
        let counting = |most| LinkSettings::default().with_max_links(Some(most));
        let dialled = link_under(SnResolution::Bits32);
        let listened = OuterLayer {
            session_links: Some(4),
            ..dialled
        };
        assert_eq!(counting(4).max_links(), Some(4));
        assert_eq!(counting(4).admit_under(listened), Ok(()));
        assert_eq!(
            counting(5).admit_under(listened),
            Err(LinkSettingsRefused::PastOuter {
                member: LinkMember::MaxLinks,
                stated: 5,
                outer: 4,
            })
        );
        let foreign = Err(LinkSettingsRefused::NotOfItsKind(LinkMember::MaxLinks));
        for outer in [dialled, group_under(None)] {
            assert_eq!(counting(1).admit_under(outer), foreign, "{outer:?}");
        }
        let mut statements = LinkStatements::new();
        assert_eq!(statements.state_node(&[7], counting(1)), foreign);
        assert_eq!(
            statements.state(LISTEN, counting(0)),
            Err(LinkSettingsRefused::Zero(LinkMember::MaxLinks))
        );
        assert_eq!(
            statements.state_path(PATH, &[LISTEN], counting(2), PathTasks::default()),
            Ok(())
        );
        assert_eq!(bound(&statements).of(Some(AT_LISTEN)).max_links(), Some(2));
    }

    const PATH: &str = "fast";
    const OTHER: &str = "tcp/192.0.2.9:7447";

    fn lease_of(ms: u64) -> LinkSettings {
        LinkSettings::default().with_lease_ms(Some(ms))
    }

    /// The carrier read alone is the carrier of the whole statement: an endpoint's own, the path's
    /// where the endpoint states none or states other members alone, and the config's where neither
    /// layer states one. Turned red by a reading of either layer alone.
    #[test]
    fn a_carrier_read_alone_is_the_whole_statements() {
        let mut statements = LinkStatements::new();
        assert_eq!(statements.carrier_of(DIAL), LinkCarrier::Config);
        let rides = |carrier| LinkSettings::default().with_carrier(carrier);
        assert_eq!(
            statements.state_path(
                PATH,
                &[DIAL, LISTEN],
                rides(LinkCarrier::System),
                PathTasks::default()
            ),
            Ok(())
        );
        assert_eq!(statements.state(DIAL, lease_of(900)), Ok(()));
        assert_eq!(
            statements.state(LISTEN, rides(LinkCarrier::Program)),
            Ok(())
        );
        assert_eq!(
            statements.carrier_of(DIAL),
            LinkCarrier::System,
            "the path's"
        );
        assert_eq!(
            statements.carrier_of(LISTEN),
            LinkCarrier::Program,
            "its own"
        );
        assert_eq!(statements.carrier_of(OTHER), LinkCarrier::Config);
        let held = bound(&statements);
        for (at, locator) in [(AT_DIAL, DIAL), (AT_LISTEN, LISTEN), (AT_OTHER, OTHER)] {
            let carrier = statements.carrier_of(locator);
            assert_eq!(held.of(Some(at)).carrier(), carrier, "{locator}");
            assert_eq!(held.carrier_of(at), carrier, "{locator}, read alone");
        }
    }

    /// A carrier is stated where an endpoint states it or a path does, a statement with none puts no
    /// link on one. Turned red by a reading that leaves out the paths or the endpoints.
    #[test]
    fn a_carrier_is_stated_by_an_endpoint_or_a_path() {
        let rides = |carrier| LinkSettings::default().with_carrier(carrier);
        let mut statements = LinkStatements::new();
        assert!(!statements.states_carrier(LinkCarrier::Program));
        assert_eq!(statements.state(DIAL, lease_of(900)), Ok(()));
        assert!(!statements.states_carrier(LinkCarrier::Program));
        let mut by_path = statements.clone();
        assert_eq!(
            statements.state(LISTEN, rides(LinkCarrier::Program)),
            Ok(())
        );
        let program = rides(LinkCarrier::Program);
        assert_eq!(
            by_path.state_path(PATH, &[DIAL, LISTEN], program, PathTasks::default()),
            Ok(())
        );
        for stated in [statements, by_path] {
            assert!(stated.states_carrier(LinkCarrier::Program));
            assert!(!stated.states_carrier(LinkCarrier::System));
        }
    }

    /// A path is the layer between the session's and its endpoints': a member with no statement of
    /// its own reads the path's, one with its own reads it inside the path's, and an endpoint of
    /// no path reads its own alone. Turned red by an endpoint's statement read without its path,
    /// or the path's read for an endpoint it does not bundle.
    #[test]
    fn a_path_is_the_layer_between_the_session_and_its_endpoints() {
        let mut statements = LinkStatements::new();
        let path = lease_of(2_000).with_batch_size(Some(1024));
        assert_eq!(
            statements.state_path(PATH, &[DIAL, LISTEN], path, PathTasks::default()),
            Ok(())
        );
        assert!(!statements.is_empty());
        assert_eq!(statements.state(LISTEN, lease_of(900)), Ok(()));
        assert_eq!(statements.state(OTHER, lease_of(800)), Ok(()));
        assert_eq!(bound(&statements).of(Some(AT_DIAL)), path);
        assert_eq!(
            bound(&statements).of(Some(AT_LISTEN)),
            lease_of(900).with_batch_size(Some(1024))
        );
        assert_eq!(bound(&statements).of(Some(AT_OTHER)), lease_of(800));
        assert_eq!(
            bound(&statements).of(Some(EndpointAt::Named)),
            LinkSettings::default(),
            "an endpoint named apart from the config"
        );
        assert_eq!(statements.path_of(DIAL).map(LinkPath::name), Some(PATH));
        assert_eq!(statements.path_of(OTHER), None);
        let held = statements.path(PATH).expect("the path stated");
        assert_eq!(held.members(), [DIAL, LISTEN]);
        assert_eq!(held.settings(), path);
        assert_eq!(statements.paths().count(), 1);
        assert_eq!(
            statements.first_unnamed(|locator| locator == LISTEN || locator == OTHER),
            Some(DIAL),
            "a member the config does not name is a statement no link reads"
        );
        // The path's batch is judged for each member it reaches, the refusal naming the member.
        let narrow = |at: Option<EndpointAt>| OuterLayer {
            batch_size: if at == Some(AT_DIAL) { 512 } else { BATCH },
            ..link_under(SnResolution::Bits32)
        };
        assert_eq!(
            bound(&statements).admit_under(narrow),
            Err((
                StatedFor::Endpoint(AT_DIAL),
                LinkSettingsRefused::PastOuter {
                    member: LinkMember::Batch,
                    stated: 1024,
                    outer: 512,
                }
            ))
        );
        assert_eq!(
            bound(&statements).admit_under(|_| link_under(SnResolution::Bits32)),
            Ok(())
        );
    }

    /// An open holds what is stated by where its config lists each endpoint: two endpoints that
    /// differ only in their configs read each its own statement, one text the config lists twice, to
    /// dial and to listen on, reads its one in both rows, an endpoint stated and listed in no row is
    /// read by no link, and a path bundles the rows of its members in the config's order. Turned red
    /// by a binding that reads an endpoint without its config, or that stops at the first row of a
    /// text.
    #[test]
    fn a_statement_is_bound_to_every_row_of_its_text_and_to_no_other() {
        const PLAIN: &str = "tls/192.0.2.7:7447";
        const KEYED: &str = "tls/192.0.2.7:7447#root_ca_certificate_file=/ca.pem";
        let mut statements = LinkStatements::new();
        assert_eq!(statements.state(PLAIN, lease_of(700)), Ok(()));
        assert_eq!(statements.state(KEYED, lease_of(800)), Ok(()));
        assert_eq!(statements.state(OTHER, lease_of(900)), Ok(()));
        let batch = LinkSettings::default().with_batch_size(Some(512));
        assert_eq!(
            statements.state_path(PATH, &[OTHER, KEYED], batch, PathTasks::default()),
            Ok(())
        );
        let rows = [
            (EndpointAt::Dial(0), PLAIN),
            (EndpointAt::Dial(1), KEYED),
            (EndpointAt::Dial(2), DIAL),
            (EndpointAt::Listen(0), KEYED),
            (EndpointAt::Group(0), LISTEN),
        ];
        let held = statements
            .bind(rows.into_iter())
            .expect("the heap has room");
        let bundled = lease_of(800).with_batch_size(Some(512));
        for (at, read) in [
            (EndpointAt::Dial(0), lease_of(700)),
            (EndpointAt::Dial(1), bundled),
            (EndpointAt::Dial(2), LinkSettings::default()),
            (EndpointAt::Listen(0), bundled),
            (EndpointAt::Group(0), LinkSettings::default()),
        ] {
            assert_eq!(held.of(Some(at)), read, "{at:?}");
        }
        let paths: Vec<_> = held.paths().map(RowPath::members).collect();
        assert_eq!(paths, [[EndpointAt::Dial(1), EndpointAt::Listen(0)]]);
        assert_eq!(held.paths().next().map(RowPath::name), Some(PATH));
        assert_eq!(
            LinkStatements::new().bind(rows.into_iter()),
            Ok(RowStatements::new())
        );
    }

    /// A dispatch task's lane takes the bounds and the answer its path states, and a path refuses
    /// them where it asks no dispatch task, or more events than the build's slots. Turned red by a
    /// lane member taken on a path with no dispatch task, a bound past the slots taken, or a
    /// refusal that changes what is held.
    #[test]
    fn a_dispatch_lane_states_its_bounds_and_answer_only_with_its_task() {
        let mut statements = LinkStatements::new();
        let lane = PathTasks {
            receive: true,
            dispatch_bytes: NonZeroUsize::new(4096),
            dispatch_events: NonZeroUsize::new(2),
            dispatch_callbacks: NonZeroUsize::new(1),
            dispatch_overload: SubscriberOverload::Reject,
            ..PathTasks::NONE
        };
        assert_eq!(
            statements.state_path(PATH, &[LISTEN], LinkSettings::default(), lane),
            Ok(())
        );
        assert_eq!(statements.path(PATH).map(LinkPath::tasks), Some(lane));
        let before = statements.clone();
        let no_task = PathTasks {
            receive: true,
            ..PathTasks::NONE
        };
        for unasked in [
            PathTasks {
                dispatch_events: NonZeroUsize::new(1),
                ..no_task
            },
            PathTasks {
                dispatch_callbacks: NonZeroUsize::new(1),
                ..no_task
            },
            PathTasks {
                dispatch_overload: SubscriberOverload::KeepLatest,
                ..no_task
            },
        ] {
            assert_eq!(
                statements.state_path("other", &[DIAL], LinkSettings::default(), unasked),
                Err(PathRefused::DispatchLaneUnasked),
                "{unasked:?}"
            );
            assert_eq!(statements, before);
        }
        let past = PathTasks {
            dispatch_events: NonZeroUsize::new(crate::caps::DELIVERY_LANE_EVENTS + 1),
            ..lane
        };
        assert_eq!(
            statements.state_path("other", &[DIAL], LinkSettings::default(), past),
            Err(PathRefused::DispatchEventsPastSlots)
        );
        assert_eq!(statements, before);
        let at_slots = PathTasks {
            dispatch_events: NonZeroUsize::new(crate::caps::DELIVERY_LANE_EVENTS),
            ..lane
        };
        assert_eq!(
            statements.state_path("other", &[DIAL], LinkSettings::default(), at_slots),
            Ok(()),
            "a lane of every slot the build sizes"
        );
        assert_eq!(PathTasks::default(), PathTasks::NONE);
        assert_eq!(
            PathTasks::NONE.dispatch_overload,
            SubscriberOverload::Block,
            "a lane holds what it has no room for unless its path states otherwise"
        );
    }

    /// Each fault of a path is refused by its reason and leaves the statements as they were; a
    /// path stated again under its name replaces it whole. Turned red by a check dropped, or a
    /// refused path that changes what is held.
    #[test]
    fn a_path_is_refused_for_each_fault_and_replaced_whole() {
        let mut statements = LinkStatements::new();
        let tasks = PathTasks {
            receive: true,
            ..PathTasks::default()
        };
        assert_eq!(
            statements.state_path(PATH, &[DIAL], lease_of(2_000), tasks),
            Ok(())
        );
        let before = statements.clone();
        let long = "p".repeat(PATH_NAME_MAX + 1);
        let at_most = "p".repeat(PATH_NAME_MAX);
        let refusals: [(&str, &[&str], LinkSettings, PathRefused); 9] = [
            ("", &[LISTEN], LinkSettings::default(), PathRefused::Name),
            (&long, &[LISTEN], LinkSettings::default(), PathRefused::Name),
            ("a/b", &[LISTEN], LinkSettings::default(), PathRefused::Name),
            (
                "a\0b",
                &[LISTEN],
                LinkSettings::default(),
                PathRefused::Name,
            ),
            (
                "read",
                &[LISTEN],
                LinkSettings::default(),
                PathRefused::Name,
            ),
            ("slow", &[], LinkSettings::default(), PathRefused::NoMembers),
            (
                "slow",
                &[LISTEN, LISTEN],
                LinkSettings::default(),
                PathRefused::Member,
            ),
            ("slow", &[""], LinkSettings::default(), PathRefused::Member),
            (
                "slow",
                &[LISTEN, DIAL],
                LinkSettings::default(),
                PathRefused::MemberOfAnother,
            ),
        ];
        for (name, members, settings, refused) in refusals {
            assert_eq!(
                statements.state_path(name, members, settings, PathTasks::default()),
                Err(refused),
                "{name:?} of {members:?}"
            );
            assert_eq!(statements, before, "{name:?} left the statements");
        }
        assert_eq!(
            statements.state_path("slow", &[LISTEN], lease_of(0), PathTasks::default()),
            Err(PathRefused::Settings(LinkSettingsRefused::Zero(
                LinkMember::Lease
            )))
        );
        assert_eq!(statements, before);
        // A dispatch task holds back the path's own read, so the path asks one.
        let dispatch = PathTasks {
            dispatch_bytes: NonZeroUsize::new(4096),
            ..PathTasks::default()
        };
        assert_eq!(
            statements.state_path("slow", &[LISTEN], LinkSettings::default(), dispatch),
            Err(PathRefused::UnreadDispatch)
        );
        assert_eq!(statements, before);
        assert_eq!(
            statements.state_path(
                "slow",
                &[LISTEN],
                LinkSettings::default(),
                PathTasks {
                    receive: true,
                    ..dispatch
                }
            ),
            Ok(()),
            "a dispatch task beside the path's receive task"
        );
        statements = before.clone();
        assert_eq!(
            statements.state_path(&at_most, &[LISTEN], LinkSettings::default(), tasks),
            Ok(()),
            "a name of the longest length is a name"
        );
        // Stated again, the path keeps its place and takes the new members, statement and tasks.
        assert_eq!(
            statements.state_path(PATH, &[DIAL, OTHER], lease_of(700), PathTasks::default()),
            Ok(())
        );
        let held = statements.path(PATH).expect("still stated");
        assert_eq!(held.members(), [DIAL, OTHER]);
        assert_eq!(held.settings(), lease_of(700));
        assert_eq!(held.tasks(), PathTasks::default());
        assert_eq!(statements.paths().next().map(LinkPath::name), Some(PATH));
    }

    /// A path runs a task apart when it states any. Turned red by a task the check forgets.
    #[test]
    fn a_path_runs_tasks_only_where_it_states_one() {
        assert!(!PathTasks::default().any());
        for tasks in [
            PathTasks {
                receive: true,
                ..PathTasks::default()
            },
            PathTasks {
                lease_apart: true,
                ..PathTasks::default()
            },
            PathTasks {
                dispatch_bytes: NonZeroUsize::new(4096),
                ..PathTasks::default()
            },
        ] {
            assert!(tasks.any(), "{tasks:?}");
        }
    }

    /// A node's width and batch, judged against the session's alone, are read no wider than the
    /// endpoint's a link to it is dialled to, while its other members win as an inner layer's do;
    /// the answers a taken link holds read each node's statement by its zid. Turned red by a node's
    /// batch read past its endpoint's, or a narrower node's read as the endpoint's.
    #[test]
    fn a_nodes_width_and_batch_are_no_wider_than_its_endpoints() {
        let node = width_of(SnResolution::Bits32)
            .with_batch_size(Some(1024))
            .with_lease_ms(Some(700));
        let narrow = width_of(SnResolution::Bits16)
            .with_batch_size(Some(512))
            .with_lease_ms(Some(5_000));
        assert_eq!(
            node.narrowed_within(&narrow),
            width_of(SnResolution::Bits16)
                .with_batch_size(Some(512))
                .with_lease_ms(Some(700))
        );
        let wide = width_of(SnResolution::Bits64).with_batch_size(Some(2048));
        assert_eq!(node.narrowed_within(&wide), node, "the narrower node's");
        assert_eq!(
            node.narrowed_within(&LinkSettings::default()),
            node,
            "an endpoint that states neither"
        );
        let mut statements = LinkStatements::new();
        let paced = lease_of(700).with_batch_size(Some(1024));
        assert_eq!(statements.state_node(&NODE, paced), Ok(()));
        assert_eq!(
            statements.state(DIAL, LinkSettings::default().with_batch_size(Some(256))),
            Ok(())
        );
        assert_eq!(
            bound(&statements).of_node(Some(AT_DIAL), &NODE),
            lease_of(700).with_batch_size(Some(256))
        );
        let answers = bound(&statements)
            .node_answers()
            .expect("the heap has room");
        assert!(!answers.is_empty());
        assert_eq!(
            answers.of(&NODE_PADDED),
            Some(paced),
            "one node, two spellings"
        );
        assert_eq!(answers.of(&[0xa2]), None);
        assert!(RowStatements::new()
            .node_answers()
            .expect("nothing to copy")
            .is_empty());
    }

    /// The zid of the node the tests state for, and the same node spelt to sixteen bytes.
    const NODE: [u8; 2] = [0xa1, 0x07];
    const NODE_PADDED: [u8; 16] = [0xa1, 0x07, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    /// A node's statement is a link's with no carrier, named by a zid however it is spelt, and read
    /// inside the endpoint's; a zid that names no node is refused. Turned red by a carrier or a
    /// group's member admitted for a node, by a lookup that compares the bytes as spelt, or by a
    /// node's statement read outside its endpoint's.
    #[test]
    fn a_nodes_statement_is_a_links_read_inside_its_endpoints() {
        let mut statements = LinkStatements::new();
        assert!(!bound(&statements).states_nodes());
        for (settings, member) in [
            (
                LinkSettings::default().with_carrier(LinkCarrier::System),
                LinkMember::Carrier,
            ),
            (
                LinkSettings::default().with_join_interval_ms(Some(500)),
                LinkMember::JoinInterval,
            ),
            (
                LinkSettings::default().with_max_members(Some(3)),
                LinkMember::Members,
            ),
        ] {
            assert_eq!(
                statements.state_node(&NODE, settings),
                Err(LinkSettingsRefused::NotOfItsKind(member))
            );
        }
        for zid in [&[][..], &[0, 0][..], &[1; 17][..]] {
            assert_eq!(
                statements.state_node(zid, LinkSettings::default()),
                Err(LinkSettingsRefused::NoNode),
                "{zid:?}"
            );
        }
        assert!(statements.is_empty(), "every refusal left nothing");
        let node = lease_of(1_200).with_keep_alive(Some(2));
        assert_eq!(statements.state_node(&NODE, node), Ok(()));
        assert!(bound(&statements).states_nodes());
        assert_eq!(
            statements.node(&NODE_PADDED),
            Some(node),
            "one node, two spellings"
        );
        assert_eq!(statements.node(&[0xa2]), None);
        assert_eq!(statements.state(DIAL, lease_of(5_000)), Ok(()));
        assert_eq!(
            statements.state(DIAL, lease_of(5_000).with_handshake_ms(Some(700))),
            Ok(())
        );
        assert_eq!(
            bound(&statements).of_node(Some(AT_DIAL), &NODE),
            node.with_handshake_ms(Some(700))
        );
        assert_eq!(bound(&statements).of_node(Some(AT_LISTEN), &NODE), node);
        assert_eq!(
            bound(&statements).of_node(Some(AT_DIAL), &[0xa2]),
            bound(&statements).of(Some(AT_DIAL))
        );
        assert_eq!(
            bound(&statements).of_node(None, &[0xa2]),
            LinkSettings::default()
        );
        // Stated again, the node's statement is replaced whole.
        assert_eq!(statements.state_node(&NODE_PADDED, lease_of(900)), Ok(()));
        assert_eq!(statements.node(&NODE), Some(lease_of(900)));
    }

    /// A node's statement is judged against the session's links' layer at the open, the refusal
    /// naming the node. Turned red by nodes left unjudged.
    #[test]
    fn the_open_judges_a_nodes_statement_against_the_sessions_links() {
        let mut statements = LinkStatements::new();
        let wide = LinkSettings::default().with_batch_size(Some(BATCH + 1));
        assert_eq!(statements.state_node(&NODE, wide), Ok(()));
        assert_eq!(
            bound(&statements).admit_under(|_| link_under(SnResolution::Bits32)),
            Err((
                StatedFor::Node(NODE_PADDED),
                LinkSettingsRefused::PastOuter {
                    member: LinkMember::Batch,
                    stated: u64::from(BATCH + 1),
                    outer: u64::from(BATCH),
                }
            ))
        );
    }
}
