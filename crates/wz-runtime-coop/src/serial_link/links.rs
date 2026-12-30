// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The handshake of the session's link over a serial line, and the stack that opens it beside the
//! links of another.
//!
//! A link over a line is a stream link under zenoh's serial framing ([`super::SerialFraming`]),
//! its line held as a stream link holds its socket, so it is one of the stack's own stream links
//! and read as they are. A line has its own handshake before the session's: a dial writes `INIT`
//! and waits for `INIT|ACK` ([`SerialDial`]), and a listener answers the `INIT` it reads. Both
//! read into the buffer of the link they make, so a link is handed to its session the moment the
//! handshake ends and nothing read before is lost.
//!
//! [`SerialLinks`] puts these beside the links of any stack of the heap profile: a `serial/`
//! locator is dialled and listened on here, every other is the stack's, so a build without
//! serial links carries none of this.
//!
//! The locator's keys are read as upstream reads them. `tout` is how long a dial waits after the
//! peer's `RESET` before it writes `INIT` again
//! (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `port.connect(Some(Duration::from_micros(tout))).await?;`).
//! `release_on_close` is what a listener does with its line once the link over it ends: let it
//! go and open it again for the next peer, or keep it open for the next peer
//! (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `if release_on_close {`); a dialled link
//! lets its line go with it either way, as upstream's dialled link does when it is dropped.

use core::cell::RefCell;
use core::ffi::c_int;
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ops::Deref;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::serial_link::{
    encode_frame_into, next_frame_in, pending_init_header, DestuffBuffer, HandshakeStep,
    SerialHandshake, SERIAL_EOP, SERIAL_FLAG_ACK, SERIAL_FLAG_INIT, SERIAL_MAX_COBS_BUF,
};

use super::{SerialDevice, SerialFraming, SerialOpen};
use crate::erased_socket::{ErasedSocket, HoldsSocket};
use crate::ip_link::PlacesStream;
use crate::link_cells::{CellRc, CellSource, CountKind, OneTask};
use crate::link_storage::{BufferSource, RxOf, TxOf};
use crate::session_drive::{
    BodyPlace, KeepDial, LinkListener, LinkWait, ListenerBeside, Locator, PendingDial,
    SerialLocator, SessionLinks, WaitOn,
};
use crate::stream_link::{StreamFlow, StreamFraming, Taken, OPEN_WAIT_US};
use wz_session_core::transport_refusal::LinkOpenError;

/// The room of a frame of the handshake: a header and no batch, stuffed, and its EOP.
const HANDSHAKE_FRAME_BYTES: usize = 16;

/// A frame of the handshake and how far the line has taken it.
struct HandshakeOut {
    bytes: [u8; HANDSHAKE_FRAME_BYTES],
    len: usize,
    from: usize,
}

impl HandshakeOut {
    /// The frame of no batch behind `header`, none of it written yet.
    fn of(header: u8) -> Result<Self, LinkOpenError> {
        let mut bytes = [0; HANDSHAKE_FRAME_BYTES];
        let len = encode_frame_into(header, &[], &mut bytes).map_err(|_| LinkOpenError::Refused)?;
        Ok(Self {
            bytes,
            len,
            from: 0,
        })
    }

    /// Write what the line has not taken of the frame, as far as `line` takes it without
    /// waiting: `true` once all of it is written; a line that fails refuses the handshake.
    fn write<D: SerialDevice>(&mut self, line: &D) -> Result<bool, LinkOpenError> {
        while self.from < self.len {
            let rest = self.bytes.get(self.from..self.len).unwrap_or_default();
            match line.write(rest) {
                Ok(0) => return Ok(false),
                Ok(taken) => self.from = self.from.saturating_add(taken).min(self.len),
                Err(_) => return Err(LinkOpenError::Refused),
            }
        }
        Ok(true)
    }
}

/// Read what `line` has queued into `bytes` behind the `filled` read before, without waiting:
/// `true` when bytes were read, `false` when none are queued or no room is left; a line that fails
/// or hangs up refuses the handshake.
fn read_line<D: SerialDevice>(
    line: &D,
    bytes: &mut [u8],
    filled: &mut usize,
) -> Result<bool, LinkOpenError> {
    let room = bytes.get_mut(*filled..).unwrap_or_default();
    if room.is_empty() {
        return Ok(false);
    }
    match line.try_read(room) {
        Ok(Some(0)) | Err(_) => Err(LinkOpenError::Refused),
        Ok(Some(read)) => {
            *filled = filled.saturating_add(read);
            Ok(true)
        }
        Ok(None) => Ok(false),
    }
}

/// What a listener keeps of its line between the links over it: the line, while the listener
/// keeps it open and no link holds it, and whether a link holds it now. The line has one owner at
/// a time: this home, or the one link over it ([`LineLease`]), which gives it back as it ends.
struct LineHome<D> {
    kept: Option<D>,
    out: bool,
    keep: bool,
    /// What the line coming back wakes: the listener's owner, which no wait on the port tells
    /// that the line is free for the next link ([`LinkListener::wake_on_progress`]).
    waker: Option<core::task::Waker>,
}

impl<D> LineHome<D> {
    /// The home of a listener's line, holding none yet: `keep` when the listener keeps its line
    /// open between links, as a locator that does not release it on close asks.
    fn new(keep: bool) -> Self {
        Self {
            kept: None,
            out: false,
            keep,
            waker: None,
        }
    }

    /// The line the listener kept, for a link to take, when no link holds the line now: `None`
    /// while one does, `Some(None)` when the line is to be opened.
    fn free(&mut self) -> Option<Option<D>> {
        if self.out {
            None
        } else {
            Some(self.kept.take())
        }
    }

    /// `line` back from the link that held it: kept for the next link when the listener keeps
    /// its line, and answered to be closed otherwise.
    fn back(&mut self, line: D) -> Option<D> {
        self.out = false;
        if self.keep {
            self.kept = Some(line);
            None
        } else {
            Some(line)
        }
    }
}

/// The handle a listener and the link over its line share the line's home by. The link is held
/// with its face and the listener with the session, which several threads may hold apart, so it
/// is counted as what links share ([`CountKind::Shared`]).
type HomeOf<D, M> = CellRc<<M as CountKind>::Local<LineHome<D>>, M>;

/// A serial line, owned by the one link over it for as long as the link lives: a line a listener
/// opened goes back to the listener's home as the link ends, which tells the listener the line is
/// free, and a dialled line is closed with its link. No handle on the line is shared, so the link
/// holding it is moved with its face whole.
pub struct LineLease<D, M: CountKind = OneTask> {
    line: ManuallyDrop<D>,
    home: Option<HomeOf<D, M>>,
}

impl<D, M: CountKind> LineLease<D, M> {
    /// `line`, owned by a dialled link alone and closed with it.
    pub fn owned(line: D) -> Self {
        Self {
            line: ManuallyDrop::new(line),
            home: None,
        }
    }

    /// `line`, taken from `home` (kept there, or opened for it) by the link made over it, and
    /// given back as that link ends.
    fn homed(line: D, home: HomeOf<D, M>) -> Self {
        M::with_local::<LineHome<D>, ()>(&home, |home| home.out = true);
        Self {
            line: ManuallyDrop::new(line),
            home: Some(home),
        }
    }
}

// The lease is the socket of the link that holds the line: asked as the line is.
impl<D: SerialDevice, M: CountKind> SerialDevice for LineLease<D, M> {
    type Error = D::Error;

    fn lost_cause_of(error: &D::Error) -> wz_session_core::link::LostCause {
        D::lost_cause_of(error)
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, D::Error> {
        self.line.write(bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.line.wait_readable(timeout_ms);
    }

    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.line.wait_writable(timeout_us)
    }

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, D::Error> {
        self.line.try_read(buf)
    }

    fn discard_queued(&self) -> Result<(), D::Error> {
        self.line.discard_queued()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.line.input_wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.line.room_wait()
    }
}

impl<D, M: CountKind> Deref for LineLease<D, M> {
    type Target = D;

