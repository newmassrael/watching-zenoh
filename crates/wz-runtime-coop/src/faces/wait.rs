// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read task's wait over a session's links and ports: what a read waits for before it steps
//! the session ([`IdleWait`], gathered in the reader's [`WaitRoom`] with the session's
//! half kept in the seat, [`LinkSupervisor::seat_waits`], or put after the faces' half,
//! [`LinkSupervisor::seat_into`]), each port's entry named by its row ([`LinkWait::port_row`]).
//!
//! A module of its own so the size ledger reads it as the read task's work (the `tasks` job of
//! `deploy/size_ledger.json`), as zenoh-pico's read task waits over its peers' sockets
//! (`vendor/zenoh-pico/src/transport/unicast/read.c` @
//! `static z_result_t _z_unicast_wait_peer_event(`), while the rest of the supervisor, the
//! session's set of links, ports and dials, is the unicast transport's.

// The wait reads the supervisor's own state (its ports, the moves it counts), which is private to
// the faces module and its children.
use super::*;

/// The rows a read's waits are gathered in: `room` places for an entry at `at`, the first `len`
/// written. They own nothing: their place is the room's maker's ([`WaitRoom::over`]), which
/// outlives every wait gathered in it, so a wait dropped with its rows gives nothing back.
pub struct WaitRows {
    at: core::ptr::NonNull<LinkWait>,
    len: usize,
    room: usize,
}

// SAFETY: the rows are the one reader's, handed to a wait and back with it, and their entries are
// plain values (`LinkWait` is `Copy`); a shared borrow reads them only.
unsafe impl Send for WaitRows {}
// SAFETY: as above.
unsafe impl Sync for WaitRows {}

impl WaitRows {
    /// The rows of `room` entries at `at`, none written.
    ///
    /// # Safety
    /// `at` is aligned for a `LinkWait` and valid for reads and writes of `room` of them for as
    /// long as these rows, or a wait gathered in them, are read, and nothing else reaches them.
    pub const unsafe fn over(at: core::ptr::NonNull<LinkWait>, room: usize) -> Self {
        Self { at, len: 0, room }
    }

    /// How many entries the rows hold at most.
    pub fn room(&self) -> usize {
        self.room
    }

    /// Write `wait` after the last entry, or say the rows are full.
    pub fn put(&mut self, wait: LinkWait) -> bool {
        if self.len >= self.room {
            return false;
        }
        // SAFETY: `len` is below `room`, so the place is one of the rows (`Self::over`).
        unsafe { self.at.as_ptr().add(self.len).write(wait) };
        // Below `room`, checked above.
        self.len = self.len.saturating_add(1);
        true
    }

    /// No entry written, the rows kept.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// The first `len` entries kept, the rest let go.
    pub fn truncate(&mut self, len: usize) {
        self.len = self.len.min(len);
    }
}

impl core::ops::Deref for WaitRows {
    type Target = [LinkWait];

    fn deref(&self) -> &[LinkWait] {
        // SAFETY: the first `len` rows are written, within the place `Self::over` was handed.
        unsafe { core::slice::from_raw_parts(self.at.as_ptr(), self.len) }
    }
}

impl core::ops::DerefMut for WaitRows {
    fn deref_mut(&mut self) -> &mut [LinkWait] {
        // SAFETY: as `Deref`, and the rows are reached through this borrow alone.
        unsafe { core::slice::from_raw_parts_mut(self.at.as_ptr(), self.len) }
    }
}

impl core::fmt::Debug for WaitRows {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        <[LinkWait] as core::fmt::Debug>::fmt(self, f)
    }
}

impl<const N: usize> PartialEq<[LinkWait; N]> for WaitRows {
    fn eq(&self, other: &[LinkWait; N]) -> bool {
        **self == *other
    }
}

impl PartialEq<Vec<LinkWait>> for WaitRows {
    fn eq(&self, other: &Vec<LinkWait>) -> bool {
        **self == **other
    }
}

/// The rows of a wait made apart from a session's room: the list's block is kept for the
/// program's life, as nothing gives it back.
impl From<Vec<LinkWait>> for WaitRows {
    fn from(list: Vec<LinkWait>) -> Self {
        let mut list = core::mem::ManuallyDrop::new(list);
        let (len, room) = (list.len(), list.capacity());
        Self {
            at: core::ptr::NonNull::from(list.as_mut_slice()).cast(),
            len,
            room,
        }
    }
}

// Each port's row fits the tag its wait's entry names it by (`LinkWait::port`).
#[cfg(feature = "listen")]
const _: () = assert!(ENDPOINT_TEXT_ROWS <= crate::session_drive::PORT_ROWS);

/// The rows of the ports one word of [`PortsFound`] marks.
#[cfg(feature = "listen")]
const WORD_ROWS: usize = u64::BITS as usize;

/// The words of [`PortsFound`], a bit for each row of the ports.
#[cfg(feature = "listen")]
const PORT_WORDS: usize = ENDPOINT_TEXT_ROWS.div_ceil(WORD_ROWS);

/// The ports a read's wait found ready (`LinkWait::port_row`), a bit a row, marked by the reader
/// as the wait ends and kept to the session's turn: asked by the read's accept before the ports it
/// asks at every step, the lowest row first, each until it answers that it holds no connection,
/// with no walk of the ports and nothing of the wait's buffer kept for it.
#[cfg(feature = "listen")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortsFound([u64; PORT_WORDS]);

#[cfg(feature = "listen")]
impl PortsFound {
    /// No port found.
    pub const NONE: Self = Self([0; PORT_WORDS]);

    /// Mark the port of row `row` found. A row past the ports' rows names none.
    pub fn mark(&mut self, row: usize) {
        let word = row.checked_div(WORD_ROWS).and_then(|at| self.0.get_mut(at));
        if let (Some(word), Some(bit)) = (word, row.checked_rem(WORD_ROWS)) {
            *word |= 1u64.wrapping_shl(bit as u32);
        }
    }

