// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The waits of the host's sockets: what ends one, what it finds ready, the wake beside its links and
//! the ready set a thread waits on its own links by. Each wait that sleeps is given an hour and ends
//! at an event the test made first or another thread makes; a quiet one is read by a look of no time.

use core::ffi::c_int;
use core::net::{Ipv4Addr, SocketAddr};
use std::io::{ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;

use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake, WaitOn};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::net::{PosixUdpSocket, PosixWaits};

use super::named::LONG_US;

/// How many sockets one wait names to the system; a wait over more is the bounded look.
const NAMED: usize = 64;

fn socket() -> PosixUdpSocket {
    PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("a socket")
}

/// The wait for `socket`'s input.
fn on(socket: &PosixUdpSocket) -> LinkWait {
    LinkWait::input(socket.input_wait().expect("a socket names its descriptor"))
}

/// How many of `set` are ready now, asked without a wait.
fn ready_now(set: &[LinkWait]) -> usize {
    PosixWaits.wait_ready(&mut set.to_vec(), 0)
}

/// A handle that is no descriptor, an event object's or another stack's, bounds a wait at a look
/// beside a quiet socket, and a wait for room on one finds it: a wait that slept on what it cannot
/// name would not come back to this test. Turned red by a wait that polls a number that names no
/// socket of it, or sleeps its time.
#[test]
fn a_handle_that_is_no_descriptor_bounds_a_wait_at_a_look() {
    let quiet = socket();
    for elsewhere in [WaitOn::Event(3), WaitOn::AppLink(7)] {
        PosixWaits.wait(&[on(&quiet), LinkWait::input(elsewhere)], LONG_US);
        assert!(PosixWaits.wait_room(elsewhere, 0), "{elsewhere:?}");
    }
    assert!(
        PosixWaits.wait_room(on(&quiet).on, LONG_US),
        "an idle datagram socket has room"
    );
}

/// A wait names each of its sockets to the system: a datagram on the last of a full set ends it.
/// One over more sockets than the set holds is the bounded look. CONTROL: a full set of quiet
/// sockets has none ready. Turned red by a wait that names only the first sockets, or sleeps its
/// whole time on what it cannot name.
#[test]
fn a_wait_ends_at_the_last_socket_of_a_full_set_and_looks_at_one_past_it() {
    let (quiet, last, sender) = (socket(), socket(), socket());
    let mut set = vec![on(&quiet); NAMED - 1];
    set.push(on(&last));
    assert_eq!(ready_now(&set), 0, "CONTROL: every socket is quiet");
    // It ends: the datagram is sent before it.
    sender.send_to(last.local(), b"wake").expect("a send");
    PosixWaits.wait(&set, LONG_US);
    assert_eq!(ready_now(&set), 1);
    // It ends at its look: no socket it holds has input.
    PosixWaits.wait(&vec![on(&quiet); NAMED + 1], LONG_US);
}

/// A wait for a stream's room alone ends as the peer closes the stream with bytes of it unread,
/// which the system answers with a reset, and the write after the wait fails: a send that waits
/// with no read beside it learns so that its peer left. CONTROL: the stream was full. Turned red by
/// a wait that ends on room and on no other event, which would sleep on.
#[test]
fn a_wait_for_room_ends_as_the_peer_resets_the_stream() {
    let port = TcpListener::bind("127.0.0.1:0").expect("a listener");
    let mut near = TcpStream::connect(port.local_addr().expect("its address")).expect("a stream");
    let (far, _) = port.accept().expect("the peer's end");
    near.set_nonblocking(true)
        .expect("a write that waits for nothing");
    let on = WaitOn::Socket(usize::try_from(near.as_raw_fd()).expect("a descriptor"));
    while ready_now(&[LinkWait::room(on)]) == 1 {
        let _ = near.write(&[0; 4096]);
    }
    assert!(!PosixWaits.wait_room(on, 0), "CONTROL: the stream is full");
    drop(far);
    // Room the system finds late, as the peer took the last bytes, is written full again: each wait
    // ends, the last ones at the reset.
    let failed = loop {
        PosixWaits.wait(&[LinkWait::room(on)], LONG_US);
        assert!(PosixWaits.wait_room(on, LONG_US));
        match near.write(&[0; 4096]) {
            Err(error) if error.kind() != ErrorKind::WouldBlock => break error.kind(),
            _ => {}
        }
    };
    assert!(
        matches!(failed, ErrorKind::ConnectionReset | ErrorKind::BrokenPipe),
        "{failed:?}"
    );
}

