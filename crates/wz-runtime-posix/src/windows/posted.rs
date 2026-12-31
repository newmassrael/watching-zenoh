// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The overlapped operation each socket of this module keeps standing while a session's waits hold
//! it, the slot it keeps it in, and the completion port those waits dequeue
//! (docs/size/win-budget/win-io-structure.md sections 1 and 4).
//!
//! A session's waits keep, as the session opens, a slot for each handle its links may hold at once
//! ([`Port::keep_slots`], `LinkWaits::hold_links`): a run of slots ([`Run`]) made then on pages of
//! its own, or one a closed session left, which is never given back, so nothing of the heap is
//! taken after the open and a slot's memory stands for as long as the process. A socket takes a
//! slot of its session's run as the port associates it, once: when the session places its link
//! (`LinkWaits::attach`), or when a wait first names it (a listener, a group's joined socket). The
//! slot holds what the system writes while an operation stands (the `OVERLAPPED`, the flags, a
//! datagram's source, an `AcceptEx`'s addresses), and the completion key the socket is associated
//! under is the slot's address and its generation ([`Slot::key`]). From then on the socket keeps
//! one overlapped operation standing ([`Posted`]): a receive into the buffer its link owns
//! ([`Posted::read`]), a listener's `AcceptEx` ([`Posted::accept`]), or, for a reader that reads
//! in the call (a secure channel over the stream, a port's pump), a receive of no bytes that
//! completes once input is queued ([`Posted::read_in_call`]). The wait over a session's links is
//! a dequeue of the port ([`Port::wait_for`]): the slot of each completion is marked ready and
//! stays so until the socket's next read finds its operation still standing, so readiness is level,
//! as a poll's is, and a completion taken before its read lost nothing. A socket no session waits on
//! takes no slot and posts nothing: its reads are made in the call, and its own loop waits in
//! `WSAPoll`.
//!
//! A slot goes back to its run's free slots only once every packet that names it has been
//! dequeued ([`Slot::owed`]): each operation posted that completes to the port and each mark
//! posted is owed until a dequeue takes its packet, the socket's drop included, and a socket whose
//! cancelled operation never completes keeps its slot for good. So no packet of a socket that went
//! is ever read against the socket that takes its slot after (design 4.1); the generation in the key
//! is the second guard, a packet whose generation is not its slot's is dropped unread.
//!
//! With `owner-ports` each thread of the process's pool that owns faces waits on a port of its
//! own ([`OwnerSet`], its readiness set), whatever the sessions of the faces it holds: a face's
//! socket is moved from its session's port onto its owner's as the face is given, from one owner's to
//! another's as a face is taken from a stuck owner, and back to its session's as the face leaves,
//! with nothing standing on it at any move and under the same key, so each owned message is one
//! dequeue of its owner's port (docs/size/win-budget/win-io-structure.md section 4.5). The system
//! moves no socket whose operation stands, and a send of a live link is never cancelled, so a face
//! let go of while a send of its socket stands returns once that send ended: meanwhile the socket
//! posts nothing, its reads and writes are made in the call and its session's waits look at it
//! ([`begin_return`]).
//!
//! One thread dequeues a port at a time. Another thread's wait on it (a send that waits for a
//! face's input with nothing held) sleeps on the port's condition until the dequeuing thread has put
//! what it took on its slots, and dequeues itself once that thread is done, so no completion one
//! thread takes is lost to the other.

use core::cell::UnsafeCell;
use core::mem::{size_of, ManuallyDrop, MaybeUninit};
use core::net::SocketAddr;
use core::ptr::{self, NonNull};
use core::sync::atomic::{
    AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU8, AtomicUsize, Ordering,
};

use windows_sys::Win32::Foundation::{HANDLE, STATUS_PENDING};
use windows_sys::Win32::Networking::WinSock as ws;
use windows_sys::Win32::System::IO::{CancelIoEx, OVERLAPPED, OVERLAPPED_ENTRY};
use wz_runtime_coop::kept::{HeldWake, Shared};
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::session_drive::LinksRefused;

#[cfg(test)]
use super::close;
use super::completion::{CompletionPort, InPlace, BELL_KEY, WAKE_KEY};
use super::{close_as, last_error, open_socket, thread_id, RawAddr};
use crate::windows_marks::{self, MARKED};
use crate::windows_packets::{leaves_packet, IO_PENDING};

const _: () = assert!(IO_PENDING == ws::WSA_IO_PENDING);

/// Nothing standing.
const IDLE: u8 = 0;
/// A receive into the link's buffer.
const READ: u8 = 1;
/// A receive of no bytes, which completes once input is queued.
const ARM: u8 = 2;
/// An `AcceptEx` of a listener.
const ACCEPT: u8 = 3;
/// A stream's send from its link's ring (`Slot::sending`).
const SEND: u8 = 4;

/// The status of an operation that has not completed, which a post writes first, as `ReadFile`
/// does, so a look at the structure before the system wrote it reads it standing.
const PENDING: usize = STATUS_PENDING as usize;

/// How long ending an operation waits for it to complete once cancelled. A cancel completes at
/// once; one that has not by then leaves the socket stuck (`Slot::stuck`) rather than the caller
/// waiting on it for ever.
const SETTLE_MS: u32 = 5_000;

/// How many completions one dequeue takes: a batch, not a bound on the sockets a port holds; more
/// stay queued for the next.
const DEQUEUED: usize = 64;

/// The bits of a completion key below its slot's address: the slot's generation, moved on each
/// time the slot is taken by a socket.
const GENERATION_BITS: u32 = 8;

/// The generation's bits of a key.
const GENERATION: usize = (1 << GENERATION_BITS) - 1;

// A slot lies on a boundary of the generation's bits, so its address leaves them clear, and no key
// is the wake's, all of whose bits are set.
const _: () = assert!(core::mem::align_of::<Slot>() == 1 << GENERATION_BITS);
const _: () = assert!(size_of::<Slot>().is_multiple_of(1 << GENERATION_BITS));

// A run's slots start on a page, so each lies on the slot's alignment, and the run's head after
// them on its own.
const _: () = assert!(wz_host_sync::pages::ALIGN.is_multiple_of(core::mem::align_of::<Slot>()));
const _: () = assert!(size_of::<Slot>().is_multiple_of(core::mem::align_of::<Run>()));

/// The owners' ports the process keeps ([`OWNERS`]): the process's pool of owners and those a test
/// makes beside it. A set asked past them is not made, and the face it was asked for stays with its
/// session's seat.
#[cfg(feature = "owner-ports")]
const OWNER_PORTS: usize = 64;

/// The owners' ports, each made the first time a set takes its place and kept until the image is
/// unloaded ([`let_go_of_ports`]), so a socket moved to one never names a port that went, whichever set holds the place now.
#[cfg(feature = "owner-ports")]
static OWNERS: [wz_host_sync::OnceLock<HeldPort>; OWNER_PORTS] =
    [const { wz_host_sync::OnceLock::new() }; OWNER_PORTS];

/// Whether a set holds each of [`OWNERS`] now.
#[cfg(feature = "owner-ports")]
static OWNERS_TAKEN: [AtomicBool; OWNER_PORTS] = [const { AtomicBool::new(false) }; OWNER_PORTS];

/// The slots each of [`OWNERS`]' sets holds, linked through the slots themselves
/// ([`Slot::owner_next`]).
#[cfg(feature = "owner-ports")]
static OWNER_HELD: [wz_host_sync::Mutex<Chain>; OWNER_PORTS] =
    [const { wz_host_sync::Mutex::new(Chain::EMPTY) }; OWNER_PORTS];

/// The owner place of a slot no set holds.
#[cfg(feature = "owner-ports")]
const NO_OWNER: usize = usize::MAX;

/// The room `AcceptEx` writes each of its two addresses into: the largest address and the sixteen
/// bytes the call asks for beyond it.
const ACCEPT_NAME: usize = size_of::<ws::SOCKADDR_STORAGE>() + 16;

/// Every run made, linked through [`Run::next_made`]: a socket held is found by its handle among
/// their slots ([`find`]), so the process keeps this one word of the sockets the sessions hold and
/// each session's run, made at its open and sized by its links, holds the rest. Null until the
/// first run is made.
static RUNS: AtomicPtr<Run> = AtomicPtr::new(ptr::null_mut());

/// The lock of the slots' sockets ([`Slot::socket`]), of each run's free slots and of the runs
/// no session holds ([`Vacant`]). A port's lock may be held while this one is taken, and never
/// the other way round.
static SLOTS: wz_host_sync::Mutex<Vacant> = wz_host_sync::Mutex::new(Vacant { first: ptr::null() });

/// The runs of slots no session holds, each left by a session that closed, kept for the next
/// open: linked through [`Run::next_vacant`].
struct Vacant {
    first: *const Run,
}

// SAFETY: a run is never given back, and the list is read and written only with `SLOTS`' lock held.
unsafe impl Send for Vacant {}

/// A list of slots linked through their owner links, the slots an owner's set holds.
#[cfg(feature = "owner-ports")]
struct Chain {
    first: *const Slot,
}

#[cfg(feature = "owner-ports")]
impl Chain {
    const EMPTY: Self = Self { first: ptr::null() };
}

// SAFETY: a slot is never given back, and the list is read and written only with its lock held.
#[cfg(feature = "owner-ports")]
unsafe impl Send for Chain {}

/// The slots one session's waits keep for the handles its links may hold at once: made at an open
/// and never given back, held by one session's port at a time and kept for the next open once that
/// port went and every slot is free again.
struct Run {
    slots: &'static [Slot],
    /// The port that holds the run, null while it is vacant or its port went.
    port: AtomicPtr<Port>,
    /// The first free slot, linked through [`Slot::next_free`]. With [`SLOTS`]' lock held.
    free: AtomicPtr<Slot>,
    /// The slots a socket holds or still owes a packet of. With [`SLOTS`]' lock held.
    busy: AtomicUsize,
    /// The next vacant run. With [`SLOTS`]' lock held.
    next_vacant: AtomicPtr<Run>,
    /// The run made before it ([`RUNS`]), written once as it is made.
    next_made: AtomicPtr<Run>,
}

impl Run {
    /// A run of `count` free slots, the run's head after them, on pages of their own kept until the
    /// image is unloaded; the bytes asked for where the system maps none. Pages, not the heap: a page
    /// already lies on the slot's alignment, which the process's allocator would otherwise have to
    /// honour, past its own, at every allocation it makes.
    fn made(count: usize) -> Result<&'static Self, LinksRefused> {
        let Some(bytes) = count
            .checked_mul(size_of::<Slot>())
            .and_then(|slots| slots.checked_add(size_of::<Run>()))
        else {
            return Err(LinksRefused::NoMemory { bytes: usize::MAX });
        };
        let head_at = bytes - size_of::<Run>();
        let base = bytes
            .checked_add(wz_host_sync::pages::KEPT_NOTE)
            .and_then(wz_host_sync::pages::reserve_kept)
            .ok_or(LinksRefused::NoMemory { bytes })?;
        let first = base.as_ptr().cast::<Slot>();
        for place in 0..count {
            // SAFETY: the block holds `count` slots from its start, which lies on a page and so on
            // the slot's alignment; each is written once, here, before anything reads it.
            unsafe { first.add(place).write(Slot::free()) };
        }
        // SAFETY: the `count` slots were written above, and the block is never given back.
        let slots: &'static [Slot] = unsafe { core::slice::from_raw_parts(first, count) };
        // SAFETY: `head_at` is past the slots, on the run's alignment (a multiple of the slot's
        // size), with the run's bytes left in the block before its end.
        let head = unsafe { base.as_ptr().add(head_at) }.cast::<Run>();
        // SAFETY: as above; written once, before anything reads it.
        unsafe {
            head.write(Run {
                slots,
                port: AtomicPtr::new(ptr::null_mut()),
                free: AtomicPtr::new(ptr::null_mut()),
                busy: AtomicUsize::new(0),
                next_vacant: AtomicPtr::new(ptr::null_mut()),
                next_made: AtomicPtr::new(ptr::null_mut()),
            });
        }
        // SAFETY: written above, and never given back.
        let run: &'static Run = unsafe { &*head };
        let mut next: *const Slot = ptr::null();
        for slot in slots.iter().rev() {
            slot.run
                .store(ptr::from_ref(run).cast_mut(), Ordering::Relaxed);
            slot.next_free.store(next.cast_mut(), Ordering::Relaxed);
            next = slot;
        }
        run.free.store(next.cast_mut(), Ordering::Relaxed);
        let mut first = RUNS.load(Ordering::Relaxed);
        loop {
            run.next_made.store(first, Ordering::Relaxed);
            match RUNS.compare_exchange_weak(
                first,
                ptr::from_ref(run).cast_mut(),
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(run),
                Err(now) => first = now,
            }
        }
    }

    /// The slot of the run `socket` holds, with [`SLOTS`]' lock held.
    fn holding(&self, _slots: &Vacant, socket: usize) -> Option<&'static Slot> {
        self.slots
            .iter()
            .find(|slot| slot.socket.load(Ordering::Relaxed) == socket)
    }

    /// A free slot of the run, out of its free ones; `None` once every slot is busy.
    fn take(&self, _slots: &Vacant) -> Option<&'static Slot> {
        let first = self.free.load(Ordering::Relaxed);
        // SAFETY: a slot is never given back.
        let slot: &'static Slot = unsafe { first.as_ref() }?;
        self.free
            .store(slot.next_free.load(Ordering::Relaxed), Ordering::Relaxed);
        self.busy.fetch_add(1, Ordering::Relaxed);
        Some(slot)
    }

    /// Put `slot`, which owes nothing, back among the free ones, and the run among the vacant ones
    /// once its port went and none is busy.
    fn give_back(&'static self, vacant: &mut Vacant, slot: &'static Slot) {
        slot.next_free
            .store(self.free.load(Ordering::Relaxed), Ordering::Relaxed);
        self.free
            .store(ptr::from_ref(slot).cast_mut(), Ordering::Relaxed);
        let busy = self.busy.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
        if busy == 0 && self.port.load(Ordering::Relaxed).is_null() {
            self.vacate(vacant);
        }
    }

    /// Put the run among the vacant ones.
    fn vacate(&'static self, vacant: &mut Vacant) {
        self.next_vacant
            .store(vacant.first.cast_mut(), Ordering::Relaxed);
        vacant.first = self;
    }
}

/// Every run made.
fn runs() -> impl Iterator<Item = &'static Run> {
    let mut next = RUNS.load(Ordering::Acquire).cast_const();
    core::iter::from_fn(move || {
        // SAFETY: a run is never given back but as the image is unloaded, after which none is read.
        let run: &'static Run = unsafe { next.as_ref() }?;
        next = run.next_made.load(Ordering::Relaxed);
        Some(run)
    })
}

/// Whether a session of the process is open: its port holds a run of slots, whose standing
/// operations name the session's memory, which the system may write until they end.
pub fn any_session() -> bool {
    runs().any(|run| !run.port.load(Ordering::Acquire).is_null())
}

/// Let go of the owners' ports as the image is unloaded, each with its handles, what is still queued
/// on it paid first: whether no slot of any run owes a packet after it, so the system writes none of
/// the pages the sessions kept and they may go too (`wz_host_sync::image::let_go_of_kept_pages`).
/// Nothing here waits.
///
/// # Safety
/// The image is being unloaded, no session is open ([`any_session`]) and every owner's set was
/// dropped: nothing names a port after.
pub unsafe fn let_go_of_ports() -> bool {
    #[cfg(feature = "owner-ports")]
    for port in OWNERS.iter().filter_map(wz_host_sync::OnceLock::get) {
        // SAFETY: the count [`OWNERS`] holds of the port, let go of once: nothing reads the place
        // after (the caller's contract).
        drop(unsafe { Shared::from_raw(Shared::as_ptr(&port.0)) });
    }
    runs().all(|run| run.busy.load(Ordering::Relaxed) == 0)
}

/// A slot no socket holds.
const FREE: u8 = 0;
/// A slot a socket holds.
const TAKEN: u8 = 1;
/// A slot whose socket went, which still owes a packet: free once the last is dequeued.
const OWING: u8 = 2;

/// Of a slot's port bits ([`Slot::bits`], read and written with its port's lock held): its port
/// holds it now, from its association ([`Port::hold`]) to its drop ([`Port::release`]).
const HELD: u8 = 1;
/// A completion of its operation, or a mark, was taken off its port and not yet read: until its
/// next read finds its operation standing.
const READY: u8 = 2;
/// Its port associated it without the skip of a completion in place: until its drop has ended what
/// stands ([`Port::let_go`]).
const UNSKIPPED: u8 = 8;
/// Of a socket `UNSKIPPED`, its operation's packet was dequeued since it was posted.
const LANDED: u8 = 16;
/// Of a socket `UNSKIPPED`, its send's packet was dequeued since it was posted.
const SENT: u8 = 32;

// The marks' two bits lie beside these in the one byte.
const _: () = assert!(
    (HELD | READY | UNSKIPPED | LANDED | SENT) & (MARKED | windows_marks::QUEUED) == 0
        && MARKED & windows_marks::QUEUED == 0
);

/// Which of a slot's two operations: the one of [`Slot::op`] (a receive, an armed receive or an
/// accept) or its send ([`Slot::tx_op`]), each with its own structure and its own landing.
#[derive(Clone, Copy)]
enum Op {
    Read,
    Write,
}

/// What a post found.
enum Posting {
    /// It stands.
    Pending,
    /// It completed in the call, with this many bytes.
    InPlace(usize),
    /// It failed in the call, with this Winsock code.
    Failed(i32),
}