    fn deref(&self) -> &D {
        &self.line
    }
}

impl<D, M: CountKind> Drop for LineLease<D, M> {
    fn drop(&mut self) {
        // SAFETY: `drop` runs once, and nothing reads the line after it is taken here.
        let line = unsafe { ManuallyDrop::take(&mut self.line) };
        if let Some(home) = self.home.take() {
            // A line the home does not keep is closed here, out of the home's hold, and the
            // listener's owner is woken out of it too, once the line is free for the next link.
            let (closed, waker) = M::with_local::<LineHome<D>, _>(&home, |home| {
                (home.back(line), home.waker.clone())
            });
            drop(closed);
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
}

/// What every serial link of a [`SerialLinks`] is given besides its line: the session's tables
/// and cells when it lent them, the slots its frames are encoded into, and whether its owner
/// waits.
struct SerialShape<N: CountKind> {
    lent: N::Buffers,
    cells: N::Cells,
    owner_waits: bool,
    tx_slots: usize,
    tx_capacity: usize,
    /// The most every link keeps of the interfaces its stack names
    /// ([`SessionLinks::hold_interfaces_to`]).
    #[cfg(feature = "link-interfaces")]
    interfaces: wz_session_core::link::InterfaceBounds,
    /// Whether every link reads a handshake message longer than its buffer through
    /// ([`SessionLinks::read_handshakes_through`]).
    #[cfg(feature = "handshake-sieve")]
    reads_through: bool,
}

// Not derived: a derive would ask `N: Clone` and `N: Default` of a kind of count.
impl<N: CountKind> Clone for SerialShape<N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<N: CountKind> Copy for SerialShape<N> {}

impl<N: CountKind> Default for SerialShape<N> {
    fn default() -> Self {
        Self {
            lent: Default::default(),
            cells: Default::default(),
            owner_waits: false,
            tx_slots: 0,
            tx_capacity: 0,
            #[cfg(feature = "link-interfaces")]
            interfaces: wz_session_core::link::InterfaceBounds::BUILD,
            #[cfg(feature = "handshake-sieve")]
            reads_through: true,
        }
    }
}

impl<N: CountKind> SerialShape<N> {
    /// The buffers of one link, claimed as every link's of the stack are: its receive buffer
    /// holds the largest frame; [`LinkOpenError::Exhausted`] when the session's have none left.
    fn buffers(&self) -> Result<(RxOf<N>, TxOf<N>), LinkOpenError> {
        self.lent
            .buffers(SERIAL_MAX_COBS_BUF, self.tx_slots, self.tx_capacity)
    }

    /// The link over `line`, which `at` named, its handshake made and `held` bytes of what the
    /// line delivered after it at the front of `rx`: a stream link under the serial framing,
    /// placed in `place` by the stack `T` as one of its own stream links, refused as the place
    /// is when it has no room.
    fn link<D, T>(
        &self,
        line: LineLease<D, N::Shared>,
        at: SerialLocator,
        rx: RxOf<N>,
        (held, tx): (usize, TxOf<N>),
        place: &mut dyn BodyPlace<T::Body>,
    ) -> Result<(), LinkOpenError>
    where
        D: SerialDevice + 'static,
        T: PlacesStream<N>,
        N::Flag: HoldsSocket<LineLease<D, N::Shared>>,
    {
        let owner_waits = self.owner_waits;
        #[cfg(feature = "link-interfaces")]
        let interfaces = self.interfaces;
        #[cfg(feature = "handshake-sieve")]
        let reads_through = self.reads_through;
        let line = ErasedSocket::line(line).ok_or(LinkOpenError::Unsupported)?;
        // A line's ends are its device's name, which every row of the build holds.
        T::place(place, &self.cells, true, |place| {
            let link = StreamFlow::erased_in(
                place,
                line,
                rx,
                held,
                tx,
                StreamFraming::Serial(SerialFraming::new(at)),
            );
            if owner_waits {
                link.wait_by_owner();
            }
            #[cfg(feature = "link-interfaces")]
            link.hold_interfaces_to(interfaces);
            #[cfg(feature = "handshake-sieve")]
            link.read_handshakes_through(reads_through);
            link
        })
    }
}

/// A `serial/` dial under way: its line open, its `INIT` written, and the peer's answer read
/// into the buffer of the link it makes.
struct SerialDialing<D, N: CountKind> {
    line: LineLease<D, N::Shared>,
    at: SerialLocator,
    rx: RxOf<N>,
    tx: TxOf<N>,
    /// How many bytes at the front of the receive buffer were read and are not yet a frame.
    filled: usize,
    /// What the line has not taken of the `INIT`.
    init: HandshakeOut,
    /// When the `INIT` is written again, after the peer's `RESET`.
    resend_at_us: Option<u64>,
    destuffed: DestuffBuffer,
}

impl<D: SerialDevice, N: CountKind> SerialDialing<D, N> {
    /// One step of the dial at `now_us` on the opener's clock, without waiting: the peer's
    /// `INIT|ACK` makes the link, with what the line delivered behind it at the front of the
    /// receive buffer, its `RESET` has the `INIT` written again once the locator's `tout` has
    /// passed, and any other answer, or a line that fails or ends, refuses the dial; `None` while
    /// it waits.
    fn step(&mut self, now_us: u64) -> Option<Result<usize, LinkOpenError>> {
        if let Some(at) = self.resend_at_us {
            if now_us < at {
                return None;
            }
            self.resend_at_us = None;
            self.init.from = 0;
        }
        match self.init.write(&self.line) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(refused) => return Some(Err(refused)),
        }
        let initiator = SerialHandshake::initiator();
        // A link of a pool that holds no buffer and finds none free reads nothing yet.
        let bytes = self.rx.bytes()?;
        loop {
            match next_frame_in(bytes, &mut self.filled, &mut self.destuffed) {
                Some(Ok((header, _payload))) => {
                    return match initiator.on_header(header) {
                        HandshakeStep::Connected => Some(Ok(self.filled)),
                        HandshakeStep::Throttle => {
                            let tout_us = self.at.options.timeout_us;
                            self.resend_at_us = Some(now_us.saturating_add(tout_us));
                            None
                        }
                        HandshakeStep::Failed | HandshakeStep::EmitAndConnect(_) => {
                            Some(Err(LinkOpenError::Refused))
                        }
                    };
                }
                // A frame the line damaged is passed over.
                Some(Err(_)) => continue,
                None => {}
            }
            match read_line(&self.line, bytes, &mut self.filled) {
                Ok(true) => {}
                Ok(false) => return None,
                Err(refused) => return Some(Err(refused)),
            }
        }
    }
}

/// The handshake of a `serial/` dial over the line `D` for sessions that count as `N` does, as a
/// cell holds it: taken out whole once the peer answers.
type DialCell<D, N> = RefCell<Option<SerialDialing<D, N>>>;

/// A `serial/` dial ([`SessionLinks::begin_initiator`]): asked at each poll, without waiting,
/// until the peer answers its `INIT`, timed on the opener's clock. Its handshake lies in a cell of
/// the table its link is made in, or on the heap where the stack's links are, so a dial is a
/// handle. Its link is placed by the stack `T` the serial links wrap.
pub struct SerialDial<O: SerialOpen, T, N: CountKind = OneTask> {
    dialing: Option<CellRc<DialCell<O::Device, N>, N>>,
    opener: O,
    shape: SerialShape<N>,
    placing: PhantomData<fn() -> T>,
}

impl<O, T, N> PendingDial<T::Body, N> for SerialDial<O, T, N>
where
    O: SerialOpen,
    O::Device: 'static,
    T: PlacesStream<N>,
    N: CountKind,
    N::Flag: HoldsSocket<LineLease<O::Device, N::Shared>>,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        let now_us = self.opener.now_us();
        let made = self
            .dialing
            .as_deref()?
            .borrow_mut()
            .as_mut()?
            .step(now_us)?;
        // The dial's cell goes back before its link's place is asked for, so a holder that claims
        // one for it holds one cell of the table between the two, as the link alone does.
        let cell = self.dialing.take()?;
        let dialing = cell.borrow_mut().take();
        drop(cell);
        let dialing = dialing?;
        Some(made.and_then(|held| {
            self.shape.link::<O::Device, T>(
                dialing.line,
                dialing.at,
                dialing.rx,
                (held, dialing.tx),
                place,
            )
        }))
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }
}

