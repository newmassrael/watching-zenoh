// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put of a session the library drives, on a group the program's own stack carries, while that
//! stack answers each datagram with a would-block: it waits as a put on a link does, for its own
//! wait and with nothing of the group held, whatever the stack does. The stack is the test's, its
//! room counted in datagrams, and the clock the simulated world's: a wait is read to the
//! microsecond.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use wz_capi_port::{FanoutError, SessionDrive, WireKey};
use wz_runtime_coop::session_drive::LOOK_US;
use wz_runtime_coop::session_runtime::LinksEntropy;
use wz_runtime_coop::ClockSource;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;

use super::{CLOSE_WAIT, DROP_WAIT};

// What another thread than the program's sends past what the group's link holds.
#[cfg(all(
    feature = "listen",
    feature = "link-facts",
    feature = "liveliness",
    feature = "query",
    feature = "queryable",
    any(feature = "threads", feature = "multicast-beside-unicast")
))]
mod held;

// The same over the system's sockets and the program's stack at once.
#[cfg(all(
    feature = "link-settings",
    feature = "listen",
    feature = "liveliness",
    wz_held_waits
))]
mod two_stacks;

use crate::tests::group_stack::{member_config, GROUP};
#[cfg(wz_held_waits)]
use crate::tests::sim::beside_the_next_withheld_room;
use crate::tests::sim::{each_seed, SeededEntropy, SetClock, Sim};
use crate::tests::{app_links, client_config, AppLinks, Stated};
use crate::{CoopLinks, EngineHold};

type Links = AppLinks<SeededEntropy>;
type EngineOver<L> = crate::Session<L, SetClock>;

/// The stacks a member's session runs over, the program's among them.
trait Stacks: CoopLinks + LinksEntropy<Source = SeededEntropy> + Sized + 'static {
    /// The stacks of a session in the world `sim` whose program's is `program`.
    fn over(sim: &Sim, program: SessionTransport) -> Self;
}

impl Stacks for Links {
    fn over(_sim: &Sim, program: SessionTransport) -> Self {
        app_links(program)
    }
}

/// What a put of each class waits for room at most, and what its caller is told once that is spent.
const CLASSES: [(CongestionControl, u64, FanoutError); 2] = [
    (CongestionControl::Drop, DROP_WAIT, FanoutError::HeldConduit),
    (CongestionControl::Block, CLOSE_WAIT, FanoutError::Expired),
];

/// The program's stack: how many more datagrams its group's socket takes, the group's link, and
/// what the socket took.
struct Stack {
    room: Mutex<usize>,
    link: Mutex<Option<LinkHandle>>,
    took: Mutex<Vec<Vec<u8>>>,
    /// How many datagrams it was offered and had no room for.
    refused: AtomicUsize,
}

struct Port(Arc<Stack>);

impl AppPort for Port {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        if kind != AppLinkKind::Group {
            return ProgramOpen::Refused;
        }
        *self.0.link.lock().unwrap() = Some(link);
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        {
            let mut room = self.0.room.lock().unwrap();
            let Some(left) = room.checked_sub(1) else {
                self.0.refused.fetch_add(1, SeqCst);
                return ProgramSend::WouldBlock;
            };
            *room = left;
        }
        self.0.took.lock().unwrap().push(bytes.to_vec());
        ProgramSend::Wrote(bytes.len())
    }

    fn close(&self, _link: LinkHandle) {}
}

/// A member of the world whose group the program's stack carries.
struct Member<L: Stacks = Links> {
    sim: Sim,
    stack: Arc<Stack>,
    transport: TransportHold,
    engine: EngineHold<EngineOver<L>>,
}

/// Have `stack` take every datagram again and say so on `transport`.
fn opens(stack: &Stack, transport: &TransportHold) {
    *stack.room.lock().unwrap() = usize::MAX;
    let link = stack.link.lock().unwrap().expect("the group was joined");
    let _ = transport.event(link, ProgramEvent::Writable);
}

/// What a put of `bytes` of `engine` answers.
fn put_by<L: Stacks>(
    engine: &EngineOver<L>,
    bytes: &[u8],
    congestion: CongestionControl,
) -> Result<usize, FanoutError> {
    engine.publish_on_wire_all(
        "demo/group/full",
        &WireKey::literal(),
        bytes,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    )
}

impl Member {
    fn of(seed: u64) -> Self {
        Self::over(seed, None)
    }

    /// A member whose session the calling thread steps where `thread` reads its word, and the library
    /// drives otherwise.
    fn over(seed: u64, thread: Option<fn() -> usize>) -> Self {
        Self::under(seed, thread, |_, _| {})
    }

    /// [`Self::over`], its limits and its policies changed by `select`.
    fn under(
        seed: u64,
        thread: Option<fn() -> usize>,
        select: impl FnOnce(&mut SessionLimits, &mut SessionPolicy),
    ) -> Self {
        Self::stating(seed, thread, quiets, select)
    }
}

