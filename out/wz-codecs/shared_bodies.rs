// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec")
// Do not edit — regenerate from the source SCXML files.
//
// The bodies the codecs of the set read or write alike, each printed once
// (docs/adr/0225, D6). A crate that compiles the set's codecs compiles this
// module beside them, under no feature of a codec's: each codec names its
// items as `super::shared_bodies::<item>`. The codecs an item reads or writes
// are compiled wherever this module is.

/// The read of the body of an entry of the identity 0x42 the chains that share `CHAIN_ADMIT_A85E52E045513ADA`
/// knows, by `timestamp_ext` (docs/adr/0199, D4).
#[allow(dead_code)]
fn read_chain_admit_a85e52e045513ada_body_0x42(reader: &mut ::sce_forge_runtime::codec::SceReader<'_>) {
    let _ = super::timestamp_ext::TimestampExtView::read(reader);
}

/// What the chains of the set that share `CHAIN_ADMIT_A85E52E045513ADA` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_A85E52E045513ADA: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x42, read: read_chain_admit_a85e52e045513ada_body_0x42 }]);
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
/// The read of the body of an entry of the identity 0x42 the chains that share `CHAIN_ADMIT_BA8E39C7440D5CB5`
/// knows, by `timestamp_ext` (docs/adr/0199, D4).
#[allow(dead_code)]
fn read_chain_admit_ba8e39c7440d5cb5_body_0x42(reader: &mut ::sce_forge_runtime::codec::SceReader<'_>) {
    let _ = super::timestamp_ext::TimestampExtView::read(reader);
}

/// What the chains of the set that share `CHAIN_ADMIT_BA8E39C7440D5CB5` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_BA8E39C7440D5CB5: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x42, read: read_chain_admit_ba8e39c7440d5cb5_body_0x42 }]);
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
/// The read of the body of an entry of the identity 0x5f the chains that share `CHAIN_ADMIT_BFAD0C062E3EAAC2`
/// knows, by `wire_expr_ext` (docs/adr/0199, D4).
#[allow(dead_code)]
fn read_chain_admit_bfad0c062e3eaac2_body_0x5f(reader: &mut ::sce_forge_runtime::codec::SceReader<'_>) {
    let _ = super::wire_expr_ext::WireExprExtView::read(reader);
}

/// What the chains of the set that share `CHAIN_ADMIT_BFAD0C062E3EAAC2` add to the identities
/// they know (docs/adr/0199, D2 and D4), which it is ruled by.
#[allow(dead_code)]
const CHAIN_RULES_BFAD0C062E3EAAC2: &::sce_forge_runtime::codec::ChainRules = &::sce_forge_runtime::codec::ChainRules::new()    .reserving(::sce_forge_runtime::codec::Span::range(5, 2), 0x3)    .reading(1, &[::sce_forge_runtime::codec::KnownBody { id: 0x5f, read: read_chain_admit_bfad0c062e3eaac2_body_0x5f }]);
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
