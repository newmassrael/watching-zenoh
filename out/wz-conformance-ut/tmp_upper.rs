// SCE-GENERATED — DO NOT EDIT
// source-hash: 9feb02c1964a54cb93f797c2ff6bdd4ea904858fe94718d49bc530e7b603cbd5
// source: tmp_upper.scxml
// SCE-MAP: tmp_upper.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec" sce:encoding="cbor")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x9feb02c1964a54cb;

use sce_forge_runtime::cbor;
use sce_forge_runtime::codec::{CodecError, SceCursor, SceSink};
// `VecSink` and the heap-backed `encode_to_vec` facade exist where the
// runtime is built with its `alloc` feature, as they do for a positional
// codec: the runtime's `with_alloc!` reads that choice, so this unit names no
// feature of the crate that includes it (docs/adr/0053, amendment of
// 2026-12-07).
sce_forge_runtime::with_alloc! {
    use sce_forge_runtime::__private::Vec;
    use sce_forge_runtime::codec::VecSink;
}

use super::tmp_upper_pdu;
use super::tmp_msg_hello_reply;
use super::tmp_pics;
use super::tmp_result;
use super::tmp_msg_confirm;
use super::tmp_msg_indication;
use super::tmp_report;
use super::tmp_ind_sample;
use super::tmp_ind_sample_sample_kind;
use super::tmp_ind_query;
use super::tmp_ind_reply;
use super::tmp_ind_reply_end;
use super::tmp_msg_observations_lost;

/// Read one value of the union `tmp_upper_pdu` from `c`: a map of exactly one entry,
/// judged for its count before its key is read, keyed by a case's variant
/// name, whose value is the case's record or a map of no field it declares.
fn decode_union_tmp_upper_pdu(c: &mut SceCursor<'_>) -> Result<tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline>, CodecError> {
    match cbor::read_variant(c, &["hello_reply", "confirm", "indication", "observations_lost"])? {
        0 => Ok(tmp_upper_pdu::TmpUpperPdu::HelloReply(decode_record_tmp_msg_hello_reply(c)?)),
        1 => Ok(tmp_upper_pdu::TmpUpperPdu::Confirm(decode_record_tmp_msg_confirm(c)?)),
        2 => Ok(tmp_upper_pdu::TmpUpperPdu::Indication(decode_record_tmp_msg_indication(c)?)),
        3 => Ok(tmp_upper_pdu::TmpUpperPdu::ObservationsLost(decode_record_tmp_msg_observations_lost(c)?)),
        _ => Err(CodecError::CborUnknownVariant),
    }
}

/// Write one value of the union `tmp_upper_pdu`: the map of one entry its case's
/// variant name keys, then the case's record or the empty map.
fn encode_union_tmp_upper_pdu<S: SceSink + ?Sized>(w: &mut S, value: &tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    match value {
        tmp_upper_pdu::TmpUpperPdu::HelloReply(record) => {
            cbor::write_variant(w, "hello_reply")?;
            encode_record_tmp_msg_hello_reply(w, record)
        }
        tmp_upper_pdu::TmpUpperPdu::Confirm(record) => {
            cbor::write_variant(w, "confirm")?;
            encode_record_tmp_msg_confirm(w, record)
        }
        tmp_upper_pdu::TmpUpperPdu::Indication(record) => {
            cbor::write_variant(w, "indication")?;
            encode_record_tmp_msg_indication(w, record)
        }
        tmp_upper_pdu::TmpUpperPdu::ObservationsLost(record) => {
            cbor::write_variant(w, "observations_lost")?;
            encode_record_tmp_msg_observations_lost(w, record)
        }
    }
}

/// Refuse a value of `tmp_upper_pdu` whose case's record has no encoding.
fn check_union_tmp_upper_pdu(value: &tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    match value {
        tmp_upper_pdu::TmpUpperPdu::HelloReply(_) => Ok(()),
        tmp_upper_pdu::TmpUpperPdu::Confirm(record) => check_record_tmp_msg_confirm(record),
        tmp_upper_pdu::TmpUpperPdu::Indication(record) => check_record_tmp_msg_indication(record),
        tmp_upper_pdu::TmpUpperPdu::ObservationsLost(_) => Ok(()),
    }
}

