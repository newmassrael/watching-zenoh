// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one layout of a message written from its borrowed parts, and the three places it is
//! written to: a window of the record it is sent from, front to back; a closure, in turn, for
//! bytes that are no window of their own (a fragment's part of a message, a digest, a heap
//! vector); and nowhere, each byte counted.
//!
//! Every outbound message is written over a [`Layout`] and over nothing else, as zenoh-pico writes
//! each into one `_z_wbuf_t`: a writer is one compiled body for its count, its window and its
//! sink. Laid out over an output generic in its type, the writer is a copy for each
//! output; counted field by field, the count is a second statement of the layout that has to be
//! kept equal to it. Every store is one call out of line: a generated writer stores at every field
//! of every arm it can write, and a store inlined there cost more at each place than the call.

use sce_forge_runtime::codec::{CodecError, SceSink};

crate::thin_fn_mut! {
    /// What a layout in turn writes each store to: the store's bytes, after the ones before it.
    pub struct InTurn: FnMut(bytes: &[u8]) -> Result<(), CodecError>;
}

/// A message's bytes laid out front to back: into a window ([`Layout::window`]), into a sink in
/// turn ([`Layout::in_turn`]), or counted ([`Layout::count`]).
pub struct Layout<'w> {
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
    sink: Option<InTurn<'w>>,
    /// The first refusal of the sink: nothing is written to it after one.
    refused: Option<CodecError>,
}

