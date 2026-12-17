// SCE-MAP: wireexpr:127 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use sce_forge_runtime::codec::{CodecError, SceCursor, SceReader, SceSink};
// RFC §synth-5-B: `VecSink` and the heap-backed `encode_to_vec` facade
// exist where the runtime is built with its `alloc` feature (see
// `backends/rust/forge-runtime/src/codec.rs`). MCU / `no_std` consumers see
// only the sink-based primary `encode` + `SliceSink` paths. The runtime's
// `with_alloc!` reads that choice where the runtime is built, so this unit
// names no feature of the crate that includes it (docs/adr/0053, amendment
// of 2026-12-07).
sce_forge_runtime::with_alloc! {
    use sce_forge_runtime::__private::Vec;
    use sce_forge_runtime::codec::VecSink;
}

use super::wireexpr_local::WireexprLocalView;
use super::wireexpr_nonlocal::WireexprNonlocalView;

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::wireexpr_local::WireexprLocalOwned;
use super::wireexpr_nonlocal::WireexprNonlocalOwned;
/// What `WireexprIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait WireexprStorage: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr_local::WireexprLocalStorage + super::wireexpr_nonlocal::WireexprNonlocalStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr_local::WireexprLocalStorage + super::wireexpr_nonlocal::WireexprNonlocalStorage> WireexprStorage for S {}

/// What `WireexprIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `Wireexpr` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait WireexprLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr_local::WireexprLocalLentStorage + super::wireexpr_nonlocal::WireexprNonlocalLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::wireexpr_local::WireexprLocalLentStorage + super::wireexpr_nonlocal::WireexprNonlocalLentStorage> WireexprLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside WireexprStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (WireexprStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait WireexprFrom<'f>: WireexprStorage + super::wireexpr_local::WireexprLocalFrom<'f> + super::wireexpr_nonlocal::WireexprNonlocalFrom<'f> {
    /// Read a `WireexprIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, n: u8, tag: u8) -> WireexprIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut WireexprIn<Self>, n: u8, tag: u8)
    where
        Self: Sized;
}

impl<'f, S: WireexprStorage + super::wireexpr_local::WireexprLocalFrom<'f> + super::wireexpr_nonlocal::WireexprNonlocalFrom<'f>> WireexprFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, n: u8, tag: u8) -> WireexprIn<S> {
        WireexprIn::<S>::read(cursor, n, tag)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut WireexprIn<S>, n: u8, tag: u8) {
        WireexprIn::<S>::read_into(cursor, out, n, tag);
    }
}

/// What a table of `WireexprIn`, or of a codec it holds, asks of a
/// storage profile beside WireexprStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait WireexprStated: WireexprStorage + ::sce_forge_runtime::table::StatedProfile + super::wireexpr_local::WireexprLocalStated + super::wireexpr_nonlocal::WireexprNonlocalStated {}

impl<S: WireexprStorage + ::sce_forge_runtime::table::StatedProfile + super::wireexpr_local::WireexprLocalStated + super::wireexpr_nonlocal::WireexprNonlocalStated> WireexprStated for S {}

/// What an encode of `WireexprIn` asks of a storage profile beside
/// WireexprStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (WireexprStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait WireexprWrite: WireexprStorage + super::wireexpr_local::WireexprLocalWrite + super::wireexpr_nonlocal::WireexprNonlocalWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &WireexprIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: WireexprStorage + super::wireexpr_local::WireexprLocalWrite + super::wireexpr_nonlocal::WireexprNonlocalWrite> WireexprWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &WireexprIn<S>, w: &mut K) -> Result<(), K::Error> {
        WireexprWire::write_printed(value, w)
    }
}
// `WireexprIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `Wireexpr<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `WireexprOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct WireexprIn<S: WireexprStorage> {
    pub body: WireexprVariantIn<S>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type Wireexpr<'a> = WireexprIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type WireexprOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = WireexprIn<S>;

impl<S: WireexprStorage> Default for WireexprIn<S> {
    fn default() -> Self {
        Self {
            body: Default::default(),
        }
    }
}

// RFC §synth-5-B variant primitive: discriminated-union body for the
// codec's tag-field suffix. Each arm wraps an imported codec's decoded
// value; the optional Default arm preserves the runtime tag value
// alongside its catch-all body.
//
// Variant arms wrap distinct body codecs whose stored forms differ in
// field count and size, so the tagged union is inherently size-disparate.
// The lint's only remedy is boxing the large arm, which adds an
// indirection (and allocation) the generated decode path does not need —
// and which the non-allocating storage profile could not take at all.
// The size spread is the deliberate tagged-union trade-off.
#[allow(clippy::large_enum_variant)]
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum WireexprVariantIn<S: WireexprStorage> {
    WireexprNonlocal(WireexprNonlocalOwned<S>),
    WireexprLocal(WireexprLocalOwned<S>),
}

