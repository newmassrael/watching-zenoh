// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311in carry\[3\] — the MCU-profile live reassembly seam.
//!
//! This is the MCU sibling of the AP host's reassembly drive (the
//! `wz-runtime-tokio::session_glue::TokioReassembly`). It binds the engine-free
//! [`ReassemblyDispatcher`] to the MCU machine's pool policy — sourced
//! from the SCE-codegen'd buffer-pool constants whose SSOT is
//! `sources/network/reassembly_pool_mcu.scxml` (carry \[0\] established the
//! same pattern for the AP profile).
//!
//! ## What "drives" the dispatcher
//!
//! The dispatcher is the consumer: [`ReassemblyDispatcher::ingest`] takes
//! one decoded `T_MID_FRAGMENT` and [`ReassemblyDispatcher::sweep`]
//! reclaims deadline-elapsed chains. This module supplies the typed
//! constructor [`mcu_reassembly`] (MCU dims + config from the scxml) and
//! re-exports the driving types, so the MCU main loop owns one dispatcher
//! and drives it:
//!
//! ```ignore
//! // `policy`: the session's snapshot (`SessionInitParams::policy`).
//! let mut reasm = wz_runtime_coop::reassembly_rx::mcu_reassembly(&policy);
//! // on each decoded inbound fragment (zid from the established session;
//! // sn_mask = the session's negotiated SN ring, `negotiated_sn_mask()`):
//! reasm.ingest(frag, sn_mask, now_ms, |msg| { /* re-parse + dispatch */ });
//! // once per tick, with the hardware monotonic clock:
//! reasm.sweep(now_ms);
//! ```
//!
//! ## No-alloc + MCU-resident
//!
//! The dispatcher stages each chain into an inline [`BoundedVec`], so
//! this seam composes on the no-alloc MCU profile (default features, no
//! `alloc`) — the same profile Layer G.9 proves the seam cross-compiles
//! under. The no_std `ReassemblyDispatcher<4, 4096>` is ~22 KiB
//! (vendor/sce 4ec1aa642 elided the inline W3C event metadata, and the
//! slot machine's events carry no payload), so a `static` instance fits the
//! MCU's 128 KiB SRAM region.
//!
//! `now_ms` is a caller parameter (not read from a
//! `time::ClockSource`) so the seam needs no executor / timer:
//! the no-alloc main loop supplies the monotonic clock from its SysTick /
//! RTC read, mirroring how the dispatcher itself takes `now_ms`. The
//! `alloc`-profile auto-sweep (a timer task on the `executor`)
//! lands with the MCU session drive loop.
//!
//! [`ReassemblyDispatcher`]: wz_session_core::reassembly_dispatch::ReassemblyDispatcher
//! [`BoundedVec`]: wz_session_core::bounded::BoundedVec

use core::cell::Cell;
use wz_session_core::bounded::Lent;
#[cfg(feature = "alloc")]
use wz_session_core::bounded::OnUse;
#[cfg(feature = "alloc")]
use wz_session_core::byte_cells::HeapByteCells;
use wz_session_core::byte_cells::{CellFlag, LentByteCells};
use wz_session_core::caps;
#[cfg(feature = "alloc")]
use wz_session_core::chain_staging::OwnStaging;
use wz_session_core::chain_staging::{ChainStaging, LentStaging, ReclaimsChains};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::reassembly_dispatch::{
    ChainPeers, FirstAfterGap, PoolOverflow, ReassemblyConfig, ReassemblyDispatcher,
};
use wz_session_core::sn::PEER_CHANNELS;

// Re-export the types the MCU loop needs to drive the dispatcher, so a
// consumer reaches them through the seam without naming wz-session-core
// directly (symmetric with how the AP host re-exports its reassembly
// surface through wz-runtime-tokio).
pub use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome};

/// MCU reassembly slot count — the dispatcher const generic, from the
/// SCE-codegen'd buffer-pool SSOT ([`crate::reassembly_pool_mcu`]).
pub const MCU_REASSEMBLY_SLOTS: usize = crate::reassembly_pool_mcu::SLOT_COUNT;

/// MCU reassembly per-slot byte cap — the dispatcher const generic, from
/// the same SCE-codegen'd buffer-pool SSOT.
pub const MCU_REASSEMBLY_SLOT_SIZE: usize = crate::reassembly_pool_mcu::SLOT_SIZE;

/// The MCU profile's reassembly Router type. The no-alloc backing keeps
/// each chain's staging buffer inline (`BoundedVec<u8, SLOT_SIZE>`);
/// `MCU_REASSEMBLY_SLOT_SIZE` is the per-chain cap the dispatcher
/// enforces, so reassembly is genuinely bounded on the MCU profile.
pub type CoopReassembly = ReassemblyDispatcher<MCU_REASSEMBLY_SLOTS, MCU_REASSEMBLY_SLOT_SIZE>;

/// Reassembly config (`per_peer_quota` / `reassembly_timeout_ms`) from
/// the MCU buffer-pool SSOT. The emit types them as `u32`;
/// [`ReassemblyConfig`] takes `u16` / `u64`, so the two widening casts
/// are the only adaptation. What a full pool does is the
/// `reassembly-pool-overflow` policy of `policy`, the snapshot of the session
/// that reassembles, and what a First after a gap does its
/// `fragment-first-after-gap`.
pub fn mcu_reassembly_config(policy: &SessionPolicy) -> ReassemblyConfig {
    ReassemblyConfig::new(
        crate::reassembly_pool_mcu::PER_PEER_QUOTA as u16,
        crate::reassembly_pool_mcu::REASSEMBLY_TIMEOUT_MS as u64,
    )
    .with_pool_overflow(PoolOverflow::of_policy(policy.reassembly_pool_overflow()))
    .with_first_after_gap(FirstAfterGap::of_policy(policy.fragment_first_after_gap()))
}

/// Construct the MCU reassembly Router with the deploy-sourced MCU pool
/// dims + config, for the session whose snapshot is `policy`. The MCU main
/// loop owns the returned dispatcher and drives it via
/// [`ReassemblyDispatcher::ingest`] / [`ReassemblyDispatcher::sweep`] (see the
/// module docs).
pub fn mcu_reassembly(policy: &SessionPolicy) -> CoopReassembly {
    CoopReassembly::new(mcu_reassembly_config(policy))
}

/// [`mcu_reassembly`] built in `place` and lent back: the Router a session that keeps it in a
/// longer-lived place (a group's) makes there, so its slot machines never pass through the stack
/// of the call that builds the session. `place` is overwritten without dropping what it held.
pub fn mcu_reassembly_in<'a>(
    place: &'a mut core::mem::MaybeUninit<CoopReassembly>,
    policy: &SessionPolicy,
) -> &'a mut CoopReassembly {
    CoopReassembly::init_in(
        place,
        mcu_reassembly_config(policy),
        wz_session_core::chain_staging::BuildsOwnStorage::new(),
    )
}

/// How many chains of one link's receive are staged at once in buffers its session lent:
/// the chains the per-peer quota admits, since a unicast link carries one peer. It is also how many
/// buffers the session's one table holds, which its links share, each claimed when a chain's first
/// fragment arrives: one for each reliability a peer has a chain open in, as zenoh-pico keeps one
/// defragmentation buffer for each (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
/// `_z_wbuf_t _dbuf_best_effort;`).
pub const LENT_CHAINS: usize = crate::reassembly_pool_mcu::PER_PEER_QUOTA as usize;

/// How many buffers a session's chain table needs for no chain its Router admits to be refused for
/// want of one: one for each chain its links stage at once ([`LENT_CHAINS`]) and one for the
/// rejoined message the session reads where it lies until its records are handed out, the buffer
/// kept out of the table meanwhile
/// ([`ChainStaging::keep`]). Without the one
/// more, a chain that starts while that buffer is kept would find none free and be refused, which
/// a chain whose message was read before its buffer went back is not. The session's one pool,
/// which all its faces' Routers share whatever their number, holds what the session's
/// `REASSEMBLY_CHAINS` states, whose default is this count, up to what its links claim at once
/// (`wz_session_core::chain_staging::ChainClaims`): a link that rejoins in its own buffers claims
/// one for each channel its peer numbers its fragments on (`PEER_CHANNELS`), and its message is read where that buffer holds it. A session that
/// states fewer has a chain refused and counted where this many would have rejoined it.
pub const SESSION_CHAIN_BUFFERS: usize = LENT_CHAINS + 1;

/// The staging of a Router whose chains lie in buffers a session's arena lent
/// ([`LentStaging`]), each claimed when its chain starts and at most the build's
/// `PICO_FRAG_MAX_BYTES` long.
pub type LentChains = LentStaging<MCU_REASSEMBLY_SLOTS, { caps::PICO_FRAG_MAX_BYTES }>;

/// The reassembly Router of a session whose chains stage into buffers its arena lent: the pool's
/// slots and config, the build's `PICO_FRAG_MAX_BYTES` as the slot's ceiling, and each chain bounded
/// by its buffer, which is as long as the value the session opened under.
pub type LentReassembly =
    ReassemblyDispatcher<MCU_REASSEMBLY_SLOTS, { caps::PICO_FRAG_MAX_BYTES }, LentChains>;

/// The Router of a session whose snapshot is `policy`, staging into `chains`.
pub fn lent_reassembly(policy: &SessionPolicy, chains: LentChains) -> LentReassembly {
    LentReassembly::with_staging(mcu_reassembly_config(policy), chains)
}

/// What [`lent_reassembly_in`] is made of, as a value: the maker a session's task holds until it
/// first runs (`session_drive::spawn_session_with_router`), named so the task is.
#[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
pub struct LentReassemblyMaker {
    /// The session's snapshot.
    pub policy: SessionPolicy,
    /// The buffers its chains stage into.
    pub chains: LentChains,
}

#[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
impl crate::session_drive::MakeRouter<LentReassembly> for LentReassemblyMaker {
    fn make_in(self, place: &mut core::mem::MaybeUninit<LentReassembly>) -> &mut LentReassembly {
        lent_reassembly_in(place, &self.policy, self.chains)
    }
}

