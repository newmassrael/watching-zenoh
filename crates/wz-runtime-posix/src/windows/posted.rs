// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The overlapped operation each socket of this module keeps standing while a session's waits hold
//! it, and the completion port those waits dequeue (docs/win-budget/win-io-structure.md sections 1
//! and 4).
//!
//! A socket is associated with the port of the session that waits on it, once, under its own handle
//! as the key: when the session places its link (`LinkWaits::attach`), or when a wait first names
//! it (a listener, a group's joined socket). From then on it keeps one overlapped operation
//! standing ([`Posted`]): a receive into the buffer its link owns ([`Posted::read`]), a listener's
//! `AcceptEx` ([`Posted::accept`]), or, for a reader that reads in the call (a secure channel over
//! the stream, a port's pump), a receive of no bytes that completes once input is queued
//! ([`Posted::read_in_call`]). The wait over a session's links is a dequeue of the port
//! ([`Port::wait_for`]): the key of each completion is put in the port's ready set and stays there
//! until the socket's next read finds its operation still standing, so readiness is level, as a
//! poll's is, and a completion taken before its read lost nothing. A socket no session waits on is
//! never associated and posts nothing: its reads are made in the call, and its own loop waits in
//! `WSAPoll`.
//!
//! One thread dequeues a port at a time. Another thread's wait on it (a send that waits for a
//! face's input with nothing held) sleeps on the port's condition until the dequeuing thread has put
//! what it took in the ready set, and dequeues itself once that thread is done, so no completion one
//! thread takes is lost to the other.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::mem::size_of;
use core::net::SocketAddr;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HANDLE, STATUS_PENDING};
use windows_sys::Win32::Networking::WinSock as ws;
use windows_sys::Win32::System::IO::{CancelIoEx, OVERLAPPED, OVERLAPPED_ENTRY};

use super::completion::{CompletionPort, WAKE_KEY};
use super::{close, last_error, open_socket, RawAddr};

/// Nothing standing.
const IDLE: u8 = 0;
/// A receive into the link's buffer.
const READ: u8 = 1;
/// A receive of no bytes, which completes once input is queued.
const ARM: u8 = 2;
/// An `AcceptEx` of a listener.
const ACCEPT: u8 = 3;

/// The status of an operation that has not completed, which a post writes first, as `ReadFile`
/// does, so a look at the structure before the system wrote it reads it standing.
const PENDING: usize = STATUS_PENDING as usize;

/// How many completions one dequeue takes: a batch, not a bound on the sockets a port holds; more
/// stay queued for the next.
const DEQUEUED: usize = 64;

/// The room `AcceptEx` writes each of its two addresses into: the largest address and the sixteen
/// bytes the call asks for beyond it.
const ACCEPT_NAME: usize = size_of::<ws::SOCKADDR_STORAGE>() + 16;

/// The sockets of this module a session's waits may hold, by handle. A socket's drop takes it out
/// before the handle is closed, so a handle the system hands out again is never read as the one
/// that went, and an association is made with the lock held, so it never names a closed handle.
static SOCKETS: wz_host_sync::Mutex<BTreeMap<usize, Arc<Cell>>> =
    wz_host_sync::Mutex::new(BTreeMap::new());

/// A socket's standing operation and its port: the side of a socket a session's waits reach. The
/// heap profile's form of `super::Standing`.
pub(crate) struct Posted(Arc<Cell>);

/// What a post found.
enum Posting {
    /// It stands.
    Pending,
    /// It completed in the call, with this many bytes.
    InPlace(usize),
    /// It failed in the call, with this Winsock code.
    Failed(i32),
}

