// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y589 — WHERE a reassembly chain's bytes land, as a seam.
//!
//! [`crate::reassembly_dispatch`] owns the chain FSM, the SN arithmetic, the
//! per-peer quota and the deadline clock. None of that says anything about the
//! STORAGE the fragments accumulate into, and until this module the two were
//! welded: every chain staged into a `BoundedVec<u8, CAP>`, whose `alloc`
//! backing is a growable `Vec` (`crate::bounded` — `CAP` is advisory there and
//! the dispatcher re-checks it explicitly).
//!
//! That is the right default for a general AP deploy and the wrong one for a
//! deterministic one. A `preset-ap-full` node is the AUTOSAR-adjacent profile:
//! it wants its reassembly arena reserved at startup, so a chain cannot fail on
//! an allocator under load and the resident cost is a number known before the
//! first packet. Those are different DEPLOY decisions over the same protocol,
//! which is precisely what a trait is for.
//!
//! ## Why the seam is the POOL and not the buffer
//!
//! The obvious shape — a trait for one chain's buffer — cannot express the
//! interesting implementation. A reserved arena is shared across chains: a
//! per-chain object would either own a private arena (defeating the reservation)
//! or borrow a shared one (a lifetime the dispatcher's `[Slot; SLOTS]` array
//! cannot hold). So the trait is over the ARENA, and a chain holds an opaque
//! [`ChainStaging::Chain`] handle the arena hands out and takes back.
//!
//! This is also what makes the implementation on the other side of the seam a
//! real consumer of the SCE-generated `sce:kind="buffer-pool"` FSM
//! (`out/wz-runtime-tokio/reassembly_pool_ap.rs`): that FSM's author-facing API
//! is exactly `acquire -> write -> read -> return` over a shared slot table, and
//! its phantom-typed `Slot<S>` makes the illegal orders a compile error rather
//! than a runtime check. The seam's four methods are that lifecycle.
//!
//! ## The bound is the trait's, not the caller's
//!
//! [`ChainStaging::append`] returns `Err` when the chain would exceed `CAP`.
//! That check lives HERE rather than at the dispatcher's call site because the
//! two backings have different reasons for it: the heap backing needs an
//! explicit comparison (its `Vec` would happily grow past `CAP` and defeat the
//! §5.M pool-exhaustion defence), while a reserved-arena backing gets it from
//! the slot's own width. A caller-side check would be correct for one and
//! redundant-but-harmless for the other, which is how a bound drifts.
//!
//! The Router still needs the verdict BEFORE it stages: whether the bytes fit
//! decides which event the slot machine is sent, and the machine's own duty is
//! what then stages them.
//! [`ChainStaging::fits`] is that
//! question asked of the arena, on the same rule as `append`, so the answer
//! stays the trait's.

use crate::byte_cells::{CellFlag, KeptBytes, LentByteCells, LentCell};
#[cfg(feature = "alloc")]
use crate::byte_cells::{HeapByteCells, KeptOwn, OwnBuf};
use core::cell::Cell;

/// A completed chain's bytes, as a staging hands them to their delivery, whatever rejoined them:
/// a face's Router or a link's own buffers (ARCHITECTURE section 9.3: the event carries the stage
/// buffer).
///
/// - [`ChainBytes::Borrowed`] is the chain where it was staged, BORROWED for
///   the length of the delivery call: the staging is reclaimed the moment the
///   call returns, so nothing decoded out of it may keep pointing there. This
///   is the synchronous dispatch's contract, and every arena can answer it.
/// - `ChainBytes::Lent` (only where frames can be shared, `rx-shared-bytes`)
///   is the staging itself handed up as shared storage: what is decoded out of
///   it is a range of it, and it goes home when the last range drops. An arena
///   answers it when it can (`ChainStaging::lend`); the pooled arena lends
///   its slot, the heap arena moves its buffer, so neither copies the chain.
/// - [`ChainBytes::Kept`] is the chain's buffer taken out of the staging and
///   handed to the delivery, which holds it for as long as it reads what was
///   decoded out of it: no chain stages into it until the delivery drops it.
///   An arena answers it when it can ([`ChainStaging::keep`]).
pub enum ChainBytes<'a, F: CellFlag = Cell<bool>> {
    /// Borrowed from the staging for the delivery call only.
    Borrowed(&'a [u8]),
    /// The staging itself, shared; it outlives the call.
    #[cfg(feature = "rx-shared-bytes")]
    Lent(crate::link::RxBytes),
    /// The chain's buffer, the delivery's until it drops it.
    Kept(crate::byte_cells::KeptBytes<F>),
}

impl<F: CellFlag> ChainBytes<'_, F> {
    /// The chain's bytes.
    pub fn as_slice(&self) -> &[u8] {
        match self {
            ChainBytes::Borrowed(bytes) => bytes,
            #[cfg(feature = "rx-shared-bytes")]
            ChainBytes::Lent(bytes) => bytes.as_slice(),
            ChainBytes::Kept(bytes) => bytes.as_slice(),
        }
    }
}

/// Why an arena refused bytes.
///
/// A named type rather than `Err(())` — which is what the pre-seam private
/// helper returned and what Layer C1bq's clippy arm rejected the moment the
/// signature became public (`clippy::result_unit_err`). The lint is right for a
/// reason beyond style: this is the arena's only refusal TODAY, and a `()`
/// would have to be widened at every implementation and call site on the day a
/// reserved arena grows a second one.
///
/// An `enum` rather than the unit struct written first: `#[non_exhaustive]` on
/// a unit struct makes it unconstructible outside this crate, so
/// `wz-runtime-tokio`'s arena could not return its own refusal (E0423, caught by
/// the same lane). On an enum the attribute means what was wanted — a new
/// variant is not a breaking change, and existing ones stay constructible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StagingError {
    /// The chain's total would exceed `CAP`.
    ChainCapExceeded,
}

/// What claims chain buffers of a session's one pool, and the most it holds claimed at once: an
/// engine that reserves the pool when its session opens sums this over the claimants the session
/// holds, so the pool lays out no buffer no claimant can take. A claimant that hands a message it
/// rejoined in the chain's own buffer counts that buffer once: the walk of the message gives the
/// buffer back as it ends (`driver_loop::walk_rejoined`).
pub trait ChainClaims {
    /// The most chain buffers held claimed at once, `None` where that grows with what the claimant
    /// is told (a member table that adds rows), whose pool is the one the session states.
    const AT_ONCE: Option<usize>;
}

