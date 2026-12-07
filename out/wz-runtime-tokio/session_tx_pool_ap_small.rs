// SCE-GENERATED — DO NOT EDIT
// source-hash: 11e897ca4c9ae21f2b98fb4d3a77d19ff6033f2b12e31d5fa745720e919d2264
// source: session_tx_pool_ap_small.scxml
// SCE-MAP: session_tx_pool_ap_small.scxml:60 :: _forge_body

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
// Generated from document `session_tx_pool_ap_small` with section `heap`,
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
pub const SLOT_COUNT: usize = 728;

/// Bytes per slot (`<sce:slot-size>`): the length of every slot of a pool
/// that lends them whole, and the bound `S` of a lending pool, whose storage
/// is cut into slots of a run-time length up to it and whose lendings each name
/// a length up to that.
pub const SLOT_SIZE: usize = 1472;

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
/// ([`Slot::into_index`]) and cleared by the [`SessionTxPoolApSmall::reclaim`] that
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

/// A state a handle can hold a slot in: the state [`SessionTxPoolApSmall::reclaim`]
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
    /// C ABI where the handle cannot. [`SessionTxPoolApSmall::reclaim`] with the index
    /// rebuilds the handle, once; until then the slot stays in its state and
    /// nothing else moves it.
    pub fn into_index(self, pool: &SessionTxPoolApSmall<impl SlotStore>) -> SlotIndex {
        word_store(&pool.entry(self.no).state, S::STATE.bits() | PARKED);
        self.index()
    }
}

