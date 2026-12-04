// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `run_session` — the synchronous MCU session drive loop, on lwIP.
//!
//! R2915 — the loop itself is `wz_runtime_coop::session_drive`, generic over
//! the network stack. This module is lwIP's side of that seam:
//! [`LwipSessionLink`] implements `SessionDatagramLink` (pump lwIP's input
//! path; take the peer's next datagram from the [`LwipUdpDriver`](crate::driver::LwipUdpDriver)),
//! and `run_session` keeps the lwIP-typed signature its callers write, handing the link to the
//! shared loop. A session spawned as a task runs over a link of [`crate::LwipLinks`], which its
//! sink owns: `session_actions` builds its actions over the link and `spawn_session` hosts its
//! pump (`wz_runtime_coop::owned_session`); neither is on the `session-slot` profile.

use core::ops::Deref;

use wz_link_lwip::LwipLink;
use wz_runtime_coop::session_drive::{self as coop_drive, SessionDatagramLink};
pub use wz_runtime_coop::session_drive::{SessionDriveConfig, SessionRole};
// What the drive functions below name. `run_session` is absent under
// `session-slot` with `reassembly`, and with it every one of these.
#[cfg(feature = "alloc")]
use wz_runtime_coop::link_storage::{copied_receive, RxDrops};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::owned_session::{owned_actions, spawn_owned_session, HeldKey, HeldRefused};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::session_drive::OpenedLink;
#[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
use wz_runtime_coop::session_runtime::{SessionEntropy, SessionHandle};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::sync::Shared;
#[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
use wz_runtime_coop::{ClockSource, CoopRuntime, CoopTime};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::{CoopLocalJoinHandle, CoopLocalSet};
#[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
use wz_session_core::driver_loop::{DriverOutcome, IterationEvent};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::link::BoxedLinkDriver;
#[cfg(feature = "alloc")]
use wz_session_core::link::RxFrame;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::session_init_params::SessionInitParams;

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::session_timeouts::SessionTimeouts;

use crate::driver::DriverHandle;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::links::{LwipLinkParts, LwipPump};

/// lwIP's [`SessionDatagramLink`]: the `NO_SYS` stack is pumped from the
/// loop's own thread, and inbound datagrams come off the session socket the
/// [`LwipUdpDriver`](crate::driver::LwipUdpDriver) shares with the outbound send seam.
///
/// Generic over the link handle `L` rather than borrowing `&LwipLink`,
/// because the two drivers hold the link differently: the synchronous loop
/// borrows one off the caller's stack (`&LwipLink`), while a spawned task
/// must be `'static` and therefore owns a share (`Rc<LwipLink>`). A
/// `Deref<Target = LwipLink>` bound admits both at no runtime cost.
pub struct LwipSessionLink<L: Deref<Target = LwipLink>> {
    link: L,
    driver: DriverHandle,
    /// `session-slot`: the lane of the listener this session was accepted by. A
    /// session accepted on a listener reads from the one socket every such
    /// session shares, and its driver takes only the datagrams its own peer
    /// sent, leaving the others' for them; the lane holds that peer for the
    /// listener, and is given back when this link drops, which is when the
    /// session's pump does. Held for that drop and never read.
    #[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
    _lane: Option<crate::listener::LaneGuard>,
    /// The datagrams the copying receive let go of for want of heap room, until the loop takes
    /// them.
    #[cfg(feature = "alloc")]
    rx_drops: RxDrops,
}

impl<L: Deref<Target = LwipLink>> LwipSessionLink<L> {
    /// Pair the lwIP link whose input path is pumped with the driver whose
    /// socket carries the session.
    pub fn new(link: L, driver: DriverHandle) -> Self {
        Self {
            link,
            driver,
            #[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
            _lane: None,
            #[cfg(feature = "alloc")]
            rx_drops: RxDrops::new(),
        }
    }

    /// [`Self::new`] for a session a listener accepted: `driver` reads and sends
    /// through the listener's socket, bound to the peer the listener reserved
    /// `lane` for, and the link keeps the lane for as long as the session runs.
    #[cfg(all(feature = "session-slot", feature = "session-unicast-accept"))]
    pub fn with_lane(link: L, driver: DriverHandle, lane: crate::listener::LaneGuard) -> Self {
        debug_assert_eq!(
            driver.peer(),
            Some(lane.peer()),
            "a listener binds the driver of an admitted session to its lane's peer"
        );
        Self {
            link,
            driver,
            _lane: Some(lane),
            #[cfg(feature = "alloc")]
            rx_drops: RxDrops::new(),
        }
    }
}

impl<L: Deref<Target = LwipLink>> SessionDatagramLink for LwipSessionLink<L> {
    fn service(&self) {
        // Drive the lwIP input path (loopback / QEMU shape). Real-NIC
        // deploys drive netif input from the RX ISR instead of
        // poll_loopback (carry tail).
        self.link.poll_loopback();
        self.link.check_timeouts();
    }