    /// The row of the next port to ask, the lowest marked.
    pub fn row(&self) -> Option<usize> {
        let (at, word) = self.0.iter().enumerate().find(|(_, word)| **word != 0)?;
        at.checked_mul(WORD_ROWS)?
            .checked_add(word.trailing_zeros() as usize)
    }

    /// Pass the port [`Self::row`] named: it holds no connection now.
    pub fn pass(&mut self) {
        if let Some(word) = self.0.iter_mut().find(|word| **word != 0) {
            // The lowest bit set cleared: a word not clear less one clears it and sets those below.
            *word &= word.wrapping_sub(1);
        }
    }
}

/// The rows of a session's face table a read's wait passes over ([`seat_wait`], [`head_wait`]):
/// each lent to a step of its face under way on another thread, which gives the row back once its
/// step is done. A wait on such a face's input, or a look at what its link holds, finds what that
/// step is reading, and ends at once for nothing the waiting thread may read. A session with one
/// reader lends none ([`NoRowsLent`]), and its wait reads no word.
pub trait RowsLent: Copy {
    /// Whether no row is lent.
    fn none(self) -> bool;

    /// Whether the row `at` is lent.
    fn holds(self, at: usize) -> bool;
}

/// No row lent: the wait of a session with one reader.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRowsLent;

impl RowsLent for NoRowsLent {
    #[inline(always)]
    fn none(self) -> bool {
        true
    }

    #[inline(always)]
    fn holds(self, _at: usize) -> bool {
        false
    }
}

/// The faces a read's wait is gathered over ([`LinkSupervisor::seat_into`]): the session's table of
/// faces, each face whose row is lent to a step on another thread ([`RowsLent`]) passed over.
pub struct WaitedFaces<'a, P, R> {
    table: &'a P,
    lent: R,
}

impl<'a, P> WaitedFaces<'a, P, NoRowsLent> {
    /// Every face of `table`: the wait of a session with one reader.
    pub fn every(table: &'a P) -> Self {
        Self {
            table,
            lent: NoRowsLent,
        }
    }
}

impl<'a, P, R: RowsLent> WaitedFaces<'a, P, R> {
    /// The faces of `table` whose rows `lent` does not hold.
    pub fn beside(table: &'a P, lent: R) -> Self {
        Self { table, lent }
    }
}

/// The rows lent as bits of words, the row `at` the bit `at % 64` of the word `at / 64`: a row
/// past the words is not lent.
#[derive(Clone, Copy, Debug)]
pub struct LentRows<'a>(&'a [u64]);

impl<'a> LentRows<'a> {
    /// The rows whose bits `words` holds.
    pub const fn of(words: &'a [u64]) -> Self {
        Self(words)
    }
}

impl RowsLent for LentRows<'_> {
    #[inline]
    fn none(self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    #[inline]
    fn holds(self, at: usize) -> bool {
        self.0
            .get(at / 64)
            .is_some_and(|word| (*word >> (at % 64)) & 1 != 0)
    }
}

/// What a face's row gives a read's wait ([`face_waits`]), read off the row's facts with nothing
/// of the session's record held ([`super::row_wait`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceEntry {
    /// The link holds input it already took from its stack: the read waits for nothing.
    Holds,
    /// Its input waits in its stack until another link gives a receive buffer back, which that
    /// link's own input wakes the read for: no entry, and a wait the reader gathers again, since
    /// one made once more on the same entries would not find this face's input.
    Unnamed,
    /// The link waits in its own loop: no entry, and the wait is a look.
    OwnLoop,
    /// An entry of the wait, named by the face's row (`LinkWait::face_row`), so the read steps
    /// the face a wait found ready with no list of the faces beside the wait.
    Wait {
        /// The entry.
        on: LinkWait,
        /// The time left, in milliseconds, on a timer the link's stack keeps of its own, which
        /// steps the link when it falls due whatever its input.
        #[cfg(wz_link_steps)]
        left_ms: Option<u64>,
    },
}

impl FaceEntry {
    /// The time left on a timer the link's stack keeps of its own, in microseconds: what bounds
    /// a wait on the entry beside its input. `None` for an entry that names none, and in a build
    /// whose stacks keep none.
    pub fn stack_left_us(&self) -> Option<u64> {
        #[cfg(wz_link_steps)]
        if let FaceEntry::Wait {
            left_ms: Some(left_ms),
            ..
        } = self
        {
            return Some(left_ms.saturating_mul(1_000));
        }
        None
    }

    /// What the link of the face at the row `at` gives, as its read last told it (`look`), `on`
    /// what its input is waited on by (none for a link that waits in its own loop), in the order
    /// the wait takes them. A link that owes its stack a write, or whose reader answers it had no
    /// room for, is waited on for its room as well as its input: its read goes on, so its peer's
    /// stream drains and the peer finds room for what it owes in turn. A link whose reader stopped
    /// reading it is woken by its room alone: the input it holds stays unread until the room lets
    /// the reader send what it owes, and a wait on that input would end at once.
    pub fn of(
        at: usize,
        look: WireLook,
        on: Option<WaitOn>,
        #[cfg(wz_link_steps)] left_ms: Option<u64>,
    ) -> Self {
        let on = match look {
            WireLook::HoldsInput => return FaceEntry::Holds,
            WireLook::WaitsForBuffer => return FaceEntry::Unnamed,
            look => match on {
                None => return FaceEntry::OwnLoop,
                Some(on) => match look {
                    WireLook::StoppedForRoom => LinkWait::room(on),
                    WireLook::OwesWrite | WireLook::WaitsForRoom => LinkWait::input_or_room(on),
                    _ => LinkWait::input(on),
                },
            },
        };
        // A stack timer due now is read as a link that holds input: a call over another user of
        // the same socket (its listener, a keep-alive's write) may have taken its input off the
        // port into the stack, where no wait on the port finds it, so a look of no time on the
        // port would leave it unread. quinn, at the version upstream's lock pins (0.11.12), wakes
        // a blocked reader so, on the stream's `Readable` event whichever task drove the
        // connection (`src/connection.rs`, `wake_stream(id, &mut self.blocked_readers)`).
        #[cfg(wz_link_steps)]
        if left_ms == Some(0) {
            return FaceEntry::Holds;
        }
        FaceEntry::Wait {
            on: on.of_face(at),
            #[cfg(wz_link_steps)]
            left_ms,
        }
    }
}

