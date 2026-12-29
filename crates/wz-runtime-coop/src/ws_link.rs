// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a WebSocket: the stream link
//! ([`StreamFlow`](crate::stream_link::StreamFlow)) over a TCP connection,
//! each batch one BINARY message of RFC 6455 as zenoh's WebSocket link writes it
//! (`io/zenoh-links/zenoh-link-ws/src/unicast.rs` @ `let msg = buffer.into();`), its frames read
//! and written by `WsFraming` with the session core's pieces (`wz_session_core::ws_link`).
//!
//! A message is read whole into the link's receive buffer: the frames of a fragmented one are
//! joined where they lie, and a masked one is unmasked there, so a batch is lent from the buffer
//! as a TCP link lends one. A Ping is answered with a Pong, as RFC 6455 section 5.5.2 asks; zenoh's
//! link ends instead (@ `Message::Ping(_) => bail!(`), which `docs/upstream-parity.md` records. A
//! Text message ends the link as it ends zenoh's (@ `Message::Text(_) => bail!(`), and so does a
//! Close, after the link answers it with its own.

use core::cell::{Cell, RefCell};

use wz_session_core::entropy::EntropyUnavailable;
#[cfg(feature = "handshake-sieve")]
use wz_session_core::handshake_sieve::HandshakeSieve;
use wz_session_core::link::{LinkEnds, LinkKind};
use wz_session_core::ws_link::{
    apply_mask, read_head, read_response, write_head, HeadRead, MaskKeys, UpgradeRead,
    CLOSE_NORMAL, KEY_LEN, MAX_CONTROL_PAYLOAD, MAX_HEAD_LEN, OP_BINARY, OP_CLOSE, OP_CONTINUATION,
    OP_PING, OP_PONG,
};

use crate::erased_socket::SocketFault;
use crate::stream_link::{Front, StreamEnds};

/// What a stack's `ws/` links draw on besides their connections, on either profile: the clock an
/// opening handshake is timed on and the entropy of a client's key and mask keys. A value the
/// stack holds.
pub trait WsSource {
    /// The platform's monotonic clock, in microseconds: what a handshake is timed on.
    fn now_us(&self) -> u64;

    /// Fill `out` with entropy: a client's key and the seed of its mask keys.
    fn fill_entropy(&self, out: &mut [u8]) -> Result<(), EntropyUnavailable>;
}

/// The largest batch a message carries: zenoh's WebSocket MTU
/// (`io/zenoh-links/zenoh-link-ws/src/lib.rs` @ `const WS_MAX_MTU: BatchSize = BatchSize::MAX;`).
const WS_MTU: usize = u16::MAX as usize;

/// The room in front of a batch: a header with a 16-bit length and a mask key.
const WS_HEADROOM: usize = 8;

/// A frame the framing writes of its own, a Pong or a Close: a header and at most a control
/// frame's payload.
struct Control {
    bytes: [u8; MAX_HEAD_LEN + MAX_CONTROL_PAYLOAD],
    /// The bytes of the frame.
    len: usize,
    /// How many of them the stream took.
    from: usize,
}

/// A message longer than the link's receive buffer, read through
/// (`crate::stream_link::Through`): where the frame being read stands. A few bytes, kept by
/// the link between its receives.
#[cfg(feature = "handshake-sieve")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WsThrough {
    /// The bytes of the message's first head, in front of its bytes.
    head: u8,
    /// The payload bytes of the frame being read still to come.
    left: u16,
    /// The key the frame's next payload byte is masked with, at its first byte; `None` for an
    /// unmasked frame.
    key: Option<[u8; 4]>,
    /// Whether the frame being read ends the message.
    fin: bool,
}

#[cfg(feature = "handshake-sieve")]
impl WsThrough {
    /// Where the message's bytes start: behind its first head.
    pub(crate) const fn at(&self) -> usize {
        self.head as usize
    }

    /// Whether the message was read to the end of its last frame.
    pub(crate) const fn ended(&self) -> bool {
        self.left == 0 && self.fin
    }