    // The copying receive is the heap profile's: its frame is an owned `RxFrame`,
    // copied from where the lending receive below holds the datagram, and a
    // datagram the heap has no room for is dropped and counted. The driver hands
    // over its peer's datagrams only (and binds an acceptor at its first
    // `InitSyn`), so every reply goes to the peer.
    #[cfg(feature = "alloc")]
    fn try_recv(&self) -> Option<RxFrame> {
        copied_receive(self, &self.rx_drops)
    }

    #[cfg(feature = "alloc")]
    fn take_rx_dropped(&self) -> usize {
        self.rx_drops.take()
    }

    // The datagram is lent where the session socket's receive queue holds it:
    // no heap copy, and no slot-sized value on the stack under the dispatch.
    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.driver.recv_with(f)
    }
}

/// The shared pump, over an lwIP link held as `L`.
pub type SessionPump<C, L> = coop_drive::SessionPump<C, LwipSessionLink<L>>;

/// The pump table of an lwIP image under `session-slot`: `N` cells, each holding
/// the pump of one session over an lwIP link held as `L` (a `&'static LwipLink`,
/// the image's own). Declared in a `static`, as the session slot table is.
#[cfg(feature = "session-slot")]
pub type PumpSlots<C, L, const N: usize> =
    coop_drive::PumpSlots<C, LwipSessionLink<L>, N, crate::driver::LwipUdpDriver>;

/// Drive one logical session over the lwIP link to a terminal FSM state (or
/// the `config.max_iters` cap) — `wz_runtime_coop::session_drive::run_session`
/// over [`LwipSessionLink`].
///
/// - `link` — the [`LwipLink`] paired with its driver ([`LwipSessionLink::new`]):
///   `poll_loopback` + `check_timeouts` drive the lwIP input path each tick (the
///   loopback / QEMU shape — a real multi-NIC deploy drives netif input from the RX
///   ISR instead), and the concrete [`LwipUdpDriver`](crate::driver::LwipUdpDriver)
///   reads its peer's datagrams; the same driver lives inside `actions` as the
///   session's link sink (`Rc<dyn BoxedLinkDriver>`, or under `session-slot` a
///   reference into the slot that holds both) for the outbound send seam.
///
/// The other parameters are the shared loop's.
///
/// Absent under `session-slot` with `reassembly`, as the shared loop is.
#[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
pub fn run_session<C, F>(
    runtime: &CoopRuntime<C>,
    link: LwipSessionLink<&LwipLink>,
    actions: &SessionHandle<C>,
    entropy: SessionEntropy,
    clock: &CoopTime<C>,
    config: SessionDriveConfig,
    on_event: F,
) -> DriverOutcome
where
    C: ClockSource,
    F: FnMut(IterationEvent<'_, '_>),
{
    coop_drive::run_session(runtime, link, actions, entropy, clock, config, on_event)
}

/// A session over a link of [`crate::LwipLinks`] as [`session_actions`] makes it on the clock `C`:
/// the key the program reads it through, and what the session's task keeps of the link and the
/// actions.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipSession<C> = (HeldKey<C, dyn BoxedLinkDriver, Shared>, LwipLinkParts<C>);

/// A session over `opened`, a link of [`crate::LwipLinks`] its sink owns, opened with `params`
/// on `clock`: the key the program reads the session through (`CoopRuntime::held`), and what the
/// session's task keeps of the link and the actions ([`LwipLinkParts`]):
/// `wz_runtime_coop::owned_session::owned_actions` over lwIP's open set. The actions send through
/// a gate kept beside them and go with the parts, so a key read after the session's task let them
/// go reads nothing. [`HeldRefused`] when the heap has no room for them or the runtime holds as
/// many sessions as it may, the link let go of.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub fn session_actions<C>(
    opened: OpenedLink<LwipPump>,
    params: SessionInitParams,
    clock: CoopTime<C>,
) -> Result<LwipSession<C>, HeldRefused>
where
    C: ClockSource + 'static,
{
    owned_actions::<C, dyn BoxedLinkDriver, Shared, LwipPump>(opened, params, clock)
}

/// Spawn one MCU session over lwIP onto `local` and return its join handle: the session over
/// `link`, the parts [`session_actions`] made, whose task lets the link and the actions go as
/// it ends, after the session's pump (`wz_runtime_coop::owned_session::spawn_owned_session`).
/// Absent under `session-slot`, whose pump lives in a cell of a table and whose task is
/// `wz_runtime_coop::session_drive::pump_task`.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub fn spawn_session<C, F>(
    local: &CoopLocalSet<C>,
    link: LwipLinkParts<C>,
    entropy: SessionEntropy,
    clock: CoopTime<C>,
    config: SessionDriveConfig,
    on_event: F,
) -> CoopLocalJoinHandle<DriverOutcome>
where
    C: ClockSource + 'static,
    F: FnMut(IterationEvent<'_, '_>) + 'static,
{
    spawn_owned_session(local, link, entropy, clock, config, on_event)
}

