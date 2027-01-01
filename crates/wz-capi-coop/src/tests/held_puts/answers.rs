// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program answers in the runs it asks for its link's room by (`Awaited::Room`): a reply longer
//! than any room its link has goes on from the fragment that found none, sent once however often it is
//! made, and holds its link for as long as its program comes back with it and no longer.

use wz_session_core::query_sink::{AnswerParts, ReplyError, ReplyFrom};

use super::super::queryable::heard_of;
use super::super::sim::SESSION_HOST;
use super::*;

/// The room the link's peer has at most: less than any of the long replies takes.
const WINDOW: usize = 1_000;

/// As many refusals as a program asks for another run behind ([`Answers::link`]).
const RUNS_TOLD: usize = 32;

/// A program that answers one query with `values`, oldest first, in the runs of a node that waits for
/// its link's room, and lets go of the query behind the last.
struct Answers {
    session: crate::engine::EngineHandle<IpEngine>,
    row: Cell<Option<QueryRow>>,
    values: RefCell<VecDeque<Vec<u8>>>,
    /// The replies refused for want of room.
    refused: Cell<usize>,
    /// Asks for the room again where a reply is refused.
    asks: Cell<bool>,
    /// Puts something that may be dropped behind each refusal, on the reader, which waits for no room.
    puts: Cell<bool>,
    node: Cell<*const AfterAnswer>,
    /// The node for a link that is asked to run behind each refusal, null for none.
    link: Cell<*const wz_capi_port::AfterLink>,
    /// How many of its runs are under way, one in another, and the most that ever were.
    runs: Cell<(usize, usize)>,
}

impl Answers {
    fn of(engine: &EngineHold<IpEngine>, values: impl IntoIterator<Item = Vec<u8>>) -> Self {
        Self {
            session: EngineHold::downgrade(engine),
            row: Cell::new(None),
            values: RefCell::new(values.into_iter().collect()),
            refused: Cell::new(0),
            asks: Cell::new(true),
            puts: Cell::new(false),
            node: Cell::new(core::ptr::null()),
            link: Cell::new(core::ptr::null()),
            runs: Cell::new((0, 0)),
        }
    }

    /// The node that runs it.
    fn node(&self) -> AfterAnswer {
        let context = core::ptr::from_ref(self).cast_mut().cast();
        AfterAnswer::awaiting(Self::run, context, Awaited::Room)
    }

    /// Have `node` run once the link of the query `row` names was looked at.
    ///
    /// # Safety
    /// The node is this program's, and both outlive the session.
    unsafe fn answers(&self, engine: &EngineHold<IpEngine>, row: QueryRow, node: &AfterAnswer) {
        self.node.set(node);
        self.row.set(Some(row));
        // SAFETY: the caller's.
        let kept = unsafe { engine.after_answer(row, NonNull::from(node)) };
        assert_eq!(kept, Ok(()));
    }

    unsafe extern "C" fn run(context: *mut c_void) {
        // SAFETY: the program of a test, which outlives its session, as its node does.
        let this = unsafe { &*context.cast::<Self>() };
        let (Some(engine), Some(row)) = (this.session.upgrade(), this.row.get()) else {
            return;
        };
        loop {
            let Some(next) = this.values.borrow().front().cloned() else {
                break;
            };
            let parts = AnswerParts::keyed(HISTORY, &next);
            match engine.reply_query(row, HISTORY, &(&parts).into(), ReplyFrom::default()) {
                Ok(()) => {
                    this.values.borrow_mut().pop_front();
                }
                Err(refused) => {
                    assert_eq!(refused, ReplyError::NoRoom);
                    this.refused.set(this.refused.get() + 1);
                    if this.asks.get() {
                        // SAFETY: as in `Self::answers`.
                        let node = unsafe { &*this.node.get() };
                        // SAFETY: the same.
                        unsafe { this.answers(&engine, row, node) };
                    }
                    if this.puts.get() {
                        put_beside(&engine, b"beside");
                    }
                    // A run that brings itself without an end is told by its count, not by its stack.
                    if let Some(link) = NonNull::new(this.link.get().cast_mut()) {
                        if this.refused.get() < RUNS_TOLD {
                            let (within, most) = this.runs.get();
                            this.runs.set((within + 1, most.max(within + 1)));
                            assert_eq!(engine.link_again(link), Ok(()));
                            this.runs.set((within, this.runs.get().1));
                        }
                    }
                    return;
                }
            }
        }
        this.row.set(None);
        engine.release_query(row);
    }