/// Read one record of the event schema `tmp_msg_hello_reply` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_hello_reply(c: &mut SceCursor<'_>) -> Result<tmp_msg_hello_reply::TmpMsgHelloReplyPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_tmp_version: Option<u64> = None;
    let mut held_implementation: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_abi: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_statement_digest: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_pics: Option<tmp_pics::TmpPicsPayload> = None;
    let mut held_refusal: Option<tmp_result::TmpResult> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "tmp_version" => {
                // A key given twice is not one map entry.
                if held_tmp_version.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_tmp_version = Some(cbor::read_uint(c)?);
            }
            "implementation" => {
                // A key given twice is not one map entry.
                if held_implementation.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_implementation = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "abi" => {
                // A key given twice is not one map entry.
                if held_abi.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_abi = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "statement_digest" => {
                // A key given twice is not one map entry.
                if held_statement_digest.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_statement_digest = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "pics" => {
                // A key given twice is not one map entry.
                if held_pics.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_pics = Some(decode_record_tmp_pics(c)?);
            }
            "refusal" => {
                // A key given twice is not one map entry.
                if held_refusal.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_refusal = Some(tmp_result::TmpResult::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_hello_reply::TmpMsgHelloReplyPayload {
        tmp_version: held_tmp_version.ok_or(CodecError::CborRequiredKeyMissing)?,
        implementation: held_implementation.ok_or(CodecError::CborRequiredKeyMissing)?,
        abi: held_abi,
        statement_digest: held_statement_digest,
        pics: held_pics,
        refusal: held_refusal,
    })
}

/// Write one record of `tmp_msg_hello_reply` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_hello_reply<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_hello_reply::TmpMsgHelloReplyPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
    if record.abi.is_some() {
        count += 1;
    }
    if record.statement_digest.is_some() {
        count += 1;
    }
    if record.pics.is_some() {
        count += 1;
    }
    if record.refusal.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    if let Some(value) = &record.abi {
        cbor::write_text(w, "abi")?;
        cbor::write_text(w, value.as_str())?;
    }
    if let Some(value) = &record.pics {
        cbor::write_text(w, "pics")?;
        encode_record_tmp_pics(w, value)?;
    }
    if let Some(value) = &record.refusal {
        cbor::write_text(w, "refusal")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    cbor::write_text(w, "tmp_version")?;
    cbor::write_uint(w, record.tmp_version)?;
    cbor::write_text(w, "implementation")?;
    cbor::write_text(w, record.implementation.as_str())?;
    if let Some(value) = &record.statement_digest {
        cbor::write_text(w, "statement_digest")?;
        cbor::write_text(w, value.as_str())?;
    }
    Ok(())
}

/// Read one record of the event schema `tmp_pics` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_pics(c: &mut SceCursor<'_>) -> Result<tmp_pics::TmpPicsPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_t_unicast: Option<bool> = None;
    let mut held_t_mcast: Option<bool> = None;
    let mut held_t_initiator: Option<bool> = None;
    let mut held_t_acceptor: Option<bool> = None;
    let mut held_t_role_client: Option<bool> = None;
    let mut held_t_role_peer: Option<bool> = None;
    let mut held_t_role_router: Option<bool> = None;
    let mut held_t_stream_link: Option<bool> = None;
    let mut held_t_dgram_link: Option<bool> = None;
    let mut held_t_compression: Option<bool> = None;
    let mut held_t_patch: Option<bool> = None;
    let mut held_t_qos: Option<bool> = None;
    let mut held_t_gives_up: Option<bool> = None;
    let mut held_n_query: Option<bool> = None;
    let mut held_n_queryable: Option<bool> = None;
    let mut held_n_token: Option<bool> = None;
    let mut held_n_interest: Option<bool> = None;
    let mut held_t_version: Option<u64> = None;
    let mut held_t_fsn_res: Option<u64> = None;
    let mut held_t_rid_res: Option<u64> = None;
    let mut held_t_batch_unicast: Option<u64> = None;
    let mut held_t_batch_mcast: Option<u64> = None;
    let mut held_t_lease: Option<u64> = None;
    let mut held_t_ka_per_lease: Option<u64> = None;
    let mut held_t_frag_max: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "T_UNICAST" => {
                // A key given twice is not one map entry.
                if held_t_unicast.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_unicast = Some(cbor::read_bool(c)?);
            }
            "T_MCAST" => {
                // A key given twice is not one map entry.
                if held_t_mcast.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_mcast = Some(cbor::read_bool(c)?);
            }
            "T_INITIATOR" => {
                // A key given twice is not one map entry.
                if held_t_initiator.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_initiator = Some(cbor::read_bool(c)?);
            }
            "T_ACCEPTOR" => {
                // A key given twice is not one map entry.
                if held_t_acceptor.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_acceptor = Some(cbor::read_bool(c)?);
            }
            "T_ROLE_CLIENT" => {
                // A key given twice is not one map entry.
                if held_t_role_client.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_role_client = Some(cbor::read_bool(c)?);
            }
            "T_ROLE_PEER" => {
                // A key given twice is not one map entry.
                if held_t_role_peer.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_role_peer = Some(cbor::read_bool(c)?);
            }
            "T_ROLE_ROUTER" => {
                // A key given twice is not one map entry.
                if held_t_role_router.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_role_router = Some(cbor::read_bool(c)?);
            }
            "T_STREAM_LINK" => {
                // A key given twice is not one map entry.
                if held_t_stream_link.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_stream_link = Some(cbor::read_bool(c)?);
            }
            "T_DGRAM_LINK" => {
                // A key given twice is not one map entry.
                if held_t_dgram_link.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_dgram_link = Some(cbor::read_bool(c)?);
            }
            "T_COMPRESSION" => {
                // A key given twice is not one map entry.
                if held_t_compression.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_compression = Some(cbor::read_bool(c)?);
            }
            "T_PATCH" => {
                // A key given twice is not one map entry.
                if held_t_patch.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_patch = Some(cbor::read_bool(c)?);
            }
            "T_QOS" => {
                // A key given twice is not one map entry.
                if held_t_qos.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_qos = Some(cbor::read_bool(c)?);
            }
            "T_GIVES_UP" => {
                // A key given twice is not one map entry.
                if held_t_gives_up.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_gives_up = Some(cbor::read_bool(c)?);
            }
            "N_QUERY" => {
                // A key given twice is not one map entry.
                if held_n_query.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_n_query = Some(cbor::read_bool(c)?);
            }
            "N_QUERYABLE" => {
                // A key given twice is not one map entry.
                if held_n_queryable.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_n_queryable = Some(cbor::read_bool(c)?);
            }
            "N_TOKEN" => {
                // A key given twice is not one map entry.
                if held_n_token.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_n_token = Some(cbor::read_bool(c)?);
            }
            "N_INTEREST" => {
                // A key given twice is not one map entry.
                if held_n_interest.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_n_interest = Some(cbor::read_bool(c)?);
            }
            "T_VERSION" => {
                // A key given twice is not one map entry.
                if held_t_version.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_version = Some(cbor::read_uint(c)?);
            }
            "T_FSN_RES" => {
                // A key given twice is not one map entry.
                if held_t_fsn_res.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_fsn_res = Some(cbor::read_uint(c)?);
            }
            "T_RID_RES" => {
                // A key given twice is not one map entry.
                if held_t_rid_res.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_rid_res = Some(cbor::read_uint(c)?);
            }
            "T_BATCH_UNICAST" => {
                // A key given twice is not one map entry.
                if held_t_batch_unicast.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_batch_unicast = Some(cbor::read_uint(c)?);
            }
            "T_BATCH_MCAST" => {
                // A key given twice is not one map entry.
                if held_t_batch_mcast.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_batch_mcast = Some(cbor::read_uint(c)?);
            }
            "T_LEASE" => {
                // A key given twice is not one map entry.
                if held_t_lease.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_lease = Some(cbor::read_uint(c)?);
            }
            "T_KA_PER_LEASE" => {
                // A key given twice is not one map entry.
                if held_t_ka_per_lease.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_ka_per_lease = Some(cbor::read_uint(c)?);
            }
            "T_FRAG_MAX" => {
                // A key given twice is not one map entry.
                if held_t_frag_max.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_t_frag_max = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_pics::TmpPicsPayload {
        t_unicast: held_t_unicast,
        t_mcast: held_t_mcast,
        t_initiator: held_t_initiator,
        t_acceptor: held_t_acceptor,
        t_role_client: held_t_role_client,
        t_role_peer: held_t_role_peer,
        t_role_router: held_t_role_router,
        t_stream_link: held_t_stream_link,
        t_dgram_link: held_t_dgram_link,
        t_compression: held_t_compression,
        t_patch: held_t_patch,
        t_qos: held_t_qos,
        t_gives_up: held_t_gives_up,
        n_query: held_n_query,
        n_queryable: held_n_queryable,
        n_token: held_n_token,
        n_interest: held_n_interest,
        t_version: held_t_version,
        t_fsn_res: held_t_fsn_res,
        t_rid_res: held_t_rid_res,
        t_batch_unicast: held_t_batch_unicast,
        t_batch_mcast: held_t_batch_mcast,
        t_lease: held_t_lease,
        t_ka_per_lease: held_t_ka_per_lease,
        t_frag_max: held_t_frag_max,
    })
}

/// Write one record of `tmp_pics` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_pics<S: SceSink + ?Sized>(w: &mut S, record: &tmp_pics::TmpPicsPayload) -> Result<(), S::Error> {
    let mut count: u64 = 0;
    if record.t_unicast.is_some() {
        count += 1;
    }
    if record.t_mcast.is_some() {
        count += 1;
    }
    if record.t_initiator.is_some() {
        count += 1;
    }
    if record.t_acceptor.is_some() {
        count += 1;
    }
    if record.t_role_client.is_some() {
        count += 1;
    }
    if record.t_role_peer.is_some() {
        count += 1;
    }
    if record.t_role_router.is_some() {
        count += 1;
    }
    if record.t_stream_link.is_some() {
        count += 1;
    }
    if record.t_dgram_link.is_some() {
        count += 1;
    }
    if record.t_compression.is_some() {
        count += 1;
    }
    if record.t_patch.is_some() {
        count += 1;
    }
    if record.t_qos.is_some() {
        count += 1;
    }
    if record.t_gives_up.is_some() {
        count += 1;
    }
    if record.n_query.is_some() {
        count += 1;
    }
    if record.n_queryable.is_some() {
        count += 1;
    }
    if record.n_token.is_some() {
        count += 1;
    }
    if record.n_interest.is_some() {
        count += 1;
    }
    if record.t_version.is_some() {
        count += 1;
    }
    if record.t_fsn_res.is_some() {
        count += 1;
    }
    if record.t_rid_res.is_some() {
        count += 1;
    }
    if record.t_batch_unicast.is_some() {
        count += 1;
    }
    if record.t_batch_mcast.is_some() {
        count += 1;
    }
    if record.t_lease.is_some() {
        count += 1;
    }
    if record.t_ka_per_lease.is_some() {
        count += 1;
    }
    if record.t_frag_max.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    if let Some(value) = &record.t_qos {
        cbor::write_text(w, "T_QOS")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.n_query {
        cbor::write_text(w, "N_QUERY")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.n_token {
        cbor::write_text(w, "N_TOKEN")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_lease {
        cbor::write_text(w, "T_LEASE")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.t_mcast {
        cbor::write_text(w, "T_MCAST")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_patch {
        cbor::write_text(w, "T_PATCH")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_fsn_res {
        cbor::write_text(w, "T_FSN_RES")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.t_rid_res {
        cbor::write_text(w, "T_RID_RES")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.t_unicast {
        cbor::write_text(w, "T_UNICAST")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_version {
        cbor::write_text(w, "T_VERSION")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.n_interest {
        cbor::write_text(w, "N_INTEREST")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_acceptor {
        cbor::write_text(w, "T_ACCEPTOR")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_frag_max {
        cbor::write_text(w, "T_FRAG_MAX")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.t_gives_up {
        cbor::write_text(w, "T_GIVES_UP")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.n_queryable {
        cbor::write_text(w, "N_QUERYABLE")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_initiator {
        cbor::write_text(w, "T_INITIATOR")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_role_peer {
        cbor::write_text(w, "T_ROLE_PEER")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_dgram_link {
        cbor::write_text(w, "T_DGRAM_LINK")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_batch_mcast {
        cbor::write_text(w, "T_BATCH_MCAST")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.t_compression {
        cbor::write_text(w, "T_COMPRESSION")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_role_client {
        cbor::write_text(w, "T_ROLE_CLIENT")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_role_router {
        cbor::write_text(w, "T_ROLE_ROUTER")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_stream_link {
        cbor::write_text(w, "T_STREAM_LINK")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.t_ka_per_lease {
        cbor::write_text(w, "T_KA_PER_LEASE")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.t_batch_unicast {
        cbor::write_text(w, "T_BATCH_UNICAST")?;
        cbor::write_uint(w, *value)?;
    }
    Ok(())
}

/// Read one record of the event schema `tmp_msg_confirm` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_confirm(c: &mut SceCursor<'_>) -> Result<tmp_msg_confirm::TmpMsgConfirmPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_sequence_number: Option<u64> = None;
    let mut held_result: Option<tmp_result::TmpResult> = None;
    let mut held_handle: Option<u64> = None;
    let mut held_detail: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_answer: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_timestamp_time: Option<u64> = None;
    let mut held_timestamp_id: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "sequence_number" => {
                // A key given twice is not one map entry.
                if held_sequence_number.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_sequence_number = Some(cbor::read_uint(c)?);
            }
            "result" => {
                // A key given twice is not one map entry.
                if held_result.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_result = Some(tmp_result::TmpResult::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "handle" => {
                // A key given twice is not one map entry.
                if held_handle.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_handle = Some(cbor::read_uint(c)?);
            }
            "detail" => {
                // A key given twice is not one map entry.
                if held_detail.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_detail = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "answer" => {
                // A key given twice is not one map entry.
                if held_answer.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_answer = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            "timestamp_time" => {
                // A key given twice is not one map entry.
                if held_timestamp_time.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_timestamp_time = Some(cbor::read_uint(c)?);
            }
            "timestamp_id" => {
                // A key given twice is not one map entry.
                if held_timestamp_id.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_timestamp_id = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_confirm::TmpMsgConfirmPayload {
        sequence_number: held_sequence_number.ok_or(CodecError::CborRequiredKeyMissing)?,
        result: held_result.ok_or(CodecError::CborRequiredKeyMissing)?,
        handle: held_handle,
        detail: held_detail,
        answer: held_answer,
        timestamp_time: held_timestamp_time,
        timestamp_id: held_timestamp_id,
    })
}

/// Write one record of `tmp_msg_confirm` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_confirm<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_confirm::TmpMsgConfirmPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
    if record.handle.is_some() {
        count += 1;
    }
    if record.detail.is_some() {
        count += 1;
    }
    if record.answer.is_some() {
        count += 1;
    }
    if record.timestamp_time.is_some() {
        count += 1;
    }
    if record.timestamp_id.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    if let Some(value) = &record.answer {
        cbor::write_text(w, "answer")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
    if let Some(value) = &record.detail {
        cbor::write_text(w, "detail")?;
        cbor::write_text(w, value.as_str())?;
    }
    if let Some(value) = &record.handle {
        cbor::write_text(w, "handle")?;
        cbor::write_uint(w, *value)?;
    }
    cbor::write_text(w, "result")?;
    cbor::write_uint(w, u64::from(record.result.to_underlying()))?;
    if let Some(value) = &record.timestamp_id {
        cbor::write_text(w, "timestamp_id")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
    if let Some(value) = &record.timestamp_time {
        cbor::write_text(w, "timestamp_time")?;
        cbor::write_uint(w, *value)?;
    }
    cbor::write_text(w, "sequence_number")?;
    cbor::write_uint(w, record.sequence_number)?;
    Ok(())
}

/// Refuse a record of `tmp_msg_confirm` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_msg_confirm(record: &tmp_msg_confirm::TmpMsgConfirmPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    if let Some(value) = &record.answer {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    if let Some(value) = &record.timestamp_id {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    Ok(())
}

/// Read one record of the event schema `tmp_msg_indication` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_indication(c: &mut SceCursor<'_>) -> Result<tmp_msg_indication::TmpMsgIndicationPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_at_ns: Option<u64> = None;
    let mut held_report: Option<tmp_report::TmpReport::<::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "at_ns" => {
                // A key given twice is not one map entry.
                if held_at_ns.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_at_ns = Some(cbor::read_uint(c)?);
            }
            "report" => {
                // A key given twice is not one map entry.
                if held_report.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_report = Some(decode_union_tmp_report(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_indication::TmpMsgIndicationPayload {
        at_ns: held_at_ns.ok_or(CodecError::CborRequiredKeyMissing)?,
        report: held_report.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_msg_indication` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_indication<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_indication::TmpMsgIndicationPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "at_ns")?;
    cbor::write_uint(w, record.at_ns)?;
    cbor::write_text(w, "report")?;
    encode_union_tmp_report(w, &record.report)?;
    Ok(())
}

/// Refuse a record of `tmp_msg_indication` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_msg_indication(record: &tmp_msg_indication::TmpMsgIndicationPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    check_union_tmp_report(&record.report)?;
    Ok(())
}

/// Read one value of the union `tmp_report` from `c`: a map of exactly one entry,
/// judged for its count before its key is read, keyed by a case's variant
/// name, whose value is the case's record or a map of no field it declares.
fn decode_union_tmp_report(c: &mut SceCursor<'_>) -> Result<tmp_report::TmpReport::<::sce_forge_runtime::portable::Inline>, CodecError> {
    match cbor::read_variant(c, &["SAMPLE", "QUERY", "REPLY", "REPLY_END"])? {
        0 => Ok(tmp_report::TmpReport::SAMPLE(decode_record_tmp_ind_sample(c)?)),
        1 => Ok(tmp_report::TmpReport::QUERY(decode_record_tmp_ind_query(c)?)),
        2 => Ok(tmp_report::TmpReport::REPLY(decode_record_tmp_ind_reply(c)?)),
        3 => Ok(tmp_report::TmpReport::REPLYEND(decode_record_tmp_ind_reply_end(c)?)),
        _ => Err(CodecError::CborUnknownVariant),
    }
}

/// Write one value of the union `tmp_report`: the map of one entry its case's
/// variant name keys, then the case's record or the empty map.
fn encode_union_tmp_report<S: SceSink + ?Sized>(w: &mut S, value: &tmp_report::TmpReport::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    match value {
        tmp_report::TmpReport::SAMPLE(record) => {
            cbor::write_variant(w, "SAMPLE")?;
            encode_record_tmp_ind_sample(w, record)
        }
        tmp_report::TmpReport::QUERY(record) => {
            cbor::write_variant(w, "QUERY")?;
            encode_record_tmp_ind_query(w, record)
        }
        tmp_report::TmpReport::REPLY(record) => {
            cbor::write_variant(w, "REPLY")?;
            encode_record_tmp_ind_reply(w, record)
        }
        tmp_report::TmpReport::REPLYEND(record) => {
            cbor::write_variant(w, "REPLY_END")?;
            encode_record_tmp_ind_reply_end(w, record)
        }
    }
}

/// Refuse a value of `tmp_report` whose case's record has no encoding.
fn check_union_tmp_report(value: &tmp_report::TmpReport::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    match value {
        tmp_report::TmpReport::SAMPLE(record) => check_record_tmp_ind_sample(record),
        tmp_report::TmpReport::QUERY(record) => check_record_tmp_ind_query(record),
        tmp_report::TmpReport::REPLY(record) => check_record_tmp_ind_reply(record),
        tmp_report::TmpReport::REPLYEND(_) => Ok(()),
    }
}

/// Read one record of the event schema `tmp_ind_sample` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_ind_sample(c: &mut SceCursor<'_>) -> Result<tmp_ind_sample::TmpIndSamplePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_subscriber: Option<u64> = None;
    let mut held_sample_kind: Option<tmp_ind_sample_sample_kind::TmpIndSampleSampleKind> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_payload: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_encoding: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_attachment: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_timestamp_time: Option<u64> = None;
    let mut held_timestamp_id: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_priority: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "subscriber" => {
                // A key given twice is not one map entry.
                if held_subscriber.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_subscriber = Some(cbor::read_uint(c)?);
            }
            "sample_kind" => {
                // A key given twice is not one map entry.
                if held_sample_kind.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_sample_kind = Some(tmp_ind_sample_sample_kind::TmpIndSampleSampleKind::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            "payload" => {
                // A key given twice is not one map entry.
                if held_payload.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_payload = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            "encoding" => {
                // A key given twice is not one map entry.
                if held_encoding.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_encoding = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "attachment" => {
                // A key given twice is not one map entry.
                if held_attachment.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_attachment = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            "timestamp_time" => {
                // A key given twice is not one map entry.
                if held_timestamp_time.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_timestamp_time = Some(cbor::read_uint(c)?);
            }
            "timestamp_id" => {
                // A key given twice is not one map entry.
                if held_timestamp_id.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_timestamp_id = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            "priority" => {
                // A key given twice is not one map entry.
                if held_priority.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_priority = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_ind_sample::TmpIndSamplePayload {
        subscriber: held_subscriber.ok_or(CodecError::CborRequiredKeyMissing)?,
        sample_kind: held_sample_kind.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
        payload: held_payload.ok_or(CodecError::CborRequiredKeyMissing)?,
        encoding: held_encoding,
        attachment: held_attachment,
        timestamp_time: held_timestamp_time,
        timestamp_id: held_timestamp_id,
        priority: held_priority,
    })
}

/// Write one record of `tmp_ind_sample` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_ind_sample<S: SceSink + ?Sized>(w: &mut S, record: &tmp_ind_sample::TmpIndSamplePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 4;
    if record.encoding.is_some() {
        count += 1;
    }
    if record.attachment.is_some() {
        count += 1;
    }
    if record.timestamp_time.is_some() {
        count += 1;
    }
    if record.timestamp_id.is_some() {
        count += 1;
    }
    if record.priority.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "payload")?;
    cbor::write_bytes(w, record.payload.as_slice())?;
    if let Some(value) = &record.encoding {
        cbor::write_text(w, "encoding")?;
        cbor::write_text(w, value.as_str())?;
    }
    if let Some(value) = &record.priority {
        cbor::write_text(w, "priority")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.attachment {
        cbor::write_text(w, "attachment")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
    cbor::write_text(w, "subscriber")?;
    cbor::write_uint(w, record.subscriber)?;
    cbor::write_text(w, "sample_kind")?;
    cbor::write_uint(w, u64::from(record.sample_kind.to_underlying()))?;
    if let Some(value) = &record.timestamp_id {
        cbor::write_text(w, "timestamp_id")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
    if let Some(value) = &record.timestamp_time {
        cbor::write_text(w, "timestamp_time")?;
        cbor::write_uint(w, *value)?;
    }
    Ok(())
}

/// Refuse a record of `tmp_ind_sample` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_ind_sample(record: &tmp_ind_sample::TmpIndSamplePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    if record.payload.len() > 4096 {
        return Err(CodecError::CborOutOfRange);
    }
    if let Some(value) = &record.attachment {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    if let Some(value) = &record.timestamp_id {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    Ok(())
}

/// Read one record of the event schema `tmp_ind_query` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_ind_query(c: &mut SceCursor<'_>) -> Result<tmp_ind_query::TmpIndQueryPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_queryable: Option<u64> = None;
    let mut held_query: Option<u64> = None;
    let mut held_selector: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_payload: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "queryable" => {
                // A key given twice is not one map entry.
                if held_queryable.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_queryable = Some(cbor::read_uint(c)?);
            }
            "query" => {
                // A key given twice is not one map entry.
                if held_query.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_query = Some(cbor::read_uint(c)?);
            }
            "selector" => {
                // A key given twice is not one map entry.
                if held_selector.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_selector = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "payload" => {
                // A key given twice is not one map entry.
                if held_payload.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_payload = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_ind_query::TmpIndQueryPayload {
        queryable: held_queryable.ok_or(CodecError::CborRequiredKeyMissing)?,
        query: held_query.ok_or(CodecError::CborRequiredKeyMissing)?,
        selector: held_selector.ok_or(CodecError::CborRequiredKeyMissing)?,
        payload: held_payload,
    })
}

/// Write one record of `tmp_ind_query` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_ind_query<S: SceSink + ?Sized>(w: &mut S, record: &tmp_ind_query::TmpIndQueryPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 3;
    if record.payload.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "query")?;
    cbor::write_uint(w, record.query)?;
    if let Some(value) = &record.payload {
        cbor::write_text(w, "payload")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
    cbor::write_text(w, "selector")?;
    cbor::write_text(w, record.selector.as_str())?;
    cbor::write_text(w, "queryable")?;
    cbor::write_uint(w, record.queryable)?;
    Ok(())
}

/// Refuse a record of `tmp_ind_query` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_ind_query(record: &tmp_ind_query::TmpIndQueryPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    if let Some(value) = &record.payload {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    Ok(())
}

/// Read one record of the event schema `tmp_ind_reply` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_ind_reply(c: &mut SceCursor<'_>) -> Result<tmp_ind_reply::TmpIndReplyPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_get: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_payload: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_is_error: Option<bool> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "get" => {
                // A key given twice is not one map entry.
                if held_get.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_get = Some(cbor::read_uint(c)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            "payload" => {
                // A key given twice is not one map entry.
                if held_payload.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_payload = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            "is_error" => {
                // A key given twice is not one map entry.
                if held_is_error.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_is_error = Some(cbor::read_bool(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_ind_reply::TmpIndReplyPayload {
        get: held_get.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr,
        payload: held_payload.ok_or(CodecError::CborRequiredKeyMissing)?,
        is_error: held_is_error.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_ind_reply` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_ind_reply<S: SceSink + ?Sized>(w: &mut S, record: &tmp_ind_reply::TmpIndReplyPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 3;
    if record.keyexpr.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "get")?;
    cbor::write_uint(w, record.get)?;
    if let Some(value) = &record.keyexpr {
        cbor::write_text(w, "keyexpr")?;
        cbor::write_text(w, value.as_str())?;
    }
    cbor::write_text(w, "payload")?;
    cbor::write_bytes(w, record.payload.as_slice())?;
    cbor::write_text(w, "is_error")?;
    cbor::write_bool(w, record.is_error)?;
    Ok(())
}

/// Refuse a record of `tmp_ind_reply` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_ind_reply(record: &tmp_ind_reply::TmpIndReplyPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    if record.payload.len() > 4096 {
        return Err(CodecError::CborOutOfRange);
    }
    Ok(())
}

/// Read one record of the event schema `tmp_ind_reply_end` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_ind_reply_end(c: &mut SceCursor<'_>) -> Result<tmp_ind_reply_end::TmpIndReplyEndPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_get: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "get" => {
                // A key given twice is not one map entry.
                if held_get.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_get = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_ind_reply_end::TmpIndReplyEndPayload {
        get: held_get.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_ind_reply_end` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_ind_reply_end<S: SceSink + ?Sized>(w: &mut S, record: &tmp_ind_reply_end::TmpIndReplyEndPayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "get")?;
    cbor::write_uint(w, record.get)?;
    Ok(())
}

/// Read one record of the event schema `tmp_msg_observations_lost` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_observations_lost(c: &mut SceCursor<'_>) -> Result<tmp_msg_observations_lost::TmpMsgObservationsLostPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_at_ns: Option<u64> = None;
    let mut held_count: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "at_ns" => {
                // A key given twice is not one map entry.
                if held_at_ns.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_at_ns = Some(cbor::read_uint(c)?);
            }
            "count" => {
                // A key given twice is not one map entry.
                if held_count.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_count = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_observations_lost::TmpMsgObservationsLostPayload {
        at_ns: held_at_ns.ok_or(CodecError::CborRequiredKeyMissing)?,
        count: held_count.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_msg_observations_lost` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_observations_lost<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_observations_lost::TmpMsgObservationsLostPayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "at_ns")?;
    cbor::write_uint(w, record.at_ns)?;
    cbor::write_text(w, "count")?;
    cbor::write_uint(w, record.count)?;
    Ok(())
}


/// One CBOR map (SCE_FORGE.md §4.6.1). Decode takes the keys in any order
/// and skips one this codec does not declare; encode writes the entries
/// present in ascending key order, every head in its shortest form.
// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec), so an unused field is not dead code.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct TmpUpper {
    /// Map key 0, required.
    pub pdu: tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline>,
}

/// What the codec's wire is written through, as every codec has: a map's value
/// stores nothing and takes no profile, so it is this type (docs/adr/0077 §7).
#[allow(dead_code)]
pub type TmpUpperWire = TmpUpper;

#[allow(dead_code)]
impl TmpUpper {
    // No `new`: a required record or union has no value by default, so a
    // value of this map is made with every required entry stated.

    /// Decode one map from `cursor`. On success the cursor advances past it;
    /// on any refusal the cursor is left untouched.
    pub fn decode(cursor: &mut SceCursor<'_>) -> Result<Self, CodecError> {
        let mut c = *cursor;
        let count = cbor::read_map_len(&mut c)?;
        let mut pdu: Option<tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline>> = None;
        for _ in 0..count {
            match cbor::read_uint(&mut c)? {
                0 => {
                    // A key given twice is not one map entry.
                    if pdu.is_some() {
                        return Err(CodecError::CborDuplicateKey);
                    }
                    pdu = Some(decode_union_tmp_upper_pdu(&mut c)?);
                }
                _ => cbor::skip(&mut c)?,
            }
        }
        let value = Self {
            pdu: pdu.ok_or(CodecError::CborRequiredKeyMissing)?,
        };
        // Only a map that decoded whole moves the cursor.
        *cursor = c;
        Ok(value)
    }

    /// [`Self::decode`] into a destination the caller owns, the one surface
    /// every codec offers so a codec that embeds this one decodes it where it
    /// will live. A map holds no bounded list to build in place, so this
    /// decodes and stores.
    pub fn decode_into(cursor: &mut SceCursor<'_>, _out: &mut Self) -> Result<(), CodecError> {
        *_out = Self::decode(cursor)?;
        Ok(())
    }

    /// Encode this map into `w`. An entry whose value breaks its declared
    /// bound — an exact length, a maximum size — is refused, not written.
    pub fn encode<S: SceSink>(&self, w: &mut S) -> Result<(), CodecError> where CodecError: From<S::Error> {
        Self::encode_form(self, w)
    }

    sce_forge_runtime::with_alloc! {
        /// [`encode`](Self::encode) into a new `Vec`.
        pub fn encode_to_vec(&self) -> Result<Vec<u8>, CodecError> {
            let mut out: Vec<u8> = Vec::new();
            self.encode(&mut VecSink::new(&mut out))?;
            Ok(out)
        }
    }
}

// ── Source (ADR 0058) ────────────────────────────────────────────────
/// What a value of `TmpUpper` says: its entries. The count the map head holds
/// is not among them; `TmpUpper` counts the entries present
/// ([`TmpUpper::encode_form`]).
pub trait TmpUpperSource {
    /// The entry with key 0, required.
    fn pdu(&self) -> &tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline>;
}

impl<T: TmpUpperSource + ?Sized> TmpUpperSource for &T {
    fn pdu(&self) -> &tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline> {
        (**self).pdu()
    }
}

impl TmpUpperSource for TmpUpper {
    fn pdu(&self) -> &tmp_upper_pdu::TmpUpperPdu::<::sce_forge_runtime::portable::Inline> {
        &self.pdu
    }
}

#[allow(dead_code)]
impl TmpUpper {
    /// Encode what `src` says as one CBOR map into `w`: the entries present in
    /// ascending key order, every head in its shortest form. An entry past its
    /// declared bound is refused before the first byte is written.
    pub fn encode_form<S: TmpUpperSource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), CodecError> where CodecError: From<K::Error> {
        Self::count_source(src)?;
        Self::write_source(src, w)
    }

    /// [`Self::encode_form`] without the pre-pass a parent has already made.
    #[doc(hidden)]
    pub fn write_source<S: TmpUpperSource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), CodecError> where CodecError: From<K::Error> {
        let count: u64 = 1;
        cbor::write_map_head(w, count)?;
        let v = src.pdu();
        cbor::write_uint(w, 0)?;
        check_union_tmp_upper_pdu(v)?;
        encode_union_tmp_upper_pdu(w, v)?;
        Ok(())
    }

    /// The bytes [`Self::write_source`] writes for `src`, counted with
    /// nothing written.
    #[doc(hidden)]
    pub fn count_source<S: TmpUpperSource + ?Sized>(src: &S) -> Result<usize, CodecError> {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        Self::write_source(src, &mut _c)?;
        Ok(_c.len())
    }
}

impl<S: TmpUpperSource + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for TmpUpper {
    type Error<E> = CodecError;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), CodecError> where CodecError: From<K::Error> {
        Self::write_source(src, w)
    }
}

#[allow(dead_code)]
impl TmpUpper {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written, or the refusal that encode would give. The result
    /// writes the frame into a window of exactly that size and cannot fail.
    pub fn measure<S: TmpUpperSource + ?Sized>(src: &S) -> Result<::sce_forge_runtime::codec::Measured<'_, Self, S>, CodecError> {
        ::sce_forge_runtime::codec::measure(src)
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: TmpUpperSource + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        Self::write_source(src, &mut sink)?;
        Ok(sink.position())
    }
}