// SCE-MAP: linkstate_weight:49 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use sce_forge_runtime::codec::{CodecError, SceCursor, SceReader, SceSink};
// RFC §synth-5-B: `VecSink` and the heap-backed `encode_to_vec` facade
// are gated on the `alloc` feature (see
// `backends/rust/forge-runtime/src/codec.rs`). MCU / `no_std` consumers see
// only the sink-based primary `encode` + `SliceSink` paths.
#[cfg(feature = "alloc")]
extern crate alloc;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;
#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::VecSink;


// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
#[allow(dead_code)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct LinkstateWeight {
    pub weight: u64,
}

/// The fields of `LinkstateWeight` in wire order, read by the runtime's one
/// walker: the codec is read once per event, not on the per-message path
/// (docs/adr/0155).
static LINKSTATE_WEIGHT_FIELDS: ::sce_forge_runtime::codec::FieldTable = {
    use ::sce_forge_runtime::codec::{FieldTable, Gate, Read, Row};
    const ROWS: &[Row] = &[
        Row { read: Read::Zint { bits: 64 }, gate: Gate::Always },
    ];
    FieldTable::new(ROWS)
};

// The stores of `LinkstateWeight` by the index of each row of LINKSTATE_WEIGHT_FIELDS.
impl<'f> ::sce_forge_runtime::codec::TableOut<'f> for LinkstateWeight {
    fn number(&mut self, row: usize, value: u64) {
        if row == 0 {
                self.weight = value;
        }
    }
}

/// A value of `LinkstateWeight` as the rows of `LINKSTATE_WEIGHT_FIELDS` say it, read through
/// [`LinkstateWeightSource`] by the runtime's one writer (docs/adr/0155).
struct LinkstateWeightRows<'s, S: ?Sized>(&'s S);

impl<S: LinkstateWeightSource + ?Sized, E: ::core::fmt::Debug> ::sce_forge_runtime::codec::TableSource<E> for LinkstateWeightRows<'_, S> {
    fn number(&self, row: usize) -> u64 {
        match row {
            0 => {
                u64::from(self.0.weight())
            }
            _ => 0,
        }
    }
}

#[allow(dead_code)]
impl LinkstateWeight {
    /// Construct an instance with every field at its own type's
    /// [`Default`]. Generated procedure_l2 code stores codec instances
    /// as owned members and needs an infallible constructor to
    /// initialize them before any `encode()` or `decode()` call. An
    /// enum-typed field starts at the first variant its document
    /// declares, not at the carrier's zero: a closed set does not hold
    /// a value it never declared.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`. On success the cursor advances
    /// past the consumed bytes; on a refusal it does not move, so a caller that
    /// receives `NeedMoreBytes` reads the frame again from the same place once
    /// more bytes have arrived (RFC §synth-5-B L494-519, docs/adr/0128).
    pub fn decode(cursor: &mut SceCursor<'_>) -> Result<Self, CodecError> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out)?;
        Ok(_out)
    }

