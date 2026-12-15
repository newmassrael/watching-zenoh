// SCE-MAP: ext_entry:69 :: _forge_body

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

/// What the chains of the set that share `CHAIN_ADMIT_969097BE8EC00A80` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_969097BE8EC00A80: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3);
/// What the chains of the set that state it alike admit of the entries they
/// read (docs/adr/0173 decision 5, docs/adr/0225 D1): the identities they know,
/// ascending, each with what a second entry of it does; the bits of the entry's
/// carrier an identity is; and the flag that marks an entry mandatory.
#[allow(dead_code)]
pub(super) static CHAIN_ADMIT_969097BE8EC00A80: ::sce_forge_runtime::codec::ChainAdmit = ::sce_forge_runtime::codec::ChainAdmit::new(
    &[],
    ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
    ::sce_forge_runtime::codec::Span::range(4, 1),
).ruled(CHAIN_RULES_969097BE8EC00A80);

/// What the chains of the set that share `CHAIN_ADMIT_F7EDDBFD3D4BB126` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_F7EDDBFD3D4BB126: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3);
/// What the chains of the set that state it alike admit of the entries they
/// read (docs/adr/0173 decision 5, docs/adr/0225 D1): the identities they know,
/// ascending, each with what a second entry of it does; the bits of the entry's
/// carrier an identity is; and the flag that marks an entry mandatory.
#[allow(dead_code)]
pub(super) static CHAIN_ADMIT_F7EDDBFD3D4BB126: ::sce_forge_runtime::codec::ChainAdmit = ::sce_forge_runtime::codec::ChainAdmit::new(
    &[(0x31, ::sce_forge_runtime::codec::Repeat::Last)],
    ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
    ::sce_forge_runtime::codec::Span::range(4, 1),
).ruled(CHAIN_RULES_F7EDDBFD3D4BB126);

/// How the chains of the set over this codec that state it alike are scanned
/// (docs/adr/0173, docs/adr/0225 D3): where they end, their depth and the bits
/// of the entry's carrier that end them, as data the runtime's one scan reads,
/// handed beside the site of each chain.
#[allow(dead_code)]
pub(super) static CHAIN_SCAN_DC83D59E350A5C15: ::sce_forge_runtime::codec::ChainScanTable<&'static ::sce_forge_runtime::codec::ChainAdmit> = ::sce_forge_runtime::codec::ChainScanTable::new(
    ::sce_forge_runtime::codec::ChainTable::new(
        ::sce_forge_runtime::codec::ChainEnd::Flag,
        None,
        ::sce_forge_runtime::codec::Span::range(7, 1),
        &[],
        0,
    ),
    0,
).admitting(&CHAIN_ADMIT_969097BE8EC00A80);

/// How the chains of the set over this codec that state it alike are scanned
/// (docs/adr/0173, docs/adr/0225 D3): where they end, their depth and the bits
/// of the entry's carrier that end them, as data the runtime's one scan reads,
/// handed beside the site of each chain.
#[allow(dead_code)]
pub(super) static CHAIN_SCAN_0F5B74AEE97857A4: ::sce_forge_runtime::codec::ChainScanTable<&'static ::sce_forge_runtime::codec::ChainAdmit> = ::sce_forge_runtime::codec::ChainScanTable::new(
    ::sce_forge_runtime::codec::ChainTable::new(
        ::sce_forge_runtime::codec::ChainEnd::Flag,
        None,
        ::sce_forge_runtime::codec::Span::range(7, 1),
        &[],
        0,
    ),
    0,
).admitting(&CHAIN_ADMIT_F7EDDBFD3D4BB126);

/// A tag `ExtEntry` names no arm for, which its default arm holds: a
/// value inside the 2 bits the tag is read from and outside
/// every arm's tag (docs/adr/0065 §6 R3). A default arm is written with the tag
/// it holds and read back as the default arm, so no tag it holds is refused.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ExtEntryUnknownTag(u8);

#[allow(dead_code)]
impl ExtEntryUnknownTag {
    /// `tag` as a tag no arm names, or `None` when it is past the tag's bits or
    /// is an arm's.
    pub const fn new(tag: u8) -> Option<Self> {
        match tag {
            0..=2 => None,
            _ if tag > 3 => None,
            _ => Some(Self(tag)),
        }
    }

    /// The tag.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl ::sce_forge_runtime::codec::UnknownTag for ExtEntryUnknownTag {
    const SPACE: ::sce_forge_runtime::codec::TagSpace =
        ::sce_forge_runtime::codec::TagSpace::new(3, &[(0, 2)]);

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
/// What `ExtEntryIn` and the codecs it holds ask of a storage profile.
#[allow(dead_code)]
pub trait ExtEntryStorage: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufStorage {}

impl<S: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufStorage> ExtEntryStorage for S {}

/// What `ExtEntryIn<Lent<'a, D>>` asks of the profile `D`: how it holds
/// the lists of `ExtEntry` and of the codecs it holds, since the lent
/// form borrows every byte string and text from the frame (docs/adr/0077 §7).
#[allow(dead_code)]
pub trait ExtEntryLentStorage: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufLentStorage {}

impl<D: ::core::fmt::Debug + Clone + PartialEq + super::ext_zbuf::ExtZbufLentStorage> ExtEntryLentStorage for D {}

/// What a decode of a frame of the lifetime `'f` asks of a storage profile
/// beside ExtEntryStorage: how it stores each field of that frame.
/// Where the build reads the value by its table, the profile also states
/// itself (ExtEntryStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait ExtEntryFrom<'f>: ExtEntryStorage + super::ext_zbuf::ExtZbufFrom<'f> {
    /// Read a `ExtEntryIn` through `cursor` in the form the build
    /// gives it: by its table, or by its printed body.
    #[doc(hidden)]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> ExtEntryIn<Self>
    where
        Self: Sized;

    /// [`Self::read_by_form`] into `out`, which the read writes over.
    #[doc(hidden)]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut ExtEntryIn<Self>)
    where
        Self: Sized;
}

impl<'f, S: ExtEntryStorage + super::ext_zbuf::ExtZbufFrom<'f>> ExtEntryFrom<'f> for S {
    #[inline]
    fn read_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>) -> ExtEntryIn<S> {
        ExtEntryIn::<S>::read(cursor)
    }

    #[inline]
    fn read_into_by_form(cursor: &mut ::sce_forge_runtime::codec::SceReader<'f>, out: &mut ExtEntryIn<S>) {
        ExtEntryIn::<S>::read_into(cursor, out);
    }
}

/// What a table of `ExtEntryIn`, or of a codec it holds, asks of a
/// storage profile beside ExtEntryStorage: that the profile and the
/// container of each field state their layouts (docs/adr/0180, D2). The impls
/// that read and write a value by its table ask it, and no public signature
/// does; the profile holds every codec its build keeps printed without it.
#[allow(dead_code)]
pub trait ExtEntryStated: ExtEntryStorage + ::sce_forge_runtime::table::StatedProfile + super::ext_zbuf::ExtZbufStated {}

impl<S: ExtEntryStorage + ::sce_forge_runtime::table::StatedProfile + super::ext_zbuf::ExtZbufStated> ExtEntryStated for S {}