/// Where a datagram socket's receive writes its source, or a listener's `AcceptEx` its two
/// addresses: one socket is one or the other.
#[repr(C)]
union Names {
    from: ManuallyDrop<RawAddr>,
    accept: [u8; 2 * ACCEPT_NAME],
}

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

/// Not yet asked for a listener's `AcceptEx`.
const ACCEPT_UNASKED: u8 = 0;
/// The provider gave the listener its `AcceptEx` ([`Slot::accept_ex`]).
const ACCEPT_FOUND: u8 = 1;
/// The provider gives the listener none: it is accepted in the call and looked at by the waits.
const ACCEPT_NONE: u8 = 2;

/// The part of a socket the system writes while an operation stands, and what reaches it from a
/// session's waits: one of its session's run, kept for the process's life, so the address in a
/// completion key is always one to read.
#[repr(C, align(256))]
struct Slot {
    op: UnsafeCell<OVERLAPPED>,
    names: UnsafeCell<Names>,
    /// The flags of the receive standing, which the system reads and writes until it completes.
    flags: UnsafeCell<u32>,
    /// The structure of the send a stream left standing ([`Posted::post_write`]): apart from
    /// `op`, so a receive and a send stand at once, each owed its packet.
    tx_op: UnsafeCell<OVERLAPPED>,
    /// The key the socket is associated under: the slot's address and its generation.
    key: AtomicUsize,
    /// The socket that holds the slot.
    socket: AtomicUsize,
    protocol: AtomicI32,
    /// [`FREE`], [`TAKEN`] or [`OWING`], written with [`SLOTS`]' lock held.
    life: AtomicU8,
    /// What stands: [`IDLE`], [`READ`], [`ARM`] or [`ACCEPT`].
    standing: AtomicU8,
    /// What stands in `tx_op`: [`IDLE`] or [`SEND`], written by the socket's own write and its drop.
    sending: AtomicU8,
    /// [`HELD`], [`READY`], [`UNSKIPPED`], [`LANDED`], [`SENT`] and the marks' own
    /// ([`windows_marks`]), with the port's lock held.
    bits: AtomicU8,
    /// Whether the port skips a completion in place: set where the port associated the socket with
    /// the skip (`InPlace::Skipped`), and again by each move of the socket to another port, which
    /// takes the skip off and gives it again where the system allows. Where it did not, such a completion queues its packet all the
    /// same, and an operation is done only once that packet is dequeued ([`LANDED`]).
    skips: AtomicBool,
    /// Whether the receive (or accept) cancelled did not complete within [`SETTLE_MS`]: it may
    /// still write `op` and the buffer it names, so no receive is posted on the socket again and
    /// its reads fail, and its drop's close ends it, the slot owing its packet. Apart from the
    /// send's, which uses its own structure: a receive stuck leaves the sends to go on.
    stuck_read: AtomicBool,
    /// As [`Self::stuck_read`], of the send cancelled in `tx_op`: no send is posted again.
    stuck_write: AtomicBool,
    /// Whether the system refused the association, or the listener has no `AcceptEx`: waits look
    /// at it.
    refused: AtomicBool,
    /// The packets that name the slot not yet dequeued: each operation posted that completes to a
    /// port, and each mark. The slot is free again only at none.
    owed: AtomicU32,
    /// A listener's: [`ACCEPT_UNASKED`], [`ACCEPT_FOUND`] or [`ACCEPT_NONE`].
    accepting: AtomicU8,
    /// Whether the system said an address of the host changed and no read looked since
    /// ([`AddressNotices`]).
    #[cfg(feature = "host-multicast")]
    noticed: AtomicBool,
    /// A listener's `AcceptEx`, where [`ACCEPT_FOUND`]: written by its own accept once.
    accept_ex: UnsafeCell<Option<AcceptEx>>,
    /// The socket the standing `AcceptEx` connects, `INVALID_SOCKET` while none stands.
    taken: AtomicUsize,
    /// The run the slot is of, written once as the run is made.
    run: AtomicPtr<Run>,
    /// The next free slot of its run.
    next_free: AtomicPtr<Slot>,
    /// The owner's port the socket was moved to, one of [`OWNERS`] ([`move_socket`]); null while
    /// it is on its session's own.
    #[cfg(feature = "owner-ports")]
    away: AtomicPtr<Port>,
    /// Held across a move, so two sets that move the socket at once (one taking it from a stuck
    /// owner while that owner's set lets it go) each see where the other left it.
    #[cfg(feature = "owner-ports")]
    moving: wz_host_sync::Mutex<()>,
    /// The place among [`OWNERS`] of the set that holds it, [`NO_OWNER`] for none. With that
    /// place's lock of [`OWNER_HELD`] held.
    #[cfg(feature = "owner-ports")]
    owner_place: AtomicUsize,
    /// The key its owner names it by.
    #[cfg(feature = "owner-ports")]
    owner_key: AtomicUsize,
    /// Whether its owner waits on its room as well.
    #[cfg(feature = "owner-ports")]
    owner_room: AtomicBool,
    /// Whether it is returning to its session's port from an owner's, which let go of it while a
    /// send of it stood ([`begin_return`]).
    #[cfg(feature = "owner-ports")]
    returning: AtomicBool,
    #[cfg(feature = "owner-ports")]
    owner_prev: AtomicPtr<Slot>,
    #[cfg(feature = "owner-ports")]
    owner_next: AtomicPtr<Slot>,
}

// SAFETY: the structures the system writes (`op`, `flags`, `names`) are written by the socket's
// own read, accept or drop, which its link makes on one thread at a time, and by the system while an
// operation stands; any thread reads the operation's status only by a volatile read of its word.
// `accept_ex` is written once by the listener's own accept, before anything reads it. Everything
// else is atomic or a lock's.
unsafe impl Send for Slot {}
// SAFETY: as for `Send`.
unsafe impl Sync for Slot {}

impl Slot {
    /// A slot no socket holds.
    fn free() -> Self {
        Self {
            op: UnsafeCell::new(OVERLAPPED::default()),
            names: UnsafeCell::new(Names {
                accept: [0; 2 * ACCEPT_NAME],
            }),
            flags: UnsafeCell::new(0),
            tx_op: UnsafeCell::new(OVERLAPPED::default()),
            key: AtomicUsize::new(0),
            socket: AtomicUsize::new(ws::INVALID_SOCKET),
            protocol: AtomicI32::new(0),
            life: AtomicU8::new(FREE),
            standing: AtomicU8::new(IDLE),
            sending: AtomicU8::new(IDLE),
            bits: AtomicU8::new(0),
            skips: AtomicBool::new(false),
            stuck_read: AtomicBool::new(false),
            stuck_write: AtomicBool::new(false),
            refused: AtomicBool::new(false),
            owed: AtomicU32::new(0),
            accepting: AtomicU8::new(ACCEPT_UNASKED),
            #[cfg(feature = "host-multicast")]
            noticed: AtomicBool::new(false),
            accept_ex: UnsafeCell::new(None),
            taken: AtomicUsize::new(ws::INVALID_SOCKET),
            run: AtomicPtr::new(ptr::null_mut()),
            next_free: AtomicPtr::new(ptr::null_mut()),
            #[cfg(feature = "owner-ports")]
            away: AtomicPtr::new(ptr::null_mut()),
            #[cfg(feature = "owner-ports")]
            moving: wz_host_sync::Mutex::new(()),
            #[cfg(feature = "owner-ports")]
            owner_place: AtomicUsize::new(NO_OWNER),
            #[cfg(feature = "owner-ports")]
            owner_key: AtomicUsize::new(0),
            #[cfg(feature = "owner-ports")]
            owner_room: AtomicBool::new(false),
            #[cfg(feature = "owner-ports")]
            returning: AtomicBool::new(false),
            #[cfg(feature = "owner-ports")]
            owner_prev: AtomicPtr::new(ptr::null_mut()),
            #[cfg(feature = "owner-ports")]
            owner_next: AtomicPtr::new(ptr::null_mut()),
        }
    }

    /// The slot a completion key names: its address, the generation's bits cleared.
    ///
    /// # Safety
    ///
    /// `key` is a slot's key ([`Self::key`]) or one it had: a slot is never given back, so its
    /// address is one to read for as long as the process.
    unsafe fn of_key(key: usize) -> &'static Slot {
        // SAFETY: the caller's contract.
        unsafe { &*((key & !GENERATION) as *const Slot) }
    }

    /// The run the slot is of.
    fn run(&self) -> &'static Run {
        // SAFETY: written once as the run was made, before the slot was handed out; a run is never
        // given back.
        unsafe { &*self.run.load(Ordering::Relaxed) }
    }

    /// The port of the session the slot's run is held by: the session's that holds its socket.
    /// Read while a socket holds the slot, which keeps that port standing ([`Port::hold`]).
    fn home(&self) -> Option<&Port> {
        // SAFETY: a slot's socket keeps a count of its run's port, so the port stands while the
        // socket holds the slot.
        unsafe { self.run().port.load(Ordering::Acquire).as_ref() }
    }

    /// The port the socket's completions go to: its session's, or the owner's port it was moved
    /// to.
    fn port(&self) -> Option<&Port> {
        self.away_port().or_else(|| self.home())
    }

    /// The owner's port the socket was moved to, which stands whether the socket does.
    fn away_port(&self) -> Option<&'static Port> {
        #[cfg(feature = "owner-ports")]
        {
            // SAFETY: an owner's port is made once and kept for the process's life ([`OWNERS`]).
            unsafe { self.away.load(Ordering::Acquire).as_ref() }
        }
        #[cfg(not(feature = "owner-ports"))]
        {
            None
        }
    }

    /// Whether `port` is the port the socket's completions go to now ([`Self::port`]), read by
    /// address alone, so a port that went is never read.
    fn on(&self, port: &Port) -> bool {
        #[cfg(feature = "owner-ports")]
        {
            let away = self.away.load(Ordering::Acquire);
            if !away.is_null() {
                return ptr::eq(away, port);
            }
        }
        ptr::eq(self.run().port.load(Ordering::Acquire), port)
    }

    /// Whether `bit` of the port bits is set: read with the port's lock held.
    fn has(&self, bit: u8) -> bool {
        self.bits.load(Ordering::Relaxed) & bit != 0
    }

    /// Set or clear `bit` of the port bits: with the port's lock held.
    fn set(&self, bit: u8, on: bool) {
        if on {
            self.bits.fetch_or(bit, Ordering::Relaxed);
        } else {
            self.bits.fetch_and(!bit, Ordering::Relaxed);
        }
    }

    /// Count a packet that will name the slot, before what queues it is made, so a dequeue that
    /// takes it never finds the count short.
    fn owe(&self) {
        self.owed.fetch_add(1, Ordering::SeqCst);
    }

    /// A packet counted by [`Self::owe`] was taken off a port, or what was to queue it did not: the
    /// slot is free once its socket went and nothing more is owed.
    fn paid(&'static self) {
        // Read against [`release`], which marks the slot owing and then reads the count: one of
        // the two sees the other's write, so the slot is never left owing nothing.
        if self.owed.fetch_sub(1, Ordering::SeqCst) == 1
            && self.life.load(Ordering::SeqCst) == OWING
        {
            let mut vacant = SLOTS.lock();
            if self.life.load(Ordering::Relaxed) == OWING && self.owed.load(Ordering::SeqCst) == 0 {
                self.life.store(FREE, Ordering::Relaxed);
                self.run().give_back(&mut vacant, self);
            }
        }
    }

    /// The structure of `op`.
    fn structure(&self, op: Op) -> *mut OVERLAPPED {
        match op {
            Op::Read => self.op.get(),
            Op::Write => self.tx_op.get(),
        }
    }

    /// What stands of `op`: [`Self::standing`] or [`Self::sending`].
    fn standing_of(&self, op: Op) -> &AtomicU8 {
        match op {
            Op::Read => &self.standing,
            Op::Write => &self.sending,
        }
    }

    /// Whether `op` did not end within [`SETTLE_MS`] of its cancel: [`Self::stuck_read`] or
    /// [`Self::stuck_write`].
    fn stuck_of(&self, op: Op) -> &AtomicBool {
        match op {
            Op::Read => &self.stuck_read,
            Op::Write => &self.stuck_write,
        }
    }

    /// Whether either operation is stuck, which keeps the socket where it is.
    #[cfg(feature = "owner-ports")]
    fn stuck(&self) -> bool {
        self.stuck_read.load(Ordering::Relaxed) || self.stuck_write.load(Ordering::Relaxed)
    }

    /// The port bit that tells `op`'s packet was dequeued.
    fn landing(op: Op) -> u8 {
        match op {
            Op::Read => LANDED,
            Op::Write => SENT,
        }
    }

    /// Whether `op`, posted last, has completed: a volatile read of its status word.
    fn completed(&self, op: Op) -> bool {
        // SAFETY: the structure lies in this slot for the process's life; the system writes the
        // word when the operation completes, and it is read whole.
        let status = unsafe { ptr::read_volatile(ptr::addr_of!((*self.structure(op)).Internal)) };
        if status == PENDING {
            return false;
        }
        core::sync::atomic::fence(Ordering::Acquire);
        true
    }

    /// What `op`, posted last, completed with: its count of bytes, or its Winsock code.
    fn result(&self, op: Op) -> Result<u32, i32> {
        let mut got: u32 = 0;
        let mut flags: u32 = 0;
        // SAFETY: the operation completed on this socket and this structure; the counts are live.
        let ok = unsafe {
            ws::WSAGetOverlappedResult(
                self.socket.load(Ordering::Relaxed),
                self.structure(op),
                &mut got,
                0,
                &mut flags,
            )
        };
        if ok != 0 {
            Ok(got)
        } else {
            Err(last_error())
        }
    }

    /// Whether `op`, posted last, is done: it completed, and on a socket the port does not skip a
    /// completion in place for, its packet was dequeued, so nothing writes the structure again.
    fn done(&self, op: Op) -> bool {
        if self.skips.load(Ordering::Relaxed) {
            return self.completed(op);
        }
        match self.port() {
            Some(port) => port.with_state(|_| self.done_in(op)),
            None => self.completed(op),
        }
    }

    /// [`Self::done`], read with the port's lock held.
    fn done_in(&self, op: Op) -> bool {
        self.completed(op) && (self.skips.load(Ordering::Relaxed) || self.has(Self::landing(op)))
    }

    /// What `op`, standing, completed with, its standing ended: `None` while it stands.
    fn take(&self, op: Op) -> Option<Result<u32, i32>> {
        if !self.done(op) {
            return None;
        }
        // Read before the standing ends: the structure is the next operation's from then on.
        let result = self.result(op);
        self.standing_of(op).store(IDLE, Ordering::Release);
        Some(result)
    }

    /// Cancel `op`, standing, which completes as aborted unless it completed first. A refusal is
    /// one that completed first (`ERROR_NOT_FOUND`): its packet is still the port's, which
    /// [`Self::settle`] takes all the same.
    fn cancel(&self, op: Op) {
        // SAFETY: a socket is a kernel handle the call takes by value; the structure is the one the
        // operation was posted with.
        unsafe {
            CancelIoEx(
                self.socket.load(Ordering::Relaxed) as HANDLE,
                self.structure(op),
            )
        };
    }

    /// Wait up to `bound_ms` for `op`, standing, to complete, which a cancel makes it do at once:
    /// the system writes the structure, and the buffer it names, until then. On a handle
    /// associated with a port the system may write an operation's status only as its packet is
    /// dequeued, so the wait dequeues the port, or waits for the thread that does, until the
    /// status reads complete; what that dequeue takes for other sockets is kept ready, as a wait's
    /// is. Whether it completed.
    fn settle(&self, op: Op, bound_ms: u32) -> bool {
        // An operation stands only on a socket a port holds.
        if let Some(port) = self.port() {
            port.wait_for(u64::from(bound_ms).saturating_mul(1_000), |_| {
                self.done_in(op)
            });
        }
        self.done(op)
    }

    /// End `op`, whatever stands of it, so the structure and the buffer it names are the socket's
    /// again: `false` when it did not complete within [`SETTLE_MS`] of its cancel, which leaves the
    /// socket stuck, with the operation standing.
    fn end_standing(&self, op: Op) -> bool {
        let standing = self.standing_of(op);
        if standing.load(Ordering::Relaxed) == IDLE {
            return true;
        }
        if !self.done(op) {
            self.cancel(op);
            if !self.settle(op, SETTLE_MS) {
                self.stuck_of(op).store(true, Ordering::Relaxed);
                return false;
            }
        }
        standing.store(IDLE, Ordering::Relaxed);
        true
    }

    /// End the receive standing into the buffer, which a poll or a move would miss the bytes of:
    /// `Some(true)` where it had completed with input, or with a failure, which stands for the next
    /// read to take; `Some(false)` where the cancel ended it and nothing stands; `None` where it did
    /// not end within [`SETTLE_MS`], which leaves the socket stuck.
    fn settle_read(&self) -> Option<bool> {
        if !self.done(Op::Read) {
            self.cancel(Op::Read);
            if !self.settle(Op::Read, SETTLE_MS) {
                self.stuck_read.store(true, Ordering::Relaxed);
                return None;
            }
        }
        if self.result(Op::Read) == Err(ws::WSA_OPERATION_ABORTED) {
            self.standing.store(IDLE, Ordering::Relaxed);
            return Some(false);
        }
        Some(true)
    }

    /// Whether a send of the socket stands, whose completion a wait for its room is told by its
    /// port, until its write reads it. Read without the port's lock, as a hint: a wait it leaves to
    /// the port answers when the send completes.
    fn room_told(&self) -> bool {
        self.sending.load(Ordering::Acquire) != IDLE
    }

    /// With the port's lock held: whether the send standing completed, which is the room the stack
    /// made until the socket's write reads it.
    fn room(&self) -> bool {
        self.room_told() && self.done_in(Op::Write)
    }

    /// Ready the structure of `op` for a new operation, whose packet has not landed yet.
    fn fresh(&self, op: Op) {
        // SAFETY: nothing stands of `op`, so the system writes none of its structure.
        unsafe {
            self.structure(op).write(OVERLAPPED {
                Internal: PENDING,
                ..OVERLAPPED::default()
            });
        }
        if !self.skips.load(Ordering::Relaxed) {
            if let Some(port) = self.port() {
                port.unland(self, Self::landing(op));
            }
        }
    }

    /// What a post owed its packet answered: `rc`, zero where it completed in the call, with `got`
    /// bytes. Its packet is paid ([`Self::paid`]) where none will queue ([`leaves_packet`]). Where
    /// one will, the system may write the structure as that is dequeued: it stands until then,
    /// completed in the call or not.
    fn posted(&'static self, rc: i32, got: u32) -> Posting {
        let code = if rc == 0 { 0 } else { last_error() };
        if leaves_packet(rc, code, self.skips.load(Ordering::Relaxed)) {
            return Posting::Pending;
        }
        self.paid();
        if rc == 0 {
            Posting::InPlace(got as usize)
        } else {
            Posting::Failed(code)
        }
    }

    /// The source a datagram socket's receive writes.
    fn from(&self) -> *mut RawAddr {
        // SAFETY: a place in the slot, not read through.
        unsafe { ptr::addr_of_mut!((*self.names.get()).from).cast::<RawAddr>() }
    }

    /// Post a receive into `buf` with `flags`: `WSARecvFrom` on a datagram socket, which writes the
    /// source to the slot, `WSARecv` on a stream. A receive that will complete to the port is owed
    /// its packet ([`Self::owe`]) from before it is posted.
    ///
    /// # Safety
    ///
    /// Nothing stands, and `buf` stays where it lies, untouched, until the receive completes or is
    /// ended.
    unsafe fn post_read(&'static self, buf: &mut [u8], flags: u32) -> Posting {
        self.fresh(Op::Read);
        let buffer = ws::WSABUF {
            len: u32::try_from(buf.len()).unwrap_or(u32::MAX),
            buf: buf.as_mut_ptr(),
        };
        let mut got: u32 = 0;
        let socket = self.socket.load(Ordering::Relaxed);
        // SAFETY: nothing stands, so the system holds none of the slot's structures.
        unsafe { self.flags.get().write(flags) };
        self.owe();
        let rc = if self.protocol.load(Ordering::Relaxed) == ws::IPPROTO_UDP {
            let from = self.from();
            // SAFETY: as above; the source's room lies in the slot.
            unsafe { from.write(RawAddr::empty()) };
            // SAFETY: the buffer is the caller's to lend; the flags, the source, its length and the
            // structure lie in the slot, which outlives the receive; Winsock takes the one `WSABUF`
            // before it returns.
            unsafe {
                ws::WSARecvFrom(
                    socket,
                    &buffer,
                    1,
                    &mut got,
                    self.flags.get(),
                    (*from).as_mut_ptr(),
                    (*from).size_mut(),
                    self.op.get(),
                    None,
                )
            }
        } else {
            // SAFETY: as for the datagram socket's, with no source.
            unsafe {
                ws::WSARecv(
                    socket,
                    &buffer,
                    1,
                    &mut got,
                    self.flags.get(),
                    self.op.get(),
                    None,
                )
            }
        };
        self.posted(rc, got)
    }

    /// Post an `AcceptEx` of `accept_ex` on a socket made for it in `family`'s family, which stands from
    /// here, completed in the call or not; the Winsock code where no socket was made or the call
    /// failed, and nothing stands.
    fn post_accept(&'static self, accept_ex: AcceptEx, family: &SocketAddr) -> Result<(), i32> {
        let taken = open_socket(family, ws::SOCK_STREAM, ws::IPPROTO_TCP)
            .map_err(|error| error.code().unwrap_or(ws::WSAENOBUFS))?;
        self.taken.store(taken, Ordering::Relaxed);
        self.fresh(Op::Read);
        let mut got: u32 = 0;
        self.owe();
        // SAFETY: the listener and the socket are live; the addresses' room and the structure lie
        // in the slot, which outlives the call's completion, and the room is the two lengths given.
        let ok = unsafe {
            accept_ex(
                self.socket.load(Ordering::Relaxed),
                taken,
                self.names.get().cast(),
                0,
                ACCEPT_NAME as u32,
                ACCEPT_NAME as u32,
                &mut got,
                self.op.get(),
            )
        };
        // A connection accepted in the call stands all the same: its socket is taken as a
        // completion's is.
        if let Posting::Failed(code) = self.posted(if ok == 0 { ws::SOCKET_ERROR } else { 0 }, got)
        {
            self.taken.store(ws::INVALID_SOCKET, Ordering::Relaxed);
            close_as(taken, "an accept that failed in the call");
            return Err(code);
        }
        self.standing.store(ACCEPT, Ordering::Relaxed);
        Ok(())
    }

    /// Post a send of `bytes` in [`Self::tx_op`], owed its packet from before it is posted, as a
    /// receive is.
    ///
    /// # Safety
    ///
    /// No send stands, and `bytes` stay where they lie, unwritten, until the send completes or is
    /// ended.
    unsafe fn post_write(&'static self, bytes: &[u8]) -> Posting {
        self.fresh(Op::Write);
        let buffer = ws::WSABUF {
            len: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
            buf: bytes.as_ptr().cast_mut(),
        };
        let mut sent: u32 = 0;
        self.owe();
        // SAFETY: the buffer names live bytes the caller keeps where they lie until the send
        // completes or is ended; the structure lies in the slot, which outlives the send; Winsock
        // takes the one `WSABUF` before it returns.
        let rc = unsafe {
            ws::WSASend(
                self.socket.load(Ordering::Relaxed),
                &buffer,
                1,
                &mut sent,
                0,
                self.tx_op.get(),
                None,
            )
        };
        self.posted(rc, sent)
    }
}