    /// The fewest bytes of the message still to come, `tail` being those read and not yet
    /// taken (part of a head, or of a control frame): the rest of the frame being read, or of
    /// the head or control frame `tail` starts; none once the message ended.
    pub(crate) fn owed(&self, tail: &[u8]) -> usize {
        if self.left > 0 {
            return usize::from(self.left);
        }
        if self.fin {
            return 0;
        }
        let whole = match read_head(tail) {
            HeadRead::Partial => head_len_of(tail),
            HeadRead::Frame(head) => head
                .head_len
                .saturating_add(usize::try_from(head.payload_len).unwrap_or(usize::MAX)),
            HeadRead::Refused => 0,
        };
        whole.saturating_sub(tail.len())
    }
}

/// RFC 6455's framing of a stream, for one end of one link. A client masks every frame it writes
/// with a key from its [`MaskKeys`] and takes only unmasked frames; a server the other way round
/// (RFC 6455 section 5.1), and a frame masked the wrong way ends the link.
pub struct WsFraming {
    /// The client's mask keys; `None` on a server.
    keys: Option<RefCell<MaskKeys>>,
    /// The batch the last receive lent, which the link kept to lend again: its bytes were
    /// unmasked and joined already, so it is answered as it was.
    kept: Cell<Option<Front>>,
    /// A Pong or a Close the link owes the peer.
    control: RefCell<Control>,
    /// The key of the opening request a client's link wrote and awaits the server's answer to,
    /// before which the link writes nothing of its own; `None` once the server upgraded the
    /// connection, and on a link whose maker read the answer itself.
    opening: Cell<Option<[u8; KEY_LEN]>>,
}

impl WsFraming {
    fn with_keys(keys: Option<MaskKeys>) -> Self {
        Self {
            keys: keys.map(RefCell::new),
            kept: Cell::new(None),
            control: RefCell::new(Control {
                bytes: [0; MAX_HEAD_LEN + MAX_CONTROL_PAYLOAD],
                len: 0,
                from: 0,
            }),
            opening: Cell::new(None),
        }
    }

    /// The framing of the end that opened the connection, masking with keys from `keys`.
    pub fn client(keys: MaskKeys) -> Self {
        Self::with_keys(Some(keys))
    }

    /// The framing of the end that accepted the connection.
    pub fn server() -> Self {
        Self::with_keys(None)
    }

    /// The framing of the end that opened the connection and wrote its opening request with
    /// `key`, whose link reads the server's answer before any frame, on the session's turns:
    /// until the answer upgraded the connection, the link writes nothing it is handed, and an
    /// answer that refuses the upgrade ends it.
    pub fn client_awaiting(keys: MaskKeys, key: [u8; KEY_LEN]) -> Self {
        let framing = Self::client(keys);
        framing.opening.set(Some(key));
        framing
    }

    /// Whether the link still awaits the server's answer to its opening request
    /// ([`Self::client_awaiting`]).
    pub(crate) fn opening(&self) -> bool {
        self.opening.get().is_some()
    }

    /// Read the server's answer at the front of `held`, the bytes the link read so far: once it
    /// upgraded the connection, the length of its head, and the link no longer awaits it; `Err`
    /// for an answer that refuses the upgrade; `None` while it has not all arrived, and on a link
    /// that awaits no answer.
    pub(crate) fn open(&self, held: &[u8]) -> Option<Result<usize, ()>> {
        let key = self.opening.get()?;
        match read_response(held, &key) {
            UpgradeRead::Partial => None,
            UpgradeRead::Upgraded { head_len } => {
                self.opening.set(None);
                Some(Ok(head_len))
            }
            UpgradeRead::Refused => Some(Err(())),
        }
    }

    /// The key the next frame this end writes is masked with: a client's next key, none on a
    /// server.
    fn next_mask(&self) -> Option<[u8; 4]> {
        self.keys.as_ref().map(|keys| keys.borrow_mut().next_key())
    }

