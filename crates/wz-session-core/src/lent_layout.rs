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
//! kept equal to it. Every store is one call out of line: a generated writer stores at every field
//! of every arm it can write, and a store inlined there cost more at each place than the call.

use sce_forge_runtime::codec::{CodecError, SceSink};

use crate::tx_buf::{TxBuf, TxSink};

/// A message's bytes laid out front to back: into a window ([`Layout::window`]), into a sink in
/// turn ([`Layout::in_turn`]), or counted ([`Layout::count`]).
pub(crate) struct Layout<'w> {
    /// What is left of the window: empty for a sink in turn and for a count.
    rest: &'w mut [u8],
    /// What a store that finds no room in the window does: counted (`Layout::past`), or counted
    /// and written to the sink in turn (`Layout::past_into_sink`). Named by the layout and not
    /// chosen in one body, so the code of an image that writes no sink in turn holds no call of
    /// one: the sink's function is linked only where a layout in turn is made.
    overflow: fn(&mut Layout<'w>, &[u8], usize),
    /// The bytes of the window the layout stores into or has stored into: its length, less what a
    /// store that did not fit left of it, which no store takes after it.
    whole: usize,
    /// The bytes of the stores that found no room in the window, which are every store of a sink
    /// in turn and of a count. Saturated: a count past `usize` is a window no buffer lends.
    beyond: usize,
    /// The sink a store past the window is written to, in turn.
    sink: Option<&'w mut dyn InTurnSink>,
    /// The first refusal of the sink: nothing is written to it after one.
    refused: Option<CodecError>,
}

impl<'w> Layout<'w> {
    /// A layout into `window`, from its front.
    pub(crate) fn window(window: &'w mut [u8]) -> Self {
        Self {
            whole: window.len(),
            rest: window,
            overflow: Self::past,
            beyond: 0,
            sink: None,
            refused: None,
        }
    }

    /// A layout written into `sink` in turn.
    pub(crate) fn in_turn(sink: &'w mut dyn InTurnSink) -> Self {
        Self {
            rest: Default::default(),
            overflow: Self::past_into_sink,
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
            overflow: Self::past,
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
    #[inline(never)]
    pub(crate) fn byte(&mut self, value: u8) {
        match core::mem::take(&mut self.rest).split_first_mut() {
            Some((slot, rest)) => {
                *slot = value;
                self.rest = rest;
            }
            // Nothing of the window is left to give up.
            None => (self.overflow)(self, &[value], 0),
        }
    }

    /// `value`'s bytes next. A store that does not fit what is left of the window writes nothing
    /// of it there, and the window takes no store after it.
    #[inline(never)]
    pub(crate) fn bytes(&mut self, value: &[u8]) {
        let room = self.rest.len();
        match core::mem::take(&mut self.rest).split_at_mut_checked(value.len()) {
            Some((into, rest)) => {
                into.copy_from_slice(value);
                self.rest = rest;
            }
            None => (self.overflow)(self, value, room),
        }
    }

    /// `value` as the codec runtime writes a VLE, encoded by the codec crate's one encoder where it
    /// lies in the window. The room is asked for once, for the longest encoding: a window with
    /// less left takes the value as one store ([`Self::vle_apart`]).
    ///
    /// Out of line: a message writes several, and each inlined copy cost more than the call.
    #[inline(never)]
    pub(crate) fn vle(&mut self, value: u64) {
        let Some(out) = self.rest.first_chunk_mut() else {
            return self.vle_apart(value);
        };
        let len = wz_codecs::vle::encode_zint_out(out, value);
        self.rest = core::mem::take(&mut self.rest)
            .get_mut(len..)
            .unwrap_or_default();
    }

    /// `value` encoded apart and stored as one store ([`Self::bytes`]): a VLE that does not fit
    /// what is left of the window writes nothing of it there, as any store, and is counted whole.
    #[cold]
    #[inline(never)]
    fn vle_apart(&mut self, value: u64) {
        let mut out = [0u8; wz_codecs::vle::VLE_LEN];
        let len = wz_codecs::vle::encode_zint_out(&mut out, value);
        self.bytes(out.get(..len).unwrap_or(&out));
    }

    /// `bytes` as their length and the bytes: a ZBuf body, a key's suffix, a schema.
    #[cfg(any(
        feature = "codec-response",
        feature = "request-query",
        all(feature = "codec-push", feature = "alloc"),
        feature = "codec-init-body",
        feature = "codec-open-body"
    ))]
    pub(crate) fn zbuf(&mut self, bytes: &[u8]) {
        self.vle(len_of(bytes.len()));
        self.bytes(bytes);
    }

    /// `run` as its length and its slices, wherever they lie: a payload, an attachment, a
    /// schema of a reply, which a cache may keep across chunks.
    #[cfg(any(
        feature = "codec-response",
        all(feature = "codec-push", feature = "alloc")
    ))]
    pub(crate) fn zbuf_run(&mut self, run: &crate::byte_run::RunRef<'_>) {
        self.vle(len_of(run.len()));
        run.each(&mut |slice| self.bytes(slice));
    }

    /// One extension entry ([`Entry::put`]): the one body a handshake's chain is written by.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    #[inline(never)]
    pub(crate) fn entry(&mut self, entry: Entry<'_>, more: bool) {
        let Ok(()) = entry.put(self, more);
    }

    /// A store that found no room in the window, which gave up the `dropped` bytes it had left:
    /// counted.
    #[cold]
    #[inline(never)]
    fn past(&mut self, value: &[u8], dropped: usize) {
        self.whole = self.whole.saturating_sub(dropped);
        self.beyond = self.beyond.saturating_add(value.len());
    }

    /// [`Self::past`] for a layout in turn: counted, and written to its sink while the sink has
    /// refused nothing.
    #[cold]
    #[inline(never)]
    fn past_into_sink(&mut self, value: &[u8], dropped: usize) {
        self.past(value, dropped);
        let Some(sink) = self.sink.as_mut() else {
            return;
        };
        if self.refused.is_none() {
            self.refused = sink.put(value).err();
        }
    }
}