/// Have the group of `config` say little in the time of a scene.
fn quiets(config: &mut Stated) {
    config.groups[0].profile.lease_ms = 180_000;
    config.groups[0].profile.join_interval_ms = 60_000;
}

impl<L: Stacks> Member<L> {
    /// [`Member::of`] over the stacks of `L`.
    #[cfg(wz_held_waits)]
    fn quiet(seed: u64) -> Self {
        Self::stating(seed, None, quiets, |_, _| {})
    }

    /// A member over the stacks of `L`, as [`Member::under`]'s, its config changed by `tune`.
    fn stating(
        seed: u64,
        thread: Option<fn() -> usize>,
        tune: impl FnOnce(&mut Stated),
        select: impl FnOnce(&mut SessionLimits, &mut SessionPolicy),
    ) -> Self {
        let sim = Sim::new(seed);
        // A wait nothing ends spends the world's clock, as a host's does.
        sim.spend_idle_waits();
        let stack = Arc::new(Stack {
            room: Mutex::new(usize::MAX),
            link: Mutex::default(),
            took: Mutex::default(),
            refused: AtomicUsize::new(0),
        });
        let transport =
            AppTransport::over_port(AppLinkTable::new(), Port(Arc::clone(&stack)), thread);
        // The scenes open thousands of sessions, each for a few calls.
        let mut config = member_config(1, GROUP).over_fresh_pages();
        config.tx_queue = TxQueueConf {
            wait_before_drop_us: DROP_WAIT,
            wait_before_close_us: CLOSE_WAIT,
            no_progress_us: None,
            ..client_config().tx_queue
        };
        tune(&mut config);
        let mut policy = crate::engine::resolve_policy(&config);
        select(&mut config.limits, &mut policy);
        let session = SessionTransport::new(transport.clone(), &config.limits);
        let program = match thread {
            Some(word) => session.driven_on(word()),
            None => session,
        };
        let links = L::over(&sim, program);
        let engine =
            EngineOver::<L>::open_stated_under(links, sim.clock(), sim.entropy(), config, policy)
                .expect("the member joins");
        if thread.is_some() {
            engine.driven_by_program();
        }
        sim.opening_passes(|| SessionDrive::step_once(&*engine, 0).expect("the session steps"));
        Self {
            sim,
            stack,
            transport,
            engine,
        }
    }

    /// What a put of `bytes` answers and how long it took.
    fn put(
        &self,
        bytes: &[u8],
        congestion: CongestionControl,
    ) -> (Result<usize, FanoutError>, u64) {
        self.timed(|| put_by(&self.engine, bytes, congestion))
    }

    /// What `call` answers and how long it took.
    fn timed<T>(&self, call: impl FnOnce() -> T) -> (T, u64) {
        let from_us = self.sim.clock().now_us();
        let answered = call();
        (answered, self.sim.clock().now_us() - from_us)
    }

    /// The numbers of the frames and the fragments the stack took from the `from`th datagram on.
    fn numbers(&self, from: usize) -> Vec<u64> {
        let took = self.stack.took.lock().unwrap();
        took.iter()
            .skip(from)
            .filter_map(|bytes| match parse_inbound(bytes) {
                Ok(InboundFrame::Frame { sn, .. } | InboundFrame::Fragment { sn, .. }) => Some(sn),
                _ => None,
            })
            .collect()
    }

    #[cfg(feature = "link-facts")]
    fn lost(&self) -> u64 {
        wz_capi_port::SessionApi::session_link_counts(&*self.engine).messages_lost_this_life
    }
}

/// A put its group's full stack never takes is dropped at the end of its own wait and told, counted
/// once where it may be dropped and not at all where it may not, and the session reads on meanwhile; the put behind it, on a stack that took nothing since,
/// waits for nothing. Once the stack took a put again, one it has no room for waits its whole wait.
/// The CONTROLs are the puts the stack takes at once. Turned red by a put that waits for the
/// stack's room without an end (`Held::send_held`) or with the group's place held, by a wait made
/// again on a stack that rests (`GroupTx::taken`), and by a drop told nobody.
#[test]
fn a_put_the_programs_full_stack_never_takes_ends_with_its_own_wait() {
    for (congestion, wait_us, told) in CLASSES {
        each_seed(|seed| {
            let member = Member::of(seed);
            let took = || member.stack.took.lock().unwrap().len();
            for again in [false, true] {
                let case = format!("{congestion:?}, again: {again}");
                let before = took();
                assert_eq!(
                    member.put(b"room", congestion),
                    (Ok(0), 0),
                    "CONTROL: {case}"
                );
                assert_eq!(took(), before + 1, "CONTROL: {case}");
                #[cfg(feature = "link-facts")]
                let lost = member.lost();
                *member.stack.room.lock().unwrap() = 0;
                let read = Arc::new(AtomicBool::new(false));
                member.engine.takes.found_no_room.set({
                    let (read, session) =
                        (Arc::clone(&read), EngineHold::downgrade(&member.engine));
                    Box::new(move || {
                        let session = session.upgrade().expect("the session that puts");
                        SessionDrive::read(&*session, false).expect("the session reads");
                        read.store(true, SeqCst);
                    })
                });
                let (sent, took_us) = member.put(b"full", congestion);
                assert_eq!(sent, Err(told), "{case}");
                assert!(
                    (wait_us..wait_us + 2 * LOOK_US).contains(&took_us),
                    "{case}: waited {took_us} us"
                );
                assert!(read.load(SeqCst), "{case}: read while the put waited");
                assert_eq!(
                    member.put(b"behind", congestion),
                    (Err(told), 0),
                    "{case}: a stack that rests is waited for once"
                );
                assert_eq!(took(), before + 1, "CONTROL: {case}: the stack took none");
                // One that may not be dropped is its caller's still, and no other link took it.
                #[cfg(feature = "link-facts")]
                {
                    let counted = match congestion {
                        CongestionControl::Drop => 2,
                        _ => 0,
                    };
                    assert_eq!(member.lost() - lost, counted, "{case}");
                }
                opens(&member.stack, &member.transport);
            }
            SessionDrive::close(&*member.engine);
        });
    }
}