impl<'w> Layout<'w> {
    /// A layout into `window`, from its front.
    pub fn window(window: &'w mut [u8]) -> Self {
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
    pub fn in_turn(sink: InTurn<'w>) -> Self {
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
    pub fn count() -> Self {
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
    pub fn left(&self) -> Option<usize> {
        (self.beyond == 0).then_some(self.rest.len())
    }

    /// How many bytes the window holds, or [`CodecError::BufferOverflow`] when a store found no
    /// room in it.
    pub fn stored(&self) -> Result<usize, CodecError> {
        if self.beyond == 0 {
            Ok(self.whole.wrapping_sub(self.rest.len()))
        } else {
            Err(CodecError::BufferOverflow)
        }
    }

    /// The bytes a count laid out, or a layout in turn.
    pub fn counted(&self) -> usize {
        self.beyond
    }

    /// What the sink in turn answered: its first refusal, or none.
    pub fn finish(self) -> Result<(), CodecError> {
        match self.refused {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// `value` next.
    #[inline(never)]
    pub fn byte(&mut self, value: u8) {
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
    pub fn bytes(&mut self, value: &[u8]) {
        let room = self.rest.len();
        match core::mem::take(&mut self.rest).split_at_mut_checked(value.len()) {
            Some((into, rest)) => {
                into.copy_from_slice(value);
                self.rest = rest;
            }
            None => (self.overflow)(self, value, room),
        }
    }

    /// The next `len` bytes of the window, for a writer that knows what its message takes and lays
    /// it in one run. `None` where the window holds fewer, which is left as it was, and where there
    /// is no window: the writer asks there whether its message is to be laid at all
    /// ([`Self::passes`]).
    #[cfg(all(feature = "storage-profile", feature = "codec-push", feature = "alloc"))]
    #[inline(always)]
    pub(crate) fn run(&mut self, len: usize) -> Option<&'w mut [u8]> {
        if len > self.rest.len() {
            return None;
        }
        let (run, rest) = core::mem::take(&mut self.rest).split_at_mut_checked(len)?;
        self.rest = rest;
        Some(run)
    }

    /// Whether a message of `len` bytes that found no run ([`Self::run`]) is answered with nothing
    /// laid: a count counts it, and the window too short for it counts it past its end and takes no
    /// store after it, as it does once the message's first store that does not fit is made.
    /// `false`, with nothing changed, for a sink, which takes the message's stores.
    ///
    /// A sender asks a batch it is filling for the room of each message, and a batch that is full
    /// refuses one for every batch it sends, so the refusal is part of a stream of long messages.
    #[inline(never)]
    pub(crate) fn passes(&mut self, len: usize) -> bool {
        let room = self.rest.len();
        debug_assert!(len > room, "a message the window holds is laid in its run");
        if self.sink.is_some() {
            return false;
        }
        self.rest = Default::default();
        self.count_past(len, room);
        true
    }

    /// `value` as the codec runtime writes a VLE, encoded by the codec crate's one encoder where it
    /// lies in the window. The room is asked for once, for the longest encoding: a window with
    /// less left takes the value as one store ([`Self::vle_apart`]).
    ///
    /// Out of line: a message writes several, and each inlined copy cost more than the call.
    #[inline(never)]
    pub fn vle(&mut self, value: u64) {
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
    pub fn zbuf(&mut self, bytes: &[u8]) {
        self.vle(len_of(bytes.len()));
        self.bytes(bytes);
    }

    /// `run` as its length and its slices, wherever they lie: a payload, an attachment, a
    /// schema of a reply, which a cache may keep across chunks.
    #[cfg(all(
        feature = "storage-profile",
        any(
            feature = "codec-response",
            all(feature = "codec-push", feature = "alloc")
        )
    ))]
    pub(crate) fn zbuf_run(&mut self, run: &crate::byte_run::RunRef<'_>) {
        self.vle(len_of(run.len()));
        run.each(crate::thin_call::OnBytes::new(&mut |slice| {
            self.bytes(slice)
        }));
    }

    /// The body of an extension that names an entity, after its length: the nibble of the zid's
    /// length, the zid and the numbers, a responder's entity id (`[eid]`) or a source's entity id
    /// and its message's number ([`Self::source`]): `[(zid_len - 1) << 4 | zid | VLE(number)...]`.
    /// The room is asked for once, for the longest body: a window with less left takes the body
    /// store by store ([`Self::identity_apart`]). The body is laid before its length: at most 27
    /// bytes, so that length is the one byte before it. The caller has checked that `zid` is 1 to
    /// 16 bytes.
    // Out of line where a source is written too: a replier's body and three messages' share it.
    #[cfg_attr(
        any(
            feature = "pubsub-source-info",
            feature = "query-source-info",
            feature = "reply-source-info"
        ),
        inline(never)
    )]
    pub fn identity(&mut self, zid: &[u8], numbers: &[u32]) {
        let Some(out) = self.rest.first_chunk_mut::<IDENTITY_ROOM>() else {
            return self.identity_apart(zid, numbers);
        };
        out[1] = zid_nibble(zid);
        let mut end: usize = 2;
        if let Some(into) = out.get_mut(end..end.saturating_add(zid.len())) {
            into.copy_from_slice(zid);
            end = end.saturating_add(zid.len());
        }
        for number in numbers {
            if let Some(into) = out.get_mut(end..).and_then(<[u8]>::first_chunk_mut) {
                end = end.saturating_add(wz_codecs::vle::encode_zint_out(into, u64::from(*number)));
            }
        }
        out[0] = (end as u8).wrapping_sub(1);
        self.rest = core::mem::take(&mut self.rest)
            .get_mut(end..)
            .unwrap_or_default();
    }

    /// [`Self::identity`] store by store, for a window with less left than the longest body: a body
    /// that does not fit it writes nothing of it there, as any store, and is counted whole.
    #[cold]
    #[inline(never)]
    fn identity_apart(&mut self, zid: &[u8], numbers: &[u32]) {
        let body = numbers
            .iter()
            .map(|number| wz_codecs::vle::zint_len(u64::from(*number)))
            .fold(zid.len().saturating_add(1), usize::saturating_add);
        let len = body.saturating_add(1);
        if len > self.rest.len() && self.passes(len) {
            return;
        }
        self.byte(body as u8);
        self.byte(zid_nibble(zid));
        self.bytes(zid);
        for number in numbers {
            self.vle(u64::from(*number));
        }
    }

    /// The body of a source-info extension, after its length: the one writer of it.
    #[cfg(feature = "storage-profile")]
    pub fn source(&mut self, source: &crate::source_info::SourceInfo) {
        self.identity(source.zid(), source.numbers());
    }

    /// One extension entry ([`Entry::put`]): the one body a handshake's chain is written by.
    // Its one writer is the handshake's (`handshake_encode`), built with the storage profile.
    #[cfg(all(
        feature = "storage-profile",
        any(feature = "codec-init-body", feature = "codec-open-body")
    ))]
    #[inline(never)]
    pub(crate) fn entry(&mut self, entry: Entry<'_>, more: bool) {
        let Ok(()) = entry.put(self, more);
    }

    /// A store that found no room in the window, which gave up the `dropped` bytes it had left:
    /// counted.
    #[cold]
    #[inline(never)]
    fn past(&mut self, value: &[u8], dropped: usize) {
        self.count_past(value.len(), dropped);
    }

    /// `len` bytes that found no room in the window, which gave up the `dropped` bytes it had left.
    // Out of line: a store past the window and a message passed whole count by this one body.
    #[cold]
    #[inline(never)]
    fn count_past(&mut self, len: usize, dropped: usize) {
        self.whole = self.whole.saturating_sub(dropped);
        self.beyond = self.beyond.saturating_add(len);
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
            self.refused = sink.call(value).err();
        }
    }
}

