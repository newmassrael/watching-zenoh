// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The buffers a link of this crate takes when it opens: from the tables a session lays out in the
//! memory it reserves when it opens ([`LinkTables`]), from the heap, or from a table the image
//! declares; and the copying send every link of this crate writes its byte entries by. What the buffers are, and the lending of outbound slots from them, is the regions' alone
//! (`crate::link_region`: [`RxRegion`], [`TxRegion`]), written once whatever carries the frame.

use core::cell::Cell;

use wz_session_core::byte_cells::{CellFlag, CountedByteCells, LentByteCells};
use wz_session_core::link::{
    BoxedLinkDriver, LinkDropCause, LinkSendOutcome, TxLent, TxSlot, STREAM_BATCH_LENGTH_BYTES,
};

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use crate::link_region::TxAsk;
pub use crate::link_region::{RxRegion, TxRegion};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::link_cells::CountKind;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::transport_refusal::LinkOpenError;

/// The buffers a session's links take from the memory the session reserved when it opened: a pool
/// of receive buffers the links share, and an outbound buffer for every link the session may hold
/// at once, the link's transmit ring of frames of up to `slot_len` bytes ([`TxRegion`]). A link
/// claims its outbound buffer when it opens and gives it back when it is dropped, so a link the
/// tables have none left for is not opened, and the stack answers that it is exhausted; it takes a
/// receive buffer of the pool only while that buffer holds something of its own
/// (`RxRegion::pooled`). The session's links take what its arena holds and no link allocates a
/// buffer.
///
/// A handle, as the tables are: copies name the same buffers. The tables' memory is the session's
/// arena, which is given back once every link of the session is gone.
///
/// `F` is the form of the flags of the links' tables, the one the session counts its links'
/// handles by: a link's buffers then move with the link to whichever thread holds it.
#[derive(Debug)]
pub struct LinkTables<F: CellFlag = Cell<bool>> {
    rx: CountedByteCells<F>,
    tx: LentByteCells<F>,
    slot_len: usize,
}

// Not derived: a derive would ask `F: Copy`, and an atomic flag is not; the tables hold handles
// on the flags, which are.
impl<F: CellFlag> Clone for LinkTables<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: CellFlag> Copy for LinkTables<F> {}

impl<F: CellFlag> LinkTables<F> {
    /// The links' pool of receive buffers in `rx` and their outbound buffers in `tx`, each one
    /// link's ring of frames of up to `slot_len` bytes.
    pub const fn new(rx: CountedByteCells<F>, tx: LentByteCells<F>, slot_len: usize) -> Self {
        Self { rx, tx, slot_len }
    }

    /// The receive and the outbound storage of one link, or `None` when the tables have none
    /// left for another link: in a build that accepts links, whose sessions hold many, a place in
    /// the receive pool they share ([`RxRegion::pooled`]).
    #[cfg(feature = "session-unicast-accept")]
    pub fn claim(&self) -> Option<(RxRegion<F>, TxRegion<F>)> {
        let tx = TxRegion::slotted(self.tx.claim()?, self.slot_len);
        Some((RxRegion::pooled(self.rx), tx))
    }

    /// The receive buffer and the outbound storage of one link, or `None` when either table has
    /// none left; a receive buffer claimed for a link the other table could not serve is back in
    /// its table when this returns. In a build that only dials, whose session holds its dial and
    /// the faces it attaches, the receive buffer is the link's own for its life, with none of a
    /// pool's bookkeeping.
    #[cfg(not(feature = "session-unicast-accept"))]
    pub fn claim(&self) -> Option<(RxRegion<F>, TxRegion<F>)> {
        let rx = self.rx.claim()?;
        let tx = self.tx.claim()?;
        Some((RxRegion::counted(rx), TxRegion::slotted(tx, self.slot_len)))
    }

    /// The outbound storage of one link whose socket lends what it reads, which takes no receive
    /// buffer: [`Self::claim`]'s other half, or `None` when the tables have none left.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn claim_sending(&self) -> Option<TxRegion<F>> {
        Some(TxRegion::slotted(self.tx.claim()?, self.slot_len))
    }

    /// How many links the tables hold storage for.
    pub const fn links(&self) -> usize {
        self.tx.capacity()
    }

    /// The length of every receive buffer: the largest batch a link of these tables takes.
    pub const fn rx_len(&self) -> usize {
        self.rx.size()
    }

    /// The pool of receive buffers: what a payload a link lent is found in, to share its buffer.
    pub const fn rx(&self) -> CountedByteCells<F> {
        self.rx
    }

    /// How many links hold buffers of these tables now.
    pub fn in_use(&self) -> usize {
        self.tx.in_use()
    }

    /// How many receive buffers of the pool links hold now.
    pub fn rx_in_use(&self) -> usize {
        self.rx.in_use()
    }
}

