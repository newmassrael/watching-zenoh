// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The usrpwd dictionary file a node's document names (`transport/auth/usrpwd/dictionary_file`),
//! read into the table a responder admits its peers by. The parse is the session core's; this is
//! its file half, which the core, built for targets with no file system, does not have.

use std::path::Path;

use wz_session_core::usrpwd_dictionary::parse_dictionary;
pub use wz_session_core::usrpwd_dictionary::{CredentialTable, DictionaryError};

/// Why a dictionary file could not be loaded.
#[derive(Debug)]
pub enum DictionaryLoadError {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file was read but its contents are not a valid dictionary.
    Parse(DictionaryError),
}

impl core::fmt::Display for DictionaryLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read the usrpwd dictionary file: {e}"),
            Self::Parse(e) => write!(f, "invalid usrpwd dictionary file: {e:?}"),
        }
    }
}

impl std::error::Error for DictionaryLoadError {}

/// The `user:password` table the file at `path` holds, by the core's rules
/// (`wz_session_core::usrpwd_dictionary::parse_dictionary`).
pub fn read_dictionary(path: impl AsRef<Path>) -> Result<CredentialTable, DictionaryLoadError> {
    let text = std::fs::read_to_string(path).map_err(DictionaryLoadError::Io)?;
    parse_dictionary(&text).map_err(DictionaryLoadError::Parse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn a_dictionary_file_is_read_by_the_cores_rules() {
        let mut f = tempfile::NamedTempFile::new().expect("a temp file");
        f.write_all(b"alice:s3cret\n\nbob:a:b\n").expect("write");
        assert_eq!(
            read_dictionary(f.path()).expect("a valid dictionary"),
            vec![
                (b"alice".to_vec(), b"s3cret".to_vec()),
                (b"bob".to_vec(), b"a:b".to_vec()),
            ]
        );
    }

    #[test]
    fn an_unreadable_file_and_a_bad_line_are_told_apart() {
        assert!(matches!(
            read_dictionary("/nonexistent/wz-dictionary"),
            Err(DictionaryLoadError::Io(_))
        ));
        let mut f = tempfile::NamedTempFile::new().expect("a temp file");
        f.write_all(b"alice\n").expect("write");
        assert!(matches!(
            read_dictionary(f.path()),
            Err(DictionaryLoadError::Parse(
                DictionaryError::MissingSeparator
            ))
        ));
    }
}
