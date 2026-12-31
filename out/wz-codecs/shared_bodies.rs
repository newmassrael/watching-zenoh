// SCE-GENERATED — DO NOT EDIT
// source-hash: 6727eb4908c1739afcbdcaaa9c3411da3fffb29c054784506878aad39e2001d0
// source: decl_final.scxml
// source: decl_kexpr.scxml
// source: decl_queryable.scxml
// source: decl_subscriber.scxml
// source: decl_token.scxml
// source: declare.scxml
// source: err.scxml
// source: ext_envelope.scxml
// source: interest.scxml
// source: msg_del.scxml
// source: msg_put.scxml
// source: oam.scxml
// source: push.scxml
// source: query.scxml
// source: reply.scxml
// source: request.scxml
// source: response.scxml
// source: response_final.scxml
// source: scouting_hello.scxml
// source: scouting_scout.scxml
// source: transport_close.scxml
// source: transport_fragment_header.scxml
// source: transport_frame_header.scxml
// source: transport_init.scxml
// source: transport_join.scxml
// source: transport_keep_alive.scxml
// source: transport_oam.scxml
// source: transport_open.scxml
// source: undecl_kexpr.scxml
// source: undecl_queryable.scxml
// source: undecl_subscriber.scxml
// source: undecl_token.scxml
// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Do not edit — regenerate from the source SCXML files.
//
// The bodies the codecs of the set read or write alike, each printed once
// (docs/adr/0225, D6). A crate that compiles the set's codecs compiles this
// module beside them, under no feature of a codec's: each codec names its
// items as `super::shared_bodies::<item>`. The codecs an item reads or writes
// are compiled wherever this module is.
use sce_forge_runtime::codec::{CodecError, SceReader};
use sce_forge_runtime::codec::{Bounded, ListView};
use super::wireexpr::WireexprView;

/// The scans, the admissions and the places the rules of the chains of the set name
/// by place (docs/adr/0225, D7, fifth amendment): each value once, named by the
/// digest of its expression, so the rule of a chain's site holds the site and
/// three numbers, and a read hands its walk the rule as a value.
pub struct SetChains;