/// The chain slots of a session's one Router, which its links share: one for each buffer of the
/// session's chain table (`LENT_CHAINS`). A slot stages only into a buffer, so a slot past the
/// buffers would be memory no chain can use; zenoh-pico keeps a reliable and a best-effort
/// defragmentation buffer for each peer, taken when its first fragment comes
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`),
/// and the session keeps the pair, reserved when it opens, for its links together.
pub const SESSION_REASSEMBLY_SLOTS: usize = LENT_CHAINS;

/// The staging of a session's one Router: the session's chain table, each chain at most the
/// build's `PICO_FRAG_MAX_BYTES`, the buffer every chain is staged in, lent at the open or taken
/// at its first fragment, whatever the session's `transport/link/rx/max_message_size` lowers it
/// to. Only the build sizes that buffer, so the type is the one place that reads its bound.
/// `F` is the flag of the table, the one form the session's tables are lent in, and `SLOTS` the most
/// chains the stage holds: a Router's slots, or a link's own buffers (`PEER_CHANNELS`).
#[cfg(not(feature = "growing-chains"))]
pub type SessionChains<F = Cell<bool>, const SLOTS: usize = SESSION_REASSEMBLY_SLOTS> =
    LentStaging<SLOTS, { caps::PICO_FRAG_MAX_BYTES }, F>;

/// The staging of a session's one Router: the session's chain table, with no ceiling of the
/// build's, each chain's buffer growing as it is written, so the session's
/// `transport/link/rx/max_message_size` alone bounds it, as upstream's defragmentation buffer is
/// bounded (`io/zenoh-transport/src/common/defragmentation.rs` @ `if new_len > self.capacity {`).
#[cfg(feature = "growing-chains")]
pub type SessionChains<F = Cell<bool>, const SLOTS: usize = SESSION_REASSEMBLY_SLOTS> =
    LentStaging<SLOTS, { usize::MAX }, F>;

/// The longest chain a session's Routers and its faces' buffers stage: the ceiling of the
/// session's chain table ([`SessionChains`]).
pub const SESSION_CHAIN_CAP: usize = <SessionChains>::CHAIN_CAP;

/// The staging of a Router of a session whose tables take their memory on use: each chain a
/// buffer of the session's table of the allocator's buffers, taken at its first fragment and
/// given back when it ends, or, kept by its delivery, when the delivery lets it go.
#[cfg(feature = "alloc")]
pub type OwnSessionChains<F = Cell<bool>, const SLOTS: usize = SESSION_REASSEMBLY_SLOTS> =
    OwnStaging<SLOTS, SESSION_CHAIN_CAP, F>;

/// Where the chains of a session's Routers and of its links' own buffers take their buffers, as the storage policy of the
/// session's tables says: a table the open lent ([`Lent`]), whose buffers the session's Routers
/// share, or the allocator at each chain's first fragment (`OnUse`), counted against a table of
/// the same count, which the Routers share as they share a lent one. The session holds a
/// [`Self::Source`] and makes each Router's staging of it. `F` is the flag of a lent table, the
/// one form the session's tables are lent in, so a table of another form is not a source.
pub trait ChainStore<F: CellFlag = Cell<bool>> {
    /// What the session holds to make a Router's staging: a handle of the session's table, which
    /// each staging holds one of.
    type Source: 'static;
    /// A Router's staging.
    type Chains: ReclaimsChains<SESSION_REASSEMBLY_SLOTS, SESSION_CHAIN_CAP> + 'static;
    /// What a link's own buffers, or a group member's, are claimed of.
    type OwnChains: ReclaimsChains<PEER_CHANNELS, SESSION_CHAIN_CAP> + 'static;
    /// The staging of one Router, over `source`.
    fn chains(source: &Self::Source) -> Self::Chains;
    /// The staging of one link's own buffers, over `source`.
    fn own_chains(source: &Self::Source) -> Self::OwnChains;
    /// The staging the members of one group claim their buffers of, over `source`: at most `chains`
    /// among them all, each member's own bounded by its channels.
    fn member_chains(source: &Self::Source, chains: usize) -> Self::OwnChains;
}

/// The chain buffers of a table a session's arena lent, which its Routers share, and the most
/// chains one Router holds open at once in it.
pub struct LentChainTable<F: CellFlag = Cell<bool>> {
    cells: LentByteCells<F>,
    chains: usize,
}

// A handle of the table, copied as the table's own handle is, whatever its flag's form.
impl<F: CellFlag> Clone for LentChainTable<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: CellFlag> Copy for LentChainTable<F> {}

impl<F: CellFlag> LentChainTable<F> {
    /// The table `cells`, each Router holding at most `chains` chains open in it.
    pub const fn over(cells: LentByteCells<F>, chains: usize) -> Self {
        Self { cells, chains }
    }
}

impl<F: CellFlag> ChainStore<F> for Lent {
    type Source = LentChainTable<F>;
    type Chains = SessionChains<F>;
    type OwnChains = SessionChains<F, PEER_CHANNELS>;

    fn chains(source: &LentChainTable<F>) -> SessionChains<F> {
        SessionChains::over(&source.cells, source.chains)
    }

    fn own_chains(source: &LentChainTable<F>) -> SessionChains<F, PEER_CHANNELS> {
        SessionChains::over(&source.cells, source.chains)
    }

    fn member_chains(source: &LentChainTable<F>, chains: usize) -> SessionChains<F, PEER_CHANNELS> {
        SessionChains::shared(&source.cells, chains)
    }
}

/// The chain buffers of a session whose tables take their memory on use: a table of as many
/// buffers as a lent table would hold, each taken of the allocator as a chain starts, as long as
/// the session's bound on a rejoined message, which its Routers share, a message kept by its
/// delivery holding its buffer out of the table as a lent table's cell is held; and the most
/// chains one Router holds open at once.
#[cfg(feature = "alloc")]
#[derive(Debug)]
pub struct HeapChains<F: CellFlag = Cell<bool>> {
    cells: HeapByteCells<F>,
    chains: usize,
}

// A handle of the table, cloned as the table's own handle is, whatever its counts' form.
#[cfg(feature = "alloc")]
impl<F: CellFlag> Clone for HeapChains<F> {
    fn clone(&self) -> Self {
        Self {
            cells: self.cells.clone(),
            chains: self.chains,
        }
    }
}

#[cfg(feature = "alloc")]
impl<F: CellFlag> HeapChains<F> {
    /// A table of `buffers` buffers of `bytes`, each Router holding at most `chains` chains
    /// open in it; `None` where the allocator refuses the table's count. No buffer is taken now.
    pub fn try_sized(bytes: usize, buffers: usize, chains: usize) -> Option<Self> {
        Some(Self {
            cells: HeapByteCells::try_new(bytes, buffers)?,
            chains,
        })
    }

    /// A table of `buffers` buffers, each taken empty as its chain starts and grown as the chain
    /// is written, with no bound of its own: the Router's, the session's
    /// `transport/link/rx/max_message_size`, holds a chain. Each Router holds at most `chains`
    /// chains open; `None` where the allocator refuses the table's count.
    #[cfg(feature = "growing-chains")]
    pub fn try_growing(buffers: usize, chains: usize) -> Option<Self> {
        Some(Self {
            cells: HeapByteCells::try_growing(usize::MAX, buffers)?,
            chains,
        })
    }

    /// The length of each chain's buffer.
    pub fn bytes(&self) -> usize {
        self.cells.size()
    }

    /// How many buffers the session's chains and the messages kept hold at most.
    pub fn buffers(&self) -> usize {
        self.cells.capacity()
    }

    /// The most chains one Router holds open at once.
    pub const fn chains(&self) -> usize {
        self.chains
    }
}

// The table's counts are of the session's form, as a lent table's head is: the faces of one
// session stepped on several threads claim of it at once.
#[cfg(feature = "alloc")]
impl<F: CellFlag> ChainStore<F> for OnUse {
    type Source = HeapChains<F>;
    type Chains = OwnSessionChains<F>;
    type OwnChains = OwnSessionChains<F, PEER_CHANNELS>;

    fn chains(source: &HeapChains<F>) -> OwnSessionChains<F> {
        OwnSessionChains::over(&source.cells, source.chains)
    }

    fn own_chains(source: &HeapChains<F>) -> OwnSessionChains<F, PEER_CHANNELS> {
        OwnSessionChains::over(&source.cells, source.chains)
    }

    fn member_chains(source: &HeapChains<F>, chains: usize) -> OwnSessionChains<F, PEER_CHANNELS> {
        OwnSessionChains::shared(&source.cells, chains)
    }
}

// A Router of one link's peer (`OnePeer`) answers that peer's fragments as a Router of several
// peers does while the quota leaves the pool no fuller than its slots (`ChainPeers`): a full pool
// is then the peer at its quota, refused on the quota first under every overflow policy, so no
// policy's choice of a chain to end is ever asked. The session's slots, one for each chain the
// quota admits, make it so for every Router a session builds, whoever chooses its peers.
const _: () =
    assert!(crate::reassembly_pool_mcu::PER_PEER_QUOTA as usize <= SESSION_REASSEMBLY_SLOTS);

/// A Router of a session's links, staging in `S` (the session's chain table, or each chain's own
/// buffer, as its [`ChainStore`] says), whose chains are those of the peers `P` says
/// (`ChainPeers`): the peers of the several links that share it, each chain keyed by its peer, or
/// the one peer of the one link it serves, keyed by its channel alone. Which it is follows from how
/// the engine composes its links, so the engine names it.
pub type SessionReassembly<P, S = SessionChains> =
    ReassemblyDispatcher<SESSION_REASSEMBLY_SLOTS, SESSION_CHAIN_CAP, S, P>;

/// A link's own buffers of a session, one for each reliability of each conduit
/// (`wz_session_core::face_rejoin::PeerRejoin`), claimed of the session's chain buffers `S` (the
/// session's chain table, or each chain's own buffer, as its [`ChainStore`] says): what a link's
/// receive rejoins its messages in where its engine names no Router, as zenoh-pico rejoins a peer's
/// messages in a buffer for each reliability.
#[cfg(any(feature = "alloc", feature = "session-slot"))]
pub type SessionFaceRejoin<S = SessionChains<Cell<bool>, PEER_CHANNELS>> =
    wz_session_core::face_rejoin::FaceRejoin<PEER_CHANNELS, SESSION_CHAIN_CAP, S>;

/// What the members of a session's group claim their buffers of, the session's chain buffers `S`,
/// the buffers themselves, each member's its own, lying in the member's row of the group's member
/// table ([`SessionMemberRow`]): what a group's read rejoins its members' messages in where its
/// engine names no Router, as each of zenoh-pico's member entries holds a buffer for each
/// reliability.
#[cfg(any(feature = "alloc", feature = "session-slot"))]
pub type SessionMemberRejoin<S = SessionChains<Cell<bool>, PEER_CHANNELS>> =
    wz_session_core::face_rejoin::MemberRejoin<PEER_CHANNELS, SESSION_CHAIN_CAP, S>;

/// A row of a group's member table whose member's gates are kept in `W`, which holds its
/// member's own buffers, claimed of what a [`SessionMemberRejoin`] over the same `S` stages in,
/// whose told column is `T` (`wz_session_core::member_row::MemberTold`), and which a member met at
/// another address keeps where `TAKES_OVER` (`wz_session_core::member_row::MemberRow`).
#[cfg(any(feature = "alloc", feature = "session-slot"))]
pub type SessionMemberRow<
    W,
    S = SessionChains<Cell<bool>, PEER_CHANNELS>,
    T = (),
    const TAKES_OVER: bool = false,
> = wz_session_core::member_row::RowWithChains<
    W,
    wz_session_core::face_rejoin::PeerRejoin<
        <S as ChainStaging<PEER_CHANNELS, SESSION_CHAIN_CAP>>::Chain,
    >,
    T,
    TAKES_OVER,
>;

/// The Router of a session whose snapshot is `policy`, staging into `chains`, holding the chains
/// of the peers `P` says. Its owner lends it to the receives of the links it serves for the length
/// of each step (`wz_session_core::unicast_rx::RouterLend`).
pub fn session_reassembly<P, S>(policy: &SessionPolicy, chains: S) -> SessionReassembly<P, S>
where
    P: ChainPeers,
    S: ChainStaging<SESSION_REASSEMBLY_SLOTS, SESSION_CHAIN_CAP>,
{
    SessionReassembly::<P, S>::with_staging(session_reassembly_config(policy), chains)
}

/// The config of a session's Router: the MCU pool's, a best-effort chain ended at its deadline
/// and a reliable one at its last fragment, a gap, its sender's stop fragment or its link's end
/// alone (`ReassemblyConfig::untimed_reliable`): its sender was answered that the message left,
/// and its next fragment may wait behind a slow read of its face for longer than the window.
#[cfg(not(feature = "growing-chains"))]
fn session_reassembly_config(policy: &SessionPolicy) -> ReassemblyConfig {
    mcu_reassembly_config(policy).with_untimed_reliable(true)
}

/// The config of a session's Router where chains grow to the session's bound: the MCU pool's
/// quota and overflow, and no deadline, as upstream's defragmentation buffer keeps a chain until
/// its next fragment, a gap in its sequence or the link's end ends it
/// (`io/zenoh-transport/src/common/defragmentation.rs` @ `if sn != self.sn.get() {`): a chain of a
/// message of mebibytes is not ended for the time its fragments take to cross.
#[cfg(feature = "growing-chains")]
fn session_reassembly_config(policy: &SessionPolicy) -> ReassemblyConfig {
    let mut config = mcu_reassembly_config(policy);
    config.reassembly_timeout_ms = u64::MAX;
    config
}

/// [`lent_reassembly`] built in `place` and lent back: the Router a session's pump holds, made in
/// the pump's own field (`SessionPump::with_router_in`), so its kilobytes never pass through the
/// stack of the call that opens the session.
pub fn lent_reassembly_in<'a>(
    place: &'a mut core::mem::MaybeUninit<LentReassembly>,
    policy: &SessionPolicy,
    chains: LentChains,
) -> &'a mut LentReassembly {
    LentReassembly::init_in(place, mcu_reassembly_config(policy), chains)
}

// One name a re-export: a single-name `pub use` is a path the feature diagnostic's derivation
// names and probes, where a brace group is not.
#[cfg(feature = "reassembly-slots")]
pub use in_place::in_place_reassembly;
#[cfg(feature = "reassembly-slots")]
pub use in_place::ArenaChain;
#[cfg(feature = "reassembly-slots")]
pub use in_place::InPlaceReassembly;
#[cfg(feature = "reassembly-slots")]
pub use in_place::PoolStorage;
#[cfg(feature = "reassembly-slots")]
pub use in_place::ReassemblyArena;

/// ARCHITECTURE section 9.3 on the MCU: reassembly staged into the slots of
/// the SCE-generated `reassembly_pool_mcu` table, so a fragment's payload is
/// copied once, from where its unit lies into its chain's slot, and the
/// completed message is read in that slot.
///
/// The table is not a hidden static. A static would make it one per IMAGE, and
/// a program can run two sessions (a client session beside a group session,
/// or two clients), each of which needs a table of its own; the emit says as
/// much (`crate::reassembly_pool_mcu::SECTION`: placing it is a different
/// author API, a singleton). So the arena is a VALUE owned by the session that
/// stages into it, built over storage handed to it: the image's own placed
/// table ([`PoolStorage::Static`]) or one the arena owns on the heap
/// (`PoolStorage::try_owned`, absent under `session-slot`), allocated once when the
/// session is built.
///
/// The slot lifecycle is the generated one, walked by its own edges and
/// nothing else: a chain's slot is taken `free -> cpu-mut`
/// (`pool_acquire_for_encode`), written and read through the handle, and given
/// back `cpu-mut -> free` (`pool_return`) when the chain completes, aborts or
/// times out. The handle IS the reservation, and its type makes the illegal
/// orders a compile error.
///
/// A completed chain is delivered BORROWED, for the synchronous dispatch: the
/// slot goes home as the delivery call returns, so nothing decoded out of it
/// may be kept (a consumer that keeps something copies it, as the subscriber
/// sample does). The MCU profile has no shared-bytes storage to lend it as.
#[cfg(feature = "reassembly-slots")]
mod in_place {
    #[cfg(not(feature = "session-slot"))]
    use wz_heap::Block;

    use wz_session_core::chain_staging::{ChainStaging, StagingError};
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::reassembly_dispatch::ReassemblyDispatcher;

    use super::{mcu_reassembly_config, MCU_REASSEMBLY_SLOTS, MCU_REASSEMBLY_SLOT_SIZE};
    use crate::reassembly_pool_mcu::{
        CpuMut, ReassemblyPoolMcu, Slot, SlotState, SLOT_COUNT, SLOT_SIZE,
    };

    // The arena serves the pool's own dims and nothing else.
    const _: () = assert!(MCU_REASSEMBLY_SLOTS == SLOT_COUNT);
    const _: () = assert!(MCU_REASSEMBLY_SLOT_SIZE == SLOT_SIZE);

    /// Where an arena's slot table lives. Handed to [`ReassemblyArena::new`];
    /// the table must have every slot free.
    pub enum PoolStorage {
        /// A table the image placed and gives this arena for good, in the
        /// section its memory map names. One per session: two sessions take
        /// two tables.
        Static(&'static mut ReassemblyPoolMcu),
        /// A table this arena owns on the heap. [`PoolStorage::try_owned`] builds
        /// one. Absent under `session-slot`: a session in a slot has a table in
        /// its pump's cell, never one it allocates.
        #[cfg(not(feature = "session-slot"))]
        Owned(Block<ReassemblyPoolMcu>),
    }

    impl PoolStorage {
        /// A table of its own, every slot free, written in place into `place`: what
        /// a pump in a cell of a `PumpSlots` table stages into under `session-slot`.
        ///
        /// All-zero IS the table's initial value (the storage is bytes, and
        /// `SlotState::Free` is the explicit discriminant `0`), so the cell is
        /// zeroed where it lies and nothing is built on the stack, which a 16 KiB
        /// table built by value would be. The assertion re-establishes it against
        /// the table that results.
        #[cfg(feature = "session-slot")]
        pub fn zeroed_in(place: &'static mut core::mem::MaybeUninit<ReassemblyPoolMcu>) -> Self {
            // SAFETY: `place` is valid for a write of one table, and the all-zero
            // pattern is a valid table (the assertion below is the witness for the
            // one thing that could make it not be).
            let pool = unsafe {
                core::ptr::write_bytes(place.as_mut_ptr(), 0, 1);
                place.assume_init_mut()
            };
            assert_eq!(
                pool.free_count(),
                SLOT_COUNT,
                "the zero pattern is no longer the pool's initial state: the emit's \
                 SlotState discriminants moved and PoolStorage::zeroed_in must be rewritten"
            );
            Self::Static(pool)
        }

        /// A table of its own, every slot free, allocated once here and never
        /// again: what a session that is handed nothing stages into; `None` when
        /// the heap has no room for it.
        ///
        /// Built IN the heap allocation, never on the stack: the emit's
        /// `ReassemblyPoolMcu::new` returns the table BY VALUE (16 KiB of
        /// slots), which a debug build would put on the stack before the
        /// allocation exists, as the AP pool's twin measured
        /// (`wz-runtime-tokio`'s reassembly arena). The block is zeroed in
        /// place instead, and all-zero IS `new`'s value: the storage is bytes,
        /// and `SlotState::Free` is the explicit discriminant `0`. The
        /// assertion re-establishes that against the built table.
        #[cfg(not(feature = "session-slot"))]
        pub fn try_owned() -> Option<Self> {
            // SAFETY: the all-zero pattern is a valid table (above), which the
            // assertion below reads back.
            let pool = unsafe { Block::<ReassemblyPoolMcu>::try_zeroed() }?;
            assert_eq!(
                pool.free_count(),
                SLOT_COUNT,
                "the zero pattern is no longer the pool's initial state: the emit's \
                 SlotState discriminants moved and PoolStorage::try_owned must be rewritten"
            );
            Some(Self::Owned(pool))
        }

        fn pool(&self) -> &ReassemblyPoolMcu {
            match self {
                Self::Static(pool) => pool,
                #[cfg(not(feature = "session-slot"))]
                Self::Owned(pool) => pool,
            }
        }

        fn pool_mut(&mut self) -> &mut ReassemblyPoolMcu {
            match self {
                Self::Static(pool) => pool,
                #[cfg(not(feature = "session-slot"))]
                Self::Owned(pool) => pool,
            }
        }
    }

    /// One chain's reservation: its slot's handle and how much of the slot is
    /// written.
    pub struct ArenaChain {
        slot: Slot<CpuMut>,
        len: usize,
        /// Bytes lent by the latest [`ChainStaging::buf`] and not yet resolved
        /// by [`ChainStaging::commit`]; bookkeeping, since the slot is already
        /// full width.
        reserved: usize,
    }

    impl ArenaChain {
        /// The pool index of this chain's slot.
        pub fn slot_idx(&self) -> usize {
            self.slot.idx()
        }
    }

    /// The MCU reassembly arena over a `reassembly_pool_mcu` table. See the
    /// module documentation.
    pub struct ReassemblyArena {
        storage: PoolStorage,
    }

    impl ReassemblyArena {
        /// An arena over `storage`, whose every slot must be free: a table with
        /// a slot already out would serve fewer chains than the Router counts
        /// on, so a table that is not empty is refused here, where the image
        /// sees it, and not by a chain refused later.
        pub fn new(storage: PoolStorage) -> Self {
            assert_eq!(
                storage.pool().free_count(),
                SLOT_COUNT,
                "a reassembly table handed to an arena must have every slot free"
            );
            Self { storage }
        }

        /// Slots on the generated pool's freelist: the lifecycle's own answer.
        pub fn free_count(&self) -> usize {
            self.storage.pool().free_count()
        }

        /// The lifecycle state the generated pool records for slot `idx`.
        pub fn slot_state(&self, idx: usize) -> Option<SlotState> {
            self.storage.pool().slot_state(idx)
        }

        /// Which slot of this arena's table an address lies inside, if any: the
        /// witness that bytes handed up are a slot and not a copy of it.
        ///
        /// The table's slots are its first field (`#[repr(C)]`), so they start
        /// at the table's own address; the candidate slot's base is then
        /// confirmed by the pool's `slot_index_of_ptr`, which resolves only an
        /// exact slot base, so the answer is the pool's and not this
        /// arithmetic's.
        pub fn slot_of(&self, addr: *const u8) -> Option<usize> {
            let pool = self.storage.pool();
            let start = pool as *const ReassemblyPoolMcu as usize;
            let offset = (addr as usize).checked_sub(start)?;
            let idx = offset.checked_div(SLOT_SIZE)?;
            if idx >= SLOT_COUNT {
                return None;
            }
            let base = idx
                .checked_mul(SLOT_SIZE)
                .and_then(|at| start.checked_add(at))? as *const u8;
            (pool.slot_index_of_ptr(base) == Some(idx)).then_some(idx)
        }
    }

    impl ChainStaging<MCU_REASSEMBLY_SLOTS, MCU_REASSEMBLY_SLOT_SIZE> for ReassemblyArena {
        type Chain = ArenaChain;
        type Flag = core::cell::Cell<bool>;

        fn acquire(&mut self) -> Option<ArenaChain> {
            let slot = self.storage.pool_mut().pool_acquire_for_encode()?;
            Some(ArenaChain {
                slot,
                len: 0,
                reserved: 0,
            })
        }

        fn release(&mut self, chain: ArenaChain) {
            chain.slot.pool_return(self.storage.pool_mut());
        }

        fn append(&mut self, chain: &mut ArenaChain, payload: &[u8]) -> Result<(), StagingError> {
            let end = chain
                .len
                .checked_add(payload.len())
                .filter(|end| *end <= MCU_REASSEMBLY_SLOT_SIZE)
                .ok_or(StagingError::ChainCapExceeded)?;
            chain
                .slot
                .write(self.storage.pool_mut())
                .get_mut(chain.len..end)
                .ok_or(StagingError::ChainCapExceeded)?
                .copy_from_slice(payload);
            chain.len = end;
            Ok(())
        }

        fn bytes<'a>(&'a self, chain: &'a ArenaChain) -> &'a [u8] {
            chain
                .slot
                .read(self.storage.pool())
                .get(..chain.len)
                .unwrap_or(&[])
        }

        fn buf<'a>(
            &'a mut self,
            chain: &'a mut ArenaChain,
            want: usize,
        ) -> Result<&'a mut [u8], StagingError> {
            let start = chain.len;
            let end = start
                .checked_add(want)
                .filter(|end| *end <= MCU_REASSEMBLY_SLOT_SIZE)
                .ok_or(StagingError::ChainCapExceeded)?;
            chain.reserved = want;
            chain
                .slot
                .write(self.storage.pool_mut())
                .get_mut(start..end)
                .ok_or(StagingError::ChainCapExceeded)
        }

        fn commit(&mut self, chain: &mut ArenaChain, filled: usize) -> Result<(), StagingError> {
            if filled > chain.reserved {
                return Err(StagingError::ChainCapExceeded);
            }
            chain.len = chain
                .len
                .checked_add(filled)
                .filter(|end| *end <= MCU_REASSEMBLY_SLOT_SIZE)
                .ok_or(StagingError::ChainCapExceeded)?;
            chain.reserved = 0;
            Ok(())
        }

        /// The generated pool's free count: the slots the lifecycle itself
        /// says are free.
        fn available(&self) -> usize {
            self.free_count()
        }
    }

    /// The MCU reassembly Router over the pooled arena: what a session that
    /// reads its units in place reassembles with.
    pub type InPlaceReassembly =
        ReassemblyDispatcher<MCU_REASSEMBLY_SLOTS, MCU_REASSEMBLY_SLOT_SIZE, ReassemblyArena>;

    /// The Router over `arena`, with the MCU pool's config, for the session
    /// whose snapshot is `policy`.
    pub fn in_place_reassembly(
        arena: ReassemblyArena,
        policy: &SessionPolicy,
    ) -> InPlaceReassembly {
        InPlaceReassembly::with_staging(mcu_reassembly_config(policy), arena)
    }
}