/// The larger of two claimants' counts ([`ChainClaims::AT_ONCE`]), `None` where either grows: what
/// a stage that holds one of the two, chosen at its session's open, claims at most.
pub const fn larger_claims(one: Option<usize>, other: Option<usize>) -> Option<usize> {
    match (one, other) {
        (Some(one), Some(other)) => Some(if one > other { one } else { other }),
        _ => None,
    }
}

/// The arena a reassembly Router stages its chains into.
///
/// `SLOTS` and `CAP` are the Router's own dims, restated here so an
/// implementation can refuse dims it cannot serve (at construction, see
/// [`BuildsOwnStorage::new`]) rather than silently serving fewer chains than
/// the Router will ask for.
///
/// How an arena is BUILT is not part of this trait. An arena that makes its own
/// storage says so with [`BuildsOwnStorage`]; one whose storage is handed to it
/// (a slot table the image placed, which only the image can name) is built by
/// its own constructor and given to the Router with
/// [`ReassemblyDispatcher::with_staging`](crate::reassembly_dispatch::ReassemblyDispatcher::with_staging).
pub trait ChainStaging<const SLOTS: usize, const CAP: usize> {
    /// One chain's staging handle. Opaque to the Router, which only ever
    /// passes it back to the arena that produced it.
    ///
    /// It is NOT `Copy` or `Clone` on purpose: for a reserved arena the handle
    /// IS the reservation, and duplicating it would let two chains write the
    /// same bytes.
    type Chain;

    /// The flag of the table a kept chain's buffer is a cell of ([`KeptBytes`]): the table's
    /// own for an arena that stages into a table's cells, the plainest form for one that does
    /// not, whose kept buffers are its own.
    type Flag: CellFlag;

    /// Reserve staging for a chain that is starting. `None` = the arena is
    /// full.
    ///
    /// The Router picks its own free slot first, so with a well-dimensioned
    /// arena this cannot fail. It is fallible anyway because "well-dimensioned"
    /// is an invariant between two numbers, and an invariant with no failure
    /// path is one nobody notices breaking.
    fn acquire(&mut self) -> Option<Self::Chain>;

    /// Return a chain's staging. Consumes the handle.
    fn release(&mut self, chain: Self::Chain);

    /// Append `payload` to `chain`.
    ///
    /// [`StagingError::ChainCapExceeded`] when the chain's total would exceed `CAP` — the
    /// chain is aborted by the caller and its staging released.
    fn append(&mut self, chain: &mut Self::Chain, payload: &[u8]) -> Result<(), StagingError>;

    /// [`Self::append`] of `payload`, which [`Self::fits`] admitted for `chain` with the arena
    /// untouched since: the Router asks the room before it drives the chain's machine and stages
    /// the bytes after it, so an arena whose `append` asks the room again answers without asking,
    /// as zenoh-pico stages a fragment after its one overflow test
    /// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `if ((_z_wbuf_len(dbuf) + msg->_payload.len) > Z_FRAG_MAX_SIZE) {`). The provided body is
    /// [`Self::append`], which asks.
    ///
    /// [`StagingError::ChainCapExceeded`] where the arena cannot reach the bytes. A payload
    /// `fits` refused is the caller's error: an arena may stage it past the room `fits` holds a
    /// chain to, within the buffer the chain holds, and never past that buffer.
    fn append_fitted(
        &mut self,
        chain: &mut Self::Chain,
        payload: &[u8],
    ) -> Result<(), StagingError> {
        self.append(chain, payload)
    }

    /// The bytes staged into `chain` so far, in arrival order.
    fn bytes<'a>(&'a self, chain: &'a Self::Chain) -> &'a [u8];

    /// [`Self::bytes`], to write them anew where they lie: what a holder that keeps something other
    /// than a message in a chain's buffer reads and writes it by. The provided answer is none, for
    /// an arena no such holder borrows of.
    fn bytes_mut<'a>(&'a mut self, _chain: &'a mut Self::Chain) -> &'a mut [u8] {
        &mut []
    }

    /// Whether [`Self::append`] of `len` more bytes to `chain` would be
    /// accepted, asked without staging anything.
    ///
    /// The Router asks before it drives the slot machine: a payload that does
    /// not fit is a `codec.error` for the machine, one that does is a
    /// `fragment.more` or `fragment.last` whose duty then stages it, and a transition cannot be
    /// taken back once a refused append shows it was the wrong one.
    ///
    /// The provided answer is the rule `append` states, the chain's total
    /// against `CAP`. An arena whose `append` can refuse for another reason
    /// overrides this to say so, or the Router stages bytes the machine has
    /// already accepted into an arena that will not take them.
    fn fits(&self, chain: &Self::Chain, len: usize) -> bool {
        self.bytes(chain)
            .len()
            .checked_add(len)
            .is_some_and(|total| total <= CAP)
    }

    /// The length of [`Self::bytes`]: what `chain` staged so far. An arena that keeps the count
    /// in the handle answers it without reaching the buffer.
    fn staged_len(&self, chain: &Self::Chain) -> usize {
        self.bytes(chain).len()
    }

