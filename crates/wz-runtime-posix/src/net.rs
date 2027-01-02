// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host profile's network seam: UDP over the kernel's own sockets, IPv4 and IPv6.
//!
//! [`PosixUdpSocket`] is the socket `wz_runtime_coop::udp_link` is written against
//! ([`DatagramSocket`]); the session's link over it is `stream_link::StreamFlow`, and
//! `slot::PosixStack` opens it, beside the stream socket of `stream`, as the stack the slot
//! profile's session host is given. Nothing here allocates: the socket is a file descriptor and
//! the address it is bound to.
//!
//! A socket's family is its address's: `socket(AF_INET6, ..)` for an IPv6 one, as zenoh-pico's
//! POSIX link opens the family its locator resolved to. `RawAddr` is the one conversion between
//! `core::net`'s address and the kernel's `sockaddr_in` / `sockaddr_in6`, both ways, which every
//! call that passes or reads an address here and in `stream` goes through. An IPv6 socket keeps
//! the kernel's own `IPV6_V6ONLY` default, as upstream zenoh's listeners do.
//!
//! Where Zephyr's socket cannot read `errno` (the FFI has no portable reach for it), this one can,
//! so a non-blocking receive is one `recvfrom` with `MSG_DONTWAIT` and "nothing yet" is the
//! `EAGAIN` it answers, not a `poll` that came first. The blocking receive the loop makes is
//! bounded by `SO_RCVTIMEO` ([`SERVICE_WAIT_MS`]), so a datagram that arrives wakes the loop in
//! the same system call that waited for it.

use core::ffi::c_int;
use core::mem::size_of;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

// The heap profile's readiness seam is compiled where the runtime declares it, whatever this crate's
// own features are (`wz_runtime_coop::with_heap_link_seams!`), as is every implementation of it here.
wz_runtime_coop::with_heap_link_seams! {
    use wz_runtime_coop::session_drive::{
        wait_ms, LinkWait, LinkWaits, SessionWake, WaitOn, LOOK_US,
    };
}
use wz_runtime_coop::datagram_loss::DatagramLoss;
use wz_runtime_coop::locator_text::NamedHost;
use wz_runtime_coop::stream_link::WriteWake;
use wz_runtime_coop::udp_link::{
    DatagramSocket, Destination, ReceiveRoom, Received, SERVICE_WAIT_MS,
};
use wz_runtime_coop::ClockSource;

// A unicast socket's calls as a group's member, and as a scouting window's.
mod multicast;
// The readiness sets a thread of a session's read team waits on the links it owns by
// (`LinkWaits::ready_set`), on the hosts whose kernel registers a socket once.
#[cfg(all(
    feature = "alloc",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
mod ready;
#[cfg(feature = "host-multicast")]
mod scouting;

/// Why a socket call failed: the call, and the `errno` it left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosixNetError {
    /// `socket(AF_INET, ...)` or `socket(AF_INET6, ...)` failed with this `errno`
    /// (`EAFNOSUPPORT`: the kernel has no socket of the family).
    Socket(c_int),
    /// `setsockopt(SO_RCVTIMEO)` failed with this `errno`.
    ReceiveTimeout(c_int),
    /// `bind` failed with this `errno`.
    Bind(c_int),
    /// `fcntl(F_SETFL, O_NONBLOCK)` on a listening or a multicast socket failed with this `errno`.
    NonBlocking(c_int),
    /// `setsockopt(SO_REUSEADDR)` failed with this `errno`.
    ReuseAddr(c_int),
    /// `setsockopt(SO_REUSEPORT)` failed with this `errno`.
    ReusePort(c_int),
    /// `setsockopt(IP_ADD_MEMBERSHIP)` or `setsockopt(IPV6_JOIN_GROUP)` failed with this `errno`:
    /// the group could not be joined on the interface asked for.
    Membership(c_int),
    /// A multicast interface was named in the other family than the group's or the socket's (an
    /// IPv4 address for an IPv6 group, an index for an IPv4 one), so no kernel call was made.
    InterfaceFamily,
    /// `setsockopt` of a multicast egress option (`IP_MULTICAST_IF`, `IP_MULTICAST_TTL`,
    /// `IP_MULTICAST_LOOP`) or of the traffic class (`IP_TOS`, `IPV6_TCLASS`) failed with this
    /// `errno`.
    MulticastOption(c_int),
    /// `listen` failed with this `errno`.
    Listen(c_int),
    /// `getsockname` failed with this `errno` reading the address a connection, or a datagram to a
    /// group, leaves from.
    SockName(c_int),
    /// The interface a dial's endpoint names its socket to leave by is absent, down, or holds no
    /// address of the socket's family, so no socket was opened.
    NoInterface,
    /// `sendto` took this many bytes (negative: refused, with the `errno` in the second field) of
    /// a datagram.
    Send(isize, c_int),
    /// `poll` failed with this `errno`.
    Poll(c_int),
    /// `recvmsg` (or a stream's `recv`) failed with this `errno`.
    Recv(c_int),
    /// `connect` failed with this `errno`.
    Connect(c_int),
    /// `setsockopt(TCP_NODELAY)` failed with this `errno`.
    NoDelay(c_int),
    /// `getpeername` failed with this `errno`.
    PeerName(c_int),
    /// A stream's `sendmsg` failed with this `errno`.
    Write(c_int),
    /// `setsockopt(SO_SNDBUF)` or `setsockopt(SO_RCVBUF)` of a buffer an endpoint states failed
    /// with this `errno`.
    Buffer(c_int),
    /// `setsockopt(SO_KEEPALIVE)` failed with this `errno`.
    KeepAlive(c_int),
    /// `setsockopt(SO_BINDTODEVICE)` failed with this `errno` (`ENODEV`: no device of the
    /// name).
    BindDevice(c_int),
}

impl PosixNetError {
    /// The `errno` the call left, for a failure of a call that left one.
    pub const fn errno(&self) -> Option<c_int> {
        match *self {
            Self::Socket(errno)
            | Self::ReceiveTimeout(errno)
            | Self::Bind(errno)
            | Self::NonBlocking(errno)
            | Self::ReuseAddr(errno)
            | Self::ReusePort(errno)
            | Self::Membership(errno)
            | Self::MulticastOption(errno)
            | Self::Listen(errno)
            | Self::SockName(errno)
            | Self::Send(_, errno)
            | Self::Poll(errno)
            | Self::Recv(errno)
            | Self::Connect(errno)
            | Self::NoDelay(errno)
            | Self::PeerName(errno)
            | Self::Write(errno)
            | Self::Buffer(errno)
            | Self::KeepAlive(errno)
            | Self::BindDevice(errno) => Some(errno),
            Self::InterfaceFamily | Self::NoInterface => None,
        }
    }
}

impl crate::group::CallFailure for PosixNetError {
    fn call(&self) -> &'static str {
        match self {
            Self::Socket(_) => "Socket",
            Self::ReceiveTimeout(_) => "ReceiveTimeout",
            Self::Bind(_) => "Bind",
            Self::NonBlocking(_) => "NonBlocking",
            Self::ReuseAddr(_) => "ReuseAddr",
            Self::ReusePort(_) => "ReusePort",
            Self::Membership(_) => "Membership",
            Self::InterfaceFamily => "InterfaceFamily",
            Self::MulticastOption(_) => "MulticastOption",
            Self::Listen(_) => "Listen",
            Self::SockName(_) => "SockName",
            Self::NoInterface => "NoInterface",
            Self::Send(..) => "Send",
            Self::Poll(_) => "Poll",
            Self::Recv(_) => "Recv",
            Self::Connect(_) => "Connect",
            Self::NoDelay(_) => "NoDelay",
            Self::PeerName(_) => "PeerName",
            Self::Write(_) => "Write",
            Self::Buffer(_) => "Buffer",
            Self::KeepAlive(_) => "KeepAlive",
            Self::BindDevice(_) => "BindDevice",
        }
    }

    fn code(&self) -> Option<i32> {
        self.errno()
    }
}

wz_runtime_coop::with_heap_link_seams! {
/// What a wait on a socket asks `poll` for: input where `input`, room where `room`.
fn wait_events(input: bool, room: bool) -> libc::c_short {
    let input = if input { libc::POLLIN } else { 0 };
    let room = if room { libc::POLLOUT } else { 0 };
    input | room
}

/// The waits of this platform's sockets ([`LinkWaits`]): one `poll` over the descriptors the
/// links name, made by a thread other than the links' own with nothing of a session held. A
/// descriptor is named by its number and nothing holds it open: one a close freed and a new socket
/// took is polled as that socket, a hint as every answer is, and the step that follows looks again
/// under the session's lock.
#[derive(Debug, Clone, Copy, Default)]
pub struct PosixWaits;

/// The descriptor a wait names to the kernel: `None` for a handle of another stack's.
fn descriptor(on: WaitOn) -> Option<c_int> {
    match on {
        WaitOn::Socket(handle) | WaitOn::Wake(handle) => c_int::try_from(handle).ok(),
        WaitOn::AppLink(_) | WaitOn::Event(_) => None,
    }
}

// The entries of a wait set are marked one bit each of a word (`poll_on`'s wakes).
const _: () = assert!(crate::WAIT_SET_SOCKETS <= u64::BITS as usize);

/// The `poll` entries of one wait, on the waiting thread's stack. None is written before the wait
/// names it: a wait names one or two links far more often than the set's length, and writing the
/// set whole would copy every entry of it on every wait.
type WaitSet = [core::mem::MaybeUninit<libc::pollfd>; crate::WAIT_SET_SOCKETS];

/// A set of `poll` entries none of which is written yet.
const NO_FDS: WaitSet = [core::mem::MaybeUninit::uninit(); crate::WAIT_SET_SOCKETS];

/// What one `poll` came to (`poll_on`).
struct Polled<'s> {
    /// The entries it was made over, each at the place of the wait it names.
    entries: &'s [libc::pollfd],
    /// How many of them it found with an event; `None` where it failed.
    found: Option<usize>,
    /// Whether a wait has no entry the kernel looked at, and the poll was the bounded look.
    look: bool,
}

/// The descriptor of an entry that names nothing: `poll` passes over it and finds no event.
const NO_FD: c_int = -1;

/// One `poll` over what `on` names, in `fds`, for at most `timeout_us`. A wake the poll found
/// ready is made quiet; one it did not look at, or found quiet, is not read.
fn poll_on<'s>(on: &[LinkWait], timeout_us: u64, fds: &'s mut WaitSet) -> Polled<'s> {
    let mut count = 0;
    // A handle this cannot name to the kernel, or one past the set: the bounded look, so it is
    // not starved behind a wait on the others.
    let mut look = on.len() > fds.len();
    // The entries of `fds` that are wakes, a bit each by their place, so a poll that found one
    // ready reads it without walking `on` again.
    let mut wakes = 0u64;
    for (wait, entry) in on.iter().zip(fds.iter_mut()) {
        let fd = descriptor(wait.on).unwrap_or(NO_FD);
        look |= fd == NO_FD;
        entry.write(libc::pollfd {
            fd,
            events: wait_events(wait.input, wait.room),
            revents: 0,
        });
        // Below the set's length, at most the bits of the word (asserted above).
        wakes |= u64::from(matches!(wait.on, WaitOn::Wake(_))) << count;
        count += 1;
    }
    let timeout_us = if look {
        timeout_us.min(LOOK_US)
    } else {
        timeout_us
    };
    let timeout = c_int::try_from(wait_ms(timeout_us)).unwrap_or(c_int::MAX);
    // SAFETY: the loop above wrote the first `count` entries of `fds`, one place each in order,
    // and `count` never passes the set's length; `MaybeUninit<T>` is laid out as `T`.
    let polled: &'s mut [libc::pollfd] = unsafe {
        core::slice::from_raw_parts_mut(fds.as_mut_ptr().cast::<libc::pollfd>(), count)
    };
    // SAFETY: the entries are written and live for the call, and the timeout bounds the wait. A
    // failed or interrupted wait is a quiet link: the step that follows reads and reports the
    // error.
    let found = unsafe { libc::poll(polled.as_mut_ptr(), count as libc::nfds_t, timeout) };
    let found = usize::try_from(found).ok();
    // A wake found ready is made quiet, so the next wait waits for the next word.
    if found.is_some_and(|found| found > 0) {
        let mut left = wakes;
        while left != 0 {
            let at = left.trailing_zeros() as usize;
            // The lowest bit, which the line above read, is cleared.
            left &= left - 1;
            if let Some(entry) = polled.get(at).filter(|entry| entry.revents != 0) {
                drain(entry.fd);
            }
        }
    }
    Polled {
        entries: polled,
        found,
        look,
    }
}

