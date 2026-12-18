// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Do not edit — regenerate from the source SCXML files.
//
// The bodies the codecs of the set read or write alike, each printed once
// (docs/adr/0225, D6). A crate that compiles the set's codecs compiles this
// module beside them, under no feature of a codec's: each codec names its
// items as `super::shared_bodies::<item>`. The codecs an item reads or writes
// are compiled wherever this module is.

/// What the chains of the set that share `CHAIN_ADMIT_A85E52E045513ADA` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_A85E52E045513ADA: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x42, read: ::sce_forge_runtime::codec::read_body::<super::timestamp_ext::TimestampExtWalk> }]);
/// What the chains of the set that state it alike admit of the entries they
/// read (docs/adr/0173 decision 5, docs/adr/0225 D1): the identities they know,
/// ascending, each with what a second entry of it does; the bits of the entry's
/// carrier an identity is; and the flag that marks an entry mandatory.
#[allow(dead_code)]
pub(super) static CHAIN_ADMIT_A85E52E045513ADA: ::sce_forge_runtime::codec::ChainAdmit = ::sce_forge_runtime::codec::ChainAdmit::new(
    &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x33, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last)],
    ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
    ::sce_forge_runtime::codec::Span::range(4, 1),
).ruled(CHAIN_RULES_A85E52E045513ADA);
/// What the chains of the set that share `CHAIN_ADMIT_BA8E39C7440D5CB5` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_BA8E39C7440D5CB5: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x42, read: ::sce_forge_runtime::codec::read_body::<super::timestamp_ext::TimestampExtWalk> }]);
/// What the chains of the set that state it alike admit of the entries they
/// read (docs/adr/0173 decision 5, docs/adr/0225 D1): the identities they know,
/// ascending, each with what a second entry of it does; the bits of the entry's
/// carrier an identity is; and the flag that marks an entry mandatory.
#[allow(dead_code)]
pub(super) static CHAIN_ADMIT_BA8E39C7440D5CB5: ::sce_forge_runtime::codec::ChainAdmit = ::sce_forge_runtime::codec::ChainAdmit::new(
    &[(0x21, ::sce_forge_runtime::codec::Repeat::Last), (0x42, ::sce_forge_runtime::codec::Repeat::Last)],
    ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
    ::sce_forge_runtime::codec::Span::range(4, 1),
).ruled(CHAIN_RULES_BA8E39C7440D5CB5);
/// What the chains of the set that share `CHAIN_ADMIT_BFAD0C062E3EAAC2` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_BFAD0C062E3EAAC2: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x5f, read: ::sce_forge_runtime::codec::read_body::<super::wire_expr_ext::WireExprExtWalk> }]);
/// What the chains of the set that state it alike admit of the entries they
/// read (docs/adr/0173 decision 5, docs/adr/0225 D1): the identities they know,
/// ascending, each with what a second entry of it does; the bits of the entry's
/// carrier an identity is; and the flag that marks an entry mandatory.
#[allow(dead_code)]
pub(super) static CHAIN_ADMIT_BFAD0C062E3EAAC2: ::sce_forge_runtime::codec::ChainAdmit = ::sce_forge_runtime::codec::ChainAdmit::new(
    &[(0x5f, ::sce_forge_runtime::codec::Repeat::Last)],
    ::sce_forge_runtime::codec::Span { shift: 0, mask: 0x7f },
    ::sce_forge_runtime::codec::Span::range(4, 1),
).ruled(CHAIN_RULES_BFAD0C062E3EAAC2);
/// How the chains of the set that state this rule alike are scanned
/// (docs/adr/0173, docs/adr/0225 D3): where they end, their depth, the bits of
/// the entry's carrier that end them and the place of that carrier, as data the
/// runtime's one scan reads, handed beside what each chain admits and the site
/// its entries are shown to a hook at.
#[allow(dead_code)]
pub(super) static CHAIN_SCAN_CEDD7133C16BC925: ::sce_forge_runtime::codec::ChainScanTable = ::sce_forge_runtime::codec::ChainScanTable::new(
    ::sce_forge_runtime::codec::ChainTable::new(
        ::sce_forge_runtime::codec::ChainEnd::Flag,
        None,
        ::sce_forge_runtime::codec::Span::range(7, 1),
        &[],
        0,
    ),
    0,
);