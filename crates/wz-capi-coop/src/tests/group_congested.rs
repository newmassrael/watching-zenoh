// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A member whose group socket fills. Each put is written through the group's transmit state on
//! the putting thread and offered to the socket from where it was encoded; what a full socket
//! makes of it is the session's `multicast-send-hold` policy, which only a build with the hold
//! can turn on: on, the frame is held in the driver's slot and the next put offers it first and
//! waits for the socket within its own wait; off, upstream's, the put waits on the socket until it
//! takes the frame. Nothing reads the session until a
//! test says so. Each test but one runs in both forms of the engine's calls: where a read task
//! steps the session (`threads`), and where the program's own reads step each group's session
//! itself.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, WireKey};
use wz_runtime_posix::host;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::session_init_params::TxQueueConf;

use super::client_config;
use super::group_stack::{member_config, Engine, Table, GROUP};
use crate::tests::app_links;
use crate::{CoopConfig, EngineHold};

#[cfg(feature = "multicast-send-hold")]
mod owed;

/// What a droppable put waits for room, at most.
const DROP_WAIT: Duration = Duration::from_millis(20);
/// What a blocking put waits for room, at most.
const CLOSE_WAIT: Duration = Duration::from_millis(300);
/// A payload that fills most of a frame of its own: two do not share a datagram.
const PAYLOAD: [u8; 1_000] = [0x5a; 1_000];

/// A stack whose group socket takes every datagram until it is told it is full, and then
/// none, answering would-block, until it is told it is writable again.
#[derive(Default)]
struct Filling {
    full: AtomicBool,
    sent: AtomicUsize,
    closes: AtomicUsize,
    /// How many times the group was joined: the open's join, then each join again.
    opens: AtomicUsize,
    link: Mutex<Option<LinkHandle>>,
}

struct FillingPort(Arc<Filling>);

impl AppPort for FillingPort {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        if kind != AppLinkKind::Group || locator != GROUP {
            return ProgramOpen::Refused;
        }
        *self.0.link.lock().unwrap() = Some(link);
        self.0.opens.fetch_add(1, Ordering::SeqCst);
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        if self.0.full.load(Ordering::SeqCst) {
            return ProgramSend::WouldBlock;
        }
        self.0.sent.fetch_add(1, Ordering::SeqCst);
        ProgramSend::Wrote(bytes.len())
    }

    fn close(&self, _link: LinkHandle) {
        self.0.closes.fetch_add(1, Ordering::SeqCst);
    }
}

/// A member over a filling stack, with the two waits above, whose group holds what its full
/// socket refuses as `holds` says (`multicast-send-hold`). `None` where the build has no hold,
/// whose policy admits off alone; a build with the hold that refuses on fails here.
fn open_filling(holds: bool) -> Option<(EngineHold<Engine>, Arc<Filling>, Arc<AppTransport>)> {
    open_filling_with(holds, |_| {})
}

