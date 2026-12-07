// SCE-GENERATED — DO NOT EDIT
// source-hash: 56cdd99a7e80c40b7541b0458889e9339d6d8a31836bb7ed3a682e30ca2482a3
// source: reassembly_pool_ap.scxml
// SCE-MAP: reassembly_pool_ap.scxml:67 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="buffer-pool")
// Runtime: sce_portable_bytes (`SlotIndex`, the one generational index of SCE).
// A crate that includes this file names `sce-portable-bytes` among its own
// dependencies: the file names it by its absolute path, which a re-export
// through another crate does not answer, so without it the `pub use` fails
// with E0432.
// Do not edit — regenerate from the source SCXML file.
//
// SCE Protocol-Synthesis RFC §synth-5-E DMA-aligned slot table with the seven-state
// lifecycle FSM (free/cpu-mut/dma-armed-{tx,rx}/dma-busy-{tx,rx}/
// cpu-ref) and phantom-typed `Slot<S>` author API per §synth-5-E.
// The eleven legal transitions are pinned in
// `sce-build/src/forge/buffer_pool_fsm.rs` and mirrored here as
// `STATE_COUNT` / `TRANSITION_COUNT` constants.
//
// C5 cache-maintenance pinning (cache-policy: maintain): emits
// `sce_dcache_clean_by_addr` before `link_arm_tx` (§synth-5-E)
// and `sce_dcache_invalidate_by_addr` on `link_arm_rx`
// gated on `platform.has_speculative_prefetch` (§synth-5-E). Per §synth-5-E,
// these calls are FSM-driven; author authoring of the cache trio via
// `<sce:extern>` is rejected at parse time
// (`pool/cache-maintenance-misplaced`). The 3 cache extern
// declarations also auto-flow into the `<snake>_externs.rs`
// sidecar via the parser's auto-inject hook so deploy reviewers
// see the dependency surface in one place.
//
// Generated from document `reassembly_pool_ap` with section `heap`,
// alignment `64`, cache-policy `none`.
//
// Total outside `#[cfg(test)]`: no indexing, no unchecked arithmetic,
// no unwrap, expect or panic. A consumer denies `clippy::indexing_slicing`,
// `clippy::arithmetic_side_effects` and the rest of the panic-free lint
// set on the crate that holds this file, and a pool sits on the DMA path,
// where a panic is a stopped device. Slot tables are reached through
// `SlotNo`, a type with no value out of range, rather than through a
// `usize` and a bounds check.
//
// docs/adr/0111 D4: the pool's storage type decides what it keeps, as a map's
// storage does (docs/adr/0154). A pool over storage the caller holds (`over`,
// `Over<'a>`, a `&'static mut` buffer the program owns among them) lends at
// run time: a run-time count of slots of a run-time length under the build
// bounds, with a headroom in front of a frame, a lent slot named by
// `SlotIndex`, the one generational index of SCE (`sce_portable_bytes`,
// docs/adr/0154 D2 and docs/adr/0111 D4 as amended 2026-12-05: a 64-bit
// generation, and a slot that would wrap it retired), `&self` for every
// transition over a book whose words `<sce:sharing>` chooses, and a received
// slot lent to the events of its frame. The pool over its own storage
// (`Owned`) lends every slot whole: it is the slots' bytes and one state byte
// per slot, its handle is the slot's number, and its transitions take
// `&mut self`, so it pays for none of that (`Storage`); only a `shared`
// pool's own storage keeps the atomic book, since a driver context moves its
// slots too.


use core::marker::PhantomData;

/// Number of slots (`<sce:slot-count>`): every slot of a pool that lends them
/// whole, and the bound `B` a lending pool reserves its book for at build
/// (docs/adr/0111 D4), which is made with a run-time count up to it.
pub const SLOT_COUNT: usize = 32;

/// Bytes per slot (`<sce:slot-size>`): the length of every slot of a pool
/// that lends them whole, and the bound `S` of a lending pool, whose storage
/// is cut into slots of a run-time length up to it and whose lendings each name
/// a length up to that.
pub const SLOT_SIZE: usize = 1048576;

/// SRAM region name (`<sce:section>`), round-tripped so downstream
/// tooling can read it without re-parsing the SCXML.
///
/// The Rust emit does not place the pool in this region, and the
/// constant is not a hook for doing so. The C11 emit places its
/// storage with `__attribute__((section))` because storage there is a
/// file-static array of bytes and nothing else; the Rust pool that owns
/// its storage holds it inline alongside its states, and the region the
/// sidecar linker fragment declares is `(NOLOAD)` — nothing initialises
/// it. Putting that whole struct there would leave the states reading
/// whatever SRAM held at reset.
///
/// A deployment that needs the slots in this region places a static of
/// bytes there and makes the pool over it (`over`, docs/adr/0111 D4): the
/// bytes lie in the region and the book stays wherever the pool lies,
/// all zero when empty.
pub const SECTION: &'static str = "heap";

/// DMA alignment in bytes (`<sce:alignment>`). Carried into the slot
/// type's `#[repr(align)]` below, so it is the alignment of every
/// slot rather than a number the pool merely reports. Non-powers of
/// two and a `slot-size` that is not a multiple of this are rejected
/// at parse time.
pub const ALIGNMENT: u32 = 64;

/// DMA channel binding (`<sce:dma-channel>`). Empty when the pool is
/// purely CPU-managed.
pub const DMA_CHANNEL: &'static str = "";

/// Cache policy (`<sce:cache-policy>`) — `maintain` / `non-cacheable`
/// / `none`. C5 wires the maintenance calls below when this is
/// `maintain`; the other two policies emit no maintenance calls.
pub const CACHE_POLICY: &'static str = "none";

/// How the pool is shared (`<sce:sharing>`, docs/adr/0111 D4): `owner`, a
/// book of plain cells moved by whoever holds the drive, or `shared`, a
/// book of atomics that a driver context moves too.
pub const SHARING: &'static str = "owner";
/// Number of declared lifecycle states. Mirrors
/// `forge::buffer_pool_fsm::STATE_COUNT` — the seven states from
/// spec §synth-5-E.
pub const STATE_COUNT: usize = 7;

/// Number of declared lifecycle transitions. Mirrors
/// `forge::buffer_pool_fsm::TRANSITION_COUNT` — the eleven legal
/// edges from spec §synth-5-E.
pub const TRANSITION_COUNT: usize = 11;
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Reassembly variant per-slot state (RFC §synth-5-M
// + 2881-2893). The reassembly variant of §synth-5-E (`<sce:variant>reassembly`)
// extends the slot table with three additional per-slot fields the
// author-level Fragment FSM (RFC §synth-5-M, lives in
// downstream SCXML statechart) consumes:
//   - `bitmap: [u32; FRAGMENT_BITMAP_WORDS]` — fragment-index bitmap
//     marking each received fragment; bitmap width derived from
//     `<sce:max-fragments-per-message>` (RFC §synth-5-M).
//   - `deadline: u64` — per-slot reassembly deadline in raw ticks /
//     ms; `<sce:reassembly-timeout-ms>` (RFC §synth-5-M) drives
//     the timer the FSM's `Receiving → TimedOut` edge consumes
//     (`docs/reassembly-fsm.md` §2.4.5).
//   - `peer_id: PeerId` — handshake-derived ZID (RFC §synth-5-M).
//     Reassembly is forbidden on non-`established_session`
//     links by the cross-doc validator
//     `reassembly/untrusted-link-binding`, so the peer-id is always
//     the 16-byte ZID — never the spoofable wire source address.
//     The `reassembly/peer-id-not-zid-on-established-session`
//     codegen self-check enforces this template invariant per RFC
//     §synth-5-M.
//
// Quota enforcement (RFC §synth-5-M) lives in the author
// SCXML algorithm (`<scxml sce:kind="algorithm">`) that walks the
// slot table at `Fragment.First` arrival — it is intentionally NOT
// emitted from the pool template (O(slot_count) bounded loop fits
// `mode="static"` WCET; no runtime infrastructure needed in the
// codegen output). Same for fragment-index marking and
// completion-detection: those live in the author FSM body.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// Bitmap word count per reassembly slot — `ceil(max-fragments-per-message / 32)`.
/// Width pinned to `u32` (4 bytes) at the size assertion below; using
/// platform-natural `usize` would break the wire-shape invariant the
/// runtime metadata layer relies on.
///
/// `div_ceil` rather than `(n + 31) / 32`: the spelled-out form is an
/// addition the panic-free lint set refuses (and `clippy::manual_div_ceil`
/// besides), and `usize::div_ceil` is a `const fn` since Rust 1.73.
pub const FRAGMENT_BITMAP_WORDS: usize = usize::div_ceil(44, 32);

/// `<sce:max-fragments-per-message>` (RFC §synth-5-M) — the
/// closed cap a reassembled message's fragment count cannot exceed
/// (worst-case message must complete within the bitmap width).
pub const MAX_FRAGMENTS_PER_MESSAGE: u32 = 44;

/// `<sce:reassembly-timeout-ms>` (RFC §synth-5-M) — per-slot
/// deadline value in milliseconds, written into `ReassemblySlot.deadline`
/// at `Fragment.First` arrival.
pub const REASSEMBLY_TIMEOUT_MS: u32 = 500;

/// `<sce:per-peer-quota>` (RFC §synth-5-M) — caps
/// the in-flight reassembly slots a single peer (keyed by ZID) may
/// hold. Consumed by the SCXML-side per-peer quota algorithm; this
/// constant exposes the configured cap so the algorithm doesn't have
/// to round-trip through the deploy.yaml.
pub const PER_PEER_QUOTA: u32 = 8;

/// Handshake-derived peer identifier — 16-byte Zenoh ZID (RFC §synth-5-M).
/// The `reassembly/peer-id-not-zid-on-established-
/// session` codegen self-check (RFC §synth-5-M) enforces
/// that this declaration emits the `[u8; 16]` byte-array shape on
/// every reassembly-variant pool — wire-source typedefs would silently
/// inherit UDP source-IP spoofing exposure. Reverse-linkage:
/// the validator reads the marker below instead of scanning for the
/// literal `pub type PeerId = [u8; 16]` declaration.
// SCE-EMIT: kind=reassembly.peer-id-zid
pub type PeerId = [u8; 16];

/// Per-slot reassembly state — RFC §synth-5-M. Author SCXML
/// FSM bodies (`docs/reassembly-fsm.md`) reach into `bitmap` and
/// `deadline` directly; `peer_id` is matched on `Fragment.Continue`
/// / `Final` to bind continuation fragments to the originating ZID.
#[repr(C)]
pub struct ReassemblySlot {
    /// Fragment-index bitmap. Bit `i` (LSB-first across words) marks
    /// fragment index `i` as received. RFC §synth-5-M.
    pub bitmap: [u32; FRAGMENT_BITMAP_WORDS],
    /// Per-slot reassembly deadline (raw ms ticks). RFC §synth-5-M.
    pub deadline: u64,
    /// Originating peer ZID. RFC §synth-5-M.
    pub peer_id: PeerId,
}

// Drift guards — pin the FRAGMENT_BITMAP_WORDS+deadline wire shape
// so a future port to 16-bit / 64-bit `usize` cores or a "smarter"
// bitmap type does not silently re-define the per-slot layout the
// author FSM and the cross-language tracing path observe.
const _: () = assert!(
    core::mem::size_of::<u32>() == 4,
    "fragment-index bitmap word is fixed to u32 (4 bytes) per RFC §synth-5-M",
);
const _: () = assert!(
    core::mem::size_of::<u64>() == 8,
    "reassembly slot deadline is fixed to u64 (8 bytes) per RFC §synth-5-M",
);
const _: () = assert!(
    core::mem::size_of::<PeerId>() == 16,
    "reassembly slot peer-id is fixed to 16-byte ZID per RFC §synth-5-M",
);
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Slot lifecycle state — runtime tag value (mirrors C11 enum)
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// One of the seven slot ownership states. Discriminants match the
/// C11 backend's `sce_slot_state_t` enum so cross-language tracing
/// over a single binary representation stays consistent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SlotState {
    Free = 0,
    CpuMut = 1,
    DmaArmedTx = 2,
    DmaBusyTx = 3,
    DmaArmedRx = 4,
    DmaBusyRx = 5,
    CpuRef = 6,
}