/// What an encode of `ExtEntryIn` asks of a storage profile beside
/// ExtEntryStorage: that each codec it holds is written at the profile
/// too, and where the build writes the value by its table, that the profile
/// states itself (ExtEntryStated, docs/adr/0180, D2).
#[allow(dead_code)]
pub trait ExtEntryWrite: ExtEntryStorage + super::ext_zbuf::ExtZbufWrite {
    /// Write `value` into `w` in the form the build gives it: by its table,
    /// or by its printed body, with the flags a parent sets where the codec
    /// has any (docs/adr/0180, D5).
    #[doc(hidden)]
    fn write_by_form<K: SceSink>(value: &ExtEntryIn<Self>, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error>
    where
        Self: Sized;
}

impl<S: ExtEntryStorage + super::ext_zbuf::ExtZbufWrite> ExtEntryWrite for S {
    #[inline]
    fn write_by_form<K: SceSink>(value: &ExtEntryIn<S>, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        ExtEntryWire::write_printed_in(value, w, over)
    }
}
// `ExtEntryIn<S>` is the one value this codec has, at the storage
// profile `S` (docs/adr/0077 §7). `ExtEntry<'a>` is it on `Lent`, which
// borrows bytes and text from the frame, and `ExtEntryOwned<S>` names it
// at a profile that holds them.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, PartialEq)]
pub struct ExtEntryIn<S: ExtEntryStorage> {
    pub header: u8,
    pub body: ExtEntryVariantIn<S>,
}

/// The eager form: bytes and text borrowed from the frame, lists held inline.
#[allow(dead_code)]
pub type ExtEntry<'a> = ExtEntryIn<::sce_forge_runtime::codec::Lent<'a>>;

/// The value at a profile that holds its bytes and text.
#[allow(dead_code)]
pub type ExtEntryOwned<S = ::sce_forge_runtime::codec::DefaultStorage> = ExtEntryIn<S>;

impl<S: ExtEntryStorage> Default for ExtEntryIn<S> {
    fn default() -> Self {
        Self {
            header: Default::default(),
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
pub enum ExtEntryVariantIn<S: ExtEntryStorage> {
    CodecZenohExtUnit(ExtUnit) = 0,
    CodecZenohExtZint(ExtZint) = 1,
    CodecZenohExtZbuf(ExtZbufOwned<S>) = 2,
    Default {
        tag: ExtEntryUnknownTag,
        body: ExtUnit,
    } = 3,
}

#[allow(dead_code)]
pub type ExtEntryVariant<'a> = ExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'a>>;

#[allow(dead_code)]
pub type ExtEntryOwnedVariant<S = ::sce_forge_runtime::codec::DefaultStorage> = ExtEntryVariantIn<S>;

impl<S: ExtEntryStorage> Default for ExtEntryVariantIn<S> {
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
impl<S: ExtEntryStated> ExtEntryIn<S> {
    /// The body of the arm of the tag 0x0.
    const LAYOUT_ARM_0: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 0, at: ::core::mem::align_of::<ExtEntryVariantIn<S>>(), table: <super::ext_unit::ExtUnit as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x1.
    const LAYOUT_ARM_1: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 1, at: ::core::mem::align_of::<ExtEntryVariantIn<S>>(), table: <super::ext_zint::ExtZint as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x2.
    const LAYOUT_ARM_2: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 2, at: ::core::mem::align_of::<ExtEntryVariantIn<S>>(), table: <super::ext_zbuf::ExtZbufOwned<S> as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the default arm.
    const LAYOUT_ARM_DEFAULT: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 3, at: ::core::mem::align_of::<ExtEntryVariantIn<S>>() + ::core::mem::size_of::<ExtEntryUnknownTag>().next_multiple_of(::core::mem::align_of::<super::ext_unit::ExtUnit>()), table: <super::ext_unit::ExtUnit as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The known arms of the variant, by ascending tag.
    const LAYOUT_ARM_ROWS: &'static [::sce_forge_runtime::table::ArmRow] = &[::sce_forge_runtime::table::ArmRow { tag: 0, body: Self::LAYOUT_ARM_0 }, ::sce_forge_runtime::table::ArmRow { tag: 1, body: Self::LAYOUT_ARM_1 }, ::sce_forge_runtime::table::ArmRow { tag: 2, body: Self::LAYOUT_ARM_2 }];

    /// The arms of the variant as rows (docs/adr/0180, D4): the enum's
    /// layout, its known arms, what a tag none of them names is read as and
    /// the arm a value made by default holds.
    const LAYOUT_ARMS: &'static ::sce_forge_runtime::table::VariantRows = &::sce_forge_runtime::table::VariantRows::new(
        ::core::mem::size_of::<ExtEntryVariantIn<S>>(),
        ::core::mem::align_of::<ExtEntryVariantIn<S>>(),
        Self::LAYOUT_ARM_ROWS,
        ::sce_forge_runtime::table::Otherwise::Kept { tag_at: ::core::mem::align_of::<ExtEntryVariantIn<S>>(), tag_bytes: ::core::mem::size_of::<ExtEntryUnknownTag>() as u8, body: Self::LAYOUT_ARM_DEFAULT },
        Some(0),
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, header), ::sce_forge_runtime::table::Form::Fixed { bytes: 1, order: ::sce_forge_runtime::table::Order::Big, signed: false, into: Some(<u8 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 5, width: 2, from: ::sce_forge_runtime::table::DerivedFrom::Tag(1) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, body), ::sce_forge_runtime::table::Form::Variant { tag: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 5, mask: 0x3 }, arms: Self::LAYOUT_ARMS }),
    ];
}

impl<S: ExtEntryStated> ::sce_forge_runtime::__private::Sealed for ExtEntryIn<S> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<S: ExtEntryStated> ::sce_forge_runtime::table::TableType for ExtEntryIn<S> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u8>(|v| &v.header);
        ::sce_forge_runtime::table::place_is::<Self, ExtEntryVariantIn<S>>(|v| &v.body);
        let _: fn(&Self) = |v| {
            let Self { header: _, body: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "ext_entry",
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
unsafe impl<'f, S: ExtEntryStated + ::sce_forge_runtime::table::LendsFor<'f>> ::sce_forge_runtime::table::TableLayout<'f> for ExtEntryIn<S> {}


#[allow(dead_code)]
impl<S: ExtEntryStorage> ExtEntryIn<S> {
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
    pub fn decode<'f>(cursor: &mut SceCursor<'f>) -> Result<Self, CodecError> where S: ExtEntryFrom<'f> {
        let mut _out = Self::default();
        Self::decode_into(cursor, &mut _out)?;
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
    pub fn decode_into<'f>(cursor: &mut SceCursor<'f>, _out: &mut Self) -> Result<(), CodecError> where S: ExtEntryFrom<'f> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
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
    pub fn read_into<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: ExtEntryFrom<'f> {
        // Decode fixed prefix (RFC §synth-5-B variant primitive: fields
        // sit before the variant suffix on the wire).
        let raw = cursor.take_array::<1>();
        let header = raw[0];
        // Dispatch on the tag field; each arm reads its body codec from the
        // reader where `_out.body` holds it, so no arm body is returned up
        // through the variant wrapper (docs/adr/0049). An arm is installed,
        // holding its body's default, only where `_out.body` holds another
        // arm: a destination that holds the arm already, as one a caller
        // reads frame after frame into does, is read into as it is, every
        // field of the body written by its read (docs/adr/0128). The default
        // arm (when declared) carries the runtime tag value so encode can
        // round-trip it back onto the wire.
        match (header >> 5) & 0x03 {
            0u8 => {
                if !matches!(_out.body, ExtEntryVariantIn::CodecZenohExtUnit(_)) {
                    _out.body = ExtEntryVariantIn::CodecZenohExtUnit(ExtUnit::default());
                }
                if let ExtEntryVariantIn::CodecZenohExtUnit(_b) = &mut _out.body {
                    ExtUnit::read_into(cursor, _b);
                }
            }
            1u8 => {
                if !matches!(_out.body, ExtEntryVariantIn::CodecZenohExtZint(_)) {
                    _out.body = ExtEntryVariantIn::CodecZenohExtZint(ExtZint::default());
                }
                if let ExtEntryVariantIn::CodecZenohExtZint(_b) = &mut _out.body {
                    ExtZint::read_into(cursor, _b);
                }
            }
            2u8 => {
                if !matches!(_out.body, ExtEntryVariantIn::CodecZenohExtZbuf(_)) {
                    _out.body = ExtEntryVariantIn::CodecZenohExtZbuf(ExtZbufOwned::<S>::default());
                }
                if let ExtEntryVariantIn::CodecZenohExtZbuf(_b) = &mut _out.body {
                    ExtZbufOwned::<S>::read_into(cursor, _b);
                }
            }
            other => {
                if let ExtEntryVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = ExtEntryUnknownTag(other);
                } else {
                    _out.body = ExtEntryVariantIn::Default {
                        tag: ExtEntryUnknownTag(other),
                        body: ExtUnit::default(),
                    };
                }
                if let ExtEntryVariantIn::Default { body: _b, .. } = &mut _out.body {
                    ExtUnit::read_into(cursor, _b);
                }
            }
        }
        _out.header = header;

    }