impl ::sce_forge_runtime::codec::ChainTables for SetChains {
    const SCANS: &'static [::sce_forge_runtime::codec::ChainScanTable] = &[
        ::sce_forge_runtime::codec::ChainScanTable::new(
            ::sce_forge_runtime::codec::ChainTable::new(
                ::sce_forge_runtime::codec::ChainEnd::Flag,
                None,
                ::sce_forge_runtime::codec::Span::range(7, 1),
                &[],
                1,
            ),
            0,
        ),
        ::sce_forge_runtime::codec::ChainScanTable::new(
            ::sce_forge_runtime::codec::ChainTable::new(
                ::sce_forge_runtime::codec::ChainEnd::Flag,
                None,
                ::sce_forge_runtime::codec::Span::range(7, 1),
                &[],
                0,
            ),
            0,
        ),
    ];
    const ADMITS: &'static [::sce_forge_runtime::codec::ChainAdmit] = &[
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x1, ::sce_forge_runtime::codec::Repeat::Last), (0x4, ::sce_forge_runtime::codec::Repeat::Last), (0x5, ::sce_forge_runtime::codec::Repeat::Last), (0x6, ::sce_forge_runtime::codec::Repeat::Last), (0x27, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last), (0x43, ::sce_forge_runtime::codec::Repeat::Last), (0x44, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x33, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(18, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x21, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x12, ::sce_forge_runtime::codec::Repeat::Last), (0x41, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).lacking(&[#[cfg(not(feature = "shm"))] 0x12]).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(3, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x41, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(0, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x27, ::sce_forge_runtime::codec::Repeat::Last), (0x51, ::sce_forge_runtime::codec::Repeat::Last), (0x52, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x2, ::sce_forge_runtime::codec::Repeat::Last), (0x3, ::sce_forge_runtime::codec::Repeat::Last), (0x31, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x25, ::sce_forge_runtime::codec::Repeat::Last), (0x26, ::sce_forge_runtime::codec::Repeat::Last), (0x33, ::sce_forge_runtime::codec::Repeat::Last), (0x34, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last), (0x47, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(25, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x12, ::sce_forge_runtime::codec::Repeat::Last), (0x41, ::sce_forge_runtime::codec::Repeat::Last), (0x43, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).lacking(&[#[cfg(not(feature = "shm"))] 0x12]).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(5, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x4, ::sce_forge_runtime::codec::Repeat::Last), (0x41, ::sce_forge_runtime::codec::Repeat::Last), (0x43, ::sce_forge_runtime::codec::Repeat::Last), (0x45, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(8, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last), (0x43, ::sce_forge_runtime::codec::Repeat::Last), (0x47, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(14, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x33, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last), (0x47, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(21, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x1, ::sce_forge_runtime::codec::Repeat::Last), (0x5, ::sce_forge_runtime::codec::Repeat::Last), (0x6, ::sce_forge_runtime::codec::Repeat::Last), (0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x27, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last), (0x43, ::sce_forge_runtime::codec::Repeat::Last), (0x44, ::sce_forge_runtime::codec::Repeat::Last), (0x48, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x31, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(12, 1),
        ::sce_forge_runtime::codec::ChainAdmit::new(
            &[(0x5f, ::sce_forge_runtime::codec::Repeat::Last)],
            ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
            ::sce_forge_runtime::codec::Span::range(4, 1),
        ).ruled(&::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)).reading(2, 1),
    ];
    const PLACES: &'static [u8] = &::sce_forge_runtime::codec::places_of::<31>(&[
        &Self::ADMITS[Self::ADMIT_795F7C62931A8383 as usize].kept_by_rank::<4>(&[(0x43, 0), (0x45, 1)]),
        &Self::ADMITS[Self::ADMIT_A9D604339FF1D44B as usize].kept_by_rank::<4>(&[(0x21, 0), (0x47, 1)]),
        &Self::ADMITS[Self::ADMIT_2C3CD7285DA73A80 as usize].kept_by_rank::<2>(&[(0x42, 0)]),
        &Self::ADMITS[Self::ADMIT_E7985DEEFBD9FB7E as usize].kept_by_rank::<1>(&[(0x31, 0)]),
        &Self::ADMITS[Self::ADMIT_4EB85A5500FD997A as usize].kept_by_rank::<7>(&[(0x21, 0), (0x34, 1), (0x47, 2)]),
        &Self::ADMITS[Self::ADMIT_8EF318CAB46A01D7 as usize].kept_by_rank::<4>(&[(0x21, 0), (0x47, 1)]),
        &Self::ADMITS[Self::ADMIT_6E70C7A5983F78A0 as usize].by_rank::<3>(&[(0x12, 0)]),
        &Self::ADMITS[Self::ADMIT_357F8A2C0447F00A as usize].kept_by_rank::<3>(&[(0x31, 0), (0x2, 1), (0x3, 2)]),
        &Self::ADMITS[Self::ADMIT_6E70C7A5983F78A0 as usize].kept_by_rank::<3>(&[(0x43, 0)]),
    ]);
}

