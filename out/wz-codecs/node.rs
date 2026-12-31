// SCE-GENERATED — DO NOT EDIT
// source-hash: 1645098c9b2da7fd0065ec2d05e6c4dca4195364bbc2ea4d415ffcc137522b2e
// source: close.scxml
// source: cobs_decode.scxml
// source: cobs_encode.scxml
// source: compressed_batch.scxml
// source: crc32.scxml
// source: decl_final.scxml
// source: decl_kexpr.scxml
// source: decl_queryable.scxml
// source: decl_subscriber.scxml
// source: decl_token.scxml
// source: declare.scxml
// source: encoding.scxml
// source: entity_global_id.scxml
// source: err.scxml
// source: ext_entry.scxml
// source: ext_envelope.scxml
// source: ext_unit.scxml
// source: ext_zbuf.scxml
// source: ext_zint.scxml
// source: fragment.scxml
// source: frame.scxml
// source: hello.scxml
// source: init_body.scxml
// source: interest.scxml
// source: interest_body.scxml
// source: join.scxml
// source: join_life.scxml
// source: keep_alive.scxml
// source: linkstate.scxml
// source: linkstate_link.scxml
// source: linkstate_list.scxml
// source: linkstate_weight.scxml
// source: locator.scxml
// source: msg_del.scxml
// source: msg_put.scxml
// source: network_message.scxml
// source: oam.scxml
// source: open_body.scxml
// source: push.scxml
// source: query.scxml
// source: query_ext_body.scxml
// source: query_ext_entry.scxml
// source: query_value.scxml
// source: query_value_zbuf.scxml
// source: reply.scxml
// source: request.scxml
// source: responder_ext.scxml
// source: response.scxml
// source: response_final.scxml
// source: scout.scxml
// source: scouting_hello.scxml
// source: scouting_scout.scxml
// source: serial_envelope.scxml
// source: source_info.scxml
// source: source_info_ext.scxml
// source: stream_envelope.scxml
// source: timestamp.scxml
// source: timestamp_ext.scxml
// source: transport_close.scxml
// source: transport_fragment_header.scxml
// source: transport_frame_header.scxml
// source: transport_init.scxml
// source: transport_join.scxml
// source: transport_keep_alive.scxml
// source: transport_message.scxml
// source: transport_oam.scxml
// source: transport_open.scxml
// source: undecl_kexpr.scxml
// source: undecl_queryable.scxml
// source: undecl_subscriber.scxml
// source: undecl_token.scxml
// source: wire_expr_ext.scxml
// source: wire_expr_ext_body.scxml
// source: wireexpr.scxml
// source: wireexpr_local.scxml
// source: wireexpr_nonlocal.scxml
// source: zbuf_slice.scxml
// SCE Forge: Auto-generated deployment `Node` from deploy/codec_node.yaml
// Do not edit — regenerate from the deploy input and the codec documents.

/// The deployment of deploy/codec_node.yaml: a storage profile whose every field of a
/// codec of its set is held inline, at the capacity the deploy input gives it
/// or at the field's bound. Past what it holds a storing decode refuses with
/// `CodecError::CapacityExceeded`, and a frame it cannot hold is still judged
/// whole first (docs/adr/0077 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node;

impl ::sce_forge_runtime::codec::Copying for Node {}

// SAFETY: the deployment's name is its path, which names it alone, and the lent
// profile over it is named by that path inside `Lent<..>` (docs/adr/0180, D2).
unsafe impl ::sce_forge_runtime::table::StatedProfile for Node {
    const NAME: &'static str = concat!(module_path!(), "::Node");
    const LENT_NAME: &'static str = concat!("::sce_forge_runtime::codec::Lent<", module_path!(), "::Node>");
}

// SAFETY: the deployment copies every byte string and text (`Copying`), so it
// lends nothing.
unsafe impl<'f> ::sce_forge_runtime::table::LendsFor<'f> for Node {}

// `compressed_batch`
impl ::sce_forge_runtime::codec::HoldsBytes<super::compressed_batch::CompressedBatchPayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<65535, ::sce_forge_runtime::portable::Inline>;
}


