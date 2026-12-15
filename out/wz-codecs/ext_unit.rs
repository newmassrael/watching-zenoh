// SCE-MAP: ext_unit:21 :: _forge_body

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


// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec). The kind-agnostic conformance harness only references a
// subset of fixtures, so unused-but-pub fields/methods would otherwise
// trigger dead_code on every codec build.
#[allow(dead_code)]
#[repr(C)]
#[derive(Default, Debug, Clone, PartialEq)]
pub struct ExtUnit {
}

#[allow(dead_code)]
impl ExtUnit {
    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
    ];
}

impl ::sce_forge_runtime::__private::Sealed for ExtUnit {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl ::sce_forge_runtime::table::TableType for ExtUnit {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        let _: fn(&Self) = |v| {
            let Self {  } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "ext_unit",
                form: ::sce_forge_runtime::table::TableForm::Owned { profile: "" },
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}

// SAFETY: the value holds no byte string, text or list, here or in a codec it
// holds, so its table writes no place as lent.
unsafe impl<'f> ::sce_forge_runtime::table::TableLayout<'f> for ExtUnit {}


#[allow(dead_code)]
impl ExtUnit {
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
    pub fn decode(cursor: &mut SceCursor<'_>) -> Result<Self, CodecError> {
        cursor.read_frame(Self::read)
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
    pub fn decode_into(cursor: &mut SceCursor<'_>, _out: &mut Self) -> Result<(), CodecError> {
        cursor.read_frame(|cursor| Self::read_into(cursor, _out))
    }

    /// Read the frame through `cursor`, the frame's reader, as a value built
    /// once from its fields: every read total, each refusal recorded in the
    /// reader and the first of them the frame's verdict, which the reader says
    /// once the frame is read (docs/adr/0128). A codec that embeds or
    /// dispatches to this one reads it through this one function, out of line
    /// where the set reads it from two sites or more so that no site holds a
    /// copy (docs/adr/0136, docs/adr/0137).
    /// A body on the build's hot path reads the same body by
    /// [`Self::read_inline`], held in place (docs/adr/0140).
    #[inline(never)]
    pub fn read(cursor: &mut SceReader<'_>) -> Self {
        // RFC §synth-5-B empty body — nothing to read; the surrounding
        // header byte (and the wire-protocol layer that demuxes it)
        // already proved this codec was selected, so return the
        // envelope without touching the reader.
        let _ = cursor;
        Self {}
    }

    /// [`Self::read`] held in place where it is called: the same body, which
    /// each site on the build's hot path holds, reading each body it holds by
    /// its form held in place (docs/adr/0140).
    #[inline(always)]
    pub fn read_inline(cursor: &mut SceReader<'_>) -> Self {
        // RFC §synth-5-B empty body — nothing to read; the surrounding
        // header byte (and the wire-protocol layer that demuxes it)
        // already proved this codec was selected, so return the
        // envelope without touching the reader.
        let _ = cursor;
        Self {}
    }

    /// [`Self::read`] into a destination the caller owns, so a codec that
    /// embeds or dispatches to this one reads it where it will live.
    pub fn read_into(cursor: &mut SceReader<'_>, _out: &mut Self) {
        *_out = Self::read(cursor);
    }

    /// [`Self::read_inline`] into a destination the caller owns, so a codec that
    /// embeds or dispatches to this one reads it where it will live.
    #[inline(always)]
    pub fn read_into_inline(cursor: &mut SceReader<'_>, _out: &mut Self) {
        *_out = Self::read_inline(cursor);
    }

    /// [`Self::read`], under the name every view reads with a chain hook
    /// (docs/adr/0130): `ExtUnit` is its own view and holds no chain,
    /// so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_with<H>(cursor: &mut SceReader<'_>, _hook: &mut H) -> Self {
        Self::read(cursor)
    }

    /// [`Self::read_inline`], under the name every view reads with a chain hook
    /// (docs/adr/0130): `ExtUnit` is its own view and holds no chain,
    /// so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_with_inline<H>(cursor: &mut SceReader<'_>, _hook: &mut H) -> Self {
        Self::read_inline(cursor)
    }