    /// [`Self::read_into`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_into_inline<'f>(cursor: &mut SceReader<'f>, _out: &mut Self) where S: ExtEntryFrom<'f> {
        // Decode fixed prefix (RFC §synth-5-B variant primitive: fields
        // sit before the variant suffix on the wire).
        let raw = cursor.take_array::<1>();
        let header = raw[0];
        // Dispatch on the tag field; each arm reads its body codec from the
        // reader where `_out.body` holds it, so no arm body is returned up
        // through the variant wrapper (docs/adr/0049). An arm is installed,
        // holding its body's default, only where `_out.body` holds another
        // arm: a destination that holds the arm already, as one a caller
        // reads frame after frame into does, is read into as it is, every
        // field of the body written by its read (docs/adr/0128). The default
        // arm (when declared) carries the runtime tag value so encode can
        // round-trip it back onto the wire.
        match (header >> 5) & 0x03 {
            0u8 => {
                if !matches!(_out.body, ExtEntryVariantIn::CodecZenohExtUnit(_)) {
                    _out.body = ExtEntryVariantIn::CodecZenohExtUnit(ExtUnit::default());
                }
                if let ExtEntryVariantIn::CodecZenohExtUnit(_b) = &mut _out.body {
                    ExtUnit::read_into_inline(cursor, _b);
                }
            }
            1u8 => {
                if !matches!(_out.body, ExtEntryVariantIn::CodecZenohExtZint(_)) {
                    _out.body = ExtEntryVariantIn::CodecZenohExtZint(ExtZint::default());
                }
                if let ExtEntryVariantIn::CodecZenohExtZint(_b) = &mut _out.body {
                    ExtZint::read_into_inline(cursor, _b);
                }
            }
            2u8 => {
                if !matches!(_out.body, ExtEntryVariantIn::CodecZenohExtZbuf(_)) {
                    _out.body = ExtEntryVariantIn::CodecZenohExtZbuf(ExtZbufOwned::<S>::default());
                }
                if let ExtEntryVariantIn::CodecZenohExtZbuf(_b) = &mut _out.body {
                    ExtZbufOwned::<S>::read_into_inline(cursor, _b);
                }
            }
            other => {
                if let ExtEntryVariantIn::Default { tag, .. } = &mut _out.body {
                    *tag = ExtEntryUnknownTag(other);
                } else {
                    _out.body = ExtEntryVariantIn::Default {
                        tag: ExtEntryUnknownTag(other),
                        body: ExtUnit::default(),
                    };
                }
                if let ExtEntryVariantIn::Default { body: _b, .. } = &mut _out.body {
                    ExtUnit::read_into_inline(cursor, _b);
                }
            }
        }
        _out.header = header;

    }

    /// [`Self::read_into`] of a value of its own: a list's entry, which the
    /// list then holds.
    pub fn read<'f>(cursor: &mut SceReader<'f>) -> Self where S: ExtEntryFrom<'f> {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read_into_inline`] of a value of its own: a list's entry, which the
    /// list then holds.
    #[inline(always)]
    pub fn read_inline<'f>(cursor: &mut SceReader<'f>) -> Self where S: ExtEntryFrom<'f> {
        let mut _out = Self::default();
        Self::read_into_inline(cursor, &mut _out);
        _out
    }

    // RFC §synth-5-B flags primitive: per-bit-range accessors over
    // the carrier field. Single-bit (width=1) reads as bool; multi-bit
    // (width>=2) reads as the smallest unsigned integer that fits the
    // range. Setters mask + shift on the way in so out-of-range
    // callers can't corrupt sibling bits. Wire layout is unchanged —
    // the carrier still occupies its declared bytes.
    pub fn ext_id(&self) -> u8 {
        self.header & 0x0F
    }

    pub fn set_ext_id(&mut self, v: u8) {
        self.header = (self.header & !0x0F) | (v & 0x0F);
    }

    pub fn m(&self) -> bool {
        (self.header & 0x10) != 0
    }

    pub fn set_m(&mut self, v: bool) {
        if v {
            self.header |= 0x10;
        } else {
            self.header &= !0x10;
        }
    }

    pub fn enc(&self) -> u8 {
        (self.header >> 5) & 0x03
    }

    pub fn set_enc(&mut self, v: u8) {
        self.header = (self.header & !0x60) | ((v & 0x03) << 5);
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

    pub fn set_z(&mut self, v: bool) {
        if v {
            self.header |= 0x80;
        } else {
            self.header &= !0x80;
        }
    }


    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> where S: ExtEntryWrite {
        ExtEntryWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> where S: ExtEntryWrite {
            let mut _sce_v: Vec<u8> = Vec::new();
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

/// The arm of `ExtEntry`'s variant a value holds, each arm's body as the
/// source it says. The tag is not among them: `ExtEntry` derives it from
/// the arm, as it derives a length, and a default arm presents the tag
/// it could not name.
// A default arm's tag is read by the codec that embeds this one and
// derives its own carrier bits from the arm, which not every build uses.
#[allow(dead_code)]
pub enum ExtEntryVariantForm<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, D: ?Sized> {
    CodecZenohExtUnit(&'s A0),
    CodecZenohExtZint(&'s A1),
    CodecZenohExtZbuf(&'s A2),
    Default { tag: ExtEntryUnknownTag, body: &'s D },
}

impl<'s, A0: ?Sized, A1: ?Sized, A2: ?Sized, D: ?Sized> ExtEntryVariantForm<'s, A0, A1, A2, D> {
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

/// Flags of `ExtEntry` a parent sets in place of the ones a value presents:
/// the end flag of a chain whose entries are `ExtEntry`, which the chain
/// derives from where an entry stands.
#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct ExtEntryOverrides {
    /// The `M` flag of `header`, when a parent sets it.
    pub header_m: Option<bool>,
    /// The `Z` flag of `header`, when a parent sets it.
    pub header_z: Option<bool>,
}

#[allow(dead_code)]
impl ExtEntryOverrides {
    /// Sets `M` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_m(value: bool) -> Self {
        Self { header_m: Some(value), ..Self::default() }
    }

    /// Sets `Z` of `header` and nothing else.
    #[allow(clippy::needless_update)]
    pub fn header_z(value: bool) -> Self {
        Self { header_z: Some(value), ..Self::default() }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// What a form of `ExtEntry` says beside the arm of its variant: its presented
/// fields, which the entry of an arm (`ExtEntryWire::encode_{arm}`) reads
/// apart from the arm's body (docs/adr/0171).
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`ExtEntrySource`], by filling the
/// parts ([`ExtEntryParts::of`]).
#[doc(hidden)]
pub trait ExtEntryEnvelopeForm: ::sce_forge_runtime::__private::Form {
    /// The `header` field.
    fn header(&self) -> u8;
}

/// The forms of `ExtEntry` its printed body writes: their fields
/// ([`ExtEntryEnvelopeForm`]) and the arm of the variant each holds, written by the
/// form the build gives the codec.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`ExtEntrySource`], by filling the
/// parts ([`ExtEntryParts::of`]).
#[doc(hidden)]
pub trait ExtEntryForm: ExtEntryEnvelopeForm {
    /// The arm of the variant this value holds.
    fn body(&self) -> ExtEntryVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm>;

    /// [`Self::write_form`] with the flags a parent sets in place of the
    /// ones the value holds.
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error>;

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        self.write_form_in(w, &ExtEntryOverrides::default())
    }
}

impl<T: ExtEntryEnvelopeForm + ?Sized> ExtEntryEnvelopeForm for &T {
    fn header(&self) -> u8 {
        (**self).header()
    }
}

impl<T: ExtEntryForm + ?Sized> ExtEntryForm for &T {
    fn body(&self) -> ExtEntryVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        (**self).body()
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        (**self).write_form_in(w, over)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `ExtEntry` says beside the arm of its variant: its presented
/// fields, each in the type its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`ExtEntryParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait ExtEntryEnvelopeSource {
    /// The `header` field.
    fn header(&self) -> u8;
}

/// What a value of `ExtEntry` says: its presented fields ([`ExtEntryEnvelopeSource`]) and
/// the arm of its variant it holds, as its parts hold it.
pub trait ExtEntrySource: ExtEntryEnvelopeSource {
    /// The arm of the variant this value holds.
    fn body(&self) -> ExtEntryPartsBody<'_>;
}

/// The arm of `ExtEntry`'s variant that [`ExtEntryParts`] holds, its body in place.
// The arms hold bodies of different sizes in place, as the value's enum
// does, which a table reads by its layout.
#[allow(dead_code, clippy::large_enum_variant)]
#[repr(C, u8)]
#[derive(Debug, Clone)]
pub enum ExtEntryPartsBody<'a> {
    CodecZenohExtUnit(super::ext_unit::ExtUnitParts) = 0,
    CodecZenohExtZint(super::ext_zint::ExtZintParts) = 1,
    CodecZenohExtZbuf(super::ext_zbuf::ExtZbufParts<'a>) = 2,
    /// The tag the grammar could not name, and the body it holds.
    Default { tag: ExtEntryUnknownTag, body: super::ext_unit::ExtUnitParts } = 3,
}

/// A value of `ExtEntry` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct ExtEntryParts<'a> {
    /// The `header` field.
    pub header: u8,
    /// The arm of the variant this value holds.
    pub body: ExtEntryPartsBody<'a>,
}

/// The fields of [`ExtEntryParts`] beside the arm of the variant, in the same
/// types: what the entry of an arm is handed with that arm's body
/// (docs/adr/0171).
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct ExtEntryEnvelopeParts {
    /// The `header` field.
    pub header: u8,
}

impl<'a> ::sce_forge_runtime::__private::Form for ExtEntryParts<'a> {}

impl ::sce_forge_runtime::__private::Form for ExtEntryEnvelopeParts {}

impl<'a> ExtEntryEnvelopeForm for ExtEntryParts<'a> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<'a> ExtEntryForm for ExtEntryParts<'a> {
    fn body(&self) -> ExtEntryVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        match &self.body {
            ExtEntryPartsBody::CodecZenohExtUnit(_b) => ExtEntryVariantForm::CodecZenohExtUnit(_b),
            ExtEntryPartsBody::CodecZenohExtZint(_b) => ExtEntryVariantForm::CodecZenohExtZint(_b),
            ExtEntryPartsBody::CodecZenohExtZbuf(_b) => ExtEntryVariantForm::CodecZenohExtZbuf(_b),
            ExtEntryPartsBody::Default { tag, body } => ExtEntryVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        ExtEntryWire::write_printed_in(self, w, over)
    }
}

impl ExtEntryEnvelopeForm for ExtEntryEnvelopeParts {
    fn header(&self) -> u8 {
        self.header
    }
}

#[allow(dead_code)]
impl<'a> ExtEntryParts<'a> {
    /// The parts of what `src` says, each accessor of [`ExtEntrySource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: ExtEntrySource + ?Sized>(src: &'a S) -> Self {
        Self {
            header: src.header(),
            body: src.body(),
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ExtEntryWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl ExtEntryEnvelopeParts {
    /// The parts of what `src` says, each accessor of [`ExtEntryEnvelopeSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: ExtEntryEnvelopeSource + ?Sized>(src: &S) -> Self {
        Self {
            header: src.header(),
        }
    }
}

#[allow(dead_code)]
impl<'a> ExtEntryParts<'a> {
    /// The least value of `ExtEntry`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
        header: 0,
        body: ExtEntryPartsBody::CodecZenohExtUnit(<super::ext_unit::ExtUnitParts>::VACANT),
    };
}

impl<S: ExtEntryWrite> ::sce_forge_runtime::__private::Form for ExtEntryOwned<S> {}

impl<S: ExtEntryWrite> ExtEntryEnvelopeForm for ExtEntryOwned<S> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<S: ExtEntryWrite> ExtEntryForm for ExtEntryOwned<S> {
    fn body(&self) -> ExtEntryVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        match &self.body {
            ExtEntryOwnedVariant::CodecZenohExtUnit(_b) => ExtEntryVariantForm::CodecZenohExtUnit(_b),
            ExtEntryOwnedVariant::CodecZenohExtZint(_b) => ExtEntryVariantForm::CodecZenohExtZint(_b),
            ExtEntryOwnedVariant::CodecZenohExtZbuf(_b) => ExtEntryVariantForm::CodecZenohExtZbuf(_b),
            ExtEntryOwnedVariant::Default { tag, body } => ExtEntryVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        ExtEntryWire::write_printed_in(self, w, over)
    }
}

impl<'a> ::sce_forge_runtime::__private::Form for ExtEntryView<'a> {}

impl<'a> ExtEntryEnvelopeForm for ExtEntryView<'a> {
    fn header(&self) -> u8 {
        self.header
    }
}

impl<'a> ExtEntryForm for ExtEntryView<'a> {
    fn body(&self) -> ExtEntryVariantForm<'_, impl super::ext_unit::ExtUnitForm, impl super::ext_zint::ExtZintForm, impl super::ext_zbuf::ExtZbufForm, impl super::ext_unit::ExtUnitForm> {
        match &self.body {
            ExtEntryViewVariant::CodecZenohExtUnit(_b) => ExtEntryVariantForm::CodecZenohExtUnit(_b),
            ExtEntryViewVariant::CodecZenohExtZint(_b) => ExtEntryVariantForm::CodecZenohExtZint(_b),
            ExtEntryViewVariant::CodecZenohExtZbuf(_b) => ExtEntryVariantForm::CodecZenohExtZbuf(_b),
            ExtEntryViewVariant::Default { tag, body } => ExtEntryVariantForm::Default { tag: *tag, body },
        }
    }
    #[inline]
    fn write_form_in<K: SceSink>(&self, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        ExtEntryWire::write_printed_in(self, w, over)
    }
}

/// The codec `ExtEntry` itself: what writes a form of its value (its value,
/// its view or its parts, [`ExtEntryParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtEntryWire;

#[allow(dead_code)]
impl ExtEntryWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `ExtEntry::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: ExtEntryForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// The tag of the arm `src` holds ([`ExtEntryVariantForm::tag`]).
    pub fn tag_of<S: ExtEntryForm + ?Sized>(src: &S) -> u8 {
        src.body().tag()
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_printed<S: ExtEntryForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed_in(src, w, &ExtEntryOverrides::default())
    }

    /// [`Self::write_printed`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    #[inline(never)]
    pub fn write_printed_in<S: ExtEntryForm + ?Sized, K: SceSink>(src: &S, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = src.body().tag();
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        match src.body() {
            ExtEntryVariantForm::CodecZenohExtUnit(_b) => super::ext_unit::ExtUnitForm::write_form(_b, w)?,
            ExtEntryVariantForm::CodecZenohExtZint(_b) => super::ext_zint::ExtZintForm::write_form(_b, w)?,
            ExtEntryVariantForm::CodecZenohExtZbuf(_b) => super::ext_zbuf::ExtZbufForm::write_form(_b, w)?,
            ExtEntryVariantForm::Default { body: _b, .. } => super::ext_unit::ExtUnitForm::write_form(_b, w)?,
        }
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    #[inline]
    pub fn size_of<S: ExtEntryForm + ?Sized>(src: &S) -> usize {
        Self::size_of_in(src, &ExtEntryOverrides::default())
    }

    /// [`Self::size_of`] with the flags a parent sets in place of the
    /// ones `src` holds, the size of `write_printed_in`.
    #[allow(unused_variables, unused_assignments)]
    pub fn size_of_in<S: ExtEntryForm + ?Sized>(src: &S, over: &ExtEntryOverrides) -> usize {
        let mut _n: usize = 0;
        let _d_header_enc: u8 = src.body().tag();
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += match src.body() {
            ExtEntryVariantForm::CodecZenohExtUnit(_b) => super::ext_unit::ExtUnitWire::size_of(_b),
            ExtEntryVariantForm::CodecZenohExtZint(_b) => super::ext_zint::ExtZintWire::size_of(_b),
            ExtEntryVariantForm::CodecZenohExtZbuf(_b) => super::ext_zbuf::ExtZbufWire::size_of(_b),
            ExtEntryVariantForm::Default { body: _b, .. } => super::ext_unit::ExtUnitWire::size_of(_b),
        };
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `ExtEntryPartsBody::CodecZenohExtUnit`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_unit<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_unit(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_unit`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_unit<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_unit_in(src, body, w, &ExtEntryOverrides::default())
    }

    /// [`Self::write_codec_zenoh_ext_unit`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_unit_in<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_unit::ExtUnitParts, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = 0;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::ext_unit::ExtUnitForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_unit`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_unit(src: &ExtEntryEnvelopeParts, body: &super::ext_unit::ExtUnitParts) -> usize {
        let over = &ExtEntryOverrides::default();
        let mut _n: usize = 0;
        let _d_header_enc: u8 = 0;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += super::ext_unit::ExtUnitWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `ExtEntryPartsBody::CodecZenohExtZint`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_zint<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_zint::ExtZintParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zint(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_zint`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zint<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_zint::ExtZintParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zint_in(src, body, w, &ExtEntryOverrides::default())
    }

    /// [`Self::write_codec_zenoh_ext_zint`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zint_in<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_zint::ExtZintParts, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = 1;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::ext_zint::ExtZintForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_zint`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_zint(src: &ExtEntryEnvelopeParts, body: &super::ext_zint::ExtZintParts) -> usize {
        let over = &ExtEntryOverrides::default();
        let mut _n: usize = 0;
        let _d_header_enc: u8 = 1;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += super::ext_zint::ExtZintWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the arm `ExtEntryPartsBody::CodecZenohExtZbuf`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_codec_zenoh_ext_zbuf<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_zbuf::ExtZbufParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zbuf(src, body, w)
    }

    /// [`Self::encode_codec_zenoh_ext_zbuf`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zbuf<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_zbuf::ExtZbufParts<'_>, w: &mut K) -> Result<(), K::Error> {
        Self::write_codec_zenoh_ext_zbuf_in(src, body, w, &ExtEntryOverrides::default())
    }

    /// [`Self::write_codec_zenoh_ext_zbuf`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_codec_zenoh_ext_zbuf_in<K: SceSink>(src: &ExtEntryEnvelopeParts, body: &super::ext_zbuf::ExtZbufParts<'_>, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = 2;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::ext_zbuf::ExtZbufForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_codec_zenoh_ext_zbuf`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_codec_zenoh_ext_zbuf(src: &ExtEntryEnvelopeParts, body: &super::ext_zbuf::ExtZbufParts<'_>) -> usize {
        let over = &ExtEntryOverrides::default();
        let mut _n: usize = 0;
        let _d_header_enc: u8 = 2;
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += super::ext_zbuf::ExtZbufWire::size_of(body);
        _n
    }

    /// Encode the fields `src` holds beside the arm and `body`, the body of
    /// the default arm, whose tag is `tag`, into the caller-owned sink: the bytes
    /// [`Self::encode_form`] writes for a value that holds that arm,
    /// written by this arm's entry, which reaches no other arm's codec
    /// (docs/adr/0171).
    pub fn encode_default<K: SceSink>(src: &ExtEntryEnvelopeParts, tag: ExtEntryUnknownTag, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_default(src, tag, body, w)
    }

    /// [`Self::encode_default`] without the guard a parent has already made.
    #[doc(hidden)]
    pub fn write_default<K: SceSink>(src: &ExtEntryEnvelopeParts, tag: ExtEntryUnknownTag, body: &super::ext_unit::ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        Self::write_default_in(src, tag, body, w, &ExtEntryOverrides::default())
    }

    /// [`Self::write_default`] with the flags a parent sets in place of the
    /// ones `src` holds.
    #[doc(hidden)]
    pub fn write_default_in<K: SceSink>(src: &ExtEntryEnvelopeParts, tag: ExtEntryUnknownTag, body: &super::ext_unit::ExtUnitParts, w: &mut K, over: &ExtEntryOverrides) -> Result<(), K::Error> {
        let _d_header_enc: u8 = tag.get();
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        w.write_u8(_c_header)?;
        super::ext_unit::ExtUnitForm::write_form(body, w)?;
        Ok(())
    }

    /// The bytes [`Self::write_default`] writes for `src` and `body`,
    /// found without writing them: the sum of their widths
    /// (docs/adr/0200).
    #[allow(unused_variables, unused_assignments)]
    #[doc(hidden)]
    pub fn count_default(src: &ExtEntryEnvelopeParts, tag: ExtEntryUnknownTag, body: &super::ext_unit::ExtUnitParts) -> usize {
        let over = &ExtEntryOverrides::default();
        let mut _n: usize = 0;
        let _d_header_enc: u8 = tag.get();
        let mut _c_header: u8 = (src.header() & !0x60) | (_d_header_enc << 5);
        if let Some(_o) = over.header_m {
            _c_header = (_c_header & !0x10) | (u8::from(_o) << 4);
        }
        if let Some(_o) = over.header_z {
            _c_header = (_c_header & !0x80) | (u8::from(_o) << 7);
        }
        _n += 1;
        _n += super::ext_unit::ExtUnitWire::size_of(body);
        _n
    }
}

impl<S: ExtEntryForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for ExtEntryWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as ExtEntryForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl ExtEntryWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: ExtEntryForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: ExtEntryForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as ExtEntryForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


#[allow(dead_code)]
impl<'a> ExtEntryParts<'a> {
    /// The body of the arm of the tag 0x0.
    const LAYOUT_ARM_0: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 0, at: ::core::mem::align_of::<ExtEntryPartsBody<'a>>(), table: <super::ext_unit::ExtUnitParts as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x1.
    const LAYOUT_ARM_1: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 1, at: ::core::mem::align_of::<ExtEntryPartsBody<'a>>(), table: <super::ext_zint::ExtZintParts as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x2.
    const LAYOUT_ARM_2: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 2, at: ::core::mem::align_of::<ExtEntryPartsBody<'a>>(), table: <super::ext_zbuf::ExtZbufParts<'a> as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the default arm.
    const LAYOUT_ARM_DEFAULT: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 3, at: ::core::mem::align_of::<ExtEntryPartsBody<'a>>() + ::core::mem::size_of::<ExtEntryUnknownTag>().next_multiple_of(::core::mem::align_of::<super::ext_unit::ExtUnitParts>()), table: <super::ext_unit::ExtUnitParts as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The known arms of the variant, by ascending tag.
    const LAYOUT_ARM_ROWS: &'static [::sce_forge_runtime::table::ArmRow] = &[::sce_forge_runtime::table::ArmRow { tag: 0, body: Self::LAYOUT_ARM_0 }, ::sce_forge_runtime::table::ArmRow { tag: 1, body: Self::LAYOUT_ARM_1 }, ::sce_forge_runtime::table::ArmRow { tag: 2, body: Self::LAYOUT_ARM_2 }];

    /// The arms of the variant as rows (docs/adr/0180, D4): the enum's
    /// layout, its known arms, what a tag none of them names is read as and
    /// the arm a value made by default holds.
    const LAYOUT_ARMS: &'static ::sce_forge_runtime::table::VariantRows = &::sce_forge_runtime::table::VariantRows::new(
        ::core::mem::size_of::<ExtEntryPartsBody<'a>>(),
        ::core::mem::align_of::<ExtEntryPartsBody<'a>>(),
        Self::LAYOUT_ARM_ROWS,
        ::sce_forge_runtime::table::Otherwise::Kept { tag_at: ::core::mem::align_of::<ExtEntryPartsBody<'a>>(), tag_bytes: ::core::mem::size_of::<ExtEntryUnknownTag>() as u8, body: Self::LAYOUT_ARM_DEFAULT },
        Some(0),
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, header), ::sce_forge_runtime::table::Form::Fixed { bytes: 1, order: ::sce_forge_runtime::table::Order::Big, signed: false, into: Some(<u8 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 5, width: 2, from: ::sce_forge_runtime::table::DerivedFrom::Tag(1) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, body), ::sce_forge_runtime::table::Form::Variant { tag: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 5, mask: 0x3 }, arms: Self::LAYOUT_ARMS }),
    ];
}

