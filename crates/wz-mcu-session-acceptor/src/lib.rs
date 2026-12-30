// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]

//! wz-mcu-session-acceptor — Stage 5 MCU acceptor session e2e SSOT.
//!
//! `run_acceptor_e2e_on` drives the acceptor half of the zenoh unicast
//! handshake to `Established` and then dispatches one application Frame,
//! through the cooperative drive loop's `OwnedPump` — the same sequence
//! `run_session` runs. The session machinery is the shared
//! [`wz_session_core`] SSOT; this crate is only the e2e TOPOLOGY + verdict,
//! factored into one `ClockSource`-generic function so the host integration
//! tests and the QEMU images share a single implementation.
//!
//! ## The topology
//!
//! Two loopback UDP endpoints on one network stack, which an
//! `AcceptorTopology` supplies:
//!
//! - the ACCEPTOR — the session's link on [`SESSION_PORT`], driven in
//!   `SessionRole::Acceptor`;
//! - a reactive crafted PEER — a plain socket on [`PEER_PORT`] that plays the
//!   initiator by hand.
//!
//! R2917 — the topology is a trait. It used to be lwIP's, written into the
//! function, so no profile whose network stack is not lwIP (Zephyr's own
//! sockets) could run this handshake. The lwIP topology is `lwip` (feature
//! `lwip`, on by default), and `run_acceptor_e2e` keeps its signature for
//! every existing caller.
//!
//! These items are the heap form's. With `fixed-memory` the crate has the fixed form
//! instead (`run_acceptor_e2e_fixed` over `AcceptorStatics`, in the `fixed` module), so
//! they are written as code, and a doc build with every feature on does not look for
//! them.
//!
//! ## Why the peer is REACTIVE (not pre-queued)
//!
//! The peer opens with a crafted `InitSyn`, then drives the rest of the
//! handshake off the acceptor's REAL replies: it reads the acceptor's
//! `InitAck` off its own socket, decodes it with the production
//! [`parse_inbound`] SSOT, extracts the genuinely-minted anti-amplification
//! cookie, and echoes THAT cookie in its `OpenSyn`. So the
//! `cookie_valid()` admission guard (drive.rs §2.7) passes against a real
//! round-tripped cookie — not a value the test pre-computed and fed to both
//! sides. The crafted-wire shape itself is the one the session core's
//! `session_fsm_accepting_path::r78` tests feed so the two profiles inspect the
//! same handshake bytes.
//!
//! The peer reacts after EVERY drive iteration, not only when the loop raises
//! an event, so the e2e does not depend on a stack delivering a reply within
//! the iteration that sent it. R2917 measured that this is not load-bearing
//! today: with the peer reacting on events only, the Zephyr-socket image still
//! established, because its loopback had the reply queued by then too. It is
//! kept because the dependence it removes is a property of the stack, not of
//! the session.

#[cfg(test)]
use wz_test_panics as _;

// Fixed-memory step S9c -- under `fixed-memory` the crate does not link `alloc` at all
// (its frames are written into buffers on the stack, its session state is in statics
// the image declares), so a use that crept back would be a compile error and not a
// silent allocation. The heap form (the topology trait, the lwIP topology, the
// acceptor's link in a cell of the heap) is this profile's absence.
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
extern crate alloc;

#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use alloc::vec::Vec;

#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::runtime_coop::ip_link::OwnedLink;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::runtime_coop::link_cells::OneTask;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::runtime_coop::owned_session::{owned_actions, OwnedPump};
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::runtime_coop::session_drive::{
    OpenedLink, SessionDatagramLink, SessionDriveConfig, SessionRole,
};
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::runtime_coop::sync::Shared;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz::runtime_coop::{CoopRuntime, CoopTime};
use wz_session_wire_fixtures::fixed as wires;

// Re-export the trait a consumer must impl to supply monotonic time, so the
// host test and the QEMU bin depend only on THIS crate (single-dep facade
// boundary) rather than reaching into the wz facade themselves.
pub use wz::runtime_coop::ClockSource;
// Re-export the drop-reason enum so a host test can assert the SPECIFIC
// reason (e.g. OutOfOrder) carried on a `ReassemblyDropped` event, not just
// that some drop happened.
pub use wz_session_core::driver_loop::ReassemblyDropReason;

use wz_session_core::driver_loop::{DriverLoopOutcome, IterationEvent};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::limits::SessionLimits;
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_init_params::{cookie_bytes, SessionInitParams, SessionZid};
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::WhatAmI;

#[cfg(all(feature = "lwip", lwip_real_build, not(feature = "fixed-memory")))]
pub mod lwip;
#[cfg(all(feature = "lwip", lwip_real_build, not(feature = "fixed-memory")))]
pub use lwip::{run_acceptor_e2e, run_acceptor_e2e_with_progress, LwipTopology};
// Fixed-memory step S9c -- the e2e over statics the image declares, which replaces the
// heap form above on the profile.
#[cfg(all(feature = "fixed-memory", lwip_real_build))]
pub mod fixed;
#[cfg(all(feature = "fixed-memory", lwip_real_build))]
pub use fixed::{acceptor_task_cell_bytes, run_acceptor_e2e_fixed, AcceptorStatics};