    /// [`Self::read_into`], under the name every view reads into its place
    /// with a chain hook (docs/adr/0227): `ExtUnit` is its own view
    /// and holds no chain, so `_hook` is shown nothing and may be any hook.
    #[inline(always)]
    pub fn read_into_with<H>(cursor: &mut SceReader<'_>, _out: &mut Self, _hook: &mut H) {
        Self::read_into(cursor, _out);
    }

    /// The largest frame of this codec: no value encodes to more bytes.
    /// What `encode_to_vec` reserves, and the size of a caller-owned
    /// `SliceSink` that holds every frame.
    pub const MAX_ENCODED_BYTES: usize = 0;

    /// Encode `self` into the caller-owned sink. Every value has a frame
    /// (docs/adr/0065), so the only error is the sink's own:
    /// `CodecError::BufferOverflow` from a bounded sink when the destination
    /// has insufficient remaining capacity, and none from a sink that cannot
    /// refuse (`VecSink`, `CountSink`).
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ExtUnitWire::encode_form(self, w)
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
        pub fn encode_to_vec(&self) -> Vec<u8> {
            let mut _sce_v: Vec<u8> = Vec::with_capacity(Self::MAX_ENCODED_BYTES);
            let Ok(()) = self.encode(&mut VecSink::new(&mut _sce_v));
            _sce_v
        }
    }
}

// ── Form (docs/adr/0180, D5) ─────────────────────────────────────────
/// The forms of `ExtUnit` its printed body writes, each read through these
/// accessors and written by the form the build gives the codec. A length,
/// a count or the flag a gated field is announced by is not among them;
/// the encode computes those from what is.
/// Sealed: the codec's own unit alone implements it, for its value, its view
/// and its parts, so no writer is generic over a consumer's type; a
/// consumer's value reaches the encode through [`ExtUnitSource`], by filling the
/// parts ([`ExtUnitParts::of`]).
#[doc(hidden)]
pub trait ExtUnitForm: ::sce_forge_runtime::__private::Form {

    /// Write the value into `w` by the form the build gives the codec: its
    /// printed body, or its table. A parent writes a value it holds
    /// through this, whatever form the value is in.
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error>;

    /// The value read into the parts ([`ExtUnitParts`]), handed to `then`: the
    /// one form the printed body of a codec that lowers its values writes
    /// (docs/adr/0058).
    fn lowered<R>(&self, then: impl FnOnce(&ExtUnitParts) -> R) -> R;
}

impl<T: ExtUnitForm + ?Sized> ExtUnitForm for &T {
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        (**self).write_form(w)
    }
    fn lowered<R>(&self, then: impl FnOnce(&ExtUnitParts) -> R) -> R {
        (**self).lowered(then)
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `ExtUnit` says: its presented fields, each in the type
/// its parts hold it in.
/// A consumer's type implements it, and its value reaches the encode through
/// the parts it fills ([`ExtUnitParts::of`]), the one way in. A length, a count or
/// the flag a gated field is announced by is not among them; the encode
/// computes those from what is.
pub trait ExtUnitSource {
}

/// A value of `ExtUnit` held in the types a caller already has, which the
/// encode alone reads (docs/adr/0180, D5): each list a slice of its
/// entries' parts within its bound, each body its own parts in place and
/// each byte string a run of slices. A consumer's value is read into it
/// by [`Self::of`], the one way it reaches the encode.
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone)]
pub struct ExtUnitParts {
}

impl ::sce_forge_runtime::__private::Form for ExtUnitParts {}

impl ExtUnitForm for ExtUnitParts {
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ExtUnitWire::write_printed(self, w)
    }
    fn lowered<R>(&self, then: impl FnOnce(&ExtUnitParts) -> R) -> R {
        then(self)
    }
}

#[allow(dead_code)]
impl ExtUnitParts {
    /// The parts of what `src` says, each accessor of [`ExtUnitSource`] read
    /// once: the one way a consumer's value reaches the encode
    /// (docs/adr/0180, D5).
    pub fn of<S: ExtUnitSource + ?Sized>(_src: &S) -> Self {
        Self {
        }
    }