/// A blocking put waits `wait_before_close` and no longer for a stack that takes nothing, whatever the
/// session has to say to the group meanwhile: its JOINs, each refused, and what a member that asks
/// again every JOIN's time is answered. CONTROL: the member asked in the wait. Turned red by a wait that
/// a JOIN or an answer of the session's lengthens.
#[cfg(all(
    wz_path_tasks,
    feature = "threads",
    feature = "interest-answer",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn what_the_session_says_lengthens_no_wait_for_the_programs_full_group() {
    use crate::tests::group_stack::source;
    use crate::tests::group_wire::beacon;
    use wz_session_core::frame_encode::encode_frame_with_interest;
    use wz_session_core::interest_build::{build_interest_exact, InterestKinds};

    /// The member that asks.
    const ASKS: u8 = 7;
    const JOIN_MS: u64 = 2_500;
    for limit_us in [500_000, 1_000_000, 2_000_000, 4_000_000, 5_000_000] {
        let member = Member::<Links>::stating(
            0x5eed_0002,
            None,
            |config| {
                config.tx_queue.wait_before_close_us = limit_us;
                config.groups[0].profile.lease_ms = 10_000;
                config.groups[0].profile.join_interval_ms = JOIN_MS;
            },
            |_, _| {},
        );
        let link = member.stack.link.lock().unwrap().expect("the group");
        let hand_in = {
            let transport = member.transport.clone();
            move |datagram: &[u8]| {
                transport
                    .received(link, datagram, Some(&source(ASKS)))
                    .expect("the transport takes the datagram");
            }
        };
        hand_in(&beacon(ASKS));
        SessionDrive::read(&*member.engine, false).expect("the session reads");
        *member.stack.room.lock().unwrap() = 0;
        let asked = std::rc::Rc::new(std::cell::Cell::new(0_u64));
        let _steps = {
            let (engine, clock, asked) = (member.engine.clone(), member.sim.clock(), asked.clone());
            let next_us = std::cell::Cell::new(clock.now_us() + JOIN_MS * 1_000 / 2);
            member.sim.beside_each_turn(move || {
                if clock.now_us() >= next_us.get() {
                    next_us.set(clock.now_us() + JOIN_MS * 1_000);
                    let nth = asked.get();
                    let ask = build_interest_exact(
                        nth + 1,
                        InterestKinds::SUBSCRIBERS,
                        true,
                        false,
                        None,
                    );
                    let ask = ask.expect("an Interest");
                    hand_in(&encode_frame_with_interest(nth, ask, true));
                    asked.set(nth + 1);
                }
                let _ = engine.path_lease_turn(0);
                let _ = engine.read_as_its_own(0);
            })
        };
        let (sent, took_us) = member.put(b"full", CongestionControl::Block);
        assert_eq!(sent, Err(FanoutError::Expired), "{limit_us}");
        assert!(
            (limit_us..limit_us + 2 * LOOK_US).contains(&took_us),
            "{limit_us}: waited {took_us} us"
        );
        assert_eq!(
            asked.get() != 0,
            limit_us > JOIN_MS * 1_000 / 2,
            "CONTROL: {limit_us}"
        );
        SessionDrive::close(&*member.engine);
    }
}