/// A message's or an extension's header, marked as followed by an extension where `more` of them
/// are left: the `Z` bit a writer sets from the count of the extensions it has still to write, as
/// zenoh-pico sets it from the extensions left of its list.
pub(crate) const fn chained(header: u8, more: usize) -> u8 {
    if more == 0 {
        header
    } else {
        header | EXT_FLAG_Z
    }
}

/// The `Z` bit of a header: an extension follows.
const EXT_FLAG_Z: u8 = 0x80;

/// One extension entry as [`Layout::entry`] writes it: the header the entry is held with, whose
/// encoding bits and `Z` bit the write states again, and the body.
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-join"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry<'e> {
    /// The id, the mandatory bit and whatever encoding and `Z` bits the entry was held with.
    pub(crate) header: u8,
    /// What follows the header.
    pub(crate) body: EntryBody<'e>,
}

/// The body of an extension entry, borrowed where it is held: a VLE, a ZBuf's bytes, or none.
#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-join"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryBody<'e> {
    /// A VLE.
    Zint(u64),
    /// The bytes, after their length.
    Zbuf(&'e [u8]),
    /// No body, with the encoding bits the entry states: 0 for a unit, or an encoding the
    /// protocol names no body for, written as the codec writes it. Only a held chain carries one.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    Bare(u8),
}

#[cfg(any(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-join"
))]
impl<'e> Entry<'e> {
    /// The entry written into `w`: its header, with the encoding its body is written in and the
    /// `Z` bit set where `more` says another entry follows, then the body. A transport message's
    /// chain is written entry by entry from where its entries are held, as zenoh-pico writes each
    /// from its field (`_z_msg_ext_encode`), and no list of the codec's entries is made to be
    /// walked.
    pub(crate) fn put<K: SceSink>(self, w: &mut K, more: bool) -> Result<(), K::Error> {
        use crate::ext_header::{EXT_ENC_MASK, EXT_FLAG_Z};
        let encoding = match self.body {
            EntryBody::Zint(_) => 1,
            EntryBody::Zbuf(_) => 2,
            #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
            EntryBody::Bare(tag) => tag,
        };
        let flags = (encoding << 5) & EXT_ENC_MASK | if more { EXT_FLAG_Z } else { 0 };
        w.write_u8(self.header & !(EXT_ENC_MASK | EXT_FLAG_Z) | flags)?;
        match self.body {
            EntryBody::Zint(value) => w.write_vle_u64(value),
            EntryBody::Zbuf(bytes) => {
                w.write_vle_u64(len_of(bytes.len()))?;
                w.write_bytes(bytes)
            }
            #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
            EntryBody::Bare(_) => Ok(()),
        }
    }

