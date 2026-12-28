// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program puts while a node of it stands for the link that asked for an answer
//! (`AfterLink`): the puts of its publisher that are left to it pass that link over and wait for none of its room, those
//! of the node's run go to that link alone, at its own pace, and once the node is let go of the next
//! put goes there again by itself, with none missed and none sent twice.

use wz_capi_port::{
    AfterLink, AfterRefused, FilterId, FilterPlane, FilteredPut, FilteredWrite, SessionApi,
};
use wz_session_core::publish_options::{QosLevels, WriteAsks, WriteOwn};

use super::super::DoorPut;
use super::*;

/// The ways a door makes a put through a write filter.
#[derive(Clone, Copy, Debug)]
enum Door {
    /// `SessionApi::put_plain_filtered`.
    Plain,
    /// With nothing of its own, from the plan its filter keeps where one stands.
    Bare,
    /// With options of its own.
    Options,
}

const DOORS: [Door; 3] = [Door::Plain, Door::Bare, Door::Options];

/// A publisher on [`LIVE`]: its write filter, and how it puts.
#[derive(Clone, Copy)]
struct Publisher {
    filter: FilterId,
    door: Door,
    congestion: CongestionControl,
    /// Whether its puts are left to the nodes that stand for links (`WriteAsks::left_to_nodes`).
    left: bool,
}

impl Publisher {
    fn on(engine: &EngineHold<IpEngine>, door: Door, congestion: CongestionControl) -> Self {
        let declared = engine.declare_write_filter(
            FilterPlane::Subscribers,
            LIVE,
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        );
        let this = Self {
            filter: declared.expect("a session with ids left declares").id,
            door,
            congestion,
            left: false,
        };
        engine.keep_write_filter_plain(
            this.filter,
            Some((this.levels(), WireKey::literal().declared())),
        );
        this
    }

    /// The same, whose program keeps what it puts for the links nodes of it stand for.
    fn left(self) -> Self {
        Self { left: true, ..self }
    }

    fn options(self) -> PublishOptions<'static> {
        let mut options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(self.congestion);
        options.left_to_nodes = self.left;
        options
    }

    fn levels(self) -> QosLevels {
        QosLevels::of_plain(&self.options().plain_put_params().expect("a plain put"))
    }

    fn put(self, engine: &EngineHold<IpEngine>, payload: &[u8]) -> Told {
        let options = self.options();
        let asks = WriteAsks::NONE.with_left_to_nodes(self.left);
        let own = WriteOwn {
            asks: self.left.then_some(&asks),
            ..WriteOwn::NONE
        };
        let put = match self.door {
            // A plain put says nothing of its own: one left to the nodes is a bare one, decided by a
            // take.
            Door::Plain if self.left => {
                let facts = crate::tests::facts_of(self.levels());
                engine.publish_filtered(self.filter, payload, FilteredWrite::Bare(facts, own))
            }
            Door::Plain => {
                let params = options.plain_put_params().expect("a plain put");
                engine.put_plain_filtered(self.filter, payload, &params)
            }
            Door::Bare => {
                let facts = crate::tests::facts_of(self.levels());
                let bare = FilteredWrite::Bare(facts, own);
                engine.put_as_door(self.filter, payload, bare)
            }
            Door::Options => FilteredPut::NotPlain,
        };
        let put = match put {
            FilteredPut::NotPlain => {
                engine.publish_filtered(self.filter, payload, FilteredWrite::Options(&options))
            }
            put => put,
        };
        match put {
            FilteredPut::Sent(told) => told,
            FilteredPut::Suppressed => panic!("a peer subscribes to the key"),
            FilteredPut::NotPlain => unreachable!("options of its own go the general way"),
        }
    }
}

/// A program that sends one link the `waits` it missed, oldest first, in the runs of a node that
/// stands for that link.
struct Beside {
    session: crate::engine::EngineHandle<IpEngine>,
    publisher: Publisher,
    waits: RefCell<VecDeque<Vec<u8>>>,
    told: RefCell<Vec<Told>>,
    /// What each run was told of the answer: that it ended, and not whole.
    ends: RefCell<Vec<(bool, bool)>>,
    /// Let go of the node once nothing waits.
    lets_go: Cell<bool>,
    node: Cell<*const AfterLink>,
}

impl Beside {
    fn on(engine: &EngineHold<IpEngine>, publisher: Publisher) -> Self {
        Self {
            session: EngineHold::downgrade(engine),
            publisher,
            waits: RefCell::default(),
            told: RefCell::default(),
            ends: RefCell::default(),
            lets_go: Cell::new(false),
            node: Cell::new(core::ptr::null()),
        }
    }

