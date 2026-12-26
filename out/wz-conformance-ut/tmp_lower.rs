// SCE-GENERATED — DO NOT EDIT
// source-hash: 3265872f9fab5bce15e42a8acc2199e41d870253b00a5b5b602c457f0a38b144
// source: tmp_lower.scxml
// SCE-MAP: tmp_lower.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="codec" sce:encoding="cbor")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x3265872f9fab5bce;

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

use super::tmp_lower_pdu;
use super::tmp_msg_hello;
use super::tmp_msg_command;
use super::tmp_request;
use super::tmp_req_session_open;
use super::tmp_req_session_open_session_mode;
use super::tmp_req_session_close;
use super::tmp_req_session_zid;
use super::tmp_req_timestamp_new;
use super::tmp_req_keyexpr_declare;
use super::tmp_req_keyexpr_undeclare;
use super::tmp_req_publisher_declare;
use super::tmp_req_publisher_declare_congestion;
use super::tmp_req_publisher_declare_reliability;
use super::tmp_req_publisher_undeclare;
use super::tmp_req_publisher_put;
use super::tmp_req_publisher_delete;
use super::tmp_req_session_put;
use super::tmp_req_session_put_congestion;
use super::tmp_req_session_delete;
use super::tmp_req_subscriber_declare;
use super::tmp_req_subscriber_declare_locality;
use super::tmp_req_subscriber_undeclare;
use super::tmp_req_queryable_declare;
use super::tmp_req_queryable_undeclare;
use super::tmp_req_query_reply;
use super::tmp_req_query_reply_sample_kind;
use super::tmp_req_query_end;
use super::tmp_req_get;
use super::tmp_req_get_target;
use super::tmp_req_get_consolidation;
use super::tmp_req_token_declare;
use super::tmp_req_token_undeclare;
use super::tmp_msg_reset;
use super::tmp_msg_run_procedure;
use super::tmp_compound;
use super::tmp_proc_periodic_put;

/// Read one value of the union `tmp_lower_pdu` from `c`: a map of exactly one entry,
/// judged for its count before its key is read, keyed by a case's variant
/// name, whose value is the case's record or a map of no field it declares.
fn decode_union_tmp_lower_pdu(c: &mut SceCursor<'_>) -> Result<tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline>, CodecError> {
    match cbor::read_variant(c, &["hello", "command", "reset", "run_procedure"])? {
        0 => Ok(tmp_lower_pdu::TmpLowerPdu::Hello(decode_record_tmp_msg_hello(c)?)),
        1 => Ok(tmp_lower_pdu::TmpLowerPdu::Command(decode_record_tmp_msg_command(c)?)),
        2 => Ok(tmp_lower_pdu::TmpLowerPdu::Reset(decode_record_tmp_msg_reset(c)?)),
        3 => Ok(tmp_lower_pdu::TmpLowerPdu::RunProcedure(decode_record_tmp_msg_run_procedure(c)?)),
        _ => Err(CodecError::CborUnknownVariant),
    }
}

/// Write one value of the union `tmp_lower_pdu`: the map of one entry its case's
/// variant name keys, then the case's record or the empty map.
fn encode_union_tmp_lower_pdu<S: SceSink + ?Sized>(w: &mut S, value: &tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    match value {
        tmp_lower_pdu::TmpLowerPdu::Hello(record) => {
            cbor::write_variant(w, "hello")?;
            encode_record_tmp_msg_hello(w, record)
        }
        tmp_lower_pdu::TmpLowerPdu::Command(record) => {
            cbor::write_variant(w, "command")?;
            encode_record_tmp_msg_command(w, record)
        }
        tmp_lower_pdu::TmpLowerPdu::Reset(record) => {
            cbor::write_variant(w, "reset")?;
            encode_record_tmp_msg_reset(w, record)
        }
        tmp_lower_pdu::TmpLowerPdu::RunProcedure(record) => {
            cbor::write_variant(w, "run_procedure")?;
            encode_record_tmp_msg_run_procedure(w, record)
        }
    }
}

/// Refuse a value of `tmp_lower_pdu` whose case's record has no encoding.
fn check_union_tmp_lower_pdu(value: &tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    match value {
        tmp_lower_pdu::TmpLowerPdu::Hello(_) => Ok(()),
        tmp_lower_pdu::TmpLowerPdu::Command(record) => check_record_tmp_msg_command(record),
        tmp_lower_pdu::TmpLowerPdu::Reset(_) => Ok(()),
        tmp_lower_pdu::TmpLowerPdu::RunProcedure(_) => Ok(()),
    }
}

/// Read one record of the event schema `tmp_msg_hello` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_hello(c: &mut SceCursor<'_>) -> Result<tmp_msg_hello::TmpMsgHelloPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_tmp_version: Option<u64> = None;
    let mut held_suite: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "tmp_version" => {
                // A key given twice is not one map entry.
                if held_tmp_version.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_tmp_version = Some(cbor::read_uint(c)?);
            }
            "suite" => {
                // A key given twice is not one map entry.
                if held_suite.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_suite = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_hello::TmpMsgHelloPayload {
        tmp_version: held_tmp_version.ok_or(CodecError::CborRequiredKeyMissing)?,
        suite: held_suite.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_msg_hello` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_hello<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_hello::TmpMsgHelloPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "suite")?;
    cbor::write_text(w, record.suite.as_str())?;
    cbor::write_text(w, "tmp_version")?;
    cbor::write_uint(w, record.tmp_version)?;
    Ok(())
}

/// Read one record of the event schema `tmp_msg_command` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_command(c: &mut SceCursor<'_>) -> Result<tmp_msg_command::TmpMsgCommandPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_sequence_number: Option<u64> = None;
    let mut held_request: Option<tmp_request::TmpRequest::<::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "sequence_number" => {
                // A key given twice is not one map entry.
                if held_sequence_number.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_sequence_number = Some(cbor::read_uint(c)?);
            }
            "request" => {
                // A key given twice is not one map entry.
                if held_request.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_request = Some(decode_union_tmp_request(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_command::TmpMsgCommandPayload {
        sequence_number: held_sequence_number.ok_or(CodecError::CborRequiredKeyMissing)?,
        request: held_request.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_msg_command` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_command<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_command::TmpMsgCommandPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "request")?;
    encode_union_tmp_request(w, &record.request)?;
    cbor::write_text(w, "sequence_number")?;
    cbor::write_uint(w, record.sequence_number)?;
    Ok(())
}