impl<'a> ::sce_forge_runtime::__private::Sealed for ExtEntryParts<'a> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<'a> ::sce_forge_runtime::table::TableType for ExtEntryParts<'a> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u8>(|v| &v.header);
        ::sce_forge_runtime::table::place_is::<Self, ExtEntryPartsBody<'a>>(|v| &v.body);
        let _: fn(&Self) = |v| {
            let Self { header: _, body: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "ext_entry",
                form: ::sce_forge_runtime::table::TableForm::Parts,
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}



// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `ExtEntryView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait ExtEntryHook<'f>: super::ext_unit::ExtUnitHook<'f> + super::ext_zint::ExtZintHook<'f> + super::ext_zbuf::ExtZbufHook<'f> {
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

impl<'f, H: ?Sized> ExtEntryHook<'f> for H where H: super::ext_unit::ExtUnitHook<'f> + super::ext_zint::ExtZintHook<'f> + super::ext_zbuf::ExtZbufHook<'f> {}

/// A `ExtEntryHook` as the hook the table of `ExtEntryView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct ExtEntryTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + ExtEntryHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for ExtEntryTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as ExtEntryHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as ExtEntryHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as ExtEntryHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as ExtEntryHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `ExtEntry` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct ExtEntryWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for ExtEntryWalk {
    type Entry<'b> = ExtEntryView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        ExtEntryView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: ExtEntryHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for ExtEntryWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        ExtEntryView::read_with(_r, _h)
    }
}

