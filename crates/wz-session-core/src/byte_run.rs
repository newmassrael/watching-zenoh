// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A byte string read where it lies: what a reply's payload, its attachment and its encoding's
//! schema are as a responder hands them on ([`crate::query_sink::AnswerParts`]) and as a get of
//! this session is handed them ([`crate::reply_sink::ReplyRef`]). A sample kept as a chain of fixed
//! chunks is answered out of its chunks, so nothing is copied together on its way to the wire or
//! to a local get.
//!
//! A run is one form: the bytes in the slice it starts in and the rest of them past it, along a
//! chain of chunks or as a walker of them hands them (a payload of several pieces a program
//! puts), as a buffer of zenoh is a list of slices and one of zenoh-pico an array of them. A byte
//! string in one slice is the run whose rest is empty, so every reader reads both through one
//! body. A run holds a word for its rest only where something lends it one: a put's and a
//! sample's run ([`RunRef`]) where a payload may be of several pieces or lie along a cache's
//! chain, a reply's ([`ReplyRun`]) only where it may lie along a cache's chain. Elsewhere the run
//! is its slice, and no reader of it holds a body for a rest none is lent.

#[cfg(feature = "advanced-cache")]
use wz_heap::chunks::{ChunkId, ChunkSpan, LINK_BYTES};

use sce_forge_runtime::table::RunWalk;

/// The words a put's or a sample's run holds its rest in: one where it can lie past its first
/// slice, along a chain of chunks (`advanced-cache`) or across the pieces of a payload of more
/// than one ([`crate::caps::PAYLOAD_CHAIN_PIECES`]); none where it cannot.
pub const PUT_REST: usize =
    if cfg!(feature = "advanced-cache") || crate::caps::PAYLOAD_CHAIN_PIECES > 1 {
        1
    } else {
        0
    };

/// The words a reply's run holds its rest in: one where it can lie along a chain of chunks
/// (`advanced-cache`), the one lender of a reply in pieces; none elsewhere.
pub const REPLY_REST: usize = if cfg!(feature = "advanced-cache") {
    1
} else {
    0
};

/// A byte string lent for `'a`: its bytes in the slice it starts in and, where it lies past it,
/// the rest of them, along a chain of chunks as a `ChainRun` lends it or as a walker hands them
/// ([`Self::along`]). `R` is the words its rest is held in, one or none, by the run's role: a
/// put's and a sample's ([`RunRef`]) or a reply's ([`ReplyRun`]).
#[derive(Clone, Copy)]
pub struct Run<'a, const R: usize> {
    first: &'a [u8],
    // One code shape in every build: the array's length is what decides whether a rest is held.
    rest: [Option<&'a Rest<'a>>; R],
}

/// The run of a put's and a sample's byte string: a rest where a payload may be of several
/// pieces or lie along a cache's chain.
pub type RunRef<'a> = Run<'a, PUT_REST>;

/// The run of a reply's byte string: a rest only where a cache's chain may lend one.
pub type ReplyRun<'a> = Run<'a, REPLY_REST>;

/// A byte string kept along a chain of chunks, located once ([`Self::of`]): what a reader of a
/// record kept in chunks holds while it lends the record's runs ([`Self::run`]), so a run lent is
/// a slice and a reference whichever way it lies.
#[cfg(feature = "advanced-cache")]
#[derive(Clone, Copy)]
pub struct ChainRun<'t> {
    first: &'t [u8],
    rest: Rest<'t>,
}

/// The bytes of a run past its first slice, `len` of them: along a chain of chunks, each chunk's
/// past its link, or as a walker of them hands them ([`Self::walked`]).
#[derive(Clone, Copy)]
pub struct Rest<'t> {
    of: RestOf<'t>,
    len: usize,
}

/// Where the bytes of a [`Rest`] lie.
#[derive(Clone, Copy)]
enum RestOf<'t> {
    /// Along the chain from `next`.
    #[cfg(feature = "advanced-cache")]
    Chain {
        chunks: ChunkSpan<'t>,
        next: Option<ChunkId>,
    },
    /// In the slices the walker hands, in order.
    Walked(&'t dyn RunWalk),
}