/// A lent slot's name across an interface (docs/adr/0111 D4): its number, below
/// the pool's [`SessionTxPoolApSmall::count`], and the generation of the lending it was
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
    S32 = 32,
    S33 = 33,
    S34 = 34,
    S35 = 35,
    S36 = 36,
    S37 = 37,
    S38 = 38,
    S39 = 39,
    S40 = 40,
    S41 = 41,
    S42 = 42,
    S43 = 43,
    S44 = 44,
    S45 = 45,
    S46 = 46,
    S47 = 47,
    S48 = 48,
    S49 = 49,
    S50 = 50,
    S51 = 51,
    S52 = 52,
    S53 = 53,
    S54 = 54,
    S55 = 55,
    S56 = 56,
    S57 = 57,
    S58 = 58,
    S59 = 59,
    S60 = 60,
    S61 = 61,
    S62 = 62,
    S63 = 63,
    S64 = 64,
    S65 = 65,
    S66 = 66,
    S67 = 67,
    S68 = 68,
    S69 = 69,
    S70 = 70,
    S71 = 71,
    S72 = 72,
    S73 = 73,
    S74 = 74,
    S75 = 75,
    S76 = 76,
    S77 = 77,
    S78 = 78,
    S79 = 79,
    S80 = 80,
    S81 = 81,
    S82 = 82,
    S83 = 83,
    S84 = 84,
    S85 = 85,
    S86 = 86,
    S87 = 87,
    S88 = 88,
    S89 = 89,
    S90 = 90,
    S91 = 91,
    S92 = 92,
    S93 = 93,
    S94 = 94,
    S95 = 95,
    S96 = 96,
    S97 = 97,
    S98 = 98,
    S99 = 99,
    S100 = 100,
    S101 = 101,
    S102 = 102,
    S103 = 103,
    S104 = 104,
    S105 = 105,
    S106 = 106,
    S107 = 107,
    S108 = 108,
    S109 = 109,
    S110 = 110,
    S111 = 111,
    S112 = 112,
    S113 = 113,
    S114 = 114,
    S115 = 115,
    S116 = 116,
    S117 = 117,
    S118 = 118,
    S119 = 119,
    S120 = 120,
    S121 = 121,
    S122 = 122,
    S123 = 123,
    S124 = 124,
    S125 = 125,
    S126 = 126,
    S127 = 127,
    S128 = 128,
    S129 = 129,
    S130 = 130,
    S131 = 131,
    S132 = 132,
    S133 = 133,
    S134 = 134,
    S135 = 135,
    S136 = 136,
    S137 = 137,
    S138 = 138,
    S139 = 139,
    S140 = 140,
    S141 = 141,
    S142 = 142,
    S143 = 143,
    S144 = 144,
    S145 = 145,
    S146 = 146,
    S147 = 147,
    S148 = 148,
    S149 = 149,
    S150 = 150,
    S151 = 151,
    S152 = 152,
    S153 = 153,
    S154 = 154,
    S155 = 155,
    S156 = 156,
    S157 = 157,
    S158 = 158,
    S159 = 159,
    S160 = 160,
    S161 = 161,
    S162 = 162,
    S163 = 163,
    S164 = 164,
    S165 = 165,
    S166 = 166,
    S167 = 167,
    S168 = 168,
    S169 = 169,
    S170 = 170,
    S171 = 171,
    S172 = 172,
    S173 = 173,
    S174 = 174,
    S175 = 175,
    S176 = 176,
    S177 = 177,
    S178 = 178,
    S179 = 179,
    S180 = 180,
    S181 = 181,
    S182 = 182,
    S183 = 183,
    S184 = 184,
    S185 = 185,
    S186 = 186,
    S187 = 187,
    S188 = 188,
    S189 = 189,
    S190 = 190,
    S191 = 191,
    S192 = 192,
    S193 = 193,
    S194 = 194,
    S195 = 195,
    S196 = 196,
    S197 = 197,
    S198 = 198,
    S199 = 199,
    S200 = 200,
    S201 = 201,
    S202 = 202,
    S203 = 203,
    S204 = 204,
    S205 = 205,
    S206 = 206,
    S207 = 207,
    S208 = 208,
    S209 = 209,
    S210 = 210,
    S211 = 211,
    S212 = 212,
    S213 = 213,
    S214 = 214,
    S215 = 215,
    S216 = 216,
    S217 = 217,
    S218 = 218,
    S219 = 219,
    S220 = 220,
    S221 = 221,
    S222 = 222,
    S223 = 223,
    S224 = 224,
    S225 = 225,
    S226 = 226,
    S227 = 227,
    S228 = 228,
    S229 = 229,
    S230 = 230,
    S231 = 231,
    S232 = 232,
    S233 = 233,
    S234 = 234,
    S235 = 235,
    S236 = 236,
    S237 = 237,
    S238 = 238,
    S239 = 239,
    S240 = 240,
    S241 = 241,
    S242 = 242,
    S243 = 243,
    S244 = 244,
    S245 = 245,
    S246 = 246,
    S247 = 247,
    S248 = 248,
    S249 = 249,
    S250 = 250,
    S251 = 251,
    S252 = 252,
    S253 = 253,
    S254 = 254,
    S255 = 255,
    S256 = 256,
    S257 = 257,
    S258 = 258,
    S259 = 259,
    S260 = 260,
    S261 = 261,
    S262 = 262,
    S263 = 263,
    S264 = 264,
    S265 = 265,
    S266 = 266,
    S267 = 267,
    S268 = 268,
    S269 = 269,
    S270 = 270,
    S271 = 271,
    S272 = 272,
    S273 = 273,
    S274 = 274,
    S275 = 275,
    S276 = 276,
    S277 = 277,
    S278 = 278,
    S279 = 279,
    S280 = 280,
    S281 = 281,
    S282 = 282,
    S283 = 283,
    S284 = 284,
    S285 = 285,
    S286 = 286,
    S287 = 287,
    S288 = 288,
    S289 = 289,
    S290 = 290,
    S291 = 291,
    S292 = 292,
    S293 = 293,
    S294 = 294,
    S295 = 295,
    S296 = 296,
    S297 = 297,
    S298 = 298,
    S299 = 299,
    S300 = 300,
    S301 = 301,
    S302 = 302,
    S303 = 303,
    S304 = 304,
    S305 = 305,
    S306 = 306,
    S307 = 307,
    S308 = 308,
    S309 = 309,
    S310 = 310,
    S311 = 311,
    S312 = 312,
    S313 = 313,
    S314 = 314,
    S315 = 315,
    S316 = 316,
    S317 = 317,
    S318 = 318,
    S319 = 319,
    S320 = 320,
    S321 = 321,
    S322 = 322,
    S323 = 323,
    S324 = 324,
    S325 = 325,
    S326 = 326,
    S327 = 327,
    S328 = 328,
    S329 = 329,
    S330 = 330,
    S331 = 331,
    S332 = 332,
    S333 = 333,
    S334 = 334,
    S335 = 335,
    S336 = 336,
    S337 = 337,
    S338 = 338,
    S339 = 339,
    S340 = 340,
    S341 = 341,
    S342 = 342,
    S343 = 343,
    S344 = 344,
    S345 = 345,
    S346 = 346,
    S347 = 347,
    S348 = 348,
    S349 = 349,
    S350 = 350,
    S351 = 351,
    S352 = 352,
    S353 = 353,
    S354 = 354,
    S355 = 355,
    S356 = 356,
    S357 = 357,
    S358 = 358,
    S359 = 359,
    S360 = 360,
    S361 = 361,
    S362 = 362,
    S363 = 363,
    S364 = 364,
    S365 = 365,
    S366 = 366,
    S367 = 367,
    S368 = 368,
    S369 = 369,
    S370 = 370,
    S371 = 371,
    S372 = 372,
    S373 = 373,
    S374 = 374,
    S375 = 375,
    S376 = 376,
    S377 = 377,
    S378 = 378,
    S379 = 379,
    S380 = 380,
    S381 = 381,
    S382 = 382,
    S383 = 383,
    S384 = 384,
    S385 = 385,
    S386 = 386,
    S387 = 387,
    S388 = 388,
    S389 = 389,
    S390 = 390,
    S391 = 391,
    S392 = 392,
    S393 = 393,
    S394 = 394,
    S395 = 395,
    S396 = 396,
    S397 = 397,
    S398 = 398,
    S399 = 399,
    S400 = 400,
    S401 = 401,
    S402 = 402,
    S403 = 403,
    S404 = 404,
    S405 = 405,
    S406 = 406,
    S407 = 407,
    S408 = 408,
    S409 = 409,
    S410 = 410,
    S411 = 411,
    S412 = 412,
    S413 = 413,
    S414 = 414,
    S415 = 415,
    S416 = 416,
    S417 = 417,
    S418 = 418,
    S419 = 419,
    S420 = 420,
    S421 = 421,
    S422 = 422,
    S423 = 423,
    S424 = 424,
    S425 = 425,
    S426 = 426,
    S427 = 427,
    S428 = 428,
    S429 = 429,
    S430 = 430,
    S431 = 431,
    S432 = 432,
    S433 = 433,
    S434 = 434,
    S435 = 435,
    S436 = 436,
    S437 = 437,
    S438 = 438,
    S439 = 439,
    S440 = 440,
    S441 = 441,
    S442 = 442,
    S443 = 443,
    S444 = 444,
    S445 = 445,
    S446 = 446,
    S447 = 447,
    S448 = 448,
    S449 = 449,
    S450 = 450,
    S451 = 451,
    S452 = 452,
    S453 = 453,
    S454 = 454,
    S455 = 455,
    S456 = 456,
    S457 = 457,
    S458 = 458,
    S459 = 459,
    S460 = 460,
    S461 = 461,
    S462 = 462,
    S463 = 463,
    S464 = 464,
    S465 = 465,
    S466 = 466,
    S467 = 467,
    S468 = 468,
    S469 = 469,
    S470 = 470,
    S471 = 471,
    S472 = 472,
    S473 = 473,
    S474 = 474,
    S475 = 475,
    S476 = 476,
    S477 = 477,
    S478 = 478,
    S479 = 479,
    S480 = 480,
    S481 = 481,
    S482 = 482,
    S483 = 483,
    S484 = 484,
    S485 = 485,
    S486 = 486,
    S487 = 487,
    S488 = 488,
    S489 = 489,
    S490 = 490,
    S491 = 491,
    S492 = 492,
    S493 = 493,
    S494 = 494,
    S495 = 495,
    S496 = 496,
    S497 = 497,
    S498 = 498,
    S499 = 499,
    S500 = 500,
    S501 = 501,
    S502 = 502,
    S503 = 503,
    S504 = 504,
    S505 = 505,
    S506 = 506,
    S507 = 507,
    S508 = 508,
    S509 = 509,
    S510 = 510,
    S511 = 511,
    S512 = 512,
    S513 = 513,
    S514 = 514,
    S515 = 515,
    S516 = 516,
    S517 = 517,
    S518 = 518,
    S519 = 519,
    S520 = 520,
    S521 = 521,
    S522 = 522,
    S523 = 523,
    S524 = 524,
    S525 = 525,
    S526 = 526,
    S527 = 527,
    S528 = 528,
    S529 = 529,
    S530 = 530,
    S531 = 531,
    S532 = 532,
    S533 = 533,
    S534 = 534,
    S535 = 535,
    S536 = 536,
    S537 = 537,
    S538 = 538,
    S539 = 539,
    S540 = 540,
    S541 = 541,
    S542 = 542,
    S543 = 543,
    S544 = 544,
    S545 = 545,
    S546 = 546,
    S547 = 547,
    S548 = 548,
    S549 = 549,
    S550 = 550,
    S551 = 551,
    S552 = 552,
    S553 = 553,
    S554 = 554,
    S555 = 555,
    S556 = 556,
    S557 = 557,
    S558 = 558,
    S559 = 559,
    S560 = 560,
    S561 = 561,
    S562 = 562,
    S563 = 563,
    S564 = 564,
    S565 = 565,
    S566 = 566,
    S567 = 567,
    S568 = 568,
    S569 = 569,
    S570 = 570,
    S571 = 571,
    S572 = 572,
    S573 = 573,
    S574 = 574,
    S575 = 575,
    S576 = 576,
    S577 = 577,
    S578 = 578,
    S579 = 579,
    S580 = 580,
    S581 = 581,
    S582 = 582,
    S583 = 583,
    S584 = 584,
    S585 = 585,
    S586 = 586,
    S587 = 587,
    S588 = 588,
    S589 = 589,
    S590 = 590,
    S591 = 591,
    S592 = 592,
    S593 = 593,
    S594 = 594,
    S595 = 595,
    S596 = 596,
    S597 = 597,
    S598 = 598,
    S599 = 599,
    S600 = 600,
    S601 = 601,
    S602 = 602,
    S603 = 603,
    S604 = 604,
    S605 = 605,
    S606 = 606,
    S607 = 607,
    S608 = 608,
    S609 = 609,
    S610 = 610,
    S611 = 611,
    S612 = 612,
    S613 = 613,
    S614 = 614,
    S615 = 615,
    S616 = 616,
    S617 = 617,
    S618 = 618,
    S619 = 619,
    S620 = 620,
    S621 = 621,
    S622 = 622,
    S623 = 623,
    S624 = 624,
    S625 = 625,
    S626 = 626,
    S627 = 627,
    S628 = 628,
    S629 = 629,
    S630 = 630,
    S631 = 631,
    S632 = 632,
    S633 = 633,
    S634 = 634,
    S635 = 635,
    S636 = 636,
    S637 = 637,
    S638 = 638,
    S639 = 639,
    S640 = 640,
    S641 = 641,
    S642 = 642,
    S643 = 643,
    S644 = 644,
    S645 = 645,
    S646 = 646,
    S647 = 647,
    S648 = 648,
    S649 = 649,
    S650 = 650,
    S651 = 651,
    S652 = 652,
    S653 = 653,
    S654 = 654,
    S655 = 655,
    S656 = 656,
    S657 = 657,
    S658 = 658,
    S659 = 659,
    S660 = 660,
    S661 = 661,
    S662 = 662,
    S663 = 663,
    S664 = 664,
    S665 = 665,
    S666 = 666,
    S667 = 667,
    S668 = 668,
    S669 = 669,
    S670 = 670,
    S671 = 671,
    S672 = 672,
    S673 = 673,
    S674 = 674,
    S675 = 675,
    S676 = 676,
    S677 = 677,
    S678 = 678,
    S679 = 679,
    S680 = 680,
    S681 = 681,
    S682 = 682,
    S683 = 683,
    S684 = 684,
    S685 = 685,
    S686 = 686,
    S687 = 687,
    S688 = 688,
    S689 = 689,
    S690 = 690,
    S691 = 691,
    S692 = 692,
    S693 = 693,
    S694 = 694,
    S695 = 695,
    S696 = 696,
    S697 = 697,
    S698 = 698,
    S699 = 699,
    S700 = 700,
    S701 = 701,
    S702 = 702,
    S703 = 703,
    S704 = 704,
    S705 = 705,
    S706 = 706,
    S707 = 707,
    S708 = 708,
    S709 = 709,
    S710 = 710,
    S711 = 711,
    S712 = 712,
    S713 = 713,
    S714 = 714,
    S715 = 715,
    S716 = 716,
    S717 = 717,
    S718 = 718,
    S719 = 719,
    S720 = 720,
    S721 = 721,
    S722 = 722,
    S723 = 723,
    S724 = 724,
    S725 = 725,
    S726 = 726,
    S727 = 727,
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
        SlotNo::S32,
        SlotNo::S33,
        SlotNo::S34,
        SlotNo::S35,
        SlotNo::S36,
        SlotNo::S37,
        SlotNo::S38,
        SlotNo::S39,
        SlotNo::S40,
        SlotNo::S41,
        SlotNo::S42,
        SlotNo::S43,
        SlotNo::S44,
        SlotNo::S45,
        SlotNo::S46,
        SlotNo::S47,
        SlotNo::S48,
        SlotNo::S49,
        SlotNo::S50,
        SlotNo::S51,
        SlotNo::S52,
        SlotNo::S53,
        SlotNo::S54,
        SlotNo::S55,
        SlotNo::S56,
        SlotNo::S57,
        SlotNo::S58,
        SlotNo::S59,
        SlotNo::S60,
        SlotNo::S61,
        SlotNo::S62,
        SlotNo::S63,
        SlotNo::S64,
        SlotNo::S65,
        SlotNo::S66,
        SlotNo::S67,
        SlotNo::S68,
        SlotNo::S69,
        SlotNo::S70,
        SlotNo::S71,
        SlotNo::S72,
        SlotNo::S73,
        SlotNo::S74,
        SlotNo::S75,
        SlotNo::S76,
        SlotNo::S77,
        SlotNo::S78,
        SlotNo::S79,
        SlotNo::S80,
        SlotNo::S81,
        SlotNo::S82,
        SlotNo::S83,
        SlotNo::S84,
        SlotNo::S85,
        SlotNo::S86,
        SlotNo::S87,
        SlotNo::S88,
        SlotNo::S89,
        SlotNo::S90,
        SlotNo::S91,
        SlotNo::S92,
        SlotNo::S93,
        SlotNo::S94,
        SlotNo::S95,
        SlotNo::S96,
        SlotNo::S97,
        SlotNo::S98,
        SlotNo::S99,
        SlotNo::S100,
        SlotNo::S101,
        SlotNo::S102,
        SlotNo::S103,
        SlotNo::S104,
        SlotNo::S105,
        SlotNo::S106,
        SlotNo::S107,
        SlotNo::S108,
        SlotNo::S109,
        SlotNo::S110,
        SlotNo::S111,
        SlotNo::S112,
        SlotNo::S113,
        SlotNo::S114,
        SlotNo::S115,
        SlotNo::S116,
        SlotNo::S117,
        SlotNo::S118,
        SlotNo::S119,
        SlotNo::S120,
        SlotNo::S121,
        SlotNo::S122,
        SlotNo::S123,
        SlotNo::S124,
        SlotNo::S125,
        SlotNo::S126,
        SlotNo::S127,
        SlotNo::S128,
        SlotNo::S129,
        SlotNo::S130,
        SlotNo::S131,
        SlotNo::S132,
        SlotNo::S133,
        SlotNo::S134,
        SlotNo::S135,
        SlotNo::S136,
        SlotNo::S137,
        SlotNo::S138,
        SlotNo::S139,
        SlotNo::S140,
        SlotNo::S141,
        SlotNo::S142,
        SlotNo::S143,
        SlotNo::S144,
        SlotNo::S145,
        SlotNo::S146,
        SlotNo::S147,
        SlotNo::S148,
        SlotNo::S149,
        SlotNo::S150,
        SlotNo::S151,
        SlotNo::S152,
        SlotNo::S153,
        SlotNo::S154,
        SlotNo::S155,
        SlotNo::S156,
        SlotNo::S157,
        SlotNo::S158,
        SlotNo::S159,
        SlotNo::S160,
        SlotNo::S161,
        SlotNo::S162,
        SlotNo::S163,
        SlotNo::S164,
        SlotNo::S165,
        SlotNo::S166,
        SlotNo::S167,
        SlotNo::S168,
        SlotNo::S169,
        SlotNo::S170,
        SlotNo::S171,
        SlotNo::S172,
        SlotNo::S173,
        SlotNo::S174,
        SlotNo::S175,
        SlotNo::S176,
        SlotNo::S177,
        SlotNo::S178,
        SlotNo::S179,
        SlotNo::S180,
        SlotNo::S181,
        SlotNo::S182,
        SlotNo::S183,
        SlotNo::S184,
        SlotNo::S185,
        SlotNo::S186,
        SlotNo::S187,
        SlotNo::S188,
        SlotNo::S189,
        SlotNo::S190,
        SlotNo::S191,
        SlotNo::S192,
        SlotNo::S193,
        SlotNo::S194,
        SlotNo::S195,
        SlotNo::S196,
        SlotNo::S197,
        SlotNo::S198,
        SlotNo::S199,
        SlotNo::S200,
        SlotNo::S201,
        SlotNo::S202,
        SlotNo::S203,
        SlotNo::S204,
        SlotNo::S205,
        SlotNo::S206,
        SlotNo::S207,
        SlotNo::S208,
        SlotNo::S209,
        SlotNo::S210,
        SlotNo::S211,
        SlotNo::S212,
        SlotNo::S213,
        SlotNo::S214,
        SlotNo::S215,
        SlotNo::S216,
        SlotNo::S217,
        SlotNo::S218,
        SlotNo::S219,
        SlotNo::S220,
        SlotNo::S221,
        SlotNo::S222,
        SlotNo::S223,
        SlotNo::S224,
        SlotNo::S225,
        SlotNo::S226,
        SlotNo::S227,
        SlotNo::S228,
        SlotNo::S229,
        SlotNo::S230,
        SlotNo::S231,
        SlotNo::S232,
        SlotNo::S233,
        SlotNo::S234,
        SlotNo::S235,
        SlotNo::S236,
        SlotNo::S237,
        SlotNo::S238,
        SlotNo::S239,
        SlotNo::S240,
        SlotNo::S241,
        SlotNo::S242,
        SlotNo::S243,
        SlotNo::S244,
        SlotNo::S245,
        SlotNo::S246,
        SlotNo::S247,
        SlotNo::S248,
        SlotNo::S249,
        SlotNo::S250,
        SlotNo::S251,
        SlotNo::S252,
        SlotNo::S253,
        SlotNo::S254,
        SlotNo::S255,
        SlotNo::S256,
        SlotNo::S257,
        SlotNo::S258,
        SlotNo::S259,
        SlotNo::S260,
        SlotNo::S261,
        SlotNo::S262,
        SlotNo::S263,
        SlotNo::S264,
        SlotNo::S265,
        SlotNo::S266,
        SlotNo::S267,
        SlotNo::S268,
        SlotNo::S269,
        SlotNo::S270,
        SlotNo::S271,
        SlotNo::S272,
        SlotNo::S273,
        SlotNo::S274,
        SlotNo::S275,
        SlotNo::S276,
        SlotNo::S277,
        SlotNo::S278,
        SlotNo::S279,
        SlotNo::S280,
        SlotNo::S281,
        SlotNo::S282,
        SlotNo::S283,
        SlotNo::S284,
        SlotNo::S285,
        SlotNo::S286,
        SlotNo::S287,
        SlotNo::S288,
        SlotNo::S289,
        SlotNo::S290,
        SlotNo::S291,
        SlotNo::S292,
        SlotNo::S293,
        SlotNo::S294,
        SlotNo::S295,
        SlotNo::S296,
        SlotNo::S297,
        SlotNo::S298,
        SlotNo::S299,
        SlotNo::S300,
        SlotNo::S301,
        SlotNo::S302,
        SlotNo::S303,
        SlotNo::S304,
        SlotNo::S305,
        SlotNo::S306,
        SlotNo::S307,
        SlotNo::S308,
        SlotNo::S309,
        SlotNo::S310,
        SlotNo::S311,
        SlotNo::S312,
        SlotNo::S313,
        SlotNo::S314,
        SlotNo::S315,
        SlotNo::S316,
        SlotNo::S317,
        SlotNo::S318,
        SlotNo::S319,
        SlotNo::S320,
        SlotNo::S321,
        SlotNo::S322,
        SlotNo::S323,
        SlotNo::S324,
        SlotNo::S325,
        SlotNo::S326,
        SlotNo::S327,
        SlotNo::S328,
        SlotNo::S329,
        SlotNo::S330,
        SlotNo::S331,
        SlotNo::S332,
        SlotNo::S333,
        SlotNo::S334,
        SlotNo::S335,
        SlotNo::S336,
        SlotNo::S337,
        SlotNo::S338,
        SlotNo::S339,
        SlotNo::S340,
        SlotNo::S341,
        SlotNo::S342,
        SlotNo::S343,
        SlotNo::S344,
        SlotNo::S345,
        SlotNo::S346,
        SlotNo::S347,
        SlotNo::S348,
        SlotNo::S349,
        SlotNo::S350,
        SlotNo::S351,
        SlotNo::S352,
        SlotNo::S353,
        SlotNo::S354,
        SlotNo::S355,
        SlotNo::S356,
        SlotNo::S357,
        SlotNo::S358,
        SlotNo::S359,
        SlotNo::S360,
        SlotNo::S361,
        SlotNo::S362,
        SlotNo::S363,
        SlotNo::S364,
        SlotNo::S365,
        SlotNo::S366,
        SlotNo::S367,
        SlotNo::S368,
        SlotNo::S369,
        SlotNo::S370,
        SlotNo::S371,
        SlotNo::S372,
        SlotNo::S373,
        SlotNo::S374,
        SlotNo::S375,
        SlotNo::S376,
        SlotNo::S377,
        SlotNo::S378,
        SlotNo::S379,
        SlotNo::S380,
        SlotNo::S381,
        SlotNo::S382,
        SlotNo::S383,
        SlotNo::S384,
        SlotNo::S385,
        SlotNo::S386,
        SlotNo::S387,
        SlotNo::S388,
        SlotNo::S389,
        SlotNo::S390,
        SlotNo::S391,
        SlotNo::S392,
        SlotNo::S393,
        SlotNo::S394,
        SlotNo::S395,
        SlotNo::S396,
        SlotNo::S397,
        SlotNo::S398,
        SlotNo::S399,
        SlotNo::S400,
        SlotNo::S401,
        SlotNo::S402,
        SlotNo::S403,
        SlotNo::S404,
        SlotNo::S405,
        SlotNo::S406,
        SlotNo::S407,
        SlotNo::S408,
        SlotNo::S409,
        SlotNo::S410,
        SlotNo::S411,
        SlotNo::S412,
        SlotNo::S413,
        SlotNo::S414,
        SlotNo::S415,
        SlotNo::S416,
        SlotNo::S417,
        SlotNo::S418,
        SlotNo::S419,
        SlotNo::S420,
        SlotNo::S421,
        SlotNo::S422,
        SlotNo::S423,
        SlotNo::S424,
        SlotNo::S425,
        SlotNo::S426,
        SlotNo::S427,
        SlotNo::S428,
        SlotNo::S429,
        SlotNo::S430,
        SlotNo::S431,
        SlotNo::S432,
        SlotNo::S433,
        SlotNo::S434,
        SlotNo::S435,
        SlotNo::S436,
        SlotNo::S437,
        SlotNo::S438,
        SlotNo::S439,
        SlotNo::S440,
        SlotNo::S441,
        SlotNo::S442,
        SlotNo::S443,
        SlotNo::S444,
        SlotNo::S445,
        SlotNo::S446,
        SlotNo::S447,
        SlotNo::S448,
        SlotNo::S449,
        SlotNo::S450,
        SlotNo::S451,
        SlotNo::S452,
        SlotNo::S453,
        SlotNo::S454,
        SlotNo::S455,
        SlotNo::S456,
        SlotNo::S457,
        SlotNo::S458,
        SlotNo::S459,
        SlotNo::S460,
        SlotNo::S461,
        SlotNo::S462,
        SlotNo::S463,
        SlotNo::S464,
        SlotNo::S465,
        SlotNo::S466,
        SlotNo::S467,
        SlotNo::S468,
        SlotNo::S469,
        SlotNo::S470,
        SlotNo::S471,
        SlotNo::S472,
        SlotNo::S473,
        SlotNo::S474,
        SlotNo::S475,
        SlotNo::S476,
        SlotNo::S477,
        SlotNo::S478,
        SlotNo::S479,
        SlotNo::S480,
        SlotNo::S481,
        SlotNo::S482,
        SlotNo::S483,
        SlotNo::S484,
        SlotNo::S485,
        SlotNo::S486,
        SlotNo::S487,
        SlotNo::S488,
        SlotNo::S489,
        SlotNo::S490,
        SlotNo::S491,
        SlotNo::S492,
        SlotNo::S493,
        SlotNo::S494,
        SlotNo::S495,
        SlotNo::S496,
        SlotNo::S497,
        SlotNo::S498,
        SlotNo::S499,
        SlotNo::S500,
        SlotNo::S501,
        SlotNo::S502,
        SlotNo::S503,
        SlotNo::S504,
        SlotNo::S505,
        SlotNo::S506,
        SlotNo::S507,
        SlotNo::S508,
        SlotNo::S509,
        SlotNo::S510,
        SlotNo::S511,
        SlotNo::S512,
        SlotNo::S513,
        SlotNo::S514,
        SlotNo::S515,
        SlotNo::S516,
        SlotNo::S517,
        SlotNo::S518,
        SlotNo::S519,
        SlotNo::S520,
        SlotNo::S521,
        SlotNo::S522,
        SlotNo::S523,
        SlotNo::S524,
        SlotNo::S525,
        SlotNo::S526,
        SlotNo::S527,
        SlotNo::S528,
        SlotNo::S529,
        SlotNo::S530,
        SlotNo::S531,
        SlotNo::S532,
        SlotNo::S533,
        SlotNo::S534,
        SlotNo::S535,
        SlotNo::S536,
        SlotNo::S537,
        SlotNo::S538,
        SlotNo::S539,
        SlotNo::S540,
        SlotNo::S541,
        SlotNo::S542,
        SlotNo::S543,
        SlotNo::S544,
        SlotNo::S545,
        SlotNo::S546,
        SlotNo::S547,
        SlotNo::S548,
        SlotNo::S549,
        SlotNo::S550,
        SlotNo::S551,
        SlotNo::S552,
        SlotNo::S553,
        SlotNo::S554,
        SlotNo::S555,
        SlotNo::S556,
        SlotNo::S557,
        SlotNo::S558,
        SlotNo::S559,
        SlotNo::S560,
        SlotNo::S561,
        SlotNo::S562,
        SlotNo::S563,
        SlotNo::S564,
        SlotNo::S565,
        SlotNo::S566,
        SlotNo::S567,
        SlotNo::S568,
        SlotNo::S569,
        SlotNo::S570,
        SlotNo::S571,
        SlotNo::S572,
        SlotNo::S573,
        SlotNo::S574,
        SlotNo::S575,
        SlotNo::S576,
        SlotNo::S577,
        SlotNo::S578,
        SlotNo::S579,
        SlotNo::S580,
        SlotNo::S581,
        SlotNo::S582,
        SlotNo::S583,
        SlotNo::S584,
        SlotNo::S585,
        SlotNo::S586,
        SlotNo::S587,
        SlotNo::S588,
        SlotNo::S589,
        SlotNo::S590,
        SlotNo::S591,
        SlotNo::S592,
        SlotNo::S593,
        SlotNo::S594,
        SlotNo::S595,
        SlotNo::S596,
        SlotNo::S597,
        SlotNo::S598,
        SlotNo::S599,
        SlotNo::S600,
        SlotNo::S601,
        SlotNo::S602,
        SlotNo::S603,
        SlotNo::S604,
        SlotNo::S605,
        SlotNo::S606,
        SlotNo::S607,
        SlotNo::S608,
        SlotNo::S609,
        SlotNo::S610,
        SlotNo::S611,
        SlotNo::S612,
        SlotNo::S613,
        SlotNo::S614,
        SlotNo::S615,
        SlotNo::S616,
        SlotNo::S617,
        SlotNo::S618,
        SlotNo::S619,
        SlotNo::S620,
        SlotNo::S621,
        SlotNo::S622,
        SlotNo::S623,
        SlotNo::S624,
        SlotNo::S625,
        SlotNo::S626,
        SlotNo::S627,
        SlotNo::S628,
        SlotNo::S629,
        SlotNo::S630,
        SlotNo::S631,
        SlotNo::S632,
        SlotNo::S633,
        SlotNo::S634,
        SlotNo::S635,
        SlotNo::S636,
        SlotNo::S637,
        SlotNo::S638,
        SlotNo::S639,
        SlotNo::S640,
        SlotNo::S641,
        SlotNo::S642,
        SlotNo::S643,
        SlotNo::S644,
        SlotNo::S645,
        SlotNo::S646,
        SlotNo::S647,
        SlotNo::S648,
        SlotNo::S649,
        SlotNo::S650,
        SlotNo::S651,
        SlotNo::S652,
        SlotNo::S653,
        SlotNo::S654,
        SlotNo::S655,
        SlotNo::S656,
        SlotNo::S657,
        SlotNo::S658,
        SlotNo::S659,
        SlotNo::S660,
        SlotNo::S661,
        SlotNo::S662,
        SlotNo::S663,
        SlotNo::S664,
        SlotNo::S665,
        SlotNo::S666,
        SlotNo::S667,
        SlotNo::S668,
        SlotNo::S669,
        SlotNo::S670,
        SlotNo::S671,
        SlotNo::S672,
        SlotNo::S673,
        SlotNo::S674,
        SlotNo::S675,
        SlotNo::S676,
        SlotNo::S677,
        SlotNo::S678,
        SlotNo::S679,
        SlotNo::S680,
        SlotNo::S681,
        SlotNo::S682,
        SlotNo::S683,
        SlotNo::S684,
        SlotNo::S685,
        SlotNo::S686,
        SlotNo::S687,
        SlotNo::S688,
        SlotNo::S689,
        SlotNo::S690,
        SlotNo::S691,
        SlotNo::S692,
        SlotNo::S693,
        SlotNo::S694,
        SlotNo::S695,
        SlotNo::S696,
        SlotNo::S697,
        SlotNo::S698,
        SlotNo::S699,
        SlotNo::S700,
        SlotNo::S701,
        SlotNo::S702,
        SlotNo::S703,
        SlotNo::S704,
        SlotNo::S705,
        SlotNo::S706,
        SlotNo::S707,
        SlotNo::S708,
        SlotNo::S709,
        SlotNo::S710,
        SlotNo::S711,
        SlotNo::S712,
        SlotNo::S713,
        SlotNo::S714,
        SlotNo::S715,
        SlotNo::S716,
        SlotNo::S717,
        SlotNo::S718,
        SlotNo::S719,
        SlotNo::S720,
        SlotNo::S721,
        SlotNo::S722,
        SlotNo::S723,
        SlotNo::S724,
        SlotNo::S725,
        SlotNo::S726,
        SlotNo::S727,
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
            t32,
            t33,
            t34,
            t35,
            t36,
            t37,
            t38,
            t39,
            t40,
            t41,
            t42,
            t43,
            t44,
            t45,
            t46,
            t47,
            t48,
            t49,
            t50,
            t51,
            t52,
            t53,
            t54,
            t55,
            t56,
            t57,
            t58,
            t59,
            t60,
            t61,
            t62,
            t63,
            t64,
            t65,
            t66,
            t67,
            t68,
            t69,
            t70,
            t71,
            t72,
            t73,
            t74,
            t75,
            t76,
            t77,
            t78,
            t79,
            t80,
            t81,
            t82,
            t83,
            t84,
            t85,
            t86,
            t87,
            t88,
            t89,
            t90,
            t91,
            t92,
            t93,
            t94,
            t95,
            t96,
            t97,
            t98,
            t99,
            t100,
            t101,
            t102,
            t103,
            t104,
            t105,
            t106,
            t107,
            t108,
            t109,
            t110,
            t111,
            t112,
            t113,
            t114,
            t115,
            t116,
            t117,
            t118,
            t119,
            t120,
            t121,
            t122,
            t123,
            t124,
            t125,
            t126,
            t127,
            t128,
            t129,
            t130,
            t131,
            t132,
            t133,
            t134,
            t135,
            t136,
            t137,
            t138,
            t139,
            t140,
            t141,
            t142,
            t143,
            t144,
            t145,
            t146,
            t147,
            t148,
            t149,
            t150,
            t151,
            t152,
            t153,
            t154,
            t155,
            t156,
            t157,
            t158,
            t159,
            t160,
            t161,
            t162,
            t163,
            t164,
            t165,
            t166,
            t167,
            t168,
            t169,
            t170,
            t171,
            t172,
            t173,
            t174,
            t175,
            t176,
            t177,
            t178,
            t179,
            t180,
            t181,
            t182,
            t183,
            t184,
            t185,
            t186,
            t187,
            t188,
            t189,
            t190,
            t191,
            t192,
            t193,
            t194,
            t195,
            t196,
            t197,
            t198,
            t199,
            t200,
            t201,
            t202,
            t203,
            t204,
            t205,
            t206,
            t207,
            t208,
            t209,
            t210,
            t211,
            t212,
            t213,
            t214,
            t215,
            t216,
            t217,
            t218,
            t219,
            t220,
            t221,
            t222,
            t223,
            t224,
            t225,
            t226,
            t227,
            t228,
            t229,
            t230,
            t231,
            t232,
            t233,
            t234,
            t235,
            t236,
            t237,
            t238,
            t239,
            t240,
            t241,
            t242,
            t243,
            t244,
            t245,
            t246,
            t247,
            t248,
            t249,
            t250,
            t251,
            t252,
            t253,
            t254,
            t255,
            t256,
            t257,
            t258,
            t259,
            t260,
            t261,
            t262,
            t263,
            t264,
            t265,
            t266,
            t267,
            t268,
            t269,
            t270,
            t271,
            t272,
            t273,
            t274,
            t275,
            t276,
            t277,
            t278,
            t279,
            t280,
            t281,
            t282,
            t283,
            t284,
            t285,
            t286,
            t287,
            t288,
            t289,
            t290,
            t291,
            t292,
            t293,
            t294,
            t295,
            t296,
            t297,
            t298,
            t299,
            t300,
            t301,
            t302,
            t303,
            t304,
            t305,
            t306,
            t307,
            t308,
            t309,
            t310,
            t311,
            t312,
            t313,
            t314,
            t315,
            t316,
            t317,
            t318,
            t319,
            t320,
            t321,
            t322,
            t323,
            t324,
            t325,
            t326,
            t327,
            t328,
            t329,
            t330,
            t331,
            t332,
            t333,
            t334,
            t335,
            t336,
            t337,
            t338,
            t339,
            t340,
            t341,
            t342,
            t343,
            t344,
            t345,
            t346,
            t347,
            t348,
            t349,
            t350,
            t351,
            t352,
            t353,
            t354,
            t355,
            t356,
            t357,
            t358,
            t359,
            t360,
            t361,
            t362,
            t363,
            t364,
            t365,
            t366,
            t367,
            t368,
            t369,
            t370,
            t371,
            t372,
            t373,
            t374,
            t375,
            t376,
            t377,
            t378,
            t379,
            t380,
            t381,
            t382,
            t383,
            t384,
            t385,
            t386,
            t387,
            t388,
            t389,
            t390,
            t391,
            t392,
            t393,
            t394,
            t395,
            t396,
            t397,
            t398,
            t399,
            t400,
            t401,
            t402,
            t403,
            t404,
            t405,
            t406,
            t407,
            t408,
            t409,
            t410,
            t411,
            t412,
            t413,
            t414,
            t415,
            t416,
            t417,
            t418,
            t419,
            t420,
            t421,
            t422,
            t423,
            t424,
            t425,
            t426,
            t427,
            t428,
            t429,
            t430,
            t431,
            t432,
            t433,
            t434,
            t435,
            t436,
            t437,
            t438,
            t439,
            t440,
            t441,
            t442,
            t443,
            t444,
            t445,
            t446,
            t447,
            t448,
            t449,
            t450,
            t451,
            t452,
            t453,
            t454,
            t455,
            t456,
            t457,
            t458,
            t459,
            t460,
            t461,
            t462,
            t463,
            t464,
            t465,
            t466,
            t467,
            t468,
            t469,
            t470,
            t471,
            t472,
            t473,
            t474,
            t475,
            t476,
            t477,
            t478,
            t479,
            t480,
            t481,
            t482,
            t483,
            t484,
            t485,
            t486,
            t487,
            t488,
            t489,
            t490,
            t491,
            t492,
            t493,
            t494,
            t495,
            t496,
            t497,
            t498,
            t499,
            t500,
            t501,
            t502,
            t503,
            t504,
            t505,
            t506,
            t507,
            t508,
            t509,
            t510,
            t511,
            t512,
            t513,
            t514,
            t515,
            t516,
            t517,
            t518,
            t519,
            t520,
            t521,
            t522,
            t523,
            t524,
            t525,
            t526,
            t527,
            t528,
            t529,
            t530,
            t531,
            t532,
            t533,
            t534,
            t535,
            t536,
            t537,
            t538,
            t539,
            t540,
            t541,
            t542,
            t543,
            t544,
            t545,
            t546,
            t547,
            t548,
            t549,
            t550,
            t551,
            t552,
            t553,
            t554,
            t555,
            t556,
            t557,
            t558,
            t559,
            t560,
            t561,
            t562,
            t563,
            t564,
            t565,
            t566,
            t567,
            t568,
            t569,
            t570,
            t571,
            t572,
            t573,
            t574,
            t575,
            t576,
            t577,
            t578,
            t579,
            t580,
            t581,
            t582,
            t583,
            t584,
            t585,
            t586,
            t587,
            t588,
            t589,
            t590,
            t591,
            t592,
            t593,
            t594,
            t595,
            t596,
            t597,
            t598,
            t599,
            t600,
            t601,
            t602,
            t603,
            t604,
            t605,
            t606,
            t607,
            t608,
            t609,
            t610,
            t611,
            t612,
            t613,
            t614,
            t615,
            t616,
            t617,
            t618,
            t619,
            t620,
            t621,
            t622,
            t623,
            t624,
            t625,
            t626,
            t627,
            t628,
            t629,
            t630,
            t631,
            t632,
            t633,
            t634,
            t635,
            t636,
            t637,
            t638,
            t639,
            t640,
            t641,
            t642,
            t643,
            t644,
            t645,
            t646,
            t647,
            t648,
            t649,
            t650,
            t651,
            t652,
            t653,
            t654,
            t655,
            t656,
            t657,
            t658,
            t659,
            t660,
            t661,
            t662,
            t663,
            t664,
            t665,
            t666,
            t667,
            t668,
            t669,
            t670,
            t671,
            t672,
            t673,
            t674,
            t675,
            t676,
            t677,
            t678,
            t679,
            t680,
            t681,
            t682,
            t683,
            t684,
            t685,
            t686,
            t687,
            t688,
            t689,
            t690,
            t691,
            t692,
            t693,
            t694,
            t695,
            t696,
            t697,
            t698,
            t699,
            t700,
            t701,
            t702,
            t703,
            t704,
            t705,
            t706,
            t707,
            t708,
            t709,
            t710,
            t711,
            t712,
            t713,
            t714,
            t715,
            t716,
            t717,
            t718,
            t719,
            t720,
            t721,
            t722,
            t723,
            t724,
            t725,
            t726,
            t727,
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
            Self::S32 => t32,
            Self::S33 => t33,
            Self::S34 => t34,
            Self::S35 => t35,
            Self::S36 => t36,
            Self::S37 => t37,
            Self::S38 => t38,
            Self::S39 => t39,
            Self::S40 => t40,
            Self::S41 => t41,
            Self::S42 => t42,
            Self::S43 => t43,
            Self::S44 => t44,
            Self::S45 => t45,
            Self::S46 => t46,
            Self::S47 => t47,
            Self::S48 => t48,
            Self::S49 => t49,
            Self::S50 => t50,
            Self::S51 => t51,
            Self::S52 => t52,
            Self::S53 => t53,
            Self::S54 => t54,
            Self::S55 => t55,
            Self::S56 => t56,
            Self::S57 => t57,
            Self::S58 => t58,
            Self::S59 => t59,
            Self::S60 => t60,
            Self::S61 => t61,
            Self::S62 => t62,
            Self::S63 => t63,
            Self::S64 => t64,
            Self::S65 => t65,
            Self::S66 => t66,
            Self::S67 => t67,
            Self::S68 => t68,
            Self::S69 => t69,
            Self::S70 => t70,
            Self::S71 => t71,
            Self::S72 => t72,
            Self::S73 => t73,
            Self::S74 => t74,
            Self::S75 => t75,
            Self::S76 => t76,
            Self::S77 => t77,
            Self::S78 => t78,
            Self::S79 => t79,
            Self::S80 => t80,
            Self::S81 => t81,
            Self::S82 => t82,
            Self::S83 => t83,
            Self::S84 => t84,
            Self::S85 => t85,
            Self::S86 => t86,
            Self::S87 => t87,
            Self::S88 => t88,
            Self::S89 => t89,
            Self::S90 => t90,
            Self::S91 => t91,
            Self::S92 => t92,
            Self::S93 => t93,
            Self::S94 => t94,
            Self::S95 => t95,
            Self::S96 => t96,
            Self::S97 => t97,
            Self::S98 => t98,
            Self::S99 => t99,
            Self::S100 => t100,
            Self::S101 => t101,
            Self::S102 => t102,
            Self::S103 => t103,
            Self::S104 => t104,
            Self::S105 => t105,
            Self::S106 => t106,
            Self::S107 => t107,
            Self::S108 => t108,
            Self::S109 => t109,
            Self::S110 => t110,
            Self::S111 => t111,
            Self::S112 => t112,
            Self::S113 => t113,
            Self::S114 => t114,
            Self::S115 => t115,
            Self::S116 => t116,
            Self::S117 => t117,
            Self::S118 => t118,
            Self::S119 => t119,
            Self::S120 => t120,
            Self::S121 => t121,
            Self::S122 => t122,
            Self::S123 => t123,
            Self::S124 => t124,
            Self::S125 => t125,
            Self::S126 => t126,
            Self::S127 => t127,
            Self::S128 => t128,
            Self::S129 => t129,
            Self::S130 => t130,
            Self::S131 => t131,
            Self::S132 => t132,
            Self::S133 => t133,
            Self::S134 => t134,
            Self::S135 => t135,
            Self::S136 => t136,
            Self::S137 => t137,
            Self::S138 => t138,
            Self::S139 => t139,
            Self::S140 => t140,
            Self::S141 => t141,
            Self::S142 => t142,
            Self::S143 => t143,
            Self::S144 => t144,
            Self::S145 => t145,
            Self::S146 => t146,
            Self::S147 => t147,
            Self::S148 => t148,
            Self::S149 => t149,
            Self::S150 => t150,
            Self::S151 => t151,
            Self::S152 => t152,
            Self::S153 => t153,
            Self::S154 => t154,
            Self::S155 => t155,
            Self::S156 => t156,
            Self::S157 => t157,
            Self::S158 => t158,
            Self::S159 => t159,
            Self::S160 => t160,
            Self::S161 => t161,
            Self::S162 => t162,
            Self::S163 => t163,
            Self::S164 => t164,
            Self::S165 => t165,
            Self::S166 => t166,
            Self::S167 => t167,
            Self::S168 => t168,
            Self::S169 => t169,
            Self::S170 => t170,
            Self::S171 => t171,
            Self::S172 => t172,
            Self::S173 => t173,
            Self::S174 => t174,
            Self::S175 => t175,
            Self::S176 => t176,
            Self::S177 => t177,
            Self::S178 => t178,
            Self::S179 => t179,
            Self::S180 => t180,
            Self::S181 => t181,
            Self::S182 => t182,
            Self::S183 => t183,
            Self::S184 => t184,
            Self::S185 => t185,
            Self::S186 => t186,
            Self::S187 => t187,
            Self::S188 => t188,
            Self::S189 => t189,
            Self::S190 => t190,
            Self::S191 => t191,
            Self::S192 => t192,
            Self::S193 => t193,
            Self::S194 => t194,
            Self::S195 => t195,
            Self::S196 => t196,
            Self::S197 => t197,
            Self::S198 => t198,
            Self::S199 => t199,
            Self::S200 => t200,
            Self::S201 => t201,
            Self::S202 => t202,
            Self::S203 => t203,
            Self::S204 => t204,
            Self::S205 => t205,
            Self::S206 => t206,
            Self::S207 => t207,
            Self::S208 => t208,
            Self::S209 => t209,
            Self::S210 => t210,
            Self::S211 => t211,
            Self::S212 => t212,
            Self::S213 => t213,
            Self::S214 => t214,
            Self::S215 => t215,
            Self::S216 => t216,
            Self::S217 => t217,
            Self::S218 => t218,
            Self::S219 => t219,
            Self::S220 => t220,
            Self::S221 => t221,
            Self::S222 => t222,
            Self::S223 => t223,
            Self::S224 => t224,
            Self::S225 => t225,
            Self::S226 => t226,
            Self::S227 => t227,
            Self::S228 => t228,
            Self::S229 => t229,
            Self::S230 => t230,
            Self::S231 => t231,
            Self::S232 => t232,
            Self::S233 => t233,
            Self::S234 => t234,
            Self::S235 => t235,
            Self::S236 => t236,
            Self::S237 => t237,
            Self::S238 => t238,
            Self::S239 => t239,
            Self::S240 => t240,
            Self::S241 => t241,
            Self::S242 => t242,
            Self::S243 => t243,
            Self::S244 => t244,
            Self::S245 => t245,
            Self::S246 => t246,
            Self::S247 => t247,
            Self::S248 => t248,
            Self::S249 => t249,
            Self::S250 => t250,
            Self::S251 => t251,
            Self::S252 => t252,
            Self::S253 => t253,
            Self::S254 => t254,
            Self::S255 => t255,
            Self::S256 => t256,
            Self::S257 => t257,
            Self::S258 => t258,
            Self::S259 => t259,
            Self::S260 => t260,
            Self::S261 => t261,
            Self::S262 => t262,
            Self::S263 => t263,
            Self::S264 => t264,
            Self::S265 => t265,
            Self::S266 => t266,
            Self::S267 => t267,
            Self::S268 => t268,
            Self::S269 => t269,
            Self::S270 => t270,
            Self::S271 => t271,
            Self::S272 => t272,
            Self::S273 => t273,
            Self::S274 => t274,
            Self::S275 => t275,
            Self::S276 => t276,
            Self::S277 => t277,
            Self::S278 => t278,
            Self::S279 => t279,
            Self::S280 => t280,
            Self::S281 => t281,
            Self::S282 => t282,
            Self::S283 => t283,
            Self::S284 => t284,
            Self::S285 => t285,
            Self::S286 => t286,
            Self::S287 => t287,
            Self::S288 => t288,
            Self::S289 => t289,
            Self::S290 => t290,
            Self::S291 => t291,
            Self::S292 => t292,
            Self::S293 => t293,
            Self::S294 => t294,
            Self::S295 => t295,
            Self::S296 => t296,
            Self::S297 => t297,
            Self::S298 => t298,
            Self::S299 => t299,
            Self::S300 => t300,
            Self::S301 => t301,
            Self::S302 => t302,
            Self::S303 => t303,
            Self::S304 => t304,
            Self::S305 => t305,
            Self::S306 => t306,
            Self::S307 => t307,
            Self::S308 => t308,
            Self::S309 => t309,
            Self::S310 => t310,
            Self::S311 => t311,
            Self::S312 => t312,
            Self::S313 => t313,
            Self::S314 => t314,
            Self::S315 => t315,
            Self::S316 => t316,
            Self::S317 => t317,
            Self::S318 => t318,
            Self::S319 => t319,
            Self::S320 => t320,
            Self::S321 => t321,
            Self::S322 => t322,
            Self::S323 => t323,
            Self::S324 => t324,
            Self::S325 => t325,
            Self::S326 => t326,
            Self::S327 => t327,
            Self::S328 => t328,
            Self::S329 => t329,
            Self::S330 => t330,
            Self::S331 => t331,
            Self::S332 => t332,
            Self::S333 => t333,
            Self::S334 => t334,
            Self::S335 => t335,
            Self::S336 => t336,
            Self::S337 => t337,
            Self::S338 => t338,
            Self::S339 => t339,
            Self::S340 => t340,
            Self::S341 => t341,
            Self::S342 => t342,
            Self::S343 => t343,
            Self::S344 => t344,
            Self::S345 => t345,
            Self::S346 => t346,
            Self::S347 => t347,
            Self::S348 => t348,
            Self::S349 => t349,
            Self::S350 => t350,
            Self::S351 => t351,
            Self::S352 => t352,
            Self::S353 => t353,
            Self::S354 => t354,
            Self::S355 => t355,
            Self::S356 => t356,
            Self::S357 => t357,
            Self::S358 => t358,
            Self::S359 => t359,
            Self::S360 => t360,
            Self::S361 => t361,
            Self::S362 => t362,
            Self::S363 => t363,
            Self::S364 => t364,
            Self::S365 => t365,
            Self::S366 => t366,
            Self::S367 => t367,
            Self::S368 => t368,
            Self::S369 => t369,
            Self::S370 => t370,
            Self::S371 => t371,
            Self::S372 => t372,
            Self::S373 => t373,
            Self::S374 => t374,
            Self::S375 => t375,
            Self::S376 => t376,
            Self::S377 => t377,
            Self::S378 => t378,
            Self::S379 => t379,
            Self::S380 => t380,
            Self::S381 => t381,
            Self::S382 => t382,
            Self::S383 => t383,
            Self::S384 => t384,
            Self::S385 => t385,
            Self::S386 => t386,
            Self::S387 => t387,
            Self::S388 => t388,
            Self::S389 => t389,
            Self::S390 => t390,
            Self::S391 => t391,
            Self::S392 => t392,
            Self::S393 => t393,
            Self::S394 => t394,
            Self::S395 => t395,
            Self::S396 => t396,
            Self::S397 => t397,
            Self::S398 => t398,
            Self::S399 => t399,
            Self::S400 => t400,
            Self::S401 => t401,
            Self::S402 => t402,
            Self::S403 => t403,
            Self::S404 => t404,
            Self::S405 => t405,
            Self::S406 => t406,
            Self::S407 => t407,
            Self::S408 => t408,
            Self::S409 => t409,
            Self::S410 => t410,
            Self::S411 => t411,
            Self::S412 => t412,
            Self::S413 => t413,
            Self::S414 => t414,
            Self::S415 => t415,
            Self::S416 => t416,
            Self::S417 => t417,
            Self::S418 => t418,
            Self::S419 => t419,
            Self::S420 => t420,
            Self::S421 => t421,
            Self::S422 => t422,
            Self::S423 => t423,
            Self::S424 => t424,
            Self::S425 => t425,
            Self::S426 => t426,
            Self::S427 => t427,
            Self::S428 => t428,
            Self::S429 => t429,
            Self::S430 => t430,
            Self::S431 => t431,
            Self::S432 => t432,
            Self::S433 => t433,
            Self::S434 => t434,
            Self::S435 => t435,
            Self::S436 => t436,
            Self::S437 => t437,
            Self::S438 => t438,
            Self::S439 => t439,
            Self::S440 => t440,
            Self::S441 => t441,
            Self::S442 => t442,
            Self::S443 => t443,
            Self::S444 => t444,
            Self::S445 => t445,
            Self::S446 => t446,
            Self::S447 => t447,
            Self::S448 => t448,
            Self::S449 => t449,
            Self::S450 => t450,
            Self::S451 => t451,
            Self::S452 => t452,
            Self::S453 => t453,
            Self::S454 => t454,
            Self::S455 => t455,
            Self::S456 => t456,
            Self::S457 => t457,
            Self::S458 => t458,
            Self::S459 => t459,
            Self::S460 => t460,
            Self::S461 => t461,
            Self::S462 => t462,
            Self::S463 => t463,
            Self::S464 => t464,
            Self::S465 => t465,
            Self::S466 => t466,
            Self::S467 => t467,
            Self::S468 => t468,
            Self::S469 => t469,
            Self::S470 => t470,
            Self::S471 => t471,
            Self::S472 => t472,
            Self::S473 => t473,
            Self::S474 => t474,
            Self::S475 => t475,
            Self::S476 => t476,
            Self::S477 => t477,
            Self::S478 => t478,
            Self::S479 => t479,
            Self::S480 => t480,
            Self::S481 => t481,
            Self::S482 => t482,
            Self::S483 => t483,
            Self::S484 => t484,
            Self::S485 => t485,
            Self::S486 => t486,
            Self::S487 => t487,
            Self::S488 => t488,
            Self::S489 => t489,
            Self::S490 => t490,
            Self::S491 => t491,
            Self::S492 => t492,
            Self::S493 => t493,
            Self::S494 => t494,
            Self::S495 => t495,
            Self::S496 => t496,
            Self::S497 => t497,
            Self::S498 => t498,
            Self::S499 => t499,
            Self::S500 => t500,
            Self::S501 => t501,
            Self::S502 => t502,
            Self::S503 => t503,
            Self::S504 => t504,
            Self::S505 => t505,
            Self::S506 => t506,
            Self::S507 => t507,
            Self::S508 => t508,
            Self::S509 => t509,
            Self::S510 => t510,
            Self::S511 => t511,
            Self::S512 => t512,
            Self::S513 => t513,
            Self::S514 => t514,
            Self::S515 => t515,
            Self::S516 => t516,
            Self::S517 => t517,
            Self::S518 => t518,
            Self::S519 => t519,
            Self::S520 => t520,
            Self::S521 => t521,
            Self::S522 => t522,
            Self::S523 => t523,
            Self::S524 => t524,
            Self::S525 => t525,
            Self::S526 => t526,
            Self::S527 => t527,
            Self::S528 => t528,
            Self::S529 => t529,
            Self::S530 => t530,
            Self::S531 => t531,
            Self::S532 => t532,
            Self::S533 => t533,
            Self::S534 => t534,
            Self::S535 => t535,
            Self::S536 => t536,
            Self::S537 => t537,
            Self::S538 => t538,
            Self::S539 => t539,
            Self::S540 => t540,
            Self::S541 => t541,
            Self::S542 => t542,
            Self::S543 => t543,
            Self::S544 => t544,
            Self::S545 => t545,
            Self::S546 => t546,
            Self::S547 => t547,
            Self::S548 => t548,
            Self::S549 => t549,
            Self::S550 => t550,
            Self::S551 => t551,
            Self::S552 => t552,
            Self::S553 => t553,
            Self::S554 => t554,
            Self::S555 => t555,
            Self::S556 => t556,
            Self::S557 => t557,
            Self::S558 => t558,
            Self::S559 => t559,
            Self::S560 => t560,
            Self::S561 => t561,
            Self::S562 => t562,
            Self::S563 => t563,
            Self::S564 => t564,
            Self::S565 => t565,
            Self::S566 => t566,
            Self::S567 => t567,
            Self::S568 => t568,
            Self::S569 => t569,
            Self::S570 => t570,
            Self::S571 => t571,
            Self::S572 => t572,
            Self::S573 => t573,
            Self::S574 => t574,
            Self::S575 => t575,
            Self::S576 => t576,
            Self::S577 => t577,
            Self::S578 => t578,
            Self::S579 => t579,
            Self::S580 => t580,
            Self::S581 => t581,
            Self::S582 => t582,
            Self::S583 => t583,
            Self::S584 => t584,
            Self::S585 => t585,
            Self::S586 => t586,
            Self::S587 => t587,
            Self::S588 => t588,
            Self::S589 => t589,
            Self::S590 => t590,
            Self::S591 => t591,
            Self::S592 => t592,
            Self::S593 => t593,
            Self::S594 => t594,
            Self::S595 => t595,
            Self::S596 => t596,
            Self::S597 => t597,
            Self::S598 => t598,
            Self::S599 => t599,
            Self::S600 => t600,
            Self::S601 => t601,
            Self::S602 => t602,
            Self::S603 => t603,
            Self::S604 => t604,
            Self::S605 => t605,
            Self::S606 => t606,
            Self::S607 => t607,
            Self::S608 => t608,
            Self::S609 => t609,
            Self::S610 => t610,
            Self::S611 => t611,
            Self::S612 => t612,
            Self::S613 => t613,
            Self::S614 => t614,
            Self::S615 => t615,
            Self::S616 => t616,
            Self::S617 => t617,
            Self::S618 => t618,
            Self::S619 => t619,
            Self::S620 => t620,
            Self::S621 => t621,
            Self::S622 => t622,
            Self::S623 => t623,
            Self::S624 => t624,
            Self::S625 => t625,
            Self::S626 => t626,
            Self::S627 => t627,
            Self::S628 => t628,
            Self::S629 => t629,
            Self::S630 => t630,
            Self::S631 => t631,
            Self::S632 => t632,
            Self::S633 => t633,
            Self::S634 => t634,
            Self::S635 => t635,
            Self::S636 => t636,
            Self::S637 => t637,
            Self::S638 => t638,
            Self::S639 => t639,
            Self::S640 => t640,
            Self::S641 => t641,
            Self::S642 => t642,
            Self::S643 => t643,
            Self::S644 => t644,
            Self::S645 => t645,
            Self::S646 => t646,
            Self::S647 => t647,
            Self::S648 => t648,
            Self::S649 => t649,
            Self::S650 => t650,
            Self::S651 => t651,
            Self::S652 => t652,
            Self::S653 => t653,
            Self::S654 => t654,
            Self::S655 => t655,
            Self::S656 => t656,
            Self::S657 => t657,
            Self::S658 => t658,
            Self::S659 => t659,
            Self::S660 => t660,
            Self::S661 => t661,
            Self::S662 => t662,
            Self::S663 => t663,
            Self::S664 => t664,
            Self::S665 => t665,
            Self::S666 => t666,
            Self::S667 => t667,
            Self::S668 => t668,
            Self::S669 => t669,
            Self::S670 => t670,
            Self::S671 => t671,
            Self::S672 => t672,
            Self::S673 => t673,
            Self::S674 => t674,
            Self::S675 => t675,
            Self::S676 => t676,
            Self::S677 => t677,
            Self::S678 => t678,
            Self::S679 => t679,
            Self::S680 => t680,
            Self::S681 => t681,
            Self::S682 => t682,
            Self::S683 => t683,
            Self::S684 => t684,
            Self::S685 => t685,
            Self::S686 => t686,
            Self::S687 => t687,
            Self::S688 => t688,
            Self::S689 => t689,
            Self::S690 => t690,
            Self::S691 => t691,
            Self::S692 => t692,
            Self::S693 => t693,
            Self::S694 => t694,
            Self::S695 => t695,
            Self::S696 => t696,
            Self::S697 => t697,
            Self::S698 => t698,
            Self::S699 => t699,
            Self::S700 => t700,
            Self::S701 => t701,
            Self::S702 => t702,
            Self::S703 => t703,
            Self::S704 => t704,
            Self::S705 => t705,
            Self::S706 => t706,
            Self::S707 => t707,
            Self::S708 => t708,
            Self::S709 => t709,
            Self::S710 => t710,
            Self::S711 => t711,
            Self::S712 => t712,
            Self::S713 => t713,
            Self::S714 => t714,
            Self::S715 => t715,
            Self::S716 => t716,
            Self::S717 => t717,
            Self::S718 => t718,
            Self::S719 => t719,
            Self::S720 => t720,
            Self::S721 => t721,
            Self::S722 => t722,
            Self::S723 => t723,
            Self::S724 => t724,
            Self::S725 => t725,
            Self::S726 => t726,
            Self::S727 => t727,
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
            t32,
            t33,
            t34,
            t35,
            t36,
            t37,
            t38,
            t39,
            t40,
            t41,
            t42,
            t43,
            t44,
            t45,
            t46,
            t47,
            t48,
            t49,
            t50,
            t51,
            t52,
            t53,
            t54,
            t55,
            t56,
            t57,
            t58,
            t59,
            t60,
            t61,
            t62,
            t63,
            t64,
            t65,
            t66,
            t67,
            t68,
            t69,
            t70,
            t71,
            t72,
            t73,
            t74,
            t75,
            t76,
            t77,
            t78,
            t79,
            t80,
            t81,
            t82,
            t83,
            t84,
            t85,
            t86,
            t87,
            t88,
            t89,
            t90,
            t91,
            t92,
            t93,
            t94,
            t95,
            t96,
            t97,
            t98,
            t99,
            t100,
            t101,
            t102,
            t103,
            t104,
            t105,
            t106,
            t107,
            t108,
            t109,
            t110,
            t111,
            t112,
            t113,
            t114,
            t115,
            t116,
            t117,
            t118,
            t119,
            t120,
            t121,
            t122,
            t123,
            t124,
            t125,
            t126,
            t127,
            t128,
            t129,
            t130,
            t131,
            t132,
            t133,
            t134,
            t135,
            t136,
            t137,
            t138,
            t139,
            t140,
            t141,
            t142,
            t143,
            t144,
            t145,
            t146,
            t147,
            t148,
            t149,
            t150,
            t151,
            t152,
            t153,
            t154,
            t155,
            t156,
            t157,
            t158,
            t159,
            t160,
            t161,
            t162,
            t163,
            t164,
            t165,
            t166,
            t167,
            t168,
            t169,
            t170,
            t171,
            t172,
            t173,
            t174,
            t175,
            t176,
            t177,
            t178,
            t179,
            t180,
            t181,
            t182,
            t183,
            t184,
            t185,
            t186,
            t187,
            t188,
            t189,
            t190,
            t191,
            t192,
            t193,
            t194,
            t195,
            t196,
            t197,
            t198,
            t199,
            t200,
            t201,
            t202,
            t203,
            t204,
            t205,
            t206,
            t207,
            t208,
            t209,
            t210,
            t211,
            t212,
            t213,
            t214,
            t215,
            t216,
            t217,
            t218,
            t219,
            t220,
            t221,
            t222,
            t223,
            t224,
            t225,
            t226,
            t227,
            t228,
            t229,
            t230,
            t231,
            t232,
            t233,
            t234,
            t235,
            t236,
            t237,
            t238,
            t239,
            t240,
            t241,
            t242,
            t243,
            t244,
            t245,
            t246,
            t247,
            t248,
            t249,
            t250,
            t251,
            t252,
            t253,
            t254,
            t255,
            t256,
            t257,
            t258,
            t259,
            t260,
            t261,
            t262,
            t263,
            t264,
            t265,
            t266,
            t267,
            t268,
            t269,
            t270,
            t271,
            t272,
            t273,
            t274,
            t275,
            t276,
            t277,
            t278,
            t279,
            t280,
            t281,
            t282,
            t283,
            t284,
            t285,
            t286,
            t287,
            t288,
            t289,
            t290,
            t291,
            t292,
            t293,
            t294,
            t295,
            t296,
            t297,
            t298,
            t299,
            t300,
            t301,
            t302,
            t303,
            t304,
            t305,
            t306,
            t307,
            t308,
            t309,
            t310,
            t311,
            t312,
            t313,
            t314,
            t315,
            t316,
            t317,
            t318,
            t319,
            t320,
            t321,
            t322,
            t323,
            t324,
            t325,
            t326,
            t327,
            t328,
            t329,
            t330,
            t331,
            t332,
            t333,
            t334,
            t335,
            t336,
            t337,
            t338,
            t339,
            t340,
            t341,
            t342,
            t343,
            t344,
            t345,
            t346,
            t347,
            t348,
            t349,
            t350,
            t351,
            t352,
            t353,
            t354,
            t355,
            t356,
            t357,
            t358,
            t359,
            t360,
            t361,
            t362,
            t363,
            t364,
            t365,
            t366,
            t367,
            t368,
            t369,
            t370,
            t371,
            t372,
            t373,
            t374,
            t375,
            t376,
            t377,
            t378,
            t379,
            t380,
            t381,
            t382,
            t383,
            t384,
            t385,
            t386,
            t387,
            t388,
            t389,
            t390,
            t391,
            t392,
            t393,
            t394,
            t395,
            t396,
            t397,
            t398,
            t399,
            t400,
            t401,
            t402,
            t403,
            t404,
            t405,
            t406,
            t407,
            t408,
            t409,
            t410,
            t411,
            t412,
            t413,
            t414,
            t415,
            t416,
            t417,
            t418,
            t419,
            t420,
            t421,
            t422,
            t423,
            t424,
            t425,
            t426,
            t427,
            t428,
            t429,
            t430,
            t431,
            t432,
            t433,
            t434,
            t435,
            t436,
            t437,
            t438,
            t439,
            t440,
            t441,
            t442,
            t443,
            t444,
            t445,
            t446,
            t447,
            t448,
            t449,
            t450,
            t451,
            t452,
            t453,
            t454,
            t455,
            t456,
            t457,
            t458,
            t459,
            t460,
            t461,
            t462,
            t463,
            t464,
            t465,
            t466,
            t467,
            t468,
            t469,
            t470,
            t471,
            t472,
            t473,
            t474,
            t475,
            t476,
            t477,
            t478,
            t479,
            t480,
            t481,
            t482,
            t483,
            t484,
            t485,
            t486,
            t487,
            t488,
            t489,
            t490,
            t491,
            t492,
            t493,
            t494,
            t495,
            t496,
            t497,
            t498,
            t499,
            t500,
            t501,
            t502,
            t503,
            t504,
            t505,
            t506,
            t507,
            t508,
            t509,
            t510,
            t511,
            t512,
            t513,
            t514,
            t515,
            t516,
            t517,
            t518,
            t519,
            t520,
            t521,
            t522,
            t523,
            t524,
            t525,
            t526,
            t527,
            t528,
            t529,
            t530,
            t531,
            t532,
            t533,
            t534,
            t535,
            t536,
            t537,
            t538,
            t539,
            t540,
            t541,
            t542,
            t543,
            t544,
            t545,
            t546,
            t547,
            t548,
            t549,
            t550,
            t551,
            t552,
            t553,
            t554,
            t555,
            t556,
            t557,
            t558,
            t559,
            t560,
            t561,
            t562,
            t563,
            t564,
            t565,
            t566,
            t567,
            t568,
            t569,
            t570,
            t571,
            t572,
            t573,
            t574,
            t575,
            t576,
            t577,
            t578,
            t579,
            t580,
            t581,
            t582,
            t583,
            t584,
            t585,
            t586,
            t587,
            t588,
            t589,
            t590,
            t591,
            t592,
            t593,
            t594,
            t595,
            t596,
            t597,
            t598,
            t599,
            t600,
            t601,
            t602,
            t603,
            t604,
            t605,
            t606,
            t607,
            t608,
            t609,
            t610,
            t611,
            t612,
            t613,
            t614,
            t615,
            t616,
            t617,
            t618,
            t619,
            t620,
            t621,
            t622,
            t623,
            t624,
            t625,
            t626,
            t627,
            t628,
            t629,
            t630,
            t631,
            t632,
            t633,
            t634,
            t635,
            t636,
            t637,
            t638,
            t639,
            t640,
            t641,
            t642,
            t643,
            t644,
            t645,
            t646,
            t647,
            t648,
            t649,
            t650,
            t651,
            t652,
            t653,
            t654,
            t655,
            t656,
            t657,
            t658,
            t659,
            t660,
            t661,
            t662,
            t663,
            t664,
            t665,
            t666,
            t667,
            t668,
            t669,
            t670,
            t671,
            t672,
            t673,
            t674,
            t675,
            t676,
            t677,
            t678,
            t679,
            t680,
            t681,
            t682,
            t683,
            t684,
            t685,
            t686,
            t687,
            t688,
            t689,
            t690,
            t691,
            t692,
            t693,
            t694,
            t695,
            t696,
            t697,
            t698,
            t699,
            t700,
            t701,
            t702,
            t703,
            t704,
            t705,
            t706,
            t707,
            t708,
            t709,
            t710,
            t711,
            t712,
            t713,
            t714,
            t715,
            t716,
            t717,
            t718,
            t719,
            t720,
            t721,
            t722,
            t723,
            t724,
            t725,
            t726,
            t727,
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
            Self::S32 => t32,
            Self::S33 => t33,
            Self::S34 => t34,
            Self::S35 => t35,
            Self::S36 => t36,
            Self::S37 => t37,
            Self::S38 => t38,
            Self::S39 => t39,
            Self::S40 => t40,
            Self::S41 => t41,
            Self::S42 => t42,
            Self::S43 => t43,
            Self::S44 => t44,
            Self::S45 => t45,
            Self::S46 => t46,
            Self::S47 => t47,
            Self::S48 => t48,
            Self::S49 => t49,
            Self::S50 => t50,
            Self::S51 => t51,
            Self::S52 => t52,
            Self::S53 => t53,
            Self::S54 => t54,
            Self::S55 => t55,
            Self::S56 => t56,
            Self::S57 => t57,
            Self::S58 => t58,
            Self::S59 => t59,
            Self::S60 => t60,
            Self::S61 => t61,
            Self::S62 => t62,
            Self::S63 => t63,
            Self::S64 => t64,
            Self::S65 => t65,
            Self::S66 => t66,
            Self::S67 => t67,
            Self::S68 => t68,
            Self::S69 => t69,
            Self::S70 => t70,
            Self::S71 => t71,
            Self::S72 => t72,
            Self::S73 => t73,
            Self::S74 => t74,
            Self::S75 => t75,
            Self::S76 => t76,
            Self::S77 => t77,
            Self::S78 => t78,
            Self::S79 => t79,
            Self::S80 => t80,
            Self::S81 => t81,
            Self::S82 => t82,
            Self::S83 => t83,
            Self::S84 => t84,
            Self::S85 => t85,
            Self::S86 => t86,
            Self::S87 => t87,
            Self::S88 => t88,
            Self::S89 => t89,
            Self::S90 => t90,
            Self::S91 => t91,
            Self::S92 => t92,
            Self::S93 => t93,
            Self::S94 => t94,
            Self::S95 => t95,
            Self::S96 => t96,
            Self::S97 => t97,
            Self::S98 => t98,
            Self::S99 => t99,
            Self::S100 => t100,
            Self::S101 => t101,
            Self::S102 => t102,
            Self::S103 => t103,
            Self::S104 => t104,
            Self::S105 => t105,
            Self::S106 => t106,
            Self::S107 => t107,
            Self::S108 => t108,
            Self::S109 => t109,
            Self::S110 => t110,
            Self::S111 => t111,
            Self::S112 => t112,
            Self::S113 => t113,
            Self::S114 => t114,
            Self::S115 => t115,
            Self::S116 => t116,
            Self::S117 => t117,
            Self::S118 => t118,
            Self::S119 => t119,
            Self::S120 => t120,
            Self::S121 => t121,
            Self::S122 => t122,
            Self::S123 => t123,
            Self::S124 => t124,
            Self::S125 => t125,
            Self::S126 => t126,
            Self::S127 => t127,
            Self::S128 => t128,
            Self::S129 => t129,
            Self::S130 => t130,
            Self::S131 => t131,
            Self::S132 => t132,
            Self::S133 => t133,
            Self::S134 => t134,
            Self::S135 => t135,
            Self::S136 => t136,
            Self::S137 => t137,
            Self::S138 => t138,
            Self::S139 => t139,
            Self::S140 => t140,
            Self::S141 => t141,
            Self::S142 => t142,
            Self::S143 => t143,
            Self::S144 => t144,
            Self::S145 => t145,
            Self::S146 => t146,
            Self::S147 => t147,
            Self::S148 => t148,
            Self::S149 => t149,
            Self::S150 => t150,
            Self::S151 => t151,
            Self::S152 => t152,
            Self::S153 => t153,
            Self::S154 => t154,
            Self::S155 => t155,
            Self::S156 => t156,
            Self::S157 => t157,
            Self::S158 => t158,
            Self::S159 => t159,
            Self::S160 => t160,
            Self::S161 => t161,
            Self::S162 => t162,
            Self::S163 => t163,
            Self::S164 => t164,
            Self::S165 => t165,
            Self::S166 => t166,
            Self::S167 => t167,
            Self::S168 => t168,
            Self::S169 => t169,
            Self::S170 => t170,
            Self::S171 => t171,
            Self::S172 => t172,
            Self::S173 => t173,
            Self::S174 => t174,
            Self::S175 => t175,
            Self::S176 => t176,
            Self::S177 => t177,
            Self::S178 => t178,
            Self::S179 => t179,
            Self::S180 => t180,
            Self::S181 => t181,
            Self::S182 => t182,
            Self::S183 => t183,
            Self::S184 => t184,
            Self::S185 => t185,
            Self::S186 => t186,
            Self::S187 => t187,
            Self::S188 => t188,
            Self::S189 => t189,
            Self::S190 => t190,
            Self::S191 => t191,
            Self::S192 => t192,
            Self::S193 => t193,
            Self::S194 => t194,
            Self::S195 => t195,
            Self::S196 => t196,
            Self::S197 => t197,
            Self::S198 => t198,
            Self::S199 => t199,
            Self::S200 => t200,
            Self::S201 => t201,
            Self::S202 => t202,
            Self::S203 => t203,
            Self::S204 => t204,
            Self::S205 => t205,
            Self::S206 => t206,
            Self::S207 => t207,
            Self::S208 => t208,
            Self::S209 => t209,
            Self::S210 => t210,
            Self::S211 => t211,
            Self::S212 => t212,
            Self::S213 => t213,
            Self::S214 => t214,
            Self::S215 => t215,
            Self::S216 => t216,
            Self::S217 => t217,
            Self::S218 => t218,
            Self::S219 => t219,
            Self::S220 => t220,
            Self::S221 => t221,
            Self::S222 => t222,
            Self::S223 => t223,
            Self::S224 => t224,
            Self::S225 => t225,
            Self::S226 => t226,
            Self::S227 => t227,
            Self::S228 => t228,
            Self::S229 => t229,
            Self::S230 => t230,
            Self::S231 => t231,
            Self::S232 => t232,
            Self::S233 => t233,
            Self::S234 => t234,
            Self::S235 => t235,
            Self::S236 => t236,
            Self::S237 => t237,
            Self::S238 => t238,
            Self::S239 => t239,
            Self::S240 => t240,
            Self::S241 => t241,
            Self::S242 => t242,
            Self::S243 => t243,
            Self::S244 => t244,
            Self::S245 => t245,
            Self::S246 => t246,
            Self::S247 => t247,
            Self::S248 => t248,
            Self::S249 => t249,
            Self::S250 => t250,
            Self::S251 => t251,
            Self::S252 => t252,
            Self::S253 => t253,
            Self::S254 => t254,
            Self::S255 => t255,
            Self::S256 => t256,
            Self::S257 => t257,
            Self::S258 => t258,
            Self::S259 => t259,
            Self::S260 => t260,
            Self::S261 => t261,
            Self::S262 => t262,
            Self::S263 => t263,
            Self::S264 => t264,
            Self::S265 => t265,
            Self::S266 => t266,
            Self::S267 => t267,
            Self::S268 => t268,
            Self::S269 => t269,
            Self::S270 => t270,
            Self::S271 => t271,
            Self::S272 => t272,
            Self::S273 => t273,
            Self::S274 => t274,
            Self::S275 => t275,
            Self::S276 => t276,
            Self::S277 => t277,
            Self::S278 => t278,
            Self::S279 => t279,
            Self::S280 => t280,
            Self::S281 => t281,
            Self::S282 => t282,
            Self::S283 => t283,
            Self::S284 => t284,
            Self::S285 => t285,
            Self::S286 => t286,
            Self::S287 => t287,
            Self::S288 => t288,
            Self::S289 => t289,
            Self::S290 => t290,
            Self::S291 => t291,
            Self::S292 => t292,
            Self::S293 => t293,
            Self::S294 => t294,
            Self::S295 => t295,
            Self::S296 => t296,
            Self::S297 => t297,
            Self::S298 => t298,
            Self::S299 => t299,
            Self::S300 => t300,
            Self::S301 => t301,
            Self::S302 => t302,
            Self::S303 => t303,
            Self::S304 => t304,
            Self::S305 => t305,
            Self::S306 => t306,
            Self::S307 => t307,
            Self::S308 => t308,
            Self::S309 => t309,
            Self::S310 => t310,
            Self::S311 => t311,
            Self::S312 => t312,
            Self::S313 => t313,
            Self::S314 => t314,
            Self::S315 => t315,
            Self::S316 => t316,
            Self::S317 => t317,
            Self::S318 => t318,
            Self::S319 => t319,
            Self::S320 => t320,
            Self::S321 => t321,
            Self::S322 => t322,
            Self::S323 => t323,
            Self::S324 => t324,
            Self::S325 => t325,
            Self::S326 => t326,
            Self::S327 => t327,
            Self::S328 => t328,
            Self::S329 => t329,
            Self::S330 => t330,
            Self::S331 => t331,
            Self::S332 => t332,
            Self::S333 => t333,
            Self::S334 => t334,
            Self::S335 => t335,
            Self::S336 => t336,
            Self::S337 => t337,
            Self::S338 => t338,
            Self::S339 => t339,
            Self::S340 => t340,
            Self::S341 => t341,
            Self::S342 => t342,
            Self::S343 => t343,
            Self::S344 => t344,
            Self::S345 => t345,
            Self::S346 => t346,
            Self::S347 => t347,
            Self::S348 => t348,
            Self::S349 => t349,
            Self::S350 => t350,
            Self::S351 => t351,
            Self::S352 => t352,
            Self::S353 => t353,
            Self::S354 => t354,
            Self::S355 => t355,
            Self::S356 => t356,
            Self::S357 => t357,
            Self::S358 => t358,
            Self::S359 => t359,
            Self::S360 => t360,
            Self::S361 => t361,
            Self::S362 => t362,
            Self::S363 => t363,
            Self::S364 => t364,
            Self::S365 => t365,
            Self::S366 => t366,
            Self::S367 => t367,
            Self::S368 => t368,
            Self::S369 => t369,
            Self::S370 => t370,
            Self::S371 => t371,
            Self::S372 => t372,
            Self::S373 => t373,
            Self::S374 => t374,
            Self::S375 => t375,
            Self::S376 => t376,
            Self::S377 => t377,
            Self::S378 => t378,
            Self::S379 => t379,
            Self::S380 => t380,
            Self::S381 => t381,
            Self::S382 => t382,
            Self::S383 => t383,
            Self::S384 => t384,
            Self::S385 => t385,
            Self::S386 => t386,
            Self::S387 => t387,
            Self::S388 => t388,
            Self::S389 => t389,
            Self::S390 => t390,
            Self::S391 => t391,
            Self::S392 => t392,
            Self::S393 => t393,
            Self::S394 => t394,
            Self::S395 => t395,
            Self::S396 => t396,
            Self::S397 => t397,
            Self::S398 => t398,
            Self::S399 => t399,
            Self::S400 => t400,
            Self::S401 => t401,
            Self::S402 => t402,
            Self::S403 => t403,
            Self::S404 => t404,
            Self::S405 => t405,
            Self::S406 => t406,
            Self::S407 => t407,
            Self::S408 => t408,
            Self::S409 => t409,
            Self::S410 => t410,
            Self::S411 => t411,
            Self::S412 => t412,
            Self::S413 => t413,
            Self::S414 => t414,
            Self::S415 => t415,
            Self::S416 => t416,
            Self::S417 => t417,
            Self::S418 => t418,
            Self::S419 => t419,
            Self::S420 => t420,
            Self::S421 => t421,
            Self::S422 => t422,
            Self::S423 => t423,
            Self::S424 => t424,
            Self::S425 => t425,
            Self::S426 => t426,
            Self::S427 => t427,
            Self::S428 => t428,
            Self::S429 => t429,
            Self::S430 => t430,
            Self::S431 => t431,
            Self::S432 => t432,
            Self::S433 => t433,
            Self::S434 => t434,
            Self::S435 => t435,
            Self::S436 => t436,
            Self::S437 => t437,
            Self::S438 => t438,
            Self::S439 => t439,
            Self::S440 => t440,
            Self::S441 => t441,
            Self::S442 => t442,
            Self::S443 => t443,
            Self::S444 => t444,
            Self::S445 => t445,
            Self::S446 => t446,
            Self::S447 => t447,
            Self::S448 => t448,
            Self::S449 => t449,
            Self::S450 => t450,
            Self::S451 => t451,
            Self::S452 => t452,
            Self::S453 => t453,
            Self::S454 => t454,
            Self::S455 => t455,
            Self::S456 => t456,
            Self::S457 => t457,
            Self::S458 => t458,
            Self::S459 => t459,
            Self::S460 => t460,
            Self::S461 => t461,
            Self::S462 => t462,
            Self::S463 => t463,
            Self::S464 => t464,
            Self::S465 => t465,
            Self::S466 => t466,
            Self::S467 => t467,
            Self::S468 => t468,
            Self::S469 => t469,
            Self::S470 => t470,
            Self::S471 => t471,
            Self::S472 => t472,
            Self::S473 => t473,
            Self::S474 => t474,
            Self::S475 => t475,
            Self::S476 => t476,
            Self::S477 => t477,
            Self::S478 => t478,
            Self::S479 => t479,
            Self::S480 => t480,
            Self::S481 => t481,
            Self::S482 => t482,
            Self::S483 => t483,
            Self::S484 => t484,
            Self::S485 => t485,
            Self::S486 => t486,
            Self::S487 => t487,
            Self::S488 => t488,
            Self::S489 => t489,
            Self::S490 => t490,
            Self::S491 => t491,
            Self::S492 => t492,
            Self::S493 => t493,
            Self::S494 => t494,
            Self::S495 => t495,
            Self::S496 => t496,
            Self::S497 => t497,
            Self::S498 => t498,
            Self::S499 => t499,
            Self::S500 => t500,
            Self::S501 => t501,
            Self::S502 => t502,
            Self::S503 => t503,
            Self::S504 => t504,
            Self::S505 => t505,
            Self::S506 => t506,
            Self::S507 => t507,
            Self::S508 => t508,
            Self::S509 => t509,
            Self::S510 => t510,
            Self::S511 => t511,
            Self::S512 => t512,
            Self::S513 => t513,
            Self::S514 => t514,
            Self::S515 => t515,
            Self::S516 => t516,
            Self::S517 => t517,
            Self::S518 => t518,
            Self::S519 => t519,
            Self::S520 => t520,
            Self::S521 => t521,
            Self::S522 => t522,
            Self::S523 => t523,
            Self::S524 => t524,
            Self::S525 => t525,
            Self::S526 => t526,
            Self::S527 => t527,
            Self::S528 => t528,
            Self::S529 => t529,
            Self::S530 => t530,
            Self::S531 => t531,
            Self::S532 => t532,
            Self::S533 => t533,
            Self::S534 => t534,
            Self::S535 => t535,
            Self::S536 => t536,
            Self::S537 => t537,
            Self::S538 => t538,
            Self::S539 => t539,
            Self::S540 => t540,
            Self::S541 => t541,
            Self::S542 => t542,
            Self::S543 => t543,
            Self::S544 => t544,
            Self::S545 => t545,
            Self::S546 => t546,
            Self::S547 => t547,
            Self::S548 => t548,
            Self::S549 => t549,
            Self::S550 => t550,
            Self::S551 => t551,
            Self::S552 => t552,
            Self::S553 => t553,
            Self::S554 => t554,
            Self::S555 => t555,
            Self::S556 => t556,
            Self::S557 => t557,
            Self::S558 => t558,
            Self::S559 => t559,
            Self::S560 => t560,
            Self::S561 => t561,
            Self::S562 => t562,
            Self::S563 => t563,
            Self::S564 => t564,
            Self::S565 => t565,
            Self::S566 => t566,
            Self::S567 => t567,
            Self::S568 => t568,
            Self::S569 => t569,
            Self::S570 => t570,
            Self::S571 => t571,
            Self::S572 => t572,
            Self::S573 => t573,
            Self::S574 => t574,
            Self::S575 => t575,
            Self::S576 => t576,
            Self::S577 => t577,
            Self::S578 => t578,
            Self::S579 => t579,
            Self::S580 => t580,
            Self::S581 => t581,
            Self::S582 => t582,
            Self::S583 => t583,
            Self::S584 => t584,
            Self::S585 => t585,
            Self::S586 => t586,
            Self::S587 => t587,
            Self::S588 => t588,
            Self::S589 => t589,
            Self::S590 => t590,
            Self::S591 => t591,
            Self::S592 => t592,
            Self::S593 => t593,
            Self::S594 => t594,
            Self::S595 => t595,
            Self::S596 => t596,
            Self::S597 => t597,
            Self::S598 => t598,
            Self::S599 => t599,
            Self::S600 => t600,
            Self::S601 => t601,
            Self::S602 => t602,
            Self::S603 => t603,
            Self::S604 => t604,
            Self::S605 => t605,
            Self::S606 => t606,
            Self::S607 => t607,
            Self::S608 => t608,
            Self::S609 => t609,
            Self::S610 => t610,
            Self::S611 => t611,
            Self::S612 => t612,
            Self::S613 => t613,
            Self::S614 => t614,
            Self::S615 => t615,
            Self::S616 => t616,
            Self::S617 => t617,
            Self::S618 => t618,
            Self::S619 => t619,
            Self::S620 => t620,
            Self::S621 => t621,
            Self::S622 => t622,
            Self::S623 => t623,
            Self::S624 => t624,
            Self::S625 => t625,
            Self::S626 => t626,
            Self::S627 => t627,
            Self::S628 => t628,
            Self::S629 => t629,
            Self::S630 => t630,
            Self::S631 => t631,
            Self::S632 => t632,
            Self::S633 => t633,
            Self::S634 => t634,
            Self::S635 => t635,
            Self::S636 => t636,
            Self::S637 => t637,
            Self::S638 => t638,
            Self::S639 => t639,
            Self::S640 => t640,
            Self::S641 => t641,
            Self::S642 => t642,
            Self::S643 => t643,
            Self::S644 => t644,
            Self::S645 => t645,
            Self::S646 => t646,
            Self::S647 => t647,
            Self::S648 => t648,
            Self::S649 => t649,
            Self::S650 => t650,
            Self::S651 => t651,
            Self::S652 => t652,
            Self::S653 => t653,
            Self::S654 => t654,
            Self::S655 => t655,
            Self::S656 => t656,
            Self::S657 => t657,
            Self::S658 => t658,
            Self::S659 => t659,
            Self::S660 => t660,
            Self::S661 => t661,
            Self::S662 => t662,
            Self::S663 => t663,
            Self::S664 => t664,
            Self::S665 => t665,
            Self::S666 => t666,
            Self::S667 => t667,
            Self::S668 => t668,
            Self::S669 => t669,
            Self::S670 => t670,
            Self::S671 => t671,
            Self::S672 => t672,
            Self::S673 => t673,
            Self::S674 => t674,
            Self::S675 => t675,
            Self::S676 => t676,
            Self::S677 => t677,
            Self::S678 => t678,
            Self::S679 => t679,
            Self::S680 => t680,
            Self::S681 => t681,
            Self::S682 => t682,
            Self::S683 => t683,
            Self::S684 => t684,
            Self::S685 => t685,
            Self::S686 => t686,
            Self::S687 => t687,
            Self::S688 => t688,
            Self::S689 => t689,
            Self::S690 => t690,
            Self::S691 => t691,
            Self::S692 => t692,
            Self::S693 => t693,
            Self::S694 => t694,
            Self::S695 => t695,
            Self::S696 => t696,
            Self::S697 => t697,
            Self::S698 => t698,
            Self::S699 => t699,
            Self::S700 => t700,
            Self::S701 => t701,
            Self::S702 => t702,
            Self::S703 => t703,
            Self::S704 => t704,
            Self::S705 => t705,
            Self::S706 => t706,
            Self::S707 => t707,
            Self::S708 => t708,
            Self::S709 => t709,
            Self::S710 => t710,
            Self::S711 => t711,
            Self::S712 => t712,
            Self::S713 => t713,
            Self::S714 => t714,
            Self::S715 => t715,
            Self::S716 => t716,
            Self::S717 => t717,
            Self::S718 => t718,
            Self::S719 => t719,
            Self::S720 => t720,
            Self::S721 => t721,
            Self::S722 => t722,
            Self::S723 => t723,
            Self::S724 => t724,
            Self::S725 => t725,
            Self::S726 => t726,
            Self::S727 => t727,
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
/// [`SessionTxPoolApSmall::over`] was given. The pool holds the span's unique borrow for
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
pub struct SessionTxPoolApSmall<St: Storage = Owned> {
    /// The slots' bytes. First, so a pool that keeps a state per slot lies as
    /// one did before the book: the slots, then their states.
    store: St,
    /// What the pool keeps of its slots.
    book: St::Book,
}