// The tests build sessions with `Rc` handles and sockets, the form every profile
// but `session-slot` has; the slot profile's own are in `tests/`.
#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::cell::RefCell;
    use wz_runtime_coop::link_cells::{CellOwner, CellRc};

    use wz_link_lwip::ipv4_addr_loopback;
    // Round 3277 -- see `driver`'s tests: one body on both profiles.
    use wz_link_lwip::test_bind::session_rx as bind_session_rx;
    use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;
    use wz_session_core::session_init_params::SessionInitParams;
    use wz_session_core::signing_key::SigningKey;
    use wz_session_core::WhatAmI;

    use crate::driver::{LwipUdpDriver, SharedSessionSocket};

    /// The source of sessions these tests never let finish a handshake as acceptor: it has no
    /// bytes, so an InitAck it drew for would mint no cookie.
    struct Dry;

    impl wz_session_core::entropy::EntropySource for Dry {
        fn try_fill_bytes(
            &mut self,
            _buf: &mut [u8],
        ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
            Err(wz_session_core::entropy::EntropyUnavailable)
        }
    }

    /// Frozen host clock — `now_us` is constant, so no handshake / lease
    /// deadline ever elapses (`now_ms >= deadline_ms` stays false). Keeps
    /// the loop-machinery check deterministic (terminates on max_iters, not
    /// on a timing race).
    #[derive(Clone, Default)]
    struct FrozenClock;
    impl ClockSource for FrozenClock {
        fn now_us(&self) -> u64 {
            0
        }
    }

    fn test_params() -> SessionInitParams {
        SessionInitParams {
            whatami: WhatAmI::Peer,
            zid: [0x01, 0x02, 0x03, 0x04].into(),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: vec![0u8; 16],
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            policy: wz_session_core::policy::SessionPolicy::defaults(),
            limits: wz_session_core::limits::SessionLimits::BUILD,
            cookie_signing_key: SigningKey::new(vec![7u8; 32])
                .expect(">=32-byte key")
                .into(),
            region: None,
            key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
        }
    }

    /// A session's actions over a driver, built in the heap with the gate they send through, the
    /// hold that owns the driver, and the reference the session's link reads it by while the hold
    /// stands ([`DriverHandle`]).
    struct HeldDriver {
        driver: DriverHandle,
        actions: SessionHandle<FrozenClock>,
        _hold: wz_runtime_coop::owned_session::SessionLinkHold<
            FrozenClock,
            dyn BoxedLinkDriver,
            wz_runtime_coop::sync::Shared,
        >,
    }

    /// [`HeldDriver`] over `driver`, its session on `clock` with the tests' parameters.
    fn held_driver(driver: LwipUdpDriver, clock: CoopTime<FrozenClock>) -> HeldDriver {
        let whole = CellRc::try_boxed(driver).expect("the heap has room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        // SAFETY: the reference is read while the hold, which takes the owner below, lives: the
        // test's `HeldDriver` keeps both.
        let driver = unsafe { owner.reference() };
        let (actions, hold, _key) = wz_runtime_coop::owned_session::held_actions::<
            FrozenClock,
            dyn BoxedLinkDriver,
            wz_runtime_coop::sync::Shared,
        >(
            <LwipUdpDriver as wz_runtime_coop::session_drive::DynSink>::owner_into_dyn_sink(owner),
            test_params(),
            clock,
        )
        .expect("the heap has room");
        HeldDriver {
            driver,
            actions,
            _hold: hold,
        }
    }

    /// Stage 4b integration smoke. lwIP under NO_SYS=1 is a process-global
    /// single-init resource (a second `lwip_init` aborts "netif already
    /// added") while cargo runs a binary's tests on parallel threads. R311lu
    /// resolved the R71-deferred harness: this test and the multicast_drive
    /// loop test now share wz-link-lwip's `lwip_test_link` init-once +
    /// serialized handle (exposed via its `test-support` dev-feature), so two
    /// lwIP-touching tests coexist in one binary. Hold `_serial` for the test
    /// body; drive the input path through the returned link.
    #[test]
    fn mcu_session_shell_drives_over_lwip() {
        let (_serial, link) = wz_link_lwip::lwip_test_link();

        // (1) Outbound seam: LwipUdpDriver::send_blocking -> LwipUdpSocket::
        // send_to -> lwIP loopback -> LwipUdpDriver::try_recv. The adapter
        // drives a real datagram round trip over the shared socket.
        {
            let port: u16 = 7450;
            let socket: SharedSessionSocket = Rc::new(RefCell::new(
                bind_session_rx(&link, port).expect("bind session rx"),
            ));
            let driver = LwipUdpDriver::new(socket, ipv4_addr_loopback(), port);

            let payload: &[u8] = b"stage4b wz-session-lwip driver send";
            // R2371 — the MCU driver reports its outcome too, and a refusal here
            // (pbuf exhaustion, dead netif) would otherwise surface only as the
            // loopback receive below finding nothing.
            std::assert_eq!(
                driver.send_blocking(payload, Reliability::Reliable),
                LinkSendOutcome::Sent,
                "the lwIP driver accepted the datagram"
            );
            link.poll_loopback();
            link.check_timeouts();

            let dg = driver.try_recv().expect("loopback datagram delivered");
            std::assert_eq!(&dg.data[..], payload);
            std::assert_eq!(dg.src_port, port);
        }

        // (2) The full loop machinery composes over the live CoopRuntime +
        // the real SessionLinkActions + the LwipUdpDriver: an acceptor with
        // no inbound peer and a frozen clock ticks the sync loop and returns
        // IterationLimit (no deadline fires, no final state reached). The
        // real session machinery runs on the MCU profile through a live
        // socket; the real-wire acceptor handshake e2e is Stage 5.
        {
            let port: u16 = 7451;
            let socket: SharedSessionSocket = Rc::new(RefCell::new(
                bind_session_rx(&link, port).expect("bind session rx"),
            ));
            let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            let HeldDriver {
                driver,
                actions,
                _hold,
            } = held_driver(
                LwipUdpDriver::new(socket, ipv4_addr_loopback(), port),
                clock.clone(),
            );

            let outcome = run_session(
                &runtime,
                LwipSessionLink::new(&link, driver),
                &actions,
                SessionEntropy::try_new(Dry).expect("the heap has room"),
                &clock,
                SessionDriveConfig {
                    timeouts: SessionTimeouts::from_build(),
                    role: SessionRole::Acceptor,
                    max_iters: Some(32),
                },
                |_event| {},
            );
            std::assert_eq!(outcome, DriverOutcome::IterationLimit);
        }
    }

    /// R2915 — the acceptor learns its peer from the InitSyn its link hands
    /// over, or no handshake would complete. And from then on that peer is the
    /// link's: a datagram from another address, which used to point the
    /// session's replies at that address until the peer next spoke, is let go
    /// on lwIP's real input path, before and after the binding.
    #[test]
    fn an_accepting_lwip_link_is_bound_by_the_init_syn_and_lets_a_stranger_go() {
        let (_serial, link) = wz_link_lwip::lwip_test_link();

        let (session_port, speaker_port, stranger_port): (u16, u16, u16) = (7454, 7455, 7466);
        let socket: SharedSessionSocket = Rc::new(RefCell::new(
            bind_session_rx(&link, session_port).expect("bind session rx"),
        ));
        let whole = CellRc::try_boxed(LwipUdpDriver::accepting(socket)).expect("the heap has room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        // SAFETY: read by the session's link while the owner, kept to the end of the test, holds it.
        let driver = unsafe { owner.reference() };
        let session_link = LwipSessionLink::new(&link, driver);
        std::assert_eq!(driver.peer(), None);

        let speaker: SharedSessionSocket = Rc::new(RefCell::new(
            bind_session_rx(&link, speaker_port).expect("bind speaker"),
        ));
        let stranger: SharedSessionSocket = Rc::new(RefCell::new(
            bind_session_rx(&link, stranger_port).expect("bind stranger"),
        ));
        // An InitSyn header and a byte of body: only the header is read.
        let syn: &[u8] = &[0x01, 0x09];
        std::assert!(wz_session_core::datagram_peer::is_init_syn(syn));
        let send = |from: &SharedSessionSocket, bytes: &[u8]| {
            from.borrow_mut()
                .send_to(ipv4_addr_loopback(), session_port, bytes)
                .expect("a loopback send");
        };
        // Two datagrams queued at a time: the slim receive pool has four slots,
        // and four queued at once did not all reach the driver under it. What
        // the queue cannot hold lwIP drops before the driver sees it.
        send(&stranger, b"stray");
        send(&speaker, syn);

        session_link.service();
        let frame = session_link.try_recv().expect("the InitSyn is handed over");
        std::assert_eq!(&frame.bytes[..], syn, "the stray before it was let go");
        std::assert_eq!(driver.peer(), Some((ipv4_addr_loopback(), speaker_port)));

        send(&stranger, syn);
        send(&speaker, b"peer");
        session_link.service();
        let frame = session_link.try_recv().expect("the peer's next datagram");
        std::assert_eq!(
            &frame.bytes[..],
            b"peer",
            "the stranger's InitSyn was refused"
        );
        std::assert!(
            session_link.try_recv().is_none(),
            "nothing else is the peer's"
        );
        std::assert_eq!(driver.peer(), Some((ipv4_addr_loopback(), speaker_port)));
        std::assert_eq!(
            driver.foreign(),
            wz_session_core::datagram_peer::ForeignCounts {
                strays: 1,
                refused: 1
            }
        );
    }

    /// R2364 — the MCU session runs AS A TASK on the cooperative executor.
    ///
    /// This is the fact `runtime-coop`'s residual said did not exist: the
    /// session bundle is `Rc`-backed and therefore `!Send`, so
    /// `Runtime::spawn` (which requires `F: Send`) could never take it, and
    /// there was no spawn call site anywhere in the MCU session stack — the
    /// session ran as a caller-owned loop that CALLED `run_until_idle`
    /// instead of running inside it.
    ///
    /// What is asserted, in the order that makes each one load-bearing:
    ///
    /// 1. The session occupies a live slot in the executor's local pool.
    ///    A caller-driven pump can never make that count non-zero — it is
    ///    the direct witness of "hosted BY the executor".
    /// 2. It advances ONE iteration per executor pass, and only when the
    ///    executor is pumped. With `max_iters = 1` the first pass runs the
    ///    single permitted iteration and yields; the task is still
    ///    unfinished. The second pass hits the cap and completes it. A task
    ///    that ran a private loop to completion, or one that was never
    ///    scheduled at all, both fail this.
    /// 3. Its outcome is the same value the synchronous driver produces
    ///    from the same config — the two drivers share one sequence
    ///    (`SessionPump::step`), so they must agree.
    /// 4. The slot is vacated on completion.
    /// 5. A `Send` task spawned through the ordinary `Runtime::spawn` also
    ///    advances under the local set's pump, i.e. one pump call really
    ///    does drive both pools (the module contract `CoopLocalSet`
    ///    documents).
    #[test]
    fn mcu_session_runs_as_a_task_on_the_cooperative_executor() {
        use core::cell::Cell;
        use wz_runtime_coop::session_drive::SessionLinks;
        use wz_runtime_coop::CoopLocalSet;
        use wz_runtime_core::Runtime;

        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let link = Rc::new(link);

        let make_session = |port: u16| {
            let socket: SharedSessionSocket = Rc::new(RefCell::new(
                bind_session_rx(&link, port).expect("bind session rx"),
            ));
            let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            let held = held_driver(
                LwipUdpDriver::new(socket, ipv4_addr_loopback(), port),
                clock.clone(),
            );
            (runtime, clock, held)
        };

        // The reference value: the synchronous driver, one permitted
        // iteration. Assertion 3 compares against this rather than against a
        // literal, so the two drivers are pinned to each other.
        let sync_outcome = {
            let (runtime, clock, held) = make_session(7452);
            run_session(
                &runtime,
                LwipSessionLink::new(&link, held.driver),
                &held.actions,
                SessionEntropy::try_new(Dry).expect("the heap has room"),
                &clock,
                SessionDriveConfig {
                    timeouts: SessionTimeouts::from_build(),
                    role: SessionRole::Acceptor,
                    max_iters: Some(1),
                },
                |_event| {},
            )
        };

        // The task's session runs over a link of the open set, which its sink owns.
        let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (_key, parts) = session_actions(
            crate::links::test_links(link.clone())
                .open_acceptor(7453)
                .expect("bind the session's port"),
            test_params(),
            clock.clone(),
        )
        .expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");

        // Assertion 5's probe: an ordinary `Send` task on the shared pool,
        // spawned through the unchanged `Runtime` contract.
        let send_task_ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let send_task_flag = send_task_ran.clone();
        let _send_handle = runtime.spawn(async move {
            send_task_flag.store(true, std::sync::atomic::Ordering::Release);
        });

        // The `!Send` observer: an `Rc<Cell<_>>` capture would not compile
        // under `Runtime::spawn`. It compiles here, which is the bound this
        // whole module exists to drop.
        let iterations = Rc::new(Cell::new(0usize));
        let iterations_in_task = iterations.clone();

        let handle = spawn_session(
            &local,
            parts,
            SessionEntropy::try_new(Dry).expect("the heap has room"),
            clock,
            SessionDriveConfig {
                timeouts: SessionTimeouts::from_build(),
                role: SessionRole::Acceptor,
                max_iters: Some(1),
            },
            move |_event| {
                iterations_in_task.set(iterations_in_task.get() + 1);
            },
        );

        // (1) Hosted by the executor, and (2) not yet advanced — spawning
        // queues the task, it does not run it.
        std::assert_eq!(local.live_local_task_count(), 1);
        std::assert!(!handle.is_finished());

        // (2) One pass, one iteration. The task consumed its single
        // permitted iteration and yielded back rather than running on.
        local.run_until_idle();
        std::assert_eq!(local.live_local_task_count(), 1);
        std::assert!(
            !handle.is_finished(),
            "one executor pass must advance the session exactly one \
             iteration, not run it to completion"
        );

        // (5) One pump drove the shared pool too.
        std::assert!(
            send_task_ran.load(std::sync::atomic::Ordering::Acquire),
            "CoopLocalSet::run_until_idle must drive the runtime's Send \
             pool as well as its own local tasks"
        );

        // The second pass reaches the iteration cap and the task completes.
        local.run_until_idle();
        std::assert!(handle.is_finished());

        // (3) + (4).
        let task_outcome = local
            .block_on_local(handle)
            .expect("session task completed without being aborted");
        std::assert_eq!(task_outcome, sync_outcome);
        std::assert_eq!(task_outcome, DriverOutcome::IterationLimit);
        std::assert_eq!(local.live_local_task_count(), 0);

        // The observer never fired (frozen clock, no inbound traffic), which
        // is why assertion 2 counts executor passes rather than events.
        std::assert_eq!(iterations.get(), 0);
    }

    /// `driver` in a cell of its own, held by its one owner, sent through behind the driver's
    /// table.
    #[cfg(feature = "codec-push")]
    fn owned_sink<X: BoxedLinkDriver + 'static>(driver: X) -> CellOwner<dyn BoxedLinkDriver> {
        let whole = CellRc::try_boxed(driver).expect("the heap has room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        <X as wz_runtime_coop::session_drive::DynSink>::owner_into_dyn_sink(owner)
    }

    /// A session over `sink` on `clock`, which the returned hold owns, established as one that
    /// completed its handshake stands (`SessionLinkActions::enter_established`), so the Push it is
    /// handed leaves: a data send before establishment is refused.
    #[cfg(feature = "codec-push")]
    fn established(
        sink: CellOwner<dyn BoxedLinkDriver>,
        clock: CoopTime<FrozenClock>,
    ) -> wz_runtime_coop::owned_session::HeldParts<
        FrozenClock,
        dyn BoxedLinkDriver,
        wz_runtime_coop::sync::Shared,
    > {
        let (actions, hold, key) = wz_runtime_coop::owned_session::held_actions::<
            FrozenClock,
            dyn BoxedLinkDriver,
            wz_runtime_coop::sync::Shared,
        >(sink, test_params(), clock)
        .expect("the heap has room");
        actions.enter_established();
        (actions, hold, key)
    }

    /// ARCHITECTURE section 9.1 on the MCU profile, the two ends joined: the real
    /// session encodes a push straight into the slot the real lwIP driver lends,
    /// and the datagram that comes out is the one the same session makes through a
    /// driver that lends nothing. Each end is pinned alone (the session against a
    /// fake lender, the driver against hand-made frames); this is the join, where
    /// the headroom the driver grants must be the room the session's encode starts
    /// after.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_push_encoded_into_the_lent_slot_is_the_datagram_a_copying_driver_sends() {
        /// The same driver with the lend taken away: every default method.
        struct NoLend(Rc<LwipUdpDriver>);
        impl BoxedLinkDriver for NoLend {
            fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
                self.0.send_blocking(bytes, reliability)
            }
            fn open_blocking(&self) {}
            fn close_blocking(&self) {}
        }

        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let payload: &[u8] = b"joined at both ends";

        let push_through = |sink: CellOwner<dyn BoxedLinkDriver>| {
            let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            let (actions, _hold, _key) = established(sink, clock);
            actions.send_push_literal("home/lent", payload, true)
        };
        let delivered = |driver: &LwipUdpDriver| {
            link.poll_loopback();
            link.check_timeouts();
            let mut out = vec![];
            while let Some(dg) = driver.try_recv() {
                out.push(dg.data[..].to_vec());
            }
            out
        };

        /// The real driver behind a count of which door each frame used: the
        /// datagram is the same either way, so without it a lend that quietly fell
        /// back to the copying send would pass and prove nothing about the join.
        struct Doors {
            inner: Rc<LwipUdpDriver>,
            by_slot: Rc<core::cell::Cell<usize>>,
            by_bytes: Rc<core::cell::Cell<usize>>,
        }
        impl BoxedLinkDriver for Doors {
            fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
                self.by_bytes.set(self.by_bytes.get() + 1);
                self.inner.send_blocking(bytes, reliability)
            }
            fn open_blocking(&self) {}
            fn close_blocking(&self) {}
            fn tx_slot_acquire(
                &self,
                want: usize,
                priority: wz_session_core::qos::Priority,
            ) -> Option<wz_session_core::link::TxSlotGrant> {
                self.inner.tx_slot_acquire(want, priority)
            }
            fn tx_slot_storage(&self, slot: wz_session_core::link::TxSlot) -> (*mut u8, usize) {
                self.inner.tx_slot_storage(slot)
            }
            fn tx_slot_send(
                &self,
                slot: wz_session_core::link::TxSlot,
                start: usize,
                len: usize,
                reliability: Reliability,
                priority: wz_session_core::qos::Priority,
            ) -> LinkSendOutcome {
                self.by_slot.set(self.by_slot.get() + 1);
                self.inner
                    .tx_slot_send(slot, start, len, reliability, priority)
            }
            fn tx_slot_abort(&self, slot: wz_session_core::link::TxSlot) {
                self.inner.tx_slot_abort(slot)
            }
        }

        let lending = Rc::new(LwipUdpDriver::new(
            Rc::new(RefCell::new(
                bind_session_rx(&link, 7490).expect("bind lending"),
            )),
            ipv4_addr_loopback(),
            7490,
        ));
        let (by_slot, by_bytes) = (Rc::default(), Rc::default());
        push_through(owned_sink(Doors {
            inner: lending.clone(),
            by_slot: Rc::clone(&by_slot),
            by_bytes: Rc::clone(&by_bytes),
        }))
        .expect("the lent push leaves");
        std::assert_eq!(
            (by_slot.get(), by_bytes.get()),
            (1, 0),
            "the push went through the lent slot and not the copying send"
        );
        let lent = delivered(&lending);
        std::assert_eq!(lent.len(), 1, "one push is one datagram");
        std::assert!(
            lent[0].windows(payload.len()).any(|w| w == payload),
            "and it carries the payload"
        );

        let copying = Rc::new(LwipUdpDriver::new(
            Rc::new(RefCell::new(
                bind_session_rx(&link, 7491).expect("bind copying"),
            )),
            ipv4_addr_loopback(),
            7491,
        ));
        let copied_sent = push_through(owned_sink(NoLend(copying.clone())));
        let copied = delivered(&copying);

        // A lend-only session has no copying send: through a driver that lends nothing its push
        // is refused, counted, and nothing reaches the wire.
        #[cfg(feature = "tx-lend-only")]
        {
            std::assert_eq!(
                copied_sent,
                Err(
                    wz_session_core::send_wire_error::SendWireError::LinkRefused(
                        wz_session_core::link::LinkDropCause::NoTxSlot
                    )
                ),
                "CONTROL: a lend-only push with no slot lent is refused"
            );
            std::assert!(copied.is_empty(), "and puts nothing on the wire");
        }
        #[cfg(not(feature = "tx-lend-only"))]
        {
            copied_sent.expect("the copying push leaves");
            std::assert_eq!(lent, copied, "the same datagram either way");
        }
    }

    /// A push a session sends over a link of lwIP's open set, which its sink owns and the session
    /// sends through behind the driver's table, is written into the slot the link's driver lends
    /// and leaves as that slot: the owned link passes the lend on to the driver. CONTROL: the
    /// peer reads the payload. Turned red by an owned link that answers the lend with the trait's
    /// default (no slot) instead of the driver's, which a lend-only session refuses and any other
    /// builds on the heap.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_push_over_an_owned_lwip_link_leaves_as_the_slot_its_driver_lends() {
        use wz_runtime_coop::session_drive::{Locator, SessionLinks};

        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let links = crate::links::test_links(Rc::new(link));
        let port = 7498;
        let peer = links.open_acceptor(port).expect("bind the peer");
        let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
        let (_key, owned) = session_actions(
            links
                .open_initiator(Locator::udp(core::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    port,
                ))))
                .expect("open the link"),
            test_params(),
            CoopTime::new(&runtime),
        )
        .expect("the heap has room");
        // The session's own handle on the actions, as its pump would hold it, the parts kept.
        let actions = owned.actions().clone();
        actions.enter_established();

        // The peer's link is an acceptor's: an InitSyn header from the session's end binds it.
        let syn: &[u8] = &[0x01, 0x09];
        std::assert_eq!(
            actions
                .link
                .tx
                .hold()
                .expect("the parts hold the link")
                .send_blocking(syn, Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        peer.pump().service();
        std::assert!(
            peer.pump().try_recv().is_some(),
            "the InitSyn bound the peer"
        );

        let payload: &[u8] = b"lent over an owned link";
        let before = actions.frame_lend_counts();
        actions
            .send_push_literal("home/owned", payload, true)
            .expect("the push leaves");
        let after = actions.frame_lend_counts();
        std::assert_eq!(
            (
                after.slot_frames - before.slot_frames,
                after.heap_frames - before.heap_frames
            ),
            (1, 0),
            "the push left as the slot the driver lent, none of it on the heap"
        );
        peer.pump().service();
        let frame = peer.pump().try_recv().expect("the peer reads the push");
        std::assert!(
            frame.bytes.windows(payload.len()).any(|w| w == payload),
            "CONTROL: the datagram carries the payload"
        );
    }

    /// ARCHITECTURE section 9.1 on the MCU profile, the batching window: the
    /// window's frame is opened in the slot the real lwIP driver reserves for its
    /// link, every message of the window is encoded into it, and the flush hands
    /// that slot to the driver, which copies the datagram into ONE slot of the
    /// transmit pool. Nothing crosses the session's copying send, and the datagram
    /// is the one the heap stage makes through a driver that lends nothing. The
    /// pool's own lifecycle balances at the end.
    ///
    /// Not in the slim profile: its socket carries 256 bytes, short of this
    /// session's 1024-byte batch, so the window is staged on the heap there by
    /// rule (a slot short of the budget is refused).
    #[cfg(all(feature = "codec-push", not(feature = "buffer-pool-session-rx-slim")))]
    #[test]
    fn a_batch_window_leaves_as_its_lent_slot_through_one_pool_slot() {
        use wz_link_lwip::tx_pool::{self, TxPoolStorage};

        /// The same driver with the lend taken away: every default method.
        #[cfg(not(feature = "tx-lend-only"))]
        struct NoLend(Rc<LwipUdpDriver>);
        #[cfg(not(feature = "tx-lend-only"))]
        impl BoxedLinkDriver for NoLend {
            fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
                self.0.send_blocking(bytes, reliability)
            }
            fn open_blocking(&self) {}
            fn close_blocking(&self) {}
        }
        /// The real driver behind a count of which door each frame used.
        struct Doors {
            inner: Rc<LwipUdpDriver>,
            by_slot: Rc<core::cell::Cell<usize>>,
            by_bytes: Rc<core::cell::Cell<usize>>,
        }
        impl BoxedLinkDriver for Doors {
            fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
                self.by_bytes.set(self.by_bytes.get() + 1);
                self.inner.send_blocking(bytes, reliability)
            }
            fn open_blocking(&self) {}
            fn close_blocking(&self) {}
            fn tx_slot_acquire(
                &self,
                want: usize,
                priority: wz_session_core::qos::Priority,
            ) -> Option<wz_session_core::link::TxSlotGrant> {
                self.inner.tx_slot_acquire(want, priority)
            }
            fn tx_slot_storage(&self, slot: wz_session_core::link::TxSlot) -> (*mut u8, usize) {
                self.inner.tx_slot_storage(slot)
            }
            fn tx_slot_send(
                &self,
                slot: wz_session_core::link::TxSlot,
                start: usize,
                len: usize,
                reliability: Reliability,
                priority: wz_session_core::qos::Priority,
            ) -> LinkSendOutcome {
                self.by_slot.set(self.by_slot.get() + 1);
                self.inner
                    .tx_slot_send(slot, start, len, reliability, priority)
            }
            fn tx_slot_abort(&self, slot: wz_session_core::link::TxSlot) {
                self.inner.tx_slot_abort(slot)
            }
        }
        /// The pool for the length of the test, taken away even if it fails.
        struct InstalledPool;
        impl Drop for InstalledPool {
            fn drop(&mut self) {
                tx_pool::uninstall();
            }
        }

        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let storage: &'static mut TxPoolStorage =
            alloc::boxed::Box::leak(alloc::boxed::Box::new(TxPoolStorage::uninit()));
        tx_pool::install(storage);
        let _pool = InstalledPool;
        let payloads: [&[u8]; 4] = [b"one", b"two", b"three", b"four"];

        let window = |sink: CellOwner<dyn BoxedLinkDriver>| {
            let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            let (actions, _hold, _key) = established(sink, clock);
            actions.batch_start().expect("batch_start");
            for payload in payloads {
                actions
                    .send_push_literal("home/batch", payload, true)
                    .expect("push");
            }
            actions.batch_stop().expect("batch_stop");
            actions.batch_lend_counts()
        };
        let delivered = |driver: &LwipUdpDriver| {
            link.poll_loopback();
            link.check_timeouts();
            let mut out = vec![];
            while let Some(dg) = driver.try_recv() {
                out.push(dg.data[..].to_vec());
            }
            out
        };

        let lending = Rc::new(LwipUdpDriver::new(
            Rc::new(RefCell::new(
                bind_session_rx(&link, 7492).expect("bind lending"),
            )),
            ipv4_addr_loopback(),
            7492,
        ));
        let (by_slot, by_bytes) = (Rc::default(), Rc::default());
        let before = tx_pool::stats().expect("installed");
        let counts = window(owned_sink(Doors {
            inner: lending.clone(),
            by_slot: Rc::clone(&by_slot),
            by_bytes: Rc::clone(&by_bytes),
        }));
        let after = tx_pool::stats().expect("installed");
        std::assert_eq!(
            (by_slot.get(), by_bytes.get()),
            (1, 0),
            "the window left as its slot, nothing through the copying send"
        );
        std::assert_eq!(counts.slot_frames, 1);
        std::assert_eq!(
            after.lent - before.lent,
            1,
            "one pool slot for the whole window: {after:?}"
        );
        let lent = delivered(&lending);
        std::assert_eq!(lent.len(), 1, "the whole window is one datagram");

        // The heap stage is the CONTROL where there is one: a lend-only session stages no window
        // on the heap, and its refusal of a send no slot is lent for is `tx_allocations`'.
        #[cfg(not(feature = "tx-lend-only"))]
        {
            let copying = Rc::new(LwipUdpDriver::new(
                Rc::new(RefCell::new(
                    bind_session_rx(&link, 7493).expect("bind copying"),
                )),
                ipv4_addr_loopback(),
                7493,
            ));
            let control = window(owned_sink(NoLend(copying.clone())));
            std::assert_eq!(control.heap_no_slot, 1, "CONTROL: the heap stage, counted");
            let copied = delivered(&copying);
            std::assert_eq!(lent, copied, "the same datagram either way");
        }
        let s = tx_pool::stats().expect("installed");
        std::assert_eq!(
            s.lent - s.abandoned - s.completed - s.unarmed,
            wz_link_lwip::session_tx_pool_mcu::SLOT_COUNT as u32 - s.free,
            "the pool's lifecycle balances: {s:?}"
        );
        std::assert_eq!(
            s.free as usize,
            wz_link_lwip::session_tx_pool_mcu::SLOT_COUNT,
            "and no slot is still out"
        );
    }
}
