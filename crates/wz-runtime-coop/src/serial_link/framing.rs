// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh's framing of a serial line as a stream link reads and writes it
//! ([`crate::stream_link::StreamFraming::Serial`]): each batch one frame of the session core's
//! serial framing (`wz_session_core::serial_link`), its header, length and CRC stuffed with it and
//! the frame closed by an end marker. The line under it is a stream of bytes with no ends and no
//! connection, held as a link holds its socket ([`crate::erased_socket::ErasedSocket::line`]).

use core::cell::{Cell, RefCell};

use wz_session_core::link::{LinkEnds, LinkKind};
use wz_session_core::serial_link::{
    decode_frame_in, stuff_frame, DestuffBuffer, StuffBuffer, SERIAL_EOP, SERIAL_MTU,
};

use wz_session_core::locator_grammar::SerialAddress;

use crate::session_drive::SerialLocator;
use crate::stream_link::Front;

/// The header of a frame that carries a batch: no flag set. The receiver reads no header on the
/// data path, as zenoh-pico's does not.
pub(crate) const DATA_HEADER: u8 = 0;

/// The largest batch whose frame a buffer of `capacity` bytes holds whole: the frame adds a
/// header, a length and a CRC (seven bytes), COBS one code byte and one more for every 254 bytes
/// it stuffs, and the EOP; never more than the serial MTU.
pub(crate) const fn payload_bound(capacity: usize) -> usize {
    let bound = capacity.saturating_sub((capacity / 254).saturating_add(9));
    if bound < SERIAL_MTU {
        bound
    } else {
        SERIAL_MTU
    }
}

/// The framing of one link over the line its locator names. A frame is read where the line's
/// bytes lie: destuffed and checked into a buffer of the framing's, its batch copied back over
/// the frame's own bytes, so the batch is lent from the link's receive buffer as a stream's is. A
/// batch is stuffed out of its slot into the framing's other buffer and the frame written back
/// over the slot, which holds it whole (`mtu` leaves the room).
pub struct SerialFraming {
    at: SerialLocator,
    destuffed: RefCell<DestuffBuffer>,
    stuffed: RefCell<StuffBuffer>,
    /// The batch the last consuming read lent, until it is passed over: a batch kept is lent
    /// again as it lies, its frame already read.
    kept: Cell<Option<Front>>,
}

impl SerialFraming {
    /// The room in front of a batch: none, the frame is written over the slot.
    pub(crate) const HEADROOM: usize = 0;

    /// The framing of a link over the line `at` names.
    pub fn new(at: SerialLocator) -> Self {
        Self {
            at,
            destuffed: RefCell::new(DestuffBuffer::new()),
            stuffed: RefCell::new(StuffBuffer::new()),
            kept: Cell::new(None),
        }
    }

    pub(crate) fn front(&self, held: &mut [u8], capacity: usize, consume: bool) -> Front {
        if let Some(kept) = self.kept.get() {
            return kept;
        }
        let Some(eop) = held.iter().position(|&byte| byte == SERIAL_EOP) else {
            // A buffer full with no end marker holds the front of a frame longer than the buffer:
            // the link reads it through if it carries a handshake message
            // (`crate::stream_link::StreamFraming::through`), and passes its bytes over
            // otherwise, the reading finding the next frame past the next end marker, as the
            // session core's reader does (`wz_session_core::serial_link::next_frame_in`).
            // The frame ends at a marker not yet read, which the next byte may be.
            return if held.len() >= capacity {
                Front::TooLong
            } else {
                Front::Partial {
                    need: held.len().saturating_add(1),
                }
            };
        };
        let used = eop.saturating_add(1);
        if !consume {
            return Front::Skip(used);
        }
        let mut destuffed = self.destuffed.borrow_mut();
        let front = match decode_frame_in(held.get(..eop).unwrap_or_default(), &mut destuffed) {
            // A frame is longer than the batch it carries, so the batch fits over its bytes.
            Ok((_header, payload)) if !payload.is_empty() => match held.get_mut(..payload.len()) {
                Some(at) => {
                    at.copy_from_slice(payload);
                    Front::Batch {
                        at: 0,
                        len: payload.len(),
                        used,
                    }
                }
                None => Front::Skip(used),
            },
            // A frame the line damaged is dropped, as zenoh-pico drops one whose CRC fails, and a
            // frame of no batch (a handshake's) is passed over.
            _ => Front::Skip(used),
        };
        if matches!(front, Front::Batch { .. }) {
            self.kept.set(Some(front));
        }
        front
    }