    /// Reserve `want` bytes at the end of `chain` and hand back exactly those,
    /// for a filler that writes them IN PLACE.
    ///
    /// The counterpart to [`Self::append`], and the difference is WHERE the
    /// bytes come from rather than how many. `append` copies from a buffer the
    /// caller already filled, so on a pooled backing the bytes land twice --
    /// once wherever the link read them, once into the slot. This hands the
    /// filler the destination itself, so a socket read or a DMA completion
    /// writes where the chain already is and nothing is moved afterwards.
    /// `wz-link-lwip`'s `RxSlots::buf` is the same seam one tier down; this is
    /// it on the reassembly arena, so both backings can answer it.
    ///
    /// TAKES A LENGTH rather than returning the whole remaining capacity. The
    /// heap backing stores a chain's bytes in the handle and its contract is
    /// that a live chain costs what it actually staged; a `CAP`-wide slice
    /// would force it to materialise `CAP` and break that. The pooled backing
    /// could return the full slot either way, so the length is what keeps the
    /// two answers the same shape.
    ///
    /// The caller is responsible for the length it reports: bytes reserved and
    /// not filled are staged all the same, which is why a partial fill must be
    /// followed by the caller staging only what it used rather than reserving
    /// optimistically.
    ///
    /// [`StagingError::ChainCapExceeded`] when the chain's total would exceed
    /// `CAP`, on the same rule `append` uses.
    fn buf<'a>(
        &'a mut self,
        chain: &'a mut Self::Chain,
        want: usize,
    ) -> Result<&'a mut [u8], StagingError>;

    /// Stage `filled` bytes of the reservation [`Self::buf`] handed out, and
    /// discard the rest of it.
    ///
    /// THE PAIR IS THE POINT. A filler reports how much it used only after it
    /// has run -- a socket read returns fewer bytes than the buffer it was
    /// given whenever the peer sent fewer, which is the ordinary case -- so a
    /// `buf` that staged `want` on its own would stage bytes nobody wrote. The
    /// reservation is therefore provisional until this call resolves it, and
    /// the chain's staged length does not move in between.
    ///
    /// [`StagingError::ChainCapExceeded`] when `filled` exceeds the outstanding
    /// reservation, which is a caller that reported more than it was lent
    /// rather than a chain that grew too long.
    fn commit(&mut self, chain: &mut Self::Chain, filled: usize) -> Result<(), StagingError>;

    /// How many chains the arena can still serve. Observability only — the
    /// Router never branches on it.
    ///
    /// It exists so a test can state the invariant that ties the two free
    /// counts together (`Router.active_chains() + arena.available() == SLOTS`),
    /// which is the one assertion that catches a LEAKED handle. A leak is
    /// otherwise invisible: the Router's own slot is freed either way, and the
    /// arena only runs dry `SLOTS` chains later, in an unrelated test.
    ///
    /// Every implementation must report the live figure, including one whose
    /// storage cannot actually run out. A backing that answered `SLOTS`
    /// unconditionally would make the invariant vacuous on itself — and it is
    /// the DEFAULT backing that most needs the leak check, because it is the one
    /// every Router in the tree runs.
    fn available(&self) -> usize;

    /// Whether a chain that starts now finds a buffer: the one question a reader that can leave
    /// a fragment unread asks before it is ingested (`ReassemblyDispatcher::plan`).
    /// Provided by [`Self::available`]; an arena whose count is a walk answers it with a walk
    /// that stops at the first free buffer. Out of line, as an arena's own answer is: the reader
    /// and the face that holds a fragment for a buffer each ask it.
    #[inline(never)]
    fn has_room(&self) -> bool {
        self.available() > 0
    }

    /// Hand a COMPLETED chain's staging up as shared storage, consuming the
    /// handle, or give the handle back (`Err`) when this arena cannot.
    ///
    /// ARCHITECTURE section 9.3: the event carries the stage buffer. An arena
    /// that answers `Ok` hands up the bytes where they were staged -- the
    /// pooled arena its slot, which goes home once the last range of it has
    /// dropped; the heap arena its buffer, moved -- so the reassembled message
    /// is not copied a second time. The Router releases its own slot either
    /// way; on `Ok` the handle is no longer the Router's to release, so the
    /// arena accounts for it itself: a pooled slot stays out of
    /// [`Self::available`] for as long as the shared storage lives, a heap
    /// buffer owes the arena nothing.
    ///
    /// The provided answer is `Err`: the chain is then delivered borrowed and
    /// released, as before this existed.
    #[cfg(feature = "rx-shared-bytes")]
    fn lend(&mut self, chain: Self::Chain) -> Result<crate::link::RxBytes, Self::Chain> {
        Err(chain)
    }

    /// Hand a COMPLETED chain's buffer up whole, with what was staged in it, consuming the handle,
    /// or give the handle back (`Err`) when this arena cannot.
    ///
    /// The delivery holds the buffer for as long as it reads what was decoded out of it, and the
    /// buffer is the arena's again, or the allocator's where it was the chain's own, only when the
    /// [`KeptBytes`] drop: a type, not a rule that no fragment is staged meanwhile, keeps the next
    /// chain from writing over it. The Router frees
    /// its own slot either way, so a chain that starts while the buffer is kept stages into
    /// another of the arena's buffers.
    ///
    /// The provided answer is `Err`: the chain is then delivered borrowed for the call.
    fn keep(&mut self, chain: Self::Chain) -> Result<KeptBytes<Self::Flag>, Self::Chain> {
        Err(chain)
    }
}

/// An arena whose chains' handles lie in rows that are let go of all at once, without the arena: a
/// group's member table empties its rows as its session ends, and a chain's handle goes with its
/// row.
pub trait ReclaimsChains<const SLOTS: usize, const CAP: usize>: ChainStaging<SLOTS, CAP> {
    /// Take back what the arena still counts against the chains it handed out, none of whose
    /// handles is left: each was returned ([`ChainStaging::release`]) or dropped with the row it
    /// lay in, and its buffer with it. A handle kept past this is the caller's error: the arena
    /// opens its whole count of chains beside it.
    fn reclaim(&mut self);
}

/// An arena that makes its own storage, so a Router can build it unasked
/// ([`ReassemblyDispatcher::new`](crate::reassembly_dispatch::ReassemblyDispatcher::new)).
///
/// Split from [`ChainStaging`] because not every arena can: one whose slot
/// table the image places and hands in has nothing to build it from, and a
/// constructor it could not honour would have to invent storage, which is the
/// hidden table the handing-in exists to avoid.
pub trait BuildsOwnStorage<const SLOTS: usize, const CAP: usize>: ChainStaging<SLOTS, CAP> {
    /// Build the arena.
    ///
    /// An implementation that cannot serve `SLOTS` chains of `CAP` bytes must
    /// fail here — at construction, where a deploy can see it — rather than by
    /// returning `None` from [`ChainStaging::acquire`] later, which the Router
    /// would report as ordinary pool exhaustion and a peer could trigger at
    /// will.
    fn new() -> Self;
}