/// The pooled arena against the heap one, driven by the same Router through
/// the same fragments: identical outcomes, identical bytes delivered, and the
/// generated pool's own slot accounting agreeing with the Router's at every
/// quiescent point.
#[cfg(all(test, feature = "reassembly-slots", not(feature = "session-slot")))]
mod in_place_tests {
    use super::*;
    use alloc::vec::Vec;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{AbortReason, RefuseReason};

    use crate::reassembly_pool_mcu::{ReassemblyPoolMcu, SlotState};

    const MASK: wz_session_core::sn::Sn = wz_session_core::sn::mask_from_res(0x02);

    fn frag<'a>(peer: &'a [u8], sn: u64, more: bool, payload: &'a [u8]) -> Fragment<'a> {
        Fragment {
            peer_key: peer,
            reliable: true,
            sn,
            more: u8::from(more),
            payload,
            priority: Priority::DEFAULT,
            markers: wz_session_core::extfragment::FragmentMarkers::NONE,
        }
    }

    /// One ingest on each Router: the two outcomes, and the bytes each
    /// delivered (if it completed a chain).
    type Step = (IngestOutcome, Option<Vec<u8>>);

    fn ingest_both(
        heap: &mut CoopReassembly,
        pooled: &mut InPlaceReassembly,
        f: Fragment<'_>,
        now_ms: u64,
    ) -> (Step, Step) {
        let mut from_heap = None;
        let a = heap.ingest(f, MASK, now_ms, |m| from_heap = Some(m.to_vec()));
        let mut from_pool = None;
        let b = pooled.ingest(f, MASK, now_ms, |m| from_pool = Some(m.to_vec()));
        ((a, from_heap), (b, from_pool))
    }