    /// Encode the parts into the caller-owned sink: the bytes the codec's
    /// `encode` writes for the value they hold, by the form the build gives
    /// the codec.
    pub fn encode<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ExtUnitWire::encode_form(self, w)
    }
}

#[allow(dead_code)]
impl ExtUnitParts {
    /// The least value of `ExtUnit`'s parts: every number zero, every
    /// element a gate decides absent, every list, byte string and text
    /// empty, each body its own least value and the arm of the variant
    /// whose body has one (docs/adr/0180, amendment of 2026-12-13). A
    /// constant, which a writer fills a place no read reads with, as a
    /// slot of a list it stages: the build decided each fact a
    /// constructor of it would check.
    pub const VACANT: Self = Self {
    };
}

impl ::sce_forge_runtime::__private::Form for ExtUnit {}

impl ExtUnitForm for ExtUnit {
    #[inline]
    fn write_form<K: SceSink>(&self, w: &mut K) -> Result<(), K::Error> {
        ExtUnitWire::write_printed(self, w)
    }
    fn lowered<R>(&self, then: impl FnOnce(&ExtUnitParts) -> R) -> R {
        then(&ExtUnitParts { })
    }
}

/// The codec `ExtUnit` itself: what writes a form of its value (its value,
/// its view or its parts, [`ExtUnitParts`]), holding no value and naming no
/// storage profile. A parent and every form write through it, so a
/// profile that cannot hold some field is never asked for here
/// (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtUnitWire;

#[allow(dead_code)]
impl ExtUnitWire {
    /// Encode the value `src` holds into the caller-owned sink: the bytes
    /// `ExtUnit::encode` writes for it. A length, a count or a gate flag is
    /// computed from what
    /// `src` holds. Every value `src` can hold has a frame, so the
    /// only error is the sink's (docs/adr/0065).
    pub fn encode_form<S: ExtUnitForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        Self::write_printed(src, w)
    }

    /// [`Self::encode_form`] without the guard a parent has already made.
    /// `src` is read once into its parts, whatever form it is in, and the
    /// wire is written from that one form (`write_parts`).
    #[doc(hidden)]
    pub fn write_printed<S: ExtUnitForm + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> {
        src.lowered(|_p| Self::write_parts(_p, w))
    }

    /// The wire of `src`, the one form every form of this codec is read
    /// into: one writer for each sink, however many forms are written.
    #[inline(never)]
    fn write_parts<K: SceSink>(src: &ExtUnitParts, w: &mut K) -> Result<(), K::Error> {
        let _ = (src, w);
        Ok(())
    }

    /// The bytes [`Self::encode_form`] writes for `src`, found without
    /// writing them: the sum of the widths of its fields, each codec it
    /// holds by its own `size_of` (docs/adr/0200).
    pub fn size_of<S: ExtUnitForm + ?Sized>(src: &S) -> usize {
        let _ = src;
        0
    }
}

impl<S: ExtUnitForm + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for ExtUnitWire {
    type Error<E> = E;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), K::Error> where CodecError: From<K::Error> {
        <S as ExtUnitForm>::write_form(src, w)
    }

    #[inline]
    fn size(src: &S) -> Result<usize, Self::Error<::core::convert::Infallible>> {
        Ok(Self::size_of(src))
    }
}

#[allow(dead_code)]
impl ExtUnitWire {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written: the encode refuses no value, so neither does
    /// this. The result writes the frame into a window of exactly that size
    /// and cannot fail.
    pub fn measure<S: ExtUnitForm + ?Sized>(src: &S) -> ::sce_forge_runtime::codec::Measured<'_, Self, S> {
        let Ok(measured) = ::sce_forge_runtime::codec::measure(src);
        measured
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: ExtUnitForm + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        <S as ExtUnitForm>::write_form(src, &mut sink)?;
        Ok(sink.position())
    }
}


