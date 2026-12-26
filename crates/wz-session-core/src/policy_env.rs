// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `WZ_POLICY_` names a build's environment states and the build has no policy by, which the
//! build script refuses. The crate reads each policy's name where the generated declaration names
//! it (`policy_generated.rs`), so a name it does not is read by nothing: a misspelt or a retired
//! policy would leave the build at the default, and say so nowhere.
//!
//! The script runs where a name of the declaration changes in the environment, among the other
//! things it reads. Cargo has no word for "any name", so a build already made is not judged again
//! by an undeclared name added alone.

use std::string::String;
use std::vec::Vec;

/// What every name of the environment that states a policy begins with.
const PREFIX: &str = "WZ_POLICY_";

/// The names `generated`, the text of the generated declaration, reads: each a string literal of
/// its own. The retired ones are among them, refused there with the reason each went.
pub(crate) fn declared(generated: &str) -> impl Iterator<Item = &str> {
    generated.split('"').filter(|text| {
        text.starts_with(PREFIX)
            && text
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    })
}

/// The names of `environment` that state a policy `generated` does not read, in order.
pub(crate) fn undeclared(
    environment: impl Iterator<Item = String>,
    generated: &str,
) -> Vec<String> {
    let mut names: Vec<String> = environment
        .filter(|name| name.starts_with(PREFIX))
        .filter(|name| !declared(generated).any(|known| known == name))
        .collect();
    names.sort_unstable();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;

    const GENERATED: &str = include_str!("policy_generated.rs");

    fn refused(environment: &[&str]) -> Vec<String> {
        undeclared(environment.iter().map(ToString::to_string), GENERATED)
    }

    /// A policy's name, a value's allowance and the domain rule are read, and a retired policy's
    /// name is left to its own refusal, which says why it went. Turned red by a form of name the
    /// declaration reads and `declared` does not find.
    #[test]
    fn a_name_the_declaration_reads_is_no_refusal() {
        assert_eq!(
            refused(&[
                "WZ_POLICY_DROPPABLE",
                "WZ_POLICY_DROPPABLE_ALLOWS_CONGESTION_CONTROL",
                "WZ_POLICY_DOMAINS",
                "WZ_POLICY_REPLY_EXT_CHAIN",
            ]),
            Vec::<String>::new()
        );
    }

    /// A misspelt policy, value or a value stated as a name is refused by the name it was stated
    /// by, each of them; a name of another kind is not this rule's. Turned red by a refusal that
    /// matches a part of a name.
    #[test]
    fn every_name_no_policy_has_is_told() {
        assert_eq!(
            refused(&[
                "WZ_POLICY_DROPABLE",
                "WZ_LIMIT_NO_SUCH",
                "PATH",
                "WZ_POLICY_DROPPABLE_ALLOWS_NOTHING",
                "WZ_POLICY_",
                "WZ_POLICY_DROPPABLE",
                "WZ_POLICY_DROPPABLE_CONGESTION_CONTROL",
            ]),
            [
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
        let generated = r#"stated("WZ_POLICY_A"), "WZ_POLICY_B is neither", "WZ_POLICY_C1""#;
        assert_eq!(
            declared(generated).collect::<Vec<_>>(),
            ["WZ_POLICY_A", "WZ_POLICY_C1"]
        );
    }
}
