// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reader of a KEY TABLE: the key expressions an application's messages are put on, by the
//! number it knows each message by.
//!
//! ```text
//! {"name": "keys-a", "keys": {"257": "demo/pose", "0x102": "demo/map"}}
//! ```
//!
//! A number is written in decimal or in hexadecimal after `0x`. A key is a literal key expression:
//! a message is put on one.

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::json5::Json5Value;
use wz_session_core::keyexpr_canon::validate_keyexpr;

use crate::e2e_profile::read_name;
use crate::json_doc::{read_json, DocError, Pointer, Refused};
use crate::refusal;

/// The key under which a definition's JSON names itself a key table.
pub const KEYS_KEY: &str = "keys";

/// The most keys a table has.
pub const MAX_KEYS: usize = 4096;

/// A validated key table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyTable {
    name: String,
    /// Sorted by number.
    keys: Vec<(u64, String)>,
}

impl KeyTable {
    /// Whether `text` is a key table rather than another kind of definition: a JSON object with a
    /// [`KEYS_KEY`] member. Text that is not a JSON object answers `false`.
    pub fn is_key_table(text: &str) -> bool {
        matches!(
            read_json(text),
            Ok(Json5Value::Object(entries)) if entries.iter().any(|(k, _)| k == KEYS_KEY)
        )
    }

    /// Read and validate a key table from JSON text.
    pub fn parse(text: &str) -> Result<Self, DocError> {
        Self::from_tree(&read_json(text)?)
    }

    /// [`Self::parse`] of a document already read.
    pub fn from_tree(root: &Json5Value) -> Result<Self, DocError> {
        Self::read(root).map_err(DocError::from)
    }

    // Out of line, so the reader stays one body of this crate, which runs once and is built for
    // size, and is not made again inside a door that is built for speed.
    #[inline(never)]
    fn read(root: &Json5Value) -> Result<Self, Refused> {
        let doc = Pointer::text("");
        let entries = doc.object(root)?;
        doc.check_keys(entries, "name, keys")?;
        let name = read_name(&doc.key("name"), doc.required(entries, "name")?)?;
        let path = doc.key(KEYS_KEY);
        let members = path.object(doc.required(entries, KEYS_KEY)?)?;
        if members.is_empty() || members.len() > MAX_KEYS {
            return Err(refusal![
                path,
                "a key table has 1 to ",
                MAX_KEYS,
                " keys, this one has ",
                members.len()
            ]);
        }
        let mut keys: Vec<(u64, String)> = Vec::with_capacity(members.len());
        for (number, key) in members {
            let here = path.key(number);
            let id = here.read_uint(&Json5Value::String(number.clone()))?;
            let key = here.read_string(key)?;
            check_key(key, &here)?;
            let at = keys.partition_point(|(other, _)| *other < id);
            if keys.get(at).is_some_and(|(other, _)| *other == id) {
                return Err(refusal![here, "the number ", id, " has a key already"]);
            }
            keys.insert(at, (id, String::from(key)));
        }
        Ok(Self { name, keys })
    }

    /// The table's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The key of the message numbered `id`.
    pub fn key(&self, id: u64) -> Option<&str> {
        let at = self.keys.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        Some(&self.keys[at].1)
    }
}

fn check_key(key: &str, path: &Pointer<'_>) -> Result<(), Refused> {
    if let Err(refusal) = validate_keyexpr(key) {
        return Err(refusal![
            path,
            "`",
            key,
            "` is not a key expression: ",
            refusal
        ]);
    }
    if key.contains('*') {
        return Err(refusal![
            path,
            "`",
            key,
            "` is a pattern: a message is put on a literal key"
        ]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::string::ToString;

    use super::{DocError, KeyTable};

    #[test]
    fn a_table_answers_the_key_of_a_number() {
        let text = r#"{"name":"keys-a","keys":{"258":"demo/map","0x101":"demo/pose"}}"#;
        assert!(KeyTable::is_key_table(text));
        assert!(!KeyTable::is_key_table(r#"{"name":"keys-a"}"#));
        let table = KeyTable::parse(text).expect("a table");
        assert_eq!(table.name(), "keys-a");
        assert_eq!(table.key(257), Some("demo/pose"));
        assert_eq!(table.key(258), Some("demo/map"));
        assert_eq!(table.key(1), None);
    }

    #[test]
    fn a_table_is_refused_at_its_place() {
        for (keys, path, reason) in [
            (
                "{}",
                "/keys",
                "a key table has 1 to 4096 keys, this one has 0",
            ),
            (
                r#"{"pose":"demo/pose"}"#,
                "/keys/pose",
                "`pose` is not an unsigned integer: write decimal digits with no sign or \
                 leading zero, or `0x` and hex digits",
            ),
            (
                r#"{"16":"demo/pose","0x10":"demo/map"}"#,
                "/keys/0x10",
                "the number 16 has a key already",
            ),
            (
                r#"{"1":"demo/**"}"#,
                "/keys/1",
                "`demo/**` is a pattern: a message is put on a literal key",
            ),
            (
                r#"{"1":"demo//a"}"#,
                "/keys/1",
                "`demo//a` is not a key expression: chunk 1, byte 5: empty chunk: \
                 `//`, a leading `/` and a trailing `/` are not allowed",
            ),
        ] {
            let text = format!(r#"{{"name":"t","keys":{keys}}}"#);
            match KeyTable::parse(&text) {
                Err(DocError::Invalid {
                    path: at,
                    reason: why,
                }) => {
                    assert_eq!((at.as_str(), why), (path, reason.to_string()));
                }
                other => panic!("{keys}: {other:?}"),
            }
        }
    }
}
