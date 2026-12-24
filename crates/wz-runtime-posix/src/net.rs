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
use wz_runtime_coop::udp_link::{DatagramSocket, Received, SERVICE_WAIT_MS};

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
    // the session lets go of it, after every holder of its waker.
    type Wake = FdWake;

    fn wake(&self) -> Option<FdWake> {
        FdWake::open()
    }

    // The kernel's own set where it registers a socket once (`ready`); elsewhere none, and the
    // session's reader keeps gathering its waits.
    #[cfg(all(
        feature = "alloc",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    fn ready_set(
        &self,
    ) -> Option<alloc::boxed::Box<dyn wz_runtime_coop::session_drive::ReadySet>> {
        ready::KernelSet::made().map(|set| {
            alloc::boxed::Box::new(set)
                as alloc::boxed::Box<dyn wz_runtime_coop::session_drive::ReadySet>
        })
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

/// Read what `fd`, a wake's read end, holds until it holds nothing: the wake is quiet again.
fn drain(fd: c_int) {
    let mut buf = [0u8; 64];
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
    /// An eventfd (Linux, Android): one descriptor both read and written, which never blocks.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn open() -> Option<Self> {
        // SAFETY: value arguments; the call makes a descriptor or fails.
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        Self::of_event(fd)
    }

    /// The wake of the eventfd `fd`, or none where the call that made it failed (`fd` below
    /// zero). A wake is made only of a descriptor that was made: one made of a failure and let go of
    /// would close a descriptor no one owns, and leave `errno` naming that close and not the failure.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn of_event(fd: c_int) -> Option<Self> {
        if fd < 0 {
            None
        } else {
            Some(Self { read: fd, write: fd })
        }
    }

    /// A pipe, both ends non-blocking and closed on exec, where the host has no eventfd.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    fn open() -> Option<Self> {
        let mut ends = [0 as c_int; 2];
        // SAFETY: a live array of two descriptors, which the call writes.
        if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
            return None;
        }
        let [read, write] = ends;
        let wake = Self { read, write };
        for fd in ends {
            if set_nonblocking(fd, true).is_err() || set_close_on_exec(fd).is_err() {
                return None;
            }
        }
        Some(wake)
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

/// Wait up to `timeout_ms` milliseconds for the descriptor `fd` to have input. A failed or
/// interrupted wait is a quiet descriptor: the read that follows reads and reports the error.
pub(crate) fn poll_readable(fd: c_int, timeout_ms: c_int) {
    poll_one(fd, libc::POLLIN, timeout_ms);
}