/// How the scan of a chain of `ExtEntry` in a body on the build's hot path reads
/// its entries: each by its form held in place, where the walk of its lists reads each
/// by its entry point (docs/adr/0140). No list names it as its type.
#[allow(dead_code)]
pub(super) struct ExtEntryHeldWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for ExtEntryHeldWalk {
    type Entry<'b> = ExtEntryView<'b>;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        ExtEntryView::read_with_inline(_r, &mut ())
    }

    #[inline(always)]
    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {
        <ExtEntryWalk as ::sce_forge_runtime::codec::ListWalk<0>>::advance(_e, _s)
    }
}

impl<'f, H: ExtEntryHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for ExtEntryHeldWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        ExtEntryView::read_with_inline(_r, _h)
    }
}

/// The number each carrier of `ExtEntry` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl<'a> ::sce_forge_runtime::codec::EntryCarriers for ExtEntryView<'a> {
    #[inline]
    fn carrier(&self, field: u8) -> u64 {
        match field {
            0 => u64::from(self.header),
            _ => 0,
        }
    }
}
// `ExtEntryView` is what a decode of `ExtEntry` learned, not a
// copy of what the wire repeated: a scalar, a string or a bytes field is held
// as `ExtEntry` holds it, an embedded body or a variant arm as its
// own view, and a bounded list as the frame it was read from, how many entries
// it holds and what a walk needs to read them again (`ListView`). Its size
// depends on the number of fields and not on any `sce:max-count`, so moving
// one copies a few words however long its lists may be. `decode` refuses the
// frames `ExtEntry::decode` refuses, with the same error: the entries
// are decoded once to check them, and a walk afterwards cannot fail.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
#[repr(C, u8)]
pub enum ExtEntryViewVariant<'a> {
    CodecZenohExtUnit(ExtUnitView) = 0,
    CodecZenohExtZint(ExtZintView) = 1,
    CodecZenohExtZbuf(ExtZbufView<'a>) = 2,
    Default {
        tag: ExtEntryUnknownTag,
        body: ExtUnitView,
    } = 3,
}