impl<O, T, N> SerialDial<O, T, N>
where
    O: SerialOpen,
    O::Device: 'static,
    T: PlacesStream<N>,
    N: CountKind,
    N::Flag: HoldsSocket<LineLease<O::Device, N::Shared>>,
{
    /// The dial, waited out: asked again each time the line has something to read or the
    /// `INIT` is due again, until the peer answers or [`OPEN_WAIT_US`] has passed on the
    /// opener's clock, which refuses it as an open worth trying later. The link is written in
    /// `place`.
    fn wait(mut self, place: &mut dyn BodyPlace<T::Body>) -> Result<(), LinkOpenError> {
        let deadline = self.opener.now_us().saturating_add(OPEN_WAIT_US);
        loop {
            if let Some(made) = self.poll_in(place) {
                return made;
            }
            let now = self.opener.now_us();
            let cell = self.dialing.as_deref().ok_or(LinkOpenError::Refused)?;
            let held = cell.borrow();
            let dialing = held.as_ref().ok_or(LinkOpenError::Refused)?;
            if now >= deadline {
                return Err(LinkOpenError::Refused);
            }
            let until = dialing.resend_at_us.unwrap_or(deadline).min(deadline);
            let wait_ms = until.saturating_sub(now).div_ceil(1_000);
            dialing
                .line
                .wait_readable(c_int::try_from(wait_ms).unwrap_or(c_int::MAX));
        }
    }
}

/// A dial of [`SerialLinks`] over the stack `T`: the stack's, or a serial one.
pub enum SerialLinksDial<D, O: SerialOpen, T, N: CountKind = OneTask> {
    /// A dial of the stack the serial links stand beside.
    Links(D),
    /// A `serial/` dial.
    Serial(SerialDial<O, T, N>),
}

impl<D, O, T, N> PendingDial<T::Body, N> for SerialLinksDial<D, O, T, N>
where
    D: PendingDial<T::Body, N>,
    O: SerialOpen,
    O::Device: 'static,
    T: PlacesStream<N>,
    N: CountKind,
    N::Flag: HoldsSocket<LineLease<O::Device, N::Shared>>,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match self {
            Self::Links(dial) => dial.poll_in(place),
            Self::Serial(dial) => dial.poll_in(place),
        }
    }

    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Links(dial) => dial.link_cells(),
            Self::Serial(dial) => dial.link_cells(),
        }
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        match self {
            Self::Links(dial) => dial.answer_wait(),
            Self::Serial(dial) => dial.answer_wait(),
        }
    }

    // The stack's own dials name none.
    const NAMES_ANSWER: bool = <D as PendingDial<T::Body, N>>::NAMES_ANSWER;
}

/// A line a listener waits on for its peer's `INIT`, and the buffers of the link it makes.
struct SerialAccepting<D, N: CountKind> {
    line: LineLease<D, N::Shared>,
    rx: RxOf<N>,
    tx: TxOf<N>,
    /// How many bytes at the front of the receive buffer were read and are not yet searched.
    filled: usize,
    /// The `INIT|ACK` that answers the peer's `INIT`, once one is read, and how far the line has
    /// taken it.
    answer: Option<HandshakeOut>,
}

impl<D: SerialDevice, N: CountKind> SerialAccepting<D, N> {
    /// One step of the listener's handshake, without waiting: read what the line holds and answer
    /// the last `INIT` an end marker closed with `INIT|ACK`, `true` once the answer is written
    /// whole. Every other frame, and the bytes before them, are stale: a peer that dials writes
    /// nothing but its `INIT` until it is answered. The `INIT` is searched for behind stale bytes
    /// the line left in front of it (`pending_init_header`), because the peer writes it once. A
    /// line that fails or hangs up is [`LinkOpenError::Refused`].
    fn step(&mut self) -> Result<bool, LinkOpenError> {
        if self.answer.is_none() {
            let Some(bytes) = self.rx.bytes() else {
                return Ok(false);
            };
            while read_line(&self.line, bytes, &mut self.filled)? {}
            let filled = self.filled;
            let held = bytes.get(..filled).unwrap_or_default();
            let init = pending_init_header(held);
            // What an end marker closed has been searched; the tail after the last one may be the
            // start of a frame, unless it fills the buffer and so can be none.
            let spent = match held.iter().rposition(|&byte| byte == SERIAL_EOP) {
                _ if init.is_some() => filled,
                Some(eop) => eop.saturating_add(1),
                None if filled == bytes.len() => filled,
                None => 0,
            };
            bytes.copy_within(spent..filled, 0);
            self.filled = filled.saturating_sub(spent);
            if init.is_none() {
                return Ok(false);
            }
            self.answer = Some(HandshakeOut::of(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK)?);
        }
        match self.answer.as_mut() {
            Some(answer) => answer.write(&self.line),
            None => Ok(false),
        }
    }
}

/// The accepting end of a serial line: one link at a time, since a line is point-to-point. The
/// line is opened when the listener is made, as zenoh-pico's listen opens its device, so a peer's
/// `INIT` written once the listen returns is not cleared by a later open; the next accept waits
/// for the link over it to end, as upstream's waits while its link is connected
/// (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `while is_connected.load(Ordering::Acquire) {`).
/// The line waits for the peer's `INIT` (`waiting`), and its link is made once the `INIT` is
/// answered. Its links are placed by the stack `T` the serial links wrap.
pub struct SerialListener<O: SerialOpen, T, N: CountKind> {
    opener: O,
    at: SerialLocator,
    shape: SerialShape<N>,
    waiting: RefCell<Option<SerialAccepting<O::Device, N>>>,
    /// Where the line is kept between links when the locator does not release it on close, and
    /// whether a link holds it now ([`LineLease`]).
    home: HomeOf<O::Device, N::Shared>,
    placing: PhantomData<fn() -> T>,
}

impl<O: SerialOpen, T, N: CountKind> SerialListener<O, T, N> {
    /// Take the line for the next link and wait on it for the peer's `INIT` (`waiting`): the
    /// line kept between links, or the line opened now, and the buffers of its link. `false`,
    /// with nothing taken, while a link still holds the line. Only this listener lends the line,
    /// so a line found free stays free until the lease below takes it.
    fn wait_on_line(&self) -> Result<bool, LinkOpenError> {
        let free = <N::Shared as CountKind>::with_local::<LineHome<O::Device>, _>(
            &self.home,
            LineHome::free,
        );
        let Some(kept) = free else {
            return Ok(false);
        };
        let line = match kept {
            Some(line) => line,
            None => self.opener.open(&self.at)?,
        };
        let line = LineLease::homed(line, self.home.clone());
        let (rx, tx) = self.shape.buffers()?;
        *self.waiting.borrow_mut() = Some(SerialAccepting {
            line,
            rx,
            tx,
            filled: 0,
            answer: None,
        });
        Ok(true)
    }
}