impl LinkWaits for PosixWaits {
    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        if on.is_empty() {
            return;
        }
        let mut fds = NO_FDS;
        let _ = poll_on(on, timeout_us, &mut fds);
    }

    /// The entries `poll` found with an event, any event (an error or a hang-up is one the step
    /// reads), and every entry it could not name to the kernel, whose wait was the bounded look.
    /// A poll that failed tells nothing, so every entry is answered.
    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        if on.is_empty() {
            return 0;
        }
        let mut fds = NO_FDS;
        let Polled {
            entries,
            found,
            look,
        } = poll_on(on, timeout_us, &mut fds);
        let most = match found {
            Some(found) if !look => found,
            Some(_) => on.len(),
            None => return on.len(),
        };
        crate::front_the_ready(on, most, |at, _| {
            entries
                .get(at)
                .is_none_or(|entry| entry.revents != 0 || entry.fd == NO_FD)
        })
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        match on {
            WaitOn::Socket(handle) => {
                c_int::try_from(handle).map_or(true, |fd| poll_writable(fd, timeout_us))
            }
            // Not a socket that takes bytes: the send that follows answers.
            WaitOn::AppLink(_) | WaitOn::Wake(_) | WaitOn::Event(_) => true,
        }
    }

    // An eventfd where the host has one, else a pipe: made once for a session, and closed when
    // the session lets go of it, after every holder of its waker. Refused where the host gave no
    // descriptor for it, as a process out of them is.
    type Wake = FdWake;

    fn wake(&self) -> Result<Option<FdWake>, wz_runtime_coop::session_drive::WakeRefused> {
        FdWake::made()
    }

    // One of its own: a poll that finds a wake ready makes it quiet for every other.
    fn bell(&self) -> Result<Option<FdWake>, wz_runtime_coop::session_drive::WakeRefused> {
        FdWake::made()
    }

    // The kernel's own set where it registers a socket once (`ready`); elsewhere none, and the
    // session's reader keeps gathering its waits.
    #[cfg(all(
        feature = "alloc",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    fn ready_set(
        &self,
    ) -> Result<Option<wz_runtime_coop::session_drive::AnySet>, wz_session_core::link::HeapRefused> {
        ready::KernelSet::made()
            .map(wz_runtime_coop::session_drive::AnySet::try_new)
            .transpose()
    }

    // The kernel's set is made wherever it registers a socket once; a make the kernel refuses
    // (out of descriptors) answers no set then, and the link stays with the seat.
    #[cfg(all(
        feature = "alloc",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    fn makes_ready_sets(&self) -> bool {
        true
    }
}

/// How many bytes one read of a wake takes: the count an eventfd is read as, and of a pipe as many of
/// its writes as come together.
const WAKE_READ: usize = if cfg!(any(target_os = "linux", target_os = "android")) {
    core::mem::size_of::<u64>()
} else {
    64
};

/// Read what `fd`, a wake's read end, holds until it holds nothing: the wake is quiet again.
fn drain(fd: c_int) {
    // No more than a read takes: it stands in the frame of every wait.
    let mut buf = [0u8; WAKE_READ];
    loop {
        // SAFETY: a live buffer of its length, on the caller's non-blocking descriptor.
        let read = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if read <= 0 {
            return;
        }
    }
}

/// A wake of [`PosixWaits`]: a descriptor a wait polls, ready once a waker writes to it. It owns
/// its descriptors and closes them when dropped; its waker is the write end's number and counts
/// nothing (`FD_WAKER`), so it takes no memory.
pub struct FdWake {
    read: c_int,
    write: c_int,
}

impl FdWake {
    /// An eventfd (Linux, Android): one descriptor both read and written, which never blocks. The
    /// `errno` of the call where the host made none.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn open() -> Result<Self, c_int> {
        // SAFETY: value arguments; the call makes a descriptor or fails.
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        Self::of_event(fd)
    }

    /// The wake of the eventfd `fd`, or the `errno` of the call that made it where that failed (`fd`
    /// below zero). A wake is made only of a descriptor that was made: one made of a failure and let
    /// go of would close a descriptor no one owns, and leave `errno` naming that close and not the
    /// failure.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn of_event(fd: c_int) -> Result<Self, c_int> {
        if fd < 0 {
            Err(errno())
        } else {
            Ok(Self { read: fd, write: fd })
        }
    }

    /// A pipe, both ends non-blocking and closed on exec, where the host has no eventfd. The `errno`
    /// of the call that failed where the host made none.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    fn open() -> Result<Self, c_int> {
        let mut ends = [0 as c_int; 2];
        // SAFETY: a live array of two descriptors, which the call writes.
        if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
            return Err(errno());
        }
        let [read, write] = ends;
        let wake = Self { read, write };
        for fd in ends {
            if set_nonblocking(fd, true).is_err() || set_close_on_exec(fd).is_err() {
                // Read before `wake` closes the ends, which writes it anew.
                return Err(errno());
            }
        }
        Ok(wake)
    }

    /// [`Self::open`] as the session asks for it, its refusal by the host's code.
    fn made() -> Result<Option<Self>, wz_runtime_coop::session_drive::WakeRefused> {
        let made = Self::open().map_err(|errno| wz_runtime_coop::session_drive::WakeRefused::NoWait {
            code: u32::from_ne_bytes(errno.to_ne_bytes()),
        });
        made.map(Some)
    }
}

/// Write to the wake whose write end is `fd`. A wake that finds the descriptor full is ready
/// already, which is all a waker is for.
fn write_wake(fd: c_int) {
    let one = 1u64.to_ne_bytes();
    // SAFETY: a live buffer of its length, on a wake's non-blocking descriptor, which its owner
    // closes only after every waker of it is let go of (`SessionWake::waker`).
    unsafe { libc::write(fd, one.as_ptr().cast(), one.len()) };
}

/// The waker of an [`FdWake`]: its word is the write end's number, carried as the address of no
/// allocation. A clone copies the word and a drop does nothing, so there is no count to keep.
static FD_WAKER: core::task::RawWakerVTable =
    core::task::RawWakerVTable::new(fd_waker_clone, fd_waker_wake, fd_waker_wake, fd_waker_drop);

/// The word an [`FdWake`]'s waker carries for `fd`, a descriptor's number, which is not negative.
fn fd_word(fd: c_int) -> *const () {
    core::ptr::null::<()>().wrapping_byte_add(usize::try_from(fd).unwrap_or(usize::MAX))
}

unsafe fn fd_waker_clone(data: *const ()) -> core::task::RawWaker {
    core::task::RawWaker::new(data, &FD_WAKER)
}

unsafe fn fd_waker_wake(data: *const ()) {
    // The word is a descriptor's number (`fd_word`), so it fits a `c_int`.
    write_wake(c_int::try_from(data as usize).unwrap_or(-1));
}

unsafe fn fd_waker_drop(_data: *const ()) {}

impl SessionWake for FdWake {
    fn on(&self) -> WaitOn {
        WaitOn::Wake(usize::try_from(self.read).unwrap_or(usize::MAX))
    }

    fn wake(&self) {
        write_wake(self.write);
    }

    unsafe fn waker(&self) -> core::task::Waker {
        // SAFETY: the vtable's functions take the word as `fd_word` makes it and touch no
        // memory through it; the caller lets go of every clone before this wake closes `write`.
        unsafe { core::task::Waker::from_raw(core::task::RawWaker::new(fd_word(self.write), &FD_WAKER)) }
    }
}

impl Drop for FdWake {
    fn drop(&mut self) {
        // SAFETY: this wake's own descriptors, each closed exactly once.
        unsafe { libc::close(self.read) };
        if self.write != self.read {
            // SAFETY: as above, the write end of a pipe.
            unsafe { libc::close(self.write) };
        }
    }
}

/// What a wait on the socket `fd` names it by.
pub(crate) fn wait_on(fd: c_int) -> Option<WaitOn> {
    usize::try_from(fd).ok().map(WaitOn::Socket)
}
}

/// The calling thread's `errno`.
#[cfg(target_os = "linux")]
pub(crate) fn errno() -> c_int {
    // SAFETY: `__errno_location` returns the address of the calling thread's `errno`, valid for
    // the thread's life.
    unsafe { *libc::__errno_location() }
}

/// Wait up to `timeout_us` microseconds for the stream socket `fd` to take more bytes: `true` on
/// `POLLOUT`, or on an error or hang-up the write that follows reports; `false` when the time is
/// up first, or when the wait itself failed otherwise.
// Out of line: a stream's wait for room, its connect's look and the waits' room each ask, and a
// copy inlined in each was larger than the call.
#[inline(never)]
pub(crate) fn poll_writable(fd: c_int, timeout_us: u64) -> bool {
    let timeout_ms = c_int::try_from(timeout_us.div_ceil(1_000)).unwrap_or(c_int::MAX);
    loop {
        let ready = poll_one(fd, libc::POLLOUT, timeout_ms);
        if ready < 0 && errno() == libc::EINTR {
            continue;
        }
        return ready > 0;
    }
}

/// What `poll` tells of a peer that ended its half of a stream while input lies unread before the
/// end, on the systems whose `poll` tells it.
const PEER_ENDED: libc::c_short = {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        libc::POLLRDHUP
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        0
    }
};

/// Wait up to `timeout_us` microseconds for the stream socket `fd` to take more bytes, for its
/// peer to end its half, or, where `input`, for input (`StreamSocket::wait_to_write`), timed on the
/// host's monotonic clock. An error or a hang-up is room, which the write that follows reports. A
/// system that tells of no peer's end tells it as input, which reads as the end.
pub(crate) fn wait_to_write(fd: c_int, timeout_us: u64, input: bool) -> (WriteWake, u64) {
    let asked = if input { libc::POLLIN } else { 0 };
    let started = crate::PosixClock.now_us();
    let mut took_us = 0;
    loop {
        let left_us = timeout_us.saturating_sub(took_us);
        let timeout_ms = c_int::try_from(left_us.div_ceil(1_000)).unwrap_or(c_int::MAX);
        let (ready, told) = polled(fd, libc::POLLOUT | PEER_ENDED | asked, timeout_ms);
        took_us = crate::PosixClock.now_us().saturating_sub(started);
        let woke = if ready < 0 && errno() == libc::EINTR {
            continue;
        } else if ready <= 0 {
            WriteWake::Spent
        } else if told & (libc::POLLOUT | libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            WriteWake::Room
        } else if told & PEER_ENDED != 0 {
            WriteWake::PeerLeft
        } else {
            WriteWake::Input
        };
        return (woke, took_us);
    }
}

/// Wait up to `timeout_ms` milliseconds for the descriptor `fd` to have input. A failed or
/// interrupted wait is a quiet descriptor: the read that follows reads and reports the error.
pub(crate) fn poll_readable(fd: c_int, timeout_ms: c_int) {
    poll_one(fd, libc::POLLIN, timeout_ms);
}

/// One `poll` of `fd` for `events`, as `poll` answers: 1 once an event, an error or a hang-up is
/// there, 0 when the time is up first, negative with `errno` set when the wait failed.
fn poll_one(fd: c_int, events: libc::c_short, timeout_ms: c_int) -> c_int {
    polled(fd, events, timeout_ms).0
}

/// [`poll_one`], with what `poll` told of `fd`.
#[inline(never)]
fn polled(fd: c_int, events: libc::c_short, timeout_ms: c_int) -> (c_int, libc::c_short) {
    let mut pfd = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    // SAFETY: one live `pollfd`; the timeout bounds the wait.
    let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    (ready, pfd.revents)
}

/// The calling thread's `errno`: bionic's `__errno()`, the same address by another name.
#[cfg(target_os = "android")]
pub(crate) fn errno() -> c_int {
    // SAFETY: `__errno` returns the address of the calling thread's `errno`, valid for the
    // thread's life.
    unsafe { *libc::__errno() }
}

/// The calling thread's `errno`.
#[cfg(target_os = "nto")]
pub(crate) fn errno() -> c_int {
    // SAFETY: `__get_errno_ptr` is what Neutrino's `errno` macro reads: the address of the calling
    // thread's `errno`, valid for the thread's life.
    unsafe { *libc::__get_errno_ptr() }
}

/// The calling thread's `errno`.
#[cfg(target_os = "macos")]
pub(crate) fn errno() -> c_int {
    // SAFETY: `__error` is what Darwin's `errno` macro reads: the address of the calling thread's
    // `errno`, valid for the thread's life.
    unsafe { *libc::__error() }
}

/// A socket of `family` and `kind` (`SOCK_DGRAM`, `SOCK_STREAM`) as every socket of this crate is
/// made: closed when the process starts another program, and on macOS one whose write to a stream
/// the peer has closed is the write's error and not a SIGPIPE. The descriptor, or the `errno` of
/// the refusal. Where the kernel takes `SOCK_CLOEXEC` with the kind it is one call; macOS has no
/// such flag, so its socket is made and then set, and closed again when a setting is refused.
pub(crate) fn open_socket(family: c_int, kind: c_int) -> Result<c_int, c_int> {
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: plain system call with value arguments.
        let fd = unsafe { libc::socket(family, kind | libc::SOCK_CLOEXEC, 0) };
        if fd < 0 {
            return Err(errno());
        }
        Ok(fd)
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: plain system call with value arguments.
        let fd = unsafe { libc::socket(family, kind, 0) };
        if fd < 0 {
            return Err(errno());
        }
        match set_close_on_exec(fd).and_then(|()| set_no_sigpipe(fd)) {
            Ok(()) => Ok(fd),
            Err(refused) => {
                // SAFETY: `fd` is this call's own descriptor, closed exactly once.
                unsafe { libc::close(fd) };
                Err(refused)
            }
        }
    }
}

/// Make a write to `fd` after its peer closed the stream fail with `EPIPE` rather than raise
/// SIGPIPE (`SO_NOSIGPIPE`): Darwin's form of the `MSG_NOSIGNAL` the other hosts pass to each send,
/// which a library loaded into a C program, whose SIGPIPE ends the process, must not leave to it.
#[cfg(target_os = "macos")]
pub(crate) fn set_no_sigpipe(fd: c_int) -> Result<(), c_int> {
    set_flag(fd, libc::SOL_SOCKET, libc::SO_NOSIGPIPE)
}

