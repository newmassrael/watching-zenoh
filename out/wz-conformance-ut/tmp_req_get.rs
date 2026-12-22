// SCE-GENERATED — DO NOT EDIT
// source-hash: 3493f9550bc8ce3d94c9e901b78cc53282d774198c3cdc9a34ac6156de8d16a8
// source: tmp_req_get.scxml
// SCE-MAP: tmp_req_get.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: tmp.req_get
// Do not edit — regenerate from the source SCXML file.

use super::tmp_req_get_target;
use super::tmp_req_get_consolidation;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x3493f9550bc8ce3d;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "tmp.req_get";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most UTF-8 bytes `selector` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const SELECTOR_MAX_SIZE: u32 = 255;
/// The most bytes `payload` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const PAYLOAD_MAX_SIZE: u32 = 4096;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 26266;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_req_get:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_req_get:1\",\"x-sce-source-hash\":\"3493f9550bc8ce3d94c9e901b78cc53282d774198c3cdc9a34ac6156de8d16a8\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"selector\":{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},\"target\":{\"anyOf\":[{\"enum\":[\"best_matching\",\"all_matching\",\"all_complete\"]},{\"type\":\"null\"}]},\"consolidation\":{\"anyOf\":[{\"enum\":[\"auto\",\"no_consolidation\",\"monotonic\",\"latest\"]},{\"type\":\"null\"}]},\"query_timeout\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"payload\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"session\",\"selector\",\"target\",\"consolidation\",\"query_timeout\",\"payload\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, PartialEq)]
pub struct TmpReqGetPayload<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    pub session: u64,
    pub selector: ::sce_forge_runtime::portable::SceString<255, SceStorage>,
    pub target: Option<tmp_req_get_target::TmpReqGetTarget>,
    pub consolidation: Option<tmp_req_get_consolidation::TmpReqGetConsolidation>,
    pub query_timeout: Option<u64>,
    pub payload: Option<::sce_forge_runtime::portable::SceBytes<4096, SceStorage>>,
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpReqGetPayload<SceStorage> {
    /// The same payload in the storage `R`, at the same bounds: each text, byte
    /// string and list it holds moved into `R`, which cannot fail, since both
    /// hold at most each bound (docs/adr/0086, section 16.3, item 3). What a
    /// value crosses by between a machine that holds it `Inline` and one that
    /// holds it `Heap`.
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpReqGetPayload<R> {
        TmpReqGetPayload {
            session: self.session,
            selector: self.selector.into_storage(),
            target: self.target,
            consolidation: self.consolidation,
            query_timeout: self.query_timeout,
            payload: self.payload.map(|sce_present| sce_present.into_storage()),
        }
    }
}