    /// Owe the peer a control frame of `opcode` carrying `payload`, in place of one not yet begun
    /// on the stream: RFC 6455 section 5.5.3 lets an end answer only the latest of several Pings.
    /// One the stream has taken part of is finished first, and this one is not owed.
    fn answer(&self, opcode: u8, payload: &[u8]) {
        let mut control = self.control.borrow_mut();
        if control.from > 0 && control.from < control.len {
            return;
        }
        let payload = payload.get(..MAX_CONTROL_PAYLOAD).unwrap_or(payload);
        let mask = self.next_mask();
        let mut head = [0u8; MAX_HEAD_LEN];
        let head_len = write_head(&mut head, opcode, payload.len(), mask);
        let end = head_len.saturating_add(payload.len());
        let Control { bytes, len, from } = &mut *control;
        if let (Some(to), Some(written)) = (bytes.get_mut(..head_len), head.get(..head_len)) {
            to.copy_from_slice(written);
        }
        if let Some(body) = bytes.get_mut(head_len..end) {
            body.copy_from_slice(payload);
            if let Some(key) = mask {
                apply_mask(body, key);
            }
        }
        *len = end;
        *from = 0;
    }

    /// Answer the control frame of `opcode` the peer sent with `payload`: a Ping with a Pong of
    /// the same payload, a Close with a Close of the status it named (RFC 6455 section 5.5.1).
    /// `true` when it was a Close.
    fn on_control(&self, opcode: u8, payload: &[u8]) -> bool {
        match opcode {
            OP_PING => {
                self.answer(OP_PONG, payload);
                false
            }
            OP_CLOSE => {
                self.answer(OP_CLOSE, payload.get(..2).unwrap_or_default());
                true
            }
            _ => false,
        }
    }

    /// Unmask the frames `..end` of `held` that make one message and join their payloads behind
    /// its first header, answering a control frame that came between them: the batch, or
    /// [`Front::Closed`] when a Close was among them; a frame no stream this framing reads is
    /// refused ([`Front::Refused`]).
    fn join(&self, held: &mut [u8], end: usize) -> Front {
        let mut read = 0usize;
        let mut first_head = None;
        let mut write = 0usize;
        while read < end {
            let HeadRead::Frame(head) = read_head(held.get(read..end).unwrap_or_default()) else {
                return Front::Refused;
            };
            let start = read.saturating_add(head.head_len);
            let stop =
                start.saturating_add(usize::try_from(head.payload_len).unwrap_or(usize::MAX));
            // The receive read these frames whole inside `..end` before it asked for the join; a
            // frame that says otherwise is no stream this framing reads.
            if stop > end {
                return Front::Refused;
            }
            if let (Some(key), Some(payload)) = (head.mask, held.get_mut(start..stop)) {
                apply_mask(payload, key);
            }
            if head.opcode & 0x08 != 0 {
                if self.on_control(head.opcode, held.get(start..stop).unwrap_or_default()) {
                    return Front::Closed;
                }
            } else {
                let at = *first_head.get_or_insert(start);
                write = write.max(at);
                held.copy_within(start..stop, write);
                write = write.saturating_add(stop.saturating_sub(start));
            }
            read = stop;
        }
        let at = first_head.unwrap_or(end);
        Front::Batch {
            at,
            len: write.saturating_sub(at),
            used: end,
        }
    }
}

/// The length of the frame head whose first bytes are `held`, as far as they tell (RFC 6455
/// section 5.2, the lengths `read_head` reads): two bytes until the second is in, which says
/// how long the length is and whether a mask key follows it.
#[cfg(any(feature = "session-unicast-accept", feature = "handshake-sieve"))]
fn head_len_of(held: &[u8]) -> usize {
    let Some(&second) = held.get(1) else {
        return 2;
    };
    let len_end: usize = match second & 0x7F {
        126 => 4,
        127 => 10,
        _ => 2,
    };
    if second & 0x80 != 0 {
        len_end.saturating_add(4)
    } else {
        len_end
    }
}

/// What a receive that found no whole message makes of it: more to read, unless the buffer is
/// full already, when the message can never fit.
fn partial(held: &[u8], capacity: usize) -> Front {
    if held.len() >= capacity {
        Front::TooLong
    } else {
        // The framing does not say how much of a message is still to come: one byte more may
        // answer otherwise.
        Front::Partial {
            need: held.len().saturating_add(1),
        }
    }
}

// What the link's framing (`crate::stream_link::StreamFraming::Ws`) asks of a WebSocket's.
impl WsFraming {
    /// The room in front of a batch.
    pub(crate) const HEADROOM: usize = WS_HEADROOM;

