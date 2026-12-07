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
//! With `owner-ports` each thread of the process's pool that owns faces waits on a port of its
//! own ([`OwnerSet`], its readiness set), whatever the sessions of the faces it holds: a face's
//! socket is moved from its session's port onto its owner's as the face is given, from one owner's to
//! another's as a face is taken from a stuck owner, and back to its session's as the face leaves,
//! with nothing standing on it at any move, so each owned message is one dequeue of its owner's port
//! (docs/win-budget/win-io-structure.md section 4.5).
//!
//! One thread dequeues a port at a time. Another thread's wait on it (a send that waits for a
//! face's input with nothing held) sleeps on the port's condition until the dequeuing thread has put
//! what it took in the ready set, and dequeues itself once that thread is done, so no completion one
//! thread takes is lost to the other.

#[cfg(feature = "owner-ports")]
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::mem::{size_of, ManuallyDrop};
use core::net::SocketAddr;
#[cfg(feature = "owner-ports")]
use core::sync::atomic::AtomicPtr;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HANDLE, STATUS_PENDING};
use windows_sys::Win32::Networking::WinSock as ws;
use windows_sys::Win32::System::IO::{CancelIoEx, OVERLAPPED, OVERLAPPED_ENTRY};

use super::completion::{CompletionPort, InPlace, WAKE_KEY};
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

/// How long ending an operation waits for it to complete once cancelled. A cancel completes at
/// once; one that has not by then leaves the socket stuck (`Cell::stuck`) rather than the caller
/// waiting on it for ever.
const SETTLE_MS: u32 = 5_000;

/// How many completions one dequeue takes: a batch, not a bound on the sockets a port holds; more
/// stay queued for the next.
const DEQUEUED: usize = 64;

/// The owners' ports the process keeps ([`OWNERS`]): the process's pool of owners and those a test
/// makes beside it. A set asked past them is not made, and the face it was asked for stays with its
/// session's seat.
#[cfg(feature = "owner-ports")]
const OWNER_PORTS: usize = 64;

/// The owners' ports, each made the first time a set takes its place and kept for the process's
/// life, so a socket moved to one never names a port that went, whichever set holds the place now.
#[cfg(feature = "owner-ports")]
static OWNERS: [wz_host_sync::OnceLock<Arc<Port>>; OWNER_PORTS] =
    [const { wz_host_sync::OnceLock::new() }; OWNER_PORTS];

/// Whether a set holds each of [`OWNERS`] now.
#[cfg(feature = "owner-ports")]
static OWNERS_TAKEN: [AtomicBool; OWNER_PORTS] = [const { AtomicBool::new(false) }; OWNER_PORTS];

/// The room `AcceptEx` writes each of its two addresses into: the largest address and the sixteen
/// bytes the call asks for beyond it.
const ACCEPT_NAME: usize = size_of::<ws::SOCKADDR_STORAGE>() + 16;

/// The sockets of this module a session's waits may hold, by handle, and the cells kept for the
/// links of the sessions that lent their stacks tables ([`reserve`]). A socket's drop takes it out
/// before the handle is closed, so a handle the system hands out again is never read as the one
/// that went, and an association is made with the lock held, so it never names a closed handle. A
/// port's lock may be held while this one is taken, and never the other way round.
static SOCKETS: wz_host_sync::Mutex<Sockets> = wz_host_sync::Mutex::new(Sockets::new());

/// The cells of the sockets by handle, and the kept cells: a session that lends its stack the
/// tables of its links keeps a cell for each of them when it opens, so a socket of a link taken off
/// a port or dialled after the open takes a kept one, and its room among the handles, with nothing
/// of the heap; a socket that finds none kept is made on the heap, as every socket of a session that
/// takes its memory on use is.
struct Sockets {
    /// Each socket's cell, in the order of the handles.
    by_handle: Vec<(usize, Arc<Cell>)>,
    /// The kept cells no socket holds now.
    spare: Vec<Arc<Cell>>,
    /// The cells the sessions keep ([`reserve`]).
    kept: usize,
    /// The kept cells there are, a socket's or spare: more than `kept` only while a session that
    /// gave its cells back still has sockets over them.
    made: usize,
    /// The kept cells `by_handle` does not hold now: it keeps room for each, so a kept cell's socket
    /// is put among the handles with no allocation.
    owed: usize,
}

impl Sockets {
    const fn new() -> Self {
        Self {
            by_handle: Vec::new(),
            spare: Vec::new(),
            kept: 0,
            made: 0,
            owed: 0,
        }
    }

    /// The cell of `socket`.
    fn find(&self, socket: usize) -> Option<&Arc<Cell>> {
        let at = self
            .by_handle
            .binary_search_by_key(&socket, |(handle, _)| *handle)
            .ok()?;
        self.by_handle.get(at).map(|(_, cell)| cell)
    }

    /// Keep `links` cells more: made now, as the room among the handles each takes.
    fn keep(&mut self, links: usize) {
        self.kept = self.kept.saturating_add(links);
        while self.made < self.kept {
            self.spare.push(Arc::new(Cell::spare()));
            self.made += 1;
            self.owed += 1;
        }
        // A cell given back is spare again with no allocation, and its socket's room is kept.
        self.spare
            .reserve(self.made.saturating_sub(self.spare.len()));
        self.by_handle.reserve(self.owed);
    }

    /// Keep `links` cells fewer: the spare ones past what is kept go now, those sockets hold as
    /// they are given back.
    fn keep_fewer(&mut self, links: usize) {
        self.kept = self.kept.saturating_sub(links);
        while self.made > self.kept {
            let Some(cell) = self.spare.pop() else {
                break;
            };
            drop(cell);
            self.made -= 1;
            self.owed = self.owed.saturating_sub(1);
        }
    }

    /// The cell of a new socket, `fresh` written into a kept one where one is spare; `fresh` back
    /// where none is.
    fn take(&mut self, fresh: Cell) -> Result<Arc<Cell>, Cell> {
        let Some(mut spare) = self.spare.pop() else {
            return Err(fresh);
        };
        match Arc::get_mut(&mut spare) {
            Some(cell) => {
                *cell = Cell {
                    kept: true,
                    ..fresh
                };
                Ok(spare)
            }
            // A spare cell is this table's alone; one held elsewhere is not written.
            None => {
                self.spare.push(spare);
                Err(fresh)
            }
        }
    }

    /// Put `cell`, `socket`'s, among the handles: a kept cell in the room kept for it, any other
    /// with room made now, as the cell itself was.
    fn insert(&mut self, socket: usize, cell: Arc<Cell>) {
        if cell.kept {
            self.owed = self.owed.saturating_sub(1);
        } else {
            self.by_handle.reserve(self.owed + 1);
        }
        match self
            .by_handle
            .binary_search_by_key(&socket, |(handle, _)| *handle)
        {
            Ok(at) => {
                if let Some(entry) = self.by_handle.get_mut(at) {
                    let gone = core::mem::replace(&mut entry.1, cell);
                    if gone.kept {
                        self.owed += 1;
                    }
                }
            }
            Err(at) => self.by_handle.insert(at, (socket, cell)),
        }
    }