/// The default arena: one growable heap buffer per chain, allocated on demand.
///
/// This is what every Router did before the seam existed, preserved exactly —
/// including the explicit `CAP` comparison, which is load-bearing rather than
/// belt-and-braces. On the `alloc` backing `BoundedVec::push` never fails
/// (`crate::bounded` documents `CAP` as advisory there), so without the
/// comparison an AP Router would grow a chain past `slot_size` without limit
/// and the §5.M malicious-peer pool-exhaustion defence would be absent on the
/// only profile that has an allocator to exhaust.
///
/// Idle cost is zero and a chain's cost is what it actually staged, which is the
/// right trade for a general deploy and the wrong one for a deterministic
/// deploy. `preset-ap-full` takes the other trade behind `runtime-zero-copy`.
pub struct HeapStaging<const SLOTS: usize, const CAP: usize> {
    /// Handles currently out. The bytes live in the handles, so this counter is
    /// the arena's ENTIRE state — it buys nothing but the leak check in
    /// [`ChainStaging::available`], and that is reason enough: this is the
    /// backing every Router in the tree runs, so an accounting bug in the
    /// dispatcher's acquire/release pairing shows up here or nowhere.
    outstanding: usize,
}

impl<const SLOTS: usize, const CAP: usize> ReclaimsChains<SLOTS, CAP> for HeapStaging<SLOTS, CAP> {
    fn reclaim(&mut self) {
        self.outstanding = 0;
    }
}

/// One chain's heap staging. The bytes live in the handle, so an idle chain
/// costs nothing and a live one costs what it actually staged.
pub struct HeapChain<const CAP: usize> {
    buf: crate::bounded::BoundedVec<u8, CAP>,
    /// Bytes handed out by the most recent [`ChainStaging::buf`] and not yet
    /// resolved by [`ChainStaging::commit`].
    ///
    /// This backing has to MATERIALISE a reservation to hand out a `&mut [u8]`
    /// at all, so between the two calls its buffer is longer than what the
    /// chain has actually staged. Remembering the reservation is what lets
    /// `commit` put that right for a filler that used less than it asked for --
    /// a short socket read being the ordinary case, not the exceptional one.
    reserved: usize,
}

impl<const SLOTS: usize, const CAP: usize> BuildsOwnStorage<SLOTS, CAP>
    for HeapStaging<SLOTS, CAP>
{
    fn new() -> Self {
        Self { outstanding: 0 }
    }
}

impl<const SLOTS: usize, const CAP: usize> ChainStaging<SLOTS, CAP> for HeapStaging<SLOTS, CAP> {
    type Chain = HeapChain<CAP>;
    type Flag = Cell<bool>;

    fn acquire(&mut self) -> Option<Self::Chain> {
        if self.outstanding >= SLOTS {
            return None;
        }
        self.outstanding = self.outstanding.saturating_add(1);
        Some(HeapChain {
            buf: crate::bounded::BoundedVec::new(),
            reserved: 0,
        })
    }

    fn release(&mut self, _chain: Self::Chain) {
        self.outstanding = self.outstanding.saturating_sub(1);
    }

    fn append(&mut self, chain: &mut Self::Chain, payload: &[u8]) -> Result<(), StagingError> {
        if chain.buf.len().saturating_add(payload.len()) > CAP {
            return Err(StagingError::ChainCapExceeded);
        }
        // One bulk append, not a push per byte: that loop was 85% of the
        // instructions a subscriber spent on a fragmented 64 KiB message.
        chain
            .buf
            .extend_from_slice(payload)
            .map_err(|_| StagingError::ChainCapExceeded)
    }

    fn bytes<'a>(&'a self, chain: &'a Self::Chain) -> &'a [u8] {
        &chain.buf
    }

    fn bytes_mut<'a>(&'a mut self, chain: &'a mut Self::Chain) -> &'a mut [u8] {
        &mut chain.buf
    }

    fn buf<'a>(
        &'a mut self,
        chain: &'a mut Self::Chain,
        want: usize,
    ) -> Result<&'a mut [u8], StagingError> {
        // `CAP` is checked here rather than left to the backing, so this arm
        // refuses on the Router's bound and not on whatever the heap would
        // happily grow to -- the same asymmetry `push` carries, where `N` is
        // advisory on the `alloc` backing.
        if chain.buf.len().saturating_add(want) > CAP {
            return Err(StagingError::ChainCapExceeded);
        }
        chain.reserved = want;
        chain
            .buf
            .grow_for_fill(want)
            .map_err(|_| StagingError::ChainCapExceeded)
    }

    fn commit(&mut self, chain: &mut Self::Chain, filled: usize) -> Result<(), StagingError> {
        if filled > chain.reserved {
            return Err(StagingError::ChainCapExceeded);
        }
        // This backing had to materialise the whole reservation to lend it out,
        // so resolving it means giving back what the filler did not use. The
        // pooled backing never grew, so it advances instead -- opposite
        // mechanics, identical observable.
        let unused = chain.reserved.saturating_sub(filled);
        chain.buf.truncate(chain.buf.len().saturating_sub(unused));
        chain.reserved = 0;
        Ok(())
    }

    fn available(&self) -> usize {
        SLOTS.saturating_sub(self.outstanding)
    }

    /// The chain's buffer, MOVED into shared storage: the reassembled bytes
    /// are the buffer the fragments were appended to, with no copy. The handle
    /// is spent, so it is counted back here; the buffer owes this arena
    /// nothing once it is the application's.
    #[cfg(all(feature = "rx-shared-bytes", not(feature = "bounded-heapless")))]
    fn lend(&mut self, chain: Self::Chain) -> Result<crate::link::RxBytes, Self::Chain> {
        self.outstanding = self.outstanding.saturating_sub(1);
        Ok(crate::link::RxBytes::lend(chain.buf.into_vec()))
    }
}

