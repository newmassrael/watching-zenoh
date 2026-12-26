// SCE-GENERATED — DO NOT EDIT
// source-hash: e9429f773aa4a7bbf322611c727eed89d936ee8867b3cb37012e416d59d89d4f
// source: tmp_ind_sample.scxml
// SCE-MAP: tmp_ind_sample.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: tmp.ind_sample
// Do not edit — regenerate from the source SCXML file.

use super::tmp_ind_sample_sample_kind;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xe9429f773aa4a7bb;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "tmp.ind_sample";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most UTF-8 bytes `keyexpr` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const KEYEXPR_MAX_SIZE: u32 = 1024;
/// The most bytes `payload` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const PAYLOAD_MAX_SIZE: u32 = 4096;
/// The most UTF-8 bytes `encoding` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const ENCODING_MAX_SIZE: u32 = 255;
/// The most bytes `attachment` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const ATTACHMENT_MAX_SIZE: u32 = 4096;
/// The most bytes `timestamp_id` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const TIMESTAMP_ID_MAX_SIZE: u32 = 4096;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 81610;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_ind_sample:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_ind_sample:1\",\"x-sce-source-hash\":\"e9429f773aa4a7bbf322611c727eed89d936ee8867b3cb37012e416d59d89d4f\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"subscriber\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"sample_kind\":{\"enum\":[\"put\",\"delete\"]},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"encoding\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"attachment\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"timestamp_time\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"timestamp_id\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"priority\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]}},\"required\":[\"subscriber\",\"sample_kind\",\"keyexpr\",\"payload\",\"encoding\",\"attachment\",\"timestamp_time\",\"timestamp_id\",\"priority\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, PartialEq)]
pub struct TmpIndSamplePayload<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    pub subscriber: u64,
    pub sample_kind: tmp_ind_sample_sample_kind::TmpIndSampleSampleKind,
    pub keyexpr: ::sce_forge_runtime::portable::SceString<1024, SceStorage>,
    pub payload: ::sce_forge_runtime::portable::SceBytes<4096, SceStorage>,
    pub encoding: Option<::sce_forge_runtime::portable::SceString<255, SceStorage>>,
    pub attachment: Option<::sce_forge_runtime::portable::SceBytes<4096, SceStorage>>,
    pub timestamp_time: Option<u64>,
    pub timestamp_id: Option<::sce_forge_runtime::portable::SceBytes<4096, SceStorage>>,
    pub priority: Option<u64>,
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpIndSamplePayload<SceStorage> {
    /// The same payload in the storage `R`, at the same bounds: each text, byte
    /// string and list it holds moved into `R`, which cannot fail, since both
    /// hold at most each bound (docs/adr/0086, section 16.3, item 3). What a
    /// value crosses by between a machine that holds it `Inline` and one that
    /// holds it `Heap`.
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpIndSamplePayload<R> {
        TmpIndSamplePayload {
            subscriber: self.subscriber,
            sample_kind: self.sample_kind,
            keyexpr: self.keyexpr.into_storage(),
            payload: self.payload.into_storage(),
            encoding: self.encoding.map(|sce_present| sce_present.into_storage()),
            attachment: self.attachment.map(|sce_present| sce_present.into_storage()),
            timestamp_time: self.timestamp_time,
            timestamp_id: self.timestamp_id.map(|sce_present| sce_present.into_storage()),
            priority: self.priority,
        }
    }
}