/// The slot `socket` holds, with [`SLOTS`]' lock held: among the slots of every run made, as many
/// as the sessions' links. A free slot holds the invalid handle, which no socket is.
// Out of line, as [`find`] is: a socket is looked for once, and its key names its slot from then on.
#[inline(never)]
fn find_in(slots: &Vacant, socket: usize) -> Option<&'static Slot> {
    if socket == ws::INVALID_SOCKET {
        return None;
    }
    runs().find_map(|run| run.holding(slots, socket))
}

/// The slot `socket` holds, where a session's port associated it and its value has not gone.
#[cold]
#[inline(never)]
fn find(socket: usize) -> Option<&'static Slot> {
    find_with(socket, Some)
}

/// What `read` answers of the slot `socket` holds, with [`SLOTS`]' lock held: the socket holds the
/// slot, and its count of the run's port, for as long as `read` runs. A process that made no run is
/// read with no lock.
fn find_with<R>(socket: usize, read: impl FnOnce(&'static Slot) -> Option<R>) -> Option<R> {
    if RUNS.load(Ordering::Acquire).is_null() {
        return None;
    }
    let slots = SLOTS.lock();
    find_in(&slots, socket).and_then(read)
}

/// The slot of a send `socket` left standing, and its session's port, held: `None` where none
/// stands. A wait for room names the socket by its value alone, which another thread may close
/// meanwhile and the system give to another session's socket, so it holds the port itself. The
/// count is taken where the slot is found, with the lock held that a socket leaves its slot under
/// before it gives its own count back ([`Posted::end`]).
fn standing_send(socket: usize) -> Option<(&'static Slot, HeldPort)> {
    find_with(socket, |slot| {
        if !slot.room_told() {
            return None;
        }
        let home = NonNull::new(slot.run().port.load(Ordering::Acquire))?;
        // SAFETY: the run's port is named by `Shared::as_ptr` ([`HeldPort::keep_slots`]), and the
        // socket that holds the slot keeps a count of it, given back only once it left the slot.
        Some((slot, HeldPort(unsafe { Shared::another_of(home) })))
    })
}

/// The protocol of `socket` as its type tells it: a datagram socket's UDP, a stream's TCP; `None`
/// for a handle that is no socket of either type.
fn protocol_of(socket: usize) -> Option<i32> {
    let mut kind: i32 = 0;
    let mut len = size_of::<i32>() as i32;
    // SAFETY: the output is a live `i32` of the length passed.
    let rc = unsafe {
        ws::getsockopt(
            socket,
            ws::SOL_SOCKET,
            ws::SO_TYPE,
            ptr::from_mut(&mut kind).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return None;
    }
    match kind {
        ws::SOCK_DGRAM => Some(ws::IPPROTO_UDP),
        ws::SOCK_STREAM => Some(ws::IPPROTO_TCP),
        _ => None,
    }
}

/// Mark `slot`'s socket gone, no look by its handle finding it: free now where it owes no packet,
/// and free once the last it owes is dequeued otherwise ([`Slot::paid`]).
fn release(slot: &'static Slot) {
    let mut vacant = SLOTS.lock();
    slot.socket.store(ws::INVALID_SOCKET, Ordering::Relaxed);
    slot.life.store(OWING, Ordering::SeqCst);
    if slot.owed.load(Ordering::SeqCst) == 0 {
        slot.life.store(FREE, Ordering::Relaxed);
        slot.run().give_back(&mut vacant, slot);
    }
}

/// A socket's standing operation and its slot: the side of a socket a session's waits reach. The
/// heap profile's form of `super::Standing`. It holds the handle alone; the slot is the one the port
/// of the session that waits on the socket gave it as it associated it, found by handle.
pub(crate) struct Posted {
    socket: ws::SOCKET,
    /// A listener's address, whose family each socket handed to its `AcceptEx` is made in.
    listens: Option<SocketAddr>,
    /// The key of the slot found for the socket, 0 before one is: a slot is the socket's from its
    /// association to [`Self::end`], so the key found once holds until then.
    found: AtomicUsize,
}

impl Posted {
    /// Whether a socket's reads complete into the buffer they are given: this form posts them.
    pub(crate) const POSTS: bool = true;

    /// The standing side of `socket`, a connected stream.
    pub(crate) fn stream(socket: ws::SOCKET) -> Self {
        Self::of(socket, None)
    }

    /// The standing side of `socket`, a datagram socket.
    pub(crate) fn datagram(socket: ws::SOCKET) -> Self {
        Self::of(socket, None)
    }

    /// The standing side of `socket`, a listener of `at`'s family. A provider that gives no
    /// `AcceptEx` leaves the listener to be accepted in the call and looked at by the waits.
    pub(crate) fn listener(socket: ws::SOCKET, at: SocketAddr) -> Self {
        Self::of(socket, Some(at))
    }

    fn of(socket: ws::SOCKET, listens: Option<SocketAddr>) -> Self {
        Self {
            socket,
            listens,
            found: AtomicUsize::new(0),
        }
    }

    /// The socket's slot, where a session's port holds it.
    fn slot(&self) -> Option<&'static Slot> {
        let key = self.found.load(Ordering::Relaxed);
        if key != 0 {
            // SAFETY: a key read off a slot.
            let slot = unsafe { Slot::of_key(key) };
            if slot.key.load(Ordering::Acquire) == key && slot.life.load(Ordering::Acquire) == TAKEN
            {
                return Some(slot);
            }
        }
        let slot = find(self.socket)?;
        self.found
            .store(slot.key.load(Ordering::Acquire), Ordering::Relaxed);
        Some(slot)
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
    pub(crate) unsafe fn read(
        &self,
        _right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Option<Result<Option<usize>, i32>> {
        #[cfg(test)]
        let Some(_under_way) = reads_under_way::enter(self.socket) else {
            return Some(Err(ws::WSAEALREADY));
        };
        let slot = self.slot()?;
        #[cfg(feature = "owner-ports")]
        finish_return(slot);
        // A socket returning to its session's port posts nothing: read in the call, as one no port
        // holds, once a receive that completed before is read.
        if returning(slot) && slot.standing.load(Ordering::Relaxed) != READ {
            return None;
        }
        let port = slot.port()?;
        let read = loop {
            // Forgotten before the look, so a completion after the look is marked again.
            port.forget(slot);
            if slot.stuck_read.load(Ordering::Relaxed) {
                break Err(ws::WSAETIMEDOUT);
            }
            match slot.standing.load(Ordering::Relaxed) {
                READ => match slot.take(Op::Read) {
                    None => return Some(Ok(None)),
                    Some(Ok(got)) => break Ok(Some(got as usize)),
                    // Cancelled by a wait of the socket's own loop: posted again.
                    Some(Err(ws::WSA_OPERATION_ABORTED)) => continue,
                    Some(Err(code)) => break Err(code),
                },
                IDLE => {}
                _ => {
                    // Its end dequeues the port, which may find the socket ready again, or leaves
                    // it stuck: looked at anew.
                    slot.end_standing(Op::Read);
                    continue;
                }
            }
            // SAFETY: the caller's contract keeps `buf` as the receive needs it.
            match unsafe { slot.post_read(buf, 0) } {
                Posting::Pending => {
                    slot.standing.store(READ, Ordering::Relaxed);
                    return Some(Ok(None));
                }
                Posting::InPlace(got) => break Ok(Some(got)),
                Posting::Failed(code) => break Err(code),
            }
        };
        port.keep(slot);
        Some(read)
    }

    /// The source of the datagram the last receive of [`Self::read`] completed with; `None` for a
    /// family other than the two, or a socket no session's waits hold.
    pub(crate) fn source(&self) -> Option<SocketAddr> {
        let slot = self.slot()?;
        // SAFETY: read after the receive completed, before the next is posted, on the socket's own
        // read.
        unsafe { (*slot.from()).to_socket_addr() }
    }

    /// Where the receive [`Self::read`] posted stands.
    pub(crate) fn standing(&self) -> wz_runtime_coop::session_drive::PostedRead {
        use wz_runtime_coop::session_drive::PostedRead;
        let Some(slot) = self.slot() else {
            return PostedRead::None;
        };
        if slot.standing.load(Ordering::Relaxed) != READ {
            return PostedRead::None;
        }
        if slot.done(Op::Read) {
            PostedRead::Done
        } else {
            PostedRead::Pending
        }
    }

    /// Before the socket's own loop waits in a poll: a receive standing into the buffer is ended,
    /// since the bytes it takes never reach the poll. `true` when it had completed with input, or
    /// with a failure, which the next read takes, or did not end within [`SETTLE_MS`], which
    /// leaves the socket stuck and the next read failed.
    pub(crate) fn settle_read(&self, _right: ReadRight<'_>) -> bool {
        #[cfg(test)]
        let Some(_under_way) = reads_under_way::enter(self.socket) else {
            return true;
        };
        let Some(slot) = self.slot() else {
            return false;
        };
        if slot.standing.load(Ordering::Relaxed) != READ {
            return false;
        }
        slot.settle_read().is_none_or(|kept| kept)
    }

    /// A read of a reader that reads in the call (`read`), on a socket a session's waits may hold:
    /// read once, then keep a receive of no bytes standing, so the waits end when more input is
    /// queued. Input that came between the read and the post, which the post finds at once, is read
    /// now where the read found none, and the socket is marked ready, so the next wait answers it.
    pub(crate) fn read_in_call<T, E>(
        &self,
        _right: ReadRight<'_>,
        mut read: impl FnMut() -> Result<Option<T>, E>,
    ) -> Result<Option<T>, E> {
        let got = read();
        let Some((port, slot)) = self.holds_input_after_a_read() else {
            return got;
        };
        let got = match got {
            Ok(None) => read(),
            other => other,
        };
        port.mark(slot);
        got
    }

    /// What a read in the call leaves: a receive of no bytes standing, or one that tells as much,
    /// on a socket a session's waits hold; the socket's port and slot where the post found input
    /// queued or the socket failed, for the caller to read again and mark.
    // Out of line: what each reader reads with is its own, and this is the same for all.
    #[inline(never)]
    fn holds_input_after_a_read(&self) -> Option<(&Port, &'static Slot)> {
        let slot = self.slot()?;
        #[cfg(feature = "owner-ports")]
        finish_return(slot);
        if returning(slot) {
            return None;
        }
        let port = slot.port()?;
        port.forget(slot);
        match slot.standing.load(Ordering::Relaxed) {
            ARM if !slot.done(Op::Read) => return None,
            // A receive or an accept standing tells of input as an armed one does; one that
            // completed told of it already, which was forgotten above and is told again.
            READ | ACCEPT => {
                if slot.done(Op::Read) {
                    port.mark(slot);
                }
                return None;
            }
            _ => {}
        }
        slot.standing.store(IDLE, Ordering::Relaxed);
        let peek = if slot.protocol.load(Ordering::Relaxed) == ws::IPPROTO_UDP {
            ws::MSG_PEEK as u32
        } else {
            0
        };
        // SAFETY: a buffer of no bytes, which the system writes nothing to.
        match unsafe { slot.post_read(&mut [], peek) } {
            Posting::Pending => {
                slot.standing.store(ARM, Ordering::Relaxed);
                None
            }
            // Input is queued (a datagram longer than the no bytes asked for, on a datagram
            // socket), or the socket failed, which the read reports.
            Posting::InPlace(_) | Posting::Failed(_) => Some((port, slot)),
        }
    }

    /// Take the connection the standing `AcceptEx` completed with, or post one, where a session's
    /// waits hold the listener: `Ok(Some(socket))` for a connection on a socket the caller now
    /// owns, still to be updated from the listener, `Ok(None)` while one stands, the Winsock code
    /// of one that failed, with the next standing already. `None` where no session's waits hold
    /// the listener, or it has no `AcceptEx`: the caller accepts in the call, and a provider that
    /// gives none leaves the listener to be looked at by the waits from then on.
    pub(crate) fn accept(&self) -> Option<Result<Option<ws::SOCKET>, i32>> {
        let family = self.listens.as_ref()?;
        let slot = self.slot()?;
        let port = slot.port()?;
        let accept_ex = match slot.accepting.load(Ordering::Relaxed) {
            // SAFETY: written once below, by this listener's own accept, before it was found.
            ACCEPT_FOUND => unsafe { *slot.accept_ex.get() }?,
            ACCEPT_NONE => return None,
            _ => match accept_ex_of(self.socket) {
                Some(found) => {
                    // SAFETY: the listener's own accept, the one thread that reaches the word,
                    // writes it before it is marked found.
                    unsafe { *slot.accept_ex.get() = Some(found) };
                    slot.accepting.store(ACCEPT_FOUND, Ordering::Relaxed);
                    found
                }
                None => {
                    slot.accepting.store(ACCEPT_NONE, Ordering::Relaxed);
                    slot.refused.store(true, Ordering::Relaxed);
                    port.release(slot);
                    return None;
                }
            },
        };
        port.forget(slot);
        if slot.standing.load(Ordering::Relaxed) == IDLE {
            if let Err(code) = slot.post_accept(accept_ex, family) {
                // Nothing stands for a later connection to complete: the next wait looks again.
                port.mark(slot);
                return Some(Err(code));
            }
        }
        let Some(result) = slot.take(Op::Read) else {
            return Some(Ok(None));
        };
        let taken = slot.taken.swap(ws::INVALID_SOCKET, Ordering::Relaxed);
        // The next, so a connection that comes while this one is set up completes to the port.
        match slot.post_accept(accept_ex, family) {
            Ok(()) if slot.done(Op::Read) => port.mark(slot),
            Ok(()) => {}
            Err(_) => port.mark(slot),
        }
        Some(match result {
            Ok(_) => Ok(Some(taken)),
            Err(code) => {
                close_as(taken, "an accept that completed with a failure");
                Err(code)
            }
        })
    }

    /// What the send left standing ([`Self::post_write`]) completed with, its count of bytes or its
    /// Winsock code, or `Ok(None)` while it stands; `None` where none stands. The room a completion
    /// made is read here, so the next wait for room on the socket waits for the next.
    pub(crate) fn take_write(&self) -> Option<Result<Option<usize>, i32>> {
        let slot = self.slot().filter(|slot| slot.room_told())?;
        Some(
            slot.take(Op::Write)
                .map_or(Ok(None), |sent| sent.map(|sent| Some(sent as usize))),
        )
    }

    /// Leave a send of `bytes` standing on the socket's port, its completion the room a wait for
    /// room on the socket ends on: `Ok(None)` while it stands, `Ok(Some(n))` where it completed in
    /// the call, the Winsock code where it failed there; `None` where no session's waits hold the
    /// socket, whose waits look for its room.
    ///
    /// # Safety
    ///
    /// No send stands ([`Self::take_write`] answered none), and `bytes` stay where they lie,
    /// unwritten, until [`Self::take_write`] answers what it completed with, [`Self::end_write`]
    /// answers `true`, or [`Self::end`].
    pub(crate) unsafe fn post_write(&self, bytes: &[u8]) -> Option<Result<Option<usize>, i32>> {
        let slot = self.slot()?;
        slot.port()?;
        // A move between ports refuses a socket whose send stands; held across the post, so none
        // stands up beside a move under way.
        #[cfg(feature = "owner-ports")]
        let _moving = slot.moving.lock();
        // A socket returning to its session's port posts no send: its writes are made in the call
        // until the return is finished.
        if returning(slot) {
            return None;
        }
        if slot.stuck_write.load(Ordering::Relaxed) {
            return Some(Err(ws::WSAETIMEDOUT));
        }
        // SAFETY: the caller's contract.
        Some(match unsafe { slot.post_write(bytes) } {
            Posting::Pending => {
                slot.sending.store(SEND, Ordering::Release);
                Ok(None)
            }
            Posting::InPlace(sent) => Ok(Some(sent)),
            Posting::Failed(code) => Err(code),
        })
    }

    /// Wait up to `timeout_us` for room on `socket` where a send it left standing on its port
    /// stands ([`Self::post_write`]): whether the send completed, or none stands any longer, so
    /// the write that follows answers. `None`, and no wait, where none stands: the stack's room
    /// is the caller's to look for.
    pub(crate) fn wait_room(socket: ws::SOCKET, timeout_us: u64) -> Option<bool> {
        let (slot, home) = standing_send(socket)?;
        let port: &Port = slot.away_port().unwrap_or(&home);
        let room = |_: &Ready| !slot.room_told() || slot.done_in(Op::Write);
        port.wait_for(timeout_us, room);
        Some(port.with_state(|state| room(state)))
    }

    /// End the send standing, as the drop does: whether none stands now.
    pub(crate) fn end_write(&self) -> bool {
        self.slot().is_none_or(|slot| slot.end_standing(Op::Write))
    }

    /// End what stands and take the socket out of every wait and every look by its handle: the
    /// drop of its value, which closes the handle once this returns, so no wait finds the slot by a
    /// value the system may give the next socket made. Whether what stood ended within [`SETTLE_MS`] of its
    /// cancel: one that did not is ended by that close, which ends every operation on the handle,
    /// so no receive writes its buffer after and no send reads its bytes; the slot then owes that
    /// operation's packet, and is not given to another socket until a dequeue takes it.
    pub(crate) fn end(&self) -> bool {
        let Some(slot) = self.slot() else {
            return true;
        };
        if let Some(port) = slot.port() {
            port.release(slot);
        }
        let sent = slot.end_standing(Op::Write);
        let ended = slot.end_standing(Op::Read) && sent;
        #[cfg(feature = "owner-ports")]
        unhold(slot);
        if let Some(port) = slot.port() {
            port.let_go(slot);
        }
        let taken = slot.taken.swap(ws::INVALID_SOCKET, Ordering::Relaxed);
        if taken != ws::INVALID_SOCKET {
            close_as(taken, "an accept its listener's end took");
        }
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "socket {:#x} let go of on thread {}, what stood ended: {ended}",
            slot.socket.load(Ordering::Relaxed),
            thread_id()
        );
        let home = slot.run().port.load(Ordering::Acquire);
        release(slot);
        // SAFETY: the count the association took of the session's port ([`Port::hold`]), given
        // back once, here, as the socket lets go of its slot.
        drop(unsafe { Shared::from_raw(NonNull::new_unchecked(home)) });
        ended
    }
}

/// The system's notices that an address of the host came, went or changed
/// (`NotifyUnicastIpAddressChange`), told to the waits of one socket a session's port holds: each
/// marks the socket, so the wait over its session's links ends and the socket's read looks.
///
/// Let go of before the socket ends ([`Posted::end`]), whose count of its session's port the notice
/// reaches the port by.
#[cfg(feature = "host-multicast")]
pub(crate) struct AddressNotices {
    slot: &'static Slot,
    asked: HANDLE,
}

// SAFETY: the handle names what was asked of the system, which any thread may take back, and the slot
// is `Sync`.
#[cfg(feature = "host-multicast")]
unsafe impl Send for AddressNotices {}
// SAFETY: a shared reference reads atomics of the slot alone.
#[cfg(feature = "host-multicast")]
unsafe impl Sync for AddressNotices {}

#[cfg(feature = "host-multicast")]
impl AddressNotices {
    /// The notices told to `socket`; `None` where no session's port holds it yet, and the system's
    /// code where it gives none.
    pub(crate) fn of(socket: ws::SOCKET) -> Option<Result<Self, u32>> {
        find(socket).map(|slot| Self::asked(slot, false))
    }

    /// The notices told to `slot`'s socket, the first at once where `first`.
    fn asked(slot: &'static Slot, first: bool) -> Result<Self, u32> {
        use windows_sys::Win32::NetworkManagement::IpHelper::NotifyUnicastIpAddressChange;
        let mut asked: HANDLE = ptr::null_mut();
        // SAFETY: the callback reads the slot alone, which is never given back; the handle is a live
        // local the call writes.
        let code = unsafe {
            NotifyUnicastIpAddressChange(
                ws::AF_UNSPEC,
                Some(address_changed),
                ptr::from_ref(slot).cast(),
                first,
                &mut asked,
            )
        };
        if code == 0 {
            Ok(Self { slot, asked })
        } else {
            Err(code)
        }
    }

    /// Whether a notice came since this was last asked.
    pub(crate) fn came(&self) -> bool {
        // Read before it is written: it is asked at every read that finds the socket empty.
        self.slot.noticed.load(Ordering::Acquire) && self.slot.noticed.swap(false, Ordering::AcqRel)
    }
}

#[cfg(feature = "host-multicast")]
impl Drop for AddressNotices {
    fn drop(&mut self) {
        use windows_sys::Win32::NetworkManagement::IpHelper::CancelMibChangeNotify2;
        // SAFETY: the handle the system gave, taken back once. The call returns once no notice is
        // being told, and none is told after.
        unsafe { CancelMibChangeNotify2(self.asked) };
    }
}

/// An address of the host changed, told on a thread of the system's, which takes no lock of a
/// port: in a build of one thread that is a flag its one thread sets. Noted before the socket is
/// marked, so the read the mark asks for finds the note.
///
/// # Safety
///
/// `slot` is the one an [`AddressNotices`] that stands was asked with.
#[cfg(feature = "host-multicast")]
unsafe extern "system" fn address_changed(
    slot: *const core::ffi::c_void,
    _row: *const windows_sys::Win32::NetworkManagement::IpHelper::MIB_UNICASTIPADDRESS_ROW,
    _what: windows_sys::Win32::NetworkManagement::IpHelper::MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: a slot is never given back.
    let slot: &'static Slot = unsafe { &*slot.cast::<Slot>() };
    slot.noticed.store(true, Ordering::Release);
    // A move between ports is held back, so the packet goes to the port the socket is on.
    #[cfg(feature = "owner-ports")]
    let _moving = slot.moving.lock();
    if let Some(port) = slot.port() {
        if windows_marks::ask(&slot.bits) {
            port.queue_mark(slot);
        }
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
            ptr::null_mut(),
            None,
        )
    };
    if rc != 0 {
        return None;
    }
    found
}

/// The completion port of one session's waits, shared by the session's waits and its wakers: the
/// run of slots it keeps, what it knows beside them, and whether a thread dequeues it now.
pub(crate) struct Port {
    port: CompletionPort,
    state: wz_host_sync::Mutex<Ready>,
    /// Woken when a dequeue put what it took on its slots, and when it ended.
    turn: wz_host_sync::Condvar,
    /// Whether the packet of each of [`WAKES`] is queued and not yet taken, so a burst of wakes
    /// posts one. A wait names a wake by the place of its word here, which no other live port has.
    wake_posted: [AtomicBool; WAKES.len()],
    /// The run of slots kept for the session's handles ([`Self::keep_slots`]); null before, and
    /// for an owner's port.
    run: AtomicPtr<Run>,
}

/// The keys of a port's own wakes: the one its session's reader parks on, and the bell of the sends
/// that wait for their links' room (`LinkWaits::bell`).
const WAKES: [usize; 2] = [WAKE_KEY, BELL_KEY];

/// Which of [`WAKES`] `key` is, `None` for a slot's.
fn wake_of(key: usize) -> Option<usize> {
    WAKES.iter().position(|wake| *wake == key)
}

/// What a port knows beside its slots, read with its lock held.
pub(crate) struct Ready {
    /// Whether each of [`WAKES`] was taken off the port and not yet read by a wait that names it.
    woken: [bool; WAKES.len()],
    /// Whether a thread is in the port's dequeue.
    dequeuing: bool,
}

impl Ready {
    /// Read the wake of `key`: a wait that names it took it. Nothing of a slot's key.
    pub(crate) fn take_wake(&mut self, key: usize) {
        if let Some(woken) = wake_of(key).and_then(|wake| self.woken.get_mut(wake)) {
            *woken = false;
        }
    }
}

/// A holder of a port: the session's waits, each socket the port holds a slot for, and each waker of
/// its wake hold it, whichever goes last.
#[derive(Clone)]
pub(crate) struct HeldPort(Shared<Port>);

impl core::ops::Deref for HeldPort {
    type Target = Port;

    fn deref(&self) -> &Port {
        &self.0
    }
}

impl HeldPort {
    /// A port of its own: the system's code where it makes none (`CompletionPort::new`), or the
    /// bytes the heap had no room for.
    pub(crate) fn made() -> Result<Self, LinksRefused> {
        let port = CompletionPort::new().map_err(|code| LinksRefused::NoWait { code })?;
        let held = Shared::try_boxed(Port {
            port,
            state: wz_host_sync::Mutex::new(Ready {
                woken: [false; WAKES.len()],
                dequeuing: false,
            }),
            turn: wz_host_sync::Condvar::new(),
            wake_posted: [const { AtomicBool::new(false) }; WAKES.len()],
            run: AtomicPtr::new(ptr::null_mut()),
        });
        held.map(Self).map_err(|_| LinksRefused::NoMemory {
            bytes: Shared::<Port>::layout().size(),
        })
    }

    /// A waker that posts the port's wake, from any thread, and holds the port.
    pub(crate) fn waker(&self) -> core::task::Waker {
        Shared::into_waker(self.0.clone())
    }

    /// A waker that posts the port's bell, from any thread, and holds the port; `None` where the
    /// heap had no room for it.
    pub(crate) fn bell(&self) -> Option<core::task::Waker> {
        let bell = Shared::try_boxed(Bell(self.clone())).ok()?;
        Some(Shared::into_waker(bell))
    }

    /// Keep a slot for each of `links` handles the session's waits may hold at once: a run a closed
    /// session left, of as many slots or more, or one made now. Asked once, as the session opens;
    /// a later ask keeps what the first kept. The bytes asked for where the system maps none, and
    /// nothing kept: the port then holds no socket, and its waits look at each.
    pub(crate) fn keep_slots(&self, links: usize) -> Result<(), LinksRefused> {
        if links == 0 || !self.run.load(Ordering::Acquire).is_null() {
            return Ok(());
        }
        let left = Port::vacant_run(&mut SLOTS.lock(), links);
        let run = match left {
            Some(run) => run,
            None => Run::made(links)?,
        };
        {
            let _slots = SLOTS.lock();
            run.port
                .store(Shared::as_ptr(&self.0).as_ptr(), Ordering::Release);
        }
        self.run
            .store(ptr::from_ref(run).cast_mut(), Ordering::Release);
        Ok(())
    }
}

impl Port {
    /// The vacant run of the fewest slots that are at least `links`, out of the vacant ones.
    fn vacant_run(vacant: &mut Vacant, links: usize) -> Option<&'static Run> {
        // The best run so far, and the run before it in the list.
        let mut best: Option<(&'static Run, Option<&'static Run>)> = None;
        let mut before: Option<&'static Run> = None;
        let mut next = vacant.first;
        // SAFETY: a run is never given back.
        while let Some(run) = unsafe { next.as_ref() } {
            let fewer = match best {
                Some((kept, _)) => run.slots.len() < kept.slots.len(),
                None => true,
            };
            if run.slots.len() >= links && fewer {
                best = Some((run, before));
            }
            before = Some(run);
            next = run.next_vacant.load(Ordering::Relaxed);
        }
        let (run, before) = best?;
        let after = run.next_vacant.load(Ordering::Relaxed);
        match before {
            Some(before) => before.next_vacant.store(after, Ordering::Relaxed),
            None => vacant.first = after,
        }
        Some(run)
    }

    /// What a wait names the port's wake of `key`, one of [`WAKES`], by.
    pub(crate) fn wake_id(&self, key: usize) -> usize {
        wake_of(key)
            .and_then(|wake| self.wake_posted.get(wake))
            .map_or(0, |posted| ptr::from_ref(posted) as usize)
    }

    /// The key of the port's wake a wait names by `id` ([`Self::wake_id`]), `None` for no wake of
    /// this port's.
    pub(crate) fn wake_key(&self, id: usize) -> Option<usize> {
        WAKES.into_iter().find(|key| self.wake_id(*key) == id)
    }

    /// Post the wake of `key`, one of [`WAKES`], once while one is queued.
    fn post_wake(&self, key: usize) {
        let Some(posted) = wake_of(key).and_then(|wake| self.wake_posted.get(wake)) else {
            return;
        };
        if !posted.swap(true, Ordering::AcqRel) && !self.port.post(key) {
            posted.store(false, Ordering::Release);
        }
    }

    /// Have the next wait answer `slot`'s socket, through the port, so a dequeue under way ends
    /// for it, unless the socket's read looks at it first ([`MARKED`]). A packet of an earlier mark
    /// still queued tells of this one ([`windows_marks`]). A packet the system refuses leaves the
    /// socket to the next completion or the wait's bound.
    fn mark(&self, slot: &'static Slot) {
        if self.with_state(|_| windows_marks::ask(&slot.bits)) {
            self.queue_mark(slot);
        }
    }

    /// Queue the packet of a mark [`windows_marks::ask`] asked for.
    fn queue_mark(&self, slot: &'static Slot) {
        slot.owe();
        if !self.port.post(slot.key.load(Ordering::Relaxed)) {
            windows_marks::refused(&slot.bits);
            slot.paid();
        }
    }

    /// The key `socket` is associated under, where the port holds it: one of this module's it
    /// associated, whose value is not dropped.
    pub(crate) fn held_key(&self, socket: usize) -> Option<usize> {
        self.found(socket)
            .filter(|slot| slot.has(HELD) && slot.on(self))
            .map(|slot| slot.key.load(Ordering::Relaxed))
    }

    /// Whether the port holds `socket` ([`Self::held_key`]).
    pub(crate) fn holds(&self, socket: usize) -> bool {
        self.held_key(socket).is_some()
    }

    /// Whether `key` was taken off the port and not yet read: a socket's until its next read finds
    /// its operation standing, a wake's until a wait that names it finds it. `key` is one of
    /// [`WAKES`] or one [`Self::held_key`] answered.
    pub(crate) fn ready(&self, state: &Ready, key: usize) -> bool {
        if let Some(wake) = wake_of(key) {
            return state.woken.get(wake).copied().unwrap_or(false);
        }
        // SAFETY: a key a slot had.
        let slot = unsafe { Slot::of_key(key) };
        slot.key.load(Ordering::Relaxed) == key && self.ready_slot(state, slot)
    }

    /// Whether `slot`'s socket is held on this port and ready.
    fn ready_slot(&self, _state: &Ready, slot: &Slot) -> bool {
        slot.life.load(Ordering::Relaxed) == TAKEN
            && slot.has(HELD)
            && slot.has(READY)
            && slot.on(self)
    }

    /// Whether `key`, one [`Self::held_key`] answered, names a socket whose send completed and
    /// whose write has not read it since ([`Slot::room`]): room, as a wait for it asks.
    pub(crate) fn room(&self, state: &Ready, key: usize) -> bool {
        if wake_of(key).is_some() {
            return false;
        }
        // SAFETY: a key a slot had.
        let slot = unsafe { Slot::of_key(key) };
        slot.key.load(Ordering::Relaxed) == key && self.room_slot(state, slot)
    }

    /// [`Self::room`] of `slot`, which a socket holds.
    fn room_slot(&self, _state: &Ready, slot: &Slot) -> bool {
        slot.life.load(Ordering::Relaxed) == TAKEN && slot.has(HELD) && slot.room() && slot.on(self)
    }

    /// Whether a wait for `socket`'s room is told by this port, as a completion of its send
    /// ([`Slot::room_told`]); one that is not is looked at.
    pub(crate) fn tells_room(&self, socket: usize) -> bool {
        self.found(socket)
            .is_some_and(|slot| slot.on(self) && slot.room_told())
    }

    /// The slot `socket` holds, looked for in the port's own run where it keeps one: a socket on a
    /// session's port is of that session's run, so its waits read as many slots as its links. An
    /// owner's port, which keeps no run, looks among every run's.
    fn found(&self, socket: usize) -> Option<&'static Slot> {
        // SAFETY: a run is never given back.
        match unsafe { self.run.load(Ordering::Acquire).as_ref() } {
            Some(run) if socket != ws::INVALID_SOCKET => run.holding(&SLOTS.lock(), socket),
            Some(_) => None,
            None => find(socket),
        }
    }

    /// Take `slot` out of the ready ones, and answer the marks posted for it: its read looks at
    /// it now.
    fn forget(&self, slot: &Slot) {
        self.with_state(|_| {
            slot.set(READY, false);
            slot.set(MARKED, false);
        });
    }

    /// Have `slot` ready with no packet: the socket's own reader, the one thread that waits on it
    /// next, finds it so before it dequeues.
    fn keep(&self, slot: &Slot) {
        self.with_state(|_| slot.set(READY, true));
    }

    /// Take `slot`'s socket out of the port: its value is dropped, or it has no `AcceptEx` to
    /// wait on. Its operation's packet is still told to have landed, which the drop's end of it
    /// waits for, until [`Self::let_go`].
    fn release(&self, slot: &Slot) {
        self.with_state(|_| {
            slot.set(HELD, false);
            slot.set(READY, false);
        });
    }

    /// Forget all of `slot`'s socket, whose drop has ended what stood, before its handle is
    /// closed.
    fn let_go(&self, slot: &Slot) {
        self.with_state(|_| {
            slot.set(UNSKIPPED, false);
            slot.set(LANDED, false);
            slot.set(SENT, false);
        });
    }

    /// Forget that `slot`'s last operation of the landing bit `landing` landed, as the next is
    /// posted.
    fn unland(&self, slot: &Slot, landing: u8) {
        self.with_state(|_| slot.set(landing, false));
    }
}

