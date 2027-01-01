// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The I/O completion port a session's read task waits on (docs/size/win-budget/win-io-structure.md
//! section 4.1): made once a session, each socket the task reads associated with it under the
//! socket's own handle, which is what a wait names the socket by, a wake posted to it as a packet no
//! socket's key names, and one dequeue taking every completion that is ready.
//!
//! A receive posted on an associated socket that completes in the call that posts it queues a packet
//! all the same, unless the socket is set to skip it (`FILE_SKIP_COMPLETION_PORT_ON_SUCCESS`); then
//! its bytes are the caller's at once and the port is not asked for them. The skip is set only where
//! every provider of the socket's protocol hands out handles of the file system
//! (`XP1_IFS_HANDLES`): a layered provider that does not may still queue the packet, so a socket not
//! given the skip reads a completion in place as standing until its packet is dequeued.
//!
//! With `owner-ports` a socket can be moved from the port it is associated with to another
//! ([`CompletionPort::take_over`]): how a thread of a read team that owns a face has the face's
//! completions on a port of its own (docs/size/win-budget/win-io-structure.md section 4.5).
//!
//! A dequeue that is to end at an instant ([`CompletionPort::dequeue_until`]) is ended by the
//! port's own timer of high resolution, which queues a packet to the port when it rings: the
//! system's wait alone ends at a tick of its timer (15.625 ms unless a process asks for less),
//! which would make every wait of a millisecond one of a tick. Win32 has no call that ties an object
//! to a port, so the packet is the I/O manager's (`NtAssociateWaitCompletionPacket`), imported from
//! `ntdll`, and a system without the timer (before Windows 10 1803) makes no port.

use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, GENERIC_ALL, HANDLE, INVALID_HANDLE_VALUE, NTSTATUS,
    STATUS_CANCELLED, STATUS_SUCCESS,
};
use windows_sys::Win32::Networking::WinSock as ws;
use windows_sys::Win32::Storage::FileSystem::SetFileCompletionNotificationModes;
use windows_sys::Win32::System::Threading::{
    CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
    TIMER_ALL_ACCESS,
};
use windows_sys::Win32::System::WindowsProgramming::{
    FILE_SKIP_COMPLETION_PORT_ON_SUCCESS, FILE_SKIP_SET_EVENT_ON_HANDLE,
};
use windows_sys::Win32::System::IO::{
    CreateIoCompletionPort, GetQueuedCompletionStatusEx, PostQueuedCompletionStatus,
    OVERLAPPED_ENTRY,
};
#[cfg(feature = "owner-ports")]
use windows_sys::{
    Wdk::Storage::FileSystem::{
        FileReplaceCompletionInformation, NtSetInformationFile, FILE_COMPLETION_INFORMATION,
    },
    Win32::System::IO::IO_STATUS_BLOCK,
};

/// The key of a wake's packet: `INVALID_SOCKET`'s value, which no socket's handle is.
pub const WAKE_KEY: usize = usize::MAX;

/// The key of the packet the port's timer queues when it rings, which no socket's key is (a
/// slot's address) and which no dequeue hands out.
const TIMER_KEY: usize = usize::MAX - 1;

/// How far from the instant a dequeue is to end at the timer may already be armed for and be left
/// as it is: the half millisecond a timer of high resolution rings late by on the hosts measured,
/// so a wait made again for the same due (a reader woken by input) arms nothing.
const TIMER_REACH_NS: u64 = 500_000;

/// What [`CompletionPort::armed_for`] holds while the timer is armed for no instant.
const UNARMED: u64 = 0;

// The I/O manager's calls that tie a port's timer to the port, which Win32 has no form of, imported
// from `ntdll` by name as `windows-sys` imports its own (`NtSetInformationFile`): every Windows the
// toolchain builds for has them (Windows 8 and later), and a lookup at run time would import a
// resolver of functions by name, which the library's package refuses.
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "ntdll.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(
    not(target_arch = "x86"),
    link(name = "ntdll.dll", kind = "raw-dylib", modifiers = "+verbatim")
)]
unsafe extern "system" {
    /// `NtCreateWaitCompletionPacket`: a packet object an object's signal queues to a port.
    #[link_name = "NtCreateWaitCompletionPacket"]
    fn create_wait_packet(packet: *mut HANDLE, access: u32, attributes: *const c_void) -> NTSTATUS;
    /// `NtAssociateWaitCompletionPacket`: queue the packet to a port, under a key, once an object
    /// is signalled; whether it already was is written to the last argument.
    #[link_name = "NtAssociateWaitCompletionPacket"]
    fn associate_wait_packet(
        packet: HANDLE,
        port: HANDLE,
        object: HANDLE,
        key: *mut c_void,
        context: *mut c_void,
        status: NTSTATUS,
        information: usize,
        signalled: *mut u8,
    ) -> NTSTATUS;
    /// `NtCancelWaitCompletionPacket`: end the packet's association, and take its packet off the
    /// port where it is queued and the second argument asks so.
    #[link_name = "NtCancelWaitCompletionPacket"]
    fn cancel_wait_packet(packet: HANDLE, remove_queued: u8) -> NTSTATUS;
}