/// UDP port the acceptor session socket binds to.
pub const SESSION_PORT: u16 = 7460;
/// UDP port the reactive crafted peer binds to.
pub const PEER_PORT: u16 = 7461;
/// The lease both ends of the e2e state, in ms: the acceptor in its parameters
/// (`acceptor_params`) and the reactive peer in its `OpenSyn`, so each holds the
/// other to the same time. A peer that stated 0 ms was expired by the first read of a
/// clock that moved, which a board's clock does and the host tests' frozen clock never
/// did: the QEMU image closed the session with `Close(EXPIRED)` right after its
/// `OpenAck`.
pub const LEASE_MS: u32 = 10_000;
/// Sequence number stamped on the post-handshake application Frame, used to
/// identify it in the dispatch stream (handshake frames are not `Frame`s).
const DATA_FRAME_SN: u64 = 7;
/// First fragment SN of the [`DataMode::FragmentChain`] reassembly chain.
#[cfg(feature = "reassembly")]
const FRAG_SN_0: u64 = 10;
/// Final fragment SN; the rejoined chain's record is lent at this SN (the
/// rejoined message's records are walked at the SN of the fragment that
/// completed it), so it is the data-dispatch sentinel in FragmentChain mode.
#[cfg(feature = "reassembly")]
const FRAG_SN_1: u64 = 11;
/// The one record the [`DataMode::FragmentChain`] chain carries, split across its two fragments:
/// an OAM of id 0 with a unit body (`N_MID_OAM`), a record this build reads off the wire without
/// a data codec and lends to its host.
#[cfg(feature = "reassembly")]
const CHAIN_RECORD: [u8; 2] = [0x1F, 0x00];
/// Non-consecutive SN the [`DataMode::FragmentChainOoo`] peer sends as the
/// second fragment (the expected next after FRAG_SN_0=10 is 11; sending 12
/// skips 11), tripping the strict-in-order `fragment.ooo` abort.
#[cfg(feature = "reassembly")]
const FRAG_SN_OOO: u64 = 12;
/// Iteration cap on the drive loop. The handshake + Frame complete in the
/// first ~3 iterations; the remainder spin the (no-op, with a frozen clock)
/// deadline branch. Bounds a regression so it fails fast instead of hanging.
const MAX_ITERS: usize = 64;
/// R311y813 — the fixture's per-handshake cookie nonce. Fixed, like
/// `acceptor_params`' signing key: the peer echoes the cookie the acceptor
/// really minted, so this e2e is nonce-VALUE-agnostic and only needs a nonce to
/// be installed at all (the slot's default denies). A deploy draws it per
/// handshake from the §5.I intrinsics RNG.
const FIXTURE_COOKIE_NONCE: u64 = 0x5A5A_5A5A_5A5A_5A5A;

/// R311y819 — this e2e's
/// [`EntropySource`](wz_session_core::entropy::EntropySource), and the reason the fixed value
/// above is now a FIXTURE rather than a deploy pattern.
///
/// Before this round the constant was handed straight to
/// `refresh_cookie_nonce`, which meant the only MCU shape in the tree
/// DEMONSTRATED installing a constant — and a board copying the demo inherited
/// one cookie per zid for its whole service life. The constant now reaches the
/// slot through the same port a real board plugs its TRNG into
/// (`SessionEntropy` of `wz::runtime_coop::session_runtime`, which the session's pump
/// draws from), so what a deploy copies is the seam, and what it replaces is this type.
///
/// It deliberately does NOT satisfy the port's stated contract — the bytes are
/// predictable — which is what the name says out loud. It is admissible here
/// for the same reason `acceptor_params` fixes the signing key: this e2e
/// asserts that the peer's echo of the REAL minted cookie passes the guard,
/// a property that holds for any nonce value and needs a deterministic one to
/// be reproducible on a frozen-clock board.
///
/// R2913 — PUBLIC, and no longer chosen inside the e2e: the source is the
/// CALLER's, as it is on a real board, so a profile with an entropy seam of
/// its own (FreeRTOS's `FreertosEntropy`) runs this e2e through that seam, and
/// a caller that has none says so by passing this.
pub struct FixtureEntropy;

impl wz_session_core::entropy::EntropySource for FixtureEntropy {
    fn try_fill_bytes(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        // Little-endian over the fixture constant, repeating — so a draw of 8
        // bytes reproduces FIXTURE_COOKIE_NONCE exactly through the trait's
        // fixed byte order, and the e2e's expectations are unchanged from the
        // pre-port shape.
        let src = FIXTURE_COOKIE_NONCE.to_le_bytes();
        for (i, slot) in buf.iter_mut().enumerate() {
            *slot = src[i % src.len()];
        }
        Ok(())
    }
}

/// The two endpoints of the e2e, on one network stack.
///
/// R2917. The acceptor's link is of the stack's own type, which is both the
/// session's outbound sink and the drive loop's inbound
/// [`SessionDatagramLink`], whether the stack keeps those as one object (a
/// Zephyr socket link) or as two in one cell (lwIP's driver and the input path
/// it pumps). The session owns it and lets it go as it ends; nothing on it is
/// counted. The crafted peer is a plain socket on the same stack.
///
/// Absent under `fixed-memory`: its link is a cell of the heap and its peer's
/// receive a `Vec`. The profile's e2e is `run_acceptor_e2e_fixed`, over
/// statics.
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
pub trait AcceptorTopology {
    /// The acceptor's link, of the stack's own type.
    type Link: SessionDatagramLink + BoxedLinkDriver + 'static;

    /// The acceptor's link as its session holds it
    /// (`wz::runtime_coop::ip_link::owned_link`): its owner, which the session
    /// keeps and lets go as it ends, and the reference the drive loop reads it
    /// through. Asked once, before the peer speaks. `None` when the stack or
    /// the heap has no room for it: the acceptor is never established.
    fn acceptor_link(&mut self) -> Option<OpenedLink<OwnedLink<Self::Link, OneTask>>>;

