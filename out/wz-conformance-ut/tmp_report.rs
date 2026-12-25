// SCE-GENERATED — DO NOT EDIT
// source-hash: 6cd87d41c1dbe61753d3fee6ab8e3e5e49b80d4f219f42f1c2df0248e063f261
// source: tmp_report.scxml
// SCE-MAP: tmp_report.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="union")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use super::tmp_report_kind;
use super::tmp_ind_sample;
use super::tmp_ind_query;
use super::tmp_ind_reply;
use super::tmp_ind_reply_end;

/// The revision of the union: its tag enum's, `tmp_report_kind`'s (a union declares none of its own).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most bytes a value's JSON text takes: its largest case, every list full,
/// every text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 81626;
/// The id of the union's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:tmp_report:1";
/// A value as a JSON Schema (2020-12): the `oneOf` of the cases, each its tag
/// `kind` beside the fields of its record, every bound as this build resolved it.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:tmp_report:1\",\"x-sce-source-hash\":\"6cd87d41c1dbe61753d3fee6ab8e3e5e49b80d4f219f42f1c2df0248e063f261\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"oneOf\":[{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"SAMPLE\"},\"subscriber\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"sample_kind\":{\"enum\":[\"put\",\"delete\"]},\"keyexpr\":{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"encoding\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},{\"type\":\"null\"}]},\"attachment\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"timestamp_time\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]},\"timestamp_id\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]},\"priority\":{\"anyOf\":[{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"subscriber\",\"sample_kind\",\"keyexpr\",\"payload\",\"encoding\",\"attachment\",\"timestamp_time\",\"timestamp_id\",\"priority\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"QUERY\"},\"queryable\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"query\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"selector\":{\"type\":\"string\",\"maxLength\":255,\"x-sce-max-bytes\":255},\"payload\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},{\"type\":\"null\"}]}},\"required\":[\"kind\",\"queryable\",\"query\",\"selector\",\"payload\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"REPLY\"},\"get\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"},\"keyexpr\":{\"anyOf\":[{\"type\":\"string\",\"maxLength\":1024,\"x-sce-max-bytes\":1024},{\"type\":\"null\"}]},\"payload\":{\"type\":\"string\",\"maxLength\":4096,\"pattern\":\"^[\\\\u0000-\\\\u00ff]*$\"},\"is_error\":{\"type\":\"boolean\"}},\"required\":[\"kind\",\"get\",\"keyexpr\",\"payload\",\"is_error\"],\"additionalProperties\":false},{\"type\":\"object\",\"properties\":{\"kind\":{\"const\":\"REPLY_END\"},\"get\":{\"type\":\"string\",\"pattern\":\"^(0|[1-9][0-9]{0,18}|1[0-7][0-9]{18}|18[0-3][0-9]{17}|184[0-3][0-9]{16}|1844[0-5][0-9]{15}|18446[0-6][0-9]{14}|184467[0-3][0-9]{13}|1844674[0-3][0-9]{12}|184467440[0-6][0-9]{10}|1844674407[0-2][0-9]{9}|18446744073[0-6][0-9]{8}|1844674407370[0-8][0-9]{6}|18446744073709[0-4][0-9]{5}|184467440737095[0-4][0-9]{4}|18446744073709550[0-9]{3}|18446744073709551[0-5][0-9]{2}|1844674407370955160[0-9]|1844674407370955161[0-5])$\"}},\"required\":[\"kind\",\"get\"],\"additionalProperties\":false}]}";

/// A value of `tmp_report`: exactly one case, told apart by its tag `kind`, a
/// value of `tmp_report_kind::TmpReportKind`. Two values are equal when they are in one case and
/// their records are equal.
#[derive(Debug, Clone, PartialEq)]
pub enum TmpReport<SceStorage: ::sce_forge_runtime::portable::ListStorage> {
    /// The case `SAMPLE`, holding its record.
    SAMPLE(tmp_ind_sample::TmpIndSamplePayload::<SceStorage>),
    /// The case `QUERY`, holding its record.
    QUERY(tmp_ind_query::TmpIndQueryPayload::<SceStorage>),
    /// The case `REPLY`, holding its record.
    REPLY(tmp_ind_reply::TmpIndReplyPayload::<SceStorage>),
    /// The case `REPLY_END`, holding its record.
    REPLYEND(tmp_ind_reply_end::TmpIndReplyEndPayload),
}

#[allow(dead_code)]
impl<SceStorage: ::sce_forge_runtime::portable::ListStorage> TmpReport<SceStorage> {
    /// The case this value is in: the tag its text writes under `kind`.
    pub fn kind(&self) -> tmp_report_kind::TmpReportKind {
        match self {
            Self::SAMPLE(_) => tmp_report_kind::TmpReportKind::SAMPLE,
            Self::QUERY(_) => tmp_report_kind::TmpReportKind::QUERY,
            Self::REPLY(_) => tmp_report_kind::TmpReportKind::REPLY,
            Self::REPLYEND(_) => tmp_report_kind::TmpReportKind::REPLYEND,
        }
    }

    /// The record of the case `SAMPLE`, or `None` when the value is in
    /// another case.
    pub fn as_sample(&self) -> Option<&tmp_ind_sample::TmpIndSamplePayload::<SceStorage>> {
        match self {
            Self::SAMPLE(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `QUERY`, or `None` when the value is in
    /// another case.
    pub fn as_query(&self) -> Option<&tmp_ind_query::TmpIndQueryPayload::<SceStorage>> {
        match self {
            Self::QUERY(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `REPLY`, or `None` when the value is in
    /// another case.
    pub fn as_reply(&self) -> Option<&tmp_ind_reply::TmpIndReplyPayload::<SceStorage>> {
        match self {
            Self::REPLY(record) => Some(record),
            _ => None,
        }
    }

    /// The record of the case `REPLY_END`, or `None` when the value is in
    /// another case.
    pub fn as_reply_end(&self) -> Option<&tmp_ind_reply_end::TmpIndReplyEndPayload> {
        match self {
            Self::REPLYEND(record) => Some(record),
            _ => None,
        }
    }

    /// The same value in the storage `R`, at the same bounds: the record of its
    /// case moved into `R`, which cannot fail (docs/adr/0086, section 16.3,
    /// item 3).
    pub fn into_storage<R: ::sce_forge_runtime::portable::ListStorage>(self) -> TmpReport<R> {
        match self {
            Self::SAMPLE(record) => TmpReport::SAMPLE(record.into_storage()),
            Self::QUERY(record) => TmpReport::QUERY(record.into_storage()),
            Self::REPLY(record) => TmpReport::REPLY(record.into_storage()),
            Self::REPLYEND(record) => TmpReport::REPLYEND(record),
        }
    }
}