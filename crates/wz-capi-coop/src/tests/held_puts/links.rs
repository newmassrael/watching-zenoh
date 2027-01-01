// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program puts while a node of it stands for the link that asked for an answer
//! (`AfterLink`): the puts of its publisher that are left to it pass that link over and wait for none of its room, those
//! of the node's run go to that link alone, at its own pace, and once the node is let go of the next
//! put goes there again by itself, with none missed and none sent twice.

use wz_capi_port::{
    AfterLink, AfterRefused, FilterId, FilterPlane, FilteredPut, FilteredWrite, LeftPut, SessionApi,
};
use wz_session_core::after_answer::MOST_PUTS;
use wz_session_core::publish_options::{QosLevels, WriteAsks, WriteOwn};

use super::super::DoorPut;
use super::*;

#[cfg(feature = "router")]
mod node;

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
    /// What its puts are as ones left to the nodes that stand for links (`WriteAsks::left_to_nodes`).
    left: Option<LeftPut>,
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
            left: None,
        };
        engine.keep_write_filter_plain(
            this.filter,
            Some((this.levels(), WireKey::literal().declared())),
        );
        this
    }

    /// The same, whose program keeps what it puts for the links nodes of it stand for, each put of the
    /// number `number`.
    fn left(self, number: u32) -> Self {
        let left = LeftPut::of(self.address(), number);
        Self { left, ..self }
    }

    /// Where its program says it lies, which only another's is told apart by.
    fn address(self) -> *const c_void {
        core::ptr::without_provenance(self.filter as usize)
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
            asks: self.left.is_some().then_some(&asks),
            ..WriteOwn::NONE
        };
        let put = match self.door {
            // A plain put says nothing of its own: one left to the nodes is a bare one, decided by a
            // take.
            Door::Plain if self.left.is_some() => {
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
    /// Give up what waits, and the node, in the run a put comes back in.
    gives_up: Cell<bool>,
    node: Cell<*const AfterLink>,
    /// The puts still to come of a program that gives itself two for each that went.
    comes: Cell<u32>,
    /// What a run puts last, left to the nodes.
    leaves: RefCell<Option<Vec<u8>>>,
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
            gives_up: Cell::new(false),
            node: Cell::new(core::ptr::null()),
            comes: Cell::new(0),
            leaves: RefCell::default(),
        }
    }

    /// The node that runs it, not standing yet, for which its program keeps every put of a number.
    fn node(&self) -> AfterLink {
        let context = core::ptr::from_ref(self).cast_mut().cast();
        let node = AfterLink::new(Self::run, context, Awaited::Over);
        node.pass_from(1);
        node.of_publisher(self.publisher.address())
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
                if this.gives_up.get() {
                    node.give_up(this.waits.borrow().len() as u32);
                    assert!(node.let_go_here(<IpEngine as SessionApi>::run_thread()));
                }
                return;
            }
            this.waits.borrow_mut().pop_front();
            for _ in 0..this.comes.get().min(2) {
                this.next_comes();
            }
        }
        if this.lets_go.get() {
            assert!(node.let_go_here(<IpEngine as SessionApi>::run_thread()));
        }
        let leaves = this.leaves.take();
        if let (Some(leaves), Some(engine)) = (leaves, this.session.upgrade()) {
            let told = this.publisher.left(1).put(&engine, &leaves);
            assert!(told.is_ok(), "{told:?}");
        }
    }

    /// One more of the puts to come waits, which says how many do.
    fn next_comes(&self) {
        let left = self.comes.get();
        self.waits.borrow_mut().push_back(left.to_be_bytes().into());
        self.comes.set(left - 1);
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

    /// A put its program makes outside the node's run and leaves to the node: sent to the links it does
    /// not stand for, and kept for the one it does.
    fn put_beside(&self, engine: &EngineHold<IpEngine>, payload: &[u8]) {
        let told = self.publisher.left(1).put(engine, payload);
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

/// The next query `kept` holds once it came, what the session owes left as it is then.
fn asked_beside(sim: &Sim, engine: &EngineHold<IpEngine>, kept: &Kept) -> QueryRow {
    sim.steps_until(engine, 0, "the question to be read", || {
        kept.lock().unwrap().is_some()
    });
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

/// A run whose program always has more to put, on a link that takes each, ends all the same: what the
/// link's peer asks meanwhile is read before the rest goes, which goes by itself, with no wait and
/// nothing come from the peer, once and in order. The CONTROL is what waits as the question is read.
/// Turned red by a run that ends only once nothing is left, behind which the session reads nothing, or
/// by one stopped for its count that no look at the link brings again.
#[test]
fn a_run_that_always_has_more_to_put_lets_its_link_be_read() {
    const PUTS: u32 = 300;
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
                program.lets_go.set(true);
                program.comes.set(PUTS);
                program.next_comes();
                let started = sim.clock().now_us();
                world.router.send(Command::Query(6, HISTORY));
                engine.release_query(row);
                let made = MOST_PUTS as usize;
                assert_eq!((program.runs(), program.came_back()), (1, 1));
                assert_eq!(program.told.borrow().len(), made + 1);
                let last = program.told.borrow().last().copied();
                assert_eq!(last, Some(Err(FanoutError::NotBegun)), "no link was asked");
                let second = asked_beside(sim, engine, &world.kept);
                assert!(program.comes.get() > 0, "CONTROL");
                engine.release_query(second);
                sim.rest(engine);
                assert_eq!(sim.clock().now_us(), started, "nothing was waited for");
                let sent = (1..=PUTS).rev().map(|at| at.to_be_bytes().to_vec());
                let sent: Vec<_> = sent.collect();
                assert!(world.heard() == sent, "{door:?} {congestion:?}");
                assert_eq!(program.runs(), program.came_back() + 1);
                assert_eq!(
                    program.told.borrow().len(),
                    sent.len() + program.came_back()
                );
                let gone = NonNull::from(&node);
                assert_eq!(engine.link_again(gone), Err(AfterRefused::Over));
            }
        }
    });
}