/// The modes an associated socket is given where its providers allow: a completion in place
/// queues no packet, and sets no event of the socket's handle, which no wait reads.
const SKIP_IN_PLACE: u8 =
    (FILE_SKIP_COMPLETION_PORT_ON_SUCCESS | FILE_SKIP_SET_EVENT_ON_HANDLE) as u8;

/// How many providers of one protocol are read. A host with more is one whose sockets are not
/// given the skip: their completions in place are read off the port as any other.
const PROVIDERS_READ: usize = 8;

/// What a socket associated with the port does with a receive that completes in the call that
/// posts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPlace {
    /// It queues no packet: the call's answer is the completion, and the row reads its bytes then.
    Skipped,
    /// It queues a packet, as a receive that completes later does.
    Queued,
}

/// A kernel object of this module's, closed as it drops; null for one not made.
pub(super) struct Object(pub(super) HANDLE);

impl Drop for Object {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a handle this module made, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// A packet an object's signal queues to a port, once for each time it is tied: Win32 has no call that
/// ties an object to a port, so it is the I/O manager's.
pub(super) struct WaitPacket(Object);

impl WaitPacket {
    /// A packet tied to nothing: the I/O manager's status where it makes none.
    pub(super) fn new() -> Result<Self, u32> {
        let mut made = Self(Object(core::ptr::null_mut()));
        // SAFETY: a live handle the call writes; no attributes are named.
        let status = unsafe { create_wait_packet(&mut made.0 .0, GENERIC_ALL, core::ptr::null()) };
        if status < 0 {
            return Err(status as u32);
        }
        Ok(made)
    }

    /// Have the signal of `object` queue the packet to `port` under `key`, at once where it is
    /// signalled already: whether it is, `None` where the system refuses. `mark` is what the packet's
    /// entry names in place of an operation. Made with no tie standing.
    pub(super) fn tie(
        &self,
        port: &CompletionPort,
        object: HANDLE,
        key: usize,
        mark: usize,
    ) -> Option<bool> {
        let mut signalled = 0u8;
        // SAFETY: the packet, the port and the object are live for the call, and `signalled` is a live
        // local it writes; the key and the mark are values the system hands back.
        let tied = unsafe {
            associate_wait_packet(
                self.0 .0,
                port.port.0,
                object,
                core::ptr::without_provenance_mut::<c_void>(key),
                core::ptr::without_provenance_mut::<c_void>(mark),
                STATUS_SUCCESS,
                0,
                &mut signalled,
            )
        };
        (tied >= 0).then_some(signalled != 0)
    }

    /// Tie it to nothing, and take it off its port where it is queued: whether it is tied to nothing
    /// now.
    fn untie(&self) -> bool {
        // SAFETY: the packet is live.
        let cancelled = unsafe { cancel_wait_packet(self.0 .0, 1) };
        cancelled == STATUS_SUCCESS || cancelled == STATUS_CANCELLED
    }
}

impl Drop for WaitPacket {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            self.untie();
        }
    }
}

/// An I/O completion port: the one wait of a read task, over every socket associated with it and the
/// wakes posted to it, and the timer that ends a dequeue at its instant.
pub struct CompletionPort {
    /// The packet the timer's ring queues to the port while it is tied. Dropped first, then the timer
    /// it is tied to.
    packet: WaitPacket,
    /// A timer of high resolution, whose ring queues [`TIMER_KEY`] through `packet`.
    timer: Object,
    port: Object,
    /// The instant on the host's monotonic clock the timer is armed for, [`UNARMED`] for none:
    /// read and written by the one thread that dequeues at a time.
    armed_for: AtomicU64,
}

// SAFETY: the port is a kernel object; associating, posting to and dequeuing from one port are
// calls the system makes safe from any thread, and the handle is closed once, by the drop.
unsafe impl Send for CompletionPort {}
// SAFETY: as for `Send`: every method takes `&self` and is one system call on the handle.
unsafe impl Sync for CompletionPort {}

/// How many threads that took packets off a port the system lets run at once before it holds
/// back another's dequeue: no bound. The system counts a thread against the port it last dequeued
/// for as long as that thread runs, whatever it runs, so a program's thread that waited on its
/// session's port once (its open) and then spins on a count (a ping program waiting for its
/// answer) would hold a bound of one alone, and the read task's dequeue would be given no packet
/// until that thread blocked. The bound is a thread pool's; who dequeues a session's port is the
/// port's own rule (`posted::Port::wait_for`).
const RUNNING_THREADS: u32 = u32::MAX;

impl CompletionPort {
    /// A port of its own, whose dequeue no running thread holds back ([`RUNNING_THREADS`]), with
    /// its timer: the system's code when it makes none, a Win32 error, or the I/O manager's status
    /// where it made no packet.
    pub fn new() -> Result<Self, u32> {
        // SAFETY: no file and no port are named; the call makes a port.
        let port = Object(unsafe {
            CreateIoCompletionPort(
                INVALID_HANDLE_VALUE,
                core::ptr::null_mut(),
                0,
                RUNNING_THREADS,
            )
        });
        if port.0.is_null() {
            // SAFETY: reads the calling thread's own error slot.
            return Err(unsafe { GetLastError() });
        }
        // SAFETY: no attributes and no name; a refusal is a null handle.
        let timer = Object(unsafe {
            CreateWaitableTimerExW(
                core::ptr::null(),
                core::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        });
        if timer.0.is_null() {
            // SAFETY: reads the calling thread's own error slot, before the drop closes the port.
            return Err(unsafe { GetLastError() });
        }
        let made = Self {
            packet: WaitPacket::new()?,
            timer,
            port,
            armed_for: AtomicU64::new(UNARMED),
        };
        // Told as a socket's opening is (`super::open_socket`): a socket's handle and these are of
        // one table, whose closed values the system gives again, so a close of a value is read
        // off these records whatever it was made as.
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "a port {:p} made with timer {:p} and packet {:p} on thread {}",
            made.port.0,
            made.timer.0,
            made.packet.0 .0,
            super::thread_id()
        );
        Ok(made)
    }