/// Bound every blocking read of `fd` by `ms` milliseconds (`SO_RCVTIMEO`): the `errno` when the
/// kernel refuses.
fn set_receive_timeout_ms(fd: c_int, ms: c_int) -> Result<(), c_int> {
    let timeout = libc::timeval {
        tv_sec: (ms / 1000) as libc::time_t,
        tv_usec: ((ms % 1000) * 1000) as libc::suseconds_t,
    };
    set_option(fd, libc::SOL_SOCKET, libc::SO_RCVTIMEO, &timeout)
}

/// Set the socket option `name` of `level` on `fd` to `value`: the `errno` when the kernel refuses.
#[inline(always)]
pub(crate) fn set_option<T>(fd: c_int, level: c_int, name: c_int, value: &T) -> Result<(), c_int> {
    let len = size_of::<T>() as libc::socklen_t;
    // SAFETY: `value` is a live `T` and the length passed is its size.
    unsafe { set_option_bytes(fd, level, name, (value as *const T).cast(), len) }
}

/// [`set_option`] of the `len` bytes at `value`. Out of line: the options are of many types, and
/// each would carry the call and the read of `errno` of its own.
///
/// # Safety
///
/// `value` points to `len` readable bytes.
#[inline(never)]
unsafe fn set_option_bytes(
    fd: c_int,
    level: c_int,
    name: c_int,
    value: *const libc::c_void,
    len: libc::socklen_t,
) -> Result<(), c_int> {
    // SAFETY: the caller states the bytes, which the call only reads.
    if unsafe { libc::setsockopt(fd, level, name, value, len) } == 0 {
        Ok(())
    } else {
        Err(errno())
    }
}

/// The bytes the kernel says the buffer `name` (`SO_SNDBUF`, `SO_RCVBUF`) of `fd` holds; `None` where it
/// refuses to say.
pub(crate) fn buffer_held(fd: c_int, name: c_int) -> Option<c_int> {
    let mut held: c_int = 0;
    let mut len = size_of::<c_int>() as libc::socklen_t;
    // SAFETY: `held` and `len` are live and writable, and `len` is `held`'s size.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            name,
            (&mut held as *mut c_int).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(held)
}

/// Switch the boolean socket option `name` of `level` on for `fd`. Out of line: every socket a
/// stack opens sets its flags here, one body for the call and the read of `errno`.
#[inline(never)]
pub(crate) fn set_flag(fd: c_int, level: c_int, name: c_int) -> Result<(), c_int> {
    set_option(fd, level, name, &(1 as c_int))
}

/// Make `fd` non-blocking or blocking (`fcntl(F_SETFL, O_NONBLOCK)`): the `errno` when the kernel
/// refuses. A socket is made this way and not by a flag of `socket`, which Neutrino does not have:
/// the one call is the same on both kernels, and a connection a listener hands over where the
/// kernel's accept takes no flags ([`ACCEPT_SETS_FLAGS`]) is made non-blocking here whether that
/// accept passed the listener's flag on (the BSD one does) or not. Out of line: a dial, its
/// connection made and each port's socket set it, and the two calls with their reads of `errno`
/// are one copy.
#[inline(never)]
pub(crate) fn set_nonblocking(fd: c_int, on: bool) -> Result<(), c_int> {
    // SAFETY: plain system call with value arguments.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(errno());
    }
    let wanted = if on {
        flags | libc::O_NONBLOCK
    } else {
        flags & !libc::O_NONBLOCK
    };
    // SAFETY: plain system call with value arguments.
    if wanted != flags && unsafe { libc::fcntl(fd, libc::F_SETFL, wanted) } < 0 {
        return Err(errno());
    }
    Ok(())
}

/// Whether the kernel's accept makes the connection it hands over close-on-exec and non-blocking
/// itself (Linux's `accept4`): where it does not, its caller sets both (`set_close_on_exec`,
/// `set_nonblocking`), as a dialled socket has them.
pub(crate) const ACCEPT_SETS_FLAGS: bool = cfg!(target_os = "linux");

/// Take the connection waiting on the listening socket `fd`, asking no peer name: its descriptor,
/// close-on-exec and non-blocking where [`ACCEPT_SETS_FLAGS`], or a negative one with `errno` set.
#[inline(always)]
pub(crate) fn accept_on_port(fd: c_int) -> c_int {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: a null address and length ask for no peer name; the descriptor is the caller's
        // listener's.
        unsafe {
            libc::accept4(
                fd,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            )
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        // SAFETY: a null address and length ask for no peer name; the descriptor is the caller's
        // listener's.
        unsafe { libc::accept(fd, core::ptr::null_mut(), core::ptr::null_mut()) }
    }
}

/// Close `fd` when the process starts another program (`FD_CLOEXEC`): the `errno` when the kernel
/// refuses.
pub(crate) fn set_close_on_exec(fd: c_int) -> Result<(), c_int> {
    // SAFETY: plain system call with value arguments.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Err(errno());
    }
    Ok(())
}

/// The kernel's family number of `at`: `AF_INET` or `AF_INET6`.
pub(crate) fn family_of(at: &SocketAddr) -> c_int {
    match at {
        SocketAddr::V4(_) => libc::AF_INET,
        SocketAddr::V6(_) => libc::AF_INET6,
    }
}

/// Room for a socket address of either family, and for no other: a `sockaddr_storage` is four times
/// as wide, and would lie so on the frame of each datagram sent.
#[repr(C)]
#[derive(Clone, Copy)]
union EitherFamily {
    v4: libc::sockaddr_in,
    v6: libc::sockaddr_in6,
}

/// The length of the room, which a call that writes an address reads.
const ROOM_LEN: libc::socklen_t = size_of::<EitherFamily>() as libc::socklen_t;

/// A socket address as the kernel reads and writes it, of either family: the room for a
/// `sockaddr_in` or a `sockaddr_in6` ([`EitherFamily`]), and the length of the one it holds. The one
/// conversion between it and [`SocketAddr`], both ways.
pub(crate) struct RawAddr {
    storage: EitherFamily,
    len: libc::socklen_t,
}

impl RawAddr {
    /// `at` in the kernel's form, for a call that reads an address (`bind`, `connect`, `sendto`).
    ///
    /// Out of line, as [`socket_addr_at`] and [`name_of`] are: each opener and each send
    /// would otherwise carry its own copy of both families' conversion, where the one system call
    /// beside it costs far more than the call.
    #[inline(never)]
    pub(crate) fn of(at: SocketAddr) -> Self {
        // Written over the empty room, so what the address does not cover is zero.
        let mut this = Self::empty();
        let len = match at {
            SocketAddr::V4(v4) => {
                let sin = libc::sockaddr_in {
                    // Neutrino's and macOS's socket address, as the BSDs', carries its own length.
                    #[cfg(any(target_os = "nto", target_os = "macos"))]
                    sin_len: size_of::<libc::sockaddr_in>() as u8,
                    sin_family: libc::AF_INET as libc::sa_family_t,
                    sin_port: v4.port().to_be(),
                    sin_addr: libc::in_addr {
                        s_addr: u32::from_ne_bytes(v4.ip().octets()),
                    },
                    sin_zero: [0; 8],
                };
                this.storage.v4 = sin;
                size_of::<libc::sockaddr_in>()
            }
            SocketAddr::V6(v6) => {
                // SAFETY: an all-zero `sockaddr_in6` is a valid value of it; the fields are set
                // below, and what is not set (the BSD length aside) is zero as the kernel wants.
                let mut sin6: libc::sockaddr_in6 = unsafe { core::mem::zeroed() };
                #[cfg(any(target_os = "nto", target_os = "macos"))]
                {
                    sin6.sin6_len = size_of::<libc::sockaddr_in6>() as u8;
                }
                sin6.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                sin6.sin6_port = v6.port().to_be();
                sin6.sin6_flowinfo = v6.flowinfo();
                sin6.sin6_addr.s6_addr = v6.ip().octets();
                sin6.sin6_scope_id = v6.scope_id();
                this.storage.v6 = sin6;
                size_of::<libc::sockaddr_in6>()
            }
        };
        this.len = len as libc::socklen_t;
        this
    }

    /// Room for an address of either family, for a call that writes one (`recvfrom`,
    /// `getsockname`, `accept`).
    #[inline]
    pub(crate) fn empty() -> Self {
        Self {
            // SAFETY: all zeroes are a valid value of either family's form.
            storage: unsafe { core::mem::zeroed() },
            len: ROOM_LEN,
        }
    }

    /// The address, for a call that reads it.
    pub(crate) fn as_ptr(&self) -> *const libc::sockaddr {
        (&self.storage as *const EitherFamily).cast()
    }

    /// The address, for a call that writes it.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut libc::sockaddr {
        (&mut self.storage as *mut EitherFamily).cast()
    }

    /// The length a call reads.
    pub(crate) fn size(&self) -> libc::socklen_t {
        self.len
    }

    /// The length a call that writes the address reads as the room it has and sets to the length
    /// it wrote.
    pub(crate) fn size_mut(&mut self) -> &mut libc::socklen_t {
        &mut self.len
    }

    /// The address the kernel wrote, or `None` for a family other than the two (no socket here
    /// has one) ([`socket_addr_at`]).
    pub(crate) fn to_socket_addr(&self) -> Option<SocketAddr> {
        // SAFETY: the storage holds `len` bytes the kernel wrote, is larger than a `sockaddr`
        // and is aligned for every family's form.
        unsafe { socket_addr_at(self.as_ptr(), self.len) }
    }
}

/// The address `len` bytes at `addr` hold in the kernel's form, or `None` for a family other
/// than the two (no socket here has one) or a length short of its family's form. The flow label
/// is left out: it is a field of a packet and not of an end, and a link compares its peer by
/// address, port and scope. The one conversion from the kernel's form, for an address the kernel
/// wrote into a [`RawAddr`] and for one the resolver answered in its own list alike. Out of line,
/// as [`RawAddr::of`] is.
///
/// # Safety
///
/// `addr` points to at least a `sockaddr`'s bytes and to `len` readable bytes, aligned as the
/// form of the family it names, as the kernel and `getaddrinfo` write an address.
#[inline(never)]
pub(crate) unsafe fn socket_addr_at(
    addr: *const libc::sockaddr,
    len: libc::socklen_t,
) -> Option<SocketAddr> {
    // SAFETY: `addr` points to a `sockaddr`'s bytes, as the caller states.
    match c_int::from(unsafe { (*addr).sa_family }) {
        libc::AF_INET if len as usize >= size_of::<libc::sockaddr_in>() => {
            // SAFETY: an `AF_INET` address is a `sockaddr_in`, whose bytes the length holds and
            // for which the caller states the address is aligned.
            let sin = unsafe { &*addr.cast::<libc::sockaddr_in>() };
            Some(SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::from(sin.sin_addr.s_addr.to_ne_bytes()),
                u16::from_be(sin.sin_port),
            )))
        }
        libc::AF_INET6 if len as usize >= size_of::<libc::sockaddr_in6>() => {
            // SAFETY: as for the IPv4 form, an `AF_INET6` address being a `sockaddr_in6`.
            let sin6 = unsafe { &*addr.cast::<libc::sockaddr_in6>() };
            Some(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::from(sin6.sin6_addr.s6_addr),
                u16::from_be(sin6.sin6_port),
                0,
                sin6.sin6_scope_id,
            )))
        }
        _ => None,
    }
}

/// The addresses the host's resolver (`getaddrinfo`) answers for the host `name`, each at its
/// port, written to the front of `found` in its order: how many, `0` when it answers none or
/// fails. Asked as zenoh-pico asks it for a locator's host, of every family the host has and of
/// the stream kind alone (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `hints.ai_family = PF_UNSPEC`), so that each address of a record is answered once and not
/// once for each kind; the answer is walked as that open walks it, in its order, each address
/// read in place. A host written as an address in the strict form is that address alone
/// ([`numeric_address`]), as the resolver would answer it, and the resolver is not asked.
pub(crate) fn resolve(name: &NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
    let text = crate::resolve::terminated(name);
    // SAFETY: an all-zero `sockaddr_in6` and an all-zero `addrinfo` are valid values of them:
    // no family, no flags, null pointers.
    let (mut numeric, mut one): (libc::sockaddr_in6, libc::addrinfo) =
        unsafe { (core::mem::zeroed(), core::mem::zeroed()) };
    let mut answers: *mut libc::addrinfo = core::ptr::null_mut();
    // An address in the strict form is the one answer the resolver would make for it, read
    // without the resolver, whose code and tables a numeric dial then never makes resident; it
    // is a list of that one answer, read as the resolver's list is.
    let list: *const libc::addrinfo = match numeric_address(&text, &mut numeric) {
        Some(len) => {
            one.ai_addr = core::ptr::addr_of_mut!(numeric).cast();
            one.ai_addrlen = len;
            &one
        }
        None => {
            // SAFETY: as above, an all-zero `addrinfo` is a valid value of it.
            let mut hints: libc::addrinfo = unsafe { core::mem::zeroed() };
            hints.ai_family = libc::AF_UNSPEC;
            hints.ai_socktype = libc::SOCK_STREAM;
            // SAFETY: `text` ends in a 0 byte, `hints` is live for the call, and the call writes
            // `answers`, which is freed below once read.
            let failed = unsafe {
                libc::getaddrinfo(
                    text.as_ptr().cast(),
                    core::ptr::null(),
                    &hints,
                    &mut answers,
                )
            } != 0;
            if failed {
                return 0;
            }
            answers
        }
    };
    // SAFETY: the resolver's list, live until it is freed below, or the one answer over
    // `numeric`, both live here.
    let count = unsafe { read_answers(list, name.port(), found) };
    if !answers.is_null() {
        // SAFETY: `answers` is the list the call made, freed once, and nothing read of it is
        // held.
        unsafe { libc::freeaddrinfo(answers) };
    }
    count
}