    pub(crate) fn front(&self, held: &mut [u8], capacity: usize, consume: bool) -> Front {
        if let Some(kept) = self.kept.get() {
            return kept;
        }
        // Read the frames of the message at the front, and of a control frame alone, without
        // changing a byte: until all of them are in, nothing is unmasked.
        let mut at = 0usize;
        let mut started = false;
        let mut payload = 0usize;
        let mut first_head = 0usize;
        loop {
            let head = match read_head(held.get(at..).unwrap_or_default()) {
                HeadRead::Partial => return partial(held, capacity),
                HeadRead::Refused => return Front::Refused,
                HeadRead::Frame(head) => head,
            };
            // A frame masked the wrong way for this end is this end's refusal, as any head it
            // cannot read is; only the peer's Close is the peer's end.
            if head.mask.is_some() == self.keys.is_some() {
                return Front::Refused;
            }
            let Ok(len) = usize::try_from(head.payload_len) else {
                return Front::TooLong;
            };
            let end = at.saturating_add(head.head_len).saturating_add(len);
            if end > capacity {
                return Front::TooLong;
            }
            if end > held.len() {
                return partial(held, capacity);
            }
            match (head.opcode, started) {
                (OP_PING | OP_PONG | OP_CLOSE, false) => {
                    if !consume {
                        return if head.opcode == OP_CLOSE {
                            Front::Closed
                        } else {
                            Front::Skip(end)
                        };
                    }
                    let body = held
                        .get_mut(at.saturating_add(head.head_len)..end)
                        .unwrap_or_default();
                    if let Some(key) = head.mask {
                        apply_mask(body, key);
                    }
                    return if self.on_control(head.opcode, body) {
                        Front::Closed
                    } else {
                        Front::Skip(end)
                    };
                }
                (OP_PING | OP_PONG | OP_CLOSE, true) => {}
                (OP_BINARY, false) => {
                    started = true;
                    first_head = head.head_len;
                    payload = len;
                    if head.fin {
                        at = end;
                        break;
                    }
                }
                (OP_CONTINUATION, true) => {
                    payload = payload.saturating_add(len);
                    if head.fin {
                        at = end;
                        break;
                    }
                }
                // A Text message ends the link, as it ends zenoh's; a continuation with no
                // message begun, or a message begun inside another, is no stream RFC 6455 allows.
                _ => return Front::Refused,
            }
            at = end;
        }
        if !consume {
            return Front::Batch {
                at: first_head,
                len: payload,
                used: at,
            };
        }
        let front = self.join(held, at);
        if matches!(front, Front::Batch { .. }) {
            self.kept.set(Some(front));
        }
        front
    }

    /// The first byte of the message at `body` of `unit`, as its sender wrote it
    /// (`crate::stream_link::StreamFraming::header`).
    pub(crate) fn header(unit: &[u8], body: usize) -> Option<u8> {
        let mask = match read_head(unit) {
            HeadRead::Frame(head) => head.mask.map_or(0, |[first, ..]| first),
            _ => 0,
        };
        unit.get(body).map(|&byte| byte ^ mask)
    }

    pub(crate) fn passed(&self) {
        self.kept.set(None);
    }

    /// Start reading through the message at the front of `unit`, longer than a receive buffer
    /// of `rx_len` bytes (`crate::stream_link::Through`): its first frame's head read, and the
    /// sieve its bytes are handed to, told that frame's length. The bytes that stay of the
    /// message leave room behind them for the widest head of a frame still to come. `None` for
    /// a message no batch is: one that starts with no Binary frame, a frame masked the wrong way,
    /// and a frame longer than a batch.
    #[cfg(feature = "handshake-sieve")]
    pub(crate) fn through(
        &self,
        unit: &[u8],
        rx_len: usize,
    ) -> Option<(WsThrough, HandshakeSieve)> {
        let HeadRead::Frame(head) = read_head(unit) else {
            return None;
        };
        if head.opcode != OP_BINARY || head.mask.is_some() == self.keys.is_some() {
            return None;
        }
        let len = usize::try_from(head.payload_len).ok()?;
        let mut sieve = HandshakeSieve::new(
            0,
            rx_len
                .saturating_sub(head.head_len)
                .saturating_sub(MAX_HEAD_LEN),
        );
        sieve.extend(len).ok()?;
        let through = WsThrough {
            head: u8::try_from(head.head_len).ok()?,
            left: u16::try_from(len).ok()?,
            key: head.mask,
            fin: head.fin,
        };
        Some((through, sieve))
    }

