// SCE-GENERATED — DO NOT EDIT
// source-hash: dd4708294a038d4ad54810b2c72d68e75a067ebf3484ec1e7f31636830f863ba
// source: tmp_upper_message.scxml
// SCE-MAP: tmp_upper_message.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="union")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use super::tmp_upper_message_kind;
use super::tmp_msg_hello_reply;
use super::tmp_msg_confirm;
use super::tmp_msg_indication;
use super::tmp_msg_observations_lost;

/// The revision of the union: its tag enum's, `tmp_upper_message_kind`'s (a union declares none of its own).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most bytes a value's JSON text takes: its largest case, every list full,
/// every text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 81688;
/// The id of the union's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_upper_message:1";
/// A value as a JSON Schema (2020-12): the `oneOf` of the cases, each its tag
/// `kind` beside the fields of its record, every bound as this build resolved it.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_upper_message:1\",\"x-sce-source-hash\":\"dd4708294a038d4ad54810b2c72d68e75a067ebf3484ec1e7f31636830f863ba\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"oneOf\":[{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"hello_reply\"},\"tmp_version\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"implementation\":{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},\"abi\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"statement_digest\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"pics\":{\"anyOf\":[{\"$ref\":\"#/$defs/tmp_pics\"},{\"type\":\"null\"}]},\"refusal\":{\"anyOf\":[{\"enum\":[\"ok\",\"unsupported\",\"invalid_argument\",\"unknown_handle\",\"timed_out\",\"failed\",\"resources_exhausted\",\"tmp_version\",\"statement_mismatch\",\"sequence\",\"malformed\"]},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"tmp_version\",\"implementation\",\"abi\",\"statement_digest\",\"pics\",\"refusal\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"confirm\"},\"sequence_number\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"result\":{\"enum\":[\"ok\",\"unsupported\",\"invalid_argument\",\"unknown_handle\",\"timed_out\",\"failed\",\"resources_exhausted\",\"tmp_version\",\"statement_mismatch\",\"sequence\",\"malformed\"]},\"handle\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"detail\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"answer\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"sequence_number\",\"result\",\"handle\",\"detail\",\"answer\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"indication\"},\"at_ns\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"report\":{\"$ref\":\"#/$defs/tmp_report\"}},\"required\":[\"kind\",\"at_ns\",\"report\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"observations_lost\"},\"at_ns\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"count\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"at_ns\",\"count\"],\"additionalProperties\":false}],\"$defs\":{\"tmp_pics\":{\"type\":\"object\",\"properties\":{\"T_UNICAST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_MCAST\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_INITIATOR\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ACCEPTOR\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_CLIENT\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_PEER\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_ROLE_ROUTER\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_STREAM_LINK\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_DGRAM_LINK\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_COMPRESSION\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_PATCH\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_QUERY\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_QUERYABLE\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"N_TOKEN\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"T_VERSION\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_FSN_RES\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_RID_RES\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_BATCH_UNICAST\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_BATCH_MCAST\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_LEASE\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_KA_PER_LEASE\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"T_FRAG_MAX\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]}},\"required\":[\"T_UNICAST\",\"T_MCAST\",\"T_INITIATOR\",\"T_ACCEPTOR\",\"T_ROLE_CLIENT\",\"T_ROLE_PEER\",\"T_ROLE_ROUTER\",\"T_STREAM_LINK\",\"T_DGRAM_LINK\",\"T_COMPRESSION\",\"T_PATCH\",\"N_QUERY\",\"N_QUERYABLE\",\"N_TOKEN\",\"T_VERSION\",\"T_FSN_RES\",\"T_RID_RES\",\"T_BATCH_UNICAST\",\"T_BATCH_MCAST\",\"T_LEASE\",\"T_KA_PER_LEASE\",\"T_FRAG_MAX\"],\"additionalProperties\":false},\"tmp_report\":{\"oneOf\":[{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SAMPLE\"},\"subscriber\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"sample_kind\":{\"enum\":[\"put\",\"delete\"]},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"encoding\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"attachment\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"timestamp_time\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"timestamp_id\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"priority\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"subscriber\",\"sample_kind\",\"keyexpr\",\"payload\",\"encoding\",\"attachment\",\"timestamp_time\",\"timestamp_id\",\"priority\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"QUERY\"},\"queryable\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"query\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"selector\":{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},\"payload\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"queryable\",\"query\",\"selector\",\"payload\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"REPLY\"},\"get\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},{\"type\":\"null\"}]},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"is_error\":{\"type\":\"boolean\"}},\"required\":[\"kind\",\"get\",\"keyexpr\",\"payload\",\"is_error\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"REPLY_END\"},\"get\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"get\"],\"additionalProperties\":false}]}}}";

