// SCE-MAP: query_ext_body:15 :: _forge_body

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

use super::ext_unit::ExtUnit;
use super::ext_zint::ExtZint;

use super::ext_unit::ExtUnitView;
use super::ext_zint::ExtZintView;
use super::ext_zbuf::ExtZbufView;

/// A tag `QueryExtBody` names no arm for, which its default arm holds: a
/// value inside the 8 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct QueryExtBodyUnknownTag(u8);

#[allow(dead_code)]
impl QueryExtBodyUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits or
    /// is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            0..=2 => None,
            _ => Some(Self(tag)),
        }
    }

    /// The tag.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl ::sce_forge_runtime::codec::UnknownTag for QueryExtBodyUnknownTag {
    const SPACE: ::sce_forge_runtime::codec::TagSpace =
        ::sce_forge_runtime::codec::TagSpace::new(255, &[(0, 2)]);

    fn widened(self) -> u64 {
        u64::from(self.0)
    }

    fn from_admitted(tag: u64, _proof: ::sce_forge_runtime::codec::Admitted) -> Self {
        Self(tag as u8)
    }
}

// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
use super::ext_zbuf::ExtZbufOwned;
/// What `QueryExtBodyIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait QueryExtBodyStorage: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufStorage> QueryExtBodyStorage for S {}

/// What `QueryExtBodyIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `QueryExtBody` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait QueryExtBodyLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufLentStorage> QueryExtBodyLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside QueryExtBodyStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (QueryExtBodyStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait QueryExtBodyFrom<'f>: QueryExtBodyStorage + super::ext_zbuf::ExtZbufFrom<'f> {
    /// Read a `QueryExtBodyIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, tag: u8) -> QueryExtBodyIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut QueryExtBodyIn<Self>, tag: u8)
    where
        Self: Sized;
}

impl<'f, S: QueryExtBodyStorage + super::ext_zbuf::ExtZbufFrom<'f>> QueryExtBodyFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, tag: u8) -> QueryExtBodyIn<S> {
        QueryExtBodyIn::<S>::read(cursor, tag)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut QueryExtBodyIn<S>, tag: u8) {
        QueryExtBodyIn::<S>::read_into(cursor, out, tag);
    }
}

/// What a table of `QueryExtBodyIn`, or of a codec it holds, asks of a
/// storage profile beside QueryExtBodyStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait QueryExtBodyStated: QueryExtBodyStorage + ::sce_forge_runtime::table::StatedProfile + super::ext_zbuf::ExtZbufStated {}

impl<S: QueryExtBodyStorage + ::sce_forge_runtime::table::StatedProfile + super::ext_zbuf::ExtZbufStated> QueryExtBodyStated for S {}

/// What an encode of `QueryExtBodyIn` asks of a storage profile beside
/// QueryExtBodyStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (QueryExtBodyStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait QueryExtBodyWrite: QueryExtBodyStorage + super::ext_zbuf::ExtZbufWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &QueryExtBodyIn<Self>, w: &mut K) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: QueryExtBodyStorage + super::ext_zbuf::ExtZbufWrite> QueryExtBodyWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &QueryExtBodyIn<S>, w: &mut K) -> Result<(), K::Error> {
        QueryExtBodyWire::write_printed(value, w)
    }
}
// `QueryExtBodyIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `QueryExtBody<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `QueryExtBodyOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct QueryExtBodyIn<S: QueryExtBodyStorage> {
    pub body: QueryExtBodyVariantIn<S>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type QueryExtBody<'a> = QueryExtBodyIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type QueryExtBodyOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = QueryExtBodyIn<S>;

impl<S: QueryExtBodyStorage> Default for QueryExtBodyIn<S> {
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
#[repr(C, u8)]
pub enum QueryExtBodyVariantIn<S: QueryExtBodyStorage> {
    CodecZenohExtUnit(ExtUnit) = 0,
    CodecZenohExtZint(ExtZint) = 1,
    CodecZenohExtZbuf(ExtZbufOwned<S>) = 2,
    Default {
        tag: QueryExtBodyUnknownTag,
        body: ExtUnit,
    } = 3,
}

#[allow(dead_code)]
pub type QueryExtBodyVariant<'a> = QueryExtBodyVariantIn<::sce_forge_runtime::codec::Lent<'a>>;

#[allow(dead_code)]
pub type QueryExtBodyOwnedVariant<S = ::sce_forge_runtime::codec::DefaultStorage> = QueryExtBodyVariantIn<S>;

impl<S: QueryExtBodyStorage> Default for QueryExtBodyVariantIn<S> {
    fn default() -> Self {
        // RFC variant-default-uniformity: pick the declared default
        // arm (`<sce:arm default="true"/>`) so a freshly-constructed
        // envelope round-trips byte-exactly through `encode() ->
        // decode()` — pairs with the inner codec's `<sce:flag value=>`
        // -baked `Default::default()` to close the dispatch loop.
        Self::CodecZenohExtUnit(ExtUnit::default())
    }
}

#[allow(dead_code)]
impl<S: QueryExtBodyStated> QueryExtBodyIn<S> {
    /// The body of the arm of the tag 0x0.
    const LAYOUT_ARM_0: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 0, at: ::core::mem::align_of::<QueryExtBodyVariantIn<S>>(), table: <super::ext_unit::ExtUnit as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x1.
    const LAYOUT_ARM_1: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 1, at: ::core::mem::align_of::<QueryExtBodyVariantIn<S>>(), table: <super::ext_zint::ExtZint as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x2.
    const LAYOUT_ARM_2: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 2, at: ::core::mem::align_of::<QueryExtBodyVariantIn<S>>(), table: <super::ext_zbuf::ExtZbufOwned<S> as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the default arm.
    const LAYOUT_ARM_DEFAULT: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 3, at: ::core::mem::align_of::<QueryExtBodyVariantIn<S>>() + ::core::mem::size_of::<QueryExtBodyUnknownTag>().next_multiple_of(::core::mem::align_of::<super::ext_unit::ExtUnit>()), table: <super::ext_unit::ExtUnit as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The known arms of the variant, by ascending tag.
    const LAYOUT_ARM_ROWS: &'static [::sce_forge_runtime::table::ArmRow] = &[::sce_forge_runtime::table::ArmRow { tag: 0, body: Self::LAYOUT_ARM_0 }, ::sce_forge_runtime::table::ArmRow { tag: 1, body: Self::LAYOUT_ARM_1 }, ::sce_forge_runtime::table::ArmRow { tag: 2, body: Self::LAYOUT_ARM_2 }];