    /// The acceptor's link once its session ended, while it still stands: what
    /// the topology reads off it for its caller (its locators, a fault it
    /// kept), which nothing can read after. Nothing, by default.
    fn session_ended(&mut self, _link: &Self::Link) {}

    /// Send one datagram from the peer to the acceptor's [`SESSION_PORT`].
    fn peer_send(&mut self, bytes: &[u8]);

    /// The next datagram the peer has received, if any, after giving the
    /// stack the chance to deliver what the acceptor just sent.
    fn peer_try_recv(&mut self) -> Option<Vec<u8>>;
}

/// What the reactive peer sends after the handshake reaches `Established`, to
/// exercise the acceptor's data plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataMode {
    /// One whole `T_MID_FRAME` (the Stage 5 baseline data-plane proof).
    WholeFrame,
    /// A two-fragment `T_MID_FRAGMENT` chain the acceptor reassembles,
    /// re-parses, and dispatches as one `FramePayload`. Gated on the
    /// `reassembly` feature so this mode cannot be requested on a build that
    /// compiled the slot pool out — a build without reassembly literally
    /// has no `FragmentChain` variant to name (compile-time safety over a
    /// silent runtime no-op). The host reassembly test and the reassembly
    /// QEMU bin enable the feature.
    #[cfg(feature = "reassembly")]
    FragmentChain,
    /// The chain of [`FragmentChain`] with its sender stalled between the two fragments: the last
    /// one leaves a whole iteration of the acceptor's loop after the first was read, so what that
    /// loop ends by time is ended at the clock the caller's fragment hook moved on. Host-only: it
    /// needs a clock its caller moves, so the QEMU bin never requests it.
    ///
    /// [`FragmentChain`]: DataMode::FragmentChain
    #[cfg(feature = "reassembly")]
    FragmentChainStalled,
    /// A two-fragment chain whose second fragment carries a NON-CONSECUTIVE SN
    /// (FRAG_SN_0=10 then FRAG_SN_OOO=12, skipping 11). The strict-in-order
    /// policy (§2.5) aborts the chain on ingest (`fragment.ooo`), which
    /// surfaces as `IterationEvent::ReassemblyDropped(OutOfOrder)` — the
    /// abort-path proof. No advancing clock needed (the abort is immediate on
    /// the second fragment), so a frozen clock suffices. Gated on `reassembly`.
    #[cfg(feature = "reassembly")]
    FragmentChainOoo,
}

/// The verdict `run_acceptor_e2e_on` returns. The host test asserts
/// `EstablishedAndDispatched`; the QEMU bin maps it to a semihost exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceptorE2eOutcome {
    /// The acceptor reached `Established` (cookie round-trip verified) AND
    /// the post-handshake application Frame was dispatched to the app layer.
    EstablishedAndDispatched,
    /// The acceptor never entered `Established` — the handshake stalled
    /// (admission denial, cookie mismatch, or a wire/decode fault).
    NotEstablished,
    /// `Established` was reached but the application Frame never surfaced as
    /// a `FramePayload` dispatch (data-plane fault).
    FrameNotDispatched,
    /// `Established` was reached and a reassembly chain was started, but its
    /// continuation never arrived; the deadline sweep evicted the chain
    /// (`ReassemblyTimeout`) instead of a dispatch completing. The expected
    /// verdict for [`DataMode::FragmentChainStalled`] — distinct from
    /// `FrameNotDispatched` (a fault) because the timeout is the correct
    /// outcome for an abandoned chain.
    ReassemblyTimedOut,
    /// `Established` was reached and a reassembly chain was started, but a
    /// fragment ingest aborted/refused it (`IterationEvent::ReassemblyDropped`)
    /// instead of completing — e.g. the out-of-order abort. The expected
    /// verdict for [`DataMode::FragmentChainOoo`].
    ReassemblyDropped,
}

/// The full e2e result: the [`AcceptorE2eOutcome`] verdict plus per-stage
/// diagnostics. The host test asserts on `outcome` (and prints the rest on
/// failure); the QEMU bin maps `outcome` to a semihost exit code (and can
/// print the diagnostics so a stalled handshake is locatable on target).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceptorE2eReport {
    pub outcome: AcceptorE2eOutcome,
    /// Acceptor FSM advances dispatched (InitSyn + OpenSyn admitted = 2).
    pub advanced_fsm: u32,
    /// Inbound dispatches denied by an admission guard (cookie mismatch /
    /// half-open / rate) — surface as `SideEffectOnly`.
    pub side_effect: u32,
    /// Application `FramePayload` dispatches.
    pub frame_payload: u32,
    /// Records lent at the mode's expected SN. WholeFrame's empty payload lends
    /// none; a reassembled FragmentChain lends its one record, so the host
    /// reassembly test asserts the chain's bytes rejoined into a record, not
    /// just that the chain completed.
    pub data_dispatch_msg_count: usize,
    /// Records lent at any SN, and the SN of the last one: what the data delivered, read apart
    /// from the SN it was expected at.
    pub records_lent: u32,
    pub last_lent_sn: Option<u64>,
    /// Wire/codec parse errors surfaced during dispatch.
    pub parse_error: u32,
    /// Reassembly chains evicted by the deadline sweep
    /// (`IterationEvent::ReassemblyTimeout`). Non-zero only when a chain was
    /// started and abandoned — the `FragmentChainStalled` mode's success
    /// signal; 0 for `WholeFrame` / `FragmentChain` (which complete in time).
    pub reassembly_timed_out: u32,
    /// Reassembly chains dropped at ingest (`IterationEvent::ReassemblyDropped`
    /// — out-of-order / capacity abort, or quota / pool refusal). Non-zero in
    /// the `FragmentChainOoo` mode (an OutOfOrder abort); 0 otherwise.
    pub reassembly_dropped: u32,
    /// The reason of the most recent reassembly drop (`None` if none). Lets a
    /// test assert the SPECIFIC reason (e.g. `OutOfOrder`) rather than only
    /// that a drop occurred.
    pub last_drop_reason: Option<ReassemblyDropReason>,
    /// The peer read the acceptor's `InitAck` off its socket.
    pub peer_initack_seen: bool,
    /// Length of the cookie the peer extracted from that `InitAck` (0 = none).
    pub peer_cookie_len: usize,
    /// The peer echoed the cookie in an `OpenSyn`.
    pub peer_opensyn_sent: bool,
    /// The peer read the acceptor's `OpenAck` (acceptor is `Established`).
    pub peer_openack_seen: bool,
    /// The peer sent the post-handshake application Frame.
    pub peer_frame_sent: bool,
    /// Total datagrams the peer socket received (any kind / parse result).
    pub peer_rx_count: u32,
    /// Acceptor `send_init_ack_with_cookie` action fires (trace counter).
    pub init_ack_action_fired: u32,
    /// Acceptor `send_open_ack` action fires (trace counter).
    pub open_ack_action_fired: u32,
}