/// The least bytes a link's receive buffer and each of its outbound slots hold for a link of any
/// framing this build carries to send a message of `message` bytes as a batch of its own, and to
/// read one whole: a stream's batch counts the length in front of it
/// ([`STREAM_BATCH_LENGTH_BYTES`]), a WebSocket's slot and buffer hold the head of its frame as
/// well, and a serial line's the frame its stuffing makes of it. A datagram is the message alone,
/// inside all of them. A session's handshake is such messages, sent before any batch is
/// negotiated (`wz_session_core::handshake_bound`), so a link's buffers hold at least this room
/// for its widest whatever batch the session advertises.
pub const fn room_for_message(message: usize) -> usize {
    wider(
        wider(
            message.saturating_add(STREAM_BATCH_LENGTH_BYTES),
            ws_room(message),
        ),
        serial_room(message),
    )
}

const fn wider(a: usize, b: usize) -> usize {
    if a > b {
        a
    } else {
        b
    }
}

#[cfg(feature = "ws")]
const fn ws_room(message: usize) -> usize {
    crate::ws_link::WsFraming::room_for(message)
}

// A build that carries no WebSocket asks no room of it.
#[cfg(not(feature = "ws"))]
const fn ws_room(_: usize) -> usize {
    0
}

#[cfg(feature = "serial")]
const fn serial_room(message: usize) -> usize {
    crate::serial_link::SerialFraming::room_for(message)
}

// A build that carries no serial line asks no room of it.
#[cfg(not(feature = "serial"))]
const fn serial_room(_: usize) -> usize {
    0
}

/// Where the buffers of a heap profile's link come from ([`CountKind::Buffers`]), as what opens
/// a link holds it: the tables a session lent, claimed a link at a time, or the heap. A type, not
/// only a value, so a kind whose sessions never lend their links tables opens each over buffers
/// of its own ([`HeapBuffers`]), and its links' drivers hold those and name no store of a table.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait BufferSource<F: CellFlag>: Copy + Default {
    /// The tables a link's buffers are claimed of now: `None` for buffers of the heap.
    fn tables(&self) -> Option<&LinkTables<F>>;

    /// The buffers of a link that opens now, a receive buffer of `rx` bytes and outbound storage
    /// of `tx_slots` slots of `tx_len` bytes where the link's own ([`TxRegion::for_link`]), or a
    /// claim of the tables; [`LinkOpenError::Exhausted`] when there are none to give.
    #[inline(always)]
    fn buffers(
        &self,
        rx: usize,
        tx_slots: usize,
        tx_len: usize,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        self.buffers_for(rx, TxAsk::for_link(tx_slots, tx_len))
    }

    /// [`Self::buffers`], with the outbound storage of a link's own shaped as `tx` asks.
    fn buffers_for(
        &self,
        rx: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError>;

    /// The buffers of a link whose socket lends each datagram where it queued it, at most `lent`
    /// bytes long (`DatagramSocket::LENT_CAPACITY`): no receive buffer, which the link would not
    /// read into, and the outbound storage [`Self::buffers_for`] gives a link whose receive buffer
    /// is `lent` bytes long; [`LinkOpenError::Exhausted`] when there is none to give.
    fn lending_buffers(
        &self,
        lent: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError>;
}

/// The tables a session lent, while it lent some: a link claims its buffers there, and one they
/// have none left for is refused, none allocated; a link's own buffers on the heap while none are
/// lent (a host's links outside a session's arena). What a stack holds before its session lends it
/// tables, and after.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> BufferSource<F> for Option<LinkTables<F>> {
    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        self.as_ref()
    }

    #[inline(always)]
    fn buffers_for(
        &self,
        rx: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        heap_link_buffers(self.as_ref(), rx, tx)
    }

    #[inline(always)]
    fn lending_buffers(
        &self,
        lent: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        let tx = match self {
            Some(tables) => tables.claim_sending(),
            None => own_tx(lent, tx),
        };
        Ok((RxRegion::absent(), tx.ok_or(LinkOpenError::Exhausted)?))
    }
}

/// The tables a session lent and nothing else: a link claims its buffers there, and one opened
/// before a lend or past the tables is refused [`LinkOpenError::Exhausted`], none allocated. Its
/// links hold the tables' storage alone, never a buffer of their own. The source of a kind whose sessions lend their links every table at their
/// open, before any link opens ([`OnLent`](crate::link_cells::OnLent)).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug)]
pub struct LentBuffers<F: CellFlag = Cell<bool>>(Option<LinkTables<F>>);

