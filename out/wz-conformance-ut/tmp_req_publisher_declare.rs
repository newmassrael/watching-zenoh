// SCE-GENERATED — DO NOT EDIT
// source-hash: 96fc3347c3537c4b1b9484512173933840c05a82775afc5c06cf77a3ac7cdccb
// source: tmp_req_publisher_declare.scxml
// SCE-MAP: tmp_req_publisher_declare.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: tmp.req_publisher_declare
// Do not edit — regenerate from the source SCXML file.

use super::tmp_req_publisher_declare_congestion;
use super::tmp_req_publisher_declare_reliability;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x96fc3347c3537c4b;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "tmp.req_publisher_declare";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most UTF-8 bytes `keyexpr` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const KEYEXPR_MAX_SIZE: u32 = 1024;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 6307;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_req_publisher_declare:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_req_publisher_declare:1\",\"x-sce-source-hash\":\"96fc3347c3537c4b1b9484512173933840c05a82775afc5c06cf77a3ac7cdccb\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"priority\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"congestion\":{\"anyOf\":[{\"enum\":[\"drop\",\"block\"]},{\"type\":\"null\"}]},\"express\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"reliability\":{\"anyOf\":[{\"enum\":[\"reliable\",\"best_effort\"]},{\"type\":\"null\"}]},\"advanced\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]}},\"required\":[\"session\",\"keyexpr\",\"priority\",\"congestion\",\"express\",\"reliability\",\"advanced\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, PartialEq)]
pub struct TmpReqPublisherDeclarePayload<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    pub session: u64,
    pub keyexpr: ::sce_forge_runtime::portable::SceString<1024, SceStorage>,
    pub priority: Option<u64>,
    pub congestion: Option<tmp_req_publisher_declare_congestion::TmpReqPublisherDeclareCongestion>,
    pub express: Option<bool>,
    pub reliability: Option<tmp_req_publisher_declare_reliability::TmpReqPublisherDeclareReliability>,
    pub advanced: Option<bool>,
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpReqPublisherDeclarePayload<SceStorage> {
    /// The same payload in the storage `R`, at the same bounds: each text, byte
    /// string and list it holds moved into `R`, which cannot fail, since both
    /// hold at most each bound (docs/adr/0086, section 16.3, item 3). What a
    /// value crosses by between a machine that holds it `Inline` and one that
    /// holds it `Heap`.
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpReqPublisherDeclarePayload<R> {
        TmpReqPublisherDeclarePayload {
            session: self.session,
            keyexpr: self.keyexpr.into_storage(),
            priority: self.priority,
            congestion: self.congestion,
            express: self.express,
            reliability: self.reliability,
            advanced: self.advanced,
        }
    }
}