#[allow(dead_code)]
pub type WireexprVariant<'a> = WireexprVariantIn<::sce_forge_runtime::codec::Lent<'a>>;

#[allow(dead_code)]
pub type WireexprOwnedVariant<S = ::sce_forge_runtime::codec::DefaultStorage> = WireexprVariantIn<S>;

impl<S: WireexprStorage> Default for WireexprVariantIn<S> {
    fn default() -> Self {
        // RFC variant-default-uniformity: pick the declared default
        // arm (`<sce:arm default="true"/>`) so a freshly-constructed
        // envelope round-trips byte-exactly through `encode() ->
        // decode()` — pairs with the inner codec's `<sce:flag value=>`
        // -baked `Default::default()` to close the dispatch loop.
        Self::WireexprLocal(WireexprLocalOwned::<S>::default())
    }
}

// `Wireexpr` is not a table of its value's layout (docs/adr/0180, D1):
// its caller hands it flag inputs, which no table reads, so every build reads and writes it by its printed body.

#[allow(dead_code)]
impl<S: WireexprStorage> WireexprIn<S> {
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
    /// more bytes have arrived (RFC §synth-5-B, docs/adr/0128).
    pub fn decode<'f>(cursor: &mut SceCursor<'f>, n: u8, tag: u8) -> Result<Self, CodecError> where S: WireexprFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out, n, tag)?;
        Ok(_out)
    }

    /// Decode the next frame from `cursor` into `_out`: the bytes, the bounds
    /// and the errors of [`Self::decode`], with each bounded list and embedded
    /// body built in the field where it will live.
    ///
    /// `decode` returns its value, and an inline list moves by copying its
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self, n: u8, tag: u8) -> Result<(), CodecError> where S: WireexprFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, n, tag))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    /// A body on the build's hot path reads the same body by
    /// [`Self::read_into_inline`], held in place (docs/adr/0140).
    #[inline(never)]
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self, n: u8, tag: u8) where S: WireexprFrom<'f> {
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = n;
        // Parent-tag dispatch: `tag` is the dispatch value the
        // caller (parent codec) extracted from its own flag carrier
        // and passed in. The type is fixed at u8 — matches the parent's
        // `<sce:flag>` width upper bound.
        // Dispatch on the tag field; each arm reads its body codec from the
        // reader where `_out.body` holds it, so no arm body is returned up
        // through the variant wrapper (docs/adr/0049). An arm is installed,
        // holding its body's default, only where `_out.body` holds another
        // arm: a destination that holds the arm already, as one a caller
        // reads frame after frame into does, is read into as it is, every
        // field of the body written by its read (docs/adr/0128). The default
        // arm (when declared) carries the runtime tag value so encode can
        // round-trip it back onto the wire.
        match tag {
            0u8 => {
                if !matches!(_out.body, WireexprVariantIn::WireexprNonlocal(_)) {
                    _out.body = WireexprVariantIn::WireexprNonlocal(WireexprNonlocalOwned::<S>::default());
                }
                if let WireexprVariantIn::WireexprNonlocal(_b) = &mut _out.body {
                    WireexprNonlocalOwned::<S>::read_into(cursor, _b, n);
                }
            }
            1u8 => {
                if !matches!(_out.body, WireexprVariantIn::WireexprLocal(_)) {
                    _out.body = WireexprVariantIn::WireexprLocal(WireexprLocalOwned::<S>::default());
                }
                if let WireexprVariantIn::WireexprLocal(_b) = &mut _out.body {
                    WireexprLocalOwned::<S>::read_into(cursor, _b, n);
                }
            }
            // Build-time `codec/variant-arm-unreachable` proves the
            // arm set covers the tag domain without a default, so no tag
            // read from its bits reaches here; a tag outside the arms is a
            // value the tag's set does not hold, recorded as that refusal.
            _ => cursor.fail(CodecError::UndeclaredEnumValue),
        }

    }

    /// [`Self::read_into`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_into_inline<'f>(cursor: &mut SceReader<'f>, _out: &mut Self, n: u8, tag: u8) where S: WireexprFrom<'f> {
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = n;
        // Parent-tag dispatch: `tag` is the dispatch value the
        // caller (parent codec) extracted from its own flag carrier
        // and passed in. The type is fixed at u8 — matches the parent's
        // `<sce:flag>` width upper bound.
        // Dispatch on the tag field; each arm reads its body codec from the
        // reader where `_out.body` holds it, so no arm body is returned up
        // through the variant wrapper (docs/adr/0049). An arm is installed,
        // holding its body's default, only where `_out.body` holds another
        // arm: a destination that holds the arm already, as one a caller
        // reads frame after frame into does, is read into as it is, every
        // field of the body written by its read (docs/adr/0128). The default
        // arm (when declared) carries the runtime tag value so encode can
        // round-trip it back onto the wire.
        match tag {
            0u8 => {
                if !matches!(_out.body, WireexprVariantIn::WireexprNonlocal(_)) {
                    _out.body = WireexprVariantIn::WireexprNonlocal(WireexprNonlocalOwned::<S>::default());
                }
                if let WireexprVariantIn::WireexprNonlocal(_b) = &mut _out.body {
                    WireexprNonlocalOwned::<S>::read_into_inline(cursor, _b, n);
                }
            }
            1u8 => {
                if !matches!(_out.body, WireexprVariantIn::WireexprLocal(_)) {
                    _out.body = WireexprVariantIn::WireexprLocal(WireexprLocalOwned::<S>::default());
                }
                if let WireexprVariantIn::WireexprLocal(_b) = &mut _out.body {
                    WireexprLocalOwned::<S>::read_into_inline(cursor, _b, n);
                }
            }
            // Build-time `codec/variant-arm-unreachable` proves the
            // arm set covers the tag domain without a default, so no tag
            // read from its bits reaches here; a tag outside the arms is a
            // value the tag's set does not hold, recorded as that refusal.
            _ => cursor.fail(CodecError::UndeclaredEnumValue),
        }

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>, n: u8, tag: u8) -> Self where S: WireexprFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, n, tag);
        _out
    }

    /// [`Self::read_into_inline`] of a value of its own: a list's entry, which the
    /// list then holds.
    #[inline(always)]
    pub fn read_inline<'f>(cursor: &mut SceReader<'f>, n: u8, tag: u8) -> Self where S: WireexprFrom<'f> {
        let mut _out = Self::default();
        Self::read_into_inline(cursor, &mut _out, n, tag);
        _out
    }

    /// The largest frame of this codec: no value encodes to more bytes.
    /// What `encode_to_vec` reserves, and the size of a caller-owned
    /// `SliceSink` that holds every frame.
    pub const MAX_ENCODED_BYTES: usize = 65547;

    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: WireexprWrite {
        WireexprWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade. Pre-reserves
        /// `MAX_ENCODED_BYTES` so the worst-case write path performs at
        /// most one allocation, then delegates to `encode` over a
        /// `VecSink`, and returns the freshly-encoded bytes: the encode refuses
        /// no value and the vector cannot run out of room. Callers targeting
        /// zero-alloc hot paths should call `encode` directly against a
        /// caller-owned sink.
        ///
        /// Present exactly where `sce-forge-runtime` is built with its `alloc`
        /// feature, as `VecSink` is: the runtime's `with_alloc!` reads that
        /// choice, so the crate that includes this unit declares nothing for it
        /// (docs/adr/0053, amendment of 2026-12-07). `no_std` builds without
        /// `alloc` see only the sink-based primary `encode`.
        pub fn encode_to_vec(&self) -> Vec<u8> where S: WireexprWrite {
            let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `Wireexpr`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `Wireexpr` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum WireexprVariantForm<'s, A0: ?Sized, A1: ?Sized> {
    WireexprNonlocal(&'s A0),
    WireexprLocal(&'s A1),
}

impl<'s, A0: ?Sized, A1: ?Sized> WireexprVariantForm<'s, A0, A1> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::WireexprNonlocal(_) => 0,
            Self::WireexprLocal(_) => 1,
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `Wireexpr` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`WireexprWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`WireexprSource`], by filling the
/// parts ([`WireexprParts::of`]).
#[doc(hidden)]
pub trait WireexprEnvelopeForm: ::sce_forge_runtime::__private::Form {
}

/// The forms of `Wireexpr` its printed body writes: their fields
/// ([`WireexprEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`WireexprSource`], by filling the
/// parts ([`WireexprParts::of`]).
#[doc(hidden)]
pub trait WireexprForm: WireexprEnvelopeForm {
    /// The arm of the variant this value holds.
    fn body(&self) -> WireexprVariantForm<'_, impl super::wireexpr_nonlocal::WireexprNonlocalForm, impl super::wireexpr_local::WireexprLocalForm>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: WireexprEnvelopeForm + ?Sized> WireexprEnvelopeForm for &T {
}

impl<T: WireexprForm + ?Sized> WireexprForm for &T {
    fn body(&self) -> WireexprVariantForm<'_, impl super::wireexpr_nonlocal::WireexprNonlocalForm, impl super::wireexpr_local::WireexprLocalForm> {
        (**self).body()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `Wireexpr` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`WireexprParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait WireexprEnvelopeSource {
}

/// What a value of `Wireexpr` says: its presented fields ([`WireexprEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait WireexprSource: WireexprEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> WireexprPartsBody<'_>;
}

/// The arm of `Wireexpr`'s variant that [`WireexprParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum WireexprPartsBody<'a> {
    WireexprNonlocal(super::wireexpr_nonlocal::WireexprNonlocalParts<'a>) = 0,
    WireexprLocal(super::wireexpr_local::WireexprLocalParts<'a>) = 1,
}

/// A value of `Wireexpr` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct WireexprParts<'a> {
    /// The arm of the variant this value holds.
    pub body: WireexprPartsBody<'a>,
}

/// The fields of [`WireexprParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct WireexprEnvelopeParts {
}

impl<'a> ::sce_forge_runtime::__private::Form for WireexprParts<'a> {}

impl ::sce_forge_runtime::__private::Form for WireexprEnvelopeParts {}

impl<'a> WireexprEnvelopeForm for WireexprParts<'a> {
}

impl<'a> WireexprForm for WireexprParts<'a> {
    fn body(&self) -> WireexprVariantForm<'_, impl super::wireexpr_nonlocal::WireexprNonlocalForm, impl super::wireexpr_local::WireexprLocalForm> {
        match &self.body {
            WireexprPartsBody::WireexprNonlocal(_b) => WireexprVariantForm::WireexprNonlocal(_b),
            WireexprPartsBody::WireexprLocal(_b) => WireexprVariantForm::WireexprLocal(_b),
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        WireexprWire::write_printed(self, w)
    }
}

impl WireexprEnvelopeForm for WireexprEnvelopeParts {
}

#[allow(dead_code)]
impl<'a> WireexprParts<'a> {
    /// The parts of what `src` says, each accessor of [`WireexprSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: WireexprSource + ?Sized>(src: &'a S) -> Self {
        Self {
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        WireexprWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl WireexprEnvelopeParts {
    /// The parts of what `src` says, each accessor of [`WireexprEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: WireexprEnvelopeSource + ?Sized>(_src: &S) -> Self {
        Self {
        }
    }
}

#[allow(dead_code)]
impl<'a> WireexprParts<'a> {
    /// The least value of `Wireexpr`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        body: WireexprPartsBody::WireexprLocal(<super::wireexpr_local::WireexprLocalParts<'a>>::VACANT),
    };
}

impl<S: WireexprWrite> ::sce_forge_runtime::__private::Form for WireexprOwned<S> {}

impl<S: WireexprWrite> WireexprEnvelopeForm for WireexprOwned<S> {
}

impl<S: WireexprWrite> WireexprForm for WireexprOwned<S> {
    fn body(&self) -> WireexprVariantForm<'_, impl super::wireexpr_nonlocal::WireexprNonlocalForm, impl super::wireexpr_local::WireexprLocalForm> {
        match &self.body {
            WireexprOwnedVariant::WireexprNonlocal(_b) => WireexprVariantForm::WireexprNonlocal(_b),
            WireexprOwnedVariant::WireexprLocal(_b) => WireexprVariantForm::WireexprLocal(_b),
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        WireexprWire::write_printed(self, w)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for WireexprView<'a> {}

impl<'a> WireexprEnvelopeForm for WireexprView<'a> {
}

impl<'a> WireexprForm for WireexprView<'a> {
    fn body(&self) -> WireexprVariantForm<'_, impl super::wireexpr_nonlocal::WireexprNonlocalForm, impl super::wireexpr_local::WireexprLocalForm> {
        match &self.body {
            WireexprViewVariant::WireexprNonlocal(_b) => WireexprVariantForm::WireexprNonlocal(_b),
            WireexprViewVariant::WireexprLocal(_b) => WireexprVariantForm::WireexprLocal(_b),
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        WireexprWire::write_printed(self, w)
    }
}

/// The codec `Wireexpr` itself: what writes a form of its value (its value,
/// its view or its parts, [`WireexprParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WireexprWire;

#[allow(dead_code)]
impl WireexprWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `Wireexpr::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: WireexprForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The flag-input `N` that `src` says: the input the arm it holds says.
    /// A parent hands the decode this bit and derives it from here for the
    /// encode.
    pub fn input_n<S: WireexprForm + ?Sized>(src: &S) -> bool {
        match WireexprForm::body(src) { WireexprVariantForm::WireexprNonlocal(_b) => super::wireexpr_nonlocal::WireexprNonlocalWire::input_n(_b), WireexprVariantForm::WireexprLocal(_b) => super::wireexpr_local::WireexprLocalWire::input_n(_b), }
    }

    /// The tag of the arm `src` holds ([`WireexprVariantForm::tag`]).
    pub fn tag_of<S: WireexprForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    #[inline(never)]
    pub fn write_printed<S: WireexprForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        match src.body() {
            WireexprVariantForm::WireexprNonlocal(_b) => super::wireexpr_nonlocal::WireexprNonlocalForm::write_form(_b, w)?,
            WireexprVariantForm::WireexprLocal(_b) => super::wireexpr_local::WireexprLocalForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of<S: WireexprForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        _n += match src.body() {
            WireexprVariantForm::WireexprNonlocal(_b) => super::wireexpr_nonlocal::WireexprNonlocalWire::size_of(_b),
            WireexprVariantForm::WireexprLocal(_b) => super::wireexpr_local::WireexprLocalWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `WireexprPartsBody::WireexprNonlocal`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_wireexpr_nonlocal<K: SceSink>(src: &WireexprEnvelopeParts, body: &super::wireexpr_nonlocal::WireexprNonlocalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_wireexpr_nonlocal(src, body, w)
    }

    /// [`Self::encode_wireexpr_nonlocal`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_wireexpr_nonlocal<K: SceSink>(src: &WireexprEnvelopeParts, body: &super::wireexpr_nonlocal::WireexprNonlocalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::wireexpr_nonlocal::WireexprNonlocalForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_wireexpr_nonlocal`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_wireexpr_nonlocal(src: &WireexprEnvelopeParts, body: &super::wireexpr_nonlocal::WireexprNonlocalParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::wireexpr_nonlocal::WireexprNonlocalWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `WireexprPartsBody::WireexprLocal`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_wireexpr_local<K: SceSink>(src: &WireexprEnvelopeParts, body: &super::wireexpr_local::WireexprLocalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_wireexpr_local(src, body, w)
    }

    /// [`Self::encode_wireexpr_local`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_wireexpr_local<K: SceSink>(src: &WireexprEnvelopeParts, body: &super::wireexpr_local::WireexprLocalParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::wireexpr_local::WireexprLocalForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_wireexpr_local`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_wireexpr_local(src: &WireexprEnvelopeParts, body: &super::wireexpr_local::WireexprLocalParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::wireexpr_local::WireexprLocalWire::size_of(body);
        _n
    }
}

impl<S: WireexprForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for WireexprWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as WireexprForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl WireexprWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: WireexprForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: WireexprForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as WireexprForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `WireexprView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait WireexprHook<'f>: super::wireexpr_nonlocal::WireexprNonlocalHook<'f> + super::wireexpr_local::WireexprLocalHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::wireexpr_nonlocal::WireexprNonlocalHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::wireexpr_local::WireexprLocalHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        None
    }

    /// Show `entry`, an entry of the chain `site` the view's table read, to the
    /// `ChainHook` of its type; `None` for an entry of a type no chain the read
    /// reaches holds.
    #[doc(hidden)]
    fn show_table_entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Option<Result<(), ::sce_forge_runtime::codec::EntryRefused>> {
        if let Some(shown) = <Self as super::wireexpr_nonlocal::WireexprNonlocalHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::wireexpr_local::WireexprLocalHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        None
    }

    /// The set of rules the `ChainHook` of the type of `entry` judges the entries
    /// of the chain `site` by (docs/adr/0199, D1); `None` for an entry of a type no
    /// chain the read reaches holds.
    #[doc(hidden)]
    fn table_admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> Option<&'static ::sce_forge_runtime::codec::AdmissionSet> {
        if let Some(set) = <Self as super::wireexpr_nonlocal::WireexprNonlocalHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::wireexpr_local::WireexprLocalHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        None
    }

    /// Hand `refused`, the entry of the chain `site` its admission refused, to the
    /// `ChainHook` of the type of `entry` (docs/adr/0199, D5); false for an entry of
    /// a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) -> bool {
        <Self as super::wireexpr_nonlocal::WireexprNonlocalHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::wireexpr_local::WireexprLocalHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> WireexprHook<'f> for H where H: super::wireexpr_nonlocal::WireexprNonlocalHook<'f> + super::wireexpr_local::WireexprLocalHook<'f> {}

/// A `WireexprHook` as the hook the table of `WireexprView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct WireexprTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + WireexprHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for WireexprTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as WireexprHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as WireexprHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as WireexprHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as WireexprHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// The number each carrier of `Wireexpr` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for WireexprView<'a> {
    #[inline]
    fn carrier(&self, _field: u8) -> u64 {
        0
    }
}
// `WireexprView` is what a decode of `Wireexpr` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `Wireexpr` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `Wireexpr::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum WireexprViewVariant<'a> {
    WireexprNonlocal(WireexprNonlocalView<'a>),
    WireexprLocal(WireexprLocalView<'a>),
}

impl<'a> Default for WireexprViewVariant<'a> {
    fn default() -> Self {
        Self::WireexprLocal(WireexprLocalView::default())
    }
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct WireexprView<'a> {
    pub body: WireexprViewVariant<'a>,
}
#[allow(dead_code)]
impl<'a> WireexprView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`WireexprIn::decode`], held as a view. On success the
    /// cursor advances past the consumed bytes; on a refusal it does not move.
    /// The view is the value its read builds, answered as it is: no default of
    /// it is made first and copied over (docs/adr/0137).
    pub fn decode(cursor: &mut SceCursor<'a>, n: u8, tag: u8) -> Result<Self, CodecError> {
        cursor.read_frame(|cursor| Self::read(cursor, n, tag))
    }

    /// [`Self::decode`] into a destination the caller owns, read where it
    /// stands ([`Self::read_into`]): no view is built elsewhere and copied in
    /// (docs/adr/0227). On `Err`, `_out` holds what the reads made of the
    /// frame and is not to be read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self, n: u8, tag: u8) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, n, tag))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view: the
    /// view's default read into by [`Self::read_into`], the one body of a view
    /// that holds a body, an arm of its variant or an embedded body, read where
    /// it stands (docs/adr/0227, amendment of 2026-12-13). Every read is total,
    /// each refusal is recorded in the reader and the first of them is the
    /// frame's verdict.
    pub fn read(cursor: &mut SceReader<'a>, n: u8, tag: u8) -> Self {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, n, tag);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195).
    #[inline(always)]
    pub fn read_with<H: WireexprHook<'a>>(cursor: &mut SceReader<'a>, n: u8, tag: u8, _hook: &mut H) -> Self {
        Self::read(cursor, n, tag)
    }

    /// [`Self::read_with`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_with_inline<H: WireexprHook<'a>>(cursor: &mut SceReader<'a>, n: u8, tag: u8, _hook: &mut H) -> Self {
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = n;
        // Parent-tag dispatch: `tag` is the dispatch value the
        // caller (parent codec) extracted from its own flag carrier
        // and passed in. The type is fixed at u8 — matches the parent's
        // `<sce:flag>` width upper bound.
        // Dispatch on the tag field; each arm reads its body's view as a value
        // from the reader and is made of it once, so no arm is installed
        // holding a default body before its body is read (docs/adr/0128). The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        let body = match tag {
            0u8 => WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView::read_with_inline(cursor, n, _hook)),
            1u8 => WireexprViewVariant::WireexprLocal(WireexprLocalView::read_with_inline(cursor, n, _hook)),
            // Build-time `codec/variant-arm-unreachable` proves the
            // arm set covers the tag domain without a default, so no tag
            // read from its bits reaches here; a tag outside the arms is a
            // value the tag's set does not hold, recorded as that refusal,
            // and the view is the arm the reader's verdict discards.
            _ => {
                cursor.fail(CodecError::UndeclaredEnumValue);
                WireexprViewVariant::default()
            }
        };
        Self {
            body,
        }

    }

    /// [`Self::read`] into `_out`, the place the caller names
    /// (docs/adr/0227): each field is written there once and each body the
    /// view holds, an arm of its variant or an embedded body, is read where it
    /// stands in `_out`, in place where `_out` holds that arm or a present
    /// body already, as a destination read into frame after frame does. An arm
    /// `_out` does not hold, or a gated body it holds none of, is first made
    /// holding its body's default, so each body is read by one call, and this
    /// is the one body of the view (docs/adr/0227, amendment of 2026-12-13).
    /// On a refusal `_out` holds what the reads made of the frame and is not
    /// to be read.
    ///
    /// No read of this view reaches a chain, so no hook is shown an entry: the
    /// body is read here, one function whatever hook
    /// [`Self::read_into_with`] is handed (docs/adr/0195).
    #[inline(never)]
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self, n: u8, tag: u8) {
        let _hook = &mut ();
        // Declared-but-unconsumed flag inputs: defensive suppress per declared
        // `<sce:flag-input>` so codecs that haven't (yet) consumed an
        // input via `present-if` compile cleanly. The validator enforces
        // declaration; consumption is a per-codec design choice.
        let _ = n;
        // Parent-tag dispatch: `tag` is the dispatch value the
        // caller (parent codec) extracted from its own flag carrier
        // and passed in. The type is fixed at u8 — matches the parent's
        // `<sce:flag>` width upper bound.
        // Dispatch on the tag field; each arm reads its body's view where
        // `_out.body` holds it (docs/adr/0227), by one call: where it holds
        // another arm, the arm is first made holding its body's default, as
        // the eager form installs it, so the body is read in place by its read
        // into place alone and no value read of it is reached from here
        // (docs/adr/0227, amendment of 2026-12-13). A destination read into
        // frame after frame holds the arm already and is read as it is. The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        match tag {
            0u8 => {
                if !matches!(_out.body, WireexprViewVariant::WireexprNonlocal(_)) {
                    _out.body = WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView::default());
                }
                if let WireexprViewVariant::WireexprNonlocal(_b) = &mut _out.body {
                    WireexprNonlocalView::read_into_with(cursor, _b, n, _hook);
                }
            }
            1u8 => {
                if !matches!(_out.body, WireexprViewVariant::WireexprLocal(_)) {
                    _out.body = WireexprViewVariant::WireexprLocal(WireexprLocalView::default());
                }
                if let WireexprViewVariant::WireexprLocal(_b) = &mut _out.body {
                    WireexprLocalView::read_into_with(cursor, _b, n, _hook);
                }
            }
            // Build-time `codec/variant-arm-unreachable` proves the
            // arm set covers the tag domain without a default, so no tag
            // read from its bits reaches here; a tag outside the arms is a
            // value the tag's set does not hold, recorded as that refusal,
            // and `_out` is not to be read.
            _ => cursor.fail(CodecError::UndeclaredEnumValue),
        }

    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook: no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195, docs/adr/0227).
    #[inline(always)]
    pub fn read_into_with<H: WireexprHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, n: u8, tag: u8, _hook: &mut H) {
        Self::read_into(cursor, _out, n, tag);
    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: WireexprHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, n: u8, tag: u8, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, n, tag, hook))
    }

    /// Fill `_out`, the builder form [`WireexprIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut WireexprIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: WireexprLentStorage {
        match &self.body {
            WireexprViewVariant::WireexprNonlocal(_b) => {
                _out.body = WireexprVariantIn::WireexprNonlocal(Default::default());
                if let WireexprVariantIn::WireexprNonlocal(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            WireexprViewVariant::WireexprLocal(_b) => {
                _out.body = WireexprVariantIn::WireexprLocal(Default::default());
                if let WireexprVariantIn::WireexprLocal(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }

    /// Worst-case encoded byte count for this codec, as
    /// [`WireexprIn::MAX_ENCODED_BYTES`].
    pub const MAX_ENCODED_BYTES: usize = 65547;

    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`WireexprIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        WireexprWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade over [`Self::encode`], which refuses no
        /// value (docs/adr/0065).
        pub fn encode_to_vec(&self) -> Vec<u8> {
            let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

// ── Owned projection (storage-parameterised native form) ─────────────
// `Wireexpr<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `WireexprOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `WireexprOwned<Heap>` holds growable
// containers with the declared capacities advisory, `WireexprOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `WireexprOwned` alone is the build's
// default profile. Because the non-allocating profile is a *type*, this mirror
// carries no `alloc` gate at all — a list- or embed-bearing codec has an owned
// form on the heap-free tier too, and a heap-capable consumer can still pin a
// value to storage that is guaranteed not to allocate.
//
// `try_into_owned` is the fallible direction (one `?` per profile: on the
// growable profile the copy cannot fail, on the inline profile it enforces
// each declared bound); `as_borrowed` re-borrows any profile back
// into the single borrowed view that owns `encode`; `transcode_in` moves a
// value between profiles as a checked projection rather than a re-decode.
//
// Decoding picks the profile from the call (`try_into_owned_in::<Inline>()`).
// Hand-assembling one instead names it on the value or its binding —
// `let v: WireexprOwned = WireexprOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> WireexprVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: WireexprLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: WireexprFrom<'a>>(self) -> Result<WireexprOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::WireexprNonlocal(_b) => WireexprOwnedVariant::WireexprNonlocal(_b.try_into_owned_in::<S>()?),
            Self::WireexprLocal(_b) => WireexprOwnedVariant::WireexprLocal(_b.try_into_owned_in::<S>()?),
        })
    }

    /// The same projection at the build's default storage profile.
    pub fn try_into_owned(self) -> Result<WireexprOwnedVariant, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: WireexprStorage> WireexprOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn as_borrowed(&self) -> WireexprVariantIn<::sce_forge_runtime::codec::Lent<'_, S>> {
        let mut _out = Default::default();
        self.as_borrowed_into(&mut _out);
        _out
    }

    /// [`Self::as_borrowed`] into a destination the caller
    /// owns: the active arm is installed in `_out` holding its body's default
    /// and that body is projected where it sits, so the arm body is never
    /// returned up through the variant wrapper.
    ///
    /// A bounded list moves by copying its whole declared capacity, so a
    /// projection that returns one copies the declared maximum at every layer
    /// it passes through. A caller on a path where that shows projects into a
    /// destination it owns. On `Err`, `_out` holds what was projected so far.
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut WireexprVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        match self {
            WireexprOwnedVariant::WireexprNonlocal(_b) => {
                *_out = WireexprVariantIn::WireexprNonlocal(Default::default());
                if let WireexprVariantIn::WireexprNonlocal(_o) = _out {
                    _b.as_borrowed_into(_o);
                }
            }
            WireexprOwnedVariant::WireexprLocal(_b) => {
                *_out = WireexprVariantIn::WireexprLocal(Default::default());
                if let WireexprVariantIn::WireexprLocal(_o) = _out {
                    _b.as_borrowed_into(_o);
                }
            }
        }
        
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `Wireexpr<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> WireexprIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: WireexprLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`WireexprOwned`] held in the given storage profile. Call at
    /// a decode boundary when the decoded value must outlive the input
    /// buffer — stored in a long-lived enum, moved across an async task, or
    /// inserted by value into a bounded-collection.
    ///
    /// Fallible for profile uniformity. Every value of this type is within
    /// each declared bound, since its lists, bytes and text hold their bounds
    /// in their types (docs/adr/0077 §3), and the inline and growable profiles
    /// hold each field at its bound, so the projection does not fail on them.
    /// A profile whose capacity is below a bound raises
    /// `CodecError::CapacityExceeded` for a value it cannot hold.
    pub fn try_into_owned_in<S: WireexprFrom<'a>>(self) -> Result<WireexprOwned<S>, CodecError> {
        Ok(WireexprOwned {
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<WireexprOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: WireexprStorage> WireexprOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    pub fn as_borrowed(&self) -> WireexprIn<::sce_forge_runtime::codec::Lent<'_, S>> {
        let mut _out = Default::default();
        self.as_borrowed_into(&mut _out);
        _out
    }

    /// [`Self::as_borrowed`] into a destination the caller owns, each
    /// bounded list and embedded body projected in the field where it sits.
    ///
    /// A bounded list moves by copying its whole declared capacity, so a
    /// projection that returns one copies the declared maximum at every layer
    /// it passes through (the optional wrapper, the borrowed struct, the
    /// variant, the caller's binding), however few entries the list holds. A
    /// caller on a path where that shows projects into a destination it owns,
    /// then encodes from it. On `Err`, `_out` holds what was projected so far
    /// and is not to be read.
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut WireexprIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        self.body.as_borrowed_into(&mut _out.body);
        
    }

    /// Move this value to a different storage profile — growable to inline
    /// when handing it to a path that must not allocate, or inline to
    /// growable when it is leaving that path.
    ///
    /// A checked projection through the borrowed view, not a re-decode: the
    /// bytes are copied once and every destination capacity is enforced, so
    /// a value that cannot fit the target profile is rejected here rather
    /// than truncated.
    pub fn transcode_in<D: for<'x> WireexprFrom<'x>>(&self) -> Result<WireexprOwned<D>, CodecError> {
        self.as_borrowed().try_into_owned_in::<D>()
    }
}

/// What the origin projection of `Wireexpr` asks of a storage profile
/// beside WireexprStorage: that it is an origin profile, and
/// that each byte string and text of `Wireexpr` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait WireexprOrigin: WireexprStorage + ::sce_forge_runtime::codec::OriginStorage + super::wireexpr_local::WireexprLocalOrigin + super::wireexpr_nonlocal::WireexprNonlocalOrigin {}

impl<S: WireexprStorage + ::sce_forge_runtime::codec::OriginStorage + super::wireexpr_local::WireexprLocalOrigin + super::wireexpr_nonlocal::WireexprNonlocalOrigin> WireexprOrigin for S {}

#[allow(dead_code)]
impl<'a, D> WireexprVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: WireexprLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: WireexprOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<WireexprOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::WireexprNonlocal(_b) => WireexprOwnedVariant::WireexprNonlocal(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::WireexprLocal(_b) => WireexprOwnedVariant::WireexprLocal(_b.try_into_owned_in_origin::<S>(origin)?),
        })
    }
}

#[allow(dead_code)]
impl<'a, D> WireexprIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: WireexprLentStorage {
    /// Project this borrowed view into an owned [`WireexprOwned`]
    /// whose byte and text containers are each built from the slice AND
    /// `origin`, the buffer the view was decoded from, by the
    /// container the profile holds that field in. A container that shares
    /// that buffer refers back to it instead of copying out of it; what the
    /// origin is, and what to do with a slice that does not come from it, is
    /// the profile's to say, field by field.
    ///
    /// `try_into_owned_in` stays the copying projection. Every codec this one
    /// embeds, repeats or dispatches to must have been generated with
    /// `--owned-origin` as well.
    pub fn try_into_owned_in_origin<S: WireexprOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<WireexprOwned<S>, CodecError> {
        Ok(WireexprOwned {
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}