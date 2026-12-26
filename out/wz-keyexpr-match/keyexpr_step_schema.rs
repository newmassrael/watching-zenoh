// SCE-GENERATED — DO NOT EDIT
// source-hash: af3eed35293a56dccfa83bd697f6cbfbada8a877516337296251e0c633309ca3
// source: keyexpr_step_schema.scxml
// SCE-MAP: keyexpr_step_schema.scxml:14 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="event-schema")
// Runtime: none
// Event name: keyexpr.step
// Do not edit — regenerate from the source SCXML file.


/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xaf3eed35293a56dc;
/// The event this schema types (`sce:event-name`), as a host names it.
#[allow(dead_code)]
pub const EVENT_NAME: &str = "keyexpr.step";
/// The revision of the schema (`sce:revision`, 1 when the document declares none).
#[allow(dead_code)]
pub const REVISION: u32 = 1;
/// The most bytes the event's `_event.data` JSON text takes: every list full, every
/// text at its bound, every number at its longest spelling.
#[allow(dead_code)]
pub const DATA_MAX_LEN: u64 = 50;
/// The id of the payload's schema, `urn:sce:schema:<document>:<revision>`: the
/// `$id` of `JSON_SCHEMA`.
#[allow(dead_code)]
pub const SCHEMA_ID: &str = "urn:sce:schema:keyexpr_step_schema:1";
/// The payload as a JSON Schema (2020-12): one spelling of each value, every
/// bound as this build resolved it, a text's in UTF-8 bytes in `x-sce-max-bytes`.
#[allow(dead_code)]
pub const JSON_SCHEMA: &str = "{\"$schema\":\"https://json-schema.org/draft/2020-12/schema\",\"$id\":\"urn:sce:schema:keyexpr_step_schema:1\",\"x-sce-source-hash\":\"af3eed35293a56dccfa83bd697f6cbfbada8a877516337296251e0c633309ca3\",\"description\":\"x-sce-max-bytes bounds a text in UTF-8 bytes; maxLength counts characters\",\"type\":\"object\",\"properties\":{\"answer\":{\"type\":\"integer\",\"minimum\":0,\"maximum\":255},\"p_at\":{\"type\":\"integer\",\"minimum\":0,\"maximum\":4294967295},\"t_at\":{\"type\":\"integer\",\"minimum\":0,\"maximum\":4294967295}},\"required\":[\"answer\",\"p_at\",\"t_at\"],\"additionalProperties\":false}";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyexprStepSchemaPayload {
    pub answer: u8,
    pub p_at: u32,
    pub t_at: u32,
}

/// docs/adr/0108, D1: a payload is a key of a map by its fields' atoms, in the
/// order its schema declares the fields.
impl ::sce_forge_runtime::portable::MapKey for KeyexprStepSchemaPayload {
    const ATOMS: usize = ::sce_forge_runtime::portable::RecordAtoms::<Self>::new()
        .field(|key| &key.answer)
        .field(|key| &key.p_at)
        .field(|key| &key.t_at)
        .atoms();
    #[inline]
    fn atom(&self, at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::FieldAtoms::at(at)
            .field(&self.answer)
            .field(&self.p_at)
            .field(&self.t_at)
            .atom()
    }
}