/// The address the terminated host `text` writes in the strict form of the C library's address
/// reader (`inet_pton`), written into `at` in its family's form as the resolver writes an answer
/// (an IPv4 address as a `sockaddr_in` at its front): its length. A text with a colon is read as
/// an IPv6 address without a scope, any other as four decimal numbers of an IPv4 address, none
/// written with a leading zero ([`led_by_zero`]); `getaddrinfo` answers such a text with that one
/// address of the stream kind, as it reads it by the same reader. Every other text, a name, a scope or a short or
/// octal IPv4 form, is `None`, the resolver's to read by its own grammar. Kept out of line so the
/// dial of each kind of link calls the one body.
#[inline(never)]
fn numeric_address(text: &[u8], at: &mut libc::sockaddr_in6) -> Option<libc::socklen_t> {
    // POSIX's strict reader of an address, which the `libc` crate does not declare.
    extern "C" {
        fn inet_pton(family: c_int, text: *const libc::c_char, address: *mut libc::c_void)
            -> c_int;
    }
    let at: *mut libc::sockaddr_in6 = at;
    let (family, address, len) = if text.contains(&b':') {
        (
            libc::AF_INET6,
            // SAFETY: `at` is a live `sockaddr_in6`; only the place of its field is taken.
            unsafe { core::ptr::addr_of_mut!((*at).sin6_addr) }.cast::<libc::c_void>(),
            size_of::<libc::sockaddr_in6>(),
        )
    } else {
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        if led_by_zero(text) {
            return None;
        }
        let sin = at.cast::<libc::sockaddr_in>();
        (
            libc::AF_INET,
            // SAFETY: a `sockaddr_in` is shorter than a `sockaddr_in6` and as aligned, so it lies
            // inside `at`; only the place of its field is taken.
            unsafe { core::ptr::addr_of_mut!((*sin).sin_addr) }.cast::<libc::c_void>(),
            size_of::<libc::sockaddr_in>(),
        )
    };
    // SAFETY: `text` ends in a 0 byte and `address` holds the bytes an address of `family` is
    // written in.
    if unsafe { inet_pton(family, text.as_ptr().cast(), address) } != 1 {
        return None;
    }
    // SAFETY: every socket address begins with the header that names its family, inside `at`.
    unsafe { (*at.cast::<libc::sockaddr>()).sa_family = family as libc::sa_family_t };
    Some(len as libc::socklen_t)
}

/// Whether a number of the dotted text `text` has a zero before its other digits. Darwin's strict
/// reader takes such a number for a decimal one where its resolver takes it for an octal one, so the
/// two answer two addresses; Linux's refuses it.
#[cfg(any(test, not(any(target_os = "linux", target_os = "android"))))]
fn led_by_zero(text: &[u8]) -> bool {
    text.split(|byte| *byte == b'.')
        .any(|number| matches!(number, [b'0', b'0'..=b'9', ..]))
}

/// The addresses of the resolver's answers from `first` on, each at `port`, written to the front
/// of `found` in their order, past each answer with no address or of a family other than the two:
/// how many. The resolver was asked for no service, so an answer names no port, and the one the
/// name is dialled at is written in.
///
/// # Safety
///
/// `first` is null or the first of a list of answers linked by `ai_next`, each with a null
/// `ai_addr` or one of `ai_addrlen` bytes in its family's form and aligned for it, all live for
/// the call, as `getaddrinfo` makes them.
unsafe fn read_answers(first: *const libc::addrinfo, port: u16, found: &mut [SocketAddr]) -> usize {
    let mut count: usize = 0;
    let mut next = first;
    // SAFETY: `next` is null or an answer of the list, live for the call.
    while let (Some(answer), Some(place)) = (unsafe { next.as_ref() }, found.get_mut(count)) {
        next = answer.ai_next.cast_const();
        if answer.ai_addr.is_null() {
            continue;
        }
        // SAFETY: a non-null `ai_addr` is the resolver's address of `ai_addrlen` bytes, in the
        // form of its family and aligned for it.
        if let Some(mut at) = unsafe { socket_addr_at(answer.ai_addr, answer.ai_addrlen) } {
            at.set_port(port);
            *place = at;
            // `count` names a place of `found`, so the sum does not wrap.
            count = count.wrapping_add(1);
        }
    }
    count
}

/// Bind or connect `fd` to `at`: `call` is `libc::bind` or `libc::connect`, handed `at` in the
/// kernel's form. The `errno` when the call fails. The one way a socket here is given an address,
/// so each opener calls it and carries no conversion of its own.
#[inline(never)]
pub(crate) fn call_at(
    fd: c_int,
    at: SocketAddr,
    call: unsafe extern "C" fn(c_int, *const libc::sockaddr, libc::socklen_t) -> c_int,
) -> Result<(), c_int> {
    let raw = RawAddr::of(at);
    // SAFETY: `raw` is a live socket address of the length passed, which `call` only reads.
    if unsafe { call(fd, raw.as_ptr(), raw.size()) } == 0 {
        Ok(())
    } else {
        Err(errno())
    }
}

/// Write the address a `getsockname` or `getpeername` of `fd` reports where the socket keeps it,
/// `at`, left as it was with the `errno` when the call fails and `EAFNOSUPPORT` when it names a
/// family other than the two.
#[inline(never)]
pub(crate) fn name_of(
    fd: c_int,
    call: unsafe extern "C" fn(c_int, *mut libc::sockaddr, *mut libc::socklen_t) -> c_int,
    at: &mut SocketAddr,
) -> Result<(), c_int> {
    let mut name = RawAddr::empty();
    // SAFETY: `name`'s storage and length are live and writable, and the length is its size.
    let rc = unsafe { call(fd, name.as_mut_ptr(), name.size_mut()) };
    if rc != 0 {
        return Err(errno());
    }
    *at = name.to_socket_addr().ok_or(libc::EAFNOSUPPORT)?;
    Ok(())
}

/// The address `fd`, a socket bound already and connected to no stream, is bound to, as the kernel
/// keeps it for the socket's life: the sockets here keep no copy of it. A system call, so it is
/// asked where a socket is set up and where a link or a port is reported, never once a datagram.
/// Such a socket always names its address; the unspecified one stands for none. Out of line: every
/// socket that names its address asks here.
#[inline(never)]
pub(crate) fn bound_at(fd: c_int) -> SocketAddr {
    let mut at = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
    // A failed call leaves `at` as it is.
    let _ = name_of(fd, libc::getsockname, &mut at);
    at
}

/// One UDP socket on the host, of the family of the address it is bound to, with every blocking
/// read of it bounded by [`SERVICE_WAIT_MS`].
pub struct PosixUdpSocket {
    fd: c_int,
}

/// Bind `fd` to the device `iface` names, so it sends and receives by that device alone. The kernel
/// reads the name by the length passed.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[inline]
pub(crate) fn bind_device(fd: c_int, iface: &str) -> Result<(), PosixNetError> {
    // SAFETY: the name's bytes are live for the call and the length passed is theirs.
    unsafe {
        set_option_bytes(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            iface.as_ptr().cast(),
            iface.len() as libc::socklen_t,
        )
    }
    .map_err(PosixNetError::BindDevice)
}

/// See the form of this function for Linux: this host binds no socket to a device, so the name is
/// passed over and told.
#[cfg(all(
    feature = "link-socket-place",
    not(any(target_os = "linux", target_os = "android"))
))]
pub(crate) fn bind_device(_fd: c_int, iface: &str) -> Result<(), PosixNetError> {
    wz_runtime_coop::socket_place::tell_unbound(iface);
    Ok(())
}

/// Mark what `fd`, an IPv4 socket where `ipv4` and an IPv6 one otherwise, sends with the traffic
/// class `class`, as written: `IP_TOS` or `IPV6_TCLASS`. `Ok(false)` where the kernel's IPv6 socket
/// is not marked here (Neutrino), and nothing is set.
#[cfg(any(feature = "host-multicast", feature = "link-socket-place"))]
pub(crate) fn set_traffic_class(fd: c_int, ipv4: bool, class: u32) -> Result<bool, PosixNetError> {
    let (level, name) = if ipv4 {
        (libc::IPPROTO_IP, libc::IP_TOS)
    } else {
        #[cfg(target_os = "nto")]
        return Ok(false);
        #[cfg(not(target_os = "nto"))]
        (libc::IPPROTO_IPV6, libc::IPV6_TCLASS)
    };
    set_option(fd, level, name, &(class as c_int))
        .map(|()| true)
        .map_err(PosixNetError::MulticastOption)
}

impl PosixUdpSocket {
    /// A socket of `at`'s family bound to `at`, opened by the host's own calls: what every stack
    /// of these sockets binds through ([`DatagramSocket::bind`]), whose network is the host's.
    pub fn bind(at: SocketAddr) -> Result<Self, PosixNetError> {
        Self::open(at, false)
    }

    /// A socket of `at`'s family bound at `at`'s port to the first address of that family of the
    /// interface named `iface`, as zenoh-pico's POSIX open binds a unicast UDP socket whose
    /// endpoint names an interface (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
    /// `static z_result_t _z_udp_posix_configure_interface(`); an IPv6 address is bound in the
    /// interface's zone, which only a link-local one reads. An interface absent, down, or with no
    /// address of the family is [`PosixNetError::NoInterface`], where pico's open fails.
    // Pico's open sets the socket's multicast egress as well, which a socket that sends to the one
    // peer it dialled never reads.
    pub fn bind_on_interface(mut at: SocketAddr, iface: &str) -> Result<Self, PosixNetError> {
        let Ok(Some(interface)) = crate::interfaces::interface_named(iface, at.is_ipv6()) else {
            return Err(PosixNetError::NoInterface);
        };
        at.set_ip(interface.address);
        if let SocketAddr::V6(v6) = &mut at {
            v6.set_scope_id(interface.index);
        }
        Self::bind(at)
    }

    /// Bind this socket to the device `iface` names, so it sends and receives by that device
    /// alone, as zenoh's UDP link does on Linux and Android
    /// (`commons/zenoh-util/src/net/mod.rs` @ `socket.bind_device(Some(iface.as_bytes()))?;`), which
    /// passes the name by its length too.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn bind_to_device(&self, iface: &str) -> Result<(), PosixNetError> {
        bind_device(self.fd, iface)
    }

    /// A socket bound to `at`; `shared` sets `SO_REUSEADDR` and `SO_REUSEPORT` first, which is
    /// what lets a group's receiver bind the port another member on this host already holds.
    fn open(at: SocketAddr, shared: bool) -> Result<Self, PosixNetError> {
        let this = Self::unbound(at)?;
        if shared {
            this.share_address()?;
            this.share_port()?;
        }
        this.bind_at(at)
    }

    /// A socket of `at`'s family, bound to nothing yet.
    fn unbound(at: SocketAddr) -> Result<Self, PosixNetError> {
        let fd = open_socket(family_of(&at), libc::SOCK_DGRAM).map_err(PosixNetError::Socket)?;
        // Owned from here, so an early return closes it.
        let this = Self { fd };
        if let Err(e) = set_receive_timeout_ms(fd, SERVICE_WAIT_MS) {
            return Err(PosixNetError::ReceiveTimeout(e));
        }
        Ok(this)
    }

    fn share_address(&self) -> Result<(), PosixNetError> {
        set_flag(self.fd, libc::SOL_SOCKET, libc::SO_REUSEADDR).map_err(PosixNetError::ReuseAddr)
    }

    fn share_port(&self) -> Result<(), PosixNetError> {
        set_flag(self.fd, libc::SOL_SOCKET, libc::SO_REUSEPORT).map_err(PosixNetError::ReusePort)
    }

    fn bind_at(self, at: SocketAddr) -> Result<Self, PosixNetError> {
        call_at(self.fd, at, libc::bind).map_err(PosixNetError::Bind)?;
        Ok(self)
    }

    /// Ask the kernel for a receive buffer of `bytes` bytes, its answer passed over.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn ask_receive_buffer(&self, bytes: u32) {
        let asked = c_int::try_from(bytes).unwrap_or(c_int::MAX);
        let _ = set_option(self.fd, libc::SOL_SOCKET, libc::SO_RCVBUF, &asked);
    }

    /// The descriptor, for a test that reads an option back.
    #[cfg(test)]
    pub(crate) fn fd(&self) -> c_int {
        self.fd
    }

    /// One `recvmsg` with `flags`, into `buf`: what it took, `Ok(None)` when the call answered
    /// "nothing yet" (`EAGAIN`, which is what a receive timeout and `MSG_DONTWAIT` both leave)
    /// or was interrupted by a signal, any other failure as an error. A datagram longer than `buf`
    /// is the buffer's length, told cut by the `MSG_TRUNC` the kernel sets in the header's flags,
    /// in the same call. A datagram whose source the kernel names in a family other than the
    /// socket's two is an error too: there is no end to judge it by. Where the datagram was sent is
    /// told of a socket that asked ([`DatagramSocket::tell_destinations`]).
    // Out of line: both receives call it, and a copy inlined in each is larger than the call.
    #[inline(never)]
    fn receive(&self, buf: &mut [u8], flags: c_int) -> Result<Option<Received>, PosixNetError> {
        let mut src = RawAddr::empty();
        let mut iov = libc::iovec {
            iov_base: buf.as_mut_ptr().cast(),
            iov_len: buf.len(),
        };
        // SAFETY: an all-zero `msghdr` is a valid value of it: no name, no data, no control.
        let mut msg: libc::msghdr = unsafe { core::mem::zeroed() };
        msg.msg_name = src.as_mut_ptr().cast();
        msg.msg_namelen = *src.size_mut();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        #[cfg(all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ))]
        let mut control = [0u64; DESTINATION_WORDS];
        #[cfg(all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ))]
        if Destination::KEPT {
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = core::mem::size_of_val(&control) as _;
        }
        // SAFETY: `buf`, `src` and `control`, the only buffers `msg` names, are live and writable
        // for the lengths it gives.
        let got = unsafe { libc::recvmsg(self.fd, &mut msg, flags) };
        if got < 0 {
            return match errno() {
                // A connected socket reports a port unreachable its peer's host answered a sent
                // datagram with here, once: that datagram is lost, and the link waits on as one
                // that never connected, which hears no such report, does.
                libc::EAGAIN | libc::EINTR | libc::ECONNREFUSED => Ok(None),
                other => Err(PosixNetError::Recv(other)),
            };
        }
        *src.size_mut() = msg.msg_namelen;
        let from = src
            .to_socket_addr()
            .ok_or(PosixNetError::Recv(libc::EAFNOSUPPORT))?;
        let len = got as usize;
        #[cfg(all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ))]
        let to = if Destination::KEPT {
            // SAFETY: the kernel filled `msg`, whose control buffer is live.
            Destination::told(unsafe { wz_dgram_dest::answer_address(&msg) })
        } else {
            Destination::UNTOLD
        };
        #[cfg(not(all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        )))]
        let to = Destination::UNTOLD;
        let got = if msg.msg_flags & libc::MSG_TRUNC != 0 {
            Received::cut_to(len, from)
        } else {
            Received::whole(len, from)
        };
        Ok(Some(got.sent_to(to)))
    }
}