#[allow(dead_code)]
impl SetChains {
    /// The place of a chain's scan in the table of scans.
    pub const SCAN_891402C943AB3983: u16 = 0;
    /// The place of a chain's scan in the table of scans.
    pub const SCAN_E66935398A102169: u16 = 1;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_0EA73542B490B784: u16 = 0;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_159E8B5BA50DC0EC: u16 = 1;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_16D9A443E592C75F: u16 = 2;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_2753347861833649: u16 = 3;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_2C3CD7285DA73A80: u16 = 4;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_34F957E5703D9809: u16 = 5;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_357F8A2C0447F00A: u16 = 6;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_4EB85A5500FD997A: u16 = 7;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_6E70C7A5983F78A0: u16 = 8;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_795F7C62931A8383: u16 = 9;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_8EF318CAB46A01D7: u16 = 10;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_A9D604339FF1D44B: u16 = 11;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_D47257F730E848A9: u16 = 12;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_D9399BE04C368C94: u16 = 13;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_E7985DEEFBD9FB7E: u16 = 14;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_FC572CA49D0140CD: u16 = 15;
    /// The place of what a chain admits in the table of admissions.
    pub const ADMIT_FDA2BA25135BC110: u16 = 16;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_14D14DE6D6CAF23C: u16 = 0;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_1D8D7EC64DC24FCF: u16 = 4;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_1EBAB019EE5ECDF6: u16 = 8;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_36CA7F5A679BF877: u16 = 10;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_5BCA5867EBC580FD: u16 = 11;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_69242841368CD4B3: u16 = 18;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_8A61D116E100AEA0: u16 = 22;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_9480111B3C2BA1E2: u16 = 25;
    /// Where a view's run of places starts in the table of places.
    pub const PLACES_F7E0AFC102D453A1: u16 = 28;
}
/// The hook of the body view of `responder_ext` of the chains of the set, read only in a
/// build with a feature: asked for in that build, and nothing in another.
#[cfg(feature = "codec-response")]
#[allow(dead_code)]
pub trait SetBodiesHook0<'f>: ::sce_forge_runtime::codec::BodyHook<'f, <super::responder_ext::ResponderExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>> { #[doc = "Whether the hook looks at the view."] const SHOWS_VIEW: bool = <Self as ::sce_forge_runtime::codec::BodyHook<'f, <super::responder_ext::ResponderExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>>::SHOWS; }

#[cfg(feature = "codec-response")]
impl<'f, H: ?Sized + ::sce_forge_runtime::codec::BodyHook<'f, <super::responder_ext::ResponderExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>> SetBodiesHook0<'f> for H {}

/// Nothing, in a build without the feature the body view of `responder_ext` of
/// the chains of the set is read in.
#[cfg(not(feature = "codec-response"))]
#[allow(dead_code)]
pub trait SetBodiesHook0<'f> { #[doc = "Whether the hook looks at the view: no build without the feature reads it."] const SHOWS_VIEW: bool = false; }

#[cfg(not(feature = "codec-response"))]
impl<'f, H: ?Sized> SetBodiesHook0<'f> for H {}

/// The hook of the body view of `source_info_ext` of the chains of the set, read only in a
/// build with a feature: asked for in that build, and nothing in another.
#[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
#[allow(dead_code)]
pub trait SetBodiesHook1<'f>: ::sce_forge_runtime::codec::BodyHook<'f, <super::source_info_ext::SourceInfoExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>> { #[doc = "Whether the hook looks at the view."] const SHOWS_VIEW: bool = <Self as ::sce_forge_runtime::codec::BodyHook<'f, <super::source_info_ext::SourceInfoExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>>::SHOWS; }

#[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
impl<'f, H: ?Sized + ::sce_forge_runtime::codec::BodyHook<'f, <super::source_info_ext::SourceInfoExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>> SetBodiesHook1<'f> for H {}

/// Nothing, in a build without the feature the body view of `source_info_ext` of
/// the chains of the set is read in.
#[cfg(not(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response")))]
#[allow(dead_code)]
pub trait SetBodiesHook1<'f> { #[doc = "Whether the hook looks at the view: no build without the feature reads it."] const SHOWS_VIEW: bool = false; }

#[cfg(not(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response")))]
impl<'f, H: ?Sized> SetBodiesHook1<'f> for H {}

/// The hook of the body view of `wire_expr_ext` of the chains of the set, read only in a
/// build with a feature: asked for in that build, and nothing in another.
#[cfg(feature = "codec-declare")]
#[allow(dead_code)]
pub trait SetBodiesHook3<'f>: ::sce_forge_runtime::codec::BodyHook<'f, <super::wire_expr_ext::WireExprExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>> { #[doc = "Whether the hook looks at the view."] const SHOWS_VIEW: bool = <Self as ::sce_forge_runtime::codec::BodyHook<'f, <super::wire_expr_ext::WireExprExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>>::SHOWS; }

#[cfg(feature = "codec-declare")]
impl<'f, H: ?Sized + ::sce_forge_runtime::codec::BodyHook<'f, <super::wire_expr_ext::WireExprExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>> SetBodiesHook3<'f> for H {}

/// Nothing, in a build without the feature the body view of `wire_expr_ext` of
/// the chains of the set is read in.
#[cfg(not(feature = "codec-declare"))]
#[allow(dead_code)]
pub trait SetBodiesHook3<'f> { #[doc = "Whether the hook looks at the view: no build without the feature reads it."] const SHOWS_VIEW: bool = false; }

#[cfg(not(feature = "codec-declare"))]
impl<'f, H: ?Sized> SetBodiesHook3<'f> for H {}

/// What a hook of the bodies of the chains of the set is asked to be (docs/adr/0225,
/// D7, amendment of 2026-12-20): a `BodyHook` of each view a body is read as.
#[allow(dead_code)]
pub trait SetBodiesHook<'f>: SetBodiesHook0<'f> + SetBodiesHook1<'f> + ::sce_forge_runtime::codec::BodyHook<'f, <super::timestamp_ext::TimestampExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>> + SetBodiesHook3<'f> {}

impl<'f, H: ?Sized + SetBodiesHook0<'f> + SetBodiesHook1<'f> + ::sce_forge_runtime::codec::BodyHook<'f, <super::timestamp_ext::TimestampExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>> + SetBodiesHook3<'f>> SetBodiesHook<'f> for H {}

/// How the bodies of the known identities of the chains of the set are read
/// (docs/adr/0199, D4; docs/adr/0225, D7, amendments of 2026-12-20 and fifth
/// amendment): each by the codec of the number its table holds for its rank
/// where its chain's admission holds, or the one the set the read is judged
/// by names for it, once, its view shown to a hook that looks at it before
/// the entry is. One type for every chain, so one walk for each entry and
/// one read of a body for each hook.
#[allow(dead_code)]
pub enum SetBodies {}

/// Where the views of the chains of the set keep the bodies they keep as
/// their views (docs/adr/0180, D6, amendment of 2026-12-25): a borrow of the
/// place of one, by the codec whose view it holds. One sum for every such
/// view, so each hands the walk of its chain a keep of one type.
#[cfg(any(feature = "codec-response", any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"), feature = "codec-declare"))]
#[allow(dead_code)]
pub enum SetBodiesKept<'n, 'f: 'n> {
    #[cfg(feature = "codec-response")]
    /// A body read by `responder_ext`.
    ResponderExt(&'n mut ::sce_forge_runtime::codec::Maybe<<super::responder_ext::ResponderExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>),
    #[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
    /// A body read by `source_info_ext`.
    SourceInfoExt(&'n mut ::sce_forge_runtime::codec::Maybe<<super::source_info_ext::SourceInfoExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>),
    #[cfg(feature = "codec-declare")]
    /// A body read by `wire_expr_ext`.
    WireExprExt(&'n mut ::sce_forge_runtime::codec::Maybe<<super::wire_expr_ext::WireExprExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>),
}

#[cfg(any(feature = "codec-response", any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"), feature = "codec-declare"))]
impl<'n, 'f: 'n> ::sce_forge_runtime::codec::KeptPlace for SetBodiesKept<'n, 'f> {
    fn leave_none(&mut self) {
        match self {
            #[cfg(feature = "codec-response")]
            Self::ResponderExt(at) => **at = ::sce_forge_runtime::codec::Maybe::none(),
            #[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
            Self::SourceInfoExt(at) => **at = ::sce_forge_runtime::codec::Maybe::none(),
            #[cfg(feature = "codec-declare")]
            Self::WireExprExt(at) => **at = ::sce_forge_runtime::codec::Maybe::none(),
        }
    }
}

impl ::sce_forge_runtime::codec::ChainBodies for SetBodies {
    const CODECS: &'static [&'static str] = &["responder_ext", "source_info_ext", "timestamp_ext", "wire_expr_ext"];
    const NUMBERS: &'static [u8] = &[1, ::sce_forge_runtime::codec::NO_PLACE, 3, ::sce_forge_runtime::codec::NO_PLACE, 1, ::sce_forge_runtime::codec::NO_PLACE, 1, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, 1, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, 2, ::sce_forge_runtime::codec::NO_PLACE, 2, 0, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, 2, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, 2, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, ::sce_forge_runtime::codec::NO_PLACE, 2, ::sce_forge_runtime::codec::NO_PLACE];
    const CHOSEN_BY_SETS: bool = false;

    #[cfg(any(feature = "codec-response", any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"), feature = "codec-declare"))]
    type Keeps<'n, 'f: 'n> = ::sce_forge_runtime::codec::KeptBodies<'n, SetBodiesKept<'n, 'f>>;
    #[cfg(not(any(feature = "codec-response", any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"), feature = "codec-declare")))]
    type Keeps<'n, 'f: 'n> = ();

    #[allow(unused_variables)]
    #[inline(always)]
    fn judge<'n, 'f: 'n>(
        number: u8,
        reader: &mut ::sce_forge_runtime::codec::SceReader<'f>,
        place: Option<&mut ::sce_forge_runtime::codec::KeptPlaceOf<'n, 'f, Self>>,
    ) -> bool {
        match number {
            #[cfg(feature = "codec-response")]
            0 => ::sce_forge_runtime::codec::judge_body_in_place::<super::responder_ext::ResponderExtWalk>(
                reader,
                match place {
                    Some(SetBodiesKept::ResponderExt(at)) => Some(&mut **at),
                    _ => None,
                },
                |reader, view| <<super::responder_ext::ResponderExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>::read_into_with(reader, view, &mut ()),
            ),
            #[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
            1 => ::sce_forge_runtime::codec::judge_body_in_place::<super::source_info_ext::SourceInfoExtWalk>(
                reader,
                match place {
                    Some(SetBodiesKept::SourceInfoExt(at)) => Some(&mut **at),
                    _ => None,
                },
                |reader, view| <<super::source_info_ext::SourceInfoExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>::read_into_with(reader, view, &mut ()),
            ),
            2 => ::sce_forge_runtime::codec::judge_known_body::<super::timestamp_ext::TimestampExtWalk>(reader),
            #[cfg(feature = "codec-declare")]
            3 => ::sce_forge_runtime::codec::judge_body_in_place::<super::wire_expr_ext::WireExprExtWalk>(
                reader,
                match place {
                    Some(SetBodiesKept::WireExprExt(at)) => Some(&mut **at),
                    _ => None,
                },
                |reader, view| <<super::wire_expr_ext::WireExprExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>::read_into_with(reader, view, &mut ()),
            ),
            _ => false,
        }
    }
}

impl<'f, H: ?Sized + SetBodiesHook<'f>> ::sce_forge_runtime::codec::ChainBodiesShown<'f, H> for SetBodies {
    const SHOWN: bool = <H as SetBodiesHook0<'f>>::SHOWS_VIEW || <H as SetBodiesHook1<'f>>::SHOWS_VIEW || <H as ::sce_forge_runtime::codec::BodyHook<'f, <super::timestamp_ext::TimestampExtWalk as ::sce_forge_runtime::codec::ListWalk<0>>::Entry<'f>>>::SHOWS || <H as SetBodiesHook3<'f>>::SHOWS_VIEW;