    /// Read the frames of a message read through from `region[from..held]`: each payload's bytes
    /// unmasked and written from `region[from]` on, the length of each frame that continues the
    /// message told to `sieve` before its bytes, and a control frame between them answered as
    /// [`Self::front`] answers one. Where the message's bytes then end, and where the bytes not
    /// read yet (part of a head, or of a control frame) start. A frame RFC 6455 refuses, one
    /// masked the wrong way or longer than a batch, and a control frame that does not fit
    /// `region`, end the link by this end's refusal ([`Front::Refused`]); a Close ends it as the
    /// peer's end ([`Front::Closed`]).
    #[cfg(feature = "handshake-sieve")]
    pub(crate) fn unwrap(
        &self,
        through: &mut WsThrough,
        sieve: &mut HandshakeSieve,
        region: &mut [u8],
        held: usize,
        from: usize,
    ) -> Result<(usize, usize), Front> {
        let (mut out, mut raw) = (from, from);
        loop {
            if through.left > 0 {
                let n = usize::from(through.left).min(held.saturating_sub(raw));
                if n == 0 {
                    break;
                }
                let end = raw.saturating_add(n);
                if end > region.len() {
                    return Err(Front::Refused);
                }
                region.copy_within(raw..end, out);
                if let (Some(key), Some(payload)) = (
                    through.key.as_mut(),
                    region.get_mut(out..out.saturating_add(n)),
                ) {
                    apply_mask(payload, *key);
                    key.rotate_left(n % 4);
                }
                out = out.saturating_add(n);
                raw = end;
                through.left = through
                    .left
                    .saturating_sub(u16::try_from(n).unwrap_or(u16::MAX));
                continue;
            }
            if through.fin {
                break;
            }
            let head = match read_head(region.get(raw..held).unwrap_or_default()) {
                HeadRead::Partial => break,
                HeadRead::Refused => return Err(Front::Refused),
                HeadRead::Frame(head) => head,
            };
            if head.mask.is_some() == self.keys.is_some() {
                return Err(Front::Refused);
            }
            let len = usize::try_from(head.payload_len).map_err(|_| Front::Refused)?;
            let body = raw.saturating_add(head.head_len);
            match head.opcode {
                OP_CONTINUATION => {
                    through.left = u16::try_from(len).map_err(|_| Front::Refused)?;
                    sieve.extend(len).map_err(|_| Front::Refused)?;
                    through.key = head.mask;
                    through.fin = head.fin;
                    raw = body;
                }
                OP_PING | OP_PONG | OP_CLOSE => {
                    let stop = body.saturating_add(len);
                    if stop > held {
                        if stop > region.len() {
                            return Err(Front::Refused);
                        }
                        break;
                    }
                    let payload = region.get_mut(body..stop).unwrap_or_default();
                    if let Some(key) = head.mask {
                        apply_mask(payload, key);
                    }
                    if self.on_control(head.opcode, payload) {
                        return Err(Front::Closed);
                    }
                    raw = stop;
                }
                _ => return Err(Front::Refused),
            }
        }
        Ok((out, raw))
    }

    /// How many bytes `part`, the front of a message the receive holds part of, lacks: the rest
    /// of the frame it holds part of, or of that frame's head while the head has not all arrived,
    /// each whole frame before it passed over as [`Self::front`] passes it. `None` once a unit
    /// is whole (a message, or a control frame before one), and for a frame no stream this
    /// framing reads holds, which the front ends the link on.
    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn rest(part: &[u8]) -> Option<usize> {
        let mut at = 0usize;
        let mut started = false;
        loop {
            let held = part.get(at..).unwrap_or_default();
            let end = match read_head(held) {
                HeadRead::Refused => return None,
                HeadRead::Partial => at.saturating_add(head_len_of(held)),
                HeadRead::Frame(head) => {
                    let end = at
                        .saturating_add(head.head_len)
                        .saturating_add(usize::try_from(head.payload_len).ok()?);
                    if end > part.len() {
                        end
                    } else {
                        // A control frame inside a message is passed over; one before any is a
                        // unit of its own.
                        let control = head.opcode & 0x08 != 0;
                        let unit_ends = if control { !started } else { head.fin };
                        if unit_ends {
                            return None;
                        }
                        started |= !control;
                        at = end;
                        continue;
                    }
                }
            };
            return end.checked_sub(part.len()).filter(|&rest| rest > 0);
        }
    }