// `decl_final`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::decl_final::DeclFinalExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::decl_final::DeclFinalExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::decl_final::DeclFinalExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `decl_kexpr`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::decl_kexpr::DeclKexprExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::decl_kexpr::DeclKexprExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::decl_kexpr::DeclKexprExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `decl_queryable`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::decl_queryable::DeclQueryableExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::decl_queryable::DeclQueryableExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::decl_queryable::DeclQueryableExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `decl_subscriber`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::decl_subscriber::DeclSubscriberExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::decl_subscriber::DeclSubscriberExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::decl_subscriber::DeclSubscriberExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `decl_token`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::decl_token::DeclTokenExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::decl_token::DeclTokenExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::decl_token::DeclTokenExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `declare`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::declare::DeclareExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::declare::DeclareExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::declare::DeclareExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `encoding`
impl ::sce_forge_runtime::codec::HoldsBytes<super::encoding::EncodingSchemaField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<128, ::sce_forge_runtime::portable::Inline>;
}


// `entity_global_id`
impl ::sce_forge_runtime::codec::HoldsBytes<super::entity_global_id::EntityGlobalIdZidField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}


// `err`
#[cfg(feature = "codec-response")]
impl ::sce_forge_runtime::codec::HoldsList<super::err::ErrExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-response")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::err::ErrExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::err::ErrExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}

#[cfg(feature = "codec-response")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::err::ErrPayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<256, ::sce_forge_runtime::portable::Inline>;
}


// `ext_envelope`
impl ::sce_forge_runtime::codec::HoldsList<super::ext_envelope::ExtEnvelopeExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::ext_envelope::ExtEnvelopeExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::ext_envelope::ExtEnvelopeExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `ext_zbuf`
impl ::sce_forge_runtime::codec::HoldsBytes<super::ext_zbuf::ExtZbufValueField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<32, ::sce_forge_runtime::portable::Inline>;
}


// `fragment`
#[cfg(feature = "codec-fragment")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::fragment::FragmentPayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<65536, ::sce_forge_runtime::portable::Inline>;
}


// `frame`
#[cfg(feature = "codec-frame")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::frame::FramePayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<65536, ::sce_forge_runtime::portable::Inline>;
}


// `hello`
#[cfg(feature = "codec-hello")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::hello::HelloZidField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}

#[cfg(feature = "codec-hello")]
impl ::sce_forge_runtime::codec::HoldsList<super::hello::HelloLocatorsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 64, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-hello")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::hello::HelloLocatorsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::hello::HelloLocatorsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `init_body`
#[cfg(feature = "codec-init-body")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::init_body::InitBodyZidField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}

#[cfg(feature = "codec-init-body")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::init_body::InitBodyCookieField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<128, ::sce_forge_runtime::portable::Inline>;
}


// `interest`
impl ::sce_forge_runtime::codec::HoldsList<super::interest::InterestExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::interest::InterestExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::interest::InterestExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `join`
#[cfg(feature = "codec-join")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::join::JoinZidField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}


// `linkstate`
#[cfg(feature = "codec-linkstate")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::linkstate::LinkstateZidField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}

#[cfg(feature = "codec-linkstate")]
impl ::sce_forge_runtime::codec::HoldsList<super::linkstate::LinkstateLocatorsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 64, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-linkstate")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::linkstate::LinkstateLocatorsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::linkstate::LinkstateLocatorsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}

#[cfg(feature = "codec-linkstate")]
impl ::sce_forge_runtime::codec::HoldsList<super::linkstate::LinkstateLinksField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 64, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-linkstate")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::linkstate::LinkstateLinksField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::linkstate::LinkstateLinksField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}

#[cfg(feature = "codec-linkstate")]
impl ::sce_forge_runtime::codec::HoldsList<super::linkstate::LinkstateWeightsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 64, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-linkstate")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::linkstate::LinkstateWeightsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::linkstate::LinkstateWeightsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `linkstate_list`
#[cfg(feature = "codec-linkstate")]
impl ::sce_forge_runtime::codec::HoldsList<super::linkstate_list::LinkstateListLinkStatesField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 64, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-linkstate")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::linkstate_list::LinkstateListLinkStatesField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::linkstate_list::LinkstateListLinkStatesField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `locator`
impl ::sce_forge_runtime::codec::HoldsStr<super::locator::LocatorLocatorField> for Node {
    type Str = ::sce_forge_runtime::codec::SceString<128, ::sce_forge_runtime::portable::Inline>;
}