// Not derived: a derive would ask `F: Copy`, and an atomic flag is not; the source holds a handle
// on the tables, which is.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Clone for LentBuffers<F> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Copy for LentBuffers<F> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Default for LentBuffers<F> {
    fn default() -> Self {
        Self(None)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> LentBuffers<F> {
    /// The source of `tables`, which a session lent.
    pub const fn lent(tables: LinkTables<F>) -> Self {
        Self(Some(tables))
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> BufferSource<F> for LentBuffers<F> {
    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        self.0.as_ref()
    }

    #[inline(always)]
    fn buffers_for(
        &self,
        _rx: usize,
        _tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        self.0
            .as_ref()
            .and_then(LinkTables::claim)
            .ok_or(LinkOpenError::Exhausted)
    }

    #[inline(always)]
    fn lending_buffers(
        &self,
        _lent: usize,
        _tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        let tx = self.0.as_ref().and_then(LinkTables::claim_sending);
        Ok((RxRegion::absent(), tx.ok_or(LinkOpenError::Exhausted)?))
    }
}

/// Every link's buffers its own, allocated as it opens and given back with it: the source of a
/// kind whose sessions take their links' memory as each link opens
/// ([`OnHeap`](crate::link_cells::OnHeap)). Sized by the session that lends it
/// ([`Self::sized`]), each link holds what that session's tables would lend it, whatever the stack
/// asks: the batch the session advertises bounds every frame either way, so a link pays its batch
/// and not the largest a stack could take. Unsized, as a stack holds it before a session lends it
/// one, each link holds the stack's own shape ([`TxRegion::for_link`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug)]
pub struct HeapBuffers<F: CellFlag = Cell<bool>> {
    /// The bytes of a link's receive buffer, how many frames its ring holds, and the bytes of
    /// each frame.
    sized: Option<(usize, usize, usize)>,
    /// The form of the links' flags, of which the source holds nothing.
    flag: core::marker::PhantomData<fn() -> F>,
}

// Not derived: a derive would ask `F: Copy` and `F: PartialEq`, and an atomic flag is neither.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Clone for HeapBuffers<F> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Copy for HeapBuffers<F> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Default for HeapBuffers<F> {
    fn default() -> Self {
        Self::of(None)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> PartialEq for HeapBuffers<F> {
    fn eq(&self, other: &Self) -> bool {
        self.sized == other.sized
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> Eq for HeapBuffers<F> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> HeapBuffers<F> {
    /// Buffers of the shape `sized` states, or of the stack's own shape.
    const fn of(sized: Option<(usize, usize, usize)>) -> Self {
        Self {
            sized,
            flag: core::marker::PhantomData,
        }
    }

    /// Every link a receive buffer of `bytes` and a ring of `slots` frames of `bytes` to encode
    /// its frames into, as a session's tables lend each link buffers of their length.
    pub const fn sized(bytes: usize, slots: usize) -> Self {
        Self::slotted(bytes, slots, bytes)
    }

    /// Every link a receive buffer of `rx` bytes and a ring of `slots` frames of `slot_len`
    /// bytes, as a session's tables lend them where its links frame less than they read.
    pub const fn slotted(rx: usize, slots: usize, slot_len: usize) -> Self {
        Self::of(Some((rx, slots, slot_len)))
    }

    /// The receive buffer's length, and the frames and their length, of a link that opens now:
    /// the session's shape where it states one, the stack's ask otherwise.
    fn shape(&self, rx: usize, tx: TxAsk) -> (usize, usize, usize) {
        match self.sized {
            Some(sized) => sized,
            None => {
                let (slots, slot_len) = tx.shape(rx);
                (rx, slots, slot_len)
            }
        }
    }
}

/// Each link's ring its own, as no other link shares it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<F: CellFlag> BufferSource<F> for HeapBuffers<F> {
    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        None
    }

    #[inline(always)]
    fn buffers_for(
        &self,
        rx: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        let exhausted = LinkOpenError::Exhausted;
        let (rx_len, slots, slot_len) = self.shape(rx, tx);
        let rx = RxRegion::try_heap(rx_len).ok_or(exhausted)?;
        let tx = TxRegion::try_heap(slots, slot_len).ok_or(exhausted)?;
        Ok((rx, tx))
    }

    #[inline(always)]
    fn lending_buffers(
        &self,
        lent: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        let (_, slots, slot_len) = self.shape(lent, tx);
        let tx = TxRegion::try_heap(slots, slot_len).ok_or(LinkOpenError::Exhausted)?;
        Ok((RxRegion::absent(), tx))
    }
}

/// Every link's batches blocks of the heap as upstream's pipeline holds them: its receive buffer
/// its own, until its session is established and it keeps the pool the session tells it of
/// (`BoxedLinkDriver::shape_rx_pool`), and its outbound records loose blocks of the heap, each let
/// go once written, until the session shapes them into lanes ([`TxRegion::lanes`]). The source of
/// a kind whose links' buffers are their pipeline's
/// ([`Piped`](crate::link_cells::Piped), `docs/design/link-buffer-supply.md` section 3). Sized by
/// the session that lends it ([`Self::sized`]), a link's receive buffer and its loose records hold
/// what the session's tables would lend it; unsized, the stack's own shape.
#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
#[derive(Debug)]
pub struct PipelineBuffers<F: CellFlag = Cell<bool>> {
    /// The bytes of a link's receive buffer and of a loose record.
    sized: Option<usize>,
    /// The form of the links' flags, of which the source holds nothing.
    flag: core::marker::PhantomData<fn() -> F>,
}

// Not derived: a derive would ask `F: Copy` and `F: PartialEq`, and an atomic flag is neither.
#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> Clone for PipelineBuffers<F> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> Copy for PipelineBuffers<F> {}

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> Default for PipelineBuffers<F> {
    fn default() -> Self {
        Self::of(None)
    }
}

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> PartialEq for PipelineBuffers<F> {
    fn eq(&self, other: &Self) -> bool {
        self.sized == other.sized
    }
}

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> Eq for PipelineBuffers<F> {}

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> PipelineBuffers<F> {
    const fn of(sized: Option<usize>) -> Self {
        Self {
            sized,
            flag: core::marker::PhantomData,
        }
    }

    /// Every link a receive buffer of `bytes` and loose records of up to `bytes` until its
    /// session is established, as a session's tables lend each link buffers of their length.
    pub const fn sized(bytes: usize) -> Self {
        Self::of(Some(bytes))
    }

    /// The length of a loose record of a link whose receive buffer is `rx` bytes, as `tx` asks.
    fn record_len(&self, rx: usize, tx: TxAsk) -> usize {
        self.sized.unwrap_or_else(|| tx.shape(rx).1)
    }
}

/// Each link's buffers its own, of the heap, in the pipeline's shape once its session is
/// established.
#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<F: CellFlag> BufferSource<F> for PipelineBuffers<F> {
    #[inline(always)]
    fn tables(&self) -> Option<&LinkTables<F>> {
        None
    }

    #[inline(always)]
    fn buffers_for(
        &self,
        rx: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        let exhausted = LinkOpenError::Exhausted;
        let rx_len = self.sized.unwrap_or(rx);
        let tx = TxRegion::lanes(self.record_len(rx, tx)).ok_or(exhausted)?;
        let rx = RxRegion::kept(1, rx_len).ok_or(exhausted)?;
        Ok((rx, tx))
    }

    #[inline(always)]
    fn lending_buffers(
        &self,
        lent: usize,
        tx: TxAsk,
    ) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
        let tx = TxRegion::lanes(self.record_len(lent, tx)).ok_or(LinkOpenError::Exhausted)?;
        Ok((RxRegion::absent(), tx))
    }
}

/// What a link of the kind `N` receives into: a region of its kind's flags.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type RxOf<N> = RxRegion<<N as CountKind>::Flag>;

/// What a link of the kind `N` encodes its frames into: a region of its kind's flags.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type TxOf<N> = TxRegion<<N as CountKind>::Flag>;

/// The receive and the send buffer of one heap profile's link of the kind `N`, as its kind's
/// source makes them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) type LinkBuffers<N> = (RxOf<N>, TxOf<N>);

/// The buffers of a heap profile's link that opens now: claimed from its session's tables when the
/// session lent some, and refused as exhausted when they have none left, so a session whose tables
/// are full opens no link; otherwise the link's own (`own_link_buffers`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn heap_link_buffers<F: CellFlag>(
    lent: Option<&LinkTables<F>>,
    rx: usize,
    tx: TxAsk,
) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
    match lent {
        Some(tables) => tables.claim().ok_or(LinkOpenError::Exhausted),
        None => own_link_buffers(rx, tx),
    }
}