    /// Associate `socket`, of `protocol` (`IPPROTO_TCP` or `IPPROTO_UDP`), with the port: every
    /// overlapped call on it completes to the port under `key` from here on, for as long as the
    /// socket lives. A completion in place is skipped where `skip` asks for it and every provider
    /// of the protocol allows it; elsewhere, and where the system refuses the skip, the socket is
    /// associated still and its completions in place are queued. The system's error code when it
    /// refuses the association.
    pub fn associate(
        &self,
        socket: ws::SOCKET,
        key: usize,
        protocol: i32,
        skip: bool,
    ) -> Result<InPlace, u32> {
        // SAFETY: a socket is a kernel handle the call takes by value, and the port is live.
        let joined = unsafe { CreateIoCompletionPort(socket as HANDLE, self.port.0, key, 0) };
        if joined.is_null() {
            // SAFETY: reads the calling thread's own error slot.
            return Err(unsafe { GetLastError() });
        }
        if !skip || !skips_for(protocol) {
            return Ok(InPlace::Queued);
        }
        Ok(skip_in_place(socket))
    }

    /// Move `socket`, associated with another port, to this one under `key`: every overlapped call
    /// posted on it from here on completes here, and none on the port it leaves. Win32 has no form
    /// of the move, so it is the I/O manager's own (`FileReplaceCompletionInformation`). Made with
    /// nothing standing on the socket, so no operation's completion is split between the two. The
    /// move takes the skip of a completion in place off the socket, so it is given again where
    /// `was` says the socket had it: what the socket does with a completion in place once moved,
    /// which the system may refuse it. The system's status when it refuses the move, the socket
    /// then where it was, as it was.
    #[cfg(feature = "owner-ports")]
    pub fn take_over(&self, socket: ws::SOCKET, key: usize, was: InPlace) -> Result<InPlace, i32> {
        let moved = FILE_COMPLETION_INFORMATION {
            Port: self.port.0,
            Key: key as *mut core::ffi::c_void,
        };
        let mut status = IO_STATUS_BLOCK::default();
        let length =
            u32::try_from(core::mem::size_of::<FILE_COMPLETION_INFORMATION>()).unwrap_or(u32::MAX);
        // SAFETY: a socket is a kernel handle the call takes by value; the status block and the
        // information are live for the call, which is synchronous, and the length is the
        // information's.
        let rc = unsafe {
            NtSetInformationFile(
                socket as HANDLE,
                &mut status,
                core::ptr::from_ref(&moved).cast(),
                length,
                FileReplaceCompletionInformation,
            )
        };
        if rc < 0 {
            return Err(rc);
        }
        Ok(match was {
            InPlace::Skipped => skip_in_place(socket),
            InPlace::Queued => InPlace::Queued,
        })
    }

    /// Post a packet of `key` that names no receive: the next dequeue, or the one waiting now,
    /// takes it as a completion of that key. `false` when the system refuses the packet.
    pub fn post(&self, key: usize) -> bool {
        // SAFETY: a packet with no `OVERLAPPED`, posted to a live port.
        unsafe { PostQueuedCompletionStatus(self.port.0, 0, key, core::ptr::null()) != 0 }
    }