impl<'t> Rest<'t> {
    /// The slices `walk` hands, as the bytes of a run past its first slice: its length read
    /// once, here, as a codec's run reads it (`FrameRun::walked`).
    pub fn walked(walk: &'t dyn RunWalk) -> Self {
        Self {
            of: RestOf::Walked(walk),
            len: walk.len(),
        }
    }

    /// Hand each slice to `f`, in order: a chain's each chunk's bytes up to the run's end (a chain
    /// that ends first ends the walk), a walker's as it hands them.
    // Out of line: every reader of a run walks its rest through this one body.
    #[inline(never)]
    fn each(&self, f: &mut dyn FnMut(&[u8])) {
        match self.of {
            #[cfg(feature = "advanced-cache")]
            RestOf::Chain { chunks, next } => {
                let (mut at, mut left) = (next, self.len);
                while left != 0 {
                    let Some(id) = at else {
                        return;
                    };
                    let bytes = chunks.chained(id);
                    at = chunks.after(id);
                    let now = bytes.get(..left).unwrap_or(bytes);
                    f(now);
                    // A slice cut to what is left holds at most that.
                    left = left.wrapping_sub(now.len());
                }
            }
            RestOf::Walked(walk) => walk.each(f),
        }
    }
}

#[cfg(feature = "advanced-cache")]
impl<'t> ChainRun<'t> {
    /// The `len` bytes at `start` of the stream the chain `head` names in `chunks` holds past
    /// its chunks' links: the slice of the chunk `start` lies in, then the chunks after it. A
    /// chain that ends before `start` holds no byte of it.
    // Out of line: every part of a record kept in a chain is located through this one body.
    #[inline(never)]
    pub fn of(chunks: ChunkSpan<'t>, head: ChunkId, start: usize, len: usize) -> Self {
        let mut run = Self {
            first: &[],
            rest: Rest {
                of: RestOf::Chain { chunks, next: None },
                len: 0,
            },
        };
        let (mut at, mut skip) = ((len != 0).then_some(head), start);
        while let Some(id) = at {
            let bytes = chunks.chained(id);
            at = chunks.after(id);
            if let Some(here) = bytes.get(skip..).filter(|here| !here.is_empty()) {
                run.first = here.get(..len).unwrap_or(here);
                run.rest.of = RestOf::Chain { chunks, next: at };
                // The first slice is cut to the run's length.
                run.rest.len = len.wrapping_sub(run.first.len());
                break;
            }
            // A chunk the run does not start in ends at or before `skip`.
            skip = skip.wrapping_sub(bytes.len());
        }
        run
    }

    /// The run, lent for as long as this is borrowed: its first slice alone where the run lies in
    /// one chunk.
    #[inline]
    pub fn run(&self) -> RunRef<'_> {
        RunRef::with_rest(self.first, (self.rest.len != 0).then_some(&self.rest))
    }
}

impl<'a, const R: usize> Run<'a, R> {
    /// The run of no byte.
    pub const EMPTY: Self = Self::of(&[]);

    /// Whether a run of this build can lie past its first slice ([`Self::along`]).
    pub const LENDS_REST: bool = R != 0;

    /// The run of the one slice `bytes`.
    #[inline]
    pub const fn of(bytes: &'a [u8]) -> Self {
        Self::with_rest(bytes, None)
    }

    /// The run of `first` and then the bytes of `rest`; `None` where they are more than this
    /// build's run holds, a rest that holds a byte in a build whose run is its slice
    /// ([`Self::LENDS_REST`]), which a payload of no more pieces than the build's never is.
    #[inline]
    pub fn along(first: &'a [u8], rest: &'a Rest<'a>) -> Option<Self> {
        let rest = (rest.len != 0).then_some(rest);
        if rest.is_some() && !Self::LENDS_REST {
            return None;
        }
        Some(Self::with_rest(first, rest))
    }