    /// The arms of the variant as rows (docs/adr/0180, D4): the enum's
    /// layout, its known arms, what a tag none of them names is read as and
    /// the arm a value made by default holds.
    const LAYOUT_ARMS: &'static ::sce_forge_runtime::table::VariantRows = &::sce_forge_runtime::table::VariantRows::new(
        ::core::mem::size_of::<QueryExtBodyVariantIn<S>>(),
        ::core::mem::align_of::<QueryExtBodyVariantIn<S>>(),
        Self::LAYOUT_ARM_ROWS,
        ::sce_forge_runtime::table::Otherwise::Kept { tag_at: ::core::mem::align_of::<QueryExtBodyVariantIn<S>>(), tag_bytes: ::core::mem::size_of::<QueryExtBodyUnknownTag>() as u8, body: Self::LAYOUT_ARM_DEFAULT },
        Some(0),
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, body), ::sce_forge_runtime::table::Form::Variant { tag: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Input(0), shift: 0, mask: 0xff }, arms: Self::LAYOUT_ARMS }),
    ];
}

impl<S: QueryExtBodyStated> ::sce_forge_runtime::__private::Sealed for QueryExtBodyIn<S> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<S: QueryExtBodyStated> ::sce_forge_runtime::table::TableType for QueryExtBodyIn<S> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, QueryExtBodyVariantIn<S>>(|v| &v.body);
        let _: fn(&Self) = |v| {
            let Self { body: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "query_ext_body",
                form: ::sce_forge_runtime::table::TableForm::Owned { profile: <S as ::sce_forge_runtime::table::StatedProfile>::NAME },
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}

// SAFETY: every place the table writes as lent is a byte string or a text of
// the profile `S`, here and in each codec the value holds, and `S` takes a
// frame of `'f` (`LendsFor<'f>`).
unsafe impl<'f, S: QueryExtBodyStated + ::sce_forge_runtime::table::LendsFor<'f>> ::sce_forge_runtime::table::TableLayout<'f> for QueryExtBodyIn<S> {}


// `QueryExtBody` by the size model (docs/adr/0203): printed: owned 964 B as a table, 144 B printed; view 952 B as a table, 144 B printed; parts 940 B as a table, 72 B printed; its owned table is no smaller than its printed body.

#[allow(dead_code)]
impl<S: QueryExtBodyStorage> QueryExtBodyIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>, tag: u8) -> Result<Self, CodecError> where S: QueryExtBodyFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out, tag)?;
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self, tag: u8) -> Result<(), CodecError> where S: QueryExtBodyFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, tag))
    }

    /// Read the frame through `cursor`, the frame's reader, into `_out`: every
    /// read total, each refusal recorded in the reader and the first of them
    /// the frame's verdict, which the reader says once the frame is read
    /// (docs/adr/0128). A codec that embeds or dispatches to this one reads it
    /// through its own reader, so one frame has one verdict, and through this
    /// one function, out of line where the set reads it from two sites or more
    /// so that no site holds a copy (docs/adr/0136, docs/adr/0137).
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self, tag: u8) where S: QueryExtBodyFrom<'f> {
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
                if !matches!(_out.body, QueryExtBodyVariantIn::CodecZenohExtUnit(_)) {
                    _out.body = QueryExtBodyVariantIn::CodecZenohExtUnit(ExtUnit::default());
                }
                if let QueryExtBodyVariantIn::CodecZenohExtUnit(_b) = &mut _out.body {
                    ExtUnit::read_into(cursor, _b);
                }
            }
            1u8 => {
                if !matches!(_out.body, QueryExtBodyVariantIn::CodecZenohExtZint(_)) {
                    _out.body = QueryExtBodyVariantIn::CodecZenohExtZint(ExtZint::default());
                }
                if let QueryExtBodyVariantIn::CodecZenohExtZint(_b) = &mut _out.body {
                    ExtZint::read_into(cursor, _b);
                }
            }
            2u8 => {
                if !matches!(_out.body, QueryExtBodyVariantIn::CodecZenohExtZbuf(_)) {
                    _out.body = QueryExtBodyVariantIn::CodecZenohExtZbuf(ExtZbufOwned::<S>::default());
                }
                if let QueryExtBodyVariantIn::CodecZenohExtZbuf(_b) = &mut _out.body {
                    ExtZbufOwned::<S>::read_into(cursor, _b);
                }
            }
            other => {
                if let QueryExtBodyVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = QueryExtBodyUnknownTag(other);
                } else {
                    _out.body = QueryExtBodyVariantIn::Default {
                        tag: QueryExtBodyUnknownTag(other),
                        body: ExtUnit::default(),
                    };
                }
                if let QueryExtBodyVariantIn::Default { body: _b, .. } = &mut _out.body {
                    ExtUnit::read_into(cursor, _b);
                }
            }
        }

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>, tag: u8) -> Self where S: QueryExtBodyFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, tag);
        _out
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: QueryExtBodyWrite {
        QueryExtBodyWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade. It reserves nothing, since the
        /// codec has no largest frame or one past `u32` (docs/adr/0077 §7), and
        /// delegates to `encode` over a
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: QueryExtBodyWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `QueryExtBody`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `QueryExtBody` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum QueryExtBodyVariantForm<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, D: ?Sized> {
    CodecZenohExtUnit(&'s A0),
    CodecZenohExtZint(&'s A1),
    CodecZenohExtZbuf(&'s A2),
    Default { tag: QueryExtBodyUnknownTag, body: &'s D },
}

impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, D: ?Sized> QueryExtBodyVariantForm<'s, A0, A1, A2, D> {
    /// The tag of the arm this is: the value the document gives a known
    /// arm, and the tag a default arm holds. It is the tag the encode
    /// writes, or the one a caller hands the decode for a variant whose
    /// wire form carries none.
    pub fn tag(&self) -> u8 {
        match self {
            Self::CodecZenohExtUnit(_) => 0,
            Self::CodecZenohExtZint(_) => 1,
            Self::CodecZenohExtZbuf(_) => 2,
            Self::Default { tag, .. } => tag.get(),
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `QueryExtBody` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`QueryExtBodyWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`QueryExtBodySource`], by filling the
/// parts ([`QueryExtBodyParts::of`]).
#[doc(hidden)]
pub trait QueryExtBodyEnvelopeForm: ::sce_forge_runtime::__private::Form {
}

/// The forms of `QueryExtBody` its printed body writes: their fields
/// ([`QueryExtBodyEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`QueryExtBodySource`], by filling the
/// parts ([`QueryExtBodyParts::of`]).
#[doc(hidden)]
pub trait QueryExtBodyForm: QueryExtBodyEnvelopeForm {
    /// The arm of the variant this value holds.
    fn body(&self) -> QueryExtBodyVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;
}

impl<T: QueryExtBodyEnvelopeForm + ?Sized> QueryExtBodyEnvelopeForm for &T {
}

impl<T: QueryExtBodyForm + ?Sized> QueryExtBodyForm for &T {
    fn body(&self) -> QueryExtBodyVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        (**self).body()
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `QueryExtBody` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`QueryExtBodyParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait QueryExtBodyEnvelopeSource {
}

/// What a value of `QueryExtBody` says: its presented fields ([`QueryExtBodyEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait QueryExtBodySource: QueryExtBodyEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> QueryExtBodyPartsBody<'_>;
}

/// The arm of `QueryExtBody`'s variant that [`QueryExtBodyParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum QueryExtBodyPartsBody<'a> {
    CodecZenohExtUnit(super::ext_unit::ExtUnitParts) = 0,
    CodecZenohExtZint(super::ext_zint::ExtZintParts) = 1,
    CodecZenohExtZbuf(super::ext_zbuf::ExtZbufParts<'a>) = 2,
    /// The tag the grammar could not name, and the body it holds.
    Default { tag: QueryExtBodyUnknownTag, body: super::ext_unit::ExtUnitParts } = 3,
}

/// A value of `QueryExtBody` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct QueryExtBodyParts<'a> {
    /// The arm of the variant this value holds.
    pub body: QueryExtBodyPartsBody<'a>,
}

/// The fields of [`QueryExtBodyParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct QueryExtBodyEnvelopeParts {
}

impl<'a> ::sce_forge_runtime::__private::Form for QueryExtBodyParts<'a> {}

impl ::sce_forge_runtime::__private::Form for QueryExtBodyEnvelopeParts {}

impl<'a> QueryExtBodyEnvelopeForm for QueryExtBodyParts<'a> {
}

impl<'a> QueryExtBodyForm for QueryExtBodyParts<'a> {
    fn body(&self) -> QueryExtBodyVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        match &self.body {
            QueryExtBodyPartsBody::CodecZenohExtUnit(_b) => QueryExtBodyVariantForm::CodecZenohExtUnit(_b),
            QueryExtBodyPartsBody::CodecZenohExtZint(_b) => QueryExtBodyVariantForm::CodecZenohExtZint(_b),
            QueryExtBodyPartsBody::CodecZenohExtZbuf(_b) => QueryExtBodyVariantForm::CodecZenohExtZbuf(_b),
            QueryExtBodyPartsBody::Default { tag, body } => QueryExtBodyVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryExtBodyWire::write_printed(self, w)
    }
}

impl QueryExtBodyEnvelopeForm for QueryExtBodyEnvelopeParts {
}

#[allow(dead_code)]
impl<'a> QueryExtBodyParts<'a> {
    /// The parts of what `src` says, each accessor of [`QueryExtBodySource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: QueryExtBodySource + ?Sized>(src: &'a S) -> Self {
        Self {
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryExtBodyWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl QueryExtBodyEnvelopeParts {
    /// The parts of what `src` says, each accessor of [`QueryExtBodyEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: QueryExtBodyEnvelopeSource + ?Sized>(_src: &S) -> Self {
        Self {
        }
    }
}

#[allow(dead_code)]
impl<'a> QueryExtBodyParts<'a> {
    /// The least value of `QueryExtBody`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        body: QueryExtBodyPartsBody::CodecZenohExtUnit(<super::ext_unit::ExtUnitParts>::VACANT),
    };
}

impl<S: QueryExtBodyWrite> ::sce_forge_runtime::__private::Form for QueryExtBodyOwned<S> {}

impl<S: QueryExtBodyWrite> QueryExtBodyEnvelopeForm for QueryExtBodyOwned<S> {
}

impl<S: QueryExtBodyWrite> QueryExtBodyForm for QueryExtBodyOwned<S> {
    fn body(&self) -> QueryExtBodyVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        match &self.body {
            QueryExtBodyOwnedVariant::CodecZenohExtUnit(_b) => QueryExtBodyVariantForm::CodecZenohExtUnit(_b),
            QueryExtBodyOwnedVariant::CodecZenohExtZint(_b) => QueryExtBodyVariantForm::CodecZenohExtZint(_b),
            QueryExtBodyOwnedVariant::CodecZenohExtZbuf(_b) => QueryExtBodyVariantForm::CodecZenohExtZbuf(_b),
            QueryExtBodyOwnedVariant::Default { tag, body } => QueryExtBodyVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryExtBodyWire::write_printed(self, w)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for QueryExtBodyView<'a> {}

impl<'a> QueryExtBodyEnvelopeForm for QueryExtBodyView<'a> {
}

impl<'a> QueryExtBodyForm for QueryExtBodyView<'a> {
    fn body(&self) -> QueryExtBodyVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        match &self.body {
            QueryExtBodyViewVariant::CodecZenohExtUnit(_b) => QueryExtBodyVariantForm::CodecZenohExtUnit(_b),
            QueryExtBodyViewVariant::CodecZenohExtZint(_b) => QueryExtBodyVariantForm::CodecZenohExtZint(_b),
            QueryExtBodyViewVariant::CodecZenohExtZbuf(_b) => QueryExtBodyVariantForm::CodecZenohExtZbuf(_b),
            QueryExtBodyViewVariant::Default { tag, body } => QueryExtBodyVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        QueryExtBodyWire::write_printed(self, w)
    }
}

/// The codec `QueryExtBody` itself: what writes a form of its value (its value,
/// its view or its parts, [`QueryExtBodyParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueryExtBodyWire;

#[allow(dead_code)]
impl QueryExtBodyWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `QueryExtBody::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: QueryExtBodyForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The tag of the arm `src` holds ([`QueryExtBodyVariantForm::tag`]).
    pub fn tag_of<S: QueryExtBodyForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: QueryExtBodyForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        match src.body() {
            QueryExtBodyVariantForm::CodecZenohExtUnit(_b) => super::ext_unit::ExtUnitForm::write_form(_b, w)?,
            QueryExtBodyVariantForm::CodecZenohExtZint(_b) => super::ext_zint::ExtZintForm::write_form(_b, w)?,
            QueryExtBodyVariantForm::CodecZenohExtZbuf(_b) => super::ext_zbuf::ExtZbufForm::write_form(_b, w)?,
            QueryExtBodyVariantForm::Default { body: _b, .. } => super::ext_unit::ExtUnitForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of<S: QueryExtBodyForm + ?Sized>(src: &S) -> usize {
        let mut _n: usize = 0;
        _n += match src.body() {
            QueryExtBodyVariantForm::CodecZenohExtUnit(_b) => super::ext_unit::ExtUnitWire::size_of(_b),
            QueryExtBodyVariantForm::CodecZenohExtZint(_b) => super::ext_zint::ExtZintWire::size_of(_b),
            QueryExtBodyVariantForm::CodecZenohExtZbuf(_b) => super::ext_zbuf::ExtZbufWire::size_of(_b),
            QueryExtBodyVariantForm::Default { body: _b, .. } => super::ext_unit::ExtUnitWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `QueryExtBodyPartsBody::CodecZenohExtUnit`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_unit<K: SceSink>(src: &QueryExtBodyEnvelopeParts, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_unit(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_unit`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_unit<K: SceSink>(src: &QueryExtBodyEnvelopeParts, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::ext_unit::ExtUnitForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_unit`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_unit(src: &QueryExtBodyEnvelopeParts, body: &super::ext_unit::ExtUnitParts) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::ext_unit::ExtUnitWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `QueryExtBodyPartsBody::CodecZenohExtZint`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_zint<K: SceSink>(src: &QueryExtBodyEnvelopeParts, body: &super::ext_zint::ExtZintParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zint(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_zint`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zint<K: SceSink>(src: &QueryExtBodyEnvelopeParts, body: &super::ext_zint::ExtZintParts, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::ext_zint::ExtZintForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_zint`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_zint(src: &QueryExtBodyEnvelopeParts, body: &super::ext_zint::ExtZintParts) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::ext_zint::ExtZintWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `QueryExtBodyPartsBody::CodecZenohExtZbuf`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_zbuf<K: SceSink>(src: &QueryExtBodyEnvelopeParts, body: &super::ext_zbuf::ExtZbufParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zbuf(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_zbuf`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zbuf<K: SceSink>(src: &QueryExtBodyEnvelopeParts, body: &super::ext_zbuf::ExtZbufParts<'_>, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        super::ext_zbuf::ExtZbufForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_zbuf`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_zbuf(src: &QueryExtBodyEnvelopeParts, body: &super::ext_zbuf::ExtZbufParts<'_>) -> usize {
        let _ = src;
        let mut _n: usize = 0;
        _n += super::ext_zbuf::ExtZbufWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the default arm, whose tag is `tag`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<K: SceSink>(src: &QueryExtBodyEnvelopeParts, tag: QueryExtBodyUnknownTag, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, tag, body, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<K: SceSink>(src: &QueryExtBodyEnvelopeParts, tag: QueryExtBodyUnknownTag, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        let _ = src;
        let _ = tag;
        super::ext_unit::ExtUnitForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_default(src: &QueryExtBodyEnvelopeParts, tag: QueryExtBodyUnknownTag, body: &super::ext_unit::ExtUnitParts) -> usize {
        let _ = src;
        let _ = tag;
        let mut _n: usize = 0;
        _n += super::ext_unit::ExtUnitWire::size_of(body);
        _n
    }
}

impl<S: QueryExtBodyForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for QueryExtBodyWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as QueryExtBodyForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl QueryExtBodyWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: QueryExtBodyForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: QueryExtBodyForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as QueryExtBodyForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


#[allow(dead_code)]
impl<'a> QueryExtBodyParts<'a> {
    /// The body of the arm of the tag 0x0.
    const LAYOUT_ARM_0: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 0, at: ::core::mem::align_of::<QueryExtBodyPartsBody<'a>>(), table: <super::ext_unit::ExtUnitParts as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x1.
    const LAYOUT_ARM_1: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 1, at: ::core::mem::align_of::<QueryExtBodyPartsBody<'a>>(), table: <super::ext_zint::ExtZintParts as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x2.
    const LAYOUT_ARM_2: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 2, at: ::core::mem::align_of::<QueryExtBodyPartsBody<'a>>(), table: <super::ext_zbuf::ExtZbufParts<'a> as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the default arm.
    const LAYOUT_ARM_DEFAULT: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 3, at: ::core::mem::align_of::<QueryExtBodyPartsBody<'a>>() + ::core::mem::size_of::<QueryExtBodyUnknownTag>().next_multiple_of(::core::mem::align_of::<super::ext_unit::ExtUnitParts>()), table: <super::ext_unit::ExtUnitParts as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The known arms of the variant, by ascending tag.
    const LAYOUT_ARM_ROWS: &'static [::sce_forge_runtime::table::ArmRow] = &[::sce_forge_runtime::table::ArmRow { tag: 0, body: Self::LAYOUT_ARM_0 }, ::sce_forge_runtime::table::ArmRow { tag: 1, body: Self::LAYOUT_ARM_1 }, ::sce_forge_runtime::table::ArmRow { tag: 2, body: Self::LAYOUT_ARM_2 }];

    /// The arms of the variant as rows (docs/adr/0180, D4): the enum's
    /// layout, its known arms, what a tag none of them names is read as and
    /// the arm a value made by default holds.
    const LAYOUT_ARMS: &'static ::sce_forge_runtime::table::VariantRows = &::sce_forge_runtime::table::VariantRows::new(
        ::core::mem::size_of::<QueryExtBodyPartsBody<'a>>(),
        ::core::mem::align_of::<QueryExtBodyPartsBody<'a>>(),
        Self::LAYOUT_ARM_ROWS,
        ::sce_forge_runtime::table::Otherwise::Kept { tag_at: ::core::mem::align_of::<QueryExtBodyPartsBody<'a>>(), tag_bytes: ::core::mem::size_of::<QueryExtBodyUnknownTag>() as u8, body: Self::LAYOUT_ARM_DEFAULT },
        Some(0),
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, body), ::sce_forge_runtime::table::Form::Variant { tag: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Input(0), shift: 0, mask: 0xff }, arms: Self::LAYOUT_ARMS }),
    ];
}

impl<'a> ::sce_forge_runtime::__private::Sealed for QueryExtBodyParts<'a> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<'a> ::sce_forge_runtime::table::TableType for QueryExtBodyParts<'a> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, QueryExtBodyPartsBody<'a>>(|v| &v.body);
        let _: fn(&Self) = |v| {
            let Self { body: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "query_ext_body",
                form: ::sce_forge_runtime::table::TableForm::Parts,
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}



// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `QueryExtBodyView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait QueryExtBodyHook<'f>: super::ext_unit::ExtUnitHook<'f> + super::ext_zint::ExtZintHook<'f> + super::ext_zbuf::ExtZbufHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        if let Some(admits) = <Self as super::ext_unit::ExtUnitHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::ext_zint::ExtZintHook<'f>>::table_admits(self, entry) {
            return Some(admits);
        }
        if let Some(admits) = <Self as super::ext_zbuf::ExtZbufHook<'f>>::table_admits(self, entry) {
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
        if let Some(shown) = <Self as super::ext_unit::ExtUnitHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::ext_zint::ExtZintHook<'f>>::show_table_entry(self, site, bytes, entry) {
            return Some(shown);
        }
        if let Some(shown) = <Self as super::ext_zbuf::ExtZbufHook<'f>>::show_table_entry(self, site, bytes, entry) {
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
        if let Some(set) = <Self as super::ext_unit::ExtUnitHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::ext_zint::ExtZintHook<'f>>::table_admission(self, entry, site) {
            return Some(set);
        }
        if let Some(set) = <Self as super::ext_zbuf::ExtZbufHook<'f>>::table_admission(self, entry, site) {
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
        <Self as super::ext_unit::ExtUnitHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::ext_zint::ExtZintHook<'f>>::table_refused(self, entry, site, refused)
            || <Self as super::ext_zbuf::ExtZbufHook<'f>>::table_refused(self, entry, site, refused)
    }
}

impl<'f, H: ?Sized> QueryExtBodyHook<'f> for H where H: super::ext_unit::ExtUnitHook<'f> + super::ext_zint::ExtZintHook<'f> + super::ext_zbuf::ExtZbufHook<'f> {}

/// A `QueryExtBodyHook` as the hook the table of `QueryExtBodyView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct QueryExtBodyTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + QueryExtBodyHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for QueryExtBodyTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as QueryExtBodyHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as QueryExtBodyHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as QueryExtBodyHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as QueryExtBodyHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// The number each carrier of `QueryExtBody` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for QueryExtBodyView<'a> {
    #[inline]
    fn carrier(&self, _field: u8) -> u64 {
        0
    }
}
// `QueryExtBodyView` is what a decode of `QueryExtBody` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `QueryExtBody` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `QueryExtBody::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
#[repr(C, u8)]
pub enum QueryExtBodyViewVariant<'a> {
    CodecZenohExtUnit(ExtUnitView) = 0,
    CodecZenohExtZint(ExtZintView) = 1,
    CodecZenohExtZbuf(ExtZbufView<'a>) = 2,
    Default {
        tag: QueryExtBodyUnknownTag,
        body: ExtUnitView,
    } = 3,
}

impl<'a> Default for QueryExtBodyViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohExtUnit(ExtUnitView::default())
    }
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct QueryExtBodyView<'a> {
    pub body: QueryExtBodyViewVariant<'a>,
}
#[allow(dead_code)]
impl<'a> QueryExtBodyView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`QueryExtBodyIn::decode`], held as a view. On success the
    /// cursor advances past the consumed bytes; on a refusal it does not move.
    /// The view is the value its read builds, answered as it is: no default of
    /// it is made first and copied over (docs/adr/0137).
    pub fn decode(cursor: &mut SceCursor<'a>, tag: u8) -> Result<Self, CodecError> {
        cursor.read_frame(|cursor| Self::read(cursor, tag))
    }

    /// [`Self::decode`] into a destination the caller owns, read where it
    /// stands ([`Self::read_into`]): no view is built elsewhere and copied in
    /// (docs/adr/0227). On `Err`, `_out` holds what the reads made of the
    /// frame and is not to be read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self, tag: u8) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out, tag))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view: the
    /// view's default read into by [`Self::read_into`], the one body of a view
    /// that holds a body, an arm of its variant or an embedded body, read where
    /// it stands (docs/adr/0227, amendment of 2026-12-13). Every read is total,
    /// each refusal is recorded in the reader and the first of them is the
    /// frame's verdict.
    pub fn read(cursor: &mut SceReader<'a>, tag: u8) -> Self {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out, tag);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195).
    #[inline(always)]
    pub fn read_with<H: QueryExtBodyHook<'a>>(cursor: &mut SceReader<'a>, tag: u8, _hook: &mut H) -> Self {
        Self::read(cursor, tag)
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
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self, tag: u8) {
        let _hook = &mut ();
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
                if !matches!(_out.body, QueryExtBodyViewVariant::CodecZenohExtUnit(_)) {
                    _out.body = QueryExtBodyViewVariant::CodecZenohExtUnit(ExtUnitView::default());
                }
                if let QueryExtBodyViewVariant::CodecZenohExtUnit(_b) = &mut _out.body {
                    ExtUnitView::read_into_with(cursor, _b, _hook);
                }
            }
            1u8 => {
                if !matches!(_out.body, QueryExtBodyViewVariant::CodecZenohExtZint(_)) {
                    _out.body = QueryExtBodyViewVariant::CodecZenohExtZint(ExtZintView::default());
                }
                if let QueryExtBodyViewVariant::CodecZenohExtZint(_b) = &mut _out.body {
                    ExtZintView::read_into_with(cursor, _b, _hook);
                }
            }
            2u8 => {
                if !matches!(_out.body, QueryExtBodyViewVariant::CodecZenohExtZbuf(_)) {
                    _out.body = QueryExtBodyViewVariant::CodecZenohExtZbuf(ExtZbufView::default());
                }
                if let QueryExtBodyViewVariant::CodecZenohExtZbuf(_b) = &mut _out.body {
                    ExtZbufView::read_into_with(cursor, _b, _hook);
                }
            }
            other => {
                if let QueryExtBodyViewVariant::Default { tag: _t, .. } = &mut _out.body {
                    *_t = QueryExtBodyUnknownTag(other);
                } else {
                    _out.body = QueryExtBodyViewVariant::Default {
                        tag: QueryExtBodyUnknownTag(other),
                        body: ExtUnitView::default(),
                    };
                }
                if let QueryExtBodyViewVariant::Default { body: _b, .. } = &mut _out.body {
                    ExtUnitView::read_into_with(cursor, _b, _hook);
                }
            }
        }

    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook: no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195, docs/adr/0227).
    #[inline(always)]
    pub fn read_into_with<H: QueryExtBodyHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, tag: u8, _hook: &mut H) {
        Self::read_into(cursor, _out, tag);
    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: QueryExtBodyHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, tag: u8, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, tag, hook))
    }

    /// Fill `_out`, the builder form [`QueryExtBodyIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut QueryExtBodyIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: QueryExtBodyLentStorage {
        match &self.body {
            QueryExtBodyViewVariant::CodecZenohExtUnit(_b) => {
                _out.body = QueryExtBodyVariantIn::CodecZenohExtUnit(Default::default());
                if let QueryExtBodyVariantIn::CodecZenohExtUnit(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            QueryExtBodyViewVariant::CodecZenohExtZint(_b) => {
                _out.body = QueryExtBodyVariantIn::CodecZenohExtZint(Default::default());
                if let QueryExtBodyVariantIn::CodecZenohExtZint(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            QueryExtBodyViewVariant::CodecZenohExtZbuf(_b) => {
                _out.body = QueryExtBodyVariantIn::CodecZenohExtZbuf(Default::default());
                if let QueryExtBodyVariantIn::CodecZenohExtZbuf(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            QueryExtBodyViewVariant::Default { tag, body } => {
                _out.body = QueryExtBodyVariantIn::Default {
                    tag: *tag,
                    body: Default::default(),
                };
                if let QueryExtBodyVariantIn::Default { body: _o, .. } = &mut _out.body {
                    body.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`QueryExtBodyIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        QueryExtBodyWire::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// Heap-backed convenience facade over [`Self::encode`], which refuses no
        /// value (docs/adr/0065).
        pub fn encode_to_vec(&self) -> Vec<u8> {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

#[allow(dead_code)]
impl<'a> QueryExtBodyView<'a> {
    /// The body of the arm of the tag 0x0.
    const LAYOUT_ARM_0: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 0, at: ::core::mem::align_of::<QueryExtBodyViewVariant<'a>>(), table: <super::ext_unit::ExtUnitView as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x1.
    const LAYOUT_ARM_1: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 1, at: ::core::mem::align_of::<QueryExtBodyViewVariant<'a>>(), table: <super::ext_zint::ExtZintView as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x2.
    const LAYOUT_ARM_2: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 2, at: ::core::mem::align_of::<QueryExtBodyViewVariant<'a>>(), table: <super::ext_zbuf::ExtZbufView<'a> as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the default arm.
    const LAYOUT_ARM_DEFAULT: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 3, at: ::core::mem::align_of::<QueryExtBodyViewVariant<'a>>() + ::core::mem::size_of::<QueryExtBodyUnknownTag>().next_multiple_of(::core::mem::align_of::<super::ext_unit::ExtUnitView>()), table: <super::ext_unit::ExtUnitView as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The known arms of the variant, by ascending tag.
    const LAYOUT_ARM_ROWS: &'static [::sce_forge_runtime::table::ArmRow] = &[::sce_forge_runtime::table::ArmRow { tag: 0, body: Self::LAYOUT_ARM_0 }, ::sce_forge_runtime::table::ArmRow { tag: 1, body: Self::LAYOUT_ARM_1 }, ::sce_forge_runtime::table::ArmRow { tag: 2, body: Self::LAYOUT_ARM_2 }];

    /// The arms of the variant as rows (docs/adr/0180, D4): the enum's
    /// layout, its known arms, what a tag none of them names is read as and
    /// the arm a value made by default holds.
    const LAYOUT_ARMS: &'static ::sce_forge_runtime::table::VariantRows = &::sce_forge_runtime::table::VariantRows::new(
        ::core::mem::size_of::<QueryExtBodyViewVariant<'a>>(),
        ::core::mem::align_of::<QueryExtBodyViewVariant<'a>>(),
        Self::LAYOUT_ARM_ROWS,
        ::sce_forge_runtime::table::Otherwise::Kept { tag_at: ::core::mem::align_of::<QueryExtBodyViewVariant<'a>>(), tag_bytes: ::core::mem::size_of::<QueryExtBodyUnknownTag>() as u8, body: Self::LAYOUT_ARM_DEFAULT },
        Some(0),
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, body), ::sce_forge_runtime::table::Form::Variant { tag: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Input(0), shift: 0, mask: 0xff }, arms: Self::LAYOUT_ARMS }),
    ];
}

impl<'a> ::sce_forge_runtime::__private::Sealed for QueryExtBodyView<'a> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<'a> ::sce_forge_runtime::table::TableType for QueryExtBodyView<'a> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, QueryExtBodyViewVariant<'a>>(|v| &v.body);
        let _: fn(&Self) = |v| {
            let Self { body: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "query_ext_body",
                form: ::sce_forge_runtime::table::TableForm::View,
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}

// SAFETY: every place the table writes as lent is a byte string, a text or a
// list of the view, here and in each view it holds, which borrows the frame of
// `'a`, the view's own lifetime.
unsafe impl<'a> ::sce_forge_runtime::table::TableLayout<'a> for QueryExtBodyView<'a> {}


// ── Owned projection (storage-parameterised native form) ─────────────
// `QueryExtBody<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `QueryExtBodyOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `QueryExtBodyOwned<Heap>` holds growable
// containers with the declared capacities advisory, `QueryExtBodyOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `QueryExtBodyOwned` alone is the build's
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
// `let v: QueryExtBodyOwned = QueryExtBodyOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> QueryExtBodyVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtBodyLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: QueryExtBodyFrom<'a>>(self) -> Result<QueryExtBodyOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohExtUnit(_b) => QueryExtBodyOwnedVariant::CodecZenohExtUnit(_b),
            Self::CodecZenohExtZint(_b) => QueryExtBodyOwnedVariant::CodecZenohExtZint(_b),
            Self::CodecZenohExtZbuf(_b) => QueryExtBodyOwnedVariant::CodecZenohExtZbuf(_b.try_into_owned_in::<S>()?),
            Self::Default { tag, body } => QueryExtBodyOwnedVariant::Default { tag, body },
        })
    }

    /// The same projection at the build's default storage profile.
    pub fn try_into_owned(self) -> Result<QueryExtBodyOwnedVariant, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: QueryExtBodyStorage> QueryExtBodyOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn as_borrowed(&self) -> QueryExtBodyVariantIn<::sce_forge_runtime::codec::Lent<'_, S>> {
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
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut QueryExtBodyVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        match self {
            QueryExtBodyOwnedVariant::CodecZenohExtUnit(_b) => {
                *_out = QueryExtBodyVariantIn::CodecZenohExtUnit(Default::default());
                if let QueryExtBodyVariantIn::CodecZenohExtUnit(_o) = _out {
                    *_o = _b.clone();
                }
            }
            QueryExtBodyOwnedVariant::CodecZenohExtZint(_b) => {
                *_out = QueryExtBodyVariantIn::CodecZenohExtZint(Default::default());
                if let QueryExtBodyVariantIn::CodecZenohExtZint(_o) = _out {
                    *_o = _b.clone();
                }
            }
            QueryExtBodyOwnedVariant::CodecZenohExtZbuf(_b) => {
                *_out = QueryExtBodyVariantIn::CodecZenohExtZbuf(Default::default());
                if let QueryExtBodyVariantIn::CodecZenohExtZbuf(_o) = _out {
                    _b.as_borrowed_into(_o);
                }
            }
            QueryExtBodyOwnedVariant::Default { tag, body } => {
                *_out = QueryExtBodyVariantIn::Default { tag: *tag, body: Default::default() };
                if let QueryExtBodyVariantIn::Default { body: _o, .. } = _out {
                    *_o = body.clone();
                }
            }
        }
        
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `QueryExtBody<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> QueryExtBodyIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtBodyLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`QueryExtBodyOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: QueryExtBodyFrom<'a>>(self) -> Result<QueryExtBodyOwned<S>, CodecError> {
        Ok(QueryExtBodyOwned {
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<QueryExtBodyOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: QueryExtBodyStorage> QueryExtBodyOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    pub fn as_borrowed(&self) -> QueryExtBodyIn<::sce_forge_runtime::codec::Lent<'_, S>> {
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
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut QueryExtBodyIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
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
    pub fn transcode_in<D: for<'x> QueryExtBodyFrom<'x>>(&self) -> Result<QueryExtBodyOwned<D>, CodecError> {
        self.as_borrowed().try_into_owned_in::<D>()
    }
}

/// What the origin projection of `QueryExtBody` asks of a storage profile
/// beside QueryExtBodyStorage: that it is an origin profile, and
/// that each byte string and text of `QueryExtBody` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait QueryExtBodyOrigin: QueryExtBodyStorage + ::sce_forge_runtime::codec::OriginStorage + super::ext_zbuf::ExtZbufOrigin {}

impl<S: QueryExtBodyStorage + ::sce_forge_runtime::codec::OriginStorage + super::ext_zbuf::ExtZbufOrigin> QueryExtBodyOrigin for S {}

#[allow(dead_code)]
impl<'a, D> QueryExtBodyVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtBodyLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: QueryExtBodyOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<QueryExtBodyOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohExtUnit(_b) => QueryExtBodyOwnedVariant::CodecZenohExtUnit(_b),
            Self::CodecZenohExtZint(_b) => QueryExtBodyOwnedVariant::CodecZenohExtZint(_b),
            Self::CodecZenohExtZbuf(_b) => QueryExtBodyOwnedVariant::CodecZenohExtZbuf(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default { tag, body } => QueryExtBodyOwnedVariant::Default { tag, body },
        })
    }
}

#[allow(dead_code)]
impl<'a, D> QueryExtBodyIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: QueryExtBodyLentStorage {
    /// Project this borrowed view into an owned [`QueryExtBodyOwned`]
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
    pub fn try_into_owned_in_origin<S: QueryExtBodyOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<QueryExtBodyOwned<S>, CodecError> {
        Ok(QueryExtBodyOwned {
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}