    /// Decode the next frame from `cursor` into `_out`: the bytes, the bounds
    /// and the errors of [`Self::decode`], with each bounded list and embedded
    /// body built in the field where it will live.
    ///
    /// `decode` returns its value, and a `heapless::Vec` moves by copying its
    /// whole declared capacity, so every hop a decoded list takes on the way
    /// up (the struct literal, `Ok(..)`, a variant wrapper, the caller's own
    /// binding) copies the declared maximum however few entries the wire held.
    /// A caller on a path where that shows decodes into a destination it owns.
    ///
    /// A field past what the profile holds is read on and not held, and the
    /// frame is refused with `CapacityExceeded` only once it is read whole and
    /// every refusal of its own has had its turn (docs/adr/0077 §7), so this
    /// node and one that holds more refuse a malformed frame alike. On `Err`,
    /// `_out` holds the fields decoded so far and is not to be read; each of
    /// them holds what its type says.
    pub fn decode_into(cursor: &mut SceCursor<'_>, _out: &mut Self) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    /// The body is the table of its fields, read by the runtime's one walker
    /// (docs/adr/0155): one call, placed by its sites as every body read is.
    #[inline(never)]
    pub fn read_into(cursor: &mut SceReader<'_>, _out: &mut Self) {
        ::sce_forge_runtime::codec::read_table(cursor, &LINKSTATE_WEIGHT_FIELDS, &[], _out);
    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read(cursor: &mut SceReader<'_>) -> Self {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): `LinkstateWeight` is its own view and holds no chain,
    /// so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_with<H>(cursor: &mut SceReader<'_>, _hook: &mut H) -> Self {
        Self::read(cursor)
    }

    /// Worst-case encoded byte count for this codec — the upper bound
    /// against which `VecSink::new` reserves capacity in the
    /// `encode_to_vec` facade, and the natural reserve hint for
    /// caller-owned `SliceSink` allocations.
    pub const MAX_ENCODED_BYTES: usize = 9;

    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        LinkstateWeightWire::encode_source(self, w)
    }

    /// Heap-backed convenience facade. Pre-reserves
    /// `MAX_ENCODED_BYTES` so the worst-case write path performs at
    /// most one allocation, then delegates to `encode` over a
    /// `VecSink`, and returns the freshly-encoded bytes: the encode refuses
    /// no value and the vector cannot run out of room. Callers targeting
    /// zero-alloc hot paths should call `encode` directly against a
    /// caller-owned sink.
    ///
    /// Gated on the `alloc` feature — `VecSink` lives behind the
    /// same gate (see `backends/rust/forge-runtime/src/codec.rs`). MCU /
    /// `no_std` builds without `alloc` only see the sink-based
    /// primary `encode`.
    #[cfg(feature = "alloc")]
    pub fn encode_to_vec(&self) -> Vec<u8> {
        let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
        let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
        _sce_v
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `LinkstateWeight` says: its presented fields. A length, a count
/// or the flag a gated field is announced by is not among them; the
/// encode computes those from what is ([`LinkstateWeightWire::encode_source`]).
pub trait LinkstateWeightSource {
    /// The `weight` field.
    fn weight(&self) -> u64;
}

impl<T: LinkstateWeightSource + ?Sized> LinkstateWeightSource for &T {
    fn weight(&self) -> u64 {
        (**self).weight()
    }
}

/// A value of `LinkstateWeight` held in the types a caller already has: a source
/// ([`LinkstateWeightSource`]) whose lists are slices within their bounds and whose
/// bodies are references.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct LinkstateWeightParts {
    /// The `weight` field.
    pub weight: u64,
}

impl LinkstateWeightSource for LinkstateWeightParts {
    fn weight(&self) -> u64 {
        self.weight
    }
}

#[allow(dead_code)]
impl LinkstateWeightParts {
    /// The parts of what `src` says, each accessor of [`LinkstateWeightSource`] read
    /// once: the one form a codec that holds this one writes it from,
    /// whatever form the value it is handed is in (docs/adr/0058).
    #[doc(hidden)]
    pub fn of<S: LinkstateWeightSource + ?Sized>(src: &S) -> Self {
        Self {
            weight: src.weight(),
        }
    }
}

impl LinkstateWeightSource for LinkstateWeight {
    fn weight(&self) -> u64 {
        self.weight
    }
}

/// The codec `LinkstateWeight` itself: what writes a value read through
/// [`LinkstateWeightSource`], holding no value and naming no storage profile. Every
/// form of the value, a parent and a view write through it, so a profile
/// that cannot hold some field is never asked for here (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LinkstateWeightWire;

#[allow(dead_code)]
impl LinkstateWeightWire {
    /// Encode what `src` says into the caller-owned sink: the bytes
    /// `LinkstateWeight::encode` writes for the value it holds, read through
    /// [`LinkstateWeightSource`]. A length, a count or a gate flag is computed from what
    /// `src` presents. Every value `src` can present has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_source<S: LinkstateWeightSource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_source(src, w)
    }

    /// [`Self::encode_source`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_source<S: LinkstateWeightSource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        ::sce_forge_runtime::codec::write_table(w, &LINKSTATE_WEIGHT_FIELDS, &[], &LinkstateWeightRows(src))
    }

    /// The bytes [`Self::write_source`] writes for `src`, counted with
    /// nothing written.
    #[doc(hidden)]
    pub fn count_source<S: LinkstateWeightSource + ?Sized>(src: &S) -> usize {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        let Ok(()) = Self::write_source(src, &mut _c);
        _c.len()
    }
}

impl<S: LinkstateWeightSource + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for LinkstateWeightWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        Self::write_source(src, w)
    }
}

#[allow(dead_code)]
impl LinkstateWeightWire {
    /// The size of the frame [`Self::encode_source`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: LinkstateWeightSource + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: LinkstateWeightSource + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        Self::write_source(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `LinkstateWeightView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them.
#[allow(dead_code)]
pub trait LinkstateWeightHook<'f> {}

impl<'f, H: ?Sized> LinkstateWeightHook<'f> for H {}

/// How a list of `LinkstateWeight` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct LinkstateWeightWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for LinkstateWeightWalk {
    type Entry<'b> = LinkstateWeightView;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        LinkstateWeightView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: LinkstateWeightHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for LinkstateWeightWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        LinkstateWeightView::read_with(_r, _h)
    }
}

// `LinkstateWeight` holds no bounded list, embedded body or variant, so a
// view of it would hold what it holds. Its view is the codec itself under the
// name every codec's view has, which lets a codec that embeds, lists or
// dispatches to it name `LinkstateWeightView` whatever kind of codec it is.
#[allow(dead_code)]
pub type LinkstateWeightView = LinkstateWeight;

#[allow(dead_code)]
impl LinkstateWeight {
    /// Fill `_out` with what this value says, as the view of any other codec
    /// does (`LinkstateWeightView` is this type, so it takes part in the same
    /// call).
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder(&self, _out: &mut Self) -> Result<(), CodecError> {
        _out.clone_from(self);
        Ok(())
    }
}