    /// The run of `first` and `rest`, which a build that holds no rest has none of.
    #[inline]
    const fn with_rest(first: &'a [u8], rest: Option<&'a Rest<'a>>) -> Self {
        let mut slots = [None; R];
        if let Some(slot) = slots.first_mut() {
            *slot = rest;
        }
        Self { first, rest: slots }
    }

    /// The bytes of the run past its first slice, if it lies past it.
    #[inline]
    const fn rest(&self) -> Option<&'a Rest<'a>> {
        match self.rest.first() {
            Some(rest) => *rest,
            None => None,
        }
    }

    /// The bytes of the run.
    // A run with a rest sums two slices, a test and a load more than a read of one length, at
    // each reader: that is one body. A run of one slice reads its length in line.
    #[cfg_attr(feature = "advanced-cache", inline(never))]
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    pub fn len(&self) -> usize {
        // A rest is what its run holds past its first slice: the sum is the run's length.
        self.first
            .len()
            .wrapping_add(self.rest().map_or(0, |rest| rest.len))
    }

    /// Whether the run holds no byte.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hand each slice of the run to `f`, in order.
    #[inline]
    pub fn each(&self, f: &mut dyn FnMut(&[u8])) {
        self.slices(f);
    }

    /// Hand each slice of the run to `f`, in order: its first slice by a call of `f` itself,
    /// so a reader of a run in one slice reads it with no call through a callback.
    #[inline]
    fn slices(&self, mut f: impl FnMut(&[u8])) {
        f(self.first);
        if let Some(rest) = self.rest() {
            rest.each(&mut f);
        }
    }

    /// The bytes, when they lie in one slice the run lends for `'a`; `None` for a run past its
    /// first slice, which a reader takes slice by slice ([`Self::each`]).
    #[inline]
    pub const fn flat(&self) -> Option<&'a [u8]> {
        if self.rest().is_some() {
            return None;
        }
        Some(self.first)
    }

    /// The run's first bytes copied into the start of `out`, as many as `out` holds, and how
    /// many: the run's length when `out` holds it whole. The one copy every reader that keeps a
    /// run where it has room for it makes, wherever the run lies.
    // Out of line where a run may lie along a chain: every copy of one walks it through this body.
    #[cfg_attr(feature = "advanced-cache", inline(never))]
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    pub fn copy_into(&self, out: &mut [u8]) -> usize {
        let mut rest = out;
        let mut copied = 0usize;
        self.slices(|slice| {
            let take = slice.len().min(rest.len());
            let (to, after) = core::mem::take(&mut rest).split_at_mut(take);
            if let Some(from) = slice.get(..take) {
                to.copy_from_slice(from);
            }
            rest = after;
            copied = copied.saturating_add(take);
        });
        copied
    }

    /// The bytes, copied into a vector of their own.
    #[cfg(feature = "alloc")]
    pub fn to_vec(&self) -> alloc::vec::Vec<u8> {
        let mut bytes = alloc::vec::Vec::with_capacity(self.len());
        self.slices(|slice| bytes.extend_from_slice(slice));
        bytes
    }

    /// The bytes in one slice: borrowed where the run lends one, copied together where it lies
    /// along a chain, for a reader that takes a byte string only whole.
    #[cfg(feature = "alloc")]
    pub fn as_cow(&self) -> alloc::borrow::Cow<'a, [u8]> {
        match self.flat() {
            Some(bytes) => alloc::borrow::Cow::Borrowed(bytes),
            None => alloc::borrow::Cow::Owned(self.to_vec()),
        }
    }

    /// Whether the bytes from `at` are `bytes`, wherever the run's slices break.
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn holds_at(&self, at: usize, bytes: &[u8]) -> bool {
        let mut start = 0usize;
        let mut same = true;
        self.slices(|slice| {
            let end = start.saturating_add(slice.len());
            let (from, to) = (at.max(start), at.saturating_add(bytes.len()).min(end));
            if from < to {
                // `from` lies at or past both `start` and `at`, and `to` past `from`.
                let in_slice = from.wrapping_sub(start)..to.wrapping_sub(start);
                let in_bytes = from.wrapping_sub(at)..to.wrapping_sub(at);
                same &= slice.get(in_slice) == bytes.get(in_bytes);
            }
            start = end;
        });
        same
    }
}