/// A put whose group's stack has room again while it waits leaves then, once and whole, whether it
/// is one datagram or a chain cut at a fragment the stack had no room for, one number after another
/// with none left out, and is counted lost nowhere. The CONTROL is the same put on a stack with room.
/// Turned red by a put that offers its chain again from the first fragment, or by a number spent on
/// a datagram the stack refused.
#[test]
fn a_put_the_programs_stack_takes_within_its_wait_leaves_once_and_whole() {
    /// How long the stack stays full: less than either wait.
    const FULL_US: u64 = 5_000;
    for (congestion, _, _) in CLASSES {
        for (bytes, room) in [(64, 0), (12_000, 0), (12_000, 2)] {
            each_seed(|seed| {
                let case = format!("{congestion:?}, {bytes} bytes, room for {room}");
                let member = Member::of(seed);
                let payload = vec![0x6c; bytes];
                // Behind what the session tells its group as it joins it.
                let from = member.stack.took.lock().unwrap().len();
                assert_eq!(member.put(&payload, congestion).0, Ok(0), "CONTROL: {case}");
                let whole = member.numbers(from).len();
                assert_eq!(whole > 1, bytes > 1_024, "CONTROL: {case}: {whole}");
                #[cfg(feature = "link-facts")]
                let lost = member.lost();
                *member.stack.room.lock().unwrap() = room;
                member.engine.takes.found_no_room.set({
                    let (stack, transport) = (Arc::clone(&member.stack), member.transport.clone());
                    let clock = member.sim.clock();
                    Box::new(move || {
                        clock.advance_us(FULL_US);
                        opens(&stack, &transport);
                    })
                });
                let (sent, took_us) = member.put(&payload, congestion);
                assert_eq!(sent, Ok(0), "{case}");
                assert!(
                    (FULL_US..FULL_US + 2 * LOOK_US).contains(&took_us),
                    "{case}: waited {took_us} us"
                );
                let numbers = member.numbers(from);
                assert_eq!(
                    numbers.len(),
                    2 * whole,
                    "{case}: once and whole: {numbers:?}"
                );
                assert!(
                    numbers.windows(2).all(|pair| pair[1] == pair[0] + 1),
                    "{case}: one number after another: {numbers:?}"
                );
                #[cfg(feature = "link-facts")]
                assert_eq!(member.lost(), lost, "{case}: nothing is lost");
                SessionDrive::close(&*member.engine);
            });
        }
    }
}

/// A put that waits for its group's stack bounds no wait at a look, however long it waits, and is
/// offered to the program no more often for a longer one: the program says when it takes datagrams
/// again, so nothing is looked for meanwhile. The CONTROL is that it waits. Turned red by a sleep
/// that names no room of a program's link (`Session::names_group`), or by a bound of a look on one
/// that does (`LinkRooms::sleep` with no bell).
#[cfg(wz_held_waits)]
#[test]
fn a_put_never_looks_at_the_programs_full_stack_by_the_clock() {
    puts_never_look::<Links>();
}

/// [`a_put_never_looks_at_the_programs_full_stack_by_the_clock`], of a session over `L`.
#[cfg(wz_held_waits)]
fn puts_never_look<L: Stacks>() {
    let waits_of = |congestion, wait_us: u64| {
        let member = Member::<L>::stating(
            3,
            None,
            |config| {
                config.tx_queue.wait_before_drop_us = wait_us;
                config.tx_queue.wait_before_close_us = wait_us;
            },
            |_, _| {},
        );
        *member.stack.room.lock().unwrap() = 0;
        let offers = || member.stack.refused.load(SeqCst);
        let before = offers();
        let _ = member.sim.take_waits();
        let (sent, took_us) = member.put(b"full", congestion);
        assert!(sent.is_err(), "CONTROL: {congestion:?}, {wait_us} us");
        assert!(took_us >= wait_us, "CONTROL: waited {took_us} us");
        let waits = member.sim.take_waits();
        assert!(
            waits.iter().sum::<u64>() >= wait_us && !waits.contains(&LOOK_US),
            "{congestion:?}, {wait_us} us: {waits:?}"
        );
        let offered = offers() - before;
        SessionDrive::close(&*member.engine);
        offered
    };
    for (congestion, _, _) in CLASSES {
        let short = waits_of(congestion, 10 * LOOK_US);
        assert_eq!(waits_of(congestion, 100 * LOOK_US), short, "{congestion:?}");
    }
}

/// A put that waits for its group's stack leaves as the program says it takes datagrams again, at that
/// moment of the wait and with the rest of it unspent. CONTROL: what the program says is said inside
/// the wait. Turned red by a wait the program's word does not end.
#[cfg(wz_held_waits)]
#[test]
fn a_put_leaves_as_the_program_says_its_stack_has_room() {
    puts_leave_as_told::<Links>();
}

/// [`a_put_leaves_as_the_program_says_its_stack_has_room`], of a session over `L`.
#[cfg(wz_held_waits)]
fn puts_leave_as_told<L: Stacks>() {
    /// When in the wait the program says so: less than either wait, and at no whole look of it.
    const SAID_US: u64 = 2 * LOOK_US + LOOK_US / 2;
    for (congestion, _, _) in CLASSES {
        each_seed(|seed| {
            let member = Member::<L>::quiet(seed);
            *member.stack.room.lock().unwrap() = 0;
            let took = || member.stack.took.lock().unwrap().len();
            let before = took();
            let said = Arc::new(AtomicBool::new(false));
            beside_the_next_withheld_room({
                let (stack, transport) = (Arc::clone(&member.stack), member.transport.clone());
                let (clock, said) = (member.sim.clock(), Arc::clone(&said));
                move || {
                    clock.advance_us(SAID_US);
                    opens(&stack, &transport);
                    said.store(true, SeqCst);
                }
            });
            let sent = member.put(b"full", congestion);
            assert!(said.load(SeqCst), "CONTROL: {congestion:?}");
            assert_eq!(sent, (Ok(0), SAID_US), "{congestion:?}");
            assert_eq!(took(), before + 1, "{congestion:?}: once");
            SessionDrive::close(&*member.engine);
        });
    }
}

