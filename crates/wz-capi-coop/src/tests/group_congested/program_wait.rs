// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put of a session the library drives, on a group the program's own stack carries, while that
//! stack answers each datagram with a would-block: it waits as a put on a link does, for its own
//! wait and with nothing of the group held, whatever the stack does. The stack is the test's, its
//! room counted in datagrams, and the clock the simulated world's: a wait is read to the
//! microsecond.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use wz_capi_port::{FanoutError, SessionDrive, WireKey};
use wz_runtime_coop::session_drive::LOOK_US;
use wz_runtime_coop::ClockSource;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;

use super::{CLOSE_WAIT, DROP_WAIT};
use crate::tests::group_stack::{member_config, GROUP};
use crate::tests::sim::{each_seed, SeededEntropy, SetClock, Sim};
use crate::tests::{app_links, client_config, AppLinks};
use crate::EngineHold;

type Links = AppLinks<SeededEntropy>;
type Engine = crate::Session<Links, SetClock>;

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
struct Member {
    sim: Sim,
    stack: Arc<Stack>,
    transport: TransportHold,
    engine: EngineHold<Engine>,
}

/// Have `stack` take every datagram again and say so on `transport`.
fn opens(stack: &Stack, transport: &TransportHold) {
    *stack.room.lock().unwrap() = usize::MAX;
    let link = stack.link.lock().unwrap().expect("the group was joined");
    let _ = transport.event(link, ProgramEvent::Writable);
}

impl Member {
    fn of(seed: u64) -> Self {
        let sim = Sim::new(seed);
        // A wait nothing ends spends the world's clock, as a host's does.
        sim.spend_idle_waits();
        let stack = Arc::new(Stack {
            room: Mutex::new(usize::MAX),
            link: Mutex::default(),
            took: Mutex::default(),
        });
        let transport =
            AppTransport::over_port(AppLinkTable::new(), Port(Arc::clone(&stack)), None);
        let mut config = member_config(1, GROUP);
        config.tx_queue = TxQueueConf {
            wait_before_drop_us: DROP_WAIT,
            wait_before_close_us: CLOSE_WAIT,
            no_progress_us: None,
            ..client_config().tx_queue
        };
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
        let policy = crate::engine::resolve_policy(&config);
        let links: Links = app_links(SessionTransport::new(transport.clone(), &config.limits));
        let engine = Engine::open_stated_under(links, sim.clock(), sim.entropy(), config, policy)
            .expect("the member joins");
        Self {
            sim,
            stack,
            transport,
            engine,
        }
    }

    /// What a put of `bytes` answers and how long it took. Where the put waits on the host's clock,
    /// which nothing of the test moves, the stack opens after seconds of it, so the test fails and
    /// does not hang.
    fn put(
        &self,
        bytes: &[u8],
        congestion: CongestionControl,
    ) -> (Result<usize, FanoutError>, u64) {
        let put = || {
            let from_us = self.sim.clock().now_us();
            let sent = self.engine.publish_on_wire_all(
                "demo/group/full",
                &WireKey::literal(),
                bytes,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion),
            );
            (sent, self.sim.clock().now_us() - from_us)
        };
        let late = AtomicBool::new(false);
        #[cfg(feature = "threads")]
        let answered = std::thread::scope(|threads| {
            let (over, ends) = std::sync::mpsc::channel::<()>();
            let late = &late;
            threads.spawn(move || {
                use std::sync::mpsc::RecvTimeoutError;
                let waited = ends.recv_timeout(std::time::Duration::from_secs(5));
                if waited == Err(RecvTimeoutError::Timeout) {
                    late.store(true, SeqCst);
                    opens(&self.stack, &self.transport);
                }
            });
            let answered = put();
            drop(over);
            answered
        });
        #[cfg(not(feature = "threads"))]
        let answered = put();
        assert!(
            !late.load(SeqCst),
            "{congestion:?}: the put waited past every wait of the session, answered {answered:?}"
        );
        answered
    }

    /// The numbers of the frames and the fragments the stack took from the `from`th datagram on.
    fn numbers(&self, from: usize) -> Vec<u64> {
        let took = self.stack.took.lock().unwrap();
        took.iter()
            .skip(from)
            .filter_map(|bytes| match parse_inbound(bytes) {
                Ok(InboundFrame::Frame { sn, .. } | InboundFrame::Fragment { sn, .. }) => {
                    Some(u64::from(sn))
                }
                _ => None,
            })
            .collect()
    }

    #[cfg(feature = "link-facts")]
    fn lost(&self) -> u64 {
        wz_capi_port::SessionApi::session_link_counts(&*self.engine).messages_lost_this_life
    }
}

/// A put its group's full stack never takes is dropped at the end of its own wait, told and counted
/// once, and the session reads on meanwhile; the put behind it, on a stack that took nothing since,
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
                #[cfg(feature = "link-facts")]
                assert_eq!(member.lost() - lost, 2, "{case}: each counted once");
                opens(&member.stack, &member.transport);
            }
            SessionDrive::close(&*member.engine);
        });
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

/// A session its program steps waits for nothing on its group: a put the full stack does not take
/// is told at once and counted, whichever its class. The CONTROL is the same put on a stack with
/// room. Turned red by a put of such a session that waits for the room only the program's own next
/// call can make.
#[test]
fn a_put_of_a_stepped_session_waits_for_no_room_on_its_group() {
    for (congestion, _, told) in CLASSES {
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
            assert_eq!(member.lost() - lost, 1, "{congestion:?}: counted once");
            SessionDrive::close(&*member.engine);
        });
    }
}