    /// `entry`, a held chain's, with its body borrowed from it.
    #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
    pub(crate) fn of(entry: &'e crate::transport_profile::ExtEntryOwned) -> Self {
        use crate::transport_profile::ExtEntryOwnedVariant as Body;
        Self {
            header: entry.header,
            body: match &entry.body {
                Body::CodecZenohExtUnit(_) => EntryBody::Bare(0),
                Body::CodecZenohExtZint(z) => EntryBody::Zint(z.value),
                Body::CodecZenohExtZbuf(z) => {
                    EntryBody::Zbuf(z.value.as_bytes().into_inner().as_slice())
                }
                Body::Default { tag, .. } => EntryBody::Bare(tag.get()),
            },
        }
    }
}

/// A length as the VLE that writes it.
pub(crate) fn len_of(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

/// What a layout in turn writes each store past its window to: the store's bytes, after the ones
/// before it. A layout holds its sink as this and not as the codec's `dyn SceSink`: a table of
/// that trait holds every method of the codec's sink, its fixed-width and QUIC writes included,
/// for each buffer type made one, where a layout in turn hands its sink bytes alone.
pub(crate) trait InTurnSink {
    /// `bytes` after what the sink holds, or the sink's refusal.
    fn put(&mut self, bytes: &[u8]) -> Result<(), CodecError>;
}

impl<S: SceSink<Error = CodecError> + ?Sized> InTurnSink for S {
    fn put(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.write_bytes(bytes)
    }
}

/// The message `lay` lays out, stored into the transmit sink `sink`: into the whole room of a buffer
/// with an end (a slot) in one pass, with no count first; into a window of the counted length of a
/// buffer without one; and, for a buffer that hands out no window, in turn when `windowless` says
/// the build writes such a buffer (the fragment window), refused with `BufferOverflow` otherwise.
///
/// The one store of every laid-out message, so no writer states the three places itself. `lay`'s
/// refusal is the store's; a message refused, or one that does not fit, keeps nothing in the sink.
///
/// Out of line: inlined, each sender's closure that writes a get, a reply or a publication held
/// a copy of it, where a call is a few bytes and `lay` is reached through its reference anyway.
#[inline(never)]
pub(crate) fn store_tx<B: TxBuf<Error = CodecError>>(
    sink: &mut TxSink<'_, B>,
    windowless: bool,
    lay: &dyn Fn(&mut Layout<'_>) -> Result<(), CodecError>,
) -> Result<(), CodecError> {
    let at = sink.position();
    if let Some(room) = sink.reserve_rest() {
        let total = room.len();
        let mut out = Layout::window(room);
        let laid = lay(&mut out);
        let written = out
            .left()
            .map(|left| total.wrapping_sub(left))
            .filter(|_| laid.is_ok());
        sink.rewind_to(at.saturating_add(written.unwrap_or(0)));
        laid?;
        return written.map(|_| ()).ok_or(CodecError::BufferOverflow);
    }
    let mut count = Layout::count();
    lay(&mut count)?;
    match sink.reserve(count.counted())? {
        Some(window) => {
            let mut out = Layout::window(window);
            lay(&mut out)?;
            if out.left() == Some(0) {
                Ok(())
            } else {
                Err(CodecError::BufferOverflow)
            }
        }
        None if windowless => {
            let mut out = Layout::in_turn(sink);
            lay(&mut out)?;
            out.finish()
        }
        None => Err(CodecError::BufferOverflow),
    }
}

/// The bytes of an identity extension's body at its longest: the length nibble, a 16-byte zid,
/// and two VLE `u32`s of five bytes (a responder carries only the first).
#[cfg(any(
    feature = "codec-response",
    feature = "request-query",
    all(
        feature = "codec-push",
        feature = "alloc",
        feature = "pubsub-source-info"
    )
))]
const IDENTITY_EXT_BODY_BYTES: usize = 1 + 16 + 5 + 5;

/// The body of an identity extension (`[(zid_len - 1) << 4 | zid | VLE(eid) | VLE(sn)?]`): a
/// reply's responder and source info, and a publication's source info, laid out in an array of
/// the writer's, whose bytes the codec's extension writer then writes as the entry's value.
#[cfg(any(
    feature = "codec-response",
    feature = "request-query",
    all(
        feature = "codec-push",
        feature = "alloc",
        feature = "pubsub-source-info"
    )
))]
#[derive(Clone)]
pub(crate) struct IdentityBody {
    bytes: [u8; IDENTITY_EXT_BODY_BYTES],
    len: u8,
}