    /// Take `socket` out from among the handles.
    fn remove(&mut self, socket: usize) {
        if let Ok(at) = self
            .by_handle
            .binary_search_by_key(&socket, |(handle, _)| *handle)
        {
            let (_, cell) = self.by_handle.remove(at);
            if cell.kept {
                self.owed += 1;
            }
        }
    }

    /// Count a kept cell out of the stock for good: its socket was abandoned
    /// ([`Posted::abandon`]), out from among the handles, and the system may still write it. The
    /// stock is one short until the sessions keep cells again.
    fn lose(&mut self) {
        self.made = self.made.saturating_sub(1);
        self.owed = self.owed.saturating_sub(1);
    }

    /// Give back the kept cell `cell` as its socket's value goes: spare again, cleared, or gone
    /// where the sessions keep fewer cells than there are. One held elsewhere still (kept for good
    /// by an abandon) is not given back.
    fn give_back(&mut self, mut cell: Arc<Cell>) {
        if !cell.kept || Arc::strong_count(&cell) != 1 {
            return;
        }
        if self.made > self.kept {
            self.made -= 1;
            self.owed = self.owed.saturating_sub(1);
            return;
        }
        if let Some(spare) = Arc::get_mut(&mut cell) {
            *spare = Cell::spare();
        }
        self.spare.push(cell);
    }
}

/// Keep a cell, and its room among the handles, for each of `links` links of a session's lent
/// tables, until the answer is dropped with the session's stack
/// (`wz_runtime_coop::udp_link::DatagramSocket::reserve_links`).
pub(crate) fn reserve(links: usize) -> wz_runtime_coop::udp_link::LinkReserve {
    SOCKETS.lock().keep(links);
    wz_runtime_coop::udp_link::LinkReserve::new(links, give_back_links)
}

/// What [`reserve`] kept for `links` links, given back.
fn give_back_links(links: usize) {
    SOCKETS.lock().keep_fewer(links);
}