    /// The node that runs it, not standing yet.
    fn node(&self) -> AfterLink {
        let context = core::ptr::from_ref(self).cast_mut().cast();
        AfterLink::new(Self::run, context, Awaited::Over)
    }

    unsafe extern "C" fn run(context: *mut c_void) {
        // SAFETY: the program of a test, which outlives its session, as its node does.
        let (this, node) = unsafe {
            let this = &*context.cast::<Self>();
            (this, &*this.node.get())
        };
        this.ends.borrow_mut().push(node.told());
        loop {
            let Some(next) = this.waits.borrow().front().cloned() else {
                break;
            };
            let told = match this.session.upgrade() {
                Some(engine) => this.publisher.put(&engine, &next),
                None => Err(FanoutError::LinkLost),
            };
            this.told.borrow_mut().push(told);
            if is_back(&told) {
                return;
            }
            this.waits.borrow_mut().pop_front();
        }
        if this.lets_go.get() {
            assert!(node.let_go_here(<IpEngine as SessionApi>::run_thread()));
        }
    }

    fn runs(&self) -> usize {
        self.ends.borrow().len()
    }

    fn came_back(&self) -> usize {
        self.told
            .borrow()
            .iter()
            .filter(|told| is_back(told))
            .count()
    }

    /// Have `node` stand for the link `row` came by.
    ///
    /// # Safety
    /// The node is this program's, and both outlive the session.
    unsafe fn stands(
        &self,
        engine: &EngineHold<IpEngine>,
        row: QueryRow,
        node: &AfterLink,
    ) -> Result<(), AfterRefused> {
        self.node.set(node);
        // SAFETY: the caller's.
        unsafe { engine.after_answer_link(row, NonNull::from(node), self.publisher.filter) }
    }

    /// A put its program makes outside the node's run and leaves to the node: sent to the links it does not stand for, and
    /// kept for the one it does.
    fn put_beside(&self, engine: &EngineHold<IpEngine>, payload: &[u8]) {
        let told = self.publisher.left().put(engine, payload);
        assert!(told.is_ok(), "{told:?}");
        self.waits.borrow_mut().push_back(payload.to_vec());
    }
}

/// The query `kept` holds once it came.
pub(super) fn asked_row(sim: &Sim, engine: &EngineHold<IpEngine>, kept: &Kept) -> QueryRow {
    sim.steps_until(engine, 0, "the queryable to be asked", || {
        kept.lock().unwrap().is_some()
    });
    sim.rest(engine);
    kept.lock().unwrap().take().expect("the kept query")
}

/// Step the session some, a link of it taking nothing.
#[cfg(feature = "listen")]
fn steps(sim: &Sim, engine: &EngineHold<IpEngine>) {
    for _ in 0..8 {
        SessionDrive::step_once(&**engine, 0).expect("a session without its read task steps");
        sim.turn();
    }
}

/// A put to a session's one link while its node stands for it goes to no link, waits for no room and
/// is told sent; the runs of the node send that link every one of many in order, however slowly it
/// reads, the run that has sent the last lets go of the node, and the next put goes by itself. Turned
/// red by a put that waits for the link's room, by one the node's run loses, sends twice or out of its
/// order, or by one between the last and the next that goes nowhere.
#[test]
fn the_link_a_node_stands_for_is_sent_what_it_missed_at_its_own_pace() {
    const SAMPLES: u8 = 32;
    each_seed(|seed| {
        for door in DOORS {
            for congestion in [CongestionControl::Block, CongestionControl::Drop] {
                let world = Dialled::new(seed);
                let (sim, engine) = (&world.sim, &world.engine);
                let publisher = Publisher::on(engine, door, congestion);
                world.router.send(Command::DeclareSubscriber(1, "demo/**"));
                sim.steps_until(engine, 0, "the filter to open", || {
                    !engine.write_filter_active(publisher.filter)
                });
                let program = Beside::on(engine, publisher);
                let node = program.node();
                let _closes = Closes(engine);
                let row = asked_row(sim, engine, &world.kept);
                // SAFETY: both stand until the session is closed.
                assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
                assert_eq!(node.link(), row.generation);
                let waits = payloads(SAMPLES, LONG);
                let started = sim.clock().now_us();
                sim.withhold_room(STAND_IN_AT);
                for payload in &waits {
                    program.put_beside(engine, payload);
                }
                assert_eq!(sim.clock().now_us(), started, "none waited");
                assert_eq!(program.runs(), 0);
                sim.give_room(STAND_IN_AT);
                sim.rest(engine);
                assert!(world.heard().is_empty(), "the link was passed over");
                sim.bound_streams(1_000);
                program.lets_go.set(true);
                engine.release_query(row);
                sim.steps_until(engine, 0, "every put to end", || {
                    program.waits.borrow().is_empty()
                });
                sim.rest(engine);
                assert!(program.came_back() >= 1, "CONTROL: the link filled");
                let told = program.told.borrow();
                assert!(told.iter().all(|told| told.is_ok() || is_back(told)));
                assert_eq!(program.ends.borrow()[0], (true, false), "it went whole");
                assert_eq!(program.runs(), program.came_back() + 1);
                assert!(world.heard() == waits, "{door:?} {congestion:?}");
                assert!(publisher.put(engine, b"direct").is_ok());
                sim.rest(engine);
                let heard = world.heard();
                assert_eq!(heard.len(), waits.len() + 1);
                assert_eq!(heard[waits.len()], b"direct");
                let gone = NonNull::from(&node);
                assert_eq!(engine.link_again(gone), Err(AfterRefused::Over));
                assert_eq!(engine.let_go_of_link(gone), Err(AfterRefused::Over));
            }
        }
    });
}