/// A link's own buffers, allocated as it opens: a receive buffer of `rx` zero bytes and the slots
/// `tx` asks for. Buffers the heap has no room for are a stack with no buffer left to give,
/// [`LinkOpenError::Exhausted`].
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn own_link_buffers<F: CellFlag>(
    rx: usize,
    tx: TxAsk,
) -> Result<(RxRegion<F>, TxRegion<F>), LinkOpenError> {
    let exhausted = LinkOpenError::Exhausted;
    let rx_bytes = RxRegion::try_heap(rx).ok_or(exhausted)?;
    let tx = own_tx(rx, tx).ok_or(exhausted)?;
    Ok((rx_bytes, tx))
}

/// The outbound slots of a link's own whose receive buffer is `rx` bytes, as `tx` asks; `None`
/// when the heap has no room for them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn own_tx<F: CellFlag>(rx: usize, tx: TxAsk) -> Option<TxRegion<F>> {
    let (slots, slot_len) = tx.shape(rx);
    TxRegion::try_heap(slots, slot_len)
}

/// `len` zero bytes on the heap, or `None` when the heap has no room for them; the session
/// core's one body, which a kept publish's place is taken by too.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use wz_session_core::byte_cells::zeroed_bytes;

/// A frame of `bytes` sent by `link` as it sends a slot it lent: a slot asked for as the session
/// asks for one ([`BoxedLinkDriver::tx_lend`]), the bytes copied into it behind its
/// headroom, and the slot handed over ([`BoxedLinkDriver::tx_slot_send`]). The byte send of both
/// links of this crate, written once over the link's table: a link has one way to put a frame on
/// its wire, and its byte entries are a call here.
///
/// A frame for which the link's ring has no room (the session holds it lent, or frames its stream
/// has not taken hold it) is refused as a frame it lends no slot for, and one longer than a frame
/// of the ring as oversize, its room given back: a frame is never kept anywhere but in the ring.
// Out of line: inlined into a link's own entry, the call through the table below would be made
// directly and that link's send copied in with it.
#[inline(never)]
pub fn copied_send(
    link: &dyn BoxedLinkDriver,
    bytes: &[u8],
    reliability: Reliability,
    priority: Priority,
) -> LinkSendOutcome {
    send_copied(link, bytes, reliability, priority)
}