/// A message's or an extension's header, marked as followed by an extension where `more` of them
/// are left: the `Z` bit a writer sets from the count of the extensions it has still to write, as
/// zenoh-pico sets it from the extensions left of its list.
#[cfg(feature = "storage-profile")]
pub(crate) const fn chained(header: u8, more: usize) -> u8 {
    if more == 0 {
        header
    } else {
        header | EXT_FLAG_Z
    }
}

/// The `Z` bit of a header: an extension follows.
#[cfg(feature = "storage-profile")]
const EXT_FLAG_Z: u8 = 0x80;

/// One extension entry as [`Layout::entry`] writes it: the header the entry is held with, whose
/// encoding bits and `Z` bit the write states again, and the body. Its writers are a handshake's
/// chain (`handshake_encode`) and a multicast beacon's (`multicast_join`), each built with the
/// storage profile.
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        all(feature = "session-multicast", feature = "codec-join")
    )
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry<'e> {
    /// The id, the mandatory bit and whatever encoding and `Z` bits the entry was held with.
    pub(crate) header: u8,
    /// What follows the header.
    pub(crate) body: EntryBody<'e>,
}

/// The body of an extension entry, borrowed where it is held: a VLE, a ZBuf's bytes, or none.
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        all(feature = "session-multicast", feature = "codec-join")
    )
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

#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "codec-init-body",
        feature = "codec-open-body",
        all(feature = "session-multicast", feature = "codec-join")
    )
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

/// The room [`Layout::identity`] writes in: the length, the nibble, the longest zid and, for each of
/// two numbers, the room of the one encoder.
const IDENTITY_ROOM: usize = 2 + crate::session_zid::ZID_MAX + 2 * wz_codecs::vle::VLE_LEN;

/// The byte before a zid of 1 to 16 bytes in an identity's body: its length less one, in the high
/// nibble.
fn zid_nibble(zid: &[u8]) -> u8 {
    (zid.len() as u8).wrapping_sub(1).wrapping_shl(4)
}