impl SlotState {
    /// The state a book word holds in its low bits, or `None` for bits no
    /// state has.
    fn from_bits(bits: u32) -> Option<Self> {
        match bits & STATE_BITS {
            0 => Some(Self::Free),
            1 => Some(Self::CpuMut),
            2 => Some(Self::DmaArmedTx),
            3 => Some(Self::DmaBusyTx),
            4 => Some(Self::DmaArmedRx),
            5 => Some(Self::DmaBusyRx),
            6 => Some(Self::CpuRef),
            _ => None,
        }
    }

    /// This state as the low bits of a book word.
    const fn bits(self) -> u32 {
        self as u32
    }
}

/// The bits of a book word that hold its `SlotState`.
const STATE_BITS: u32 = 0x07;

/// Set while a transition that frees a slot no handle holds is under way:
/// whoever set it is the one context moving the slot.
const CLAIM: u32 = 0x20;

/// Set while a receive slot is lent to the events of its frame and the
/// outputs that borrow from it (docs/adr/0111 D4). How many hold it is the
/// slot's `holds` word.
const LENT: u32 = 0x40;

/// Set while a slot's handle has been given up for its `SlotIndex`
/// ([`Slot::into_index`]) and cleared by the [`ReassemblyPoolAp::reclaim`] that
/// rebuilds it, so an index rebuilds at most one handle.
const PARKED: u32 = 0x80;

/// The book word of a retired slot (docs/adr/0111 D4, as amended 2026-12-05):
/// one freed at the generation before [`SlotIndex::RETIRED`]. Its state bits
/// are the ones no `SlotState` has, so no lending takes it again, no edge
/// matches it, and the pool counts it neither free nor in a state: it stays out
/// for the pool's life, so no index ever names it twice at one generation.
const RETIRED: u32 = STATE_BITS;

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// The book's words (`<sce:sharing>`, docs/adr/0111 D4)
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// One word of the book. The pool is the `owner`'s: whoever holds the drive
/// uses it alone, so a word is a plain cell, a transition is a load and a
/// store, and the pool is not `Sync`.
type Word = core::cell::Cell<u32>;

fn word_load(word: &Word) -> u32 {
    word.get()
}

fn word_store(word: &Word, value: u32) {
    word.set(value);
}

/// Replace `from` with `to` when the word holds `from`, and say whether it did.
fn word_cas(word: &Word, from: u32, to: u32) -> bool {
    if word.get() == from {
        word.set(to);
        true
    } else {
        false
    }
}

/// A slot's generation (docs/adr/0111 D4, as amended 2026-12-05): 64 bits, as
/// [`SlotIndex`] carries it, written only by the one context returning the slot
/// to `free` and read by every context that checks an index against it.
/// The pool is the `owner`'s: a plain cell, as every word of its book is.
type GenerationWord = core::cell::Cell<u64>;

const fn generation_word(value: u64) -> GenerationWord {
    GenerationWord::new(value)
}

fn generation_load(word: &GenerationWord) -> u64 {
    word.get()
}

fn generation_store(word: &GenerationWord, value: u64) {
    word.set(value);
}

/// Add one to a counting word, wrapping.
fn word_bump(word: &Word) {
    loop {
        let seen = word_load(word);
        if word_cas(word, seen, seen.wrapping_add(1)) {
            return;
        }
    }
}

/// One slot's line of the book. Every word is zero for a slot that has never
/// been lent, which is what makes an empty pool all zero bytes.
struct Entry {
    /// The slot's `SlotState` in `STATE_BITS`, with `CLAIM`, `LENT` and
    /// `PARKED` above it, or `RETIRED`.
    state: Word,
    /// Advanced each time the slot returns to `free`, so a `SlotIndex` names
    /// the one lending it was taken from; `SlotIndex::RETIRED` once retired.
    generation: GenerationWord,
    /// The length the lending named: the slot is this many bytes long while
    /// it is out.
    len: Word,
    /// The bytes at the slot's start kept for a prefix the link writes when it
    /// takes the slot.
    headroom: Word,
    /// The bytes of the frame the holder armed, after the headroom.
    frame: Word,
    /// While the slot is lent to events: how many events and outputs hold it.
    holds: Word,
}

impl Entry {
    const fn new() -> Self {
        Self {
            state: Word::new(0),
            generation: generation_word(0),
            len: Word::new(0),
            headroom: Word::new(0),
            frame: Word::new(0),
            holds: Word::new(0),
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Phantom-marker zero-sized types for `Slot<S>`.
// Each marker corresponds to a SlotState. Authors cannot construct
// `Slot<S>` directly because its fields are private to this module;
// the only ways to obtain one are through pool methods like
// `pool_acquire_for_encode` (free → cpu-mut), `link_arm_rx`
// (free → dma-armed-rx) and `reclaim`.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// Phantom marker for `SlotState::CpuMut`.
/// Held by author code while the slot is in exclusive
/// CPU-write state.
#[derive(Debug)]
pub struct CpuMut;

impl Held for CpuMut {
    const STATE: SlotState = SlotState::CpuMut;
}

/// Phantom marker for `SlotState::DmaArmedRx`.
/// Returned from `link_arm_rx` so the author can register the
/// slot index with the peripheral's RX descriptor. Hand it to
/// `dma_start_rx` when the peripheral begins writing.
#[derive(Debug)]
pub struct DmaArmedRx;

impl Held for DmaArmedRx {
    const STATE: SlotState = SlotState::DmaArmedRx;
}

/// Phantom marker for `SlotState::CpuRef`.
/// Held by author code while the slot is in shared CPU-read
/// state (post-RX-IRQ).
#[derive(Debug)]
pub struct CpuRef;

impl Held for CpuRef {
    const STATE: SlotState = SlotState::CpuRef;
}

/// A state a handle can hold a slot in: the state [`ReassemblyPoolAp::reclaim`]
/// checks a slot is in before it rebuilds the handle.
pub trait Held {
    /// The state this marker names.
    const STATE: SlotState;
}

/// Phantom-typed slot handle. The state parameter `S` is one of the
/// marker types above. Since its fields are private, code outside this
/// generated module cannot fabricate a `Slot<S>`; every legal
/// transition flows through methods that consume `self` (so the old
/// state's handle is invalidated by Rust's move semantics) and
/// return the new state's handle when the author retains it.
///
/// `G` is what the handle carries of its slot's lending (docs/adr/0111 D4,
/// `Storage::Generation`): `u64`, the generation of the lending, for a
/// slot of a pool that lends at run time, and `()` for one of a pool that
/// lends every slot whole, whose handle is then the slot's number and no
/// larger. The default is the handle of the pool over its own storage
/// (`()` here: `()` unless the pool is `shared`).
///
/// Silently dropping a `Slot<CpuMut>` or `Slot<CpuRef>` leaks the
/// underlying slot — the `#[must_use]` attribute makes rustc warn
/// when this happens at the lexical level.
#[must_use = "Slot must be returned via pool_return or handed off via link_arm_tx; dropping silently leaks the slot per §synth-5-E"]
pub struct Slot<S, G = ()> {
    no: SlotNo,
    generation: G,
    _state: PhantomData<fn() -> S>,
}

impl<S> Slot<S, ()> {
    /// Pool index of this slot. Read-only; useful for tracing and
    /// for writing a peripheral's DMA descriptor (e.g., for
    /// `Slot<DmaArmedRx>`).
    pub fn idx(&self) -> usize {
        self.no.index()
    }
}

impl<S> Slot<S, u64> {
    /// This slot's name across an interface: its number and the generation
    /// of this lending (docs/adr/0111 D4). Useful for tracing and for a
    /// peripheral's descriptor; reading it gives nothing up, which
    /// [`Slot::into_index`] does.
    pub fn index(&self) -> SlotIndex {
        SlotIndex::new(self.no.number(), self.generation)
    }
}

impl<S: Held> Slot<S, u64> {
    /// Give the handle up for its index, which can cross a trait object or a
    /// C ABI where the handle cannot. [`ReassemblyPoolAp::reclaim`] with the index
    /// rebuilds the handle, once; until then the slot stays in its state and
    /// nothing else moves it.
    pub fn into_index(self, pool: &ReassemblyPoolAp<impl SlotStore>) -> SlotIndex {
        word_store(&pool.entry(self.no).state, S::STATE.bits() | PARKED);
        self.index()
    }
}

/// A lent slot's name across an interface (docs/adr/0111 D4): its number, below
/// the pool's [`ReassemblyPoolAp::count`], and the generation of the lending it was
/// taken from. The generation advances each time the slot returns to `free`,
/// so an index kept past its lending names no slot, where a number alone would
/// name the slot's next holder (the ABA problem the slot-map pattern answers).
/// The one generational index of SCE, a map's slot's name as well
/// (docs/adr/0154 D2): a 64-bit generation, 16 bytes laid out alike on every
/// target and as the C11 runtime's `sce_slot_index_t`, and a slot that would
/// wrap its generation retired.
pub use ::sce_portable_bytes::SlotIndex;

/// Why a pool was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolRefused {
    /// The count is zero or more than `SLOT_COUNT`.
    Count,
    /// The slot length is zero, more than `SLOT_SIZE`, or not a multiple of
    /// `ALIGNMENT`.
    Length,
    /// The span is shorter than the count times the slot length.
    Short,
    /// The span does not start on the pool's `ALIGNMENT`.
    Misaligned,
}

/// Why a slot was not lent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LendRefused {
    /// Every slot the pool counts is out.
    Exhausted,
    /// The length is zero or more than the pool's slot length.
    Length,
    /// The headroom leaves no byte of the length for the frame.
    Headroom,
}

/// Why an armed slot was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeRefused {
    /// The index names no slot armed for transmission at its generation.
    /// Counted as an ownership violation.
    Stale,
    /// The prefix is wider than the headroom the slot was lent with. Counted,
    /// and the slot returned to the pool.
    PrefixTooWide,
}