/// Refuse a record of `tmp_msg_command` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_msg_command(record: &tmp_msg_command::TmpMsgCommandPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    check_union_tmp_request(&record.request)?;
    Ok(())
}

/// Read one value of the union `tmp_request` from `c`: a map of exactly one entry,
/// judged for its count before its key is read, keyed by a case's variant
/// name, whose value is the case's record or a map of no field it declares.
fn decode_union_tmp_request(c: &mut SceCursor<'_>) -> Result<tmp_request::TmpRequest::<::sce_forge_runtime::portable::Inline>, CodecError> {
    match cbor::read_variant(c, &["SESSION_OPEN", "SESSION_CLOSE", "SESSION_ZID", "TIMESTAMP_NEW", "KEYEXPR_DECLARE", "KEYEXPR_UNDECLARE", "PUBLISHER_DECLARE", "PUBLISHER_UNDECLARE", "PUBLISHER_PUT", "PUBLISHER_DELETE", "SESSION_PUT", "SESSION_DELETE", "SUBSCRIBER_DECLARE", "SUBSCRIBER_UNDECLARE", "QUERYABLE_DECLARE", "QUERYABLE_UNDECLARE", "QUERY_REPLY", "QUERY_END", "GET", "TOKEN_DECLARE", "TOKEN_UNDECLARE"])? {
        0 => Ok(tmp_request::TmpRequest::SESSIONOPEN(decode_record_tmp_req_session_open(c)?)),
        1 => Ok(tmp_request::TmpRequest::SESSIONCLOSE(decode_record_tmp_req_session_close(c)?)),
        2 => Ok(tmp_request::TmpRequest::SESSIONZID(decode_record_tmp_req_session_zid(c)?)),
        3 => Ok(tmp_request::TmpRequest::TIMESTAMPNEW(decode_record_tmp_req_timestamp_new(c)?)),
        4 => Ok(tmp_request::TmpRequest::KEYEXPRDECLARE(decode_record_tmp_req_keyexpr_declare(c)?)),
        5 => Ok(tmp_request::TmpRequest::KEYEXPRUNDECLARE(decode_record_tmp_req_keyexpr_undeclare(c)?)),
        6 => Ok(tmp_request::TmpRequest::PUBLISHERDECLARE(decode_record_tmp_req_publisher_declare(c)?)),
        7 => Ok(tmp_request::TmpRequest::PUBLISHERUNDECLARE(decode_record_tmp_req_publisher_undeclare(c)?)),
        8 => Ok(tmp_request::TmpRequest::PUBLISHERPUT(decode_record_tmp_req_publisher_put(c)?)),
        9 => Ok(tmp_request::TmpRequest::PUBLISHERDELETE(decode_record_tmp_req_publisher_delete(c)?)),
        10 => Ok(tmp_request::TmpRequest::SESSIONPUT(decode_record_tmp_req_session_put(c)?)),
        11 => Ok(tmp_request::TmpRequest::SESSIONDELETE(decode_record_tmp_req_session_delete(c)?)),
        12 => Ok(tmp_request::TmpRequest::SUBSCRIBERDECLARE(decode_record_tmp_req_subscriber_declare(c)?)),
        13 => Ok(tmp_request::TmpRequest::SUBSCRIBERUNDECLARE(decode_record_tmp_req_subscriber_undeclare(c)?)),
        14 => Ok(tmp_request::TmpRequest::QUERYABLEDECLARE(decode_record_tmp_req_queryable_declare(c)?)),
        15 => Ok(tmp_request::TmpRequest::QUERYABLEUNDECLARE(decode_record_tmp_req_queryable_undeclare(c)?)),
        16 => Ok(tmp_request::TmpRequest::QUERYREPLY(decode_record_tmp_req_query_reply(c)?)),
        17 => Ok(tmp_request::TmpRequest::QUERYEND(decode_record_tmp_req_query_end(c)?)),
        18 => Ok(tmp_request::TmpRequest::GET(decode_record_tmp_req_get(c)?)),
        19 => Ok(tmp_request::TmpRequest::TOKENDECLARE(decode_record_tmp_req_token_declare(c)?)),
        20 => Ok(tmp_request::TmpRequest::TOKENUNDECLARE(decode_record_tmp_req_token_undeclare(c)?)),
        _ => Err(CodecError::CborUnknownVariant),
    }
}