    /// Take every completion and wake that is ready, up to the length of `into`, in one call,
    /// waiting up to `timeout_ms` milliseconds for the first: the entries taken, written to the
    /// front of `into`, none when the time ran out. The wait is not alertable. The timer's packet
    /// ends the wait and is not among the entries; the timer is armed for nothing after it. `into`
    /// is room the system writes, not read before: a caller hands it unwritten, so no wait fills
    /// it first.
    pub fn dequeue<'e>(
        &self,
        into: &'e mut [MaybeUninit<OVERLAPPED_ENTRY>],
        timeout_ms: u32,
    ) -> &'e [OVERLAPPED_ENTRY] {
        #[cfg(test)]
        DEQUEUES.with(|dequeues| dequeues.borrow_mut().push(timeout_ms));
        let asked = u32::try_from(into.len()).unwrap_or(u32::MAX);
        let room = into.as_mut_ptr().cast::<OVERLAPPED_ENTRY>();
        let mut removed: u32 = 0;
        // SAFETY: `into` is live and writable for `asked` entries, and `removed` is a live `u32`
        // the call writes.
        let taken = unsafe {
            GetQueuedCompletionStatusEx(self.port.0, room, asked, &mut removed, timeout_ms, 0)
        };
        if taken == 0 {
            return &[];
        }
        let removed = usize::try_from(removed).unwrap_or(0).min(into.len());
        // SAFETY: the system wrote the first `removed` entries of `into`, which this borrows for
        // `'e` alone.
        let taken: &'e mut [OVERLAPPED_ENTRY] =
            unsafe { core::slice::from_raw_parts_mut(room, removed) };
        let mut kept = 0usize;
        for at in 0..taken.len() {
            if taken
                .get(at)
                .is_some_and(|entry| entry.lpCompletionKey == TIMER_KEY)
            {
                self.armed_for.store(UNARMED, Ordering::Relaxed);
                continue;
            }
            taken.swap(kept, at);
            kept += 1;
        }
        let taken: &'e [OVERLAPPED_ENTRY] = taken;
        taken.get(..kept).unwrap_or_default()
    }

    /// [`Self::dequeue`] until the host's monotonic clock (`wz_host_sync::monotonic_ns`) reads
    /// `deadline_ns`, which the port's timer ends it at where the system's wait would end it at
    /// its next tick: none taken once that instant came, at once where it has already. Made by
    /// the one thread that dequeues the port at a time.
    pub fn dequeue_until<'e>(
        &self,
        into: &'e mut [MaybeUninit<OVERLAPPED_ENTRY>],
        deadline_ns: u64,
    ) -> &'e [OVERLAPPED_ENTRY] {
        let left_ns = deadline_ns.saturating_sub(wz_host_sync::monotonic_ns());
        // Below the system's "for ever", which no timer is armed for.
        let timeout_ms = u32::try_from(left_ns.div_ceil(1_000_000))
            .unwrap_or(u32::MAX)
            .min(u32::MAX - 1);
        if left_ns > 0 && timeout_ms < u32::MAX - 1 && self.arm(deadline_ns, left_ns) {
            return &[];
        }
        self.dequeue(into, timeout_ms)
    }

    /// Have the timer ring at `deadline_ns`, `left_ns` from now, unless it is armed within its
    /// reach of it already: whether that instant came while it was armed. A call of the system's
    /// that fails leaves the dequeue to its own bound in milliseconds, as a cancel that finds the
    /// packet on its way to the port leaves it to that packet.
    fn arm(&self, deadline_ns: u64, left_ns: u64) -> bool {
        let armed = self.armed_for.load(Ordering::Relaxed);
        if armed != UNARMED && armed.abs_diff(deadline_ns) <= TIMER_REACH_NS {
            return false;
        }
        self.armed_for.store(UNARMED, Ordering::Relaxed);
        if !self.packet.untie() {
            return false;
        }
        // Hundreds of nanoseconds, below zero for a time from now, rounded up so it never rings
        // before the instant.
        let due = -i64::try_from(left_ns.div_ceil(100)).unwrap_or(i64::MAX);
        #[cfg(test)]
        ARMED.with(|armed| armed.borrow_mut().push(due.unsigned_abs()));
        // SAFETY: the port's own timer, and `due` a live local; no routine is queued.
        if unsafe { SetWaitableTimer(self.timer.0, &due, 0, None, core::ptr::null(), 0) } == 0 {
            return false;
        }
        match self.packet.tie(self, self.timer.0, TIMER_KEY, 0) {
            None => false,
            Some(true) => true,
            Some(false) => {
                self.armed_for.store(deadline_ns, Ordering::Relaxed);
                false
            }
        }
    }
}

impl Drop for CompletionPort {
    fn drop(&mut self) {
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "a port {:p} closed with timer {:p} and packet {:p} on thread {}",
            self.port.0,
            self.timer.0,
            self.packet.0 .0,
            super::thread_id()
        );
    }
}

/// The dequeues [`CompletionPort::dequeue`] made on this thread, which the tests count.
#[cfg(test)]
pub(crate) fn dequeues() -> usize {
    DEQUEUES.with(|dequeues| dequeues.borrow().len())
}

/// Make room for `more` dequeues of this thread to be told of with nothing of the heap, for a
/// test that counts what the thread allocates. A test of the heap profile's waits calls it.
#[cfg(all(test, not(feature = "session-slot")))]
pub(crate) fn keep_room_for_dequeues(more: usize) {
    DEQUEUES.with(|dequeues| dequeues.borrow_mut().reserve(more));
    ARMED.with(|armed| armed.borrow_mut().reserve(more));
}

/// The times this thread armed a port's timer for.
#[cfg(test)]
pub(crate) fn armed() -> usize {
    ARMED.with(|armed| armed.borrow().len())
}

/// The hundreds of nanoseconds each arm of a port's timer by this thread after its first `before`
/// was asked to ring in, in their order.
#[cfg(test)]
pub(crate) fn armed_since(before: usize) -> std::vec::Vec<u64> {
    ARMED.with(|armed| armed.borrow().get(before..).unwrap_or_default().to_vec())
}

/// The milliseconds each dequeue of this thread after its first `before` was asked to wait, in
/// their order. The heap profile's waits are what dequeues.
#[cfg(all(test, not(feature = "session-slot")))]
pub(crate) fn asked_since(before: usize) -> std::vec::Vec<u32> {
    DEQUEUES.with(|dequeues| dequeues.borrow().get(before..).unwrap_or_default().to_vec())
}