    #[allow(unused_variables)]
    #[inline(always)]
    fn read<'n>(
        reader: &mut ::sce_forge_runtime::codec::SceReader<'f>,
        hook: &mut H,
        entry_of: (::sce_forge_runtime::codec::ChainSite, u64),
        number: u8,
        body: &'f [u8],
        refuse_unread: bool,
        place: Option<&mut ::sce_forge_runtime::codec::KeptPlaceOf<'n, 'f, Self>>,
    ) -> Result<(), ::sce_forge_runtime::codec::RefusedFor>
    where
        'f: 'n,
    {
        match number {
            #[cfg(feature = "codec-response")]
            0 => ::sce_forge_runtime::codec::read_known_body::<super::responder_ext::ResponderExtWalk>(body, refuse_unread)
                .map(|view| {
                    ::sce_forge_runtime::codec::show_body(reader, hook, entry_of, &view, body);
                    if let Some(SetBodiesKept::ResponderExt(at)) = place {
                        at.set(view);
                    }
                }),
            #[cfg(any(feature = "codec-push", all(feature = "codec-request", feature = "request-put-del"), all(feature = "codec-request", feature = "request-query"), feature = "codec-response"))]
            1 => ::sce_forge_runtime::codec::read_known_body::<super::source_info_ext::SourceInfoExtWalk>(body, refuse_unread)
                .map(|view| {
                    ::sce_forge_runtime::codec::show_body(reader, hook, entry_of, &view, body);
                    if let Some(SetBodiesKept::SourceInfoExt(at)) = place {
                        at.set(view);
                    }
                }),
            2 => ::sce_forge_runtime::codec::read_known_body::<super::timestamp_ext::TimestampExtWalk>(body, refuse_unread)
                .map(|view| ::sce_forge_runtime::codec::show_body(reader, hook, entry_of, &view, body)),
            #[cfg(feature = "codec-declare")]
            3 => ::sce_forge_runtime::codec::read_known_body::<super::wire_expr_ext::WireExprExtWalk>(body, refuse_unread)
                .map(|view| {
                    ::sce_forge_runtime::codec::show_body(reader, hook, entry_of, &view, body);
                    if let Some(SetBodiesKept::WireExprExt(at)) = place {
                        at.set(view);
                    }
                }),
            _ => Ok(()),
        }
    }
}

