// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The authentication a node's document asks for, as data: the usrpwd dictionary as its entries,
//! the credential the node presents, and the RSA identity as its checked key material. Every
//! refusal of a credential the open makes is made here, when the document is read; an engine
//! builds its authentication methods from the statement and refuses nothing.
//!
//! # What a bad document does
//!
//! It fails the open. A node told to demand credentials from a file it cannot read, or from a
//! file that holds nobody, is not one that should start and hope: the alternative to refusing is
//! a node that believes it is protected and admits every peer. (Upstream folds an empty
//! dictionary to "no authentication" and opens; that is the same hole reached by a quieter road,
//! and this surface reports it as the configuration error it is.) A user without a password, or
//! a password without a user, is half a credential and is refused for the same reason: it cannot
//! authenticate to anything, and the node would only discover that when a peer refuses it. An RSA
//! identity that cannot be loaded (half a pair, a key that does not parse, a public key that is
//! not the private key's) is refused by its loader (`crate::pubkey_identity`).
//!
//! # Why the type exists in every build
//!
//! The statement is a field of the open plan in every build, and a build without a credential
//! feature states none: only what the statement holds is gated.

#[cfg(feature = "access-extauth-pubkey")]
use crate::pubkey_identity::{identity_from_config, PubKeyIdentity, PubKeyLoadError};
#[cfg(feature = "access-extauth-pubkey")]
use crate::pubkey_pem::PubKeyPemConfig;
#[cfg(feature = "access-extauth-usrpwd")]
use crate::secret_text::SecretText;
#[cfg(feature = "access-extauth-usrpwd")]
use crate::usrpwd_file::{read_dictionary, CredentialTable, DictionaryLoadError};

/// Why a node's authentication could not be read from its document.
#[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
#[derive(Debug)]
pub enum AuthStatementError {
    /// The dictionary file could not be read or parsed.
    #[cfg(feature = "access-extauth-usrpwd")]
    Dictionary(DictionaryLoadError),
    /// The dictionary parsed and holds no user, so it would admit nobody and its node would be a
    /// listener no peer can reach.
    #[cfg(feature = "access-extauth-usrpwd")]
    EmptyDictionary,
    /// One of `user` and `password` is stated without the other.
    #[cfg(feature = "access-extauth-usrpwd")]
    IncompleteCredential,
    /// The RSA identity the pubkey keys name could not be loaded.
    #[cfg(feature = "access-extauth-pubkey")]
    PubKey(PubKeyLoadError),
}

#[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
impl core::fmt::Display for AuthStatementError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            #[cfg(feature = "access-extauth-usrpwd")]
            Self::Dictionary(e) => write!(f, "the usrpwd dictionary cannot be loaded: {e}"),
            #[cfg(feature = "access-extauth-usrpwd")]
            Self::EmptyDictionary => f.write_str("the usrpwd dictionary holds no user"),
            #[cfg(feature = "access-extauth-usrpwd")]
            Self::IncompleteCredential => {
                f.write_str("the usrpwd user and password must be stated together")
            }
            #[cfg(feature = "access-extauth-pubkey")]
            Self::PubKey(e) => write!(f, "the pubkey identity cannot be loaded: {e}"),
        }
    }
}

#[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
impl std::error::Error for AuthStatementError {}

/// The authentication one node states: what it verifies of the peers it accepts and what it
/// presents to the peers it dials. Printed as which of its parts are stated and nothing of what
/// they hold: it holds passwords and a private key.
#[derive(Clone, Default)]
pub struct AuthStatement {
    /// The users a peer must present one of to be accepted: `dictionary_file`'s entries.
    #[cfg(feature = "access-extauth-usrpwd")]
    dictionary: Option<CredentialTable>,
    /// The user and password the node presents when it dials: `user` and `password`.
    #[cfg(feature = "access-extauth-usrpwd")]
    credential: Option<(String, SecretText)>,
    /// The RSA identity the node presents when it dials and asks of the peers it accepts.
    #[cfg(feature = "access-extauth-pubkey")]
    identity: Option<PubKeyIdentity>,
}

impl core::fmt::Debug for AuthStatement {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut out = f.debug_struct("AuthStatement");
        let out = &mut out;
        #[cfg(feature = "access-extauth-usrpwd")]
        out.field("dictionary", &self.dictionary.is_some())
            .field("credential", &self.credential.is_some());
        #[cfg(feature = "access-extauth-pubkey")]
        out.field("identity", &self.identity.is_some());
        out.finish()
    }
}

