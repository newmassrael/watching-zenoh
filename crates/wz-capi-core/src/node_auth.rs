// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The authentication a node holds, built from what its document states and installed on each of
//! its sessions before the first wire byte.
//!
//! `transport/auth/usrpwd/*` and `transport/auth/pubkey/*` are read, and refused when they cannot
//! be held, by the configuration's reader (`wz_open_plan::auth_statement`), which hands the
//! result over as data. This module is where that data becomes behaviour, for both halves:
//!
//!   * a dictionary makes the node a RESPONDER: a peer it accepts reaches Established only
//!     by presenting a user of that dictionary;
//!   * a user and password make the node an INITIATOR: a peer it dials is shown that
//!     credential when it asks.
//!
//! An RSA identity is used on both sides, as upstream's is: the node presents the key to the
//! peers it dials and asks a key of the peers it accepts. The set of peer keys it admits is
//! upstream's from-config set, which is EMPTY and shared by every session of the node; on the two
//! sides an empty set means opposite things (`PubKeyLookup::admits_initiator` and
//! `admits_responder` carry the two rules), so such a node reaches any peer it dials and admits no
//! peer that dials it.
//!
//! # Why the type exists in every build
//!
//! [`NodeAuth`] is a field of the node's open parameters, which the zenoh-pico ABI fills in too
//! (with `None`). Cargo unifies features across a workspace, so a field that existed only under
//! the credential features would break that ABI's literal in any build that also built zenoh-c's.
//! The type is therefore always there and carries nothing without them; only what builds one and
//! what it does with the credentials is gated.

#[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
use std::sync::Arc;

#[cfg(feature = "access-extauth-usrpwd")]
use wz_auth::usrpwd::UsrPwdMethod;
use wz_open_plan::auth_statement::AuthStatement;
#[cfg(feature = "access-extauth-usrpwd")]
use wz_open_plan::secret_text::SecretText;
#[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
use wz_runtime_tokio::accept_loop::{AuthRole, SessionAuth};
#[cfg(feature = "access-extauth-pubkey")]
use wz_runtime_tokio::extauth_pubkey::PubKeyMethod;
#[cfg(feature = "access-extauth-pubkey")]
use wz_runtime_tokio::extauth_pubkey_store::PubKeyLookup;
#[cfg(feature = "access-extauth-usrpwd")]
use wz_runtime_tokio::extauth_usrpwd_store::UsrPwdStore;
#[cfg(feature = "access-extauth-pubkey")]
use wz_runtime_tokio::rsa::pkcs1::DecodeRsaPrivateKey;
#[cfg(feature = "access-extauth-pubkey")]
use wz_runtime_tokio::rsa::RsaPrivateKey;
#[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
use wz_session_core::auth_dispatch::{AuthDispatch, AuthMethod};

/// The RSA identity a node's pubkey keys name, and the set of peer keys it admits.
#[cfg(feature = "access-extauth-pubkey")]
#[derive(Clone)]
struct PubKeyIdentity {
    /// The node's private key; its public half is derived from it by the method.
    key: RsaPrivateKey,
    /// The peer keys the node admits, one set for every session of the node, as upstream holds
    /// one per transport manager.
    lookup: PubKeyLookup,
}

/// The authentication one node holds: what it verifies of the peers it accepts and what it
/// presents to the peers it dials. Never printed: it holds a password and a private key.
#[derive(Clone)]
pub struct NodeAuth {
    /// The credentials a peer must hold a user of to be accepted. Shared by every session's
    /// method, so a user added to it is admitted by the next handshake.
    #[cfg(feature = "access-extauth-usrpwd")]
    responder: Option<UsrPwdStore>,
    /// The user and password this node presents when it dials.
    #[cfg(feature = "access-extauth-usrpwd")]
    initiator: Option<(String, SecretText)>,
    /// The RSA identity this node presents when it dials and asks of the peers it accepts.
    #[cfg(feature = "access-extauth-pubkey")]
    pubkey: Option<PubKeyIdentity>,
}