    fn is_over(&self) -> bool {
        self.values.borrow().is_empty()
    }
}

/// What the replies to the query `rid` carried to the router, in the order they came.
fn told(world: &Dialled, rid: u32) -> Vec<Vec<u8>> {
    world.router.seen(|seen| {
        let mine = seen.replies.iter().filter(|(id, _)| *id == rid);
        mine.map(|(_, payload)| payload.clone()).collect()
    })
}

/// That the query `rid` was told `want`, each value once and in its order, named by its first byte and
/// its length where not.
fn assert_told(world: &Dialled, rid: u32, want: &[Vec<u8>], of: &str) {
    let shape = |values: &[Vec<u8>]| -> Vec<_> {
        let shapes = values.iter();
        shapes.map(|v| (v.first().copied(), v.len())).collect()
    };
    let told = told(world, rid);
    assert!(
        told == want,
        "{of}: {:?} for {:?}, closed {}, at {} us, puts {}",
        shape(&told),
        shape(want),
        SessionDrive::is_closed(&*world.engine),
        world.sim.clock().now_us(),
        world.heard().len(),
    );
}

/// The bytes the session wrote its link since the world began to record them.
fn written(sim: &Sim) -> usize {
    sim.recorded_writes().iter().map(Vec::len).sum()
}

/// Whether the reply `program` was refused last is begun: its link keeps the chain of it. Any refusal
/// where the build counts nothing lost, which is all it tells apart.
fn begun(engine: &EngineHold<IpEngine>, program: &Answers) -> bool {
    #[cfg(feature = "link-facts")]
    let kept = engine.keeps_an_answer();
    #[cfg(not(feature = "link-facts"))]
    let kept = {
        let _ = engine;
        true
    };
    program.refused.get() >= 1 && kept
}

/// How many messages the session counts lost on its links.
#[cfg(feature = "link-facts")]
fn lost(world: &Dialled) -> u64 {
    wz_capi_port::SessionApi::session_link_counts(&*world.engine).messages_lost_this_life
}

/// A put of `payload` that may be dropped, made beside the answer.
fn put_beside(engine: &EngineHold<IpEngine>, payload: &[u8]) {
    let droppable = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Drop);
    let _ = engine.publish_on_wire_all(LIVE, &WireKey::literal(), payload, &droppable);
}

/// A history of replies each longer than any room its link has reaches its peer whole, in order and
/// written once, though the program makes a reply again at each look and puts something of the same
/// priority behind each refusal. The CONTROL is that the replies were refused more often than there are. Turned red
/// by a reply sent again from its first fragment, which never ends there, or by a put that cuts the
/// chain between two of its fragments.
#[test]
fn a_long_reply_goes_on_from_the_fragment_its_link_stopped_at() {
    each_seed(|seed| {
        for puts in [false, true] {
            let values = payloads(MANY, LONG);
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            let program = Answers::of(engine, values.clone());
            let node = program.node();
            let _closes = Closes(engine);
            let row = links::asked_row(sim, engine, &world.kept);
            let started = sim.clock().now_us();
            sim.record_writes_from(SESSION_HOST);
            sim.bound_streams(WINDOW);
            program.puts.set(puts);
            // SAFETY: both stand until the session is closed.
            unsafe { program.answers(engine, row, &node) };
            sim.steps_until(engine, 0, "every reply to go", || program.is_over());
            sim.rest(engine);
            assert!(program.refused.get() > values.len(), "CONTROL: it filled");
            assert_told(&world, 5, &values, &format!("puts {puts}, seed {seed:#x}"));
            assert_eq!(heard_of(&world.router, 5), (values.len(), 0, 1));
            // A put beside them may be dropped, and is then a loss of its own.
            #[cfg(feature = "link-facts")]
            assert!(puts || lost(&world) == 0, "{} lost", lost(&world));
            let bytes = values.iter().map(Vec::len).sum::<usize>();
            let once = bytes + bytes / 10 + world.heard().len() * 64;
            assert!(written(sim) < once, "{} of {once}", written(sim));
            assert_eq!(sim.clock().now_us(), started, "no wait was made");
        }
    });
}