impl HeldPort {
    /// Associate `socket` with the port, once, in a slot of the port's run: whether the port holds
    /// it. A socket another port holds, a handle that is no stream or datagram socket, one the
    /// system refused and one past the slots the session kept are not held, and their waits look
    /// at them. Every socket a wait names on this platform is one of this module's, whose drop
    /// gives the slot back ([`Posted::end`]). Its first read since is made with the socket held, so
    /// the wait answers it at once.
    pub(crate) fn hold(&self, socket: usize) -> bool {
        self.hold_with(socket, true)
    }

    /// [`Self::hold`], giving the socket the skip of a completion in place where `skip` and its
    /// providers allow. The slot is taken and the socket associated with [`SLOTS`]' lock held, which
    /// the socket's drop takes to give the slot back, so the association never names a closed
    /// handle.
    fn hold_with(&self, socket: usize, skip: bool) -> bool {
        // SAFETY: a run is never given back.
        let Some(run): Option<&'static Run> =
            (unsafe { self.run.load(Ordering::Acquire).as_ref() })
        else {
            return false;
        };
        if let Some(slot) = find(socket) {
            return self.holds_found(slot);
        }
        let Some(protocol) = protocol_of(socket) else {
            return false;
        };
        let vacant = SLOTS.lock();
        if let Some(slot) = find_in(&vacant, socket) {
            drop(vacant);
            return self.holds_found(slot);
        }
        let Some(slot) = run.take(&vacant) else {
            return false;
        };
        debug_assert_eq!(
            slot.owed.load(Ordering::SeqCst),
            0,
            "a slot is given to a socket only once every packet that named it was dequeued"
        );
        let generation = slot.key.load(Ordering::Relaxed).wrapping_add(1) & GENERATION;
        let key = ptr::from_ref(slot) as usize | generation;
        slot.key.store(key, Ordering::Release);
        slot.socket.store(socket, Ordering::Relaxed);
        slot.protocol.store(protocol, Ordering::Relaxed);
        slot.standing.store(IDLE, Ordering::Relaxed);
        slot.sending.store(IDLE, Ordering::Relaxed);
        slot.bits.store(0, Ordering::Relaxed);
        slot.skips.store(false, Ordering::Relaxed);
        slot.stuck_read.store(false, Ordering::Relaxed);
        slot.stuck_write.store(false, Ordering::Relaxed);
        slot.refused.store(false, Ordering::Relaxed);
        slot.accepting.store(ACCEPT_UNASKED, Ordering::Relaxed);
        slot.taken.store(ws::INVALID_SOCKET, Ordering::Relaxed);
        #[cfg(feature = "host-multicast")]
        slot.noticed.store(false, Ordering::Relaxed);
        #[cfg(feature = "owner-ports")]
        {
            slot.away.store(ptr::null_mut(), Ordering::Relaxed);
            slot.returning.store(false, Ordering::Relaxed);
        }
        slot.life.store(TAKEN, Ordering::Release);
        // The socket keeps a count of the port until its drop gives it back ([`Posted::end`]), so
        // the port stands while its slot is read.
        let _ = Shared::into_raw(self.0.clone());
        let in_place = self.port.associate(socket, key, protocol, skip);
        drop(vacant);
        let Ok(in_place) = in_place else {
            slot.refused.store(true, Ordering::Relaxed);
            return false;
        };
        let skips = in_place == InPlace::Skipped;
        slot.skips.store(skips, Ordering::Relaxed);
        self.with_state(|_| {
            slot.set(HELD, true);
            slot.set(UNSKIPPED, !skips);
        });
        self.mark(slot);
        true
    }
}

