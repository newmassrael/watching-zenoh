// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The input a link has not yet been admitted to give.
//!
//! A session that listens keeps one face for each remote zid where it admits its links
//! (`link-admission`), and decides it in the link's handshake (`wz_session_core::link_admission`),
//! so a link that completes its handshake is the session's link to its node; without the admission
//! each such link is a face of its own. Either way the engine brings the face up once the
//! handshake is complete. The link's task runs in the session's local set and reads frames as fast
//! as the set is run, so the peer's first frames after the handshake would be dispatched to the
//! session's tables before the engine has brought the face up and told its watchers.
//! [`AdmissionGate`] stands between the task and the link and gives the task nothing once the
//! handshake is complete, until the engine has brought the face up (`CoopEngine::bring_up`). What
//! the peer sent meanwhile stays queued in the link, and is read in order after.
//!
//! The handshake itself is read through: the gate shuts when the session is established, which is
//! after the frame that completed the handshake was dispatched, and not before.

use core::cell::Cell;

use wz_runtime_coop::session_drive::{SessionDatagramLink, WaitOn};
use wz_runtime_coop::session_runtime::SessionHandle;
use wz_runtime_coop::sync::{LockKind, Shared};
use wz_runtime_coop::ClockSource;
use wz_session_core::link::{BoxedLinkDriver, LostCause, RxFrame};

/// Whether a link's input reaches its session yet: a datum of the link's face, granted by the
/// engine when it brings the face up, read by the gate before each datagram and by the face's sink
/// before each further record of one (`FaceDispatch`), one cell for both. It lies in the link's
/// cell of the session's table with the gate, so a link made after the open takes no memory of the
/// heap for it, and the sink's handle on it counts nothing: the link drops when its handles go.
pub(crate) struct Admission(Cell<bool>);

impl Admission {
    const fn new() -> Self {
        Self(Cell::new(false))
    }

    /// The link is admitted: its input reaches the session from here on.
    pub(crate) fn grant(&self) {
        self.0.set(true);
    }

    /// Whether the link's input is held back: it is not admitted and its session is established,
    /// which `established` answers, asked only of a link not admitted.
    pub(crate) fn shuts(&self, established: impl FnOnce() -> bool) -> bool {
        !self.0.get() && established()
    }
}

/// `pump`, which gives the session nothing from the moment `actions` is established until the
/// gate is granted ([`Self::grant`]). The gate holds the link's [`Admission`]: it lies in the
/// link's cell of the session's table, and the engine's wire for the link holds a handle on that
/// cell. `K` is how the session's runtime holds what it lends the link's session.
pub(crate) struct AdmissionGate<
    P,
    C: ClockSource + 'static,
    K: LockKind = Shared,
    D: ?Sized + BoxedLinkDriver + 'static = dyn BoxedLinkDriver,
> {
    pump: P,
    actions: SessionHandle<C, D, K>,
    admitted: Admission,
}

impl<P, C: ClockSource + 'static, K: LockKind, D: ?Sized + BoxedLinkDriver + 'static>
    AdmissionGate<P, C, K, D>
{
    pub(crate) fn new(pump: P, actions: SessionHandle<C, D, K>) -> Self {
        Self {
            pump,
            actions,
            admitted: Admission::new(),
        }
    }

    /// The link is admitted: its input reaches the session from here on.
    pub(crate) fn grant(&self) {
        self.admitted.grant();
    }

    /// The link's admission, which the face's sink reads before each further record of a
    /// datagram (`FaceDispatch`).
    pub(crate) fn admission(&self) -> &Admission {
        &self.admitted
    }

    /// Whether the link's input is held back: its handshake is complete and the engine has not
    /// admitted it.
    fn shut(&self) -> bool {
        self.admitted.shuts(|| self.actions.handshake_completed())
    }
}

impl<P, C, K, D> SessionDatagramLink for AdmissionGate<P, C, K, D>
where
    P: SessionDatagramLink,
    C: ClockSource + 'static,
    K: LockKind,
    D: ?Sized + BoxedLinkDriver + 'static,
{
    fn service(&self) {
        self.pump.service()
    }

    fn service_within(&self, max_wait_ms: u64) {
        self.pump.service_within(max_wait_ms)
    }

    fn uses_wake_budget(&self) -> bool {
        self.pump.uses_wake_budget()
    }

    fn try_recv(&self) -> Option<RxFrame> {
        if self.shut() {
            return None;
        }
        self.pump.try_recv()
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        if self.shut() {
            return false;
        }
        self.pump.recv_with(f)
    }

    /// A link that ended is told to the session after what it queued before the end was read, and
    /// what it queued is held back: the end waits with it.
    fn lost(&self) -> Option<LostCause> {
        if self.shut() {
            return None;
        }
        self.pump.lost()
    }

    // What the link dropped was dropped whatever the gate holds back: it is counted as it is.
    fn take_rx_dropped(&self) -> usize {
        self.pump.take_rx_dropped()
    }

    fn holds_input(&self) -> bool {
        self.pump.holds_input()
    }

    fn holds_whole_unit(&self) -> bool {
        self.pump.holds_whole_unit()
    }

    fn waits_for_buffer(&self) -> bool {
        self.pump.waits_for_buffer()
    }

    // The gate holds back input only: what the session owes the stack is written whatever it
    // holds, and the owner's wait wakes for it.
    fn owes_write(&self) -> bool {
        self.pump.owes_write()
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        self.pump.owes_write_if_free()
    }

    fn write_owed_now(&self) {
        self.pump.write_owed_now()
    }

    fn keeps_input(&self) -> bool {
        self.pump.keeps_input()
    }

    fn keep(&self) {
        self.pump.keep()
    }

    fn lends_until_next_receive(&self) -> bool {
        self.pump.lends_until_next_receive()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.pump.input_wait()
    }

    // The gate holds back input only: what the session sends goes out whether or not the link
    // is admitted, so its room is the link's.
    fn room_wait(&self) -> Option<WaitOn> {
        self.pump.room_wait()
    }
}

