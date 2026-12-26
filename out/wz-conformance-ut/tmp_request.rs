// SCE-GENERATED — DO NOT EDIT
// source-hash: 1d404358c4cc11b9a921a9dac81671ad6d62ce4e0d45fb31d1607f336a160209
// source: tmp_request.scxml
// SCE-MAP: tmp_request.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="union")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use super::tmp_request_kind;
use super::tmp_req_session_open;
use super::tmp_req_session_close;
use super::tmp_req_session_zid;
use super::tmp_req_timestamp_new;
use super::tmp_req_keyexpr_declare;
use super::tmp_req_keyexpr_undeclare;
use super::tmp_req_publisher_declare;
use super::tmp_req_publisher_undeclare;
use super::tmp_req_publisher_put;
use super::tmp_req_publisher_delete;
use super::tmp_req_session_put;
use super::tmp_req_session_delete;
use super::tmp_req_subscriber_declare;
use super::tmp_req_subscriber_undeclare;
use super::tmp_req_queryable_declare;
use super::tmp_req_queryable_undeclare;
use super::tmp_req_query_reply;
use super::tmp_req_query_end;
use super::tmp_req_get;
use super::tmp_req_token_declare;
use super::tmp_req_token_undeclare;

/// The revision of the union: its tag enum's, `tmp_request_kind`'s (a union declares none of its own).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most bytes a value's JSON text takes: its largest case, every list full,
/// every text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 75418;
/// The id of the union's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_request:1";
/// A value as a JSON Schema (2020-12): the `oneOf` of the cases, each its tag
/// `kind` beside the fields of its record, every bound as this build resolved it.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_request:1\",\"x-sce-source-hash\":\"1d404358c4cc11b9a921a9dac81671ad6d62ce4e0d45fb31d1607f336a160209\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"oneOf\":[{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SESSION_OPEN\"},\"session_mode\":{\"enum\":[\"client\",\"peer\",\"router\"]},\"connect_to\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"listen_on\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"max_message_size\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"session_mode\",\"connect_to\",\"listen_on\",\"max_message_size\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SESSION_CLOSE\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"session\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SESSION_ZID\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"session\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"TIMESTAMP_NEW\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"session\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"KEYEXPR_DECLARE\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024}},\"required\":[\"kind\",\"session\",\"keyexpr\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"KEYEXPR_UNDECLARE\"},\"keyexpr\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"keyexpr\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"PUBLISHER_DECLARE\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"priority\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"congestion\":{\"anyOf\":[{\"enum\":[\"drop\",\"block\"]},{\"type\":\"null\"}]},\"express\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"reliability\":{\"anyOf\":[{\"enum\":[\"reliable\",\"best_effort\"]},{\"type\":\"null\"}]},\"advanced\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"session\",\"keyexpr\",\"priority\",\"congestion\",\"express\",\"reliability\",\"advanced\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"PUBLISHER_UNDECLARE\"},\"publisher\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"publisher\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"PUBLISHER_PUT\"},\"publisher\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"encoding\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"attachment\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"timestamp_time\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"timestamp_id\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"publisher\",\"payload\",\"encoding\",\"attachment\",\"timestamp_time\",\"timestamp_id\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"PUBLISHER_DELETE\"},\"publisher\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"attachment\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"timestamp_time\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"timestamp_id\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"publisher\",\"attachment\",\"timestamp_time\",\"timestamp_id\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SESSION_PUT\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"encoding\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"attachment\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"priority\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"congestion\":{\"anyOf\":[{\"enum\":[\"drop\",\"block\"]},{\"type\":\"null\"}]},\"express\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"session\",\"keyexpr\",\"payload\",\"encoding\",\"attachment\",\"priority\",\"congestion\",\"express\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SESSION_DELETE\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024}},\"required\":[\"kind\",\"session\",\"keyexpr\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SUBSCRIBER_DECLARE\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"locality\":{\"anyOf\":[{\"enum\":[\"any_locality\",\"session_local\",\"remote\"]},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"session\",\"keyexpr\",\"locality\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SUBSCRIBER_UNDECLARE\"},\"subscriber\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"subscriber\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"QUERYABLE_DECLARE\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"complete\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"session\",\"keyexpr\",\"complete\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"QUERYABLE_UNDECLARE\"},\"queryable\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"queryable\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"QUERY_REPLY\"},\"query\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},{\"type\":\"null\"}]},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"is_error\":{\"anyOf\":[{\"type\":\"boolean\"},{\"type\":\"null\"}]},\"sample_kind\":{\"anyOf\":[{\"enum\":[\"put\",\"delete\"]},{\"type\":\"null\"}]},\"attachment\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"query\",\"keyexpr\",\"payload\",\"is_error\",\"sample_kind\",\"attachment\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"QUERY_END\"},\"query\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"query\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"GET\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"selector\":{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},\"target\":{\"anyOf\":[{\"enum\":[\"best_matching\",\"all_matching\",\"all_complete\"]},{\"type\":\"null\"}]},\"consolidation\":{\"anyOf\":[{\"enum\":[\"auto\",\"no_consolidation\",\"monotonic\",\"latest\"]},{\"type\":\"null\"}]},\"query_timeout\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"payload\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"session\",\"selector\",\"target\",\"consolidation\",\"query_timeout\",\"payload\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"TOKEN_DECLARE\"},\"session\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024}},\"required\":[\"kind\",\"session\",\"keyexpr\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"TOKEN_UNDECLARE\"},\"token\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"token\"],\"additionalProperties\":false}]}";

