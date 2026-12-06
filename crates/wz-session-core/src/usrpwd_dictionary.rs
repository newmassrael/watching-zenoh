// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The usrpwd dictionary: the `user:password` text a responder admits its peers by, read into the
//! table the method looks a user up in. Pure and free of the method's hashing, so that what reads
//! a node's document (the open plan) refuses a bad dictionary without linking the method.

use alloc::vec::Vec;

/// A responder's `(user, password)` table.
///
/// R2567 — named because three signatures carry it and clippy is right that the
/// bare tuple-vector reads poorly. Bytes rather than `String` for the reason
/// [`AuthIdentity`](crate::auth_dispatch::AuthIdentity) gives: this is what the
/// wire and the dictionary file supply, and demanding UTF-8 here would invent a
/// validation upstream does not perform at this layer.
pub type CredentialTable = Vec<(Vec<u8>, Vec<u8>)>;

/// Why a dictionary line was refused. Upstream bails the whole load on any of
/// these rather than skipping the line, and so does this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictionaryError {
    /// No `:` on the line — upstream: "invalid format".
    MissingSeparator,
    /// Empty user before the `:`.
    EmptyUser,
    /// Empty password after the `:`.
    EmptyPassword,
}

/// Parse a `user:password` dictionary into a credential table.
///
/// R2567, residual 2's PURE half. Upstream reads the file with `tokio::fs` and
/// parses it in the same function; this core is `no_std`-shaped and must not
/// grow file I/O, so only the parse lives here and the runtime does the read.
/// That split is also what makes the rules testable without a filesystem.
///
/// THE RULES ARE UPSTREAM'S, taken from its code and pinned by its own tests
/// (`usrpwd.rs` @ `async fn from_config`):
/// * one `<user>:<password>` per line, each line trimmed;
/// * blank lines skipped;
/// * split on the FIRST `:`, so a PASSWORD may legally contain one;
/// * an absent separator, an empty user, or an empty password fails the WHOLE
///   load — upstream bails rather than skipping the line, and a dictionary that
///   silently dropped a malformed entry would authenticate fewer users than its
///   operator believes.
pub fn parse_dictionary(text: &str) -> Result<CredentialTable, DictionaryError> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (user, password) = line
            .split_once(':')
            .ok_or(DictionaryError::MissingSeparator)?;
        let user = user.trim();
        if user.is_empty() {
            return Err(DictionaryError::EmptyUser);
        }
        let password = password.trim();
        if password.is_empty() {
            return Err(DictionaryError::EmptyPassword);
        }
        out.push((user.as_bytes().to_vec(), password.as_bytes().to_vec()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// R2567 — the five cases UPSTREAM'S OWN TEST exercises, so the matrix is
    /// derived rather than invented (`usrpwd.rs` @ `authenticator_usrpwd_config`
    /// writes exactly these five files and asserts ok / err / err / err / err).
    #[test]
    fn the_dictionary_rules_are_upstreams() {
        assert_eq!(
            parse_dictionary("usr1:pwd1\n"),
            Ok(alloc::vec![(b"usr1".to_vec(), b"pwd1".to_vec())])
        );
        assert_eq!(
            parse_dictionary("usr1\n"),
            Err(DictionaryError::MissingSeparator)
        );
        assert_eq!(
            parse_dictionary("usr1:\n"),
            Err(DictionaryError::EmptyPassword)
        );
        assert_eq!(parse_dictionary(":pwd1\n"), Err(DictionaryError::EmptyUser));
        assert_eq!(parse_dictionary(":\n"), Err(DictionaryError::EmptyUser));
    }

    /// R2567 — three behaviours upstream's IMPLEMENTATION has that its tests do
    /// not cover. Recorded separately because "upstream tests this" and
    /// "upstream's code happens to do this" are different strengths of claim,
    /// and a later round comparing against a newer upstream should know which
    /// is which.
    ///
    /// The colon case is the one that matters in practice: splitting on the
    /// LAST separator, or refusing extras, would silently truncate any password
    /// containing `:` and lock out its user with a "bad password" that names the
    /// wrong cause.
    #[test]
    fn the_dictionary_rules_upstream_only_implements() {
        assert_eq!(
            parse_dictionary("\n\n  \nusr1:pwd1\n\n"),
            Ok(alloc::vec![(b"usr1".to_vec(), b"pwd1".to_vec())]),
            "blank lines are skipped"
        );
        assert_eq!(
            parse_dictionary("  usr1  :  pwd1  \n"),
            Ok(alloc::vec![(b"usr1".to_vec(), b"pwd1".to_vec())]),
            "lines and fields are trimmed"
        );
        assert_eq!(
            parse_dictionary("usr1:a:b:c\n"),
            Ok(alloc::vec![(b"usr1".to_vec(), b"a:b:c".to_vec())]),
            "the FIRST colon splits, so a password may contain colons"
        );
    }

    /// R2567 — a malformed line fails the WHOLE load rather than being skipped.
    /// A dictionary that silently dropped an entry would authenticate fewer
    /// users than its operator believes, with nothing anywhere saying so.
    #[test]
    fn one_bad_line_fails_the_whole_dictionary() {
        assert_eq!(
            parse_dictionary("good:pw\nbroken\nalso:fine\n"),
            Err(DictionaryError::MissingSeparator)
        );
    }
}