impl AuthStatement {
    /// The users the node admits, or `None` for a node that verifies no usrpwd credential.
    #[cfg(feature = "access-extauth-usrpwd")]
    pub fn dictionary(&self) -> Option<&CredentialTable> {
        self.dictionary.as_ref()
    }

    /// The user and password the node presents, or `None` for a node that presents none.
    #[cfg(feature = "access-extauth-usrpwd")]
    pub fn credential(&self) -> Option<(&str, &SecretText)> {
        self.credential
            .as_ref()
            .map(|(user, password)| (user.as_str(), password))
    }

    /// The node's RSA identity, or `None` for a node that states none.
    #[cfg(feature = "access-extauth-pubkey")]
    pub fn identity(&self) -> Option<&PubKeyIdentity> {
        self.identity.as_ref()
    }

    /// The authentication a node's `transport/auth/usrpwd/*` keys ask for, or `None` for a
    /// node that states none of them.
    #[cfg(feature = "access-extauth-usrpwd")]
    pub fn from_usrpwd_config(
        dictionary_file: Option<&str>,
        user: Option<&str>,
        password: Option<&SecretText>,
    ) -> Result<Option<Self>, AuthStatementError> {
        let credential = match (user, password) {
            (None, None) => None,
            (Some(user), Some(password)) => Some((user.to_owned(), password.clone())),
            _ => return Err(AuthStatementError::IncompleteCredential),
        };
        let dictionary = match dictionary_file {
            None => None,
            Some(path) => {
                let table = read_dictionary(path).map_err(AuthStatementError::Dictionary)?;
                if table.is_empty() {
                    return Err(AuthStatementError::EmptyDictionary);
                }
                Some(table)
            }
        };
        if dictionary.is_none() && credential.is_none() {
            return Ok(None);
        }
        Ok(Some(Self {
            dictionary,
            credential,
            #[cfg(feature = "access-extauth-pubkey")]
            identity: None,
        }))
    }

    /// `auth` with the RSA identity the four `transport/auth/pubkey` keys name added to it, or
    /// `auth` unchanged for a node that states none of them.
    ///
    /// The identity is read by its loader, which applies upstream's precedence (the inline PEM
    /// pair before the file pair) and its refusals; a pair that cannot be loaded is an error and
    /// not a node without the identity.
    #[cfg(feature = "access-extauth-pubkey")]
    pub fn with_pubkey_config(
        auth: Option<Self>,
        config: PubKeyPemConfig<'_>,
    ) -> Result<Option<Self>, AuthStatementError> {
        let Some(identity) = identity_from_config(config).map_err(AuthStatementError::PubKey)?
        else {
            return Ok(auth);
        };
        let mut auth = auth.unwrap_or_default();
        auth.identity = Some(identity);
        Ok(Some(auth))
    }
}

#[cfg(all(test, feature = "access-extauth-usrpwd"))]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn file(text: &str) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().expect("a temp file");
        f.write_all(text.as_bytes()).expect("write");
        f
    }

    fn secret(text: &str) -> SecretText {
        SecretText::new(text)
    }

    #[test]
    fn a_document_that_states_nothing_states_no_authentication() {
        assert!(AuthStatement::from_usrpwd_config(None, None, None)
            .expect("nothing to refuse")
            .is_none());
    }

    #[test]
    fn a_dictionary_is_held_as_its_entries_and_no_credential() {
        let f = file("alice:s3cret\n");
        let auth = AuthStatement::from_usrpwd_config(f.path().to_str(), None, None)
            .expect("readable")
            .expect("a dictionary asks for authentication");
        assert_eq!(
            auth.dictionary(),
            Some(&vec![(b"alice".to_vec(), b"s3cret".to_vec())])
        );
        assert!(auth.credential().is_none());
    }

    #[test]
    fn a_user_and_password_are_held_as_the_credential_and_no_dictionary() {
        let auth = AuthStatement::from_usrpwd_config(None, Some("alice"), Some(&secret("s3cret")))
            .expect("whole")
            .expect("a credential asks for authentication");
        let (user, password) = auth.credential().expect("held");
        assert_eq!((user, password.expose()), ("alice", "s3cret"));
        assert!(auth.dictionary().is_none());
    }

    /// A statement prints which of its parts are stated and none of what they hold; the CONTROL,
    /// one that states nothing, prints no part as stated. Turned red by a user or a password
    /// reaching the printed text.
    #[test]
    fn a_statement_prints_which_parts_it_states_and_nothing_they_hold() {
        let unstated = format!("{:?}", AuthStatement::default());
        assert!(
            unstated.contains("credential: false"),
            "CONTROL: {unstated}"
        );
        let auth = AuthStatement::from_usrpwd_config(None, Some("alice"), Some(&secret("s3cret")))
            .expect("whole")
            .expect("a credential asks for authentication");
        let printed = format!("{auth:?}");
        assert!(printed.contains("credential: true"), "{printed}");
        assert!(
            !printed.contains("s3cret") && !printed.contains("alice"),
            "{printed}"
        );
    }

    #[test]
    fn half_a_credential_is_refused_whichever_half_it_is() {
        assert!(matches!(
            AuthStatement::from_usrpwd_config(None, Some("alice"), None),
            Err(AuthStatementError::IncompleteCredential)
        ));
        assert!(matches!(
            AuthStatement::from_usrpwd_config(None, None, Some(&secret("s3cret"))),
            Err(AuthStatementError::IncompleteCredential)
        ));
    }

    #[test]
    fn a_missing_dictionary_is_refused_and_not_an_unprotected_node() {
        let built =
            AuthStatement::from_usrpwd_config(Some("/nonexistent/wz-dictionary"), None, None);
        assert!(matches!(built, Err(AuthStatementError::Dictionary(_))));
    }

    #[test]
    fn a_dictionary_that_holds_nobody_is_refused() {
        let f = file("\n\n");
        let built = AuthStatement::from_usrpwd_config(f.path().to_str(), None, None);
        assert!(matches!(built, Err(AuthStatementError::EmptyDictionary)));
    }
}