/// A value of `tmp_upper_message`: exactly one case, told apart by its tag `kind`, a
/// value of `tmp_upper_message_kind::TmpUpperMessageKind`. Two values are equal when they are in one case and
/// their records are equal.
#[derive(Debug, Clone, PartialEq)]
pub enum TmpUpperMessage<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    /// The case `hello_reply`, holding its record.
    HelloReply(tmp_msg_hello_reply::TmpMsgHelloReplyPayload::<SceStorage>),
    /// The case `confirm`, holding its record.
    Confirm(tmp_msg_confirm::TmpMsgConfirmPayload::<SceStorage>),
    /// The case `indication`, holding its record.
    Indication(tmp_msg_indication::TmpMsgIndicationPayload::<SceStorage>),
    /// The case `observations_lost`, holding its record.
    ObservationsLost(tmp_msg_observations_lost::TmpMsgObservationsLostPayload),
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpUpperMessage<SceStorage> {
    /// The case this value is in: the tag its text writes under `kind`.
    pub fn kind(&self) -> tmp_upper_message_kind::TmpUpperMessageKind {
        match self {
            Self::HelloReply(_) => tmp_upper_message_kind::TmpUpperMessageKind::HelloReply,
            Self::Confirm(_) => tmp_upper_message_kind::TmpUpperMessageKind::Confirm,
            Self::Indication(_) => tmp_upper_message_kind::TmpUpperMessageKind::Indication,
            Self::ObservationsLost(_) => tmp_upper_message_kind::TmpUpperMessageKind::ObservationsLost,
        }
    }

    /// The record of the case `hello_reply`, or `None` when the value is in
    /// another case.
    pub fn as_hello_reply(&self) -> Option<&tmp_msg_hello_reply::TmpMsgHelloReplyPayload::<SceStorage>> {
        match self {
            Self::HelloReply(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `confirm`, or `None` when the value is in
    /// another case.
    pub fn as_confirm(&self) -> Option<&tmp_msg_confirm::TmpMsgConfirmPayload::<SceStorage>> {
        match self {
            Self::Confirm(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `indication`, or `None` when the value is in
    /// another case.
    pub fn as_indication(&self) -> Option<&tmp_msg_indication::TmpMsgIndicationPayload::<SceStorage>> {
        match self {
            Self::Indication(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `observations_lost`, or `None` when the value is in
    /// another case.
    pub fn as_observations_lost(&self) -> Option<&tmp_msg_observations_lost::TmpMsgObservationsLostPayload> {
        match self {
            Self::ObservationsLost(record) => Some(record),
            _ => None,
        }
    }

    /// The same value in the storage `R`, at the same bounds: the record of its
    /// case moved into `R`, which cannot fail (docs/adr/0086, section 16.3,
    /// item 3).
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpUpperMessage<R> {
        match self {
            Self::HelloReply(record) => TmpUpperMessage::HelloReply(record.into_storage()),
            Self::Confirm(record) => TmpUpperMessage::Confirm(record.into_storage()),
            Self::Indication(record) => TmpUpperMessage::Indication(record.into_storage()),
            Self::ObservationsLost(record) => TmpUpperMessage::ObservationsLost(record),
        }
    }
}