/// The part of a socket the system writes while an operation stands, and what reaches it from a
/// session's waits. It lies apart from the socket's value, which a link may move.
struct Cell {
    socket: ws::SOCKET,
    protocol: i32,
    op: UnsafeCell<OVERLAPPED>,
    /// What stands: [`IDLE`], [`READ`], [`ARM`] or [`ACCEPT`].
    standing: AtomicU8,
    /// The flags of the receive standing, which the system reads and writes until it completes.
    flags: UnsafeCell<u32>,
    /// The source of the datagram a receive standing on a datagram socket takes, and its length.
    from: UnsafeCell<RawAddr>,
    /// The port the socket is associated with, once.
    port: wz_host_sync::OnceLock<Arc<Port>>,
    /// Whether the system refused the association, or the socket has none to make: waits look at
    /// it.
    refused: AtomicBool,
    /// A listener's: the socket `AcceptEx` is handed, and what it writes the two addresses to.
    accept: Option<Accepting>,
}

// SAFETY: the structures the system writes (`op`, `flags`, `from`, `Accepting::names`) are written
// by the socket's own read, accept or drop, which its link makes on one thread at a time, and by the
// system while an operation stands; any thread reads the operation's status only by a volatile read
// of its word. Everything else is atomic or a lock's.
unsafe impl Send for Cell {}
// SAFETY: as for `Send`.
unsafe impl Sync for Cell {}

/// The provider's `AcceptEx` (`ws::LPFN_ACCEPTEX` once found).
type AcceptEx = unsafe extern "system" fn(
    ws::SOCKET,
    ws::SOCKET,
    *mut core::ffi::c_void,
    u32,
    u32,
    u32,
    *mut u32,
    *mut OVERLAPPED,
) -> windows_sys::core::BOOL;

/// What a listener keeps for its `AcceptEx`.
struct Accepting {
    /// The provider's `AcceptEx`, asked of the listener once.
    accept_ex: AcceptEx,
    /// An address of the listener's family, which each socket handed to `AcceptEx` is made in.
    family: SocketAddr,
    /// The socket the standing `AcceptEx` connects, `INVALID_SOCKET` while none stands.
    taken: AtomicUsize,
    names: UnsafeCell<[u8; 2 * ACCEPT_NAME]>,
}

impl Posted {
    /// Whether a socket's reads complete into the buffer they are given: this form posts them.
    pub(crate) const POSTS: bool = true;

    /// The standing side of `socket`, a connected stream.
    pub(crate) fn stream(socket: ws::SOCKET) -> Self {
        Self::of(socket, ws::IPPROTO_TCP, None, false)
    }

    /// The standing side of `socket`, a datagram socket.
    pub(crate) fn datagram(socket: ws::SOCKET) -> Self {
        Self::of(socket, ws::IPPROTO_UDP, None, false)
    }

    /// The standing side of `socket`, a listener of `at`'s family. A provider that gives no
    /// `AcceptEx` leaves the listener to be accepted in the call and looked at by the waits.
    pub(crate) fn listener(socket: ws::SOCKET, at: SocketAddr) -> Self {
        let accept = accept_ex_of(socket).map(|accept_ex| Accepting {
            accept_ex,
            family: at,
            taken: AtomicUsize::new(ws::INVALID_SOCKET),
            names: UnsafeCell::new([0; 2 * ACCEPT_NAME]),
        });
        let refused = accept.is_none();
        Self::of(socket, ws::IPPROTO_TCP, accept, refused)
    }

    fn of(socket: ws::SOCKET, protocol: i32, accept: Option<Accepting>, refused: bool) -> Self {
        let cell = Arc::new(Cell {
            socket,
            protocol,
            op: UnsafeCell::new(OVERLAPPED::default()),
            standing: AtomicU8::new(IDLE),
            flags: UnsafeCell::new(0),
            from: UnsafeCell::new(RawAddr::empty()),
            port: wz_host_sync::OnceLock::new(),
            refused: AtomicBool::new(refused),
            accept,
        });
        SOCKETS.lock().insert(socket, Arc::clone(&cell));
        Self(cell)
    }