/// [`open_filling`], its config changed by `change` before the open.
fn open_filling_with(
    holds: bool,
    change: impl FnOnce(&mut crate::tests::Stated),
) -> Option<(EngineHold<Engine>, Arc<Filling>, Arc<AppTransport>)> {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    let selected =
        policy.select_multicast_send_hold(wz_session_core::policy::MulticastSendHold::from(holds));
    if !cfg!(feature = "multicast-send-hold") && selected.is_err() {
        return None;
    }
    selected.expect("a build carrying multicast-send-hold admits it on");
    // On for every member: only a put that states a retry reads it.
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    policy
        .select_publisher_admission_retry(wz_session_core::policy::PublisherAdmissionRetry::On)
        .expect("a build carrying admission-retry admits it on");
    let stack = Arc::new(Filling::default());
    let transport = Arc::new(AppTransport::new(
        Box::new(Table(Mutex::new(AppLinkTable::new()))),
        Box::new(FillingPort(Arc::clone(&stack))),
    ));
    let mut config = member_config(1, GROUP).with(|config| CoopConfig {
        tx_queue: TxQueueConf {
            wait_before_drop_us: DROP_WAIT.as_micros() as u64,
            wait_before_close_us: CLOSE_WAIT.as_micros() as u64,
            no_progress_us: None,
            ..client_config().tx_queue
        },
        ..config
    });
    change(&mut config);
    let engine = Engine::open_stated_under(
        app_links(SessionTransport::new(
            Arc::clone(&transport),
            &config.limits,
        )),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the member joins");
    Some((engine, stack, transport))
}

/// [`open_filling`] under the policy off, upstream's, which every build's domain holds.
fn open_waiting() -> (EngineHold<Engine>, Arc<Filling>, Arc<AppTransport>) {
    open_filling(false).expect("off is in every build's domain")
}

/// Put [`PAYLOAD`] on the group with `congestion`, and how long the put took.
fn put_with(engine: &Engine, congestion: CongestionControl) -> Duration {
    let started = Instant::now();
    let sent = engine.publish_on_wire_all(
        "demo/group/full",
        &WireKey::literal(),
        &PAYLOAD,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    );
    assert_eq!(sent, Ok(0), "a dropped put succeeds, as zenoh's does");
    started.elapsed()
}

/// Read `member` until `done`, for at most five seconds, as its form reads it: by its read task
/// where its reads run beside the program's calls (`threads`), and by the test's own reads, on
/// the thread that opened and calls it, where they do not.
fn read_until(member: &Engine, what: &str, mut done: impl FnMut() -> bool) {
    #[cfg(feature = "threads")]
    SessionDrive::start_read_task(member).expect("the read task starts");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        #[cfg(feature = "threads")]
        std::thread::sleep(Duration::from_millis(5));
        #[cfg(not(feature = "threads"))]
        let _ = SessionDrive::read(member, false);
    }
}

/// The stack takes datagrams again and says so.
fn writable(stack: &Filling, transport: &AppTransport) {
    stack.full.store(false, Ordering::SeqCst);
    let link = stack.link.lock().unwrap().expect("the group was joined");
    let _ = transport.event(link, ProgramEvent::Writable);
}

/// On a full socket the first put's frame is held in the driver's slot and the put returns, no
/// drop; each droppable put after it offers the held frame first, waits its `wait_before_drop`
/// for the socket and is dropped and counted. Once the socket takes datagrams again, the group's
/// step, moved by the session's read, offers the held frame and it leaves. Turned red, in either
/// form, by a held frame counted as a drop, a droppable put dropped uncounted or before its wait,
/// or a held frame the group's step never offers again, and by a session that holds nothing under
/// the policy on.
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_droppable_put_behind_a_held_frame_is_dropped_within_its_wait_and_counted() {
    let (member, stack, transport) =
        open_filling(true).expect("a build carrying multicast-send-hold admits it on");
    stack.full.store(true, Ordering::SeqCst);

    let took = put_with(&member, CongestionControl::Drop);
    assert!(
        took < Duration::from_secs(1),
        "the put whose frame is held took {took:?}"
    );
    assert_eq!(
        member.group_congestion_drops(Priority::DEFAULT),
        0,
        "a frame the driver holds is no drop"
    );

    for dropped in 1..=2 {
        let took = put_with(&member, CongestionControl::Drop);
        assert_eq!(
            member.group_congestion_drops(Priority::DEFAULT),
            dropped,
            "a droppable put behind the held frame is dropped and counted"
        );
        assert!(took >= DROP_WAIT, "dropped after {took:?}, before its wait");
        assert!(
            took < Duration::from_secs(1),
            "a droppable put waited {took:?}"
        );
    }
    #[cfg(feature = "transport-stats")]
    assert_eq!(
        member.transport_stats().tx.n_dropped,
        2,
        "the group's drops are the transport's, as the tokio group counts them"
    );

    let before = stack.sent.load(Ordering::SeqCst);
    writable(&stack, &transport);
    read_until(&member, "the held frame to leave", || {
        stack.sent.load(Ordering::SeqCst) > before
    });
    assert_eq!(
        member.group_congestion_drops(Priority::DEFAULT),
        2,
        "the held frame leaves as it was sent, not as a drop"
    );
    SessionDrive::close(&*member);
}