/// The member that hears the gets: a group that holds none is asked nothing.
#[cfg(all(feature = "query", feature = "queryable", wz_held_waits))]
const HEARS: u8 = 7;

/// A member, its config changed by `tune`, that met one more on its group, whose stack takes nothing from
/// here on.
#[cfg(all(feature = "query", feature = "queryable", wz_held_waits))]
fn met_and_full<L: Stacks>(seed: u64, tune: impl FnOnce(&mut Stated)) -> Member<L> {
    let member = Member::<L>::stating(seed, None, tune, |_, _| {});
    let link = member.stack.link.lock().unwrap().expect("the group joined");
    member
        .transport
        .received(
            link,
            &crate::tests::group_wire::beacon(HEARS),
            Some(&crate::tests::group_stack::source(HEARS)),
        )
        .expect("the transport takes the datagram");
    member.sim.turns_to_rest();
    SessionDrive::read(&*member.engine, false).expect("the session reads");
    *member.stack.room.lock().unwrap() = 0;
    member
}

/// What a get of `engine` asked of its group alone answers.
#[cfg(all(feature = "query", feature = "queryable", wz_held_waits))]
fn get_by<L: Stacks>(
    engine: &EngineOver<L>,
    congestion: CongestionControl,
) -> Result<usize, wz_capi_port::Refusal> {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    let options = crate::tests::get::remote_get().with_congestion_control(congestion);
    engine.issue_get(
        &GetOrder::plain(
            "demo/group/asked",
            &WireKey::literal(),
            GetOf::Query(options.ask()),
        ),
        None,
        ReplyCallback::shared(|_| {}),
    )
}

/// A get that waits for its group's stack waits as a put does
/// ([`a_put_never_looks_at_the_programs_full_stack_by_the_clock`]): no wait of it is bounded at a look,
/// and it is offered to the program no more often for a longer one. The CONTROL is that it waits. Turned
/// red by a rest that names no room (`Session::rest_for_group`).
#[cfg(all(feature = "query", feature = "queryable", wz_held_waits))]
#[test]
fn a_get_never_looks_at_the_programs_full_stack_by_the_clock() {
    gets_never_look::<Links>();
}

/// [`a_get_never_looks_at_the_programs_full_stack_by_the_clock`], of a session over `L`.
#[cfg(all(feature = "query", feature = "queryable", wz_held_waits))]
fn gets_never_look<L: Stacks>() {
    let offers_of = |congestion, wait_us: u64| {
        let member = met_and_full::<L>(3, |config| {
            config.tx_queue.wait_before_drop_us = wait_us;
            config.tx_queue.wait_before_close_us = wait_us;
        });
        let offers = || member.stack.refused.load(SeqCst);
        let before = offers();
        let _ = member.sim.take_waits();
        let (issued, took_us) = member.timed(|| get_by(&member.engine, congestion));
        assert_eq!(
            issued,
            Err(wz_capi_port::Refusal::Unavailable),
            "CONTROL: {congestion:?}, {wait_us} us"
        );
        assert!(took_us >= wait_us, "CONTROL: waited {took_us} us");
        let waits = member.sim.take_waits();
        assert!(
            waits.iter().sum::<u64>() >= wait_us && !waits.contains(&LOOK_US),
            "{congestion:?}, {wait_us} us: {waits:?}"
        );
        let offered = offers() - before;
        SessionDrive::close(&*member.engine);
        offered
    };
    for (congestion, _, _) in CLASSES {
        let short = offers_of(congestion, 10 * LOOK_US);
        assert_eq!(
            offers_of(congestion, 100 * LOOK_US),
            short,
            "{congestion:?}"
        );
    }
}

/// A get that waits for its group's stack leaves as the program says it takes datagrams again, at that
/// moment of the wait. CONTROL: what the program says is said inside the wait. Turned red by a rest the
/// program's word does not end (`Session::rest_for_group`).
#[cfg(all(feature = "query", feature = "queryable", wz_held_waits))]
#[test]
fn a_get_leaves_as_the_program_says_its_stack_has_room() {
    gets_leave_as_told::<Links>();
}

