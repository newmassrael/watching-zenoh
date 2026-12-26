// SCE-GENERATED — DO NOT EDIT
// source-hash: 94acf287b6f09101271077e377a6dbde7d7c55519a15907da66fdb738575e683
// source: tmp_pics.scxml
// SCE-MAP: tmp_pics.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: tmp.pics
// Do not edit — regenerate from the source SCXML file.


/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x94acf287b6f09101;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "tmp.pics";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 617;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_pics:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_pics:1\",\"x-sce-source-hash\":\"94acf287b6f09101271077e377a6dbde7d7c55519a15907da66fdb738575e683\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"T_UNICAST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_MCAST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_INITIATOR\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ACCEPTOR\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_CLIENT\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_PEER\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_ROUTER\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_STREAM_LINK\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_DGRAM_LINK\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_COMPRESSION\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_PATCH\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_QOS\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_GIVES_UP\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_QUERY\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_QUERYABLE\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_TOKEN\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_INTEREST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_VERSION\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_FSN_RES\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_RID_RES\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_BATCH_UNICAST\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_BATCH_MCAST\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_LEASE\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_KA_PER_LEASE\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_FRAG_MAX\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]}},\"required\":[\"T_UNICAST\",\"T_MCAST\",\"T_INITIATOR\",\"T_ACCEPTOR\",\"T_ROLE_CLIENT\",\"T_ROLE_PEER\",\"T_ROLE_ROUTER\",\"T_STREAM_LINK\",\"T_DGRAM_LINK\",\"T_COMPRESSION\",\"T_PATCH\",\"T_QOS\",\"T_GIVES_UP\",\"N_QUERY\",\"N_QUERYABLE\",\"N_TOKEN\",\"N_INTEREST\",\"T_VERSION\",\"T_FSN_RES\",\"T_RID_RES\",\"T_BATCH_UNICAST\",\"T_BATCH_MCAST\",\"T_LEASE\",\"T_KA_PER_LEASE\",\"T_FRAG_MAX\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TmpPicsPayload {
    pub t_unicast: Option<bool>,
    pub t_mcast: Option<bool>,
    pub t_initiator: Option<bool>,
    pub t_acceptor: Option<bool>,
    pub t_role_client: Option<bool>,
    pub t_role_peer: Option<bool>,
    pub t_role_router: Option<bool>,
    pub t_stream_link: Option<bool>,
    pub t_dgram_link: Option<bool>,
    pub t_compression: Option<bool>,
    pub t_patch: Option<bool>,
    pub t_qos: Option<bool>,
    pub t_gives_up: Option<bool>,
    pub n_query: Option<bool>,
    pub n_queryable: Option<bool>,
    pub n_token: Option<bool>,
    pub n_interest: Option<bool>,
    pub t_version: Option<u64>,
    pub t_fsn_res: Option<u64>,
    pub t_rid_res: Option<u64>,
    pub t_batch_unicast: Option<u64>,
    pub t_batch_mcast: Option<u64>,
    pub t_lease: Option<u64>,
    pub t_ka_per_lease: Option<u64>,
    pub t_frag_max: Option<u64>,
}