/// The one read of the views of a set whose fields, imports and reads are
/// alike (docs/adr/0225, D4 and D6). It writes each field of the frame, and each
/// entry kept of its chains, into the place the view that calls it says it
/// stands at, and answers nothing (docs/adr/0225, D4, amendment of 2026-12-28).
#[doc(hidden)]
#[allow(dead_code)]
pub(super) struct ShapedView421D8187B09A64FC;

#[allow(dead_code)]
impl<'a> ShapedView421D8187B09A64FC {
    /// The read of every view of the shape: each chain walked through `_hook`
    /// by the rule of its site the calling view hands it, so the hook is shown
    /// each entry at the codec it read it for. One body in the source; whether a
    /// view's read holds it in place or calls it is the compiler's to decide at
    /// the build's optimization level (docs/adr/0225, D4, amendment of
    /// 2027-01-01).
    /// Each field is stored in the place the calling view hands, and a body the
    /// views embed read into its own by the inputs the view says
    /// (docs/adr/0225, D4, amendment of 2026-12-28).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read_into_with<H: ::sce_forge_runtime::codec::ChainHook<'a, super::ext_entry::ExtEntryView<'a>> + super::shared_bodies::SetBodiesHook<'a> + super::wireexpr::WireexprHook<'a> + super::ext_entry::ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _rule_extensions: ::sce_forge_runtime::codec::ChainSiteRule<::sce_forge_runtime::codec::AdmitsReading<super::shared_bodies::SetChains, super::shared_bodies::SetBodies>>, _place_header: &mut u8, _place_id: &mut u64, _input0_keyexpr: ::sce_forge_runtime::codec::HandedInput, _place_keyexpr: &mut WireexprView<'a>, _place_extensions: &mut ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>, _hook: &mut H) {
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
        WireexprView::read_into_with(cursor, _place_keyexpr, (header >> 5) & 0x1, _input0_keyexpr.of(u32::from(header)), _hook);
        #[allow(clippy::needless_late_init)]
        let extensions: Option<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>;
        if (header & 0x80u8) != 0 {
            let _rest = cursor.rest();
            let mut _keep: ::sce_forge_runtime::codec::Kept<'_, super::ext_entry::ExtEntryView<'_>, 0, _, _, _> = ::sce_forge_runtime::codec::Kept::new([]);
            let _count = ::sce_forge_runtime::codec::ChainHook::walk::<super::ext_entry::ExtEntryWalk, _, 0>(_hook, cursor, _rule_extensions, &mut _keep);
            extensions = cursor.require(Bounded::new(ListView::new(_rest, _count, [])), CodecError::TooManyElements);
        } else {
            extensions = None;
        }
        *_place_header = header;
        *_place_id = id;
        *_place_extensions = extensions.into();

    }
}
/// The one read of the views of a set whose fields, imports and reads are
/// alike (docs/adr/0225, D4 and D6). It writes each field of the frame, and each
/// entry kept of its chains, into the place the view that calls it says it
/// stands at, and answers nothing (docs/adr/0225, D4, amendment of 2026-12-28).
#[doc(hidden)]
#[allow(dead_code)]
pub(super) struct ShapedView86D09C4FE6D6E00F;