/// Write one value of the union `tmp_request`: the map of one entry its case's
/// variant name keys, then the case's record or the empty map.
fn encode_union_tmp_request<S: SceSink + ?Sized>(w: &mut S, value: &tmp_request::TmpRequest::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    match value {
        tmp_request::TmpRequest::SESSIONOPEN(record) => {
            cbor::write_variant(w, "SESSION_OPEN")?;
            encode_record_tmp_req_session_open(w, record)
        }
        tmp_request::TmpRequest::SESSIONCLOSE(record) => {
            cbor::write_variant(w, "SESSION_CLOSE")?;
            encode_record_tmp_req_session_close(w, record)
        }
        tmp_request::TmpRequest::SESSIONZID(record) => {
            cbor::write_variant(w, "SESSION_ZID")?;
            encode_record_tmp_req_session_zid(w, record)
        }
        tmp_request::TmpRequest::TIMESTAMPNEW(record) => {
            cbor::write_variant(w, "TIMESTAMP_NEW")?;
            encode_record_tmp_req_timestamp_new(w, record)
        }
        tmp_request::TmpRequest::KEYEXPRDECLARE(record) => {
            cbor::write_variant(w, "KEYEXPR_DECLARE")?;
            encode_record_tmp_req_keyexpr_declare(w, record)
        }
        tmp_request::TmpRequest::KEYEXPRUNDECLARE(record) => {
            cbor::write_variant(w, "KEYEXPR_UNDECLARE")?;
            encode_record_tmp_req_keyexpr_undeclare(w, record)
        }
        tmp_request::TmpRequest::PUBLISHERDECLARE(record) => {
            cbor::write_variant(w, "PUBLISHER_DECLARE")?;
            encode_record_tmp_req_publisher_declare(w, record)
        }
        tmp_request::TmpRequest::PUBLISHERUNDECLARE(record) => {
            cbor::write_variant(w, "PUBLISHER_UNDECLARE")?;
            encode_record_tmp_req_publisher_undeclare(w, record)
        }
        tmp_request::TmpRequest::PUBLISHERPUT(record) => {
            cbor::write_variant(w, "PUBLISHER_PUT")?;
            encode_record_tmp_req_publisher_put(w, record)
        }
        tmp_request::TmpRequest::PUBLISHERDELETE(record) => {
            cbor::write_variant(w, "PUBLISHER_DELETE")?;
            encode_record_tmp_req_publisher_delete(w, record)
        }
        tmp_request::TmpRequest::SESSIONPUT(record) => {
            cbor::write_variant(w, "SESSION_PUT")?;
            encode_record_tmp_req_session_put(w, record)
        }
        tmp_request::TmpRequest::SESSIONDELETE(record) => {
            cbor::write_variant(w, "SESSION_DELETE")?;
            encode_record_tmp_req_session_delete(w, record)
        }
        tmp_request::TmpRequest::SUBSCRIBERDECLARE(record) => {
            cbor::write_variant(w, "SUBSCRIBER_DECLARE")?;
            encode_record_tmp_req_subscriber_declare(w, record)
        }
        tmp_request::TmpRequest::SUBSCRIBERUNDECLARE(record) => {
            cbor::write_variant(w, "SUBSCRIBER_UNDECLARE")?;
            encode_record_tmp_req_subscriber_undeclare(w, record)
        }
        tmp_request::TmpRequest::QUERYABLEDECLARE(record) => {
            cbor::write_variant(w, "QUERYABLE_DECLARE")?;
            encode_record_tmp_req_queryable_declare(w, record)
        }
        tmp_request::TmpRequest::QUERYABLEUNDECLARE(record) => {
            cbor::write_variant(w, "QUERYABLE_UNDECLARE")?;
            encode_record_tmp_req_queryable_undeclare(w, record)
        }
        tmp_request::TmpRequest::QUERYREPLY(record) => {
            cbor::write_variant(w, "QUERY_REPLY")?;
            encode_record_tmp_req_query_reply(w, record)
        }
        tmp_request::TmpRequest::QUERYEND(record) => {
            cbor::write_variant(w, "QUERY_END")?;
            encode_record_tmp_req_query_end(w, record)
        }
        tmp_request::TmpRequest::GET(record) => {
            cbor::write_variant(w, "GET")?;
            encode_record_tmp_req_get(w, record)
        }
        tmp_request::TmpRequest::TOKENDECLARE(record) => {
            cbor::write_variant(w, "TOKEN_DECLARE")?;
            encode_record_tmp_req_token_declare(w, record)
        }
        tmp_request::TmpRequest::TOKENUNDECLARE(record) => {
            cbor::write_variant(w, "TOKEN_UNDECLARE")?;
            encode_record_tmp_req_token_undeclare(w, record)
        }
    }
}

/// Refuse a value of `tmp_request` whose case's record has no encoding.
fn check_union_tmp_request(value: &tmp_request::TmpRequest::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    match value {
        tmp_request::TmpRequest::SESSIONOPEN(_) => Ok(()),
        tmp_request::TmpRequest::SESSIONCLOSE(_) => Ok(()),
        tmp_request::TmpRequest::SESSIONZID(_) => Ok(()),
        tmp_request::TmpRequest::TIMESTAMPNEW(_) => Ok(()),
        tmp_request::TmpRequest::KEYEXPRDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::KEYEXPRUNDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::PUBLISHERDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::PUBLISHERUNDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::PUBLISHERPUT(record) => check_record_tmp_req_publisher_put(record),
        tmp_request::TmpRequest::PUBLISHERDELETE(record) => check_record_tmp_req_publisher_delete(record),
        tmp_request::TmpRequest::SESSIONPUT(record) => check_record_tmp_req_session_put(record),
        tmp_request::TmpRequest::SESSIONDELETE(_) => Ok(()),
        tmp_request::TmpRequest::SUBSCRIBERDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::SUBSCRIBERUNDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::QUERYABLEDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::QUERYABLEUNDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::QUERYREPLY(record) => check_record_tmp_req_query_reply(record),
        tmp_request::TmpRequest::QUERYEND(_) => Ok(()),
        tmp_request::TmpRequest::GET(record) => check_record_tmp_req_get(record),
        tmp_request::TmpRequest::TOKENDECLARE(_) => Ok(()),
        tmp_request::TmpRequest::TOKENUNDECLARE(_) => Ok(()),
    }
}