/// The faces' half of a read's wait, gathered in the reader's buffer ([`face_waits`]) before the
/// supervisor adds the dials, the ports and the others to it ([`LinkSupervisor::seat_into`]), or the
/// seat's entries are read after it ([`seat_wait`]).
pub struct FacesWaited<'r> {
    room: &'r mut WaitRoom,
    /// The buffer out of the room; `None` where a wait gathered in it was not put back.
    waits: Option<WaitRows>,
    holds: bool,
    own_loop: bool,
    look_again: bool,
    /// The earliest time left on a timer a link's stack keeps of its own, in microseconds.
    #[cfg(wz_link_steps)]
    stack_left_us: Option<u64>,
}

impl FacesWaited<'_> {
    /// Whether a face was found holding input, which ended the gather: the read then waits for
    /// nothing.
    pub fn holds(&self) -> bool {
        self.holds
    }

    /// No wait after all: the buffer back in the room.
    pub fn none(self) -> IdleWait {
        if let Some(mut waits) = self.waits {
            waits.clear();
            self.room.waits = Some(waits);
        }
        IdleWait::None
    }
}

/// Gather the entries `faces` give in the buffer of `room`, the reader's: a face that holds
/// input ends the gather, the read then waiting for nothing. A wait past the room the open
/// reserved is not made: the read looks again rather than grow the buffer after the open.
pub fn face_waits(
    room: &mut WaitRoom,
    faces: impl IntoIterator<Item = FaceEntry>,
) -> FacesWaited<'_> {
    // The room is the one reader's, which puts each wait gathered in it back before it gathers
    // the next: a buffer out here is a wait a read never put back, and the read looks again after
    // a tick rather than gather into a buffer of the heap (`lost_buffer`).
    let mut waits = room.waits.take();
    debug_assert!(
        waits.is_some(),
        "a wait gathered in the room was not put back"
    );
    let (mut holds, mut own_loop, mut look_again) = (false, false, false);
    #[cfg(wz_link_steps)]
    let mut stack_left_us: Option<u64> = None;
    if let Some(waits) = waits.as_mut() {
        debug_assert!(waits.is_empty(), "the room's buffer came back emptied");
        for entry in faces {
            match entry {
                FaceEntry::Holds => {
                    holds = true;
                    break;
                }
                // A link that waits for a buffer gives the wait no entry.
                FaceEntry::Unnamed => {}
                FaceEntry::OwnLoop => own_loop = true,
                FaceEntry::Wait {
                    on,
                    #[cfg(wz_link_steps)]
                    left_ms,
                } => {
                    #[cfg(wz_link_steps)]
                    if let Some(left_ms) = left_ms {
                        let left_us = left_ms.saturating_mul(1_000);
                        stack_left_us =
                            Some(stack_left_us.map_or(left_us, |held| held.min(left_us)));
                    }
                    look_again |= !waits.put(on);
                }
            }
        }
    }
    FacesWaited {
        room,
        waits,
        holds,
        own_loop,
        look_again,
        #[cfg(wz_link_steps)]
        stack_left_us,
    }
}

/// What the session's own entries add to a read's wait beside the faces' half
/// (`LinkSupervisor::put_session_waits`): whether a port or a dial leaves the wait to look again
/// at a tick, and the earliest time left on a timer a port's stack keeps of its own.
struct SessionLooks {
    look_again: bool,
    #[cfg(wz_link_steps)]
    stack_left_us: Option<u64>,
}

/// What the session's own half of a read's wait adds beside its entries: whether it bounds the wait
/// at a look, the timer a port's stack keeps of its own, the session's wake waited on beside the
/// entries, and the most a wait lasts for the session's sake. Written with the entries
/// ([`LinkSupervisor::seat_waits`], [`LinkSupervisor::seat_into`]) and read as the wait is made
/// ([`seat_wait`], [`head_wait`]).
pub struct SeatHead {
    /// Whether an entry was left out for want of room, or a port gives no wait: the wait is
    /// bounded at a look.
    look_again: bool,
    /// When the earliest timer a port's stack keeps of its own falls due, on the session's clock.
    #[cfg(wz_link_steps)]
    stack_due_us: Option<u64>,
    /// The session's wake, waited on beside every wait.
    beside: Option<LinkWait>,
    /// The most a wait lasts for the session's sake (a clock the program moves with no wake).
    most_us: u64,
}

impl SeatHead {
    /// A head no session's turn wrote: no bound of its own and nothing beside.
    pub const fn new() -> Self {
        Self {
            look_again: false,
            #[cfg(wz_link_steps)]
            stack_due_us: None,
            beside: None,
            most_us: u64::MAX,
        }
    }

    /// The most a wait lasts for the session's sake, as its turn last wrote it: the config's
    /// bound of a wait for input, or a look where the program moves the clock with no wake.
    /// `u64::MAX` in a head no turn wrote.
    pub fn most_us(&self) -> u64 {
        self.most_us
    }

    /// Written from `own`, the session's half put at `now_us`, with `beside` and `most_us`.
    fn write(&mut self, own: SessionLooks, beside: Option<LinkWait>, most_us: u64, now_us: u64) {
        self.look_again = own.look_again;
        #[cfg(wz_link_steps)]
        {
            self.stack_due_us = own.stack_left_us.map(|left| now_us.saturating_add(left));
        }
        #[cfg(not(wz_link_steps))]
        let _ = now_us;
        self.beside = beside;
        self.most_us = most_us;
    }
}

impl Default for SeatHead {
    fn default() -> Self {
        Self::new()
    }
}