    // The batch is one BINARY message: its head in front of it and, from a client, its bytes
    // masked where they lie. The head is checked against the room before a byte is masked.
    pub(crate) fn seal(&self, bytes: &mut [u8], start: usize) -> Option<usize> {
        if start > bytes.len() {
            return None;
        }
        let (room, batch) = bytes.split_at_mut(start);
        if batch.len() > WS_MTU {
            return None;
        }
        let mask = self.next_mask();
        let mut head = [0u8; MAX_HEAD_LEN];
        let head_len = write_head(&mut head, OP_BINARY, batch.len(), mask);
        let from = start.checked_sub(head_len)?;
        room.get_mut(from..)?.copy_from_slice(head.get(..head_len)?);
        if let Some(key) = mask {
            apply_mask(batch, key);
        }
        Some(from)
    }

    // A WebSocket's ends are those of the TCP connection it runs over, under its own scheme.
    pub(crate) fn link_ends(ends: StreamEnds<'_>) -> LinkEnds<'_> {
        match ends.ip() {
            Some((local, peer)) => LinkEnds::ip(LinkKind::Ws, local, peer),
            None => ends.link_ends(),
        }
    }

    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
    pub(crate) fn subject() -> &'static wz_session_core::link::LinkSubject {
        use wz_session_core::link::LinkSubject;
        static WS: LinkSubject = LinkSubject {
            kind: Some(LinkKind::Ws),
            ..LinkSubject::UNKNOWN
        };
        &WS
    }

    pub(crate) fn mtu(slot_len: usize) -> usize {
        slot_len.saturating_sub(WS_HEADROOM).min(WS_MTU)
    }

    pub(crate) fn rx_capacity(rx_len: usize) -> usize {
        rx_len.saturating_sub(MAX_HEAD_LEN)
    }

    /// The least slot and receive buffer that carry a batch of `batch` bytes: the batch with the
    /// head a send leaves room for in front of it, or the widest head a read takes, whichever is
    /// wider.
    pub(crate) const fn room_for(batch: usize) -> usize {
        let head = if WS_HEADROOM > MAX_HEAD_LEN {
            WS_HEADROOM
        } else {
            MAX_HEAD_LEN
        };
        batch.saturating_add(head)
    }

    pub(crate) fn owes_control(&self) -> bool {
        let control = self.control.borrow();
        control.from < control.len
    }

    /// Whether the stream has taken part of the control frame owed, and not the rest.
    pub(crate) fn control_begun(&self) -> bool {
        let control = self.control.borrow();
        control.from > 0 && control.from < control.len
    }

    pub(crate) fn write_control(
        &self,
        write: &mut dyn FnMut(&[u8]) -> Result<usize, SocketFault>,
    ) -> Result<bool, SocketFault> {
        let mut control = self.control.borrow_mut();
        while control.from < control.len {
            let rest = control
                .bytes
                .get(control.from..control.len)
                .unwrap_or_default();
            let taken = write(rest)?;
            if taken == 0 {
                return Ok(false);
            }
            control.from = control.from.saturating_add(taken);
        }
        control.len = 0;
        control.from = 0;
        Ok(true)
    }

    // zenoh's link closes the WebSocket with a Close frame before the connection ends
    // (`io/zenoh-links/zenoh-link-ws/src/unicast.rs` @ `guard.close().await`).
    pub(crate) fn closing(&self) {
        self.answer(OP_CLOSE, &CLOSE_NORMAL.to_be_bytes());
    }
}

// Every build with this module has one profile or the other (`runtime` asks for one), and each
// profile's links open with these steps.
mod handshake;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
mod links;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub use links::{WsDial, WsDriverOf, WsLinks, WsLinksDial, WsListener, WsOpen, WS_RX_CAPACITY};

#[cfg(feature = "session-slot")]
mod slot;
#[cfg(feature = "session-slot")]
pub use slot::{WsAcceptor, WsStack};

#[cfg(all(test, not(feature = "session-slot")))]
mod tests;
