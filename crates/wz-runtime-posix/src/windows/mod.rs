// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host of the cooperative engine: the seams the POSIX half of this crate gives a
//! Linux process, over the system's own calls instead of a C library's.
//!
//! 1. [`WindowsClock`] -- a [`ClockSource`] over the performance counter
//!    (`QueryPerformanceCounter`), which never steps back, as the host's locks read it
//!    (`wz_host_sync::monotonic_ns`).
//! 2. [`WindowsEntropy`] -- the session core's `EntropySource`, over the process's generator
//!    (`ProcessPrng`).
//! 3. [`WindowsEpoch`] -- the session core's `EpochSource`, over the precise system time
//!    (`GetSystemTimePreciseAsFileTime`).
//! 4. [`net`] -- UDP over Winsock ([`net::WindowsUdpSocket`]), with the group membership a member
//!    of a multicast group asks for; [`stream`] -- TCP over Winsock
//!    ([`stream::WindowsTcpSocket`], its dial and its listener); [`links`](mod@links), the
//!    two as the session shell's links on the heap profile, which is what the pico C ABI's
//!    cooperative engine is opened over; under `session-slot`, the crate's `slot`
//!    holds the two as the stack the slot profile's session host is given
//!    (`slot::WindowsStack`), whose links take their buffers from the program's tables; and
//!    [`group`](mod@group), a multicast group's two sockets as the group transport the shared
//!    group drive loop runs on.
//! 5. [`completion`] -- the I/O completion port a session's links are waited on by, a socket
//!    associated with it skipping the packet of a completion in place where its providers allow, a
//!    wake posted to it and a dequeue of every completion ready in one call; `posted`, on the heap
//!    profile, the overlapped operation each socket keeps standing on it and the wait over it.
//!
//! A socket is made non-inheritable (a child the program starts holds none of them, as a
//! close-on-exec descriptor is not held by a program the process executes). A read never blocks,
//! a wait is bounded, and a write blocks until the stack has taken every byte, as the POSIX
//! sockets of this crate do. On the heap profile the owner of a session's links waits on the
//! completion port of its session (one dequeue in `WindowsWaits`, whatever the count of sockets),
//! each socket keeping one overlapped receive standing into the buffer its link owns, and a
//! thread's own wait on one socket polls it (`WSAPoll`). With `owner-ports` each owner of the
//! process's pool waits on a port of its own, its faces' sockets moved there from their sessions'.
//! Each socket holds a start of Winsock from its making to its close, and the process holds one more
//! from the first of them on (`WINSOCK_KEPT`): the last close would else take Winsock down under a
//! call another thread is in. The one is not let go of: the system allows no `WSACleanup` as an image
//! is unloaded, so a library a program unloads leaves one start behind for each load that opened a
//! socket.
//!
//! What the POSIX half has and this one does not: the console and panic glue of a `#![no_std]`
//! `#![no_main]` program, the control line, the file reads, and the interface lookup a group
//! join falls back to. The first three serve a program built from this crate alone, a node of
//! the kit's kind, which a Windows process is not: what runs the slot profile here is a library a
//! program with its own entry point links. In place of the last, Winsock picks the interface when a
//! join names the unspecified one.

use core::mem::size_of;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use core::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Networking::WinSock as winsock;
use wz_runtime_coop::stream_link::WriteWake;
use wz_runtime_coop::ClockSource;

use crate::windows_arith;

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(feature = "alloc")]
    pub mod links;
}
pub mod completion;
pub mod group;
pub mod net;
wz_runtime_coop::with_heap_link_seams! {
    // The overlapped operations a socket keeps standing on its session's port, the wait over it, and
    // the waits for room beside it.
    #[cfg(feature = "alloc")]
    mod posted;
    #[cfg(all(feature = "alloc", feature = "host-multicast"))]
    pub(crate) use posted::AddressNotices;
    /// What a socket keeps for its session's waits.
    #[cfg(feature = "alloc")]
    pub(crate) type Standing = posted::Posted;
}
wz_runtime_coop::without_heap_link_seams! {
    /// What a socket keeps for its session's waits.
    pub(crate) type Standing = Unheld;
}

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(feature = "alloc")]
    pub use posted::{any_session, let_go_of_ports};
}
wz_runtime_coop::without_heap_link_seams! {
    /// Whether a session of the process has an operation of the system's standing: a slot's
    /// session posts none.
    pub fn any_session() -> bool {
        false
    }

    /// Let go of the ports kept for the process: a slot's session keeps none, so the system writes
    /// no page of its own.
    ///
    /// # Safety
    /// The image is being unloaded.
    pub unsafe fn let_go_of_ports() -> bool {
        true
    }
}
// The host's COM ports as the lines of the cooperative engine's serial links.
#[cfg(feature = "serial")]
pub mod serial;
pub mod stream;
// Winsock's TCP connections, the counter and the generator as what the cooperative engine's
// WebSocket links open with.
#[cfg(feature = "ws")]
pub mod ws;

/// Monotonic [`ClockSource`] over the performance counter.
///
/// Zero-sized and `Copy`: the clock is the system's. The counter never steps back and is not
/// the wall clock (see [`WindowsEpoch`]), so a date set by an administrator moves no timer of a
/// session. A reading is the host's monotonic clock (`wz_host_sync::monotonic_ns`), the one body
/// the process's locks and threads read the counter through: one call a reading, the counter's
/// frequency asked for once a process, since it is fixed at boot, and at the 10 MHz of current
/// Windows a tick scaled by one multiplication.
#[derive(Clone, Copy, Default)]
pub struct WindowsClock;

impl ClockSource for WindowsClock {
    // Out of line, as `PosixClock`'s: the session's readers call this one body, not a copy of
    // the reading and its division each.
    #[inline(never)]
    fn now_us(&self) -> u64 {
        wz_host_sync::monotonic_ns() / 1_000
    }
}

/// The session core's [`EntropySource`](wz_session_core::entropy::EntropySource) over the
/// process's random number generator, `ProcessPrng` (`bcryptprimitives.dll`): the generator
/// `BCryptGenRandom` and `RtlGenRandom` draw from themselves, called with no layer between, so
/// the process loads no `bcrypt.dll` for it. A refusal fails the fill: the cookie nonce and the
/// signing key must never be made of whatever the buffer held.
#[derive(Clone, Copy, Default)]
pub struct WindowsEntropy;

impl wz_session_core::entropy::EntropySource for WindowsEntropy {
    fn try_fill_bytes(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        self.fill(buf)
    }
}

/// The process's generator keeps no state of the caller's and is drawn by threads at once: a
/// session's handles hold it with no lock and, of no bytes, in no cell.
impl wz_session_core::entropy::EntropyHolding for WindowsEntropy {
    const SHARED: Option<wz_session_core::entropy::SharedDraw<Self>> =
        Some(wz_session_core::entropy::SharedDraw::new(Self::fill));
}

impl WindowsEntropy {
    /// Fill `buf` whole from the process's generator, through a shared reference.
    fn fill(&self, buf: &mut [u8]) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        // SAFETY: `buf` is live and writable for the length passed, which is its own.
        let filled = unsafe {
            windows_sys::Win32::Security::Cryptography::ProcessPrng(buf.as_mut_ptr(), buf.len())
        };
        // Documented to return `TRUE` always; a `FALSE` is still a fill that did not happen.
        if filled == 0 {
            return Err(wz_session_core::entropy::EntropyUnavailable);
        }
        Ok(())
    }
}

/// The session core's [`EpochSource`](wz_session_core::epoch::EpochSource) over the precise
/// system time. A date before 1970 is refused rather than read as the epoch.
#[derive(Clone, Copy, Default)]
pub struct WindowsEpoch;

impl wz_session_core::epoch::EpochSource for WindowsEpoch {
    fn try_since_epoch(
        &self,
    ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable> {
        let mut now = windows_sys::Win32::Foundation::FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        // SAFETY: `now` is a live `FILETIME` the call writes; the call cannot fail.
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime(&mut now)
        };
        let intervals = windows_arith::filetime_intervals(now.dwLowDateTime, now.dwHighDateTime);
        let (secs, nanos) = windows_arith::filetime_since_unix_epoch(intervals)
            .ok_or(wz_session_core::epoch::EpochUnavailable)?;
        Ok(wz_session_core::epoch::SinceEpoch { secs, nanos })
    }
}