/// The words of the control buffer a receive gives the kernel: the destination's in the builds that
/// keep one ([`Destination::KEPT`]), none in any other.
#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
const DESTINATION_WORDS: usize = if Destination::KEPT {
    wz_dgram_dest::DESTINATION_WORDS
} else {
    0
};

/// What a datagram of a burst ([`Rooms::take`]) is read with beside its header, which names both:
/// the slot of the caller's buffer it is read into and the room its source is written to.
#[cfg(all(
    feature = "group-rx-burst",
    not(feature = "group-destinations"),
    any(target_os = "linux", target_os = "android")
))]
struct Room {
    iov: libc::iovec,
    src: RawAddr,
}

/// The headers and rooms of a group's burst of up to `N` datagrams in one `recvmmsg`
/// ([`Rooms::take`]), on the stack of its caller.
#[cfg(all(
    feature = "group-rx-burst",
    not(feature = "group-destinations"),
    any(target_os = "linux", target_os = "android")
))]
struct Rooms<const N: usize> {
    headers: [libc::mmsghdr; N],
    rooms: [Room; N],
}

#[cfg(all(
    feature = "group-rx-burst",
    not(feature = "group-destinations"),
    any(target_os = "linux", target_os = "android")
))]
impl<const N: usize> Rooms<N> {
    /// Rooms that name nothing yet; the receive writes what each names.
    #[inline(always)]
    fn new() -> Self {
        // SAFETY: an all-zero value of each field is a valid one: no name, no buffer, no
        // message, a length of 0.
        unsafe { core::mem::zeroed() }
    }

    /// Up to `N` datagrams of `socket` in one `recvmmsg` with `flags`: the `i`th into the
    /// `i`th of the slots of `width` bytes `buf` is cut into, and told to `each` with `i` as
    /// [`PosixUdpSocket::receive`] tells one, in the order taken. How many were taken: 0 when the
    /// call answered "nothing yet" or was interrupted. With `MSG_WAITFORONE` the first waits and
    /// the rest are taken only where queued already. A width of 0 is one room of no bytes, which
    /// takes a datagram as cut whole.
    #[inline(always)]
    fn take(
        &mut self,
        socket: &PosixUdpSocket,
        buf: &mut [u8],
        width: usize,
        flags: c_int,
        mut each: impl FnMut(usize, Received),
    ) -> Result<usize, PosixNetError> {
        let fit = buf.len().checked_div(width).unwrap_or(1);
        let mut slots = 0usize;
        for (at, (header, room)) in self
            .headers
            .iter_mut()
            .zip(self.rooms.iter_mut())
            .enumerate()
        {
            if at >= fit {
                break;
            }
            room.iov = libc::iovec {
                iov_base: buf.as_mut_ptr().wrapping_add(at * width).cast(),
                iov_len: width,
            };
            *room.src.size_mut() = ROOM_LEN;
            let msg = &mut header.msg_hdr;
            msg.msg_name = room.src.as_mut_ptr().cast();
            msg.msg_namelen = room.src.size();
            msg.msg_iov = &mut room.iov;
            msg.msg_iovlen = 1;
            slots += 1;
        }
        if slots == 0 {
            return Ok(0);
        }
        // SAFETY: the first `slots` headers name buffers that are live and writable for the
        // lengths they give, slots of `buf` and the rooms' sources, and the host writes no
        // header past them.
        let got = unsafe {
            libc::recvmmsg(
                socket.fd,
                self.headers.as_mut_ptr(),
                slots as libc::c_uint,
                flags as _,
                core::ptr::null_mut(),
            )
        };
        if got < 0 {
            return match errno() {
                libc::EAGAIN | libc::EINTR => Ok(0),
                other => Err(PosixNetError::Recv(other)),
            };
        }
        let got = (got as usize).min(slots);
        for (at, (header, room)) in self
            .headers
            .iter()
            .zip(self.rooms.iter_mut())
            .enumerate()
            .take(got)
        {
            let len = header.msg_len as usize;
            let msg = &header.msg_hdr;
            *room.src.size_mut() = msg.msg_namelen;
            let from = room
                .src
                .to_socket_addr()
                .ok_or(PosixNetError::Recv(libc::EAFNOSUPPORT))?;
            each(
                at,
                if msg.msg_flags & libc::MSG_TRUNC != 0 {
                    Received::cut_to(len, from)
                } else {
                    Received::whole(len, from)
                },
            );
        }
        Ok(got)
    }
}

/// What a socket refused of a datagram each `send` of which offers it whole, by the count and the
/// code of the send; `None` where the socket took it.
///
/// A socket that is `connected` reports a port unreachable its peer's host answered an earlier
/// datagram with as the error of its next send, which takes nothing and clears the report: the
/// datagram is offered again. Once, as the answer to another datagram may come between the two;
/// it is then lost alone, as any refused datagram is.
fn offered(
    connected: bool,
    mut send: impl FnMut() -> Option<(isize, c_int)>,
) -> Option<(isize, c_int)> {
    match send() {
        Some((_, libc::ECONNREFUSED)) if connected => send(),
        refused => refused,
    }
}

impl DatagramSocket for PosixUdpSocket {
    type Error = PosixNetError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    const RESOLVES: bool = true;

    fn resolve(name: &NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
        resolve(name, found)
    }

    type Net = ();

    fn bind(_net: &(), at: SocketAddr) -> Result<Self, PosixNetError> {
        Self::bind(at)
    }

    // The heap profile's: a node of the slot profile states its endpoints by address, so its
    // sockets keep the provided refusal and its file links no reading of the host's interfaces.
    #[cfg(not(feature = "session-slot"))]
    fn bind_on_interface(
        _net: &(),
        at: SocketAddr,
        iface: &str,
    ) -> Option<Result<Self, PosixNetError>> {
        Some(Self::bind_on_interface(at, iface))
    }

    // On another system the name is passed over, as zenoh passes it there (the provided answer).
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn bind_to_device(&self, iface: &str) -> Result<(), PosixNetError> {
        Self::bind_to_device(self, iface)
    }

    #[cfg(all(
        feature = "link-socket-place",
        not(any(target_os = "linux", target_os = "android"))
    ))]
    fn bind_to_device(&self, iface: &str) -> Result<(), PosixNetError> {
        bind_device(self.fd, iface)
    }

    #[cfg(feature = "stream-socket-buffers")]
    fn size_buffers(
        &self,
        buffers: wz_session_core::locator_grammar::StreamBuffers,
    ) -> Option<Result<(), PosixNetError>> {
        Some(crate::stream::size_buffers(self.fd, buffers))
    }

    #[cfg(feature = "link-socket-place")]
    fn mark_packets(&self, class: u32) -> Option<Result<bool, PosixNetError>> {
        Some(set_traffic_class(
            self.fd,
            bound_at(self.fd).is_ipv4(),
            class,
        ))
    }

    // The port a bind on port 0 was given, and, once the socket is connected, the address its
    // datagrams leave from, as upstream's UDP link names its end
    // (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `let src_addr = socket`).
    fn local(&self) -> SocketAddr {
        bound_at(self.fd)
    }

    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        crate::interfaces::interface_names_of_address(address, each)
    }

    // Linux and Android name the destination of a send on a connected socket as on any other, so
    // a dialled socket connects there and its sends are unchanged; a system that refuses an
    // address on a connected socket (`EISCONN`) connects none, and its links judge their sources.
    const CONNECTS: bool = cfg!(any(target_os = "linux", target_os = "android"));

    fn connect(&self, peer: SocketAddr) -> Result<(), PosixNetError> {
        call_at(self.fd, peer, libc::connect).map_err(PosixNetError::Connect)
    }

    // A kernel that refuses tells no destination, which the caller reads as untold.
    #[cfg(all(
        feature = "host-multicast",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    fn tell_destinations(&self) {
        if Destination::KEPT {
            let _ = wz_dgram_dest::ask_destination(self.fd, bound_at(self.fd).is_ipv6());
        }
    }

    // A send never waits in the kernel, which bounds no send of a socket that blocks: one that
    // finds no room is told so (`EAGAIN`), and its link waits for that as long as its sender may.
    // In its caller's frame, the one a datagram's send ends in, the group's puts and gets among them.
    #[inline(always)]
    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), PosixNetError> {
        let dest = RawAddr::of(to);
        let send = || {
            // SAFETY: `bytes` and `dest` are live for the call, lengths match.
            let sent = unsafe {
                libc::sendto(
                    self.fd,
                    bytes.as_ptr().cast(),
                    bytes.len(),
                    libc::MSG_DONTWAIT,
                    dest.as_ptr(),
                    dest.size(),
                )
            };
            (sent != bytes.len() as isize).then(|| (sent, errno()))
        };
        let Some((sent, code)) = offered(Self::CONNECTS, send) else {
            return Ok(());
        };
        #[cfg(feature = "host-multicast")]
        let code = if to.ip().is_multicast() {
            crate::datagram_loss::of_group_send(code)
        } else {
            code
        };
        Err(PosixNetError::Send(sent, code))
    }

    // A port's socket alone sends so, and it is connected to none.
    #[cfg(all(
        feature = "host-multicast",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    fn send_from(
        &self,
        own: core::net::IpAddr,
        to: SocketAddr,
        bytes: &[u8],
    ) -> Result<(), PosixNetError> {
        let dest = RawAddr::of(to);
        // SAFETY: `dest` is live for the call and of the length it gives, and a link's two ends are
        // of its socket's family.
        let sent =
            unsafe { wz_dgram_dest::send_from(self.fd, own, dest.as_ptr(), dest.size(), bytes) };
        if sent == bytes.len() as isize {
            return Ok(());
        }
        Err(PosixNetError::Send(sent, errno()))
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        poll_readable(self.fd, timeout_ms);
    }

    fn times_out(&self) -> bool {
        // `bind` does not return a socket without its receive timeout.
        true
    }

    const CAN_SET_RECEIVE_TIMEOUT: bool = true;

    fn set_receive_timeout(&self, ms: c_int) -> bool {
        set_receive_timeout_ms(self.fd, ms).is_ok()
    }

    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = true;

    // The thread's sleep for the time, measured on the host's monotonic clock: a wait on the socket
    // would end at each datagram queued for it, which the held sender does not read.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        crate::hold_for(timeout_us)
    }

    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        crate::measured(|| poll_writable(self.fd, timeout_us))
    }

    wz_runtime_coop::with_heap_link_seams! {
        fn send_wait(&self) -> Option<WaitOn> {
            wait_on(self.fd)
        }
    }

    fn recv_waiting_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, PosixNetError> {
        self.receive(buf, 0)
    }

    fn try_recv_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, PosixNetError> {
        self.receive(buf, libc::MSG_DONTWAIT)
    }

    fn lost_datagram(error: &PosixNetError) -> Option<DatagramLoss> {
        match *error {
            PosixNetError::Send(isize::MIN..=-1, code) => crate::datagram_loss::lost_datagram(code),
            // Sent short, which left no `errno` and says nothing of the next.
            PosixNetError::Send(..) => Some(DatagramLoss::Refused),
            _ => None,
        }
    }

    fn refuses_address(error: &PosixNetError) -> bool {
        matches!(error, PosixNetError::Socket(libc::EAFNOSUPPORT))
    }

    fn address_in_use(error: &PosixNetError) -> bool {
        matches!(error, PosixNetError::Bind(libc::EADDRINUSE))
    }

    fn error_code(error: &PosixNetError) -> Option<i32> {
        error.errno()
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = PosixWaits;

        fn input_wait(&self) -> Option<WaitOn> {
            wait_on(self.fd)
        }

    }

    fn lost_cause_of(error: &PosixNetError) -> Option<wz_session_core::link::LostCause> {
        match *error {
            PosixNetError::Send(isize::MIN..=-1, code) => crate::datagram_loss::ended_by(code),
            _ => None,
        }
    }

    // A Linux host answers the bound it charges each datagram's packet records to beside its bytes:
    // 576 at least, those of the packet (`struct sk_buff`, `struct skb_shared_info`) and none of the
    // headers. Another host charges the bytes and the source's address.
    fn receive_room(&self) -> ReceiveRoom {
        let bytes = buffer_held(self.fd, libc::SO_RCVBUF).unwrap_or(0);
        match u32::try_from(bytes) {
            Ok(bytes) if bytes > 0 => ReceiveRoom {
                bytes,
                beside: if cfg!(any(target_os = "linux", target_os = "android")) {
                    576
                } else {
                    1
                },
            },
            _ => ReceiveRoom::UNTOLD,
        }
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }
}

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(feature = "host-multicast")]
    impl PosixUdpSocket {
        /// What a wait for room on this socket names it by.
        pub(crate) fn room_wait(&self) -> Option<WaitOn> {
            wait_on(self.fd)
        }

        /// The descriptor the kernel knows this socket by.
        pub(crate) fn number(&self) -> c_int {
            self.fd
        }

        /// Have the kernel close the socket at the descriptor `number` and put this one there in the
        /// one call, in the mode of waiting and closed at an exec as that one was. `false`, that
        /// one untouched, where the kernel refused.
        ///
        /// # Safety
        ///
        /// `number` is of a socket that is open and stays so for the call.
        pub(crate) unsafe fn take_number(self, number: c_int) -> bool {
            // SAFETY: plain system calls with value arguments.
            unsafe {
                let mode = libc::fcntl(number, libc::F_GETFL);
                if mode < 0 || libc::fcntl(self.fd, libc::F_SETFL, mode) < 0 {
                    return false;
                }
            }
            // This socket's own descriptor is closed as it goes, the kernel holding the socket by
            // `number` from here on.
            loop {
                #[cfg(target_os = "linux")]
                // SAFETY: the caller's; no value of this process but the number's holder is read.
                let put = unsafe { libc::dup3(self.fd, number, libc::O_CLOEXEC) };
                // The same call, which `libc` declares no function of for Android.
                #[cfg(target_os = "android")]
                // SAFETY: as above.
                let put = unsafe { libc::syscall(libc::SYS_dup3, self.fd, number, libc::O_CLOEXEC) };
                #[cfg(not(any(target_os = "linux", target_os = "android")))]
                // SAFETY: as above.
                let put = unsafe { libc::dup2(self.fd, number) };
                if put >= 0 {
                    #[cfg(not(any(target_os = "linux", target_os = "android")))]
                    let _ = set_close_on_exec(number);
                    return true;
                }
                if errno() != libc::EINTR {
                    return false;
                }
            }
        }
    }
}