#[cfg(any(
    feature = "codec-response",
    feature = "request-query",
    all(
        feature = "codec-push",
        feature = "alloc",
        feature = "pubsub-source-info"
    )
))]
impl IdentityBody {
    /// No body: a reply that names no responder or no source.
    #[cfg(feature = "codec-response")]
    pub(crate) const NONE: Self = Self {
        bytes: [0; IDENTITY_EXT_BODY_BYTES],
        len: 0,
    };

    /// The body for `zid`, `eid` and (for a source info) `sn`. The caller has checked that
    /// `zid` is 1 to 16 bytes, so the array holds the whole body; one that did not would be
    /// refused as `BufferOverflow`, not cut.
    ///
    /// Out of line: a reply makes two (its responder and its source info), a publication and a
    /// get one each, and each inlined copy of the array and its layout cost more than the call.
    #[inline(never)]
    pub(crate) fn new(zid: &[u8], eid: u32, sn: Option<u32>) -> Result<Self, CodecError> {
        let mut bytes = [0u8; IDENTITY_EXT_BODY_BYTES];
        let mut out = Layout::window(&mut bytes);
        out.byte((zid.len() as u8).wrapping_sub(1).wrapping_shl(4));
        out.bytes(zid);
        out.vle(u64::from(eid));
        if let Some(sn) = sn {
            out.vle(u64::from(sn));
        }
        let left = out.left().ok_or(CodecError::BufferOverflow)?;
        // What is left is a part of the array, so the length laid out is at most its 27 bytes.
        let len = u8::try_from(IDENTITY_EXT_BODY_BYTES.wrapping_sub(left))
            .map_err(|_| CodecError::BufferOverflow)?;
        Ok(Self { bytes, len })
    }

    /// The body's bytes, as the extension's value.
    pub(crate) fn value(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or_default()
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

    /// The layout's one VLE ([`Layout::vle`]): a value of `max_bits` or fewer runs out of bits
    /// before the ninth byte at every width under 64, so the 64-bit form writes every width's bytes.
    fn write_vle_inner(
        &mut self,
        value: u64,
        _max_bits: u32,
    ) -> Result<(), core::convert::Infallible> {
        self.vle(value);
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
    use wz_codecs::vle::zint_len as vle_len;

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
            // With room for the longest, at it and one byte short of it: encoded in the window,
            // and stored as one store.
            for room in [8usize, 9, 16] {
                let mut storage = [0xEEu8; 16];
                let mut out = Layout::window(&mut storage[..room]);
                out.vle(value);
                assert_eq!(out.left(), room.checked_sub(len), "{value:#x} in {room}");
                let kept = if len > room { 0 } else { len };
                assert_eq!(storage[..kept], expected[..kept], "{value:#x} in {room}");
                assert!(
                    storage[kept..].iter().all(|byte| *byte == 0xEE),
                    "{value:#x} in {room}: nothing written past it"
                );
            }
            compared += 1;
        }
        assert_eq!(compared, 9);
    }

    /// A VLE a codec writer writes through the layout at each width is laid out as the codec
    /// writes it at that width, in each of the three places; and one that finds no room, in a
    /// window or in a sink in turn, counts as laid whole and leaves the layout refused. Turned red
    /// by a width form of the layout's sink that encodes apart, or by a VLE past the window
    /// counted short of its length.
    #[test]
    fn a_vle_at_each_width_is_laid_out_as_the_codec_writes_it() {
        let mut compared = 0usize;
        for (width, value) in [
            (16u32, 0x80u64),
            (16, 0xFFFF),
            (32, 0x0FFF_FFFF),
            (32, 0xFFFF_FFFF),
            (64, 1 << 56),
            (64, u64::MAX),
        ] {
            let mut expected = [0u8; 16];
            let mut codec = SliceSink::new(&mut expected);
            codec.write_vle_inner(value, width).expect("room");
            let len = codec.position();
            let (written, counted) = each_way(|out| {
                let Ok(()) = out.write_vle_inner(value, width);
            });
            assert_eq!(
                counted, len,
                "{value:#x} at {width} bits: the codec's length"
            );
            assert_eq!(
                written[..len],
                expected[..len],
                "{value:#x} at {width} bits"
            );
            compared += 1;
        }
        assert_eq!(compared, 6);

        let mut short = [0u8; 2];
        let mut out = Layout::window(&mut short);
        out.vle(0x1000_0005);
        assert_eq!(out.left(), None, "a VLE past the window");
        assert_eq!(out.position(), 5, "counted whole");

        let mut room = [0u8; 2];
        let mut sink = SliceSink::new(&mut room);
        let mut out = Layout::in_turn(&mut sink);
        out.vle(0x1000_0005);
        assert_eq!(out.counted(), 5, "counted whole");
        assert_eq!(out.finish(), Err(CodecError::BufferOverflow));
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

    /// A buffer of fixed storage that hands out no window: every store is an append.
    struct NoWindow {
        storage: [u8; 16],
        len: usize,
    }

    impl TxBuf for NoWindow {
        type Error = CodecError;

        fn len(&self) -> usize {
            self.len
        }

        fn as_slice(&self) -> &[u8] {
            self.storage.get(..self.len).unwrap_or_default()
        }

        fn truncate(&mut self, len: usize) {
            self.len = self.len.min(len);
        }

        fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
            let end = self.len.wrapping_add(bytes.len());
            let into = self
                .storage
                .get_mut(self.len..end)
                .ok_or(CodecError::BufferOverflow)?;
            into.copy_from_slice(bytes);
            self.len = end;
            Ok(())
        }
    }