/// A wait that tells what it found ready moves the socket with a datagram and the handle it
/// cannot name to the front, and answers two: the quiet sockets stay behind. A set of quiet
/// sockets alone answers none. Turned red by a wait that answers every entry, which would
/// ask a quiet port for a connection after every wait.
#[test]
fn the_stacks_wait_moves_what_it_found_ready_to_the_front() {
    let (quiet, ready, sender) = (socket(), socket(), socket());
    assert_eq!(
        ready_now(&[on(&quiet), on(&quiet)]),
        0,
        "CONTROL: quiet sockets alone are none ready"
    );
    let elsewhere = LinkWait::input(WaitOn::AppLink(7));
    sender.send_to(ready.local(), b"wake").expect("a send");
    // The datagram has arrived once a wait on its socket alone ends; nothing reads it.
    PosixWaits.wait(&[on(&ready)], LONG_US);
    let mut set = [on(&quiet), on(&ready), on(&quiet), elsewhere];
    let found = PosixWaits.wait_ready(&mut set, LONG_US);
    assert_eq!(
        found, 2,
        "the socket with a datagram and the handle it cannot name"
    );
    assert_eq!(set.get(..found), Some(&[on(&ready), elsewhere][..]));
}

/// A stack's wake ends a wait over the links beside it once its waker is woken from
/// another thread, and the wait that found it leaves it quiet. CONTROL: before the waker is woken
/// nothing is ready. Turned red by a wake that is never named to the kernel, or one left ready
/// after the wait that found it.
#[test]
fn a_stacks_wake_ends_the_wait_beside_it_and_is_quiet_after() {
    let quiet = socket();
    let wake = PosixWaits
        .wake()
        .ok()
        .flatten()
        .expect("the host makes a wake");
    let set = [on(&quiet), LinkWait::input(wake.on())];
    assert_eq!(ready_now(&set), 0, "CONTROL: nothing woke it");
    // SAFETY: the thread that takes the waker is joined before the wake is dropped.
    let waker = unsafe { wake.waker() };
    let waking = std::thread::spawn(move || waker.wake());
    // It ends: the thread wakes it.
    PosixWaits.wait(&set, LONG_US);
    waking.join().expect("the waking thread");
    assert_eq!(
        ready_now(&set),
        0,
        "the wait that found the wake left it quiet"
    );
}

/// A wake is read only by a wait that found it ready: one past the set, which the wait
/// did not name to the kernel, keeps its word for the next wait, which ends at it. Turned red by a
/// wait that reads every wake it was given, ready or not.
#[test]
fn a_wake_the_wait_did_not_find_ready_keeps_its_word() {
    let quiet = socket();
    let wake = PosixWaits
        .wake()
        .ok()
        .flatten()
        .expect("the host makes a wake");
    let mut set = vec![on(&quiet); NAMED];
    set.push(LinkWait::input(wake.on()));
    wake.wake();
    // It ends at its look: the set is one more than the system is named.
    PosixWaits.wait(&set, LONG_US);
    assert_eq!(
        ready_now(&[LinkWait::input(wake.on())]),
        1,
        "the wake the wait did not look at was left ready"
    );
}

/// A wait reads the wake it found ready and no socket beside it, past an entry before the
/// wake that it could not name to the kernel: a socket with a datagram keeps it for its
/// link. Turned red by a wake looked for at the place of its entry in the wait rather than
/// in the set the kernel was handed (the wake left ready), or by a ready socket read as a
/// wake (its datagram gone).
#[test]
fn a_wait_reads_the_ready_wake_and_no_socket_beside_it() {
    let (ready, sender) = (socket(), socket());
    let wake = PosixWaits
        .wake()
        .ok()
        .flatten()
        .expect("the host makes a wake");
    sender.send_to(ready.local(), b"data").expect("a send");
    // The datagram has arrived once a wait on its socket alone ends; nothing reads it.
    PosixWaits.wait(&[on(&ready)], LONG_US);
    assert_eq!(
        ready_now(&[on(&ready)]),
        1,
        "CONTROL: the datagram waits on its socket"
    );
    wake.wake();
    let elsewhere = LinkWait::input(WaitOn::AppLink(7));
    PosixWaits.wait(
        &[elsewhere, on(&ready), LinkWait::input(wake.on())],
        LONG_US,
    );
    assert_eq!(ready_now(&[on(&ready)]), 1, "the socket keeps its datagram");
    assert_eq!(
        ready_now(&[LinkWait::input(wake.on())]),
        0,
        "the wake the wait found ready was read"
    );
}

