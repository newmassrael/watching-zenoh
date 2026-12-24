// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The DECLARATION that ties a key expression pattern to an end-to-end
//! protection profile.
//!
//! # The two lines
//!
//! A deployment registers its profiles once and then says which keys carry
//! which, in the dialect every payload declaration already uses
//! ([`crate::payload::formats::FormatMap`]):
//!
//! ```text
//! #demo-a={"name":"demo-a","fields":[...],"crc":{...},"length":{...},"counter":{...}}
//! demo/sensor/**=demo-a
//! demo/pose/**=demo-a@pkg.Pose
//! ```
//!
//! The first line DEFINES a profile under a name; the profile description is
//! [`crate::e2e_profile`]'s, on ONE line, and its own `name` must be the name
//! the line gives it, so a description read from a file cannot be registered
//! under a second name that nothing else knows it by. The other lines are
//! RULES: the first whose pattern covers a key wins, exactly as for any other
//! format. `@pkg.Pose` is the BODY SCHEMA the rule names: the message type the
//! bytes after the header are an instance of. In a capture the body is READ by
//! it when the declaration text also carries the schema's files (`#@<file>=`,
//! `payload_typed`), exactly as a `protobuf@pkg.Pose` rule reads a
//! whole payload; a text that carries no file carries the name alone, and the
//! body is walked by the wire. The two stateless doors use the same name: the
//! `message` of the wrap door's `@body` member ([`crate::e2e_body`]) and of the
//! open door's body description
//! ([`crate::e2e_json::open_body_document`], which reads the body with
//! [`crate::proto_decode`]) is this string, so a caller that registered the
//! rule passes its schema to each door unchanged.
//!
//! # Why a format and not a second kind of rule
//!
//! A profile rule competes with the other rules for a key: `demo/**=json` ahead
//! of `demo/a=demo-a` means `demo/a` is JSON, and a second list of rules held
//! beside the first would let one key be both. So the rule is an ordinary one
//! whose format is an [`E2eFormat`], and the map's single first-match-wins
//! decides.
//!
//! # What the format decodes
//!
//! The payload walk ([`crate::payload::formats::PayloadFormat::decode`]) reads
//! the BODY: the bytes after the header, by the body schema when its files are
//! declared and as the schema-less protobuf walk reads them otherwise, with
//! spans in payload coordinates. The header, its CRC and the
//! counter are not a decode: they are judged, with state, by
//! [`crate::e2e_slots`], and reported beside the decode under the entry's
//! `e2e` key.

use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use crate::e2e_profile::Profile;
use crate::payload::formats::{
    BodySchema, MessagePaths, PayloadField, PayloadFormat, PayloadFormatError, Protobuf,
};
use crate::payload_typed::LinkedBody;
use crate::value_limit::ValueLimit;

/// The character that separates a profile name from a body schema in a rule's
/// format token.
///
/// Not one of the characters the declaration dialect quotes, and not a
/// character a profile name may hold (a name is letters, digits, `_`, `-` and
/// `.`), so `name@schema` is read the same way wherever it is written.
pub const SCHEMA_MARK: char = '@';

/// The longest schema reference a rule carries, in bytes.
pub const MAX_SCHEMA_BYTES: usize = 128;

/// Why a body schema reference was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaRefusal(pub String);

impl core::fmt::Display for SchemaRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Check a body schema reference: a protobuf message's full name, which is
/// identifiers joined by single dots.
pub fn check_schema(schema: &str) -> Result<(), SchemaRefusal> {
    let refuse = |why: String| Err(SchemaRefusal(why));
    if schema.is_empty() {
        return refuse(String::from("the schema after `@` is empty"));
    }
    if schema.len() > MAX_SCHEMA_BYTES {
        return refuse(format!(
            "a schema reference is at most {MAX_SCHEMA_BYTES} bytes, this one is {}",
            schema.len()
        ));
    }
    for segment in schema.split('.') {
        let mut chars = segment.chars();
        let starts = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        if !starts || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return refuse(format!(
                "`{schema}` is not a message name: expected identifiers joined by single \
                 dots (`pkg.Message`)"
            ));
        }
    }
    Ok(())
}