    /// Take what the receive standing into `buf` completed with, or post one, where a session's
    /// waits hold the socket: `Ok(Some(n))` for a receive that completed with `n` bytes (a
    /// datagram's source is [`Self::source`]), `Ok(None)` while one stands, the Winsock code of
    /// one that failed. `None` where no session's waits hold the socket, and nothing is posted:
    /// the caller reads in the call.
    ///
    /// # Safety
    ///
    /// `StreamSocket::read_posted`'s contract for `buf`: after `Ok(None)` the caller hands the
    /// next call the same `buf`, touches none of it, and lets it go only after [`Self::end`].
    pub(crate) unsafe fn read(&self, buf: &mut [u8]) -> Option<Result<Option<usize>, i32>> {
        let cell = &*self.0;
        let port = cell.port.get()?;
        loop {
            // Forgotten before the look, so a completion after the look is marked again.
            port.forget(cell.socket);
            match cell.standing.load(Ordering::Relaxed) {
                READ => {
                    if !cell.completed() {
                        return Some(Ok(None));
                    }
                    cell.standing.store(IDLE, Ordering::Relaxed);
                    match cell.result() {
                        Ok(got) => return Some(Ok(Some(got as usize))),
                        // Cancelled by a wait of the socket's own loop: posted again.
                        Err(ws::WSA_OPERATION_ABORTED) => continue,
                        Err(code) => return Some(Err(code)),
                    }
                }
                IDLE => {}
                _ => cell.end_standing(),
            }
            // SAFETY: the caller's contract keeps `buf` as the receive needs it.
            return Some(match unsafe { cell.post_read(buf, 0) } {
                Posting::Pending => {
                    cell.standing.store(READ, Ordering::Relaxed);
                    Ok(None)
                }
                Posting::InPlace(got) => Ok(Some(got)),
                Posting::Failed(code) => Err(code),
            });
        }
    }

    /// The source of the datagram the last receive of [`Self::read`] completed with; `None` for a
    /// family other than the two.
    pub(crate) fn source(&self) -> Option<SocketAddr> {
        // SAFETY: read after the receive completed, before the next is posted, on the socket's own
        // read.
        unsafe { (*self.0.from.get()).to_socket_addr() }
    }

    /// Where the receive [`Self::read`] posted stands.
    pub(crate) fn standing(&self) -> wz_runtime_coop::session_drive::PostedRead {
        use wz_runtime_coop::session_drive::PostedRead;
        let cell = &*self.0;
        if cell.standing.load(Ordering::Relaxed) != READ {
            return PostedRead::None;
        }
        if cell.completed() {
            PostedRead::Done
        } else {
            PostedRead::Pending
        }
    }

    /// Before the socket's own loop waits in a poll: a receive standing into the buffer is ended,
    /// since the bytes it takes never reach the poll. `true` when it had completed with input, or
    /// with a failure, which the next read takes.
    pub(crate) fn settle_read(&self) -> bool {
        let cell = &*self.0;
        if cell.standing.load(Ordering::Relaxed) != READ {
            return false;
        }
        if !cell.completed() {
            cell.cancel();
            cell.settle();
        }
        if cell.result() == Err(ws::WSA_OPERATION_ABORTED) {
            cell.standing.store(IDLE, Ordering::Relaxed);
            return false;
        }
        true
    }