#[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
impl NodeAuth {
    /// What this node presents to a peer it dials: the methods of the credentials it states, or
    /// `None` for a node that states none. A fresh value for each session, so no handshake shares
    /// state.
    pub fn dial_dispatch(&self) -> Option<AuthDispatch> {
        let mut methods: Vec<Box<dyn AuthMethod>> = Vec::new();
        #[cfg(feature = "access-extauth-pubkey")]
        if let Some(identity) = self.pubkey.as_ref() {
            methods.push(Box::new(PubKeyMethod::initiator_with_store(
                identity.key.clone(),
                identity.lookup.clone(),
            )));
        }
        #[cfg(feature = "access-extauth-usrpwd")]
        if let Some((user, password)) = self.initiator.as_ref() {
            methods.push(Box::new(UsrPwdMethod::initiator(
                user.as_bytes().to_vec(),
                password.expose().as_bytes().to_vec(),
            )));
        }
        (!methods.is_empty()).then(|| AuthDispatch::new(methods))
    }

    /// What this node verifies of a peer it accepts: the methods of the credentials it states,
    /// or `None` for a node that states none.
    pub fn accept_dispatch(&self) -> Option<AuthDispatch> {
        let mut methods: Vec<Box<dyn AuthMethod>> = Vec::new();
        #[cfg(feature = "access-extauth-pubkey")]
        if let Some(identity) = self.pubkey.as_ref() {
            // The challenge is drawn by the session itself at each InitAck, for this method
            // alone.
            methods.push(Box::new(PubKeyMethod::responder_with_store(
                identity.key.clone(),
                identity.lookup.clone(),
            )));
        }
        #[cfg(feature = "access-extauth-usrpwd")]
        if let Some(store) = self.responder.as_ref() {
            // The challenge nonce is drawn by the session itself at each InitAck, from OS
            // entropy; the `0` is the sentinel the method is built with.
            methods.push(Box::new(UsrPwdMethod::responder_with_source(
                Box::new(store.clone()),
                0,
            )));
        }
        (!methods.is_empty()).then(|| AuthDispatch::new(methods))
    }

    /// How each session of the node builds its authentication, for the accept loop
    /// ([`SessionAuth`]): by the side of the handshake the session is opened from.
    pub fn session_auth(&self) -> SessionAuth {
        let auth = self.clone();
        Arc::new(move |role| match role {
            AuthRole::Accept => auth.accept_dispatch(),
            AuthRole::Dial => auth.dial_dispatch(),
        })
    }
}

