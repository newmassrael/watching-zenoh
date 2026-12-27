// SCE-GENERATED — DO NOT EDIT
// source-hash: 11e2e5abf627b3940714bd5cd6b32d83f42288a6179c087d4989e4faa32371e4
// source: keyexpr_tail_schema.scxml
// SCE-MAP: keyexpr_tail_schema.scxml:15 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: keyexpr.tail
// Do not edit — regenerate from the source SCXML file.


/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x11e2e5abf627b394;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "keyexpr.tail";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 67;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:keyexpr_tail_schema:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:keyexpr_tail_schema:1\",\"x-sce-source-hash\":\"11e2e5abf627b3940714bd5cd6b32d83f42288a6179c087d4989e4faa32371e4\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"whole\":{\"type\":\"boolean\"},\"star\":{\"type\":\"boolean\"},\"start\":{\"type\":\"integer\",\"minimum\":0,\"maximum\":4294967295},\"chunks\":{\"type\":\"integer\",\"minimum\":0,\"maximum\":4294967295}},\"required\":[\"whole\",\"star\",\"start\",\"chunks\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyexprTailSchemaPayload {
    pub whole: bool,
    pub star: bool,
    pub start: u32,
    pub chunks: u32,
}

/// docs/adr/0108, D1: a payload is a key of a map by its fields' atoms, in the
/// order its schema declares the fields.
impl ::sce_forge_runtime::portable::MapKey for KeyexprTailSchemaPayload {
    const ATOMS: usize = ::sce_forge_runtime::portable::RecordAtoms::<Self>::new()
        .field(|key| &key.whole)
        .field(|key| &key.star)
        .field(|key| &key.start)
        .field(|key| &key.chunks)
        .atoms();
    #[inline]
    fn atom(&self, at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::FieldAtoms::at(at)
            .field(&self.whole)
            .field(&self.star)
            .field(&self.start)
            .field(&self.chunks)
            .atom()
    }
}