impl<O, T, N> LinkListener<T::Body, N> for SerialListener<O, T, N>
where
    O: SerialOpen,
    O::Device: 'static,
    T: PlacesStream<N>,
    N: CountKind,
    N::Flag: HoldsSocket<LineLease<O::Device, N::Shared>>,
{
    fn local(&self) -> Locator {
        Locator::Serial(self.at)
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<T::Body>) -> Taken {
        let idle = self.waiting.borrow().is_none();
        if idle {
            match self.wait_on_line() {
                Ok(true) => {}
                Ok(false) => return Taken::Nothing,
                Err(refused) => return Taken::of(refused),
            }
        }
        let step = match self.waiting.borrow_mut().as_mut() {
            Some(one) => one.step(),
            None => return Taken::Nothing,
        };
        match step {
            Ok(false) => Taken::Nothing,
            Ok(true) => {
                let Some(one) = self.waiting.borrow_mut().take() else {
                    return Taken::Nothing;
                };
                Taken::written(self.shape.link::<O::Device, T>(
                    one.line,
                    self.at,
                    one.rx,
                    (one.filled, one.tx),
                    place,
                ))
            }
            // A line that failed is let go, kept or not, and opened again by the next call.
            Err(_) => {
                self.waiting.borrow_mut().take();
                let failed = <N::Shared as CountKind>::with_local::<LineHome<O::Device>, _>(
                    &self.home,
                    |home| home.kept.take(),
                );
                drop(failed);
                Taken::Nothing
            }
        }
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.waiting
            .borrow()
            .as_ref()
            .and_then(|one| one.line.input_wait())
    }

    // A line waited on for the peer's `INIT` is read once a wait finds its input; one a link
    // holds is the link's, and the listener is asked again only once the line comes back, which
    // wakes its owner. An answer the line has taken in part, and a line not taken yet, are
    // stepped at every step.
    fn asked_when_ready(&self) -> bool {
        match self.waiting.try_borrow() {
            Ok(waiting) => match waiting.as_ref() {
                Some(one) => one.answer.is_none(),
                None => <N::Shared as CountKind>::with_local::<LineHome<O::Device>, _>(
                    &self.home,
                    |home| home.out,
                ),
            },
            Err(_) => false,
        }
    }

    // An accept begins the answer to the `INIT` it read, and hands a link the line.
    fn accept_may_start_work(&self) -> bool {
        true
    }

    fn wake_on_progress(&self, waker: &core::task::Waker) {
        <N::Shared as CountKind>::with_local::<LineHome<O::Device>, _>(&self.home, |home| {
            home.waker = Some(waker.clone());
        });
    }
}

/// The links of the stack `S` and serial links beside them, over the lines `O` opens: a
/// `serial/` locator is dialled and listened on here, any other is the stack's. Serial links take
/// their buffers and cells from what the session lends the stack, and are placed by the stack as
/// its own stream links ([`PlacesStream`]), read as it reads every link of its own. `N` is how
/// the sessions they serve count the handles on a link, as `S`'s sessions do.
pub struct SerialLinks<S, O, N: CountKind = OneTask> {
    links: S,
    opener: O,
    shape: SerialShape<N>,
}

impl<S, O: SerialOpen> SerialLinks<S, O> {
    /// The links of `links`, and serial links over the lines `opener` opens.
    pub fn new(links: S, opener: O) -> Self {
        Self {
            links,
            opener,
            shape: SerialShape::default(),
        }
    }
}

impl<S, O: SerialOpen, N: CountKind> SerialLinks<S, O, N> {
    /// The same links, for sessions that count the handles on a link as `M` does, over `links`,
    /// the stack's links counted so: asked before a session is opened over them, which is when it
    /// lends them its cells.
    pub fn counted_by<M: CountKind, T>(self, links: T) -> SerialLinks<T, O, M> {
        debug_assert!(
            self.shape.cells.table().is_none() && self.shape.lent.tables().is_none(),
            "cells and buffers are lent after the links are made"
        );
        SerialLinks {
            links,
            opener: self.opener,
            shape: SerialShape {
                lent: Default::default(),
                cells: Default::default(),
                owner_waits: self.shape.owner_waits,
                tx_slots: self.shape.tx_slots,
                tx_capacity: self.shape.tx_capacity,
                #[cfg(feature = "link-interfaces")]
                interfaces: self.shape.interfaces,
                #[cfg(feature = "handshake-sieve")]
                reads_through: self.shape.reads_through,
            },
        }
    }

    /// Serial links whose owner waits for their input, as the stack's links that are told so.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.owner_waits = true;
        self
    }

    /// A dial of the line `at` names: a cell claimed for its handshake, the line opened and what
    /// it holds thrown away before the `INIT`, as upstream clears its port before it connects, and
    /// the link's buffers claimed, so the peer's answer is read into its buffer. The cell is
    /// claimed first, so a dial the table has no cell for is refused before the line is opened.
    fn dial_serial<T>(&self, at: SerialLocator) -> Result<SerialDial<O, T, N>, LinkOpenError>
    where
        O: Clone,
        O::Device: 'static,
    {
        let cell = CellRc::<DialCell<O::Device, N>, N>::try_claim_of(&self.shape.cells)?;
        let line = LineLease::owned(self.opener.open(&at)?);
        line.discard_queued().map_err(|_| LinkOpenError::Refused)?;
        let (rx, tx) = self.shape.buffers()?;
        let mut init = HandshakeOut::of(SERIAL_FLAG_INIT)?;
        init.write(&line)?;
        let dialing = cell
            .made(|place| {
                place.write(RefCell::new(Some(SerialDialing {
                    line,
                    at,
                    rx,
                    tx,
                    filled: 0,
                    init,
                    resend_at_us: None,
                    destuffed: DestuffBuffer::new(),
                })))
            })
            .ok_or(LinkOpenError::Exhausted)?;
        Ok(SerialDial {
            dialing: Some(dialing),
            opener: self.opener.clone(),
            shape: self.shape,
            placing: PhantomData,
        })
    }

    /// Serial links that lend the session `slots` buffers of `bytes` each to encode its frames
    /// into; by default a slot holds the largest frame.
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }
}

/// The source of the stack these links wrap, whose platform they run on.
impl<S: crate::session_runtime::LinksEntropy, O, N: CountKind> crate::session_runtime::LinksEntropy
    for SerialLinks<S, O, N>
{
    type Source = S::Source;
}