/// A byte string as the codec's run within its bound `MAX`: a run in one slice lent through the
/// bytes `held` keeps for it, and one past its first slice walked where it lies, slice by slice,
/// with nothing copied together (`FrameRun::walked`). `LengthOutOfRange` past the bound, in either
/// form. The one body a reply's and a put's byte strings are made the codec's fields through.
#[cfg(all(
    feature = "storage-profile",
    any(
        feature = "codec-response",
        all(feature = "codec-push", feature = "alloc")
    )
))]
pub(crate) fn frame_run<'r, const MAX: usize, const R: usize>(
    run: &'r Run<'r, R>,
    held: &'r mut Option<sce_forge_runtime::codec::Bytes<'r, MAX>>,
) -> Result<
    sce_forge_runtime::codec::Bounded<sce_forge_runtime::codec::FrameRun<'r>, MAX>,
    sce_forge_runtime::codec::CodecError,
> {
    use sce_forge_runtime::codec::{Bounded, CodecError, FrameRun};
    match run.flat() {
        Some(bytes) => Ok(Bounded::lent(held.insert(crate::codec_owned::sent(bytes)?))),
        None => Bounded::new(FrameRun::walked(run)).ok_or(CodecError::LengthOutOfRange),
    }
}

impl<'a> ReplyRun<'a> {
    /// The same bytes as a put's run, which holds a rest wherever a reply's can.
    #[inline]
    pub fn as_put(self) -> RunRef<'a> {
        // A put's run holds as many words for its rest as a reply's, or more (`PUT_REST`).
        RunRef::with_rest(self.first, self.rest())
    }
}

/// A run is what the codec writes slice by slice where it lies (`FrameRun::walked`): its slices
/// in order, the first and then those along its chain.
impl<const R: usize> sce_forge_runtime::table::RunWalk for Run<'_, R> {
    fn len(&self) -> usize {
        Run::len(self)
    }

    fn each(&self, f: &mut dyn FnMut(&[u8])) {
        self.slices(f);
    }
}

impl<'a, const R: usize> From<&'a [u8]> for Run<'a, R> {
    #[inline]
    fn from(bytes: &'a [u8]) -> Self {
        Self::of(bytes)
    }
}

impl<'a, const N: usize, const R: usize> From<&'a [u8; N]> for Run<'a, R> {
    #[inline]
    fn from(bytes: &'a [u8; N]) -> Self {
        Self::of(bytes)
    }
}

/// Two runs are equal where their bytes are, wherever each breaks.
impl<'b, const R: usize> PartialEq<Run<'b, R>> for Run<'_, R> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &Run<'b, R>) -> bool {
        if self.len() != other.len() {
            return false;
        }
        let mut at = 0usize;
        let mut same = true;
        self.slices(|slice| {
            same = same && other.holds_at(at, slice);
            at = at.saturating_add(slice.len());
        });
        same
    }
}

impl<const R: usize> Eq for Run<'_, R> {}

impl<const R: usize> PartialEq<[u8]> for Run<'_, R> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &[u8]) -> bool {
        self.len() == other.len() && self.holds_at(0, other)
    }
}

impl<const R: usize> PartialEq<&[u8]> for Run<'_, R> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &&[u8]) -> bool {
        *self == **other
    }
}

impl<const N: usize, const R: usize> PartialEq<[u8; N]> for Run<'_, R> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &[u8; N]) -> bool {
        *self == other[..]
    }
}

impl<const N: usize, const R: usize> PartialEq<&[u8; N]> for Run<'_, R> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &&[u8; N]) -> bool {
        *self == other[..]
    }
}