#[allow(dead_code)]
impl ExtUnitParts {
    /// The rows of the value's table, one per field in wire order
    /// (docs/adr/0180, D3).
    const LAYOUT_ROWS: &'static [::sce_forge_runtime::table::CodecRow] = &[
    ];
}

impl ::sce_forge_runtime::__private::Sealed for ExtUnitParts {}

// SAFETY: each row's offset is its field's own (`offset_of!`), the place of
// each field has the type its row's form writes, which the calls below name,
// and every field is a row, which the destructure below names; the size and
// the alignment are the type's own, which `CodecTable::new` and `LAID_OUT`
// hold the table to.
unsafe impl ::sce_forge_runtime::table::TableType for ExtUnitParts {
    const TABLE: &'static ::sce_forge_runtime::table::CodecTable = {
        let _: fn(&Self) = |v| {
            let Self {  } = v;
        };
        &::sce_forge_runtime::table::CodecTable::new(
            ::sce_forge_runtime::table::TableKey {
                document: 0,
                codec: "ext_unit",
                form: ::sce_forge_runtime::table::TableForm::Parts,
            },
            ::core::mem::size_of::<Self>(),
            ::core::mem::align_of::<Self>(),
            Self::LAYOUT_ROWS,
        )
    };
}



// ── View (ADR 0049) ──────────────────────────────────────────────────
/// What a read of `ExtUnitView` asks of the hook it shows each chain entry to
/// (docs/adr/0171): a `ChainHook` of the entry of every chain the read reaches, this
/// codec's and those of every codec it reads. Every type that is all of them is one,
/// `()` among them. The view's table shows each entry it reads to the `ChainHook` of
/// the entry's type, which the trait answers (docs/adr/0180, D4).
#[allow(dead_code)]
pub trait ExtUnitHook<'f> {
    /// Whether the `ChainHook` of the type of `entry`, an entry the view's table
    /// reads, judges the entries of a chain by what it admits; `None` for an entry
    /// of a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_admits(&self, _entry: &'static ::sce_forge_runtime::table::TableKey) -> Option<bool> {
        None
    }

    /// Show `entry`, an entry of the chain `site` the view's table read, to the
    /// `ChainHook` of its type; `None` for an entry of a type no chain the read
    /// reaches holds.
    #[doc(hidden)]
    fn show_table_entry(
        &mut self,
        _site: ::sce_forge_runtime::codec::ChainSite,
        _bytes: &'f [u8],
        _entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Option<Result<(), ::sce_forge_runtime::codec::EntryRefused>> {
        None
    }

    /// The set of rules the `ChainHook` of the type of `entry` judges the entries
    /// of the chain `site` by (docs/adr/0199, D1); `None` for an entry of a type no
    /// chain the read reaches holds.
    #[doc(hidden)]
    fn table_admission(
        &self,
        _entry: &'static ::sce_forge_runtime::table::TableKey,
        _site: ::sce_forge_runtime::codec::ChainSite,
    ) -> Option<&'static ::sce_forge_runtime::codec::AdmissionSet> {
        None
    }

    /// Hand `refused`, the entry of the chain `site` its admission refused, to the
    /// `ChainHook` of the type of `entry` (docs/adr/0199, D5); false for an entry of
    /// a type no chain the read reaches holds.
    #[doc(hidden)]
    fn table_refused(
        &mut self,
        _entry: &'static ::sce_forge_runtime::table::TableKey,
        _site: ::sce_forge_runtime::codec::ChainSite,
        _refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) -> bool {
        false
    }
}

impl<'f, H: ?Sized> ExtUnitHook<'f> for H {}

/// A `ExtUnitHook` as the hook the table of `ExtUnitView` shows each chain entry to
/// (docs/adr/0180, D4): each entry is shown to the `ChainHook` of its type, as the
/// printed read shows it, and judged by what its chain admits where that hook reads
/// as a participant.
#[allow(dead_code)]
pub struct ExtUnitTableHook<'h, H: ?Sized>(pub &'h mut H);