/// Bytes the pool hands a driver: an address and a length, valid while the
/// slot stays in the state that handed them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first byte.
    pub ptr: *const u8,
    /// How many bytes.
    pub len: usize,
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Slot number — the key of the book, in range by its type
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// One slot of the table (§synth-5-E slot table), as a value that
/// cannot name a slot the table does not have.
///
/// A consumer compiles this file under `clippy::indexing_slicing` and
/// the rest of the panic-free lint set, denied. Indexing
/// `[_; SLOT_COUNT]` with a `usize` is a bounds check whose failing
/// arm is a panic, and `get` with an arm for "no such slot" would be a
/// branch that no handle can take. This type has one variant per slot
/// and nothing else, so [`Self::of`] reaches an entry by taking the
/// table apart, with neither an index nor a dead branch. A number that
/// arrives from outside (a completion signal, a `SlotIndex`, a debug probe)
/// is converted once, where "names no slot" is an answer rather than a
/// panic.
///
/// Private: a handle's slot is minted only by the pool.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum SlotNo {
    S0 = 0,
    S1 = 1,
    S2 = 2,
    S3 = 3,
    S4 = 4,
    S5 = 5,
    S6 = 6,
    S7 = 7,
    S8 = 8,
    S9 = 9,
    S10 = 10,
    S11 = 11,
    S12 = 12,
    S13 = 13,
    S14 = 14,
    S15 = 15,
    S16 = 16,
    S17 = 17,
    S18 = 18,
    S19 = 19,
    S20 = 20,
    S21 = 21,
    S22 = 22,
    S23 = 23,
    S24 = 24,
    S25 = 25,
    S26 = 26,
    S27 = 27,
    S28 = 28,
    S29 = 29,
    S30 = 30,
    S31 = 31,
}

impl SlotNo {
    /// Every slot, in table order: the order the freelist scans.
    const ALL: [SlotNo; SLOT_COUNT] = [
        SlotNo::S0,
        SlotNo::S1,
        SlotNo::S2,
        SlotNo::S3,
        SlotNo::S4,
        SlotNo::S5,
        SlotNo::S6,
        SlotNo::S7,
        SlotNo::S8,
        SlotNo::S9,
        SlotNo::S10,
        SlotNo::S11,
        SlotNo::S12,
        SlotNo::S13,
        SlotNo::S14,
        SlotNo::S15,
        SlotNo::S16,
        SlotNo::S17,
        SlotNo::S18,
        SlotNo::S19,
        SlotNo::S20,
        SlotNo::S21,
        SlotNo::S22,
        SlotNo::S23,
        SlotNo::S24,
        SlotNo::S25,
        SlotNo::S26,
        SlotNo::S27,
        SlotNo::S28,
        SlotNo::S29,
        SlotNo::S30,
        SlotNo::S31,
    ];

    /// The slot `i` names, or `None` past the end of the table.
    fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    /// The slot a `SlotIndex`'s number names, or `None` past the end of the
    /// table.
    fn from_number(slot: u32) -> Option<Self> {
        usize::try_from(slot).ok().and_then(Self::from_index)
    }

    /// This slot's position in the table, `0..SLOT_COUNT`.
    fn index(self) -> usize {
        self as usize
    }

    /// This slot's number, as a `SlotIndex` carries it.
    fn number(self) -> u32 {
        self as u32
    }

    /// This slot's entry in a per-slot table.
    fn of<T>(self, table: &[T; SLOT_COUNT]) -> &T {
        let [
            t0,
            t1,
            t2,
            t3,
            t4,
            t5,
            t6,
            t7,
            t8,
            t9,
            t10,
            t11,
            t12,
            t13,
            t14,
            t15,
            t16,
            t17,
            t18,
            t19,
            t20,
            t21,
            t22,
            t23,
            t24,
            t25,
            t26,
            t27,
            t28,
            t29,
            t30,
            t31,
        ] = table;
        match self {
            Self::S0 => t0,
            Self::S1 => t1,
            Self::S2 => t2,
            Self::S3 => t3,
            Self::S4 => t4,
            Self::S5 => t5,
            Self::S6 => t6,
            Self::S7 => t7,
            Self::S8 => t8,
            Self::S9 => t9,
            Self::S10 => t10,
            Self::S11 => t11,
            Self::S12 => t12,
            Self::S13 => t13,
            Self::S14 => t14,
            Self::S15 => t15,
            Self::S16 => t16,
            Self::S17 => t17,
            Self::S18 => t18,
            Self::S19 => t19,
            Self::S20 => t20,
            Self::S21 => t21,
            Self::S22 => t22,
            Self::S23 => t23,
            Self::S24 => t24,
            Self::S25 => t25,
            Self::S26 => t26,
            Self::S27 => t27,
            Self::S28 => t28,
            Self::S29 => t29,
            Self::S30 => t30,
            Self::S31 => t31,
        }
    }

