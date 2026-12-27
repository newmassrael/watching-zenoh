// SCE-GENERATED — DO NOT EDIT
// source-hash: 221f24c09ee85a6dc6d3bd0068531b69be69ad81195ac74ea4f11d93e1d7d941
// source: tmp_msg_hello_reply.scxml
// SCE-MAP: tmp_msg_hello_reply.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: tmp.msg_hello_reply
// Do not edit — regenerate from the source SCXML file.

use super::tmp_pics;
use super::tmp_result;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x221f24c09ee85a6d;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "tmp.msg_hello_reply";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most UTF-8 bytes `implementation` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const IMPLEMENTATION_MAX_SIZE: u32 = 255;
/// The most UTF-8 bytes `abi` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const ABI_MAX_SIZE: u32 = 255;
/// The most UTF-8 bytes `statement_digest` holds (the bound its type writes), as this build resolved it.
#[allow(dead_code)]
pub const STATEMENT_DIGEST_MAX_SIZE: u32 = 255;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 5336;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_msg_hello_reply:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_msg_hello_reply:1\",\"x-sce-source-hash\":\"221f24c09ee85a6dc6d3bd0068531b69be69ad81195ac74ea4f11d93e1d7d941\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"tmp_version\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"implementation\":{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},\"abi\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"statement_digest\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"pics\":{\"anyOf\":[{\"$ref\":\"#/$defs/tmp_pics\"},{\"type\":\"null\"}]},\"refusal\":{\"anyOf\":[{\"enum\":[\"ok\",\"unsupported\",\"invalid_argument\",\"unknown_handle\",\"timed_out\",\"failed\",\"resources_exhausted\",\"tmp_version\",\"statement_mismatch\",\"sequence\",\"malformed\"]},{\"type\":\"null\"}]}},\"required\":[\"tmp_version\",\"implementation\",\"abi\",\"statement_digest\",\"pics\",\"refusal\"],\"additionalProperties\":false,\"$defs\":{\"tmp_pics\":{\"type\":\"object\",\"properties\":{\"T_UNICAST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_MCAST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_INITIATOR\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ACCEPTOR\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_CLIENT\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_PEER\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_ROUTER\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_STREAM_LINK\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_DGRAM_LINK\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_COMPRESSION\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_PATCH\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_QOS\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_GIVES_UP\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_QUERY\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_QUERYABLE\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_TOKEN\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_INTEREST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_VERSION\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_FSN_RES\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_RID_RES\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_BATCH_UNICAST\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_BATCH_MCAST\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_LEASE\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_KA_PER_LEASE\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_FRAG_MAX\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]}},\"required\":[\"T_UNICAST\",\"T_MCAST\",\"T_INITIATOR\",\"T_ACCEPTOR\",\"T_ROLE_CLIENT\",\"T_ROLE_PEER\",\"T_ROLE_ROUTER\",\"T_STREAM_LINK\",\"T_DGRAM_LINK\",\"T_COMPRESSION\",\"T_PATCH\",\"T_QOS\",\"T_GIVES_UP\",\"N_QUERY\",\"N_QUERYABLE\",\"N_TOKEN\",\"N_INTEREST\",\"T_VERSION\",\"T_FSN_RES\",\"T_RID_RES\",\"T_BATCH_UNICAST\",\"T_BATCH_MCAST\",\"T_LEASE\",\"T_KA_PER_LEASE\",\"T_FRAG_MAX\"],\"additionalProperties\":false}}}";

#[derive(Debug, Clone, PartialEq)]
pub struct TmpMsgHelloReplyPayload<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    pub tmp_version: u64,
    pub implementation: ::sce_forge_runtime::portable::SceString<255, SceStorage>,
    pub abi: Option<::sce_forge_runtime::portable::SceString<255, SceStorage>>,
    pub statement_digest: Option<::sce_forge_runtime::portable::SceString<255, SceStorage>>,
    pub pics: Option<tmp_pics::TmpPicsPayload>,
    pub refusal: Option<tmp_result::TmpResult>,
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpMsgHelloReplyPayload<SceStorage> {
    /// The same payload in the storage `R`, at the same bounds: each text, byte
    /// string and list it holds moved into `R`, which cannot fail, since both
    /// hold at most each bound (docs/adr/0086, section 16.3, item 3). What a
    /// value crosses by between a machine that holds it `Inline` and one that
    /// holds it `Heap`.
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpMsgHelloReplyPayload<R> {
        TmpMsgHelloReplyPayload {
            tmp_version: self.tmp_version,
            implementation: self.implementation.into_storage(),
            abi: self.abi.map(|sce_present| sce_present.into_storage()),
            statement_digest: self.statement_digest.map(|sce_present| sce_present.into_storage()),
            pics: self.pics,
            refusal: self.refusal,
        }
    }
}