    /// The accounting identity, on both arenas, plus the pooled arena's own
    /// answer agreeing with the generated pool's freelist.
    fn quiescent(heap: &CoopReassembly, pooled: &InPlaceReassembly) {
        let slots = MCU_REASSEMBLY_SLOTS;
        assert_eq!(heap.active_chains() + heap.staging_available(), slots);
        assert_eq!(pooled.active_chains() + pooled.staging_available(), slots);
        assert_eq!(pooled.staging().free_count(), pooled.staging_available());
        assert_eq!(heap.active_chains(), pooled.active_chains());
    }

    fn pair() -> (CoopReassembly, InPlaceReassembly) {
        (
            mcu_reassembly(&SessionPolicy::defaults()),
            in_place_reassembly(
                ReassemblyArena::new(PoolStorage::try_owned().expect("the heap has room")),
                &SessionPolicy::defaults(),
            ),
        )
    }

    /// The message of `len` bytes, every byte distinct from its neighbours.
    fn message(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 + 7) as u8).collect()
    }

    /// Every length around the slot's end, cut into every fragment size around
    /// it and a few small ones: a chain of one fragment, of two, of many, the
    /// slot filled exactly, and one byte past it.
    #[test]
    fn the_pooled_arena_reassembles_exactly_what_the_heap_arena_does() {
        let (mut heap, mut pooled) = pair();
        let mut sn = 0u64;
        let cap = MCU_REASSEMBLY_SLOT_SIZE;
        for len in [1, 2, 7, 1471, 1472, 1473, cap - 1, cap, cap + 1, 2 * cap] {
            let body = message(len);
            for chunk in [1, 2, 7, 1472, cap - 1, cap, cap + 1] {
                let pieces: Vec<&[u8]> = body.chunks(chunk).collect();
                let mut completed = 0;
                for (i, piece) in pieces.iter().enumerate() {
                    let more = i + 1 < pieces.len();
                    let (a, b) =
                        ingest_both(&mut heap, &mut pooled, frag(b"peer", sn, more, piece), 0);
                    sn += 1;
                    assert_eq!(a, b, "len {len}, chunk {chunk}, fragment {i}");
                    if let IngestOutcome::Reassembled = a.0 {
                        completed += 1;
                        assert_eq!(a.1.as_deref(), Some(&body[..]), "len {len}, chunk {chunk}");
                    }
                    if let IngestOutcome::Aborted(_) = a.0 {
                        // The rest of the chain finds no chain open; stop it here.
                        break;
                    }
                }
                let fits = len <= cap;
                assert_eq!(completed, usize::from(fits), "len {len}, chunk {chunk}");
                quiescent(&heap, &pooled);
            }
        }
    }

    /// A duplicate and a gap each end the chain on both arenas alike, and the
    /// slot goes home.
    #[test]
    fn a_duplicate_or_a_gap_ends_the_chain_on_both_arenas_alike() {
        let (mut heap, mut pooled) = pair();
        for (first, second) in [(10u64, 10u64), (20, 22)] {
            let (a, b) = ingest_both(&mut heap, &mut pooled, frag(b"p", first, true, b"abc"), 0);
            assert_eq!(a, b);
            assert_eq!(a.0, IngestOutcome::Begun);
            let (a, b) = ingest_both(&mut heap, &mut pooled, frag(b"p", second, false, b"def"), 0);
            assert_eq!(a, b);
            assert_eq!(a.0, IngestOutcome::Aborted(AbortReason::OutOfOrder));
            quiescent(&heap, &pooled);
            assert_eq!(pooled.staging().free_count(), MCU_REASSEMBLY_SLOTS);
        }
    }

    /// Two chains interleaved on two peers land in two slots and each is
    /// delivered whole: a fragment is staged into its own chain's slot.
    #[test]
    fn interleaved_chains_stage_into_their_own_slots() {
        let (mut heap, mut pooled) = pair();
        let one = message(3000);
        let two: Vec<u8> = message(2500).iter().map(|b| b ^ 0x5a).collect();
        let a_parts: Vec<&[u8]> = one.chunks(1000).collect();
        let b_parts: Vec<&[u8]> = two.chunks(1000).collect();
        let mut got = Vec::new();
        for i in 0..3 {
            for (peer, parts) in [(&b"peer-a"[..], &a_parts), (&b"peer-b"[..], &b_parts)] {
                if let Some(piece) = parts.get(i) {
                    let more = i + 1 < parts.len();
                    let (a, b) =
                        ingest_both(&mut heap, &mut pooled, frag(peer, i as u64, more, piece), 0);
                    assert_eq!(a, b);
                    if let Some(bytes) = b.1 {
                        got.push(bytes);
                    }
                }
            }
            if i == 0 {
                // Both chains open, each in a slot of its own.
                assert_eq!(pooled.staging().free_count(), MCU_REASSEMBLY_SLOTS - 2);
            }
        }
        // Both complete on the third round, peer-a's first.
        assert_eq!(got, [one, two]);
        quiescent(&heap, &pooled);
    }

    /// The pool runs dry: two peers hold two chains each (their quota), so the
    /// table's four slots are out and a third peer's chain is REFUSED, counted
    /// by the Router's outcome, on both arenas alike. The deadline sweep then
    /// returns every slot to the pool's freelist through the generated edge.
    #[test]
    fn a_dry_pool_refuses_and_the_sweep_returns_every_slot() {
        let (mut heap, mut pooled) = pair();
        let mut opened = 0;
        for peer in [&b"peer-a"[..], &b"peer-b"[..]] {
            for reliable in [true, false] {
                let f = Fragment {
                    reliable,
                    ..frag(peer, 1, true, b"x")
                };
                let (a, b) = ingest_both(&mut heap, &mut pooled, f, 0);
                assert_eq!(a, b);
                assert_eq!(a.0, IngestOutcome::Begun);
                opened += 1;
            }
        }
        assert_eq!(opened, MCU_REASSEMBLY_SLOTS);
        assert_eq!(pooled.staging().free_count(), 0);
        for idx in 0..MCU_REASSEMBLY_SLOTS {
            assert_eq!(pooled.staging().slot_state(idx), Some(SlotState::CpuMut));
        }
        let (a, b) = ingest_both(&mut heap, &mut pooled, frag(b"peer-c", 1, true, b"x"), 0);
        assert_eq!(a, b);
        assert_eq!(a.0, IngestOutcome::Refused(RefuseReason::PoolExhausted));
        quiescent(&heap, &pooled);

        // The chains began somewhere in the millisecond 0, so their window has passed at the end of
        // the one it names.
        let timeout = mcu_reassembly_config(&SessionPolicy::defaults()).reassembly_timeout_ms + 1;
        assert_eq!(heap.sweep(timeout), MCU_REASSEMBLY_SLOTS);
        assert_eq!(pooled.sweep(timeout), MCU_REASSEMBLY_SLOTS);
        quiescent(&heap, &pooled);
        assert_eq!(pooled.staging().free_count(), MCU_REASSEMBLY_SLOTS);
        for idx in 0..MCU_REASSEMBLY_SLOTS {
            assert_eq!(pooled.staging().slot_state(idx), Some(SlotState::Free));
        }
    }

    /// A table the heap has no room for is none, where an allocation that ended the program on the
    /// refusal would end this test. Turned red by `try_owned` answering the refusal with
    /// `handle_alloc_error`.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_table_the_heap_has_no_room_for_is_none() {
        assert!(crate::table_tests::refused(PoolStorage::try_owned).is_none());
        assert!(PoolStorage::try_owned().is_some());
    }

    /// Two sessions, two tables: each arena stages into the table it was handed
    /// (one the image placed, one of its own), the delivered message lies in
    /// that table, and one arena's chains take nothing from the other's.
    #[test]
    fn each_arena_stages_into_the_table_it_was_handed() {
        // The image's placed table, stood in for by a leaked one: a static the
        // test cannot declare (the emit's constructor is not `const`).
        let placed: &'static mut ReassemblyPoolMcu =
            match PoolStorage::try_owned().expect("the heap has room") {
                PoolStorage::Owned(table) => wz_heap::Block::leak(table),
                PoolStorage::Static(_) => unreachable!("try_owned() owns"),
            };
        let placed_at = placed as *const ReassemblyPoolMcu as usize;
        let policy = SessionPolicy::defaults();
        let mut first =
            in_place_reassembly(ReassemblyArena::new(PoolStorage::Static(placed)), &policy);
        let mut second = in_place_reassembly(
            ReassemblyArena::new(PoolStorage::try_owned().expect("the heap has room")),
            &policy,
        );

        first.ingest(frag(b"p", 1, true, b"hello "), MASK, 0, |_| {
            panic!("not final")
        });
        assert_eq!(first.staging().free_count(), MCU_REASSEMBLY_SLOTS - 1);
        assert_eq!(second.staging().free_count(), MCU_REASSEMBLY_SLOTS);

        let mut seen = None;
        first.ingest(frag(b"p", 2, false, b"slot"), MASK, 0, |m| {
            seen = Some((m.as_ptr() as usize, m.to_vec()));
        });
        let (at, bytes) = seen.expect("completed");
        assert_eq!(bytes, b"hello slot");
        assert!(at >= placed_at && at < placed_at + core::mem::size_of::<ReassemblyPoolMcu>());
        assert!(first.staging().slot_of(at as *const u8).is_some());
        assert!(second.staging().slot_of(at as *const u8).is_none());

        let mut seen = None;
        second.ingest(frag(b"p", 1, false, b"own"), MASK, 0, |m| {
            seen = Some(m.as_ptr() as usize)
        });
        let at = seen.expect("completed");
        assert!(second.staging().slot_of(at as *const u8).is_some());
        assert!(first.staging().slot_of(at as *const u8).is_none());
        assert_eq!(first.staging().free_count(), MCU_REASSEMBLY_SLOTS);
        assert_eq!(second.staging().free_count(), MCU_REASSEMBLY_SLOTS);
    }

    /// A table handed over with a slot already out is refused at construction.
    #[test]
    #[should_panic(expected = "every slot free")]
    fn a_table_with_a_slot_out_is_refused() {
        let mut storage = PoolStorage::try_owned().expect("the heap has room");
        let PoolStorage::Owned(table) = &mut storage else {
            unreachable!("try_owned() owns")
        };
        // The handle is let go of without the return edge: the slot stays out.
        let _out = table.pool_acquire_for_encode().expect("a free slot");
        let _ = ReassemblyArena::new(storage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::OnePeer;

    const ZID: &[u8] = &[0x11; 16];

    /// The ceiling a session's chains are staged under is the one its chain table's type names:
    /// the build's `PICO_FRAG_MAX_BYTES`, or none where the chains grow. Turned red by a chain table
    /// of the other form's ceiling (`SessionChains`).
    #[test]
    fn a_sessions_chain_ceiling_is_its_chain_tables() {
        #[cfg(not(feature = "growing-chains"))]
        assert_eq!(SESSION_CHAIN_CAP, caps::PICO_FRAG_MAX_BYTES);
        #[cfg(feature = "growing-chains")]
        assert_eq!(SESSION_CHAIN_CAP, usize::MAX);
    }

    /// A Router built in its place is the one built as a value: its bound, its free slots and its
    /// open chains, and it reassembles as that one does.
    #[test]
    fn a_router_built_in_its_place_is_the_one_built_as_a_value() {
        let policy = SessionPolicy::defaults();
        let value = mcu_reassembly(&policy);
        let mut place = core::mem::MaybeUninit::uninit();
        let placed = mcu_reassembly_in(&mut place, &policy);
        assert_eq!(placed.max_message_bytes(), value.max_message_bytes());
        assert_eq!(placed.staging_available(), value.staging_available());
        assert_eq!(placed.staging_available(), MCU_REASSEMBLY_SLOTS);
        assert_eq!(placed.active_chains(), 0);
        assert_eq!(
            placed.ingest(frag(1, 1, b"ab"), MASK, 0, |_| panic!("not final")),
            IngestOutcome::Begun
        );
        let mut delivered = false;
        assert_eq!(
            placed.ingest(frag(2, 0, b"cd"), MASK, 0, |message| {
                assert_eq!(message, &b"abcd"[..]);
                delivered = true;
            }),
            IngestOutcome::Reassembled
        );
        assert!(delivered);
        // SAFETY: `mcu_reassembly_in` wrote the Router whole.
        unsafe { place.assume_init_drop() };
    }

    /// The default-resolution (0x02, 28-bit) ring the tests compare at.
    const MASK: wz_session_core::sn::Sn = wz_session_core::sn::mask_from_res(0x02);

    fn frag<'a>(sn: u64, more: u8, payload: &'a [u8]) -> Fragment<'a> {
        Fragment {
            peer_key: ZID,
            reliable: true,
            sn,
            more,
            payload,
            // Pre-QoS MCU unicast chain: DEFAULT collapses the §2.3 key
            // back to the (peer, reliable) form these tests assert on.
            priority: Priority::DEFAULT,
            // R311y578 — the MCU seam's config leaves the chain-boundary
            // rules off (`ReassemblyConfig::new`), matching a peer whose
            // negotiated patch level is 0, so a marker-less descriptor is
            // the shape under test here.
            markers: wz_session_core::extfragment::FragmentMarkers::NONE,
        }
    }

    /// The MCU seam constructs the dispatcher with the SCE-sourced MCU
    /// pool dims: 4 slots / 4096-byte cap / quota 2 (from
    /// `reassembly_pool_mcu.scxml`).
    #[test]
    fn mcu_dims_come_from_the_buffer_pool_ssot() {
        assert_eq!(MCU_REASSEMBLY_SLOTS, 4);
        assert_eq!(MCU_REASSEMBLY_SLOT_SIZE, 4096);
        let cfg = mcu_reassembly_config(&SessionPolicy::defaults());
        assert_eq!(cfg.per_peer_quota, 2);
        assert_eq!(cfg.reassembly_timeout_ms, 500);
    }

    /// What a full pool does is the session's policy, not the constructor's
    /// default nor the build's: the config carries the value of
    /// `reassembly-pool-overflow` the snapshot it is handed holds, for every
    /// value the build's domain lets a creator select.
    #[test]
    fn the_mcu_pool_overflow_is_the_snapshots_policy() {
        use wz_session_core::policy::ReassemblyPoolOverflow;
        let mut built = 0;
        for value in [
            ReassemblyPoolOverflow::Reject,
            ReassemblyPoolOverflow::DiagnosticEvent,
            ReassemblyPoolOverflow::OldestWins,
        ] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_reassembly_pool_overflow(value).is_err() {
                // The build's domain leaves this value out: no creator can hand it.
                continue;
            }
            assert_eq!(
                mcu_reassembly_config(&policy).pool_overflow,
                PoolOverflow::of_policy(value),
                "{}",
                value.id()
            );
            built += 1;
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }

    /// What a First after a gap does is the session's policy too: the config carries the value
    /// of `fragment-first-after-gap` the snapshot holds, for every value the build's domain lets
    /// a creator select. Turned red by a config that leaves the policy unread
    /// (`mcu_reassembly_config`).
    #[test]
    fn the_mcu_first_after_gap_is_the_snapshots_policy() {
        use wz_session_core::policy::FragmentFirstAfterGap;
        let mut built = 0;
        for value in [FragmentFirstAfterGap::Drop, FragmentFirstAfterGap::Restart] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_fragment_first_after_gap(value).is_err() {
                continue;
            }
            assert_eq!(
                mcu_reassembly_config(&policy).first_after_gap,
                FirstAfterGap::of_policy(value),
                "{}",
                value.id()
            );
            built += 1;
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }

    /// Driving the MCU seam exactly as the main loop will: a two-fragment
    /// chain reassembles its concatenated payload in SN order, no alloc.
    #[test]
    fn mcu_seam_reassembles_a_two_fragment_chain() {
        let mut reasm = mcu_reassembly(&SessionPolicy::defaults());

        let r0 = reasm.ingest(frag(7, 1, b"lwip "), MASK, 0, |_| panic!("not final"));
        assert_eq!(r0, IngestOutcome::Begun);
        assert_eq!(reasm.active_chains(), 1);

        let mut delivered = false;
        let r1 = reasm.ingest(frag(8, 0, b"reassembly"), MASK, 0, |msg| {
            assert_eq!(msg, &b"lwip reassembly"[..]);
            delivered = true;
        });
        assert_eq!(r1, IngestOutcome::Reassembled);
        assert!(delivered, "completion delivered the reassembled message");
        assert_eq!(reasm.active_chains(), 0);
    }

    /// Two links' receives reach a Router they share, its chains keyed by peer (`ManyPeers`),
    /// through its lend: two peers' chains, their fragments interleaved, each rejoin whole in the
    /// one table, and the second handle sees the first's chain. Once the lend ends the owner holds
    /// the Router again: a link that goes ends its peer's chains there, which frees their buffers
    /// for the next, and the other peer's chain is untouched.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    #[test]
    fn the_links_of_a_session_share_one_router_keyed_by_peer() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;
        use wz_session_core::reassembly_dispatch::ManyPeers;
        use wz_session_core::unicast_rx::RouterLend;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        let mut memory = Memory([0; 256]);
        // SAFETY: the memory is aligned as an arena's spans start, 256 bytes long, used by nothing
        // else, and outlives the arena, the table and the Router, which are dropped before it.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
        let cells = arena
            .lend_byte_cells(32, LENT_CHAINS)
            .expect("the memory holds the table");
        let mut router = session_reassembly::<ManyPeers, _>(
            &SessionPolicy::defaults(),
            SessionChains::over(&cells, LENT_CHAINS),
        );
        let first = RouterLend::<SessionReassembly<ManyPeers>>::new();
        let second = first.clone();
        const OTHER: &[u8] = &[0x22; 16];
        let of = |peer: &'static [u8], sn: u64, more: u8, payload: &'static [u8]| Fragment {
            peer_key: peer,
            ..frag(sn, more, payload)
        };
        let ingest = |handle: &RouterLend<SessionReassembly<ManyPeers>>, fragment: Fragment<'_>| {
            let mut got = None;
            let outcome = handle
                .with(|router| {
                    router.ingest(fragment, MASK, 0, |message| got = Some(message.to_vec()))
                })
                .expect("the Router is lent");
            (outcome, got)
        };
        first.clone().lend_for(&mut router, || {
            assert_eq!(
                ingest(&first, of(ZID, 1, 1, b"one ")).0,
                IngestOutcome::Begun
            );
            assert_eq!(
                ingest(&second, of(OTHER, 7, 1, b"two ")).0,
                IngestOutcome::Begun
            );
            assert_eq!(first.with(|router| router.active_chains()), Some(2));
            assert_eq!(
                ingest(&first, of(ZID, 2, 0, b"whole")),
                (IngestOutcome::Reassembled, Some(b"one whole".to_vec()))
            );
            assert_eq!(
                ingest(&first, of(ZID, 3, 1, b"again")).0,
                IngestOutcome::Begun
            );
        });
        assert_eq!(
            second.with(|router| router.active_chains()),
            None,
            "the lend has ended"
        );
        assert_eq!(router.abort_peer(ZID), 1);
        assert_eq!(router.staging_available(), 1);
        first.clone().lend_for(&mut router, || {
            assert_eq!(
                ingest(&second, of(OTHER, 8, 0, b"whole")),
                (IngestOutcome::Reassembled, Some(b"two whole".to_vec()))
            );
        });
        assert_eq!(router.staging_available(), LENT_CHAINS);
    }

    /// A Router that serves one link keeps no peer (`OnePeer`): the link's receive reaches it
    /// through the lend, a chain is keyed by its channel, so a fragment naming another peer
    /// continues the chain open there, and the lost link ends every chain open, which gives every
    /// buffer back.
    #[cfg(all(feature = "alloc", feature = "session-unicast"))]
    #[test]
    fn the_router_of_one_link_keys_its_chains_by_channel() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;
        use wz_session_core::unicast_rx::RouterLend;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        let mut memory = Memory([0; 256]);
        // SAFETY: the memory is aligned as an arena's spans start, 256 bytes long, used by nothing
        // else, and outlives the arena, the table and the Router, which are dropped before it.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
        let cells = arena
            .lend_byte_cells(32, LENT_CHAINS)
            .expect("the memory holds the table");
        let mut router = session_reassembly::<OnePeer, _>(
            &SessionPolicy::defaults(),
            SessionChains::over(&cells, LENT_CHAINS),
        );
        let link = RouterLend::<SessionReassembly<OnePeer>>::new();
        const OTHER: &[u8] = &[0x22; 16];
        let ingest = |handle: &RouterLend<SessionReassembly<OnePeer>>, fragment: Fragment<'_>| {
            let mut got = None;
            let outcome = handle
                .with(|router| {
                    router.ingest(fragment, MASK, 0, |message| got = Some(message.to_vec()))
                })
                .expect("the Router is lent");
            (outcome, got)
        };
        link.clone().lend_for(&mut router, || {
            assert_eq!(ingest(&link, frag(1, 1, b"one ")).0, IngestOutcome::Begun);
            assert_eq!(
                ingest(
                    &link,
                    Fragment {
                        reliable: false,
                        ..frag(7, 1, b"two ")
                    }
                )
                .0,
                IngestOutcome::Begun
            );
            assert_eq!(
                ingest(
                    &link,
                    Fragment {
                        peer_key: OTHER,
                        ..frag(2, 0, b"whole")
                    }
                ),
                (IngestOutcome::Reassembled, Some(b"one whole".to_vec()))
            );
            assert_eq!(ingest(&link, frag(3, 1, b"again")).0, IngestOutcome::Begun);
        });
        assert_eq!(router.abort_peer(ZID), 2);
        assert_eq!(router.staging_available(), LENT_CHAINS);
    }

    /// Two chains assembling while a third rejoined message is kept, its records not yet handed
    /// out: over a table of `SESSION_CHAIN_BUFFERS` the chain that starts meanwhile begins, as it
    /// does when the message is only borrowed for its call over `LENT_CHAINS` buffers, so keeping
    /// refuses no fragment that borrowing took. The CONTROL is the kept message over
    /// `LENT_CHAINS` buffers, where that chain is refused; and the kept buffer is the table's again
    /// once it drops, while the two open chains still hold theirs, which the Router gives back when
    /// it drops.
    #[test]
    fn a_kept_message_refuses_no_chain_that_starts_before_it_is_let_go() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;
        use wz_session_core::byte_cells::{KeptBytes, LentByteCells};
        use wz_session_core::reassembly_dispatch::{ChainBytes, RefuseReason};

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        /// What `run` leaves: the Router is handed back with the table rather than dropped
        /// inside it, so what is read of the table afterwards is read with chains A and B still
        /// open, each holding its buffer for as long as the Router lives.
        struct Ran {
            /// Chain B's outcome.
            started: IngestOutcome,
            /// The rejoined message C, when it was kept.
            kept: Option<KeptBytes>,
            /// The buffers lent once B started.
            lent: usize,
            /// The table the chains claimed their buffers from.
            cells: LentByteCells,
            /// The Router, chains A and B open in it.
            router: SessionReassembly<OnePeer>,
        }

        /// Chain A best-effort and chain C reliable open, C completes, kept or borrowed, and chain
        /// B reliable starts.
        fn run(memory: &mut Memory, buffers: usize, keep: bool) -> Ran {
            // SAFETY: the memory is aligned as an arena's spans start, 256 bytes long, used by
            // nothing else, and the caller's, which outlives the table, the Router and every
            // buffer of the table.
            let mut arena = unsafe { Arena::over(NonNull::from(memory).cast::<u8>(), 256) };
            let cells = arena
                .lend_byte_cells(16, buffers)
                .expect("the memory holds the table");
            let mut router = session_reassembly::<OnePeer, _>(
                &SessionPolicy::defaults(),
                SessionChains::over(&cells, LENT_CHAINS),
            );
            let best_effort = |sn: u64, more: u8, payload: &'static [u8]| Fragment {
                reliable: false,
                ..frag(sn, more, payload)
            };
            assert_eq!(
                router.ingest(best_effort(1, 1, b"a"), MASK, 0, |_| {}),
                IngestOutcome::Begun
            );
            assert_eq!(
                router.ingest(frag(10, 1, b"c-"), MASK, 0, |_| {}),
                IngestOutcome::Begun
            );
            let mut kept = None;
            let completed = if keep {
                router.ingest_keeping(frag(11, 0, b"end"), MASK, 0, |chain| {
                    if let ChainBytes::Kept(bytes) = chain {
                        kept = Some(bytes);
                    }
                })
            } else {
                router.ingest(frag(11, 0, b"end"), MASK, 0, |_| {})
            };
            assert_eq!(completed, IngestOutcome::Reassembled);
            let started = router.ingest(frag(12, 1, b"b"), MASK, 0, |_| {});
            let lent = cells.in_use();
            Ran {
                started,
                kept,
                lent,
                cells,
                router,
            }
        }

        let mut memory = [Memory([0; 256]), Memory([0; 256]), Memory([0; 256])];
        let [first, second, third] = &mut memory;
        let borrowed = run(first, LENT_CHAINS, false);
        assert_eq!(
            (borrowed.started, borrowed.lent),
            (IngestOutcome::Begun, 2),
            "borrowed for its call, the message's buffer served the next chain"
        );
        let Ran {
            started,
            kept,
            lent,
            cells,
            router,
        } = run(second, SESSION_CHAIN_BUFFERS, true);
        let kept = kept.expect("a lent staging keeps a completed chain");
        assert_eq!(kept.as_slice(), b"c-end");
        assert_eq!(
            (started, lent),
            (IngestOutcome::Begun, 3),
            "kept, the message holds one buffer and the two open chains the others"
        );
        drop(kept);
        assert_eq!(
            cells.in_use(),
            2,
            "let go of, the kept buffer is the table's again"
        );
        drop(router);
        assert_eq!(
            cells.in_use(),
            0,
            "dropped, the Router gives the buffers of its open chains back"
        );
        let refused = run(third, LENT_CHAINS, true);
        assert!(refused.kept.is_some());
        assert_eq!(
            refused.started,
            IngestOutcome::Refused(RefuseReason::PoolExhausted),
            "CONTROL: with no buffer for the kept message, the next chain finds none"
        );
    }

    /// A Router of a session whose tables take their memory on use, its staging made by the
    /// policy's [`ChainStore`]: each chain takes a buffer of its own of the session's bound, so a
    /// chain past the bound ends as one past a lent buffer does; a rejoined message kept by its
    /// reader takes its buffer with it, so the chain that starts meanwhile begins; and the Router
    /// holds no more chains open than the count it was sized to. Turned red by a store that sizes
    /// the staging to the build's ceiling and not to the source, or a keep that holds the chain's
    /// place while its message is kept.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_on_use_router_stages_each_chain_in_a_buffer_of_its_own() {
        use wz_session_core::bounded::OnUse;
        use wz_session_core::reassembly_dispatch::{AbortReason, ChainBytes};

        let chains = HeapChains::try_sized(16, SESSION_CHAIN_BUFFERS, LENT_CHAINS)
            .expect("the allocator has the table's count");
        assert_eq!(
            (chains.bytes(), chains.buffers(), chains.chains()),
            (16, SESSION_CHAIN_BUFFERS, LENT_CHAINS)
        );
        let mut router = session_reassembly::<OnePeer, _>(
            &SessionPolicy::defaults(),
            <OnUse as ChainStore>::chains(&chains),
        );
        assert_eq!(router.staging_available(), LENT_CHAINS);
        assert_eq!(
            router.ingest(frag(1, 1, b"0123456789"), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        assert_eq!(
            router.ingest(frag(2, 0, b"0123456789"), MASK, 0, |_| {
                panic!("past the bound, no deliver")
            }),
            IngestOutcome::Aborted(AbortReason::CapacityOverflow)
        );
        assert_eq!(router.staging_available(), LENT_CHAINS, "the place is free");

        let best_effort = |sn: u64, more: u8, payload: &'static [u8]| Fragment {
            reliable: false,
            ..frag(sn, more, payload)
        };
        assert_eq!(
            router.ingest(best_effort(1, 1, b"a"), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        assert_eq!(
            router.ingest(frag(3, 1, b"c-"), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        let mut kept = None;
        let completed = router.ingest_keeping(frag(4, 0, b"end"), MASK, 0, |chain| {
            if let ChainBytes::Kept(bytes) = chain {
                kept = Some(bytes);
            }
        });
        assert_eq!(completed, IngestOutcome::Reassembled);
        let kept = kept.expect("a staging of its own buffers keeps a completed chain");
        assert_eq!(kept.as_slice(), b"c-end");
        assert_eq!(
            router.ingest(frag(5, 1, b"b"), MASK, 0, |_| {}),
            IngestOutcome::Begun,
            "the kept message holds no place of the Router's chains"
        );
        assert_eq!(router.staging_available(), 0, "two chains open, its count");
        drop(kept);
        assert_eq!(router.active_chains(), LENT_CHAINS);
    }

    /// A Router whose chains grow (`growing-chains`) rejoins a message past the build's
    /// `PICO_FRAG_MAX_BYTES`, bounded by the session's message bound alone: a chain past the bound
    /// ends as past a buffer, its buffer back for the next, and an open chain is not ended by time.
    /// Turned red by a cap of the build's left on the session's chains (`SESSION_CHAIN_CAP`), a
    /// table whose buffers do not grow (`HeapChains::try_growing`), or a deadline left on a chain
    /// (`session_reassembly_config`).
    #[cfg(feature = "growing-chains")]
    #[test]
    fn a_growing_router_rejoins_past_the_builds_ceiling_up_to_the_sessions_bound() {
        use wz_session_core::bounded::OnUse;
        use wz_session_core::reassembly_dispatch::AbortReason;

        let piece = [9u8; caps::PICO_FRAG_MAX_BYTES];
        let bound = piece.len() * 3;
        let chains = HeapChains::try_growing(SESSION_CHAIN_BUFFERS, LENT_CHAINS)
            .expect("the allocator has the table's count");
        let mut router = session_reassembly::<OnePeer, _>(
            &SessionPolicy::defaults(),
            <OnUse as ChainStore>::chains(&chains),
        );
        router.set_max_message_bytes(bound);
        assert_eq!(router.max_message_bytes(), bound);
        assert_eq!(
            router.ingest(frag(1, 1, &piece), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        router.ingest(frag(2, 1, &piece), MASK, 0, |_| {});
        assert_eq!(router.sweep(u64::MAX - 1), 0, "no chain ends by time");
        let mut rejoined = 0;
        assert_eq!(
            router.ingest(frag(3, 0, &piece), MASK, 0, |message| rejoined =
                message.len()),
            IngestOutcome::Reassembled
        );
        assert_eq!(rejoined, bound, "three buffers' worth, whole");
        assert_eq!(
            router.staging_available(),
            LENT_CHAINS,
            "the rejoined chain's place is free"
        );

        router.ingest(frag(4, 1, &piece), MASK, 0, |_| {});
        router.ingest(frag(5, 1, &piece), MASK, 0, |_| {});
        router.ingest(frag(6, 1, &piece), MASK, 0, |_| {});
        assert_eq!(
            router.ingest(frag(7, 0, b"x"), MASK, 0, |_| panic!(
                "past the bound, no deliver"
            )),
            IngestOutcome::Aborted(AbortReason::CapacityOverflow)
        );
        assert_eq!(
            router.staging_available(),
            LENT_CHAINS,
            "its buffer is back"
        );
    }

    /// The two forms admit the same chains, whatever memory their buffers lie in: a rejoined
    /// message kept by its reader holds a buffer of the session's table in both, so over a table
    /// of `LENT_CHAINS` buffers the chain that starts while it is kept is refused in both, and over
    /// `SESSION_CHAIN_BUFFERS` it begins in both; let go of, the kept buffer is the table's again
    /// in both. The CONTROL is the lent form's outcome over each table. Turned red by an on-use
    /// staging that does not count a kept message against its table (`OwnStaging::keep` giving
    /// the buffer back, or its `take` reading its own chains' count alone), or a table whose
    /// buffer a kept message's drop does not give back (`OwnBuf`'s drop).
    #[cfg(feature = "alloc")]
    #[test]
    fn both_forms_count_a_kept_message_against_the_sessions_chains() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::{Arena, OnUse};
        use wz_session_core::reassembly_dispatch::{ChainBytes, RefuseReason};

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        /// Chain A best-effort and chain C reliable open, C completes and is kept, and chain B
        /// reliable starts: B's outcome, and what the staging has free before and after the kept
        /// message is let go of, B still open where it began.
        fn run<S>(chains: S) -> (IngestOutcome, usize, usize)
        where
            S: ChainStaging<SESSION_REASSEMBLY_SLOTS, SESSION_CHAIN_CAP>,
        {
            let mut router = session_reassembly::<OnePeer, _>(&SessionPolicy::defaults(), chains);
            let best_effort = Fragment {
                reliable: false,
                ..frag(1, 1, b"a")
            };
            assert_eq!(
                router.ingest(best_effort, MASK, 0, |_| {}),
                IngestOutcome::Begun
            );
            assert_eq!(
                router.ingest(frag(10, 1, b"c-"), MASK, 0, |_| {}),
                IngestOutcome::Begun
            );
            let mut kept = None;
            let completed = router.ingest_keeping(frag(11, 0, b"end"), MASK, 0, |chain| {
                if let ChainBytes::Kept(bytes) = chain {
                    kept = Some(bytes);
                }
            });
            assert_eq!(completed, IngestOutcome::Reassembled);
            let kept = kept.expect("both stagings keep a completed chain");
            let started = router.ingest(frag(12, 1, b"b"), MASK, 0, |_| {});
            let held = router.staging_available();
            drop(kept);
            (started, held, router.staging_available())
        }

        for buffers in [LENT_CHAINS, SESSION_CHAIN_BUFFERS] {
            let mut memory = Memory([0; 256]);
            // SAFETY: the memory is aligned as an arena's spans start, 256 bytes long, used by
            // nothing else, and this frame's, which outlives the table, the Router and every
            // buffer of the table.
            let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
            let cells = arena
                .lend_byte_cells(16, buffers)
                .expect("the memory holds the table");
            let lent = run(<Lent as ChainStore>::chains(&LentChainTable::over(
                cells,
                LENT_CHAINS,
            )));
            let heap = HeapChains::try_sized(16, buffers, LENT_CHAINS)
                .expect("the allocator has the table's count");
            let on_use = run(<OnUse as ChainStore>::chains(&heap));
            assert_eq!(
                on_use, lent,
                "over {buffers} buffers the forms admit the same"
            );
            let expected = if buffers > LENT_CHAINS {
                (IngestOutcome::Begun, 0, 0)
            } else {
                (IngestOutcome::Refused(RefuseReason::PoolExhausted), 0, 1)
            };
            assert_eq!(
                lent, expected,
                "CONTROL: the lent form over {buffers} buffers"
            );
        }
    }

    /// Two faces' Routers claim their chains from the session's one pool: over a pool of one
    /// buffer, the second face's first fragment finds it held, is refused as pool exhaustion and
    /// counted by that face's staging, while the first face's chain completes; the buffer given
    /// back, the second face's next message begins. Turned red by a Router that stages into a
    /// buffer of its own rather than the pool's, or by a refusal its staging does not count.
    #[test]
    fn two_faces_over_a_pool_of_one_rejoin_one_message_and_count_the_other() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;
        use wz_session_core::reassembly_dispatch::RefuseReason;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        let mut memory = Memory([0; 256]);
        // SAFETY: the memory is aligned as an arena's spans start, 256 bytes long, used by nothing
        // else, and outlives the pool and both Routers, which are dropped before it.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
        let cells = arena
            .lend_byte_cells(16, 1)
            .expect("the memory holds the pool");
        let pool = LentChainTable::over(cells, LENT_CHAINS);
        let policy = SessionPolicy::defaults();
        let mut first =
            session_reassembly::<OnePeer, _>(&policy, <Lent as ChainStore>::chains(&pool));
        let mut second =
            session_reassembly::<OnePeer, _>(&policy, <Lent as ChainStore>::chains(&pool));

        assert_eq!(
            first.ingest(frag(1, 1, b"one "), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        assert_eq!(
            second.ingest(frag(1, 1, b"two "), MASK, 0, |_| {}),
            IngestOutcome::Refused(RefuseReason::PoolExhausted),
            "the pool's one buffer is the first face's"
        );
        assert_eq!(
            second.staging().refused(),
            1,
            "the dropped message is counted"
        );
        let mut got = None;
        assert_eq!(
            first.ingest(frag(2, 0, b"whole"), MASK, 0, |message| {
                got = Some(message.to_vec())
            }),
            IngestOutcome::Reassembled
        );
        assert_eq!(got.as_deref(), Some(&b"one whole"[..]));
        assert_eq!(
            first.staging().refused(),
            0,
            "a chain served counts nothing"
        );
        assert_eq!(
            cells.in_use(),
            0,
            "the completed chain gave its buffer back"
        );
        assert_eq!(
            second.ingest(frag(3, 1, b"next "), MASK, 0, |_| {}),
            IngestOutcome::Begun,
            "the buffer given back serves the other face"
        );
        assert_eq!(second.staging().refused(), 1);
    }

    /// A face that departs gives its chains back to the session's pool: its Router ends them as
    /// the face's read does when it loses its link (`abort_peer`), and another face's chain begins
    /// in the buffer; a face's Router dropped with a chain open gives the buffer back too. The
    /// CONTROL is the other face refused while the departing face holds the buffer. Turned red by
    /// a departed face's chain that keeps its buffer.
    #[test]
    fn a_departed_faces_chain_returns_to_the_sessions_pool() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;
        use wz_session_core::reassembly_dispatch::RefuseReason;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        let mut memory = Memory([0; 256]);
        // SAFETY: as in `two_faces_over_a_pool_of_one_rejoin_one_message_and_count_the_other`.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
        let cells = arena
            .lend_byte_cells(16, 1)
            .expect("the memory holds the pool");
        let pool = LentChainTable::over(cells, LENT_CHAINS);
        let policy = SessionPolicy::defaults();
        let router =
            || session_reassembly::<OnePeer, _>(&policy, <Lent as ChainStore>::chains(&pool));
        let (mut departing, mut staying) = (router(), router());

        assert_eq!(
            departing.ingest(frag(1, 1, b"gone "), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        assert_eq!(
            staying.ingest(frag(1, 1, b"wait "), MASK, 0, |_| {}),
            IngestOutcome::Refused(RefuseReason::PoolExhausted),
            "CONTROL: the departing face holds the pool's one buffer"
        );
        assert_eq!(
            departing.abort_peer(&[]),
            1,
            "its open chain ends with its link"
        );
        assert_eq!(
            cells.in_use(),
            0,
            "the ended chain's buffer is the pool's again"
        );
        let mut late = router();
        assert_eq!(
            late.ingest(frag(1, 1, b"late "), MASK, 0, |_| {}),
            IngestOutcome::Begun,
            "another face's chain begins in it"
        );
        assert_eq!(cells.in_use(), 1);
        drop(late);
        assert_eq!(
            cells.in_use(),
            0,
            "a Router dropped with a chain open gives it back"
        );
    }

    /// The build's default of a session's `REASSEMBLY_CHAINS`, the one pool its faces share, is
    /// the count of buffers at which no chain one face's Router admits is refused for want of one,
    /// so a session of one peer whose config states nothing rejoins every chain it did before the
    /// count was the config's; faces past the first share the pool. Read only where the build
    /// states no value of its own. Turned red by a declared default off this count.
    #[test]
    fn the_builds_reassembly_chains_are_the_buffers_no_chain_is_refused_for() {
        if option_env!("WZ_LIMIT_REASSEMBLY_CHAINS").is_none() {
            assert_eq!(caps::REASSEMBLY_CHAINS, SESSION_CHAIN_BUFFERS);
        }
    }

    /// A lent Router's ceiling is the build's `PICO_FRAG_MAX_BYTES`, and its chains are bounded by
    /// the buffers its session lent: a chain past its buffer ends as one past the bound does, and
    /// the buffer goes back for the next chain.
    #[test]
    fn a_lent_router_bounds_a_chain_by_its_buffer() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;
        use wz_session_core::reassembly_dispatch::AbortReason;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        let mut memory = Memory([0; 256]);
        // SAFETY: the memory is aligned as an arena's spans start, 256 bytes long, used by nothing
        // else, and outlives the arena, the table and the Router, which are dropped before it.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
        let cells = arena
            .lend_byte_cells(16, LENT_CHAINS)
            .expect("the memory holds the table");
        let mut reasm = lent_reassembly(
            &SessionPolicy::defaults(),
            LentChains::over(&cells, LENT_CHAINS),
        );
        assert_eq!(reasm.max_message_bytes(), caps::PICO_FRAG_MAX_BYTES);
        reasm.ingest(frag(1, 1, b"0123456789"), MASK, 0, |_| {});
        let r = reasm.ingest(frag(2, 0, b"0123456789"), MASK, 0, |_| {
            panic!("past the buffer, no deliver")
        });
        assert_eq!(r, IngestOutcome::Aborted(AbortReason::CapacityOverflow));
        assert_eq!(reasm.staging_available(), LENT_CHAINS);
    }

    /// The lent Router built in its place is the one `lent_reassembly` returns: the same ceiling,
    /// the same chains bounded by their buffers, a buffer held only while its chain is open, and
    /// dropped where it lies it gives the buffer of an open chain back to the session's table.
    #[test]
    fn a_lent_router_built_in_place_bounds_a_chain_by_its_buffer() {
        use core::mem::MaybeUninit;
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;
        use wz_session_core::reassembly_dispatch::AbortReason;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        let mut memory = Memory([0; 256]);
        // SAFETY: as in `a_lent_router_bounds_a_chain_by_its_buffer`: the Router is dropped
        // below, and the table after it, both before the memory.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
        let cells = arena
            .lend_byte_cells(16, LENT_CHAINS)
            .expect("the memory holds the table");
        let mut place = MaybeUninit::<LentReassembly>::uninit();
        let reasm = lent_reassembly_in(
            &mut place,
            &SessionPolicy::defaults(),
            LentChains::over(&cells, LENT_CHAINS),
        );
        assert_eq!(reasm.max_message_bytes(), caps::PICO_FRAG_MAX_BYTES);
        assert_eq!(reasm.staging_available(), LENT_CHAINS);
        reasm.ingest(frag(1, 1, b"0123456789"), MASK, 0, |_| {});
        let r = reasm.ingest(frag(2, 0, b"0123456789"), MASK, 0, |_| {
            panic!("past the buffer, no deliver")
        });
        assert_eq!(r, IngestOutcome::Aborted(AbortReason::CapacityOverflow));
        assert_eq!(reasm.staging_available(), LENT_CHAINS);
        assert_eq!(cells.in_use(), 0, "the ended chain gave its buffer back");
        reasm.ingest(frag(3, 1, b"0123"), MASK, 0, |_| {});
        assert_eq!(cells.in_use(), 1, "an open chain holds one buffer");
        // SAFETY: `lent_reassembly_in` wrote the whole Router into `place`; it is dropped once.
        unsafe { place.assume_init_drop() };
        assert_eq!(cells.in_use(), 0, "the buffer went back with the Router");
    }

    /// The deadline sweep — the per-tick half of the drive loop — reclaims
    /// a chain past the MCU pool's 500 ms window.
    #[test]
    fn mcu_seam_sweep_times_out_a_stale_chain() {
        let mut reasm = mcu_reassembly(&SessionPolicy::defaults());
        reasm.ingest(frag(1, 1, b"partial"), MASK, 0, |_| {});
        assert_eq!(reasm.active_chains(), 1);
        // The clock at 500 may be less than 500 ms past the fragment.
        assert_eq!(reasm.sweep(500), 0);
        assert_eq!(reasm.active_chains(), 1);
        assert_eq!(reasm.sweep(501), 1);
        assert_eq!(reasm.active_chains(), 0);
    }

    /// A session's Router ends a reliable chain by its fragments alone and a best-effort one at
    /// the window: past the window the best-effort chain is swept (the CONTROL) while the reliable
    /// one opened beside it stays open and completes. Turned red by a session config that leaves
    /// the reliable channel timed (`session_reassembly_config` without `with_untimed_reliable`).
    #[cfg(not(feature = "growing-chains"))]
    #[test]
    fn a_sessions_reliable_chain_outlives_the_window_and_a_best_effort_one_does_not() {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);

        let mut memory = Memory([0; 256]);
        // SAFETY: the memory is aligned as an arena's spans start, 256 bytes long, used by nothing
        // else, and outlives the arena, the table and the Router, which are dropped before it.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), 256) };
        let cells = arena
            .lend_byte_cells(16, LENT_CHAINS)
            .expect("the memory holds the table");
        let policy = SessionPolicy::defaults();
        let mut router =
            session_reassembly::<OnePeer, _>(&policy, SessionChains::over(&cells, LENT_CHAINS));
        let window = mcu_reassembly_config(&policy).reassembly_timeout_ms;
        let best_effort = |sn: u64, more: u8, payload: &'static [u8]| Fragment {
            reliable: false,
            ..frag(sn, more, payload)
        };
        assert_eq!(
            router.ingest(frag(1, 1, b"rel-"), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        assert_eq!(
            router.ingest(best_effort(1, 1, b"be-"), MASK, 0, |_| {}),
            IngestOutcome::Begun
        );
        assert_eq!(
            router.sweep(window + 1),
            1,
            "CONTROL: the best-effort chain ends at the window"
        );
        assert_eq!(router.active_chains(), 1);
        assert_eq!(
            router.sweep(u64::MAX - 1),
            0,
            "no time ends the reliable chain"
        );
        let mut rejoined = false;
        assert_eq!(
            router.ingest(frag(2, 0, b"end"), MASK, window * 10, |message| {
                assert_eq!(message, &b"rel-end"[..]);
                rejoined = true;
            }),
            IngestOutcome::Reassembled
        );
        assert!(rejoined);
    }
}