/// A node its program lets go of from outside its run leaves the link to the others, though the link
/// keeps a part of the long put the node's run could not end: the next put goes there whole. Turned red
/// by a kept part that refuses every other sender, or by a node that runs once it was let go of.
#[test]
fn a_node_let_go_of_leaves_its_link_to_the_others() {
    each_seed(|seed| {
        for len in [LONG - 1_000, LONG] {
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            let publisher = Publisher::on(engine, Door::Options, CongestionControl::Block);
            world.router.send(Command::DeclareSubscriber(1, "demo/**"));
            sim.steps_until(engine, 0, "the filter to open", || {
                !engine.write_filter_active(publisher.filter)
            });
            let program = Beside::on(engine, publisher);
            let node = program.node();
            let _closes = Closes(engine);
            let row = asked_row(sim, engine, &world.kept);
            // SAFETY: both stand until the session is closed.
            assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
            // SAFETY: as above.
            let twice = unsafe { program.stands(engine, row, &node) };
            assert_eq!(twice, Err(AfterRefused::Waits), "it stands");
            let waits = payloads(MANY, len);
            program.waits.borrow_mut().extend(waits.iter().cloned());
            sim.bound_streams(1_000);
            assert_eq!(engine.link_again(NonNull::from(&node)), Ok(()));
            assert_eq!(program.came_back(), 1, "CONTROL: the link filled");
            assert_eq!(program.ends.borrow()[..], [(false, false)], "answered yet");
            let went = waits.len() - program.waits.borrow().len();
            assert_eq!(engine.let_go_of_link(NonNull::from(&node)), Ok(()));
            sim.rest(engine);
            assert!(publisher.put(engine, b"direct").is_ok());
            engine.release_query(row);
            sim.rest(engine);
            let heard = world.heard();
            assert!(heard[..went] == waits[..went]);
            assert_eq!(heard[went..], [b"direct"], "{len}");
            assert_eq!(program.runs(), 1, "none once it was let go of");
        }
    });
}

/// A node is refused where the answer is over, and the puts of its publisher go to the link still. The
/// close of the session ends a node that stands with one more run, told that the answer fell short,
/// whose puts are refused. Turned red by a refused node a put passes the link over for, or by a close
/// that leaves a node nothing runs.
#[test]
fn a_refused_node_stands_for_nothing_and_the_close_runs_what_stands() {
    each_seed(|seed| {
        let world = Dialled::new(seed);
        let (sim, engine) = (&world.sim, &world.engine);
        let publisher = Publisher::on(engine, Door::Plain, CongestionControl::Block);
        world.router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.steps_until(engine, 0, "the filter to open", || {
            !engine.write_filter_active(publisher.filter)
        });
        let program = Beside::on(engine, publisher);
        let node = program.node();
        let _closes = Closes(engine);
        let row = asked_row(sim, engine, &world.kept);
        engine.release_query(row);
        sim.rest(engine);
        // SAFETY: both stand until the session is closed.
        let over = unsafe { program.stands(engine, row, &node) };
        assert_eq!(over, Err(AfterRefused::Over));
        assert!(publisher.put(engine, b"direct").is_ok());
        sim.rest(engine);
        assert_eq!(world.heard(), [b"direct"]);
        world.router.send(Command::Query(7, HISTORY));
        let row = asked_row(sim, engine, &world.kept);
        // SAFETY: as above.
        assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
        program.waits.borrow_mut().push_back(b"late".to_vec());
        SessionDrive::close(&**engine);
        assert_eq!(program.ends.borrow()[..], [(true, true)]);
        assert!(program.waits.borrow().is_empty());
        let told = program.told.borrow();
        assert!(matches!(told[..], [Err(told)] if told != FanoutError::ComesBack));
    });
}