#[cfg(test)]
std::thread_local! {
    /// What each dequeue of the thread was asked to wait.
    static DEQUEUES: core::cell::RefCell<std::vec::Vec<u32>> =
        const { core::cell::RefCell::new(std::vec::Vec::new()) };
    /// What each arm of a port's timer by the thread asked it to ring in, in hundreds of
    /// nanoseconds.
    static ARMED: core::cell::RefCell<std::vec::Vec<u64>> =
        const { core::cell::RefCell::new(std::vec::Vec::new()) };
}

/// Whether the providers of a protocol have not been asked yet, all allow the skip, or not all do.
const UNASKED: u8 = 0;
const ALLOWED: u8 = 1;
const REFUSED: u8 = 2;

/// Whether this host moves a socket from one port to another ([`CompletionPort::take_over`]),
/// asked once a process: a read team whose threads own faces is made only where it does. The heap
/// profile's, as the owners' ports are.
#[cfg(all(feature = "owner-ports", not(feature = "session-slot")))]
static MOVES: AtomicU8 = AtomicU8::new(UNASKED);

/// Whether this host moves a socket between ports, asked of a datagram socket of its own once a
/// process.
#[cfg(all(feature = "owner-ports", not(feature = "session-slot")))]
pub(crate) fn moves_sockets() -> bool {
    match MOVES.load(Ordering::Relaxed) {
        ALLOWED => true,
        REFUSED => false,
        _ => {
            let moves = a_socket_moves();
            MOVES.store(if moves { ALLOWED } else { REFUSED }, Ordering::Relaxed);
            moves
        }
    }
}

/// Associate a datagram socket made for the purpose with one port, move it to a second and close
/// it: whether the system made the move.
#[cfg(all(feature = "owner-ports", not(feature = "session-slot")))]
fn a_socket_moves() -> bool {
    let (Ok(first), Ok(second)) = (CompletionPort::new(), CompletionPort::new()) else {
        return false;
    };
    let at = core::net::SocketAddr::from((core::net::Ipv4Addr::LOCALHOST, 0));
    let Ok(socket) = super::open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP) else {
        return false;
    };
    let moves = first
        .associate(socket, socket, ws::IPPROTO_UDP, false)
        .is_ok()
        && second.take_over(socket, socket, InPlace::Queued).is_ok();
    super::close_as(socket, "the probe of a move between ports");
    moves
}

/// The answer of [`providers_take_the_skip`] for the two protocols a session's sockets have, asked
/// once a process.
static TCP_SKIPS: AtomicU8 = AtomicU8::new(UNASKED);
static UDP_SKIPS: AtomicU8 = AtomicU8::new(UNASKED);

/// Give `socket` the skip of a completion in place: what it does with one from here on, queued
/// where the system refuses the skip.
fn skip_in_place(socket: ws::SOCKET) -> InPlace {
    // SAFETY: a socket is a kernel handle the call takes by value.
    if unsafe { SetFileCompletionNotificationModes(socket as HANDLE, SKIP_IN_PLACE) } == 0 {
        return InPlace::Queued;
    }
    InPlace::Skipped
}

/// Whether a socket of `protocol` is given the skip.
fn skips_for(protocol: i32) -> bool {
    let answer = match protocol {
        ws::IPPROTO_TCP => &TCP_SKIPS,
        ws::IPPROTO_UDP => &UDP_SKIPS,
        _ => return providers_take_the_skip(protocol),
    };
    match answer.load(Ordering::Relaxed) {
        ALLOWED => true,
        REFUSED => false,
        _ => {
            let allowed = providers_take_the_skip(protocol);
            answer.store(if allowed { ALLOWED } else { REFUSED }, Ordering::Relaxed);
            allowed
        }
    }
}

/// Whether every provider the system lists for `protocol` hands out handles of the file system: no
/// when the system lists none, more than [`PROVIDERS_READ`], or refuses the call.
fn providers_take_the_skip(protocol: i32) -> bool {
    let asked = [protocol, 0];
    let mut listed = [ws::WSAPROTOCOL_INFOW::default(); PROVIDERS_READ];
    let Ok(mut length) = u32::try_from(core::mem::size_of_val(&listed)) else {
        return false;
    };
    // SAFETY: `asked` is a list of protocols ended by a zero, `listed` is live and writable for
    // `length` bytes, and `length` is a live `u32` the call writes.
    let count = unsafe { ws::WSAEnumProtocolsW(asked.as_ptr(), listed.as_mut_ptr(), &mut length) };
    // `SOCKET_ERROR`, a negative count, is a refusal; `WSAENOBUFS` among them is a host with more.
    let Ok(count) = usize::try_from(count) else {
        return false;
    };
    providers_allow(
        listed
            .get(..count)
            .unwrap_or_default()
            .iter()
            .map(|provider| provider.dwServiceFlags1),
    )
}

