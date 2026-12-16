// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Do not edit — regenerate from the source SCXML files.
//
// The bodies the codecs of the set read or write alike, each printed once
// (docs/adr/0225, D6). A crate that compiles the set's codecs compiles this
// module beside them, under no feature of a codec's: each codec names its
// items as `super::shared_bodies::<item>`. The codecs an item reads or writes
// are compiled wherever this module is.
use sce_forge_runtime::codec::{CodecError, SceReader, SceSink};
use sce_forge_runtime::codec::{Bounded, ListView};
use super::wireexpr::WireexprView;

/// What the one read of the views of a set whose fields, imports and reads are
/// alike reads (docs/adr/0225, D4 and D6): each field of the frame, and each
/// entry kept of its chains, at the type each of those views holds it.
#[doc(hidden)]
#[allow(dead_code)]
pub(super) struct ShapedView7C8B6CB099F35E2B<'a> {
    pub(super) header: u8,
    pub(super) extensions: ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>,
}

#[allow(dead_code)]
impl<'a> ShapedView7C8B6CB099F35E2B<'a> {
    /// The read of every view of the shape: each chain's entries shown to
    /// `_hook` at the site the calling view hands it, so the hook is shown each
    /// entry at the codec it read it for. Out of line, as a body read from two
    /// sites or more is (docs/adr/0137).
    #[inline(never)]
    pub(super) fn read_with<H: ::sce_forge_runtime::codec::ChainHook<'a, super::ext_entry::ExtEntryView<'a>> + super::ext_entry::ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _site_extensions: ::sce_forge_runtime::codec::ChainSite, _hook: &mut H) -> Self {
        // Streaming decode (SSOT selection: `needs_streaming`).
        // The positional `raw[byte_off]` path is valid only when every
        // field's absolute offset is fixed at codegen time; this branch
        // handles every codec where it is not — present-if-gated fields
        // (runtime presence), VLE / repeat / TLV-chain / embed fields
        // (runtime width), string fields (UTF-8 decode), and a fixed field
        // after a variable-length payload (offset depends on the payload
        // length). Each field reads its own bytes from the reader and
        // consumes exactly what it read. Per-field `is_repeat` /
        // `is_tlv_chain` / `is_embed` route to their dedicated helpers;
        // every other field flows through `present_if_decode_stmt`, whose
        // non-gated arm covers plain fixed / tail / length-ref / VLE reads.
        let header = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryWalk, _, _, 0>(cursor, &super::ext_entry::CHAIN_SCAN_0C22E35667DEEFA5, _site_extensions, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, None);
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
        Self {
            header,
            extensions: extensions.into(),
        }

    }
}
/// What the one read of the views of a set whose fields, imports and reads are
/// alike reads (docs/adr/0225, D4 and D6): each field of the frame, and each
/// entry kept of its chains, at the type each of those views holds it.
#[doc(hidden)]
#[allow(dead_code)]
pub(super) struct ShapedViewB22B2DDD9A1778F5<'a> {
    pub(super) header: u8,
    pub(super) id: u64,
    pub(super) extensions: ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>,
}

#[allow(dead_code)]
impl<'a> ShapedViewB22B2DDD9A1778F5<'a> {
    /// The read of every view of the shape: each chain's entries shown to
    /// `_hook` at the site the calling view hands it, so the hook is shown each
    /// entry at the codec it read it for. Out of line, as a body read from two
    /// sites or more is (docs/adr/0137).
    #[inline(never)]
    pub(super) fn read_with<H: ::sce_forge_runtime::codec::ChainHook<'a, super::ext_entry::ExtEntryView<'a>> + super::ext_entry::ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _site_extensions: ::sce_forge_runtime::codec::ChainSite, _hook: &mut H) -> Self {
        // Streaming decode (SSOT selection: `needs_streaming`).
        // The positional `raw[byte_off]` path is valid only when every
        // field's absolute offset is fixed at codegen time; this branch
        // handles every codec where it is not — present-if-gated fields
        // (runtime presence), VLE / repeat / TLV-chain / embed fields
        // (runtime width), string fields (UTF-8 decode), and a fixed field
        // after a variable-length payload (offset depends on the payload
        // length). Each field reads its own bytes from the reader and
        // consumes exactly what it read. Per-field `is_repeat` /
        // `is_tlv_chain` / `is_embed` route to their dedicated helpers;
        // every other field flows through `present_if_decode_stmt`, whose
        // non-gated arm covers plain fixed / tail / length-ref / VLE reads.
        let header = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let id = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryWalk, _, _, 0>(cursor, &super::ext_entry::CHAIN_SCAN_0C22E35667DEEFA5, _site_extensions, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, None);
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
        Self {
            header,
            id,
            extensions: extensions.into(),
        }

    }
}
/// What the one read of the views of a set whose fields, imports and reads are
/// alike reads (docs/adr/0225, D4 and D6): each field of the frame, and each
/// entry kept of its chains, at the type each of those views holds it.
#[doc(hidden)]
#[allow(dead_code)]
pub(super) struct ShapedViewCAEC84141E7EC782<'a> {
    pub(super) header: u8,
    pub(super) id: u64,
    pub(super) keyexpr: WireexprView<'a>,
    pub(super) extensions: ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>,
}