#[cfg(all(test, feature = "access-extauth-pubkey"))]
mod pubkey_tests {
    use super::*;
    use rand::{rngs::StdRng, SeedableRng};
    use rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};

    /// The identity of `seed` as the two inline PEM texts the document carries, public first.
    fn pem_pair(seed: u64) -> (String, String) {
        let private = rsa::RsaPrivateKey::new(&mut StdRng::seed_from_u64(seed), 512)
            .expect("a 512-bit test key");
        let public = rsa::RsaPublicKey::from(&private)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = private
            .to_pkcs1_pem(LineEnding::LF)
            .expect("private PEM")
            .to_string();
        (public, private)
    }

    fn inline<'a>(public: Option<&'a str>, private: Option<&'a str>) -> PubKeyPemConfig<'a> {
        PubKeyPemConfig {
            public_key_pem: public,
            private_key_pem: private,
            ..PubKeyPemConfig::default()
        }
    }

    #[test]
    fn a_document_that_names_no_identity_leaves_the_statement_as_it_was() {
        assert!(
            AuthStatement::with_pubkey_config(None, PubKeyPemConfig::default())
                .expect("nothing to refuse")
                .is_none()
        );
    }

    #[test]
    fn an_identity_is_held_as_the_key_the_document_names() {
        let (public, private) = pem_pair(1);
        let auth = AuthStatement::with_pubkey_config(None, inline(Some(&public), Some(&private)))
            .expect("a loadable pair")
            .expect("an identity asks for authentication");
        let held = auth.identity().expect("the identity is held");
        let key = <rsa::RsaPrivateKey as rsa::pkcs1::DecodeRsaPrivateKey>::from_pkcs1_pem(&private)
            .expect("the key");
        assert_eq!(
            <rsa::RsaPrivateKey as rsa::pkcs1::DecodeRsaPrivateKey>::from_pkcs1_der(
                held.private_key_pkcs1_der()
            )
            .ok(),
            Some(key)
        );
    }

    #[test]
    fn half_a_pair_is_refused_and_not_a_node_without_the_identity() {
        let (public, private) = pem_pair(2);
        assert!(matches!(
            AuthStatement::with_pubkey_config(None, inline(Some(&public), None)),
            Err(AuthStatementError::PubKey(_))
        ));
        assert!(matches!(
            AuthStatement::with_pubkey_config(None, inline(None, Some(&private))),
            Err(AuthStatementError::PubKey(_))
        ));
    }

    #[cfg(feature = "access-extauth-usrpwd")]
    #[test]
    fn an_identity_joins_the_credential_the_document_already_states() {
        let (public, private) = pem_pair(3);
        let usrpwd = AuthStatement::from_usrpwd_config(
            None,
            Some("alice"),
            Some(&SecretText::new("s3cret")),
        )
        .expect("whole");
        let auth = AuthStatement::with_pubkey_config(usrpwd, inline(Some(&public), Some(&private)))
            .expect("loadable")
            .expect("both");
        assert!(auth.credential().is_some());
        assert!(auth.identity().is_some());
        assert!(auth.dictionary().is_none());
    }
}