/// An arena whose chains are staged into buffers of a table a session's arena lent
/// ([`LentByteCells`]): a chain claims a buffer of the table when its first fragment arrives and
/// gives it back when it ends, completed, aborted or timed out, so the links of a session share one
/// table and a buffer is held only while a chain is open in it. A chain is at most as long as a
/// buffer and as `CAP`. The buffers are as long as the session's bound on a rejoined message, so
/// the bound is the buffer's and nothing is allocated when a chain starts or grows. The chain holds
/// its buffer itself, so a completed one can always be kept ([`ChainStaging::keep`]).
///
/// A chain that finds every buffer of the table held, by this staging's chains or another's, or
/// this staging's own chains at their count, is refused as pool exhaustion, which the Router
/// answers by dropping the chain and the session counts; zenoh-pico drops a chain whose buffer it
/// cannot allocate (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`). So [`ChainStaging::available`] is the smaller
/// of the chains this staging may still open and the buffers its table has free, and the Router's
/// open chains and it need not sum to `SLOTS`.
pub struct LentStaging<const SLOTS: usize, const CAP: usize, F: CellFlag = Cell<bool>> {
    /// The table a chain claims its buffer from; none for a staging that serves no chain.
    cells: Option<LentByteCells<F>>,
    /// How many of its chains hold a buffer now.
    held: usize,
    /// The most chains open at once: at most `SLOTS`, or what the peers that share the staging hold
    /// together ([`Self::shared`]).
    chains: usize,
    /// The longest chain: a buffer's length, at most `CAP` and what a [`ChainLen`] holds.
    capacity: usize,
    /// The chains refused a buffer ([`Self::refused`]).
    refused: u64,
}

/// A length within a chain of a [`LentStaging`], which takes none longer than [`Self::MOST`]: half
/// a word where a word is of 64 bits, so the two a chain's handle holds are one. Made of a length
/// it holds whole or not at all ([`Self::of`]).
#[derive(Clone, Copy)]
struct ChainLen(u32);

const _: () = assert!(usize::BITS >= u32::BITS, "a chain's length is a length");

impl ChainLen {
    const NONE: Self = Self(0);
    const MOST: Self = Self(u32::MAX);

    /// `len`, or the longest chain where that is longer.
    fn up_to(len: usize) -> Self {
        Self::of(len).unwrap_or(Self::MOST)
    }

    fn of(len: usize) -> Result<Self, StagingError> {
        u32::try_from(len)
            .map(Self)
            .map_err(|_| StagingError::ChainCapExceeded)
    }

    const fn get(self) -> usize {
        self.0 as usize
    }
}

/// One chain's staging in a [`LentStaging`]: its buffer, and how much of it is staged.
pub struct LentChain<F: CellFlag = Cell<bool>> {
    buf: LentCell<F>,
    len: ChainLen,
    /// Bytes handed out by the most recent [`ChainStaging::buf`] and not yet resolved by
    /// [`ChainStaging::commit`].
    reserved: ChainLen,
}

impl<const SLOTS: usize, const CAP: usize, F: CellFlag> LentStaging<SLOTS, CAP, F> {
    /// The longest chain the staging's type stages, `CAP`: what a name of the type reads where
    /// the type is the one place that names the ceiling.
    pub const CHAIN_CAP: usize = CAP;

    /// A staging of at most `chains` chains open at once, at most `SLOTS`, each claiming a buffer
    /// of `cells` when it starts. Nothing is claimed now. The cells are a table of the staging's
    /// own flag: a table of another form, whose claims and releases are not of the kind the
    /// staging's readers make, is refused:
    ///
    /// ```compile_fail,E0308
    /// use core::cell::Cell;
    /// use core::sync::atomic::AtomicBool;
    /// use wz_session_core::byte_cells::LentByteCells;
    /// use wz_session_core::chain_staging::LentStaging;
    /// fn over_another_form(cells: &LentByteCells<Cell<bool>>) -> LentStaging<2, 64, AtomicBool> {
    ///     LentStaging::over(cells, 2)
    /// }
    /// ```
    ///
    /// where a table of the staging's own flag is taken:
    ///
    /// ```
    /// use core::sync::atomic::AtomicBool;
    /// use wz_session_core::byte_cells::LentByteCells;
    /// use wz_session_core::chain_staging::LentStaging;
    /// fn over_its_form(cells: &LentByteCells<AtomicBool>) -> LentStaging<2, 64, AtomicBool> {
    ///     LentStaging::over(cells, 2)
    /// }
    /// let _ = over_its_form;
    /// ```
    pub fn over(cells: &LentByteCells<F>, chains: usize) -> Self {
        Self::shared(cells, chains.min(SLOTS))
    }

    /// A staging several peers claim their buffers of, each at most `SLOTS` as its own channels bound
    /// it: a group's members, `chains` open at once among them all.
    pub fn shared(cells: &LentByteCells<F>, chains: usize) -> Self {
        Self {
            cells: Some(*cells),
            held: 0,
            chains,
            capacity: ChainLen::up_to(cells.size().min(CAP)).get(),
            refused: 0,
        }
    }

    /// A staging of no buffers, which refuses every chain: that of a link its session had no
    /// buffers for.
    pub fn none() -> Self {
        Self {
            cells: None,
            held: 0,
            chains: 0,
            capacity: 0,
            refused: 0,
        }
    }

    /// The longest chain the staging takes.
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// How many chains this staging refused a buffer to since it was made: every buffer of its
    /// table held, its own chains at their count, or no table to claim from. The Router answers
    /// each as pool exhaustion and drops the chain's message, so this is the count a session
    /// reads those drops by.
    pub const fn refused(&self) -> u64 {
        self.refused
    }

    /// A buffer of the table for a chain that starts; `None` where the table has none free or the
    /// staging's chains are at their count.
    fn claim(&mut self) -> Option<LentChain<F>> {
        if self.held >= self.chains {
            return None;
        }
        let buf = self.cells?.lend()?;
        // Below the count of its chains.
        self.held = self.held.wrapping_add(1);
        Some(LentChain {
            buf,
            len: ChainLen::NONE,
            reserved: ChainLen::NONE,
        })
    }
}

// A chain dropped with its row gave its buffer back to the table itself: the staging's own count
// alone is behind.
impl<const SLOTS: usize, const CAP: usize, F: CellFlag> ReclaimsChains<SLOTS, CAP>
    for LentStaging<SLOTS, CAP, F>
{
    fn reclaim(&mut self) {
        self.held = 0;
    }
}