    /// A buffer that hands out a window of the length asked and no more: a slot of a buffer with
    /// no end of its own.
    struct Held(NoWindow);

    impl TxBuf for Held {
        type Error = CodecError;

        fn len(&self) -> usize {
            self.0.len
        }

        fn as_slice(&self) -> &[u8] {
            self.0.as_slice()
        }

        fn truncate(&mut self, len: usize) {
            self.0.truncate(len);
        }

        fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
            self.0.append(bytes)
        }

        fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, CodecError> {
            let end = self.0.len.wrapping_add(n);
            let window = self
                .0
                .storage
                .get_mut(self.0.len..end)
                .ok_or(CodecError::BufferOverflow)?;
            self.0.len = end;
            Ok(Some(window))
        }
    }

    const LAID: [u8; 6] = [0xAA, 1, 2, 3, 0xAC, 0x02];

    fn lay(out: &mut Layout<'_>) -> Result<(), CodecError> {
        out.byte(0xAA);
        out.bytes(&[1, 2, 3]);
        out.vle(300);
        Ok(())
    }

    fn refuse(out: &mut Layout<'_>) -> Result<(), CodecError> {
        out.byte(0xAA);
        Err(CodecError::LengthOutOfRange)
    }

    /// A laid-out message lands whole in the place each buffer offers: the whole room of a slot
    /// (given back past the message), a window of the counted length, or appends where a build
    /// writes a buffer with no window, and is refused, nothing kept, where it does not fit, where
    /// the build writes no such buffer, or where its layout refuses it. Turned red by a store that
    /// keeps the room a slot handed out (`rewind_to`), keeps the bytes of a refused message, writes a
    /// windowless buffer the build says it does not write, or counts a window it then overruns.
    #[test]
    fn a_laid_out_message_is_stored_in_each_place_a_buffer_offers() {
        let mut storage = [0u8; 16];
        let mut slot = crate::tx_buf::SliceTxBuf::new(&mut storage);
        store_tx(&mut TxSink::over(&mut slot), false, &lay).expect("the room holds it");
        assert_eq!(slot.as_slice(), LAID, "the slot keeps the message alone");

        let mut short = [0u8; 3];
        let mut slot = crate::tx_buf::SliceTxBuf::new(&mut short);
        assert_eq!(
            store_tx(&mut TxSink::over(&mut slot), false, &lay),
            Err(CodecError::BufferOverflow)
        );
        assert_eq!(slot.len(), 0, "nothing of a message that does not fit");

        let mut storage = [0u8; 16];
        let mut slot = crate::tx_buf::SliceTxBuf::new(&mut storage);
        assert_eq!(
            store_tx(&mut TxSink::over(&mut slot), false, &refuse),
            Err(CodecError::LengthOutOfRange)
        );
        assert_eq!(slot.len(), 0, "nothing of a refused message");

        let mut held = Held(NoWindow {
            storage: [0; 16],
            len: 0,
        });
        store_tx(&mut TxSink::over(&mut held), false, &lay).expect("the window holds it");
        assert_eq!(held.as_slice(), LAID, "a window of the counted length");

        let mut windowless = NoWindow {
            storage: [0; 16],
            len: 0,
        };
        store_tx(&mut TxSink::over(&mut windowless), true, &lay).expect("appended");
        assert_eq!(windowless.as_slice(), LAID, "appended in turn");

        let mut refused = NoWindow {
            storage: [0; 16],
            len: 0,
        };
        assert_eq!(
            store_tx(&mut TxSink::over(&mut refused), false, &lay),
            Err(CodecError::BufferOverflow)
        );
        assert_eq!(refused.len(), 0, "a build that writes no windowless buffer");
    }

    /// A generated writer's VLE of each width is laid out as the codec's own sink writes it, so a
    /// message written over the layout is the codec's bytes. Turned red by a `write_vle_inner` that
    /// lays out a value other than the one handed, or stops short of its length.
    #[test]
    fn a_vle_of_each_width_is_laid_out_as_the_codecs_sink_writes_it() {
        let mut compared = 0usize;
        for value in [
            0u64,
            0x7F,
            0x80,
            0x3FFF,
            0x4000,
            0xFFFF,
            u64::from(u32::MAX),
        ] {
            let mut expected = [0u8; 32];
            let mut sink = SliceSink::new(&mut expected);
            if let Ok(narrow) = u16::try_from(value) {
                sink.write_vle_u16(narrow).expect("room");
            }
            if let Ok(word) = u32::try_from(value) {
                sink.write_vle_u32(word).expect("room");
            }
            sink.write_vle_u64(value).expect("room");
            let len = sink.position();
            let (written, counted) = each_way(|out| {
                if let Ok(narrow) = u16::try_from(value) {
                    let Ok(()) = out.write_vle_u16(narrow);
                }
                if let Ok(word) = u32::try_from(value) {
                    let Ok(()) = out.write_vle_u32(word);
                }
                let Ok(()) = out.write_vle_u64(value);
            });
            assert_eq!(counted, len, "{value:#x}: the codec's length");
            assert_eq!(written[..len], expected[..len], "{value:#x}");
            compared += 1;
        }
        assert_eq!(compared, 7);
    }

    /// An identity body is the length nibble, the zid and the VLEs of the entity and the sequence
    /// number, the last only when it is given. Turned red by a nibble that is not the zid's length
    /// less one, or a body that writes the sequence number of a responder.
    #[cfg(any(
        feature = "codec-response",
        feature = "request-query",
        all(
            feature = "codec-push",
            feature = "alloc",
            feature = "pubsub-source-info"
        )
    ))]
    #[test]
    fn an_identity_body_is_its_nibble_its_zid_and_its_numbers() {
        let source = IdentityBody::new(&[0xa1, 0xa2, 0xa3], 0x5150, Some(9001)).expect("fits");
        assert_eq!(
            source.value(),
            [0x20, 0xa1, 0xa2, 0xa3, 0xd0, 0xa2, 0x01, 0xa9, 0x46]
        );
        let responder = IdentityBody::new(&[7u8; 16], u32::MAX, None).expect("fits");
        assert_eq!(responder.value().len(), 1 + 16 + 5);
        assert_eq!(responder.value()[0], 0xf0);
        assert_eq!(responder.value()[17..], [0xff, 0xff, 0xff, 0xff, 0x0f]);
    }

    /// An extension's header carries the `Z` bit exactly while another is left, and keeps its own
    /// bits. Turned red by a `chained` that marks the last extension or drops a bit of the header.
    #[cfg(any(
        feature = "codec-response",
        feature = "request-query",
        feature = "codec-declare",
        all(feature = "codec-push", feature = "alloc")
    ))]
    #[test]
    fn an_extension_is_chained_while_another_is_left() {
        assert_eq!(chained(0x51, 0), 0x51);
        assert_eq!(chained(0x51, 1), 0xd1);
        assert_eq!(chained(0x51, 2), 0xd1);
        assert_eq!(chained(0xd1, 0), 0xd1, "a bit the header holds is its own");
    }

    /// A ZBuf is its length and its bytes, counted as it is written. Turned red by a length that is
    /// not the bytes', or bytes left out.
    #[cfg(any(
        feature = "codec-response",
        feature = "request-query",
        all(feature = "codec-push", feature = "alloc")
    ))]
    #[test]
    fn a_zbuf_is_its_length_then_its_bytes() {
        let mut room = [0u8; 8];
        let mut out = Layout::window(&mut room);
        out.zbuf(b"abc");
        assert_eq!(out.left(), Some(4));
        assert_eq!(room[..4], [3, b'a', b'b', b'c']);
        let mut count = Layout::count();
        count.zbuf(&[0u8; 200]);
        assert_eq!(count.counted(), 202, "a length past 127 takes two bytes");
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