    /// This slot's entry in a per-slot table, for writing.
    fn of_mut<T>(self, table: &mut [T; SLOT_COUNT]) -> &mut T {
        let [
            t0,
            t1,
            t2,
            t3,
            t4,
            t5,
            t6,
            t7,
            t8,
            t9,
            t10,
            t11,
            t12,
            t13,
            t14,
            t15,
            t16,
            t17,
            t18,
            t19,
            t20,
            t21,
            t22,
            t23,
            t24,
            t25,
            t26,
            t27,
            t28,
            t29,
            t30,
            t31,
        ] = table;
        match self {
            Self::S0 => t0,
            Self::S1 => t1,
            Self::S2 => t2,
            Self::S3 => t3,
            Self::S4 => t4,
            Self::S5 => t5,
            Self::S6 => t6,
            Self::S7 => t7,
            Self::S8 => t8,
            Self::S9 => t9,
            Self::S10 => t10,
            Self::S11 => t11,
            Self::S12 => t12,
            Self::S13 => t13,
            Self::S14 => t14,
            Self::S15 => t15,
            Self::S16 => t16,
            Self::S17 => t17,
            Self::S18 => t18,
            Self::S19 => t19,
            Self::S20 => t20,
            Self::S21 => t21,
            Self::S22 => t22,
            Self::S23 => t23,
            Self::S24 => t24,
            Self::S25 => t25,
            Self::S26 => t26,
            Self::S27 => t27,
            Self::S28 => t28,
            Self::S29 => t29,
            Self::S30 => t30,
            Self::S31 => t31,
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Storage — the pool's own, or the caller's (ADR 0082, docs/adr/0111 D4)
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// One slot's bytes, carrying the pool's declared DMA alignment.
///
/// `<sce:alignment>` describes every slot, not the table that holds
/// them. A bare `[[u8; SLOT_SIZE]; SLOT_COUNT]` has alignment 1 no
/// matter what the pool declares, so slot 0 landed whereever the
/// containing static did and every later slot sat at a multiple of
/// `SLOT_SIZE` from it — on the boundary only when `SLOT_SIZE` happened to
/// be a multiple of the alignment. Two things ride on getting this right:
/// the address handed to a peripheral, and the per-slot cache maintenance,
/// which operates by cache line and so reaches into a neighbouring slot
/// whenever a slot does not start on one.
///
/// The parser rejects a `slot-size` that is not a multiple of
/// `alignment`, so the padding here is always zero — the assertions
/// below say so where the compiler can check it rather than leaving
/// the reader to trust it.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
struct SlotBytes([u8; SLOT_SIZE]);

const _: () = assert!(
    core::mem::align_of::<SlotBytes>() == ALIGNMENT as usize,
    "slot alignment must be the declared <sce:alignment> (RFC §synth-5-E)",
);
const _: () = assert!(
    core::mem::size_of::<SlotBytes>() == SLOT_SIZE,
    "slot stride must equal <sce:slot-size> — padding here would mean the pool \
     silently occupies more SRAM than the author budgeted",
);

/// What a pool keeps of its slots beside their bytes, by the storage it holds
/// them in (docs/adr/0111 D4), as a map's storage decides what its slots keep
/// (docs/adr/0154): the book of every slot's lending for a pool that lends at
/// run time, and one state per slot for one that lends every slot whole, which
/// then pays for no book, no generation and no run-time count or length.
pub trait Storage {
    /// The pool's record of its slots: [`Book`], or `[SlotState; SLOT_COUNT]`.
    type Book;
    /// What a handle carries of its slot's lending: `u64`, the lending's
    /// generation, where a slot crosses an interface by its index, and `()`
    /// where it never does, so the handle is the slot's number alone.
    type Generation: Copy + Eq + core::fmt::Debug;
}

/// Storage a pool lends at run time (docs/adr/0111 D4): slot `n` starts
/// `n * stride()` bytes after `base()`, and the pool keeps the book of its
/// lendings.
///
/// # Safety
///
/// An implementation promises that `base()` is aligned to `ALIGNMENT` and
/// starts at least `count * stride()` bytes, for the count of the pool that
/// holds it, that are valid for reads and writes for as long as the store
/// lives and that nothing but that pool reaches; and that `stride()` is a
/// multiple of `ALIGNMENT` no greater than `SLOT_SIZE`.
pub unsafe trait SlotStore {
    /// The first byte of slot 0.
    fn base(&self) -> *mut u8;
    /// The bytes from one slot to the next: the slot length the storage was
    /// cut into.
    fn stride(&self) -> usize;
}

impl<T: SlotStore> Storage for T {
    type Book = Book;
    type Generation = u64;
}

/// Storage the pool owns: `SLOT_COUNT` slots of `SLOT_SIZE` bytes, zero until
/// a slot is written. The pool over it lends every slot whole (docs/adr/0111
/// D4), so it keeps one state byte per slot and a handle is the slot's number:
/// the layout, and the code, of a pool before the book. A pool whose slots
/// cross an interface by index is made `over` storage instead, a
/// `&'static mut` buffer the program owns among it.
#[repr(transparent)]
pub struct Owned([SlotBytes; SLOT_COUNT]);

impl Storage for Owned {
    type Book = [SlotState; SLOT_COUNT];
    type Generation = ();
}

/// Storage the caller holds (ADR 0082), cut into slots of the length
/// [`ReassemblyPoolAp::over`] was given. The pool holds the span's unique borrow for
/// `'a` and keeps the book of its lendings.
pub struct Over<'a> {
    base: core::ptr::NonNull<u8>,
    stride: usize,
    _span: PhantomData<&'a mut [u8]>,
}

// SAFETY: `over` checked that the span starts on `ALIGNMENT`, holds the count
// times the length, and that the length is a multiple of `ALIGNMENT` no
// greater than `SLOT_SIZE`; the span's unique borrow is held for `'a`.
unsafe impl SlotStore for Over<'_> {
    fn base(&self) -> *mut u8 {
        self.base.as_ptr()
    }

    fn stride(&self) -> usize {
        self.stride
    }
}

// SAFETY: an `Over` is the unique borrow of a byte span, which may move to
// another thread as the `&mut [u8]` it was made from may.
unsafe impl Send for Over<'_> {}

/// The book of a pool that lends at run time (docs/adr/0111 D4): one line per
/// slot the type can hold, the pool's own whatever its storage, and the
/// counters of what it refused. All zero for the pool of every slot with no
/// slot out.
pub struct Book {
    /// One line per slot of the bound.
    entries: [Entry; SLOT_COUNT],
    /// `SLOT_COUNT` less the run-time count: the slots this pool does not lend.
    /// Kept this way round so the pool of every slot is all zero.
    withheld: u32,
    /// Stale, forged or misplaced indices refused (`pool/ownership-violation`).
    violations: Word,
    /// Takes refused for a prefix wider than the slot's headroom.
    refused_prefixes: Word,
}

impl Book {
    /// The book of a pool that withholds `withheld` slots, with no slot out.
    const fn new(withheld: u32) -> Self {
        Self {
            entries: [const { Entry::new() }; SLOT_COUNT],
            withheld,
            violations: Word::new(0),
            refused_prefixes: Word::new(0),
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Pool struct — the slots' storage, and what it keeps of them
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// Generated buffer-pool. Each slot's lifecycle state is tracked in
/// `book`; the phantom-typed `Slot<S>` API guarantees that at compile time,
/// author code can only invoke the FSM transitions declared in spec
/// §synth-5-E. Calling, e.g., `pool_return` on a
/// `Slot<DmaArmedRx>` is a type error caught by rustc rather than a
/// runtime check.
///
/// What `book` is follows the storage (`Storage`, docs/adr/0111 D4). A pool
/// that lends at run time keeps the book of its lendings, and every transition
/// takes `&self`: the book is interior-mutable, so the link that holds an
/// armed slot and the session that opens another share the pool; `SLOT_COUNT`
/// and `SLOT_SIZE` are the bounds the type reserves, and the pool lends
/// `count()` slots of at most `slot_len()` bytes, each fixed when it is
/// made. The pool over its own storage (`Owned`) keeps one state byte per
/// slot, and its transitions take `&mut self`, unless the pool is `shared`.
#[repr(C)]
pub struct ReassemblyPoolAp<St: Storage = Owned> {
    /// The slots' bytes. First, so a pool that keeps a state per slot lies as
    /// one did before the book: the slots, then their states.
    store: St,
    /// What the pool keeps of its slots.
    book: St::Book,
}

impl Default for ReassemblyPoolAp {
    fn default() -> Self {
        Self::new()
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// The pool over its own storage, lending every slot whole (docs/adr/0111
// D4): one state byte per slot, the slot's number for a handle, `&mut self`
// for a transition, and no length to check, the build's being every slot's.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl ReassemblyPoolAp<Owned> {
    /// Construct an empty pool — every slot starts on the freelist. A
    /// `const fn`, and every byte of the value is zero (state `free` is 0),
    /// so a `static` holding it lies in `.bss`.
    pub const fn new() -> Self {
        Self {
            store: Owned([SlotBytes([0u8; SLOT_SIZE]); SLOT_COUNT]),
            book: [SlotState::Free; SLOT_COUNT],
        }
    }

    /// Acquire a free slot for CPU-side encoding. Spec §synth-5-E:
    /// `free → cpu-mut`. Returns `None` when every slot is in
    /// use, preserving the α-era full-pool semantics.
    pub fn pool_acquire_for_encode(&mut self) -> Option<Slot<CpuMut>> {
        for (idx, st) in SlotNo::ALL.iter().copied().zip(self.book.iter_mut()) {
            if *st == SlotState::Free {
                *st = SlotState::CpuMut;
                return Some(Slot { no: idx, generation: (), _state: PhantomData });
            }
        }
        None
    }

    /// Arm a free slot for peripheral RX. Spec §synth-5-E:
    /// `free → dma-armed-rx`. C5: pre-arm
    /// `sce_dcache_invalidate_by_addr` is emitted here when
    /// `cache-policy: maintain && platform.has_speculative_prefetch`
    /// per §synth-5-E — evicts any cache lines the CPU's
    /// prefetcher / speculative load may have populated for this
    /// slot region while it sat on the freelist. Without the
    /// pre-arm invalidate, those stale lines would shadow DMA
    /// writes even after the post-RX invalidate (RFC §synth-5-E).
    pub fn link_arm_rx(&mut self) -> Option<Slot<DmaArmedRx>> {
        for (idx, st) in SlotNo::ALL.iter().copied().zip(self.book.iter_mut()) {
            if *st == SlotState::Free {
                *st = SlotState::DmaArmedRx;
                return Some(Slot { no: idx, generation: (), _state: PhantomData });
            }
        }
        None
    }

    /// Inspect a slot's current lifecycle state. Out-of-range index
    /// is `None` so debug introspection cannot panic.
    pub fn slot_state(&self, idx: usize) -> Option<SlotState> {
        SlotNo::from_index(idx).map(|slot| *slot.of(&self.book))
    }

    /// The slot `idx` names, when it names one and that slot is in
    /// `state`. The one place an index-keyed edge or accessor turns the
    /// `usize` it was handed into a slot, so each reads the state once
    /// and every later table access is by `SlotNo`.
    fn slot_in(&self, idx: usize, state: SlotState) -> Option<SlotNo> {
        SlotNo::from_index(idx).filter(|slot| *slot.of(&self.book) == state)
    }

    /// Which slot a buffer address names, if any.
    ///
    /// The return leg of address publication. Peripheral completion
    /// callbacks conventionally hand back the buffer address they were
    /// given (`rx_frame_cb(addr, len)`), while every edge back into
    /// the pool is keyed by slot index. Without this the driver keeps
    /// a shadow table of a layout the pool already knows, and a slip
    /// in that table advances the wrong slot.
    ///
    /// Only an exact slot base resolves. An interior or foreign
    /// pointer is `None` rather than being rounded down to the slot
    /// containing it: a completion naming an address the pool never
    /// published is a driver bug, and rounding would turn it into a
    /// plausible-looking index.
    ///
    /// Checked arithmetic throughout, because the consumer denies
    /// `clippy::arithmetic_side_effects`: an address below the table is
    /// the subtraction's `None`, and the remainder and quotient divide
    /// by the stride, `size_of::<SlotBytes>()`, which is `slot-size`
    /// and positive by the parser. `is_multiple_of` would say the
    /// remainder test in one call, but the generated Rust compiles on
    /// Rust 1.81, which does not have it.
    pub fn slot_index_of_ptr(&self, ptr: *const u8) -> Option<usize> {
        let base = self.store.0.as_ptr() as usize;
        let stride = core::mem::size_of::<SlotBytes>();
        let offset = (ptr as usize).checked_sub(base)?;
        if offset.checked_rem(stride)? != 0 {
            return None;
        }
        let idx = offset.checked_div(stride)?;
        SlotNo::from_index(idx).map(SlotNo::index)
    }

    /// Address of a slot in `dma-armed-tx`, for the descriptor
    /// the bus master reads it from.
    ///
    /// `dma-armed-tx` hands out no handle — the caller reached it
    /// through `link_arm_tx`, which consumed one — so the slot is
    /// named by index, the same key the completion signal carries.
    /// `None` unless the slot really is in `dma-armed-tx`, so an
    /// address cannot be lifted out of a slot some other owner holds.
    ///
    /// Returning a raw pointer rather than a slice is the point. A
    /// `&[u8]` handed out here would be a live Rust reference to
    /// memory a peripheral is about to read, which is the aliasing
    /// the DMA states exist to deny; a raw pointer carries the address
    /// and no promise about the memory. Obtaining one is safe because
    /// nothing can be read or written through it without an `unsafe`
    /// block at the point of use, which is where the contract actually
    /// binds: the pointer is valid only while the slot stays in
    /// `dma-armed-tx`, and the CPU must not write through it while
    /// the transfer runs.
    pub fn dma_armed_tx_ptr(&self, idx: usize) -> Option<*const u8> {
        let slot = self.slot_in(idx, SlotState::DmaArmedTx)?;
        Some(slot.of(&self.store.0).0.as_ptr())
    }

    /// Number of slots currently on the freelist.
    pub fn free_count(&self) -> usize {
        self.book.iter().filter(|s| **s == SlotState::Free).count()
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Slot<CpuMut> — the FSM edges leaving cpu-mut that author code can
// directly invoke: `cpu-mut → dma-armed-tx` (link_arm_tx) and
// `cpu-mut → free` (pool_return / abort encode error path).
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl Slot<CpuMut, ()> {
    /// Hand the slot off to the link's TX path. Spec §synth-5-E:
    /// `cpu-mut → dma-armed-tx`. Consumes the handle — the slot
    /// progresses through `DmaArmedTx → DmaBusyTx → Free` via DMA
    /// controller and TX-complete IRQ; author code cannot observe
    /// these intermediate states. C5: when `cache-policy: maintain`,
    /// emits `sce_dcache_clean_by_addr` before the state transition
    /// (§synth-5-E) so the DMA controller reads the
    /// latest CPU writes from main memory.
    pub fn link_arm_tx(self, pool: &mut ReassemblyPoolAp) {
        *self.no.of_mut(&mut pool.book) = SlotState::DmaArmedTx;
    }

    /// Return the slot to the freelist. Spec §synth-5-E:
    /// `cpu-mut → free` ("abort encode" error path) and the
    /// `cpu-mut|cpu-ref → free` author-visible API in §synth-5-E.
    /// Consumes the handle.
    pub fn pool_return(self, pool: &mut ReassemblyPoolAp) {
        *self.no.of_mut(&mut pool.book) = SlotState::Free;
    }

    /// Read-only borrow of the slot's bytes.
    pub fn read<'a>(&'a self, pool: &'a ReassemblyPoolAp) -> &'a [u8; SLOT_SIZE] {
        &self.no.of(&pool.store.0).0
    }

    /// Mutable borrow of the slot's bytes.
    pub fn write<'a>(&'a mut self, pool: &'a mut ReassemblyPoolAp) -> &'a mut [u8; SLOT_SIZE] {
        &mut self.no.of_mut(&mut pool.store.0).0
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Slot<CpuRef> — the FSM edge leaving cpu-ref that author code
// directly invokes: `cpu-ref → free` (pool_return). The
// `cpu-ref → cpu-mut` in-place mutate edge (§synth-5-E) requires
// cache-clean pinning on the next hand-off (§synth-5-E) and is
// intentionally not emitted until a consumer needs in-place mutation.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl Slot<CpuRef, ()> {
    /// Return the slot to the freelist. Spec §synth-5-E:
    /// `cpu-ref → free` ("handler complete; pool_return(slot)").
    /// Consumes the handle.
    pub fn pool_return(self, pool: &mut ReassemblyPoolAp) {
        *self.no.of_mut(&mut pool.book) = SlotState::Free;
    }

    /// Read-only borrow of the slot's bytes — `cpu-ref` is a shared
    /// CPU-read state per §synth-5-E.
    pub fn read<'a>(&'a self, pool: &'a ReassemblyPoolAp) -> &'a [u8; SLOT_SIZE] {
        &self.no.of(&pool.store.0).0
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Address publication for `dma-armed-rx` — where the slot passes
// into a bus master's hands and therefore has to be findable by it.
//
// The states that can produce an address through the CPU accessors
// are `cpu-mut` and `cpu-ref`, and those are exactly the two no bus
// master owns. Without this the arm edges hand back a handle that
// names a slot the peripheral is about to use and no way to say
// where it is.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl Slot<DmaArmedRx, ()> {
    /// Address of this slot, for the descriptor the bus master reads
    /// it from. Spec §synth-5-E (the slot table is
    /// DMA-aligned so that this address is one a peripheral accepts).
    ///
    /// Borrows rather than consumes: publishing the address is not a
    /// transition. The caller writes it into the peripheral's
    /// descriptor and then advances the slot with `dma_start_rx`,
    /// which is where the state actually changes.
    ///
    /// Returning a raw pointer rather than a slice is the point. A
    /// `&mut [u8]` handed out here would be a live Rust reference to
    /// memory the peripheral is about to write, which is the aliasing
    /// `dma-armed-rx` exists to deny; a raw pointer carries the
    /// address and no promise about the memory. Obtaining one is safe
    /// because nothing can be read or written through it without an
    /// `unsafe` block at the point of use, which is where the contract
    /// binds: valid only while the slot stays in `dma-armed-rx`,
    /// and the CPU must not read through it before the completion
    /// edge.
    ///
    /// Takes `&mut ReassemblyPoolAp` because a pointer valid for writes
    /// has to be derived from a mutable borrow.
    pub fn dma_armed_rx_ptr(&self, pool: &mut ReassemblyPoolAp) -> *mut u8 {
        self.no.of_mut(&mut pool.store.0).0.as_mut_ptr()    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Runtime seam — the six FSM edges the DMA controller, the
// peripheral, and the completion IRQs own (spec §synth-5-E).
//
// These are not part of the author-visible API in §synth-5-E,
// but they are emitted, because leaving them out does not
// make them unreachable — it makes the pool a one-way sink.
// `pool_acquire_for_encode` and `link_arm_rx` hand slots out;
// `dma-busy-tx → free` and `dma-busy-rx → cpu-ref` are the only
// edges that hand them back, and both live here. Without this block
// a slot armed for DMA never returns to the freelist and the pool
// drains permanently.
//
// Two shapes, decided by whether the edge's source state is one the
// API can hand back as a `Slot<S>`:
//
//   * source is holdable — the caller has the handle, so the method
//     consumes it and Rust's move semantics invalidate the old state.
//   * source is DMA-owned — no handle exists by construction. The
//     completion signal carries a channel/descriptor index and
//     nothing else, so the pool method takes `idx` and mints the
//     resulting handle.
//
// Every one is `unsafe`, and that is a real contract rather than a
// naming convention: calling one before the hardware event it names
// hands out a view of memory the peripheral is still writing.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl ReassemblyPoolAp<Owned> {
    /// `dma-armed-tx → dma-busy-tx` — DMA controller signal.
    /// Spec §synth-5-E line 1144.
    ///
    /// Runtime-owned edge. `dma-armed-tx` hands out no handle, so
    /// the slot is named by index — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-armed-tx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed DMA controller signal for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn dma_start_tx(&mut self, idx: usize) -> bool {
        let Some(slot) = self.slot_in(idx, SlotState::DmaArmedTx) else {
            return false;
        };
        *slot.of_mut(&mut self.book) = SlotState::DmaBusyTx;
        true
    }

    /// `dma-busy-tx → free` — TX-complete IRQ; pool_return(slot).
    /// Spec §synth-5-E line 1145.
    ///
    /// Runtime-owned edge. `dma-busy-tx` hands out no handle, so
    /// the slot is named by index — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-busy-tx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed TX-complete IRQ; pool_return(slot) for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn tx_complete(&mut self, idx: usize) -> bool {
        let Some(slot) = self.slot_in(idx, SlotState::DmaBusyTx) else {
            return false;
        };
        *slot.of_mut(&mut self.book) = SlotState::Free;
        true
    }

    /// `dma-busy-rx → cpu-ref` — RX-complete IRQ.
    /// Spec §synth-5-E line 1150.
    ///
    /// Runtime-owned edge. `dma-busy-rx` hands out no handle, so
    /// the slot is named by index — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-busy-rx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed RX-complete IRQ for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn rx_complete(&mut self, idx: usize) -> Option<Slot<CpuRef>> {
        let slot = self.slot_in(idx, SlotState::DmaBusyRx)?;
        *slot.of_mut(&mut self.book) = SlotState::CpuRef;
        Some(Slot { no: slot, generation: (), _state: PhantomData })
    }

    /// `dma-armed-tx → cpu-mut` — un-arm before DMA start (error path).
    /// Spec §synth-5-E line 1156.
    ///
    /// Runtime-owned edge. `dma-armed-tx` hands out no handle, so
    /// the slot is named by index — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-armed-tx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed un-arm before DMA start (error path) for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn un_arm_tx(&mut self, idx: usize) -> Option<Slot<CpuMut>> {
        let slot = self.slot_in(idx, SlotState::DmaArmedTx)?;
        *slot.of_mut(&mut self.book) = SlotState::CpuMut;
        Some(Slot { no: slot, generation: (), _state: PhantomData })
    }

}

impl Slot<DmaArmedRx, ()> {
    /// `dma-armed-rx → dma-busy-rx` — peripheral start.
    /// Spec §synth-5-E line 1149.
    ///
    /// Runtime-owned edge. Consumes the handle, so the
    /// `dma-armed-rx` view cannot outlive the transition.
    ///
    /// # Safety
    /// The caller must have observed peripheral start for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn dma_start_rx(self, pool: &mut ReassemblyPoolAp) {
        *self.no.of_mut(&mut pool.book) = SlotState::DmaBusyRx;
    }
}

impl Slot<CpuRef, ()> {
    /// `cpu-ref → cpu-mut` — in-place mutate.
    /// Spec §synth-5-E line 1153.
    ///
    /// Runtime-owned edge. Consumes the handle, so the
    /// `cpu-ref` view cannot outlive the transition.
    ///
    /// # Safety
    /// The caller must have observed in-place mutate for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn mutate_in_place(self, pool: &mut ReassemblyPoolAp) -> Slot<CpuMut> {
        *self.no.of_mut(&mut pool.book) = SlotState::CpuMut;
        Slot { no: self.no, generation: (), _state: PhantomData }
    }
}

impl<'a> ReassemblyPoolAp<Over<'a>> {
    /// A pool over storage the caller holds (ADR 0082): `bytes` cut into `count`
    /// slots of `len` bytes, each within the build bounds
    /// (`1 <= count <= SLOT_COUNT`, `1 <= len <= SLOT_SIZE`, `len` a multiple of
    /// `ALIGNMENT` so every slot starts on it). The span must hold `count * len`
    /// bytes and start on `ALIGNMENT`; a short or misaligned one is refused.
    /// The book stays the pool's own.
    pub fn over(bytes: &'a mut [u8], count: usize, len: usize) -> Result<Self, PoolRefused> {
        let withheld = withheld_for(count)?;
        if len == 0 || len > SLOT_SIZE || len.checked_rem(ALIGNMENT as usize) != Some(0) {
            return Err(PoolRefused::Length);
        }
        let needed = count.checked_mul(len).ok_or(PoolRefused::Short)?;
        if bytes.len() < needed {
            return Err(PoolRefused::Short);
        }
        if (bytes.as_ptr() as usize).checked_rem(ALIGNMENT as usize) != Some(0) {
            return Err(PoolRefused::Misaligned);
        }
        Ok(Self {
            store: Over {
                base: core::ptr::NonNull::from(bytes).cast::<u8>(),
                stride: len,
                _span: PhantomData,
            },
            book: Book::new(withheld),
        })
    }
}

/// The slots a pool of `count` withholds from `SLOT_COUNT`, or the refusal of a
/// count outside `1..=SLOT_COUNT`.
fn withheld_for(count: usize) -> Result<u32, PoolRefused> {
    if count == 0 {
        return Err(PoolRefused::Count);
    }
    SLOT_COUNT
        .checked_sub(count)
        .and_then(|withheld| u32::try_from(withheld).ok())
        .ok_or(PoolRefused::Count)
}

impl<St: SlotStore> ReassemblyPoolAp<St> {
    /// How many slots this pool lends: its run-time count.
    pub fn count(&self) -> usize {
        SLOT_COUNT.saturating_sub(self.book.withheld as usize)
    }

    /// The length of each slot: `SLOT_SIZE` for the pool's own storage, the
    /// length the caller's storage was cut into otherwise. A lending names a
    /// length up to this.
    pub fn slot_len(&self) -> usize {
        self.store.stride()
    }

    /// How many stale, forged or misplaced indices the pool has refused
    /// (`pool/ownership-violation`).
    pub fn ownership_violations(&self) -> u32 {
        word_load(&self.book.violations)
    }

    /// How many takes the pool refused for a prefix wider than the slot's
    /// headroom.
    pub fn refused_prefixes(&self) -> u32 {
        word_load(&self.book.refused_prefixes)
    }

    fn entry(&self, no: SlotNo) -> &Entry {
        no.of(&self.book.entries)
    }

    /// The slots this pool counts, in table order.
    fn live(&self) -> impl Iterator<Item = SlotNo> {
        SlotNo::ALL.into_iter().take(self.count())
    }

    /// The slot at `position`, when the pool counts it.
    fn live_no(&self, position: usize) -> Option<SlotNo> {
        SlotNo::from_index(position).filter(|no| no.index() < self.count())
    }

    /// The first byte of a slot.
    fn slot_ptr(&self, no: SlotNo) -> *mut u8 {
        self.store
            .base()
            .wrapping_add(no.index().wrapping_mul(self.store.stride()))
    }

    /// A handle on a slot this context has just moved into its state.
    fn mint<S>(&self, no: SlotNo) -> Slot<S, u64> {
        Slot {
            no,
            generation: generation_load(&self.entry(no).generation),
            _state: PhantomData,
        }
    }

    fn violation(&self) {
        word_bump(&self.book.violations);
    }

    /// The slot `index` names when the pool counts it, its generation is the
    /// index's, and its book word is `word`.
    fn named(&self, index: SlotIndex, word: u32) -> Option<SlotNo> {
        let no = SlotNo::from_number(index.slot).filter(|no| no.index() < self.count())?;
        let entry = self.entry(no);
        (generation_load(&entry.generation) == index.generation && word_load(&entry.state) == word)
            .then_some(no)
    }

    /// The slot at `position` when the pool counts it and it is in `state`.
    /// The one place a position-keyed edge or accessor turns the `usize` it was
    /// handed into a slot.
    fn slot_in(&self, position: usize, state: SlotState) -> Option<SlotNo> {
        self.live_no(position)
            .filter(|no| word_load(&self.entry(*no).state) == state.bits())
    }

    /// Return a slot to `free`: its next lending has the next generation, and
    /// every word it was lent with is cleared. A slot whose next generation is
    /// [`SlotIndex::RETIRED`] is retired instead (`RETIRED`): never lent again,
    /// so no index names it twice at one generation. The caller is the one
    /// context moving the slot (its handle's owner, or the winner of a claim).
    fn free(&self, no: SlotNo) {
        let entry = self.entry(no);
        let generation = SlotIndex::next_generation(generation_load(&entry.generation));
        generation_store(&entry.generation, generation);
        word_store(&entry.len, 0);
        word_store(&entry.headroom, 0);
        word_store(&entry.frame, 0);
        word_store(&entry.holds, 0);
        let state = if SlotIndex::is_retired(generation) {
            RETIRED
        } else {
            SlotState::Free.bits()
        };
        word_store(&entry.state, state);
    }

    /// Move the first free slot the pool counts to `to`, lent `len` bytes long
    /// with `headroom` of them kept in front of the frame.
    fn lend(&self, to: SlotState, len: usize, headroom: usize) -> Result<SlotNo, LendRefused> {
        if len == 0 || len > self.store.stride() {
            return Err(LendRefused::Length);
        }
        if headroom >= len {
            return Err(LendRefused::Headroom);
        }
        for no in self.live() {
            let entry = self.entry(no);
            if word_cas(&entry.state, SlotState::Free.bits(), to.bits()) {
                word_store(&entry.len, len as u32);
                word_store(&entry.headroom, headroom as u32);
                word_store(&entry.frame, 0);
                return Ok(no);
            }
        }
        Err(LendRefused::Exhausted)
    }

    /// The bytes after a lent slot's headroom, up to the length it was lent
    /// with: the frame's room.
    fn frame_room(&self, no: SlotNo) -> (*mut u8, usize) {
        let entry = self.entry(no);
        let headroom = word_load(&entry.headroom) as usize;
        let len = word_load(&entry.len) as usize;
        (
            self.slot_ptr(no).wrapping_add(headroom),
            len.saturating_sub(headroom),
        )
    }

    /// Lend a free slot for CPU-side encoding. Spec §synth-5-E:
    /// `free → cpu-mut`. The slot is `len` bytes long, at most
    /// [`Self::slot_len`], and the first `headroom` of them are kept for the
    /// prefix a link writes when it takes the slot (docs/adr/0111 D4): what
    /// [`Slot::write`] hands out starts after them. Refused when every slot
    /// the pool counts is out, or when the length or the headroom does not fit.
    pub fn pool_acquire_for_encode(&self, len: usize, headroom: usize) -> Result<Slot<CpuMut, u64>, LendRefused> {
        let no = self.lend(SlotState::CpuMut, len, headroom)?;
        Ok(self.mint(no))
    }

    /// Arm a free slot, `len` bytes long, for peripheral RX. Spec §synth-5-E:
    /// `free → dma-armed-rx`. C5: pre-arm
    /// `sce_dcache_invalidate_by_addr` is emitted here when
    /// `cache-policy: maintain && platform.has_speculative_prefetch`
    /// per §synth-5-E — evicts any cache lines the CPU's
    /// prefetcher / speculative load may have populated for this
    /// slot region while it sat on the freelist. Without the
    /// pre-arm invalidate, those stale lines would shadow DMA
    /// writes even after the post-RX invalidate (RFC §synth-5-E).
    pub fn link_arm_rx(&self, len: usize) -> Result<Slot<DmaArmedRx, u64>, LendRefused> {
        let no = self.lend(SlotState::DmaArmedRx, len, 0)?;
        Ok(self.mint(no))
    }

    /// Rebuild the handle a slot was given up for with [`Slot::into_index`]
    /// (docs/adr/0111 D4), when the index names a slot the pool counts, of its
    /// generation, given up in state `S`. A stale or forged index, or one
    /// whose handle was already rebuilt, yields nothing and is counted as an
    /// ownership violation (`pool/ownership-violation`).
    pub fn reclaim<S: Held>(&self, index: SlotIndex) -> Option<Slot<S, u64>> {
        let parked = S::STATE.bits() | PARKED;
        let Some(no) = self.named(index, parked) else {
            self.violation();
            return None;
        };
        let entry = self.entry(no);
        if !word_cas(&entry.state, parked, S::STATE.bits()) {
            self.violation();
            return None;
        }
        // A slot whose handle was rebuilt, returned and lent again between the
        // check and the claim has another generation: put it back.
        if generation_load(&entry.generation) != index.generation {
            word_store(&entry.state, parked);
            self.violation();
            return None;
        }
        Some(Slot {
            no,
            generation: index.generation,
            _state: PhantomData,
        })
    }

    /// One more holder of a slot lent to events (docs/adr/0111 D4): an output
    /// that borrows from the frame and is handed out after the step. Refused
    /// for an index that names no lent slot of its generation, counted as an
    /// ownership violation.
    pub fn hold(&self, index: SlotIndex) -> bool {
        let Some(no) = self.named(index, SlotState::CpuRef.bits() | LENT) else {
            self.violation();
            return false;
        };
        let holds = &self.entry(no).holds;
        loop {
            let seen = word_load(holds);
            if seen == 0 {
                self.violation();
                return false;
            }
            if seen == u32::MAX {
                return false;
            }
            if word_cas(holds, seen, seen.wrapping_add(1)) {
                return true;
            }
        }
    }

    /// One fewer holder of a slot lent to events: the last returns the slot to
    /// the pool. Refused for an index that names no lent slot of its
    /// generation, or a release past the holds, counted as an ownership
    /// violation.
    pub fn release(&self, index: SlotIndex) -> bool {
        let Some(no) = self.named(index, SlotState::CpuRef.bits() | LENT) else {
            self.violation();
            return false;
        };
        let entry = self.entry(no);
        loop {
            let seen = word_load(&entry.holds);
            if seen == 0 {
                self.violation();
                return false;
            }
            if word_cas(&entry.holds, seen, seen.wrapping_sub(1)) {
                if seen == 1 {
                    self.free(no);
                }
                return true;
            }
        }
    }

    /// The frame of a slot lent to events, which a holder reads. Valid while
    /// the caller holds the slot; `None` for an index that names no lent slot
    /// of its generation, counted as an ownership violation.
    pub fn lent(&self, index: SlotIndex) -> Option<Span> {
        let Some(no) = self.named(index, SlotState::CpuRef.bits() | LENT) else {
            self.violation();
            return None;
        };
        let (ptr, len) = self.frame_room(no);
        Some(Span {
            ptr: ptr as *const u8,
            len,
        })
    }

    /// Take a slot armed for transmission (`dma-armed-tx → dma-busy-tx`, the
    /// edge `dma_start_tx` names by position) and write `prefix` just in front of
    /// its frame, in the headroom it was lent with, so that prefix and frame
    /// leave in one range (docs/adr/0111 D4: a stream's length in front of the
    /// envelope). A prefix wider than the headroom is refused, counted, and
    /// the slot returned to the pool; an index that names no armed slot of its
    /// generation is refused and counted as an ownership violation.
    ///
    /// # Safety
    /// The caller is the driver handing the range to the device: nothing may
    /// write the slot until `tx_complete` returns it.
    pub unsafe fn take_prefixed(&self, index: SlotIndex, prefix: &[u8]) -> Result<Span, TakeRefused> {
        let armed = SlotState::DmaArmedTx.bits();
        let Some(no) = self.named(index, armed) else {
            self.violation();
            return Err(TakeRefused::Stale);
        };
        let entry = self.entry(no);
        let headroom = word_load(&entry.headroom) as usize;
        let too_wide = prefix.len() > headroom;
        let taken = if too_wide {
            armed | CLAIM
        } else {
            SlotState::DmaBusyTx.bits()
        };
        if !word_cas(&entry.state, armed, taken) {
            self.violation();
            return Err(TakeRefused::Stale);
        }
        if generation_load(&entry.generation) != index.generation {
            word_store(&entry.state, armed);
            self.violation();
            return Err(TakeRefused::Stale);
        }
        if too_wide {
            word_bump(&self.book.refused_prefixes);
            self.free(no);
            return Err(TakeRefused::PrefixTooWide);
        }
        let start = self
            .slot_ptr(no)
            .wrapping_add(headroom.wrapping_sub(prefix.len()));
        // SAFETY: `start` is within the slot's headroom, which this take now
        // holds, and `prefix` is a caller's slice no wider than it.
        unsafe {
            core::ptr::copy_nonoverlapping(prefix.as_ptr(), start, prefix.len());
        }
        Ok(Span {
            ptr: start as *const u8,
            len: prefix
                .len()
                .saturating_add(word_load(&entry.frame) as usize),
        })
    }

    /// Inspect a slot's current lifecycle state. `None` for a position the
    /// pool does not count, so debug introspection cannot panic, and for a
    /// retired slot, which is in no state.
    pub fn slot_state(&self, idx: usize) -> Option<SlotState> {
        let no = self.live_no(idx)?;
        SlotState::from_bits(word_load(&self.entry(no).state))
    }

    /// Which slot a buffer address names, if any.
    ///
    /// The return leg of address publication. Peripheral completion
    /// callbacks conventionally hand back the buffer address they were
    /// given (`rx_frame_cb(addr, len)`), while every edge back into
    /// the pool is keyed by slot position. Without this the driver keeps
    /// a shadow table of a layout the pool already knows, and a slip
    /// in that table advances the wrong slot.
    ///
    /// Only an exact slot base resolves. An interior or foreign
    /// pointer is `None` rather than being rounded down to the slot
    /// containing it: a completion naming an address the pool never
    /// published is a driver bug, and rounding would turn it into a
    /// plausible-looking index.
    ///
    /// Checked arithmetic throughout, because the consumer denies
    /// `clippy::arithmetic_side_effects`: an address below the table is
    /// the subtraction's `None`, and the remainder and quotient divide
    /// by the stride, the pool's slot length, which is positive by its
    /// construction. `is_multiple_of` would say the remainder test in one
    /// call, but the generated Rust compiles on Rust 1.81, which does not have
    /// it.
    pub fn slot_index_of_ptr(&self, ptr: *const u8) -> Option<usize> {
        let base = self.store.base() as usize;
        let stride = self.store.stride();
        let offset = (ptr as usize).checked_sub(base)?;
        if offset.checked_rem(stride)? != 0 {
            return None;
        }
        let idx = offset.checked_div(stride)?;
        self.live_no(idx).map(SlotNo::index)
    }

    /// Address of a slot in `dma-armed-tx`, for the descriptor
    /// the bus master reads it from.
    ///
    /// `dma-armed-tx` hands out no handle — the caller reached it
    /// through `link_arm_tx`, which consumed one — so the slot is
    /// named by position, the same key the completion signal carries.
    /// `None` unless the slot really is in `dma-armed-tx`, so an
    /// address cannot be lifted out of a slot some other owner holds.
    ///
    /// Returning a raw pointer rather than a slice is the point. A
    /// `&[u8]` handed out here would be a live Rust reference to
    /// memory a peripheral is about to read, which is the aliasing
    /// the DMA states exist to deny; a raw pointer carries the address
    /// and no promise about the memory. Obtaining one is safe because
    /// nothing can be read or written through it without an `unsafe`
    /// block at the point of use, which is where the contract actually
    /// binds: the pointer is valid only while the slot stays in
    /// `dma-armed-tx`, and the CPU must not write through it while
    /// the transfer runs.
    pub fn dma_armed_tx_ptr(&self, idx: usize) -> Option<*const u8> {
        let slot = self.slot_in(idx, SlotState::DmaArmedTx)?;
        Some(self.slot_ptr(slot) as *const u8)
    }

    /// Number of slots the pool counts that are on the freelist.
    pub fn free_count(&self) -> usize {
        self.live()
            .filter(|no| word_load(&self.entry(*no).state) == SlotState::Free.bits())
            .count()
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Slot<CpuMut> — the FSM edges leaving cpu-mut that author code can
// directly invoke: `cpu-mut → dma-armed-tx` (link_arm_tx) and
// `cpu-mut → free` (pool_return / abort encode error path).
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl Slot<CpuMut, u64> {
    /// Hand the slot off to the link's TX path. Spec §synth-5-E:
    /// `cpu-mut → dma-armed-tx`. `frame` is how many bytes of the frame's room
    /// ([`Slot::write`]) the holder wrote; a frame larger than the room is
    /// refused and the handle handed back. Consumes the handle and answers the
    /// armed slot's index, which the driver takes it by
    /// ([`ReassemblyPoolAp::take_prefixed`]); the slot progresses through
    /// `DmaArmedTx → DmaBusyTx → Free` via the driver and the TX-complete
    /// IRQ. C5: when `cache-policy: maintain`, emits
    /// `sce_dcache_clean_by_addr` before the state transition (§synth-5-E)
    /// so the DMA controller reads the latest CPU writes from main
    /// memory.
    pub fn link_arm_tx(self, pool: &ReassemblyPoolAp<impl SlotStore>, frame: usize) -> Result<SlotIndex, Self> {
        let entry = pool.entry(self.no);
        let room = (word_load(&entry.len) as usize).saturating_sub(word_load(&entry.headroom) as usize);
        if frame > room {
            return Err(self);
        }
        word_store(&entry.frame, frame as u32);
        word_store(&entry.state, SlotState::DmaArmedTx.bits());
        Ok(self.index())
    }

    /// Return the slot to the freelist. Spec §synth-5-E:
    /// `cpu-mut → free` ("abort encode" error path) and the
    /// `cpu-mut|cpu-ref → free` author-visible API in §synth-5-E.
    /// Consumes the handle.
    pub fn pool_return(self, pool: &ReassemblyPoolAp<impl SlotStore>) {
        pool.free(self.no);
    }

    /// Read-only borrow of the frame's room: the slot's bytes after its
    /// headroom, up to the length it was lent with.
    pub fn read<'a>(&'a self, pool: &'a ReassemblyPoolAp<impl SlotStore>) -> &'a [u8] {
        let (ptr, len) = pool.frame_room(self.no);
        // SAFETY: the room lies within the slot, which this handle holds in
        // `cpu-mut`; nothing writes it while the handle is borrowed.
        unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
    }

    /// Mutable borrow of the frame's room.
    pub fn write<'a>(&'a mut self, pool: &'a ReassemblyPoolAp<impl SlotStore>) -> &'a mut [u8] {
        let (ptr, len) = pool.frame_room(self.no);
        // SAFETY: the room lies within the slot, which this handle holds in
        // `cpu-mut` and is borrowed mutably for `'a`, so this is the only
        // reference to it.
        unsafe { core::slice::from_raw_parts_mut(ptr, len) }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Slot<CpuRef> — the FSM edge leaving cpu-ref that author code
// directly invokes: `cpu-ref → free` (pool_return), and the lending of a
// received frame to the events it raised (docs/adr/0111 D4).
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl Slot<CpuRef, u64> {
    /// Return the slot to the freelist. Spec §synth-5-E:
    /// `cpu-ref → free` ("handler complete; pool_return(slot)").
    /// Consumes the handle.
    pub fn pool_return(self, pool: &ReassemblyPoolAp<impl SlotStore>) {
        pool.free(self.no);
    }

    /// Read-only borrow of the frame — `cpu-ref` is a shared CPU-read state
    /// per §synth-5-E.
    pub fn read<'a>(&'a self, pool: &'a ReassemblyPoolAp<impl SlotStore>) -> &'a [u8] {
        let (ptr, len) = pool.frame_room(self.no);
        // SAFETY: the frame lies within the slot, which this handle holds in
        // `cpu-ref`, a state nothing writes.
        unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
    }

    /// Lend the received frame to the `holds` events it raised (docs/adr/0111
    /// D4): the handle is given up for the index the events carry, each event
    /// and each output that borrows from the frame holds the slot
    /// ([`ReassemblyPoolAp::hold`]), and the last [`ReassemblyPoolAp::release`] returns it
    /// to the pool. Zero holds is refused and the handle handed back.
    pub fn lend(self, pool: &ReassemblyPoolAp<impl SlotStore>, holds: u32) -> Result<SlotIndex, Self> {
        if holds == 0 {
            return Err(self);
        }
        let entry = pool.entry(self.no);
        word_store(&entry.holds, holds);
        word_store(&entry.state, SlotState::CpuRef.bits() | LENT);
        Ok(self.index())
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Address publication for `dma-armed-rx` — where the slot passes
// into a bus master's hands and therefore has to be findable by it.
//
// The states that can produce an address through the CPU accessors
// are `cpu-mut` and `cpu-ref`, and those are exactly the two no bus
// master owns. Without this the arm edges hand back a handle that
// names a slot the peripheral is about to use and no way to say
// where it is.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl Slot<DmaArmedRx, u64> {
    /// Address of this slot, for the descriptor the bus master reads
    /// it from. Spec §synth-5-E (the slot table is
    /// DMA-aligned so that this address is one a peripheral accepts).
    ///
    /// Borrows rather than consumes: publishing the address is not a
    /// transition. The caller writes it into the peripheral's
    /// descriptor and then advances the slot with `dma_start_rx`,
    /// which is where the state actually changes.
    ///
    /// Returning a raw pointer rather than a slice is the point. A
    /// `&mut [u8]` handed out here would be a live Rust reference to
    /// memory the peripheral is about to write, which is the aliasing
    /// `dma-armed-rx` exists to deny; a raw pointer carries the
    /// address and no promise about the memory. Obtaining one is safe
    /// because nothing can be read or written through it without an
    /// `unsafe` block at the point of use, which is where the contract
    /// binds: valid only while the slot stays in `dma-armed-rx`,
    /// and the CPU must not read through it before the completion
    /// edge.
    pub fn dma_armed_rx_ptr(&self, pool: &ReassemblyPoolAp<impl SlotStore>) -> *mut u8 {
        pool.slot_ptr(self.no)    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// Runtime seam — the six FSM edges the DMA controller, the
// peripheral, and the completion IRQs own (spec §synth-5-E).
//
// These are not part of the author-visible API in §synth-5-E,
// but they are emitted, because leaving them out does not
// make them unreachable — it makes the pool a one-way sink.
// `pool_acquire_for_encode` and `link_arm_rx` hand slots out;
// `dma-busy-tx → free` and `dma-busy-rx → cpu-ref` are the only
// edges that hand them back, and both live here. Without this block
// a slot armed for DMA never returns to the freelist and the pool
// drains permanently.
//
// Two shapes, decided by whether the edge's source state is one the
// API can hand back as a `Slot<S>`:
//
//   * source is holdable — the caller has the handle, so the method
//     consumes it and Rust's move semantics invalidate the old state.
//   * source is DMA-owned — no handle exists by construction. The
//     completion signal carries a channel/descriptor position and
//     nothing else, so the pool method takes `idx` and mints the
//     resulting handle. The move is a compare-and-swap of the slot's word
//     from the state it leaves, so a spurious or replayed signal, or a
//     second context racing the first, advances nothing.
//
// Every one is `unsafe`, and that is a real contract rather than a
// naming convention: calling one before the hardware event it names
// hands out a view of memory the peripheral is still writing.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl<St: SlotStore> ReassemblyPoolAp<St> {
    /// `dma-armed-tx → dma-busy-tx` — DMA controller signal.
    /// Spec §synth-5-E line 1144.
    ///
    /// Runtime-owned edge. `dma-armed-tx` hands out no handle, so
    /// the slot is named by position — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-armed-tx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed DMA controller signal for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn dma_start_tx(&self, idx: usize) -> bool {
        let from = SlotState::DmaArmedTx.bits();
        let Some(slot) = self.live_no(idx) else {
            return false;
        };
        if !word_cas(&self.entry(slot).state, from, SlotState::DmaBusyTx.bits()) {
            return false;
        }
        true
    }

    /// `dma-busy-tx → free` — TX-complete IRQ; pool_return(slot).
    /// Spec §synth-5-E line 1145.
    ///
    /// Runtime-owned edge. `dma-busy-tx` hands out no handle, so
    /// the slot is named by position — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-busy-tx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed TX-complete IRQ; pool_return(slot) for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn tx_complete(&self, idx: usize) -> bool {
        let from = SlotState::DmaBusyTx.bits();
        let Some(slot) = self.live_no(idx) else {
            return false;
        };
        if !word_cas(&self.entry(slot).state, from, from | CLAIM) {
            return false;
        }
        self.free(slot);
        true
    }

    /// `dma-busy-rx → cpu-ref` — RX-complete IRQ.
    /// Spec §synth-5-E line 1150.
    ///
    /// Runtime-owned edge. `dma-busy-rx` hands out no handle, so
    /// the slot is named by position — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-busy-rx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed RX-complete IRQ for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn rx_complete(&self, idx: usize) -> Option<Slot<CpuRef, u64>> {
        let from = SlotState::DmaBusyRx.bits();
        let slot = self.live_no(idx)?;
        if !word_cas(&self.entry(slot).state, from, SlotState::CpuRef.bits()) {
            return None;
        }
        Some(self.mint(slot))
    }

    /// `dma-armed-tx → cpu-mut` — un-arm before DMA start (error path).
    /// Spec §synth-5-E line 1156.
    ///
    /// Runtime-owned edge. `dma-armed-tx` hands out no handle, so
    /// the slot is named by position — which is what the completion
    /// signal actually carries.
    ///
    /// Refuses a slot that is not in `dma-armed-tx`, so a spurious
    /// or replayed interrupt cannot advance an unrelated slot.
    ///
    /// # Safety
    /// The caller must have observed un-arm before DMA start (error path) for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn un_arm_tx(&self, idx: usize) -> Option<Slot<CpuMut, u64>> {
        let from = SlotState::DmaArmedTx.bits();
        let slot = self.live_no(idx)?;
        if !word_cas(&self.entry(slot).state, from, SlotState::CpuMut.bits()) {
            return None;
        }
        Some(self.mint(slot))
    }

}

impl Slot<DmaArmedRx, u64> {
    /// `dma-armed-rx → dma-busy-rx` — peripheral start.
    /// Spec §synth-5-E line 1149.
    ///
    /// Runtime-owned edge. Consumes the handle, so the
    /// `dma-armed-rx` view cannot outlive the transition.
    ///
    /// # Safety
    /// The caller must have observed peripheral start for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn dma_start_rx(self, pool: &ReassemblyPoolAp<impl SlotStore>) {
        word_store(&pool.entry(self.no).state, SlotState::DmaBusyRx.bits());
    }
}

impl Slot<CpuRef, u64> {
    /// `cpu-ref → cpu-mut` — in-place mutate.
    /// Spec §synth-5-E line 1153.
    ///
    /// Runtime-owned edge. Consumes the handle, so the
    /// `cpu-ref` view cannot outlive the transition.
    ///
    /// # Safety
    /// The caller must have observed in-place mutate for this slot.
    /// Calling it early publishes memory the peripheral still owns.
    pub unsafe fn mutate_in_place(self, pool: &ReassemblyPoolAp<impl SlotStore>) -> Slot<CpuMut, u64> {
        word_store(&pool.entry(self.no).state, SlotState::CpuMut.bits());
        Slot {
            no: self.no,
            generation: self.generation,
            _state: PhantomData,
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// A link's transmit path, whatever the pool's storage
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// What a link's transmit path asks of the pool it encodes into: a whole slot,
/// the bytes a frame is encoded into, those bytes again to hand to the driver,
/// and the slot's return. Implemented for `&mut ReassemblyPoolAp` over `Owned`,
/// whose transitions take `&mut`, and for `&ReassemblyPoolAp<St>` over storage
/// that lends at run time, whose transitions take `&`; a link's `send` takes
/// either, so the storage's type, not a declaration, decides how a host hands
/// the pool to it (docs/adr/0111 D4).
pub trait TxPool {
    /// The handle of a slot lent for encoding.
    type Slot;
    /// Lend a whole slot for encoding, or `None` when every slot is out.
    fn tx_acquire(&mut self) -> Option<Self::Slot>;
    /// The bytes a frame is encoded into.
    fn tx_room<'s>(&'s mut self, slot: &'s mut Self::Slot) -> &'s mut [u8];
    /// The same bytes, read to hand the frame to the driver.
    fn tx_bytes<'s>(&'s self, slot: &'s Self::Slot) -> &'s [u8];
    /// Return the slot to the pool.
    fn tx_return(&mut self, slot: Self::Slot);
}

impl TxPool for &mut ReassemblyPoolAp {
    type Slot = Slot<CpuMut, ()>;

    fn tx_acquire(&mut self) -> Option<Self::Slot> {
        self.pool_acquire_for_encode()
    }

    fn tx_room<'s>(&'s mut self, slot: &'s mut Self::Slot) -> &'s mut [u8] {
        &mut slot.write(self)[..]
    }

    fn tx_bytes<'s>(&'s self, slot: &'s Self::Slot) -> &'s [u8] {
        &slot.read(self)[..]
    }

    fn tx_return(&mut self, slot: Self::Slot) {
        slot.pool_return(self);
    }
}

impl<'p, St: SlotStore> TxPool for &'p ReassemblyPoolAp<St> {
    type Slot = Slot<CpuMut, u64>;

    /// A lending of the pool's own slot length with no headroom, refused only
    /// when every slot is out: the length and the headroom fit.
    fn tx_acquire(&mut self) -> Option<Self::Slot> {
        let pool: &'p ReassemblyPoolAp<St> = *self;
        pool.pool_acquire_for_encode(pool.slot_len(), 0).ok()
    }

    fn tx_room<'s>(&'s mut self, slot: &'s mut Self::Slot) -> &'s mut [u8] {
        slot.write(*self)
    }

    fn tx_bytes<'s>(&'s self, slot: &'s Self::Slot) -> &'s [u8] {
        slot.read(*self)
    }

    fn tx_return(&mut self, slot: Self::Slot) {
        slot.pool_return(*self);
    }
}