impl<'a> Default for ExtEntryViewVariant<'a> {
    fn default() -> Self {
        Self::CodecZenohExtUnit(ExtUnitView::default())
    }
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct ExtEntryView<'a> {
    pub header: u8,
    pub body: ExtEntryViewVariant<'a>,
}
#[allow(dead_code)]
impl<'a> ExtEntryView<'a> {
    /// A view with every field at its own type's [`Default`]: the destination
    /// [`Self::decode_into`] fills.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode the next frame from `cursor`: the bytes, the bounds and the
    /// errors of [`ExtEntryIn::decode`], held as a view. On success the
    /// cursor advances past the consumed bytes; on a refusal it does not move.
    /// The view is the value its read builds, answered as it is: no default of
    /// it is made first and copied over (docs/adr/0137).
    pub fn decode(cursor: &mut SceCursor<'a>) -> Result<Self, CodecError> {
        cursor.read_frame(Self::read)
    }

    /// [`Self::decode`] into a destination the caller owns, read where it
    /// stands ([`Self::read_into`]): no view is built elsewhere and copied in
    /// (docs/adr/0227). On `Err`, `_out` holds what the reads made of the
    /// frame and is not to be read.
    pub fn decode_into(cursor: &mut SceCursor<'a>, _out: &mut Self) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, as a view: the
    /// view's default read into by [`Self::read_into`], the one body of a view
    /// that holds a body, an arm of its variant or an embedded body, read where
    /// it stands (docs/adr/0227, amendment of 2026-12-13). Every read is total,
    /// each refusal is recorded in the reader and the first of them is the
    /// frame's verdict.
    pub fn read(cursor: &mut SceReader<'a>) -> Self {
        let mut _out = Self::default();
        Self::read_into(cursor, &mut _out);
        _out
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195).
    #[inline(always)]
    pub fn read_with<H: ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        Self::read(cursor)
    }