/// Under the policy off, in every build, a put on a full socket waits inside its send until the
/// socket takes its frame, droppable or not, as zenoh-pico's group send blocks on its socket:
/// nothing is held and nothing is dropped. The socket is freed by another thread, as a program's
/// stack says it is writable from its own. Turned red by a send that returns before the socket
/// took the frame, or one that drops it, as a build with the hold that held regardless would.
#[test]
fn without_the_hold_a_put_on_a_full_socket_waits_until_the_socket_takes_it() {
    /// How long the socket stays full under the put.
    const FULL_FOR: Duration = Duration::from_millis(100);
    let (member, stack, transport) = open_waiting();
    stack.full.store(true, Ordering::SeqCst);
    let before = stack.sent.load(Ordering::SeqCst);
    let freeing = {
        let stack = Arc::clone(&stack);
        let transport = Arc::clone(&transport);
        std::thread::spawn(move || {
            std::thread::sleep(FULL_FOR);
            writable(&stack, &transport);
        })
    };

    let took = put_with(&member, CongestionControl::Drop);
    freeing.join().expect("the socket is freed");
    assert!(
        took >= FULL_FOR,
        "the put returned after {took:?}, before the socket took its frame"
    );
    assert_eq!(
        stack.sent.load(Ordering::SeqCst),
        before + 1,
        "the frame left once the socket took datagrams"
    );
    assert_eq!(
        member.group_congestion_drops(Priority::DEFAULT),
        0,
        "a put that waited for the socket is no drop"
    );
    SessionDrive::close(&*member);
}

/// A put that states an admission retry, on a session that holds no link beside its group, is the
/// group's one write, made on the first pass, and pauses for nothing, in every form that keeps the
/// session's links under one send place. CONTROL: a put that states none is sent. Turned red by a
/// retry that offers the put to the links alone, or that sends the group the put again
/// (`Session::retry_on_links`).
#[cfg(all(feature = "admission-retry", feature = "listen"))]
#[test]
fn a_put_that_states_a_retry_is_sent_to_its_group_once_and_pauses_for_nothing() {
    use wz_session_core::admission_retry::AdmissionRetry;

    // No beacon is due but the first JOIN, which leaves by the first put.
    let (member, stack, _transport) = open_filling_with(false, |config| {
        config.groups[0].profile.join_interval_ms = 600_000;
    })
    .expect("off is in every build's domain");
    put_with(&member, CongestionControl::Drop);
    let sent = || stack.sent.load(Ordering::SeqCst);
    let pauses = || member.takes.retry_pauses.load(Ordering::Relaxed);
    assert!(sent() > 0, "CONTROL: a put that states no retry is sent");

    let (before, paused) = (sent(), pauses());
    let answer = member.publish_on_wire_all(
        "demo/group/retried",
        &WireKey::literal(),
        b"once",
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block)
            .with_admission_retry(AdmissionRetry::new(3, 1_000).expect("a further pass")),
    );
    assert_eq!(answer, Ok(0), "the group took the retried put");
    assert_eq!(sent(), before + 1, "in one datagram");
    assert_eq!(pauses(), paused, "and no pass followed the first");
    SessionDrive::close(&*member);
}

/// The replies written to a group under its row's send place are offered at once, with no wait
/// for the socket, which a sender of the group may wait on with that place held: on a full socket
/// each is dropped and charged to the transport's drops, as the tokio engine's group charges every
/// message it drops, but the first, whose frame the driver holds where the build has the hold and
/// the policy turns it on. No read runs, so the held frame does not leave. Turned red by a reply
/// that waits for the socket, one dropped uncounted or counted twice, or a hold the policy did not
/// ask.
#[cfg(feature = "transport-stats")]
#[test]
fn replies_the_full_socket_has_no_room_for_are_the_transports_drops() {
    for holds in [false, true] {
        if let Some((member, stack, _transport)) = open_filling(holds) {
            replies_on_a_full_socket(holds, member, &stack);
        }
    }
}