/// The stage a running acceptor e2e is WAITING in, announced once on entering
/// it through `run_acceptor_e2e_on_with_progress`.
///
/// R3189 (open-debt item 815). The e2e is one call to a bare-metal image, and a
/// guest that stops making progress inside it (the SysTick-versus-spinlock
/// deadlock of item 815 was exactly that) used to leave the harness one line,
/// `... e2e starting`, and a 30 s timeout: no way to tell a handshake that never
/// got its `InitAck` from one that stalled after `OpenAck`. The image prints
/// [`AcceptorStage::name`] on each entry, so the LAST such line a hung boot
/// printed is the stage it is stalled in.
///
/// The stages are the reactive peer's waits, in handshake order. A stage that
/// is never entered (the run failed earlier) is not announced, which is the
/// information a reader wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AcceptorStage {
    /// `InitSyn` sent; waiting for the acceptor's `InitAck` (and its cookie).
    AwaitInitAck,
    /// `OpenSyn` sent with the round-tripped cookie; waiting for `OpenAck`.
    AwaitOpenAck,
    /// The post-handshake data sent; waiting for the acceptor to dispatch it
    /// (or for the drive loop's iteration cap to end the run).
    AwaitDispatch,
}

impl AcceptorStage {
    /// A short stable token for the stage, for a console line.
    pub const fn name(self) -> &'static str {
        match self {
            AcceptorStage::AwaitInitAck => "await-initack",
            AcceptorStage::AwaitOpenAck => "await-openack",
            AcceptorStage::AwaitDispatch => "await-dispatch",
        }
    }
}

/// The reactive peer's handshake state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeerPhase {
    /// Sent `InitSyn`; waiting for the acceptor's `InitAck` to read its
    /// minted cookie.
    AwaitInitAck,
    /// Echoed the cookie in `OpenSyn`; waiting for `OpenAck` (the acceptor is
    /// now `Established`) before sending the application Frame.
    AwaitOpenAck,
    /// The first fragment of a stalled chain sent; waiting for the acceptor to read it.
    #[cfg(feature = "reassembly")]
    AwaitFragmentRead,
    /// The acceptor read it in the iteration that is ending.
    #[cfg(feature = "reassembly")]
    FragmentRead,
    /// An iteration of the acceptor's loop passed since: the last fragment leaves.
    #[cfg(feature = "reassembly")]
    SendsLast,
    /// Application data sent; nothing further for the peer to do.
    Done,
}

/// The reactive peer and the counters of one run: everything the e2e decides that does
/// not depend on how the acceptor's session is held. The heap form keeps one on its
/// stack and the fixed-memory form in a `static` (S9c); both feed it the drive loop's
/// events and the datagrams the peer receives, and both read the verdict off it, so the
/// two forms cannot disagree about what a handshake that reached `Established` is.
pub(crate) struct Run {
    data_mode: DataMode,
    /// The SN the data dispatch surfaces at: the whole-frame SN, or — for a
    /// reassembled chain — the final fragment's SN (the SN the walk of the
    /// rejoined message reports it at).
    /// The ooo chain never completes, so its value is inert.
    expected_data_sn: u64,
    peer_phase: PeerPhase,
    frame_dispatched: bool,
    advanced_fsm: u32,
    side_effect: u32,
    frame_payload: u32,
    data_dispatch_msg_count: usize,
    records_lent: u32,
    last_lent_sn: Option<u64>,
    parse_error: u32,
    reassembly_timed_out: u32,
    reassembly_dropped: u32,
    last_drop_reason: Option<ReassemblyDropReason>,
    peer_initack_seen: bool,
    peer_cookie_len: usize,
    peer_opensyn_sent: bool,
    peer_openack_seen: bool,
    peer_frame_sent: bool,
    peer_rx_count: u32,
}