/// A length as the VLE that writes it: of the control messages and a chain's entries, which the
/// storage profile builds, and of [`Layout::zbuf`] and `Layout::zbuf_run`, each under its own gate.
#[cfg(any(
    feature = "storage-profile",
    feature = "codec-response",
    feature = "request-query",
    all(feature = "codec-push", feature = "alloc"),
    feature = "codec-init-body",
    feature = "codec-open-body"
))]
pub(crate) fn len_of(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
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
        let mut turn = |bytes: &[u8]| sink.write_bytes(bytes);
        let mut out = Layout::in_turn(crate::tx_buf::InTurn::new(&mut turn));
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

    /// A run is the window's next bytes, and what follows goes after it. One the window has no room
    /// for is refused with the window as it was, a message passed as too long for it closes the
    /// window to every store after it, and a layout of no window gives no run: a count counts the
    /// message, and a sink is to be written it. Turned red by a run that hands the part that fits, by
    /// a passed message that leaves the window open to a shorter store, or by one a sink never sees.
    #[cfg(all(feature = "storage-profile", feature = "codec-push", feature = "alloc"))]
    #[test]
    fn a_run_is_the_windows_next_bytes_or_none_of_them() {
        let mut exact = [0u8; 4];
        let mut out = Layout::window(&mut exact);
        out.byte(0x11);
        out.run(2)
            .expect("two bytes")
            .copy_from_slice(&[0x22, 0x33]);
        out.byte(0x44);
        assert_eq!(out.stored(), Ok(4));
        assert_eq!(exact, [0x11, 0x22, 0x33, 0x44]);

        let mut small = [0u8; 2];
        let mut out = Layout::window(&mut small);
        assert!(out.run(3).is_none());
        assert_eq!(out.left(), Some(2), "a refused run takes nothing");
        assert!(out.passes(3));
        out.byte(0x11);
        assert_eq!(out.stored(), Err(CodecError::BufferOverflow));
        assert_eq!(small, [0; 2], "nothing after the refusal");

        let mut count = Layout::count();
        assert!(count.run(1).is_none());
        count.byte(0x11);
        assert!(count.passes(300));
        assert_eq!(count.counted(), 301);

        let mut stores = 0usize;
        let mut on = |_: &[u8]| {
            stores += 1;
            Ok(())
        };
        let mut turn = Layout::in_turn(crate::tx_buf::InTurn::new(&mut on));
        assert!(turn.run(1).is_none());
        assert!(!turn.passes(1), "a sink is written the message");
        assert_eq!(turn.counted(), 0);
        turn.byte(0x11);
        turn.finish().expect("the sink takes it");
        assert_eq!(stores, 1);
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
        let mut turn = |bytes: &[u8]| sink.write_bytes(bytes);
        let mut out = Layout::in_turn(crate::tx_buf::InTurn::new(&mut turn));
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
        let mut turn = |bytes: &[u8]| sink.write_bytes(bytes);
        let mut out = Layout::in_turn(crate::tx_buf::InTurn::new(&mut turn));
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

    /// An identity body is its length, the length nibble, the zid and the VLE of the entity, the
    /// length exactly the bytes after it. Turned red by a nibble that is not the zid's length less
    /// one, or a length counted short of the number's VLE.
    #[test]
    fn an_identity_body_is_its_length_its_nibble_its_zid_and_its_numbers() {
        let (responder, len) = each_way(|out| out.identity(&[0xa1, 0xa2, 0xa3], &[0x5150]));
        assert_eq!(
            responder[..len],
            [7, 0x20, 0xa1, 0xa2, 0xa3, 0xd0, 0xa2, 0x01]
        );
        let (responder, len) = each_way(|out| out.identity(&[7u8; 16], &[u32::MAX]));
        assert_eq!(len, 1 + 1 + 16 + 5);
        assert_eq!(responder[..2], [22, 0xf0]);
        assert_eq!(responder[18..len], [0xff, 0xff, 0xff, 0xff, 0x0f]);
        for eid in [0, 0x7f, 0x80, 0x3fff, 0x4000, u32::MAX] {
            let (body, len) = each_way(|out| out.identity(&[7], &[eid]));
            assert_eq!(usize::from(body[0]), len - 1, "{eid:#x}");
        }
    }

    /// A window with room for the longest identity takes the bytes the exact window takes, for a
    /// zid of each length and one number or two, with what lies behind the body left as it was and
    /// the next store right after it; one a byte short takes none of it. Turned red by an end
    /// counted without the second number, a length that counts itself, or a body laid store by store
    /// whose first bytes reach a window it does not fit.
    #[test]
    fn an_identity_is_the_same_bytes_in_a_long_window_and_in_the_exact_one() {
        let zid: [u8; 16] = core::array::from_fn(|at| at as u8 + 1);
        for zid in (1..=zid.len()).map(|len| &zid[..len]) {
            for numbers in [&[300][..], &[u32::MAX, 0], &[0, u32::MAX], &[7, 0x4000]] {
                let (exact, len) = each_way(|out| out.identity(zid, numbers));
                let mut long = [0xee; 64];
                let mut out = Layout::window(&mut long);
                out.identity(zid, numbers);
                out.byte(0x5a);
                assert_eq!(out.stored(), Ok(len + 1), "{zid:x?} {numbers:x?}");
                assert_eq!(long[..len], exact[..len], "{zid:x?} {numbers:x?}");
                assert_eq!(long[len], 0x5a, "{zid:x?} {numbers:x?}");
                assert!(long[len + 1..].iter().all(|byte| *byte == 0xee));
                let mut short = [0xee; 64];
                let mut out = Layout::window(&mut short[..len - 1]);
                out.identity(zid, numbers);
                assert_eq!(out.stored(), Err(CodecError::BufferOverflow));
                assert_eq!(short, [0xee; 64], "{zid:x?} {numbers:x?}");
            }
        }
    }

    /// An extension's header carries the `Z` bit exactly while another is left, and keeps its own
    /// bits. Turned red by a `chained` that marks the last extension or drops a bit of the header.
    #[cfg(feature = "storage-profile")]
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
