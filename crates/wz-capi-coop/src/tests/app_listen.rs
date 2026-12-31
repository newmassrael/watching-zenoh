// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that listens over the program's transport opens at the build's own limits: the
//! faces it admits and the handshakes it holds at once are the build's values, and its open
//! reserves what they size. An open that is refused says how, in the engine's own words.
//!
//! The session's clock and entropy are the simulated world's (`tests::sim`), under each seed of
//! its list: the program's transport is its links, and the open waits on nothing of the host's.
//!
//! A session driven on the test's thread, as an application drives it, opens
//! with a port the program reports listening only at a later step: the open returns with the port
//! under way, and the steps judge it once the program says how its open went.

use std::sync::{Arc, Mutex};

use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
#[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
use wz_session_core::program_storage::Loose;

use super::client_config;
use super::sim::{each_seed, Sim};
use crate::tests::app_links;
use crate::{CoopConfig, Session};

/// A program that takes every link the session asks it to open and writes whatever is sent.
struct Taking;

impl AppPort for Taking {
    fn open(&self, _link: LinkHandle, _kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        ProgramSend::Wrote(bytes.len())
    }

    fn close(&self, _link: LinkHandle) {}
}

/// A listener that dials nothing, at the build's limits (`client_config` states the faces and
/// handshakes the build admits), opens over a program that takes its port; a refusal fails the
/// test with the engine's refusal as it is.
#[test]
fn a_listener_at_the_builds_limits_opens_over_the_programs_transport() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = client_config().listen(vec!["tcp/127.0.0.1:7447".to_owned()]);
        let transport = AppTransport::over_port(AppLinkTable::new(), Taking, None);
        let links = app_links(SessionTransport::new(transport, &config.limits));
        if let Err(refused) =
            Session::<_, _>::open_stated(links, sim.clock(), sim.entropy(), config)
        {
            panic!("a listener at the build's limits is refused: {refused:?}");
        }
    });
}

/// The rows a session lends the program's transport for its links go back before the memory they
/// lie in, whichever way the session ends.
mod lent_rows {
    use core::alloc::Layout;
    use core::ptr::NonNull;

    use wz_runtime_coop::session_drive::{
        BodyPlace, LentRows, LinkWait, LinkWaits, LinksRefused, Locator, SessionLinks, WaitOn,
    };
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    use wz_session_core::policy::{SessionPolicy, ZidDerivation};
    use wz_session_core::transport_refusal::LinkOpenError;

    use super::*;
    use crate::arena::{AllocatorMemory, ArenaMemory, ArenaRefused, OpenStorage, PlanFrom};
    use crate::tests::sim::{SeededEntropy, SetClock};
    use crate::{EngineHold, LinkCount, OpenError, OpenKeyIds};

    /// The allocator, which counts the blocks it is asked for and notes how many rows of sessions'
    /// storage the table of `transport` still reaches each time a block is given back. The block
    /// itself is kept until the test lets it go ([`Self::free`]), so a table that still reached it
    /// would read it whole: what the test judges is the number, never what memory given back holds.
    struct Noting {
        transport: TransportHold,
        asked: Mutex<usize>,
        reached: Mutex<Vec<usize>>,
        kept: Mutex<Vec<(usize, Layout)>>,
    }

    impl Noting {
        /// Give the allocator the blocks given back so far.
        ///
        /// # Safety
        /// No table reaches one.
        unsafe fn free(&self) {
            for (base, layout) in self.kept.lock().unwrap().drain(..) {
                let base = NonNull::new(base as *mut u8).expect("a block given back has a base");
                // SAFETY: the allocator's own block, given back here once, which nothing uses any
                // more: its session let it go and no table reaches it, by the caller.
                unsafe { AllocatorMemory.release(base, layout) }
            }
        }
    }

    impl ArenaMemory for Noting {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            *self.asked.lock().unwrap() += 1;
            AllocatorMemory.reserve(layout)
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            let rows = self.transport.with(|table| table.lent_rows());
            self.reached.lock().unwrap().push(rows);
            self.kept
                .lock()
                .unwrap()
                .push((base.as_ptr() as usize, layout));
        }
    }

    /// A source with no randomness to give.
    struct Dry;

    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    impl wz_session_core::entropy::EntropyHolding for Dry {}

    /// What each session here is opened with: a listener whose zid is drawn at the open.
    fn stated() -> (crate::tests::Stated, SessionPolicy) {
        let config = client_config()
            .with(|config| CoopConfig {
                // Two faces and one handshake: the count of rows is judged, not its size.
                max_faces: 2,
                accept_pending: 1,
                ..config
            })
            .asking(|asks| crate::OpenAsks { zid: None, ..asks })
            .listen(vec!["tcp/127.0.0.1:7447".to_owned()]);
        let mut policy = SessionPolicy::defaults();
        policy
            .select_zid_derivation(ZidDerivation::Random)
            .expect("a host build allows every value of the zid derivation");
        (config, policy)
    }

    /// A session listening over `memory`'s transport, its block reserved there, its zid drawn of
    /// `entropy`.
    fn open<E: wz_session_core::entropy::EntropyHolding + Send + 'static>(
        sim: &Sim,
        memory: &'static Noting,
        entropy: E,
    ) -> Result<EngineHold<Session<crate::tests::AppLinks<E>, SetClock>>, OpenError> {
        let (config, policy) = stated();
        let links = app_links(SessionTransport::new(
            memory.transport.clone(),
            &config.limits,
        ));
        Session::open_made_in(
            links,
            sim.clock(),
            entropy,
            config,
            policy,
            OpenKeyIds::none(),
            OpenStorage {
                memory: crate::arena::AnyMemory::of(memory),
                plan: PlanFrom::config(),
            },
        )
    }

    /// An open whose source gives no zid is refused before it takes anything, as zenoh-pico's open
    /// checks its zid before it allocates: it asks the memory for no block and lends the
    /// transport's table no row, while another session's links go on over the same transport in
    /// rows of their own. CONTROL: an open the same but for its source's randomness stands with its rows
    /// lent, where the session's form lays its tables out, and gives them back before its block
    /// when it is let go. Turned red by a zid drawn after the block is taken (the refused open
    /// asks for one), and by a lend whose storage may go back before its rows leave the table
    /// (a table that keeps nothing of the block they lie in): the session let go of gives its
    /// block back with its rows still in the table.
    #[test]
    fn an_open_refused_at_its_zid_asks_no_memory_and_lends_no_row() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let transport = AppTransport::over_port(AppLinkTable::new(), Taking, None);
            let lent = || transport.with(|table| table.lent_rows());
            let memory = || -> &'static Noting {
                Box::leak(Box::new(Noting {
                    transport: transport.clone(),
                    asked: Mutex::default(),
                    reached: Mutex::default(),
                    kept: Mutex::default(),
                }))
            };
            let beside = memory();
            let standing = open(&sim, beside, sim.entropy())
                .unwrap_or_else(|refused| panic!("CONTROL: the open is refused: {refused:?}"));
            let rows = lent();
            assert!(rows > 0, "CONTROL: a session lends its links' rows");

            let refused = memory();
            assert_eq!(
                open(&sim, refused, Dry).err(),
                Some(OpenError::EntropyUnavailable)
            );
            assert_eq!(
                (
                    *refused.asked.lock().unwrap(),
                    refused.reached.lock().unwrap().len()
                ),
                (0, 0),
                "the refused open asked for no block, so it has none to give back"
            );
            assert_eq!(
                lent(),
                rows,
                "the other session's rows alone stand in the table"
            );
            assert_eq!(
                *beside.asked.lock().unwrap(),
                1,
                "CONTROL: the open that stands asked for its one block"
            );

            drop(standing);
            assert_eq!(
                beside.reached.lock().unwrap().as_slice(),
                [0],
                "CONTROL: a session let go gives its rows back before its block"
            );
            assert_eq!(lent(), 0);
            // SAFETY: the table reaches no row of any session, read just above.
            unsafe {
                refused.free();
                beside.free();
            }
        });
    }

    /// What waits that keep nothing refuse a session's open with, in bytes.
    const KEEP_BYTES: usize = 64;

    /// The program's links, whose waits refuse to keep anything for the session's handles.
    struct KeepRefused {
        links: ProgramLinks,
        transport: TransportHold,
        /// The rows of sessions' storage the transport's table held as the waits were asked.
        lent: Arc<Mutex<Option<usize>>>,
    }

    type ProgramLinks = crate::tests::AppLinks<SeededEntropy>;

    /// The waits of [`KeepRefused`].
    #[derive(Clone)]
    struct RefusingWaits {
        inner: <ProgramLinks as SessionLinks<LinkCount>>::Waits,
        transport: TransportHold,
        lent: Arc<Mutex<Option<usize>>>,
    }

    impl LinkWaits for RefusingWaits {
        type Wake = <<ProgramLinks as SessionLinks<LinkCount>>::Waits as LinkWaits>::Wake;

        fn wait(&self, on: &[LinkWait], timeout_us: u64) {
            self.inner.wait(on, timeout_us);
        }

        fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
            self.inner.wait_room(on, timeout_us)
        }

        fn hold_links(&self, _links: usize) -> Result<(), LinksRefused> {
            *self.lent.lock().unwrap() = Some(self.transport.with(|table| table.lent_rows()));
            Err(LinksRefused::NoMemory { bytes: KEEP_BYTES })
        }
    }

    impl crate::LinksEntropy for KeepRefused {
        type Source = <ProgramLinks as crate::LinksEntropy>::Source;
    }

    impl SessionLinks<LinkCount> for KeepRefused {
        type Body = <ProgramLinks as SessionLinks<LinkCount>>::Body;

        type Pump = <ProgramLinks as SessionLinks<LinkCount>>::Pump;

        type Dial = <ProgramLinks as SessionLinks<LinkCount>>::Dial;

        type Group = <ProgramLinks as SessionLinks<LinkCount>>::Group;

        type Listener = <ProgramLinks as SessionLinks<LinkCount>>::Listener;

        type Waits = RefusingWaits;

        fn groups_apart(&self) -> wz_runtime_coop::group_transport::GroupsApart {
            self.links.groups_apart()
        }

        fn waits(&self) -> RefusingWaits {
            RefusingWaits {
                inner: self.links.waits(),
                transport: self.transport.clone(),
                lent: Arc::clone(&self.lent),
            }
        }

        fn open_acceptor_in(
            &self,
            port: u16,
            place: &mut dyn BodyPlace<Self::Body>,
        ) -> Result<(), LinkOpenError> {
            self.links.open_acceptor_in(port, place)
        }

        fn open_initiator_in(
            &self,
            to: Locator,
            place: &mut dyn BodyPlace<Self::Body>,
        ) -> Result<(), LinkOpenError> {
            self.links.open_initiator_in(to, place)
        }

        // The plan lays the links' cells and rows out by the program's links, as an open over
        // them does.
        const LINK_CELL_BYTES: usize = <ProgramLinks as SessionLinks<LinkCount>>::LINK_CELL_BYTES;

        const LINKS_TAKE_CELLS: bool = <ProgramLinks as SessionLinks<LinkCount>>::LINKS_TAKE_CELLS;

        const PROGRAM_QUEUES: bool = true;

        fn lend_program_queues(&mut self, queues: LentRows) {
            self.links.lend_program_queues(queues);
        }
    }

    /// The session's waits are taken of its links once their rows are lent, so what the waits keep
    /// of the rows is the session's; an open they refuse there gives the rows back before its
    /// block, and the block once. The links are made where the engine keeps them, so in either
    /// form the block is taken before their waits are. CONTROL: the open is refused by what the
    /// waits answered, with one block asked for. Turned red by waits taken before the lend (no row
    /// stands as they are asked), and by a refusal after it that leaves the rows lent.
    #[test]
    fn an_open_refused_at_its_waits_gives_its_rows_back_before_its_block() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let transport = AppTransport::over_port(AppLinkTable::new(), Taking, None);
            let memory: &'static Noting = Box::leak(Box::new(Noting {
                transport: transport.clone(),
                asked: Mutex::default(),
                reached: Mutex::default(),
                kept: Mutex::default(),
            }));
            let (config, policy) = stated();
            let lent = Arc::new(Mutex::new(None));
            let links = KeepRefused {
                links: app_links(SessionTransport::new(transport.clone(), &config.limits)),
                transport: transport.clone(),
                lent: Arc::clone(&lent),
            };
            let refused = Session::<_, _>::open_made_in(
                links,
                sim.clock(),
                sim.entropy(),
                config,
                policy,
                OpenKeyIds::none(),
                OpenStorage {
                    memory: crate::arena::AnyMemory::of(memory),
                    plan: PlanFrom::config(),
                },
            )
            .err();
            assert_eq!(
                refused,
                Some(OpenError::Arena(ArenaRefused::NoMemory {
                    bytes: KEEP_BYTES
                }))
            );
            let rows = lent.lock().unwrap().expect("the waits are asked");
            assert!(rows > 0, "the rows stand lent as the waits are taken");
            assert_eq!(*memory.asked.lock().unwrap(), 1, "CONTROL");
            assert_eq!(
                memory.reached.lock().unwrap().as_slice(),
                [0],
                "the block goes back once, its rows out of the table"
            );
            assert_eq!(transport.with(|table| table.lent_rows()), 0);
            // SAFETY: the table reaches no row of any session, read just above.
            unsafe { memory.free() };
        });
    }
}

/// The ports of a transport an application drives.
mod under_way {
    use wz_capi_port::{SessionDrive, StepRefused};
    use wz_session_core::app_link_table::ProgramEvent;
    use wz_session_core::link_life::OpenRetry;

    use super::*;
    use crate::{OpenError, OpenPersistence};

    /// The seed the tests of a port under way run on.
    const SEED: u64 = 0x5eed_a11e;