impl Port {
    /// [`Self::holds_slot`] of a slot found by its socket: one returning to its session's port
    /// ([`begin_return`]) is held once its return is finished, which this look asks for, and is
    /// looked at until then.
    fn holds_found(&self, slot: &'static Slot) -> bool {
        #[cfg(feature = "owner-ports")]
        finish_return(slot);
        !returning(slot) && self.holds_slot(slot)
    }

    /// Whether `slot`, which a socket holds, is held by this port.
    fn holds_slot(&self, slot: &Slot) -> bool {
        !slot.refused.load(Ordering::Relaxed)
            && ptr::eq(slot.run().port.load(Ordering::Acquire), self)
    }

    /// Run `f` over what the port knows, with its lock held.
    pub(crate) fn with_state<R>(&self, f: impl FnOnce(&mut Ready) -> R) -> R {
        f(&mut self.state.lock())
    }

    /// Whether a thread is in the port's dequeue now.
    #[cfg(test)]
    pub(crate) fn is_dequeued(&self) -> bool {
        self.with_state(|state| state.dequeuing)
    }

    /// Wait up to `timeout_us` for `found` to answer yes of what the port knows: at once when it
    /// does already. The thread dequeues the port while no other does, and sleeps on the port's
    /// condition while one does, so each completion is marked on its slot by whichever thread took
    /// it. A wait of no time still takes what is queued. The time is read on the performance
    /// counter, as the session's timers are, and the port's timer ends the dequeue at it
    /// (`CompletionPort::dequeue_until`); one that ends before it there dequeues again for what
    /// is left, so a wait that found nothing has lasted the time it was asked for on the clock the
    /// session reads.
    pub(crate) fn wait_for(&self, timeout_us: u64, found: impl Fn(&Ready) -> bool) {
        self.wait_until(timeout_us, &found);
    }

    /// [`Self::wait_for`]'s body. Out of line, and what it waits for read through a reference:
    /// every wait of the port, a session's, a room's and a settle's, is this one loop.
    #[inline(never)]
    fn wait_until(&self, timeout_us: u64, found: &dyn Fn(&Ready) -> bool) {
        let deadline =
            wz_host_sync::monotonic_ns().saturating_add(timeout_us.saturating_mul(1_000));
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
            let mut entries = [MaybeUninit::uninit(); DEQUEUED];
            let taken = self.port.dequeue_until(&mut entries, deadline);
            state = self.state.lock();
            state.dequeuing = false;
            self.mark_taken(&mut state, taken);
            self.turn.notify_all();
        }
    }

    /// Mark what was taken off the port, with its lock held: its wakes, and each packet on the slot
    /// its key names, a mark only while no read has looked at the socket since it was posted, and
    /// only on a slot whose socket is on this port. Each packet of a slot is paid
    /// ([`Slot::paid`]), so a slot whose socket went is free once its last is taken. A packet whose
    /// generation is not its slot's names a socket that went before: none is, since a slot is not
    /// given to another socket while one is owed, and one found anyway is dropped unread.
    fn mark_taken(&self, state: &mut Ready, taken: &[OVERLAPPED_ENTRY]) {
        for entry in taken {
            let key = entry.lpCompletionKey;
            if let Some(wake) = wake_of(key) {
                if let (Some(posted), Some(woken)) =
                    (self.wake_posted.get(wake), state.woken.get_mut(wake))
                {
                    posted.store(false, Ordering::Release);
                    *woken = true;
                }
                continue;
            }
            // SAFETY: every key a port is associated or posted under is a slot's.
            let slot = unsafe { Slot::of_key(key) };
            if slot.key.load(Ordering::Acquire) != key {
                debug_assert!(false, "a packet outlived the socket its slot held");
                continue;
            }
            if slot.life.load(Ordering::Relaxed) == TAKEN && slot.on(self) {
                // A packet that names an operation, not a mark.
                let operation = !entry.lpOverlapped.is_null();
                // A send's tells of room (`Slot::room`), not of input, and answers no mark.
                let sent = ptr::eq(entry.lpOverlapped, slot.tx_op.get());
                let tells = if operation {
                    !sent
                } else {
                    windows_marks::taken(&slot.bits)
                };
                if tells && slot.has(HELD) {
                    slot.set(READY, true);
                }
                if operation && slot.has(UNSKIPPED) {
                    slot.set(Slot::landing(if sent { Op::Write } else { Op::Read }), true);
                }
            }
            slot.paid();
        }
    }

    /// Take what is queued on the port, with no wait, and pay each slot's packet: the port's last
    /// reader is going, and nothing reads what it holds after.
    fn drain(&self) {
        let mut entries = [MaybeUninit::uninit(); DEQUEUED];
        loop {
            let taken = self.port.dequeue(&mut entries, 0);
            if taken.is_empty() {
                break;
            }
            // Marked as a wait marks them, so an operation a socket still holds is done once read,
            // on whichever port its socket is read on after: a socket returning to its session's
            // port from an owner's that went, its send's packet taken here. No wake is kept.
            let mut state = self.state.lock();
            let woken = state.woken;
            self.mark_taken(&mut state, taken);
            state.woken = woken;
        }
        for posted in &self.wake_posted {
            posted.store(false, Ordering::Release);
        }
    }
}

// The port goes once no socket holds a slot of its run (each keeps a count of it): what is still
// queued names slots whose sockets went, and is paid, and the run is kept for the next open once
// every slot of it is free.
impl Drop for Port {
    fn drop(&mut self) {
        self.drain();
        // SAFETY: a run is never given back.
        let run: Option<&'static Run> = unsafe { self.run.load(Ordering::Acquire).as_ref() };
        if let Some(run) = run {
            let mut vacant = SLOTS.lock();
            run.port.store(ptr::null_mut(), Ordering::Release);
            if run.busy.load(Ordering::Relaxed) == 0 {
                run.vacate(&mut vacant);
            }
        }
    }
}

/// Move `slot`'s socket, held by its session's port, to the owner's port `to`, or back to its
/// session's for `None`: whether its completions go there from now on; with `leaving`, only where
/// the socket is on that port now, so a set lets go of none another set took from it. Its caller
/// holds what reads the socket (the face's read slot), so no read of it runs beside the move. What
/// stands on it is ended first, on the port it leaves: a receive that completed keeps its bytes,
/// and the landing of its packet, as the completed receive the next read takes; an armed receive of
/// no bytes is ended, and the next read arms it again. The socket keeps its key on every port, so a
/// mark still queued on the port it left is paid there. A socket whose send stands stays where it
/// is until the send completed ([`Move::SendStands`]); a socket stuck, a listener's, one no
/// session's port holds or one the system refuses to move stays where it is ([`Move::Refused`]).
/// A move made ends a return ([`begin_return`]).
#[cfg(feature = "owner-ports")]
fn move_socket(slot: &'static Slot, to: Option<&'static Port>, leaving: Option<&Port>) -> Move {
    let _moving = slot.moving.lock();
    if slot.life.load(Ordering::Acquire) != TAKEN {
        return Move::Refused;
    }
    let (Some(home), Some(from)) = (slot.home(), slot.port()) else {
        return Move::Refused;
    };
    if leaving.is_some_and(|leaving| !ptr::eq(from, leaving)) {
        return Move::Refused;
    }
    let target: &Port = match to {
        Some(owner) => owner,
        None => home,
    };
    if ptr::eq(from, target) {
        slot.returning.store(false, Ordering::Release);
        return Move::Made;
    }
    if slot.stuck() {
        return Move::Refused;
    }
    // The system refuses to move a socket while an operation of it stands, and a send of a live
    // link is never cancelled: one standing stays on the port it was posted to until it completed
    // there. One that completed and landed moves, what it completed with read on the new port.
    if slot.room_told() && !from.with_state(|_| slot.done_in(Op::Write)) {
        return Move::SendStands;
    }
    match slot.standing.load(Ordering::Relaxed) {
        IDLE => {}
        READ => {
            if slot.settle_read().is_none() {
                return Move::Refused;
            }
        }
        ARM => {
            if !slot.end_standing(Op::Read) {
                return Move::Refused;
            }
        }
        // A listener's accept: no thread of the team owns a port.
        _ => return Move::Refused,
    }
    let socket = slot.socket.load(Ordering::Relaxed);
    let was = if slot.skips.load(Ordering::Relaxed) {
        InPlace::Skipped
    } else {
        InPlace::Queued
    };
    let Ok(in_place) = target
        .port
        .take_over(socket, slot.key.load(Ordering::Relaxed), was)
    else {
        // What stood was ended: the next wait on the port it stays on looks at it again.
        from.mark(slot);
        return Move::Refused;
    };
    // Nothing stands on the socket, so no receive is posted before the slot reads the skip the
    // move left on it.
    let skips = in_place == InPlace::Skipped;
    slot.skips.store(skips, Ordering::Relaxed);
    let away = match to {
        None => ptr::null_mut(),
        Some(_) => ptr::from_ref(target).cast_mut(),
    };
    // What the slot knows of its port (held, landed) goes with it, the skip as the move left it.
    // Moved with the lock of the port it leaves held, which a dequeue of that port marks its slots
    // under, so none of it marks the socket once moved.
    from.with_state(|_| {
        slot.set(READY, false);
        slot.set(UNSKIPPED, !skips);
        // A mark's packet left on this port is paid there and tells of nothing: the next is queued
        // on the port the socket goes to.
        slot.set(windows_marks::QUEUED, false);
        slot.away.store(away, Ordering::Release);
    });
    slot.returning.store(false, Ordering::Release);
    // Its first read on the new port is made at once, which posts what stands there next.
    target.mark(slot);
    Move::Made
}