impl<const SLOTS: usize, const CAP: usize, F: CellFlag> ChainStaging<SLOTS, CAP>
    for LentStaging<SLOTS, CAP, F>
{
    type Chain = LentChain<F>;
    type Flag = F;

    fn acquire(&mut self) -> Option<Self::Chain> {
        let chain = self.claim();
        if chain.is_none() {
            self.refused = self.refused.saturating_add(1);
        }
        chain
    }

    /// Dropped, the chain's buffer is its table's again, for the next chain of any link of the
    /// session.
    fn release(&mut self, _chain: Self::Chain) {
        self.held = self.held.saturating_sub(1);
    }

    fn append(&mut self, chain: &mut Self::Chain, payload: &[u8]) -> Result<(), StagingError> {
        if !self.fits(chain, payload.len()) {
            return Err(StagingError::ChainCapExceeded);
        }
        self.append_fitted(chain, payload)
    }

    fn append_fitted(
        &mut self,
        chain: &mut Self::Chain,
        payload: &[u8],
    ) -> Result<(), StagingError> {
        let start = chain.len.get();
        let end = ChainLen::of(start.saturating_add(payload.len()))?;
        // `fits` held the end to the capacity, which is at most the buffer's length; the buffer's
        // own bound is still read, so no byte lands past it whatever was asked. The place is taken
        // as the payload's own length past the staged end, so the copy's length check is one the
        // compiler sees hold, and no panic of a length mismatch (with the formatting of its
        // message) is linked for it.
        let into = chain
            .buf
            .as_mut_slice()
            .get_mut(start..)
            .and_then(|rest| rest.get_mut(..payload.len()))
            .ok_or(StagingError::ChainCapExceeded)?;
        into.copy_from_slice(payload);
        chain.len = end;
        Ok(())
    }

    fn staged_len(&self, chain: &Self::Chain) -> usize {
        chain.len.get()
    }

    /// The chain's buffer, taken out of the staging with what was staged in it: the chain's place
    /// is free for the next chain at once, and the buffer is its table's again when the keeper
    /// drops it, so a chain started meanwhile claims another buffer of the table.
    fn keep(&mut self, chain: Self::Chain) -> Result<KeptBytes<F>, Self::Chain> {
        self.held = self.held.saturating_sub(1);
        Ok(KeptBytes::of(chain.buf, chain.len.get()))
    }

    fn bytes<'a>(&'a self, chain: &'a Self::Chain) -> &'a [u8] {
        let staged = chain.buf.as_slice().get(..chain.len.get());
        staged.unwrap_or_default()
    }

    fn bytes_mut<'a>(&'a mut self, chain: &'a mut Self::Chain) -> &'a mut [u8] {
        let staged = chain.buf.as_mut_slice().get_mut(..chain.len.get());
        staged.unwrap_or_default()
    }

    fn fits(&self, chain: &Self::Chain, len: usize) -> bool {
        chain
            .len
            .get()
            .checked_add(len)
            .is_some_and(|total| total <= self.capacity)
    }

    fn buf<'a>(
        &'a mut self,
        chain: &'a mut Self::Chain,
        want: usize,
    ) -> Result<&'a mut [u8], StagingError> {
        if !self.fits(chain, want) {
            return Err(StagingError::ChainCapExceeded);
        }
        let reserved = ChainLen::of(want)?;
        let start = chain.len.get();
        let end = start.wrapping_add(want);
        let lent = chain
            .buf
            .as_mut_slice()
            .get_mut(start..end)
            .ok_or(StagingError::ChainCapExceeded)?;
        chain.reserved = reserved;
        Ok(lent)
    }

    fn commit(&mut self, chain: &mut Self::Chain, filled: usize) -> Result<(), StagingError> {
        if filled > chain.reserved.get() {
            return Err(StagingError::ChainCapExceeded);
        }
        // The buffer never grew for the reservation, so what was filled is what the chain gains.
        // What was filled is at most what was reserved, which `fits` held to the capacity.
        chain.len = ChainLen::of(chain.len.get().wrapping_add(filled))?;
        chain.reserved = ChainLen::NONE;
        Ok(())
    }

    fn available(&self) -> usize {
        let free = self
            .cells
            .map_or(0, |cells| cells.capacity().saturating_sub(cells.in_use()));
        self.chains.saturating_sub(self.held).min(free)
    }

    // Out of line: the reader's question before a fragment's ingest and the face's question
    // whether its held input is read again both ask it, and each would carry the table's walk.
    #[inline(never)]
    fn has_room(&self) -> bool {
        self.held < self.chains && self.cells.is_some_and(|cells| cells.has_free())
    }
}

/// An arena whose chains each take a buffer of a table of the allocator's buffers when their first
/// fragment arrives ([`HeapByteCells`]), as long as the session's bound on a rejoined message, and
/// give it back when they end, completed, aborted or timed out: the chains of a session whose
/// tables take their memory on use ([`OnUse`](crate::bounded::OnUse)). The table is the session's,
/// its Routers share it as they share a lent table, and its count is the lent table's, so a chain
/// is refused where a [`LentStaging`] over a table of the same count refuses it: a chain that
/// finds every buffer of the table out, by this staging's chains, another's or a message kept, or
/// this staging's own chains at their count, or whose buffer the allocator refuses, is refused as
/// pool exhaustion, which the Router answers by dropping the chain and the session counts
/// ([`Self::refused`]), as zenoh-pico drops a chain whose buffer it cannot allocate
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `*dbuf = _z_wbuf_make(Z_FRAG_MAX_SIZE, false);`). It holds no buffer while no chain is open,
/// and a chain never grows its buffer, so a chain is refused at its start or not at all.
///
/// A completed chain kept by its delivery ([`ChainStaging::keep`]) takes its buffer with it: the
/// chain's place is free at once and the buffer is the delivery's, out of the table until the
/// [`KeptBytes`] drop, as a lent table's cell is. [`ChainStaging::available`] is the smaller of
/// the chains it may still open and the buffers its table has free. `F` is the form of the
/// table's counts, the session's, so the stagings of faces stepped on several threads share it.
#[cfg(feature = "alloc")]
pub struct OwnStaging<const SLOTS: usize, const CAP: usize, F: CellFlag = Cell<bool>> {
    /// The table a chain takes its buffer from.
    cells: HeapByteCells<F>,
    /// How many of its chains hold a buffer now.
    held: usize,
    /// The most chains open at once: at most `SLOTS`, or what the peers that share the staging hold
    /// together ([`Self::shared`]).
    chains: usize,
    /// The longest chain, at most `CAP`: a buffer's length.
    capacity: usize,
    /// The chains refused a buffer ([`Self::refused`]).
    refused: u64,
}