impl Default for SessionTxPoolApSmall {
    fn default() -> Self {
        Self::new()
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// The pool over its own storage, lending every slot whole (docs/adr/0111
// D4): one state byte per slot, the slot's number for a handle, `&mut self`
// for a transition, and no length to check, the build's being every slot's.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

impl SessionTxPoolApSmall<Owned> {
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
    pub fn link_arm_tx(self, pool: &mut SessionTxPoolApSmall) {
        *self.no.of_mut(&mut pool.book) = SlotState::DmaArmedTx;
    }

    /// Return the slot to the freelist. Spec §synth-5-E:
    /// `cpu-mut → free` ("abort encode" error path) and the
    /// `cpu-mut|cpu-ref → free` author-visible API in §synth-5-E.
    /// Consumes the handle.
    pub fn pool_return(self, pool: &mut SessionTxPoolApSmall) {
        *self.no.of_mut(&mut pool.book) = SlotState::Free;
    }

    /// Read-only borrow of the slot's bytes.
    pub fn read<'a>(&'a self, pool: &'a SessionTxPoolApSmall) -> &'a [u8; SLOT_SIZE] {
        &self.no.of(&pool.store.0).0
    }

    /// Mutable borrow of the slot's bytes.
    pub fn write<'a>(&'a mut self, pool: &'a mut SessionTxPoolApSmall) -> &'a mut [u8; SLOT_SIZE] {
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
    pub fn pool_return(self, pool: &mut SessionTxPoolApSmall) {
        *self.no.of_mut(&mut pool.book) = SlotState::Free;
    }

    /// Read-only borrow of the slot's bytes — `cpu-ref` is a shared
    /// CPU-read state per §synth-5-E.
    pub fn read<'a>(&'a self, pool: &'a SessionTxPoolApSmall) -> &'a [u8; SLOT_SIZE] {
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
    /// Takes `&mut SessionTxPoolApSmall` because a pointer valid for writes
    /// has to be derived from a mutable borrow.
    pub fn dma_armed_rx_ptr(&self, pool: &mut SessionTxPoolApSmall) -> *mut u8 {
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

impl SessionTxPoolApSmall<Owned> {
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
    pub unsafe fn dma_start_rx(self, pool: &mut SessionTxPoolApSmall) {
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
    pub unsafe fn mutate_in_place(self, pool: &mut SessionTxPoolApSmall) -> Slot<CpuMut> {
        *self.no.of_mut(&mut pool.book) = SlotState::CpuMut;
        Slot { no: self.no, generation: (), _state: PhantomData }
    }
}

impl<'a> SessionTxPoolApSmall<Over<'a>> {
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

impl<St: SlotStore> SessionTxPoolApSmall<St> {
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
    /// ([`SessionTxPoolApSmall::take_prefixed`]); the slot progresses through
    /// `DmaArmedTx → DmaBusyTx → Free` via the driver and the TX-complete
    /// IRQ. C5: when `cache-policy: maintain`, emits
    /// `sce_dcache_clean_by_addr` before the state transition (§synth-5-E)
    /// so the DMA controller reads the latest CPU writes from main
    /// memory.
    pub fn link_arm_tx(self, pool: &SessionTxPoolApSmall<impl SlotStore>, frame: usize) -> Result<SlotIndex, Self> {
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
    pub fn pool_return(self, pool: &SessionTxPoolApSmall<impl SlotStore>) {
        pool.free(self.no);
    }

    /// Read-only borrow of the frame's room: the slot's bytes after its
    /// headroom, up to the length it was lent with.
    pub fn read<'a>(&'a self, pool: &'a SessionTxPoolApSmall<impl SlotStore>) -> &'a [u8] {
        let (ptr, len) = pool.frame_room(self.no);
        // SAFETY: the room lies within the slot, which this handle holds in
        // `cpu-mut`; nothing writes it while the handle is borrowed.
        unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
    }

    /// Mutable borrow of the frame's room.
    pub fn write<'a>(&'a mut self, pool: &'a SessionTxPoolApSmall<impl SlotStore>) -> &'a mut [u8] {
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
    pub fn pool_return(self, pool: &SessionTxPoolApSmall<impl SlotStore>) {
        pool.free(self.no);
    }

    /// Read-only borrow of the frame — `cpu-ref` is a shared CPU-read state
    /// per §synth-5-E.
    pub fn read<'a>(&'a self, pool: &'a SessionTxPoolApSmall<impl SlotStore>) -> &'a [u8] {
        let (ptr, len) = pool.frame_room(self.no);
        // SAFETY: the frame lies within the slot, which this handle holds in
        // `cpu-ref`, a state nothing writes.
        unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
    }

    /// Lend the received frame to the `holds` events it raised (docs/adr/0111
    /// D4): the handle is given up for the index the events carry, each event
    /// and each output that borrows from the frame holds the slot
    /// ([`SessionTxPoolApSmall::hold`]), and the last [`SessionTxPoolApSmall::release`] returns it
    /// to the pool. Zero holds is refused and the handle handed back.
    pub fn lend(self, pool: &SessionTxPoolApSmall<impl SlotStore>, holds: u32) -> Result<SlotIndex, Self> {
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
    pub fn dma_armed_rx_ptr(&self, pool: &SessionTxPoolApSmall<impl SlotStore>) -> *mut u8 {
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

impl<St: SlotStore> SessionTxPoolApSmall<St> {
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
    pub unsafe fn dma_start_rx(self, pool: &SessionTxPoolApSmall<impl SlotStore>) {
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
    pub unsafe fn mutate_in_place(self, pool: &SessionTxPoolApSmall<impl SlotStore>) -> Slot<CpuMut, u64> {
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
/// and the slot's return. Implemented for `&mut SessionTxPoolApSmall` over `Owned`,
/// whose transitions take `&mut`, and for `&SessionTxPoolApSmall<St>` over storage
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

impl TxPool for &mut SessionTxPoolApSmall {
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

impl<'p, St: SlotStore> TxPool for &'p SessionTxPoolApSmall<St> {
    type Slot = Slot<CpuMut, u64>;

    /// A lending of the pool's own slot length with no headroom, refused only
    /// when every slot is out: the length and the headroom fit.
    fn tx_acquire(&mut self) -> Option<Self::Slot> {
        let pool: &'p SessionTxPoolApSmall<St> = *self;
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