impl Run {
    /// A run that has seen nothing, for `data_mode`.
    pub(crate) const fn new(data_mode: DataMode) -> Self {
        Self {
            data_mode,
            expected_data_sn: match data_mode {
                DataMode::WholeFrame => DATA_FRAME_SN,
                #[cfg(feature = "reassembly")]
                DataMode::FragmentChain
                | DataMode::FragmentChainStalled
                | DataMode::FragmentChainOoo => FRAG_SN_1,
            },
            peer_phase: PeerPhase::AwaitInitAck,
            frame_dispatched: false,
            advanced_fsm: 0,
            side_effect: 0,
            frame_payload: 0,
            data_dispatch_msg_count: 0,
            records_lent: 0,
            last_lent_sn: None,
            parse_error: 0,
            reassembly_timed_out: 0,
            reassembly_dropped: 0,
            last_drop_reason: None,
            peer_initack_seen: false,
            peer_cookie_len: 0,
            peer_opensyn_sent: false,
            peer_openack_seen: false,
            peer_frame_sent: false,
            peer_rx_count: 0,
        }
    }

    /// One event of the acceptor's drive loop. `on_fragment` is called for a
    /// dispatched fragment (it only fires under `reassembly`).
    pub(crate) fn event(&mut self, event: IterationEvent<'_, '_>, on_fragment: &mut dyn FnMut()) {
        // The hook only fires under `reassembly`, the one build that stages a
        // fragment; reference it so the non-reassembly build does not flag an unused param.
        #[cfg(not(feature = "reassembly"))]
        let _ = &on_fragment;
        match event {
            IterationEvent::Poll(outcome) => match outcome {
                DriverLoopOutcome::AdvancedFsm => self.advanced_fsm += 1,
                DriverLoopOutcome::SideEffectOnly => self.side_effect += 1,
                DriverLoopOutcome::ParseError(_) => self.parse_error += 1,
                // A frame that handed no record (the fixture's application Frame carries
                // none); where there is no allocator the session reports it as an empty frame.
                #[cfg(feature = "heap")]
                DriverLoopOutcome::FramePayload { sn, .. } => {
                    self.frame_payload += 1;
                    if *sn == self.expected_data_sn {
                        self.frame_dispatched = true;
                    }
                }
                #[cfg(not(feature = "heap"))]
                DriverLoopOutcome::EmptyFrame { sn, .. } => {
                    self.frame_payload += 1;
                    if *sn == self.expected_data_sn {
                        self.frame_dispatched = true;
                    }
                }
                _ => {}
            },
            // A record the data delivered, lent where its frame (or rejoined chain) lies.
            IterationEvent::InPlace(record) => {
                self.records_lent += 1;
                self.last_lent_sn = Some(record.sn());
                if record.sn() == self.expected_data_sn {
                    self.frame_dispatched = true;
                    self.data_dispatch_msg_count += 1;
                }
            }
            // A fragment was read where the link held it, and staged. Notify the caller's hook:
            // the stalled host test moves its clock on by it; every other caller passes a no-op.
            #[cfg(feature = "reassembly")]
            IterationEvent::InPlaceFragment(_) => {
                if self.peer_phase == PeerPhase::AwaitFragmentRead {
                    self.peer_phase = PeerPhase::FragmentRead;
                }
                on_fragment();
            }
            // The deadline sweep evicted an abandoned chain — count it (the
            // FragmentChainStalled verdict).
            IterationEvent::ReassemblyTimeout(n) => self.reassembly_timed_out += n as u32,
            // A fragment ingest aborted/refused a chain — count it + record
            // the reason (the FragmentChainOoo verdict asserts OutOfOrder).
            IterationEvent::ReassemblyDropped(reason) => {
                self.reassembly_dropped += 1;
                self.last_drop_reason = Some(reason);
            }
            _ => {}
        }
    }

    /// The peer received `reply`: advance its handshake state machine, sending
    /// through `send` and announcing the stage it moves to through `on_stage`.
    pub(crate) fn react(
        &mut self,
        reply: &[u8],
        send: &mut dyn FnMut(&[u8]),
        on_stage: &mut dyn FnMut(AcceptorStage),
    ) {
        self.peer_rx_count += 1;
        match (self.peer_phase, parse_inbound(reply)) {
            // InitAck arrived — echo its minted cookie in OpenSyn.
            (
                PeerPhase::AwaitInitAck,
                Ok(InboundFrame::Init {
                    is_ack: true, body, ..
                }),
            ) => {
                self.peer_initack_seen = true;
                if let Some(cookie) = body.cookie.into_option() {
                    self.peer_cookie_len = cookie.len();
                    send(wires::opensyn(&cookie, LEASE_MS).as_slice());
                    self.peer_opensyn_sent = true;
                    self.peer_phase = PeerPhase::AwaitOpenAck;
                    on_stage(AcceptorStage::AwaitOpenAck);
                }
            }
            // OpenAck arrived — the acceptor is Established; send the
            // application data (whole Frame, or a fragment chain the
            // acceptor reassembles).
            (PeerPhase::AwaitOpenAck, Ok(InboundFrame::Open { is_ack: true, .. })) => {
                self.peer_openack_seen = true;
                self.peer_phase = PeerPhase::Done;
                match self.data_mode {
                    DataMode::WholeFrame => {
                        send(wires::frame(DATA_FRAME_SN, true).as_slice());
                    }
                    #[cfg(feature = "reassembly")]
                    DataMode::FragmentChain => {
                        // A reliable two-fragment chain that splits one record
                        // across its fragments: only the rejoined bytes hold it,
                        // which the acceptor lends at the final fragment's SN.
                        send(wires::fragment(true, true, FRAG_SN_0, &CHAIN_RECORD[..1]).as_slice());
                        send(
                            wires::fragment(true, false, FRAG_SN_1, &CHAIN_RECORD[1..]).as_slice(),
                        );
                    }
                    #[cfg(feature = "reassembly")]
                    DataMode::FragmentChainStalled => {
                        // The last fragment leaves in a later turn of the peer's (`peer_turn`).
                        send(wires::fragment(true, true, FRAG_SN_0, &CHAIN_RECORD[..1]).as_slice());
                        self.peer_phase = PeerPhase::AwaitFragmentRead;
                    }
                    #[cfg(feature = "reassembly")]
                    DataMode::FragmentChainOoo => {
                        // First fragment (sn=10, more=1) arms the chain;
                        // the second carries a NON-CONSECUTIVE sn=12
                        // (skipping the expected 11), so strict in-order
                        // aborts the chain (fragment.ooo) on ingest.
                        send(wires::fragment(true, true, FRAG_SN_0, &[0x01]).as_slice());
                        send(wires::fragment(true, true, FRAG_SN_OOO, &[0x02]).as_slice());
                    }
                }
                self.peer_frame_sent = true;
                on_stage(AcceptorStage::AwaitDispatch);
            }
            _ => {}
        }
    }