impl Drop for PosixUdpSocket {
    fn drop(&mut self) {
        // SAFETY: `fd` is this socket's own descriptor, closed exactly once.
        unsafe { libc::close(self.fd) };
    }
}

#[cfg(test)]
mod tests {
    use super::multicast::unicast_link_local;
    #[cfg(target_os = "linux")]
    use super::multicast::GroupFilter;
    use super::*;
    #[cfg(target_os = "linux")]
    use crate::group::{Hears, JoinedOn};
    use wz_runtime_coop::group_transport::GroupInterface;

    // A session's wake is a seam of the heap profile alone: a build that unifies the slot profile
    // in has no wake to make.
    wz_runtime_coop::with_heap_link_seams! {
        /// A wake whose eventfd was not made is refused by what `errno` said, and closes nothing:
        /// `errno` still names what the failed call set. Turned red by a wake made of the failure and let go of, whose
        /// close of a descriptor below zero sets `EBADF`.
        #[cfg(target_os = "linux")]
        #[test]
        fn a_wake_whose_eventfd_failed_closes_nothing() {
            // SAFETY: the calling thread's own `errno`, written once here.
            unsafe { *libc::__errno_location() = libc::EMFILE };
            assert_eq!(FdWake::of_event(-1).err(), Some(libc::EMFILE));
            assert_eq!(errno(), libc::EMFILE, "the failure is what errno names");
            let made = FdWake::open().expect("CONTROL: the host makes an eventfd");
            assert!(made.read >= 0 && made.read == made.write);
        }

        /// The bell of the sends and the wake of the read are two: each woken ends the wait that names
        /// it alone, and is quiet once that wait found it. Turned red by one handle for both, which
        /// the first wait takes from whom it was for.
        #[test]
        fn a_stacks_bell_and_its_wake_are_each_taken_by_the_wait_that_names_it() {
            let made = |wake: Result<Option<FdWake>, _>| {
                wake.ok().flatten().expect("the host makes a wake")
            };
            let (wake, bell) = (made(PosixWaits.wake()), made(PosixWaits.bell()));
            let ready = |on: WaitOn| PosixWaits.wait_ready(&mut [LinkWait::input(on)], 0);
            for (rung, quiet) in [(&bell, &wake), (&wake, &bell)] {
                SessionWake::wake(rung);
                assert_eq!(ready(quiet.on()), 0, "not the one rung");
                assert_eq!(ready(rung.on()), 1, "ready for the wait that names it");
                assert_eq!(ready(rung.on()), 0, "and taken by it");
            }
        }
    }

    /// A datagram whose send met the answer to an earlier one is offered again, once, and refused for
    /// what the second send met: another such answer among them, by which the datagram is lost and its
    /// link stands (`crate::datagram_loss`). One refused for any other reason, or by a socket
    /// connected to none, is offered once. Turned red by a refusal read as a datagram sent, or by a
    /// datagram offered until it goes.
    #[test]
    fn a_datagram_refused_for_an_earlier_one_is_offered_once_more() {
        let refused = |code| Some((-1, code));
        let earlier = refused(libc::ECONNREFUSED);
        let full = refused(libc::EAGAIN);
        for (connected, answers, told, asked) in [
            (true, [None, full], None, 1),
            (true, [earlier, None], None, 2),
            (true, [earlier, earlier], earlier, 2),
            (true, [earlier, full], full, 2),
            (true, [full, None], full, 1),
            (false, [earlier, None], earlier, 1),
        ] {
            let mut answers = answers.into_iter();
            let mut sends = 0;
            let came = offered(connected, || {
                sends += 1;
                answers.next().expect("a third send")
            });
            assert_eq!((came, sends), (told, asked), "{connected}");
        }
        assert_eq!(
            crate::datagram_loss::lost_datagram(libc::ECONNREFUSED),
            Some(DatagramLoss::Refused),
            "it is counted lost, and its link stands"
        );
    }

    /// A POSIX datagram socket receives what is queued in the call that asks: its links post no
    /// receive into their buffers and keep them as they did. Turned red (no build) by the constant
    /// set on this platform's socket.
    #[test]
    fn a_posix_datagram_socket_names_no_completion() {
        const { assert!(!<PosixUdpSocket as DatagramSocket>::COMPLETES_INTO_BUFFER) };
    }

    /// A number with a zero before its other digits is told apart from a zero alone and from one that
    /// ends in zeros. Turned red by a text of `0.0.0.0` or `10.0.0.100` left to the resolver, and by
    /// one of `010.0.0.1` read as `10.0.0.1` where the system's strict reader takes it.
    #[test]
    fn a_number_led_by_a_zero_is_told() {
        for text in ["010.0.0.1", "10.0.0.01", "10.00.0.1"] {
            assert!(led_by_zero(text.as_bytes()), "{text}");
        }
        for text in ["0.0.0.0", "10.0.0.100", "127.1", "localhost", ""] {
            assert!(!led_by_zero(text.as_bytes()), "{text}");
        }
    }