/// The session's own half of a read's wait, kept in the reader's seat across reads: the entries of
/// its ports, its dials' answers and its other inputs (a scouting socket), and its head
/// ([`SeatHead`]), written by the session's turn under its lock ([`LinkSupervisor::seat_waits`])
/// and gathered by every pass with the faces' half, nothing of the session held ([`seat_wait`]).
/// It lies in the seat, which one reader holds at a time and hands to the next whole: its reader
/// and its writer are the seat's holder, so no read of it races a write. Reserved at the open, as
/// the reader's buffer is, and never grown. A session whose half is written anew at each wait
/// keeps none: its entries go straight into the wait's buffer ([`LinkSupervisor::seat_into`]).
pub struct SeatWaits {
    /// The entries, each naming its face's row where it has one (a dial's answer).
    waits: WaitRows,
    /// The block of the heap the entries lie in, held as long as the seat.
    _rows: wz_heap::Block<[LinkWait]>,
    /// What the entries add beside them.
    head: SeatHead,
    /// Whether a session's turn wrote the entries since the seat was made.
    written: bool,
}

impl SeatWaits {
    /// A seat for `waits` entries, reserved now; `None` when the heap refuses it.
    pub fn reserved(waits: usize) -> Option<Self> {
        let mut rows = wz_heap::Block::try_from_fn(waits, |_| LinkWait::input(WaitOn::Socket(0)))?;
        let at = core::ptr::NonNull::from(&mut *rows).cast::<LinkWait>();
        Some(Self {
            // SAFETY: the rows are the block's, `waits` of them, which moves none of them as it
            // moves and which the seat holds beside them for as long as they are read.
            waits: unsafe { WaitRows::over(at, waits) },
            _rows: rows,
            head: SeatHead::new(),
            written: false,
        })
    }

    /// Whether a session's turn wrote the entries ([`LinkSupervisor::seat_waits`]): a seat never
    /// written leaves the pass to look and the session's turn to write it.
    pub fn written(&self) -> bool {
        self.written
    }

    /// The entries as the session's turn last wrote them.
    pub fn entries(&self) -> &[LinkWait] {
        &self.waits
    }

    /// The most a wait lasts for the session's sake, as its turn last wrote it
    /// ([`SeatHead::most_us`]).
    pub fn most_us(&self) -> u64 {
        self.head.most_us
    }
}

/// What a read waits for once the buffer it gathers in was not put back (`face_waits`): a look
/// after a tick, or none for a read bounded at nothing.
fn lost_buffer(most_us: u64) -> IdleWait {
    if most_us > 0 {
        IdleWait::Sleep(most_us.min(LOOK_US))
    } else {
        IdleWait::None
    }
}

/// The wait a read makes on `waits`, the buffer out of `room` with both halves in it, for at
/// most `most_us` microseconds, a look at most where `look` (a link waits in its own loop, an
/// entry was left out, a port gives no wait): `beside`, the session's wake, waited on beside a
/// wait with time left. Bounded at nothing, a look of no time at the entries, made all the same:
/// a port it finds ready is asked as any wait's is ([`LinkWait::port_row`]); with nothing to look
/// at, no wait. A read with time left waits for it even where nothing gives an entry (a peer whose
/// last link went), as zenoh-pico's read task sleeps where its list of peers is empty. A wait
/// that takes no buffer leaves it in the room.
fn finish_wait(
    room: &mut WaitRoom,
    mut waits: WaitRows,
    look: bool,
    most_us: u64,
    beside: Option<LinkWait>,
) -> IdleWait {
    let us = if most_us > 0 {
        Some(if look { most_us.min(LOOK_US) } else { most_us })
    } else {
        (!waits.is_empty()).then_some(0)
    };
    // A sleep a wake beside it ends is a wait on the wake. Refused, the wait still ends at its
    // bound, which is no longer than the sleep.
    if let (Some(_), Some(wake)) = (us, beside) {
        waits.put(wake);
    }
    match us {
        Some(us) if !waits.is_empty() => IdleWait::on(waits, us),
        us => {
            waits.clear();
            room.waits = Some(waits);
            us.map_or(IdleWait::None, IdleWait::Sleep)
        }
    }
}

/// The wait of a read whose session keeps its own entries in the reader's seat (`seat`), gathered
/// with nothing of the session held: the faces' half (`faces`, [`face_waits`]) and the seat's
/// entries after it, an entry whose face's row is `lent` to another read's step passed over, for
/// at most `most_us` microseconds of the session's clock, read at `now_us`, and no longer than a
/// port's stack timer the seat holds. `lent` rows, where any are, have the session's wake waited
/// on whatever the wait: their give-back ends it. The caller reads whether the seat stands
/// (`LinkSupervisor::entries_moves`, the session's due) before it gathers.
pub fn seat_wait(
    faces: FacesWaited<'_>,
    seat: &SeatWaits,
    lent: impl RowsLent,
    most_us: u64,
    now_us: u64,
) -> IdleWait {
    gather(faces, &seat.waits, &seat.head, lent, most_us, now_us)
}

/// The wait of a read whose session's half was put in the wait's buffer after the faces' half
/// ([`LinkSupervisor::seat_into`]), with `head` what that half adds beside its entries, for at
/// most `most_us` microseconds of the session's clock, read at `now_us`, the instant `head` was
/// written at.
pub fn head_wait(
    faces: FacesWaited<'_>,
    head: &SeatHead,
    lent: impl RowsLent,
    most_us: u64,
    now_us: u64,
) -> IdleWait {
    gather(faces, &[], head, lent, most_us, now_us)
}