/// A reply its program does not come back with holds nothing up: the next put goes out whole, and the
/// answer ends with an Err before its Final. The CONTROL is the part of the reply its link took. Turned
/// red by a chain kept for a program that never asked for the room (`Session::reply_behind_owed`), or
/// for one whose run made no reply (`Session::answer_left`).
#[test]
fn a_long_reply_not_made_again_leaves_its_link_to_the_others() {
    each_seed(|seed| {
        for asks in [false, true] {
            let world = Dialled::new(seed);
            let (sim, engine) = (&world.sim, &world.engine);
            let program = Answers::of(engine, payloads(MANY, LONG));
            let node = program.node();
            let _closes = Closes(engine);
            let row = links::asked_row(sim, engine, &world.kept);
            let started = sim.clock().now_us();
            sim.bound_streams(WINDOW);
            program.asks.set(asks);
            // SAFETY: both stand until the session is closed.
            unsafe { program.answers(engine, row, &node) };
            sim.steps_until(engine, 0, "a reply to be refused", || {
                if asks {
                    begun(engine, &program)
                } else {
                    program.refused.get() >= 1
                }
            });
            // The run to come makes no reply, and the query stays the program's.
            program.row.set(None);
            sim.rest(engine);
            let went = told(&world, 5);
            assert!(!program.is_over(), "CONTROL: a reply is left");
            assert_told(&world, 5, &payloads(went.len() as u8, LONG), "whole");
            let put = Program::holding(engine, [], CongestionControl::Block);
            assert!((put.put)(b"other").is_ok());
            sim.rest(engine);
            assert_eq!(world.heard(), [b"other"], "asks {asks}, seed {seed:#x}");
            #[cfg(feature = "link-facts")]
            assert_eq!(
                lost(&world),
                0,
                "while its answer goes on it may be made again, {asks}"
            );
            assert_eq!(sim.clock().now_us(), started, "no wait was made");
            engine.release_query(row);
            sim.rest(engine);
            assert_eq!(heard_of(&world.router, 5), (went.len(), 1, 1));
            #[cfg(feature = "link-facts")]
            assert_eq!(lost(&world), 1, "the reply made no more, {asks}");
        }
    });
}

/// A program that comes back with another reply than the one it was refused, as long as that, has it sent
/// whole, with no byte of the first in it, and the next after it. The first is lost, though its program
/// was told so and its link had begun it, and counts as one once the answer ends. Turned red by a chain
/// gone on with by the length of what comes back, or by the query it answers, alone
/// (`PlaceState::resume_chain`), and by a reply counted for its chain and for its refusal both.
#[test]
fn another_reply_than_the_refused_one_is_sent_as_its_own() {
    each_seed(|seed| {
        let world = Dialled::new(seed);
        let (sim, engine) = (&world.sim, &world.engine);
        let program = Answers::of(engine, payloads(MANY, LONG));
        let node = program.node();
        let _closes = Closes(engine);
        let row = links::asked_row(sim, engine, &world.kept);
        sim.bound_streams(WINDOW);
        // SAFETY: both stand until the session is closed.
        unsafe { program.answers(engine, row, &node) };
        sim.steps_until(engine, 0, "a reply to be refused", || {
            begun(engine, &program)
        });
        #[cfg(feature = "link-facts")]
        assert_eq!(lost(&world), 0, "it may be made again still");
        let went = payloads(MANY, LONG).len() - program.values.borrow().len();
        let others = [vec![0xee; LONG], vec![0xef; LONG]];
        *program.values.borrow_mut() = others.iter().cloned().collect();
        sim.steps_until(engine, 0, "the others to go", || program.is_over());
        sim.rest(engine);
        let mut want = payloads(went as u8, LONG);
        want.extend(others);
        assert_told(&world, 5, &want, &format!("seed {seed:#x}"));
        #[cfg(feature = "link-facts")]
        assert_eq!(lost(&world), 1, "the refused one, made no more");
    });
}