// `msg_del`
impl ::sce_forge_runtime::codec::HoldsList<super::msg_del::MsgDelExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::msg_del::MsgDelExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::msg_del::MsgDelExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `msg_put`
impl ::sce_forge_runtime::codec::HoldsList<super::msg_put::MsgPutExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::msg_put::MsgPutExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::msg_put::MsgPutExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}

impl ::sce_forge_runtime::codec::HoldsBytes<super::msg_put::MsgPutPayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<256, ::sce_forge_runtime::portable::Inline>;
}

impl ::sce_forge_runtime::codec::HoldsList<super::msg_put::MsgPutSlicesField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 4, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::msg_put::MsgPutSlicesField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::msg_put::MsgPutSlicesField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `oam`
impl ::sce_forge_runtime::codec::HoldsList<super::oam::OamExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::oam::OamExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::oam::OamExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `open_body`
#[cfg(feature = "codec-open-body")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::open_body::OpenBodyCookieField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<128, ::sce_forge_runtime::portable::Inline>;
}


// `push`
#[cfg(feature = "codec-push")]
impl ::sce_forge_runtime::codec::HoldsList<super::push::PushExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-push")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::push::PushExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::push::PushExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `query`
#[cfg(feature = "request-query")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::query::QueryParametersField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<256, ::sce_forge_runtime::portable::Inline>;
}

#[cfg(feature = "request-query")]
impl ::sce_forge_runtime::codec::HoldsList<super::query::QueryExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "request-query")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::query::QueryExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::query::QueryExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `query_value`
#[cfg(feature = "request-query")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::query_value::QueryValuePayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<32, ::sce_forge_runtime::portable::Inline>;
}


// `query_value_zbuf`
#[cfg(feature = "request-query")]
impl ::sce_forge_runtime::codec::HoldsList<super::query_value_zbuf::QueryValueZbufSlicesField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 4, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "request-query")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::query_value_zbuf::QueryValueZbufSlicesField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::query_value_zbuf::QueryValueZbufSlicesField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `reply`
#[cfg(feature = "codec-response")]
impl ::sce_forge_runtime::codec::HoldsList<super::reply::ReplyExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-response")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::reply::ReplyExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::reply::ReplyExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `request`
#[cfg(feature = "codec-request")]
impl ::sce_forge_runtime::codec::HoldsList<super::request::RequestExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-request")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::request::RequestExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::request::RequestExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}

#[cfg(feature = "codec-request")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::request::RequestCrossedArmField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<11787, ::sce_forge_runtime::portable::Inline>;
}


// `response`
#[cfg(feature = "codec-response")]
impl ::sce_forge_runtime::codec::HoldsList<super::response::ResponseExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-response")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::response::ResponseExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::response::ResponseExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `response_final`
#[cfg(feature = "codec-response-final")]
impl ::sce_forge_runtime::codec::HoldsList<super::response_final::ResponseFinalExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-response-final")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::response_final::ResponseFinalExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::response_final::ResponseFinalExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `scout`
#[cfg(feature = "codec-scout")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::scout::ScoutZidField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}


// `scouting_hello`
#[cfg(feature = "codec-hello")]
impl ::sce_forge_runtime::codec::HoldsList<super::scouting_hello::ScoutingHelloExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-hello")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::scouting_hello::ScoutingHelloExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::scouting_hello::ScoutingHelloExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `scouting_scout`
#[cfg(feature = "codec-scout")]
impl ::sce_forge_runtime::codec::HoldsList<super::scouting_scout::ScoutingScoutExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-scout")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::scouting_scout::ScoutingScoutExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::scouting_scout::ScoutingScoutExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `serial_envelope`
#[cfg(feature = "codec-serial")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::serial_envelope::SerialEnvelopePayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<1500, ::sce_forge_runtime::portable::Inline>;
}


// `stream_envelope`
impl ::sce_forge_runtime::codec::HoldsBytes<super::stream_envelope::StreamEnvelopePayloadField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<65535, ::sce_forge_runtime::portable::Inline>;
}


// `timestamp`
impl ::sce_forge_runtime::codec::HoldsBytes<super::timestamp::TimestampZidField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<16, ::sce_forge_runtime::portable::Inline>;
}