/// Two sessions on an in-memory network and one thread, so that what a link has given the session
/// at each step is the test's to see and no socket's timing decides it.
#[cfg(all(test, feature = "std"))]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use wz_runtime_coop::ip_link::OwnedLink;
    use wz_runtime_coop::link_cells::OneTask;
    use wz_runtime_coop::owned_session::{owned_actions, spawn_owned_session, OwnedLinkParts};
    use wz_runtime_coop::session_drive::{
        LinkOpenError, Locator, OpenedLink, SessionDriveConfig, SessionLinks, SessionRole,
    };
    use wz_runtime_coop::session_runtime::{SessionEntropy, SessionHandle};
    use wz_runtime_coop::{CoopLocalSet, CoopRuntime, CoopTime};
    use wz_runtime_posix::PosixEntropy;
    use wz_session_core::locality::Locality;
    use wz_session_core::observer::ApplicationLayerObserver;
    use wz_session_core::session_timeouts::SessionTimeouts;
    use wz_session_core::sink::{BoxedSink, SampleView};
    use wz_session_core::WhatAmI;
    use wz_session_mcu::app_layer::dispatch_to;
    use wz_session_mcu::memory::{MemoryEnd, MemoryLinks, MemoryNetwork};

    use super::*;
    use crate::tests::params;

    const ACCEPTOR: [u8; 4] = [10, 0, 0, 1];
    const INITIATOR: [u8; 4] = [10, 0, 0, 2];

    #[derive(Clone, Default)]
    struct Frozen;

    impl ClockSource for Frozen {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// The actions of a session over `opened`, an end the session owns, as `whatami` with zid
    /// byte `zid`, and what its task keeps of the end.
    fn owned_session(
        runtime: &CoopRuntime<Frozen>,
        opened: Result<OpenedLink<OwnedLink<MemoryEnd, OneTask>>, LinkOpenError>,
        whatami: WhatAmI,
        zid: u8,
    ) -> (
        SessionHandle<Frozen, MemoryEnd>,
        OwnedLinkParts<Frozen, MemoryEnd, Shared>,
    ) {
        let (_key, parts) = owned_actions::<Frozen, MemoryEnd, Shared, _>(
            opened.expect("open the end"),
            params(whatami, zid),
            CoopTime::new(runtime),
        )
        .expect("the heap has room");
        // The session's own handle on its actions, as its pump, its gate and its event sink hold
        // it, while the task that keeps them runs.
        (parts.actions().clone(), parts)
    }

    fn config(role: SessionRole) -> SessionDriveConfig {
        SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role,
            max_iters: None,
        }
    }

    /// The initiator puts the moment its handshake completes, and the acceptor's link is read
    /// through a gate: the handshake completes through it, the put waits in the link, and is
    /// delivered once the link is admitted. A link that is let go of unadmitted delivers nothing.
    #[test]
    fn a_link_gives_the_session_nothing_between_its_handshake_and_its_admission() {
        let net = MemoryNetwork::new();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");

        let (acceptor, parts) = owned_session(
            &runtime,
            MemoryLinks::new(net.clone(), ACCEPTOR).open_acceptor(7447),
            WhatAmI::Peer,
            0xa1,
        );
        let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let observer = Rc::new(RefCell::new(ApplicationLayerObserver::new()));
        let into = heard.clone();
        observer
            .borrow_mut()
            .register_subscriber(
                "demo/**",
                Locality::Any,
                BoxedSink::new(move |sample: &dyn SampleView| {
                    into.lock().unwrap().push(sample.payload().to_vec());
                }),
            )
            .expect("the acceptor's subscriber");
        // The gate stands between the session and the end it owns, and the test keeps a handle
        // on it to admit the link.
        let mut kept = None;
        let parts = parts.wrap_pump(|pump| {
            let gate = Rc::new(AdmissionGate::new(pump, acceptor.clone()));
            kept = Some(gate.clone());
            gate
        });
        let gate = kept.expect("the gate around the acceptor's end");
        let _acceptor_task = spawn_owned_session(
            &local,
            parts,
            SessionEntropy::try_new(PosixEntropy).expect("the heap has room"),
            CoopTime::new(&runtime),
            config(SessionRole::Acceptor),
            dispatch_to(observer, acceptor.clone()),
        );

        let (initiator, parts) = owned_session(
            &runtime,
            MemoryLinks::new(net, INITIATOR)
                .open_initiator(Locator::udp(std::net::SocketAddr::from((ACCEPTOR, 7447)))),
            WhatAmI::Client,
            0xc1,
        );
        let _initiator_task = spawn_owned_session(
            &local,
            parts,
            SessionEntropy::try_new(PosixEntropy).expect("the heap has room"),
            CoopTime::new(&runtime),
            config(SessionRole::Initiator),
            dispatch_to(
                Rc::new(RefCell::new(ApplicationLayerObserver::new())),
                initiator.clone(),
            ),
        );

        for _ in 0..64 {
            local.run_until_idle();
            if acceptor.is_established() && initiator.is_established() {
                break;
            }
        }
        assert!(
            acceptor.is_established() && initiator.is_established(),
            "the handshake completes through the gate"
        );

        initiator
            .send_push_literal("demo/x", b"first", true)
            .expect("a put the link carries");
        for _ in 0..16 {
            local.run_until_idle();
        }
        assert!(
            heard.lock().unwrap().is_empty(),
            "the acceptor's link gave the session a put before it was admitted"
        );

        gate.grant();
        for _ in 0..16 {
            local.run_until_idle();
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [b"first".to_vec()],
            "the put waited in the link and is delivered once, in order, after the admission"
        );
    }

    /// Making a link's gate and admitting it allocates nothing: the gate keeps its admission in
    /// itself, which lies where the gate does (the link's cell of the session's table), so a link
    /// a listening session takes after its open takes no memory of the heap for it. Turned red by
    /// an admission kept in a cell of the heap that the gate and the engine's wire share.
    #[test]
    fn a_gate_and_its_admission_take_no_memory_of_the_heap() {
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let (acceptor, parts) = owned_session(
            &runtime,
            MemoryLinks::new(MemoryNetwork::new(), ACCEPTOR).open_acceptor(7447),
            WhatAmI::Peer,
            0xa1,
        );
        let mut made = None;
        let allocations = crate::tests::redial_heap::counted(|| {
            let parts = parts.wrap_pump(|pump| AdmissionGate::new(pump, acceptor.clone()));
            parts.pump().grant();
            made = Some(parts);
        });
        assert_eq!(
            allocations, 0,
            "the gate and its admission allocate nothing"
        );
        assert!(
            made.is_some_and(|parts| !parts.pump().admitted.shuts(|| true)),
            "CONTROL: the gate made is admitted"
        );
    }

    /// A reader of a gate's admission, as the face's sink holds one, reads the one cell the gate
    /// is granted through: a link whose handshake is under way is read, an established one not
    /// admitted is held back, and the grant made through the gate is what the reader reads.
    /// Turned red by an admission the reader reads apart from the gate's, or a grant that leaves
    /// the cell unwritten.
    #[test]
    fn a_reader_of_a_gates_admission_reads_the_grant_made_through_the_gate() {
        use core::ptr::NonNull;
        use wz_session_core::placed::PlacedRef;

        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let (acceptor, parts) = owned_session(
            &runtime,
            MemoryLinks::new(MemoryNetwork::new(), ACCEPTOR).open_acceptor(7447),
            WhatAmI::Peer,
            0xa1,
        );
        let parts = parts.wrap_pump(|pump| AdmissionGate::new(pump, acceptor));
        let gate = parts.pump();
        // SAFETY: the gate outlives the handle, and no `&mut` of it is taken.
        let read = unsafe { PlacedRef::of_place(NonNull::from(gate.admission())) };
        assert!(
            !read.shuts(|| false),
            "a link whose handshake is under way is read"
        );
        assert!(
            read.shuts(|| true),
            "an established link not admitted is held back"
        );
        gate.grant();
        assert!(
            !read.shuts(|| true),
            "the grant made through the gate is the one the reader reads"
        );
    }

    /// A gate answers what its link dropped by asking the link. Turned red by a gate that answers
    /// it itself (the trait's provided form) instead of passing the question on.
    #[test]
    fn a_gate_answers_what_its_link_dropped() {
        struct Dropping(Cell<usize>);

        impl SessionDatagramLink for Dropping {
            fn service(&self) {}

            fn try_recv(&self) -> Option<RxFrame> {
                None
            }

            fn take_rx_dropped(&self) -> usize {
                self.0.replace(0)
            }
        }

        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let (acceptor, _end) = owned_session(
            &runtime,
            MemoryLinks::new(MemoryNetwork::new(), ACCEPTOR).open_acceptor(7447),
            WhatAmI::Peer,
            0xa1,
        );
        let gate = AdmissionGate::new(Dropping(Cell::new(2)), acceptor);
        assert_eq!(gate.take_rx_dropped(), 2, "the link's drops");
        assert_eq!(gate.take_rx_dropped(), 0, "a take empties the count");
    }
}