/// [`send_copied`] of a frame its sender can keep ([`BoxedLinkDriver::tx_offer_copied`]): the
/// bytes copied into a slot `link` lends and the slot offered as a lent one is
/// ([`BoxedLinkDriver::tx_offer`]), or `None`, nothing taken, where the link has no slot free or
/// cannot begin the frame yet, as a stream still writing an earlier one cannot. A frame is kept in
/// a slot only once the link has begun it, and until then in its sender's buffer.
pub(crate) fn offer_copied<D: BoxedLinkDriver + ?Sized>(
    link: &D,
    bytes: &[u8],
    reliability: Reliability,
    priority: Priority,
) -> Option<LinkSendOutcome> {
    let lent = link.tx_lend(bytes.len(), priority)?;
    let grant = lent.grant;
    let fits = grant
        .headroom
        .checked_add(bytes.len())
        .is_some_and(|end| end <= lent.len);
    if !fits {
        link.tx_slot_abort(grant.slot);
        return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
    }
    // SAFETY: as `send_copied`'s: the slot was lent to this call alone, and the bytes go behind
    // its headroom, which with them is inside it (`fits`).
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), lent.base.add(grant.headroom), bytes.len());
    }
    let offered = link.tx_offer(
        grant.slot,
        grant.headroom,
        bytes.len(),
        reliability,
        priority,
    );
    if offered.is_none() {
        link.tx_slot_abort(grant.slot);
    }
    offered
}

/// The slot entries a frame handed over as bytes is sent through ([`send_copied`]): every link's
/// ([`BoxedLinkDriver`]), and each flow's a link body is made of
/// (`crate::link_body::LinkBody`), which is no link of its own and answers them for the body.
pub(crate) trait SlotLink {
    /// [`BoxedLinkDriver::tx_lend`].
    fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent>;

    /// [`BoxedLinkDriver::tx_slot_abort`].
    fn tx_slot_abort(&self, slot: TxSlot);

    /// [`BoxedLinkDriver::tx_slot_send`].
    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome;
}

impl<D: BoxedLinkDriver + ?Sized> SlotLink for D {
    fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent> {
        BoxedLinkDriver::tx_lend(self, want, priority)
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        BoxedLinkDriver::tx_slot_abort(self, slot);
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        BoxedLinkDriver::tx_slot_send(self, slot, start, len, reliability, priority)
    }
}