    /// The schemes a port under way is opened over (`udp/` with the udp listener), each with the
    /// remote end of a connection the program accepts on it.
    const SCHEMES: &[(&str, &str)] = &[
        ("tcp", "tcp/198.51.100.3:50000"),
        #[cfg(feature = "udp-listen")]
        ("udp", "udp/198.51.100.3:50000"),
    ];

    /// The port whose open the program of [`Late`] keeps under way; every other is up at once.
    const LATE: &str = "127.0.0.1:7447";

    /// An endpoint to dial, which the program of [`Late`] refuses.
    const UNREACHED: &str = "tcp/127.0.0.1:7500";

    /// The port whose open the program of [`Late`] refuses at once, as a stack refuses a port
    /// another socket holds.
    const TAKEN: &str = "127.0.0.1:7449";

    /// An endpoint to dial whose dial the program of [`Late`] keeps under way, to be reported
    /// at a later step.
    const DIALLED_LATE: &str = "tcp/127.0.0.1:7501";

    /// What the program of [`Late`] was asked: each link to open, by its locator, and, where
    /// the session joins groups, each link something was sent on, and what it answers the joins
    /// of groups, in the order it is asked them, before it answers each as under way.
    #[derive(Default)]
    struct Asked {
        opens: Mutex<Vec<(LinkHandle, String)>>,
        #[cfg(feature = "group")]
        sent: Mutex<Vec<LinkHandle>>,
        #[cfg(feature = "group")]
        joins: Mutex<Vec<Join>>,
    }

    /// How the program of [`Late`] answers a join of a group, where it does not answer it as
    /// under way.
    #[cfg(feature = "group")]
    enum Join {
        /// Under way, as a join it is told nothing of.
        #[cfg(feature = "multicast-beside-unicast")]
        UnderWay,
        /// Joined at once.
        Up,
        /// Refused at once.
        Refused,
        /// Under way, the join of the group asked before it for `.1` reported failed first, from
        /// another thread, before the call that asked for this one returns.
        #[cfg(feature = "multicast-beside-unicast")]
        ClosesFrom(Loose<AppTransport>, &'static str),
    }

    impl Asked {
        /// The handle of the last link the program was asked to open for `locator`.
        fn port(&self, locator: &str) -> LinkHandle {
            self.opens
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(_, asked)| asked == locator)
                .map(|(handle, _)| *handle)
                .expect("the program was asked to open the port")
        }