/// One chain's staging in an [`OwnStaging`]: its buffer, whose room for the staging's capacity
/// was taken when the chain started, and what of it the chain staged.
#[cfg(feature = "alloc")]
pub struct OwnChain<F: CellFlag = Cell<bool>> {
    /// What the chain staged, in a buffer of its table.
    buf: OwnBuf<F>,
    /// Bytes handed out by the most recent [`ChainStaging::buf`] and not yet resolved by
    /// [`ChainStaging::commit`]; see [`HeapChain`]'s field.
    reserved: usize,
}

#[cfg(feature = "alloc")]
impl<const SLOTS: usize, const CAP: usize, F: CellFlag> OwnStaging<SLOTS, CAP, F> {
    /// A staging of at most `chains` chains open at once, at most `SLOTS`, each taking a buffer
    /// of `cells` when it starts, held to `CAP`. Nothing is taken now.
    pub fn over(cells: &HeapByteCells<F>, chains: usize) -> Self {
        Self::shared(cells, chains.min(SLOTS))
    }

    /// A staging several peers claim their buffers of ([`LentStaging::shared`]).
    pub fn shared(cells: &HeapByteCells<F>, chains: usize) -> Self {
        Self {
            cells: cells.clone(),
            held: 0,
            chains,
            capacity: cells.size().min(CAP),
            refused: 0,
        }
    }

    /// The longest chain the staging takes.
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// How many chains this staging refused a buffer to since it was made: every buffer of its
    /// table out, its chains at their count, or a buffer the allocator refused. Read as
    /// [`LentStaging::refused`] is.
    pub const fn refused(&self) -> u64 {
        self.refused
    }

    /// A buffer of the table for a chain that starts; `None` where the staging's chains are at
    /// their count, the table has none free or the allocator refuses the room.
    fn take(&mut self) -> Option<OwnChain<F>> {
        if self.held >= self.chains {
            return None;
        }
        let buf = self.cells.claim()?;
        // Below the count of its chains.
        self.held = self.held.wrapping_add(1);
        Some(OwnChain { buf, reserved: 0 })
    }
}

// A chain dropped with its row gave its buffer back to the table itself: the staging's own count
// alone is behind.
#[cfg(feature = "alloc")]
impl<const SLOTS: usize, const CAP: usize, F: CellFlag> ReclaimsChains<SLOTS, CAP>
    for OwnStaging<SLOTS, CAP, F>
{
    fn reclaim(&mut self) {
        self.held = 0;
    }
}

#[cfg(feature = "alloc")]
impl<const SLOTS: usize, const CAP: usize, F: CellFlag> ChainStaging<SLOTS, CAP>
    for OwnStaging<SLOTS, CAP, F>
{
    type Chain = OwnChain<F>;
    type Flag = F;

    fn acquire(&mut self) -> Option<Self::Chain> {
        let chain = self.take();
        if chain.is_none() {
            self.refused = self.refused.saturating_add(1);
        }
        chain
    }

    /// Dropped, the chain's buffer is its table's again and its memory the allocator's.
    fn release(&mut self, _chain: Self::Chain) {
        self.held = self.held.saturating_sub(1);
    }

    fn append(&mut self, chain: &mut Self::Chain, payload: &[u8]) -> Result<(), StagingError> {
        if !self.fits(chain, payload.len()) {
            return Err(StagingError::ChainCapExceeded);
        }
        self.append_fitted(chain, payload)
    }

    fn append_fitted(
        &mut self,
        chain: &mut Self::Chain,
        payload: &[u8],
    ) -> Result<(), StagingError> {
        // Within the room taken when the chain started, so the buffer does not grow.
        if chain.buf.append(payload) {
            Ok(())
        } else {
            Err(StagingError::ChainCapExceeded)
        }
    }

    /// The chain's buffer, taken out of the staging with what was staged in it: the chain's place
    /// is free at once, and the buffer is its table's again when the keeper drops it, so a chain
    /// started meanwhile takes another of the table's buffers. A form that keeps no heap buffer
    /// ([`CellFlag::Own`]) hands the chain back, read where it lies.
    fn keep(&mut self, chain: Self::Chain) -> Result<KeptBytes<F>, Self::Chain> {
        let OwnChain { buf, reserved } = chain;
        match <F::Own as KeptOwn<F>>::keep(buf) {
            Ok(kept) => {
                self.held = self.held.saturating_sub(1);
                Ok(KeptBytes::own(kept))
            }
            Err(buf) => Err(OwnChain { buf, reserved }),
        }
    }

    /// The chain's buffer, moved into shared storage with no copy: the reassembled bytes are the
    /// buffer the fragments were written into, and the chain's place and the table's count are
    /// free at once, the buffer the application's for as long as it keeps a range of it, as a
    /// heap arena's buffer is ([`HeapStaging`]'s `lend`).
    #[cfg(feature = "rx-shared-bytes")]
    fn lend(&mut self, chain: Self::Chain) -> Result<crate::link::RxBytes, Self::Chain> {
        self.held = self.held.saturating_sub(1);
        Ok(crate::link::RxBytes::lend(chain.buf.into_vec()))
    }

    fn bytes<'a>(&'a self, chain: &'a Self::Chain) -> &'a [u8] {
        chain.buf.as_slice()
    }

    fn bytes_mut<'a>(&'a mut self, chain: &'a mut Self::Chain) -> &'a mut [u8] {
        chain.buf.as_mut_slice()
    }

    fn fits(&self, chain: &Self::Chain, len: usize) -> bool {
        chain
            .buf
            .as_slice()
            .len()
            .checked_add(len)
            .is_some_and(|total| total <= self.capacity)
    }

    fn buf<'a>(
        &'a mut self,
        chain: &'a mut Self::Chain,
        want: usize,
    ) -> Result<&'a mut [u8], StagingError> {
        if !self.fits(chain, want) {
            return Err(StagingError::ChainCapExceeded);
        }
        // `fits` held the end to the capacity, within the room the chain took.
        let tail = chain
            .buf
            .lend_tail(want)
            .ok_or(StagingError::ChainCapExceeded)?;
        chain.reserved = want;
        Ok(tail)
    }

    fn commit(&mut self, chain: &mut Self::Chain, filled: usize) -> Result<(), StagingError> {
        if filled > chain.reserved {
            return Err(StagingError::ChainCapExceeded);
        }
        // The reservation was materialised to lend it out, so what was not filled is given back.
        let unused = chain.reserved.saturating_sub(filled);
        let kept = chain.buf.as_slice().len().saturating_sub(unused);
        chain.buf.truncate(kept);
        chain.reserved = 0;
        Ok(())
    }

    fn available(&self) -> usize {
        let free = self.cells.capacity().saturating_sub(self.cells.in_use());
        self.chains.saturating_sub(self.held).min(free)
    }
}