/// What else the link is owed while it keeps a part of a reply waits for that reply and not for good: a
/// reply to another query held behind it, and a declaration made meanwhile, both of which its peer has
/// once the program came back, with no wait of the clock's. Turned red by a room said only once
/// everything the link was owed before left (`Session::keeps_answer_asked`), or by a reply made again
/// behind a declaration the link is owed (`Session::answer_goes_on`, `Session::write_leg_on`).
#[test]
fn what_waits_behind_a_part_of_a_reply_goes_once_that_went() {
    each_seed(|seed| {
        let world = Dialled::new(seed);
        let (sim, engine) = (&world.sim, &world.engine);
        declare(engine, "demo/short", |engine, _query, row| {
            let parts = AnswerParts::keyed("demo/short", b"short");
            let from = ReplyFrom::default();
            let told = engine.reply_query(row, "demo/short", &(&parts).into(), from);
            assert_eq!(told, Ok(()), "sent or held");
        });
        let values = payloads(MANY, LONG);
        let program = Answers::of(engine, values.clone());
        let node = program.node();
        let _closes = Closes(engine);
        let row = links::asked_row(sim, engine, &world.kept);
        let started = sim.clock().now_us();
        sim.bound_streams(WINDOW);
        // SAFETY: both stand until the session is closed.
        unsafe { program.answers(engine, row, &node) };
        sim.steps_until(engine, 0, "a reply to be refused", || {
            program.refused.get() >= 1
        });
        let declared = world.router.seen(|seen| seen.queryables.len());
        world.router.send(Command::Query(6, "demo/short"));
        declare(engine, "demo/late", |_, _, _| {});
        sim.steps_until(engine, 0, "every reply to go", || program.is_over());
        sim.rest(engine);
        assert_told(&world, 5, &values, &format!("seed {seed:#x}"));
        assert_eq!(heard_of(&world.router, 5), (values.len(), 0, 1));
        assert_eq!(told(&world, 6), [b"short"]);
        assert_eq!(heard_of(&world.router, 6), (1, 0, 1));
        let now = world.router.seen(|seen| seen.queryables.len());
        assert_eq!(now, declared + 1, "the declaration made meanwhile");
        #[cfg(feature = "link-facts")]
        assert_eq!(lost(&world), 0);
        assert_eq!(sim.clock().now_us(), started, "no wait was made");
    });
}