    /// The peer's turn at the end of an iteration of the acceptor's loop, whatever the acceptor
    /// sent it: a stalled sender goes on with its chain once a whole iteration passed since the
    /// first fragment was read.
    pub(crate) fn peer_turn(&mut self, send: &mut dyn FnMut(&[u8])) {
        #[cfg(not(feature = "reassembly"))]
        let _ = send;
        #[cfg(feature = "reassembly")]
        match self.peer_phase {
            PeerPhase::FragmentRead => self.peer_phase = PeerPhase::SendsLast,
            PeerPhase::SendsLast => {
                send(wires::fragment(true, false, FRAG_SN_1, &CHAIN_RECORD[1..]).as_slice());
                self.peer_phase = PeerPhase::Done;
            }
            _ => {}
        }
    }

    /// The verdict, given whether the acceptor reached `Established` and how often
    /// its `InitAck` and `OpenAck` actions fired (its trace counters).
    pub(crate) fn report(
        &self,
        established: bool,
        init_ack_action_fired: u32,
        open_ack_action_fired: u32,
    ) -> AcceptorE2eReport {
        let outcome = if !established {
            AcceptorE2eOutcome::NotEstablished
        } else if self.frame_dispatched {
            AcceptorE2eOutcome::EstablishedAndDispatched
        } else if self.reassembly_timed_out > 0 {
            // Established, no dispatch, but a chain was evicted on its deadline —
            // the abandoned-chain timeout path, not a fault.
            AcceptorE2eOutcome::ReassemblyTimedOut
        } else if self.reassembly_dropped > 0 {
            // Established, no dispatch, but a chain was aborted/refused at ingest
            // (e.g. out-of-order) — the malformed-stream drop path, not a fault.
            AcceptorE2eOutcome::ReassemblyDropped
        } else {
            AcceptorE2eOutcome::FrameNotDispatched
        };
        AcceptorE2eReport {
            outcome,
            advanced_fsm: self.advanced_fsm,
            side_effect: self.side_effect,
            frame_payload: self.frame_payload,
            data_dispatch_msg_count: self.data_dispatch_msg_count,
            records_lent: self.records_lent,
            last_lent_sn: self.last_lent_sn,
            parse_error: self.parse_error,
            reassembly_timed_out: self.reassembly_timed_out,
            reassembly_dropped: self.reassembly_dropped,
            last_drop_reason: self.last_drop_reason,
            peer_initack_seen: self.peer_initack_seen,
            peer_cookie_len: self.peer_cookie_len,
            peer_opensyn_sent: self.peer_opensyn_sent,
            peer_openack_seen: self.peer_openack_seen,
            peer_frame_sent: self.peer_frame_sent,
            peer_rx_count: self.peer_rx_count,
            init_ack_action_fired,
            open_ack_action_fired,
        }
    }
}

/// Drive the acceptor session e2e over `topology` to a verdict.
///
/// `clock_source` is the monotonic time the [`CoopRuntime`] and the lease
/// comparator read. The host test passes a frozen clock (no deadline ever
/// fires, so the run is fully deterministic); a QEMU image passes its board
/// clock (real ms, but the handshake completes in a few iterations, far under
/// any deadline).
///
/// `data_mode` selects what the reactive peer sends post-`Established`: a
/// whole [`DataMode::WholeFrame`] or a reassembled chain. Both verdicts
/// assert the data dispatch surfaced as a `FramePayload` (at
/// [`DATA_FRAME_SN`] / [`FRAG_SN_1`] respectively); a chain additionally
/// exercises the `ReassemblyDispatcher` ingest + sweep and requires the
/// `reassembly` feature on the build.
///
/// `on_fragment` fires once per fragment the session reads
/// (`IterationEvent::InPlaceFragment`), BEFORE the reassembly ingest arms or continues the chain
/// (the arm reads the pre-call `now_ms`). It is a neutral seam: the QEMU images and the
/// completion/ooo host tests pass a no-op; the `FragmentChainStalled` host
/// test passes a closure that moves its own controllable clock on while the
/// chain is open. Only fires under the `reassembly` feature.
///
/// `entropy` (R2913) is the profile's entropy source, installed through the
/// MCU construction seam: the per-handshake cookie nonce and the cookie
/// signing key are drawn from it. A board passes its own; a caller with no
/// source passes [`FixtureEntropy`] by name.
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
pub fn run_acceptor_e2e_on<T, C, E, H>(
    topology: T,
    clock_source: C,
    entropy: E,
    data_mode: DataMode,
    on_fragment: H,
) -> AcceptorE2eReport
where
    T: AcceptorTopology,
    C: ClockSource + 'static,
    E: wz_session_core::entropy::EntropySource + Send + 'static,
    H: FnMut(),
{
    run_acceptor_e2e_on_with_progress(
        topology,
        clock_source,
        entropy,
        data_mode,
        on_fragment,
        |_stage| {},
    )
}