impl<S, O, N: CountKind> SessionLinks<N> for SerialLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: SerialOpen + Clone + 'static,
    O::Device: 'static,
    N::Flag: HoldsSocket<LineLease<O::Device, N::Shared>>,
{
    // A serial link is one of the wrapped stack's own stream links, placed by it: its set closed
    // reads it with no table, an open one behind the link's tables.
    type Body = S::Body;

    type Pump = S::Pump;

    type Dial = SerialLinksDial<S::Dial, O, S, N>;

    // The groups of the stack these links wrap, which joins every group they are asked for.
    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, SerialListener<O, S, N>>;

    const IPV6: bool = S::IPV6;

    // The links of the stack beneath, and its groups, are this stack's.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = S::DATAGRAMS_HOLD;

    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = S::GROUPS_HOLD;

    // A name is resolved by the network the stack's IP links are opened on.
    const RESOLVES: bool = S::RESOLVES;

    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        self.links.resolve(name, found)
    }

    fn resolves(&self) -> bool {
        self.links.resolves()
    }

    type Waits = S::Waits;

    fn waits(&self) -> S::Waits {
        self.links.waits()
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.links.open_acceptor_in(port, place)
    }

    // A serial link is made by its handshake, which waits for the peer: a caller that opens and
    // does not ask again (a node's dialer over an endpoint its config names) is held until the
    // peer answers, as a waiting open is (`SerialDial::wait`).
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_serial() {
            Some(at) => self.dial_serial::<S>(at)?.wait(place),
            None => self.links.open_initiator_in(to, place),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
        self.links.lend_buffers(tables);
    }

    // A stack that places its links on the heap has the dials' handshakes placed there too.
    const LINK_CELL_BYTES: usize = match S::LINK_CELL_BYTES {
        0 => 0,
        links => crate::link_cells::larger_cell(
            links,
            CellRc::<DialCell<O::Device, N>, N>::cell_bytes_of(),
        ),
    };

    fn lend_cells(&mut self, cells: N::Cells) {
        self.shape.cells = cells;
        self.links.lend_cells(cells);
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }

    // The stack's own links and those of the stack it wraps are told alike.
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.shape.reads_through = through;
        self.links.read_handshakes_through(through);
    }

    // The stack's own links and those of the stack it wraps are held alike.
    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.shape.interfaces = bounds;
        self.links.hold_interfaces_to(bounds);
    }

    // A dial the wrapped stack plans reads its endpoint as that stack was told.
    #[cfg(feature = "dial-address-reader")]
    fn read_dial_addresses(&mut self, reads: bool) {
        self.links.read_dial_addresses(reads);
    }

    #[cfg(feature = "dial-address-reader")]
    fn reads_dial_addresses(&self) -> bool {
        self.links.reads_dial_addresses()
    }

    #[cfg(feature = "udp-listen")]
    fn lend_ports(&mut self, ports: crate::udp_link::LentPorts<N::Flag>) -> Result<(), usize> {
        self.links.lend_ports(ports)
    }

    fn lend_groups(&mut self, groups: N::Groups) {
        self.links.lend_groups(groups);
    }

    #[cfg(feature = "quic")]
    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        self.links.wake_on_progress(waker);
    }

    fn begin_initiator_in(
        &self,
        to: Locator,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.begin_initiator_for(to, crate::stream_link::DialPeer::NONE, keep, place)
    }

    // The wrapped stack's dial is handed the endpoint it reaches, as a secure channel there checks
    // the server by it.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: crate::stream_link::DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_serial() {
            Some(at) => self
                .dial_serial(at)
                .map(|dial| keep.keep(SerialLinksDial::Serial(dial))),
            None => self.links.begin_initiator_for(
                to,
                peer,
                |dial| keep.keep(SerialLinksDial::Links(dial)),
                place,
            ),
        }
    }

    // The stack beside is handed the text and the row, which state its socket's options and name its
    // material; a line has neither.
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        if at.as_serial().is_some() {
            return self.open_listener(at);
        }
        self.links
            .open_listener_for(at, endpoint, row)
            .map(ListenerBeside::Stack)
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = at.as_serial() else {
            return self.links.open_listener(at).map(ListenerBeside::Stack);
        };
        let listener = SerialListener {
            opener: self.opener.clone(),
            at,
            shape: self.shape,
            waiting: RefCell::new(None),
            // A heap with no room for the home refuses the listener for want of memory.
            home: CellRc::try_on_heap(<N::Shared as CountKind>::new_local(LineHome::new(
                !at.options.release_on_close,
            )))
            .ok_or(LinkOpenError::NoMemory)?,
            placing: PhantomData,
        };
        // The line is open, and cleared once, before the listen is answered: a peer that dials
        // as soon as the listen returns writes its `INIT` into a line already held, which a
        // later open would clear. A line that does not open refuses the listen, as zenoh-pico's
        // listen of a device does
        // (`vendor/zenoh-pico/src/link/transport/serial/tty_posix.c` @ `static z_result_t _z_posix_tty_listen_from_dev(`).
        listener.wait_on_line()?;
        Ok(ListenerBeside::Own(listener))
    }

    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<S::Group>, LinkOpenError> {
        self.links.open_group(endpoint, group, options, joined)
    }

    fn group_link_in(
        &self,
        sender: S::Group,
        holds: bool,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.links.group_link_in(sender, holds, place)
    }

    fn choose_group_interface(
        &self,
        group: &mut wz_session_core::group_locator::UdpGroup,
        #[cfg(feature = "link-settings")] carrier: wz_session_core::link_settings::LinkCarrier,
    ) -> bool {
        self.links.choose_group_interface(
            group,
            #[cfg(feature = "link-settings")]
            carrier,
        )
    }

    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        self.links.groups_apart()
    }
}