impl<'f, H: ?Sized + ExtUnitHook<'f>> ::sce_forge_runtime::table::TableHook<'f> for ExtUnitTableHook<'_, H> {
    fn admits(&self, entry: &'static ::sce_forge_runtime::table::TableKey) -> bool {
        <H as ExtUnitHook<'f>>::table_admits(self.0, entry).unwrap_or(true)
    }

    fn entry(
        &mut self,
        site: ::sce_forge_runtime::codec::ChainSite,
        bytes: &'f [u8],
        entry: ::sce_forge_runtime::table::ShownEntry<'_, 'f>,
    ) -> Result<(), ::sce_forge_runtime::codec::EntryRefused> {
        <H as ExtUnitHook<'f>>::show_table_entry(self.0, site, bytes, entry).unwrap_or(Ok(()))
    }

    fn admission(
        &self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
    ) -> &'static ::sce_forge_runtime::codec::AdmissionSet {
        <H as ExtUnitHook<'f>>::table_admission(self.0, entry, site)
            .unwrap_or(&::sce_forge_runtime::codec::AdmissionSet::DOCUMENT)
    }

    fn refused(
        &mut self,
        entry: &'static ::sce_forge_runtime::table::TableKey,
        site: ::sce_forge_runtime::codec::ChainSite,
        refused: ::sce_forge_runtime::codec::RefusedEntry,
    ) {
        <H as ExtUnitHook<'f>>::table_refused(self.0, entry, site, refused);
    }
}

/// How a list of `ExtUnit` reads its entries when it carries nothing from one
/// entry to the next: one walk for every such list of every codec.
#[allow(dead_code)]
pub struct ExtUnitWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for ExtUnitWalk {
    type Entry<'b> = ExtUnitView;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        ExtUnitView::read_with(_r, &mut ())
    }

    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {  }
}

impl<'f, H: ExtUnitHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for ExtUnitWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        ExtUnitView::read_with(_r, _h)
    }
}

/// How the scan of a chain of `ExtUnit` in a body on the build's hot path reads
/// its entries: each by its form held in place, where the walk of its lists reads each
/// by its entry point (docs/adr/0140). No list names it as its type.
#[allow(dead_code)]
pub(super) struct ExtUnitHeldWalk;

impl ::sce_forge_runtime::codec::ListWalk<0> for ExtUnitHeldWalk {
    type Entry<'b> = ExtUnitView;

    #[inline(always)]
    fn read<'b>(_r: &mut SceReader<'b>, _a: &[u8; 0]) -> Self::Entry<'b> {
        ExtUnitView::read_with_inline(_r, &mut ())
    }

    #[inline(always)]
    fn advance(_e: &Self::Entry<'_>, _s: &mut [u8; 0]) {
        <ExtUnitWalk as ::sce_forge_runtime::codec::ListWalk<0>>::advance(_e, _s)
    }
}

impl<'f, H: ExtUnitHook<'f>> ::sce_forge_runtime::codec::ListWalkWith<'f, H, 0> for ExtUnitHeldWalk {
    #[inline(always)]
    fn read_with(_r: &mut SceReader<'f>, _a: &[u8; 0], _h: &mut H) -> Self::Entry<'f> {
        ExtUnitView::read_with_inline(_r, _h)
    }
}

/// The number each carrier of `ExtUnit` holds, by its place among its
/// fields: what the scan of a chain of it reads its rule's ranges off
/// (docs/adr/0173).
impl ::sce_forge_runtime::codec::EntryCarriers for ExtUnitView {
    #[inline]
    fn carrier(&self, _field: u8) -> u64 {
        0
    }
}
// `ExtUnit` holds no bounded list, embedded body or variant, so a
// view of it would hold what it holds. Its view is the codec itself under the
// name every codec's view has, which lets a codec that embeds, lists or
// dispatches to it name `ExtUnitView` whatever kind of codec it is.
#[allow(dead_code)]
pub type ExtUnitView = ExtUnit;

#[allow(dead_code)]
impl ExtUnit {
    /// Fill `_out` with what this value says, as the view of any other codec
    /// does (`ExtUnitView` is this type, so it takes part in the same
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