    pub(crate) fn passed(&self) {
        self.kept.set(None);
    }

    /// How many bytes `part`, the front of a frame the receive holds part of, lacks as far as the
    /// part tells: through the byte after the COBS block it holds part of, which is the next
    /// block's code byte, saying where that block ends, or the end marker, which ends the frame;
    /// so a read for them never passes the frame's end. `None` once the end marker is held, and
    /// for an empty part.
    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn rest(part: &[u8]) -> Option<usize> {
        let mut at = 0usize;
        loop {
            let code = *part.get(at)?;
            if code == SERIAL_EOP {
                return None;
            }
            // A code byte of `n` is followed by `n - 1` bytes of its block.
            let next = at.saturating_add(usize::from(code));
            if next >= part.len() {
                return Some(next.saturating_add(1).saturating_sub(part.len()));
            }
            at = next;
        }
    }

    /// The frame of `slot[start..end]` written over the slot from its first byte: where it lies,
    /// `None` when the batch is past the MTU or the slot has no room for its frame.
    pub(crate) fn seal(&self, slot: &mut [u8], start: usize, end: usize) -> Option<(usize, usize)> {
        let mut stuffed = self.stuffed.borrow_mut();
        stuff_frame(DATA_HEADER, slot.get(start..end)?, &mut stuffed).ok()?;
        let body = stuffed.as_slice();
        let to = body.len().checked_add(1)?;
        let (frame, eop) = slot.get_mut(..to)?.split_at_mut(body.len());
        frame.copy_from_slice(body);
        *eop.first_mut()? = SERIAL_EOP;
        Some((0, to))
    }

    /// A device's path names both ends, as upstream names a dialled serial link's; a pin pair has
    /// no name a locator row holds.
    pub(crate) fn link_ends(&self) -> Option<LinkEnds<'_>> {
        match self.at.address() {
            SerialAddress::Device(path) => Some(LinkEnds::named(LinkKind::Serial, path, path)),
            SerialAddress::Pins { .. } => None,
        }
    }

    /// The NICs a link over the line states it sits on, as upstream's serial link names them
    /// (`io/zenoh-links/zenoh-link-serial/src/unicast.rs`
    /// @ `match z_serial::get_available_port_names()`): its device's name, none for pins.
    /// Held to the build's bounds, which a stack lowers to the runtime's
    /// (`StreamFlow::hold_interfaces_to`); `None` for a device name past them.
    #[cfg(feature = "link-interfaces")]
    pub(crate) fn interfaces(&self) -> Option<wz_session_core::link::InterfaceNames> {
        wz_session_core::link::LinkSubject::serial_device_names(
            wz_session_core::link::InterfaceBounds::BUILD,
            match self.at.address() {
                SerialAddress::Device(path) => Some(path),
                SerialAddress::Pins { .. } => None,
            },
        )
    }

    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
    pub(crate) fn subject() -> &'static wz_session_core::link::LinkSubject {
        use wz_session_core::link::LinkSubject;
        static SERIAL: LinkSubject = LinkSubject {
            kind: Some(LinkKind::Serial),
            ..LinkSubject::UNKNOWN
        };
        &SERIAL
    }

    pub(crate) const fn mtu(slot_len: usize) -> usize {
        payload_bound(slot_len)
    }

    /// The most bytes the frame of a batch of `batch` bytes takes where it is sealed
    /// ([`Self::seal`]): the batch with its header, length and CRC, the COBS code bytes over
    /// them, and the EOP, as [`payload_bound`] counts them.
    pub(crate) const fn frame_room(batch: usize) -> usize {
        let raw = batch.saturating_add(7);
        raw.saturating_add(raw / 254).saturating_add(2)
    }

    pub(crate) const fn rx_capacity(rx_len: usize) -> usize {
        payload_bound(rx_len)
    }

    /// The least slot and receive buffer whose frame carries a batch of `batch` bytes, or of the
    /// serial MTU for a longer batch, which no frame carries: the least length [`payload_bound`]
    /// holds it in, whose code bytes grow with the length.
    pub(crate) const fn room_for(batch: usize) -> usize {
        let batch = if batch < SERIAL_MTU {
            batch
        } else {
            SERIAL_MTU
        };
        let mut room = batch.saturating_add(9);
        while payload_bound(room) < batch {
            room = room.saturating_add(1);
        }
        room
    }
}