/// The stream links a stack wrapping these makes are placed by the stack these wrap, as these
/// place their own.
impl<S, O, N> PlacesStream<N> for SerialLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: SerialOpen + Clone + 'static,
    O::Device: 'static,
    N: CountKind,
    N::Flag: HoldsSocket<LineLease<O::Device, N::Shared>>,
{
    type Place = S::Place;

    fn place(
        place: &mut dyn BodyPlace<S::Body>,
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(
            &mut core::mem::MaybeUninit<StreamFlow<S::Place, N::Flag>>,
        ) -> &mut StreamFlow<S::Place, N::Flag>,
    ) -> Result<(), LinkOpenError> {
        S::place(place, cells, fits, make)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::Cell;
    use core::net::{Ipv4Addr, SocketAddr};

    use wz_session_core::link::{LinkEnds, LinkKind, LinkSendOutcome, LostCause};
    use wz_session_core::locator_grammar::SerialOptions;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::serial_link::{encode_frame, SERIAL_FLAG_RESET, SERIAL_MTU};

    use super::super::framing::{payload_bound, DATA_HEADER};
    use crate::ip_stack::OwnedHeapLink;
    use crate::session_drive::{
        AfterUnit, Dialled, NoWaits, OpenedLink, SerialLine, SerialPath, SessionDatagramLink,
    };

    /// One direction of a line: the bytes written into it and not read yet.
    type Queue = Rc<RefCell<VecDeque<u8>>>;

    /// A line of the test: what the link reads (the peer's writes), what it wrote, how many more
    /// bytes the line takes, and whether it hung up. A wait on it lets the test's clock run for
    /// the wait, and delivers what the peer writes meanwhile (`later`).
    struct TestLine {
        inbox: Queue,
        outbox: Queue,
        later: Queue,
        room: Rc<Cell<usize>>,
        hung: Rc<Cell<bool>>,
        now_us: Rc<Cell<u64>>,
    }

    impl SerialDevice for TestLine {
        type Error = ();

        fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            let taken = bytes.len().min(self.room.get());
            self.room.set(self.room.get().saturating_sub(taken));
            self.outbox.borrow_mut().extend(bytes.iter().take(taken));
            Ok(taken)
        }

        fn wait_readable(&self, timeout_ms: c_int) {
            let waited_us = u64::try_from(timeout_ms).unwrap_or(0).saturating_mul(1_000);
            self.now_us.set(self.now_us.get().saturating_add(waited_us));
            let mut later = self.later.borrow_mut();
            self.inbox.borrow_mut().extend(later.drain(..));
        }

        fn wait_writable(&self, _timeout_us: u64) -> (bool, u64) {
            (self.room.get() > 0, 0)
        }

        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, ()> {
            if self.hung.get() {
                return Ok(Some(0));
            }
            let mut inbox = self.inbox.borrow_mut();
            if inbox.is_empty() {
                return Ok(None);
            }
            let read = buf.len().min(inbox.len());
            for (slot, byte) in buf.iter_mut().zip(inbox.drain(..read)) {
                *slot = byte;
            }
            Ok(Some(read))
        }

        fn discard_queued(&self) -> Result<(), ()> {
            self.inbox.borrow_mut().clear();
            Ok(())
        }
    }

    /// A line that names its input's handle and nothing more.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    struct NamedLine;

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    impl SerialDevice for NamedLine {
        type Error = ();

        fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            Ok(bytes.len())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, ()> {
            Ok(None)
        }

        fn discard_queued(&self) -> Result<(), ()> {
            Ok(())
        }

        fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
            Some(crate::session_drive::WaitOn::Socket(5))
        }
    }

    /// A line that names only its input's handle names its room by the same handle. Turned red
    /// by a provided `SerialDevice::room_wait` that names nothing.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_line_that_names_its_input_names_its_room_by_the_same_handle() {
        assert_eq!(
            NamedLine.room_wait(),
            Some(crate::session_drive::WaitOn::Socket(5))
        );
    }

    /// The opener of the test: every line it opens is the one line, whose far end the test is.
    #[derive(Clone, Default)]
    struct TestOpen {
        inbox: Queue,
        outbox: Queue,
        later: Queue,
        room: Rc<Cell<usize>>,
        hung: Rc<Cell<bool>>,
        opens: Rc<Cell<usize>>,
        now_us: Rc<Cell<u64>>,
    }

    impl TestOpen {
        fn new() -> Self {
            let open = Self::default();
            open.room.set(usize::MAX);
            open
        }

        /// The peer writes the frame of `payload` behind `header`.
        fn peer_sends(&self, header: u8, payload: &[u8]) {
            self.inbox.borrow_mut().extend(frame(header, payload));
        }

        /// What the links wrote since the last look.
        fn written(&self) -> Vec<u8> {
            self.outbox.borrow_mut().drain(..).collect()
        }
    }

    impl SerialOpen for TestOpen {
        type Device = TestLine;

        // An open clears what the line held, as the host's opener does and as zenoh-pico's open of a
        // device does (`tcflush(fd, TCIOFLUSH)`).
        fn open(&self, _at: &SerialLocator) -> Result<TestLine, LinkOpenError> {
            self.opens.set(self.opens.get() + 1);
            self.inbox.borrow_mut().clear();
            Ok(TestLine {
                inbox: Rc::clone(&self.inbox),
                outbox: Rc::clone(&self.outbox),
                later: Rc::clone(&self.later),
                room: Rc::clone(&self.room),
                hung: Rc::clone(&self.hung),
                now_us: Rc::clone(&self.now_us),
            })
        }

        fn now_us(&self) -> u64 {
            self.now_us.get()
        }
    }

    /// The frame of `payload` behind `header`, as the session core writes it.
    fn frame(header: u8, payload: &[u8]) -> Vec<u8> {
        encode_frame(header, payload).expect("a frame of at most the serial MTU")
    }

    /// A stack with no link of its own, which counts the dials it was asked for.
    #[derive(Default)]
    struct NoLinks {
        dials: Cell<usize>,
    }

    impl SessionLinks for NoLinks {
        type Body = crate::session_drive::HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Dialled<crate::session_drive::HeapBody>;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<crate::session_drive::HeapBody>;
        type Waits = NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn choose_group_interface(
            &self,
            group: &mut wz_session_core::group_locator::UdpGroup,
            #[cfg(feature = "link-settings")] _: wz_session_core::link_settings::LinkCarrier,
        ) -> bool {
            crate::session_drive::listen_row_tests::names_beside(group)
        }

        fn waits(&self) -> NoWaits {
            NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
        ) -> Result<(), LinkOpenError> {
            self.dials.set(self.dials.get() + 1);
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener_for(
            &self,
            _at: Locator,
            endpoint: &str,
            row: Option<usize>,
        ) -> Result<Self::Listener, LinkOpenError> {
            Err(crate::session_drive::listen_row_tests::answer(
                endpoint, row,
            ))
        }
    }

    crate::ip_link::places_behind_tables!(
        NoLinks,
        crate::erased_socket::OneLine<LineLease<TestLine, <OneTask as CountKind>::Shared>>
    );

    fn links(open: &TestOpen) -> SerialLinks<NoLinks, TestOpen> {
        SerialLinks::new(NoLinks::default(), open.clone())
    }

    /// An interface a group's endpoint leaves open is named by the stack beside. Turned red by links
    /// that name none.
    #[test]
    fn the_stack_beside_names_a_groups_interface() {
        crate::session_drive::listen_row_tests::the_stack_beside_names_the_interface(&links(
            &TestOpen::default(),
        ));
    }

    /// A port of the stack beside is asked for by its endpoint's text and row. Turned red by a stack
    /// that drops either.
    #[test]
    fn the_stack_beside_is_handed_an_endpoint_and_its_row() {
        crate::session_drive::listen_row_tests::the_stack_beside_is_handed_the_row(&links(
            &TestOpen::default(),
        ));
    }

    fn serial(timeout_us: u64, release_on_close: bool) -> Locator {
        Locator::Serial(SerialLocator {
            line: SerialLine::device(SerialPath::new("/dev/ttyTEST0").expect("a path a row holds")),
            baudrate: 115_200,
            options: SerialOptions {
                exclusive: true,
                timeout_us,
                release_on_close,
            },
        })
    }

    /// A link dialled over the test's line, its handshake made.
    fn made(open: &TestOpen) -> OpenedLink<OwnedHeapLink> {
        let mut dial = links(open)
            .begin_initiator(serial(50_000, true))
            .expect("a dial");
        open.written();
        open.peer_sends(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]);
        match dial.poll() {
            Some(Ok(link)) => link,
            _ => panic!("the peer's INIT|ACK makes the link"),
        }
    }

    #[test]
    fn a_dial_writes_its_init_and_is_made_by_the_peers_init_ack() {
        let open = TestOpen::new();
        let mut dial = links(&open)
            .begin_initiator(serial(50_000, true))
            .expect("a dial");
        assert_eq!(open.opens.get(), 1);
        assert_eq!(open.written(), frame(SERIAL_FLAG_INIT, &[]));
        assert!(dial.poll().is_none(), "no answer yet");
        open.peer_sends(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]);
        assert!(matches!(dial.poll(), Some(Ok(_))));
    }

    #[test]
    fn a_reset_holds_the_next_init_back_for_the_locators_tout() {
        let open = TestOpen::new();
        open.now_us.set(10_000);
        let mut dial = links(&open)
            .begin_initiator(serial(2_000, true))
            .expect("a dial");
        open.written();
        open.peer_sends(SERIAL_FLAG_RESET, &[]);
        assert!(dial.poll().is_none(), "a reset is waited out");
        open.now_us.set(11_999);
        assert!(dial.poll().is_none());
        assert!(
            open.written().is_empty(),
            "no INIT before the tout has passed"
        );
        open.now_us.set(12_000);
        assert!(dial.poll().is_none());
        assert_eq!(open.written(), frame(SERIAL_FLAG_INIT, &[]));
        open.peer_sends(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]);
        assert!(matches!(dial.poll(), Some(Ok(_))));
    }

    #[test]
    fn a_dial_answered_by_anything_else_is_refused() {
        let open = TestOpen::new();
        let mut dial = links(&open)
            .begin_initiator(serial(50_000, true))
            .expect("a dial");
        open.peer_sends(DATA_HEADER, b"x");
        assert!(matches!(dial.poll(), Some(Err(LinkOpenError::Refused))));
    }

    #[test]
    fn a_link_frames_each_batch_and_hands_over_each_whole_frame_it_reads() {
        let open = TestOpen::new();
        let link = made(&open);
        assert_eq!(
            link.sink().send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(open.written(), frame(DATA_HEADER, b"abc"));
        // Bytes the line damaged, a frame of no batch, then a batch.
        open.inbox
            .borrow_mut()
            .extend([0x05, 0x11, 0x22, SERIAL_EOP]);
        open.peer_sends(DATA_HEADER, &[]);
        open.peer_sends(DATA_HEADER, b"xyz");
        let mut got = Vec::new();
        assert!(link
            .pump()
            .recv_with(&mut |batch| got.extend_from_slice(batch)));
        assert_eq!(got, b"xyz");
        assert!(!link.pump().recv_with(&mut |_| {}), "nothing more");
    }

    /// The batch a receive lends lies where it was lent, unwritten, until the link is next asked
    /// to receive: a service in between, with the peer's next frame waiting on the line, leaves it
    /// as it was. What a session's read relies on to read a sample where it lies. Turned red by a
    /// service that reads the line into the destuffing buffer.
    #[test]
    fn a_lent_batch_lies_where_it_was_lent_until_the_next_receive() {
        let open = TestOpen::new();
        let link = made(&open);
        open.peer_sends(DATA_HEADER, b"xyz");
        let mut lent: Option<(*const u8, usize)> = None;
        assert!(link
            .pump()
            .recv_with(&mut |batch| lent = Some((batch.as_ptr(), batch.len()))));
        let (at, len) = lent.expect("a batch");
        open.peer_sends(DATA_HEADER, b"uvw");
        link.pump().service();
        // SAFETY: the bytes lie in the link's destuffing buffer, which the link holds and which
        // nothing writes until the next receive below; this read is before it.
        let still = unsafe { core::slice::from_raw_parts(at, len) };
        assert_eq!(still, b"xyz", "a service leaves the lent batch as it was");
        let mut next = Vec::new();
        assert!(link
            .pump()
            .recv_with(&mut |batch| next.extend_from_slice(batch)));
        assert_eq!(next, b"uvw");
    }

    /// A link keeps what its line did not take: it owes the rest of a frame the line took in part
    /// and the frames handed over behind it, and the next step that finds the line room writes
    /// them, in the order they were handed over. Turned red by a send that waits for the line, or
    /// a frame written ahead of one owed.
    #[test]
    fn a_frame_the_line_takes_in_part_is_owed_and_finished_by_the_next_step() {
        let open = TestOpen::new();
        let link = made(&open);
        open.room.set(3);
        assert_eq!(
            link.sink().send_blocking(b"abcdef", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert!(link.pump().owes_write(), "the rest is owed");
        assert_eq!(
            link.sink().send_blocking(b"next", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "owed behind the frame before it"
        );
        open.room.set(usize::MAX);
        link.pump().service();
        assert!(!link.pump().owes_write());
        let mut both = frame(DATA_HEADER, b"abcdef");
        both.extend(frame(DATA_HEADER, b"next"));
        assert_eq!(open.written(), both);
    }

    #[test]
    fn a_line_that_hangs_up_ends_the_link() {
        let open = TestOpen::new();
        let link = made(&open);
        open.hung.set(true);
        assert!(!link.pump().recv_with(&mut |_| {}));
        assert!(matches!(link.pump().lost(), Some(LostCause::PeerClosed)));
    }

    #[test]
    fn a_listener_that_releases_its_line_opens_it_for_each_link() {
        let open = TestOpen::new();
        let listener = links(&open)
            .open_listener(serial(50_000, true))
            .expect("a listener");
        assert!(matches!(listener.local(), Locator::Serial(_)));
        assert_eq!(
            open.opens.get(),
            1,
            "the line is opened when the listener is made"
        );
        assert!(listener.accepted().expect("an open line").is_none());
        assert_eq!(open.opens.get(), 1);
        // The peer's INIT, behind bytes the line held before it.
        open.inbox.borrow_mut().extend([0x11, 0x22]);
        open.peer_sends(SERIAL_FLAG_INIT, &[]);
        let link = listener
            .accepted()
            .expect("an open line")
            .expect("the INIT answered");
        assert_eq!(
            open.written(),
            frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[])
        );
        assert!(
            listener.accepted().expect("an open line").is_none(),
            "one link at a time"
        );
        assert_eq!(open.opens.get(), 1);
        drop(link);
        assert!(listener.accepted().expect("an open line").is_none());
        assert_eq!(
            open.opens.get(),
            2,
            "the line opened again for the next link"
        );
    }

    /// A waker that counts its wakes.
    struct Wakes(core::sync::atomic::AtomicU32);

    impl alloc::task::Wake for Wakes {
        fn wake(self: alloc::sync::Arc<Self>) {
            self.0.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
    }

    /// A listener waits on the line it opened at the listen for the peer's `INIT`, asked once a
    /// wait finds the line's input; while a link holds the line it gives no wait and is asked once
    /// the line comes back, which wakes its owner, and at every step from then until it waits on
    /// the line again. Turned red by a line given back that wakes no one (`LineLease`'s drop), a
    /// listener asked at every step while it waits on its line, or one asked at every step while a
    /// link holds the line (`SerialListener::asked_when_ready`).
    #[test]
    fn a_listener_whose_line_a_link_holds_is_woken_as_it_comes_back() {
        use core::sync::atomic::Ordering::Relaxed;
        let open = TestOpen::new();
        let listener = links(&open)
            .open_listener(serial(50_000, true))
            .expect("a listener");
        let wakes = alloc::sync::Arc::new(Wakes(core::sync::atomic::AtomicU32::new(0)));
        listener.wake_on_progress(&core::task::Waker::from(wakes.clone()));
        assert!(
            listener.asked_when_ready(),
            "the line opened at the listen is waited on for the INIT"
        );
        assert!(listener.accepted().expect("an open line").is_none());
        assert!(listener.asked_when_ready(), "and still, with no INIT on it");
        open.peer_sends(SERIAL_FLAG_INIT, &[]);
        let link = listener
            .accepted()
            .expect("an open line")
            .expect("the INIT answered");
        assert!(listener.asked_when_ready(), "the line is the link's");
        assert!(
            listener.input_wait().is_none(),
            "and gives the listener no wait"
        );
        assert_eq!(wakes.0.load(Relaxed), 0);
        drop(link);
        assert_eq!(wakes.0.load(Relaxed), 1, "the line came back");
        assert!(!listener.asked_when_ready(), "asked for the next link");
    }

    /// A peer that dials as soon as the listen returns has its `INIT` answered: the line was open
    /// before the peer wrote, and the first accept reads what it wrote. Turned red by a listener
    /// that opens its line at the first accept, whose open clears the `INIT` already on it.
    #[test]
    fn a_peer_that_dials_as_the_listen_returns_is_answered() {
        let open = TestOpen::new();
        let listener = links(&open)
            .open_listener(serial(50_000, true))
            .expect("a listener");
        open.peer_sends(SERIAL_FLAG_INIT, &[]);
        assert!(
            listener.accepted().expect("an open line").is_some(),
            "the INIT written once the listen returned is answered"
        );
        assert_eq!(
            open.written(),
            frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[])
        );
    }

    #[test]
    fn a_listener_that_keeps_its_line_takes_the_next_peer_on_it() {
        let open = TestOpen::new();
        let listener = links(&open)
            .open_listener(serial(50_000, false))
            .expect("a listener");
        open.peer_sends(SERIAL_FLAG_INIT, &[]);
        let link = listener
            .accepted()
            .expect("an open line")
            .expect("the INIT answered");
        assert!(listener.accepted().expect("an open line").is_none());
        drop(link);
        open.written();
        open.peer_sends(SERIAL_FLAG_INIT, &[]);
        assert!(listener.accepted().expect("an open line").is_some());
        assert_eq!(open.opens.get(), 1, "the line kept, not opened again");
    }

    /// On a line it kept, a listener answers the `INIT` that lies among whole frames the peer before
    /// left, one behind it included, and the link it makes reads none of them. Turned red by a
    /// listener that takes the first or the last frame alone for the peer's, or by one that leaves
    /// what lay behind the `INIT` to its link.
    #[test]
    fn a_listener_answers_the_init_among_the_frames_a_kept_line_still_holds() {
        let open = TestOpen::new();
        let listener = links(&open)
            .open_listener(serial(50_000, false))
            .expect("a listener");
        open.peer_sends(SERIAL_FLAG_INIT, &[]);
        let gone = listener
            .accepted()
            .expect("an open line")
            .expect("the INIT answered");
        drop(gone);
        open.written();
        open.peer_sends(DATA_HEADER, b"left behind");
        open.inbox
            .borrow_mut()
            .extend([0x11, 0x22, 0x33, SERIAL_EOP]);
        open.peer_sends(SERIAL_FLAG_INIT, &[]);
        open.peer_sends(DATA_HEADER, b"after");
        let link = listener
            .accepted()
            .expect("an open line")
            .expect("the INIT among them answered");
        assert_eq!(open.opens.get(), 1, "on the line it kept");
        assert_eq!(
            open.written(),
            frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[])
        );
        open.peer_sends(DATA_HEADER, b"its own");
        let mut got = Vec::new();
        while link.pump().recv_with(&mut |batch| got.push(batch.to_vec())) {}
        assert_eq!(got, [b"its own"]);
    }

    /// A line that counts its closes.
    struct Closes(Rc<Cell<usize>>);

    impl Drop for Closes {
        fn drop(&mut self) {
            self.0.set(self.0.get().saturating_add(1));
        }
    }

    /// A line a listener lent is free again once the link over it ends: kept in the listener's
    /// home for the next link where the listener keeps its line, closed with the link otherwise.
    /// A dialled line is closed with its link. Turned red by a line still lent after its link
    /// ended, a kept line closed, or a released line kept.
    #[test]
    fn a_lent_line_goes_home_as_its_link_ends() {
        let closed = Rc::new(Cell::new(0));
        for keep in [true, false] {
            let home: HomeOf<Closes, OneTask> =
                CellRc::try_on_heap(OneTask::new_local(LineHome::new(keep)))
                    .expect("the heap has room");
            let before = closed.get();
            let lease = LineLease::homed(Closes(closed.clone()), home.clone());
            let lent = OneTask::with_local::<LineHome<Closes>, _>(&home, |home| home.free());
            assert!(lent.is_none(), "a link holds the line");
            drop(lease);
            assert_eq!(
                closed.get(),
                before + usize::from(!keep),
                "closed with its link unless kept"
            );
            let free = OneTask::with_local::<LineHome<Closes>, _>(&home, |home| {
                home.free().map(|kept| kept.is_some())
            });
            assert_eq!(
                free,
                Some(keep),
                "free, and kept when the listener keeps it"
            );
        }
        let before = closed.get();
        drop(LineLease::<Closes>::owned(Closes(closed.clone())));
        assert_eq!(
            closed.get(),
            before + 1,
            "a dialled line closes with its link"
        );
    }

    #[test]
    fn a_serial_locator_is_dialled_here_and_any_other_by_the_stack() {
        let open = TestOpen::new();
        let links = links(&open);
        let udp = Locator::udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 7447)));
        assert!(links.begin_initiator(udp).is_err());
        assert_eq!(links.links.dials.get(), 1);
        assert!(links.open_listener(udp).is_err());
    }

    #[test]
    fn a_dial_that_waits_is_made_once_the_peer_answers_on_the_line() {
        let open = TestOpen::new();
        open.later
            .borrow_mut()
            .extend(frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]));
        let link = links(&open)
            .open_initiator(serial(50_000, true))
            .expect("the peer's INIT|ACK makes the link");
        assert_eq!(open.written(), frame(SERIAL_FLAG_INIT, &[]));
        assert_eq!(
            link.sink().send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
    }

    #[test]
    fn a_dial_that_waits_is_refused_once_the_open_wait_has_passed() {
        let open = TestOpen::new();
        open.now_us.set(5);
        assert!(matches!(
            links(&open).open_initiator(serial(50_000, true)),
            Err(LinkOpenError::Refused)
        ));
        assert!(open.now_us.get() >= 5 + OPEN_WAIT_US);
        assert_eq!(open.opens.get(), 1);
    }

    #[test]
    fn a_batch_bound_leaves_room_for_the_frame_around_it() {
        assert_eq!(payload_bound(SERIAL_MAX_COBS_BUF), SERIAL_MTU);
        let bound = payload_bound(512);
        assert_eq!(bound, 501);
        assert!(frame(DATA_HEADER, &[0x55; 501]).len() <= 512);
    }

    /// A batch the session keeps is lent again as it was, its frame read once, and passed over
    /// once it is let go. Turned red by a framing that reads the frame of a kept batch again,
    /// destuffing what it had already copied out.
    #[test]
    fn a_kept_batch_is_lent_again_as_it_was() {
        let open = TestOpen::new();
        let link = made(&open);
        open.peer_sends(DATA_HEADER, b"xyz");
        open.peer_sends(DATA_HEADER, b"uvw");
        let mut first = Vec::new();
        let unit = link.pump().next_unit().expect("a frame");
        // SAFETY: the link stands, and the unit is over below.
        first.extend_from_slice(unsafe { unit.bytes() });
        assert!(link.pump().unit_over(unit, AfterUnit::Keep));
        let mut again = Vec::new();
        assert!(link
            .pump()
            .recv_with(&mut |batch| again.extend_from_slice(batch)));
        let mut next = Vec::new();
        assert!(link
            .pump()
            .recv_with(&mut |batch| next.extend_from_slice(batch)));
        assert_eq!(
            (first.as_slice(), again.as_slice(), next.as_slice()),
            (&b"xyz"[..], &b"xyz"[..], &b"uvw"[..])
        );
    }

    /// Bytes that fill the receive buffer with no end marker hold no frame: they are passed over
    /// and the frame after the next end marker is read. Turned red by a link that ends, or reads
    /// nothing more, once its buffer is full of a frame too long for it.
    #[test]
    fn bytes_too_long_for_a_frame_are_passed_over_and_the_next_frame_read() {
        let open = TestOpen::new();
        let link = made(&open);
        open.inbox
            .borrow_mut()
            .extend(core::iter::repeat_n(0x11, SERIAL_MAX_COBS_BUF + 100));
        open.inbox.borrow_mut().push_back(SERIAL_EOP);
        open.peer_sends(DATA_HEADER, b"xyz");
        let mut got = Vec::new();
        while got.is_empty() && link.pump().lost().is_none() {
            if !link
                .pump()
                .recv_with(&mut |batch| got.extend_from_slice(batch))
            {
                break;
            }
        }
        assert_eq!(got, b"xyz");
        assert!(link.pump().lost().is_none());
    }

    /// A serial link names its device as both its ends and is a serial link to the session; a
    /// batch's frame fits its slot and its receive buffer, which bound the batch below the MTU.
    /// Turned red by a link that reads the line's ends (it has none) or bounds its batch by the
    /// slot alone.
    #[test]
    fn a_serial_link_names_its_device_and_bounds_its_batch_by_its_frame() {
        let open = TestOpen::new();
        let link = made(&open);
        let sink = link.sink();
        assert!(matches!(
            sink.link_ends(),
            Some(ends) if ends == LinkEnds::named(LinkKind::Serial, "/dev/ttyTEST0", "/dev/ttyTEST0")
        ));
        assert_eq!(
            sink.link_subject().and_then(|subject| subject.kind),
            Some(LinkKind::Serial)
        );
        assert_eq!(sink.link_kind(), Some(LinkKind::Serial));
        assert!(sink.link_mtu() <= SERIAL_MTU);
        assert_eq!(sink.link_rx_capacity(), payload_bound(SERIAL_MAX_COBS_BUF));
        let pins = SerialFraming::new(SerialLocator {
            line: SerialLine::pins(1, 2),
            baudrate: 115_200,
            options: SerialOptions {
                exclusive: true,
                timeout_us: 0,
                release_on_close: true,
            },
        });
        assert!(
            pins.link_ends().is_none(),
            "a pin pair has no name a row holds"
        );
    }

    /// A serial link states its device's name, without its path, as the NIC it sits on, as
    /// upstream's serial link names its port, and a pin pair names none. Turned red by a link that
    /// reports its kind's static subject (`StreamFlow::link_subject` lending
    /// `StreamFraming::subject`), or by `SerialFraming::interfaces` naming the whole path.
    #[cfg(feature = "link-interfaces")]
    #[test]
    fn a_serial_link_states_its_device_as_its_nic() {
        let open = TestOpen::new();
        let link = made(&open);
        assert!(link
            .sink()
            .link_subject()
            .and_then(|subject| subject.interfaces.as_ref())
            .is_some_and(|names| names.iter().eq(["ttyTEST0"])));
        let pins = SerialFraming::new(SerialLocator {
            line: SerialLine::pins(1, 2),
            baudrate: 115_200,
            options: SerialOptions {
                exclusive: true,
                timeout_us: 0,
                release_on_close: true,
            },
        });
        assert_eq!(
            pins.interfaces(),
            Some(wz_session_core::link::InterfaceNames::NONE),
            "a pin pair has no device"
        );
    }

    /// A batch is sealed as the frame the session core writes, over its slot from the first byte,
    /// and one whose frame outgrows the slot is refused. Turned red by a frame written behind the
    /// batch, or one cut to the slot.
    #[test]
    fn a_batch_is_sealed_as_its_frame_over_its_slot() {
        let framing = StreamFraming::Serial(SerialFraming::new(SerialLocator {
            line: SerialLine::device(SerialPath::new("/dev/ttyTEST0").expect("a path a row holds")),
            baudrate: 115_200,
            options: SerialOptions {
                exclusive: true,
                timeout_us: 0,
                release_on_close: true,
            },
        }));
        let mut slot = [0u8; 32];
        slot[..3].copy_from_slice(b"abc");
        let (from, to) = framing.seal(&mut slot, 0, 3).expect("a frame that fits");
        assert_eq!(&slot[from..to], frame(DATA_HEADER, b"abc").as_slice());
        let mut short = [0x55u8; 12];
        assert_eq!(framing.seal(&mut short, 0, 10), None, "19 bytes of frame");
    }
}
