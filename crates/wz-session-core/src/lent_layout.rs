// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one layout of a message written from its borrowed parts, and the three places it is
//! written to: a window of a transmit buffer, front to back; the codec's sink, in turn, for a
//! buffer that hands out no window (the fragment window of `transport-fragmentation`, a count of
//! a transmit buffer); and nowhere, each byte counted.
//!
//! A writer that lays its message out once over [`Layout`] is one compiled body for its count, its
//! window and its sink. Laid out over an output generic in its type, the writer is a copy for each
//! output; counted field by field, the count is a second statement of the layout that has to be
//! kept equal to it. A store that finds its room in the window is a copy and nothing more; every
//! other store (past the window, into the sink, or counted) is one call out of line.

use sce_forge_runtime::codec::{CodecError, SceSink};
use wz_codecs::vle::zint_len as vle_len;

#[cfg(feature = "codec-response")]
use crate::ext_header::EXT_FLAG_Z;

/// A message's bytes laid out front to back: into a window ([`Layout::window`]), into a sink in
/// turn ([`Layout::in_turn`]), or counted ([`Layout::count`]).
pub(crate) struct Layout<'w> {
    /// What is left of the window: empty for a sink in turn and for a count.
    rest: &'w mut [u8],
    /// The bytes of the window the layout stores into or has stored into: its length, less what a
    /// store that did not fit left of it, which no store takes after it.
    whole: usize,
    /// The bytes of the stores that found no room in the window, which are every store of a sink
    /// in turn and of a count. Saturated: a count past `usize` is a window no buffer lends.
    beyond: usize,
    /// The sink a store past the window is written to, in turn.
    sink: Option<&'w mut dyn SceSink<Error = CodecError>>,
    /// The first refusal of the sink: nothing is written to it after one.
    refused: Option<CodecError>,
}

impl<'w> Layout<'w> {
    /// A layout into `window`, from its front.
    pub(crate) fn window(window: &'w mut [u8]) -> Self {
        Self {
            whole: window.len(),
            rest: window,
            beyond: 0,
            sink: None,
            refused: None,
        }
    }

    /// A layout written into `sink` in turn.
    pub(crate) fn in_turn(sink: &'w mut dyn SceSink<Error = CodecError>) -> Self {
        Self {
            rest: Default::default(),
            whole: 0,
            beyond: 0,
            sink: Some(sink),
            refused: None,
        }
    }

    /// A layout that writes nothing and counts each byte.
    pub(crate) fn count() -> Self {
        Self {
            rest: Default::default(),
            whole: 0,
            beyond: 0,
            sink: None,
            refused: None,
        }
    }

    /// The bytes of the window left unwritten, or `None` when a store found no room in it: a
    /// window of the measured length is filled when this is `Some(0)`.
    pub(crate) fn left(&self) -> Option<usize> {
        (self.beyond == 0).then_some(self.rest.len())
    }

    /// The bytes a count laid out.
    pub(crate) fn counted(&self) -> usize {
        self.beyond
    }

