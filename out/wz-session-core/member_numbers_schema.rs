// SCE-GENERATED — DO NOT EDIT
// source-hash: d773aaf9a706fcd3405d3e1fa2536b85601394a8f456ca29ba7ba403e829fc6f
// source: member_numbers_schema.scxml
// SCE-MAP: member_numbers_schema.scxml:15 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: member.numbers
// Do not edit — regenerate from the source SCXML file.


/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xd773aaf9a706fcd3;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "member.numbers";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 53;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:member_numbers_schema:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:member_numbers_schema:1\",\"x-sce-source-hash\":\"d773aaf9a706fcd3405d3e1fa2536b85601394a8f456ca29ba7ba403e829fc6f\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"held\":{\"type\":\"boolean\"},\"heard\":{\"type\":\"integer\",\"minimum\":0,\"maximum\":4294967295},\"stated\":{\"type\":\"integer\",\"minimum\":0,\"maximum\":4294967295}},\"required\":[\"held\",\"heard\",\"stated\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemberNumbersSchemaPayload {
    pub held: bool,
    pub heard: u32,
    pub stated: u32,
}

/// docs/adr/0108, D1: a payload is a key of a map by its fields' atoms, in the
/// order its schema declares the fields.
impl ::sce_forge_runtime::portable::MapKey for MemberNumbersSchemaPayload {
    const ATOMS: usize = ::sce_forge_runtime::portable::RecordAtoms::<Self>::new()
        .field(|key| &key.held)
        .field(|key| &key.heard)
        .field(|key| &key.stated)
        .atoms();
    #[inline]
    fn atom(&self, at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::FieldAtoms::at(at)
            .field(&self.held)
            .field(&self.heard)
            .field(&self.stated)
            .atom()
    }
}