/// A value of `tmp_request`: exactly one case, told apart by its tag `kind`, a
/// value of `tmp_request_kind::TmpRequestKind`. Two values are equal when they are in one case and
/// their records are equal.
#[derive(Debug, Clone, PartialEq)]
pub enum TmpRequest<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    /// The case `SESSION_OPEN`, holding its record.
    SESSIONOPEN(tmp_req_session_open::TmpReqSessionOpenPayload::<SceStorage>),
    /// The case `SESSION_CLOSE`, holding its record.
    SESSIONCLOSE(tmp_req_session_close::TmpReqSessionClosePayload),
    /// The case `SESSION_ZID`, holding its record.
    SESSIONZID(tmp_req_session_zid::TmpReqSessionZidPayload),
    /// The case `TIMESTAMP_NEW`, holding its record.
    TIMESTAMPNEW(tmp_req_timestamp_new::TmpReqTimestampNewPayload),
    /// The case `KEYEXPR_DECLARE`, holding its record.
    KEYEXPRDECLARE(tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload::<SceStorage>),
    /// The case `KEYEXPR_UNDECLARE`, holding its record.
    KEYEXPRUNDECLARE(tmp_req_keyexpr_undeclare::TmpReqKeyexprUndeclarePayload),
    /// The case `PUBLISHER_DECLARE`, holding its record.
    PUBLISHERDECLARE(tmp_req_publisher_declare::TmpReqPublisherDeclarePayload::<SceStorage>),
    /// The case `PUBLISHER_UNDECLARE`, holding its record.
    PUBLISHERUNDECLARE(tmp_req_publisher_undeclare::TmpReqPublisherUndeclarePayload),
    /// The case `PUBLISHER_PUT`, holding its record.
    PUBLISHERPUT(tmp_req_publisher_put::TmpReqPublisherPutPayload::<SceStorage>),
    /// The case `PUBLISHER_DELETE`, holding its record.
    PUBLISHERDELETE(tmp_req_publisher_delete::TmpReqPublisherDeletePayload::<SceStorage>),
    /// The case `SESSION_PUT`, holding its record.
    SESSIONPUT(tmp_req_session_put::TmpReqSessionPutPayload::<SceStorage>),
    /// The case `SESSION_DELETE`, holding its record.
    SESSIONDELETE(tmp_req_session_delete::TmpReqSessionDeletePayload::<SceStorage>),
    /// The case `SUBSCRIBER_DECLARE`, holding its record.
    SUBSCRIBERDECLARE(tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload::<SceStorage>),
    /// The case `SUBSCRIBER_UNDECLARE`, holding its record.
    SUBSCRIBERUNDECLARE(tmp_req_subscriber_undeclare::TmpReqSubscriberUndeclarePayload),
    /// The case `QUERYABLE_DECLARE`, holding its record.
    QUERYABLEDECLARE(tmp_req_queryable_declare::TmpReqQueryableDeclarePayload::<SceStorage>),
    /// The case `QUERYABLE_UNDECLARE`, holding its record.
    QUERYABLEUNDECLARE(tmp_req_queryable_undeclare::TmpReqQueryableUndeclarePayload),
    /// The case `QUERY_REPLY`, holding its record.
    QUERYREPLY(tmp_req_query_reply::TmpReqQueryReplyPayload::<SceStorage>),
    /// The case `QUERY_END`, holding its record.
    QUERYEND(tmp_req_query_end::TmpReqQueryEndPayload),
    /// The case `GET`, holding its record.
    GET(tmp_req_get::TmpReqGetPayload::<SceStorage>),
    /// The case `TOKEN_DECLARE`, holding its record.
    TOKENDECLARE(tmp_req_token_declare::TmpReqTokenDeclarePayload::<SceStorage>),
    /// The case `TOKEN_UNDECLARE`, holding its record.
    TOKENUNDECLARE(tmp_req_token_undeclare::TmpReqTokenUndeclarePayload),
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpRequest<SceStorage> {
    /// The case this value is in: the tag its text writes under `kind`.
    pub fn kind(&self) -> tmp_request_kind::TmpRequestKind {
        match self {
            Self::SESSIONOPEN(_) => tmp_request_kind::TmpRequestKind::SESSIONOPEN,
            Self::SESSIONCLOSE(_) => tmp_request_kind::TmpRequestKind::SESSIONCLOSE,
            Self::SESSIONZID(_) => tmp_request_kind::TmpRequestKind::SESSIONZID,
            Self::TIMESTAMPNEW(_) => tmp_request_kind::TmpRequestKind::TIMESTAMPNEW,
            Self::KEYEXPRDECLARE(_) => tmp_request_kind::TmpRequestKind::KEYEXPRDECLARE,
            Self::KEYEXPRUNDECLARE(_) => tmp_request_kind::TmpRequestKind::KEYEXPRUNDECLARE,
            Self::PUBLISHERDECLARE(_) => tmp_request_kind::TmpRequestKind::PUBLISHERDECLARE,
            Self::PUBLISHERUNDECLARE(_) => tmp_request_kind::TmpRequestKind::PUBLISHERUNDECLARE,
            Self::PUBLISHERPUT(_) => tmp_request_kind::TmpRequestKind::PUBLISHERPUT,
            Self::PUBLISHERDELETE(_) => tmp_request_kind::TmpRequestKind::PUBLISHERDELETE,
            Self::SESSIONPUT(_) => tmp_request_kind::TmpRequestKind::SESSIONPUT,
            Self::SESSIONDELETE(_) => tmp_request_kind::TmpRequestKind::SESSIONDELETE,
            Self::SUBSCRIBERDECLARE(_) => tmp_request_kind::TmpRequestKind::SUBSCRIBERDECLARE,
            Self::SUBSCRIBERUNDECLARE(_) => tmp_request_kind::TmpRequestKind::SUBSCRIBERUNDECLARE,
            Self::QUERYABLEDECLARE(_) => tmp_request_kind::TmpRequestKind::QUERYABLEDECLARE,
            Self::QUERYABLEUNDECLARE(_) => tmp_request_kind::TmpRequestKind::QUERYABLEUNDECLARE,
            Self::QUERYREPLY(_) => tmp_request_kind::TmpRequestKind::QUERYREPLY,
            Self::QUERYEND(_) => tmp_request_kind::TmpRequestKind::QUERYEND,
            Self::GET(_) => tmp_request_kind::TmpRequestKind::GET,
            Self::TOKENDECLARE(_) => tmp_request_kind::TmpRequestKind::TOKENDECLARE,
            Self::TOKENUNDECLARE(_) => tmp_request_kind::TmpRequestKind::TOKENUNDECLARE,
        }
    }

    /// The record of the case `SESSION_OPEN`, or `None` when the value is in
    /// another case.
    pub fn as_session_open(&self) -> Option<&tmp_req_session_open::TmpReqSessionOpenPayload::<SceStorage>> {
        match self {
            Self::SESSIONOPEN(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `SESSION_CLOSE`, or `None` when the value is in
    /// another case.
    pub fn as_session_close(&self) -> Option<&tmp_req_session_close::TmpReqSessionClosePayload> {
        match self {
            Self::SESSIONCLOSE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `SESSION_ZID`, or `None` when the value is in
    /// another case.
    pub fn as_session_zid(&self) -> Option<&tmp_req_session_zid::TmpReqSessionZidPayload> {
        match self {
            Self::SESSIONZID(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `TIMESTAMP_NEW`, or `None` when the value is in
    /// another case.
    pub fn as_timestamp_new(&self) -> Option<&tmp_req_timestamp_new::TmpReqTimestampNewPayload> {
        match self {
            Self::TIMESTAMPNEW(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `KEYEXPR_DECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_keyexpr_declare(&self) -> Option<&tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload::<SceStorage>> {
        match self {
            Self::KEYEXPRDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `KEYEXPR_UNDECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_keyexpr_undeclare(&self) -> Option<&tmp_req_keyexpr_undeclare::TmpReqKeyexprUndeclarePayload> {
        match self {
            Self::KEYEXPRUNDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `PUBLISHER_DECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_publisher_declare(&self) -> Option<&tmp_req_publisher_declare::TmpReqPublisherDeclarePayload::<SceStorage>> {
        match self {
            Self::PUBLISHERDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `PUBLISHER_UNDECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_publisher_undeclare(&self) -> Option<&tmp_req_publisher_undeclare::TmpReqPublisherUndeclarePayload> {
        match self {
            Self::PUBLISHERUNDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `PUBLISHER_PUT`, or `None` when the value is in
    /// another case.
    pub fn as_publisher_put(&self) -> Option<&tmp_req_publisher_put::TmpReqPublisherPutPayload::<SceStorage>> {
        match self {
            Self::PUBLISHERPUT(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `PUBLISHER_DELETE`, or `None` when the value is in
    /// another case.
    pub fn as_publisher_delete(&self) -> Option<&tmp_req_publisher_delete::TmpReqPublisherDeletePayload::<SceStorage>> {
        match self {
            Self::PUBLISHERDELETE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `SESSION_PUT`, or `None` when the value is in
    /// another case.
    pub fn as_session_put(&self) -> Option<&tmp_req_session_put::TmpReqSessionPutPayload::<SceStorage>> {
        match self {
            Self::SESSIONPUT(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `SESSION_DELETE`, or `None` when the value is in
    /// another case.
    pub fn as_session_delete(&self) -> Option<&tmp_req_session_delete::TmpReqSessionDeletePayload::<SceStorage>> {
        match self {
            Self::SESSIONDELETE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `SUBSCRIBER_DECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_subscriber_declare(&self) -> Option<&tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload::<SceStorage>> {
        match self {
            Self::SUBSCRIBERDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `SUBSCRIBER_UNDECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_subscriber_undeclare(&self) -> Option<&tmp_req_subscriber_undeclare::TmpReqSubscriberUndeclarePayload> {
        match self {
            Self::SUBSCRIBERUNDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `QUERYABLE_DECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_queryable_declare(&self) -> Option<&tmp_req_queryable_declare::TmpReqQueryableDeclarePayload::<SceStorage>> {
        match self {
            Self::QUERYABLEDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `QUERYABLE_UNDECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_queryable_undeclare(&self) -> Option<&tmp_req_queryable_undeclare::TmpReqQueryableUndeclarePayload> {
        match self {
            Self::QUERYABLEUNDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `QUERY_REPLY`, or `None` when the value is in
    /// another case.
    pub fn as_query_reply(&self) -> Option<&tmp_req_query_reply::TmpReqQueryReplyPayload::<SceStorage>> {
        match self {
            Self::QUERYREPLY(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `QUERY_END`, or `None` when the value is in
    /// another case.
    pub fn as_query_end(&self) -> Option<&tmp_req_query_end::TmpReqQueryEndPayload> {
        match self {
            Self::QUERYEND(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `GET`, or `None` when the value is in
    /// another case.
    pub fn as_get(&self) -> Option<&tmp_req_get::TmpReqGetPayload::<SceStorage>> {
        match self {
            Self::GET(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `TOKEN_DECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_token_declare(&self) -> Option<&tmp_req_token_declare::TmpReqTokenDeclarePayload::<SceStorage>> {
        match self {
            Self::TOKENDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `TOKEN_UNDECLARE`, or `None` when the value is in
    /// another case.
    pub fn as_token_undeclare(&self) -> Option<&tmp_req_token_undeclare::TmpReqTokenUndeclarePayload> {
        match self {
            Self::TOKENUNDECLARE(record) => Some(record),
            _ => None,
        }
    }

    /// The same value in the storage `R`, at the same bounds: the record of its
    /// case moved into `R`, which cannot fail (docs/adr/0086, section 16.3,
    /// item 3).
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpRequest<R> {
        match self {
            Self::SESSIONOPEN(record) => TmpRequest::SESSIONOPEN(record.into_storage()),
            Self::SESSIONCLOSE(record) => TmpRequest::SESSIONCLOSE(record),
            Self::SESSIONZID(record) => TmpRequest::SESSIONZID(record),
            Self::TIMESTAMPNEW(record) => TmpRequest::TIMESTAMPNEW(record),
            Self::KEYEXPRDECLARE(record) => TmpRequest::KEYEXPRDECLARE(record.into_storage()),
            Self::KEYEXPRUNDECLARE(record) => TmpRequest::KEYEXPRUNDECLARE(record),
            Self::PUBLISHERDECLARE(record) => TmpRequest::PUBLISHERDECLARE(record.into_storage()),
            Self::PUBLISHERUNDECLARE(record) => TmpRequest::PUBLISHERUNDECLARE(record),
            Self::PUBLISHERPUT(record) => TmpRequest::PUBLISHERPUT(record.into_storage()),
            Self::PUBLISHERDELETE(record) => TmpRequest::PUBLISHERDELETE(record.into_storage()),
            Self::SESSIONPUT(record) => TmpRequest::SESSIONPUT(record.into_storage()),
            Self::SESSIONDELETE(record) => TmpRequest::SESSIONDELETE(record.into_storage()),
            Self::SUBSCRIBERDECLARE(record) => TmpRequest::SUBSCRIBERDECLARE(record.into_storage()),
            Self::SUBSCRIBERUNDECLARE(record) => TmpRequest::SUBSCRIBERUNDECLARE(record),
            Self::QUERYABLEDECLARE(record) => TmpRequest::QUERYABLEDECLARE(record.into_storage()),
            Self::QUERYABLEUNDECLARE(record) => TmpRequest::QUERYABLEUNDECLARE(record),
            Self::QUERYREPLY(record) => TmpRequest::QUERYREPLY(record.into_storage()),
            Self::QUERYEND(record) => TmpRequest::QUERYEND(record),
            Self::GET(record) => TmpRequest::GET(record.into_storage()),
            Self::TOKENDECLARE(record) => TmpRequest::TOKENDECLARE(record.into_storage()),
            Self::TOKENUNDECLARE(record) => TmpRequest::TOKENUNDECLARE(record),
        }
    }
}