/// What a test runs as the next send of the session finds no room, before it waits.
#[cfg(wz_waits_pass_over)]
struct AsItWaits<'t>(Box<dyn FnOnce() + 't>);

// SAFETY: the test runs it on its own thread, the one that made it (`as_it_waits`).
#[cfg(wz_waits_pass_over)]
unsafe impl Send for AsItWaits<'_> {}

/// Have `run` made as the next send of `engine` that finds no room begins to wait for it, within the
/// last of the puts `put` makes on this thread: how many the links took before that one, and what it
/// came to.
#[cfg(wz_waits_pass_over)]
fn as_it_waits(
    engine: &EngineHold<IpEngine>,
    run: impl FnOnce(),
    put: impl Fn() -> Told,
) -> (usize, Told) {
    let ran = Cell::new(false);
    let run = AsItWaits(Box::new(|| {
        run();
        ran.set(true);
    }));
    // SAFETY: it is taken by the put below or found left there, so none runs past this call.
    let run: AsItWaits<'static> = unsafe { core::mem::transmute(run) };
    engine.takes.found_no_room.set(Box::new(move || {
        let run = run;
        (run.0)();
    }));
    for before in 0..usize::from(MANY) {
        let told = put();
        if ran.get() {
            return (before, told);
        }
        assert!(told.is_ok(), "{told:?}");
    }
    panic!("CONTROL: no put found no room");
}

/// The longest a put whose link was left to a node may go on for: some looks at its links, far from its
/// wait for their room.
#[cfg(wz_waits_pass_over)]
const SOME_LOOKS_US: u64 = 50_000;

/// A put that waits for its link's room as a node of its publisher comes to stand for that link waits no
/// more: it is told sent, what the link began of it is given up, and the node's run sends it there once,
/// in its place. The CONTROL is the put of another publisher, which goes to the link by itself
/// meanwhile. Turned red by a put that goes on waiting, by one the link is sent beside the node's, or by a
/// begun put that refuses every other sender.
#[cfg(wz_waits_pass_over)]
#[test]
fn a_put_that_waits_leaves_its_link_to_the_node_that_comes_to_stand_for_it() {
    each_seed(|seed| {
        for door in DOORS {
            for begun in [false, true] {
                let world = Dialled::new(seed);
                let (sim, engine) = (&world.sim, &world.engine);
                let publisher = Publisher::on(engine, door, CongestionControl::Block);
                let other = Publisher::on(engine, door, CongestionControl::Block);
                world.router.send(Command::DeclareSubscriber(1, "demo/**"));
                sim.steps_until(engine, 0, "the filter to open", || {
                    !engine.write_filter_active(publisher.filter)
                });
                let program = Beside::on(engine, publisher);
                let node = program.node();
                let _closes = Closes(engine);
                let row = asked_row(sim, engine, &world.kept);
                assert!(publisher.put(engine, b"first").is_ok());
                sim.rest(engine);
                if begun {
                    sim.bound_streams(1_000);
                } else {
                    sim.withhold_room(STAND_IN_AT);
                }
                let started = sim.clock().now_us();
                let waits = payloads(1, LONG);
                // SAFETY: both stand until the session is closed.
                let stands = || assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
                let (before, told) =
                    as_it_waits(engine, stands, || publisher.left().put(engine, &waits[0]));
                assert!(told.is_ok(), "{door:?} {told:?}");
                let took = sim.clock().now_us() - started;
                assert!(took <= SOME_LOOKS_US, "it waited {took} us");
                program.waits.borrow_mut().push_back(waits[0].clone());
                sim.give_room(STAND_IN_AT);
                sim.rest(engine);
                assert!(other.put(engine, b"other").is_ok());
                sim.rest(engine);
                let mut all = vec![b"first".to_vec()];
                all.resize(1 + before, waits[0].clone());
                all.push(b"other".to_vec());
                assert!(world.heard() == all, "{door:?} {begun}");
                program.lets_go.set(true);
                engine.release_query(row);
                sim.steps_until(engine, 0, "the put to end", || {
                    program.waits.borrow().is_empty()
                });
                sim.rest(engine);
                assert!(publisher.put(engine, b"direct").is_ok());
                sim.rest(engine);
                // Once, by the node's run.
                all.extend([waits[0].clone(), b"direct".to_vec()]);
                assert!(world.heard() == all, "{door:?} {begun}");
            }
        }
    });
}