/// [`copied_send`] over a link of the type `D`: the send of a link that is one closed type
/// (`crate::link_body::LinkBody`), which reaches the slot entries as that type's own, so no table
/// is built for the send, and of each flow it is made of. One body wherever it is called from: the
/// table's send above, the closed type's and each flow's.
#[inline]
pub(crate) fn send_copied<D: SlotLink + ?Sized>(
    link: &D,
    bytes: &[u8],
    reliability: Reliability,
    priority: Priority,
) -> LinkSendOutcome {
    let Some(lent) = link.tx_lend(bytes.len(), priority) else {
        return LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
    };
    let grant = lent.grant;
    let fits = grant
        .headroom
        .checked_add(bytes.len())
        .is_some_and(|end| end <= lent.len);
    if !fits {
        link.tx_slot_abort(grant.slot);
        return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
    }
    // SAFETY: the slot was lent to this call alone, `lent.len` bytes from `lent.base`, and the
    // bytes go behind its headroom, which with them is inside it (`fits`).
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), lent.base.add(grant.headroom), bytes.len());
    }
    link.tx_slot_send(
        grant.slot,
        grant.headroom,
        bytes.len(),
        reliability,
        priority,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;
    use core::ptr::NonNull;
    use wz_session_core::bounded::{Arena, ARENA_ALIGN};
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use wz_session_core::link::SESSION_TX_SLOTS;

    #[cfg(feature = "ws")]
    fn ws_carries(room: usize, message: usize) -> bool {
        use crate::ws_link::WsFraming;
        WsFraming::mtu(room) >= message && WsFraming::rx_capacity(room) >= message
    }

    #[cfg(not(feature = "ws"))]
    fn ws_carries(_: usize, _: usize) -> bool {
        true
    }

    #[cfg(feature = "serial")]
    fn serial_carries(room: usize, message: usize) -> bool {
        use crate::serial_link::SerialFraming;
        SerialFraming::mtu(room) >= message && SerialFraming::rx_capacity(room) >= message
    }

    #[cfg(not(feature = "serial"))]
    fn serial_carries(_: usize, _: usize) -> bool {
        true
    }

    /// The room for a message carries it whole as a batch of its own on every framing the build
    /// carries, and one byte less does not on the framing that asks the most: a stream's batch with
    /// its length, a WebSocket's with the head of its frame, a serial line's frame. The control is
    /// the stream's, the length alone. Turned red by a room that leaves out a framing's head or
    /// stuffing, or that asks more than any framing needs.
    #[test]
    fn the_room_for_a_message_carries_it_on_every_framing_and_no_less_does() {
        let carries = |room: usize, message: usize| {
            room >= message + STREAM_BATCH_LENGTH_BYTES
                && ws_carries(room, message)
                && serial_carries(room, message)
        };
        let least = 1;
        assert!(
            room_for_message(least) >= least + STREAM_BATCH_LENGTH_BYTES,
            "CONTROL: a stream's batch counts its length"
        );
        for message in [1, 254, 409, 1_000] {
            let room = room_for_message(message);
            assert!(carries(room, message), "{message} bytes in {room}");
            assert!(
                !carries(room - 1, message),
                "{message} bytes in {}",
                room - 1
            );
        }
    }

    /// One block of an arena's memory in a test, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    /// An arena over `bytes` bytes the test process leaks, so it outlives every table and every
    /// buffer lent from it.
    pub(crate) fn arena_of(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every table.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// Tables of `rx_links` receive buffers of `rx_len` bytes and `tx_links` transmit rings of
    /// `slots` frames of `slot_len` bytes, lent from an arena of their own.
    pub(crate) fn tables(
        rx_links: usize,
        rx_len: usize,
        tx_links: usize,
        slots: usize,
        slot_len: usize,
    ) -> LinkTables {
        let tx_len = slots * slot_len;
        let bytes = Arena::counted_cells_bytes(rx_len, rx_links)
            .and_then(|rx| Arena::byte_cells_bytes(tx_len, tx_links).map(|tx| rx + tx))
            .expect("a test's tables fit the address space");
        let mut arena = arena_of(bytes);
        let rx = arena
            .lend_counted_cells_of::<Cell<bool>>(rx_len, rx_links)
            .expect("the receive table");
        let tx = arena
            .lend_byte_cells(tx_len, tx_links)
            .expect("the outbound table");
        LinkTables::new(rx, tx, slot_len)
    }

    /// Each link takes its ring from the session's tables until it goes, and a link past them is
    /// refused; its place in the receive pool takes no buffer until it reads.
    #[test]
    fn a_sessions_tables_lend_each_link_its_buffers_until_it_goes() {
        let one = tables(1, 16, 1, 2, 8);
        assert_eq!(one.rx_len(), 16);
        let (mut rx, tx) = one.claim().expect("the first link's buffers");
        assert_eq!(rx.capacity(), 16);
        assert_eq!(
            one.rx_in_use(),
            usize::from(!rx.is_pooled()),
            "a pool's place takes no buffer before a read; a buffer of its own is the link's"
        );
        assert_eq!((tx.slots(), tx.slot_len()), (2, 8));
        assert_eq!(one.in_use(), 1);
        assert!(one.claim().is_none(), "a second link is refused");
        drop((rx, tx));
        assert_eq!(one.in_use(), 0);
        assert!(
            one.claim().is_some(),
            "the buffers are back once the link goes"
        );
    }

    /// Links share the receive pool: each holds a buffer from its first ask for the bytes until it
    /// is idle, a link that finds the pool dry gets none and says so, and a buffer given back is
    /// the next link's. A link that goes gives its buffer back with it.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn links_hold_a_buffer_of_the_pool_only_until_they_are_idle() {
        let shared = tables(1, 16, 2, 1, 8);
        let (mut first, _first_tx) = shared.claim().expect("the first link");
        let (mut second, _second_tx) = shared.claim().expect("the second link");
        first.bytes().expect("the pool's one buffer")[0] = 7;
        assert!(first.holds() && !first.starved());
        assert_eq!(shared.rx_in_use(), 1);
        assert_eq!(
            first.bytes().map(|bytes| bytes[0]),
            Some(7),
            "a link that holds a buffer reads it again"
        );
        assert!(second.bytes().is_none(), "the pool is dry");
        assert!(second.starved() && !second.holds());
        first.idle();
        assert!(!first.holds());
        assert_eq!(shared.rx_in_use(), 0);
        assert!(!second.starved(), "a buffer is free for it now");
        assert!(second.bytes().is_some(), "the buffer given back is lent");
        assert!(!second.starved());
        drop(second);
        assert_eq!(shared.rx_in_use(), 0, "a link that goes gives it back");
    }

    /// A link whose ring its session's tables lend refuses a frame once the ring is full, which is
    /// what the session counts as a send with no room, and lends again once a frame is back. Turned
    /// red by a ring that lends past its bytes, or one that lends nothing again once a frame is
    /// let go.
    #[test]
    fn a_lent_link_refuses_a_frame_once_its_ring_is_full() {
        let lent = tables(1, 16, 1, 2, 8);
        let (_rx, tx) = lent.claim().expect("the link's buffers");
        assert!(tx.lends());
        let first = tx.lend(6, 2).expect("a first frame");
        let second = tx.lend(6, 2).expect("a second frame");
        assert_eq!((first.len, second.len), (8, 8));
        assert_eq!(
            (second.base as usize).abs_diff(first.base as usize),
            8,
            "the frames are end to end"
        );
        assert!(tx.lend(6, 2).is_none(), "the ring is full");
        assert!(!tx.has_room());
        tx.abort(first.grant.slot);
        assert!(tx.lend(6, 2).is_some(), "a frame let go is lent again");
        assert!(
            tx.lend(0, 8).is_none(),
            "a frame with no byte past its headroom is no frame"
        );
    }

    /// The heap profile's forms read the buffers they hold, whichever the link took.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_links_buffers_are_its_own_or_its_sessions() {
        let lent = tables(1, 16, 1, 2, 8);
        let (rx, tx) = lent.claim().expect("the link's buffers");
        let mut rx = rx;
        assert_eq!(rx.capacity(), 16);
        assert_eq!(rx.bytes().map(|bytes| bytes.len()), Some(16));
        assert_eq!(lent.rx_in_use(), 1);
        rx.idle();
        assert_eq!(
            lent.rx_in_use(),
            usize::from(!rx.is_pooled()),
            "a pool's buffer goes back when idle; one of its own stays"
        );
        assert_eq!((tx.slots(), tx.slot_len()), (2, 8));

        let mut own = RxRegion::<Cell<bool>>::own(std::vec![0u8; 4]);
        assert!(!own.is_pooled());
        let none = TxRegion::<Cell<bool>>::heap(0, 0);
        assert_eq!(own.capacity(), 4);
        own.idle();
        assert_eq!(
            own.bytes().map(|bytes| bytes.len()),
            Some(4),
            "its own stays"
        );
        assert!(!none.lends(), "a link of no slots lends nothing");
    }

    /// A link holds the slots its session needs of it whatever its shell asked for, more when
    /// asked for more, each of the batch the shell stated or, stated none, of its receive buffer.
    /// Turned red by a link that holds fewer than `SESSION_TX_SLOTS` (`TxRegion::for_link`
    /// without its `max`), or one whose slots are of its receive buffer when the shell stated
    /// the batch.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_holds_the_slots_its_session_needs_of_the_batch_its_shell_states() {
        for slots in [0, 1] {
            let stated = TxRegion::<Cell<bool>>::for_link(slots, 32, 64);
            assert_eq!(
                (stated.slots(), stated.slot_len()),
                (SESSION_TX_SLOTS, 32),
                "asked for {slots} slots of the batch"
            );
            let unstated = TxRegion::<Cell<bool>>::for_link(slots, 0, 64);
            assert_eq!(
                (unstated.slots(), unstated.slot_len()),
                (SESSION_TX_SLOTS, 64),
                "asked for {slots} slots and no length"
            );
        }
        let more = TxRegion::<Cell<bool>>::for_link(SESSION_TX_SLOTS + 1, 32, 64);
        assert_eq!(
            more.slots(),
            SESSION_TX_SLOTS + 1,
            "more when asked for more"
        );
        let (mut rx, tx) =
            heap_link_buffers::<Cell<bool>>(None, 48, TxAsk::default()).expect("allocated");
        assert_eq!(rx.capacity(), 48, "the link's own, of the length asked");
        assert_eq!((tx.slots(), tx.slot_len()), (SESSION_TX_SLOTS, 48));
    }

    /// A link whose buffers the heap has no room for is refused as a stack with none left to give,
    /// which a dial tries again; with room its buffers are zeroed and as long as asked. Turned red
    /// by buffers allocated with `vec!` or collected, which end the process on the refusal.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_the_heap_has_no_room_for_is_refused_as_exhausted() {
        let refused = crate::table_tests::refused(|| {
            heap_link_buffers::<Cell<bool>>(None, 48, TxAsk::default())
        });
        assert!(matches!(
            refused,
            Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted)
        ));
        let (mut rx, tx) =
            heap_link_buffers::<Cell<bool>>(None, 48, TxAsk::default()).expect("allocated");
        assert_eq!(
            rx.bytes().map(|bytes| bytes.to_vec()),
            Some(std::vec![0u8; 48])
        );
        assert_eq!((tx.slots(), tx.slot_len()), (SESSION_TX_SLOTS, 48));
        let only = TxRegion::<Cell<bool>>::try_for_link(0, 8, 0).expect("allocated");
        assert_eq!((only.slots(), only.slot_len()), (SESSION_TX_SLOTS, 8));
        assert!(
            crate::table_tests::refused(|| TxRegion::<Cell<bool>>::try_for_link(0, 8, 0)).is_none()
        );
    }

    /// Each source of a link's buffers opens a link where it says: of the tables a session lent
    /// while it lent some, none past them; of the link's own while it lent none; of the link's own
    /// always for the heap's source, whose links hold a store that names no table, of the
    /// stack's shape until a session sizes the source and of the session's batch and slots after,
    /// whatever the stack asks. Turned red by a lent source that allocates past its tables, or a
    /// heap source that claims a table or hands buffers of another length than its size says.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn each_buffer_source_opens_a_link_where_it_says() {
        let lent = Some(tables(1, 16, 1, 2, 8));
        let (mut rx, _tx) = lent.buffers(48, 0, 0).expect("the tables' buffers");
        assert_eq!(rx.capacity(), 16, "claimed of the tables, of their length");
        assert!(
            matches!(
                lent.buffers(48, 0, 0),
                Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted)
            ),
            "none past the tables, and none allocated"
        );
        let none: Option<LinkTables> = None;
        let (mut rx, _tx) = none.buffers(48, 0, 0).expect("the link's own");
        assert_eq!(
            rx.capacity(),
            48,
            "CONTROL: lent no tables, a link's buffers are its own"
        );

        let heap = HeapBuffers::default();
        assert!(<HeapBuffers as BufferSource<Cell<bool>>>::tables(&heap).is_none());
        // The heap's links hold a buffer and slots of their own, typed so: no store of a table.
        let (mut rx, tx) = <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&heap, 48, 0, 0)
            .expect("the link's own");
        assert_eq!(rx.capacity(), 48);
        assert!(!rx.is_pooled(), "a buffer of its own, no table's");
        assert_eq!((tx.slots(), tx.slot_len()), (SESSION_TX_SLOTS, 48));
        assert!(matches!(
            crate::table_tests::refused(|| {
                <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&heap, 48, 0, 0)
            }),
            Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted)
        ));

        // Sized by a session, a link holds its batch and its slots, not the stack's ask.
        let sized = HeapBuffers::sized(32, 1);
        let (mut rx, tx) = <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&sized, 48, 4, 64)
            .expect("the link's own, of the session's size");
        assert_eq!(rx.capacity(), 32);
        assert_eq!((tx.slots(), tx.slot_len()), (1, 32));
        assert!(matches!(
            crate::table_tests::refused(|| {
                <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&sized, 48, 4, 64)
            }),
            Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted)
        ));

        // Slotted apart from its buffer, a link frames into slots of their own length.
        let slotted = HeapBuffers::slotted(32, 1, 24);
        let (mut rx, tx) = <HeapBuffers as BufferSource<Cell<bool>>>::buffers(&slotted, 48, 4, 64)
            .expect("the link's own, of the session's sizes");
        assert_eq!(rx.capacity(), 32);
        assert_eq!((tx.slots(), tx.slot_len()), (1, 24));
    }

    /// The source of the lent tables alone opens a link of the tables a session lent and of
    /// nothing else: refused before a session lends any and past the tables once it has, never of
    /// a link's own buffers, its links holding the tables' storage typed so. Turned red by a lent
    /// source that falls back on a link's own buffers.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn the_lent_source_opens_a_link_of_the_tables_alone() {
        let unlent = LentBuffers::<Cell<bool>>::default();
        assert!(unlent.tables().is_none());
        assert!(
            matches!(
                unlent.buffers(48, 0, 0),
                Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted)
            ),
            "lent no tables, a link is refused"
        );
        let lent = LentBuffers::lent(tables(1, 16, 1, 2, 8));
        assert!(lent.tables().is_some());
        let (mut rx, _tx) = lent.buffers(48, 0, 0).expect("the tables' buffers");
        assert_eq!(rx.capacity(), 16, "of the tables' length");
        assert!(
            matches!(
                lent.buffers(48, 0, 0),
                Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted)
            ),
            "none past the tables, and none allocated"
        );
    }

    /// Storage given back on another thread, on the model checker's.
    #[cfg(feature = "model")]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};

        /// Tables whose flags are atomics lend a link storage that moves with the link to another
        /// thread, and what is given back there is claimed again. Turned red by a link's storage
        /// that is of a table of cells whatever the flags of the session's tables are.
        #[test]
        fn tables_of_atomic_flags_lend_storage_that_moves_to_another_thread() {
            check(|| {
                use crate::atomic::AtomicBool;
                fn moves<T: Send>(_: &T) {}
                let bytes = Arena::counted_cells_bytes(16, 1)
                    .and_then(|rx| Arena::byte_cells_bytes(16, 1).map(|tx| rx + tx))
                    .expect("a test's tables fit the address space");
                let mut arena = arena_of(bytes);
                let rx = arena
                    .lend_counted_cells_of::<AtomicBool>(16, 1)
                    .expect("the receive table");
                let tx = arena
                    .lend_byte_cells_of::<AtomicBool>(16, 1)
                    .expect("the outbound table");
                let tables = LinkTables::new(rx, tx, 8);
                let (rx, tx) = tables.claim().expect("the link's storage");
                moves(&rx);
                moves(&tx);
                assert!(tables.claim().is_none(), "the one link's storage is out");
                scope(|threads| {
                    threads.spawn(move || drop((rx, tx)));
                });
                assert!(
                    tables.claim().is_some(),
                    "the storage given back on the other thread is claimed again"
                );
            });
        }
    }
}