/// Why a socket call failed: the call, and the Winsock error code it left (`WSAGetLastError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsNetError {
    /// `WSAStartup` failed with this code: the process has no Winsock to give a socket.
    Startup(i32),
    /// `WSASocketW` failed with this code (`WSAEAFNOSUPPORT`: the system has no socket of the
    /// family).
    Socket(i32),
    /// The report of an unreachable port could not be turned off on a datagram socket
    /// (`WSAIoctl(SIO_UDP_CONNRESET)`), with this code.
    ResetReport(i32),
    /// `bind` failed with this code.
    Bind(i32),
    /// `ioctlsocket(FIONBIO)` on a listening or an accepted socket failed with this code.
    NonBlocking(i32),
    /// `setsockopt(SO_REUSEADDR)` failed with this code.
    ReuseAddr(i32),
    /// `setsockopt(IP_ADD_MEMBERSHIP)` or `setsockopt(IPV6_ADD_MEMBERSHIP)` failed with this code:
    /// the group could not be joined on the interface asked for.
    Membership(i32),
    /// A multicast interface was named in the other family than the group's or the socket's (an
    /// IPv4 address for an IPv6 group, an index for an IPv4 one), so no system call was made.
    InterfaceFamily,
    /// `setsockopt` of a multicast egress option (`IP_MULTICAST_IF`, `IP_MULTICAST_TTL`) failed
    /// with this code.
    MulticastOption(i32),
    /// `listen` failed with this code.
    Listen(i32),
    /// `getsockname` failed with this code reading the address a connection, or a datagram to a
    /// group, leaves from.
    SockName(i32),
    /// `sendto` took this many bytes (`SOCKET_ERROR`: refused, with the code in the second
    /// field) of a datagram.
    Send(i32, i32),
    /// `recvfrom` (or a stream's `recv`) failed with this code.
    Recv(i32),
    /// `connect` failed with this code.
    Connect(i32),
    /// `setsockopt(TCP_NODELAY)` failed with this code.
    NoDelay(i32),
    /// `getpeername` failed with this code.
    PeerName(i32),
    /// A stream's `WSASend` failed with this code.
    Write(i32),
    /// `setsockopt(SO_SNDBUF)` or `setsockopt(SO_RCVBUF)` of a buffer an endpoint states failed
    /// with this code.
    Buffer(i32),
    /// `setsockopt(SO_KEEPALIVE)` failed with this code.
    KeepAlive(i32),
}

impl WindowsNetError {
    /// The Winsock code the call left, for a failure of a call that left one.
    pub const fn code(&self) -> Option<i32> {
        match *self {
            Self::Startup(code)
            | Self::Socket(code)
            | Self::ResetReport(code)
            | Self::Bind(code)
            | Self::NonBlocking(code)
            | Self::ReuseAddr(code)
            | Self::Membership(code)
            | Self::MulticastOption(code)
            | Self::Listen(code)
            | Self::SockName(code)
            | Self::Send(_, code)
            | Self::Recv(code)
            | Self::Connect(code)
            | Self::NoDelay(code)
            | Self::PeerName(code)
            | Self::Write(code)
            | Self::Buffer(code)
            | Self::KeepAlive(code) => Some(code),
            Self::InterfaceFamily => None,
        }
    }
}

impl crate::group::CallFailure for WindowsNetError {
    fn call(&self) -> &'static str {
        match self {
            Self::Startup(_) => "Startup",
            Self::Socket(_) => "Socket",
            Self::ResetReport(_) => "ResetReport",
            Self::Bind(_) => "Bind",
            Self::NonBlocking(_) => "NonBlocking",
            Self::ReuseAddr(_) => "ReuseAddr",
            Self::Membership(_) => "Membership",
            Self::InterfaceFamily => "InterfaceFamily",
            Self::MulticastOption(_) => "MulticastOption",
            Self::Listen(_) => "Listen",
            Self::SockName(_) => "SockName",
            Self::Send(..) => "Send",
            Self::Recv(_) => "Recv",
            Self::Connect(_) => "Connect",
            Self::NoDelay(_) => "NoDelay",
            Self::PeerName(_) => "PeerName",
            Self::Write(_) => "Write",
            Self::Buffer(_) => "Buffer",
            Self::KeepAlive(_) => "KeepAlive",
        }
    }

    fn code(&self) -> Option<i32> {
        WindowsNetError::code(self)
    }
}

/// Whether the process holds the start of Winsock that is let go of by nobody ([`keep_a_start`]).
///
/// A wait for a socket's room names the socket by its value and holds nothing of it
/// ([`wait_for_room`]), so another thread may close the socket, the process's last, as the wait
/// begins. `WSACleanup` that finds no start left ends Winsock for every thread of the process, a
/// thread inside a call of it among them; while one is held, that call meets a handle that is no
/// socket and answers so.
///
/// Not let go of as the image is unloaded either: that runs in `DllMain` under the loader's lock,
/// where the system allows no `WSACleanup`, which may unload the libraries of its providers.
static WINSOCK_KEPT: AtomicBool = AtomicBool::new(false);

/// Take a start of Winsock (version 2.2, which every Windows since 98 has), which the system counts:
/// each is let go of by one [`cleanup`]. The process's first takes the one that is kept too.
pub(crate) fn startup() -> Result<(), WindowsNetError> {
    keep_a_start(&WINSOCK_KEPT, take_start, let_go_of_start)?;
    take_start()?;
    #[cfg(test)]
    STARTS_HERE.with(|starts| starts.set(starts.get() + 1));
    Ok(())
}

/// Have one start held past every other, told in `kept`: taken by `take` where none is, and let go
/// of again by `let_go` where another thread told of its own meanwhile. `kept` is told after the
/// start is held, so whoever reads it told may let go of every start of its own.
#[inline(always)]
fn keep_a_start<E>(
    kept: &AtomicBool,
    take: impl FnOnce() -> Result<(), E>,
    let_go: impl FnOnce(),
) -> Result<(), E> {
    if kept.load(Ordering::Acquire) {
        return Ok(());
    }
    take()?;
    if kept.swap(true, Ordering::AcqRel) {
        let_go();
    }
    Ok(())
}

/// The system's count of the starts, one more.
fn take_start() -> Result<(), WindowsNetError> {
    let mut data = winsock::WSADATA::default();
    // SAFETY: `data` is a live `WSADATA` the call writes.
    let rc = unsafe { winsock::WSAStartup(0x0202, &mut data) };
    if rc != 0 {
        return Err(WindowsNetError::Startup(rc));
    }
    Ok(())
}

/// The system's count of the starts, one less: a start [`take_start`] took. A failure leaves nothing
/// for the caller to do.
fn let_go_of_start() {
    // SAFETY: no argument; the start let go of is the caller's own.
    unsafe { winsock::WSACleanup() };
}

/// Let go of a start [`startup`] took.
pub(crate) fn cleanup() {
    #[cfg(test)]
    STARTS_HERE.with(|starts| starts.set(starts.get() - 1));
    let_go_of_start();
}

#[cfg(test)]
std::thread_local! {
    /// The starts of Winsock this thread took by [`startup`] and has not let go of.
    static STARTS_HERE: core::cell::Cell<i64> = const { core::cell::Cell::new(0) };
}

/// The calling thread's last Winsock error.
pub(crate) fn last_error() -> i32 {
    // SAFETY: reads the calling thread's own error slot.
    unsafe { winsock::WSAGetLastError() }
}

/// The system's family number of `at`: `AF_INET` or `AF_INET6`.
pub(crate) fn family_of(at: &SocketAddr) -> i32 {
    match at {
        SocketAddr::V4(_) => i32::from(winsock::AF_INET),
        SocketAddr::V6(_) => i32::from(winsock::AF_INET6),
    }
}

/// A socket of `at`'s family, of `kind` and `protocol`, that no child process inherits, holding a
/// start of Winsock until it is closed ([`close_as`]). Overlapped, as `socket` makes one, so that
/// a blocking call on it behaves as on any other socket of the process.
pub(crate) fn open_socket(
    at: &SocketAddr,
    kind: i32,
    protocol: i32,
) -> Result<winsock::SOCKET, WindowsNetError> {
    startup()?;
    // SAFETY: value arguments and no protocol description.
    let socket = unsafe {
        winsock::WSASocketW(
            family_of(at),
            kind,
            protocol,
            core::ptr::null(),
            0,
            winsock::WSA_FLAG_OVERLAPPED | winsock::WSA_FLAG_NO_HANDLE_INHERIT,
        )
    };
    if socket == winsock::INVALID_SOCKET {
        let refused = WindowsNetError::Socket(last_error());
        cleanup();
        return Err(refused);
    }
    // Told as its close is (`close_as`): the system gives a closed handle's value to the next
    // socket it opens, so which socket a value names at a moment is read off these records.
    wz_session_core::diag_debug!(
        target: wz_session_core::diag::LINK_TARGET,
        "socket {socket:#x} opened on thread {}",
        thread_id()
    );
    Ok(socket)
}