/// Read one record of the event schema `tmp_req_session_open` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_session_open(c: &mut SceCursor<'_>) -> Result<tmp_req_session_open::TmpReqSessionOpenPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session_mode: Option<tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode> = None;
    let mut held_connect_to: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_listen_on: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_max_message_size: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session_mode" => {
                // A key given twice is not one map entry.
                if held_session_mode.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session_mode = Some(tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "connect_to" => {
                // A key given twice is not one map entry.
                if held_connect_to.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_connect_to = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "listen_on" => {
                // A key given twice is not one map entry.
                if held_listen_on.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_listen_on = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "max_message_size" => {
                // A key given twice is not one map entry.
                if held_max_message_size.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_max_message_size = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_session_open::TmpReqSessionOpenPayload {
        session_mode: held_session_mode.ok_or(CodecError::CborRequiredKeyMissing)?,
        connect_to: held_connect_to,
        listen_on: held_listen_on,
        max_message_size: held_max_message_size,
    })
}

/// Write one record of `tmp_req_session_open` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_session_open<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_session_open::TmpReqSessionOpenPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 1;
    if record.connect_to.is_some() {
        count += 1;
    }
    if record.listen_on.is_some() {
        count += 1;
    }
    if record.max_message_size.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    if let Some(value) = &record.listen_on {
        cbor::write_text(w, "listen_on")?;
        cbor::write_text(w, value.as_str())?;
    }
    if let Some(value) = &record.connect_to {
        cbor::write_text(w, "connect_to")?;
        cbor::write_text(w, value.as_str())?;
    }
    cbor::write_text(w, "session_mode")?;
    cbor::write_uint(w, u64::from(record.session_mode.to_underlying()))?;
    if let Some(value) = &record.max_message_size {
        cbor::write_text(w, "max_message_size")?;
        cbor::write_uint(w, *value)?;
    }
    Ok(())
}

/// Read one record of the event schema `tmp_req_session_close` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_session_close(c: &mut SceCursor<'_>) -> Result<tmp_req_session_close::TmpReqSessionClosePayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_session_close::TmpReqSessionClosePayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_session_close` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_session_close<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_session_close::TmpReqSessionClosePayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_session_zid` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_session_zid(c: &mut SceCursor<'_>) -> Result<tmp_req_session_zid::TmpReqSessionZidPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_session_zid::TmpReqSessionZidPayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_session_zid` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_session_zid<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_session_zid::TmpReqSessionZidPayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_timestamp_new` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_timestamp_new(c: &mut SceCursor<'_>) -> Result<tmp_req_timestamp_new::TmpReqTimestampNewPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_timestamp_new::TmpReqTimestampNewPayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_timestamp_new` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_timestamp_new<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_timestamp_new::TmpReqTimestampNewPayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_keyexpr_declare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_keyexpr_declare(c: &mut SceCursor<'_>) -> Result<tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_keyexpr_declare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_keyexpr_declare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_keyexpr_undeclare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_keyexpr_undeclare(c: &mut SceCursor<'_>) -> Result<tmp_req_keyexpr_undeclare::TmpReqKeyexprUndeclarePayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_keyexpr: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_keyexpr_undeclare::TmpReqKeyexprUndeclarePayload {
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_keyexpr_undeclare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_keyexpr_undeclare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_keyexpr_undeclare::TmpReqKeyexprUndeclarePayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "keyexpr")?;
    cbor::write_uint(w, record.keyexpr)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_publisher_declare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_publisher_declare(c: &mut SceCursor<'_>) -> Result<tmp_req_publisher_declare::TmpReqPublisherDeclarePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_priority: Option<u64> = None;
    let mut held_congestion: Option<tmp_req_publisher_declare_congestion::TmpReqPublisherDeclareCongestion> = None;
    let mut held_express: Option<bool> = None;
    let mut held_reliability: Option<tmp_req_publisher_declare_reliability::TmpReqPublisherDeclareReliability> = None;
    let mut held_advanced: Option<bool> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            "priority" => {
                // A key given twice is not one map entry.
                if held_priority.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_priority = Some(cbor::read_uint(c)?);
            }
            "congestion" => {
                // A key given twice is not one map entry.
                if held_congestion.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_congestion = Some(tmp_req_publisher_declare_congestion::TmpReqPublisherDeclareCongestion::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "express" => {
                // A key given twice is not one map entry.
                if held_express.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_express = Some(cbor::read_bool(c)?);
            }
            "reliability" => {
                // A key given twice is not one map entry.
                if held_reliability.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_reliability = Some(tmp_req_publisher_declare_reliability::TmpReqPublisherDeclareReliability::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "advanced" => {
                // A key given twice is not one map entry.
                if held_advanced.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_advanced = Some(cbor::read_bool(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_publisher_declare::TmpReqPublisherDeclarePayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
        priority: held_priority,
        congestion: held_congestion,
        express: held_express,
        reliability: held_reliability,
        advanced: held_advanced,
    })
}

/// Write one record of `tmp_req_publisher_declare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_publisher_declare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_publisher_declare::TmpReqPublisherDeclarePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
    if record.priority.is_some() {
        count += 1;
    }
    if record.congestion.is_some() {
        count += 1;
    }
    if record.express.is_some() {
        count += 1;
    }
    if record.reliability.is_some() {
        count += 1;
    }
    if record.advanced.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    if let Some(value) = &record.express {
        cbor::write_text(w, "express")?;
        cbor::write_bool(w, *value)?;
    }
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    if let Some(value) = &record.advanced {
        cbor::write_text(w, "advanced")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.priority {
        cbor::write_text(w, "priority")?;
        cbor::write_uint(w, *value)?;
    }
    if let Some(value) = &record.congestion {
        cbor::write_text(w, "congestion")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    if let Some(value) = &record.reliability {
        cbor::write_text(w, "reliability")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    Ok(())
}

/// Read one record of the event schema `tmp_req_publisher_undeclare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_publisher_undeclare(c: &mut SceCursor<'_>) -> Result<tmp_req_publisher_undeclare::TmpReqPublisherUndeclarePayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_publisher: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "publisher" => {
                // A key given twice is not one map entry.
                if held_publisher.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_publisher = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_publisher_undeclare::TmpReqPublisherUndeclarePayload {
        publisher: held_publisher.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_publisher_undeclare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_publisher_undeclare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_publisher_undeclare::TmpReqPublisherUndeclarePayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "publisher")?;
    cbor::write_uint(w, record.publisher)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_publisher_put` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_publisher_put(c: &mut SceCursor<'_>) -> Result<tmp_req_publisher_put::TmpReqPublisherPutPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_publisher: Option<u64> = None;
    let mut held_payload: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_encoding: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_attachment: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_timestamp_time: Option<u64> = None;
    let mut held_timestamp_id: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "publisher" => {
                // A key given twice is not one map entry.
                if held_publisher.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_publisher = Some(cbor::read_uint(c)?);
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
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_publisher_put::TmpReqPublisherPutPayload {
        publisher: held_publisher.ok_or(CodecError::CborRequiredKeyMissing)?,
        payload: held_payload.ok_or(CodecError::CborRequiredKeyMissing)?,
        encoding: held_encoding,
        attachment: held_attachment,
        timestamp_time: held_timestamp_time,
        timestamp_id: held_timestamp_id,
    })
}

/// Write one record of `tmp_req_publisher_put` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_publisher_put<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_publisher_put::TmpReqPublisherPutPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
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
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "payload")?;
    cbor::write_bytes(w, record.payload.as_slice())?;
    if let Some(value) = &record.encoding {
        cbor::write_text(w, "encoding")?;
        cbor::write_text(w, value.as_str())?;
    }
    cbor::write_text(w, "publisher")?;
    cbor::write_uint(w, record.publisher)?;
    if let Some(value) = &record.attachment {
        cbor::write_text(w, "attachment")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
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

/// Refuse a record of `tmp_req_publisher_put` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_req_publisher_put(record: &tmp_req_publisher_put::TmpReqPublisherPutPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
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

/// Read one record of the event schema `tmp_req_publisher_delete` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_publisher_delete(c: &mut SceCursor<'_>) -> Result<tmp_req_publisher_delete::TmpReqPublisherDeletePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_publisher: Option<u64> = None;
    let mut held_attachment: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_timestamp_time: Option<u64> = None;
    let mut held_timestamp_id: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "publisher" => {
                // A key given twice is not one map entry.
                if held_publisher.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_publisher = Some(cbor::read_uint(c)?);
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
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_publisher_delete::TmpReqPublisherDeletePayload {
        publisher: held_publisher.ok_or(CodecError::CborRequiredKeyMissing)?,
        attachment: held_attachment,
        timestamp_time: held_timestamp_time,
        timestamp_id: held_timestamp_id,
    })
}

/// Write one record of `tmp_req_publisher_delete` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_publisher_delete<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_publisher_delete::TmpReqPublisherDeletePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 1;
    if record.attachment.is_some() {
        count += 1;
    }
    if record.timestamp_time.is_some() {
        count += 1;
    }
    if record.timestamp_id.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "publisher")?;
    cbor::write_uint(w, record.publisher)?;
    if let Some(value) = &record.attachment {
        cbor::write_text(w, "attachment")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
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

/// Refuse a record of `tmp_req_publisher_delete` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_req_publisher_delete(record: &tmp_req_publisher_delete::TmpReqPublisherDeletePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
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

/// Read one record of the event schema `tmp_req_session_put` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_session_put(c: &mut SceCursor<'_>) -> Result<tmp_req_session_put::TmpReqSessionPutPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_payload: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_encoding: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_attachment: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_priority: Option<u64> = None;
    let mut held_congestion: Option<tmp_req_session_put_congestion::TmpReqSessionPutCongestion> = None;
    let mut held_express: Option<bool> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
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
            "priority" => {
                // A key given twice is not one map entry.
                if held_priority.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_priority = Some(cbor::read_uint(c)?);
            }
            "congestion" => {
                // A key given twice is not one map entry.
                if held_congestion.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_congestion = Some(tmp_req_session_put_congestion::TmpReqSessionPutCongestion::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "express" => {
                // A key given twice is not one map entry.
                if held_express.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_express = Some(cbor::read_bool(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_session_put::TmpReqSessionPutPayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
        payload: held_payload.ok_or(CodecError::CborRequiredKeyMissing)?,
        encoding: held_encoding,
        attachment: held_attachment,
        priority: held_priority,
        congestion: held_congestion,
        express: held_express,
    })
}

/// Write one record of `tmp_req_session_put` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_session_put<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_session_put::TmpReqSessionPutPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 3;
    if record.encoding.is_some() {
        count += 1;
    }
    if record.attachment.is_some() {
        count += 1;
    }
    if record.priority.is_some() {
        count += 1;
    }
    if record.congestion.is_some() {
        count += 1;
    }
    if record.express.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    if let Some(value) = &record.express {
        cbor::write_text(w, "express")?;
        cbor::write_bool(w, *value)?;
    }
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "payload")?;
    cbor::write_bytes(w, record.payload.as_slice())?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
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
    if let Some(value) = &record.congestion {
        cbor::write_text(w, "congestion")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    Ok(())
}

/// Refuse a record of `tmp_req_session_put` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_req_session_put(record: &tmp_req_session_put::TmpReqSessionPutPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    if record.payload.len() > 4096 {
        return Err(CodecError::CborOutOfRange);
    }
    if let Some(value) = &record.attachment {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    Ok(())
}

/// Read one record of the event schema `tmp_req_session_delete` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_session_delete(c: &mut SceCursor<'_>) -> Result<tmp_req_session_delete::TmpReqSessionDeletePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_session_delete::TmpReqSessionDeletePayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_session_delete` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_session_delete<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_session_delete::TmpReqSessionDeletePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_subscriber_declare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_subscriber_declare(c: &mut SceCursor<'_>) -> Result<tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_locality: Option<tmp_req_subscriber_declare_locality::TmpReqSubscriberDeclareLocality> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            "locality" => {
                // A key given twice is not one map entry.
                if held_locality.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_locality = Some(tmp_req_subscriber_declare_locality::TmpReqSubscriberDeclareLocality::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
        locality: held_locality,
    })
}

/// Write one record of `tmp_req_subscriber_declare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_subscriber_declare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
    if record.locality.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    if let Some(value) = &record.locality {
        cbor::write_text(w, "locality")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    Ok(())
}

/// Read one record of the event schema `tmp_req_subscriber_undeclare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_subscriber_undeclare(c: &mut SceCursor<'_>) -> Result<tmp_req_subscriber_undeclare::TmpReqSubscriberUndeclarePayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_subscriber: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "subscriber" => {
                // A key given twice is not one map entry.
                if held_subscriber.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_subscriber = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_subscriber_undeclare::TmpReqSubscriberUndeclarePayload {
        subscriber: held_subscriber.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_subscriber_undeclare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_subscriber_undeclare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_subscriber_undeclare::TmpReqSubscriberUndeclarePayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "subscriber")?;
    cbor::write_uint(w, record.subscriber)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_queryable_declare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_queryable_declare(c: &mut SceCursor<'_>) -> Result<tmp_req_queryable_declare::TmpReqQueryableDeclarePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_complete: Option<bool> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            "complete" => {
                // A key given twice is not one map entry.
                if held_complete.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_complete = Some(cbor::read_bool(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_queryable_declare::TmpReqQueryableDeclarePayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
        complete: held_complete,
    })
}

/// Write one record of `tmp_req_queryable_declare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_queryable_declare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_queryable_declare::TmpReqQueryableDeclarePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
    if record.complete.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    if let Some(value) = &record.complete {
        cbor::write_text(w, "complete")?;
        cbor::write_bool(w, *value)?;
    }
    Ok(())
}

/// Read one record of the event schema `tmp_req_queryable_undeclare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_queryable_undeclare(c: &mut SceCursor<'_>) -> Result<tmp_req_queryable_undeclare::TmpReqQueryableUndeclarePayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_queryable: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "queryable" => {
                // A key given twice is not one map entry.
                if held_queryable.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_queryable = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_queryable_undeclare::TmpReqQueryableUndeclarePayload {
        queryable: held_queryable.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_queryable_undeclare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_queryable_undeclare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_queryable_undeclare::TmpReqQueryableUndeclarePayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "queryable")?;
    cbor::write_uint(w, record.queryable)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_query_reply` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_query_reply(c: &mut SceCursor<'_>) -> Result<tmp_req_query_reply::TmpReqQueryReplyPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_query: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_payload: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_is_error: Option<bool> = None;
    let mut held_sample_kind: Option<tmp_req_query_reply_sample_kind::TmpReqQueryReplySampleKind> = None;
    let mut held_attachment: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "query" => {
                // A key given twice is not one map entry.
                if held_query.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_query = Some(cbor::read_uint(c)?);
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
            "sample_kind" => {
                // A key given twice is not one map entry.
                if held_sample_kind.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_sample_kind = Some(tmp_req_query_reply_sample_kind::TmpReqQueryReplySampleKind::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "attachment" => {
                // A key given twice is not one map entry.
                if held_attachment.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_attachment = Some(::sce_forge_runtime::codec::SceBytes::<4096, ::sce_forge_runtime::portable::Inline>::from_slice(cbor::read_bytes(c, Some(4096))?)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_query_reply::TmpReqQueryReplyPayload {
        query: held_query.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr,
        payload: held_payload.ok_or(CodecError::CborRequiredKeyMissing)?,
        is_error: held_is_error,
        sample_kind: held_sample_kind,
        attachment: held_attachment,
    })
}

/// Write one record of `tmp_req_query_reply` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_query_reply<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_query_reply::TmpReqQueryReplyPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
    if record.keyexpr.is_some() {
        count += 1;
    }
    if record.is_error.is_some() {
        count += 1;
    }
    if record.sample_kind.is_some() {
        count += 1;
    }
    if record.attachment.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    cbor::write_text(w, "query")?;
    cbor::write_uint(w, record.query)?;
    if let Some(value) = &record.keyexpr {
        cbor::write_text(w, "keyexpr")?;
        cbor::write_text(w, value.as_str())?;
    }
    cbor::write_text(w, "payload")?;
    cbor::write_bytes(w, record.payload.as_slice())?;
    if let Some(value) = &record.is_error {
        cbor::write_text(w, "is_error")?;
        cbor::write_bool(w, *value)?;
    }
    if let Some(value) = &record.attachment {
        cbor::write_text(w, "attachment")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
    if let Some(value) = &record.sample_kind {
        cbor::write_text(w, "sample_kind")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    Ok(())
}

/// Refuse a record of `tmp_req_query_reply` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_req_query_reply(record: &tmp_req_query_reply::TmpReqQueryReplyPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    if record.payload.len() > 4096 {
        return Err(CodecError::CborOutOfRange);
    }
    if let Some(value) = &record.attachment {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    Ok(())
}

/// Read one record of the event schema `tmp_req_query_end` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_query_end(c: &mut SceCursor<'_>) -> Result<tmp_req_query_end::TmpReqQueryEndPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_query: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "query" => {
                // A key given twice is not one map entry.
                if held_query.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_query = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_query_end::TmpReqQueryEndPayload {
        query: held_query.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_query_end` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_query_end<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_query_end::TmpReqQueryEndPayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "query")?;
    cbor::write_uint(w, record.query)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_get` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_get(c: &mut SceCursor<'_>) -> Result<tmp_req_get::TmpReqGetPayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_selector: Option<::sce_forge_runtime::codec::SceString<255, ::sce_forge_runtime::portable::Inline>> = None;
    let mut held_target: Option<tmp_req_get_target::TmpReqGetTarget> = None;
    let mut held_consolidation: Option<tmp_req_get_consolidation::TmpReqGetConsolidation> = None;
    let mut held_query_timeout: Option<u64> = None;
    let mut held_payload: Option<::sce_forge_runtime::codec::SceBytes<4096, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            "selector" => {
                // A key given twice is not one map entry.
                if held_selector.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_selector = Some(::sce_forge_runtime::codec::SceString::<255, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(255))?)?);
            }
            "target" => {
                // A key given twice is not one map entry.
                if held_target.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_target = Some(tmp_req_get_target::TmpReqGetTarget::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "consolidation" => {
                // A key given twice is not one map entry.
                if held_consolidation.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_consolidation = Some(tmp_req_get_consolidation::TmpReqGetConsolidation::from_underlying(cbor::read_uint_upto(c, u64::from(u8::MAX))? as u8).ok_or(CodecError::UndeclaredEnumValue)?);
            }
            "query_timeout" => {
                // A key given twice is not one map entry.
                if held_query_timeout.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_query_timeout = Some(cbor::read_uint(c)?);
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
    Ok(tmp_req_get::TmpReqGetPayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        selector: held_selector.ok_or(CodecError::CborRequiredKeyMissing)?,
        target: held_target,
        consolidation: held_consolidation,
        query_timeout: held_query_timeout,
        payload: held_payload,
    })
}

/// Write one record of `tmp_req_get` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_get<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_get::TmpReqGetPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    let mut count: u64 = 2;
    if record.target.is_some() {
        count += 1;
    }
    if record.consolidation.is_some() {
        count += 1;
    }
    if record.query_timeout.is_some() {
        count += 1;
    }
    if record.payload.is_some() {
        count += 1;
    }
    cbor::write_map_head(w, count)?;
    if let Some(value) = &record.target {
        cbor::write_text(w, "target")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    if let Some(value) = &record.payload {
        cbor::write_text(w, "payload")?;
        cbor::write_bytes(w, value.as_slice())?;
    }
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    cbor::write_text(w, "selector")?;
    cbor::write_text(w, record.selector.as_str())?;
    if let Some(value) = &record.consolidation {
        cbor::write_text(w, "consolidation")?;
        cbor::write_uint(w, u64::from(value.to_underlying()))?;
    }
    if let Some(value) = &record.query_timeout {
        cbor::write_text(w, "query_timeout")?;
        cbor::write_uint(w, *value)?;
    }
    Ok(())
}

/// Refuse a record of `tmp_req_get` that its unit holds and no encoding
/// carries: a list below its lower count, a byte string past its bound.
fn check_record_tmp_req_get(record: &tmp_req_get::TmpReqGetPayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), CodecError> {
    if let Some(value) = &record.payload {
        if value.len() > 4096 {
            return Err(CodecError::CborOutOfRange);
        }
    }
    Ok(())
}

/// Read one record of the event schema `tmp_req_token_declare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_token_declare(c: &mut SceCursor<'_>) -> Result<tmp_req_token_declare::TmpReqTokenDeclarePayload::<::sce_forge_runtime::portable::Inline>, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_session: Option<u64> = None;
    let mut held_keyexpr: Option<::sce_forge_runtime::codec::SceString<1024, ::sce_forge_runtime::portable::Inline>> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "session" => {
                // A key given twice is not one map entry.
                if held_session.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_session = Some(cbor::read_uint(c)?);
            }
            "keyexpr" => {
                // A key given twice is not one map entry.
                if held_keyexpr.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_keyexpr = Some(::sce_forge_runtime::codec::SceString::<1024, ::sce_forge_runtime::portable::Inline>::from_text(cbor::read_text(c, Some(1024))?)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_token_declare::TmpReqTokenDeclarePayload {
        session: held_session.ok_or(CodecError::CborRequiredKeyMissing)?,
        keyexpr: held_keyexpr.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_token_declare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_token_declare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_token_declare::TmpReqTokenDeclarePayload::<::sce_forge_runtime::portable::Inline>) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "keyexpr")?;
    cbor::write_text(w, record.keyexpr.as_str())?;
    cbor::write_text(w, "session")?;
    cbor::write_uint(w, record.session)?;
    Ok(())
}

/// Read one record of the event schema `tmp_req_token_undeclare` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_req_token_undeclare(c: &mut SceCursor<'_>) -> Result<tmp_req_token_undeclare::TmpReqTokenUndeclarePayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_token: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "token" => {
                // A key given twice is not one map entry.
                if held_token.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_token = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_req_token_undeclare::TmpReqTokenUndeclarePayload {
        token: held_token.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_req_token_undeclare` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_req_token_undeclare<S: SceSink + ?Sized>(w: &mut S, record: &tmp_req_token_undeclare::TmpReqTokenUndeclarePayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "token")?;
    cbor::write_uint(w, record.token)?;
    Ok(())
}

/// Read one record of the event schema `tmp_msg_reset` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_reset(c: &mut SceCursor<'_>) -> Result<tmp_msg_reset::TmpMsgResetPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_sequence_number: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "sequence_number" => {
                // A key given twice is not one map entry.
                if held_sequence_number.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_sequence_number = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_reset::TmpMsgResetPayload {
        sequence_number: held_sequence_number.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_msg_reset` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_reset<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_reset::TmpMsgResetPayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 1)?;
    cbor::write_text(w, "sequence_number")?;
    cbor::write_uint(w, record.sequence_number)?;
    Ok(())
}

/// Read one record of the event schema `tmp_msg_run_procedure` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_msg_run_procedure(c: &mut SceCursor<'_>) -> Result<tmp_msg_run_procedure::TmpMsgRunProcedurePayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_sequence_number: Option<u64> = None;
    let mut held_compound: Option<tmp_compound::TmpCompound> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "sequence_number" => {
                // A key given twice is not one map entry.
                if held_sequence_number.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_sequence_number = Some(cbor::read_uint(c)?);
            }
            "compound" => {
                // A key given twice is not one map entry.
                if held_compound.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_compound = Some(decode_union_tmp_compound(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_msg_run_procedure::TmpMsgRunProcedurePayload {
        sequence_number: held_sequence_number.ok_or(CodecError::CborRequiredKeyMissing)?,
        compound: held_compound.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_msg_run_procedure` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_msg_run_procedure<S: SceSink + ?Sized>(w: &mut S, record: &tmp_msg_run_procedure::TmpMsgRunProcedurePayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 2)?;
    cbor::write_text(w, "compound")?;
    encode_union_tmp_compound(w, &record.compound)?;
    cbor::write_text(w, "sequence_number")?;
    cbor::write_uint(w, record.sequence_number)?;
    Ok(())
}

/// Read one value of the union `tmp_compound` from `c`: a map of exactly one entry,
/// judged for its count before its key is read, keyed by a case's variant
/// name, whose value is the case's record or a map of no field it declares.
fn decode_union_tmp_compound(c: &mut SceCursor<'_>) -> Result<tmp_compound::TmpCompound, CodecError> {
    match cbor::read_variant(c, &["periodic_put"])? {
        0 => Ok(tmp_compound::TmpCompound::PeriodicPut(decode_record_tmp_proc_periodic_put(c)?)),
        _ => Err(CodecError::CborUnknownVariant),
    }
}

/// Write one value of the union `tmp_compound`: the map of one entry its case's
/// variant name keys, then the case's record or the empty map.
fn encode_union_tmp_compound<S: SceSink + ?Sized>(w: &mut S, value: &tmp_compound::TmpCompound) -> Result<(), S::Error> {
    match value {
        tmp_compound::TmpCompound::PeriodicPut(record) => {
            cbor::write_variant(w, "periodic_put")?;
            encode_record_tmp_proc_periodic_put(w, record)
        }
    }
}

/// Read one record of the event schema `tmp_proc_periodic_put` from `c`, into the payload
/// type the schema's own unit declares: one CBOR map of its present fields,
/// each under its id as text (docs/adr/0101, section 2.1). Its keys in any
/// order, a key the schema does not declare skipped whole, a key given twice
/// and a field that is not optional missing refused, and a value of no field's
/// type refused.
fn decode_record_tmp_proc_periodic_put(c: &mut SceCursor<'_>) -> Result<tmp_proc_periodic_put::TmpProcPeriodicPutPayload, CodecError> {
    let count = cbor::read_map_len(c)?;
    let mut held_publisher: Option<u64> = None;
    let mut held_count: Option<u64> = None;
    let mut held_period_us: Option<u64> = None;
    let mut held_payload_size: Option<u64> = None;
    for _ in 0..count {
        match cbor::read_text(c, None)? {
            "publisher" => {
                // A key given twice is not one map entry.
                if held_publisher.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_publisher = Some(cbor::read_uint(c)?);
            }
            "count" => {
                // A key given twice is not one map entry.
                if held_count.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_count = Some(cbor::read_uint(c)?);
            }
            "period_us" => {
                // A key given twice is not one map entry.
                if held_period_us.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_period_us = Some(cbor::read_uint(c)?);
            }
            "payload_size" => {
                // A key given twice is not one map entry.
                if held_payload_size.is_some() {
                    return Err(CodecError::CborDuplicateKey);
                }
                held_payload_size = Some(cbor::read_uint(c)?);
            }
            _ => cbor::skip(c)?,
        }
    }
    Ok(tmp_proc_periodic_put::TmpProcPeriodicPutPayload {
        publisher: held_publisher.ok_or(CodecError::CborRequiredKeyMissing)?,
        count: held_count.ok_or(CodecError::CborRequiredKeyMissing)?,
        period_us: held_period_us.ok_or(CodecError::CborRequiredKeyMissing)?,
        payload_size: held_payload_size.ok_or(CodecError::CborRequiredKeyMissing)?,
    })
}

/// Write one record of `tmp_proc_periodic_put` as one map of its present fields, the keys
/// in the order RFC 8949 §4.2.1 sorts their encodings: a shorter key first.
fn encode_record_tmp_proc_periodic_put<S: SceSink + ?Sized>(w: &mut S, record: &tmp_proc_periodic_put::TmpProcPeriodicPutPayload) -> Result<(), S::Error> {
    cbor::write_map_head(w, 4)?;
    cbor::write_text(w, "count")?;
    cbor::write_uint(w, record.count)?;
    cbor::write_text(w, "period_us")?;
    cbor::write_uint(w, record.period_us)?;
    cbor::write_text(w, "publisher")?;
    cbor::write_uint(w, record.publisher)?;
    cbor::write_text(w, "payload_size")?;
    cbor::write_uint(w, record.payload_size)?;
    Ok(())
}


/// One CBOR map (SCE_FORGE.md §4.6.1). Decode takes the keys in any order
/// and skips one this codec does not declare; encode writes the entries
/// present in ascending key order, every head in its shortest form.
// pub API: codecs are intended for cross-crate consumption (SCE_FORGE.md
// §6 codec), so an unused field is not dead code.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct TmpLower {
    /// Map key 0, required.
    pub pdu: tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline>,
}

/// What the codec's wire is written through, as every codec has: a map's value
/// stores nothing and takes no profile, so it is this type (docs/adr/0077 §7).
#[allow(dead_code)]
pub type TmpLowerWire = TmpLower;

#[allow(dead_code)]
impl TmpLower {
    // No `new`: a required record or union has no value by default, so a
    // value of this map is made with every required entry stated.

    /// Decode one map from `cursor`. On success the cursor advances past it;
    /// on any refusal the cursor is left untouched.
    pub fn decode(cursor: &mut SceCursor<'_>) -> Result<Self, CodecError> {
        let mut c = *cursor;
        let count = cbor::read_map_len(&mut c)?;
        let mut pdu: Option<tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline>> = None;
        for _ in 0..count {
            match cbor::read_uint(&mut c)? {
                0 => {
                    // A key given twice is not one map entry.
                    if pdu.is_some() {
                        return Err(CodecError::CborDuplicateKey);
                    }
                    pdu = Some(decode_union_tmp_lower_pdu(&mut c)?);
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
/// What a value of `TmpLower` says: its entries. The count the map head holds
/// is not among them; `TmpLower` counts the entries present
/// ([`TmpLower::encode_form`]).
pub trait TmpLowerSource {
    /// The entry with key 0, required.
    fn pdu(&self) -> &tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline>;
}

impl<T: TmpLowerSource + ?Sized> TmpLowerSource for &T {
    fn pdu(&self) -> &tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline> {
        (**self).pdu()
    }
}

impl TmpLowerSource for TmpLower {
    fn pdu(&self) -> &tmp_lower_pdu::TmpLowerPdu::<::sce_forge_runtime::portable::Inline> {
        &self.pdu
    }
}

#[allow(dead_code)]
impl TmpLower {
    /// Encode what `src` says as one CBOR map into `w`: the entries present in
    /// ascending key order, every head in its shortest form. An entry past its
    /// declared bound is refused before the first byte is written.
    pub fn encode_form<S: TmpLowerSource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), CodecError> where CodecError: From<K::Error> {
        Self::count_source(src)?;
        Self::write_source(src, w)
    }

    /// [`Self::encode_form`] without the pre-pass a parent has already made.
    #[doc(hidden)]
    pub fn write_source<S: TmpLowerSource + ?Sized, K: SceSink>(src: &S, w: &mut K) -> Result<(), CodecError> where CodecError: From<K::Error> {
        let count: u64 = 1;
        cbor::write_map_head(w, count)?;
        let v = src.pdu();
        cbor::write_uint(w, 0)?;
        check_union_tmp_lower_pdu(v)?;
        encode_union_tmp_lower_pdu(w, v)?;
        Ok(())
    }

    /// The bytes [`Self::write_source`] writes for `src`, counted with
    /// nothing written.
    #[doc(hidden)]
    pub fn count_source<S: TmpLowerSource + ?Sized>(src: &S) -> Result<usize, CodecError> {
        let mut _c = ::sce_forge_runtime::codec::CountSink::new();
        Self::write_source(src, &mut _c)?;
        Ok(_c.len())
    }
}

impl<S: TmpLowerSource + ?Sized> ::sce_forge_runtime::codec::SourceWrite<S> for TmpLower {
    type Error<E> = CodecError;

    fn write<K: SceSink>(src: &S, w: &mut K) -> Result<(), CodecError> where CodecError: From<K::Error> {
        Self::write_source(src, w)
    }
}

#[allow(dead_code)]
impl TmpLower {
    /// The size of the frame [`Self::encode_form`] writes for `src`, found
    /// with nothing written, or the refusal that encode would give. The result
    /// writes the frame into a window of exactly that size and cannot fail.
    pub fn measure<S: TmpLowerSource + ?Sized>(src: &S) -> Result<::sce_forge_runtime::codec::Measured<'_, Self, S>, CodecError> {
        ::sce_forge_runtime::codec::measure(src)
    }

    /// Write `src` into `window` in one pass and return the bytes it is, for a
    /// window as large as the caller can spare. On an error the window holds a
    /// prefix to discard; see [`::sce_forge_runtime::codec::write_window`].
    pub fn write_window<S: TmpLowerSource + ?Sized>(src: &S, window: &mut [u8]) -> Result<usize, CodecError> {
        let mut sink = ::sce_forge_runtime::codec::SliceSink::new(window);
        Self::write_source(src, &mut sink)?;
        Ok(sink.position())
    }
}