// `transport_close`
#[cfg(feature = "codec-close")]
impl ::sce_forge_runtime::codec::HoldsList<super::transport_close::TransportCloseExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-close")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_close::TransportCloseExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_close::TransportCloseExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `transport_fragment_header`
#[cfg(feature = "codec-fragment")]
impl ::sce_forge_runtime::codec::HoldsList<super::transport_fragment_header::TransportFragmentHeaderExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-fragment")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_fragment_header::TransportFragmentHeaderExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_fragment_header::TransportFragmentHeaderExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `transport_frame_header`
impl ::sce_forge_runtime::codec::HoldsList<super::transport_frame_header::TransportFrameHeaderExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_frame_header::TransportFrameHeaderExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_frame_header::TransportFrameHeaderExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `transport_init`
#[cfg(feature = "codec-init-body")]
impl ::sce_forge_runtime::codec::HoldsList<super::transport_init::TransportInitExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-init-body")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_init::TransportInitExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_init::TransportInitExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `transport_join`
#[cfg(feature = "codec-join")]
impl ::sce_forge_runtime::codec::HoldsList<super::transport_join::TransportJoinExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-join")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_join::TransportJoinExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_join::TransportJoinExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `transport_keep_alive`
#[cfg(feature = "codec-keep-alive")]
impl ::sce_forge_runtime::codec::HoldsList<super::transport_keep_alive::TransportKeepAliveExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-keep-alive")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_keep_alive::TransportKeepAliveExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_keep_alive::TransportKeepAliveExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `transport_oam`
impl ::sce_forge_runtime::codec::HoldsList<super::transport_oam::TransportOamExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_oam::TransportOamExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_oam::TransportOamExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `transport_open`
#[cfg(feature = "codec-open-body")]
impl ::sce_forge_runtime::codec::HoldsList<super::transport_open::TransportOpenExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-open-body")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::transport_open::TransportOpenExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::transport_open::TransportOpenExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `undecl_kexpr`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::undecl_kexpr::UndeclKexprExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::undecl_kexpr::UndeclKexprExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::undecl_kexpr::UndeclKexprExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `undecl_queryable`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::undecl_queryable::UndeclQueryableExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::undecl_queryable::UndeclQueryableExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::undecl_queryable::UndeclQueryableExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `undecl_subscriber`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::undecl_subscriber::UndeclSubscriberExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::undecl_subscriber::UndeclSubscriberExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::undecl_subscriber::UndeclSubscriberExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `undecl_token`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsList<super::undecl_token::UndeclTokenExtensionsField> for Node {
    type List<T> = ::sce_forge_runtime::codec::BoundedList<T, 8, ::sce_forge_runtime::portable::Inline> where T: Default + ::core::fmt::Debug + Clone + PartialEq;
}
// SAFETY: every list of the field is the container `HoldsList` names above, one
// type constructor over its entries, held as the list of `()` is.
#[cfg(feature = "codec-declare")]
unsafe impl ::sce_forge_runtime::table::StatesList<super::undecl_token::UndeclTokenExtensionsField> for Node {
    const LIST: ::sce_forge_runtime::table::Held = <<Node as ::sce_forge_runtime::codec::HoldsList<super::undecl_token::UndeclTokenExtensionsField>>::List<()> as ::sce_forge_runtime::table::StatedContainer>::HELD;
}


// `wire_expr_ext_body`
#[cfg(feature = "codec-declare")]
impl ::sce_forge_runtime::codec::HoldsBytes<super::wire_expr_ext_body::WireExprExtBodySuffixField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<128, ::sce_forge_runtime::portable::Inline>;
}


// `wireexpr_local`
impl ::sce_forge_runtime::codec::HoldsStr<super::wireexpr_local::WireexprLocalSuffixField> for Node {
    type Str = ::sce_forge_runtime::codec::SceString<128, ::sce_forge_runtime::portable::Inline>;
}


// `wireexpr_nonlocal`
impl ::sce_forge_runtime::codec::HoldsStr<super::wireexpr_nonlocal::WireexprNonlocalSuffixField> for Node {
    type Str = ::sce_forge_runtime::codec::SceString<128, ::sce_forge_runtime::portable::Inline>;
}


// `zbuf_slice`
impl ::sce_forge_runtime::codec::HoldsBytes<super::zbuf_slice::ZbufSliceBytesField> for Node {
    type Bytes = ::sce_forge_runtime::codec::SceBytes<256, ::sce_forge_runtime::portable::Inline>;
}