/// The wait made of the faces' half (`faces`), the session's `entries` after it, each whose face's
/// row is `lent` passed over, and `head` (`seat_wait`, `head_wait`).
fn gather(
    faces: FacesWaited<'_>,
    entries: &[LinkWait],
    head: &SeatHead,
    lent: impl RowsLent,
    most_us: u64,
    now_us: u64,
) -> IdleWait {
    #[cfg(not(wz_link_steps))]
    let _ = now_us;
    let FacesWaited {
        room,
        waits,
        holds,
        own_loop,
        mut look_again,
        #[cfg(wz_link_steps)]
        stack_left_us,
    } = faces;
    let Some(mut waits) = waits else {
        return lost_buffer(most_us);
    };
    if holds {
        waits.clear();
        room.waits = Some(waits);
        return IdleWait::None;
    }
    for entry in entries
        .iter()
        .filter(|entry| !entry.face_row().is_some_and(|at| lent.holds(at)))
    {
        look_again |= !waits.put(*entry);
    }
    let beside = if lent.none() {
        head.beside
    } else {
        if let Some(wake) = head.beside {
            look_again |= !waits.put(wake);
        }
        None
    };
    let most_us = most_us.min(head.most_us);
    #[cfg(wz_link_steps)]
    let most_us = [
        stack_left_us,
        head.stack_due_us
            .map(|due_us| due_us.saturating_sub(now_us)),
    ]
    .into_iter()
    .flatten()
    .fold(most_us, u64::min);
    finish_wait(
        room,
        waits,
        own_loop || look_again || head.look_again,
        most_us,
        beside,
    )
}

/// What a read waits for before it steps the session, with nothing of the session held.
pub enum IdleWait {
    /// Nothing: a link holds input already, or the wait is bounded at nothing and no link or port
    /// gives one to look at.
    None,
    /// The next input of any of these links, or the next connection on any of these ports, or
    /// room on a link that asks for it as well, or a wake of their stack's waited on beside them,
    /// for at most `us` microseconds.
    Input {
        /// The links, ports and wakes waited on, kept whole across the wait, which moves those it
        /// found ready to the front.
        on: WaitRows,
        /// The longest the wait takes, in microseconds of the session's clock, converted only by
        /// the stack that waits ([`LinkWaits::wait`]); `0` is a look that waits for nothing.
        us: u64,
        /// How many of `on`, from its first, the wait found ready ([`IdleWait::found`]): every
        /// entry until the wait is made, as a look that waited for nothing reads every one.
        found: usize,
    },
    /// Nothing to wait on: the next dial, or the next look at a port that gives no wait, for at
    /// most this many microseconds.
    Sleep(u64),
}

impl IdleWait {
    /// A wait on `on` for at most `us` microseconds, not made yet: every entry counts as found
    /// until it is.
    pub fn on(on: impl Into<WaitRows>, us: u64) -> Self {
        let on = on.into();
        let found = on.len();
        IdleWait::Input { on, us, found }
    }

    /// The entries the wait found ready (its `found`): every entry of a wait not
    /// made yet, none of one on no entry.
    pub fn found(&self) -> &[LinkWait] {
        match self {
            IdleWait::Input { on, found, .. } => on.get(..*found).unwrap_or(on),
            _ => &[],
        }
    }

    /// The longest the wait lasts, in microseconds: `None` for a wait that is none.
    pub fn bound_us(&self) -> Option<u64> {
        match self {
            IdleWait::None => None,
            IdleWait::Input { us, .. } | IdleWait::Sleep(us) => Some(*us),
        }
    }

    /// Whether the wait found anything: an entry it found ready, or input held already, which a
    /// wait that is none stands for. A sleep, and a wait that ended at its time with no entry
    /// ready, found nothing.
    pub fn found_any(&self) -> bool {
        match self {
            IdleWait::None => true,
            IdleWait::Input { .. } => !self.found().is_empty(),
            IdleWait::Sleep(_) => false,
        }
    }

    /// Wait on the links and ports with `waits`, the waits of their stack
    /// ([`SessionLinks::waits`]), sleeping with `sleep` (microseconds) where there is nothing to
    /// wait on. The wait keeps the buffer it was made in whole, for the reader to ask the ports it
    /// found ([`LinkWait::port_row`]) and put back ([`WaitRoom::put_back`]) or wait on again: in a build with ports or
    /// groups, naming the entries the stack found ready ([`LinkWaits::wait_ready`],
    /// [`Self::found`]), which only such a build reads; in one without, every entry. Out of line:
    /// a session's open and each of its reads wait.
    #[inline(never)]
    pub fn wait(&mut self, waits: &impl LinkWaits, sleep: impl FnOnce(u64)) {
        match self {
            IdleWait::None => {}
            IdleWait::Input { on, us, found, .. } => {
                #[cfg(any(feature = "listen", feature = "group"))]
                {
                    *found = waits.wait_ready(on, *us).min(on.len());
                }
                #[cfg(not(any(feature = "listen", feature = "group")))]
                {
                    waits.wait(on, *us);
                    *found = on.len();
                }
            }
            IdleWait::Sleep(us) => sleep(*us),
        }
    }
}

/// The one buffer a read's waits are gathered in, reserved apart from the supervisor and held by
/// the session's one reader, which hands it to each wait it gathers ([`seat_wait`], [`head_wait`])
/// and takes it back once it has told what the wait found ([`Self::put_back`]). A session's open
/// makes it before its first link opens, over rows its maker holds for the session's life
/// ([`Self::over`]): the session's image, or a block of the heap the open took for them.
pub struct WaitRoom {
    /// The buffer, empty; `None` while a wait gathered in it is out. The faces module's tests
    /// read it to say a read's wait gave it back.
    pub(super) waits: Option<WaitRows>,
}

impl WaitRoom {
    /// A room over `waits` rows at `at`, a place its maker holds for the session's life (the
    /// session's image, or a block of the heap beside the room): the room takes nothing and gives
    /// nothing back.
    ///
    /// # Safety
    /// As [`WaitRows::over`], for as long as the room and every wait gathered in it are read.
    pub const unsafe fn over(at: core::ptr::NonNull<LinkWait>, waits: usize) -> Self {
        Self {
            // SAFETY: the caller's.
            waits: Some(unsafe { WaitRows::over(at, waits) }),
        }
    }