/// One `poll` of `fd` for `events`, as `poll` answers: 1 once an event, an error or a hang-up is
/// there, 0 when the time is up first, negative with `errno` set when the wait failed.
#[inline(never)]
fn poll_one(fd: c_int, events: libc::c_short, timeout_ms: c_int) -> c_int {
    let mut pfd = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    // SAFETY: one live `pollfd`; the timeout bounds the wait.
    unsafe { libc::poll(&mut pfd, 1, timeout_ms) }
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

/// A socket address as the kernel reads and writes it, of either family: a `sockaddr_storage`
/// holding a `sockaddr_in` or a `sockaddr_in6`, and the length of the one it holds. The one
/// conversion between it and [`SocketAddr`], both ways.
pub(crate) struct RawAddr {
    storage: libc::sockaddr_storage,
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
                // SAFETY: `sockaddr_storage` is large and aligned enough for every socket address
                // the kernel has, so a `sockaddr_in` written at its start is in bounds.
                unsafe { core::ptr::write(this.as_mut_ptr().cast(), sin) };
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
                // SAFETY: as for the IPv4 form: the storage holds any socket address.
                unsafe { core::ptr::write(this.as_mut_ptr().cast(), sin6) };
                size_of::<libc::sockaddr_in6>()
            }
        };
        this.len = len as libc::socklen_t;
        this
    }

    /// Room for any address, for a call that writes one (`recvfrom`, `getsockname`, `accept`).
    // Out of line: the receive, `name_of` and `Self::of` each start from the room, and each
    // inlined carried the zeroing of its own.
    #[inline(never)]
    pub(crate) fn empty() -> Self {
        Self {
            // SAFETY: an all-zero `sockaddr_storage` is a valid value of it.
            storage: unsafe { core::mem::zeroed() },
            len: size_of::<libc::sockaddr_storage>() as libc::socklen_t,
        }
    }

    /// The address, for a call that reads it.
    pub(crate) fn as_ptr(&self) -> *const libc::sockaddr {
        (&self.storage as *const libc::sockaddr_storage).cast()
    }

    /// The address, for a call that writes it.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut libc::sockaddr {
        (&mut self.storage as *mut libc::sockaddr_storage).cast()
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
/// written with a leading zero; `getaddrinfo` answers such a text with that one address of the
/// stream kind, as it reads it by the same reader. Every other text, a name, a scope or a short or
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
    /// (`commons/zenoh-util/src/net/mod.rs` @ `socket.bind_device(Some(iface.as_bytes()))?;`). The
    /// kernel reads the name by the length passed, as that call passes it.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn bind_to_device(&self, iface: &str) -> Result<(), PosixNetError> {
        // SAFETY: the name's bytes are live for the call and the length passed is theirs.
        unsafe {
            set_option_bytes(
                self.fd,
                libc::SOL_SOCKET,
                libc::SO_BINDTODEVICE,
                iface.as_ptr().cast(),
                iface.len() as libc::socklen_t,
            )
        }
        .map_err(PosixNetError::BindDevice)
    }

    /// A socket bound to `at`; `shared` sets `SO_REUSEADDR` and `SO_REUSEPORT` first, which is
    /// what lets a group's receiver bind the port another member on this host already holds.
    fn open(at: SocketAddr, shared: bool) -> Result<Self, PosixNetError> {
        let fd = open_socket(family_of(&at), libc::SOCK_DGRAM).map_err(PosixNetError::Socket)?;
        // Owned from here, so an early return closes it.
        let this = Self { fd };
        if let Err(e) = set_receive_timeout_ms(fd, SERVICE_WAIT_MS) {
            return Err(PosixNetError::ReceiveTimeout(e));
        }
        if shared {
            set_flag(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR).map_err(PosixNetError::ReuseAddr)?;
            set_flag(fd, libc::SOL_SOCKET, libc::SO_REUSEPORT).map_err(PosixNetError::ReusePort)?;
        }
        call_at(fd, at, libc::bind).map_err(PosixNetError::Bind)?;
        Ok(this)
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
    /// socket's two is an error too: there is no end to judge it by.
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
        // SAFETY: `buf` and `src`, the only buffers `msg` names, are live and writable for the
        // lengths it gives.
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
        Ok(Some(if msg.msg_flags & libc::MSG_TRUNC != 0 {
            Received::cut_to(len, from)
        } else {
            Received::whole(len, from)
        }))
    }
}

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
            *room.src.size_mut() = size_of::<libc::sockaddr_storage>() as libc::socklen_t;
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

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), PosixNetError> {
        let dest = RawAddr::of(to);
        // SAFETY: `bytes` and `dest` are live for the call, lengths match.
        let sent = unsafe {
            libc::sendto(
                self.fd,
                bytes.as_ptr().cast(),
                bytes.len(),
                0,
                dest.as_ptr(),
                dest.size(),
            )
        };
        if sent == bytes.len() as isize {
            return Ok(());
        }
        let code = errno();
        // A connected socket reports a port unreachable its peer's host answered an earlier
        // datagram with as the error of its next send, which takes nothing and clears the report:
        // that datagram is lost, as a datagram to a gone peer is, and the link goes on.
        if Self::CONNECTS && code == libc::ECONNREFUSED {
            return Ok(());
        }
        Err(PosixNetError::Send(sent, code))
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

    #[cfg(feature = "multicast-send-hold")]
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        crate::measured(|| poll_writable(self.fd, timeout_us))
    }

    wz_runtime_coop::with_heap_link_seams! {
        #[cfg(feature = "multicast-send-hold")]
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
            PosixNetError::Send(_, code) => crate::datagram_loss::lost_datagram(code),
            _ => None,
        }
    }

    fn refuses_address(error: &PosixNetError) -> bool {
        matches!(error, PosixNetError::Socket(libc::EAFNOSUPPORT))
    }

    fn address_in_use(error: &PosixNetError) -> bool {
        matches!(error, PosixNetError::Bind(libc::EADDRINUSE))
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = PosixWaits;

        fn input_wait(&self) -> Option<WaitOn> {
            wait_on(self.fd)
        }

    }
}

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(feature = "host-multicast")]
    impl PosixUdpSocket {
        /// What a wait for room on this socket names it by.
        pub(crate) fn room_wait(&self) -> Option<WaitOn> {
            wait_on(self.fd)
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
    #[cfg(all(feature = "group-own-source-filter", target_os = "linux"))]
    use super::multicast::OwnSourceFilter;
    use super::*;
    use wz_runtime_coop::group_transport::GroupInterface;

    /// A socket bound to the loopback address is on the host's loopback NIC: the host's list
    /// names it and the answer is that the stack could say. Turned red by a socket that leaves
    /// the question to the provided answer (undetermined), or a walk that names no interface of an
    /// address one holds.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_loopback_socket_is_on_the_loopback_nic() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        let mut named = std::vec::Vec::new();
        assert!(
            socket.interfaces_of(socket.local().ip(), &mut |name: &str| {
                named.push(std::string::String::from(name));
            }),
            "the host's list was read"
        );
        assert_eq!(named, ["lo"]);
    }

    /// A socket bound out of the loopback interface is bound to its address of the family asked
    /// for, at the port the host chose for a dial, and one out of an interface the host has not, or of no name, is
    /// refused before a socket is opened, where zenoh-pico's open fails. Turned red by a bind that
    /// leaves the socket on the address it was handed, or binds one for an interface absent.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_socket_bound_out_of_an_interface_holds_its_address() {
        let at = SocketAddr::from(([0, 0, 0, 0], 0));
        let socket = PosixUdpSocket::bind_on_interface(at, "lo").expect("the loopback's socket");
        assert_eq!(socket.local().ip(), IpAddr::from([127, 0, 0, 1]));
        assert_ne!(socket.local().port(), 0);
        let v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0));
        let socket = PosixUdpSocket::bind_on_interface(v6, "lo").expect("its IPv6 socket");
        assert_eq!(socket.local().ip(), IpAddr::V6(Ipv6Addr::LOCALHOST));
        for absent in ["wz-no-such-if0", ""] {
            assert!(
                matches!(
                    PosixUdpSocket::bind_on_interface(at, absent),
                    Err(PosixNetError::NoInterface)
                ),
                "{absent:?}"
            );
        }
    }

    /// Under `device` a dial whose endpoint names the loopback binds its socket to that device
    /// itself, which the kernel reads back by its name, at the address a dial that names none
    /// binds; a device the host has not is refused, a refusal tried again; a dial that names none
    /// (the CONTROL) is bound to no device. Turned red by a socket bound out of the device's
    /// address, or bound to no device.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_device_dial_binds_its_socket_to_the_device_by_name() {
        use wz_runtime_coop::udp_link::dial_socket;
        use wz_session_core::policy::UdpInterfaceBind;
        use wz_session_core::transport_refusal::LinkOpenError;
        let device_of = |socket: &PosixUdpSocket| {
            let mut name = [0u8; libc::IFNAMSIZ];
            let mut len = name.len() as libc::socklen_t;
            // SAFETY: `name` holds `len` bytes, and `len` is live for the call.
            let rc = unsafe {
                libc::getsockopt(
                    socket.fd(),
                    libc::SOL_SOCKET,
                    libc::SO_BINDTODEVICE,
                    name.as_mut_ptr().cast(),
                    &mut len,
                )
            };
            assert_eq!(rc, 0);
            let end = name.iter().position(|b| *b == 0).unwrap_or(len as usize);
            std::string::String::from_utf8_lossy(&name[..end]).into_owned()
        };
        let node = IpAddr::from([0, 0, 0, 0]);
        let peer = SocketAddr::from(([127, 0, 0, 1], 7447));
        let device = UdpInterfaceBind::Device;
        let on_lo =
            dial_socket::<PosixUdpSocket>(&(), node, peer, "udp/127.0.0.1:7447#iface=lo", device)
                .expect("bound to lo");
        assert_eq!(device_of(&on_lo), "lo");
        // Connected, the socket names the address it sends from; a connect to no family undoes
        // that and leaves the one it was bound to.
        // SAFETY: every field of a `sockaddr` is an integer, of which zero is a value.
        let mut nobody: libc::sockaddr = unsafe { core::mem::zeroed() };
        nobody.sa_family = libc::AF_UNSPEC as libc::sa_family_t;
        // SAFETY: `nobody` is a live socket address of the length passed.
        let rc = unsafe {
            libc::connect(
                on_lo.fd(),
                &nobody,
                core::mem::size_of::<libc::sockaddr>() as libc::socklen_t,
            )
        };
        assert_eq!(rc, 0);
        assert_eq!(
            on_lo.local().ip(),
            node,
            "on the address a dial naming none binds"
        );
        let plain = dial_socket::<PosixUdpSocket>(&(), node, peer, "udp/127.0.0.1:7447", device)
            .expect("CONTROL");
        assert_eq!(device_of(&plain), "", "CONTROL");
        assert_eq!(
            dial_socket::<PosixUdpSocket>(
                &(),
                node,
                peer,
                "udp/127.0.0.1:7447#iface=wz-no-such-if0",
                device,
            )
            .err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(
            plain.bind_to_device("wz-no-such-if0"),
            Err(PosixNetError::BindDevice(libc::ENODEV))
        );
    }

    /// A dialled socket is connected to its peer: it is handed the peer's datagram and not a
    /// stranger's, which the kernel drops. A port unreachable the peer's host answers once the
    /// peer is gone is no failure: the receive that meets it reads nothing, and the send that
    /// meets it loses its datagram and succeeds. Turned red by a dial that leaves the socket
    /// unconnected (the stranger's datagram is read), by a send that reports the refusal
    /// (`PosixUdpSocket::send_to`), or by a receive that reads it as the socket's failure
    /// (`PosixUdpSocket::receive`).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_dialled_socket_hears_its_peer_alone_and_reads_a_refusal_as_a_lost_datagram() {
        use wz_runtime_coop::udp_link::dial_socket;
        use wz_session_core::policy::UdpInterfaceBind;
        let peer = PosixUdpSocket::bind(LOOPBACK).expect("the peer");
        let stranger = PosixUdpSocket::bind(LOOPBACK).expect("a stranger");
        let node = IpAddr::from([127, 0, 0, 1]);
        let to = peer.local();
        let mut dialled = dial_socket::<PosixUdpSocket>(
            &(),
            node,
            to,
            "udp/127.0.0.1:7447",
            UdpInterfaceBind::Address,
        )
        .expect("dialled");
        let mut buf = [0u8; 16];
        stranger.send_to(dialled.local(), b"stray").expect("sent");
        peer.send_to(dialled.local(), b"peer").expect("sent");
        dialled.wait_readable(1_000);
        let got = dialled
            .recv_waiting(&mut buf)
            .expect("a receive")
            .expect("the peer's datagram");
        assert_eq!((&buf[..got.len], got.from), (&b"peer"[..], to));
        assert_eq!(
            dialled.try_recv(&mut buf).expect("a receive"),
            None,
            "the stranger's datagram never reached the socket"
        );

        drop(peer);
        dialled.send_to(to, b"one").expect("the first send goes");
        dialled.wait_readable(1_000);
        assert_eq!(
            dialled
                .try_recv(&mut buf)
                .expect("a refusal the receive meets is no failure"),
            None
        );
        dialled.send_to(to, b"two").expect("the next send goes");
        dialled.wait_readable(1_000);
        dialled
            .send_to(to, b"three")
            .expect("a refusal the send meets is no failure");
        assert_eq!(
            dialled.try_recv(&mut buf).expect("a receive"),
            None,
            "the send took the refusal"
        );
    }

    // A session's wake is a seam of the heap profile alone: a build that unifies the slot profile
    // in has no wake to make.
    wz_runtime_coop::with_heap_link_seams! {
        /// A wake whose eventfd was not made is none, and closes nothing: `errno` still names
        /// what the failed call set. Turned red by a wake made of the failure and let go of, whose
        /// close of a descriptor below zero sets `EBADF`.
        #[cfg(target_os = "linux")]
        #[test]
        fn a_wake_whose_eventfd_failed_closes_nothing() {
            // SAFETY: the calling thread's own `errno`, written once here.
            unsafe { *libc::__errno_location() = libc::EMFILE };
            assert!(FdWake::of_event(-1).is_none());
            assert_eq!(errno(), libc::EMFILE, "the failure is what errno names");
            let made = FdWake::open().expect("CONTROL: the host makes an eventfd");
            assert!(made.read >= 0 && made.read == made.write);
        }
    }

    /// A POSIX datagram socket receives what is queued in the call that asks: its links post no
    /// receive into their buffers and keep them as they did. Turned red (no build) by the constant
    /// set on this platform's socket.
    #[test]
    fn a_posix_datagram_socket_names_no_completion() {
        const { assert!(!<PosixUdpSocket as DatagramSocket>::COMPLETES_INTO_BUFFER) };
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// The host's waits tell they make ready sets, and make the kernel's set with no session.
        /// Turned red by a host that tells a set it cannot make, which would leave a session's
        /// faces with no owner and its read task its seat alone, or one that makes a set it does
        /// not tell, which leaves its read task a team of leaders.
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
        #[test]
        fn the_hosts_waits_make_the_ready_sets_they_tell() {
            assert!(PosixWaits.makes_ready_sets(), "the host tells a set");
            assert!(PosixWaits.ready_set().is_some(), "the kernel's set made");
        }
    }

    /// The host's resolver answers `localhost` with its loopback addresses, each at the port the
    /// name is dialled at, and the answer is cut at the room it is given; an answer given no room
    /// is none. Turned red by an address answered at the wrong port or past the room, or by a
    /// resolver not asked.
    #[test]
    fn the_host_resolver_answers_a_name_with_its_addresses() {
        let name = crate::resolve::named("tcp/localhost:7447");
        let unset = SocketAddr::from(([0, 0, 0, 0], 0));
        let mut found = [unset; 4];
        let count = resolve(&name, &mut found);
        assert!(count >= 1, "localhost resolves");
        let answered = found.get(..count).expect("the count is within the room");
        for at in answered {
            assert!(at.ip().is_loopback(), "{at}");
            assert_eq!(at.port(), 7447, "{at}");
        }
        let mut one = [unset; 1];
        assert_eq!(resolve(&name, &mut one), 1);
        assert_eq!(one.first().map(SocketAddr::port), Some(7447));
        assert_eq!(resolve(&name, &mut []), 0);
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

    /// The IPv6 loopback, on a port the kernel picks.
    const LOOPBACK_V6: SocketAddr = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0);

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
            // SAFETY: the storage is a plain value of `sockaddr_storage`'s size, live for the read.
            unsafe {
                core::slice::from_raw_parts(
                    raw.as_ptr().cast::<u8>(),
                    size_of::<libc::sockaddr_storage>(),
                )
            }
            .to_vec()
        };
        let empty = RawAddr::empty();
        assert_eq!(empty.size() as usize, size_of::<libc::sockaddr_storage>());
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

    /// A datagram between two IPv6 sockets is taken with its source, and the source is the
    /// sender's own end, as a link compares it. Needs the host's IPv6 loopback.
    #[test]
    fn an_ipv6_datagram_is_taken_with_its_source() {
        let a = PosixUdpSocket::bind(LOOPBACK_V6).expect("an IPv6 socket");
        let mut b = PosixUdpSocket::bind(LOOPBACK_V6).expect("a second IPv6 socket");
        assert_eq!(b.local().ip(), LOOPBACK_V6.ip());
        assert_ne!(b.local().port(), 0, "the locator must name a real port");
        a.send_to(b.local(), b"ping6").expect("a send");
        let mut buf = [0u8; 16];
        let Received { len, from: src, .. } = b
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("a datagram within the receive timeout");
        assert_eq!(&buf[..len], b"ping6");
        assert_eq!(src, a.local(), "the source is the sender's end");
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

    /// A bind of a port another socket holds is refused as that, kept apart from a stack with no
    /// socket to give and from a family the kernel lacks. CONTROL: a descriptor the process has no
    /// more of is `Exhausted`. Turned red by a refusal that names every failed bind one way.
    #[test]
    fn a_port_another_socket_holds_is_refused_as_in_use() {
        use wz_runtime_coop::udp_link::bind_refused;
        use wz_session_core::transport_refusal::LinkOpenError;

        let first = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        let taken = PosixUdpSocket::bind(first.local())
            .err()
            .expect("the port is held");
        assert_eq!(
            bind_refused::<PosixUdpSocket>(taken),
            LinkOpenError::AddressInUse
        );
        assert_eq!(
            bind_refused::<PosixUdpSocket>(PosixNetError::Socket(libc::EMFILE)),
            LinkOpenError::Exhausted,
            "CONTROL: no descriptor left"
        );
        assert_eq!(
            bind_refused::<PosixUdpSocket>(PosixNetError::Socket(libc::EAFNOSUPPORT)),
            LinkOpenError::Unsupported
        );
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

    /// The hop limit is set in the option of the socket's family, and read back from it.
    #[test]
    fn the_hop_limit_is_the_option_of_the_sockets_family() {
        let get = |fd: c_int, level: c_int, name: c_int| -> c_int {
            let mut value: c_int = -1;
            let mut len = size_of::<c_int>() as libc::socklen_t;
            // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
            let rc = unsafe {
                libc::getsockopt(fd, level, name, (&mut value as *mut c_int).cast(), &mut len)
            };
            assert_eq!(rc, 0);
            value
        };
        let v4 = PosixUdpSocket::bind(LOOPBACK).expect("an IPv4 socket");
        v4.set_multicast_hops(4).expect("a hop limit");
        assert_eq!(get(v4.fd(), libc::IPPROTO_IP, libc::IP_MULTICAST_TTL), 4);
        let v6 = PosixUdpSocket::bind(LOOPBACK_V6).expect("an IPv6 socket");
        v6.set_multicast_hops(6).expect("a hop limit");
        assert_eq!(
            get(v6.fd(), libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_HOPS),
            6
        );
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
        assert_eq!(poll_one(near.fd(), libc::POLLIN, 2_000), 1, "a datagram");
    }

    #[test]
    fn a_descriptor_is_closed_on_exec_and_a_bad_one_is_refused() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        set_close_on_exec(socket.fd()).expect("close-on-exec");
        let flags = unsafe { libc::fcntl(socket.fd(), libc::F_GETFD) };
        assert_ne!(flags & libc::FD_CLOEXEC, 0);
        assert_eq!(set_close_on_exec(-1), Err(libc::EBADF));
    }

    #[test]
    fn a_bind_on_port_zero_names_the_port_the_kernel_chose() {
        let socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        assert_eq!(socket.local().ip(), LOOPBACK.ip());
        assert_ne!(
            socket.local().port(),
            0,
            "the locator must name a real port"
        );
    }

    /// Red when a socket keeps the address it was bound to: the unspecified one reaches no peer.
    #[test]
    fn a_connected_socket_names_the_address_its_datagrams_leave_from() {
        let (far, _) = pair();
        let any = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let near = PosixUdpSocket::bind(any).expect("a socket");
        let bound = near.local();
        assert_eq!(bound.ip(), any.ip());
        near.connect(far.local()).expect("connected");
        assert_eq!(near.local(), SocketAddr::new(LOOPBACK.ip(), bound.port()));
        assert_eq!(bound_at(-1), any, "no socket names no address");
    }

    #[test]
    fn a_datagram_sent_to_a_socket_is_taken_with_its_source() {
        let (a, mut b) = pair();
        a.send_to(b.local(), b"ping").expect("a send");
        let mut buf = [0u8; 16];
        let Received { len, from: src, .. } = b
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("a datagram within the receive timeout");
        assert_eq!(&buf[..len], b"ping");
        assert_eq!(
            src,
            a.local(),
            "the source is the sender's address and port"
        );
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
        b.wait_readable(100);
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

    #[test]
    fn a_quiet_socket_answers_nothing_yet_both_ways_and_does_not_block() {
        let mut socket = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        let mut buf = [0u8; 16];
        assert_eq!(socket.try_recv(&mut buf), Ok(None));
        let started = std::time::Instant::now();
        assert_eq!(socket.recv_waiting(&mut buf), Ok(None));
        let waited = started.elapsed();
        assert!(
            waited < std::time::Duration::from_millis(200),
            "a wait is bounded by the receive timeout, took {waited:?}"
        );
    }

    #[test]
    fn a_queued_datagram_is_taken_without_waiting() {
        let (a, mut b) = pair();
        a.send_to(b.local(), b"now").expect("a send");
        // Let the loopback deliver it, then ask without waiting.
        b.wait_readable(100);
        let mut buf = [0u8; 16];
        let Received { len, .. } = b
            .try_recv(&mut buf)
            .expect("no error")
            .expect("a queued datagram");
        assert_eq!(&buf[..len], b"now");
        assert_eq!(b.try_recv(&mut buf), Ok(None), "and then nothing");
    }

    #[test]
    fn a_longer_receive_timeout_is_taken_and_a_datagram_still_wakes_the_wait_at_once() {
        let (a, mut b) = pair();
        assert!(b.set_receive_timeout(2000), "the kernel takes two seconds");
        // A thread would make this test timing-dependent; send first, then ask: the wait returns
        // with the datagram without using its two seconds.
        a.send_to(b.local(), b"early").expect("a send");
        let started = std::time::Instant::now();
        let mut buf = [0u8; 16];
        let Received { len, .. } = b
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("the datagram");
        assert_eq!(&buf[..len], b"early");
        assert!(
            started.elapsed() < std::time::Duration::from_millis(500),
            "a queued datagram does not wait out the timeout"
        );

        // And a quiet socket now waits as long as it was told.
        assert!(b.set_receive_timeout(150));
        let started = std::time::Instant::now();
        assert_eq!(b.recv_waiting(&mut buf), Ok(None));
        let waited = started.elapsed();
        assert!(
            waited >= std::time::Duration::from_millis(120),
            "the wait is the armed 150 ms, took {waited:?}"
        );
    }

    /// A classic socket filter run as the kernel runs one at a UDP socket, on a datagram from
    /// `port` whose network header is `net`: how much of the datagram it keeps.
    #[cfg(all(feature = "group-own-source-filter", target_os = "linux"))]
    fn run_filter(program: &[libc::sock_filter], port: u16, net: &[u8]) -> u32 {
        let base = libc::SKF_NET_OFF as u32;
        let mut a = 0u32;
        let mut pc = 0usize;
        while let Some(op) = program.get(pc) {
            pc += 1;
            match u32::from(op.code) {
                c if c == libc::BPF_LD | libc::BPF_H | libc::BPF_ABS => {
                    assert_eq!(op.k, 0, "the source port opens the UDP header");
                    a = u32::from(port);
                }
                c if c == libc::BPF_LD | libc::BPF_W | libc::BPF_ABS => {
                    let at = op.k.wrapping_sub(base) as usize;
                    let word: [u8; 4] = net
                        .get(at..at + 4)
                        .expect("a word of the network header")
                        .try_into()
                        .expect("four bytes");
                    a = u32::from_be_bytes(word);
                }
                c if c == libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K => {
                    pc += usize::from(if a == op.k { op.jt } else { op.jf });
                }
                c if c == libc::BPF_RET | libc::BPF_K => return op.k,
                other => panic!("an instruction the filter does not write: {other:#x}"),
            }
        }
        panic!("the program ran past its end")
    }

    /// The filter of a group's own send socket drops a datagram from its address and port and keeps
    /// one from another port or another address, in either family, run as the kernel runs it; an
    /// own address the source alone does not tell (an IPv6 scope, the unspecified address, port
    /// zero) has no filter. Turned red by a comparison that jumps to the wrong place, a source
    /// read at the wrong offset of its header, or a filter made for a scoped or unspecified address
    /// (`OwnSourceFilter::of`).
    #[cfg(all(feature = "group-own-source-filter", target_os = "linux"))]
    #[test]
    fn the_own_source_filter_drops_only_the_own_address_and_port() {
        let keep = OwnSourceFilter::KEEP;
        let v4 = |ip: [u8; 4]| {
            let mut net = [0u8; 20];
            net[0] = 0x45;
            net[12..16].copy_from_slice(&ip);
            net
        };
        let own = SocketAddr::from(([10, 0, 0, 5], 40_000));
        let filter = OwnSourceFilter::of(own).expect("an IPv4 source");
        let program = filter.program();
        assert_eq!(program.len(), 6);
        assert_eq!(
            run_filter(program, 40_000, &v4([10, 0, 0, 5])),
            0,
            "its own"
        );
        assert_eq!(
            run_filter(program, 40_001, &v4([10, 0, 0, 5])),
            keep,
            "another port"
        );
        assert_eq!(
            run_filter(program, 40_000, &v4([10, 0, 0, 6])),
            keep,
            "another address"
        );

        let v6 = |ip: Ipv6Addr| {
            let mut net = [0u8; 40];
            net[0] = 0x60;
            net[8..24].copy_from_slice(&ip.octets());
            net
        };
        let addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 5);
        let own = SocketAddr::V6(SocketAddrV6::new(addr, 40_000, 0, 0));
        let filter = OwnSourceFilter::of(own).expect("an IPv6 source with no scope");
        let program = filter.program();
        assert_eq!(program.len(), 12);
        assert_eq!(run_filter(program, 40_000, &v6(addr)), 0, "its own");
        assert_eq!(run_filter(program, 40_001, &v6(addr)), keep, "another port");
        // One address for each of the four words the source is compared in.
        for other in [
            Ipv6Addr::new(0x2002, 0xdb8, 0, 0, 0, 0, 0, 5),
            Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0, 0, 0, 5),
            Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 1, 0, 5),
            Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 6),
        ] {
            assert_eq!(run_filter(program, 40_000, &v6(other)), keep, "{other}");
        }

        let scoped = SocketAddrV6::new(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 5), 40_000, 0, 3);
        assert!(
            OwnSourceFilter::of(SocketAddr::V6(scoped)).is_none(),
            "a scoped address is left to the receive"
        );
        assert!(OwnSourceFilter::of(SocketAddr::from(([0, 0, 0, 0], 40_000))).is_none());
        assert!(OwnSourceFilter::of(SocketAddr::from(([10, 0, 0, 5], 0))).is_none());
    }

    /// A socket that has the kernel drop what one socket sent never receives it, and still receives
    /// what another socket sent: the member's datagram is the first its receive finds, with nothing
    /// queued behind it. The CONTROL is the same two sends to a socket with no filter, whose first
    /// datagram is the own one. Turned red by a filter the kernel refuses
    /// (`PosixUdpSocket::drop_sent_by`), or one that drops the member's datagram too.
    #[cfg(all(feature = "group-own-source-filter", target_os = "linux"))]
    #[test]
    fn the_kernel_drops_what_the_own_socket_sent_and_keeps_a_members() {
        let own = PosixUdpSocket::bind(LOOPBACK).expect("the own socket");
        let member = PosixUdpSocket::bind(LOOPBACK).expect("a member's socket");
        let mut plain = PosixUdpSocket::bind(LOOPBACK).expect("a socket with no filter");
        let mut filtered = PosixUdpSocket::bind(LOOPBACK).expect("a filtered socket");
        assert!(
            filtered.drop_sent_by(own.local()),
            "the kernel takes the filter"
        );
        for to in [plain.local(), filtered.local()] {
            own.send_to(to, b"own").expect("a send");
            member.send_to(to, b"member").expect("a send");
        }
        let mut buf = [0u8; 16];
        let Received { len, from, .. } = plain
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("a datagram");
        assert_eq!(
            (&buf[..len], from),
            (&b"own"[..], own.local()),
            "CONTROL: the own datagram comes first"
        );
        let Received { len, from, .. } = filtered
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("a datagram");
        assert_eq!(
            (&buf[..len], from),
            (&b"member"[..], member.local()),
            "the own datagram was dropped"
        );
        assert_eq!(
            filtered.recv_waiting(&mut buf),
            Ok(None),
            "and nothing is queued behind it"
        );
    }

    /// A datagram longer than the buffer is the buffer's length and told cut, in the one receive
    /// that took it (`MSG_TRUNC` in the header's flags), and one that fits after it is whole, so a
    /// link counts the first and reads none of it. Turned red by a receive that reads the cut from
    /// anything but the kernel's flags, or that leaves it out.
    #[test]
    fn a_datagram_longer_than_the_buffer_is_told_cut_to_it() {
        let (a, mut b) = pair();
        a.send_to(b.local(), b"0123456789").expect("a send");
        a.send_to(b.local(), b"0123").expect("a send");
        let mut buf = [0u8; 4];
        assert_eq!(
            b.recv_waiting(&mut buf),
            Ok(Some(Received::cut_to(4, a.local()))),
            "the longer datagram, cut to the buffer"
        );
        assert_eq!(
            b.try_recv(&mut buf),
            Ok(Some(Received::whole(4, a.local()))),
            "one exactly as long as the buffer is whole"
        );
    }

    /// A datagram one byte past the zenoh preset's MTU, read into the buffer a link of that preset
    /// receives into, is told cut, so the link refuses it, a handshake message as any other; one of
    /// exactly the MTU is whole (the CONTROL). Linux alone: a macOS socket sends no datagram past
    /// its `net.inet.udp.maxdgram` of 9,216 bytes. Turned red by a buffer other than the MTU, or
    /// an MTU other than zenoh's.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_datagram_past_the_zenoh_mtu_is_told_cut_and_one_of_it_is_whole() {
        let mtu = usize::from(wz_session_core::link::UDP_MAX_MTU);
        let (a, mut b) = pair();
        let mut buf = std::vec![0u8; wz_runtime_coop::udp_link::UDP_RX_CAPACITY];
        a.send_to(b.local(), &std::vec![7u8; mtu + 1])
            .expect("a datagram an IPv4 socket carries");
        assert_eq!(
            b.recv_waiting(&mut buf),
            Ok(Some(Received::cut_to(mtu, a.local()))),
            "past the MTU"
        );
        a.send_to(b.local(), &std::vec![8u8; mtu])
            .expect("CONTROL: a datagram of the MTU");
        assert_eq!(
            b.recv_waiting(&mut buf),
            Ok(Some(Received::whole(mtu, a.local()))),
            "CONTROL: the MTU's own length"
        );
    }

    #[test]
    fn binding_a_port_that_is_taken_is_a_bind_error() {
        let first = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
        match PosixUdpSocket::bind(first.local()) {
            Err(PosixNetError::Bind(e)) => assert_eq!(e, libc::EADDRINUSE),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("a second bind on a taken port must fail"),
        }
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// An event object is no descriptor of the kernel's: a wait that names one beside a quiet
        /// socket is the bounded look, as one that names a handle of another stack's is, and a
        /// wait for room on one finds it. Turned red by a `descriptor` that reads an event's handle
        /// as a descriptor, which would poll a number that names no socket of the wait.
        #[test]
        fn an_event_is_no_descriptor_and_bounds_a_wait_at_a_look() {
            use std::time::{Duration, Instant};

            assert_eq!(descriptor(WaitOn::Event(3)), None);
            let (quiet, _sender) = pair();
            let started = Instant::now();
            PosixWaits.wait(
                &[
                    LinkWait::input(quiet.input_wait().expect("a socket names its descriptor")),
                    LinkWait::input(WaitOn::Event(3)),
                ],
                5_000_000,
            );
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "an event is the bounded look, took {:?}",
                started.elapsed()
            );
            assert!(PosixWaits.wait_room(WaitOn::Event(3), 0));
        }

        /// The stack's waits name each socket by its descriptor: a wait over a set whose last
        /// socket has a datagram ends at once, one over quiet sockets sleeps its time, and one
        /// that names a handle of another stack's, or more sockets than the set holds, is the
        /// bounded look. A socket with room answers a wait for room. Turned red by a wait that
        /// names only the first socket, or sleeps its whole time on what it cannot name.
        #[test]
        fn the_stacks_waits_name_each_socket_and_look_at_what_they_cannot() {
            use std::time::{Duration, Instant};
            use std::vec::Vec;

            let (quiet, sender) = pair();
            let ready = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
            let on = |socket: &PosixUdpSocket| {
                LinkWait::input(socket.input_wait().expect("a socket names its descriptor"))
            };
            let mut set: Vec<LinkWait> = (0..crate::WAIT_SET_SOCKETS).map(|_| on(&quiet)).collect();

            let started = Instant::now();
            PosixWaits.wait(&set, 100_000);
            assert!(
                started.elapsed() >= Duration::from_millis(80),
                "CONTROL: quiet sockets that fill the set sleep the wait's time"
            );

            let started = Instant::now();
            PosixWaits.wait(&[on(&quiet), LinkWait::input(WaitOn::AppLink(7))], 5_000_000);
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "a handle of another stack's is the bounded look, took {:?}",
                started.elapsed()
            );

            set.push(on(&quiet));
            let started = Instant::now();
            PosixWaits.wait(&set, 5_000_000);
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "a wait past the set is the bounded look, took {:?}",
                started.elapsed()
            );

            set.pop();
            set.pop();
            set.push(on(&ready));
            sender.send_to(ready.local(), b"wake").expect("a send");
            let started = Instant::now();
            PosixWaits.wait(&set, 5_000_000);
            assert!(
                started.elapsed() < Duration::from_millis(2_500),
                "the datagram on the set's last socket ended the wait, took {:?}",
                started.elapsed()
            );

            assert!(
                PosixWaits.wait_room(on(&quiet).on, 1_000),
                "an idle datagram socket has room"
            );
        }

        /// A wait that tells what it found ready moves the socket with a datagram and the handle it
        /// cannot name to the front, and answers two: the quiet sockets stay behind. A set of quiet
        /// sockets alone answers none. Turned red by a wait that answers every entry, which would
        /// ask a quiet port for a connection after every wait.
        #[test]
        fn the_stacks_wait_moves_what_it_found_ready_to_the_front() {
            let (quiet, sender) = pair();
            let ready = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
            let on = |socket: &PosixUdpSocket| {
                LinkWait::input(socket.input_wait().expect("a socket names its descriptor"))
            };
            let mut set = [on(&quiet), on(&quiet)];
            assert_eq!(
                PosixWaits.wait_ready(&mut set, 10_000),
                0,
                "CONTROL: quiet sockets alone are none ready"
            );

            let elsewhere = LinkWait::input(WaitOn::AppLink(7));
            sender.send_to(ready.local(), b"wake").expect("a send");
            // The datagram has arrived once a wait on its socket alone ends; nothing reads it.
            PosixWaits.wait(&[on(&ready)], 5_000_000);
            let mut set = [on(&quiet), on(&ready), on(&quiet), elsewhere];
            let found = PosixWaits.wait_ready(&mut set, 5_000_000);
            assert_eq!(found, 2, "the socket with a datagram and the handle it cannot name");
            assert_eq!(set.get(..found), Some(&[on(&ready), elsewhere][..]));
        }

        /// A stack's wake ends a wait over the links beside it once its waker is woken from
        /// another thread, and the wait that found it leaves it quiet: the next wait sleeps its
        /// time. CONTROL: before the waker is woken the wait sleeps too. Turned red by a wake
        /// that is never named to the kernel, or one left ready after the wait that found it.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_stacks_wake_ends_the_wait_beside_it_and_is_quiet_after() {
            use std::time::{Duration, Instant};

            let (quiet, _sender) = pair();
            let wake = PosixWaits.wake().expect("the host makes a wake");
            let set = [
                LinkWait::input(quiet.input_wait().expect("a descriptor")),
                LinkWait::input(wake.on()),
            ];
            let started = Instant::now();
            PosixWaits.wait(&set, 50_000);
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "CONTROL: nothing woke it"
            );
            // SAFETY: the thread that takes the waker is joined before the wake is dropped.
            let waker = unsafe { wake.waker() };
            let waking = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                waker.wake();
            });
            let started = Instant::now();
            PosixWaits.wait(&set, 10_000_000);
            let waited = started.elapsed();
            waking.join().expect("the waking thread");
            assert!(
                waited < Duration::from_secs(5),
                "the wake ended the wait: {waited:?}"
            );
            let started = Instant::now();
            PosixWaits.wait(&set, 50_000);
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "the wait that found the wake left it quiet"
            );
        }

        /// A wake is read only by a wait that found it ready: one past the set, which the wait
        /// did not name to the kernel, keeps its word for the next wait, which ends at once.
        /// CONTROL: the first wait is the bounded look. Turned red by a wait that reads every wake
        /// it was given, ready or not.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_wake_the_wait_did_not_find_ready_keeps_its_word() {
            use std::time::{Duration, Instant};
            use std::vec::Vec;

            let (quiet, _sender) = pair();
            let wake = PosixWaits.wake().expect("the host makes a wake");
            let mut set: Vec<LinkWait> = (0..crate::WAIT_SET_SOCKETS)
                .map(|_| LinkWait::input(quiet.input_wait().expect("a descriptor")))
                .collect();
            set.push(LinkWait::input(wake.on()));
            wake.wake();
            let started = Instant::now();
            PosixWaits.wait(&set, 5_000_000);
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "CONTROL: a wait past the set is the bounded look"
            );
            let started = Instant::now();
            PosixWaits.wait(&[LinkWait::input(wake.on())], 5_000_000);
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "the wake the first wait did not look at was left ready, took {:?}",
                started.elapsed()
            );
        }

        /// A wait reads the wake it found ready and no socket beside it, past an entry before the
        /// wake that it could not name to the kernel: a socket with a datagram keeps it for its
        /// link. Turned red by a wake looked for at the place of its entry in the wait rather than
        /// in the set the kernel was handed (the wake left ready), or by a ready socket read as a
        /// wake (its datagram gone).
        #[cfg(feature = "alloc")]
        #[test]
        fn a_wait_reads_the_ready_wake_and_no_socket_beside_it() {
            let (_quiet, sender) = pair();
            let ready = PosixUdpSocket::bind(LOOPBACK).expect("a socket");
            let on = |socket: &PosixUdpSocket| {
                LinkWait::input(socket.input_wait().expect("a socket names its descriptor"))
            };
            let wake = PosixWaits.wake().expect("the host makes a wake");
            sender.send_to(ready.local(), b"data").expect("a send");
            // The datagram has arrived once a wait on its socket alone ends; nothing reads it.
            PosixWaits.wait(&[on(&ready)], 5_000_000);
            assert_eq!(
                PosixWaits.wait_ready(&mut [on(&ready)], 0),
                1,
                "CONTROL: the datagram waits on its socket"
            );
            wake.wake();
            let elsewhere = LinkWait::input(WaitOn::AppLink(7));
            PosixWaits.wait(&[elsewhere, on(&ready), LinkWait::input(wake.on())], 5_000_000);
            assert_eq!(
                PosixWaits.wait_ready(&mut [on(&ready)], 0),
                1,
                "the socket keeps its datagram"
            );
            assert_eq!(
                PosixWaits.wait_ready(&mut [LinkWait::input(wake.on())], 0),
                0,
                "the wake the wait found ready was read"
            );
        }

        /// A wake's waker counts nothing: a clone of it let go of leaves the wake's descriptors
        /// open, and a clone woken makes the wake ready; the wake's own drop closes them.
        /// CONTROL: the descriptor is open while the wake stands. Turned red by a waker whose drop
        /// closes what it wakes, or a wake whose drop leaves its descriptors open.
        #[test]
        fn a_wakes_clones_count_nothing_and_its_drop_closes_its_descriptors() {
            let wake = PosixWaits.wake().expect("the host makes a wake");
            let WaitOn::Wake(read) = wake.on() else {
                panic!("a wake is named as a wake");
            };
            let read = c_int::try_from(read).expect("a descriptor's number");
            let open = |fd: c_int| {
                // SAFETY: a query of a descriptor's flags, which touches no memory.
                unsafe { libc::fcntl(fd, libc::F_GETFD) >= 0 }
            };
            assert!(open(read), "CONTROL: the wake's descriptor is open");
            // SAFETY: every clone is let go of before the wake is dropped below.
            let waker = unsafe { wake.waker() };
            let clone = waker.clone();
            drop(waker);
            assert!(open(read), "a clone let go of closed nothing");
            clone.wake();
            assert_eq!(
                PosixWaits.wait_ready(&mut [LinkWait::input(wake.on())], 0),
                1,
                "the clone made the wake ready"
            );
            drop(wake);
            assert!(!open(read), "the wake's drop closed its descriptor");
        }
    }
}