/// A listening session whose two nodes subscribe to what a publisher of it puts, one query of each kept.
#[cfg(feature = "listen")]
struct Two {
    sim: Sim,
    engine: EngineHold<IpEngine>,
    nodes: [(StandIn, SocketAddr); 2],
    rows: [QueryRow; 2],
    publisher: Publisher,
}

#[cfg(feature = "listen")]
impl Two {
    fn new(seed: u64, door: Door, congestion: CongestionControl) -> Self {
        let sim = Sim::new(seed);
        let (engine, nodes, kept) = listening(&sim);
        let second = asked_row(&sim, &engine, &kept);
        nodes[0].0.send(Command::Query(9, HISTORY));
        let first = asked_row(&sim, &engine, &kept);
        let publisher = Publisher::on(&engine, door, congestion);
        for (node, _) in &nodes {
            node.send(Command::DeclareSubscriber(1, "demo/**"));
        }
        sim.steps_until(&engine, 0, "the filter to open", || {
            !engine.write_filter_active(publisher.filter)
        });
        sim.rest(&engine);
        Self {
            sim,
            engine,
            nodes,
            rows: [first, second],
            publisher,
        }
    }

    fn heard(&self) -> [Vec<Vec<u8>>; 2] {
        [heard(&self.nodes[0].0), heard(&self.nodes[1].0)]
    }
}

/// A link that takes nothing holds up neither a put to another link nor the runs of another link's node,
/// while a node stands for each; the put that passes one of them over goes to the other at once. Each is
/// sent what it missed once, in order. Turned red by a put of any thread that waits for the link a node
/// stands for, by one run that waits for another's, or by a run's put that reaches another link.
#[cfg(feature = "listen")]
#[test]
fn a_link_that_reads_nothing_holds_up_its_own_puts_alone() {
    each_seed(|seed| {
        for door in DOORS {
            for congestion in [CongestionControl::Block, CongestionControl::Drop] {
                let two = Two::new(seed, door, congestion);
                let (sim, engine) = (&two.sim, &two.engine);
                let programs = [(); 2].map(|()| Beside::on(engine, two.publisher));
                let nodes = programs.each_ref().map(Beside::node);
                let _closes = Closes(engine);
                let started = sim.clock().now_us();
                sim.withhold_room(two.nodes[0].1);
                let [stuck, flows] = &programs;
                // SAFETY: both stand until the session is closed.
                assert_eq!(
                    unsafe { stuck.stands(engine, two.rows[0], &nodes[0]) },
                    Ok(())
                );
                let waits = payloads(MANY + 3, LONG);
                let many = usize::from(MANY);
                for (at, payload) in waits[..many].iter().enumerate() {
                    stuck.put_beside(engine, payload);
                    steps(sim, engine);
                    assert!(two.heard() == [vec![], waits[..=at].to_vec()], "at once");
                }
                assert_eq!(engine.link_again(NonNull::from(&nodes[0])), Ok(()));
                assert_eq!(stuck.came_back(), 1, "it has no room");
                stuck.put_beside(engine, &waits[many]);
                // SAFETY: as above.
                assert_eq!(
                    unsafe { flows.stands(engine, two.rows[1], &nodes[1]) },
                    Ok(())
                );
                for payload in &waits[many + 1..] {
                    stuck.put_beside(engine, payload);
                    flows.waits.borrow_mut().push_back(payload.clone());
                }
                steps(sim, engine);
                assert!(
                    two.heard() == [vec![], waits[..=many].to_vec()],
                    "over both"
                );
                flows.lets_go.set(true);
                engine.release_query(two.rows[1]);
                steps(sim, engine);
                assert!(two.heard() == [vec![], waits.clone()], "its own run");
                assert_eq!(flows.runs(), 1);
                assert!(is_back(stuck.told.borrow().last().unwrap()));
                stuck.put_beside(engine, b"last");
                steps(sim, engine);
                assert_eq!(two.heard()[1].last().unwrap(), b"last", "let go of");
                assert_eq!(sim.clock().now_us(), started, "none waited");
                stuck.lets_go.set(true);
                sim.give_room(two.nodes[0].1);
                sim.rest(engine);
                let mut all = waits;
                all.push(b"last".to_vec());
                assert!(
                    two.heard() == [all.clone(), all.clone()],
                    "{door:?} {congestion:?}"
                );
                assert!(two.publisher.put(engine, b"direct").is_ok());
                sim.rest(engine);
                all.push(b"direct".to_vec());
                assert!(two.heard() == [all.clone(), all]);
            }
        }
    });
}