/// [`a_get_leaves_as_the_program_says_its_stack_has_room`], of a session over `L`.
#[cfg(all(feature = "query", feature = "queryable", wz_held_waits))]
fn gets_leave_as_told<L: Stacks>() {
    /// When in the wait the program says so: less than either wait, and at no whole look of it.
    const SAID_US: u64 = 2 * LOOK_US + LOOK_US / 2;
    for (congestion, _, _) in CLASSES {
        each_seed(|seed| {
            let member = met_and_full::<L>(seed, |_| {});
            let took = || member.stack.took.lock().unwrap().len();
            let before = took();
            let said = Arc::new(AtomicBool::new(false));
            beside_the_next_withheld_room({
                let (stack, transport) = (Arc::clone(&member.stack), member.transport.clone());
                let (clock, said) = (member.sim.clock(), Arc::clone(&said));
                move || {
                    clock.advance_us(SAID_US);
                    opens(&stack, &transport);
                    said.store(true, SeqCst);
                }
            });
            let issued = member.timed(|| get_by(&member.engine, congestion));
            assert!(said.load(SeqCst), "CONTROL: {congestion:?}");
            assert_eq!(issued, (Ok(1), SAID_US), "{congestion:?}");
            assert_eq!(took(), before + 1, "{congestion:?}: once");
            SessionDrive::close(&*member.engine);
        });
    }
}

/// A session its program steps waits for nothing on its group: a put the full stack does not take
/// is told at once, whichever its class, and counted where it may be dropped: one that may not is its
/// program's to make again, and no link took it. The CONTROL is the same put on a stack with room.
/// Turned red by a put of such a session that waits for the room only the program's own next call can
/// make, or by one no link took that is counted though it may not be dropped.
#[test]
fn a_put_of_a_stepped_session_waits_for_no_room_on_its_group() {
    for (congestion, told, counted) in [
        (CongestionControl::Drop, FanoutError::HeldConduit, 1),
        (CongestionControl::Block, FanoutError::NoRoom, 0),
    ] {
        each_seed(|seed| {
            let member = Member::of(seed);
            member.engine.driven_by_program();
            assert_eq!(member.put(b"room", congestion), (Ok(0), 0), "CONTROL");
            #[cfg(feature = "link-facts")]
            let lost = member.lost();
            *member.stack.room.lock().unwrap() = 0;
            assert_eq!(
                member.put(b"full", congestion),
                (Err(told), 0),
                "{congestion:?}"
            );
            #[cfg(feature = "link-facts")]
            assert_eq!(member.lost() - lost, counted, "{congestion:?}: counted");
            #[cfg(not(feature = "link-facts"))]
            let _ = counted;
            SessionDrive::close(&*member.engine);
        });
    }
}

/// A session the library drives closes while its group's stack takes nothing, whether nothing of it
/// waits or a put does: the close waits for no room of the stack, and the put, whose wait it cuts
/// short, is not told that it left. The CONTROL is that the stack took nothing of either. Turned red
/// by a close whose last word waits for the stack, or by a put that waits with the group's place held.
#[test]
fn a_close_waits_for_no_room_on_the_programs_full_group() {
    each_seed(|seed| {
        let member = Member::of(seed);
        *member.stack.room.lock().unwrap() = 0;
        let took = member.stack.took.lock().unwrap().len();
        let ((), took_us) = member.timed(|| SessionDrive::close(&*member.engine));
        assert_eq!(took_us, 0, "a close with nothing sent waited");
        assert_eq!(member.stack.took.lock().unwrap().len(), took, "CONTROL");
    });
    // The close comes as the put found no room, before it waits: nothing of the session is held then,
    // so one thread makes both calls, in the order two would.
    for (congestion, wait_us, _) in CLASSES {
        each_seed(|seed| {
            let member = Member::of(seed);
            *member.stack.room.lock().unwrap() = 0;
            let took = member.stack.took.lock().unwrap().len();
            let closed = Arc::new(Mutex::new(None));
            member.engine.takes.found_no_room.set({
                let (closed, clock) = (Arc::clone(&closed), member.sim.clock());
                let session = EngineHold::downgrade(&member.engine);
                Box::new(move || {
                    let session = session.upgrade().expect("the session that puts");
                    let from_us = clock.now_us();
                    SessionDrive::close(&*session);
                    *closed.lock().unwrap() = Some(clock.now_us() - from_us);
                })
            });
            let (sent, took_us) = member.put(b"full", congestion);
            assert_eq!(
                *closed.lock().unwrap(),
                Some(0),
                "{congestion:?}: how long the close beside the put waited"
            );
            assert!(sent.is_err(), "{congestion:?}: answered {sent:?}");
            assert!(took_us <= wait_us, "{congestion:?}: waited {took_us} us");
            assert_eq!(member.stack.took.lock().unwrap().len(), took, "CONTROL");
        });
    }
}