/// What a move of a socket between ports did ([`move_socket`]).
#[cfg(feature = "owner-ports")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    /// Its completions go to the port asked for from now on.
    Made,
    /// A send of it stands: it stays where it is, as it was, until the send completed.
    SendStands,
    /// It stays where it is, as it was or with what stood ended.
    Refused,
}

/// Start the return of `slot`'s socket to its session's port, let go of by its owner while a send
/// of it stood ([`Move::SendStands`]): it stays on the owner's port, held by no set, until that
/// send's end, which nothing waits for and nothing cancels, and meanwhile posts nothing, so its
/// reads are made in the call and its session's waits look at it, as at a socket no port holds.
/// What reads stood is ended now, as a move ends it: the caller holds what reads the socket. The
/// first look of its session at it that finds the send ended moves it ([`finish_return`]).
#[cfg(feature = "owner-ports")]
fn begin_return(slot: &'static Slot) {
    {
        let _moving = slot.moving.lock();
        match slot.standing.load(Ordering::Relaxed) {
            // A receive that completed keeps its bytes for the next read, as across a move.
            READ => {
                slot.settle_read();
            }
            ARM => {
                slot.end_standing(Op::Read);
            }
            _ => {}
        }
        slot.returning.store(true, Ordering::Release);
    }
    wz_session_core::diag_debug!(
        target: wz_session_core::diag::LINK_TARGET,
        "socket {:#x} let go of with its send standing on thread {}: it returns once the send ended",
        slot.socket.load(Ordering::Relaxed),
        thread_id()
    );
    finish_return(slot);
}

/// Finish the return of `slot`'s socket ([`begin_return`]) once its send ended: the send's
/// packet, where it is still queued on the owner's port, is taken with no wait, and the socket is
/// moved to its session's port. Whether it is no longer returning. Asked by its session's looks at
/// it, its waits' (`Port::hold`) and its read's, which hold what reads it, as a move needs, so
/// the return ends at the first of them after the send's end whether the link writes again or
/// not.
#[cfg(feature = "owner-ports")]
fn finish_return(slot: &'static Slot) -> bool {
    if !slot.returning.load(Ordering::Acquire) {
        return true;
    }
    let Some(from) = slot.port() else {
        return false;
    };
    from.wait_for(0, |_| !slot.room_told() || slot.done_in(Op::Write));
    move_socket(slot, None, Some(from)) == Move::Made
}

/// Whether `slot`'s socket is returning to its session's port ([`begin_return`]), which posts
/// nothing meanwhile.
#[cfg(feature = "owner-ports")]
fn returning(slot: &Slot) -> bool {
    slot.returning.load(Ordering::Acquire)
}

/// No socket returns to its session's port in a build without `owner-ports`.
#[cfg(not(feature = "owner-ports"))]
fn returning(_slot: &Slot) -> bool {
    false
}

/// Take `slot` out of the set that holds it, if one does: its socket goes.
#[cfg(feature = "owner-ports")]
fn unhold(slot: &'static Slot) {
    let place = slot.owner_place.load(Ordering::Acquire);
    if let Some(held) = OWNER_HELD.get(place) {
        let mut chain = held.lock();
        if slot.owner_place.load(Ordering::Relaxed) == place {
            unlink(&mut chain, slot);
        }
    }
}

/// Put `slot` first in `chain`, the chain of the set at `place`, with its lock held.
#[cfg(feature = "owner-ports")]
fn link(chain: &mut Chain, place: usize, slot: &'static Slot) {
    slot.owner_prev.store(ptr::null_mut(), Ordering::Relaxed);
    slot.owner_next
        .store(chain.first.cast_mut(), Ordering::Relaxed);
    // SAFETY: a slot is never given back.
    if let Some(first) = unsafe { chain.first.as_ref() } {
        first
            .owner_prev
            .store(ptr::from_ref(slot).cast_mut(), Ordering::Relaxed);
    }
    chain.first = slot;
    slot.owner_place.store(place, Ordering::Release);
}

/// Take `slot` out of `chain`, which holds it, with its lock held.
#[cfg(feature = "owner-ports")]
fn unlink(chain: &mut Chain, slot: &'static Slot) {
    let prev = slot.owner_prev.load(Ordering::Relaxed);
    let next = slot.owner_next.load(Ordering::Relaxed);
    // SAFETY: a slot is never given back.
    match unsafe { prev.as_ref() } {
        Some(prev) => prev.owner_next.store(next, Ordering::Relaxed),
        None => chain.first = next,
    }
    // SAFETY: as above.
    if let Some(next) = unsafe { next.as_ref() } {
        next.owner_prev.store(prev, Ordering::Relaxed);
    }
    slot.owner_prev.store(ptr::null_mut(), Ordering::Relaxed);
    slot.owner_next.store(ptr::null_mut(), Ordering::Relaxed);
    slot.owner_place.store(NO_OWNER, Ordering::Release);
}

/// Each slot of `chain` in turn, with its lock held, until `f` answers `true`: whether one did.
#[cfg(feature = "owner-ports")]
fn any_held(chain: &Chain, mut f: impl FnMut(&'static Slot) -> bool) -> bool {
    let mut next = chain.first;
    loop {
        // SAFETY: a slot is never given back.
        let Some(slot): Option<&'static Slot> = (unsafe { next.as_ref() }) else {
            return false;
        };
        if f(slot) {
            return true;
        }
        next = slot.owner_next.load(Ordering::Relaxed);
    }
}

/// The readiness set of a thread of the process's pool that owns faces (`LinkWaits::ready_set`):
/// a port of [`OWNERS`], which each held face's socket is moved to from wherever it is as it is
/// held, whatever its session, and back to its session's port as it is let go of. Its wait is that
/// port's dequeue, and what it answers stays ready until the socket's read finds its receive
/// standing, so readiness is level as on a session's port. The sockets it holds are linked through
/// their slots ([`OWNER_HELD`]), so holding one takes nothing of the heap. A link that asks for room
/// bounds the wait at a look, as a session's wait bounds one.
#[cfg(feature = "owner-ports")]
pub(crate) struct OwnerSet {
    /// This set's port, one of [`OWNERS`].
    port: &'static Port,
    /// The place of [`Self::port`] among [`OWNERS`], and of its chain among [`OWNER_HELD`].
    place: usize,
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
            None => HeldPort::made().ok().map(|port| owner.get_or_init(|| port)),
        });
        let Some(port) = port else {
            if let Some(taken) = OWNERS_TAKEN.get(place) {
                taken.store(false, Ordering::Release);
            }
            return None;
        };
        Some(Self { port, place })
    }

    /// The chain of the slots the set holds.
    fn held(&self) -> &'static wz_host_sync::Mutex<Chain> {
        // SAFETY: a set's place is one of [`OWNERS`]', which [`OWNER_HELD`] has as many of.
        unsafe { OWNER_HELD.get_unchecked(self.place) }
    }
}

#[cfg(feature = "owner-ports")]
impl wz_runtime_coop::session_drive::ReadySet for OwnerSet {
    fn hold(&self, on: wz_runtime_coop::session_drive::WaitOn, key: usize, room: bool) -> bool {
        let wz_runtime_coop::session_drive::WaitOn::Socket(socket) = on else {
            return false;
        };
        let Some(slot) = find(socket) else {
            return false;
        };
        {
            let _chain = self.held().lock();
            if slot.owner_place.load(Ordering::Relaxed) == self.place {
                slot.owner_key.store(key, Ordering::Relaxed);
                slot.owner_room.store(room, Ordering::Relaxed);
                return true;
            }
        }
        // Moved with no chain's lock held: the move may wait for what stands to end.
        if move_socket(slot, Some(self.port), None) != Move::Made {
            return false;
        }
        // Taken from the set that held it before, a stuck owner's, whose let-go then finds it
        // gone.
        unhold(slot);
        let mut chain = self.held().lock();
        slot.owner_key.store(key, Ordering::Relaxed);
        slot.owner_room.store(room, Ordering::Relaxed);
        link(&mut chain, self.place, slot);
        true
    }

    fn let_go(&self, on: wz_runtime_coop::session_drive::WaitOn) {
        let wz_runtime_coop::session_drive::WaitOn::Socket(socket) = on else {
            return;
        };
        let Some(slot) = find(socket) else {
            return;
        };
        {
            let mut chain = self.held().lock();
            if slot.owner_place.load(Ordering::Relaxed) != self.place {
                return;
            }
            unlink(&mut chain, slot);
        }
        // Back only from this set's port: a set that took it from a stuck owner holds it now. One
        // whose send stands returns once the send ended, which no let-go waits for.
        if move_socket(slot, None, Some(self.port)) == Move::SendStands {
            begin_return(slot);
        }
    }

    fn wake(&self) {
        self.port.post_wake(WAKE_KEY);
    }

    fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
        let port = self.port;
        // Room is a completion the port is told of only where a send of the socket stands.
        let look = any_held(&self.held().lock(), |slot| {
            slot.owner_room.load(Ordering::Relaxed) && !slot.room_told()
        });
        let timeout_ms = if look { timeout_ms.min(1) } else { timeout_ms };
        port.wait_for(u64::from(timeout_ms).saturating_mul(1_000), |state| {
            port.ready(state, WAKE_KEY)
                || any_held(&self.held().lock(), |slot| {
                    port.ready_slot(state, slot)
                        || (slot.owner_room.load(Ordering::Relaxed) && port.room_slot(state, slot))
                })
        });
        port.with_state(|state| {
            state.take_wake(WAKE_KEY);
            let mut found = 0;
            any_held(&self.held().lock(), |slot| {
                let Some(place) = keys.get_mut(found) else {
                    return true;
                };
                let room = slot.owner_room.load(Ordering::Relaxed)
                    && (port.room_slot(state, slot)
                        || (!slot.room_told()
                            && super::poll_writable(slot.socket.load(Ordering::Relaxed), 0)));
                if port.ready_slot(state, slot) || room {
                    *place = slot.owner_key.load(Ordering::Relaxed);
                    found += 1;
                }
                false
            });
            found
        })
    }
}

// What the set still holds goes back to its session's port before the set's place is another's,
// so a face given to a thread that ended before it took it is read where its seat waits; what is
// still queued on the set's port names sockets it held, and is paid.
#[cfg(feature = "owner-ports")]
impl Drop for OwnerSet {
    fn drop(&mut self) {
        loop {
            let first = {
                let mut chain = self.held().lock();
                // SAFETY: a slot is never given back.
                let first: Option<&'static Slot> = unsafe { chain.first.as_ref() };
                if let Some(slot) = first {
                    unlink(&mut chain, slot);
                }
                first
            };
            let Some(slot) = first else {
                break;
            };
            if move_socket(slot, None, Some(self.port)) == Move::SendStands {
                begin_return(slot);
            }
        }
        self.port.drain();
        if let Some(taken) = OWNERS_TAKEN.get(self.place) {
            taken.store(false, Ordering::Release);
        }
    }
}

// The session's waker, which any thread wakes: one packet on the port while one is queued.
impl HeldWake for Port {
    fn wake_held(&self) {
        self.post_wake(WAKE_KEY);
    }
}

/// The bell of a session's port ([`HeldPort::bell`]), which holds the port.
struct Bell(HeldPort);

impl HeldWake for Bell {
    fn wake_held(&self) {
        self.0.post_wake(BELL_KEY);
    }
}

/// The sockets whose posted receive a call reaches now, so a test meets a second reader before it
/// reaches Winsock: the call beside another on one socket is refused.
#[cfg(test)]
pub(super) mod reads_under_way {
    use super::{ws, AtomicUsize, Ordering};

    const FREE: usize = ws::INVALID_SOCKET;
    static PLACES: [AtomicUsize; 64] = [const { AtomicUsize::new(FREE) }; 64];