#[allow(dead_code)]
impl<'a> ShapedViewCAEC84141E7EC782<'a> {
    /// The read of every view of the shape: each chain's entries shown to
    /// `_hook` at the site the calling view hands it, so the hook is shown each
    /// entry at the codec it read it for. Out of line, as a body read from two
    /// sites or more is (docs/adr/0137).
    #[inline(never)]
    pub(super) fn read_with<H: ::sce_forge_runtime::codec::ChainHook<'a, super::ext_entry::ExtEntryView<'a>> + super::wireexpr::WireexprHook<'a> + super::ext_entry::ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _site_extensions: ::sce_forge_runtime::codec::ChainSite, _hook: &mut H) -> Self {
        // Streaming decode (SSOT selection: `needs_streaming`).
        // The positional `raw[byte_off]` path is valid only when every
        // field's absolute offset is fixed at codegen time; this branch
        // handles every codec where it is not — present-if-gated fields
        // (runtime presence), VLE / repeat / TLV-chain / embed fields
        // (runtime width), string fields (UTF-8 decode), and a fixed field
        // after a variable-length payload (offset depends on the payload
        // length). Each field reads its own bytes from the reader and
        // consumes exactly what it read. Per-field `is_repeat` /
        // `is_tlv_chain` / `is_embed` route to their dedicated helpers;
        // every other field flows through `present_if_decode_stmt`, whose
        // non-gated arm covers plain fixed / tail / length-ref / VLE reads.
        let header = {
            let raw = [::sce_forge_runtime::cold::read_u8(cursor)];
            raw[0]
        };
        let id = ::sce_forge_runtime::cold::read_vle_u64(cursor);
        #[allow(clippy::needless_late_init)]
        let keyexpr: WireexprView<'a>;
        keyexpr = WireexprView::read_with(cursor, (header >> 5) & 0x1, (header >> 6) & 0x1, _hook);
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let ::sce_forge_runtime::codec::ChainScanned { count: _count, .. } = ::sce_forge_runtime::codec::walk_chain_with::<super::ext_entry::ExtEntryWalk, _, _, 0>(cursor, &super::ext_entry::CHAIN_SCAN_0C22E35667DEEFA5, _site_extensions, _hook, ::sce_forge_runtime::codec::ChainScan { args: [] }, None);
            extensions = cursor.settle(Bounded::new(ListView::new(_rest, _count, [])).ok_or(CodecError::TooManyElements).map(Some));
        } else {
            extensions = None;
        }
        Self {
            header,
            id,
            keyexpr,
            extensions: extensions.into(),
        }

    }
}
/// The writes before the body of the arm a value holds of every codec of
/// the set whose head is alike but for the names of its fields, its arms
/// and the defaults of its flags, over the fields they read, each handed
/// in as its value returned it: one body for them all (docs/adr/0225, D5
/// and D6), out of line as a body written from two sites or more is
/// (docs/adr/0126).
#[allow(dead_code)]
#[inline(never)]
pub(super) fn write_shaped_702ae09c20969c35<K: SceSink>(_s0: u8, _s1: u32, _s2: &impl super::wireexpr::WireexprForm, _s3: Option<::sce_forge_runtime::codec::BoundedIter<impl ExactSizeIterator<Item = impl super::ext_entry::ExtEntryForm> + Clone, { usize::MAX }, 1>>, w: &mut K) -> Result<(), K::Error> {
    let _k_extensions: usize = _s3.clone().map_or(0, |_l| _l.len());
    let _n_d_header_n_0: usize = usize::from(super::wireexpr::WireexprWire::input_n(_s2));
    let _d_header_m: u8 = match super::wireexpr::WireexprForm::body(_s2) { super::wireexpr::WireexprVariantForm::WireexprNonlocal(_) => 0, super::wireexpr::WireexprVariantForm::WireexprLocal(_) => 1 };
    let _p_header_z_0: bool = _s3.clone().is_some();
    let _v_header_n: u8 = _n_d_header_n_0 as u8;
    let _c_header: u8 = (((((_s0 & !0x20) | (_v_header_n << 5)) & !0x40) | (_d_header_m << 6)) & !0x80) | (u8::from(_p_header_z_0) << 7);
    ::sce_forge_runtime::cold::put_u8(w, _c_header)?;
    ::sce_forge_runtime::cold::put_vle(w, u64::from(_s1), 32)?;
    super::wireexpr::WireexprForm::write_form(_s2, w)?;
    if let Some(_v) = _s3.clone() {
        for (_i, _e) in _v.enumerate() {
            super::ext_entry::ExtEntryForm::write_form_in(&_e, w, &super::ext_entry::ExtEntryOverrides::header_z(_i + 1 < _k_extensions))?;
        }
    }
    Ok(())
}