    /// What the sink in turn answered: its first refusal, or none.
    pub(crate) fn finish(self) -> Result<(), CodecError> {
        match self.refused {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// `value` next.
    pub(crate) fn byte(&mut self, value: u8) {
        match core::mem::take(&mut self.rest).split_first_mut() {
            Some((slot, rest)) => {
                *slot = value;
                self.rest = rest;
            }
            // Nothing of the window is left to give up.
            None => self.past(&[value], 0),
        }
    }

    /// `value`'s bytes next. A store that does not fit what is left of the window writes nothing
    /// of it there, and the window takes no store after it.
    pub(crate) fn bytes(&mut self, value: &[u8]) {
        let room = self.rest.len();
        match core::mem::take(&mut self.rest).split_at_mut_checked(value.len()) {
            Some((into, rest)) => {
                into.copy_from_slice(value);
                self.rest = rest;
            }
            None => self.past(value, room),
        }
    }

    /// `value` as the codec runtime writes a VLE: seven bits at a time with the continuation
    /// flag, and the ninth byte, when there is one, carrying its last eight bits whole. The loop
    /// runs to the length the value has, so it is not unrolled to the widest one at each call.
    ///
    /// Out of line: a message writes several, and each inlined copy of the loop cost more than
    /// the call.
    #[inline(never)]
    pub(crate) fn vle(&mut self, value: u64) {
        let mut rest = value;
        for _ in 1..vle_len(value) {
            self.byte((rest as u8 & 0x7F) | 0x80);
            rest = rest.wrapping_shr(7);
        }
        self.byte(rest as u8);
    }

    /// A ZBuf extension entry: `header` with the chain flag when `more` entries follow it, then
    /// `value`'s length and bytes. A reply's entries are these; a get's are laid out by the get's
    /// own walk of its body, whose bodies are not all one slice.
    #[cfg(feature = "codec-response")]
    pub(crate) fn zbuf_entry(&mut self, header: u8, more: bool, value: &[u8]) {
        self.byte(if more {
            header | EXT_FLAG_Z
        } else {
            header & !EXT_FLAG_Z
        });
        self.vle(value.len() as u64);
        self.bytes(value);
    }

    /// A store that found no room in the window, which gave up the `dropped` bytes it had left:
    /// counted, and written to the sink in turn when the layout has one and it has refused nothing
    /// yet.
    #[cold]
    #[inline(never)]
    fn past(&mut self, value: &[u8], dropped: usize) {
        self.whole = self.whole.saturating_sub(dropped);
        self.beyond = self.beyond.saturating_add(value.len());
        let Some(sink) = self.sink.as_mut() else {
            return;
        };
        if self.refused.is_none() {
            self.refused = sink.write_bytes(value).err();
        }
    }
}

/// A layout is a sink of the codec, so a part of a message a codec writer writes (the timestamp
/// stack a get carries) is laid out where the rest of it is. It refuses nothing: what a store
/// past a window or a sink's refusal means is the layout's to answer.
impl SceSink for Layout<'_> {
    type Error = core::convert::Infallible;

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), core::convert::Infallible> {
        self.bytes(bytes);
        Ok(())
    }

    fn write_u8(&mut self, b: u8) -> Result<(), core::convert::Infallible> {
        self.byte(b);
        Ok(())
    }