/// A socket's standing operation and its port: the side of a socket a session's waits reach. The
/// heap profile's form of `super::Standing`. Its cell is given back as it goes, where it is a
/// kept one.
pub(crate) struct Posted(ManuallyDrop<Arc<Cell>>);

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
    /// The port of the session whose waits hold the socket, associated with it once.
    port: wz_host_sync::OnceLock<Arc<Port>>,
    /// The owner's port the socket was moved to, one of [`OWNERS`] ([`move_socket`]); null while
    /// it is on its session's own.
    #[cfg(feature = "owner-ports")]
    away: AtomicPtr<Port>,
    /// Held across a move, so two sets that move the socket at once (one taking it from a stuck
    /// owner while that owner's set lets it go) each see where the other left it.
    #[cfg(feature = "owner-ports")]
    moving: wz_host_sync::Mutex<()>,
    /// Whether the system refused the association, or the socket has none to make: waits look at
    /// it.
    refused: AtomicBool,
    /// Whether the port skips a completion in place: set where the port associated the socket with
    /// the skip (`InPlace::Skipped`). Where it did not, such a completion queues its packet all the
    /// same, and an operation is done only once that packet is dequeued (`Ready::landed`).
    skips: AtomicBool,
    /// Whether a cancelled operation did not complete within [`SETTLE_MS`]: it may still write
    /// the structure and the buffer it names, so nothing is posted on the socket again, its reads
    /// fail, and its drop closes the handle and leaves the cell to the system.
    stuck: AtomicBool,
    /// A listener's: the socket `AcceptEx` is handed, and what it writes the two addresses to.
    accept: Option<Accepting>,
    /// Whether it is one of the kept cells ([`Sockets`]), given back as its socket goes.
    kept: bool,
    /// Whether its port holds it now: from its association ([`Port::hold`]) to its drop
    /// ([`Port::release`]).
    held: AtomicBool,
    /// Whether a completion of its operation, or a mark, was taken off its port and not yet read:
    /// until its next read finds its operation standing.
    ready: AtomicBool,
    /// Whether a mark was posted for the socket ([`Port::mark`]) that no read has looked at since.
    /// A mark asks for the socket's next read; one the port gives back after that read was made
    /// asks for nothing, so it readies nothing, and a wait is not answered for a socket whose
    /// receive stands.
    marked: AtomicBool,
    /// Whether its port associated it without the skip of a completion in place: until its drop
    /// has ended what stands ([`Port::let_go`]).
    unskipped: AtomicBool,
    /// Of a socket `unskipped`, whether its operation's packet was dequeued since it was posted.
    landed: AtomicBool,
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
        Self::of(socket, ws::IPPROTO_TCP, None, false, true)
    }

    /// The standing side of `socket`, a datagram socket.
    pub(crate) fn datagram(socket: ws::SOCKET) -> Self {
        Self::of(socket, ws::IPPROTO_UDP, None, false, true)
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
        // A port is listened on as its session opens, and is no link of its tables: its cell is
        // made then, and none kept for a link is taken.
        Self::of(socket, ws::IPPROTO_TCP, accept, refused, false)
    }

    /// The standing side of `socket`, over a kept cell where `keeps` and one is spare.
    fn of(
        socket: ws::SOCKET,
        protocol: i32,
        accept: Option<Accepting>,
        refused: bool,
        keeps: bool,
    ) -> Self {
        let fresh = Cell::new(socket, protocol, accept, refused);
        let mut sockets = SOCKETS.lock();
        let cell = if keeps {
            sockets.take(fresh).unwrap_or_else(Arc::new)
        } else {
            Arc::new(fresh)
        };
        sockets.insert(socket, Arc::clone(&cell));
        Self(ManuallyDrop::new(cell))
    }

    /// Take what the receive standing into `buf` completed with, or post one, where a session's
    /// waits hold the socket: `Ok(Some(n))` for a receive that completed with `n` bytes (a
    /// datagram's source is [`Self::source`]), `Ok(None)` while one stands, the Winsock code of
    /// one that failed. `None` where no session's waits hold the socket, and nothing is posted:
    /// the caller reads in the call. Every answer but `Ok(None)` keeps the socket ready, since
    /// nothing stands then to complete for what is queued behind it: the wait after answers at
    /// once, and the read it leads to posts again.
    ///
    /// # Safety
    ///
    /// `StreamSocket::read_posted`'s contract for `buf`: after `Ok(None)` the caller hands the
    /// next call the same `buf`, touches none of it, and lets it go only after [`Self::end`].
    pub(crate) unsafe fn read(&self, buf: &mut [u8]) -> Option<Result<Option<usize>, i32>> {
        let cell = &*self.0;
        let port = cell.port()?;
        let read = loop {
            // Forgotten before the look, so a completion after the look is marked again.
            port.forget(cell);
            if cell.stuck.load(Ordering::Relaxed) {
                break Err(ws::WSAETIMEDOUT);
            }
            match cell.standing.load(Ordering::Relaxed) {
                READ => {
                    if !cell.done() {
                        return Some(Ok(None));
                    }
                    cell.standing.store(IDLE, Ordering::Relaxed);
                    match cell.result() {
                        Ok(got) => break Ok(Some(got as usize)),
                        // Cancelled by a wait of the socket's own loop: posted again.
                        Err(ws::WSA_OPERATION_ABORTED) => continue,
                        Err(code) => break Err(code),
                    }
                }
                IDLE => {}
                _ => {
                    // Its end dequeues the port, which may find the socket ready again, or leaves
                    // it stuck: looked at anew.
                    cell.end_standing();
                    continue;
                }
            }
            // SAFETY: the caller's contract keeps `buf` as the receive needs it.
            match unsafe { cell.post_read(buf, 0) } {
                Posting::Pending => {
                    cell.standing.store(READ, Ordering::Relaxed);
                    return Some(Ok(None));
                }
                Posting::InPlace(got) => break Ok(Some(got)),
                Posting::Failed(code) => break Err(code),
            }
        };
        port.keep(cell);
        Some(read)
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
        if cell.done() {
            PostedRead::Done
        } else {
            PostedRead::Pending
        }
    }

    /// Before the socket's own loop waits in a poll: a receive standing into the buffer is ended,
    /// since the bytes it takes never reach the poll. `true` when it had completed with input, or
    /// with a failure, which the next read takes, or did not end within [`SETTLE_MS`], which
    /// leaves the socket stuck and the next read failed.
    pub(crate) fn settle_read(&self) -> bool {
        let cell = &*self.0;
        if cell.standing.load(Ordering::Relaxed) != READ {
            return false;
        }
        if !cell.done() {
            cell.cancel();
            if !cell.settle(SETTLE_MS) {
                cell.stuck.store(true, Ordering::Relaxed);
                return true;
            }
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
        let Some(port) = cell.port() else {
            return got;
        };
        port.forget(cell);
        match cell.standing.load(Ordering::Relaxed) {
            ARM if !cell.done() => return got,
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
                port.mark(cell);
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
        let port = cell.port()?;
        let accepting = cell.accept.as_ref()?;
        port.forget(cell);
        if cell.standing.load(Ordering::Relaxed) == IDLE {
            if let Err(code) = cell.post_accept(accepting) {
                // Nothing stands for a later connection to complete: the next wait looks again.
                port.mark(cell);
                return Some(Err(code));
            }
        }
        if !cell.done() {
            return Some(Ok(None));
        }
        cell.standing.store(IDLE, Ordering::Relaxed);
        let taken = accepting.taken.swap(ws::INVALID_SOCKET, Ordering::Relaxed);
        let result = cell.result();
        // The next, so a connection that comes while this one is set up completes to the port.
        match cell.post_accept(accepting) {
            Ok(()) if cell.done() => port.mark(cell),
            Ok(()) => {}
            Err(_) => port.mark(cell),
        }
        Some(match result {
            Ok(_) => Ok(Some(taken)),
            Err(code) => {
                close(taken);
                Err(code)
            }
        })
    }

    /// End what stands and take the socket out of every wait: the drop of its value. `true` when
    /// the handle is still the caller's to close; `false` when an operation that did not complete
    /// within [`SETTLE_MS`] of its cancel made this close it ([`Self::abandon`]).
    #[must_use]
    pub(crate) fn end(&self) -> bool {
        let cell = &**self.0;
        if let Some(port) = cell.port() {
            port.release(cell);
        }
        // Still among the handles while what stands ends, so its packet is told to have landed;
        // taken out before the handle is closed.
        let ended = cell.end_standing();
        SOCKETS.lock().remove(cell.socket);
        if let Some(port) = cell.port() {
            port.let_go(cell);
        }
        if !ended {
            self.abandon();
        }
        if let Some(accepting) = &cell.accept {
            let taken = accepting.taken.swap(ws::INVALID_SOCKET, Ordering::Relaxed);
            if taken != ws::INVALID_SOCKET {
                close(taken);
            }
        }
        ended
    }

    /// Close the handle of a socket whose operation did not end, which ends every operation on it,
    /// so no receive writes its buffer after; and keep the cell for good, since the system may
    /// still write the operation's status to its structure as the packet is dequeued. One
    /// socket's cell, and the port it holds, are what this costs.
    fn abandon(&self) {
        close(self.0.socket);
        core::mem::forget(Arc::clone(&self.0));
        if self.0.kept {
            SOCKETS.lock().lose();
        }
    }
}

// The cell goes back where it came from as the socket's value goes: what its socket's drop ended
// first (`Posted::end`) is no longer the system's to write.
impl Drop for Posted {
    fn drop(&mut self) {
        // SAFETY: taken once, here, as the value goes; nothing reads it after.
        let cell = unsafe { ManuallyDrop::take(&mut self.0) };
        if cell.kept {
            SOCKETS.lock().give_back(cell);
        }
    }
}

impl Cell {
    /// The port the socket's completions go to: its session's, or the owner's port it was moved
    /// to. `None` for a socket no session's waits hold.
    fn port(&self) -> Option<&Port> {
        let home = self.port.get()?;
        #[cfg(feature = "owner-ports")]
        {
            let away = self.away.load(Ordering::Acquire);
            if !away.is_null() {
                // SAFETY: an owner's port is made once and kept for the process's life
                // (`OWNERS`).
                return Some(unsafe { &*away });
            }
        }
        Some(home)
    }

    /// The cell of `socket`, a socket of `protocol` with nothing standing and no port.
    fn new(socket: ws::SOCKET, protocol: i32, accept: Option<Accepting>, refused: bool) -> Self {
        Self {
            socket,
            protocol,
            op: UnsafeCell::new(OVERLAPPED::default()),
            standing: AtomicU8::new(IDLE),
            flags: UnsafeCell::new(0),
            from: UnsafeCell::new(RawAddr::empty()),
            port: wz_host_sync::OnceLock::new(),
            #[cfg(feature = "owner-ports")]
            away: AtomicPtr::new(core::ptr::null_mut()),
            #[cfg(feature = "owner-ports")]
            moving: wz_host_sync::Mutex::new(()),
            refused: AtomicBool::new(refused),
            skips: AtomicBool::new(false),
            stuck: AtomicBool::new(false),
            accept,
            kept: false,
            held: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            marked: AtomicBool::new(false),
            unskipped: AtomicBool::new(false),
            landed: AtomicBool::new(false),
        }
    }

    /// A kept cell no socket holds.
    fn spare() -> Self {
        Self {
            kept: true,
            ..Self::new(ws::INVALID_SOCKET, 0, None, true)
        }
    }

    /// Whether `port` is the port the socket's completions go to now ([`Self::port`]).
    fn on(&self, port: &Port) -> bool {
        self.port().is_some_and(|now| core::ptr::eq(now, port))
    }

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

    /// Whether the operation posted last is done: it completed, and on a socket the port does not
    /// skip a completion in place for, its packet was dequeued, so nothing writes the structure
    /// again.
    fn done(&self) -> bool {
        if self.skips.load(Ordering::Relaxed) {
            return self.completed();
        }
        match self.port() {
            Some(port) => port.with_state(|_| self.done_in()),
            None => self.completed(),
        }
    }

    /// [`Self::done`], read with the port's lock held.
    fn done_in(&self) -> bool {
        self.completed()
            && (self.skips.load(Ordering::Relaxed) || self.landed.load(Ordering::Relaxed))
    }

    /// Cancel the operation standing, which completes as aborted unless it completed first. A
    /// refusal is one that completed first (`ERROR_NOT_FOUND`): its packet is still the port's,
    /// which [`Self::settle`] takes all the same.
    fn cancel(&self) {
        // SAFETY: a socket is a kernel handle the call takes by value; the structure is the one the
        // operation was posted with.
        unsafe { CancelIoEx(self.socket as HANDLE, self.op.get()) };
    }

    /// Wait up to `bound_ms` for the operation standing to complete, which a cancel makes it do
    /// at once: the system writes the structure, and the buffer it names, until then. On a handle
    /// associated with a port the system may write an operation's status only as its packet is
    /// dequeued, so the wait dequeues the port, or waits for the thread that does, until the
    /// status reads complete; what that dequeue takes for other sockets is kept ready, as a wait's
    /// is. Whether it completed.
    fn settle(&self, bound_ms: u32) -> bool {
        // An operation stands only on a socket a port holds.
        if let Some(port) = self.port() {
            port.wait_for(bound_ms, |_| self.done_in());
        }
        self.done()
    }

    /// End whatever stands, so the structure and the buffer it names are the socket's again:
    /// `false` when it did not complete within [`SETTLE_MS`] of its cancel, which leaves the
    /// socket stuck, with the operation standing.
    fn end_standing(&self) -> bool {
        if self.standing.load(Ordering::Relaxed) == IDLE {
            return true;
        }
        if !self.done() {
            self.cancel();
            if !self.settle(SETTLE_MS) {
                self.stuck.store(true, Ordering::Relaxed);
                return false;
            }
        }
        self.standing.store(IDLE, Ordering::Relaxed);
        true
    }

    /// Ready the structure for a new operation, whose packet has not landed yet.
    fn fresh(&self) {
        // SAFETY: nothing stands, so the system writes none of the structure.
        unsafe {
            self.op.get().write(OVERLAPPED {
                Internal: PENDING,
                ..OVERLAPPED::default()
            });
        }
        if !self.skips.load(Ordering::Relaxed) {
            if let Some(port) = self.port() {
                port.unland(self);
            }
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
            // Where the port does not skip it, the completion queues its packet all the same, and
            // the system may write the structure as that is dequeued: it stands until then.
            if !self.skips.load(Ordering::Relaxed) {
                return Posting::Pending;
            }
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

/// What a port knows beside its sockets' cells, read with its lock held.
pub(crate) struct Ready {
    /// Whether the port's wake was taken off it and not yet read by a wait that names it.
    wake: bool,
    /// Whether a thread is in the port's dequeue.
    dequeuing: bool,
}

impl Ready {
    /// Read the wake: a wait that names it took it.
    pub(crate) fn take_wake(&mut self) {
        self.wake = false;
    }
}

impl Port {
    /// A port of its own; `None` where the system makes none.
    pub(crate) fn made() -> Option<Arc<Self>> {
        let port = CompletionPort::new().ok()?;
        Some(Arc::new(Self {
            port,
            state: wz_host_sync::Mutex::new(Ready {
                wake: false,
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

    /// Have the next wait answer `cell`'s socket, through the port, so a dequeue under way ends
    /// for it, unless the socket's read looks at it first ([`Cell::marked`]). A packet the system
    /// refuses leaves the socket to the next completion or the wait's bound.
    fn mark(&self, cell: &Cell) {
        {
            let _state = self.state.lock();
            cell.marked.store(true, Ordering::Relaxed);
        }
        self.port.post(cell.socket);
    }

    /// Whether the port holds `socket`: one of this module's it associated, whose value is not
    /// dropped.
    pub(crate) fn holds(&self, socket: usize) -> bool {
        SOCKETS
            .lock()
            .find(socket)
            .is_some_and(|cell| cell.held.load(Ordering::Relaxed) && cell.on(self))
    }

    /// Whether `key` was taken off the port and not yet read: a socket's until its next read finds
    /// its operation standing, the wake's until a wait that names it finds it.
    pub(crate) fn ready(&self, state: &Ready, key: usize) -> bool {
        if key == WAKE_KEY {
            return state.wake;
        }
        SOCKETS.lock().find(key).is_some_and(|cell| {
            cell.held.load(Ordering::Relaxed) && cell.ready.load(Ordering::Relaxed) && cell.on(self)
        })
    }

    /// Take `cell`'s key out of the ready ones, and answer the marks posted for it: its read looks
    /// at it now.
    fn forget(&self, cell: &Cell) {
        let _state = self.state.lock();
        cell.ready.store(false, Ordering::Relaxed);
        cell.marked.store(false, Ordering::Relaxed);
    }

    /// Have `cell`'s key ready with no packet: the socket's own reader, the one thread that waits
    /// on it next, finds it so before it dequeues.
    fn keep(&self, cell: &Cell) {
        let _state = self.state.lock();
        cell.ready.store(true, Ordering::Relaxed);
    }

    /// Take `cell`'s socket out of the port: its value is dropped. Its operation's packet is still
    /// told to have landed, which the drop's end of it waits for, until [`Self::let_go`].
    fn release(&self, cell: &Cell) {
        let _state = self.state.lock();
        cell.held.store(false, Ordering::Relaxed);
        cell.ready.store(false, Ordering::Relaxed);
    }

    /// Forget all of `cell`'s socket, whose drop has ended what stood, before its handle is closed.
    fn let_go(&self, cell: &Cell) {
        let _state = self.state.lock();
        cell.unskipped.store(false, Ordering::Relaxed);
        cell.landed.store(false, Ordering::Relaxed);
    }

    /// Forget that `cell`'s last operation landed, as the next is posted.
    fn unland(&self, cell: &Cell) {
        let _state = self.state.lock();
        cell.landed.store(false, Ordering::Relaxed);
    }

    /// Associate `socket`, one of this module's, with the port, once: whether the port holds it.
    /// A socket another port holds, one this module did not make and one the system refused are
    /// not held. Its first read since is made with the socket held, so the wait answers it at once.
    pub(crate) fn hold(self: &Arc<Self>, socket: usize) -> bool {
        self.hold_with(socket, true)
    }

    /// [`Self::hold`], giving the socket the skip of a completion in place where `skip` and its
    /// providers allow. All of it is written with the table's lock held, which a dequeue takes to
    /// read a cell, so a packet is never read against half of it.
    fn hold_with(self: &Arc<Self>, socket: usize, skip: bool) -> bool {
        let sockets = SOCKETS.lock();
        let Some(cell) = sockets.find(socket).cloned() else {
            return false;
        };
        if let Some(port) = cell.port.get() {
            return Arc::ptr_eq(port, self);
        }
        if cell.refused.load(Ordering::Relaxed) {
            return false;
        }
        let Ok(in_place) = self.port.associate(socket, socket, cell.protocol, skip) else {
            cell.refused.store(true, Ordering::Relaxed);
            return false;
        };
        let skips = in_place == InPlace::Skipped;
        cell.skips.store(skips, Ordering::Relaxed);
        cell.port.get_or_init(|| Arc::clone(self));
        cell.held.store(true, Ordering::Relaxed);
        if !skips {
            cell.unskipped.store(true, Ordering::Relaxed);
        }
        drop(sockets);
        self.mark(&cell);
        true
    }

    /// Run `f` over what the port knows, with its lock held.
    pub(crate) fn with_state<R>(&self, f: impl FnOnce(&mut Ready) -> R) -> R {
        f(&mut self.state.lock())
    }

    /// Wait up to `timeout_ms` for `found` to answer yes of what the port knows: at once when it
    /// does already. The thread dequeues the port while no other does, and sleeps on the port's
    /// condition while one does, so each completion is marked on its cell by whichever thread took
    /// it. A wait of no time still takes what is queued. The time is read on the performance
    /// counter, as the session's timers are, and the system's timer may end a dequeue before it has
    /// passed there, by part of a tick: the wait then dequeues again for what is left, so a wait
    /// that found nothing has lasted the time it was asked for on the clock the session reads.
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
            self.mark_taken(&mut state, taken);
            self.turn.notify_all();
        }
    }

    /// Mark what was taken off the port, with its lock held: the wake, and each packet on the cell
    /// of the socket its key names, a mark only while no read has looked at the socket since it was
    /// posted. A key no socket of the port's names is one whose socket went after its operation was
    /// cancelled: nothing reads it.
    fn mark_taken(&self, state: &mut Ready, taken: &[OVERLAPPED_ENTRY]) {
        let sockets = SOCKETS.lock();
        for entry in taken {
            let key = entry.lpCompletionKey;
            if key == WAKE_KEY {
                self.wake_posted.store(false, Ordering::Release);
                state.wake = true;
                continue;
            }
            let Some(cell) = sockets.find(key).filter(|cell| cell.on(self)) else {
                continue;
            };
            // A packet that names an operation, not a mark.
            let operation = !entry.lpOverlapped.is_null();
            let tells = operation || cell.marked.swap(false, Ordering::Relaxed);
            if tells && cell.held.load(Ordering::Relaxed) {
                cell.ready.store(true, Ordering::Relaxed);
            }
            if operation && cell.unskipped.load(Ordering::Relaxed) {
                cell.landed.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// Move `socket`, held by its session's port, to the owner's port `to`, or back to its session's
/// for `None`: whether its completions go there from now on; with `leaving`, only where the socket
/// is on that port now, so a set lets go of none another set took from it. Its caller holds what
/// reads the socket (the face's read slot), so no read of it runs beside the move. What stands on
/// it is ended first, on the port it leaves: a receive that completed keeps its bytes, and the
/// landing of its packet, as the completed receive the next read takes; an armed receive of no
/// bytes is ended, and the next read arms it again. A socket stuck, a listener's, one no session's
/// port holds or one the system refuses to move stays where it is, `false`.
#[cfg(feature = "owner-ports")]
fn move_socket(socket: usize, to: Option<&'static Port>, leaving: Option<&Port>) -> bool {
    let Some(cell) = SOCKETS.lock().find(socket).cloned() else {
        return false;
    };
    let _moving = cell.moving.lock();
    let (Some(home), Some(from)) = (cell.port.get(), cell.port()) else {
        return false;
    };
    if leaving.is_some_and(|leaving| !core::ptr::eq(from, leaving)) {
        return false;
    }
    let target: &Port = match to {
        Some(owner) => owner,
        None => home,
    };
    if core::ptr::eq(from, target) {
        return true;
    }
    if cell.stuck.load(Ordering::Relaxed) {
        return false;
    }
    match cell.standing.load(Ordering::Relaxed) {
        IDLE => {}
        READ => {
            if !cell.done() {
                cell.cancel();
                if !cell.settle(SETTLE_MS) {
                    cell.stuck.store(true, Ordering::Relaxed);
                    return false;
                }
            }
            if cell.result() == Err(ws::WSA_OPERATION_ABORTED) {
                cell.standing.store(IDLE, Ordering::Relaxed);
            }
        }
        ARM => {
            if !cell.end_standing() {
                return false;
            }
        }
        // A listener's accept: no thread of the team owns a port.
        _ => return false,
    }
    if target.port.take_over(cell.socket, socket).is_err() {
        // What stood was ended: the next wait on the port it stays on looks at it again.
        from.mark(&cell);
        return false;
    }
    let away = match to {
        None => core::ptr::null_mut(),
        Some(_) => core::ptr::from_ref(target).cast_mut(),
    };
    // What the cell knows of its port (held, landed, the skip) goes with it. A dequeue reads a
    // cell's port with the table's lock held, so none of the port it leaves marks it once moved.
    {
        let _sockets = SOCKETS.lock();
        cell.ready.store(false, Ordering::Relaxed);
        cell.away.store(away, Ordering::Release);
    }
    // Its first read on the new port is made at once, which posts what stands there next.
    target.mark(&cell);
    true
}

/// The readiness set of a thread of the process's pool that owns faces (`LinkWaits::ready_set`):
/// a port of [`OWNERS`], which each held face's socket is moved to from wherever it is as it is
/// held, whatever its session, and back to its session's port as it is let go of. Its wait is that
/// port's dequeue, and what it answers stays ready until the socket's read finds its receive
/// standing, so readiness is level as on a session's port. A link that asks for room bounds the
/// wait at a look, as a session's wait bounds one.
#[cfg(feature = "owner-ports")]
pub(crate) struct OwnerSet {
    /// This set's port, one of [`OWNERS`].
    port: &'static Port,
    /// The place of [`Self::port`] among [`OWNERS`].
    place: usize,
    /// The sockets held, each with the key its owner names it by and whether its room is waited
    /// on as well.
    held: wz_host_sync::Mutex<BTreeMap<usize, (usize, bool)>>,
}

#[cfg(feature = "owner-ports")]
impl OwnerSet {
    /// A set over a place of [`OWNERS`] no other set holds, its port made the first time the
    /// place is taken. `None` where this host does not move a socket between ports
    /// (`completion::moves_sockets`), every place is held, or the system makes no port.
    pub(crate) fn made() -> Option<Self> {
        if !super::completion::moves_sockets() {
            return None;
        }
        let place = OWNERS_TAKEN
            .iter()
            .position(|taken| !taken.swap(true, Ordering::AcqRel))?;
        let port = OWNERS.get(place).and_then(|owner| match owner.get() {
            Some(port) => Some(port),
            None => Port::made().map(|port| owner.get_or_init(|| port)),
        });
        let Some(port) = port else {
            if let Some(taken) = OWNERS_TAKEN.get(place) {
                taken.store(false, Ordering::Release);
            }
            return None;
        };
        Some(Self {
            port,
            place,
            held: wz_host_sync::Mutex::new(BTreeMap::new()),
        })
    }
}

#[cfg(feature = "owner-ports")]
impl wz_runtime_coop::session_drive::ReadySet for OwnerSet {
    fn hold(&self, on: wz_runtime_coop::session_drive::WaitOn, key: usize, room: bool) -> bool {
        let wz_runtime_coop::session_drive::WaitOn::Socket(socket) = on else {
            return false;
        };
        if let Some(held) = self.held.lock().get_mut(&socket) {
            *held = (key, room);
            return true;
        }
        // Moved with the set's own lock let go: the move may wait for what stands to end.
        if !move_socket(socket, Some(self.port), None) {
            return false;
        }
        self.held.lock().insert(socket, (key, room));
        true
    }

    fn let_go(&self, on: wz_runtime_coop::session_drive::WaitOn) {
        let wz_runtime_coop::session_drive::WaitOn::Socket(socket) = on else {
            return;
        };
        // Back only from this set's port: a set that took it from a stuck owner holds it now.
        if self.held.lock().remove(&socket).is_some() {
            move_socket(socket, None, Some(self.port));
        }
    }

    fn wake(&self) {
        self.port.post_wake();
    }

    fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
        let port = self.port;
        // Room is not a completion the port is told of.
        let look = self.held.lock().values().any(|&(_, room)| room);
        let timeout_ms = if look { timeout_ms.min(1) } else { timeout_ms };
        port.wait_for(timeout_ms, |state| {
            port.ready(state, WAKE_KEY)
                || self
                    .held
                    .lock()
                    .keys()
                    .any(|&socket| port.ready(state, socket))
        });
        port.with_state(|state| {
            state.take_wake();
            let held = self.held.lock();
            let mut found = 0;
            for (&socket, &(key, room)) in held.iter() {
                let Some(place) = keys.get_mut(found) else {
                    break;
                };
                if port.ready(state, socket) || (room && super::poll_writable(socket, 0)) {
                    *place = key;
                    found += 1;
                }
            }
            found
        })
    }
}

// What the set still holds goes back to its session's port before the set's place is another's,
// so a face given to a thread that ended before it took it is read where its seat waits.
#[cfg(feature = "owner-ports")]
impl Drop for OwnerSet {
    fn drop(&mut self) {
        let held = core::mem::take(&mut *self.held.lock());
        for socket in held.into_keys() {
            move_socket(socket, None, Some(self.port));
        }
        if let Some(taken) = OWNERS_TAKEN.get(self.place) {
            taken.store(false, Ordering::Release);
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv4Addr;
    use std::time::{Duration, Instant};

    /// A datagram socket bound to the loopback, its standing side, and a port that holds it.
    fn held_datagram_socket() -> (Arc<Port>, Posted, ws::SOCKET) {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let socket = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a socket");
        let local = RawAddr::of(at);
        // SAFETY: `local` is a live socket address of the length passed.
        assert_eq!(unsafe { ws::bind(socket, local.as_ptr(), local.size()) }, 0);
        let posted = Posted::datagram(socket);
        let port = Port::made().expect("a port");
        assert!(port.hold(socket), "the port holds the socket");
        (port, posted, socket)
    }

    /// A settle of a receive nothing completes ends at its bound and says so, and once the
    /// receive is cancelled it settles, with no other thread dequeuing the port. CONTROL: the
    /// receive stands. Turned red by a settle with no bound (the first never returns), or one that
    /// looks at the status without dequeuing the port (the second runs out its bound).
    #[test]
    fn a_settle_ends_at_its_bound_and_a_cancelled_receive_settles() {
        let (_port, posted, socket) = held_datagram_socket();
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is settled before the test ends.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(None)), "CONTROL");
        let started = Instant::now();
        assert!(!posted.0.settle(50), "nothing completes the receive");
        assert!(
            started.elapsed() >= Duration::from_millis(40),
            "it waited its bound"
        );
        posted.0.cancel();
        let started = Instant::now();
        assert!(posted.0.settle(SETTLE_MS), "the cancelled receive settles");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(posted.end(), "nothing is left standing");
        close(socket);
    }

    /// A socket left stuck fails its read, posts nothing, and stays ready so the link reads the
    /// failure. Turned red by a read of a stuck socket that looks at or posts its receive again
    /// (`Ok(None)`), or one that forgets the socket's key.
    #[test]
    fn a_stuck_socket_fails_its_read_and_stays_ready() {
        let (port, posted, socket) = held_datagram_socket();
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is settled before the test ends.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(None)), "CONTROL");
        posted.0.stuck.store(true, Ordering::Relaxed);
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(&mut buf) },
            Some(Err(ws::WSAETIMEDOUT))
        );
        assert!(
            port.with_state(|state| port.ready(state, socket)),
            "ready, so the wait after answers"
        );
        posted.0.stuck.store(false, Ordering::Relaxed);
        assert!(posted.end(), "a receive cancelled in time is ended");
        close(socket);
    }

    /// An abandoned socket's handle is closed, which ends its receive, and its cell is kept, so
    /// the status the dequeue writes lands in a live structure. Turned red by an abandon that
    /// leaves the handle open (the receive never completes) or keeps nothing of the cell (one
    /// count fewer).
    #[test]
    fn an_abandoned_socket_is_closed_and_its_cell_kept() {
        let (port, posted, socket) = held_datagram_socket();
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which completes before the test ends.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(None)), "CONTROL");
        port.release(&posted.0);
        SOCKETS.lock().remove(socket);
        let cell = Arc::clone(&posted.0);
        posted.abandon();
        assert_eq!(Arc::strong_count(&cell), 3, "the cell is kept for good");
        port.wait_for(5_000, |_| cell.completed());
        assert!(cell.completed(), "closing the handle ended the receive");
    }
    /// On a socket not given the skip of a completion in place, a receive that completes in the
    /// call that posts it stands until its packet is dequeued: the read before a wait answers
    /// nothing, the wait answers the socket, and the read after it takes the datagram from the
    /// buffer. CONTROL: the datagram is queued before the post. Turned red by a completion in place
    /// read at once on such a socket (the first read answers the datagram while its packet is
    /// still queued, and the next post reuses the structure under it).
    #[test]
    fn a_completion_in_place_without_the_skip_stands_until_its_packet_is_dequeued() {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let socket = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a socket");
        let local = RawAddr::of(at);
        // SAFETY: `local` is a live socket address of the length passed.
        assert_eq!(unsafe { ws::bind(socket, local.as_ptr(), local.size()) }, 0);
        let bound = super::super::name_of(socket, ws::getsockname).expect("its address");
        let posted = Posted::datagram(socket);
        let port = Port::made().expect("a port");
        assert!(port.hold_with(socket, false), "held, with no skip");
        assert!(!posted.0.skips.load(Ordering::Relaxed));
        port.wait_for(0, |state| port.ready(state, socket));
        let sender = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a sender");
        let to = RawAddr::of(bound);
        // SAFETY: the bytes and `to` are live for the call, lengths match.
        let sent = unsafe { ws::sendto(sender, b"one".as_ptr(), 3, 0, to.as_ptr(), to.size()) };
        assert_eq!(sent, 3);
        assert!(
            super::super::poll_readable(socket, 5_000),
            "CONTROL: the datagram is queued"
        );
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(
            unsafe { posted.read(&mut buf) },
            Some(Ok(None)),
            "it stands until its packet"
        );
        port.wait_for(5_000, |state| port.ready(state, socket));
        assert!(posted.0.landed.load(Ordering::Relaxed));
        // SAFETY: as above.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(Some(3))));
        assert_eq!(buf.get(..3), Some(&b"one"[..]));
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(&mut buf) },
            Some(Ok(None)),
            "posted again"
        );
        assert!(
            !posted.0.landed.load(Ordering::Relaxed),
            "the new receive has not landed"
        );
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
        close(sender);
    }

    /// A mark the port gives back after the socket's read found its receive standing readies
    /// nothing, where one given back before any read readies the socket, as its first read is
    /// asked for. CONTROL: the hold's mark, dequeued before a read, readies it. Turned red by a
    /// dequeued mark that readies its socket whatever read came since (`Cell::marked` not asked
    /// in `Port::mark_taken`), which answers a wait for a socket with nothing to read.
    #[test]
    fn a_mark_its_read_answered_first_readies_nothing() {
        let (port, posted, socket) = held_datagram_socket();
        port.wait_for(1_000, |state| port.ready(state, socket));
        assert!(
            port.with_state(|state| port.ready(state, socket)),
            "CONTROL: the hold's mark"
        );
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(None)));
        port.mark(&posted.0);
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(&mut buf) },
            Some(Ok(None)),
            "the receive still stands"
        );
        port.wait_for(50, |state| port.ready(state, socket));
        assert!(
            !port.with_state(|state| port.ready(state, socket)),
            "the mark its read answered tells of nothing"
        );
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
    }

    /// A datagram socket bound to the loopback, held by a session's port: the port, the socket's
    /// standing side, the socket and the address it is bound to, and an owner's set.
    #[cfg(feature = "owner-ports")]
    fn session_with_a_set() -> (Arc<Port>, Posted, ws::SOCKET, SocketAddr, OwnerSet) {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let socket = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a socket");
        let local = RawAddr::of(at);
        // SAFETY: `local` is a live socket address of the length passed.
        assert_eq!(unsafe { ws::bind(socket, local.as_ptr(), local.size()) }, 0);
        let bound = super::super::name_of(socket, ws::getsockname).expect("its address");
        let posted = Posted::datagram(socket);
        let port = Port::made().expect("a port");
        assert!(port.hold(socket), "the session's port holds the socket");
        let set = OwnerSet::made().expect("this host moves sockets between ports");
        (port, posted, socket, bound, set)
    }

    /// Send one datagram to `to` from a socket made for it, closed after.
    #[cfg(feature = "owner-ports")]
    fn send_to(to: SocketAddr) {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let sender = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a sender");
        let dest = RawAddr::of(to);
        // SAFETY: the bytes and `dest` are live for the call, lengths match.
        let sent = unsafe { ws::sendto(sender, b"one".as_ptr(), 3, 0, dest.as_ptr(), dest.size()) };
        assert_eq!(sent, 3);
        close(sender);
    }

    /// Whether the session's port's wait over `socket` finds it ready within `timeout_ms`.
    #[cfg(feature = "owner-ports")]
    fn session_finds(port: &Port, socket: ws::SOCKET, timeout_ms: u32) -> bool {
        port.wait_for(timeout_ms, |state| port.ready(state, socket));
        port.with_state(|state| port.ready(state, socket))
    }

    /// A socket the set holds answers the set's wait under the owner's key, its datagram read into
    /// the buffer, and the session's port no longer holds it. CONTROL: the session's port held it
    /// before. Turned red by a hold that leaves the socket on the session's port
    /// (`Port::move_socket` left out), whose completion the set's wait never takes.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_held_socket_answers_the_sets_wait_and_not_the_sessions() {
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};
        let (port, posted, socket, bound, set) = session_with_a_set();
        assert!(port.holds(socket), "CONTROL: the session's port holds it");
        assert!(
            set.hold(WaitOn::Socket(socket), 41, false),
            "the set holds it"
        );
        assert!(!port.holds(socket));
        let mut keys = [0usize; 4];
        // The move marks the socket, so the owner's first read is made at once.
        assert_eq!(set.wait(&mut keys, 1_000), 1);
        assert_eq!(keys.first(), Some(&41));
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(
            unsafe { posted.read(&mut buf) },
            Some(Ok(None)),
            "posted on the set's port"
        );
        send_to(bound);
        assert_eq!(
            set.wait(&mut keys, 5_000),
            1,
            "the set's wait takes the completion"
        );
        assert_eq!(keys.first(), Some(&41));
        // SAFETY: as above.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(Some(3))));
        assert_eq!(buf.get(..3), Some(&b"one"[..]));
        assert!(!session_finds(&port, socket, 50), "not the session's");
        set.let_go(WaitOn::Socket(socket));
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
    }

    /// A receive that completed on the session's port before the move keeps its bytes: the owner's
    /// first read after the move takes the datagram whole. CONTROL: the datagram was queued and the
    /// receive posted before the hold. Turned red by a move that ends what stands as a drop does
    /// (`Cell::end_standing`), which drops the completed receive with its bytes.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_receive_that_completed_before_the_move_keeps_its_bytes() {
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};
        let (port, posted, socket, bound, set) = session_with_a_set();
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(
            unsafe { posted.read(&mut buf) },
            Some(Ok(None)),
            "CONTROL: it stands"
        );
        send_to(bound);
        assert!(session_finds(&port, socket, 5_000), "CONTROL: it completed");
        assert!(set.hold(WaitOn::Socket(socket), 5, false));
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(&mut buf) },
            Some(Ok(Some(3))),
            "the completed receive is read after the move"
        );
        assert_eq!(buf.get(..3), Some(&b"one"[..]));
        set.let_go(WaitOn::Socket(socket));
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
    }

    /// A socket let go of answers the session's port again, and the set's wait no longer: the
    /// datagram after the let-go completes on the session's port. CONTROL: the set held it.
    /// Turned red by a let-go that leaves the socket on the set's port, where the seat never
    /// waits.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_let_go_socket_answers_the_sessions_wait_again() {
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};
        let (port, posted, socket, bound, set) = session_with_a_set();
        assert!(set.hold(WaitOn::Socket(socket), 5, false), "CONTROL: held");
        set.let_go(WaitOn::Socket(socket));
        assert!(port.holds(socket));
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(None)));
        send_to(bound);
        assert!(
            session_finds(&port, socket, 5_000),
            "the session's port takes it"
        );
        let mut keys = [0usize; 4];
        assert_eq!(set.wait(&mut keys, 50), 0, "not the set's");
        // SAFETY: as above.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(Some(3))));
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
    }

    /// One set holds the sockets of two sessions, each moved from its own session's port, and lets
    /// each go back to its own: an owner of the process's pool waits on faces of any session.
    /// CONTROL: each session's port held its socket. Turned red by a move that takes the set's
    /// session for the socket's (a set made of one session's port, refusing another's socket), or a
    /// let-go that sends a socket to a port not its session's.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn one_set_holds_the_sockets_of_two_sessions() {
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};
        let (first, first_posted, first_socket, first_at, set) = session_with_a_set();
        let (second, second_posted, second_socket, second_at, other) = session_with_a_set();
        drop(other);
        assert!(
            second.holds(second_socket),
            "CONTROL: the second session's port holds its socket"
        );
        assert!(set.hold(WaitOn::Socket(first_socket), 1, false));
        assert!(
            set.hold(WaitOn::Socket(second_socket), 2, false),
            "a socket of another session"
        );
        let mut buf = [0u8; 16];
        let mut other_buf = [0u8; 16];
        // SAFETY: the buffers outlive the receives, which are ended before the test ends.
        unsafe {
            assert_eq!(first_posted.read(&mut buf), Some(Ok(None)));
            assert_eq!(second_posted.read(&mut other_buf), Some(Ok(None)));
        }
        send_to(second_at);
        let mut keys = [0usize; 4];
        assert_eq!(set.wait(&mut keys, 5_000), 1, "the set's wait takes it");
        assert_eq!(keys.first(), Some(&2));
        set.let_go(WaitOn::Socket(first_socket));
        set.let_go(WaitOn::Socket(second_socket));
        assert!(first.holds(first_socket));
        assert!(
            second.holds(second_socket),
            "back on its own session's port"
        );
        assert!(!first.holds(second_socket));
        send_to(first_at);
        assert!(session_finds(&first, first_socket, 5_000));
        assert!(first_posted.end(), "the first receive is ended in time");
        assert!(second_posted.end(), "the second receive is ended in time");
        close(first_socket);
        close(second_socket);
    }

    /// A socket one set took from another stays on the taker's port when the set it left lets go
    /// of it, as the pool takes a face from a stuck owner: the taker holds it first, the stuck
    /// owner's set lets go after. CONTROL: the first set held it. Turned red by a let-go that
    /// moves the socket back to its session's port from wherever it is (`move_socket`'s
    /// `leaving`), which takes it from the owner that holds it now.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_socket_another_set_took_stays_with_the_taker() {
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};
        let (port, posted, socket, bound, stuck) = session_with_a_set();
        let taker = OwnerSet::made().expect("a second place");
        assert!(
            stuck.hold(WaitOn::Socket(socket), 3, false),
            "CONTROL: held"
        );
        assert!(taker.hold(WaitOn::Socket(socket), 4, false), "taken over");
        stuck.let_go(WaitOn::Socket(socket));
        assert!(!port.holds(socket));
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(unsafe { posted.read(&mut buf) }, Some(Ok(None)));
        send_to(bound);
        let mut keys = [0usize; 4];
        assert_eq!(taker.wait(&mut keys, 5_000), 1, "the taker's wait takes it");
        assert_eq!(keys.first(), Some(&4));
        assert_eq!(stuck.wait(&mut keys, 50), 0, "not the stuck owner's");
        assert!(!session_finds(&port, socket, 50), "not the session's");
        drop(taker);
        assert!(
            port.holds(socket),
            "the taker's drop sends it back to its session's port"
        );
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
    }

    /// A set's wake ends its own wait at once and answers no key, and not the session's wait.
    /// Turned red by a wake posted to the session's port, which leaves the set's wait to its
    /// bound.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_sets_wake_ends_its_wait_and_not_the_sessions() {
        use wz_runtime_coop::session_drive::ReadySet;
        let (port, posted, socket, _bound, set) = session_with_a_set();
        set.wake();
        let mut keys = [0usize; 4];
        let started = Instant::now();
        assert_eq!(set.wait(&mut keys, 10_000), 0, "a wake answers no key");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the wake ended it"
        );
        port.wait_for(50, |state| port.ready(state, WAKE_KEY));
        assert!(
            !port.with_state(|state| port.ready(state, WAKE_KEY)),
            "the session's wait is not woken"
        );
        assert!(posted.end());
        close(socket);
    }

    /// A cell of the kept ones for each socket taken, none past them, each back spare as its
    /// socket's value goes, and those past what the sessions keep freed as they come back; the
    /// sockets of kept cells take the room kept for them among the handles. Turned red by a take
    /// that makes a cell where one is kept, a kept socket that grows the table, a give-back that
    /// drops a cell still kept or keeps one past what is kept, or one that writes a cell held
    /// elsewhere.
    #[test]
    fn kept_cells_are_taken_given_back_and_freed_past_what_is_kept() {
        let mut sockets = Sockets::new();
        sockets.keep(2);
        assert_eq!((sockets.made, sockets.spare.len(), sockets.owed), (2, 2, 2));
        let room = sockets.by_handle.capacity();
        assert!(room >= 2, "room among the handles for each kept cell");
        assert!(sockets.spare.capacity() >= 2);
        let fresh = |socket: usize| Cell::new(socket, ws::IPPROTO_TCP, None, false);
        let Ok(first) = sockets.take(fresh(11)) else {
            panic!("a kept cell");
        };
        assert!(first.kept);
        assert_eq!(first.socket, 11);
        sockets.insert(11, Arc::clone(&first));
        let Ok(second) = sockets.take(fresh(7)) else {
            panic!("the second kept cell");
        };
        sockets.insert(7, Arc::clone(&second));
        assert!(sockets.take(fresh(9)).is_err(), "none past what is kept");
        assert_eq!(sockets.by_handle.capacity(), room, "the table did not grow");
        assert_eq!(sockets.owed, 0);
        let handles: Vec<usize> = sockets
            .by_handle
            .iter()
            .map(|(handle, _)| *handle)
            .collect();
        assert_eq!(handles, [7, 11], "in the order of the handles");
        assert!(sockets
            .find(11)
            .is_some_and(|cell| Arc::ptr_eq(cell, &first)));
        assert!(sockets.find(9).is_none());

        sockets.remove(11);
        sockets.give_back(first);
        assert_eq!((sockets.made, sockets.spare.len(), sockets.owed), (2, 1, 1));
        assert!(
            sockets
                .spare
                .first()
                .is_some_and(|cell| cell.kept && cell.port.get().is_none()),
            "spare again, cleared"
        );

        sockets.remove(7);
        let elsewhere = Arc::clone(&second);
        sockets.give_back(second);
        assert_eq!(
            sockets.spare.len(),
            1,
            "a cell held elsewhere is not given back"
        );
        sockets.lose();
        drop(elsewhere);

        sockets.keep_fewer(2);
        assert_eq!((sockets.made, sockets.spare.len(), sockets.owed), (0, 0, 0));
    }

    /// A socket made while no cell is kept takes one of the heap, and its own room among the
    /// handles, past the room kept for the kept cells out. Turned red by an insert that takes the
    /// room owed to a kept cell.
    #[test]
    fn a_socket_with_no_kept_cell_takes_room_of_its_own() {
        let mut sockets = Sockets::new();
        sockets.keep(1);
        sockets.insert(3, Arc::new(Cell::new(3, ws::IPPROTO_UDP, None, false)));
        assert_eq!(sockets.owed, 1, "the kept cell's room is still owed");
        assert!(sockets.by_handle.capacity() >= sockets.by_handle.len() + sockets.owed);
        sockets.remove(3);
        assert_eq!(sockets.owed, 1);
        sockets.keep_fewer(1);
        assert_eq!((sockets.made, sockets.owed), (0, 0));
    }
}