/// Close `socket`, told on the link diagnostics at debug level with `why`, its handle and the
/// thread: the system gives a closed handle's value to the next socket it opens, so a close that
/// ends a socket another holds is read from these records. A failure leaves nothing for the caller
/// to do: the socket is gone either way. The start of Winsock the socket held goes with it.
pub(crate) fn close_as(socket: winsock::SOCKET, why: &'static str) {
    wz_session_core::diag_debug!(
        target: wz_session_core::diag::LINK_TARGET,
        "{why}: socket {socket:#x} closed on thread {}",
        thread_id()
    );
    // SAFETY: the caller's own socket, closed exactly once.
    unsafe { winsock::closesocket(socket) };
    cleanup();
}

/// [`close_as`] of a test's own socket.
#[cfg(test)]
pub(crate) fn close(socket: winsock::SOCKET) {
    close_as(socket, "a test's socket");
}

/// The calling thread's id, as the system's own records name it.
pub(crate) fn thread_id() -> u32 {
    // SAFETY: a plain system call with no argument.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// Set the socket option `name` of `level` on `socket` to `value`: the code when the system
/// refuses.
#[inline(always)]
pub(crate) fn set_option<T>(
    socket: winsock::SOCKET,
    level: i32,
    name: i32,
    value: &T,
) -> Result<(), i32> {
    let len = size_of::<T>() as i32;
    // SAFETY: `value` is a live `T` and the length passed is its size.
    unsafe { set_option_bytes(socket, level, name, (value as *const T).cast::<u8>(), len) }
}

/// [`set_option`] of the `len` bytes at `value`. Out of line: the options are of many types, and
/// each would carry the call and the read of the code of its own.
///
/// # Safety
///
/// `value` points to `len` readable bytes.
#[inline(never)]
unsafe fn set_option_bytes(
    socket: winsock::SOCKET,
    level: i32,
    name: i32,
    value: *const u8,
    len: i32,
) -> Result<(), i32> {
    // SAFETY: the caller states the bytes, which the call only reads.
    if unsafe { winsock::setsockopt(socket, level, name, value, len) } == 0 {
        Ok(())
    } else {
        Err(last_error())
    }
}

/// Switch the boolean socket option `name` of `level` on for `socket` (a `BOOL` of 1).
pub(crate) fn set_flag(socket: winsock::SOCKET, level: i32, name: i32) -> Result<(), i32> {
    set_option(socket, level, name, &1_i32)
}

/// Make `socket` non-blocking (`ioctlsocket(FIONBIO)`): the code when the system refuses.
pub(crate) fn set_nonblocking(socket: winsock::SOCKET) -> Result<(), i32> {
    let mut mode = 1_u32;
    // SAFETY: `mode` is a live `u32` the call reads.
    if unsafe { winsock::ioctlsocket(socket, winsock::FIONBIO, &mut mode) } != 0 {
        return Err(last_error());
    }
    Ok(())
}

/// Keep `socket` from a child process the program starts: `false` when the system refuses. A
/// socket this module opens is made so; one `accept` hands over is asked again here, as the
/// POSIX half sets close-on-exec on an accepted descriptor.
pub(crate) fn keep_from_children(socket: winsock::SOCKET) -> bool {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
    // SAFETY: a socket is a kernel handle the call takes by value.
    unsafe { SetHandleInformation(socket as HANDLE, HANDLE_FLAG_INHERIT, 0) != 0 }
}

/// Whether `socket` has input (a datagram, bytes, the end of a stream, a connection on a
/// listener, or an error the next read reports) within `timeout_ms` milliseconds; at once when
/// it already has, and without waiting at 0. A failed wait is a quiet socket: the read that
/// follows reads and reports the error.
pub(crate) fn poll_readable(socket: winsock::SOCKET, timeout_ms: i32) -> bool {
    #[cfg(test)]
    READABLE_POLLS.with(|polls| polls.set(polls.get() + 1));
    poll_one(socket, winsock::POLLRDNORM, timeout_ms)
}

/// Whether one `WSAPoll` of `socket` for `events` found one, or an error, within `timeout_ms`
/// milliseconds.
fn poll_one(socket: winsock::SOCKET, events: i16, timeout_ms: i32) -> bool {
    polled(socket, events, timeout_ms) != 0
}

/// What one `WSAPoll` of `socket` for `events` told within `timeout_ms` milliseconds: nothing where
/// the time was up first or the poll failed.
#[inline(never)]
fn polled(socket: winsock::SOCKET, events: i16, timeout_ms: i32) -> i16 {
    let mut fd = [winsock::WSAPOLLFD {
        fd: socket,
        events,
        revents: 0,
    }];
    poll(&mut fd, timeout_ms);
    let [fd] = fd;
    fd.revents
}

/// One `WSAPoll` of `fds` within `timeout_ms` milliseconds, each told nothing where the time was up
/// first or the poll failed.
fn poll(fds: &mut [winsock::WSAPOLLFD], timeout_ms: i32) {
    let count = u32::try_from(fds.len()).unwrap_or(u32::MAX);
    // SAFETY: `count` live `WSAPOLLFD`s; the timeout bounds the wait.
    if unsafe { winsock::WSAPoll(fds.as_mut_ptr(), count, timeout_ms) } <= 0 {
        for fd in fds {
            fd.revents = 0;
        }
    }
}

/// Whether `told`, what a poll told of `socket`, is room for a write, or a failure the write reports.
/// The end of the peer's half alone is neither, as this half still sends: the poll tells it as it
/// tells a connection that is gone, which the connection's state tells apart.
fn room_told(socket: winsock::SOCKET, told: i16) -> bool {
    told & (winsock::POLLWRNORM | winsock::POLLERR | winsock::POLLNVAL) != 0
        || (told & winsock::POLLHUP != 0 && stream::is_gone(socket))
}

/// The `WSAPoll`s for input [`poll_readable`] made on this thread, which the tests of a read
/// count.
#[cfg(test)]
pub(crate) fn readable_polls() -> usize {
    READABLE_POLLS.with(core::cell::Cell::get)
}

#[cfg(test)]
std::thread_local! {
    static READABLE_POLLS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The IPv4 address of this host's loopback adapter, found by its interface type in the system's
/// table of unicast addresses (`GetUnicastIpAddressTable`), not by its name, which Windows
/// translates: the adapter every Windows host has, which a group test joins on so that it does not
/// depend on the host's routing. `None` when the table cannot be read or holds no such address.
#[cfg(test)]
pub(crate) fn loopback_v4() -> Option<Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetUnicastIpAddressTable, IF_TYPE_SOFTWARE_LOOPBACK,
        MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE,
    };

    let mut head: *mut MIB_UNICASTIPADDRESS_TABLE = core::ptr::null_mut();
    // SAFETY: the call writes the head of a table it allocates through the out-pointer and returns
    // 0 on success; on failure `head` is not read.
    if unsafe { GetUnicastIpAddressTable(winsock::AF_INET, &mut head) } != 0 || head.is_null() {
        return None;
    }
    // SAFETY: a successful call's table holds `NumEntries` rows from `Table`, live until it is
    // given back below, after the last read of them.
    let rows: &[MIB_UNICASTIPADDRESS_ROW] = unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!((*head).Table).cast(),
            (*head).NumEntries as usize,
        )
    };
    let found = rows.iter().find_map(|row| {
        // SAFETY: both members of the LUID are its one 64-bit value, whose top 16 bits are the
        // interface's type (`NET_LUID_LH.Info.IfType`).
        let if_type = unsafe { row.InterfaceLuid.Value } >> 48;
        // SAFETY: every row of a table asked of `AF_INET` holds an IPv4 address.
        let address = unsafe { row.Address.Ipv4.sin_addr.S_un.S_addr };
        (if_type == u64::from(IF_TYPE_SOFTWARE_LOOPBACK))
            .then(|| Ipv4Addr::from(address.to_ne_bytes()))
    });
    // SAFETY: the table the successful call returned, given back once; `rows` is not read after.
    unsafe { FreeMibTable(head.cast()) };
    found
}