    /// One call's place in the table, given back as the call returns.
    pub(in super::super) struct UnderWay(&'static AtomicUsize);

    impl Drop for UnderWay {
        fn drop(&mut self) {
            self.0.store(FREE, Ordering::SeqCst);
        }
    }

    /// Enter a call on `socket`; `None` beside another call on it. Each claims its place before
    /// it looks for the other, so of two at once one at least is refused.
    pub(in super::super) fn enter(socket: ws::SOCKET) -> Option<UnderWay> {
        let mine = PLACES
            .iter()
            .find(|place| {
                place
                    .compare_exchange(FREE, socket, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            })
            .expect("no more than a call for each of the test's threads");
        let under_way = UnderWay(mine);
        let met = PLACES
            .iter()
            .filter(|place| place.load(Ordering::SeqCst) == socket)
            .count();
        (met == 1).then_some(under_way)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv4Addr;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::vec::Vec;

    /// A bound for a wait whose test says what ends it: an hour.
    const HOUR_MS: u32 = 3_600_000;
    const HOUR_US: u64 = 3_600_000_000;

    std::thread_local! {
        /// Whether the thread's allocations are being counted.
        static COUNTING: Cell<bool> = const { Cell::new(false) };
        /// The thread's allocations counted.
        static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
    }

    /// A call that reaches a socket's receive beside another call on that socket is refused, a call
    /// on another socket is not, and once the first returned the socket is reached again. Turned red
    /// by a guard that lets two calls on one socket by, or keeps a place whose call returned.
    #[test]
    fn a_second_reach_of_a_sockets_receive_is_refused() {
        use super::reads_under_way::enter;
        // Names no socket is made with, which this test alone enters: a handle is a multiple of 4.
        const ONE: ws::SOCKET = 0x7fff_fff1;
        const OTHER: ws::SOCKET = 0x7fff_fff3;
        let first = enter(ONE);
        assert!(first.is_some());
        assert!(enter(ONE).is_none(), "beside the first");
        assert!(enter(OTHER).is_some(), "CONTROL: another socket");
        drop(first);
        assert!(enter(ONE).is_some(), "the first returned");
    }

    /// The system's allocator, which counts the allocations of a thread that asks it to
    /// ([`counted`]).
    struct Counting;

    impl Counting {
        fn note() {
            let _ = COUNTING.try_with(|on| {
                if on.get() {
                    let _ = ALLOCATIONS.try_with(|count| count.set(count.get().saturating_add(1)));
                }
            });
        }
    }

    // SAFETY: every call is handed on to the system's allocator unchanged.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            Self::note();
            // SAFETY: the caller's contract, handed on.
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            Self::note();
            // SAFETY: the caller's contract, handed on.
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            Self::note();
            // SAFETY: the caller's contract, handed on.
            unsafe { System.realloc(ptr, layout, new_size) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: the caller's contract, handed on.
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    /// The right to read the socket a test holds, which it reads on one thread.
    pub(super) fn own() -> ReadRight<'static> {
        // SAFETY: made for one read of the test's own socket, over before the next is made.
        unsafe { ReadRight::of_one_socket() }
    }

    /// The allocations this thread makes while `f` runs.
    fn counted(f: impl FnOnce()) -> u64 {
        ALLOCATIONS.with(|count| count.set(0));
        COUNTING.with(|on| on.set(true));
        f();
        COUNTING.with(|on| on.set(false));
        ALLOCATIONS.with(Cell::get)
    }

    /// A port that keeps `slots` slots.
    pub(super) fn port_keeping(slots: usize) -> HeldPort {
        let port = HeldPort::made().expect("a port");
        port.keep_slots(slots).expect("the system has the pages");
        port
    }

    /// A datagram socket bound to the loopback, and the address it is bound to.
    pub(super) fn bound_datagram_socket() -> (ws::SOCKET, SocketAddr) {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let socket = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a socket");
        let local = RawAddr::of(at);
        // SAFETY: `local` is a live socket address of the length passed.
        assert_eq!(unsafe { ws::bind(socket, local.as_ptr(), local.size()) }, 0);
        let bound = super::super::name_of(socket, ws::getsockname).expect("its address");
        (socket, bound)
    }

    /// A datagram socket bound to the loopback, its standing side, and a port that holds it.
    pub(super) fn held_datagram_socket() -> (HeldPort, Posted, ws::SOCKET) {
        let (socket, _) = bound_datagram_socket();
        let posted = Posted::datagram(socket);
        let port = port_keeping(4);
        assert!(port.hold(socket), "the port holds the socket");
        (port, posted, socket)
    }

    /// Send one datagram to `to` from `sender`.
    pub(super) fn send_from(sender: ws::SOCKET, to: SocketAddr) {
        let dest = RawAddr::of(to);
        // SAFETY: the bytes and `dest` are live for the call, lengths match.
        let sent = unsafe { ws::sendto(sender, b"one".as_ptr(), 3, 0, dest.as_ptr(), dest.size()) };
        assert_eq!(sent, 3);
    }

    /// Whether `port`'s wait over `socket` finds it ready within `timeout_ms`.
    fn finds(port: &Port, socket: ws::SOCKET, timeout_ms: u32) -> bool {
        let ready = |state: &Ready| {
            port.held_key(socket)
                .is_some_and(|key| port.ready(state, key))
        };
        port.wait_for(u64::from(timeout_ms).saturating_mul(1_000), ready);
        port.with_state(|state| ready(state))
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
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "CONTROL"
        );
        let slot = posted.slot().expect("held");
        assert!(!slot.settle(Op::Read, 1), "nothing completes the receive");
        slot.cancel(Op::Read);
        assert!(
            slot.settle(Op::Read, HOUR_MS),
            "the cancelled receive settles"
        );
        assert!(posted.end(), "nothing is left standing");
        close(socket);
    }

    /// A socket left stuck fails its read, posts nothing, and stays ready so the link reads the
    /// failure. Turned red by a read of a stuck socket that looks at or posts its receive again
    /// (`Ok(None)`), or one that forgets the socket's readiness.
    #[test]
    fn a_stuck_socket_fails_its_read_and_stays_ready() {
        let (port, posted, socket) = held_datagram_socket();
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is settled before the test ends.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "CONTROL"
        );
        let slot = posted.slot().expect("held");
        slot.stuck_read.store(true, Ordering::Relaxed);
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Err(ws::WSAETIMEDOUT))
        );
        let key = port.held_key(socket).expect("held");
        assert!(
            port.with_state(|state| port.ready(state, key)),
            "ready, so the wait after answers"
        );
        slot.stuck_read.store(false, Ordering::Relaxed);
        assert!(posted.end(), "a receive cancelled in time is ended");
        close(socket);
    }

    /// A socket's two operations are stuck apart: a send that did not settle refuses the next send
    /// and leaves the receive to stand, and a receive that did not settle fails the next read and
    /// leaves the send to go. CONTROL: the socket sends to itself. Turned red by one flag for both
    /// (`Slot::stuck_of` answering one), which fails the other's call too.
    #[test]
    fn a_stuck_send_leaves_the_receive_and_a_stuck_receive_the_send() {
        let (socket, at) = bound_datagram_socket();
        let to = RawAddr::of(at);
        // SAFETY: `to` is a live socket address of the length passed.
        assert_eq!(
            unsafe { ws::connect(socket, to.as_ptr(), to.size()) },
            0,
            "CONTROL: it sends to itself"
        );
        let posted = Posted::datagram(socket);
        let port = port_keeping(4);
        assert!(port.hold(socket), "the port holds the socket");
        let slot = posted.slot().expect("held");
        slot.stuck_of(Op::Write).store(true, Ordering::Relaxed);
        // SAFETY: bytes of the program's own, which outlive any send.
        assert_eq!(
            unsafe { posted.post_write(b"one") },
            Some(Err(ws::WSAETIMEDOUT)),
            "a stuck send refuses the next"
        );
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which the end below ends.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "the receive stands"
        );
        slot.stuck_of(Op::Write).store(false, Ordering::Relaxed);
        slot.stuck_of(Op::Read).store(true, Ordering::Relaxed);
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Err(ws::WSAETIMEDOUT)),
            "a stuck receive fails the read"
        );
        // SAFETY: as above.
        let sent = unsafe { posted.post_write(b"one") };
        assert!(matches!(sent, Some(Ok(_))), "the send goes: {sent:?}");
        slot.stuck_of(Op::Read).store(false, Ordering::Relaxed);
        assert!(posted.end(), "what stands ends in time");
        close(socket);
    }

    /// A socket whose end did not settle what stood is out of every look by its handle and of its
    /// port when the end returns, its handle still open for the drop to close: the close that ends
    /// the receive comes once no wait finds the slot by the handle's value, which the system may
    /// give the next socket made. CONTROL: the receive stands and the end did not settle it. Turned red by
    /// an end that closes the handle itself before it takes the slot out of the looks by handle
    /// (`Posted::end`).
    #[test]
    fn an_end_that_did_not_settle_leaves_the_close_to_the_drop_after_the_index() {
        let (port, posted, socket) = held_datagram_socket();
        let slot = posted.slot().expect("held");
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which the close below ends and a dequeue takes.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "CONTROL: it stands"
        );
        // As if another thread dequeued the port and had not put what it took: nothing settles.
        slot.skips.store(false, Ordering::Relaxed);
        port.with_state(|state| state.dequeuing = true);
        assert!(!posted.end(), "CONTROL: the end did not settle the receive");
        assert!(find(socket).is_none(), "no look by its handle finds it");
        assert!(!port.holds(socket), "out of the port");
        assert!(
            protocol_of(socket).is_some(),
            "the handle is still open, the drop's to close"
        );
        port.with_state(|state| state.dequeuing = false);
        close(socket);
        port.wait_for(HOUR_US, |_| slot.life.load(Ordering::SeqCst) == FREE);
        assert_eq!(
            slot.life.load(Ordering::SeqCst),
            FREE,
            "free once the close's packet was taken"
        );
    }

    /// A slot whose socket went with its receive still standing, as a socket whose cancel did not
    /// complete in time goes, is given to no other socket while the receive's packet is owed, and
    /// to the next socket, under another generation, once the handle's close completed the receive
    /// and a dequeue took its packet: no packet of a socket that went is read against the one
    /// after it. The run the port keeps may be one a session before left, of any count of slots,
    /// so every other slot of it is taken first. CONTROL: the receive stands, owed. Turned red by a
    /// slot given back as its socket goes whatever it owes (a socket held after takes it), or one
    /// never given back once its packets are paid.
    #[test]
    fn a_slot_is_given_to_no_other_socket_while_a_packet_of_its_socket_is_owed() {
        let port = port_keeping(1);
        let (socket, _) = bound_datagram_socket();
        let posted = Posted::datagram(socket);
        assert!(port.hold(socket), "CONTROL: a kept slot");
        let slot = posted.slot().expect("held");
        let first_key = slot.key.load(Ordering::Relaxed);
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which completes before the test ends.
        assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(None)));
        assert!(
            slot.owed.load(Ordering::SeqCst) >= 1,
            "CONTROL: the receive is owed its packet"
        );
        // The socket goes as one whose cancel never completed: out of the port, its receive left
        // standing, and the count it kept of the port given back.
        port.release(slot);
        release(slot);
        // SAFETY: the count the association took.
        drop(unsafe { Shared::from_raw(Shared::as_ptr(&port.0)) });
        assert_eq!(slot.life.load(Ordering::SeqCst), OWING);
        let mut others = Vec::new();
        loop {
            let (other, _) = bound_datagram_socket();
            let other_posted = Posted::datagram(other);
            if !port.hold(other) {
                close(other);
                break;
            }
            assert!(
                !ptr::eq(other_posted.slot().expect("held"), slot),
                "the slot is given to no socket while its packet is owed"
            );
            others.push((other, other_posted));
            assert!(
                others.len() <= 4096,
                "the run refuses a socket past its slots"
            );
        }
        // The handle's close ends the receive, which completes aborted to the port.
        close(socket);
        port.wait_for(HOUR_US, |_| slot.life.load(Ordering::SeqCst) == FREE);
        assert_eq!(
            slot.life.load(Ordering::SeqCst),
            FREE,
            "free once its packets were taken"
        );
        let (next, _) = bound_datagram_socket();
        let next_posted = Posted::datagram(next);
        assert!(port.hold(next), "given to the next socket");
        let again = next_posted.slot().expect("held");
        assert!(ptr::eq(again, slot), "the one free slot of the run");
        assert_ne!(
            again.key.load(Ordering::Relaxed),
            first_key,
            "under another generation"
        );
        assert!(next_posted.end());
        close(next);
        for (other, other_posted) in &others {
            assert!(other_posted.end());
            close(*other);
        }
    }

    /// A run's slots each lie on the generation's boundary, so no generation reaches into its
    /// slot's address, and each starts free, its handles the invalid one, chained free in order
    /// and naming its run. Turned red by a run laid off the slot's alignment, or by slots left as
    /// the system's fresh pages hand them (a socket of zero, which is a handle).
    #[test]
    fn a_runs_slots_lie_on_the_generations_boundary_and_start_free() {
        let run = Run::made(3).expect("the system has the pages");
        assert_eq!(run.slots.len(), 3);
        let mut next = run.free.load(Ordering::Relaxed);
        for slot in run.slots {
            assert_eq!(
                ptr::from_ref(slot) as usize & GENERATION,
                0,
                "a slot on the generation's boundary"
            );
            assert_eq!(slot.socket.load(Ordering::Relaxed), ws::INVALID_SOCKET);
            assert_eq!(slot.taken.load(Ordering::Relaxed), ws::INVALID_SOCKET);
            assert_eq!(slot.life.load(Ordering::Relaxed), FREE);
            assert!(
                ptr::eq(slot.run.load(Ordering::Relaxed), run),
                "the slot names its run"
            );
            assert!(ptr::eq(next, slot), "the free chain in the run's order");
            next = slot.next_free.load(Ordering::Relaxed);
        }
        assert!(next.is_null(), "the chain ends at the last slot");
        assert_eq!(run.busy.load(Ordering::Relaxed), 0);
    }

    /// A run is made of nothing of the heap. CONTROL: the run is made. Turned red by a run made of
    /// the heap, whose allocator would then honour the slot's alignment past its own.
    #[test]
    fn a_run_is_made_of_nothing_of_the_heap() {
        let mut made = None;
        let allocations = counted(|| made = Some(Run::made(4)));
        assert!(matches!(made, Some(Ok(_))), "CONTROL: the run is made");
        assert_eq!(allocations, 0, "a run takes nothing of the heap");
    }

    /// A run whose bytes overflow the address space, or that the system cannot map, is refused
    /// with the bytes it asked for, and nothing is kept. Turned red by a size that wraps (a run
    /// laid over a block too small for its slots) or a refusal that names other bytes.
    #[test]
    fn a_run_past_what_the_system_maps_is_refused() {
        assert_eq!(
            Run::made(usize::MAX).err(),
            Some(LinksRefused::NoMemory { bytes: usize::MAX })
        );
        let count = usize::MAX / size_of::<Slot>() - 1;
        let bytes = count * size_of::<Slot>() + size_of::<Run>();
        assert_eq!(
            Run::made(count).err(),
            Some(LinksRefused::NoMemory { bytes })
        );
    }

    /// The runs no session holds are taken by the fewest slots that fit what is asked, and none
    /// fits an ask past them all. Turned red by a take that keeps a run fewer than asked, or one
    /// that takes a larger run where a smaller fits.
    #[test]
    fn a_vacant_run_is_taken_by_the_fewest_slots_that_fit() {
        let mut vacant = Vacant { first: ptr::null() };
        let small = Run::made(2).expect("the system has the pages");
        let large = Run::made(8).expect("the system has the pages");
        large.vacate(&mut vacant);
        small.vacate(&mut vacant);
        assert!(Port::vacant_run(&mut vacant, 9).is_none(), "none of nine");
        let taken = Port::vacant_run(&mut vacant, 1).expect("one fits");
        assert!(ptr::eq(taken, small), "the fewest slots that fit");
        let taken = Port::vacant_run(&mut vacant, 1).expect("the other fits");
        assert!(ptr::eq(taken, large));
        assert!(vacant.first.is_null(), "both taken");
    }

    /// A socket is found by its handle in the run of the port that holds it, wherever that run lies
    /// among the runs made, and a port answers only its own: the process keeps no index of the
    /// handles. CONTROL: each port holds its socket. Turned red by a look that reads one run alone,
    /// or a port that answers a socket another port holds.
    #[test]
    fn a_socket_is_found_in_the_run_of_the_port_that_holds_it() {
        let (first, _) = bound_datagram_socket();
        let (second, _) = bound_datagram_socket();
        let (one, other) = (port_keeping(1), port_keeping(1));
        assert!(one.hold(first), "CONTROL: the first port holds its socket");
        assert!(
            other.hold(second),
            "CONTROL: the second port holds its socket"
        );
        assert!(find(first).is_some_and(|slot| slot.on(&one)));
        assert!(find(second).is_some_and(|slot| slot.on(&other)));
        assert!(one.holds(first) && other.holds(second));
        assert!(!one.holds(second), "a port answers only its own");
        assert!(!other.holds(first), "a port answers only its own");
        for socket in [first, second] {
            assert!(Posted::datagram(socket).end(), "nothing stands");
            assert!(find(socket).is_none(), "let go of, no look finds it");
            close(socket);
        }
    }

    /// Have `slot`'s socket read as one whose send stands, or whose standing send completed and
    /// landed, with no operation of the system's: nothing of the send is the system's to write.
    fn feign_send(port: &Port, slot: &Slot, completed: bool) {
        slot.fresh(Op::Write);
        if completed {
            // SAFETY: nothing stands of the send, so the structure is the test's to write.
            unsafe { (*slot.structure(Op::Write)).Internal = 0 };
            port.with_state(|_| slot.set(SENT, true));
        }
        slot.sending.store(SEND, Ordering::Release);
    }

    /// A wait for a socket's room gives back the count of the port it took on each way out: none
    /// taken where no port holds the socket or no send of it stands, and one given back once its
    /// time passed and once the send completed. CONTROL: the waits and the socket hold the port
    /// before. Turned red by a way out that keeps the count, or gives back one it did not take.
    #[test]
    fn a_wait_for_room_gives_its_count_back_on_every_way_out() {
        let (port, posted, socket) = held_datagram_socket();
        let slot = posted.slot().expect("held");
        assert_eq!(
            Shared::holders(&port.0),
            2,
            "CONTROL: the waits, the socket"
        );
        let (outside, _) = bound_datagram_socket();
        assert_eq!(Posted::wait_room(outside, 0), None, "no port holds it");
        close(outside);
        assert_eq!(Posted::wait_room(socket, 0), None, "no send stands");
        assert_eq!(Shared::holders(&port.0), 2, "none taken");
        feign_send(&port, slot, false);
        assert_eq!(Posted::wait_room(socket, 0), Some(false), "its time passed");
        assert_eq!(Shared::holders(&port.0), 2, "given back at the time");
        feign_send(&port, slot, true);
        assert_eq!(
            Posted::wait_room(socket, 0),
            Some(true),
            "the send completed"
        );
        assert_eq!(Shared::holders(&port.0), 2, "given back at the completion");
        assert!(posted.end(), "nothing stands");
        close(socket);
        assert_eq!(Shared::holders(&port.0), 1, "the waits alone");
    }

    /// A wait for a socket's room holds the port it sleeps on past the socket's end and its
    /// session's close: the port stands, and answers the wait, until the wait lets go of it. Turned
    /// red by a wait that reads the port through the slot and takes no count of it, or an end that
    /// gives back more than the socket's own.
    #[test]
    fn a_wait_for_room_holds_the_port_past_the_sockets_end_and_the_close() {
        let (port, posted, socket) = held_datagram_socket();
        let slot = posted.slot().expect("held");
        feign_send(&port, slot, false);
        let (found, held) = standing_send(socket).expect("a send stands");
        assert!(ptr::eq(found, slot), "the socket's slot");
        assert_eq!(
            Shared::holders(&port.0),
            3,
            "the waits, the socket and the wait for room"
        );
        feign_send(&port, slot, true);
        assert!(posted.end(), "the send ended");
        assert_eq!(Shared::holders(&port.0), 2, "the socket's given back");
        assert!(
            standing_send(socket).is_none(),
            "found by its value no more"
        );
        close(socket);
        drop(port);
        assert_eq!(Shared::holders(&held.0), 1, "the wait for room alone");
        assert!(
            ptr::eq(slot.run().port.load(Ordering::Acquire), &*held),
            "the run is still the port's"
        );
        assert!(
            held.with_state(|_| !slot.room_told()),
            "read through the port, no send stands any longer"
        );
    }

    /// Once a session's waits kept their slots, holding its sockets, posting, completing, reading,
    /// marking, dequeuing and letting the sockets go take nothing of the heap, over and over: each
    /// socket takes a slot the open kept and gives it back. CONTROL: each datagram is read. Turned
    /// red by a slot or a ready set made of the heap as a socket is held, or a
    /// socket held past the kept slots that takes one of the heap.
    #[test]
    fn a_session_holds_and_lets_go_of_its_sockets_with_nothing_of_the_heap() {
        let port = port_keeping(2);
        let (sender, _) = bound_datagram_socket();
        let sockets: Vec<(ws::SOCKET, SocketAddr, Posted)> = (0..4)
            .map(|_| {
                let (socket, at) = bound_datagram_socket();
                (socket, at, Posted::datagram(socket))
            })
            .collect();
        super::super::completion::keep_room_for_dequeues(1024);
        let mut read = 0;
        let allocations = counted(|| {
            for (socket, at, posted) in &sockets {
                assert!(port.hold(*socket), "a kept slot");
                let mut buf = [0u8; 16];
                // SAFETY: `buf` outlives the receive, which is ended before the loop moves on.
                assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(None)));
                send_from(sender, *at);
                assert!(
                    finds(&port, *socket, HOUR_MS),
                    "CONTROL: the receive completed"
                );
                // SAFETY: as above.
                if unsafe { posted.read(own(), &mut buf) } == Some(Ok(Some(3))) {
                    read += 1;
                }
                assert!(posted.end(), "the receive is ended in time");
            }
        });
        assert_eq!(read, sockets.len(), "CONTROL: each datagram is read");
        assert_eq!(
            allocations, 0,
            "nothing of the heap after the slots were kept"
        );
        for (socket, _, _) in &sockets {
            close(*socket);
        }
        close(sender);
    }

    /// On a socket not given the skip of a completion in place, a receive that completes in the
    /// call that posts it stands until its packet is dequeued: the read before a wait answers
    /// nothing, the wait answers the socket, and the read after it takes the datagram from the
    /// buffer. CONTROL: the datagram is queued before the post. Turned red by a completion in place
    /// read at once on such a socket (the first read answers the datagram while its packet is
    /// still queued, and the next post reuses the structure under it).
    #[test]
    fn a_completion_in_place_without_the_skip_stands_until_its_packet_is_dequeued() {
        let (socket, bound) = bound_datagram_socket();
        let posted = Posted::datagram(socket);
        let port = port_keeping(4);
        assert!(port.hold_with(socket, false), "held, with no skip");
        let slot = posted.slot().expect("held");
        assert!(!slot.skips.load(Ordering::Relaxed));
        let key = port.held_key(socket).expect("held");
        port.wait_for(0, |state| port.ready(state, key));
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let sender = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a sender");
        send_from(sender, bound);
        assert!(
            super::super::poll_readable(socket, -1),
            "CONTROL: the datagram is queued"
        );
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "it stands until its packet"
        );
        port.wait_for(HOUR_US, |state| port.ready(state, key));
        assert!(port.with_state(|_| slot.has(LANDED)));
        // SAFETY: as above.
        assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(Some(3))));
        assert_eq!(buf.get(..3), Some(&b"one"[..]));
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "posted again"
        );
        assert!(
            !port.with_state(|_| slot.has(LANDED)),
            "the new receive has not landed"
        );
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
        close(sender);
    }

    /// A mark the port gives back after the socket's read found its receive standing readies
    /// nothing, where one given back before any read readies the socket, as its first read is
    /// asked for. CONTROL: the hold's mark, dequeued before a read, readies it. Turned red by a
    /// dequeued mark that readies its socket whatever read came since ([`MARKED`] not asked in
    /// `Port::mark_taken`), which answers a wait for a socket with nothing to read.
    #[test]
    fn a_mark_its_read_answered_first_readies_nothing() {
        let (port, posted, socket) = held_datagram_socket();
        assert!(finds(&port, socket, HOUR_MS), "CONTROL: the hold's mark");
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(None)));
        port.mark(posted.slot().expect("held"));
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "the receive still stands"
        );
        assert!(
            !finds(&port, socket, 0),
            "the mark its read answered tells of nothing"
        );
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
    }

    /// A socket marked again and again before its port is dequeued is owed one packet, which readies
    /// it, and none is left once it is taken. Turned red by a mark that posts whatever is queued.
    #[test]
    fn a_socket_marked_again_is_owed_one_packet() {
        let (port, posted, socket) = held_datagram_socket();
        let slot = posted.slot().expect("held");
        for _ in 0..8 {
            port.mark(slot);
        }
        let owed = slot.owed.load(Ordering::SeqCst);
        let found = finds(&port, socket, HOUR_MS);
        let left = slot.owed.load(Ordering::SeqCst);
        assert!(posted.end(), "nothing stands");
        close(socket);
        assert_eq!(owed, 1, "the hold's mark and eight more");
        assert!(found, "the one packet readies the socket");
        assert_eq!(left, 0, "nothing is queued behind it");
    }

    /// A datagram socket bound to the loopback, held by a session's port: the port, the socket's
    /// standing side, the socket and the address it is bound to, and an owner's set.
    #[cfg(feature = "owner-ports")]
    pub(super) fn session_with_a_set() -> (HeldPort, Posted, ws::SOCKET, SocketAddr, OwnerSet) {
        let (socket, bound) = bound_datagram_socket();
        let posted = Posted::datagram(socket);
        let port = port_keeping(4);
        assert!(port.hold(socket), "the session's port holds the socket");
        let set = OwnerSet::made().expect("this host moves sockets between ports");
        (port, posted, socket, bound, set)
    }

    /// Send one datagram to `to` from a socket made for it, closed after.
    #[cfg(feature = "owner-ports")]
    pub(super) fn send_to(to: SocketAddr) {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let sender = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP).expect("a sender");
        send_from(sender, to);
        close(sender);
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
        assert_eq!(set.wait(&mut keys, HOUR_MS), 1);
        assert_eq!(keys.first(), Some(&41));
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which is ended before the test ends.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "posted on the set's port"
        );
        send_to(bound);
        assert_eq!(
            set.wait(&mut keys, HOUR_MS),
            1,
            "the set's wait takes the completion"
        );
        assert_eq!(keys.first(), Some(&41));
        // SAFETY: as above.
        assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(Some(3))));
        assert_eq!(buf.get(..3), Some(&b"one"[..]));
        assert!(!finds(&port, socket, 0), "not the session's");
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
            unsafe { posted.read(own(), &mut buf) },
            Some(Ok(None)),
            "CONTROL: it stands"
        );
        send_to(bound);
        assert!(finds(&port, socket, HOUR_MS), "CONTROL: it completed");
        assert!(set.hold(WaitOn::Socket(socket), 5, false));
        // SAFETY: as above.
        assert_eq!(
            unsafe { posted.read(own(), &mut buf) },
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
        assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(None)));
        send_to(bound);
        assert!(finds(&port, socket, HOUR_MS), "the session's port takes it");
        let mut keys = [0usize; 4];
        assert_eq!(set.wait(&mut keys, 0), 0, "not the set's");
        // SAFETY: as above.
        assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(Some(3))));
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
            assert_eq!(first_posted.read(own(), &mut buf), Some(Ok(None)));
            assert_eq!(second_posted.read(own(), &mut other_buf), Some(Ok(None)));
        }
        send_to(second_at);
        let mut keys = [0usize; 4];
        assert_eq!(set.wait(&mut keys, HOUR_MS), 1, "the set's wait takes it");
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
        assert!(finds(&first, first_socket, HOUR_MS));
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
        assert_eq!(unsafe { posted.read(own(), &mut buf) }, Some(Ok(None)));
        send_to(bound);
        let mut keys = [0usize; 4];
        assert_eq!(
            taker.wait(&mut keys, HOUR_MS),
            1,
            "the taker's wait takes it"
        );
        assert_eq!(keys.first(), Some(&4));
        assert_eq!(stuck.wait(&mut keys, 0), 0, "not the stuck owner's");
        assert!(!finds(&port, socket, 0), "not the session's");
        drop(taker);
        assert!(
            port.holds(socket),
            "the taker's drop sends it back to its session's port"
        );
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
    }

    /// A set's wake ends its own wait and answers no key, and not the session's wait.
    /// Turned red by a wake posted to the session's port, which leaves the set's wait to its
    /// bound.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_sets_wake_ends_its_wait_and_not_the_sessions() {
        use wz_runtime_coop::session_drive::ReadySet;
        let (port, posted, socket, _bound, set) = session_with_a_set();
        set.wake();
        let mut keys = [0usize; 4];
        assert_eq!(set.wait(&mut keys, HOUR_MS), 0, "a wake answers no key");
        port.wait_for(0, |state| port.ready(state, WAKE_KEY));
        assert!(
            !port.with_state(|state| port.ready(state, WAKE_KEY)),
            "the session's wait is not woken"
        );
        assert!(posted.end());
        close(socket);
    }
}