/// A wake's waker counts nothing: a clone of it let go of leaves the wake's descriptor open, and
/// a clone woken makes the wake ready; the wake's own drop closes it. Whether it is open is asked
/// of an epoll that holds it, which forgets a file at its last close: a number asked for alone may
/// be another test's by then. CONTROL: the epoll holds it while the wake stands. Turned red by a
/// waker whose drop closes what it wakes, or a wake whose drop leaves its descriptor open.
#[cfg(target_os = "linux")]
#[test]
fn a_wakes_clones_count_nothing_and_its_drop_closes_its_descriptor() {
    let wake = PosixWaits
        .wake()
        .ok()
        .flatten()
        .expect("the host makes a wake");
    let WaitOn::Wake(read) = wake.on() else {
        panic!("a wake is named as a wake");
    };
    let read = c_int::try_from(read).expect("a descriptor's number");
    // SAFETY: plain system call with a value argument.
    let epoll = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
    assert!(epoll >= 0, "an epoll");
    let holds = |what: c_int| {
        let mut event = libc::epoll_event { events: 0, u64: 0 };
        // SAFETY: `event` is live for the call, on this test's own epoll.
        unsafe { libc::epoll_ctl(epoll, what, read, &mut event) == 0 }
    };
    assert!(holds(libc::EPOLL_CTL_ADD), "CONTROL: it is open");
    // SAFETY: every clone is let go of before the wake is dropped below.
    let waker = unsafe { wake.waker() };
    let clone = waker.clone();
    drop(waker);
    assert!(
        holds(libc::EPOLL_CTL_MOD),
        "a clone let go of closed nothing"
    );
    clone.wake();
    assert_eq!(
        ready_now(&[LinkWait::input(wake.on())]),
        1,
        "the clone made the wake ready"
    );
    drop(wake);
    assert!(
        !holds(libc::EPOLL_CTL_DEL),
        "the wake's drop closed its descriptor"
    );
    // SAFETY: this test's own epoll, closed once.
    unsafe { libc::close(epoll) };
}

/// The host's waits tell they make ready sets, and make the kernel's set with no session.
/// Turned red by a host that tells a set it cannot make, which would leave a session's
/// faces with no owner and its read task its seat alone, or one that makes a set it does
/// not tell, which leaves its read task a team of leaders.
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
#[test]
fn the_hosts_waits_make_the_ready_sets_they_tell() {
    assert!(PosixWaits.makes_ready_sets(), "the host tells a set");
    assert!(
        matches!(PosixWaits.ready_set(), Ok(Some(_))),
        "the kernel's set made"
    );
}

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
mod ready_set {
    use wz_runtime_coop::session_drive::AnySet;

    use super::*;

    /// `LONG_US` in the milliseconds a set's wait takes.
    const LONG_MS: u32 = 3_600_000;

    fn set() -> AnySet {
        PosixWaits
            .ready_set()
            .ok()
            .flatten()
            .expect("the host makes a set")
    }

    /// Read the datagram `near` holds.
    fn take(near: &mut PosixUdpSocket) {
        let mut buf = [0u8; 8];
        assert!(near.try_recv(&mut buf).expect("no error").is_some());
    }

    /// A link held is answered by its key once it holds input, and again while its input stays
    /// unread; once read, or let go of, it is not. CONTROL: a quiet link is not answered. Turned
    /// red by a set that answers a link it does not hold, loses the key a link was held under, or
    /// reads readiness as an edge.
    #[test]
    fn a_held_link_is_answered_by_its_key_while_it_holds_input() {
        let set = set();
        let (mut near, far) = (socket(), socket());
        let link = on(&near).on;
        assert!(set.hold(link, 5, false));
        let mut keys = [0usize; 4];
        assert_eq!(set.wait(&mut keys, 0), 0, "CONTROL: a quiet link");
        far.send_to(near.local(), b"1").expect("a send");
        assert_eq!(set.wait(&mut keys, LONG_MS), 1);
        assert_eq!(keys[0], 5, "answered by the key it was held under");
        assert_eq!(set.wait(&mut keys, 0), 1, "level: still unread");
        take(&mut near);
        assert_eq!(set.wait(&mut keys, 0), 0, "read: quiet again");
        far.send_to(near.local(), b"2").expect("a send");
        near.wait_readable(-1);
        set.let_go(link);
        assert_eq!(set.wait(&mut keys, 0), 0, "let go of: never answered");
    }