/// [`replies_the_full_socket_has_no_room_for_are_the_transports_drops`] on `member`, opened
/// with the hold as `holds` says.
#[cfg(feature = "transport-stats")]
fn replies_on_a_full_socket(holds: bool, member: EngineHold<Engine>, stack: &Filling) {
    use wz_session_core::owned_send::OwnedSend;
    const REPLIES: usize = 3;
    let reply = || {
        let push = wz_session_core::push_build::build_push_literal_with_meta(
            "demo/group/reply",
            b"r",
            &wz_session_core::metadata::PushMetadata::default(),
        )
        .expect("a push of a short key");
        OwnedSend::publication(push, true, Priority::DEFAULT)
    };
    member.stage_group_replies(1, reply);
    assert_eq!(
        member.transport_stats().tx.n_dropped,
        0,
        "CONTROL: a socket with room takes a reply"
    );
    stack.full.store(true, Ordering::SeqCst);
    let started = Instant::now();
    member.stage_group_replies(REPLIES, reply);
    assert!(
        started.elapsed() < DROP_WAIT,
        "the replies waited {:?}",
        started.elapsed()
    );
    let held = usize::from(holds && cfg!(feature = "multicast-send-hold"));
    assert_eq!(
        member.transport_stats().tx.n_dropped,
        REPLIES - held,
        "each reply the socket had no room for is the transport's drop (holding: {holds})"
    );
    SessionDrive::close(&*member);
}

/// A droppable put that finds the session held asks the group's socket for room as it asks a
/// link's: the session's waits for room hold the group's, which answers congestion while the
/// socket is full and room once it takes datagrams again.
#[cfg(all(feature = "tx-held-wait", feature = "multicast-send-hold"))]
#[test]
fn a_held_session_asks_the_group_socket_for_room() {
    use crate::engine::Room;
    let (member, stack, transport) =
        open_filling(true).expect("a build carrying multicast-send-hold admits it on");
    assert_eq!(
        member.rooms().within(1_000),
        Room::Free,
        "CONTROL: a socket with room"
    );
    stack.full.store(true, Ordering::SeqCst);
    // The put offers the socket its frame, which it refuses and the driver holds.
    put_with(&member, CongestionControl::Drop);
    assert!(
        matches!(member.rooms().within(1_000), Room::Congested(faces) if faces.len() == 1),
        "the group's socket is the congestion, and the session's only face"
    );
    writable(&stack, &transport);
    assert_eq!(member.rooms().within(1_000), Room::Free);
    SessionDrive::close(&*member);
}

/// Under the pico profile a droppable put that finds the session held, here by a blocking put
/// waiting for room on the full group, is dropped at once and its caller is told, as pico's
/// put fails when its held transmit lock drops the message: the group's leg reports the held
/// session as a link's does.
// The session is held by a put of another thread, which only a session of several threads has,
// waiting behind a held frame, which only the hold makes.
#[cfg(all(feature = "threads", feature = "multicast-send-hold"))]
#[test]
fn under_the_pico_profile_a_put_behind_a_held_group_session_is_told() {
    let (member, stack, _transport) =
        open_filling(true).expect("a build carrying multicast-send-hold admits it on");
    stack.full.store(true, Ordering::SeqCst);
    // The driver holds this put's frame, which the blocking put below waits behind.
    put_with(&member, CongestionControl::Drop);
    let blocking = {
        let member = member.clone();
        std::thread::spawn(move || put_with(&member, CongestionControl::Block))
    };
    // Long enough for the blocking put to take the session, well inside its wait.
    std::thread::sleep(CLOSE_WAIT / 3);
    let started = Instant::now();
    let dropped = member.publish_on_wire_all(
        "demo/group/full",
        &WireKey::literal(),
        b"behind",
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop),
    );
    assert_eq!(dropped, Err(wz_capi_port::FanoutError::HeldConduit));
    assert!(
        started.elapsed() < CLOSE_WAIT / 3,
        "the droppable put waited {:?}",
        started.elapsed()
    );
    assert!(
        !blocking.is_finished(),
        "the blocking put still holds the session"
    );
    let waited = blocking.join().expect("the blocking put");
    assert!(
        waited >= CLOSE_WAIT,
        "the blocking put returned after {waited:?}"
    );
    SessionDrive::close(&*member);
}