/// [`run_acceptor_e2e_on`] that also announces each [`AcceptorStage`] through
/// `on_stage` as the e2e ENTERS it (R3189, open-debt item 815).
///
/// `on_stage` runs inside the drive loop, so it must be cheap and must not
/// block: a bare-metal image prints one console line, a host test pushes into
/// a vector. A caller that wants no announcements uses
/// [`run_acceptor_e2e_on`], which passes a no-op that compiles away.
///
/// The announcements are ordered and each fires at most once per run:
/// [`AcceptorStage::AwaitInitAck`] right after the opening `InitSyn`,
/// [`AcceptorStage::AwaitOpenAck`] when the cookie is read off the `InitAck`,
/// [`AcceptorStage::AwaitDispatch`] when the data is sent after `OpenAck`.
#[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
pub fn run_acceptor_e2e_on_with_progress<T, C, E, H, S>(
    mut topology: T,
    clock_source: C,
    entropy: E,
    data_mode: DataMode,
    mut on_fragment: H,
    mut on_stage: S,
) -> AcceptorE2eReport
where
    T: AcceptorTopology,
    C: ClockSource + 'static,
    E: wz_session_core::entropy::EntropySource + Send + 'static,
    H: FnMut(),
    S: FnMut(AcceptorStage),
{
    // The hook only fires under `reassembly` (the Fragment outcome is gated);
    // reference it so the non-reassembly build does not flag an unused param.
    #[cfg(not(feature = "reassembly"))]
    let _ = &mut on_fragment;

    // ── The session machinery (shared SSOT). The pump reads the actions' own
    //    clock, so the loop and the actions share one epoch (R263).
    // A runtime the heap has no room for runs no session: the acceptor is never established.
    let Some(runtime) = CoopRuntime::try_new(clock_source) else {
        return Run::new(data_mode).report(false, 0, 0);
    };
    let clock = CoopTime::new(&runtime);
    // R311y819 — the session draws its cookie nonce from the supplied
    // `EntropySource`, handed to its pump below, as an AP session draws
    // from `getrandom`.
    let mut entropy = entropy;
    let params = acceptor_params(&mut entropy, &resolve_policy(), &resolve_limits());
    // A link or a bundle there is no room for runs no session: the acceptor is never
    // established. The link is the session's, and its actions send through a gate beside them,
    // which a handle on the actions kept past the session finds retired.
    let Some(opened) = topology.acceptor_link() else {
        return Run::new(data_mode).report(false, 0, 0);
    };
    let Ok((key, link)) = owned_actions::<C, T::Link, Shared, _>(opened, params, clock) else {
        return Run::new(data_mode).report(false, 0, 0);
    };

    // Open the handshake: the initiator's first move. The reactive peer
    // drives OpenSyn + the application data off the acceptor's real replies.
    topology.peer_send(wires::initsyn().as_slice());
    on_stage(AcceptorStage::AwaitInitAck);

    // The reactive peer and the counters of the run: the part of the e2e that does not
    // depend on how the session is held, so the fixed-memory form runs the same one.
    let mut run = Run::new(data_mode);

    // The same sequence `run_session` runs — one executor pass, then one
    // `step` — with the peer given its turn after every iteration.
    // A source or a pump the heap has no room for runs no session: the acceptor is never
    // established.
    let Ok(entropy) = wz::runtime_coop::session_runtime::SessionEntropy::try_new(entropy) else {
        return run.report(false, 0, 0);
    };
    let Some(mut pump) = OwnedPump::try_new(
        runtime.with_driver(),
        link,
        entropy,
        SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: Some(MAX_ITERS),
        },
    ) else {
        return run.report(false, 0, 0);
    };
    loop {
        pump.runtime().run_until_idle();
        let finished = pump.step(&mut |event: IterationEvent<'_, '_>| {
            run.event(event, &mut on_fragment);
        });

        // The reactive peer: take whatever the acceptor has sent it and
        // advance the peer SM.
        while let Some(reply) = topology.peer_try_recv() {
            run.react(
                &reply,
                &mut |bytes| topology.peer_send(bytes),
                &mut on_stage,
            );
        }
        run.peer_turn(&mut |bytes| topology.peer_send(bytes));

        if finished.is_some() {
            break;
        }
    }
    // The link stands until the pump goes: the topology reads it now, the last time anything can.
    topology.session_ended(pump.link());

    // Read through the session's key while the pump keeps its actions.
    let read = pump
        .runtime()
        .held(key)
        .with(|actions| (actions.trace_snapshot(), actions.is_established()));
    let Some((trace, established)) = read else {
        return run.report(false, 0, 0);
    };
    run.report(
        established,
        trace.send_init_ack_with_cookie,
        trace.send_open_ack,
    )
}