impl NodeAuth {
    /// The authentication the document stated, as this engine's methods. Refuses nothing: the
    /// reader refused what could not be held when it read the document.
    pub fn from_statement(statement: &AuthStatement) -> Self {
        #[cfg(not(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey")))]
        let _ = statement;
        Self {
            #[cfg(feature = "access-extauth-usrpwd")]
            responder: statement
                .dictionary()
                .map(|table| UsrPwdStore::with_table(table.clone())),
            #[cfg(feature = "access-extauth-usrpwd")]
            initiator: statement
                .credential()
                .map(|(user, password)| (user.to_owned(), password.clone())),
            #[cfg(feature = "access-extauth-pubkey")]
            pubkey: statement.identity().map(|identity| PubKeyIdentity {
                // The reader checked the key by rsa's own rules
                // (`wz_open_plan::pubkey_identity`, whose tests pin the two verdicts equal).
                key: RsaPrivateKey::from_pkcs1_der(identity.private_key_pkcs1_der())
                    .expect("an identity the reader held is a key rsa decodes"),
                lookup: PubKeyLookup::gated(Vec::new()),
            }),
        }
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

    /// The node a usrpwd statement builds.
    fn built(
        dictionary: Option<&str>,
        user: Option<&str>,
        password: Option<&SecretText>,
    ) -> NodeAuth {
        let statement = AuthStatement::from_usrpwd_config(dictionary, user, password)
            .expect("a statement the reader holds")
            .expect("a statement that asks for authentication");
        NodeAuth::from_statement(&statement)
    }

    #[test]
    fn a_statement_of_nothing_builds_nothing_on_either_side() {
        let auth = NodeAuth::from_statement(&AuthStatement::default());
        assert!(auth.accept_dispatch().is_none());
        assert!(auth.dial_dispatch().is_none());
    }

    #[test]
    fn a_dictionary_builds_a_responder_and_no_initiator() {
        let f = file("alice:s3cret\n");
        let auth = built(f.path().to_str(), None, None);
        assert!(auth.accept_dispatch().is_some());
        assert!(auth.dial_dispatch().is_none());
    }

    #[test]
    fn a_user_and_password_build_an_initiator_and_no_responder() {
        let auth = built(None, Some("alice"), Some(&secret("s3cret")));
        assert!(auth.dial_dispatch().is_some());
        assert!(auth.accept_dispatch().is_none());
    }

    #[test]
    fn a_session_builds_by_the_side_it_is_opened_from() {
        let f = file("alice:s3cret\n");
        let auth = built(f.path().to_str(), Some("bob"), Some(&secret("hunter2")));
        let build = auth.session_auth();
        let accepted = build(AuthRole::Accept).expect("an accepted session verifies");
        let dialled = build(AuthRole::Dial).expect("a dialled session presents");
        assert_eq!(accepted.method_count(), 1);
        assert_eq!(dialled.method_count(), 1);
    }
}

#[cfg(all(test, feature = "access-extauth-pubkey"))]
mod pubkey_tests {
    use super::*;
    use wz_open_plan::pubkey_pem::PubKeyPemConfig;
    use wz_runtime_tokio::extauth_pubkey::generate_keypair;
    use wz_runtime_tokio::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
    use wz_runtime_tokio::rsa::RsaPublicKey;

    /// The statement of a fresh identity stated as inline PEM text, on top of `auth`.
    fn with_identity(auth: Option<AuthStatement>) -> AuthStatement {
        let private = generate_keypair(512).expect("a 512-bit test key");
        let public = RsaPublicKey::from(&private)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = private
            .to_pkcs1_pem(LineEnding::LF)
            .expect("private PEM")
            .to_string();
        AuthStatement::with_pubkey_config(
            auth,
            PubKeyPemConfig {
                public_key_pem: Some(&public),
                private_key_pem: Some(&private),
                ..PubKeyPemConfig::default()
            },
        )
        .expect("a loadable identity")
        .expect("an identity")
    }

    #[test]
    fn an_identity_builds_a_method_on_both_sides() {
        let auth = NodeAuth::from_statement(&with_identity(None));
        let build = auth.session_auth();
        assert_eq!(
            build(AuthRole::Dial)
                .expect("a dialled session presents the key")
                .method_count(),
            1
        );
        assert_eq!(
            build(AuthRole::Accept)
                .expect("an accepted session asks for a key")
                .method_count(),
            1
        );
    }

    /// Upstream builds its from-config set empty, and the node keeps it so: on the accepting
    /// side that admits nobody, on the dialling side anybody.
    #[test]
    fn the_admitted_set_is_upstreams_empty_one() {
        let auth = NodeAuth::from_statement(&with_identity(None));
        let identity = auth.pubkey.as_ref().expect("the identity is held");
        assert!(!identity.lookup.is_disabled());
        assert_eq!(identity.lookup.len(), Some(0));
    }

    #[cfg(feature = "access-extauth-usrpwd")]
    #[test]
    fn an_identity_joins_the_usrpwd_credentials_the_node_already_states() {
        let usrpwd = AuthStatement::from_usrpwd_config(
            None,
            Some("alice"),
            Some(&SecretText::new("s3cret")),
        )
        .expect("whole");
        let auth = NodeAuth::from_statement(&with_identity(usrpwd));
        assert_eq!(
            auth.dial_dispatch().expect("presents both").method_count(),
            2
        );
        assert_eq!(
            auth.accept_dispatch().expect("asks the key").method_count(),
            1,
            "the node states no dictionary, so it asks the key alone"
        );
    }
}