#[allow(dead_code)]
impl<'a> ShapedView86D09C4FE6D6E00F {
    /// The read of every view of the shape: each chain walked through `_hook`
    /// by the rule of its site the calling view hands it, so the hook is shown
    /// each entry at the codec it read it for. One body in the source; whether a
    /// view's read holds it in place or calls it is the compiler's to decide at
    /// the build's optimization level (docs/adr/0225, D4, amendment of
    /// 2027-01-01).
    /// What the views keep of a chain is each one's own: a view makes the keep
    /// of that walk over the places it keeps in, and hands it beside the rule
    /// (docs/adr/0225, D4, amendment of 2026-12-26).
    /// Each field is stored in the place the calling view hands, and a body the
    /// views embed read into its own by the inputs the view says
    /// (docs/adr/0225, D4, amendment of 2026-12-28).
    #[inline]
    pub(super) fn read_into_with<H: ::sce_forge_runtime::codec::ChainHook<'a, super::ext_entry::ExtEntryView<'a>> + super::ext_entry::ExtEntryHook<'a>, A0: ::sce_forge_runtime::codec::Admits>(cursor: &mut SceReader<'a>, _rule_extensions: ::sce_forge_runtime::codec::ChainSiteRule<A0>, _keep_extensions: &mut ::sce_forge_runtime::codec::Kept<'_, super::ext_entry::ExtEntryView<'a>, 0, (), ::sce_forge_runtime::codec::NoFirst, ::sce_forge_runtime::codec::KeepsOf<'_, 'a, A0>>, _place_header: &mut u8, _place_id: &mut u64, _place_extensions: &mut ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>, _hook: &mut H) where A0::Bodies: ::sce_forge_runtime::codec::ChainBodiesShown<'a, H> {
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
            let _count = ::sce_forge_runtime::codec::ChainHook::walk::<super::ext_entry::ExtEntryWalk, _, 0>(_hook, cursor, _rule_extensions, _keep_extensions);
            extensions = cursor.require(Bounded::new(ListView::new(_rest, _count, [])), CodecError::TooManyElements);
        } else {
            extensions = None;
        }
        *_place_header = header;
        *_place_id = id;
        *_place_extensions = extensions.into();

    }
}
/// The one read of the views of a set whose fields, imports and reads are
/// alike (docs/adr/0225, D4 and D6). It writes each field of the frame, and each
/// entry kept of its chains, into the place the view that calls it says it
/// stands at, and answers nothing (docs/adr/0225, D4, amendment of 2026-12-28).
#[doc(hidden)]
#[allow(dead_code)]
pub(super) struct ShapedViewF8E71D8E6F74AA35;