    /// A read of a reader that reads in the call (`read`), on a socket a session's waits may hold:
    /// read once, then keep a receive of no bytes standing, so the waits end when more input is
    /// queued. Input that came between the read and the post, which the post finds at once, is read
    /// now where the read found none, and the socket is marked ready, so the next wait answers it.
    pub(crate) fn read_in_call<T, E>(
        &self,
        mut read: impl FnMut() -> Result<Option<T>, E>,
    ) -> Result<Option<T>, E> {
        let got = read();
        let cell = &*self.0;
        let Some(port) = cell.port.get() else {
            return got;
        };
        port.forget(cell.socket);
        match cell.standing.load(Ordering::Relaxed) {
            ARM if !cell.completed() => return got,
            // A receive or an accept standing tells of input as an armed one does.
            READ | ACCEPT => return got,
            _ => {}
        }
        cell.standing.store(IDLE, Ordering::Relaxed);
        let peek = if cell.protocol == ws::IPPROTO_UDP {
            ws::MSG_PEEK as u32
        } else {
            0
        };
        // SAFETY: a buffer of no bytes, which the system writes nothing to.
        match unsafe { cell.post_read(&mut [], peek) } {
            Posting::Pending => {
                cell.standing.store(ARM, Ordering::Relaxed);
                got
            }
            // Input is queued (a datagram longer than the no bytes asked for, on a datagram
            // socket), or the socket failed, which the read reports.
            Posting::InPlace(_) | Posting::Failed(_) => {
                let got = match got {
                    Ok(None) => read(),
                    other => other,
                };
                port.mark(cell.socket);
                got
            }
        }
    }

    /// Take the connection the standing `AcceptEx` completed with, or post one, where a session's
    /// waits hold the listener: `Ok(Some(socket))` for a connection on a socket the caller now
    /// owns, still to be updated from the listener, `Ok(None)` while one stands, the Winsock code
    /// of one that failed, with the next standing already. `None` where no session's waits hold
    /// the listener, or it has no `AcceptEx`: the caller accepts in the call.
    pub(crate) fn accept(&self) -> Option<Result<Option<ws::SOCKET>, i32>> {
        let cell = &*self.0;
        let port = cell.port.get()?;
        let accepting = cell.accept.as_ref()?;
        port.forget(cell.socket);
        if cell.standing.load(Ordering::Relaxed) == IDLE {
            if let Err(code) = cell.post_accept(accepting) {
                // Nothing stands for a later connection to complete: the next wait looks again.
                port.mark(cell.socket);
                return Some(Err(code));
            }
        }
        if !cell.completed() {
            return Some(Ok(None));
        }
        cell.standing.store(IDLE, Ordering::Relaxed);
        let taken = accepting.taken.swap(ws::INVALID_SOCKET, Ordering::Relaxed);
        let result = cell.result();
        // The next, so a connection that comes while this one is set up completes to the port.
        match cell.post_accept(accepting) {
            Ok(()) if cell.completed() => port.mark(cell.socket),
            Ok(()) => {}
            Err(_) => port.mark(cell.socket),
        }
        Some(match result {
            Ok(_) => Ok(Some(taken)),
            Err(code) => {
                close(taken);
                Err(code)
            }
        })
    }

    /// End what stands and take the socket out of every wait: the drop of its value, before the
    /// handle is closed.
    pub(crate) fn end(&self) {
        let cell = &*self.0;
        SOCKETS.lock().remove(&cell.socket);
        if let Some(port) = cell.port.get() {
            port.release(cell.socket);
        }
        cell.end_standing();
        if let Some(accepting) = &cell.accept {
            let taken = accepting.taken.swap(ws::INVALID_SOCKET, Ordering::Relaxed);
            if taken != ws::INVALID_SOCKET {
                close(taken);
            }
        }
    }
}