/// The runs a program asks for send the link all that waits once it has room, though the session's read
/// task is armed for a thread that does not run it: no thread reads the session, so each ask looks at the
/// link itself. The CONTROLS are the session with no task armed and the step refused beside one that is.
/// Turned red by an ask that leaves the look to a task no thread runs.
#[cfg(feature = "threads")]
#[test]
fn a_run_asked_for_beside_a_task_no_thread_runs_looks_at_its_link() {
    /// More asks than the puts take, each run making as many as one may.
    const ASKS: usize = 32;
    each_seed(|seed| {
        for armed in [false, true] {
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
            let waits = payloads(MANY, LONG);
            program.waits.borrow_mut().extend(waits.iter().cloned());
            sim.withhold_room(STAND_IN_AT);
            assert_eq!(engine.link_again(NonNull::from(&node)), Ok(()));
            assert!(program.came_back() >= 1, "CONTROL: the link filled");
            sim.give_room(STAND_IN_AT);
            // Nothing between fails the test: the session's close waits for the arm to be withdrawn.
            if armed {
                engine.arm_program_reader().expect("no read task runs");
            }
            let stepped = armed.then(|| SessionDrive::step_once(&**engine, 0));
            let mut asked = Ok(());
            for _ in 0..ASKS {
                asked = asked.and(engine.link_again(NonNull::from(&node)));
                sim.turn();
            }
            if armed {
                engine.cancel_program_reader().expect("no run of it began");
            }
            let refused = armed.then_some(Err(wz_capi_port::StepRefused::ReadTaskRuns));
            assert_eq!(stepped, refused, "CONTROL");
            assert_eq!(asked, Ok(()));
            let left = program.waits.borrow().len();
            assert_eq!(left, 0, "armed {armed}: the asks sent the link the rest");
            program.lets_go.set(true);
            engine.release_query(row);
            sim.rest(engine);
            assert!(world.heard() == waits, "armed {armed}: once and in order");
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
        assert!(matches!(told[..], [told] if told.is_err() && !is_back(&told)));
    });
}

/// Where the program of a node whose link has no room gives its puts up.
#[cfg(feature = "link-facts")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum GivesUp {
    /// Nowhere: a run makes them.
    Never,
    /// In the run a put of it comes back in.
    InItsRun,
    /// Outside any run, none of which came since.
    Outside,
}