    /// A link held again keeps one registration under its new key, and is answered for its room
    /// where that is asked: a socket with room is ready for it at once. CONTROL: held for its input
    /// alone, a quiet link is not answered. Turned red by a hold that refuses a link held already,
    /// or one that drops the room asked.
    #[test]
    fn a_link_held_again_is_waited_on_for_what_the_last_hold_asked() {
        let set = set();
        let near = socket();
        let link = on(&near).on;
        let mut keys = [0usize; 4];
        assert!(set.hold(link, 1, false));
        assert_eq!(set.wait(&mut keys, 0), 0, "CONTROL: input alone, none");
        assert!(set.hold(link, 2, true), "held again, for its room");
        assert_eq!(set.wait(&mut keys, LONG_MS), 1, "a socket with room");
        assert_eq!(keys[0], 2, "under the key of the last hold");
        assert!(set.hold(link, 2, false));
        assert_eq!(set.wait(&mut keys, 0), 0, "room no longer asked");
    }

    /// A wake ends a wait from another thread and answers no key; a wake made before the wait ends
    /// the wait that comes. CONTROL: a link that is not a socket is refused. Turned red by a wake
    /// that is not registered in the set, or one the wait leaves set.
    #[test]
    fn a_wake_ends_the_wait_and_answers_no_key() {
        let set = set();
        assert!(
            !set.hold(WaitOn::AppLink(3), 1, false),
            "CONTROL: another stack's handle is refused"
        );
        let mut keys = [0usize; 4];
        let handle = set.handle().expect("a kernel set names its descriptor");
        set.wake();
        assert_eq!(set.wait(&mut keys, LONG_MS), 0, "woken before: no key");
        assert!(!readable(handle, 0), "the wake was taken");
        std::thread::scope(|scope| {
            scope.spawn(|| set.wake());
            // It ends: the thread wakes it.
            assert_eq!(set.wait(&mut keys, LONG_MS), 0);
        });
    }

    /// A wait that never sleeps answers a held link by its key and a wake by no key, and nothing
    /// once its budget passed; the wait that sleeps takes the link it left. Turned red by a look
    /// that answers a wake as nothing found, which the owner would sleep past.
    #[test]
    fn a_wait_kept_awake_answers_what_comes_inside_its_budget() {
        let set = set();
        let (near, far) = (socket(), socket());
        let mut keys = [0usize; 4];
        assert!(set.hold(on(&near).on, 6, false));
        assert_eq!(set.wait_awake(&mut keys, 1), None, "CONTROL: quiet");
        set.wake();
        // Each of the two ends: what it looks for was made before it.
        assert_eq!(set.wait_awake(&mut keys, u64::MAX), Some(0), "the wake");
        far.send_to(near.local(), b"1").expect("a send");
        assert_eq!(set.wait_awake(&mut keys, u64::MAX), Some(1), "the link");
        assert_eq!(keys[0], 6, "under its key");
        assert_eq!(set.wait(&mut keys, 0), 1, "level: still unread");
    }

    /// Whether `poll` finds the descriptor `handle` readable within `ms`, a wait of -1 ending at
    /// what the test made before it.
    fn readable(handle: usize, ms: c_int) -> bool {
        let mut polled = libc::pollfd {
            fd: c_int::try_from(handle).expect("a descriptor"),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one live entry naming a descriptor the set holds open.
        let got = unsafe { libc::poll(&mut polled, 1, ms) };
        got == 1 && polled.revents & libc::POLLIN != 0
    }

    /// The set's handle is what a driver of an executor waits on in its owner's place: readable
    /// once a held link holds input, readable for a wake, and quiet once the wait bounded at
    /// nothing took what it found. CONTROL: quiet with nothing held ready. Turned red by a set
    /// that names no handle, or one whose readiness a held link's input does not reach.
    #[test]
    fn the_sets_handle_is_ready_while_a_held_link_or_its_wake_is() {
        let set = set();
        let handle = set.handle().expect("a kernel set names its descriptor");
        let (mut near, far) = (socket(), socket());
        assert!(set.hold(on(&near).on, 3, false));
        assert!(!readable(handle, 0), "CONTROL: nothing ready");
        far.send_to(near.local(), b"1").expect("a send");
        assert!(readable(handle, -1), "a held link's input");
        let mut keys = [0usize; 4];
        assert_eq!(set.wait(&mut keys, 0), 1, "the wait takes the link");
        take(&mut near);
        assert!(!readable(handle, 0), "quiet once the input is read");
        set.wake();
        assert!(readable(handle, -1), "the wake");
        assert_eq!(set.wait(&mut keys, 0), 0, "the wake answers no key");
        assert!(!readable(handle, 0), "quiet once the wake was taken");
    }
}