impl Cell {
    /// Whether the operation posted last has completed: a volatile read of its status word.
    fn completed(&self) -> bool {
        // SAFETY: the structure lies in this cell for its life; the system writes the word when the
        // operation completes, and it is read whole.
        let status =
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*self.op.get()).Internal)) };
        if status == PENDING {
            return false;
        }
        core::sync::atomic::fence(Ordering::Acquire);
        true
    }

    /// What the operation posted last completed with: its count of bytes, or its Winsock code.
    fn result(&self) -> Result<u32, i32> {
        let mut got: u32 = 0;
        let mut flags: u32 = 0;
        // SAFETY: the operation completed on this socket and this structure; the counts are live.
        let ok = unsafe {
            ws::WSAGetOverlappedResult(self.socket, self.op.get(), &mut got, 0, &mut flags)
        };
        if ok != 0 {
            Ok(got)
        } else {
            Err(last_error())
        }
    }

    /// Cancel the operation standing, which completes as aborted unless it completed first.
    fn cancel(&self) {
        // SAFETY: a socket is a kernel handle the call takes by value; the structure is the one the
        // operation was posted with.
        unsafe { CancelIoEx(self.socket as HANDLE, self.op.get()) };
    }

    /// Wait for the operation standing to complete, which a cancel makes it do at once: the system
    /// writes the structure, and the buffer it names, until then.
    fn settle(&self) {
        let mut turns = 0u32;
        while !self.completed() {
            if turns < 16 {
                // SAFETY: no argument.
                unsafe { windows_sys::Win32::System::Threading::SwitchToThread() };
            } else {
                // SAFETY: a value argument.
                unsafe { windows_sys::Win32::System::Threading::Sleep(1) };
            }
            turns = turns.saturating_add(1);
        }
    }

    /// End whatever stands, so the structure and the buffer it names are the socket's again.
    fn end_standing(&self) {
        if self.standing.load(Ordering::Relaxed) == IDLE {
            return;
        }
        if !self.completed() {
            self.cancel();
            self.settle();
        }
        self.standing.store(IDLE, Ordering::Relaxed);
    }

    /// Ready the structure for a new operation.
    fn fresh(&self) {
        // SAFETY: nothing stands, so the system writes none of the structure.
        unsafe {
            self.op.get().write(OVERLAPPED {
                Internal: PENDING,
                ..OVERLAPPED::default()
            });
        }
    }

    /// Post a receive into `buf` with `flags`: `WSARecvFrom` on a datagram socket, which writes the
    /// source to the cell, `WSARecv` on a stream.
    ///
    /// # Safety
    ///
    /// Nothing stands, and `buf` stays where it lies, untouched, until the receive completes or is
    /// ended.
    unsafe fn post_read(&self, buf: &mut [u8], flags: u32) -> Posting {
        self.fresh();
        let buffer = ws::WSABUF {
            len: u32::try_from(buf.len()).unwrap_or(u32::MAX),
            buf: buf.as_mut_ptr(),
        };
        let mut got: u32 = 0;
        // SAFETY: nothing stands, so the system holds none of the cell's structures.
        unsafe { self.flags.get().write(flags) };
        let rc = if self.protocol == ws::IPPROTO_UDP {
            // SAFETY: as above.
            let from = unsafe { &mut *self.from.get() };
            *from = RawAddr::empty();
            // SAFETY: the buffer is the caller's to lend; the flags, the source, its length and the
            // structure lie in the cell, which outlives the receive; Winsock takes the one `WSABUF`
            // before it returns.
            unsafe {
                ws::WSARecvFrom(
                    self.socket,
                    &buffer,
                    1,
                    &mut got,
                    self.flags.get(),
                    from.as_mut_ptr(),
                    from.size_mut(),
                    self.op.get(),
                    None,
                )
            }
        } else {
            // SAFETY: as for the datagram socket's, with no source.
            unsafe {
                ws::WSARecv(
                    self.socket,
                    &buffer,
                    1,
                    &mut got,
                    self.flags.get(),
                    self.op.get(),
                    None,
                )
            }
        };
        if rc == 0 {
            return Posting::InPlace(got as usize);
        }
        match last_error() {
            ws::WSA_IO_PENDING => Posting::Pending,
            code => Posting::Failed(code),
        }
    }

    /// Post an `AcceptEx` on a socket made for it, which stands from here, completed in the call or
    /// not; the Winsock code where no socket was made or the call failed, and nothing stands.
    fn post_accept(&self, accepting: &Accepting) -> Result<(), i32> {
        let taken = open_socket(&accepting.family, ws::SOCK_STREAM, ws::IPPROTO_TCP)
            .map_err(|error| error.code().unwrap_or(ws::WSAENOBUFS))?;
        accepting.taken.store(taken, Ordering::Relaxed);
        self.fresh();
        let mut got: u32 = 0;
        // SAFETY: the listener and the socket are live; the addresses' room and the structure lie
        // in the cell, which outlives the call's completion, and the room is the two lengths given.
        let ok = unsafe {
            (accepting.accept_ex)(
                self.socket,
                taken,
                accepting.names.get().cast(),
                0,
                ACCEPT_NAME as u32,
                ACCEPT_NAME as u32,
                &mut got,
                self.op.get(),
            )
        };
        if ok == 0 {
            let code = last_error();
            if code != ws::WSA_IO_PENDING {
                accepting.taken.store(ws::INVALID_SOCKET, Ordering::Relaxed);
                close(taken);
                return Err(code);
            }
        }
        self.standing.store(ACCEPT, Ordering::Relaxed);
        Ok(())
    }
}