/// A run that goes on with an answer and finds no room asks, as the last of it, for the run of a node that
/// stands for the link, which is due: that is made, and no run of the answer inside the one that asked. The
/// CONTROLS are that the other run was made and a reply was refused. Turned red by an ask that looks at the links
/// again inside the run a look brought (`Session::link_again`): each brings the other, on one stack, for
/// as long as the link is full.
#[test]
fn a_run_of_an_answer_that_asks_for_another_brings_none_of_its_own() {
    unsafe extern "C" fn counts(context: *mut c_void) {
        // SAFETY: the counter of the test, which outlives the session.
        let ran = unsafe { &*context.cast::<Cell<usize>>() };
        ran.set(ran.get() + 1);
    }
    each_seed(|seed| {
        let world = Dialled::new(seed);
        let (sim, engine) = (&world.sim, &world.engine);
        let values = payloads(MANY, LONG);
        let program = Answers::of(engine, values.clone());
        let node = program.node();
        let ran = Cell::new(0_usize);
        let context = core::ptr::from_ref(&ran).cast_mut().cast();
        let link = wz_capi_port::AfterLink::new(counts, context, Awaited::Over);
        link.pass_from(1);
        let _closes = Closes(engine);
        let row = links::asked_row(sim, engine, &world.kept);
        let filter = engine
            .declare_write_filter(
                wz_capi_port::FilterPlane::Subscribers,
                LIVE,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        // SAFETY: the node stands until the session is closed.
        let kept = unsafe { engine.after_answer_link(row, NonNull::from(&link), filter) };
        assert_eq!(kept, Ok(()));
        program.link.set(&link);
        sim.bound_streams(WINDOW);
        // SAFETY: both stand until the session is closed.
        unsafe { program.answers(engine, row, &node) };
        sim.steps_until(engine, 0, "every reply to go", || program.is_over());
        sim.rest(engine);
        assert_told(&world, 5, &values, &format!("seed {seed:#x}"));
        assert!(program.refused.get() >= 1, "CONTROL: the link filled");
        assert!(ran.get() >= 1, "CONTROL: the other run");
        assert_eq!(program.runs.get(), (0, 1), "seed {seed:#x}: one in another");
    });
}

/// Two answers that wait for the room of one link, of whose program the first to go on has another
/// thread ask for a run of the node that stands for the link, as a put of its own does.
#[cfg(all(feature = "threads", feature = "model"))]
struct TwoWait {
    session: crate::engine::EngineHandle<IpEngine>,
    link: *const wz_capi_port::AfterLink,
    /// The answers that went on, on whichever thread.
    went_on: std::sync::atomic::AtomicUsize,
    /// How many had, as that thread's call came back.
    beside: Cell<Option<usize>>,
}

#[cfg(all(feature = "threads", feature = "model"))]
impl TwoWait {
    unsafe extern "C" fn goes_on(context: *mut c_void) {
        use std::sync::atomic::Ordering;
        // SAFETY: the program of the test below, which outlives its session.
        let this = unsafe { &*context.cast::<Self>() };
        if this.went_on.fetch_add(1, Ordering::SeqCst) != 0 {
            return;
        }
        let Some(engine) = this.session.upgrade() else {
            return;
        };
        let link = this.link.expose_provenance();
        let engine = &*engine;
        let asked = wz_host_sync::model::scope(|threads| {
            let put = threads.spawn(move || {
                let link = core::ptr::with_exposed_provenance_mut(link);
                engine.link_again(NonNull::new(link).expect("the node"))
            });
            put.join()
        });
        assert_eq!(asked, Ok(()));
        this.beside.set(Some(this.went_on.load(Ordering::SeqCst)));
    }
}

/// A thread of the program's that puts while a thread reads the session goes on with no answer, though
/// the room one waits for was found and nobody ran it yet: the reader that found it does, in the read
/// it is in. The CONTROL is that both had room by one look. Turned red by a put that takes the answers
/// other readers have ready, which it sends for as long as the peers ask.
#[cfg(all(feature = "threads", feature = "model"))]
#[test]
fn a_put_beside_the_reader_goes_on_with_no_answer() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_test_support::seeds::SEEDS;

    // The world of each run is the one its session is dialled in.
    super::super::sim::every_schedule(|_| {
        let world = Dialled::new(SEEDS[0]);
        let (sim, engine) = (&world.sim, &world.engine);
        let link = wz_capi_port::AfterLink::new(nothing, core::ptr::null_mut(), Awaited::Over);
        link.pass_from(1);
        let program = TwoWait {
            session: EngineHold::downgrade(engine),
            link: &link,
            went_on: AtomicUsize::new(0),
            beside: Cell::new(None),
        };
        let context = core::ptr::from_ref(&program).cast_mut().cast();
        let nodes =
            [(); 2].map(|()| AfterAnswer::awaiting(TwoWait::goes_on, context, Awaited::Room));
        let _closes = Closes(engine);
        let first = links::asked_row(sim, engine, &world.kept);
        world.router.send(Command::Query(6, HISTORY));
        let second = links::asked_row(sim, engine, &world.kept);
        let filter = engine
            .declare_write_filter(
                wz_capi_port::FilterPlane::Subscribers,
                LIVE,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        // SAFETY: the nodes stand until the session is closed.
        let kept = unsafe { engine.after_answer_link(first, NonNull::from(&link), filter) };
        assert_eq!(kept, Ok(()));
        // Let go of before the session is closed, which waits for its read task.
        let _reads = engine.stands_for_the_reader();
        for (node, row) in nodes.iter().zip([first, second]) {
            // SAFETY: as above.
            assert_eq!(
                unsafe { engine.after_answer(row, NonNull::from(node)) },
                Ok(())
            );
        }
        assert_eq!(program.went_on.load(Ordering::SeqCst), 0, "not looked at");
        let _ = SessionDrive::read(&**engine, false);
        assert_eq!(
            program.went_on.load(Ordering::SeqCst),
            2,
            "CONTROL: one look"
        );
        assert_eq!(program.beside.get(), Some(1), "the put went on with one");
    });
}

#[cfg(all(feature = "threads", feature = "model"))]
unsafe extern "C" fn nothing(_: *mut c_void) {}
