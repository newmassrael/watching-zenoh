// SCE-GENERATED — DO NOT EDIT
// source-hash: 68676cbdf4dc9a4e767ba73c5af4f61ff7e3a7559468638213044d8ad8d0a122
// source: tmp_req_session_open.scxml
// SCE-MAP: tmp_req_session_open.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: tmp.req_session_open
// Do not edit — regenerate from the source SCXML file.

use super::tmp_req_session_open_session_mode;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x68676cbdf4dc9a4e;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "tmp.req_session_open";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most UTF-8 bytes `connect_to` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const CONNECT_TO_MAX_SIZE: u32 = 255;
/// The most UTF-8 bytes `listen_on` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const LISTEN_ON_MAX_SIZE: u32 = 255;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 3116;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_req_session_open:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_req_session_open:1\",\"x-sce-source-hash\":\"68676cbdf4dc9a4e767ba73c5af4f61ff7e3a7559468638213044d8ad8d0a122\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"session_mode\":{\"enum\":[\"client\",\"peer\",\"router\"]},\"connect_to\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"listen_on\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]}},\"required\":[\"session_mode\",\"connect_to\",\"listen_on\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, PartialEq)]
pub struct TmpReqSessionOpenPayload<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    pub session_mode: tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode,
    pub connect_to: Option<::sce_forge_runtime::portable::SceString<255, SceStorage>>,
    pub listen_on: Option<::sce_forge_runtime::portable::SceString<255, SceStorage>>,
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpReqSessionOpenPayload<SceStorage> {
    /// The same payload in the storage `R`, at the same bounds: each text, byte
    /// string and list it holds moved into `R`, which cannot fail, since both
    /// hold at most each bound (docs/adr/0086, section 16.3, item 3). What a
    /// value crosses by between a machine that holds it `Inline` and one that
    /// holds it `Heap`.
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpReqSessionOpenPayload<R> {
        TmpReqSessionOpenPayload {
            session_mode: self.session_mode,
            connect_to: self.connect_to.map(|sce_present| sce_present.into_storage()),
            listen_on: self.listen_on.map(|sce_present| sce_present.into_storage()),
        }
    }
}