/// The provider's `AcceptEx` for `listener`, asked as Winsock asks a program to ask for it, so a
/// layered provider's is the one called; `None` where the provider gives none.
fn accept_ex_of(listener: ws::SOCKET) -> Option<AcceptEx> {
    let id = ws::WSAID_ACCEPTEX;
    let mut found: ws::LPFN_ACCEPTEX = None;
    let mut returned: u32 = 0;
    // SAFETY: the input is a live `GUID` and the output a live function pointer, each of the length
    // passed; no overlapped call.
    let rc = unsafe {
        ws::WSAIoctl(
            listener,
            ws::SIO_GET_EXTENSION_FUNCTION_POINTER,
            (&id as *const windows_sys::core::GUID).cast(),
            size_of::<windows_sys::core::GUID>() as u32,
            (&mut found as *mut ws::LPFN_ACCEPTEX).cast(),
            size_of::<ws::LPFN_ACCEPTEX>() as u32,
            &mut returned,
            core::ptr::null_mut(),
            None,
        )
    };
    if rc != 0 {
        return None;
    }
    found
}

/// The completion port of one session's waits, shared by the session's waits and its wakers: the
/// sockets it holds, the keys found ready, and whether a thread dequeues it now.
pub(crate) struct Port {
    port: CompletionPort,
    state: wz_host_sync::Mutex<Ready>,
    /// Woken when a dequeue put what it took in the ready set, and when it ended.
    turn: wz_host_sync::Condvar,
    /// Whether a wake's packet is queued and not yet taken, so a burst of wakes posts one.
    wake_posted: AtomicBool,
}

/// What a port knows of its sockets.
pub(crate) struct Ready {
    /// The sockets associated with the port.
    pub(crate) held: BTreeSet<usize>,
    /// The keys whose completion was taken off the port and not yet read: a socket's until its
    /// next read finds its operation standing, the wake's until a wait that names it finds it.
    pub(crate) ready: BTreeSet<usize>,
    /// Whether a thread is in the port's dequeue.
    dequeuing: bool,
}

impl Port {
    /// A port of its own; `None` where the system makes none.
    pub(crate) fn made() -> Option<Arc<Self>> {
        let port = CompletionPort::new().ok()?;
        Some(Arc::new(Self {
            port,
            state: wz_host_sync::Mutex::new(Ready {
                held: BTreeSet::new(),
                ready: BTreeSet::new(),
                dequeuing: false,
            }),
            turn: wz_host_sync::Condvar::new(),
            wake_posted: AtomicBool::new(false),
        }))
    }

    /// What a wait names the port's wake by: the port's place, which no other live port has.
    pub(crate) fn wake_id(&self) -> usize {
        core::ptr::from_ref(self) as usize
    }

    /// Post the wake, once while one is queued.
    fn post_wake(&self) {
        if !self.wake_posted.swap(true, Ordering::AcqRel) && !self.port.wake() {
            self.wake_posted.store(false, Ordering::Release);
        }
    }