/// Acceptor session params. The signing key (>= 32 bytes) backs the
/// HMAC-SHA256 cookie the acceptor mints on `InitAck` and verifies on
/// `OpenSyn`; the peer never needs it (it reads the minted cookie off the
/// wire). Mirrors `wz_session_lwip::session_drive` test params.
///
/// R2913 — the key is drawn from the caller's `entropy`, the same source the
/// cookie nonce comes from, so a board that supplies a source gets both
/// secrets from it. A source that cannot produce the key stops the e2e loudly:
/// a session with no signing key would admit nothing.
///
/// `policy` is the snapshot the e2e resolved for its session ([`resolve_policy`]): the session's
/// machines read it, and its queue is made from it. `limits` is the snapshot of its limits
/// ([`resolve_limits`]), which the session's tables are held to.
pub(crate) fn acceptor_params(
    entropy: &mut impl wz_session_core::entropy::EntropySource,
    policy: &SessionPolicy,
    limits: &SessionLimits,
) -> SessionInitParams {
    SessionInitParams {
        whatami: WhatAmI::Peer,
        // A constant zid, checked when the build is made. `cookie_bytes` is the profile's own
        // spelling of the cookie (a `Vec` on the growable backing, a fixed buffer under
        // `bounded-heapless`), so the same fixture serves both profiles.
        zid: const { SessionZid::from_array([0x0A, 0x0B, 0x0C, 0x0D]) },
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 1024,
        lease_ms: LEASE_MS.into(),
        keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
        initial_sn: 0,
        cookie: cookie_bytes([0u8; 16]),
        // R311y820 — through the SAME §2.5 port the cookie nonce uses, so this
        // fixture demonstrates the production shape rather than the literal a
        // board would otherwise copy.
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            policy,
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        policy: *policy,
        limits: *limits,
        cookie_signing_key: SigningKey::from_entropy(entropy)
            .expect("the entropy source produced no signing key")
            .into(),
        region: None,
    }
}

/// The snapshot of the e2e's acceptor session. The e2e opens that session from parameters of its
/// own ([`acceptor_params`]), so it is the session's creator, and this is where it resolves the
/// snapshot: the build defaults until it reads a run-time document.
pub(crate) fn resolve_policy() -> SessionPolicy {
    SessionPolicy::defaults()
}

/// The limits of the e2e's acceptor session, which its tables are held to. Resolved where the
/// policy is, by the session's creator: the build's values until it reads a run-time document.
pub(crate) fn resolve_limits() -> SessionLimits {
    SessionLimits::defaults()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::policy::TxNoProgressDeadline;

    /// The acceptor's session reads the snapshot the e2e hands it and not the build: each value
    /// of `tx-no-progress-deadline` the build's domain holds, selected and handed in, is the value
    /// the session's snapshot and its queue carry.
    #[test]
    fn the_acceptor_session_carries_the_snapshot_it_is_handed() {
        let mut built = 0;
        for on in [false, true] {
            let mut policy = SessionPolicy::defaults();
            if policy
                .select_tx_no_progress_deadline(TxNoProgressDeadline::from(on))
                .is_err()
            {
                // The build's domain leaves this value out: no creator can hand it.
                continue;
            }
            let params = acceptor_params(&mut FixtureEntropy, &policy, &resolve_limits());
            assert_eq!(params.policy, policy);
            assert_eq!(params.tx_queue.no_progress_us.is_some(), on, "{on}");
            built += 1;
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }

    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    #[derive(Clone, Copy, Default)]
    struct Stopped;

    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    impl ClockSource for Stopped {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// The link of a topology that never opens one.
    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    struct Unopened;

    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    impl SessionDatagramLink for Unopened {
        fn service(&self) {}
        fn next_unit(&self) -> Option<wz::runtime_coop::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: wz::runtime_coop::session_drive::HeldUnit,
            _after: wz::runtime_coop::session_drive::AfterUnit,
        ) -> bool {
            false
        }
    }

    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    impl BoxedLinkDriver for Unopened {
        fn send_blocking(
            &self,
            _bytes: &[u8],
            _reliability: wz_session_core::reliability::Reliability,
        ) -> wz_session_core::link::LinkSendOutcome {
            wz_session_core::link::LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// A topology whose stack has no room for the acceptor's link, which counts what its peer
    /// sends.
    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    struct NoRoom {
        peer_sent: u32,
    }

    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    impl AcceptorTopology for &mut NoRoom {
        type Link = Unopened;

        fn acceptor_link(&mut self) -> Option<OpenedLink<OwnedLink<Unopened, OneTask>>> {
            None
        }

        fn peer_send(&mut self, _bytes: &[u8]) {
            self.peer_sent += 1;
        }

        fn peer_try_recv(&mut self) -> Option<Vec<u8>> {
            None
        }
    }

    /// An acceptor whose stack has no room for its link runs no session: the verdict is that it
    /// was never established, and the peer is never asked to speak. Turned red by an e2e that
    /// opens the handshake before it holds the acceptor's link, or reads a refused link as one.
    #[cfg(all(feature = "heap", not(feature = "fixed-memory")))]
    #[test]
    fn an_acceptor_with_no_room_for_its_link_is_never_established_and_its_peer_is_silent() {
        let mut topology = NoRoom { peer_sent: 0 };
        let report = run_acceptor_e2e_on(
            &mut topology,
            Stopped,
            FixtureEntropy,
            DataMode::WholeFrame,
            || {},
        );
        assert_eq!(report.outcome, AcceptorE2eOutcome::NotEstablished);
        assert_eq!(topology.peer_sent, 0, "the peer opened no handshake");
    }
}

// The synthetic handshake wires (craft_initsyn / craft_opensyn) + the
// application Frame (craft_frame) come from `wz_session_wire_fixtures`, the
// no_std SSOT shared with the wz-runtime-tokio session-FSM drive tests, so
// both profiles inspect byte-identical independent-oracle frames.