/// The answer to a link a node stands for waits for its room for as long as the link lives, and is then
/// whole. The CONTROL is the same answer once the node was let go of, whose wait the session's policy
/// ends. Turned red by a wait that ends though no other send waits behind it
/// (`answered::Answered::stands_at`).
#[cfg(feature = "listen")]
#[test]
fn an_answer_whose_link_a_node_stands_for_waits_with_no_end() {
    let wait_us = crate::tests::client_config().tx_queue.wait_before_close_us;
    each_seed(|seed| {
        for stands in [true, false] {
            let two = Two::new(seed, Door::Plain, CongestionControl::Drop);
            let (sim, engine) = (&two.sim, &two.engine);
            let program = Beside::on(engine, two.publisher);
            let node = program.node();
            let _closes = Closes(engine);
            // The peer hears nothing from here on, so its lease runs from here, and with it what a
            // reply waits for room in the call that makes it.
            let from_us = sim.clock().now_us();
            sim.withhold_room(two.nodes[0].1);
            // SAFETY: it stands until the session is closed.
            assert_eq!(
                unsafe { program.stands(engine, two.rows[0], &node) },
                Ok(())
            );
            let mut made = 0;
            while made < 1000 {
                let parts = wz_session_core::query_sink::AnswerParts::keyed(HISTORY, &[0x5a; 512]);
                let from = wz_session_core::query_sink::ReplyFrom::default();
                let reply = engine.reply_query(two.rows[0], HISTORY, &(&parts).into(), from);
                if reply.is_err() {
                    break;
                }
                made += 1;
            }
            assert!(made < 1000, "CONTROL: the link is full");
            if !stands {
                assert_eq!(engine.let_go_of_link(NonNull::from(&node)), Ok(()));
            }
            // Short of that lease.
            sim.steps_with_time(engine, 100, "more than the wait", || {
                sim.clock().now_us() - from_us > wait_us + wait_us / 2
            });
            // Where each send waits in place the reply waited out its time in its call, and is not owed.
            let ends = !stands && !cfg!(wz_in_place);
            assert_eq!(engine.answers_expired() != 0, ends, "seed {seed:#x}");
            if stands {
                assert_eq!(engine.faces_up(), 2, "CONTROL: the link lives");
                program.lets_go.set(true);
                engine.release_query(two.rows[0]);
                sim.give_room(two.nodes[0].1);
                sim.rest(engine);
                let (replies, _, finals) = crate::tests::queryable::heard_of(&two.nodes[0].0, 9);
                assert_eq!((replies, finals), (made, 1));
            }
        }
    });
}

/// A put that waits for one link of two as a node comes to stand for the other's link waits on for its own,
/// and one whose own link the node comes to stand for is told sent at once, the other link having it.
/// Turned red by a put that lets go of a link no node stands for, or by one that goes on waiting for a
/// link one does.
#[cfg(all(wz_waits_pass_over, feature = "listen"))]
#[test]
fn a_put_that_waits_lets_go_of_the_link_a_node_stands_for_alone() {
    each_seed(|seed| {
        for door in DOORS {
            let two = Two::new(seed, door, CongestionControl::Block);
            let (sim, engine) = (&two.sim, &two.engine);
            let programs = [(); 2].map(|()| Beside::on(engine, two.publisher));
            let nodes = programs.each_ref().map(Beside::node);
            let _closes = Closes(engine);
            assert!(two.publisher.put(engine, b"first").is_ok());
            sim.rest(engine);
            let [one, last] = [1, 2].map(|n| vec![n; LONG]);
            for (_, at) in &two.nodes {
                sim.withhold_room(*at);
            }
            let started = sim.clock().now_us();
            // SAFETY: both stand until the session is closed.
            let stands = |at: usize| {
                let stood = unsafe { programs[at].stands(engine, two.rows[at], &nodes[at]) };
                assert_eq!(stood, Ok(()));
            };
            // The other link has its room as the first is left to its node.
            let (before, told) = as_it_waits(
                engine,
                || {
                    stands(0);
                    sim.give_room(two.nodes[1].1);
                },
                || two.publisher.left().put(engine, &one),
            );
            assert!(told.is_ok(), "{door:?} {told:?}");
            programs[0].waits.borrow_mut().push_back(one.clone());
            steps(sim, engine);
            let first = vec![b"first".to_vec()];
            let mut all = first.clone();
            all.resize(2 + before, one);
            assert!(two.heard() == [first, all.clone()], "{door:?}");
            sim.withhold_room(two.nodes[1].1);
            let (before, told) = as_it_waits(
                engine,
                || stands(1),
                || two.publisher.left().put(engine, &last),
            );
            assert!(told.is_ok(), "{door:?} {told:?}");
            let took = sim.clock().now_us() - started;
            assert!(took <= SOME_LOOKS_US, "it waited {took} us");
            // The second link was sent those before the last by themselves.
            for (program, puts) in programs.iter().zip([before + 1, 1]) {
                let mut waits = program.waits.borrow_mut();
                waits.extend((0..puts).map(|_| last.clone()));
                program.lets_go.set(true);
            }
            for ((_, at), row) in two.nodes.iter().zip(two.rows) {
                sim.give_room(*at);
                engine.release_query(row);
            }
            sim.rest(engine);
            all.resize(all.len() + before + 1, last);
            assert!(two.heard() == [all.clone(), all], "{door:?}");
        }
    });
}