/// The bytes, as a slice of them prints, wherever the run breaks.
impl<const R: usize> core::fmt::Debug for Run<'_, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut list = f.debug_list();
        self.slices(|slice| {
            list.entries(slice);
        });
        list.finish()
    }
}

/// `bytes` laid across the chunks of `room` bytes past their link that `span` holds, chained in
/// order, and located as the run of their chain: a run in several slices, as a chain of a table's
/// chunks lends one ([`ChainRun::run`]), for the tests of its readers in every crate. `None` for a
/// chunk of no room or a span too short for the chain.
#[cfg(feature = "advanced-cache")]
#[doc(hidden)]
pub fn laid_in_chunks<'s>(span: &'s mut [u8], room: usize, bytes: &[u8]) -> Option<ChainRun<'s>> {
    let size = room.checked_add(LINK_BYTES).filter(|_| room != 0)?;
    let count = bytes.len().div_ceil(room).max(1);
    let span = span.get_mut(..count.checked_mul(size)?)?;
    for (index, (chunk, held)) in span
        .chunks_exact_mut(size)
        .zip(bytes.chunks(room).chain(core::iter::once(&[][..])))
        .enumerate()
    {
        let (link, after) = chunk.split_at_mut(LINK_BYTES);
        let next = index.saturating_add(1);
        let next = if next < count {
            u32::try_from(next).unwrap_or(u32::MAX)
        } else {
            u32::MAX
        };
        link.copy_from_slice(&next.to_ne_bytes());
        if let Some(to) = after.get_mut(..held.len()) {
            to.copy_from_slice(held);
        }
    }
    Some(ChainRun::of(
        ChunkSpan::over_bytes(span, size),
        ChunkId::FIRST,
        0,
        bytes.len(),
    ))
}