    /// [`Self::read_with`] held in place where it is called: the same body,
    /// which each site on the build's hot path holds, reading each body it
    /// holds by its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_with_inline<H: ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _hook: &mut H) -> Self {
        // Decode fixed prefix (RFC §synth-5-B variant primitive: fields
        // sit before the variant suffix on the wire).
        let raw = cursor.take_array::<1>();
        let header = raw[0];
        // Dispatch on the tag field; each arm reads its body's view as a value
        // from the reader and is made of it once, so no arm is installed
        // holding a default body before its body is read (docs/adr/0128). The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        let body = match (header >> 5) & 0x03 {
            0u8 => ExtEntryViewVariant::CodecZenohExtUnit(ExtUnitView::read_with_inline(cursor, _hook)),
            1u8 => ExtEntryViewVariant::CodecZenohExtZint(ExtZintView::read_with_inline(cursor, _hook)),
            2u8 => ExtEntryViewVariant::CodecZenohExtZbuf(ExtZbufView::read_with_inline(cursor, _hook)),
            other => ExtEntryViewVariant::Default {
                tag: ExtEntryUnknownTag(other),
                body: ExtUnitView::read_with_inline(cursor, _hook),
            },
        };
        Self {
            header,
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
    pub fn read_into(cursor: &mut SceReader<'a>, _out: &mut Self) {
        let _hook = &mut ();
        // Decode fixed prefix (RFC §synth-5-B variant primitive: fields
        // sit before the variant suffix on the wire).
        let raw = cursor.take_array::<1>();
        let header = raw[0];
        // Dispatch on the tag field; each arm reads its body's view where
        // `_out.body` holds it (docs/adr/0227), by one call: where it holds
        // another arm, the arm is first made holding its body's default, as
        // the eager form installs it, so the body is read in place by its read
        // into place alone and no value read of it is reached from here
        // (docs/adr/0227, amendment of 2026-12-13). A destination read into
        // frame after frame holds the arm already and is read as it is. The
        // default arm (when declared) carries the runtime tag value so encode
        // can round-trip it back onto the wire.
        match (header >> 5) & 0x03 {
            0u8 => {
                if !matches!(_out.body, ExtEntryViewVariant::CodecZenohExtUnit(_)) {
                    _out.body = ExtEntryViewVariant::CodecZenohExtUnit(ExtUnitView::default());
                }
                if let ExtEntryViewVariant::CodecZenohExtUnit(_b) = &mut _out.body {
                    ExtUnitView::read_into_with(cursor, _b, _hook);
                }
            }
            1u8 => {
                if !matches!(_out.body, ExtEntryViewVariant::CodecZenohExtZint(_)) {
                    _out.body = ExtEntryViewVariant::CodecZenohExtZint(ExtZintView::default());
                }
                if let ExtEntryViewVariant::CodecZenohExtZint(_b) = &mut _out.body {
                    ExtZintView::read_into_with(cursor, _b, _hook);
                }
            }
            2u8 => {
                if !matches!(_out.body, ExtEntryViewVariant::CodecZenohExtZbuf(_)) {
                    _out.body = ExtEntryViewVariant::CodecZenohExtZbuf(ExtZbufView::default());
                }
                if let ExtEntryViewVariant::CodecZenohExtZbuf(_b) = &mut _out.body {
                    ExtZbufView::read_into_with(cursor, _b, _hook);
                }
            }
            other => {
                if let ExtEntryViewVariant::Default { tag: _t, .. } = &mut _out.body {
                    *_t = ExtEntryUnknownTag(other);
                } else {
                    _out.body = ExtEntryViewVariant::Default {
                        tag: ExtEntryUnknownTag(other),
                        body: ExtUnitView::default(),
                    };
                }
                if let ExtEntryViewVariant::Default { body: _b, .. } = &mut _out.body {
                    ExtUnitView::read_into_with(cursor, _b, _hook);
                }
            }
        }
        _out.header = header;

    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook: no read of this view reaches a chain, so `_hook` is
    /// shown nothing and the read is one body whatever the hook
    /// (docs/adr/0195, docs/adr/0227).
    #[inline(always)]
    pub fn read_into_with<H: ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _out: &mut Self, _hook: &mut H) {
        Self::read_into(cursor, _out);
    }

    /// [`Self::decode_into`] with each chain entry shown to `hook`
    /// ([`Self::read_into_with`]), read where `_out` stands
    /// (docs/adr/0227); the frame's verdict is the first refusal, the hook's
    /// among them.
    pub fn decode_with<H: ExtEntryHook<'a>>(cursor: &mut SceCursor<'a>, _out: &mut Self, hook: &mut H) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into_with(cursor, _out, hook))
    }

    /// Fill `_out`, the builder form [`ExtEntryIn`] a sender fills and
    /// encodes, with what this view says: every field, each embedded body, the
    /// variant arm, and each list entry as the walk yields it, built in the
    /// destination where it will live. Fails only where the destination cannot
    /// hold it, which a destination of the same declared bounds does.
    // The name every view's method has (ADR 0049), which borrows because a
    // view is read, not consumed. Clippy leaves an exported method's name
    // alone; a crate that includes this module privately is asked to rename
    // it, and the one name is what lets a codec reach every view it holds.
    #[allow(clippy::wrong_self_convention)]
    pub fn into_builder<D>(&self, _out: &mut ExtEntryIn<::sce_forge_runtime::codec::Lent<'a, D>>) -> Result<(), CodecError> where D: ExtEntryLentStorage {
        _out.header = self.header;
        match &self.body {
            ExtEntryViewVariant::CodecZenohExtUnit(_b) => {
                _out.body = ExtEntryVariantIn::CodecZenohExtUnit(Default::default());
                if let ExtEntryVariantIn::CodecZenohExtUnit(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            ExtEntryViewVariant::CodecZenohExtZint(_b) => {
                _out.body = ExtEntryVariantIn::CodecZenohExtZint(Default::default());
                if let ExtEntryVariantIn::CodecZenohExtZint(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            ExtEntryViewVariant::CodecZenohExtZbuf(_b) => {
                _out.body = ExtEntryVariantIn::CodecZenohExtZbuf(Default::default());
                if let ExtEntryVariantIn::CodecZenohExtZbuf(_o) = &mut _out.body {
                    _b.into_builder(_o)?;
                }
            }
            ExtEntryViewVariant::Default { tag, body } => {
                _out.body = ExtEntryVariantIn::Default {
                    tag: *tag,
                    body: Default::default(),
                };
                if let ExtEntryVariantIn::Default { body: _o, .. } = &mut _out.body {
                    body.into_builder(_o)?;
                }
            }
        }
        Ok(())
    }


    /// Encode what this view says into the caller-owned sink: the bytes
    /// [`ExtEntryIn::encode`] writes for the value [`Self::into_builder`]
    /// fills, written straight from the view, walking each list, without the
    /// builder. It writes the canonical wire, not the frame the view was decoded
    /// from, so a frame `decode` accepted in a form that is not canonical is
    /// not passed on as it came.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), S::Error> {
        ExtEntryWire::encode_form(self, w)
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

    pub fn ext_id(&self) -> u8 {
        self.header & 0x0F
    }

    pub fn m(&self) -> bool {
        (self.header & 0x10) != 0
    }

    pub fn enc(&self) -> u8 {
        (self.header >> 5) & 0x03
    }

    pub fn z(&self) -> bool {
        (self.header & 0x80) != 0
    }

}

#[allow(dead_code)]
impl<'a> ExtEntryView<'a> {
    /// The body of the arm of the tag 0x0.
    const LAYOUT_ARM_0: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 0, at: ::core::mem::align_of::<ExtEntryViewVariant<'a>>(), table: <super::ext_unit::ExtUnitView as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x1.
    const LAYOUT_ARM_1: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 1, at: ::core::mem::align_of::<ExtEntryViewVariant<'a>>(), table: <super::ext_zint::ExtZintView as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the arm of the tag 0x2.
    const LAYOUT_ARM_2: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 2, at: ::core::mem::align_of::<ExtEntryViewVariant<'a>>(), table: <super::ext_zbuf::ExtZbufView<'a> as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The body of the default arm.
    const LAYOUT_ARM_DEFAULT: ::sce_forge_runtime::table::ArmBody = ::sce_forge_runtime::table::ArmBody::Built(::sce_forge_runtime::table::BuiltArm { discriminant: 3, at: ::core::mem::align_of::<ExtEntryViewVariant<'a>>() + ::core::mem::size_of::<ExtEntryUnknownTag>().next_multiple_of(::core::mem::align_of::<super::ext_unit::ExtUnitView>()), table: <super::ext_unit::ExtUnitView as ::sce_forge_runtime::table::TableType>::TABLE, inputs: &[] });

    /// The known arms of the variant, by ascending tag.
    const LAYOUT_ARM_ROWS: &'static [::sce_forge_runtime::table::ArmRow] = &[::sce_forge_runtime::table::ArmRow { tag: 0, body: Self::LAYOUT_ARM_0 }, ::sce_forge_runtime::table::ArmRow { tag: 1, body: Self::LAYOUT_ARM_1 }, ::sce_forge_runtime::table::ArmRow { tag: 2, body: Self::LAYOUT_ARM_2 }];

    /// The arms of the variant as rows (docs/adr/0180, D4): the enum's
    /// layout, its known arms, what a tag none of them names is read as and
    /// the arm a value made by default holds.
    const LAYOUT_ARMS: &'static ::sce_forge_runtime::table::VariantRows = &::sce_forge_runtime::table::VariantRows::new(
        ::core::mem::size_of::<ExtEntryViewVariant<'a>>(),
        ::core::mem::align_of::<ExtEntryViewVariant<'a>>(),
        Self::LAYOUT_ARM_ROWS,
        ::sce_forge_runtime::table::Otherwise::Kept { tag_at: ::core::mem::align_of::<ExtEntryViewVariant<'a>>(), tag_bytes: ::core::mem::size_of::<ExtEntryUnknownTag>() as u8, body: Self::LAYOUT_ARM_DEFAULT },
        Some(0),
    );

    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, header), ::sce_forge_runtime::table::Form::Fixed { bytes: 1, order: ::sce_forge_runtime::table::Order::Big, signed: false, into: Some(<u8 as ::sce_forge_runtime::table::StatedScalar>::SCALAR) }).keeping(0).deriving(&[::sce_forge_runtime::table::Derivation { shift: 5, width: 2, from: ::sce_forge_runtime::table::DerivedFrom::Tag(1) }]),
        ::sce_forge_runtime::table::CodecRow::new(::core::mem::offset_of!(Self, body), ::sce_forge_runtime::table::Form::Variant { tag: ::sce_forge_runtime::table::Bits { from: ::sce_forge_runtime::table::Source::Row(0), shift: 5, mask: 0x3 }, arms: Self::LAYOUT_ARMS }),
    ];
}

impl<'a> ::sce_forge_runtime::__private::Sealed for ExtEntryView<'a> {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl<'a> ::sce_forge_runtime::table::TableType for ExtEntryView<'a> {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        ::sce_forge_runtime::table::place_is::<Self, u8>(|v| &v.header);
        ::sce_forge_runtime::table::place_is::<Self, ExtEntryViewVariant<'a>>(|v| &v.body);
        let _: fn(&Self) = |v| {
            let Self { header: _, body: _ } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "ext_entry",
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
unsafe impl<'a> ::sce_forge_runtime::table::TableLayout<'a> for ExtEntryView<'a> {}


// ── Owned projection (storage-parameterised native form) ─────────────
// `ExtEntry<'a>` above is a zero-copy view borrowing the decode
// buffer. Consumers that persist a decoded value beyond the buffer's
// lifetime — including the self-contained bounded-collection that stores
// elements by value — call `.try_into_owned()` for this lifetime-free
// `ExtEntryOwned`. The rkyv-style Archived(borrowed) ↔ native
// (owned) split, both generated from the one SCXML source (SSOT).
//
// The owned form is parameterised by a storage profile rather than fixed at
// build-configuration time: `ExtEntryOwned<Heap>` holds growable
// containers with the declared capacities advisory, `ExtEntryOwned<Inline>`
// holds every field inline at its declared capacity and never allocates, and
// both exist in the same binary. `ExtEntryOwned` alone is the build's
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
// `let v: ExtEntryOwned = ExtEntryOwned { .. };`
// — because the fields reach the profile through its associated container
// types, which cannot be run backwards to recover the profile from a value.
// Naming it once is also what lets each field's container infer, so no call
// site repeats a capacity. A capacity is not in this file at all except as
// what `Inline` holds: a deployment answers for the same tags from its own.

#[allow(dead_code)]
impl<'a, D> ExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: ExtEntryLentStorage {
    /// Deep-copy this borrowed variant body into its owned mirror at the
    /// given storage profile. Fallible because a borrowed arm body's own
    /// projection re-checks its declared capacities (the same bounds decode
    /// enforces) — on the growable profile no check can fire.
    pub fn try_into_owned_in<S: ExtEntryFrom<'a>>(self) -> Result<ExtEntryOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohExtUnit(_b) => ExtEntryOwnedVariant::CodecZenohExtUnit(_b),
            Self::CodecZenohExtZint(_b) => ExtEntryOwnedVariant::CodecZenohExtZint(_b),
            Self::CodecZenohExtZbuf(_b) => ExtEntryOwnedVariant::CodecZenohExtZbuf(_b.try_into_owned_in::<S>()?),
            Self::Default { tag, body } => ExtEntryOwnedVariant::Default { tag, body },
        })
    }

    /// The same projection at the build's default storage profile.
    pub fn try_into_owned(self) -> Result<ExtEntryOwnedVariant, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: ExtEntryStorage> ExtEntryOwnedVariant<S> {
    /// Re-borrow this owned variant body back into its borrowed mirror —
    /// the inverse of the projection above. Reuses the borrowed view's
    /// single `encode`; the owned form deliberately carries no encode of
    /// its own.
    pub fn as_borrowed(&self) -> ExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'_, S>> {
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
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut ExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        match self {
            ExtEntryOwnedVariant::CodecZenohExtUnit(_b) => {
                *_out = ExtEntryVariantIn::CodecZenohExtUnit(Default::default());
                if let ExtEntryVariantIn::CodecZenohExtUnit(_o) = _out {
                    *_o = _b.clone();
                }
            }
            ExtEntryOwnedVariant::CodecZenohExtZint(_b) => {
                *_out = ExtEntryVariantIn::CodecZenohExtZint(Default::default());
                if let ExtEntryVariantIn::CodecZenohExtZint(_o) = _out {
                    *_o = _b.clone();
                }
            }
            ExtEntryOwnedVariant::CodecZenohExtZbuf(_b) => {
                *_out = ExtEntryVariantIn::CodecZenohExtZbuf(Default::default());
                if let ExtEntryVariantIn::CodecZenohExtZbuf(_o) = _out {
                    _b.as_borrowed_into(_o);
                }
            }
            ExtEntryOwnedVariant::Default { tag, body } => {
                *_out = ExtEntryVariantIn::Default { tag: *tag, body: Default::default() };
                if let ExtEntryVariantIn::Default { body: _o, .. } = _out {
                    *_o = body.clone();
                }
            }
        }
        
    }
}

// The lent value at any profile `D` that holds its lists: what a decode of a
// frame gives where bytes and text borrow it, `ExtEntry<'a>` being it
// at `Inline` (docs/adr/0077 §7).
#[allow(dead_code)]
impl<'a, D> ExtEntryIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: ExtEntryLentStorage {
    /// Deep-copy this borrowed zero-copy view into an owned, lifetime-free
    /// [`ExtEntryOwned`] held in the given storage profile. Call at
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
    pub fn try_into_owned_in<S: ExtEntryFrom<'a>>(self) -> Result<ExtEntryOwned<S>, CodecError> {
        Ok(ExtEntryOwned {
            header: self.header,
            body: self.body.try_into_owned_in::<S>()?,
        })
    }

    /// The same projection at the build's default storage profile — growable
    /// where an allocator exists, inline on the heap-free tier.
    pub fn try_into_owned(self) -> Result<ExtEntryOwned, CodecError> {
        self.try_into_owned_in()
    }
}

