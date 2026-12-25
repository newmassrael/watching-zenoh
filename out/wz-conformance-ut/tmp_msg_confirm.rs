// SCE-GENERATED — DO NOT EDIT
// source-hash: 9c873c5948dc01c30becf06fea47596aa84bba1a45c5b7f2c076ca73e7c37e89
// source: tmp_msg_confirm.scxml
// SCE-MAP: tmp_msg_confirm.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: tmp.msg_confirm
// Do not edit — regenerate from the source SCXML file.

use super::tmp_result;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x9c873c5948dc01c3;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "tmp.msg_confirm";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most UTF-8 bytes `detail` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const DETAIL_MAX_SIZE: u32 = 255;
/// The most bytes `answer` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const ANSWER_MAX_SIZE: u32 = 4096;
/// The most bytes `timestamp_id` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const TIMESTAMP_ID_MAX_SIZE: u32 = 4096;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 50869;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_msg_confirm:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_msg_confirm:1\",\"x-sce-source-hash\":\"9c873c5948dc01c30becf06fea47596aa84bba1a45c5b7f2c076ca73e7c37e89\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"sequence_number\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"result\":{\"enum\":[\"ok\",\"unsupported\",\"invalid_argument\",\"unknown_handle\",\"timed_out\",\"failed\",\"resources_exhausted\",\"tmp_version\",\"statement_mismatch\",\"sequence\",\"malformed\"]},\"handle\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"detail\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"answer\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"timestamp_time\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"timestamp_id\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"sequence_number\",\"result\",\"handle\",\"detail\",\"answer\",\"timestamp_time\",\"timestamp_id\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, PartialEq)]
pub struct TmpMsgConfirmPayload<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    pub sequence_number: u64,
    pub result: tmp_result::TmpResult,
    pub handle: Option<u64>,
    pub detail: Option<::sce_forge_runtime::portable::SceString<255, SceStorage>>,
    pub answer: Option<::sce_forge_runtime::portable::SceBytes<4096, SceStorage>>,
    pub timestamp_time: Option<u64>,
    pub timestamp_id: Option<::sce_forge_runtime::portable::SceBytes<4096, SceStorage>>,
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpMsgConfirmPayload<SceStorage> {
    /// The same payload in the storage `R`, at the same bounds: each text, byte
    /// string and list it holds moved into `R`, which cannot fail, since both
    /// hold at most each bound (docs/adr/0086, section 16.3, item 3). What a
    /// value crosses by between a machine that holds it `Inline` and one that
    /// holds it `Heap`.
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpMsgConfirmPayload<R> {
        TmpMsgConfirmPayload {
            sequence_number: self.sequence_number,
            result: self.result,
            handle: self.handle,
            detail: self.detail.map(|sce_present| sce_present.into_storage()),
            answer: self.answer.map(|sce_present| sce_present.into_storage()),
            timestamp_time: self.timestamp_time,
            timestamp_id: self.timestamp_id.map(|sce_present| sce_present.into_storage()),
        }
    }
}