/// Whether providers of the service flags `flags` (each one's `dwServiceFlags1`) allow a completion
/// in place to be skipped: there is one at least, and each hands out handles of the file system.
fn providers_allow(flags: impl IntoIterator<Item = u32>) -> bool {
    let mut any = false;
    for provider in flags {
        if provider & ws::XP1_IFS_HANDLES == 0 {
            return false;
        }
        any = true;
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{Ipv4Addr, SocketAddr};
    use windows_sys::Win32::System::IO::OVERLAPPED;
    use wz_host_test_support::stall::until;
    use wz_runtime_coop::ClockSource;

    use crate::windows::{
        close, last_error, name_of, open_socket, poll_readable, RawAddr, WindowsClock,
    };

    /// A bound for a dequeue whose test says what ends it: an hour.
    const HOUR_MS: u32 = 3_600_000;

    /// The instant `ns` from now a dequeue ends at.
    fn from_now(ns: u64) -> u64 {
        WindowsClock.now_us() * 1_000 + ns
    }

    /// A datagram socket bound to a port of the loopback the system picks, and that address.
    fn bound_datagram_socket() -> (ws::SOCKET, SocketAddr) {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let socket = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a socket");
        let local = RawAddr::of(at);
        // SAFETY: `local` is a live socket address of the length passed.
        assert_eq!(unsafe { ws::bind(socket, local.as_ptr(), local.size()) }, 0);
        let bound = name_of(socket, ws::getsockname).expect("its address");
        (socket, bound)
    }

    /// A wake ends one dequeue, as a packet of the wake's key that names no receive, and leaves
    /// nothing for a second. Turned red by a wake that posts two packets, or a dequeue that leaves
    /// the packet it took on the port.
    #[test]
    fn a_posted_wake_ends_one_dequeue_and_no_second() {
        let port = CompletionPort::new().expect("a port");
        let mut entries = [MaybeUninit::uninit(); 8];
        assert!(port.post(WAKE_KEY));
        let woken = port.dequeue(&mut entries, HOUR_MS);
        assert_eq!(woken.len(), 1);
        assert_eq!(
            woken.first().map(|entry| entry.lpCompletionKey),
            Some(WAKE_KEY)
        );
        assert!(
            woken
                .first()
                .is_some_and(|entry| entry.lpOverlapped.is_null()),
            "a wake names no receive"
        );
        assert!(
            port.dequeue(&mut entries, 0).is_empty(),
            "one wake ends one dequeue"
        );
    }

    /// A dequeue until an instant arms the port's timer once for it, and a dequeue made again for
    /// the same instant (a wake ended the first) arms nothing; a dequeue for another instant arms
    /// it again, its ring is handed out as no entry, and the timer is armed for nothing after it.
    /// Turned red by a timer armed again for every dequeue (the second asks for a second arm), one
    /// whose packet is handed out (the ring is an entry), or one read as armed still after it rang
    /// (the last dequeue arms nothing).
    #[test]
    fn a_timer_armed_for_an_instant_is_armed_once_and_its_ring_is_no_entry() {
        const HOUR_NS: u64 = 3_600_000_000_000;
        let port = CompletionPort::new().expect("a port");
        let mut entries = [MaybeUninit::uninit(); 8];
        let before = armed();
        let far = from_now(HOUR_NS);
        for _ in 0..2 {
            assert!(port.post(WAKE_KEY));
            assert_eq!(port.dequeue_until(&mut entries, far).len(), 1, "the wake");
        }
        let asked = armed_since(before);
        // Half the hour is time enough for the dequeue to arm it.
        assert!(
            matches!(asked[..], [due] if due > HOUR_NS / 200 && due <= HOUR_NS / 100),
            "one arm for one instant, for the time left in hundreds of nanoseconds: {asked:?}"
        );
        // Each look is a dequeue until an instant of its own, so one that came too late to arm the
        // timer for its instant is followed by one that does.
        until("the timer's ring", || {
            assert!(
                port.dequeue_until(&mut entries, from_now(1_000_000))
                    .is_empty(),
                "the ring is no entry"
            );
            port.armed_for.load(Ordering::Relaxed) == UNARMED
        });
        let before = armed();
        assert!(port.post(WAKE_KEY));
        assert_eq!(port.dequeue_until(&mut entries, far).len(), 1, "the wake");
        assert_eq!(armed_since(before).len(), 1, "armed again after its ring");
    }

    /// The timer's packet left on the port, by a ring no dequeue was waiting for, is taken by a
    /// later dequeue and handed out as no entry, beside a wake that is. CONTROL: a wake ended the
    /// dequeue that armed the timer. Turned red by a dequeue that hands out the timer's packet,
    /// which a port's reader would read as a socket's slot.
    #[test]
    fn a_ring_left_on_the_port_is_no_entry_of_the_next_dequeue() {
        let port = CompletionPort::new().expect("a port");
        let mut entries = [MaybeUninit::uninit(); 8];
        let mut wakes_alone = |until_ns: Option<u64>| {
            assert!(port.post(WAKE_KEY));
            let taken = match until_ns {
                Some(deadline) => port.dequeue_until(&mut entries, deadline),
                None => port.dequeue(&mut entries, 0),
            };
            assert!(
                matches!(taken, [entry] if entry.lpCompletionKey == WAKE_KEY),
                "the wake alone, of {} entries",
                taken.len()
            );
        };
        until("CONTROL: a timer armed and not rung yet", || {
            wakes_alone(Some(from_now(1_000_000)));
            port.armed_for.load(Ordering::Relaxed) != UNARMED
        });
        until("the ring taken off the port", || {
            wakes_alone(None);
            port.armed_for.load(Ordering::Relaxed) == UNARMED
        });
        assert!(port.dequeue(&mut entries, 0).is_empty(), "nothing is left");
    }

    /// Three packets ready are taken by one dequeue. Turned red by a dequeue of one entry a call
    /// (`GetQueuedCompletionStatus`), which takes one, or by one that loops over such calls, which
    /// takes three in three.
    #[test]
    fn a_dequeue_takes_every_packet_ready_in_one_call() {
        let port = CompletionPort::new().expect("a port");
        for _ in 0..3 {
            assert!(port.post(WAKE_KEY));
        }
        let mut entries = [MaybeUninit::uninit(); 8];
        let before = dequeues();
        assert_eq!(
            port.dequeue(&mut entries, HOUR_MS).len(),
            3,
            "every packet ready"
        );
        assert_eq!(dequeues() - before, 1, "in one call");
        assert!(port.dequeue(&mut entries, 0).is_empty(), "nothing is left");
    }

    /// A thread that took a packet off a port and runs on without waiting again, as a program's
    /// thread does that waited on its session's port in its open and then spins on a count, does
    /// not hold back another thread's dequeue: a packet queued on the port ends that dequeue while
    /// the thread still runs. CONTROL: the running thread took its packet. Turned red by a port
    /// made with a bound of one running thread (the dequeue waits on while the other runs), or with
    /// as many as the processors, on a host with no more processors than threads that run.
    #[test]
    fn a_thread_running_after_its_dequeue_does_not_hold_back_anothers() {
        use core::sync::atomic::AtomicBool;
        let port = CompletionPort::new().expect("a port");
        let stop = AtomicBool::new(false);
        let (port, stop) = (&port, &stop);
        std::thread::scope(|scope| {
            let (took, taken) = std::sync::mpsc::channel();
            let runner = scope.spawn(move || {
                let mut entries = [MaybeUninit::uninit(); 1];
                let got = port.dequeue(&mut entries, HOUR_MS).len();
                took.send(got).expect("the test waits for it");
                let mut ran = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    ran = core::hint::black_box(ran.wrapping_add(1));
                }
            });
            assert!(port.post(WAKE_KEY));
            assert_eq!(
                taken.recv(),
                Ok(1),
                "CONTROL: the running thread took its packet"
            );
            assert!(port.post(7));
            let mut entries = [MaybeUninit::uninit(); 1];
            let got = port.dequeue(&mut entries, HOUR_MS).len();
            stop.store(true, Ordering::Relaxed);
            runner.join().expect("the running thread");
            assert_eq!(got, 1, "the packet was taken");
        });
    }

    /// The skip is allowed only where every provider of the protocol hands out handles of the file
    /// system, and a socket is associated with it exactly where this host's providers allow it: a
    /// receive posted with a datagram queued completes in the call, and queues a packet only on a
    /// socket that was not given the skip. Turned red by the check of `XP1_IFS_HANDLES` dropped
    /// from `providers_allow`, or by an association that skips with no check.
    #[test]
    fn a_socket_is_associated_with_completion_in_place_skipped_only_where_its_providers_allow() {
        let ifs = ws::XP1_IFS_HANDLES;
        assert!(providers_allow([ifs, ifs | ws::XP1_CONNECTIONLESS]));
        assert!(
            !providers_allow([ifs, ws::XP1_CONNECTIONLESS]),
            "one provider hands out handles of its own"
        );
        assert!(
            !providers_allow(core::iter::empty()),
            "no provider is listed"
        );

        let port = CompletionPort::new().expect("a port");
        let (socket, at) = bound_datagram_socket();
        let (sender, _) = bound_datagram_socket();
        let said = port
            .associate(socket, 7, ws::IPPROTO_UDP, true)
            .expect("the socket is associated");
        assert_eq!(
            said == InPlace::Skipped,
            providers_take_the_skip(ws::IPPROTO_UDP),
            "skipped exactly where this host's providers allow it"
        );
        let dest = RawAddr::of(at);
        // SAFETY: the bytes and `dest` are live for the call, lengths match.
        let sent = unsafe { ws::sendto(sender, b"one".as_ptr(), 3, 0, dest.as_ptr(), dest.size()) };
        assert_eq!(sent, 3);
        assert!(poll_readable(socket, -1), "the datagram is queued");

        let mut bytes = [0u8; 16];
        let buffer = ws::WSABUF {
            len: 16,
            buf: bytes.as_mut_ptr(),
        };
        let mut overlapped = OVERLAPPED::default();
        let mut from = RawAddr::empty();
        let mut flags: u32 = 0;
        let mut got: u32 = 0;
        // SAFETY: the buffer, the source's storage and length, the counts and the `OVERLAPPED` live
        // until this test has dequeued the receive's completion or closed the socket and drained it.
        let rc = unsafe {
            ws::WSARecvFrom(
                socket,
                &buffer,
                1,
                &mut got,
                &mut flags,
                from.as_mut_ptr(),
                from.size_mut(),
                &mut overlapped,
                None,
            )
        };
        let pending = rc != 0 && last_error() == ws::WSA_IO_PENDING;
        let mut entries = [MaybeUninit::uninit(); 4];
        let queued = port
            .dequeue(&mut entries, if pending { 5_000 } else { 100 })
            .len();
        close(socket);
        close(sender);
        // A receive still posted completes as aborted once its socket is closed; it is taken before
        // the buffer it names goes.
        port.dequeue(&mut entries, if pending && queued == 0 { 5_000 } else { 0 });
        assert!(
            !pending,
            "a receive posted with a datagram queued completes in the call"
        );
        assert_eq!(rc, 0);
        assert_eq!(got, 3);
        assert_eq!(bytes.get(..3), Some(&b"one"[..]));
        assert_eq!(
            queued,
            usize::from(said == InPlace::Queued),
            "a packet for a completion in place only where the skip was not given"
        );
    }

    /// Post a receive of `socket` into `bytes`, the call's own answer returned: 0 when it
    /// completed in the call.
    ///
    /// # Safety
    ///
    /// Every argument stays where it lies until the receive's completion is dequeued, or the socket
    /// is closed and the aborted completion dequeued.
    #[cfg(feature = "owner-ports")]
    unsafe fn post_receive(
        socket: ws::SOCKET,
        bytes: &mut [u8; 16],
        overlapped: &mut OVERLAPPED,
        from: &mut RawAddr,
        flags: &mut u32,
    ) -> i32 {
        let buffer = ws::WSABUF {
            len: 16,
            buf: bytes.as_mut_ptr(),
        };
        let mut got: u32 = 0;
        // SAFETY: the caller keeps every structure live until the receive is over; Winsock takes
        // the one `WSABUF` before it returns.
        unsafe {
            ws::WSARecvFrom(
                socket,
                &buffer,
                1,
                &mut got,
                flags,
                from.as_mut_ptr(),
                from.size_mut(),
                overlapped,
                None,
            )
        }
    }

    /// Send one datagram from `sender` to `at`.
    #[cfg(feature = "owner-ports")]
    fn send_one(sender: ws::SOCKET, at: SocketAddr) {
        let dest = RawAddr::of(at);
        // SAFETY: the bytes and `dest` are live for the call, lengths match.
        let sent = unsafe { ws::sendto(sender, b"one".as_ptr(), 3, 0, dest.as_ptr(), dest.size()) };
        assert_eq!(sent, 3);
    }

    /// The keys of the completions `port` dequeues within `timeout_ms` that name an operation.
    #[cfg(feature = "owner-ports")]
    fn keys_dequeued(port: &CompletionPort, timeout_ms: u32) -> std::vec::Vec<usize> {
        let mut entries = [MaybeUninit::uninit(); 4];
        port.dequeue(&mut entries, timeout_ms)
            .iter()
            .filter(|entry| !entry.lpOverlapped.is_null())
            .map(|entry| entry.lpCompletionKey)
            .collect()
    }

    /// A socket moved from one port to another completes there under the key the move gave it, and
    /// the port it left takes nothing; moved back, it completes on its first port again. The skip is
    /// not asked, so a receive that completes in the call queues its packet too. CONTROL: before
    /// the move the first port takes the completion. Turned red by a move left out
    /// (`CompletionPort::take_over`), or one that names the port it was called on wrongly.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_socket_moved_to_another_port_completes_there_and_not_on_the_first() {
        let (first, second) = (
            CompletionPort::new().expect("a port"),
            CompletionPort::new().expect("a second port"),
        );
        let (socket, at) = bound_datagram_socket();
        let (sender, _) = bound_datagram_socket();
        first
            .associate(socket, 7, ws::IPPROTO_UDP, false)
            .expect("the socket is associated");
        // Left to the process: a receive a failed round leaves standing still writes them.
        let (bytes, overlapped, from, flags) = std::boxed::Box::leak(std::boxed::Box::new((
            [0u8; 16],
            OVERLAPPED::default(),
            RawAddr::empty(),
            0u32,
        )));
        let mut round = |on: &CompletionPort, off: &CompletionPort| {
            send_one(sender, at);
            assert!(poll_readable(socket, -1), "the datagram is queued");
            *overlapped = OVERLAPPED::default();
            // SAFETY: the structures are the process's for good, and each round's receive is
            // dequeued before the next is posted.
            unsafe { post_receive(socket, bytes, overlapped, from, flags) };
            (keys_dequeued(on, HOUR_MS), keys_dequeued(off, 0))
        };
        let none = std::vec::Vec::<usize>::new();
        assert_eq!(
            round(&first, &second),
            (std::vec![7], none.clone()),
            "CONTROL: the first port before the move"
        );
        second
            .take_over(socket, 9, InPlace::Queued)
            .expect("the socket moves");
        assert_eq!(
            round(&second, &first),
            (std::vec![9], none.clone()),
            "the second port under its key once moved"
        );
        first
            .take_over(socket, 7, InPlace::Queued)
            .expect("the socket moves back");
        assert_eq!(
            round(&first, &second),
            (std::vec![7], none),
            "the first port again once moved back"
        );
        close(socket);
        close(sender);
    }

    /// The probe answers what a move of the host's own makes, and is asked once: its answer is
    /// kept. This host moves sockets (the read team's sets are made here). Turned red by a probe
    /// that keeps no answer, or a host whose system refuses the move.
    #[cfg(all(feature = "owner-ports", not(feature = "session-slot")))]
    #[test]
    fn the_probe_answers_once_a_process() {
        let moves = moves_sockets();
        assert_ne!(MOVES.load(Ordering::Relaxed), UNASKED, "the answer is kept");
        assert_eq!(moves_sockets(), moves, "asked again, the same answer");
        assert!(moves, "this host moves a socket between ports");
    }
}