/// What the stack tells of `socket` within `timeout_us`, one of `events` or, where `ends`, its peer's
/// end: beside the port of the session that holds it (`Standing::wait_stack`), else in a poll, which
/// the peer's end always ends. Out of line: a stream's waits and a session's are this one body.
#[inline(never)]
fn told_within(socket: winsock::SOCKET, events: i16, ends: bool, timeout_us: u64) -> i16 {
    Standing::wait_stack(socket, events, ends, timeout_us).unwrap_or_else(|| {
        polled(
            socket,
            events,
            i32::try_from(timeout_us.div_ceil(1_000)).unwrap_or(i32::MAX),
        )
    })
}

/// Wait up to `timeout_us` for room on `socket`: whether it has room.
pub(crate) fn wait_for_room(socket: winsock::SOCKET, timeout_us: u64) -> bool {
    if timeout_us == 0 {
        return poll_writable(socket, 0);
    }
    let told = told_within(socket, winsock::POLLWRNORM, false, timeout_us);
    room_told(socket, told)
}

/// Wait up to `timeout_us` for room on `socket`, for its peer to end the stream or, where `input`,
/// for input (`StreamSocket::wait_to_write`).
pub(crate) fn wait_to_write(socket: winsock::SOCKET, timeout_us: u64, input: bool) -> WriteWake {
    let asked = if input { winsock::POLLRDNORM } else { 0 };
    let told = told_within(socket, winsock::POLLWRNORM | asked, true, timeout_us);
    if room_told(socket, told) {
        return WriteWake::Room;
    }
    windows_arith::woke_to_write(told, ROOM, winsock::POLLRDNORM)
}

/// Whether `socket` takes more bytes (or has failed, which the write that follows reports) within
/// `timeout_ms` milliseconds; at once when it already does. A failed wait is a socket that did not
/// become writable. Once a stream's peer has ended its half, a poll tells of that at once and waits
/// for nothing more, so the rest of the time is `select`'s, whose set of sockets to write to tells of
/// room alone.
pub(crate) fn poll_writable(socket: winsock::SOCKET, timeout_ms: i32) -> bool {
    let deadline = posted::deadline(u64::try_from(timeout_ms).unwrap_or(0).saturating_mul(1_000));
    let told = polled(socket, winsock::POLLWRNORM, timeout_ms);
    if told == 0 || timeout_ms == 0 || room_told(socket, told) {
        return room_told(socket, told);
    }
    let left_ns = deadline.saturating_sub(wz_host_sync::monotonic_ns());
    let (room, failed) = select_to_write(socket, left_ns.div_ceil(1_000));
    room || failed
}

/// What a poll tells of a socket that takes more bytes, or has failed.
const ROOM: i16 = winsock::POLLWRNORM | winsock::POLLERR | winsock::POLLNVAL;

/// Whether `socket` takes more bytes, and whether a connect of it failed, within `wait_us`
/// microseconds: one `select`, which an end of the peer's half does not end. `u64::MAX` bounds no
/// wait, which a `TIMEVAL` cannot say.
pub(crate) fn select_to_write(socket: winsock::SOCKET, wait_us: u64) -> (bool, bool) {
    let mut made = winsock::FD_SET {
        fd_count: 1,
        fd_array: [0; 64],
    };
    made.fd_array[0] = socket;
    let mut failed = winsock::FD_SET {
        fd_count: 1,
        fd_array: [0; 64],
    };
    failed.fd_array[0] = socket;
    let wait = winsock::TIMEVAL {
        tv_sec: i32::try_from(wait_us / 1_000_000).unwrap_or(i32::MAX),
        tv_usec: i32::try_from(wait_us % 1_000_000).unwrap_or(0),
    };
    let bound: *const winsock::TIMEVAL = if wait_us == u64::MAX {
        core::ptr::null()
    } else {
        &wait
    };
    // SAFETY: two live sets of one socket each, and a live timeout or none; the first argument
    // is ignored by Winsock.
    let ready = unsafe { winsock::select(0, core::ptr::null_mut(), &mut made, &mut failed, bound) };
    if ready <= 0 {
        return (false, false);
    }
    (made.fd_count > 0, failed.fd_count > 0)
}

/// The address an IPv4 address is in Winsock's form.
pub(crate) fn in_addr(address: Ipv4Addr) -> winsock::IN_ADDR {
    winsock::IN_ADDR {
        S_un: winsock::IN_ADDR_0 {
            S_addr: u32::from_ne_bytes(address.octets()),
        },
    }
}

/// An IPv6 address in Winsock's form.
pub(crate) fn in6_addr(address: Ipv6Addr) -> winsock::IN6_ADDR {
    winsock::IN6_ADDR {
        u: winsock::IN6_ADDR_0 {
            Byte: address.octets(),
        },
    }
}

/// A socket address as Winsock reads and writes it, of either family: a `SOCKADDR_STORAGE`
/// holding a `SOCKADDR_IN` or a `SOCKADDR_IN6`, and the length of the one it holds. The one
/// conversion between it and [`SocketAddr`], both ways.
pub(crate) struct RawAddr {
    storage: winsock::SOCKADDR_STORAGE,
    len: i32,
}

impl RawAddr {
    /// `at` in Winsock's form, for a call that reads an address (`bind`, `connect`, `sendto`).
    pub(crate) fn of(at: SocketAddr) -> Self {
        let mut storage = winsock::SOCKADDR_STORAGE::default();
        let len = match at {
            SocketAddr::V4(v4) => {
                let sin = winsock::SOCKADDR_IN {
                    sin_family: winsock::AF_INET,
                    sin_port: v4.port().to_be(),
                    sin_addr: in_addr(*v4.ip()),
                    sin_zero: [0; 8],
                };
                // SAFETY: `SOCKADDR_STORAGE` is large and aligned enough for every socket address
                // Winsock has, so a `SOCKADDR_IN` written at its start is in bounds.
                unsafe {
                    core::ptr::write((&mut storage as *mut winsock::SOCKADDR_STORAGE).cast(), sin)
                };
                size_of::<winsock::SOCKADDR_IN>()
            }
            SocketAddr::V6(v6) => {
                let sin6 = winsock::SOCKADDR_IN6 {
                    sin6_family: winsock::AF_INET6,
                    sin6_port: v6.port().to_be(),
                    sin6_flowinfo: v6.flowinfo(),
                    sin6_addr: in6_addr(*v6.ip()),
                    Anonymous: winsock::SOCKADDR_IN6_0 {
                        sin6_scope_id: v6.scope_id(),
                    },
                };
                // SAFETY: as for the IPv4 form: the storage holds any socket address.
                unsafe {
                    core::ptr::write(
                        (&mut storage as *mut winsock::SOCKADDR_STORAGE).cast(),
                        sin6,
                    )
                };
                size_of::<winsock::SOCKADDR_IN6>()
            }
        };
        Self {
            storage,
            len: len as i32,
        }
    }

    /// Room for any address, for a call that writes one (`recvfrom`, `getsockname`, `accept`).
    pub(crate) fn empty() -> Self {
        Self {
            storage: winsock::SOCKADDR_STORAGE::default(),
            len: size_of::<winsock::SOCKADDR_STORAGE>() as i32,
        }
    }

    /// The address, for a call that reads it.
    pub(crate) fn as_ptr(&self) -> *const winsock::SOCKADDR {
        (&self.storage as *const winsock::SOCKADDR_STORAGE).cast()
    }