/// A profile bound to a rule: the thing a key expression pattern maps to.
///
/// Cheap to clone and to share between rules, because the profile it names is
/// registered once and read by as many rules as the deployment writes.
#[derive(Debug, Clone)]
pub struct E2eFormat {
    profile: Rc<Profile>,
    schema: Option<String>,
    /// Where the body schema was found, when the declarations carry the files
    /// that define it ([`crate::payload_typed`]).
    linked: Option<LinkedBody>,
}

impl E2eFormat {
    /// A rule's format: `profile`, and the body schema the rule names, if any.
    ///
    /// The schema is checked here, so a format that exists names a schema the
    /// later step can look up. The profile's name is not checked again; a
    /// profile is only registered under a name it can be written in.
    pub fn new(profile: Rc<Profile>, schema: Option<String>) -> Result<Self, SchemaRefusal> {
        if let Some(schema) = &schema {
            check_schema(schema)?;
        }
        Ok(Self {
            profile,
            schema,
            linked: None,
        })
    }

    /// This format with its body READ by the schema `linked` found, where the
    /// declarations carry the files that define the message it names.
    pub(crate) fn linked(self, linked: Option<LinkedBody>) -> Self {
        Self { linked, ..self }
    }

    /// The profile.
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The body schema the rule names: the seam the later step reads.
    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    /// The rule's format token as it is written after `=`.
    pub fn token(&self) -> String {
        match &self.schema {
            Some(schema) => format!("{}{SCHEMA_MARK}{schema}", self.profile.name()),
            None => String::from(self.profile.name()),
        }
    }
}

/// Move a decoder's offset from body coordinates to payload coordinates.
fn rebase_error(error: PayloadFormatError, profile: &Profile) -> PayloadFormatError {
    match error {
        PayloadFormatError::Truncated(at) => {
            PayloadFormatError::Truncated(profile.frame_offset_of(at))
        }
        PayloadFormatError::Malformed { at, why } => PayloadFormatError::Malformed {
            at: profile.frame_offset_of(at),
            why,
        },
        PayloadFormatError::NotThisFormat => PayloadFormatError::NotThisFormat,
        PayloadFormatError::NotHeld => PayloadFormatError::NotHeld,
    }
}

impl PayloadFormat for E2eFormat {
    fn name(&self) -> &str {
        self.profile.name()
    }

    fn body_schema(&self) -> Option<BodySchema<'_>> {
        self.schema.as_deref().map(|message| BodySchema {
            message,
            read: self.linked.is_some(),
        })
    }

    /// Walk the BODY: what is not the header, read as protobuf. A profile that
    /// places the header after an offset splits the body around it, and the
    /// two pieces are read as the one message they are.
    ///
    /// The header is not walked here and its verdict does not gate the body: a
    /// frame whose CRC failed still has a body, and the reader looking at a
    /// failed CRC is exactly the one who wants to see what the bytes say. The
    /// CRC verdict is beside it under `e2e`. A payload that ends before its
    /// header does has no body, and says so as a truncation at its end.
    fn decode(&self, payload: &[u8]) -> Result<Vec<PayloadField>, PayloadFormatError> {
        self.decode_declared(payload, &MessagePaths::none())
    }

    /// [`Self::decode`] with the paths the declarations say hold a message,
    /// which the body walk uses as the schema-less protobuf walk does.
    fn decode_declared(
        &self,
        payload: &[u8],
        messages: &MessagePaths<'_>,
    ) -> Result<Vec<PayloadField>, PayloadFormatError> {
        self.decode_within(payload, messages, ValueLimit::NONE)
    }

    fn decode_within(
        &self,
        payload: &[u8],
        messages: &MessagePaths<'_>,
        limit: ValueLimit,
    ) -> Result<Vec<PayloadField>, PayloadFormatError> {
        let profile = &*self.profile;
        let Some(body) = crate::e2e_frame::body(profile, payload) else {
            return Err(PayloadFormatError::Truncated(payload.len()));
        };
        let read = match &self.linked {
            Some(linked) => linked.read(&body, limit),
            None => Protobuf.decode_within(&body, messages, limit),
        };
        let mut fields = read.map_err(|error| rebase_error(error, profile))?;
        for field in &mut fields {
            (field.start, field.end) = profile.frame_span_of(field.start, field.end);
        }
        Ok(fields)
    }
}