    /// A room for `waits` waits over a block of the heap kept for the test's life; `None` when
    /// the heap refuses it.
    #[cfg(test)]
    pub(crate) fn reserved(waits: usize) -> Option<Self> {
        let mut list = Vec::new();
        list.try_reserve_exact(waits).ok()?;
        let mut list = core::mem::ManuallyDrop::new(list);
        let at = core::ptr::NonNull::new(list.as_mut_ptr())?;
        // SAFETY: the list's block holds `waits` rows at least and is never given back.
        Some(unsafe { Self::over(at, waits) })
    }

    /// Take back the buffer `wait` was gathered in, emptied, so the next wait gathers into it what
    /// it waits on then and nothing this one waited on. A wait that took no buffer (none, a
    /// sleep) leaves the room as it is.
    #[inline]
    pub fn put_back(&mut self, wait: IdleWait) {
        if let IdleWait::Input { mut on, .. } = wait {
            on.clear();
            self.waits = Some(on);
        }
    }

    /// Whether the buffer is in the room, no wait gathered in it out.
    pub fn holds_buffer(&self) -> bool {
        self.waits.is_some()
    }

    /// The buffer itself, for a read that puts its entries in it and waits on them with no
    /// gather apart (a session whose one face is its dial role's): the read clears it once its
    /// wait is made, so the next finds it empty. `None` while a wait gathered in it is out.
    pub fn rows(&mut self) -> Option<&mut WaitRows> {
        self.waits.as_mut()
    }
}