/// A blocking put behind a held frame waits its whole `wait_before_close` for the socket, and
/// is then dropped and counted, as the tokio engine's group drops it: a multicast transport
/// closes nothing on a congestion drop. The group is still joined, and once the socket takes
/// datagrams again the next put offers the held frame first and then leaves itself. Turned red
/// by a blocking put that returns before its wait, one dropped uncounted, a drop that leaves the
/// group, or a held frame the next put does not offer.
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_blocking_put_on_a_full_group_waits_its_close_wait_and_closes_nothing() {
    let (member, stack, transport) =
        open_filling(true).expect("a build carrying multicast-send-hold admits it on");
    stack.full.store(true, Ordering::SeqCst);
    put_with(&member, CongestionControl::Drop);
    assert_eq!(
        member.group_congestion_drops(Priority::DEFAULT),
        0,
        "CONTROL: the first frame is held, not dropped"
    );

    let took = put_with(&member, CongestionControl::Block);
    assert!(took >= CLOSE_WAIT, "a blocking put returned after {took:?}");
    assert!(
        took < Duration::from_secs(5),
        "a blocking put waited {took:?}"
    );
    assert_eq!(member.group_congestion_drops(Priority::DEFAULT), 1);
    assert!(!SessionDrive::is_closed(&*member), "the session is open");
    assert_eq!(
        stack.closes.load(Ordering::SeqCst),
        0,
        "the group was not left"
    );

    let before = stack.sent.load(Ordering::SeqCst);
    writable(&stack, &transport);
    put_with(&member, CongestionControl::Block);
    assert_eq!(
        stack.sent.load(Ordering::SeqCst),
        before + 2,
        "the held frame, then the put's own"
    );
    SessionDrive::close(&*member);
}

/// Under the policy on, a declaration the group is told, whose frame the full socket refused,
/// marks the group's row due at once, in either form of the engine's calls, so the read offers the
/// frame again on the group's tick and not at the next beacon a minute away. CONTROL: the socket
/// takes nothing while it is full. Turned red by a tell that leaves its group's row due as it was
/// (`GroupTx::left`).
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_declaration_the_full_socket_refused_marks_the_groups_row_due_at_once() {
    let (member, stack, _transport) = open_filling_with(true, |config| {
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
    })
    .expect("the build carries the hold");
    let row_due = || member.group_row_due_us().expect("the group's row");
    let at_the_beacon = row_due();
    stack.full.store(true, Ordering::SeqCst);
    let sent = stack.sent.load(Ordering::SeqCst);
    let declared = member.declare_entity_on_wire(
        "demo/group/told",
        WireKey::literal(),
        None,
        wz_capi_port::EntityOrder::subscriber(
            Locality::Any,
            wz_capi_port::SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {}),
        ),
    );
    assert!(declared.is_ok(), "the subscriber is declared: {declared:?}");
    assert_eq!(
        stack.sent.load(Ordering::SeqCst),
        sent,
        "CONTROL: the socket takes nothing while it is full"
    );
    let marked = row_due();
    assert!(
        marked.saturating_add(30_000_000) < at_the_beacon,
        "the row is due at once, not at the beacon: {marked} against {at_the_beacon}"
    );
    SessionDrive::close(&*member);
}