#[allow(dead_code)]
impl<S: ExtEntryStorage> ExtEntryOwned<S> {
    /// Re-borrow this owned value back into the zero-copy borrowed view —
    /// the inverse of `try_into_owned_in`. `encode` lives only on the
    /// borrowed view (the owned form is read-only), so an owned consumer
    /// reaches it via `as_borrowed` then `encode` / `encode_to_vec`.
    /// Each field is projected by reference — a cheap re-borrow, not a copy.
    pub fn as_borrowed(&self) -> ExtEntryIn<::sce_forge_runtime::codec::Lent<'_, S>> {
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
    pub fn as_borrowed_into<'o>(&'o self, _out: &mut ExtEntryIn<::sce_forge_runtime::codec::Lent<'o, S>>) {
        _out.header = self.header;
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
    pub fn transcode_in<D: for<'x> ExtEntryFrom<'x>>(&self) -> Result<ExtEntryOwned<D>, CodecError> {
        self.as_borrowed().try_into_owned_in::<D>()
    }
}

/// What the origin projection of `ExtEntry` asks of a storage profile
/// beside ExtEntryStorage: that it is an origin profile, and
/// that each byte string and text of `ExtEntry` and of the codecs it
/// holds is built from the origin by the container the profile holds it in.
#[allow(dead_code)]
pub trait ExtEntryOrigin: ExtEntryStorage + ::sce_forge_runtime::codec::OriginStorage + super::ext_zbuf::ExtZbufOrigin {}

impl<S: ExtEntryStorage + ::sce_forge_runtime::codec::OriginStorage + super::ext_zbuf::ExtZbufOrigin> ExtEntryOrigin for S {}

#[allow(dead_code)]
impl<'a, D> ExtEntryVariantIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: ExtEntryLentStorage {
    /// The projection above, with the profile's byte and text containers made
    /// from `origin` — what the decoded bytes were taken from.
    pub fn try_into_owned_in_origin<S: ExtEntryOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<ExtEntryOwnedVariant<S>, CodecError> {
        Ok(match self {
            Self::CodecZenohExtUnit(_b) => ExtEntryOwnedVariant::CodecZenohExtUnit(_b),
            Self::CodecZenohExtZint(_b) => ExtEntryOwnedVariant::CodecZenohExtZint(_b),
            Self::CodecZenohExtZbuf(_b) => ExtEntryOwnedVariant::CodecZenohExtZbuf(_b.try_into_owned_in_origin::<S>(origin)?),
            Self::Default { tag, body } => ExtEntryOwnedVariant::Default { tag, body },
        })
    }
}

#[allow(dead_code)]
impl<'a, D> ExtEntryIn<::sce_forge_runtime::codec::Lent<'a, D>> where D: ExtEntryLentStorage {
    /// Project this borrowed view into an owned [`ExtEntryOwned`]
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
    pub fn try_into_owned_in_origin<S: ExtEntryOrigin>(self, origin: &<S as ::sce_forge_runtime::codec::OriginStorage>::Origin) -> Result<ExtEntryOwned<S>, CodecError> {
        Ok(ExtEntryOwned {
            header: self.header,
            body: self.body.try_into_owned_in_origin::<S>(origin)?,
        })
    }
}