    /// The address, for a call that writes it.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut winsock::SOCKADDR {
        (&mut self.storage as *mut winsock::SOCKADDR_STORAGE).cast()
    }

    /// The length a call reads.
    pub(crate) fn size(&self) -> i32 {
        self.len
    }

    /// The length a call that writes the address reads as the room it has and sets to the length
    /// it wrote.
    pub(crate) fn size_mut(&mut self) -> &mut i32 {
        &mut self.len
    }

    /// The address Winsock wrote, or `None` for a family other than the two. The flow label is
    /// left out, as the POSIX half leaves it: a link compares its peer by address, port and
    /// scope.
    // Out of line: every call that reads an address ends here, one body for all of them.
    #[inline(never)]
    pub(crate) fn to_socket_addr(&self) -> Option<SocketAddr> {
        let len = usize::try_from(self.len).unwrap_or(0);
        match self.storage.ss_family {
            winsock::AF_INET if len >= size_of::<winsock::SOCKADDR_IN>() => {
                // SAFETY: Winsock wrote an `AF_INET` address, which is a `SOCKADDR_IN`, and the
                // storage is aligned for it.
                let sin = unsafe { &*(self.as_ptr() as *const winsock::SOCKADDR_IN) };
                // SAFETY: every member of the address union is the same four bytes.
                let address = unsafe { sin.sin_addr.S_un.S_addr };
                Some(SocketAddr::V4(SocketAddrV4::new(
                    Ipv4Addr::from(address.to_ne_bytes()),
                    u16::from_be(sin.sin_port),
                )))
            }
            winsock::AF_INET6 if len >= size_of::<winsock::SOCKADDR_IN6>() => {
                // SAFETY: Winsock wrote an `AF_INET6` address, which is a `SOCKADDR_IN6`, and the
                // storage is aligned for it.
                let sin6 = unsafe { &*(self.as_ptr() as *const winsock::SOCKADDR_IN6) };
                // SAFETY: every member of the address union is the same sixteen bytes, and every
                // member of the scope union the same four.
                let (octets, scope) =
                    unsafe { (sin6.sin6_addr.u.Byte, sin6.Anonymous.sin6_scope_id) };
                Some(SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(octets),
                    u16::from_be(sin6.sin6_port),
                    0,
                    scope,
                )))
            }
            _ => None,
        }
    }
}

/// The address a `getsockname` or `getpeername` of `socket` reports: the code when the call
/// fails, `WSAEAFNOSUPPORT` when it names a family other than the two.
// Out of line: a dialled and an accepted stream each ask both ends once, as they open.
#[inline(never)]
pub(crate) fn name_of(
    socket: winsock::SOCKET,
    call: unsafe extern "system" fn(winsock::SOCKET, *mut winsock::SOCKADDR, *mut i32) -> i32,
) -> Result<SocketAddr, i32> {
    let mut name = RawAddr::empty();
    // SAFETY: `name`'s storage and length are live and writable, and the length is its size.
    let rc = unsafe { call(socket, name.as_mut_ptr(), name.size_mut()) };
    if rc != 0 {
        return Err(last_error());
    }
    name.to_socket_addr().ok_or(winsock::WSAEAFNOSUPPORT)
}

/// The address `socket`, bound already and connected to no stream, is bound to, as the system keeps
/// it: `net::bound_at` of the POSIX half, asked where that is.
#[inline(never)]
pub(crate) fn bound_at(socket: winsock::SOCKET) -> SocketAddr {
    name_of(socket, winsock::getsockname)
        .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
}

/// The addresses Winsock's resolver (`getaddrinfo`, of `ws2_32`, whose sockets the process already
/// opens) answers for the host `name`, each at its port, written to the front of `found` in its
/// order: how many, `0` when it answers none, fails, or Winsock does not start. Asked as the POSIX
/// half asks it, of every family and the stream kind alone, as zenoh-pico asks it on Windows
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @ `getaddrinfo(`), and walked as
/// that open walks the answer, in its order.
pub(crate) fn resolve(
    name: &wz_runtime_coop::locator_text::NamedHost<'_>,
    found: &mut [SocketAddr],
) -> usize {
    let text = crate::resolve::terminated(name);
    if startup().is_err() {
        return 0;
    }
    let hints = winsock::ADDRINFOA {
        ai_family: i32::from(winsock::AF_UNSPEC),
        ai_socktype: winsock::SOCK_STREAM,
        ..Default::default()
    };
    let mut answers: *mut winsock::ADDRINFOA = core::ptr::null_mut();
    // SAFETY: `text` ends in a 0 byte, `hints` is live for the call, and the call writes
    // `answers`, which is freed below once read.
    let failed =
        unsafe { winsock::getaddrinfo(text.as_ptr(), core::ptr::null(), &hints, &mut answers) }
            != 0;
    if failed {
        cleanup();
        return 0;
    }
    let mut count: usize = 0;
    let mut next = answers.cast_const();
    // SAFETY: each answer of the list is the resolver's, live until the list is freed.
    while let (Some(answer), Some(place)) = (unsafe { next.as_ref() }, found.get_mut(count)) {
        next = answer.ai_next.cast_const();
        if let Some(at) = answered_address(answer, name.port()) {
            *place = at;
            // `count` names a place of `found`, so the sum does not wrap.
            count = count.wrapping_add(1);
        }
    }
    // SAFETY: `answers` is the list the call made, freed once, and nothing read of it is held.
    unsafe { winsock::freeaddrinfo(answers) };
    cleanup();
    count
}

/// The address of one answer of the resolver, at `port`; `None` for a family other than the two.
fn answered_address(answer: &winsock::ADDRINFOA, port: u16) -> Option<SocketAddr> {
    if answer.ai_addr.is_null() {
        return None;
    }
    let mut raw = RawAddr::empty();
    let len = answer
        .ai_addrlen
        .min(size_of::<winsock::SOCKADDR_STORAGE>());
    // SAFETY: the answer's address holds `ai_addrlen` bytes, and `len` is no more than those nor
    // than the storage's room.
    unsafe {
        core::ptr::copy_nonoverlapping(
            answer.ai_addr.cast_const().cast::<u8>(),
            raw.as_mut_ptr().cast::<u8>(),
            len,
        );
    }
    *raw.size_mut() = i32::try_from(len).ok()?;
    let mut at = raw.to_socket_addr()?;
    at.set_port(port);
    Some(at)
}