/// What the system's completion port does with a socket's completions, on the host's own sockets:
/// whether a receive done in the call queues its packet, on a socket given the skip of a
/// completion in place, and on one moved to another port; and what the system tells a socket's port of
/// the host's addresses. The host's port, sockets and notices are the subject, which no simulated
/// transport stands in for.
#[cfg(test)]
mod host_completion_tests {
    #[cfg(feature = "host-multicast")]
    use super::tests::held_datagram_socket;
    use super::tests::{bound_datagram_socket, own, port_keeping, send_from};
    #[cfg(feature = "owner-ports")]
    use super::tests::{send_to, session_with_a_set};
    use super::*;
    use core::net::Ipv4Addr;

    /// A receive posted on a datagram socket with a datagram queued completes in the call, and on a
    /// socket the port skips a completion in place for it queues no packet: each packet the slot is
    /// owed is paid once, so once the port is dequeued nothing is owed, and the slot is free once
    /// its socket goes. CONTROL: the datagram is queued before the read. Turned red by a receive
    /// that completes in the call and queues its packet all the same on a datagram socket given
    /// the skip, paid at the call (`Slot::post_read`) and again at its dequeue, which wraps the
    /// count below zero.
    #[test]
    fn a_datagram_receive_that_completes_in_the_call_is_paid_once() {
        let (socket, at) = bound_datagram_socket();
        let posted = Posted::datagram(socket);
        let port = port_keeping(4);
        assert!(port.hold(socket), "the port holds the socket");
        let slot = posted.slot().expect("held");
        let (sender, _) = bound_datagram_socket();
        send_from(sender, at);
        assert!(
            super::super::poll_readable(socket, -1),
            "CONTROL: the datagram is queued"
        );
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which completes in the call or is ended below.
        let got = unsafe { posted.read(own(), &mut buf) };
        // Takes every packet queued for the slot: the hold's mark and any of the receive.
        port.wait_for(200_000, |_| false);
        assert_eq!(
            slot.owed.load(Ordering::SeqCst),
            0,
            "every packet the slot was owed was paid, once (skipped {}, read {got:?})",
            slot.skips.load(Ordering::Relaxed)
        );
        assert!(posted.end(), "nothing is left standing");
        assert_eq!(
            slot.life.load(Ordering::SeqCst),
            FREE,
            "free once its socket went"
        );
        close(sender);
        close(socket);
    }

    /// A receive posted on a connected stream with bytes queued completes in the call, and on a
    /// socket the port skips a completion in place for it queues no packet: each packet the slot is
    /// owed is paid once, so once the port is dequeued nothing is owed, and the slot is free once
    /// its socket goes. CONTROL: the bytes are queued before the read. Turned red by a stream
    /// receive that completes in the call and queues its packet all the same on a socket given the
    /// skip, paid at the call (`Slot::post_read`) and again at its dequeue, which wraps the count
    /// below zero.
    #[test]
    fn a_stream_receive_that_completes_in_the_call_is_paid_once() {
        use std::io::Write;
        use std::os::windows::io::AsRawSocket;
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a listener");
        let mut far = std::net::TcpStream::connect(listener.local_addr().expect("its address"))
            .expect("a connection");
        let (near, _) = listener.accept().expect("the connection accepted");
        let socket = near.as_raw_socket() as ws::SOCKET;
        let posted = Posted::stream(socket);
        let port = port_keeping(4);
        assert!(port.hold(socket), "the port holds the socket");
        let slot = posted.slot().expect("held");
        far.write_all(b"one").expect("the bytes sent");
        assert!(
            super::super::poll_readable(socket, -1),
            "CONTROL: the bytes are queued"
        );
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which completes in the call or is ended below.
        let got = unsafe { posted.read(own(), &mut buf) };
        // Takes every packet queued for the slot: the hold's mark and any of the receive.
        port.wait_for(200_000, |_| false);
        assert_eq!(
            slot.owed.load(Ordering::SeqCst),
            0,
            "every packet the slot was owed was paid, once (skipped {}, read {got:?})",
            slot.skips.load(Ordering::Relaxed)
        );
        assert!(posted.end(), "nothing is left standing");
        assert_eq!(
            slot.life.load(Ordering::SeqCst),
            FREE,
            "free once its socket went"
        );
        drop(near);
    }

    /// A receive done in the call on a socket moved to an owner's port is paid once: the move gives
    /// the socket the skip of a completion in place again, and the slot reads what the move left,
    /// so a receive done in the call is paid once whichever it is, and once both ports are
    /// dequeued nothing is owed. CONTROL: the set holds the socket, and the datagram is queued before the read.
    /// Turned red by a move that leaves the skip off the socket (`CompletionPort::take_over` not
    /// giving it again) while the slot still reads it as given (`Slot::skips`), so the receive is
    /// paid at the call and again at its dequeue, which wraps the count below zero.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_receive_done_in_the_call_after_a_move_is_paid_once() {
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};
        let (port, posted, socket, bound, set) = session_with_a_set();
        let slot = posted.slot().expect("held");
        assert!(
            set.hold(WaitOn::Socket(socket), 5, false),
            "CONTROL: the set holds the socket"
        );
        send_to(bound);
        assert!(
            super::super::poll_readable(socket, -1),
            "CONTROL: the datagram is queued"
        );
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which completes in the call or is ended below.
        let got = unsafe { posted.read(own(), &mut buf) };
        // Takes every packet queued for the slot on either port, for their whole time: the hold's
        // mark, the move's and any of the receive. The set's own wait would end at once, as the
        // read keeps the socket ready.
        set.port.wait_for(200_000, |_| false);
        port.wait_for(200_000, |_| false);
        assert_eq!(
            slot.owed.load(Ordering::SeqCst),
            0,
            "every packet the slot was owed was paid, once (skipped {}, read {got:?})",
            slot.skips.load(Ordering::Relaxed)
        );
        set.let_go(WaitOn::Socket(socket));
        assert!(posted.end(), "nothing is left standing");
        close(socket);
    }

    /// A notice the system tells of its addresses ends the wait of the session that holds the
    /// socket, is read once, and leaves the socket's slot owing nothing once it was let go of: the
    /// system is asked to tell one at once, so no address of the host is touched. CONTROL: the wait
    /// before it finds nothing. Turned red by a notice that marks no socket, by one kept once it was
    /// read, and by notices the system refuses.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_notice_of_the_systems_addresses_ends_the_wait_and_is_read_once() {
        let (port, posted, socket) = held_datagram_socket();
        let slot = posted.slot().expect("held");
        let mut buf = [0u8; 16];
        // SAFETY: `buf` outlives the receive, which `end` ends below.
        let read = unsafe { posted.read(own(), &mut buf) };
        assert!(matches!(read, Some(Ok(None))), "CONTROL: a receive stands");
        // What a wait's dequeue takes, taken by a look: whether the wait over the socket ends.
        let ends = || {
            let mut entries = [MaybeUninit::uninit(); DEQUEUED];
            let taken = port.port.dequeue(&mut entries, 0);
            port.with_state(|state| {
                port.mark_taken(state, taken);
                port.held_key(socket)
                    .is_some_and(|key| port.ready(state, key))
            })
        };
        assert!(!ends(), "CONTROL: nothing is ready");
        let notices = AddressNotices::asked(slot, true).expect("the system gives its notices");
        wz_host_test_support::stall::until("the system's notice", ends);
        // SAFETY: as above, the same buffer.
        let read = unsafe { posted.read(own(), &mut buf) };
        let (came, again) = (notices.came(), notices.came());
        drop(notices);
        let quiet = !ends();
        let life = slot.owed.load(Ordering::SeqCst);
        assert!(posted.end(), "the receive is ended in time");
        close(socket);
        assert!(matches!(read, Some(Ok(None))), "the notice is no datagram");
        assert!(came && !again, "it is read once");
        assert!(quiet, "none is told after they were let go of");
        assert_eq!(life, 1, "the receive standing alone is owed its packet");
    }

    /// The system refuses to move a stream to another port while a send of it stands, and moves
    /// it once that send completed: so an owner lets a stream go back to its session only after
    /// its send ended, never by moving it with the send standing. The refusal is printed.
    /// CONTROL: the send stands before the move. Turned red by a system that moves a socket whose
    /// operation stands, or one that refuses the move once nothing stands.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_stream_moves_to_another_port_only_once_its_send_completed() {
        use std::io::{Read, Write};
        use std::os::windows::io::AsRawSocket;
        // Declared before the socket, so the send reads it for as long as the socket lives.
        let bytes = std::vec![0x5au8; 1 << 20];
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a listener");
        let near = std::net::TcpStream::connect(listener.local_addr().expect("its address"))
            .expect("a connection");
        let (mut far, _) = listener.accept().expect("the connection accepted");
        let socket = near.as_raw_socket() as ws::SOCKET;
        let posted = Posted::stream(socket);
        let home = port_keeping(4);
        assert!(home.hold(socket), "the port holds the socket");
        let slot = posted.slot().expect("held");
        // The far end reads nothing yet: the stacks are filled until they take no more, so the
        // send after stands, as a stream's write stands once Winsock has no room.
        near.set_nonblocking(true)
            .expect("a socket that does not wait");
        let mut filled = 0usize;
        loop {
            match (&near).write(&bytes) {
                Ok(n) => filled += n,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => panic!("the fill failed: {error}"),
            }
            assert!(
                filled < 256 << 20,
                "the stream took {filled} bytes and never filled"
            );
        }
        // SAFETY: `bytes` outlive the socket, whose close ends the send at the latest.
        assert_eq!(
            unsafe { posted.post_write(&bytes) },
            Some(Ok(None)),
            "CONTROL: the send stands"
        );
        let other = port_keeping(4);
        let was = if slot.skips.load(Ordering::Relaxed) {
            InPlace::Skipped
        } else {
            InPlace::Queued
        };
        let key = slot.key.load(Ordering::Relaxed);
        let refused = other.port.take_over(socket, key, was);
        std::println!("the move with a send standing: {refused:?}");
        assert!(refused.is_err(), "refused while the send stands");
        let total = filled + bytes.len();
        let reader = std::thread::spawn(move || {
            let mut got = std::vec![0u8; total];
            far.read_exact(&mut got).map(|()| far)
        });
        let sent = slot.tx_op.get();
        // The packets of the send a dequeue of the session's port took; each packet of the slot
        // is paid.
        let took = || {
            let mut entries = [MaybeUninit::uninit(); DEQUEUED];
            let mut found = 0usize;
            for entry in home.port.dequeue(&mut entries, 0) {
                if entry.lpCompletionKey == key {
                    found += usize::from(ptr::eq(entry.lpOverlapped, sent));
                    slot.paid();
                }
            }
            (found > 0).then_some(found)
        };
        // It comes: the far end reads all the send stands for.
        let on_home = wz_host_test_support::stall::until("the send's packet", took);
        let far = reader.join().expect("the reader");
        assert!(far.is_ok(), "every byte arrived");
        assert_eq!(
            on_home, 1,
            "the send completed to the port it was posted on"
        );
        // Taken here, as its write would take it.
        slot.sending.store(IDLE, Ordering::Release);
        let moved = other.port.take_over(socket, key, was);
        assert!(moved.is_ok(), "moved once the send completed: {moved:?}");
        assert!(posted.end(), "nothing is left standing");
        drop(near);
    }
}