/// An arena whose chains are ALWAYS heap buffers, whatever `bounded-heapless`
/// says.
///
/// [`HeapStaging`] stages into [`crate::bounded::BoundedVec`], and so follows
/// that type's backing: a growable heap buffer on the `alloc` backing, a fixed
/// `CAP`-byte array held inline once a final MCU binary turns
/// `bounded-heapless` on. That is right for a Router on that MCU, which asked
/// for its memory to be fixed. It is wrong for a reader that only ever runs on a
/// host: with `CAP` at 64 KiB the inline array put about half a mebibyte of
/// empty slots inside every passive session, built and moved on the stack, and
/// a debug build ran a thread's stack out constructing one. This arena keeps the
/// heap trade wherever it is used: an idle chain costs nothing and a live one
/// costs what it staged.
///
/// `CAP` is enforced here, as [`HeapStaging`] enforces it on its growable
/// backing, because a heap buffer would otherwise grow past it.
#[cfg(feature = "alloc")]
pub struct VecStaging<const SLOTS: usize, const CAP: usize> {
    /// Handles currently out, for [`ChainStaging::available`]'s leak check.
    outstanding: usize,
}

/// One chain's staging in a [`VecStaging`]: a heap buffer.
#[cfg(feature = "alloc")]
pub struct VecChain<const CAP: usize> {
    buf: alloc::vec::Vec<u8>,
    /// Bytes handed out by the most recent [`ChainStaging::buf`] and not yet
    /// resolved by [`ChainStaging::commit`]; see [`HeapChain`]'s field.
    reserved: usize,
}

#[cfg(feature = "alloc")]
impl<const SLOTS: usize, const CAP: usize> BuildsOwnStorage<SLOTS, CAP> for VecStaging<SLOTS, CAP> {
    fn new() -> Self {
        Self { outstanding: 0 }
    }
}

#[cfg(feature = "alloc")]
impl<const SLOTS: usize, const CAP: usize> ChainStaging<SLOTS, CAP> for VecStaging<SLOTS, CAP> {
    type Chain = VecChain<CAP>;
    type Flag = Cell<bool>;

    fn acquire(&mut self) -> Option<Self::Chain> {
        if self.outstanding >= SLOTS {
            return None;
        }
        self.outstanding = self.outstanding.saturating_add(1);
        Some(VecChain {
            buf: alloc::vec::Vec::new(),
            reserved: 0,
        })
    }

    fn release(&mut self, _chain: Self::Chain) {
        self.outstanding = self.outstanding.saturating_sub(1);
    }

    fn append(&mut self, chain: &mut Self::Chain, payload: &[u8]) -> Result<(), StagingError> {
        if chain.buf.len().saturating_add(payload.len()) > CAP {
            return Err(StagingError::ChainCapExceeded);
        }
        chain.buf.extend_from_slice(payload);
        Ok(())
    }

    fn bytes<'a>(&'a self, chain: &'a Self::Chain) -> &'a [u8] {
        &chain.buf
    }

    fn buf<'a>(
        &'a mut self,
        chain: &'a mut Self::Chain,
        want: usize,
    ) -> Result<&'a mut [u8], StagingError> {
        let start = chain.buf.len();
        let end = start
            .checked_add(want)
            .filter(|end| *end <= CAP)
            .ok_or(StagingError::ChainCapExceeded)?;
        chain.reserved = want;
        chain.buf.resize(end, 0);
        chain
            .buf
            .get_mut(start..end)
            .ok_or(StagingError::ChainCapExceeded)
    }

    fn commit(&mut self, chain: &mut Self::Chain, filled: usize) -> Result<(), StagingError> {
        if filled > chain.reserved {
            return Err(StagingError::ChainCapExceeded);
        }
        let unused = chain.reserved.saturating_sub(filled);
        chain.buf.truncate(chain.buf.len().saturating_sub(unused));
        chain.reserved = 0;
        Ok(())
    }

    fn available(&self) -> usize {
        SLOTS.saturating_sub(self.outstanding)
    }

    /// The chain's buffer, moved into shared storage with no copy, on every
    /// backing: the buffer is a heap one here whatever the build.
    #[cfg(feature = "rx-shared-bytes")]
    fn lend(&mut self, chain: Self::Chain) -> Result<crate::link::RxBytes, Self::Chain> {
        self.outstanding = self.outstanding.saturating_sub(1);
        Ok(crate::link::RxBytes::lend(chain.buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain's length is read back as it was made, up to the longest, and one past that is
    /// refused rather than cut, and bounds a buffer to the longest. Turned red by a length made with a
    /// cast (`ChainLen::of`, `ChainLen::up_to`).
    #[test]
    fn a_length_a_chain_cannot_hold_is_refused() {
        for len in [0, 1, 0x1_0000, ChainLen::MOST.get()] {
            assert_eq!(ChainLen::of(len).map(ChainLen::get), Ok(len));
            assert_eq!(ChainLen::up_to(len).get(), len);
        }
        #[cfg(target_pointer_width = "64")]
        for past in [ChainLen::MOST.get() + 1, usize::MAX] {
            assert_eq!(ChainLen::up_to(past).get(), ChainLen::MOST.get());
            assert_eq!(
                ChainLen::of(past).map(ChainLen::get),
                Err(StagingError::ChainCapExceeded)
            );
        }
    }
}