        /// How many times the program was asked to open a link for `locator`.
        fn opens(&self, locator: &str) -> usize {
            self.opens
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, asked)| asked == locator)
                .count()
        }

        /// Whether the session sent anything on `link`.
        #[cfg(feature = "group")]
        fn sent_on(&self, link: LinkHandle) -> bool {
            self.sent.lock().unwrap().contains(&link)
        }

        /// How many times the session sent anything on `link`.
        #[cfg(feature = "group")]
        fn sends_on(&self, link: LinkHandle) -> usize {
            self.sent
                .lock()
                .unwrap()
                .iter()
                .filter(|sent| **sent == link)
                .count()
        }

        /// Answer the joins of groups the program is asked next with `joins`, in order.
        #[cfg(feature = "group")]
        fn answer_joins(&self, joins: impl IntoIterator<Item = Join>) {
            self.joins.lock().unwrap().extend(joins);
        }

        /// The handle of each link the program was asked to open for `locator`, in the order
        /// it was asked.
        #[cfg(feature = "group")]
        fn handles(&self, locator: &str) -> Vec<LinkHandle> {
            self.opens
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, asked)| asked == locator)
                .map(|(handle, _)| *handle)
                .collect()
        }

        /// How the program answers the join of a group it is asked now.
        #[cfg(feature = "group")]
        fn join(&self) -> ProgramOpen {
            let next = {
                let mut joins = self.joins.lock().unwrap();
                (!joins.is_empty()).then(|| joins.remove(0))
            };
            match next {
                Some(Join::Refused) => ProgramOpen::Refused,
                Some(Join::Up) => ProgramOpen::Up,
                #[cfg(feature = "multicast-beside-unicast")]
                Some(Join::ClosesFrom(transport, locator)) => {
                    // SAFETY: the test's transport stands while it calls.
                    let transport = unsafe { transport.hold() }.expect("the transport asks");
                    let first = self.port(locator);
                    std::thread::spawn(move || transport.event(first, ProgramEvent::Closed))
                        .join()
                        .expect("the reporting thread")
                        .expect("the join reported failed");
                    ProgramOpen::Pending
                }
                #[cfg(feature = "multicast-beside-unicast")]
                Some(Join::UnderWay) => ProgramOpen::Pending,
                None => ProgramOpen::Pending,
            }
        }
    }

    /// A program that answers the open of a port on [`LATE`], the dial of [`DIALLED_LATE`] and
    /// the join of a group as under way, to be reported at a later step, unless told otherwise
    /// of the group (`Asked::joins`), refuses every other dial, takes every other link at once,
    /// and writes whatever is sent.
    struct Late(Arc<Asked>);

    impl AppPort for Late {
        fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
            self.0
                .opens
                .lock()
                .unwrap()
                .push((link, locator.to_owned()));
            match kind {
                AppLinkKind::StreamListen | AppLinkKind::DatagramListen
                    if locator.ends_with(TAKEN) =>
                {
                    ProgramOpen::Refused
                }
                AppLinkKind::StreamListen | AppLinkKind::DatagramListen
                    if !locator.ends_with(LATE) =>
                {
                    ProgramOpen::Up
                }
                #[cfg(feature = "group")]
                AppLinkKind::Group => self.0.join(),
                #[cfg(not(feature = "group"))]
                AppLinkKind::Group => ProgramOpen::Pending,
                AppLinkKind::StreamListen | AppLinkKind::DatagramListen => ProgramOpen::Pending,
                AppLinkKind::StreamDial if locator == DIALLED_LATE => ProgramOpen::Pending,
                _ => ProgramOpen::Refused,
            }
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            #[cfg(feature = "group")]
            self.0.sent.lock().unwrap().push(_link);
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, _link: LinkHandle) {}
    }

    std::thread_local! {
        static MARK: u8 = const { 0 };
    }

    /// The calling thread's word: the address of its own mark, which no other running thread shares,
    /// and never 0.
    fn this_thread() -> usize {
        MARK.with(|mark| core::ptr::from_ref(mark) as usize)
    }

    /// A transport over [`Late`] that names the thread it is called on, what its program was asked,
    /// and the word of the test's thread, on which every session opened over it here is driven.
    fn bound_transport() -> (TransportHold, Arc<Asked>, usize) {
        let asked = Arc::new(Asked::default());
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            Late(Arc::clone(&asked)),
            Some(this_thread),
        );
        let word = this_thread();
        (transport, asked, word)
    }

    /// A session the application drives, over the simulated world's clock.
    type Held = crate::EngineHold<
        Session<
            crate::tests::AppLinks<crate::tests::sim::SeededEntropy>,
            crate::tests::sim::SetClock,
        >,
    >;

    /// The links of a session driven over such a transport.
    type HeldLinks = crate::tests::AppLinks<crate::tests::sim::SeededEntropy>;

    /// A session opened with `config` driven over such a transport.
    fn open_with(
        sim: &Sim,
        transport: &TransportHold,
        config: crate::tests::Stated,
    ) -> Result<Held, OpenError> {
        let links = app_links(
            SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
        );
        open_over(sim, links, config)
    }

    /// A session opened with `config` over `links`, as [`open_with`] opens one.
    fn open_over(
        sim: &Sim,
        links: HeldLinks,
        config: crate::tests::Stated,
    ) -> Result<Held, OpenError> {
        Session::open_stated(links, sim.clock(), sim.entropy(), config)
    }

    /// A session that listens on `listen`, with `persistence`, driven over such a transport: opened
    /// with its late port under way, which a failed open would have refused.
    fn open_listening(
        sim: &Sim,
        transport: &TransportHold,
        listen: Vec<String>,
        persistence: OpenPersistence,
    ) -> Held {
        let config = client_config()
            .with(|config| CoopConfig {
                persistence,
                ..config
            })
            .listen(listen);
        match open_with(sim, transport, config) {
            Ok(engine) => engine,
            Err(refused) => panic!("a port under way refused the open: {refused:?}"),
        }
    }

    /// A port of each kind (`udp/` with the udp listener) a peer listens on, which the program
    /// reports listening only after the open returned: the open returns with it under way and a step
    /// lets it be, a step after the program reports it up keeps it, and a connection the program
    /// accepts on it is taken by the next step; the port is listed as listening only once it
    /// listens. A peer and not a client: a client's ports serve nobody
    /// (`AddedFaces::hold_ports_while_handshaking`). Turned red by an open that
    /// refuses a port under way (`open_port` waiting as `open_link` does), by a port asked for no
    /// connection once it listens (`LinkSupervisor::accept_at` never marking it listening), and by
    /// a port under way listed as listening (`LinkSupervisor::port_listens` answering for it).
    #[test]
    fn a_port_reported_up_after_the_open_listens_and_takes_a_connection() {
        for &(scheme, remote) in SCHEMES {
            let sim = Sim::new(SEED);
            let (transport, asked, word) = bound_transport();
            let late = format!("{scheme}/{LATE}");
            let peer = client_config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .listen(vec![late.clone()]);
            let engine = match open_with(&sim, &transport, peer) {
                Ok(engine) => engine,
                Err(refused) => panic!("{scheme}: a port under way refused the open: {refused:?}"),
            };
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "{scheme}: under way"
            );
            assert!(
                crate::tests::listened(&engine).is_empty(),
                "{scheme}: a port under way does not listen yet"
            );
            let port = asked.port(&late);
            transport.event(port, ProgramEvent::Connected).unwrap();
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "{scheme}: listening"
            );
            assert_eq!(
                crate::tests::listened(&engine),
                core::slice::from_ref(&late)
            );
            transport.accepted(port, remote).unwrap();
            assert!(
                !transport.with(|table| table.rests()),
                "CONTROL: {scheme}: the connection waits for the session"
            );
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            assert!(
                transport.with(|table| table.rests()),
                "{scheme}: the step took the connection"
            );
            drop(engine);
            transport.end_drive(word);
        }
    }

    /// A port of each kind (`udp/` with the udp listener) the program reports failed after the open
    /// returned, which the open requires (zenoh-pico's default): the step that hears it ends the
    /// session, and every step after it is refused as closed. The CONTROL is the step before the
    /// report. Turned red by a refused port passed over whatever the open required
    /// (`LinkPlan::port_refused`), and by a refusal no step judges (`LinkSupervisor::accept_at`
    /// answering it as broken).
    #[test]
    fn a_required_port_the_program_fails_after_the_open_ends_the_session() {
        for &(scheme, _) in SCHEMES {
            let sim = Sim::new(SEED);
            let (transport, asked, word) = bound_transport();
            let late = format!("{scheme}/{LATE}");
            let engine = open_listening(
                &sim,
                &transport,
                vec![late.clone()],
                OpenPersistence::default(),
            );
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "CONTROL: {scheme}: under way"
            );
            transport
                .event(asked.port(&late), ProgramEvent::Closed)
                .unwrap();
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Err(StepRefused::Closed),
                "{scheme}: the required port failed"
            );
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Err(StepRefused::Closed)
            );
            drop(engine);
            transport.end_drive(word);
        }
    }

    /// A port the open does not require, which the program reports failed after the open returned,
    /// is passed over while the session holds another port, which it goes on listening on; with no
    /// other port, endpoint or group left the session ends, as an open with nothing to open fails.
    /// The CONTROL is the port up at once, the one listed as listening while the other is under
    /// way. Turned red by a port not required that ends the session it leaves a port to
    /// (`LinkPlan::judge_ports` reading the requirement alone), by one that leaves the session with
    /// nothing to open and running, and by a port under way listed as listening.
    #[test]
    fn a_port_not_required_that_fails_after_the_open_is_passed_over_while_another_stands() {
        let not_required = OpenPersistence {
            listen_required: false,
            ..OpenPersistence::default()
        };
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let late = format!("tcp/{LATE}");
        let other = "tcp/127.0.0.1:7448".to_owned();
        let engine = open_listening(
            &sim,
            &transport,
            vec![late.clone(), other.clone()],
            not_required,
        );
        assert_eq!(
            crate::tests::listened(&engine),
            core::slice::from_ref(&other),
            "CONTROL: the port up at once listens, the one under way not yet"
        );
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            crate::tests::listened(&engine),
            [other],
            "the failed port is passed over"
        );
        drop(engine);
        transport.end_drive(word);

        let (transport, asked, word) = bound_transport();
        let engine = open_listening(&sim, &transport, vec![late.clone()], not_required);
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "a session left with nothing to open ends"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// A port the program refuses at once, which the open does not require: under the session's
    /// `listen-in-background` policy the open goes on with nothing else to open, and listens on
    /// the port again behind it at the pace of its retry, or never where it tries nothing again,
    /// as zenoh adds such a listener; under the policy off, as zenoh-pico's open, an open that
    /// tries nothing again fails with nothing left to open. The CONTROL is the step before the
    /// first wait is over, which asks the program nothing. Turned red by an open that does not
    /// read the policy (`LinkPlan::open_ports` retrying such a port in the call), by a port it
    /// could not listen on that fails the open under the policy (`LinkPlan::goes_on_without`),
    /// and by a refused port that is not listened on again (`LinkSupervisor::port_refused`
    /// keeping no port that never listened, or `LinkSupervisor::port_due_again` not reading it).
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_port_refused_at_the_open_is_listened_on_behind_it_only_under_the_policy() {
        use wz_session_core::policy::{ListenInBackground, SessionPolicy};
        let under = |value| {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_listen_in_background(value)
                .expect("a build carrying listen-in-background admits both values");
            policy
        };
        let taken = format!("tcp/{TAKEN}");
        let config = |listen| {
            client_config()
                .with(|config| CoopConfig {
                    persistence: OpenPersistence {
                        listen,
                        listen_required: false,
                        ..OpenPersistence::default()
                    },
                    ..config
                })
                .listen(vec![taken.clone()])
        };
        let sim = Sim::new(SEED);
        let open_under = |transport: &TransportHold, listen, value| -> Result<Held, OpenError> {
            let config = config(listen);
            let links = app_links(
                SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
            );
            Session::open_stated_under(links, sim.clock(), sim.entropy(), config, under(value))
        };

        let (transport, asked, word) = bound_transport();
        assert!(
            open_under(&transport, OpenRetry::Once, ListenInBackground::Off).is_err(),
            "off: an open left with nothing to open fails"
        );
        assert_eq!(asked.opens(&taken), 1, "off: tried once");
        transport.end_drive(word);

        let (transport, asked, word) = bound_transport();
        let engine = open_under(&transport, OpenRetry::Once, ListenInBackground::On)
            .unwrap_or_else(|refused| panic!("on: the open goes on: {refused:?}"));
        assert!(
            crate::tests::listened(&engine).is_empty(),
            "on: nothing listens"
        );
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(&taken), 1, "on: no retry, so tried once");
        drop(engine);
        transport.end_drive(word);

        let (transport, asked, word) = bound_transport();
        let engine = open_under(
            &transport,
            OpenRetry::For { ms: 1_000 },
            ListenInBackground::On,
        )
        .unwrap_or_else(|refused| panic!("on: the open does not wait: {refused:?}"));
        assert_eq!(asked.opens(&taken), 1, "on: tried once by the open");
        sim.advance_ms(99);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(&taken), 1, "CONTROL: not before the first wait");
        sim.advance_ms(1);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(&taken),
            2,
            "on: listened on again behind the open"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// A peer that states nothing to dial, listen on or join starts alone under the session's
    /// `listen-in-background` policy, as zenoh's peer does, and its open ends with no endpoint
    /// under the policy off, as zenoh-pico's does; a client ends either way, as zenoh's client
    /// that reaches no node does. Turned red by an open that does not ask
    /// `LinkPlan::starts_alone`, or by one that starts a client alone.
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_peer_with_nothing_to_open_starts_alone_only_under_the_policy() {
        use wz_session_core::policy::{ListenInBackground, SessionPolicy};
        use wz_session_core::WhatAmI;
        let sim = Sim::new(SEED);
        for (whatami, value, starts) in [
            (WhatAmI::Peer, ListenInBackground::On, true),
            (WhatAmI::Peer, ListenInBackground::Off, false),
            (WhatAmI::Client, ListenInBackground::On, false),
        ] {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_listen_in_background(value)
                .expect("a build carrying listen-in-background admits both values");
            let (transport, _, word) = bound_transport();
            let config = client_config().with(|config| CoopConfig { whatami, ..config });
            let links = app_links(
                SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
            );
            let opened: Result<Held, OpenError> =
                Session::open_stated_under(links, sim.clock(), sim.entropy(), config, policy);
            match opened {
                Ok(engine) => {
                    assert!(starts, "{whatami:?} {value:?}: started alone");
                    assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                    drop(engine);
                }
                Err(refused) => {
                    assert!(!starts, "{whatami:?} {value:?}: refused as {refused:?}");
                    assert_eq!(refused, OpenError::NoEndpoint, "{whatami:?} {value:?}");
                }
            }
            transport.end_drive(word);
        }
    }

    /// A port the open requires, which the program reports failed after the open returned, is
    /// listened on again at the pace of the open's persistence (`OpenPersistence::listen`), as
    /// the open retries a port it could not listen on: not before the first wait, again after it,
    /// and listening once the program reports the port listened on again up. A retry whose bound
    /// passes lets the port go, which ends the session that required it. The CONTROL is the step
    /// before the first wait is over, which asks the program nothing. Turned red by a refused port
    /// judged at once whatever the retry (`LinkPlan::port_refused` letting it go), by a pace counted
    /// anew at each refusal (the pace the port's row keeps not read), whose bound would never pass,
    /// by a port listened on again before its time or never (`LinkSupervisor::port_due_again`,
    /// the port's time left out of the session's dues), and by a refused port's listener held
    /// until the next replaces it (`LinkSupervisor::port_refused`), whose row the port's own
    /// reservation did not count. Only under the session's `listen-in-background` policy, which a
    /// build without the capability does not hold.
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_port_refused_after_the_open_is_listened_on_again_at_the_opens_pace() {
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let late = format!("tcp/{LATE}");
        let retried = |ms| OpenPersistence {
            listen: OpenRetry::For { ms },
            ..OpenPersistence::default()
        };
        let engine = open_listening_under(
            &sim,
            &transport,
            vec![late.clone()],
            retried(1_000),
            background_on(),
        );
        assert_eq!(transport.link_count(), 1, "CONTROL: the port's row");
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Ok(()),
            "a port to listen on again does not end the session"
        );
        assert_eq!(
            transport.link_count(),
            0,
            "the refused port gave its row of the program's table back"
        );
        sim.advance_ms(99);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(&late), 1, "CONTROL: not before the first wait");
        sim.advance_ms(1);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(&late),
            2,
            "listened on again after the first wait"
        );
        assert_eq!(transport.link_count(), 1, "listened on again in one row");
        assert!(
            crate::tests::listened(&engine).is_empty(),
            "under way again"
        );
        transport
            .event(asked.port(&late), ProgramEvent::Connected)
            .unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            crate::tests::listened(&engine),
            core::slice::from_ref(&late)
        );
        drop(engine);
        transport.end_drive(word);

        // A bound of 150 ms: a wait of 100 ms, then the 50 ms left of it, then none.
        let (transport, asked, word) = bound_transport();
        let engine = open_listening_under(
            &sim,
            &transport,
            vec![late.clone()],
            retried(150),
            background_on(),
        );
        for (wait_ms, opens) in [(100, 2), (50, 3)] {
            transport
                .event(asked.port(&late), ProgramEvent::Closed)
                .unwrap();
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            sim.advance_ms(wait_ms);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            assert_eq!(asked.opens(&late), opens, "after {wait_ms} ms");
        }
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "the retry is over and the port was required"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// The session's policy with `listen-in-background` off, as the zenoh-pico preset states it,
    /// the one value a build without the capability holds.
    fn background_off() -> wz_session_core::policy::SessionPolicy {
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        #[cfg(feature = "listen-in-background")]
        let policy = {
            let mut policy = policy;
            policy
                .select_listen_in_background(wz_session_core::policy::ListenInBackground::Off)
                .expect("a build carrying listen-in-background admits off");
            policy
        };
        policy
    }

    /// The session's policy with `listen-in-background` on, as the zenoh and zenoh-c presets
    /// state it.
    #[cfg(feature = "listen-in-background")]
    fn background_on() -> wz_session_core::policy::SessionPolicy {
        let mut policy = wz_session_core::policy::SessionPolicy::defaults();
        policy
            .select_listen_in_background(wz_session_core::policy::ListenInBackground::On)
            .expect("a build carrying listen-in-background admits on");
        policy
    }

    /// [`open_listening`] under `policy`.
    fn open_listening_under(
        sim: &Sim,
        transport: &TransportHold,
        listen: Vec<String>,
        persistence: OpenPersistence,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> Held {
        let config = client_config()
            .with(|config| CoopConfig {
                persistence,
                ..config
            })
            .listen(listen);
        let links = app_links(
            SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
        );
        match Session::open_stated_under(links, sim.clock(), sim.entropy(), config, policy) {
            Ok(engine) => engine,
            Err(refused) => panic!("a port under way refused the open: {refused:?}"),
        }
    }

    /// A port the program reports failed after the open returned, where the session's
    /// `listen-in-background` policy is off (the zenoh-pico preset), is let go of at once and the
    /// session judged without it as the open judges a port it could not listen on, as zenoh-pico's
    /// accept task ends with its socket: a port the open does not require is never listened on
    /// again, and the session goes on on the port beside it; a port the open requires ends the
    /// session at that step. The CONTROL is both ports' rows of the program's table before the
    /// refusal. Turned red by a refused port kept to be listened on again with the policy off
    /// (`PortRetry::Behind` taken whatever the policy), and by a required port's refusal that
    /// leaves the session standing.
    #[test]
    fn a_port_refused_after_the_open_is_let_go_of_where_the_policy_is_off() {
        let sim = Sim::new(SEED);
        let late = format!("tcp/{LATE}");
        let up = String::from("tcp/127.0.0.1:7448");
        let retried = |listen_required| OpenPersistence {
            listen: OpenRetry::For { ms: 1_000 },
            listen_required,
            ..OpenPersistence::default()
        };

        let (transport, asked, word) = bound_transport();
        let engine = open_listening_under(
            &sim,
            &transport,
            vec![late.clone(), up.clone()],
            retried(false),
            background_off(),
        );
        assert_eq!(transport.link_count(), 2, "CONTROL: both ports' rows");
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Ok(()),
            "the port beside it holds the session"
        );
        assert_eq!(
            transport.link_count(),
            1,
            "the refused port gave its row of the program's table back"
        );
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(&late), 1, "never listened on again");
        assert_eq!(crate::tests::listened(&engine), core::slice::from_ref(&up));
        drop(engine);
        transport.end_drive(word);

        let (transport, asked, word) = bound_transport();
        let engine = open_listening_under(
            &sim,
            &transport,
            vec![late.clone()],
            retried(true),
            background_off(),
        );
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "a required port's refusal ends the session at that step"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// [`open_with`] of `config` under `policy`, whose endpoints read the statements `statements`.
    #[cfg(all(
        feature = "link-times",
        any(feature = "group", feature = "listen-in-background")
    ))]
    fn open_stating(
        sim: &Sim,
        transport: &TransportHold,
        config: crate::tests::Stated,
        statements: wz_session_core::link_settings::LinkStatements,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> Held {
        let links = app_links(
            SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
        );
        Session::open_made_in(
            links,
            sim.clock(),
            sim.entropy(),
            config.stating(statements),
            policy,
            crate::OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .unwrap_or_else(|refused| panic!("a statement refused the open: {refused:?}"))
    }

    /// A group whose endpoint states how many keepalives it sends in a lease sends that many in
    /// each quiet one. The CONTROL is the same group with the lease and the beacon interval stated
    /// alone, which sends its preset's. Turned red by a join that does not tell its session the
    /// count (`GroupPlace::open`).
    #[cfg(all(feature = "group", feature = "link-times"))]
    #[test]
    fn a_group_sends_the_keepalives_its_endpoint_states_in_each_lease() {
        use wz_session_core::link_settings::{LinkSettings, LinkStatements};

        let group_at = crate::tests::group_stack::GROUP;
        let sent_in_a_lease = |group_keep_alive| {
            let sim = Sim::new(SEED);
            let (transport, asked, word) = bound_transport();
            let mut statements = LinkStatements::new();
            let stated = LinkSettings::default()
                .with_lease_ms(Some(3_000))
                .with_join_interval_ms(Some(60_000))
                .with_group_keep_alive(group_keep_alive);
            statements
                .state(group_at, stated)
                .expect("a lease, a beacon and a count");
            let config = crate::tests::group_stack::member_config(1, group_at);
            let engine = open_stating(&sim, &transport, config, statements, background_off());
            let group = asked.port(group_at);
            transport.event(group, ProgramEvent::Connected).unwrap();
            let sent = |asked: &Asked| {
                let sent = asked.sent.lock().unwrap();
                sent.iter().filter(|on| **on == group).count()
            };
            let mut before = 0;
            for now_ms in (0..=6_000).step_by(100) {
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                if now_ms == 3_000 {
                    before = sent(&asked);
                }
                sim.advance_ms(100);
            }
            let in_a_lease = sent(&asked) - before;
            drop(engine);
            transport.end_drive(word);
            in_a_lease
        };
        let preset = sent_in_a_lease(None);
        assert_ne!(preset, 10, "CONTROL: the preset's own count");
        assert_eq!(sent_in_a_lease(Some(10)), 10);
    }

    /// The count of keepalives one group's endpoint states is that group's alone: of two groups of
    /// one session, the one that states ten sends ten in a quiet lease and the one beside it as many
    /// as it does where neither states any. The CONTROL is that session, whose groups send alike.
    /// Turned red by a count read for the session's groups together, or for another group's row.
    #[cfg(all(
        feature = "group",
        feature = "link-times",
        feature = "multicast-beside-unicast"
    ))]
    #[test]
    fn a_groups_stated_keepalives_leave_the_group_beside_it_its_own() {
        use wz_session_core::link_settings::{LinkSettings, LinkStatements};

        const BESIDE: &str = "udp/239.7.7.8:7448#iface=lan7";
        const LEASE_MS: u64 = 3_000;
        let group_at = crate::tests::group_stack::GROUP;
        let sent_in_a_lease = |stated: Option<u32>| {
            let sim = Sim::new(SEED);
            let (transport, asked, word) = bound_transport();
            let mut statements = LinkStatements::new();
            let quiet = LinkSettings::default()
                .with_lease_ms(Some(LEASE_MS))
                .with_join_interval_ms(Some(60_000));
            for (endpoint, count) in [(group_at, stated), (BESIDE, None)] {
                statements
                    .state(endpoint, quiet.with_group_keep_alive(count))
                    .expect("a lease, a beacon and a count");
            }
            let mut config = crate::tests::group_stack::member_config(1, group_at);
            let beside = wz_capi_port::group::GroupJoin {
                endpoint: BESIDE.to_owned(),
                slot: wz_session_core::link_restriction::LinkSlot::group(1),
                ..config.groups[0].clone()
            };
            config.groups.push(beside);
            let engine = open_stating(&sim, &transport, config, statements, background_off());
            let groups = [group_at, BESIDE].map(|endpoint| asked.port(endpoint));
            for group in groups {
                transport.event(group, ProgramEvent::Connected).unwrap();
            }
            let sent = || groups.map(|group| asked.sends_on(group));
            let mut before = [0; 2];
            for now_ms in (0..=2 * LEASE_MS).step_by(100) {
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                if now_ms == LEASE_MS {
                    before = sent();
                }
                sim.advance_ms(100);
            }
            let after = sent();
            drop(engine);
            transport.end_drive(word);
            [after[0] - before[0], after[1] - before[1]]
        };
        let [own, beside] = sent_in_a_lease(None);
        assert_eq!(
            own, beside,
            "CONTROL: two groups that state none send alike"
        );
        assert_ne!(own, 10, "CONTROL: the preset's own count");
        assert_eq!(sent_in_a_lease(Some(10)), [10, beside]);
    }

    /// A port under the session's `listen-in-background` policy, and a group of a build with
    /// `group-join-retry`, whose endpoints state the waits between their tries, refused after the
    /// open returned, are tried again at those waits, the second longer than the first, and not at
    /// the pace of the open's persistence, whose first wait is 100 ms. The CONTROL is the step a
    /// millisecond before each wait is over. Turned red by a port or a group tried again at the
    /// persistence's pace (`OpenPersistence::listen_next` or the group's life given no statement).
    #[cfg(all(
        feature = "link-times",
        any(
            feature = "listen-in-background",
            all(feature = "group", feature = "group-join-retry")
        )
    ))]
    #[test]
    fn a_port_and_a_group_refused_are_tried_again_at_their_own_waits() {
        use wz_session_core::link_settings::{LinkRetry, LinkSettings, LinkStatements};

        let persistence = OpenPersistence {
            listen: OpenRetry::For { ms: 60_000 },
            ..OpenPersistence::default()
        };
        let tried = [
            #[cfg(feature = "listen-in-background")]
            (
                format!("tcp/{LATE}"),
                background_on(),
                client_config()
                    .with(|config| CoopConfig {
                        persistence,
                        ..config
                    })
                    .listen(vec![format!("tcp/{LATE}")]),
            ),
            #[cfg(all(feature = "group", feature = "group-join-retry"))]
            (
                String::from(crate::tests::group_stack::GROUP),
                background_off(),
                crate::tests::group_stack::member_config(1, crate::tests::group_stack::GROUP).with(
                    |config| CoopConfig {
                        persistence,
                        ..config
                    },
                ),
            ),
        ];
        for (endpoint, policy, mut config) in tried {
            // Stated for the text the config writes, a key no link reads in it. The program is handed
            // a group's text as it is written, and a port's locator alone.
            let tail = if endpoint.contains('#') { ';' } else { '#' };
            let written = format!("{endpoint}{tail}unheard=1");
            let handed = if config.groups.is_empty() {
                &endpoint
            } else {
                &written
            };
            for join in &mut config.groups {
                join.endpoint.clone_from(&written);
            }
            if !config.listens().is_empty() {
                config.set_listen([written.clone()]);
            }
            let sim = Sim::new(SEED);
            let (transport, asked, word) = bound_transport();
            let mut statements = LinkStatements::new();
            let retry = LinkSettings::default().with_retry(Some(LinkRetry {
                first_ms: 20,
                most_ms: 30,
            }));
            statements
                .state(&written, retry)
                .expect("waits of at least a millisecond");
            let engine = open_stating(&sim, &transport, config, statements, policy);
            for (wait_ms, opens) in [(20, 2), (30, 3), (30, 4)] {
                transport
                    .event(asked.port(handed), ProgramEvent::Closed)
                    .unwrap();
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                sim.advance_ms(wait_ms - 1);
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                assert_eq!(asked.opens(handed), opens - 1, "CONTROL: {handed}");
                sim.advance_ms(1);
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                assert_eq!(asked.opens(handed), opens, "{handed}: {wait_ms} ms");
            }
            drop(engine);
            transport.end_drive(word);
        }
    }

    /// A session that dials an endpoint no one answers and holds a port the program reports only
    /// later: the open rests the dial on the port while it is under way, and does not count it as
    /// listening, so an open told to reach its endpoints fails as unreachable, not as partial
    /// connectivity. Once the port is refused and let go of, the rest ends with it, and the
    /// session, with nothing left, ends at the step that heard it. The CONTROL is the same port
    /// reported up, which keeps the session listening, and a port up at once, with which the open
    /// told to reach its endpoints fails as partial connectivity. Turned red by a rest given only
    /// for a port that listens (`LinkPlan::rest_or_require` reading `ports_listening`), by a
    /// partial connectivity read off a port under way, and by a rested dial counted as standing
    /// once no port is left (`LinkPlan::judge_ports` not asking `end_when_unreached`).
    #[test]
    fn a_dial_rests_on_a_port_under_way_until_the_port_is_refused() {
        let sim = Sim::new(SEED);
        let late = format!("tcp/{LATE}");
        let dialling = |listen: Vec<String>, connect_required| {
            client_config()
                .with(|config| CoopConfig {
                    persistence: OpenPersistence {
                        listen_required: false,
                        connect_required,
                        ..OpenPersistence::default()
                    },
                    ..config
                })
                .dial(vec![UNREACHED.to_owned()])
                .listen(listen)
        };
        for (report, ends) in [
            (ProgramEvent::Connected, false),
            (ProgramEvent::Closed, true),
        ] {
            let (transport, asked, word) = bound_transport();
            let engine = match open_with(&sim, &transport, dialling(vec![late.clone()], false)) {
                Ok(engine) => engine,
                Err(refused) => panic!("the dial rests on the port under way: {refused:?}"),
            };
            assert!(
                crate::tests::listened(&engine).is_empty(),
                "{report:?}: under way"
            );
            transport.event(asked.port(&late), report).unwrap();
            let stepped = SessionDrive::step_once(&*engine, 0);
            if ends {
                assert_eq!(stepped, Err(StepRefused::Closed), "nothing is left");
            } else {
                assert_eq!(stepped, Ok(()), "CONTROL: the port listens");
                assert_eq!(
                    crate::tests::listened(&engine),
                    core::slice::from_ref(&late)
                );
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            }
            drop(engine);
            transport.end_drive(word);
        }

        let (transport, _, word) = bound_transport();
        assert!(
            matches!(
                open_with(&sim, &transport, dialling(vec![late.clone()], true)),
                Err(OpenError::Unreachable(_))
            ),
            "a port under way does not listen yet"
        );
        transport.end_drive(word);
        let (transport, _, word) = bound_transport();
        let up = "tcp/127.0.0.1:7448".to_owned();
        assert!(
            matches!(
                open_with(&sim, &transport, dialling(vec![up], true)),
                Err(OpenError::PartialConnectivity(_))
            ),
            "CONTROL: a port that listens makes the miss partial"
        );
        transport.end_drive(word);
    }

    /// A JOIN asked of a session a step ended is refused as one asked after its close is: the
    /// session's end is read where both ends write it, not off what only the close lets go of.
    /// The CONTROL is the same ask before the end, answered with no group counted, the group's
    /// join being under way. Turned red by an ask that reads the end off the session's release
    /// (`EngineHalf::released`), which a step's end leaves unwritten, or that answers what it walked
    /// past an end (`Session::send_join_on_groups`).
    #[cfg(feature = "group")]
    #[test]
    fn a_join_asked_of_a_session_a_step_ended_is_refused_as_after_its_close() {
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let engine = open_joining(&sim, &transport, OpenPersistence::default(), Vec::new());
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            engine.send_join_on_groups(),
            Ok(0),
            "CONTROL: a session under way is asked, and its group under way is not counted"
        );
        transport
            .event(
                asked.port(crate::tests::group_stack::GROUP),
                ProgramEvent::Closed,
            )
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "the step ended the session"
        );
        assert_eq!(
            engine.send_join_on_groups(),
            Err(wz_capi_port::Refusal::Closed),
            "a session a step ended is refused"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            engine.send_join_on_groups(),
            Err(wz_capi_port::Refusal::Closed),
            "and after its close, the same"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// A session that joins a group with `persistence` and listens on `listen`, opened with a
    /// config that joins the group again a second after it is lost.
    #[cfg(feature = "group")]
    fn open_joining(
        sim: &Sim,
        transport: &TransportHold,
        persistence: OpenPersistence,
        listen: Vec<String>,
    ) -> Held {
        let config = crate::tests::group_stack::member_config(1, crate::tests::group_stack::GROUP)
            .with(|config| CoopConfig {
                persistence,
                ..config
            })
            .under(crate::tests::rejoined_after(1_000))
            .listen(listen);
        match open_with(sim, transport, config) {
            Ok(engine) => engine,
            Err(refused) => panic!("a join under way refused the open: {refused:?}"),
        }
    }

    /// A group whose join the program reports only after the open returned: the open returns with
    /// it under way, and no session is seated on it, so nothing is sent to it and the session
    /// holds no transport on it, until the program reports it joined; the step after that sends
    /// the group the join's first JOIN, and the session holds a transport from then. The group's send
    /// part is in its row's send place from the open, under way as it is, and the step that finds the
    /// report looks at the row once before its step and once after it. Turned red by a send part
    /// placed by the look that opens the session (`Session::make_groups` placing none), by a report
    /// read and opened by two looks (`Session::group_input`), by an open that fails on a join under
    /// way or waits for it (`FaceLife::opens`), by a session opened on a join under way
    /// (`join_answered` not asking `GroupPump::waiting`), whose link is not open and which ends at
    /// its first step, and by a group under way counted as a transport (`TransportState::holds_transport` reading
    /// `joins_groups`, or `Session::has_transport` answering for any group it was told).
    #[cfg(feature = "group")]
    #[test]
    fn a_group_reported_joined_after_the_open_is_sent_its_join_then() {
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let engine = open_joining(&sim, &transport, OpenPersistence::default(), Vec::new());
        let group = asked.port(crate::tests::group_stack::GROUP);
        for _ in 0..3 {
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        }
        assert!(
            !asked.sent_on(group),
            "nothing is sent to a group not joined yet"
        );
        assert!(
            !engine.has_transport(),
            "a group under way is no transport yet"
        );
        #[cfg(all(feature = "threads", feature = "std", not(wz_one_lock)))]
        assert!(
            engine.holding_the_group_place(|| ()).is_some(),
            "the group's send part is in its place, its join under way"
        );
        let looks = || {
            engine
                .takes
                .group_looks
                .load(std::sync::atomic::Ordering::SeqCst)
        };
        let before = looks();
        transport.event(group, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(group), "the join's first JOIN");
        assert_eq!(
            looks() - before,
            2,
            "a look before the row's step, one after"
        );
        assert!(engine.has_transport(), "the group joined is a transport");
        drop(engine);
        transport.end_drive(word);
    }

    /// A group's session is read where its join placed it: the join writes the session in the
    /// group's place before the program reports the group joined, its receive half there; the
    /// session the report opens is that one, at the same address, and its first step sends its
    /// JOIN; a join again after the group was lost writes its session in the same place, and once
    /// reported joined sends its JOIN on its own link through the send part the first join placed,
    /// which reaches whichever join the group's row holds. The CONTROL is the session before the
    /// report, written and not opened. Turned red by a join that builds a value it moves into the
    /// place (`GroupFaces::join_group` handing the row's column a seed the seat builds the session
    /// of), which leaves the place empty until the report, or by a send part that keeps the link of
    /// the join that placed it (`GroupFace::send_part`, `GroupTx::link`).
    #[cfg(feature = "group")]
    #[test]
    fn a_groups_session_is_read_where_its_join_placed_it() {
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let engine = open_joining(&sim, &transport, OpenPersistence::default(), Vec::new());
        let group = asked.port(group_at);
        let (placed, opened) = engine
            .group_session_at(0)
            .expect("the join wrote its session in the group's place");
        assert!(!opened, "CONTROL: a join under way is not opened");
        transport.event(group, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(group), "the join's first JOIN");
        assert_eq!(
            engine.group_session_at(0),
            Some((placed, true)),
            "the session opened where the join wrote it"
        );
        transport.event(group, ProgramEvent::Closed).unwrap();
        for _ in 0..4 {
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            if asked.opens(group_at) > 1 {
                break;
            }
            sim.advance_ms(1_000);
        }
        assert_eq!(asked.opens(group_at), 2, "the lost group is joined again");
        assert_eq!(
            engine.group_session_at(0),
            Some((placed, false)),
            "the join again wrote its session in the same place"
        );
        let again = asked.port(group_at);
        let sent_before = asked.sends_on(again);
        transport.event(again, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(
            asked.sends_on(again) > sent_before,
            "the join again's first JOIN, on its own link"
        );
        assert_eq!(
            engine.group_session_at(0),
            Some((placed, true)),
            "the join again opened where it wrote its session"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// A join of a group made while the program's batch window stands holds no window, as
    /// zenoh-pico's transport opened again holds none: each put on it leaves as it is made, none of
    /// them lost, on the group's first join and on a join again after the group was lost. The
    /// program's next start opens the join's window, where two puts leave as one datagram at the
    /// flush (the CONTROL). Turned red by a join that takes the window the program opened before it,
    /// where the puts wait for a flush, and by a start that opens nothing on a join made after one.
    #[cfg(feature = "group")]
    #[test]
    fn a_group_joined_in_an_open_batch_window_holds_none_until_the_next_start() {
        use wz_capi_port::{BatchStep, WireKey};
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;

        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let engine = open_joining(&sim, &transport, OpenPersistence::default(), Vec::new());
        let put_two = || {
            for payload in [b"first".as_slice(), b"second"] {
                engine
                    .publish_on_wire_all(
                        "demo/group/a",
                        &WireKey::literal(),
                        payload,
                        &PublishOptions::put().with_locality(Locality::Remote),
                    )
                    .expect("a put the group carries");
            }
        };
        // The group the program was last asked to join, reported joined and stepped to rest.
        let seat = || {
            let group = asked.port(group_at);
            transport.event(group, ProgramEvent::Connected).unwrap();
            for _ in 0..3 {
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            }
            assert!(asked.sent_on(group), "the join's first JOIN");
            group
        };
        let lose = |group| {
            let opens = asked.opens(group_at);
            transport.event(group, ProgramEvent::Closed).unwrap();
            for _ in 0..4 {
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                if asked.opens(group_at) > opens {
                    break;
                }
                sim.advance_ms(1_000);
            }
            assert_eq!(asked.opens(group_at), opens + 1, "joined again");
        };
        assert_eq!(
            engine.batch_all(BatchStep::Start),
            0,
            "no group is seated to open a window on"
        );
        for join in ["the first join", "a join again"] {
            let group = seat();
            let before = asked.sends_on(group);
            put_two();
            assert_eq!(
                asked.sends_on(group),
                before + 2,
                "{join}: each put leaves as it is made"
            );
            assert_eq!(engine.batch_door(BatchStep::Start), Ok(true), "{join}");
            assert_eq!(
                engine.batch_door(BatchStep::Start),
                Err(crate::BatchRefused::AlreadyOpen),
                "{join}: its window stands"
            );
            put_two();
            assert_eq!(
                asked.sends_on(group),
                before + 2,
                "CONTROL: {join}: the window started on it holds both"
            );
            assert_eq!(engine.batch_all(BatchStep::Flush), 1, "{join}");
            assert_eq!(
                asked.sends_on(group),
                before + 3,
                "CONTROL: {join}: one datagram"
            );
            lose(group);
        }
        drop(engine);
        transport.end_drive(word);
    }

    /// A join the program refused after the open leaves the session's counts as they stood while it
    /// was under way. The group's row takes the next join, which is the session's transport once
    /// the program reports it. The CONTROL is that join, whose first JOIN the counts hold. Turned
    /// red by a session opened on a refused join that sends on it, by a refused join retired into
    /// the counts as a link lost, and by a refused join that leaves the row held
    /// (`GroupPump::drop_join` marking no end read).
    #[cfg(all(
        feature = "group",
        feature = "group-join-retry",
        feature = "session-counts"
    ))]
    #[test]
    fn a_join_refused_after_the_open_leaves_the_sessions_counts_as_they_were() {
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let config =
            crate::tests::group_stack::member_config(1, group_at).with(|config| CoopConfig {
                persistence: OpenPersistence {
                    listen: OpenRetry::For { ms: 60_000 },
                    ..OpenPersistence::default()
                },
                ..config
            });
        let engine = match open_with(&sim, &transport, config) {
            Ok(engine) => engine,
            Err(refused) => panic!("a join under way refused the open: {refused:?}"),
        };
        let counts = || {
            wz_capi_port::SessionApi::session_counts(&*engine).expect("an open session's counts")
        };
        let before = counts();

        let refused = asked.port(group_at);
        transport.event(refused, ProgramEvent::Closed).unwrap();
        for _ in 0..2 {
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        }
        assert!(
            !asked.sent_on(refused),
            "no session ran on the refused join"
        );
        assert_eq!(counts(), before, "the refused join counted nothing");
        assert!(!engine.has_transport());

        sim.advance_ms(100);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(group_at), 2, "the row takes the next join");
        let again = asked.port(group_at);
        transport.event(again, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(again) && engine.has_transport());
        assert!(
            counts().tx_bytes > before.tx_bytes,
            "CONTROL: the next join's JOIN is counted"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// A group whose first join the program reports failed after the open returned is joined
    /// again at the pace of the open's persistence (`OpenPersistence::listen`), as a port
    /// refused after the open is listened on again: not before the first wait, again after it,
    /// whatever the session's redial of a lost group, and joined once the program reports the join
    /// again joined. A retry whose bound passes ends the session that required the group. Nothing
    /// is ever sent on a refused join. The CONTROL is the step before the first wait is over,
    /// which asks the program nothing. Turned red by a refused join judged at once whatever the
    /// persistence (`group_link_times` not reading `OpenPersistence::listen`), by one joined
    /// again at the redial (the row's life given `LinkRole::Taken`, or a refusal read as a loss),
    /// by a pace counted anew at each refusal, whose bound would never pass, and by one never
    /// joined again (`join_answered` holding back a refused join as one under way). Where
    /// the session plans no link beside its group, turned red too by a refused join that keeps its
    /// row of the stack's links (`let_go_join` leaving the refused join's link in the row's send place). The
    /// retry is `group-join-retry`'s, beyond zenoh-pico's open of a group.
    #[cfg(all(feature = "group", feature = "group-join-retry"))]
    #[test]
    fn a_group_join_refused_after_the_open_is_joined_again_at_the_opens_pace() {
        let group_at = crate::tests::group_stack::GROUP;
        let retried = |ms| OpenPersistence {
            listen: OpenRetry::For { ms },
            ..OpenPersistence::default()
        };
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let engine = open_joining(&sim, &transport, retried(60_000), Vec::new());
        let refused = asked.port(group_at);
        transport.event(refused, ProgramEvent::Closed).unwrap();
        for _ in 0..2 {
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "the session goes on"
            );
        }
        sim.advance_ms(99);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(group_at),
            1,
            "CONTROL: not before the first wait"
        );
        sim.advance_ms(1);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(group_at),
            2,
            "joined again after the first wait"
        );
        let again = asked.port(group_at);
        transport.event(again, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(again), "the join again's first JOIN");
        assert!(!asked.sent_on(refused), "nothing on the refused join");
        drop(engine);
        transport.end_drive(word);

        // A bound of 150 ms: a wait of 100 ms, then the 50 ms left of it, then none.
        let (transport, asked, word) = bound_transport();
        let engine = open_joining(&sim, &transport, retried(150), Vec::new());
        for (wait_ms, opens) in [(100, 2), (50, 3)] {
            transport
                .event(asked.port(group_at), ProgramEvent::Closed)
                .unwrap();
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            sim.advance_ms(wait_ms);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            assert_eq!(asked.opens(group_at), opens, "after {wait_ms} ms");
        }
        transport
            .event(asked.port(group_at), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "the retry is over and the group was required"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// Without `group-join-retry`, as zenoh-pico's open of a group: a group whose first join the
    /// program reports failed after the open returned is judged at once whatever the open's listen
    /// retry, the step that hears it ending the session that requires the group, which is never
    /// joined again and sent nothing. The CONTROL is the step before the report. Turned red by
    /// the retry read where the switch is off (`end_join_retry` leaving the life its tries).
    #[cfg(all(feature = "group", not(feature = "group-join-retry")))]
    #[test]
    fn a_group_join_refused_after_the_open_under_a_retry_is_judged_at_once_without_the_switch() {
        let group_at = crate::tests::group_stack::GROUP;
        let retried = OpenPersistence {
            listen: OpenRetry::For { ms: 60_000 },
            ..OpenPersistence::default()
        };
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let engine = open_joining(&sim, &transport, retried, Vec::new());
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Ok(()),
            "CONTROL: under way"
        );
        let refused = asked.port(group_at);
        transport.event(refused, ProgramEvent::Closed).unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "judged at once: the group was required"
        );
        assert_eq!(asked.opens(group_at), 1, "never joined again");
        assert!(!asked.sent_on(refused), "nothing on the refused join");
        drop(engine);
        transport.end_drive(word);
    }

    /// A group whose join the program leaves under way past the open's timeout
    /// (`CoopConfig::open_timeout_ms`, the deadline of the dial of the group's row) is given up
    /// and judged as a join the program refused: joined again at the pace of the open's
    /// persistence, the join given up holding nothing of the session's, so a report of it that
    /// comes late builds nothing and is sent nothing. The CONTROL is the step just before the
    /// deadline, which asks the program nothing. Turned red by a join under way waited on with no
    /// deadline (`group_link_times` or the dial's deadline not read for a group), by one given up
    /// and never joined again (`DirectIo::give_up_dial` with no group arm, whose answer the
    /// life keeps waiting on), and by a late report built into a session (`GroupPump::drop_join`
    /// keeping the join). Where the session plans no link beside its group, turned red too by a
    /// join given up whose send half keeps its row of the stack's links (`GroupPump::drop_join`
    /// closing no link). The deadline and the retry are `group-join-retry`'s, beyond zenoh-pico's
    /// open of a group.
    #[cfg(all(feature = "group", feature = "group-join-retry"))]
    #[test]
    fn a_group_join_under_way_past_the_open_timeout_is_joined_again_at_the_opens_pace() {
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let retried = OpenPersistence {
            listen: OpenRetry::For { ms: 60_000 },
            ..OpenPersistence::default()
        };
        let engine = open_joining(&sim, &transport, retried, Vec::new());
        let given_up = asked.port(group_at);
        sim.advance_ms(4_999);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(group_at),
            1,
            "CONTROL: waited on before its deadline"
        );
        sim.advance_ms(1);
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Ok(()),
            "the session goes on"
        );
        assert_eq!(asked.opens(group_at), 1, "given up, the first wait to come");
        sim.advance_ms(100);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(group_at),
            2,
            "joined again after the first wait"
        );
        let again = asked.port(group_at);
        let _ = transport.event(given_up, ProgramEvent::Connected);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(!asked.sent_on(given_up), "nothing on the join given up");
        assert!(!engine.has_transport(), "a late report builds nothing");
        transport.event(again, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(again), "the join again's first JOIN");
        assert!(engine.has_transport(), "the join again is a transport");
        drop(engine);
        transport.end_drive(word);
    }

    /// Without `group-join-retry`, as zenoh-pico's open of a group waits on its socket's join: a
    /// group whose join the program leaves under way past the open's timeout
    /// (`CoopConfig::open_timeout_ms`) is still waited on, neither given up nor joined again,
    /// whatever the open's listen retry, and joined once the program reports it. The CONTROL is
    /// the report, which the next step sends the join's first JOIN on. Turned red by a deadline
    /// read where the switch is off (`group_link_times` giving the dial the open's timeout).
    #[cfg(all(feature = "group", not(feature = "group-join-retry")))]
    #[test]
    fn a_group_join_under_way_past_the_open_timeout_is_waited_on_without_the_switch() {
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let retried = OpenPersistence {
            listen: OpenRetry::For { ms: 60_000 },
            ..OpenPersistence::default()
        };
        let engine = open_joining(&sim, &transport, retried, Vec::new());
        let group = asked.port(group_at);
        for wait_ms in [5_000, 100, 60_000] {
            sim.advance_ms(wait_ms);
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "the session goes on"
            );
        }
        assert_eq!(asked.opens(group_at), 1, "the join is waited on");
        assert!(!engine.has_transport(), "a group under way is no transport");
        transport.event(group, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(group), "CONTROL: the join's first JOIN");
        assert!(engine.has_transport(), "the group joined is a transport");
        drop(engine);
        transport.end_drive(word);
    }

    /// A group whose join the program leaves under way, under an open's timeout without end, is
    /// waited on whatever the time, and joined once the program reports it: a preset that waits
    /// for its stack without end states it in its setting. The CONTROL is the report, which the
    /// next step sends the join's first JOIN on. Turned red by a deadline that overflows the
    /// session's clock (the dial's deadline not saturated), which gives the join up at once, and by
    /// a join bounded by the time of the open's listen retry (`FaceLife::own_dial_time`).
    #[cfg(feature = "group")]
    #[test]
    fn a_group_join_under_way_with_no_open_timeout_is_waited_on() {
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let config =
            crate::tests::group_stack::member_config(1, group_at).with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(1_000),
                open_timeout_ms: u64::MAX,
                persistence: OpenPersistence {
                    listen: OpenRetry::For { ms: 60_000 },
                    ..OpenPersistence::default()
                },
                ..config
            });
        let engine = match open_with(&sim, &transport, config) {
            Ok(engine) => engine,
            Err(refused) => panic!("a join under way refused the open: {refused:?}"),
        };
        let group = asked.port(group_at);
        for _ in 0..3 {
            sim.advance_ms(600_000);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        }
        assert_eq!(asked.opens(group_at), 1, "the join is waited on");
        assert!(!engine.has_transport(), "a group under way is no transport");
        transport.event(group, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(group), "CONTROL: the join's first JOIN");
        assert!(engine.has_transport(), "the group joined is a transport");
        drop(engine);
        transport.end_drive(word);
    }

    /// A group lost once joined is joined again at once, and then at its own wait while the stack
    /// refuses it, whatever the session's links are dialled again by: a session that redials no
    /// link joins the group again, and holds the transport of it meanwhile, as one that redials
    /// does. The CONTROL is the moment before the wait has passed, when nothing more is joined.
    /// Turned red by a join again paced by the reconnect policy (`CoopConfig::redial_ms`, read for
    /// `group_link_times`), under which the group is never joined again.
    #[cfg(feature = "group")]
    #[test]
    fn a_group_lost_where_the_session_redials_no_link_is_joined_again() {
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Up, Join::Refused, Join::Up]);
        let config = crate::tests::group_stack::member_config(1, group_at)
            .with(|config| CoopConfig {
                redial_ms: None,
                ..config
            })
            .under(crate::tests::rejoined_after(1_000));
        let engine = match open_with(&sim, &transport, config) {
            Ok(engine) => engine,
            Err(refused) => panic!("the group's join refused the open: {refused:?}"),
        };
        assert!(engine.has_transport(), "the group joined is a transport");
        transport
            .event(asked.port(group_at), ProgramEvent::Closed)
            .unwrap();
        for _ in 0..2 {
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        }
        assert!(engine.has_transport(), "a group to be joined again is held");
        assert_eq!(asked.opens(group_at), 2, "joined again at once, refused");
        sim.advance_ms(999);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(group_at), 2, "CONTROL: not before its wait");
        sim.advance_ms(1);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(group_at), 3, "joined again after it");
        assert!(
            asked.sent_on(asked.port(group_at)),
            "the join again's first JOIN"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// A group the stack joins whose link goes before the session's first step on it, none of its
    /// joins joined yet, is judged as a join the stack refused, the open's join and each join of
    /// it again alike: joined again at the pace of the open's persistence, counted from its first
    /// refusal, until the bound passes, which ends the session that required it; never read as a
    /// group lost once joined, which is joined again at the redial for good. Nothing is a
    /// transport meanwhile. The link goes at the seam where the session read the stack's answer that it joined
    /// (`seams::group_join_answered`), once for each join and for nothing else. The CONTROL is a
    /// join whose link stays, which the session holds as a transport from the open. Turned red by
    /// a join again whose link did not open read as a lost group (`GroupPump::told` answering
    /// `Came::Up` before its first JOIN left), which never ends the session, and by a join counted as
    /// a transport before its first step (`Groups::groups_up`). The retry is `group-join-retry`'s,
    /// beyond zenoh-pico's open of a group.
    #[cfg(all(feature = "group", feature = "group-join-retry"))]
    #[test]
    fn a_group_whose_link_goes_before_its_first_step_is_joined_again_at_the_opens_pace() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let group_at = crate::tests::group_stack::GROUP;
        let retried = OpenPersistence {
            listen: OpenRetry::For { ms: 150 },
            ..OpenPersistence::default()
        };
        let sim = Sim::new(SEED);

        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Up]);
        let engine = open_joining(&sim, &transport, retried, Vec::new());
        assert!(engine.has_transport(), "CONTROL: the join's link stays");
        drop(engine);
        transport.end_drive(word);

        // A bound of 150 ms: a wait of 100 ms, then the 50 ms left of it, then none.
        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Up, Join::Up, Join::Up]);
        let closed = Rc::new(RefCell::new(Vec::new()));
        let _unhook = crate::engine::seams::on_group_join_answered({
            let (asked, closed) = (Arc::clone(&asked), Rc::clone(&closed));
            let transport = TransportHold::loose(&transport);
            move |row| {
                assert_eq!(row, 0, "the config's one group");
                let link = asked.port(group_at);
                // SAFETY: the test's transport stands while it calls.
                let transport = unsafe { transport.hold() }.expect("the transport asks");
                transport.event(link, ProgramEvent::Closed).unwrap();
                closed.borrow_mut().push(link);
            }
        });
        let config = crate::tests::group_stack::member_config(1, group_at)
            .with(|config| CoopConfig {
                persistence: retried,
                ..config
            })
            .under(crate::tests::rejoined_after(1_000));
        let engine = open_begun(&sim, &transport, config).expect("the open begins the join");
        assert!(!engine.has_transport(), "a join whose link did not open");
        sim.advance_ms(100);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(group_at),
            2,
            "joined again after the first wait"
        );
        sim.advance_ms(50);
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "joined again after the 50 ms left; the bound passed and the group was required"
        );
        assert_eq!(
            *closed.borrow(),
            asked.handles(group_at),
            "the seam ran once for each join, and its link went there"
        );
        assert_eq!(closed.borrow().len(), 3, "asked at each wait of the bound");
        drop(engine);
        transport.end_drive(word);
    }

    /// Without `group-join-retry`, as zenoh-pico's open fails with its transport: the open's join
    /// of a group whose link goes before the session's first step on it, none joined yet, fails
    /// the open by the group's row (`Refusal::GroupLinkDidNotOpen`) whatever the open's listen
    /// retry, joined once and never again. The CONTROL is a join whose link stays, which the
    /// session holds as a transport from the open. Turned red by the retry read where the switch
    /// is off, which opens the session with the group to be joined again.
    #[cfg(all(feature = "group", not(feature = "group-join-retry")))]
    #[test]
    fn a_group_whose_link_goes_before_its_first_step_fails_the_open_without_the_switch() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let group_at = crate::tests::group_stack::GROUP;
        let retried = OpenPersistence {
            listen: OpenRetry::For { ms: 150 },
            ..OpenPersistence::default()
        };
        let sim = Sim::new(SEED);

        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Up]);
        let engine = open_joining(&sim, &transport, retried, Vec::new());
        assert!(engine.has_transport(), "CONTROL: the join's link stays");
        drop(engine);
        transport.end_drive(word);

        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Up]);
        let closed = Rc::new(RefCell::new(Vec::new()));
        let _unhook = crate::engine::seams::on_group_join_answered({
            let (asked, closed) = (Arc::clone(&asked), Rc::clone(&closed));
            let transport = TransportHold::loose(&transport);
            move |row| {
                assert_eq!(row, 0, "the config's one group");
                let link = asked.port(group_at);
                // SAFETY: the test's transport stands while it calls.
                let transport = unsafe { transport.hold() }.expect("the transport asks");
                transport.event(link, ProgramEvent::Closed).unwrap();
                closed.borrow_mut().push(link);
            }
        });
        let config = crate::tests::group_stack::member_config(1, group_at)
            .with(|config| CoopConfig {
                persistence: retried,
                ..config
            })
            .under(crate::tests::rejoined_after(1_000));
        match open_with(&sim, &transport, config) {
            Err(OpenError::Group(why)) => {
                assert_eq!(why.endpoint, crate::EndpointAt::Group(0), "{why}");
                assert_eq!(why.why, crate::Refusal::GroupLinkDidNotOpen, "{why}");
            }
            Err(other) => panic!("refused as {other:?}"),
            Ok(_) => panic!("opened"),
        }
        sim.advance_ms(150);
        assert_eq!(asked.opens(group_at), 1, "never joined again");
        assert_eq!(
            *closed.borrow(),
            asked.handles(group_at),
            "the seam ran for the one join, and its link went there"
        );
        assert_eq!(closed.borrow().len(), 1);
        transport.end_drive(word);
    }

    /// A group the program refuses at once when the open asks to join it is judged as one it
    /// reports failed after the open returned: one the open requires
    /// (`OpenPersistence::listen_required`, the default) fails the open by its row, and so does
    /// one not required that leaves the session nothing else; one not required beside a port is
    /// passed over, never joined again, and the open goes on listening; under a retry the session
    /// joins it again at the pace of its persistence until the program joins it or the bound
    /// passes. The CONTROL is the join under way, which opens. Turned red by a refusal at the
    /// open that fails it whatever the persistence (`LinkPlan::rest_unreached` not asked for a
    /// group), by one passed over while nothing else stands, and by an open that tries the group
    /// once whatever its retry (`group_link_times` not reading `OpenPersistence::listen`).
    #[cfg(feature = "group")]
    #[test]
    fn a_group_refused_at_the_open_is_judged_as_one_refused_after_it() {
        let group_at = crate::tests::group_stack::GROUP;
        let config = |persistence, listen: Vec<String>| {
            crate::tests::group_stack::member_config(1, group_at)
                .with(|config| CoopConfig {
                    redial_ms: core::num::NonZeroU64::new(1_000),
                    persistence,
                    ..config
                })
                .listen(listen)
        };
        let not_required = OpenPersistence {
            listen_required: false,
            ..OpenPersistence::default()
        };
        let retried = |ms| OpenPersistence {
            listen: OpenRetry::For { ms },
            ..OpenPersistence::default()
        };
        let refused_by_link = |opened: Result<Held, OpenError>| match opened {
            Err(OpenError::Group(why)) => {
                assert_eq!(why.endpoint, crate::EndpointAt::Group(0), "{why}");
                assert!(matches!(why.why, crate::Refusal::Link(_)), "{why}");
            }
            Err(other) => panic!("refused as {other:?}"),
            Ok(_) => panic!("opened"),
        };
        let sim = Sim::new(SEED);

        let (transport, _, word) = bound_transport();
        let engine = open_joining(&sim, &transport, OpenPersistence::default(), Vec::new());
        drop(engine);
        transport.end_drive(word);

        for persistence in [OpenPersistence::default(), not_required] {
            let (transport, asked, word) = bound_transport();
            asked.answer_joins([Join::Refused]);
            refused_by_link(open_with(&sim, &transport, config(persistence, Vec::new())));
            assert_eq!(asked.opens(group_at), 1, "{persistence:?}: asked once");
            transport.end_drive(word);
        }

        // A group beside a port is a build's that holds both (`multicast-beside-unicast`).
        #[cfg(feature = "multicast-beside-unicast")]
        {
            let (transport, asked, word) = bound_transport();
            asked.answer_joins([Join::Refused]);
            let port = "tcp/127.0.0.1:7448".to_owned();
            let engine = open_with(&sim, &transport, config(not_required, vec![port.clone()]))
                .expect("passed over beside the port");
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            sim.advance_ms(1_000);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            assert_eq!(
                asked.opens(group_at),
                1,
                "a group passed over is not joined again"
            );
            assert_eq!(
                crate::tests::listened(&engine),
                core::slice::from_ref(&port)
            );
            drop(engine);
            transport.end_drive(word);
        }

        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Refused]);
        let engine = open_begun(&sim, &transport, config(retried(1_000), Vec::new()))
            .expect("the open begins the join");
        assert_eq!(asked.opens(group_at), 1, "asked by the open");
        sim.advance_ms(100);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(group_at),
            2,
            "joined again after the first wait"
        );
        let again = asked.port(group_at);
        transport.event(again, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(asked.sent_on(again), "the join again's first JOIN");
        drop(engine);
        transport.end_drive(word);

        // A bound of 150 ms: a wait of 100 ms, then the 50 ms left of it, then none.
        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Refused, Join::Refused, Join::Refused]);
        let engine = open_begun(&sim, &transport, config(retried(150), Vec::new()))
            .expect("the open begins the join");
        sim.advance_ms(100);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        sim.advance_ms(50);
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "the bound passed and the group was required"
        );
        assert_eq!(asked.opens(group_at), 3, "asked at each wait of the bound");
        drop(engine);
        transport.end_drive(word);
    }

    /// A group whose join the program reports failed from another thread while the open is under
    /// way, before the open's first turn of the group, fails the open by its row as a group whose
    /// link did not open, where the open requires it; where it does not, and another group stands,
    /// the open goes on without it and joins the other. The CONTROL is the other group, joined
    /// once the program reports it. Turned red by an open that names no group for it
    /// (`Session::settle_groups` answering the session's end as `OpenError::NoEndpoint`),
    /// and by a report the open does not judge before it returns.
    #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
    #[test]
    fn a_group_reported_failed_while_the_open_is_under_way_fails_it_as_one_that_did_not_open() {
        let first = crate::tests::group_stack::GROUP;
        let second = "udp/239.7.7.8:7448#iface=lan7";
        let config = |persistence| {
            let mut config =
                crate::tests::group_stack::member_config(1, first).with(|config| CoopConfig {
                    redial_ms: core::num::NonZeroU64::new(1_000),
                    persistence,
                    ..config
                });
            let mut other = config.groups[0].clone();
            other.endpoint = second.to_owned();
            config.groups.push(other);
            config
        };
        let sim = Sim::new(SEED);

        let (transport, asked, word) = bound_transport();
        asked.answer_joins([
            Join::UnderWay,
            Join::ClosesFrom(TransportHold::loose(&transport), first),
        ]);
        match open_with(&sim, &transport, config(OpenPersistence::default())) {
            Err(OpenError::Group(why)) => {
                assert_eq!(why.endpoint, crate::EndpointAt::Group(0), "{why}");
                assert_eq!(why.why, crate::Refusal::GroupLinkDidNotOpen, "{why}");
            }
            Err(other) => panic!("refused as {other:?}"),
            Ok(_) => panic!("opened"),
        }
        transport.end_drive(word);

        let (transport, asked, word) = bound_transport();
        asked.answer_joins([
            Join::UnderWay,
            Join::ClosesFrom(TransportHold::loose(&transport), first),
        ]);
        let not_required = OpenPersistence {
            listen_required: false,
            ..OpenPersistence::default()
        };
        let engine =
            open_with(&sim, &transport, config(not_required)).expect("the other group stands");
        let other = asked.port(second);
        transport.event(other, ProgramEvent::Connected).unwrap();
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert!(
            asked.sent_on(other),
            "CONTROL: the other group's first JOIN"
        );
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(first), 1, "the failed group is passed over");
        drop(engine);
        transport.end_drive(word);
    }

    /// A group whose first join the program reports failed after the open returned, where the
    /// open's persistence tries nothing again (zenoh-pico's default), is judged at once, as the
    /// open judges a group it could not join: one the open requires
    /// (`OpenPersistence::listen_required`, the default) ends the session at the step that heard
    /// it, and so does one not required that leaves the session nothing else; one not required
    /// beside a port that listens is passed over, never joined again, while the session goes on
    /// listening. The CONTROL is the step before the report. Turned red by a refused join read
    /// as a lost group whatever the persistence (`LinkPlan::rest_unreached` not asked for a group), by a
    /// requirement read without what else the session holds (`LinkPlan::holds_else`), and by a
    /// group passed over that is joined again at the redial (`FaceLife` not settled by it).
    #[cfg(feature = "group")]
    #[test]
    fn a_group_join_refused_after_the_open_with_nothing_to_retry_is_judged_at_once() {
        let group_at = crate::tests::group_stack::GROUP;
        let not_required = OpenPersistence {
            listen_required: false,
            ..OpenPersistence::default()
        };
        let sim = Sim::new(SEED);
        for persistence in [OpenPersistence::default(), not_required] {
            let (transport, asked, word) = bound_transport();
            let engine = open_joining(&sim, &transport, persistence, Vec::new());
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "CONTROL: {persistence:?}: under way"
            );
            transport
                .event(asked.port(group_at), ProgramEvent::Closed)
                .unwrap();
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Err(StepRefused::Closed),
                "{persistence:?}: required, or nothing else is left"
            );
            drop(engine);
            transport.end_drive(word);
        }

        // A group beside a port is a build's that holds both (`multicast-beside-unicast`).
        #[cfg(feature = "multicast-beside-unicast")]
        {
            let (transport, asked, word) = bound_transport();
            let port = "tcp/127.0.0.1:7448".to_owned();
            let engine = open_joining(&sim, &transport, not_required, vec![port.clone()]);
            transport
                .event(asked.port(group_at), ProgramEvent::Closed)
                .unwrap();
            for _ in 0..2 {
                assert_eq!(
                    SessionDrive::step_once(&*engine, 0),
                    Ok(()),
                    "passed over beside the port"
                );
            }
            sim.advance_ms(1_000);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            assert_eq!(
                asked.opens(group_at),
                1,
                "a group passed over is not joined again"
            );
            assert_eq!(
                crate::tests::listened(&engine),
                core::slice::from_ref(&port)
            );
            drop(engine);
            transport.end_drive(word);
        }
    }
    /// A session opened with `config` driven over such a transport as the application's open opens it:
    /// its first dial begun and nothing waited for (`OpenUntil::DialBegun`).
    fn open_begun(
        sim: &Sim,
        transport: &TransportHold,
        config: crate::tests::Stated,
    ) -> Result<Held, OpenError> {
        let links = app_links(
            SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
        );
        begun_over(sim, links, config)
    }

    /// A session opened with `config` over `links`, as [`open_begun`] opens one.
    fn begun_over(
        sim: &Sim,
        links: HeldLinks,
        config: crate::tests::Stated,
    ) -> Result<Held, OpenError> {
        use crate::open_source::OpenSource;
        let policy = crate::engine::resolve_policy(&config);
        let storage = crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        };
        config
            .open_with(|input| {
                Session::assemble(
                    links,
                    sim.clock(),
                    sim.entropy(),
                    input,
                    policy,
                    crate::OpenKeyIds::none(),
                    storage,
                )
            })
            .and_then(|engine| Session::open_assembled_until(engine, crate::OpenUntil::DialBegun))
    }

    /// The program reports the last dial of [`DIALLED_LATE`] it was asked for refused.
    fn refuse_dial(transport: &AppTransport, asked: &Asked) {
        transport
            .event(asked.port(DIALLED_LATE), ProgramEvent::Closed)
            .unwrap();
    }

    /// A dial that never came up, which the program reports refused after the open returned, is
    /// judged by the open's connect persistence, as a listen locator is by its listen one: under
    /// a retry it is dialled again at the retry's pace until the bound passes, a wait of 100 ms
    /// and then the 50 ms left of a bound of 150; once the retry is over, and at once where it
    /// tries nothing again, the step that hears it ends the session where the open requires its
    /// endpoints to dial (`OpenPersistence::connect_required`) or nothing else is left, and
    /// otherwise passes the dial over, never dialled again, while the session goes on listening.
    /// The CONTROL is the step before the report. Turned red by a refusal read as a lost link
    /// whatever the persistence, by a dial passed over beside nothing (`LinkPlan::holds_else`
    /// counting the dial itself), and by a retry that dials again at once or past its bound.
    #[test]
    fn a_dial_refused_after_the_open_is_judged_by_the_connect_persistence() {
        let sim = Sim::new(SEED);
        let port = "tcp/127.0.0.1:7448".to_owned();
        let config = |persistence, listen| {
            client_config()
                .with(|config| CoopConfig {
                    persistence,
                    redial_ms: core::num::NonZeroU64::new(1_000),
                    ..config
                })
                .dial(vec![DIALLED_LATE.to_owned()])
                .listen(listen)
        };
        let not_required = OpenPersistence {
            listen_required: false,
            ..OpenPersistence::default()
        };
        let required = OpenPersistence {
            connect_required: true,
            ..not_required
        };
        for (persistence, listen) in [(not_required, Vec::new()), (required, vec![port.clone()])] {
            let (transport, asked, word) = bound_transport();
            let engine = open_begun(&sim, &transport, config(persistence, listen.clone()))
                .expect("the open begins the dial");
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Ok(()),
                "CONTROL: {listen:?}: under way"
            );
            refuse_dial(&transport, &asked);
            assert_eq!(
                SessionDrive::step_once(&*engine, 0),
                Err(StepRefused::Closed),
                "{listen:?}: required, or nothing else is left"
            );
            drop(engine);
            transport.end_drive(word);
        }

        let (transport, asked, word) = bound_transport();
        let engine = open_begun(&sim, &transport, config(not_required, vec![port.clone()]))
            .expect("the open begins the dial");
        refuse_dial(&transport, &asked);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()), "passed over");
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(DIALLED_LATE),
            1,
            "a dial passed over is not dialled again"
        );
        assert_eq!(
            crate::tests::listened(&engine),
            core::slice::from_ref(&port)
        );
        drop(engine);
        transport.end_drive(word);

        let retried = OpenPersistence {
            connect: OpenRetry::For { ms: 150 },
            ..not_required
        };
        let (transport, asked, word) = bound_transport();
        let engine = open_begun(&sim, &transport, config(retried, Vec::new()))
            .expect("the open begins the dial");
        refuse_dial(&transport, &asked);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()), "waits");
        sim.advance_ms(99);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(DIALLED_LATE), 1, "not before the wait is over");
        sim.advance_ms(1);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(DIALLED_LATE), 2, "dialled again after 100 ms");
        refuse_dial(&transport, &asked);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        sim.advance_ms(50);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            asked.opens(DIALLED_LATE),
            3,
            "dialled again with what the bound left"
        );
        refuse_dial(&transport, &asked);
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::Closed),
            "the bound is over and nothing else is left"
        );
        drop(engine);
        transport.end_drive(word);
    }

    /// A session that joins a group, dials an endpoint and may listen on `listen`, every one of
    /// them not required, opened with its dial begun.
    #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
    fn open_dialling_beside_a_group(
        sim: &Sim,
        transport: &TransportHold,
        listen: Vec<String>,
        connect_required: bool,
    ) -> Held {
        let config = crate::tests::group_stack::member_config(1, crate::tests::group_stack::GROUP)
            .with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(1_000),
                persistence: OpenPersistence {
                    listen_required: false,
                    connect_required,
                    ..OpenPersistence::default()
                },
                ..config
            })
            .dial(vec![DIALLED_LATE.to_owned()])
            .listen(listen);
        open_begun(sim, transport, config).expect("the open begins the dial")
    }

    /// A dial refused after the open, beside a group the session joined, is judged by the same
    /// rule as one beside a port: where the open does not require its endpoints to dial, the
    /// group is something left to go on with, so the dial is passed over and the session goes on
    /// in the group; where it requires them, the session ends. The CONTROL is the group's first
    /// JOIN, sent while the dial is under way. Turned red by a dial that rests only on a port
    /// (`LinkPlan::rest_or_require` reading `links.listens` alone).
    #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
    #[test]
    fn a_dial_refused_after_the_open_is_passed_over_beside_a_group_that_stands() {
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        for connect_required in [false, true] {
            let (transport, asked, word) = bound_transport();
            asked.answer_joins([Join::Up]);
            let engine =
                open_dialling_beside_a_group(&sim, &transport, Vec::new(), connect_required);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            assert!(
                asked.sent_on(asked.port(group_at)),
                "CONTROL: {connect_required}: the group's first JOIN"
            );
            refuse_dial(&transport, &asked);
            if connect_required {
                assert_eq!(
                    SessionDrive::step_once(&*engine, 0),
                    Err(StepRefused::Closed),
                    "the open requires its endpoints to dial"
                );
            } else {
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()), "passed over");
                sim.advance_ms(1_000);
                assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
                assert_eq!(asked.opens(DIALLED_LATE), 1, "not dialled again");
                assert!(engine.has_transport(), "the group carries the session");
            }
            drop(engine);
            transport.end_drive(word);
        }
    }

    /// A port let go of after the open leaves the dial resting on what is still held: with a
    /// group beside it, a dial refused after the port is gone is passed over, not taken for the
    /// session's last locator; once the group is gone too, nothing is left. The CONTROL is the
    /// step after the port's refusal, which the group carries. Turned red by a judgment of the
    /// port that turns the dial to end the session whatever else stands (`LinkPlan::holds_else`
    /// asking `end_when_unreached` of the dial role's face).
    #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
    #[test]
    fn a_dial_rests_on_a_group_once_a_port_beside_it_is_let_go() {
        let sim = Sim::new(SEED);
        let late = format!("tcp/{LATE}");
        let (transport, asked, word) = bound_transport();
        asked.answer_joins([Join::Up]);
        let engine = open_dialling_beside_a_group(&sim, &transport, vec![late.clone()], false);
        transport
            .event(asked.port(&late), ProgramEvent::Closed)
            .unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Ok(()),
            "CONTROL: the port is let go of and the group carries the session"
        );
        refuse_dial(&transport, &asked);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()), "passed over");
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(asked.opens(DIALLED_LATE), 1, "not dialled again");
        drop(engine);
        transport.end_drive(word);
    }
    /// A session driven by the application that only joins a group: a write made while the join
    /// is under way is refused and counted, as the session holds no transport yet; once the
    /// program reports the join up and a step sends its first JOIN, the group is the session's
    /// transport, so a write is taken and its put is sent on the group, and the step's report
    /// counts the group among the links up. The CONTROL is the write before the join. Turned red
    /// by a write judged by the unicast faces alone (`Session::write_unlinked` reading
    /// `faces_up`), and by a report that counts no group (`Session::links_up`).
    #[cfg(all(feature = "push", feature = "group"))]
    #[test]
    fn a_session_that_only_joins_a_group_takes_a_write_once_the_group_is_joined() {
        use wz_capi_port::WireKey;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        let group_at = crate::tests::group_stack::GROUP;
        let sim = Sim::new(SEED);
        let (transport, asked, word) = bound_transport();
        let config =
            crate::tests::group_stack::member_config(1, group_at).with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(1_000),
                ..config
            });
        let engine = open_begun(&sim, &transport, config).expect("the open begins the join");
        assert!(
            engine.write_unlinked(),
            "CONTROL: a write while the join is under way"
        );
        let group = asked.port(group_at);
        transport.event(group, ProgramEvent::Connected).unwrap();
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Ok(()),
            "the step sends the join's first JOIN"
        );
        assert!(
            !engine.write_unlinked(),
            "a write with the group joined is taken"
        );
        let before = asked.sends_on(group);
        engine
            .publish_on_wire_all(
                "demo/group/put",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the group carries");
        let report = engine.step_reported(0).expect("steps");
        assert!(
            asked.sends_on(group) > before,
            "the put is sent on the group"
        );
        assert_eq!(
            report.writes_not_sent, 1,
            "the write before the join is counted, once"
        );
        assert_eq!(report.faces_up, 1, "the group joined is a link up");
        assert_eq!(engine.take_writes_not_sent(), 0);
        drop(engine);
        transport.end_drive(word);
    }

    /// Two sessions over one program, each on its own transport and driven on the test's thread, as
    /// an application drives its sessions: the program's port is up at once, a dial is
    /// that port's accept, and what one side sends is handed in on the other's link before the
    /// send returns.
    #[cfg(feature = "push")]
    mod at_rest {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::PoisonError;

        use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
        use wz_session_core::locality::Locality;
        use wz_session_core::program_storage::Loose;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;
        use wz_session_core::WhatAmI;

        use super::*;
        use crate::tests::config_zid;

        /// The locator the listener listens on and the dialler dials: the program's.
        const AT: &str = "tcp/192.0.2.9:7447";

        /// The key the listener puts on and the dialler subscribes to.
        const KEY: &str = "demo/app/at-rest";

        /// A second port of the listener's, whose open the program keeps under way each time it is
        /// asked.
        #[cfg(feature = "listen-in-background")]
        const BESIDE: &str = "tcp/192.0.2.9:7448";

        /// The key the dialler puts on where a test hears both ways.
        #[cfg(feature = "listen-in-background")]
        const BACK: &str = "demo/app/back";

        /// The rounds of steps the two sessions take at most to bring the dial up and the first
        /// put heard: a guard against a run that never gets there, never a verdict.
        const ROUNDS: usize = 64;

        /// The program between the two sessions: each side's transport, the listener's port, and
        /// the link on the other side each stream link carries its bytes to.
        #[derive(Default)]
        struct Carry {
            listener: Mutex<Option<Loose<AppTransport>>>,
            dialler: Mutex<Option<Loose<AppTransport>>>,
            port: Mutex<Option<LinkHandle>>,
            /// Each link the program was asked to open for [`BESIDE`], in the order it was asked.
            #[cfg(feature = "listen-in-background")]
            beside: Mutex<Vec<LinkHandle>>,
            /// Each stream link by its side (`true` for the listener's) and the link it carries
            /// to.
            peers: Mutex<Vec<((bool, LinkHandle), LinkHandle)>>,
        }

        impl Carry {
            /// The transport of the listener's side or the dialler's, while it lasts.
            fn transport(&self, listener: bool) -> Option<TransportHold> {
                let held = self.slot(listener).lock().unwrap();
                // SAFETY: a side's slot names its transport while its storage stands (`End`'s
                // drop empties it), and the slot's lock is held until the hold is made.
                (*held).and_then(|loose| unsafe { loose.hold() })
            }

            /// Where the transport of the listener's side or the dialler's is named.
            fn slot(&self, listener: bool) -> &Mutex<Option<Loose<AppTransport>>> {
                if listener {
                    &self.listener
                } else {
                    &self.dialler
                }
            }

            /// The link on the other side that `link` of a side carries its bytes to.
            fn peer(&self, listener: bool, link: LinkHandle) -> Option<LinkHandle> {
                self.peers
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|(end, _)| *end == (listener, link))
                    .map(|(_, peer)| *peer)
            }
        }

        /// The program as one side's transport sees it: the listener's when `.1`.
        struct End(Arc<Carry>, bool);

        impl Drop for End {
            fn drop(&mut self) {
                // The transport is going: its side names none after this, though a test failed
                // under a lock.
                *self
                    .0
                    .slot(self.1)
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = None;
            }
        }

        impl AppPort for End {
            fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
                let Self(carry, listener) = self;
                match (*listener, kind) {
                    #[cfg(feature = "listen-in-background")]
                    (true, AppLinkKind::StreamListen) if _locator == BESIDE => {
                        carry.beside.lock().unwrap().push(link);
                        ProgramOpen::Pending
                    }
                    (true, AppLinkKind::StreamListen) => {
                        *carry.port.lock().unwrap() = Some(link);
                        ProgramOpen::Up
                    }
                    (false, AppLinkKind::StreamDial) => {
                        let port = *carry.port.lock().unwrap();
                        let (Some(port), Some(other)) = (port, carry.transport(true)) else {
                            return ProgramOpen::Refused;
                        };
                        let Ok(accepted) = other.accepted(port, "tcp/198.51.100.3:50000") else {
                            return ProgramOpen::Refused;
                        };
                        let mut peers = carry.peers.lock().unwrap();
                        peers.push(((false, link), accepted));
                        peers.push(((true, accepted), link));
                        ProgramOpen::Up
                    }
                    _ => ProgramOpen::Refused,
                }
            }

            fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
                let Self(carry, listener) = self;
                let (Some(peer), Some(other)) =
                    (carry.peer(*listener, link), carry.transport(!*listener))
                else {
                    return ProgramSend::Closed;
                };
                match other.received(peer, bytes, None) {
                    Ok(()) => ProgramSend::Wrote(bytes.len()),
                    Err(_) => ProgramSend::Failed,
                }
            }

            fn close(&self, link: LinkHandle) {
                let Self(carry, listener) = self;
                let peer = {
                    let mut peers = carry.peers.lock().unwrap();
                    let at = peers.iter().position(|(end, _)| *end == (*listener, link));
                    at.map(|at| peers.remove(at).1)
                };
                if let (Some(peer), Some(other)) = (peer, carry.transport(!*listener)) {
                    let _ = other.event(peer, ProgramEvent::Closed);
                }
            }
        }

        /// The transport of a side of `carry` (the listener's when `listener`), and the word of the
        /// test's thread, on which the side's session is driven.
        fn bound_to(carry: &Arc<Carry>, listener: bool) -> (TransportHold, usize) {
            let transport = AppTransport::over_port(
                AppLinkTable::new(),
                End(Arc::clone(carry), listener),
                Some(this_thread),
            );
            let held = carry
                .slot(listener)
                .lock()
                .unwrap()
                .replace(TransportHold::loose(&transport));
            assert!(held.is_none(), "one session a side");
            let word = this_thread();
            (transport, word)
        }

        /// The listener's own turns at its steps (`Session::session_turn`), the one body that asks
        /// its ports for a connection (`Session::accept_links`).
        fn turns(engine: &Held) -> usize {
            engine.takes.session_turns.load(Ordering::SeqCst)
        }

        /// The links over `transport` as every product opens a program's: waited on by their
        /// owner, the session's step (`AppLinks::waited_by_owner`).
        fn owned(transport: &TransportHold, config: &crate::tests::Stated) -> HeldLinks {
            app_links(
                SessionTransport::new(transport.clone(), &config.limits).driven_on(this_thread()),
            )
            .waited_by_owner()
        }

        /// The two sides of a `carry`, each driven on the test's thread over its own transport: the
        /// listener, and the dialler subscribed to [`KEY`], with the count of the puts it heard.
        struct Sides {
            listener: Held,
            dialler: Held,
            heard: Arc<AtomicUsize>,
            listening: (TransportHold, usize),
            dialling: (TransportHold, usize),
        }

        impl Sides {
            /// Both sides opened, the dial brought up and a first put heard.
            fn up(sim: &Sim, carry: &Arc<Carry>) -> Self {
                Self::up_on(sim, carry, vec![AT.to_owned()], |links, config| {
                    open_over(sim, links, config).expect("the listener opens")
                })
            }

            /// [`Self::up`] with the listener listening on `listen`, [`AT`] among them, as `open` opens
            /// it.
            fn up_on(
                sim: &Sim,
                carry: &Arc<Carry>,
                listen: Vec<String>,
                open: impl FnOnce(HeldLinks, crate::tests::Stated) -> Held,
            ) -> Self {
                let listening = bound_to(carry, true);
                let config = client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa1),
                        ..asks
                    })
                    .listen(listen);
                let links = owned(&listening.0, &config);
                let listener = open(links, config);
                let dialling = bound_to(carry, false);
                let config = client_config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc1),
                        ..asks
                    })
                    .dial(vec![AT.to_owned()]);
                let links = owned(&dialling.0, &config);
                let dialler = begun_over(sim, links, config).expect("the open begins the dial");
                let heard = Arc::new(AtomicUsize::new(0));
                let count = Arc::clone(&heard);
                dialler
                    .declare_entity_on_wire(
                        KEY,
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                                count.fetch_add(1, Ordering::SeqCst);
                            }),
                        ),
                    )
                    .expect("the dialler declares the subscriber");
                let sides = Self {
                    listener,
                    dialler,
                    heard,
                    listening,
                    dialling,
                };
                let mut rounds = 0;
                while sides.heard() == 0 {
                    assert!(rounds < ROUNDS, "the dial came up and a put was heard");
                    // Refused until the dial is up and the subscriber declared.
                    let _ = sides.put(b"first");
                    sides.round();
                    rounds += 1;
                }
                assert_eq!(
                    sides.listener.faces_up(),
                    1,
                    "CONTROL: the listener took the dial's connection"
                );
                sides
            }

            /// A step of each side, the listener's first, as a program steps its sessions.
            fn round(&self) {
                assert_eq!(SessionDrive::step_once(&*self.listener, 0), Ok(()));
                assert_eq!(SessionDrive::step_once(&*self.dialler, 0), Ok(()));
            }

            /// The listener's put of `bytes` on [`KEY`] to the remote side.
            fn put(&self, bytes: &[u8]) -> Result<usize, wz_capi_port::FanoutError> {
                let remote = PublishOptions::put().with_locality(Locality::Remote);
                self.listener
                    .publish_on_wire_all(KEY, &WireKey::literal(), bytes, &remote)
            }

            /// The puts the dialler heard.
            fn heard(&self) -> usize {
                self.heard.load(Ordering::SeqCst)
            }

            /// Let both sides go, then their drives.
            fn end(self) {
                let Self {
                    listener,
                    dialler,
                    listening: (listening, listen_word),
                    dialling: (dialling, dial_word),
                    ..
                } = self;
                drop(dialler);
                drop(listener);
                dialling.end_drive(dial_word);
                listening.end_drive(listen_word);
            }
        }

        /// A face a listener took stands, and a put each way over it is heard, all the while a port
        /// beside its own is refused after the open, waits, is listened on again and listens, which then
        /// takes a connection of its own. The face's own port is ended last: it is listened on again after
        /// the first wait too, and the face stands. The new connection is ended before it, as whether one
        /// handshake holds the ports is the limit `MAX_ACCEPT_PENDING`'s to say
        /// (`AddedFaces::hold_ports_while_handshaking`), which this scene does not. What the program does
        /// is followed by steps until the session is seen to have taken it, the clock standing, so no
        /// verdict counts steps. CONTROL: not listened on again before the first wait. Turned red by a
        /// refused port that ends the session it is to be listened on again for (`LinkPlan::port_refused`),
        /// or by a listen again that lets the session's faces go.
        #[cfg(feature = "listen-in-background")]
        #[test]
        fn an_accepted_face_stands_while_a_port_beside_its_own_is_listened_on_again() {
            let sim = Sim::new(SEED);
            let carry = Arc::new(Carry::default());
            let sides = Sides::up_on(
                &sim,
                &carry,
                vec![AT.to_owned(), BESIDE.to_owned()],
                |links, config| {
                    let config = config.with(|config| CoopConfig {
                        persistence: OpenPersistence {
                            listen: OpenRetry::For { ms: 1_000 },
                            ..OpenPersistence::default()
                        },
                        ..config
                    });
                    Session::open_stated_under(
                        links,
                        sim.clock(),
                        sim.entropy(),
                        config,
                        background_on(),
                    )
                    .expect("the listener opens, a port under way")
                },
            );
            let back = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&back);
            sides
                .listener
                .declare_entity_on_wire(
                    BACK,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                            count.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the listener declares the subscriber");
            let heard = || (sides.heard(), back.load(Ordering::SeqCst));
            let both_ways = |when: &str| {
                let (down, up) = heard();
                sides
                    .put(b"down")
                    .unwrap_or_else(|refused| panic!("{when}: {refused:?}"));
                let remote = PublishOptions::put().with_locality(Locality::Remote);
                sides
                    .dialler
                    .publish_on_wire_all(BACK, &WireKey::literal(), b"up", &remote)
                    .unwrap_or_else(|refused| panic!("{when}: {refused:?}"));
                sides.round();
                assert_eq!(heard(), (down + 1, up + 1), "{when}: a put each way");
                assert_eq!(sides.listener.faces_up(), 1, "{when}: the face stands");
            };
            let asked = || carry.beside.lock().unwrap().clone();
            let listened = || crate::tests::listened(&sides.listener);
            let program = &sides.listening.0;
            // Steps with the clock standing until `seen`; the bound is a guard, never a verdict.
            let until = |what: &str, seen: &dyn Fn() -> bool| {
                let mut rounds = 0;
                while !seen() {
                    assert!(rounds < ROUNDS, "{what}");
                    sides.round();
                    rounds += 1;
                }
            };
            // The program ends `link`, and the session lets go of it.
            let let_go = |what: &str, link| {
                program.event(link, ProgramEvent::Closed).unwrap();
                until(what, &|| program.with(|table| table.state(link).is_none()));
            };
            // The dialler hears of the subscriber.
            sides.round();
            both_ways("the port beside under way");

            let_go("the port beside is let go of", asked()[0]);
            both_ways("the port beside refused");
            sim.advance_ms(99);
            sides.round();
            assert_eq!(asked().len(), 1, "CONTROL: not before the first wait");
            both_ways("the port beside waiting");
            sim.advance_ms(1);
            until("listened on again", &|| asked().len() == 2);
            both_ways("the port beside under way again");
            assert_eq!(listened(), [AT], "CONTROL: under way");
            let again = asked()[1];
            program.event(again, ProgramEvent::Connected).unwrap();
            until("the port beside listens", &|| listened() == [AT, BESIDE]);
            both_ways("the port beside listening");

            let newcomer = program.accepted(again, "tcp/198.51.100.4:50000").unwrap();
            assert!(
                !program.with(|table| table.rests()),
                "CONTROL: the connection waits for the session"
            );
            until("the port listened on again gives its connection", &|| {
                program.with(|table| table.rests())
            });
            both_ways("beside the new connection");
            let_go("the new connection is let go of", newcomer);

            let own = carry.port.lock().unwrap().expect("the face's own port");
            let_go("its own port is let go of", own);
            assert_eq!(listened(), [BESIDE], "its own port listens no more");
            both_ways("its own port gone");
            sim.advance_ms(100);
            until("its own port is listened on again", &|| {
                listened() == [AT, BESIDE]
            });
            assert_ne!(
                *carry.port.lock().unwrap(),
                Some(own),
                "by a second open asked of the program"
            );
            both_ways("its own port listening again");
            sides.end();
        }

        /// A listening session an application drives, its one face up, takes no turn of its own
        /// at a step at which nothing was handed in: its port, a link of its drive
        /// thread, is asked once the step's look finds the program's accept by the port's mark, as
        /// every link of the transport is found, and not at every step. So a put and the two steps
        /// after it, as a program puts and steps its sessions, cost the sender no turn of the
        /// session and no ask of its port. CONTROL: the listener took the dial's connection, and
        /// the dialler hears every put. Turned red by a port asked at every step
        /// (`AppListener::asked_when_ready` false in a driven session), whose every step turns the
        /// session.
        #[test]
        fn a_driven_listener_s_steps_with_nothing_handed_in_take_no_turn() {
            const PUTS: usize = 8;
            let sim = Sim::new(SEED);
            let carry = Arc::new(Carry::default());
            let sides = Sides::up(&sim, &carry);
            for _ in 0..4 {
                sides.round();
            }
            let before = turns(&sides.listener);
            for put in 1..=PUTS {
                let was = sides.heard();
                sides.put(b"8 bytes!").expect("a put the link carries");
                sides.round();
                sides.round();
                assert_eq!(sides.heard(), was + 1, "CONTROL: put {put} heard");
            }
            assert_eq!(
                turns(&sides.listener),
                before,
                "the session's turns at the listener's steps"
            );
            sides.end();
        }

        /// A session an application drives takes no lock of the session and walks no row at a
        /// step at which nothing was handed in, whether it listens or dials, as zenoh-pico's read
        /// of a link with nothing on it returns at once: the step's wait reads the session's
        /// entries where the last wait kept them, and its faces' marks with nothing held. CONTROL:
        /// a put after the steps is heard. Turned red by a face with no link read as one whose dial
        /// may be under way though it rests (`dials` in `Session::walk_faces`), under which
        /// every wait of the listener takes the session's lock.
        #[test]
        fn a_driven_session_s_empty_steps_take_no_lock_and_walk_no_row() {
            const STEPS: usize = 8;
            let sim = Sim::new(SEED);
            let carry = Arc::new(Carry::default());
            let sides = Sides::up(&sim, &carry);
            for _ in 0..4 {
                sides.round();
            }
            let counts = |engine: &Held| {
                let takes = &engine.takes;
                [
                    takes.core.load(Ordering::SeqCst),
                    takes.face_passes.load(Ordering::SeqCst),
                    takes.session_turns.load(Ordering::SeqCst),
                ]
            };
            for (side, engine) in [("listener", &sides.listener), ("dialler", &sides.dialler)] {
                let before = counts(engine);
                for _ in 0..STEPS {
                    assert_eq!(SessionDrive::step_once(&**engine, 0), Ok(()));
                }
                assert_eq!(
                    counts(engine),
                    before,
                    "the {side}'s takes of its lock, rows walked and turns at its empty steps"
                );
            }
            let was = sides.heard();
            sides.put(b"8 bytes!").expect("a put the link carries");
            sides.round();
            sides.round();
            assert_eq!(
                sides.heard(),
                was + 1,
                "CONTROL: the put after the steps heard"
            );
            sides.end();
        }
    }
}