    /// The bytes laid out so far: those stored in the window and those past it.
    fn position(&self) -> usize {
        self.whole
            .saturating_sub(self.rest.len())
            .saturating_add(self.beyond)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sce_forge_runtime::codec::SliceSink;

    /// What `lay` lays out, in each of the three places: the bytes of a window of the counted
    /// length, the bytes a sink is written in turn, and the count, which is both lengths.
    fn each_way(lay: impl Fn(&mut Layout<'_>)) -> ([u8; 256], usize) {
        let mut count = Layout::count();
        lay(&mut count);
        let counted = count.counted();
        let mut windowed = [0u8; 256];
        let mut out = Layout::window(&mut windowed[..counted]);
        lay(&mut out);
        assert_eq!(out.left(), Some(0), "the window of the count is filled");
        let mut written = [0u8; 256];
        let mut sink = SliceSink::new(&mut written);
        let mut out = Layout::in_turn(&mut sink);
        lay(&mut out);
        out.finish().expect("the sink holds it");
        assert_eq!(sink.position(), counted, "the sink is written the count");
        assert_eq!(
            windowed, written,
            "the window and the sink hold the same bytes"
        );
        (written, counted)
    }

    /// A window filled to its last byte is the measure's; a store past its end, or a byte left
    /// over, is a wrong measure, which writes nothing past the window. Turned red by a store that
    /// writes the part of a slice that fits, or by a window that takes a store after a short one.
    #[test]
    fn a_window_the_measure_got_wrong_is_refused_and_not_overrun() {
        let mut exact = [0u8; 4];
        let mut out = Layout::window(&mut exact);
        out.byte(0x11);
        out.bytes(&[0x22, 0x33]);
        out.byte(0x44);
        assert_eq!(out.left(), Some(0));
        assert_eq!(exact, [0x11, 0x22, 0x33, 0x44]);

        let mut small = [0u8; 2];
        let mut out = Layout::window(&mut small);
        out.byte(0x11);
        out.bytes(&[0x22, 0x33]);
        out.byte(0x44);
        assert_eq!(out.left(), None, "a store past the end");
        assert_eq!(small, [0x11, 0x00], "nothing of a store that did not fit");

        let mut large = [0u8; 3];
        let mut out = Layout::window(&mut large);
        out.bytes(&[0x22, 0x33]);
        assert_eq!(out.left(), Some(1), "a byte left over");
    }

    /// A VLE is laid out as the codec runtime writes one, at each width it changes at and at the
    /// ninth byte that carries eight bits whole, and is counted as long. Turned red by a
    /// `Layout::vle` that stops short of the value's length or writes a tenth byte.
    #[test]
    fn a_vle_is_laid_out_as_the_codec_writes_it() {
        let mut compared = 0usize;
        for value in [
            0u64,
            0x7F,
            0x80,
            0x3FFF,
            0x4000,
            u64::from(u32::MAX),
            (1 << 56) - 1,
            1 << 56,
            u64::MAX,
        ] {
            let mut expected = [0u8; 16];
            let mut sink = SliceSink::new(&mut expected);
            sink.write_vle_u64(value).expect("room");
            let len = sink.position();
            let (written, counted) = each_way(|out| out.vle(value));
            assert_eq!(counted, len, "{value:#x}: the codec's length");
            assert_eq!(written[..len], expected[..len], "{value:#x}");
            assert_eq!(vle_len(value), len, "{value:#x}");
            compared += 1;
        }
        assert_eq!(compared, 9);
    }

    /// An entry is its header, with the chain flag only when another follows, then its value's
    /// length and bytes, alike in each place. Turned red by an entry that keeps the flag of the
    /// header it was handed on the last entry, or leaves it off one that is followed.
    #[cfg(feature = "codec-response")]
    #[test]
    fn an_entry_is_laid_out_with_its_chain_flag_and_its_length() {
        let (written, counted) = each_way(|out| {
            out.zbuf_entry(0x41, true, b"ab");
            out.zbuf_entry(0x41 | EXT_FLAG_Z, false, &[7u8; 130]);
        });
        assert_eq!(counted, 4 + 1 + 2 + 130);
        assert_eq!(written[..4], [0x41 | EXT_FLAG_Z, 2, b'a', b'b']);
        assert_eq!(written[4..7], [0x41, 0x82, 0x01]);
        assert!(written[7..counted].iter().all(|b| *b == 7));
    }

    /// A sink that refuses is answered with its first refusal and is written nothing after it,
    /// while the layout goes on counting. Turned red by a layout that hands the sink the stores
    /// after its refusal, or forgets the refusal.
    #[test]
    fn a_sink_in_turn_is_answered_with_its_first_refusal() {
        let mut room = [0u8; 3];
        let mut sink = SliceSink::new(&mut room);
        let mut out = Layout::in_turn(&mut sink);
        out.bytes(&[1, 2]);
        out.bytes(&[3, 4]);
        out.byte(5);
        assert_eq!(out.counted(), 5);
        assert_eq!(out.finish(), Err(CodecError::BufferOverflow));
        assert_eq!(sink.position(), 2, "nothing after the refusal");
        assert_eq!(room, [1, 2, 0]);
    }

    /// A codec writer laid out through the layout as a sink lands where the layout's own stores
    /// do, and the sink's position is the bytes laid out in each place, a window that went short
    /// counting only what it stored. Turned red by a position that counts the part of the window a
    /// short store gave up, or that leaves out the bytes past the window.
    #[test]
    fn a_codec_writer_lays_out_through_the_layout_as_its_sink() {
        let (written, counted) = each_way(|out| {
            out.byte(0x01);
            let Ok(()) = out.write_vle_u64(300);
            let Ok(()) = out.write_bytes(b"xyz");
            assert_eq!(out.position(), 1 + 2 + 3, "laid so far");
        });
        assert_eq!(counted, 6);
        assert_eq!(written[..6], [0x01, 0xac, 0x02, b'x', b'y', b'z']);

        let mut small = [0u8; 4];
        let mut out = Layout::window(&mut small);
        out.byte(0x01);
        out.bytes(&[2, 3, 4, 5]);
        assert_eq!(
            out.position(),
            1 + 4,
            "the stored byte and the store past the window"
        );
        assert_eq!(out.left(), None);
    }

    /// A count past `usize` saturates, so it asks for a window no buffer lends.
    #[test]
    fn a_count_past_usize_saturates() {
        let mut out = Layout::count();
        out.beyond = usize::MAX - 1;
        out.bytes(&[1, 2, 3]);
        assert_eq!(out.counted(), usize::MAX);
        assert_eq!(out.left(), None);
    }
}