impl<
        L: SessionLinks<N>,
        F: FaceRecord<N, Pump = L::Pump, Dial = L::Dial>,
        N: CountKind,
        S: SeqsGrow,
    > LinkSupervisor<L, F, N, S>
{
    /// The session's own entries of a read's wait, put in `waits` after the faces' half: what
    /// a dial whose stack gives word of its answer waits on, a connection on every port that gives
    /// one, and `others` after them. A dial's answer ends the wait, and the face's life is looked at
    /// once the reader reads the answer off the entry: each entry names its face's row, so a read
    /// that holds the session's entries apart from the faces' passes over a row lent to another
    /// read's step. A port is asked at each gather: a listener whose own work is under way, or that
    /// takes no connection now, gives no wait on its port until that changes, and each change of
    /// what a port names is counted (`Self::entries_moves`). `wakes`: the session's wake is
    /// waited on beside the entries. What bounds the wait at a look, and the earliest a port's
    /// stack keeps a timer of its own, are answered.
    fn put_session_waits<P: FacePlaces<F, N, Dial = L::Dial>, R: RowsLent>(
        &mut self,
        waits: &mut WaitRows,
        dials: WaitedFaces<'_, P, R>,
        others: impl IntoIterator<Item = LinkWait>,
        wakes: bool,
    ) -> SessionLooks {
        let mut look_again = false;
        #[cfg(all(
            feature = "listen",
            any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
            not(feature = "session-slot")
        ))]
        let mut stack_left_us: Option<u64> = None;
        #[cfg(all(
            wz_link_steps,
            not(all(
                feature = "listen",
                any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
                not(feature = "session-slot")
            ))
        ))]
        let stack_left_us: Option<u64> = None;
        #[cfg(not(all(feature = "listen", any(feature = "quic", feature = "serial"))))]
        let _ = wakes;
        self.dial_answers(dials, |on| look_again |= !waits.put(on));
        // Asked at each wait: a listener whose own work is under way (a WebSocket handshake) or
        // that takes no connection now gives no wait on its port until that changes. Held ports
        // give none either, nor a look again: what waits on them is taken once they are let go.
        // A port asked when ready that gives no wait sleeps where the session's wake is waited on
        // beside the links and the port was given it: its own work wakes the read.
        #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
        let wakes_ports = self.port_waker.is_some() && wakes;
        // The change of the ports ends with the walk, so their readings are written once, here.
        #[cfg(feature = "listen")]
        {
            let mut ports = self.ports.edit();
            let held = ports.held();
            for (row, listening) in ports
                .rows()
                .iter_mut()
                .enumerate()
                .filter_map(|(row, port)| port.held_mut().map(|listening| (row, listening)))
            {
                // A port refused holds no listener and gives nothing to wait on: its time to be
                // listened on again is the session's due.
                let Some(listener) = listening.listener.as_ref() else {
                    continue;
                };
                // A held port that listens gives no wait either; one whose open is under way is
                // still waited on, as its open takes no connection.
                if listening.held_by(held) && matches!(listening.state, PortState::Listening) {
                    continue;
                }
                // A port whose stack has a timer of its own is asked when it falls due, whatever its
                // input.
                #[cfg(all(
                    any(
                        feature = "quic",
                        all(feature = "dtls", feature = "udp-listen", feature = "listen")
                    ),
                    not(feature = "session-slot")
                ))]
                if let Some(left_ms) = listener.step_due_ms() {
                    let left_us = left_ms.saturating_mul(1_000);
                    stack_left_us = Some(stack_left_us.map_or(left_us, |held| held.min(left_us)));
                }
                let on = listener.input_wait();
                // A port whose own work waits for room on what it names is waited on for that too.
                #[cfg(feature = "secure-stream")]
                let room = listener.waits_for_room();
                #[cfg(not(feature = "secure-stream"))]
                let room = false;
                let was = listening.on;
                // A port that names no wait is asked how it stands only where it may sleep.
                #[cfg(any(feature = "quic", feature = "serial"))]
                let woke = {
                    let was_asleep = listening.asleep();
                    let asked = (on.is_some() || wakes_ports) && listener.asked_when_ready();
                    listening.on = on.filter(|_| asked);
                    listening.sleep(on.is_none() && asked && wakes_ports);
                    was_asleep && !listening.asleep()
                };
                // A build with no port that sleeps asks a port only where it names a wait.
                #[cfg(not(any(feature = "quic", feature = "serial")))]
                let woke = {
                    listening.on = on.filter(|_| listener.asked_when_ready());
                    false
                };
                if (listening.on.is_none() && was.is_some()) || woke {
                    count_port(&mut self.moves, &mut self.ports_moves);
                }
                match on {
                    Some(on) => {
                        // Named by its row, so the read asks the port a wait found ready with no
                        // walk of the ports (`LinkWait::port_row`).
                        if !waits.put(LinkWait::port(on, row, room)) {
                            // No wait can find a port ready that the read has no room to wait on:
                            // it is asked at every look until a read has room for it.
                            if listening.on.take().is_some() {
                                count_port(&mut self.moves, &mut self.ports_moves);
                            }
                            look_again = true;
                        }
                    }
                    // A sleeping port's wake, waited on beside the links, ends the wait for it.
                    None if listening.asleep() => {}
                    None => look_again = true,
                }
            }
        }
        for other in others {
            look_again |= !waits.put(other);
        }
        SessionLooks {
            look_again,
            #[cfg(wz_link_steps)]
            stack_left_us,
        }
    }

    /// Write the session's own entries of a read's wait ([`Self::put_session_waits`]) in the
    /// reader's seat `seat`, for every pass to gather with nothing of the session held
    /// ([`seat_wait`]), at `now_us`, the session's clock: each dial's answer, whatever row
    /// holds it, `others`, and `beside`, the session's wake, waited on beside every wait for at
    /// most `most_us`. Under the session's lock, by the reader that sits in the seat; the count
    /// it was written at ([`Self::entries_moves`]) is the caller's to keep.
    pub fn seat_waits<P: FacePlaces<F, N, Dial = L::Dial>>(
        &mut self,
        seat: &mut SeatWaits,
        dials: &P,
        others: impl IntoIterator<Item = LinkWait>,
        beside: Option<LinkWait>,
        most_us: u64,
        now_us: u64,
    ) {
        seat.waits.clear();
        let own = self.put_session_waits(
            &mut seat.waits,
            WaitedFaces::beside(dials, NoRowsLent),
            others,
            beside.is_some(),
        );
        seat.head.write(own, beside, most_us, now_us);
        seat.written = true;
    }

    /// Put the session's own entries of a read's wait ([`Self::put_session_waits`]) in the wait's
    /// buffer after the faces' half `faces`, and what they add beside them in `head`, for
    /// [`head_wait`] to make the wait of: a session whose half is written anew at each wait keeps
    /// no seat. A dial of a place of `dials` whose row is lent is passed over: its answer is the
    /// step's that holds the row. Nothing is put, and no port asked, where a face holds input or
    /// the buffer was not put back: that wait is none, or a look, whatever the session's half.
    /// Under the session's lock, at `now_us`, the session's clock.
    #[allow(clippy::too_many_arguments)]
    pub fn seat_into<P: FacePlaces<F, N, Dial = L::Dial>, R: RowsLent>(
        &mut self,
        faces: &mut FacesWaited<'_>,
        head: &mut SeatHead,
        dials: WaitedFaces<'_, P, R>,
        others: impl IntoIterator<Item = LinkWait>,
        beside: Option<LinkWait>,
        most_us: u64,
        now_us: u64,
    ) {
        if faces.holds {
            return;
        }
        let Some(waits) = faces.waits.as_mut() else {
            return;
        };
        let own = self.put_session_waits(waits, dials, others, beside.is_some());
        head.write(own, beside, most_us, now_us);
    }

    /// The count of the changes of what the session's own entries of a read's wait are read off
    /// ([`Self::put_session_waits`]): a port's, and, where the dials name their answers, every
    /// reach of a face, whose place holds its dial. Equal at two reads, an entry written in the
    /// reader's seat at the first still stands ([`Self::seat_waits`]). Wraps; only its change is
    /// read.
    pub fn entries_moves(&self) -> u32 {
        if self.dials_name_answers() {
            return self.moves;
        }
        #[cfg(feature = "listen")]
        {
            self.ports_moves
        }
        #[cfg(not(feature = "listen"))]
        {
            0
        }
    }

    /// A read's wait written anew for that read alone, as a session that keeps no seat across
    /// reads makes it: the session's half put after the faces' half `faces` ([`Self::seat_into`])
    /// and the wait made of both ([`head_wait`]), on the session's clock read as 0. What a test
    /// of the supervisor waits with.
    #[cfg(test)]
    pub(crate) fn wait_anew<P: FacePlaces<F, N, Dial = L::Dial>, R: RowsLent>(
        &mut self,
        mut faces: FacesWaited<'_>,
        dials: WaitedFaces<'_, P, R>,
        most_us: u64,
        others: impl IntoIterator<Item = LinkWait>,
        beside: Option<LinkWait>,
    ) -> IdleWait {
        let lent = dials.lent;
        let mut head = SeatHead::new();
        self.seat_into(&mut faces, &mut head, dials, others, beside, most_us, 0);
        head_wait(faces, &head, lent, most_us, 0)
    }

    /// The faces' half of a wait read off the wires the records of `faces` keep, each face whose
    /// row is lent passed over: what a test of the supervisor, whose faces lie in no rows, hands
    /// [`Self::wait_anew`] in the place of the rows' half (`super::row_wait`).
    #[cfg(test)]
    pub(crate) fn wire_waits<'r, P: FacePlaces<F, N, Dial = L::Dial>, R: RowsLent>(
        &self,
        room: &'r mut WaitRoom,
        faces: WaitedFaces<'_, P, R>,
    ) -> FacesWaited<'r> {
        let WaitedFaces { table, lent } = faces;
        face_waits(
            room,
            table
                .placed()
                .filter(move |(at, _)| !lent.holds(*at))
                .filter_map(|(at, place)| {
                    let wire = place.face.link().wire()?;
                    let look = wire.look();
                    let on = wire.input_wait();
                    #[cfg(wz_link_steps)]
                    let left_ms = on
                        .filter(|_| {
                            !matches!(look, WireLook::HoldsInput | WireLook::WaitsForBuffer)
                        })
                        .and_then(|_| wire.step_due_ms());
                    Some(FaceEntry::of(
                        at,
                        look,
                        on,
                        #[cfg(wz_link_steps)]
                        left_ms,
                    ))
                }),
        )
    }

    /// Whether the session's dials may name their answers to a wait
    /// ([`PendingDial::NAMES_ANSWER`]): known when compiled, so a stack whose dials never do
    /// builds neither the entry nor the look for one.
    #[inline(always)]
    pub fn dials_name_answers(&self) -> bool {
        <L::Dial as PendingDial<L::Body, N>>::NAMES_ANSWER
    }

    /// Each dial's answer a read waits on, handed to `each` as its entry, named by its face's row:
    /// the dial of each face of `dials` whose row is not lent and whose link has no wire yet, where
    /// the stack's dials name their answers ([`Self::dials_name_answers`]), and none elsewhere.
    /// One body for the session's half a read gathers apart (`Self::put_session_waits`) and the
    /// entries a read whose one face is its dial role's puts in its rows itself
    /// ([`WaitRoom::rows`]).
    pub fn dial_answers<P: FacePlaces<F, N, Dial = L::Dial>, R: RowsLent>(
        &self,
        dials: WaitedFaces<'_, P, R>,
        mut each: impl FnMut(LinkWait),
    ) {
        if !self.dials_name_answers() {
            return;
        }
        let WaitedFaces { table, lent } = dials;
        for (at, place) in table.placed() {
            if lent.holds(at) || place.face.link().wire().is_some() {
                continue;
            }
            if let Some(on) = place
                .dials
                .as_ref()
                .and_then(|dial| dial.pending.answer_wait())
            {
                each(LinkWait::room(on).of_face(at));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows over a place hold the waits put in them up to their room and refuse the one past it,
    /// read as a slice of what was put; a clear keeps the rows, a truncate keeps the first. Turned
    /// red by rows that write past their room, read past what was put, or let their room go.
    #[test]
    fn rows_over_a_place_hold_up_to_their_room() {
        let mut place = [LinkWait::input(WaitOn::Socket(0)); 2];
        let at = core::ptr::NonNull::from(&mut place).cast::<LinkWait>();
        // SAFETY: the place is two waits, aligned for them, reached through the rows alone until
        // they go.
        let mut rows = unsafe { WaitRows::over(at, 2) };
        let first = LinkWait::input(WaitOn::Socket(3));
        let second = LinkWait::input(WaitOn::Wake(1));
        assert!(rows.is_empty());
        assert_eq!(rows.room(), 2);
        assert!(rows.put(first));
        assert!(rows.put(second));
        assert!(
            !rows.put(LinkWait::room(WaitOn::Socket(5))),
            "no row past the room"
        );
        assert_eq!(rows, [first, second]);
        rows.truncate(1);
        assert_eq!(rows, [first]);
        rows.clear();
        assert!(rows.is_empty());
        assert_eq!(rows.room(), 2, "the rows are kept");
    }

    /// A read that puts its entries in the room's buffer itself finds the room's own rows there,
    /// writes and clears them in place, and finds none while a wait gathered in the room is out;
    /// an entry that names no timer of its stack bounds no wait by one. Turned red by rows that
    /// are not the room's place, rows handed while a wait holds them, or a timer read off an
    /// entry that names none.
    #[test]
    fn a_rooms_rows_are_handed_in_place_and_not_while_a_wait_holds_them() {
        let mut place = [LinkWait::input(WaitOn::Socket(0)); 2];
        let at = core::ptr::NonNull::from(&mut place).cast::<LinkWait>();
        // SAFETY: the place is two waits, aligned for them, reached through the room alone until
        // it goes.
        let mut room = unsafe { WaitRoom::over(at, 2) };
        let rows = room.rows().expect("the rows are in the room");
        assert!(rows.put(LinkWait::input(WaitOn::Socket(3))));
        assert_eq!(rows.len(), 1);
        assert!(
            core::ptr::eq(rows.as_ptr(), at.as_ptr()),
            "the place's rows"
        );
        rows.clear();
        let out = room.waits.take();
        assert!(room.rows().is_none(), "no rows while a wait holds them");
        room.waits = out;
        assert!(
            room.rows().is_some_and(|rows| rows.is_empty()),
            "CONTROL: the rows back, empty"
        );
        assert_eq!(FaceEntry::Holds.stack_left_us(), None);
        assert_eq!(FaceEntry::OwnLoop.stack_left_us(), None);
        assert_eq!(FaceEntry::Unnamed.stack_left_us(), None);
    }

    /// A room over a place gathers its waits there and takes nothing of the heap, and a wait put
    /// back returns the same rows, emptied, to it. Turned red by a room over a place that takes a
    /// block, or a put back that leaves the room another buffer or one not emptied.
    #[test]
    fn a_room_over_a_place_takes_nothing_of_the_heap() {
        let mut place = [LinkWait::input(WaitOn::Socket(0)); 3];
        let at = core::ptr::NonNull::from(&mut place).cast::<LinkWait>();
        let ((room, put), made) = crate::table_tests::allocations(|| {
            // SAFETY: the place is three waits, aligned for them, reached through the room alone
            // until it goes.
            let mut room = unsafe { WaitRoom::over(at, 3) };
            let mut rows = room.waits.take().expect("the rows are in the room");
            let put = rows.put(LinkWait::input(WaitOn::Socket(3)));
            room.put_back(IdleWait::on(rows, 0));
            (room, put)
        });
        assert!(put, "CONTROL: the wait was put in the rows");
        assert_eq!(made, 0, "nothing of the heap");
        let rows = room.waits.as_ref().expect("the rows are back");
        assert!(rows.is_empty(), "put back emptied");
        assert_eq!(rows.room(), 3);
        assert!(
            core::ptr::eq(rows.as_ptr(), at.as_ptr()),
            "the place's rows"
        );
    }
}