    /// A host written as an address in the strict form is read without the resolver, at the port
    /// it is dialled at, as the one address the resolver answers for it; a short, octal or hex
    /// IPv4 form, a scoped IPv6 form and a name are left to the resolver, whose grammar reads them
    /// otherwise. Turned red by a strict address handed to the resolver, or by a form the C
    /// library's resolver reads apart from its strict reader read here.
    #[test]
    fn a_strict_address_is_read_without_the_resolver() {
        let read = |text: &str| {
            let mut terminated = std::vec::Vec::from(text.as_bytes());
            terminated.push(0);
            // SAFETY: an all-zero `sockaddr_in6` is a valid value of it.
            let mut at: libc::sockaddr_in6 = unsafe { core::mem::zeroed() };
            let len = numeric_address(&terminated, &mut at)?;
            // SAFETY: `at` holds the address of `len` bytes the reader wrote, aligned for it.
            let mut read = unsafe { socket_addr_at(core::ptr::addr_of!(at).cast(), len) }?;
            read.set_port(7447);
            Some(read)
        };
        assert_eq!(
            read("127.0.0.1"),
            Some(SocketAddr::from(([127, 0, 0, 1], 7447)))
        );
        assert_eq!(
            read("::1"),
            Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)))
        );
        for text in [
            "127.1",
            "010.0.0.1",
            "0x7f.0.0.1",
            "fe80::1%lo",
            "localhost",
            "",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        let name = wz_runtime_coop::locator_text::read_dial_host("tcp/127.0.0.1:7447")
            .map(|target| match target {
                wz_runtime_coop::locator_text::DialTarget::Named(name) => name,
                other => panic!("the host is handed on: {other:?}"),
            })
            .expect("the text reads");
        let unset = SocketAddr::from(([0, 0, 0, 0], 0));
        let mut found = [unset; 2];
        assert_eq!(resolve(&name, &mut found), 1);
        assert_eq!(found, [SocketAddr::from(([127, 0, 0, 1], 7447)), unset]);
        assert_eq!(resolve(&name, &mut []), 0);
    }

    /// A walk of the resolver's answers passes over an answer without an address and one of a
    /// family other than the two, and writes the address after them at the port it is asked for;
    /// it stops at the room it is given. Turned red by a walk that stops at the first answer it
    /// cannot read, keeps the answer's own port, or writes past its room.
    #[test]
    fn a_walk_passes_over_an_answer_it_cannot_read() {
        let v4 = RawAddr::of(SocketAddr::from(([192, 168, 1, 50], 9)));
        // SAFETY: an all-zero `sockaddr_storage` is a valid value of it, an unspecified family.
        let unspecified: libc::sockaddr_storage = unsafe { core::mem::zeroed() };
        // SAFETY: an all-zero `addrinfo` is a valid value of it: null pointers.
        let mut answers: [libc::addrinfo; 3] = unsafe { core::mem::zeroed() };
        let [no_address, other_family, address] = &mut answers;
        other_family.ai_addr = (&unspecified as *const libc::sockaddr_storage)
            .cast::<libc::sockaddr>()
            .cast_mut();
        other_family.ai_addrlen = size_of::<libc::sockaddr_storage>() as libc::socklen_t;
        address.ai_addr = v4.as_ptr().cast_mut();
        address.ai_addrlen = v4.size();
        other_family.ai_next = address;
        no_address.ai_next = other_family;
        let first: *const libc::addrinfo = &*no_address;
        let unset = SocketAddr::from(([0, 0, 0, 0], 0));
        let mut found = [unset; 2];
        // SAFETY: the answers and the addresses they name outlive the walk.
        let count = unsafe { read_answers(first, 7447, &mut found) };
        assert_eq!(count, 1);
        assert_eq!(found, [SocketAddr::from(([192, 168, 1, 50], 7447)), unset]);
        // SAFETY: as above.
        assert_eq!(unsafe { read_answers(first, 7447, &mut []) }, 0, "no room");
    }

    /// Only `fe80::/10` is a unicast link-local address, the one a source needs its zone for;
    /// a site-local multicast group, the loopback and a global address are not. Turned red by a
    /// test of the first byte alone, which takes `fec0::` too.
    #[test]
    fn a_link_local_source_is_told_by_its_first_ten_bits() {
        assert!(unicast_link_local(&Ipv6Addr::new(
            0xfe80, 0, 0, 0, 0, 0, 0, 1
        )));
        assert!(unicast_link_local(&Ipv6Addr::new(
            0xfebf, 0, 0, 0, 0, 0, 0, 1
        )));
        assert!(!unicast_link_local(&Ipv6Addr::new(
            0xfec0, 0, 0, 0, 0, 0, 0, 1
        )));
        assert!(!unicast_link_local(&Ipv6Addr::new(
            0xff05, 0, 0, 0, 0, 0, 0x7a, 0x7703
        )));
        assert!(!unicast_link_local(&Ipv6Addr::LOCALHOST));
        assert!(!unicast_link_local(&Ipv6Addr::new(
            0x2001, 0xdb8, 0, 0, 0, 0, 0, 1
        )));
    }

    /// The IPv4 loopback, on a port the kernel picks.
    const LOOPBACK: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

    fn pair() -> (PosixUdpSocket, PosixUdpSocket) {
        (
            PosixUdpSocket::bind(LOOPBACK).expect("a first socket"),
            PosixUdpSocket::bind(LOOPBACK).expect("a second socket"),
        )
    }

    /// The room a call writes an address into is zero over the whole storage and names all of it,
    /// and an address written in the kernel's form leaves the storage past its own length zero, on
    /// either family: nothing of an earlier value lies past what a call is told to read. Turned
    /// red by a room left as it was found (`RawAddr::empty`) or an address written over another.
    #[test]
    fn an_address_is_written_over_a_zeroed_room() {
        let bytes = |raw: &RawAddr| {
            // SAFETY: the room is a plain value of that length, live for the read, whose bytes were
            // each written as it was made.
            unsafe { core::slice::from_raw_parts(raw.as_ptr().cast::<u8>(), ROOM_LEN as usize) }
                .to_vec()
        };
        let empty = RawAddr::empty();
        assert_eq!(empty.size(), ROOM_LEN);
        assert!(ROOM_LEN as usize >= size_of::<libc::sockaddr_in6>());
        assert!(bytes(&empty).iter().all(|&byte| byte == 0));
        for at in [
            SocketAddr::from(([192, 168, 1, 50], 7447)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)),
        ] {
            let raw = RawAddr::of(at);
            let past = bytes(&raw).split_off(raw.size() as usize);
            assert!(past.iter().all(|&byte| byte == 0), "{at}");
        }
    }

    /// An address goes into the kernel's form and comes back as it was, on either family, with
    /// the scope of a link-local end and the length of the form it is; the flow label alone is
    /// left behind.
    #[test]
    fn an_address_round_trips_through_the_kernels_form_on_either_family() {
        let scoped = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            7446,
            0,
            3,
        ));
        for at in [
            SocketAddr::from(([192, 168, 1, 50], 7447)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)),
            scoped,
        ] {
            let raw = RawAddr::of(at);
            assert_eq!(raw.to_socket_addr(), Some(at));
            let (family, size) = match at {
                SocketAddr::V4(_) => (libc::AF_INET, size_of::<libc::sockaddr_in>()),
                SocketAddr::V6(_) => (libc::AF_INET6, size_of::<libc::sockaddr_in6>()),
            };
            assert_eq!(family_of(&at), family);
            assert_eq!(raw.size() as usize, size);
        }
        let labelled = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 7447, 0x1234, 0));
        assert_eq!(
            RawAddr::of(labelled).to_socket_addr(),
            Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)))
        );
        assert_eq!(
            RawAddr::empty().to_socket_addr(),
            None,
            "an unspecified family names no end"
        );
        let raw = RawAddr::of(SocketAddr::from(([192, 168, 1, 50], 7447)));
        // SAFETY: the storage holds an address and is larger than any length asked of it here.
        let short = unsafe { socket_addr_at(raw.as_ptr(), raw.size() - 1) };
        assert_eq!(
            short, None,
            "a length short of its family's form names no end"
        );
    }

    /// Only a socket the kernel has no family for is the family's refusal: a dial that meets it
    /// is not retried, any other failure is.
    #[test]
    fn only_a_missing_family_is_refused_for_its_family() {
        assert!(PosixUdpSocket::refuses_address(&PosixNetError::Socket(
            libc::EAFNOSUPPORT
        )));
        assert!(!PosixUdpSocket::refuses_address(&PosixNetError::Socket(
            libc::EMFILE
        )));
        assert!(!PosixUdpSocket::refuses_address(&PosixNetError::Bind(
            libc::EAFNOSUPPORT
        )));
    }

    #[test]
    fn a_descriptor_is_made_non_blocking_and_blocking_again_and_each_is_read_back() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        let flags = |fd| unsafe { libc::fcntl(fd, libc::F_GETFL) };
        assert_eq!(
            flags(socket.fd()) & libc::O_NONBLOCK,
            0,
            "a fresh socket blocks"
        );
        set_nonblocking(socket.fd(), true).expect("non-blocking");
        assert_ne!(flags(socket.fd()) & libc::O_NONBLOCK, 0);
        set_nonblocking(socket.fd(), true).expect("a second time is no change");
        set_nonblocking(socket.fd(), false).expect("blocking");
        assert_eq!(flags(socket.fd()) & libc::O_NONBLOCK, 0);
        assert_eq!(
            set_nonblocking(-1, true),
            Err(libc::EBADF),
            "a descriptor that is not one is the kernel's refusal, with its errno"
        );
    }

    /// An interface named in the other family than the group's is refused before the kernel is
    /// asked, on the join and on the sender's interface alike; the routing's choice of the sender's
    /// interface asks the kernel nothing.
    #[test]
    fn an_interface_of_the_other_family_is_refused_before_the_kernel_is_asked() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("an IPv4 socket");
        let v6_group = IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1));
        assert_eq!(
            socket.join_group(v6_group, GroupInterface::V4(Ipv4Addr::LOCALHOST)),
            Err(PosixNetError::InterfaceFamily)
        );
        assert_eq!(
            socket.join_group(IpAddr::from([224, 0, 0, 224]), GroupInterface::Index(1)),
            Err(PosixNetError::InterfaceFamily)
        );
        assert_eq!(
            socket.set_multicast_interface(GroupInterface::Index(1)),
            Err(PosixNetError::InterfaceFamily)
        );
        assert_eq!(
            socket.set_multicast_interface(GroupInterface::Routing),
            Ok(())
        );
    }

    /// A socket says the receive buffer it has, raised past the one it opened with as well. Turned red
    /// by one that answers a buffer it was not asked for (`PosixUdpSocket::receive_room`).
    #[test]
    fn a_socket_says_what_its_receive_buffer_holds() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        let opened = DatagramSocket::receive_room(&socket);
        assert_ne!(opened, ReceiveRoom::UNTOLD, "the host says it");
        for asked in [16_384, 32_768] {
            let value: c_int = asked;
            // SAFETY: `value` is live, and the length handed is its size.
            let rc = unsafe {
                libc::setsockopt(
                    socket.fd(),
                    libc::SOL_SOCKET,
                    libc::SO_RCVBUF,
                    (&value as *const c_int).cast(),
                    size_of::<c_int>() as libc::socklen_t,
                )
            };
            assert_eq!(rc, 0);
            // A Linux host doubles what it is asked for, for the records it charges.
            let held = if cfg!(any(target_os = "linux", target_os = "android")) {
                2 * asked
            } else {
                asked
            };
            let room = DatagramSocket::receive_room(&socket);
            assert_eq!(i64::from(room.bytes), i64::from(held));
            assert!(room.beside > 0, "an empty datagram counts");
        }
    }

    /// A flag is switched on and read back as on; a descriptor that is not one is the kernel's
    /// refusal, with its errno.
    #[test]
    fn a_sockets_flag_is_switched_on_and_a_bad_descriptor_is_refused() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        let read = |name: c_int| -> c_int {
            let mut value: c_int = -1;
            let mut len = size_of::<c_int>() as libc::socklen_t;
            // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
            let rc = unsafe {
                libc::getsockopt(
                    socket.fd(),
                    libc::SOL_SOCKET,
                    name,
                    (&mut value as *mut c_int).cast(),
                    &mut len,
                )
            };
            assert_eq!(rc, 0);
            value
        };
        assert_eq!(read(libc::SO_BROADCAST), 0, "a fresh socket has it off");
        set_flag(socket.fd(), libc::SOL_SOCKET, libc::SO_BROADCAST).expect("switched on");
        assert_ne!(read(libc::SO_BROADCAST), 0);
        assert_eq!(
            set_flag(-1, libc::SOL_SOCKET, libc::SO_BROADCAST),
            Err(libc::EBADF)
        );
    }

    /// An address the kernel does not tell leaves the place it is to be written in as it was, with
    /// the call's errno; CONTROL: a bound socket's is written over it. Turned red by a write made
    /// before the call answered.
    #[test]
    fn an_address_not_told_leaves_its_place_as_it_was() {
        let stood = SocketAddr::from((Ipv4Addr::LOCALHOST, 7447));
        assert_eq!(
            bound_at(-1),
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            "no socket names no address"
        );
        let mut at = stood;
        assert_eq!(name_of(-1, libc::getsockname, &mut at), Err(libc::EBADF));
        assert_eq!(at, stood);
        let socket =
            PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bound");
        assert_eq!(
            name_of(socket.fd(), libc::getpeername, &mut at),
            Err(libc::ENOTCONN)
        );
        assert_eq!(at, stood);
        assert_eq!(
            name_of(socket.fd(), libc::getsockname, &mut at),
            Ok(()),
            "CONTROL"
        );
        assert_eq!(at, DatagramSocket::local(&socket));
        assert_ne!(at.port(), 0);
    }

    /// Every socket this crate opens is closed when the process starts another program, made so by
    /// the open itself (with the kind where the kernel takes `SOCK_CLOEXEC`, by a call of its own
    /// on macOS), so no descriptor of a node leaks into a program it starts; a family the kernel
    /// has no socket of is the refusal, with its errno. Turned red by an open that drops
    /// `SOCK_CLOEXEC`, or on macOS the `fcntl` after the `socket`.
    #[test]
    fn a_socket_this_crate_opens_is_closed_on_exec() {
        for kind in [libc::SOCK_DGRAM, libc::SOCK_STREAM] {
            let fd = open_socket(libc::AF_INET, kind).expect("a socket");
            // SAFETY: plain system call on the descriptor just opened.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            // SAFETY: the descriptor this test opened, closed exactly once.
            unsafe { libc::close(fd) };
            assert_ne!(flags & libc::FD_CLOEXEC, 0, "a socket of kind {kind}");
        }
        assert_eq!(
            open_socket(-1, libc::SOCK_DGRAM),
            Err(libc::EAFNOSUPPORT),
            "no family numbered -1"
        );
    }

    #[test]
    fn a_poll_of_one_descriptor_tells_its_room_its_quiet_and_its_input() {
        let (near, far) = pair();
        assert_eq!(poll_one(near.fd(), libc::POLLOUT, 0), 1, "room to send");
        assert_eq!(poll_one(near.fd(), libc::POLLIN, 0), 0, "nothing sent yet");
        far.send_to(near.local(), b"x").expect("sent");
        assert_eq!(poll_one(near.fd(), libc::POLLIN, -1), 1, "a datagram");
    }

    #[test]
    fn a_descriptor_is_closed_on_exec_and_a_bad_one_is_refused() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        set_close_on_exec(socket.fd()).expect("close-on-exec");
        let flags = unsafe { libc::fcntl(socket.fd(), libc::F_GETFD) };
        assert_ne!(flags & libc::FD_CLOEXEC, 0);
        assert_eq!(set_close_on_exec(-1), Err(libc::EBADF));
    }

    /// One receive of several rooms takes the datagrams queued, each into its own slot in the order
    /// they were sent, one longer than its slot told cut to it, and no more than the rooms; the
    /// next takes what is left, and one with nothing queued takes none. Red when the body takes a
    /// datagram a call where the host takes several (`recvmmsg`), writes two into one slot, or
    /// tells a cut one whole.
    #[cfg(all(
        feature = "group-rx-burst",
        not(feature = "group-destinations"),
        any(target_os = "linux", target_os = "android")
    ))]
    #[test]
    fn one_receive_of_several_rooms_takes_a_burst_into_its_slots() {
        let (a, b) = pair();
        for datagram in [&b"r1"[..], b"longer than a slot", b"r3", b"r4"] {
            a.send_to(b.local(), datagram).expect("a send");
        }
        // It ends at the first of the datagrams sent; the loopback queues each as it is sent.
        b.wait_readable(-1);
        let mut buf = [0u8; 8 * 3];
        let mut told = alloc::vec::Vec::new();
        let took = Rooms::<3>::new()
            .take(&b, &mut buf, 8, libc::MSG_DONTWAIT, &mut |at, got| {
                told.push((at, got));
            })
            .expect("no error");
        assert_eq!(took, 3, "as many as the rooms");
        assert_eq!(
            told,
            [
                (0, Received::whole(2, a.local())),
                (1, Received::cut_to(8, a.local())),
                (2, Received::whole(2, a.local())),
            ]
        );
        assert_eq!(&buf[..2], b"r1");
        assert_eq!(&buf[8..16], b"longer t", "cut to its slot");
        assert_eq!(&buf[16..18], b"r3");
        told.clear();
        let took = Rooms::<3>::new()
            .take(&b, &mut buf, 8, libc::MSG_DONTWAIT, &mut |at, got| {
                told.push((at, got));
            })
            .expect("no error");
        assert_eq!(
            (took, told.as_slice()),
            (1, &[(0, Received::whole(2, a.local()))][..])
        );
        assert_eq!(&buf[..2], b"r4");
        let took = Rooms::<3>::new()
            .take(&b, &mut buf, 8, libc::MSG_DONTWAIT, &mut |_, _| {})
            .expect("no error");
        assert_eq!(took, 0, "nothing queued");
    }

    /// A datagram as the kernel shows it to a UDP socket's filter: its source port, its network
    /// header, the index of the interface it came by, and whether this host made it a copy of one it
    /// sent.
    #[cfg(target_os = "linux")]
    #[derive(Clone)]
    struct Shown {
        port: u16,
        net: std::vec::Vec<u8>,
        by: u32,
        looped: bool,
    }

    #[cfg(target_os = "linux")]
    impl Shown {
        fn v4(from: ([u8; 4], u16), to: [u8; 4], by: u32, looped: bool) -> Self {
            let mut net = std::vec![0u8; 20];
            net[0] = 0x45;
            net[12..16].copy_from_slice(&from.0);
            net[16..20].copy_from_slice(&to);
            Self {
                port: from.1,
                net,
                by,
                looped,
            }
        }

        /// How much of it `filter` keeps, run as the kernel runs it.
        fn kept_by(&self, filter: &mut GroupFilter) -> u32 {
            let program = filter.program();
            let mut a = 0u32;
            let mut pc = 0usize;
            while let Some(op) = program.get(pc) {
                pc += 1;
                match op.code {
                    GroupFilter::LOAD_HALF => {
                        assert_eq!(op.k, 0, "the source port opens the UDP header");
                        a = u32::from(self.port);
                    }
                    GroupFilter::LOAD_WORD if op.k == GroupFilter::CAME_BY => a = self.by,
                    // A datagram that came by the wire to a group is `PACKET_MULTICAST`.
                    GroupFilter::LOAD_WORD if op.k == GroupFilter::CAME_AS => {
                        a = if self.looped { GroupFilter::LOOPED } else { 2 };
                    }
                    GroupFilter::LOAD_WORD => {
                        let at = op.k.wrapping_sub(GroupFilter::NETWORK) as usize;
                        let word: [u8; 4] = (self.net)
                            .get(at..at + 4)
                            .expect("a word of the network header")
                            .try_into()
                            .expect("four bytes");
                        a = u32::from_be_bytes(word);
                    }
                    GroupFilter::AND => a &= op.k,
                    GroupFilter::IF_EQUAL => {
                        pc += usize::from(if a == op.k { op.jt } else { op.jf });
                    }
                    GroupFilter::RETURN => return op.k,
                    other => panic!("an instruction the filter does not write: {other:#x}"),
                }
            }
            panic!("the program ran past its end")
        }
    }

    /// The filter's own numbers are the kernel's. Turned red by one that names another instruction,
    /// or another fact of a packet.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_group_filter_is_written_in_the_kernels_numbers() {
        let code = |code: u32| u16::try_from(code).expect("a code");
        assert_eq!(
            [
                GroupFilter::LOAD_HALF,
                GroupFilter::LOAD_WORD,
                GroupFilter::AND,
                GroupFilter::IF_EQUAL,
                GroupFilter::RETURN,
            ],
            [
                code(libc::BPF_LD | libc::BPF_H | libc::BPF_ABS),
                code(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS),
                code(libc::BPF_ALU | libc::BPF_AND | libc::BPF_K),
                code(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K),
                code(libc::BPF_RET | libc::BPF_K),
            ]
        );
        assert_eq!(GroupFilter::NETWORK, libc::SKF_NET_OFF as u32);
        assert_eq!(
            GroupFilter::CAME_AS,
            (libc::SKF_AD_OFF + libc::SKF_AD_PKTTYPE) as u32
        );
        assert_eq!(
            GroupFilter::CAME_BY,
            (libc::SKF_AD_OFF + libc::SKF_AD_IFINDEX) as u32
        );
    }

    /// Nodes of one host on one port, the kernel copying each datagram to every socket of the port:
    /// each hears its own group on its own network, and a node on another interface of that network,
    /// whose datagram reaches it as the copy its sender's interface looped back. Two cards on two
    /// networks, one card with two groups, and the two ends of one cable.
    /// Heard by none: another host's datagram that came by another card though that card's network has
    /// the same addresses, one sent to an address of the host's own, and one looped back from
    /// another network. Turned red by a filter that reads no group, no interface or no subnet, or
    /// that takes another card's datagram for one this host sent.
    #[cfg(target_os = "linux")]
    #[test]
    fn nodes_of_one_host_on_one_port_hear_their_own_group_on_their_own_network() {
        const ONE: [u8; 4] = [224, 0, 0, 231];
        const TWO: [u8; 4] = [224, 0, 0, 232];
        let link = |group: [u8; 4], index, address: [u8; 4]| {
            let hears = Hears {
                group: IpAddr::from(group),
                on: Some(Ipv4Addr::from(address)),
                own: None,
            };
            let on = JoinedOn {
                index,
                address: Ipv4Addr::from(address),
                prefix: 24,
            };
            GroupFilter::of(&hears, Some(on)).expect("a filter")
        };
        let hears = |filter: &mut GroupFilter, shown: &Shown| match shown.kept_by(filter) {
            0 => false,
            GroupFilter::KEEP => true,
            cut => panic!("cut to {cut}"),
        };
        let wire = |from, to, by| Shown::v4((from, 40_000), to, by, false);
        let looped = |from, to, by| Shown::v4((from, 40_000), to, by, true);

        // Two cards, each on a network of its own.
        let (mut near, mut far) = (link(ONE, 2, [10, 9, 0, 1]), link(ONE, 3, [10, 9, 1, 1]));
        for (shown, by_near, by_far) in [
            (wire([10, 9, 0, 2], ONE, 2), true, false),
            (wire([10, 9, 1, 2], ONE, 3), false, true),
            (looped([10, 9, 0, 1], ONE, 2), true, false),
            (looped([10, 9, 1, 1], ONE, 3), false, true),
            (wire([10, 9, 0, 9], ONE, 3), false, true),
            (wire([10, 9, 0, 2], [10, 9, 0, 1], 2), false, false),
            (wire([10, 9, 0, 2], TWO, 2), false, false),
        ] {
            let heard = (hears(&mut near, &shown), hears(&mut far, &shown));
            assert_eq!(
                heard,
                (by_near, by_far),
                "by {} of {:?}",
                shown.by,
                shown.net
            );
        }

        // One card, two groups.
        let (mut one, mut two) = (link(ONE, 2, [10, 9, 0, 1]), link(TWO, 2, [10, 9, 0, 1]));
        for (to, by_one, by_two) in [(ONE, true, false), (TWO, false, true)] {
            for shown in [wire([10, 9, 0, 2], to, 2), looped([10, 9, 0, 1], to, 2)] {
                let heard = (hears(&mut one, &shown), hears(&mut two, &shown));
                assert_eq!(heard, (by_one, by_two), "looped {}", shown.looped);
            }
        }

        // The two ends of one cable in one host.
        let (mut end, mut other) = (link(ONE, 2, [10, 9, 8, 1]), link(ONE, 3, [10, 9, 8, 2]));
        for shown in [looped([10, 9, 8, 1], ONE, 2), looped([10, 9, 8, 2], ONE, 3)] {
            assert!(hears(&mut end, &shown) && hears(&mut other, &shown));
        }
    }

    /// No filter is made that would not say what a link hears: of an IPv4 link whose interface the
    /// host did not name, or of an IPv6 link with no send socket to drop. Turned red by one that hears
    /// every interface.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_filter_that_cannot_say_what_a_link_hears_is_not_made() {
        let group = IpAddr::from([224, 0, 0, 231]);
        let on = JoinedOn {
            index: 2,
            address: Ipv4Addr::new(10, 9, 0, 1),
            prefix: 24,
        };
        let made = |group, on: Option<JoinedOn>| {
            let hears = Hears {
                group,
                on: on.map(|on| on.address),
                own: None,
            };
            GroupFilter::of(&hears, on).is_some()
        };
        assert!(made(group, Some(on)), "CONTROL");
        assert!(!made(group, None), "no interface");
        let v6 = IpAddr::from(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x4321));
        assert!(!made(v6, None), "an IPv6 link with nothing to drop");
    }

    /// The subnet of an address is what its prefix says, from none of its bits to all. Turned red by a
    /// shift of a whole word.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_subnet_of_an_interface_is_its_prefix() {
        let mask = |prefix| {
            JoinedOn {
                index: 2,
                address: Ipv4Addr::new(10, 9, 0, 1),
                prefix,
            }
            .mask()
        };
        assert_eq!(
            [mask(0), mask(8), mask(24), mask(32)],
            [0, 0xff00_0000, 0xffff_ff00, u32::MAX]
        );
    }

    /// The filter of a link drops what its own send socket sent, by the address and the port, and
    /// keeps a datagram from another port or another address, in either family; an own address the
    /// source alone does not tell (an IPv6 scope, the unspecified address, port zero) is dropped by
    /// no filter. Turned red by a comparison that jumps to the wrong place, a source read at the
    /// wrong offset of its header, or a scoped or unspecified address compared
    /// (`GroupFilter::drops_own`).
    #[cfg(all(feature = "group-own-source-filter", target_os = "linux"))]
    #[test]
    fn the_group_filter_drops_what_the_own_address_and_port_sent() {
        const GROUP: [u8; 4] = [224, 0, 0, 231];
        let keep = GroupFilter::KEEP;
        let v4 = |own| {
            let hears = Hears {
                group: IpAddr::from(GROUP),
                on: Some(Ipv4Addr::new(10, 0, 0, 5)),
                own: Some(SocketAddr::from(own)),
            };
            let on = JoinedOn {
                index: 2,
                address: Ipv4Addr::new(10, 0, 0, 5),
                prefix: 24,
            };
            GroupFilter::of(&hears, Some(on)).expect("an IPv4 link's")
        };
        let shown = |ip, port| Shown::v4((ip, port), GROUP, 2, true);
        let mut filter = v4(([10, 0, 0, 5], 40_000));
        for (from, kept) in [
            (([10, 0, 0, 5], 40_000), 0),
            (([10, 0, 0, 5], 40_001), keep),
            (([10, 0, 0, 6], 40_000), keep),
        ] {
            assert_eq!(shown(from.0, from.1).kept_by(&mut filter), kept, "{from:?}");
        }
        for untold in [([0, 0, 0, 0], 40_000), ([10, 0, 0, 5], 0)] {
            let mut filter = v4(untold);
            assert_eq!(shown(untold.0, untold.1).kept_by(&mut filter), keep);
        }

        let v6 = |own| {
            let hears = Hears {
                group: IpAddr::from(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x4321)),
                on: None,
                own: Some(own),
            };
            GroupFilter::of(&hears, None)
        };
        let shown = |ip: Ipv6Addr, port| {
            let mut net = std::vec![0u8; 40];
            net[0] = 0x60;
            net[8..24].copy_from_slice(&ip.octets());
            Shown {
                port,
                net,
                by: 2,
                looped: true,
            }
        };
        let addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 5);
        let own = SocketAddr::V6(SocketAddrV6::new(addr, 40_000, 0, 0));
        let mut filter = v6(own).expect("an IPv6 source with no scope");
        assert_eq!(shown(addr, 40_000).kept_by(&mut filter), 0, "its own");
        assert_eq!(
            shown(addr, 40_001).kept_by(&mut filter),
            keep,
            "another port"
        );
        // One address for each of the four words the source is compared in.
        for other in [
            Ipv6Addr::new(0x2002, 0xdb8, 0, 0, 0, 0, 0, 5),
            Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0, 0, 0, 5),
            Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 1, 0, 5),
            Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 6),
        ] {
            assert_eq!(shown(other, 40_000).kept_by(&mut filter), keep, "{other}");
        }
        let scoped = SocketAddrV6::new(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 5), 40_000, 0, 3);
        assert!(
            v6(SocketAddr::V6(scoped)).is_none(),
            "a scoped address is left to the receive"
        );
    }

    /// A link's joined socket never chooses by its memberships while it shares its port by
    /// `SO_REUSEPORT`, under which the kernel may hand its datagram to another link of the port: one
    /// whose filter the kernel took has every group handed to it and keeps its own, and one of an
    /// interface the host does not name chooses and shares by `SO_REUSEADDR` alone, beside a socket
    /// that sets both as zenoh-pico's does. Turned red by either asked of a socket with the other.
    #[cfg(target_os = "linux")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test binds UDP sockets on the host's loopback, which the interpreter does not have"
    )]
    fn a_links_socket_chooses_by_its_memberships_or_shares_its_port_and_never_both() {
        let at = SocketAddr::from(([0, 0, 0, 0], 0));
        let option = |socket: &PosixUdpSocket, level, name| {
            let mut value: c_int = -1;
            let mut len = size_of::<c_int>() as libc::socklen_t;
            // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
            let read = unsafe {
                libc::getsockopt(
                    socket.fd(),
                    level,
                    name,
                    core::ptr::from_mut(&mut value).cast(),
                    &mut len,
                )
            };
            assert_eq!(read, 0, "the kernel answers");
            value
        };
        let shares = |socket: &PosixUdpSocket| {
            [
                option(socket, libc::IPPROTO_IP, libc::IP_MULTICAST_ALL),
                option(socket, libc::SOL_SOCKET, libc::SO_REUSEPORT),
                option(socket, libc::SOL_SOCKET, libc::SO_REUSEADDR),
            ]
        };
        let hears = |on| Hears {
            group: IpAddr::from([224, 0, 0, 231]),
            on,
            own: None,
        };
        let kept = PosixUdpSocket::bind_hearing(at, &hears(Some(Ipv4Addr::LOCALHOST)))
            .expect("a socket with a filter");
        assert_eq!(shares(&kept), [1, 1, 1], "every copy, and its filter");
        let unnamed = Some(Ipv4Addr::new(192, 0, 2, 66));
        for on in [None, unnamed] {
            let beside = PosixUdpSocket::bind_shared(at).expect("a socket as zenoh-pico's");
            let chosen = PosixUdpSocket::bind_hearing(
                SocketAddr::from(([0, 0, 0, 0], beside.local().port())),
                &hears(on),
            )
            .expect("bound beside it");
            assert_eq!(shares(&chosen), [0, 0, 1], "its memberships alone, {on:?}");
        }
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// An event object is no descriptor of the kernel's. Turned red by a `descriptor` that reads
        /// an event's handle as one, which would poll a number that names no socket of the wait.
        #[test]
        fn an_event_is_no_descriptor() {
            assert_eq!(descriptor(WaitOn::Event(3)), None);
        }
    }
}