/// A put that is not left to the nodes goes to the link one of its publisher stands for as to any, once
/// and at once, and one left to them, between two such, waits for the node's run, whichever of them the
/// publisher's plan was kept by. Turned red by a put that passes over a link without saying so, whose
/// program was told it was sent, or by one left to the node that goes by a plan.
#[test]
fn a_put_that_is_not_left_to_the_node_goes_to_its_link() {
    each_seed(|seed| {
        for door in DOORS {
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            let publisher = Publisher::on(engine, door, CongestionControl::Block);
            world.router.send(Command::DeclareSubscriber(1, "demo/**"));
            sim.steps_until(engine, 0, "the filter to open", || {
                !engine.write_filter_active(publisher.filter)
            });
            let program = Beside::on(engine, publisher);
            let node = program.node();
            let _closes = Closes(engine);
            let row = asked_row(sim, engine, &world.kept);
            assert!(publisher.put(engine, b"before").is_ok());
            // SAFETY: both stand until the session is closed.
            assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
            let mut all = vec![b"before".to_vec()];
            for round in 0..3 {
                let [own, kept] = ["own", "kept"].map(|of| format!("{of} {round}").into_bytes());
                assert!(publisher.put(engine, &own).is_ok());
                program.put_beside(engine, &kept);
                sim.rest(engine);
                all.push(own);
                assert!(world.heard() == all, "{door:?} {round}: at once, and once");
            }
            all.extend(program.waits.borrow().iter().cloned());
            program.lets_go.set(true);
            assert_eq!(engine.link_again(NonNull::from(&node)), Ok(()));
            sim.rest(engine);
            assert!(
                world.heard() == all,
                "{door:?}: the node's run sent the rest"
            );
        }
    });
}

/// A put that is not left to the nodes and waits for a link's room as a node of its publisher comes to
/// stand for that link waits on, and is sent there by itself. Turned red by one that leaves the link to
/// the node, whose program never hears that it is to send it.
#[cfg(wz_waits_pass_over)]
#[test]
fn a_put_that_waits_and_is_not_left_to_the_node_goes_to_the_link_itself() {
    each_seed(|seed| {
        for door in DOORS {
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            let publisher = Publisher::on(engine, door, CongestionControl::Block);
            world.router.send(Command::DeclareSubscriber(1, "demo/**"));
            sim.steps_until(engine, 0, "the filter to open", || {
                !engine.write_filter_active(publisher.filter)
            });
            let program = Beside::on(engine, publisher);
            let node = program.node();
            let _closes = Closes(engine);
            let row = asked_row(sim, engine, &world.kept);
            sim.withhold_room(STAND_IN_AT);
            let payload = vec![7; LONG];
            let stands = || {
                // SAFETY: both stand until the session is closed.
                assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
                sim.give_room(STAND_IN_AT);
            };
            let (before, told) = as_it_waits(engine, stands, || publisher.put(engine, &payload));
            assert!(told.is_ok(), "{door:?} {told:?}");
            sim.rest(engine);
            assert!(world.heard() == vec![payload; before + 1], "{door:?}");
            assert_eq!(program.told.borrow().len(), 0, "the node sent none of them");
        }
    });
}