/// What a callback on the session's reader sends to a group whose stack takes nothing, a put of
/// either class or a reply, waits for nothing: the reader goes on to the next datagram of the member
/// that sent it the first, and each put is told, and counted where it may be dropped. The CONTROL is that the stack took
/// nothing meanwhile. Turned red by a put on the reader that waits for the room of the stack, which a
/// program's one thread may make only once the read returned.
#[cfg(all(
    feature = "queryable",
    any(
        feature = "threads",
        feature = "multicast-send-hold",
        all(feature = "liveliness", feature = "multicast-beside-unicast")
    )
))]
#[test]
fn a_callback_of_the_reader_waits_for_no_room_on_the_programs_full_group() {
    use crate::tests::group_stack::source;
    use crate::tests::group_wire::beacon;
    use wz_capi_port::{ListenerAsk, SubscriberSink};
    use wz_session_core::frame_encode::{encode_frame_with_push, encode_frame_with_request};
    use wz_session_core::push_build::build_push_literal;
    use wz_session_core::query_sink::AnswerParts;
    use wz_session_core::request_build::build_request_query;
    use wz_session_core::sink::SampleRef;

    /// The member that sends, known to the session by its beacon alone.
    const SENDS: u8 = 7;
    const KEY: &str = "demo/group/heard";
    // `None` for a reply to the member's query.
    for class in CLASSES.map(Some).into_iter().chain([None]) {
        each_seed(|seed| {
            let case = format!("{:?}", class.map(|(congestion, ..)| congestion));
            let member = Member::of(seed);
            let waited = Arc::new(Mutex::new(Vec::new()));
            let ask = match class {
                Some((congestion, _, told)) => {
                    let (waited, clock) = (Arc::clone(&waited), member.sim.clock());
                    let session = EngineHold::downgrade(&member.engine);
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            let session = session.upgrade().expect("the session that reads");
                            let from_us = clock.now_us();
                            assert_eq!(put_by(&session, b"full", congestion), Err(told));
                            waited.lock().unwrap().push(clock.now_us() - from_us);
                        }),
                    )
                }
                None => {
                    let (waited, clock) = (Arc::clone(&waited), member.sim.clock());
                    ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        crate::tests::answering(&member.engine, move |query, out| {
                            let from_us = clock.now_us();
                            let _ = out.send(AnswerParts::keyed(query.keyexpr, b"full"));
                            waited.lock().unwrap().push(clock.now_us() - from_us);
                        }),
                    )
                }
            };
            member
                .engine
                .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
                .expect("the member declares it");
            let link = member.stack.link.lock().unwrap().expect("the group");
            let hand_in = |datagram: &[u8]| {
                member
                    .transport
                    .received(link, datagram, Some(&source(SENDS)))
                    .expect("the transport takes the datagram");
            };
            hand_in(&beacon(SENDS));
            SessionDrive::read(&*member.engine, false).expect("the session reads");
            #[cfg(feature = "link-facts")]
            let lost = member.lost();
            *member.stack.room.lock().unwrap() = 0;
            let took = member.stack.took.lock().unwrap().len();
            for nth in 0..2_u32 {
                hand_in(&match class {
                    Some(_) => {
                        let push = build_push_literal(KEY, b"heard").expect("a put");
                        encode_frame_with_push(u64::from(nth), push, true)
                    }
                    None => {
                        let key = wz_session_core::wire_key::WireKey::from_parts(0, Some(KEY));
                        let request = build_request_query(nth + 5, key.expect("a key"));
                        encode_frame_with_request(u64::from(nth), request.expect("a query"), true)
                    }
                });
            }
            for _ in 0..4 {
                SessionDrive::read(&*member.engine, false).expect("the session reads");
            }
            assert_eq!(
                *waited.lock().unwrap(),
                [0; 2],
                "{case}: each callback's wait"
            );
            assert_eq!(
                member.stack.took.lock().unwrap().len(),
                took,
                "CONTROL: {case}"
            );
            #[cfg(feature = "link-facts")]
            {
                let blocks = matches!(class, Some((CongestionControl::Block, ..)));
                let counted = if blocks { 0 } else { 2 };
                assert_eq!(member.lost() - lost, counted, "{case}");
            }
            SessionDrive::close(&*member.engine);
        });
    }
}

