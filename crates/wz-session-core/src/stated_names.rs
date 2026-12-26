// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `WZ_POLICY_` and `WZ_LIMIT_` names a build's environment states and the build has no policy
//! or limit by, which the build script refuses. The crate reads each name where a generated
//! declaration names it (`policy_generated.rs`, `caps_generated.rs`, `limits_generated.rs`), so a
//! name none does is read by nothing: a misspelt or a retired one would leave the build at the
//! default, and say so nowhere.
//!
//! The script runs where a name of the declaration changes in the environment, among the other
//! things it reads. Cargo has no word for "any name", so a build already made is not judged again
//! by an undeclared name added alone.

use std::string::String;
use std::vec::Vec;

/// What every name of the environment that states a policy or a limit begins with.
const PREFIXES: [&str; 2] = ["WZ_POLICY_", "WZ_LIMIT_"];

/// Whether `name` states a policy or a limit, declared or not.
fn states(name: &str) -> bool {
    PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// The names `generated`, the texts of the generated declarations, read: each a string literal of
/// its own. The retired ones are among them, refused there with the reason each went.
pub(crate) fn declared<'a>(generated: &'a [&'a str]) -> impl Iterator<Item = &'a str> {
    generated
        .iter()
        .flat_map(|text| text.split('"'))
        .filter(|text| {
            states(text)
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        })
}

/// The names of `environment` that state a policy or a limit `generated` does not read, in order.
pub(crate) fn undeclared(
    environment: impl Iterator<Item = String>,
    generated: &[&str],
) -> Vec<String> {
    let mut names: Vec<String> = environment
        .filter(|name| states(name))
        .filter(|name| !declared(generated).any(|known| known == name))
        .collect();
    names.sort_unstable();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;

    const GENERATED: [&str; 3] = [
        include_str!("policy_generated.rs"),
        include_str!("caps_generated.rs"),
        include_str!("limits_generated.rs"),
    ];

    fn refused(environment: &[&str]) -> Vec<String> {
        undeclared(environment.iter().map(ToString::to_string), &GENERATED)
    }

    /// A policy's name, a value's allowance, a limit's name, one a crate below this one sizes its
    /// tables by and each domain rule are read, and a retired name is left to its own refusal,
    /// which says why it went. Turned red by a form of name a declaration reads and `declared` does
    /// not find, or by a declaration left out of those the script reads.
    #[test]
    fn a_name_the_declaration_reads_is_no_refusal() {
        assert_eq!(
            refused(&[
                "WZ_POLICY_DROPPABLE",
                "WZ_POLICY_DROPPABLE_ALLOWS_CONGESTION_CONTROL",
                "WZ_POLICY_DOMAINS",
                "WZ_POLICY_REPLY_EXT_CHAIN",
                "WZ_LIMIT_MAX_FACES",
                "WZ_LIMIT_QUIC_SENT_ROWS",
                "WZ_LIMIT_DOMAINS",
                "WZ_LIMIT_HELD_SMALL_PAYLOAD_BLOCKS",
            ]),
            Vec::<String>::new()
        );
    }

    /// A misspelt policy, limit or value, or a value stated as a name, is refused by the name it was
    /// stated by, each of them; a name of another kind is not this rule's. Turned red by a refusal
    /// that matches a part of a name.
    #[test]
    fn every_name_nothing_is_stated_by_is_told() {
        assert_eq!(
            refused(&[
                "WZ_POLICY_DROPABLE",
                "WZ_LIMIT_MAX_FACE",
                "PATH",
                "WZ_POLICY_DROPPABLE_ALLOWS_NOTHING",
                "WZ_POLICY_",
                "WZ_LIMIT_MAX_FACES",
                "WZ_STATIC_KEY_IDS",
                "WZ_POLICY_DROPPABLE",
                "WZ_POLICY_DROPPABLE_CONGESTION_CONTROL",
            ]),
            [
                "WZ_LIMIT_MAX_FACE",
                "WZ_POLICY_",
                "WZ_POLICY_DROPABLE",
                "WZ_POLICY_DROPPABLE_ALLOWS_NOTHING",
                "WZ_POLICY_DROPPABLE_CONGESTION_CONTROL",
            ]
        );
    }

    /// A text of the declaration that only begins as a name, a refusal's own words, is no name.
    #[test]
    fn a_sentence_that_begins_with_a_name_is_none() {
        let generated = [
            r#"stated("WZ_POLICY_A"), "WZ_POLICY_B is neither", "WZ_POLICY_C1""#,
            r#"stated("WZ_LIMIT_D"), "WZ_LIMIT_E is retired""#,
        ];
        assert_eq!(
            declared(&generated).collect::<Vec<_>>(),
            ["WZ_POLICY_A", "WZ_POLICY_C1", "WZ_LIMIT_D"]
        );
    }
}