/// A put left to the nodes is told what any put is of the links none stands for: that one of them did
/// not take it, though another did (`FanoutError::TookInPart`), and sent where each did. Turned red by a
/// miss told as sent, or by a link passed over told as a miss.
#[cfg(feature = "listen")]
#[test]
fn a_put_left_to_the_nodes_is_told_of_the_other_links_as_any_put_is() {
    each_seed(|seed| {
        for door in DOORS {
            let told = [false, true].map(|left| {
                let two = Two::new(seed, door, CongestionControl::Block);
                let (sim, engine) = (&two.sim, &two.engine);
                let publisher = Publisher {
                    left,
                    ..two.publisher
                };
                sim.withhold_room(two.nodes[0].1);
                let payload = [7; LONG];
                let mut told = Ok(0);
                for _ in 0..1000 {
                    told = publisher.put(engine, &payload);
                    if told.is_err() {
                        break;
                    }
                }
                sim.give_room(two.nodes[0].1);
                told
            });
            assert_eq!(told, [Err(FanoutError::TookInPart); 2], "{door:?}");
        }
        let two = Two::new(seed, Door::Bare, CongestionControl::Block);
        let (sim, engine) = (&two.sim, &two.engine);
        let program = Beside::on(engine, two.publisher);
        let node = program.node();
        let _closes = Closes(engine);
        // SAFETY: both stand until the session is closed.
        assert_eq!(
            unsafe { program.stands(engine, two.rows[0], &node) },
            Ok(())
        );
        program.put_beside(engine, b"kept");
        sim.rest(engine);
        assert!(two.heard() == [vec![], vec![b"kept".to_vec()]]);
    });
}

/// The link a node stands for going runs the node a last time, each of its puts told that the link is
/// lost and sent to no other, and the link dialled in its place is sent the next put by itself. Turned
/// red by a node that waits for a link that is gone, by a put of its last run told sent, or by a place
/// passed over for the link that had it before.
#[cfg(feature = "listen")]
#[test]
fn the_link_in_the_place_of_one_that_went_is_passed_over_by_no_put() {
    each_seed(|seed| {
        for (door, waited) in DOORS.into_iter().zip([true, false, true]) {
            let two = Two::new(seed, door, CongestionControl::Block);
            let (sim, engine) = (&two.sim, &two.engine);
            let program = Beside::on(engine, two.publisher);
            let node = program.node();
            let _closes = Closes(engine);
            sim.withhold_room(two.nodes[1].1);
            // SAFETY: both stand until the session is closed.
            assert_eq!(
                unsafe { program.stands(engine, two.rows[1], &node) },
                Ok(())
            );
            let waits = payloads(3, LONG);
            for payload in &waits {
                program.put_beside(engine, payload);
            }
            if waited {
                assert_eq!(engine.link_again(NonNull::from(&node)), Ok(()));
                assert_eq!(program.came_back(), 1, "CONTROL: it waits for room");
            }
            sim.end_stream_at(two.nodes[1].1);
            sim.steps_until(engine, 0, "the lost link's face to go", || {
                engine.faces_up() == 1
            });
            sim.rest(engine);
            assert_eq!(program.ends.borrow().last(), Some(&(true, true)));
            let ends = program.ends.borrow();
            let lasts = ends.iter().filter(|(ended, _)| *ended);
            assert_eq!(lasts.count(), 1, "one last run");
            assert!(waited || ends.len() == 1);
            drop(ends);
            assert!(program.waits.borrow().is_empty());
            // A run that waited may have ended before the loss was read, its puts taken by a stream no
            // one reads.
            let told = program.told.borrow();
            assert!(
                waited || told[..] == [Err(FanoutError::LinkLost); 3],
                "{told:?}"
            );
            drop(told);
            assert!(heard(&two.nodes[0].0) == waits, "each once");
            let to = SocketAddr::new(host(2), 7447);
            let zid = 0xb3;
            let again =
                sim.tcp_stand_in_dialling_with(host(5), to, zid, WhatAmI::Client, CatchAll::Held);
            sim.steps_until(engine, 0, "the node to see the queryable", || {
                again.seen(|seen| seen.declares) >= 1
            });
            again.send(Command::DeclareSubscriber(1, "demo/**"));
            sim.steps_until(engine, 0, "the other face", || engine.faces_up() == 2);
            sim.rest(engine);
            assert!(two.publisher.put(engine, b"direct").is_ok());
            sim.rest(engine);
            assert_eq!(heard(&again), [b"direct"], "{door:?}");
            let gone = NonNull::from(&node);
            assert_eq!(engine.let_go_of_link(gone), Err(AfterRefused::Over));
        }
    });
}