wz_runtime_coop::without_heap_link_seams! {
/// What a socket of this module keeps for a session's waits in a build without the heap profile's
/// waits (the slot profile's): nothing, and every read is made in the call. The heap profile's form
/// is `posted::Posted`, the overlapped operation the socket keeps standing.
pub(crate) struct Unheld;

impl Unheld {
    /// Whether a socket's reads complete into the buffer they are given: none is posted here.
    pub(crate) const POSTS: bool = false;

    /// A connected stream's.
    pub(crate) fn stream(_socket: winsock::SOCKET) -> Self {
        Self
    }

    /// A datagram socket's.
    pub(crate) fn datagram(_socket: winsock::SOCKET) -> Self {
        Self
    }

    /// A listener's.
    pub(crate) fn listener(_socket: winsock::SOCKET, _at: SocketAddr) -> Self {
        Self
    }

    /// No receive is posted: the caller reads in the call.
    ///
    /// # Safety
    ///
    /// None here; the heap profile's form keeps `StreamSocket::read_posted`'s contract.
    pub(crate) unsafe fn read(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Option<Result<Option<usize>, i32>> {
        None
    }

    /// No receive completed here.
    pub(crate) fn source(&self) -> Option<SocketAddr> {
        None
    }

    /// No receive stands.
    pub(crate) fn standing(&self) -> wz_runtime_coop::session_drive::PostedRead {
        wz_runtime_coop::session_drive::PostedRead::None
    }

    /// No receive stands to end before a poll.
    pub(crate) fn settle_read(&self, _right: wz_runtime_coop::read_right::ReadRight<'_>) -> bool {
        false
    }

    /// The read in the call, and nothing armed.
    pub(crate) fn read_in_call<T, E>(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        mut read: impl FnMut() -> Result<Option<T>, E>,
    ) -> Result<Option<T>, E> {
        read()
    }

    /// No `AcceptEx` stands: the caller accepts in the call.
    pub(crate) fn accept(&self) -> Option<Result<Option<winsock::SOCKET>, i32>> {
        None
    }

    /// No port to wait beside: the caller polls.
    pub(crate) fn wait_stack(
        _socket: winsock::SOCKET,
        _events: i16,
        _ends: bool,
        _timeout_us: u64,
    ) -> Option<i16> {
        None
    }

    /// Nothing stands to end: the caller closes the handle.
    pub(crate) fn end(&self) -> bool {
        true
    }
}
}

wz_runtime_coop::with_heap_link_seams! {
#[cfg(feature = "alloc")]
/// The waits of this platform's sockets ([`LinkWaits`](wz_runtime_coop::session_drive::LinkWaits)):
/// the I/O completion port of one session ([`completion`]), made when the session's links are
/// asked for their waits, and one dequeue of it whatever the count of sockets. The session keeps, as
/// it opens, a slot of the port for each handle its links may hold at once (`LinkWaits::hold_links`).
/// Each socket a wait names is associated with the port once, in one of those slots and under its
/// key (as the session places its link, `LinkWaits::attach`, or at the first wait that names it),
/// and keeps one overlapped operation standing in it: a receive into the buffer its link owns, a
/// listener's `AcceptEx`, or a receive of no bytes for a reader that reads in the call. A completion's key stays ready until the
/// socket's next read finds its operation standing again, as a poll's readiness is level. The
/// session's wake is a packet posted to the port, one while one is queued. A second thread's wait on
/// the same port (a send that waits for a face's input with nothing held) is answered from what the
/// dequeuing thread took, never by taking it from that thread. Room on a link that owes its stack
/// the rest of a frame is told by an event of the port's (`posted::rooms`): a wait of the session's reader
/// is told of it through the port, and a send that waits sleeps beside the port and takes nothing off
/// it. What neither can tell (a link of the program's, a socket the system refused to associate, one
/// past the slots the session kept) bounds the wait at a look of a millisecond. A wait ends at its time on the port's timer of high resolution, not at a tick of the
/// system's timer. A socket's completions go to
/// the one port it is associated with: with `owner-ports` each owner of the process's pool has a
/// port of its own (`LinkWaits::ready_set`, `posted::OwnerSet`), each face's socket moved onto it
/// from its session's port as the face is given and back as it leaves; without it, or on a system
/// that does not move a socket between ports, the stack makes no readiness set and the team's
/// threads wait on their links with the session's reader. A clone is the same port.
#[derive(Clone)]
pub struct WindowsWaits {
    /// The session's port, or why it has none (the system's code where it made none, the heap's
    /// refusal of the port's memory), whose session is refused at its open (`LinkWaits::hold_links`).
    port: Result<posted::HeldPort, wz_runtime_coop::session_drive::LinksRefused>,
}

#[cfg(not(feature = "alloc"))]
compile_error!(
    "wz-runtime-posix: the Windows heap profile's waits hold a completion port the session's \
     wakers share, which needs this crate's `alloc`"
);

#[cfg(feature = "alloc")]
impl Default for WindowsWaits {
    fn default() -> Self {
        Self {
            port: posted::HeldPort::made(),
        }
    }
}

#[cfg(feature = "alloc")]
impl core::fmt::Debug for WindowsWaits {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WindowsWaits")
            .field("port", &self.port.is_ok())
            .finish()
    }
}

/// How many sockets a wait associates with its port that the port did not hold before it: those
/// past them are looked at by that wait and associated by the waits after it.
#[cfg(feature = "alloc")]
const FRESH_SOCKETS: usize = 8;

#[cfg(feature = "alloc")]
impl WindowsWaits {
    /// A session's waits that kept a slot for each of `links` handles, as an open keeps them.
    #[cfg(test)]
    pub(crate) fn holding(links: usize) -> Self {
        use wz_runtime_coop::session_drive::LinkWaits;
        let waits = Self::default();
        waits.hold_links(links).expect("the heap has room");
        waits
    }

    /// The key the port answers `wait` by: a socket it holds, or its wake; `None` for an entry the
    /// port's completions cannot tell of.
    fn key_of(
        port: &posted::Port,
        wait: &wz_runtime_coop::session_drive::LinkWait,
    ) -> Option<usize> {
        use wz_runtime_coop::session_drive::WaitOn;
        match wait.on {
            WaitOn::Socket(socket) => port.held_key(socket),
            WaitOn::Wake(id) => (id == port.wake_id()).then_some(completion::WAKE_KEY),
            WaitOn::AppLink(_) | WaitOn::Event(_) => None,
        }
    }

    /// Keep a slot of the port for each of `links` handles, once `keep` kept what the host's timed
    /// waits sleep on (`wz_host_sync::keep_timed_waits`): the system's code where it made no port
    /// or kept nothing, which refuses the open.
    #[cfg(feature = "alloc")]
    fn holds(
        &self,
        links: usize,
        keep: fn() -> Result<(), u32>,
    ) -> Result<(), wz_runtime_coop::session_drive::LinksRefused> {
        use wz_runtime_coop::session_drive::LinksRefused;
        let port = self
            .port
            .as_ref()
            .map_err(|refused| *refused)?;
        keep().map_err(|code| LinksRefused::NoWait { code })?;
        port.keep_slots(links)
    }

    /// Wait on `on` for at most `timeout_us`: the port, once the wait ended, and what it was told beside
    /// the port's completions. A wait that names input of a socket, or the port's wake, is the port's
    /// reader's and is in its dequeue; one of room and the bell alone is a send's, which takes nothing
    /// off the port. The sockets of `on` the port does not hold yet are associated first, each marked
    /// ready by its association so its first read since is made at once; an entry neither can tell of
    /// bounds the wait at a look. `None`, and no wait, where the system made no port: no session waits on
    /// such waits, as its open was refused (`LinkWaits::hold_links`).
    fn waited(
        &self,
        on: &[wz_runtime_coop::session_drive::LinkWait],
        timeout_us: u64,
    ) -> Option<(&posted::HeldPort, posted::Asked)> {
        use wz_runtime_coop::session_drive::{WaitOn, LOOK_US};
        let port = self.port.as_ref().ok()?;
        let mut asked = posted::Asked::nothing();
        let mut fresh = [0usize; FRESH_SOCKETS];
        let mut fresh_count = 0usize;
        let mut look = false;
        let mut reads = false;
        for wait in on {
            look |= wait.room && !matches!(wait.on, WaitOn::Socket(socket) if asked.room(socket));
            match wait.on {
                WaitOn::Wake(id) if id == port.bell_id() => {
                    asked.bell();
                    continue;
                }
                WaitOn::Socket(socket) if port.holds(socket) => {}
                WaitOn::Socket(socket) => match fresh.get_mut(fresh_count) {
                    Some(place) => {
                        *place = socket;
                        fresh_count += 1;
                    }
                    None => look = true,
                },
                WaitOn::Wake(id) if id == port.wake_id() => {}
                WaitOn::Wake(_) | WaitOn::AppLink(_) | WaitOn::Event(_) => look = true,
            }
            reads |= wait.input;
        }
        for socket in fresh.iter().take(fresh_count) {
            // One an owner's port holds tells its room there ([`posted::Asked::room`]).
            let held = port.hold(*socket);
            look |= !held
                && on
                    .iter()
                    .any(|wait| wait.input && wait.on == WaitOn::Socket(*socket));
        }
        let deadline = posted::deadline(if look {
            timeout_us.min(LOOK_US)
        } else {
            timeout_us
        });
        if reads {
            // A socket waited on for its room alone is not ended by its input, which its read leaves
            // where it lies: its key stays ready until that read, and would end every wait at once.
            port.wait_beside(&mut asked, deadline, &|state| {
                on.iter().any(|wait| {
                    wait.input
                        && Self::key_of(port, wait).is_some_and(|key| port.ready(state, key))
                })
            });
        } else {
            port.sleep_for(&mut asked, deadline);
        }
        Some((port, asked))
    }
}

#[cfg(feature = "alloc")]
impl wz_runtime_coop::session_drive::LinkWaits for WindowsWaits {
    fn wait(&self, on: &[wz_runtime_coop::session_drive::LinkWait], timeout_us: u64) {
        use wz_runtime_coop::session_drive::WaitOn;
        if on.is_empty() {
            return;
        }
        let Some((port, _)) = self.waited(on, timeout_us) else {
            return;
        };
        // The wake is taken by the wait that names it, as the step after it reads what it woke for.
        if on
            .iter()
            .any(|wait| wait.on == WaitOn::Wake(port.wake_id()))
        {
            port.with_state(|state| state.take_wake());
        }
    }

    /// The entries whose key the port found ready, an entry that asks for room as well and was found to
    /// have it, the bell where its ring was taken, and every entry neither tells of, whose wait was the
    /// bounded look; none else. A
    /// socket's key stays ready for the wait after, until its read finds its operation standing.
    fn wait_ready(
        &self,
        on: &mut [wz_runtime_coop::session_drive::LinkWait],
        timeout_us: u64,
    ) -> usize {
        use wz_runtime_coop::session_drive::WaitOn;
        if on.is_empty() {
            return 0;
        }
        let Some((port, asked)) = self.waited(on, timeout_us) else {
            return on.len();
        };
        port.with_state(|state| {
            let found = crate::front_the_ready(on, on.len(), |_, wait| {
                if wait.on == WaitOn::Wake(port.bell_id()) {
                    return asked.heard();
                }
                // Input the port's completions cannot tell of is looked at by its read.
                let input = || Self::key_of(port, wait).is_none_or(|key| port.ready(state, key));
                let room = || match wait.on {
                    WaitOn::Socket(socket) => {
                        asked.found(socket).unwrap_or_else(|| poll_writable(socket, 0))
                    }
                    WaitOn::Wake(_) | WaitOn::AppLink(_) | WaitOn::Event(_) => true,
                };
                (wait.input && input()) || (wait.room && room())
            });
            if on
                .iter()
                .take(found)
                .any(|wait| wait.on == WaitOn::Wake(port.wake_id()))
            {
                state.take_wake();
            }
            found
        })
    }

    fn attach(&self, on: wz_runtime_coop::session_drive::WaitOn) {
        use wz_runtime_coop::session_drive::WaitOn;
        if let (Ok(port), WaitOn::Socket(socket)) = (&self.port, on) {
            port.hold(socket);
        }
    }

    // A slot of the port for each handle, the overlapped operation of its socket standing in it,
    // kept as the session opens (`posted::Port::keep_slots`). A session the system made no port
    // for is refused here, its open with it: none of its waits could end at its time.
    fn hold_links(&self, links: usize) -> Result<(), wz_runtime_coop::session_drive::LinksRefused> {
        self.holds(links, wz_host_sync::keep_timed_waits)
    }

    fn wait_room(&self, on: wz_runtime_coop::session_drive::WaitOn, timeout_us: u64) -> bool {
        match on {
            wz_runtime_coop::session_drive::WaitOn::Socket(socket) => {
                wait_for_room(socket, timeout_us)
            }
            // Not a socket that takes bytes: the send that follows answers.
            wz_runtime_coop::session_drive::WaitOn::AppLink(_)
            | wz_runtime_coop::session_drive::WaitOn::Wake(_)
            | wz_runtime_coop::session_drive::WaitOn::Event(_) => true,
        }
    }

    // A packet posted to the session's port, whose waker holds the port: a clone of it may outlive
    // the session's waits.
    type Wake = wz_runtime_coop::session_drive::StackWake;

    fn wake(
        &self,
    ) -> Result<
        Option<wz_runtime_coop::session_drive::StackWake>,
        wz_runtime_coop::session_drive::WakeRefused,
    > {
        Ok(self
            .port
            .as_ref()
            .ok()
            .map(|port| wz_runtime_coop::session_drive::StackWake {
                on: wz_runtime_coop::session_drive::WaitOn::Wake(port.wake_id()),
                waker: port.waker(),
            }))
    }

    // Rung beside the same port, so a send that waits for it sleeps with nothing taken off the port.
    fn bell(
        &self,
    ) -> Result<
        Option<wz_runtime_coop::session_drive::StackWake>,
        wz_runtime_coop::session_drive::WakeRefused,
    > {
        let Ok(port) = &self.port else {
            return Ok(None);
        };
        let waker = port
            .bell()
            .ok_or(wz_runtime_coop::session_drive::WakeRefused::Heap)?;
        Ok(Some(wz_runtime_coop::session_drive::StackWake {
            on: wz_runtime_coop::session_drive::WaitOn::Wake(port.bell_id()),
            waker,
        }))
    }

    // A port of its own for each owner of the process's pool, where the system moves a socket
    // between ports (docs/size/win-budget/win-io-structure.md section 4.5). A session with no port of
    // its own associates no socket, so none of its links could be moved to one.
    #[cfg(feature = "owner-ports")]
    fn ready_set(
        &self,
    ) -> Result<Option<wz_runtime_coop::session_drive::AnySet>, wz_session_core::link::HeapRefused> {
        if self.port.is_err() {
            return Ok(None);
        }
        posted::OwnerSet::made()
            .map(wz_runtime_coop::session_drive::AnySet::try_new)
            .transpose()
    }

    // Told without taking a place of the owners' ports: a set asked for once every place is held
    // is not made, and its face stays with its seat. A build without `owner-ports` makes none, so
    // its read team leads and follows on the seat.
    #[cfg(feature = "alloc")]
    fn makes_ready_sets(&self) -> bool {
        #[cfg(feature = "owner-ports")]
        {
            self.port.is_ok() && completion::moves_sockets()
        }
        #[cfg(not(feature = "owner-ports"))]
        {
            false
        }
    }
}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A socket call's failure is written by its call and its code, the text the derived `Debug`
    /// writes of an error of one code, and by its call alone where it left none: every variant's
    /// call is the name `Debug` gives it. Turned red by a call named otherwise than its variant,
    /// a code dropped or one written of a variant that left none.
    #[test]
    fn a_failed_call_is_written_by_its_call_and_its_code() {
        use crate::group::{CallFailure, CallText};
        let every = [
            WindowsNetError::Startup(1),
            WindowsNetError::Socket(1),
            WindowsNetError::ResetReport(1),
            WindowsNetError::Bind(1),
            WindowsNetError::NonBlocking(1),
            WindowsNetError::ReuseAddr(1),
            WindowsNetError::Membership(1),
            WindowsNetError::InterfaceFamily,
            WindowsNetError::MulticastOption(1),
            WindowsNetError::Listen(1),
            WindowsNetError::SockName(1),
            WindowsNetError::Send(-1, 2),
            WindowsNetError::Recv(1),
            WindowsNetError::Connect(1),
            WindowsNetError::NoDelay(1),
            WindowsNetError::PeerName(1),
            WindowsNetError::Write(1),
            WindowsNetError::Buffer(1),
            WindowsNetError::KeepAlive(1),
        ];
        for failure in every {
            let debug = std::format!("{failure:?}");
            let text = std::format!("{}", CallText(failure));
            assert!(
                debug.starts_with(failure.call()),
                "{debug} named {}",
                failure.call()
            );
            let rest = &debug[failure.call().len()..];
            assert!(rest.is_empty() || rest.starts_with('('), "{debug}");
            match failure.code() {
                Some(code) => assert_eq!(text, std::format!("{}({code})", failure.call())),
                None => assert_eq!(text, failure.call()),
            }
        }
        assert_eq!(
            std::format!("{}", CallText(WindowsNetError::Bind(10048))),
            "Bind(10048)"
        );
        assert_eq!(
            std::format!("{}", CallText(WindowsNetError::Send(-1, 7))),
            "Send(7)"
        );
        assert_eq!(
            std::format!("{}", CallText(WindowsNetError::InterfaceFamily)),
            "InterfaceFamily"
        );
    }

    /// An address goes into Winsock's form and comes back as it was, on either family, with the
    /// scope of a link-local end and the length of the form it is; the flow label alone is left
    /// behind.
    #[test]
    fn an_address_round_trips_through_winsocks_form_on_either_family() {
        let scoped = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            7447,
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
                SocketAddr::V4(_) => (
                    i32::from(winsock::AF_INET),
                    size_of::<winsock::SOCKADDR_IN>(),
                ),
                SocketAddr::V6(_) => (
                    i32::from(winsock::AF_INET6),
                    size_of::<winsock::SOCKADDR_IN6>(),
                ),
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
    }

    wz_runtime_coop::with_heap_link_seams! {
        use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake, WaitOn};
        use wz_runtime_coop::stream_link::StreamListen;
        use wz_runtime_coop::udp_link::DatagramSocket;

        /// A wait over a socket, a port and the session's wake is one dequeue, asked for all of the
        /// wait's time with the port's timer armed for its end: neither socket completes, and the
        /// wake, posted before the wait is asked, is what the dequeue takes. Turned red by a wait
        /// that names an event object (`WaitOn::Event`), or one that wakes to look before its time
        /// (a dequeue bounded below the wait's).
        #[test]
        fn a_wait_over_a_socket_its_port_and_the_wake_is_one_dequeue() {
            const HOUR_US: u64 = 3_600_000_000;
            let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let waits = WindowsWaits::holding(8);
            let listener = stream::WindowsTcpListener::bind(at).expect("a listener");
            let port_on = LinkWait::input(listener.input_wait().expect("a port names its socket"));
            let mut socket = net::WindowsUdpSocket::bind(at).expect("a socket");
            let socket_on = LinkWait::input(socket.input_wait().expect("a socket names itself"));
            for on in [port_on, socket_on] {
                waits.attach(on.on);
                assert_eq!(
                    waits.wait_ready(&mut [on], 0),
                    1,
                    "CONTROL: the association marks each for its first read"
                );
            }
            assert!(listener.accepted().expect("a sound listener").is_none());
            assert_eq!(socket.try_recv(&mut [0u8; 16]), Ok(None));
            let wake = waits.wake().ok().flatten().expect("the system makes a port");
            let wake_on = LinkWait::input(wake.on());
            let mut set = [socket_on, port_on, wake_on];
            assert_eq!(waits.wait_ready(&mut set, 0), 0, "CONTROL: quiet");
            // SAFETY: the waker is used here and nowhere after the wake is dropped.
            unsafe { wake.waker() }.wake();
            let (dequeued, armed) = (completion::dequeues(), completion::armed());
            assert_eq!(waits.wait_ready(&mut set, HOUR_US), 1);
            assert_eq!(set.first(), Some(&wake_on));
            // Half the hour is time enough for the wait to reach its dequeue.
            let asked = completion::asked_since(dequeued);
            assert!(
                matches!(asked[..], [ms] if u64::from(ms) > HOUR_US / 2_000),
                "one dequeue asked for the wait's whole time: {asked:?}"
            );
            let rings = completion::armed_since(armed);
            assert!(
                matches!(rings[..], [due] if due > HOUR_US * 5),
                "the timer rings at the wait's end: {rings:?}"
            );
        }

        /// The port's bell and its wake are two: each posted ends the wait that names it alone, the one
        /// taken off the port by a wait for the other among them, and is taken by it once. Turned red
        /// by a bell posted under the wake's key, which the first wait takes from whom it was for.
        #[test]
        fn a_ports_bell_and_its_wake_are_each_taken_by_the_wait_that_names_it() {
            let waits = WindowsWaits::holding(8);
            let wake = waits.wake().ok().flatten().expect("the system makes a port");
            let bell = waits.bell().ok().flatten().expect("a bell of the same port");
            let ready = |on: WaitOn| waits.wait_ready(&mut [LinkWait::input(on)], 0);
            for (rung, quiet) in [(&bell, &wake), (&wake, &bell)] {
                // SAFETY: the waker is used here and nowhere after its wake is dropped.
                unsafe { rung.waker() }.wake();
                assert_eq!(ready(quiet.on()), 0, "not the one rung");
                assert_eq!(ready(rung.on()), 1, "kept for the wait that names it");
                assert_eq!(ready(rung.on()), 0, "and taken by it");
            }
        }

        /// The stack tells it makes readiness sets exactly where it makes one: with `owner-ports`
        /// on a system that moves a socket between ports, none in a build without it, whose read
        /// team then leads and follows on the seat. A session with no port of its own makes none.
        /// Turned red by a stack that tells of sets it never makes, which leaves every face of a
        /// read team with its seat.
        #[test]
        fn the_stack_makes_sets_where_it_tells_it_does() {
            use wz_runtime_coop::session_drive::LinksRefused;
            let waits = WindowsWaits::holding(8);
            assert!(waits.port.is_ok(), "CONTROL: the system made a port");
            #[cfg(feature = "owner-ports")]
            let makes = completion::moves_sockets();
            #[cfg(not(feature = "owner-ports"))]
            let makes = false;
            assert_eq!(waits.makes_ready_sets(), makes);
            assert_eq!(matches!(waits.ready_set(), Ok(Some(_))), makes);
            let portless = WindowsWaits {
                port: Err(LinksRefused::NoWait { code: 1 }),
            };
            assert!(!portless.makes_ready_sets());
            assert!(matches!(portless.ready_set(), Ok(None)));
        }

        /// Waits the system made no port for refuse the open they are kept at, with the system's
        /// code, where they would wait every time at a look of a tick. CONTROL: waits with a port
        /// keep their slots. Turned red by `hold_links` answering `Ok` for no port.
        #[test]
        fn waits_with_no_port_refuse_the_open() {
            use wz_runtime_coop::session_drive::LinksRefused;
            assert_eq!(WindowsWaits::default().hold_links(8), Ok(()), "CONTROL");
            let portless = WindowsWaits {
                port: Err(LinksRefused::NoWait { code: 1450 }),
            };
            assert_eq!(
                portless.hold_links(8),
                Err(LinksRefused::NoWait { code: 1450 })
            );
        }

        /// The refusal of a quota the system ran out of.
        fn kept_none() -> Result<(), u32> {
            Err(1450)
        }

        /// Waits whose timed waits the system keeps nothing for (no event or timer for the host's
        /// waiters, `wz_host_sync::keep_timed_waits`) refuse the open they are kept at, with the
        /// system's code, where a timed wait would otherwise find none later. Turned red by an open
        /// that keeps its slots without asking.
        #[test]
        fn waits_whose_timed_waits_are_kept_nothing_refuse_the_open() {
            use wz_runtime_coop::session_drive::LinksRefused;
            let waits = WindowsWaits::default();
            assert_eq!(
                waits.holds(8, kept_none),
                Err(LinksRefused::NoWait { code: 1450 })
            );
        }

    }

    /// Each socket holds a start of Winsock from its making to its close, one not made holds none,
    /// and a name's asking holds one no longer than the asking. Turned red by a close or a refusal
    /// that leaves its start taken, or by a start let go of twice.
    #[test]
    fn every_start_of_winsock_is_let_go_of_with_what_took_it() {
        let held = || STARTS_HERE.with(core::cell::Cell::get);
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        assert_eq!(held(), 0);
        let first = open_socket(&at, winsock::SOCK_DGRAM, winsock::IPPROTO_UDP).expect("a socket");
        let second =
            open_socket(&at, winsock::SOCK_STREAM, winsock::IPPROTO_TCP).expect("a socket");
        assert_eq!(held(), 2, "one for each");
        assert!(
            open_socket(&at, winsock::SOCK_STREAM, winsock::IPPROTO_UDP).is_err(),
            "no stream of that protocol"
        );
        assert_eq!(held(), 2, "none for a socket not made");
        close(first);
        close(second);
        assert_eq!(held(), 0);
        let mut found = [at; 1];
        resolve(&crate::resolve::named("tcp/localhost:7447"), &mut found);
        assert_eq!(held(), 0, "a name's asking keeps none");
    }

    /// The close of a socket leaves Winsock started whatever other socket the process holds: a call
    /// made after it is told its handle is no socket, not that Winsock is not started. The one start
    /// kept is one, whichever thread takes it, and none is told of where the system gave none. Turned
    /// red by a start that keeps none, by one kept for each socket, by a thread that keeps a second
    /// beside another's, or by `kept` told before the start is held.
    #[test]
    fn the_last_close_leaves_winsock_started() {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        close(open_socket(&at, winsock::SOCK_DGRAM, winsock::IPPROTO_UDP).expect("a socket"));
        assert!(WINSOCK_KEPT.load(Ordering::Acquire));
        let mut kind = 0_i32;
        let mut len = size_of::<i32>() as i32;
        // SAFETY: a live `i32` of the length passed; the handle is never a socket's.
        let answer = unsafe {
            winsock::getsockopt(
                winsock::INVALID_SOCKET,
                winsock::SOL_SOCKET,
                winsock::SO_TYPE,
                (&mut kind as *mut i32).cast(),
                &mut len,
            )
        };
        let code = last_error();
        assert_eq!(
            (answer, code),
            (winsock::SOCKET_ERROR, winsock::WSAENOTSOCK)
        );

        let kept = AtomicBool::new(false);
        let starts = core::cell::Cell::new(0);
        let let_go = || starts.set(starts.get() - 1);
        assert_eq!(keep_a_start(&kept, || Err(1), let_go), Err(1));
        assert!(!kept.load(Ordering::Acquire), "none was taken");
        for _ in 0..2 {
            let take = || {
                assert!(!kept.load(Ordering::Acquire), "told of once held");
                starts.set(starts.get() + 1);
                Ok::<(), i32>(())
            };
            assert_eq!(keep_a_start(&kept, take, let_go), Ok(()));
            assert_eq!(starts.get(), 1, "one, by the first alone");
        }
        let kept = AtomicBool::new(false);
        let beside = || {
            // Another thread's, told of while this one takes its own.
            kept.store(true, Ordering::Release);
            starts.set(starts.get() + 1);
            Ok::<(), i32>(())
        };
        assert_eq!(keep_a_start(&kept, beside, let_go), Ok(()));
        assert_eq!(starts.get(), 1, "the second is let go of");
    }
}