/// The slices of a payload of several pieces, as a program's table of them hands them: the walker
/// the tests of every reader of a run lay a run of pieces with ([`Rest::walked`]).
#[cfg(test)]
pub(crate) struct Pieces<'p>(pub(crate) &'p [&'p [u8]]);

#[cfg(test)]
impl RunWalk for Pieces<'_> {
    fn len(&self) -> usize {
        self.0.iter().map(|piece| piece.len()).sum()
    }

    fn each(&self, f: &mut dyn FnMut(&[u8])) {
        self.0.iter().for_each(|piece| f(piece));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run of one slice answers its length, lends its slice, is copied as far as the buffer it
    /// is copied into holds, and is equal to its bytes and prints as them. Turned red by a copy
    /// that writes past a short buffer, or a comparison that reads past a run's end.
    #[test]
    fn a_flat_run_is_its_slice_and_is_copied_as_far_as_it_fits() {
        let flat = RunRef::from(&b"xy"[..]);
        assert_eq!((flat.len(), flat.flat()), (2, Some(&b"xy"[..])));
        let mut short = [9u8; 1];
        assert_eq!(flat.copy_into(&mut short), 1);
        assert_eq!(short, *b"x");
        let mut long = [0u8; 3];
        assert_eq!(flat.copy_into(&mut long), 2);
        assert_eq!(&long, b"xy\0");
        assert_eq!(flat, &b"xy"[..]);
        assert_ne!(flat, RunRef::from(&b"xz"[..]));
        assert_ne!(flat, RunRef::from(&b"x"[..]));
        assert_eq!(std::format!("{flat:?}"), std::format!("{:?}", &b"xy"[..]));
        assert!(RunRef::EMPTY.is_empty());
    }

    /// The slices of `run`, in order.
    fn slices_of(run: RunRef<'_>) -> std::vec::Vec<std::vec::Vec<u8>> {
        let mut slices = std::vec::Vec::new();
        run.each(&mut |slice| slices.push(slice.to_vec()));
        slices
    }

    /// A run of a first slice and a walker's rest answers the length of both, hands the first
    /// slice and then the walker's in order, lends no slice of its own, and is copied and compared
    /// across the break; a build whose run is its slice refuses the rest rather than drop it.
    /// Turned red by a length that counts the first slice alone, a walk that skips a piece, or
    /// `along` handing a run without its rest.
    #[test]
    fn a_walked_run_hands_its_first_slice_then_what_its_walker_hands() {
        let pieces = Pieces(&[&b"cd"[..], &b"e"[..]]);
        let rest = Rest::walked(&pieces);
        let run = RunRef::along(b"ab", &rest);
        assert_eq!(
            run.is_some(),
            RunRef::LENDS_REST,
            "refused only where no rest is lent"
        );
        let Some(run) = run else {
            return;
        };
        assert_eq!((run.len(), run.flat()), (5, None));
        assert_eq!(slices_of(run), [&b"ab"[..], b"cd", b"e"]);
        let mut short = [9u8; 3];
        assert_eq!(
            run.copy_into(&mut short),
            3,
            "cut inside the walker's first piece"
        );
        assert_eq!(&short, b"abc");
        assert_eq!(run, &b"abcde"[..]);
        assert_eq!(run, RunRef::of(b"abcde"));
        assert_ne!(run, RunRef::of(b"abcdx"));
    }

    /// A walker that hands no byte leaves the run its first slice, lent flat, in every build.
    /// Turned red by `along` keeping an empty rest, which makes `flat` refuse a run of one slice.
    #[test]
    fn an_empty_rest_leaves_a_run_its_first_slice() {
        let pieces = Pieces(&[]);
        let rest = Rest::walked(&pieces);
        let run = RunRef::along(b"ab", &rest).expect("an empty rest is no rest");
        assert_eq!((run.len(), run.flat()), (2, Some(&b"ab"[..])));
    }

    /// A run is the words of its first slice and one more where the build lends a rest, a cache's
    /// chain or a payload of more than one piece, and no more where it lends none. Turned red by a
    /// rest held in a build of one piece and no cache, or a rest of more than one word.
    #[test]
    fn a_run_holds_its_rest_in_one_word_or_in_none() {
        assert_eq!(
            RunRef::LENDS_REST,
            cfg!(feature = "advanced-cache") || crate::caps::PAYLOAD_CHAIN_PIECES > 1
        );
        let slice = core::mem::size_of::<&[u8]>();
        let rest = if RunRef::LENDS_REST {
            core::mem::size_of::<usize>()
        } else {
            0
        };
        assert_eq!(core::mem::size_of::<RunRef<'_>>(), slice + rest);
    }

    /// A reply's run holds a word for its rest only where a cache's chain lends one: a build of
    /// pieces and no cache lends no reply a rest, so its reply is its slice. Turned red by a reply
    /// that holds the word a put's holds for its pieces.
    #[test]
    fn a_reply_holds_a_rest_only_where_a_chain_lends_one() {
        assert_eq!(ReplyRun::LENDS_REST, cfg!(feature = "advanced-cache"));
        let slice = core::mem::size_of::<&[u8]>();
        let rest = if ReplyRun::LENDS_REST {
            core::mem::size_of::<usize>()
        } else {
            0
        };
        assert_eq!(core::mem::size_of::<ReplyRun<'_>>(), slice + rest);
        let reply = ReplyRun::of(b"abc");
        assert_eq!(reply.as_put(), RunRef::of(b"abc"));
    }

    /// A run along a chain answers its length and hands its bytes in order, a slice a chunk, lends
    /// no slice of its own, and is copied as far as the buffer it is copied into holds. Turned red
    /// by a length that counts one slice, a copy that writes past a short buffer or skips a
    /// chunk's bytes, or `flat` lending a chained run's first slice.
    #[cfg(feature = "advanced-cache")]
    #[test]
    fn a_chained_run_is_read_chunk_by_chunk_and_copied_as_far_as_it_fits() {
        let mut span = [0u8; 18];
        let chain = laid_in_chunks(&mut span, 2, b"abcde").expect("three chunks");
        let run = chain.run();
        assert_eq!((run.len(), run.is_empty(), run.flat()), (5, false, None));
        assert_eq!(slices_of(run), [&b"ab"[..], b"cd", b"e"]);
        let mut seen = [0u8; 6];
        assert_eq!(run.copy_into(&mut seen), 5);
        assert_eq!(&seen, b"abcde\0");
        let mut short = [9u8; 3];
        assert_eq!(run.copy_into(&mut short), 3, "cut inside the second chunk");
        assert_eq!(&short, b"abc");
        assert!(
            laid_in_chunks(&mut [0u8; 17], 2, b"abcde").is_none(),
            "a span short of a chunk"
        );
    }

    /// A run starts where its stream says, in the chunk that offset lies in, and ends at its
    /// length: one that lies inside one chunk is that chunk's slice, lent flat, and one that starts
    /// past the chain's end holds no byte. Turned red by a start counted from the chain's first
    /// chunk whatever the offset, or a run that reads past its length into the next chunk.
    #[cfg(feature = "advanced-cache")]
    #[test]
    fn a_chained_run_starts_where_its_stream_says_and_ends_at_its_length() {
        let mut span = [0u8; 21];
        laid_in_chunks(&mut span, 3, b"abcdefgh").expect("three chunks");
        let chunks = ChunkSpan::over_bytes(&mut span, 3 + LINK_BYTES);
        let head = ChunkId::FIRST;
        let at = |start, len| ChainRun::of(chunks, head, start, len);
        let across = at(2, 4);
        assert_eq!(slices_of(across.run()), [&b"c"[..], b"def"]);
        assert_eq!(across.run().flat(), None);
        assert_eq!(at(3, 3).run().flat(), Some(&b"def"[..]));
        assert_eq!(at(4, 1).run().flat(), Some(&b"e"[..]));
        assert!(at(9, 1).run().is_empty(), "past the chain");
        assert!(at(1, 0).run().is_empty());
    }

    /// Runs are equal by their bytes whatever their slice breaks, and unequal by a byte or a
    /// length. Turned red by a comparison of the first slice alone.
    #[cfg(feature = "advanced-cache")]
    #[test]
    fn runs_are_equal_by_their_bytes_whatever_their_slices() {
        let (mut a, mut b, mut c) = ([0u8; 32], [0u8; 32], [0u8; 32]);
        let three = laid_in_chunks(&mut a, 2, b"abcde").expect("three chunks");
        let two = laid_in_chunks(&mut b, 3, b"abcde").expect("two chunks");
        let other = laid_in_chunks(&mut c, 2, b"abxde").expect("three chunks");
        let (three, two, other) = (three.run(), two.run(), other.run());
        assert_eq!(three, two);
        assert_eq!(three, RunRef::from(&b"abcde"[..]));
        assert_eq!(three, &b"abcde"[..]);
        assert_ne!(three, other);
        assert_ne!(three, RunRef::from(&b"abcd"[..]));
        assert_eq!(
            std::format!("{three:?}"),
            std::format!("{:?}", &b"abcde"[..])
        );
    }

    /// A run read whole is borrowed where it lies in one slice and copied together, in order, where
    /// it lies along a chain. Turned red by a flat run copied, or a chained one read as its first
    /// slice.
    #[cfg(all(feature = "alloc", feature = "advanced-cache"))]
    #[test]
    fn a_run_read_whole_borrows_one_slice_and_copies_a_chain() {
        let flat = RunRef::of(b"abcd");
        assert!(matches!(flat.as_cow(), alloc::borrow::Cow::Borrowed(b) if b == b"abcd"));
        let mut span = [0u8; 12];
        let chain = laid_in_chunks(&mut span, 2, b"abcd").expect("two chunks");
        assert_eq!(chain.run().to_vec(), b"abcd".to_vec());
        assert!(matches!(chain.run().as_cow(), alloc::borrow::Cow::Owned(b) if b == b"abcd"));
    }
}