/// Under the policy on, a step of the group's session that offers its held frame to a socket still
/// full leaves the group's row due on the group's tick, armed by the tail of the step's walk, not
/// at the next beacon a minute away. CONTROL: the socket takes nothing before the read or at it.
/// Turned red by a walk's tail that arms the row at the session's own due alone
/// (`GroupPump::due_us` leaving the held frame out), or by one that arms nothing
/// (`Session::group_step`).
#[cfg(feature = "multicast-send-hold")]
#[test]
fn a_step_that_leaves_its_frame_held_keeps_the_groups_row_due_on_its_tick() {
    let (member, stack, _transport) = open_filling_with(true, |config| {
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
    })
    .expect("the build carries the hold");
    let row_due = || member.group_row_due_us().expect("the group's row");
    let at_the_beacon = row_due();
    stack.full.store(true, Ordering::SeqCst);
    let sent = stack.sent.load(Ordering::SeqCst);
    put_with(&member, CongestionControl::Drop);
    SessionDrive::read(&*member, false).expect("the session reads");
    assert_eq!(
        stack.sent.load(Ordering::SeqCst),
        sent,
        "CONTROL: the socket takes nothing while it is full"
    );
    let after = row_due();
    assert!(
        after.saturating_add(30_000_000) < at_the_beacon,
        "the row is due on the group's tick after the step, not at the beacon: {after} against \
         {at_the_beacon}"
    );
    SessionDrive::close(&*member);
}

/// The looks of a group's row, from the open's, and the session's lock they took: equal where each
/// look took the lock once, as a face's look takes it.
fn looks_and_locks(member: &Engine) -> (usize, usize) {
    (
        member.takes.group_looks.load(Ordering::SeqCst),
        member.takes.group_look_locks.load(Ordering::SeqCst),
    )
}

/// The stack loses the group's link: it tells the session the link is closed.
fn lose_the_link(stack: &Filling, transport: &AppTransport) {
    let link = stack.link.lock().unwrap().expect("the group was joined");
    let _ = transport.event(link, ProgramEvent::Closed);
}

/// The looks of a group's row up to the end of its lost session's reading each take the session's
/// lock once, in either form of the engine's calls: the open's look, which builds the session of
/// the join the stack answered, and the look that reads the end make their change of the group's
/// send half with the row's send place taken before the lock where another thread's send may hold
/// it, and under the lock on one thread, never by letting the lock go and taking it again.
/// CONTROL: the end was read, and a look was made. Turned red by a look that lets the session's
/// lock go to take the row's send place (`Session::group_input`).
#[test]
fn a_lost_groups_end_is_read_by_looks_that_take_the_session_once() {
    let (member, stack, transport) = open_filling_with(false, |config| {
        config.limits = crate::tests::rejoined_after(60_000);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
    })
    .expect("off is in every build's domain");
    lose_the_link(&stack, &transport);
    read_until(&member, "the end to be read", || {
        member.takes.group_end_waits.load(Ordering::SeqCst) > 0
    });
    SessionDrive::close(&*member);
    let (looks, locks) = looks_and_locks(&member);
    assert!(looks > 0, "CONTROL: the group's row was looked at");
    assert_eq!(locks, looks, "each look took the session's lock once");
}

/// The looks of a group's row up to the join again of its lost session each take the session's
/// lock once, in either form of the engine's calls: the look whose join again places the next
/// join's send part in the row takes the row's send place before the lock where another thread's
/// send may hold it, and under the lock on one thread. CONTROL: the stack was asked to join the
/// group again. Turned red by a look that lets the session's lock go to take the row's send place
/// (`Session::group_input`), or by a look that leaves the place owed and is not made again.
#[test]
fn a_lost_group_is_joined_again_by_looks_that_take_the_session_once() {
    let (member, stack, transport) = open_filling_with(false, |config| {
        config.limits = crate::tests::rejoined_after(100);
        config.groups[0].profile.lease_ms = 180_000;
        config.groups[0].profile.join_interval_ms = 60_000;
    })
    .expect("off is in every build's domain");
    lose_the_link(&stack, &transport);
    read_until(&member, "the group to be joined again", || {
        stack.opens.load(Ordering::SeqCst) == 2
    });
    SessionDrive::close(&*member);
    let (looks, locks) = looks_and_locks(&member);
    assert_eq!(
        stack.opens.load(Ordering::SeqCst),
        2,
        "CONTROL: the group was joined again"
    );
    assert_eq!(locks, looks, "each look took the session's lock once");
}