/// A put its group's full stack refused is its caller's and never leaves after, and one answered as
/// sent leaves whole at most once, and is counted lost where it does not: single puts and those of a
/// batch window, of one datagram and of several, whichever the class, whether the library drives the
/// session or its program steps it, at every room the stack may have left as the puts begin. The
/// stack takes datagrams again after the last put it refuses, and the session is stepped on past its
/// group's next JOIN. The CONTROLs are that the puts before and after the full stretch leave, and
/// that some put is refused at no room. Turned red by a send place that keeps what it answered as
/// refused, or that offers again what the stack took.
#[test]
fn what_a_full_group_refused_never_leaves_and_what_left_left_once() {
    use super::refused::{left_whole, marks, value, Ledger};
    use crate::tests::program_thread::this_thread;
    use wz_capi_port::BatchStep;

    /// The puts made on the stack with as much room as the case leaves it.
    const FULL: usize = 6;
    let mut wrong = Vec::new();
    for steps in [false, true] {
        for window in [false, true] {
            for (congestion, _, _) in CLASSES {
                for bytes in [64, 700, 12_000] {
                    for room in 0..=8 {
                        let case = format!(
                            "steps {steps}, window {window}, {congestion:?}, {bytes} bytes, room {room}"
                        );
                        let member =
                            Member::over(0xd6, steps.then_some(this_thread as fn() -> usize));
                        let turn = |ms: u64| {
                            if steps {
                                let _ = SessionDrive::step_once(&*member.engine, 0);
                            } else {
                                let _ = SessionDrive::read(&*member.engine, false);
                            }
                            member.sim.advance_ms(ms);
                        };
                        let batch = |step| {
                            if window {
                                let _ = member.engine.batch_all(step);
                            }
                        };
                        turn(1);
                        let from = member.stack.took.lock().unwrap().len();
                        let marks = marks(FULL + 2);
                        let value = |nth: usize| value(&marks[nth], bytes);
                        #[cfg(feature = "link-facts")]
                        let lost = member.lost();
                        batch(BatchStep::Start);
                        let mut answers = vec![member.put(&value(0), congestion).0];
                        batch(BatchStep::Flush);
                        *member.stack.room.lock().unwrap() = room;
                        for nth in 1..=FULL {
                            answers.push(member.put(&value(nth), congestion).0);
                        }
                        opens(&member.stack, &member.transport);
                        turn(5);
                        answers.push(member.put(&value(FULL + 1), congestion).0);
                        batch(BatchStep::Stop);
                        for _ in 0..4 {
                            turn(5);
                        }
                        // Past the group's next JOIN.
                        turn(61_000);
                        turn(5);
                        turn(5);
                        let left = {
                            let took = member.stack.took.lock().unwrap();
                            left_whole(&took[from..], &marks)
                        };
                        let ledger = Ledger {
                            answers: &answers,
                            left: &left,
                            droppable: matches!(congestion, CongestionControl::Drop),
                            #[cfg(feature = "link-facts")]
                            lost: Some(member.lost() - lost),
                            #[cfg(not(feature = "link-facts"))]
                            lost: None,
                        };
                        if let Some(fault) = ledger.fault() {
                            wrong.push(format!("{case}: {fault}"));
                        }
                        if (left[0], left[FULL + 1]) != (1, 1)
                            || (room == 0 && !window && answers.iter().all(Result::is_ok))
                        {
                            wrong.push(format!("{case}: CONTROL: {answers:?}, left {left:?}"));
                        }
                        SessionDrive::close(&*member.engine);
                        if steps {
                            member.transport.end_drive(this_thread());
                        }
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} cases:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Puts another thread makes on the group of a session its program steps leave in the next step, one
/// or three between two steps, whether or not that step reads a datagram of the group first: in their
/// order, in one datagram. CONTROL: the stack took none before the step, and the step read what came.
/// Turned red by a step that sends nothing of the group's (`Session::write_left`), and by a put that
/// leaves the batch as it is written (`TxRoute::leaves_to_step`), whose second is refused.
#[cfg(feature = "listen")]
#[test]
fn puts_of_another_thread_on_a_stepped_sessions_group_leave_in_the_next_step() {
    use crate::tests::program_thread::{elsewhere, this_thread};
    for (congestion, _, _) in CLASSES {
        each_seed(|seed| {
            let member = Member::over(seed, Some(this_thread));
            let step = || {
                let _ = member.engine.step_reported(0).expect("the member steps");
            };
            step();
            let link = member.stack.link.lock().unwrap().expect("the group joined");
            for round in 0..12_u8 {
                let (reads, many) = (round % 2 == 1, if round < 6 { 1 } else { 3 });
                let case = format!("{congestion:?}, round {round}");
                if reads {
                    let came = member
                        .transport
                        .received(link, &[0], Some("udp/192.0.2.7:7446"));
                    assert_eq!(came, Ok(()), "{case}");
                }
                let took = || member.stack.took.lock().unwrap().len();
                let before = took();
                let marks: Vec<[u8; 9]> = (0..many).map(|nth| [0x90 | nth; 9]).collect();
                for mark in &marks {
                    let sent = elsewhere(|| put_by(&member.engine, mark, congestion));
                    assert_eq!(sent, Ok(0), "{case}");
                }
                assert_eq!(took(), before, "CONTROL: {case}");
                step();
                assert!(!member.transport.marked(link), "CONTROL: {case}: read");
                assert_eq!(took(), before + 1, "{case}");
                let sent = member.stack.took.lock().unwrap()[before].clone();
                let heard: Vec<&[u8]> = sent
                    .windows(9)
                    .filter(|bytes| bytes[0] & 0xf0 == 0x90 && bytes.iter().all(|b| *b == bytes[0]))
                    .collect();
                let whole: Vec<&[u8]> = marks.iter().map(|mark| &mark[..]).collect();
                assert_eq!(heard, whole, "{case}");
            }
            #[cfg(feature = "link-facts")]
            assert_eq!(member.lost(), 0, "{congestion:?}");
            SessionDrive::close(&*member.engine);
            member.transport.end_drive(this_thread());
        });
    }
}