/// The puts a program gives up as it lets go of a node are that node's link's loss, one each, in a run or
/// outside one, whether the link began one of them or not, and there is no loss while a run comes that
/// makes them again, nor once it made them. Turned red by a loss told of a put its program makes again, or
/// by one given up that no one is told of.
#[cfg(feature = "link-facts")]
#[test]
fn the_puts_given_up_with_a_node_are_its_links_loss() {
    use GivesUp::{InItsRun, Never, Outside};
    each_seed(|seed| {
        for door in DOORS {
            for congestion in [CongestionControl::Block, CongestionControl::Drop] {
                for (begun, gives_up) in [
                    (false, Never),
                    (false, InItsRun),
                    (false, Outside),
                    (true, Never),
                    (true, InItsRun),
                    (true, Outside),
                ] {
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
                    let lost =
                        || SessionApi::session_link_counts(&**engine).messages_lost_this_life;
                    if begun {
                        sim.bound_streams(1_000);
                    } else {
                        sim.withhold_room(STAND_IN_AT);
                    }
                    let of = payloads(MANY, LONG);
                    program.waits.borrow_mut().extend(of.iter().cloned());
                    assert_eq!(engine.link_again(NonNull::from(&node)), Ok(()));
                    sim.withhold_room(STAND_IN_AT);
                    let went = of.len() - program.waits.borrow().len();
                    let left = of.len() - went;
                    assert!(left >= 3, "CONTROL: the link filled at {went}");
                    world.steps();
                    let case = (door, congestion, begun, gives_up);
                    assert!(lost() == 0, "{case:?}: {} lost of {left} to come", lost());
                    program.waits.borrow_mut().truncate(3);
                    program.gives_up.set(gives_up == InItsRun);
                    let runs = program.runs();
                    if gives_up == Outside {
                        node.give_up(3);
                        assert_eq!(engine.let_go_of_link(NonNull::from(&node)), Ok(()));
                        assert_eq!(program.runs(), runs, "CONTROL: no run came");
                    } else {
                        let _ = engine.link_again(NonNull::from(&node));
                        for _ in 0..100 {
                            if program.runs() > runs {
                                break;
                            }
                            world.steps();
                        }
                        assert!(program.runs() > runs, "{case:?}: its run came");
                    }
                    let stands = gives_up == Never;
                    let left = program.waits.borrow().len();
                    assert_eq!((left, lost()), (3, if stands { 0 } else { 3 }), "{case:?}");
                    if !stands {
                        assert_eq!(
                            engine.link_again(NonNull::from(&node)),
                            Err(AfterRefused::Over)
                        );
                    }
                    sim.give_room(STAND_IN_AT);
                    if stands {
                        sim.steps_until(engine, 0, "every put to end", || {
                            program.waits.borrow().is_empty()
                        });
                    }
                    sim.rest(engine);
                    let mut all = of[..went].to_vec();
                    if stands {
                        all.extend_from_slice(&of[went..went + 3]);
                    }
                    assert!(world.heard() == all, "{case:?}");
                    assert_eq!(lost(), if stands { 0 } else { 3 }, "{case:?}: once each");
                }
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

/// A put left to the nodes that is made in a node's run goes to the links no node stands for, as one
/// made outside it does, and to the run's own once the run let go of its node. The CONTROL is what the
/// run puts for its link, which goes nowhere else. Turned red by a put left to the nodes taken for one of
/// the run's own, which the other links never have.
#[cfg(feature = "listen")]
#[test]
fn a_put_left_to_the_nodes_in_a_run_goes_to_the_other_links() {
    each_seed(|seed| {
        for door in DOORS {
            for lets_go in [false, true] {
                let two = Two::new(seed, door, CongestionControl::Block);
                let (sim, engine) = (&two.sim, &two.engine);
                let program = Beside::on(engine, two.publisher);
                let node = program.node();
                let _closes = Closes(engine);
                // SAFETY: both stand until the session is closed.
                assert_eq!(
                    unsafe { program.stands(engine, two.rows[0], &node) },
                    Ok(())
                );
                program.waits.borrow_mut().push_back(b"own".to_vec());
                program.leaves.replace(Some(b"left".to_vec()));
                program.lets_go.set(lets_go);
                engine.release_query(two.rows[0]);
                sim.rest(engine);
                assert_eq!(program.told.borrow().len(), 1, "CONTROL: it ran");
                let mut own = vec![b"own".to_vec()];
                own.extend(lets_go.then(|| b"left".to_vec()));
                assert!(
                    two.heard() == [own, vec![b"left".to_vec()]],
                    "{door:?} {lets_go}"
                );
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
        // How many replies fill the link and what the session holds for it, which the first pass finds
        // by the one refused past them. The second makes no more: where a reply waits in its call, that
        // one would take the time the answers held are to wait out short of the lease.
        let mut fills = 1000;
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
            while made < fills {
                let parts = wz_session_core::query_sink::AnswerParts::keyed(HISTORY, &[0x5a; 512]);
                let from = wz_session_core::query_sink::ReplyFrom::default();
                let reply = engine.reply_query(two.rows[0], HISTORY, &(&parts).into(), from);
                if reply.is_err() {
                    break;
                }
                made += 1;
            }
            assert!(made < 1000, "CONTROL: the link is full");
            fills = made;
            if !stands {
                assert_eq!(engine.let_go_of_link(NonNull::from(&node)), Ok(()));
            }
            // Short of that lease.
            sim.steps_with_time(engine, 100, "more than the wait", || {
                sim.clock().now_us() - from_us > wait_us + wait_us / 2
            });
            // Where a send of the program's waits in its call, so did the reply, and it was refused to its
            // caller: the link owes none (`Session::send_reply`).
            let ends = !stands && !cfg!(any(wz_in_place, wz_plans));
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

/// A reply made in the callback of another query waits for no room on a link a node stands for: it is
/// refused at once, and the link is read on, whose room the node's runs wait for. The CONTROL is the same
/// callback on a link no node stands for, which waits. Turned red by a wait that asks nothing of the
/// nodes (`Session::reply_waits`).
#[cfg(wz_replies_wait)]
#[test]
fn a_callbacks_reply_waits_for_no_room_beside_a_node_of_its_link() {
    use crate::tests::queryable::{declare, reply_own};
    /// More than the session holds of replies this long.
    const MADE: usize = 12;
    each_seed(|seed| {
        for stands in [true, false] {
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            // No callback of a step of the program's waits for room.
            sim.reads_for_itself(true);
            let publisher = Publisher::on(engine, Door::Plain, CongestionControl::Drop);
            let program = Beside::on(engine, publisher);
            let node = program.node();
            let _closes = Closes(engine);
            let row = asked_row(sim, engine, &world.kept);
            let told: std::sync::Arc<std::sync::Mutex<Vec<bool>>> = Default::default();
            let into = told.clone();
            declare(engine, "demo/many", move |engine, query, row| {
                for _ in 0..MADE {
                    let went = reply_own(engine, query, row, &[0x5a; 3_500]).is_ok();
                    into.lock().unwrap().push(went);
                }
            });
            sim.steps_until(engine, 0, "the router to see both queryables", || {
                world.router.seen(|seen| seen.declares) >= 2
            });
            sim.rest(engine);
            if stands {
                // SAFETY: both stand until the session is closed.
                assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
            }
            sim.withhold_room(STAND_IN_AT);
            let waited = std::rc::Rc::new(Cell::new(false));
            let waits = waited.clone();
            sim.beside_withheld_room(move || {
                waits.set(true);
                crate::tests::sim::room_again(STAND_IN_AT);
            });
            world.router.send(Command::Query(6, "demo/many"));
            sim.steps_until(engine, 0, "the callback to return", || {
                told.lock().unwrap().len() == MADE
            });
            let whole = told.lock().unwrap().iter().all(|went| *went);
            let of = format!("stands {stands}, seed {seed:#x}");
            assert_eq!((waited.get(), whole), (!stands, !stands), "{of}");
            program.lets_go.set(true);
            engine.release_query(row);
            sim.give_room(STAND_IN_AT);
            sim.rest(engine);
            assert_eq!(engine.faces_up(), 1, "{of}");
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

/// A put its program numbered before those it keeps for a link goes there by itself, though the link's
/// node stands as it is made, and one from that number on is sent there by the node's run alone; those
/// of another program through the same publisher all go there. Turned red by a put that passes over
/// because a node stands, which no one sends the link, or by one sent by itself and by the run.
#[test]
fn a_put_goes_to_the_link_itself_before_the_number_its_node_says() {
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
            node.pass_from(3);
            let _closes = Closes(engine);
            let row = asked_row(sim, engine, &world.kept);
            // SAFETY: both stand until the session is closed.
            assert_eq!(unsafe { program.stands(engine, row, &node) }, Ok(()));
            let (mut heard, mut kept) = (Vec::new(), Vec::new());
            for number in 1..=5 {
                let payload = [number as u8; 9];
                assert!(publisher.left(number).put(engine, &payload).is_ok());
                let to = if number < 3 { &mut heard } else { &mut kept };
                to.push(payload.to_vec());
                let other = Publisher {
                    left: LeftPut::of(core::ptr::null(), number),
                    ..publisher
                };
                assert!(other.put(engine, b"another").is_ok());
                heard.push(b"another".to_vec());
                sim.rest(engine);
                assert!(world.heard() == heard, "{door:?} {number}");
            }
            program.waits.borrow_mut().extend(kept.iter().cloned());
            program.lets_go.set(true);
            engine.release_query(row);
            sim.rest(engine);
            heard.append(&mut kept);
            assert!(world.heard() == heard, "{door:?}: each once");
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
            let told = [0, 1].map(|number| {
                let two = Two::new(seed, door, CongestionControl::Block);
                let (sim, engine) = (&two.sim, &two.engine);
                let publisher = two.publisher.left(number);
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

/// In the one-lock form a droppable put that finds the session held by a send on one face is dropped on
/// that face and kept for the others: one left to the nodes is kept for no link a node keeps it for, which
/// that node's run sends it, once and behind what it kept before. Held on that link itself the put is dropped on
/// none, and its caller told so. The CONTROL is what the other link hears. Turned red by a put handed to
/// the next holder of the session that names no link nodes stand for (`Session::dropped_leg`), which
/// goes there ahead of what it follows and again in the run.
#[cfg(all(feature = "listen", feature = "std", wz_one_lock))]
#[test]
fn a_put_handed_to_the_sessions_next_holder_passes_over_the_link_a_node_stands_for() {
    each_seed(|seed| {
        for door in DOORS {
            // The place of the face a send holds the session on: the node's link, and the other.
            for held in [0, 1] {
                let two = Two::new(seed, door, CongestionControl::Drop);
                let (sim, engine) = (&two.sim, &two.engine);
                let program = Beside::on(engine, two.publisher);
                let node = program.node();
                let _closes = Closes(engine);
                // SAFETY: both stand until the session is closed.
                assert_eq!(
                    unsafe { program.stands(engine, two.rows[0], &node) },
                    Ok(())
                );
                program.put_beside(engine, b"first");
                sim.rest(engine);
                let publisher = two.publisher.left(1);
                let mut told = None;
                // The put only tries the session it finds held, so the holder's own thread makes it.
                engine.holding_as_a_send_on(held, || {
                    told = Some(publisher.put(engine, b"handed"));
                });
                let is_kept = held == 0;
                assert_eq!(
                    told,
                    Some(if is_kept {
                        Ok(0)
                    } else {
                        Err(FanoutError::HeldConduit)
                    }),
                    "{door:?}, held on {held}"
                );
                #[cfg(feature = "transport-stats")]
                assert_eq!(
                    engine.transport_stats().tx.n_dropped,
                    usize::from(!is_kept),
                    "counted where a link it goes to was held"
                );
                program.waits.borrow_mut().push_back(b"handed".to_vec());
                program.put_beside(engine, b"last");
                sim.rest(engine);
                let all = [b"first".to_vec(), b"handed".to_vec(), b"last".to_vec()];
                let mut others = all.to_vec();
                if !is_kept {
                    others.remove(1);
                }
                assert!(
                    two.heard() == [vec![], others.clone()],
                    "{door:?}, held on {held}: {:?}",
                    two.heard()
                );
                program.lets_go.set(true);
                engine.release_query(two.rows[0]);
                sim.rest(engine);
                assert!(
                    two.heard() == [all.to_vec(), others],
                    "{door:?}, held on {held}: {:?}",
                    two.heard()
                );
            }
        }
    });
}