    /// Have the next wait answer `key`, through the port, so a dequeue under way ends for it. A
    /// packet the system refuses leaves the key to the next completion or the wait's bound.
    fn mark(&self, key: usize) {
        self.port.post(key);
    }

    /// Take `key` out of the ready set.
    fn forget(&self, key: usize) {
        self.state.lock().ready.remove(&key);
    }

    /// Take `socket` out of the port: its value is dropped.
    fn release(&self, socket: usize) {
        let mut state = self.state.lock();
        state.held.remove(&socket);
        state.ready.remove(&socket);
    }

    /// Associate `socket`, one of this module's, with the port, once: whether the port holds it.
    /// A socket another port holds, one this module did not make and one the system refused are
    /// not held. Its first read since is made with the socket held, so the wait answers it at once.
    pub(crate) fn hold(self: &Arc<Self>, socket: usize) -> bool {
        let sockets = SOCKETS.lock();
        let Some(cell) = sockets.get(&socket) else {
            return false;
        };
        if let Some(port) = cell.port.get() {
            return Arc::ptr_eq(port, self);
        }
        if cell.refused.load(Ordering::Relaxed)
            || self.port.associate(socket, socket, cell.protocol).is_err()
        {
            cell.refused.store(true, Ordering::Relaxed);
            return false;
        }
        cell.port.get_or_init(|| Arc::clone(self));
        self.state.lock().held.insert(socket);
        drop(sockets);
        self.mark(socket);
        true
    }

    /// Run `f` over what the port knows, with its lock held.
    pub(crate) fn with_state<R>(&self, f: impl FnOnce(&mut Ready) -> R) -> R {
        f(&mut self.state.lock())
    }

    /// Wait up to `timeout_ms` for `found` to answer yes of what the port knows: at once when it
    /// does already. The thread dequeues the port while no other does, and sleeps on the port's
    /// condition while one does, so each completion is put in the ready set by whichever thread took
    /// it. A wait of no time still takes what is queued.
    pub(crate) fn wait_for(&self, timeout_ms: u32, found: impl Fn(&Ready) -> bool) {
        let deadline = wz_host_sync::monotonic_ns()
            .saturating_add(u64::from(timeout_ms).saturating_mul(1_000_000));
        let mut first = true;
        let mut state = self.state.lock();
        loop {
            if found(&state) {
                return;
            }
            let left_ns = deadline.saturating_sub(wz_host_sync::monotonic_ns());
            if left_ns == 0 && !first {
                return;
            }
            first = false;
            let left_ms = left_ns.div_ceil(1_000_000);
            if state.dequeuing {
                if left_ms == 0 {
                    return;
                }
                state = self.turn.wait_timeout_ms(state, left_ms).0;
                continue;
            }
            state.dequeuing = true;
            drop(state);
            let mut entries = [OVERLAPPED_ENTRY::default(); DEQUEUED];
            // Below the system's "for ever".
            let left_ms = u32::try_from(left_ms).unwrap_or(u32::MAX).min(u32::MAX - 1);
            let taken = self.port.dequeue(&mut entries, left_ms);
            state = self.state.lock();
            state.dequeuing = false;
            for entry in taken {
                let key = entry.lpCompletionKey;
                if key == WAKE_KEY {
                    self.wake_posted.store(false, Ordering::Release);
                }
                // A key no socket of the port's names is one whose socket went after its operation
                // was cancelled: nothing reads it.
                if key == WAKE_KEY || state.held.contains(&key) {
                    state.ready.insert(key);
                }
            }
            self.turn.notify_all();
        }
    }
}

// The session's waker, which any thread wakes: one packet on the port while one is queued.
impl alloc::task::Wake for Port {
    fn wake(self: Arc<Self>) {
        self.post_wake();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.post_wake();
    }
}