#[allow(dead_code)]
impl<'a> ShapedViewF8E71D8E6F74AA35 {
    /// The read of every view of the shape: each chain walked through `_hook`
    /// by the rule of its site the calling view hands it, so the hook is shown
    /// each entry at the codec it read it for. One body in the source; whether a
    /// view's read holds it in place or calls it is the compiler's to decide at
    /// the build's optimization level (docs/adr/0225, D4, amendment of
    /// 2027-01-01).
    /// Each field is stored in the place the calling view hands, and a body the
    /// views embed read into its own by the inputs the view says
    /// (docs/adr/0225, D4, amendment of 2026-12-28).
    #[inline]
    pub(super) fn read_into_with<H: ::sce_forge_runtime::codec::ChainHook<'a, super::ext_entry::ExtEntryView<'a>> + super::shared_bodies::SetBodiesHook<'a> + super::ext_entry::ExtEntryHook<'a>>(cursor: &mut SceReader<'a>, _rule_extensions: ::sce_forge_runtime::codec::ChainSiteRule<::sce_forge_runtime::codec::AdmitsReading<super::shared_bodies::SetChains, super::shared_bodies::SetBodies>>, _place_header: &mut u8, _place_extensions: &mut ::sce_forge_runtime::codec::Maybe<Bounded<ListView<'a, super::ext_entry::ExtEntryWalk, 0>, { usize::MAX }, 1>>, _hook: &mut H) {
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
            let mut _keep: ::sce_forge_runtime::codec::Kept<'_, super::ext_entry::ExtEntryView<'_>, 0, _, _, _> = ::sce_forge_runtime::codec::Kept::new([]);
            let _count = ::sce_forge_runtime::codec::ChainHook::walk::<super::ext_entry::ExtEntryWalk, _, 0>(_hook, cursor, _rule_extensions, &mut _keep);
            extensions = cursor.require(Bounded::new(ListView::new(_rest, _count, [])), CodecError::TooManyElements);
        } else {
            extensions = None;
        }
        *_place_header = header;
        *_place_extensions = extensions.into();

    }
}
/// The document name of the codec that declares the chain `site` and the id of
/// the chain's field, of the set; `None` for a site of none of
/// them (docs/adr/0225, D7, sixteenth amendment).
#[allow(dead_code)]
pub fn chain_site_name(
    site: ::sce_forge_runtime::codec::ChainSite,
) -> Option<(&'static str, &'static str)> {
    const NAMES: &[::sce_forge_runtime::codec::ChainSiteNames] = &[
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x2a9e2bd7),
            codec_end: 10,
            field_end: 20,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x8a6cb911),
            codec_end: 30,
            field_end: 40,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x86a9aaf0),
            codec_end: 54,
            field_end: 64,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xfbdaea89),
            codec_end: 79,
            field_end: 89,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x0dad6e22),
            codec_end: 99,
            field_end: 109,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x84c68a2e),
            codec_end: 116,
            field_end: 126,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x59d47c42),
            codec_end: 129,
            field_end: 139,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x5f9685df),
            codec_end: 151,
            field_end: 161,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xabc21183),
            codec_end: 169,
            field_end: 179,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xbabb7610),
            codec_end: 186,
            field_end: 196,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x9c08ea80),
            codec_end: 203,
            field_end: 213,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xba0c7554),
            codec_end: 216,
            field_end: 226,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x638ee908),
            codec_end: 230,
            field_end: 240,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x3514b2ec),
            codec_end: 245,
            field_end: 255,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x95b395b6),
            codec_end: 260,
            field_end: 270,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x06ca09f9),
            codec_end: 277,
            field_end: 287,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x4781c983),
            codec_end: 295,
            field_end: 305,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x412441ab),
            codec_end: 319,
            field_end: 329,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x37818e4b),
            codec_end: 343,
            field_end: 353,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x9b04f7b7),
            codec_end: 367,
            field_end: 377,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x50480396),
            codec_end: 392,
            field_end: 402,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x97fee745),
            codec_end: 427,
            field_end: 437,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xd64d92a8),
            codec_end: 459,
            field_end: 469,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xc538721a),
            codec_end: 483,
            field_end: 493,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x252f2627),
            codec_end: 507,
            field_end: 517,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x25e06e45),
            codec_end: 537,
            field_end: 547,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x707f5ed8),
            codec_end: 560,
            field_end: 570,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xd320c46b),
            codec_end: 584,
            field_end: 594,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x8f739433),
            codec_end: 606,
            field_end: 616,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x7fd4e3c2),
            codec_end: 632,
            field_end: 642,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0xb87d2ba7),
            codec_end: 659,
            field_end: 669,
        },
        ::sce_forge_runtime::codec::ChainSiteNames {
            site: ::sce_forge_runtime::codec::ChainSite::new(0x3d576d7c),
            codec_end: 681,
            field_end: 691,
        },
    ];
    ::sce_forge_runtime::codec::chain_site_text(site, "decl_finalextensionsdecl_kexprextensionsdecl_queryableextensionsdecl_subscriberextensionsdecl_tokenextensionsdeclareextensionserrextensionsext_envelopeextensionsinterestextensionsmsg_delextensionsmsg_putextensionsoamextensionspushextensionsqueryextensionsreplyextensionsrequestextensionsresponseextensionsresponse_finalextensionsscouting_helloextensionsscouting_scoutextensionstransport_closeextensionstransport_fragment_headerextensionstransport_frame_headerextensionstransport_initextensionstransport_joinextensionstransport_keep_aliveextensionstransport_oamextensionstransport_openextensionsundecl_kexprextensionsundecl_queryableextensionsundecl_subscriberextensionsundecl_tokenextensions", NAMES)
}