// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The authentication a session's links run in their handshake, by zenoh's two methods: the
//! user-password one (`transport/auth/usrpwd`), where a dictionary makes each link the session
//! takes a RESPONDER, which reaches Established only with a peer that presents a user of it, and a
//! user and a password make each link the session dials an INITIATOR, which presents them to a
//! peer that asks; and the public-key one (`transport/auth/pubkey`), where the session's RSA
//! identity is presented on each link it dials and asked of the peer of each it takes, mutually.
//! The methods are `wz-auth`'s and the handshake's half is the session core's (`AuthDispatch`);
//! this is where a session's statement becomes a fresh method for each link, by the side it is on,
//! as upstream's transport manager builds the state of each handshake from its one configuration
//! (`io/zenoh-transport/src/unicast/establishment/ext/auth/mod.rs` @
//! `pub(crate) async fn from_config(config: &Config) -> ZResult<Self> {`).
//!
//! A session's statement is built where its links run their handshakes, the transport state that
//! installs each link's methods (`TransportState::usrpwd`, `TransportState::pubkey`), so a build
//! without it (`reassembly`) holds none.

#[cfg(feature = "reassembly")]
use alloc::boxed::Box;
#[cfg(all(feature = "auth-usrpwd", feature = "reassembly"))]
use alloc::vec::Vec;

#[cfg(all(feature = "auth-pubkey", feature = "reassembly"))]
use wz_auth::pubkey::rsa::RsaPrivateKey;
#[cfg(all(feature = "auth-pubkey", feature = "reassembly"))]
use wz_auth::pubkey::{PubKeyLookup, PubKeyMethod};
#[cfg(all(feature = "auth-usrpwd", feature = "reassembly"))]
use wz_auth::usrpwd::{CredentialTable, UsrPwdMethod};
#[cfg(feature = "reassembly")]
use wz_session_core::auth_dispatch::AuthMethod;
#[cfg(all(
    any(feature = "auth-usrpwd", feature = "auth-pubkey"),
    feature = "reassembly"
))]
use wz_session_core::handshake_bound::AuthChains;

#[cfg(feature = "reassembly")]
use crate::session_drive::SessionRole;

/// The user-password authentication of one session: what each link it takes asks of its peer and
/// what each link it dials presents. Never printed: it holds passwords.
#[cfg(all(feature = "auth-usrpwd", feature = "reassembly"))]
#[derive(Clone, Default)]
pub struct UsrPwdAuth {
    /// The users a peer one of the session's links takes must present one of, `None` for a
    /// session that asks none.
    dictionary: Option<CredentialTable>,
    /// The user and the password each link the session dials presents, `None` for a session
    /// that presents none.
    credential: Option<(Vec<u8>, Vec<u8>)>,
}

#[cfg(all(feature = "auth-usrpwd", feature = "reassembly"))]
impl UsrPwdAuth {
    /// The session asks each peer one of its links takes for a user of `dictionary`. An empty
    /// dictionary asks nothing, as upstream reads a configuration with no user.
    pub fn asking(mut self, dictionary: CredentialTable) -> Self {
        self.dictionary = (!dictionary.is_empty()).then_some(dictionary);
        self
    }

    /// The session presents `user` and `password` on each link it dials.
    pub fn presenting(mut self, user: Vec<u8>, password: Vec<u8>) -> Self {
        self.credential = Some((user, password));
        self
    }

    /// Whether the session asks a user of the peers its links take.
    pub fn asks(&self) -> bool {
        self.dictionary.is_some()
    }

    /// Whether the session presents a user to the peers its links dial.
    pub fn presents(&self) -> bool {
        self.credential.is_some()
    }

    /// The bytes usrpwd takes in the authentication extension of each handshake message of the
    /// session's links, on either side: of the user it presents, or the longest of its dictionary,
    /// whose users alone a link it takes admits, and none for a session that states neither.
    pub fn handshake_chains(&self) -> AuthChains {
        let presented = self.credential.as_ref().map(|(user, _)| user.len());
        let asked = self
            .dictionary
            .as_ref()
            .and_then(|dictionary| dictionary.iter().map(|(user, _)| user.len()).max());
        presented
            .max(asked)
            .map_or(AuthChains::NONE, wz_auth::usrpwd::handshake_chains)
    }

    /// The method a link on the `role` side of its handshake runs, built for that link alone so no
    /// two handshakes share a challenge: the responder's on a link the session takes, the
    /// initiator's on one it dials, and `None` for a side the session states nothing for. The
    /// responder's challenge is drawn by the session core at each InitAck; the `0` is the value
    /// the method is built with until then.
    pub(crate) fn method(&self, role: SessionRole) -> Option<Box<dyn AuthMethod>> {
        let method = match role {
            SessionRole::Acceptor => UsrPwdMethod::responder(self.dictionary.clone()?, 0),
            SessionRole::Initiator => {
                let (user, password) = self.credential.clone()?;
                UsrPwdMethod::initiator(user, password)
            }
        };
        Some(Box::new(method))
    }
}

#[cfg(all(feature = "auth-usrpwd", feature = "reassembly"))]
impl core::fmt::Debug for UsrPwdAuth {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UsrPwdAuth")
            .field("asks", &self.asks())
            .field("presents", &self.presents())
            .finish()
    }
}

/// The public-key authentication of one session: the RSA identity each link it dials presents and
/// each link it takes asks its peer's of, and the peer keys it admits. Never printed: it holds a
/// private key.
#[cfg(all(feature = "auth-pubkey", feature = "reassembly"))]
#[derive(Clone)]
pub struct PubKeyAuth {
    /// The session's private key; the method derives its public half from it.
    key: RsaPrivateKey,
    /// The peer keys the session admits, one set every link's method reads, so a key added to it
    /// is admitted by the next handshake.
    lookup: PubKeyLookup,
}

#[cfg(all(feature = "auth-pubkey", feature = "reassembly"))]
impl PubKeyAuth {
    /// The session holds the identity `key` and admits the peer keys `lookup` admits: each link
    /// it takes refuses an initiator whose key a gated `lookup` does not hold, and each it dials
    /// refuses a responder whose key a gated, non-empty `lookup` does not hold, as upstream's
    /// lookup reads on the two sides.
    pub fn new(key: RsaPrivateKey, lookup: PubKeyLookup) -> Self {
        Self { key, lookup }
    }

    /// The peer keys the session admits, the set every link's method reads.
    pub fn lookup(&self) -> &PubKeyLookup {
        &self.lookup
    }

    /// The bytes pubkey takes in the authentication extension of each handshake message of the
    /// session's links, on either side, by the session's key and the widest a peer's may be.
    pub fn handshake_chains(&self) -> AuthChains {
        wz_auth::pubkey::handshake_chains(&self.key)
    }

    /// The method a link on the `role` side of its handshake runs, built for that link alone so no
    /// two handshakes share a challenge, over the session's one set of admitted keys. The
    /// responder's challenge is drawn by the session core at each InitAck.
    pub(crate) fn method(&self, role: SessionRole) -> Box<dyn AuthMethod> {
        let (key, lookup) = (self.key.clone(), self.lookup.clone());
        Box::new(match role {
            SessionRole::Acceptor => PubKeyMethod::responder_with_store(key, lookup),
            SessionRole::Initiator => PubKeyMethod::initiator_with_store(key, lookup),
        })
    }
}

#[cfg(all(feature = "auth-pubkey", feature = "reassembly"))]
impl core::fmt::Debug for PubKeyAuth {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PubKeyAuth")
            .field("admits", &self.lookup.len())
            .finish_non_exhaustive()
    }
}

#[cfg(all(test, feature = "auth-usrpwd", feature = "reassembly"))]
mod usrpwd_tests {
    use super::*;
    use wz_session_core::auth_dispatch::id;

    fn table() -> CredentialTable {
        alloc::vec![(b"alice".to_vec(), b"secret".to_vec())]
    }

    /// A session that states nothing runs no authentication on either side. Turned red by a
    /// method built from nothing, which would make a responder that admits no peer.
    #[test]
    fn a_session_that_states_nothing_runs_no_authentication() {
        let auth = UsrPwdAuth::default();
        assert!(auth.method(SessionRole::Acceptor).is_none());
        assert!(auth.method(SessionRole::Initiator).is_none());
    }

    /// A dictionary is asked on the links the session takes and a credential presented on those it
    /// dials, each on its own side alone. Turned red by a method on the side the session stated
    /// nothing for.
    #[test]
    fn each_side_runs_the_method_of_what_the_session_states_for_it() {
        let asking = UsrPwdAuth::default().asking(table());
        assert_eq!(
            asking.method(SessionRole::Acceptor).map(|m| m.id()),
            Some(id::USRPWD)
        );
        assert!(asking.method(SessionRole::Initiator).is_none());
        let presenting = UsrPwdAuth::default().presenting(b"alice".to_vec(), b"secret".to_vec());
        assert!(presenting.method(SessionRole::Acceptor).is_none());
        assert_eq!(
            presenting.method(SessionRole::Initiator).map(|m| m.id()),
            Some(id::USRPWD)
        );
    }

    /// An empty dictionary asks nothing, as upstream folds one with no user. Turned red by a
    /// responder over no user, which refuses every peer.
    #[test]
    fn an_empty_dictionary_asks_nothing() {
        let auth = UsrPwdAuth::default().asking(CredentialTable::new());
        assert!(!auth.asks());
        assert!(auth.method(SessionRole::Acceptor).is_none());
    }

    /// A session's chains are those of the longest user it presents or asks, whichever side
    /// states it, and none for a session that states nothing. Turned red by chains read off one
    /// side alone, which a link of the other overruns, or chains counted for no method.
    #[test]
    fn the_chains_are_the_longest_users_it_presents_or_asks() {
        use wz_auth::usrpwd::handshake_chains;
        assert_eq!(UsrPwdAuth::default().handshake_chains(), AuthChains::NONE);
        let long = alloc::vec![b'u'; 200];
        let asking = UsrPwdAuth::default().asking(alloc::vec![
            (b"alice".to_vec(), b"secret".to_vec()),
            (long.clone(), b"secret".to_vec()),
        ]);
        assert_eq!(asking.handshake_chains(), handshake_chains(200));
        let presenting = UsrPwdAuth::default().presenting(long, b"secret".to_vec());
        assert_eq!(presenting.handshake_chains(), handshake_chains(200));
        assert_eq!(
            presenting.asking(table()).handshake_chains(),
            handshake_chains(200),
            "the presented user is the longer"
        );
        assert_eq!(
            UsrPwdAuth::default()
                .presenting(b"bob".to_vec(), b"secret".to_vec())
                .asking(table())
                .handshake_chains(),
            handshake_chains(b"alice".len()),
            "the dictionary's user is the longer"
        );
        assert_ne!(handshake_chains(200), handshake_chains(5), "CONTROL");
    }

    /// The printed form names neither a user nor a password. Turned red by a derived `Debug`.
    #[test]
    fn the_printed_form_holds_no_secret() {
        let auth = UsrPwdAuth::default()
            .asking(table())
            .presenting(b"alice".to_vec(), b"secret".to_vec());
        let printed = alloc::format!("{auth:?}");
        assert!(
            !printed.contains("alice") && !printed.contains("secret"),
            "{printed}"
        );
    }
}

#[cfg(all(test, feature = "auth-pubkey", feature = "reassembly"))]
mod pubkey_tests {
    use super::*;
    use alloc::vec::Vec;
    use wz_auth::pubkey::generate_keypair;
    use wz_auth::pubkey::rsa::RsaPublicKey;
    use wz_session_core::auth_dispatch::{AuthDispatch, AuthError};
    use wz_session_core::transport_profile::ExtEntryOwned;

    fn key() -> RsaPrivateKey {
        generate_keypair(512).expect("a 512-bit test key")
    }

    fn exts(ext: Option<ExtEntryOwned>) -> Vec<ExtEntryOwned> {
        ext.into_iter().collect()
    }

    /// The four messages of a handshake between a link that dials, running `initiator`, and one
    /// that takes it, running `responder`, through the session core's dispatch as a link runs
    /// them; the responder's verdict.
    fn handshake(
        initiator: Box<dyn AuthMethod>,
        responder: Box<dyn AuthMethod>,
    ) -> Result<(), AuthError> {
        let mut open = AuthDispatch::new(alloc::vec![initiator]);
        let mut accept = AuthDispatch::new(alloc::vec![responder]);
        accept.set_drawn_challenges(&[Some(0x1122_3344_5566_7788)]);
        let init_syn = open.open_init_syn()?;
        accept.accept_recv_init_syn(&exts(init_syn))?;
        let init_ack = accept.accept_init_ack()?;
        open.open_recv_init_ack(&exts(init_ack))?;
        let open_syn = open.open_open_syn()?;
        accept.accept_recv_open_syn(&exts(open_syn))?;
        let open_ack = accept.accept_open_ack()?;
        open.open_recv_open_ack(&exts(open_ack))?;
        Ok(())
    }

    /// A link a session dials and a link another takes complete the handshake when the taker
    /// admits the dialler's key, and not when it admits none. Turned red by a method of the wrong
    /// side, whose four messages do not answer each other.
    #[test]
    fn a_dialled_link_reaches_a_taken_one_that_admits_its_key() {
        let client_key = key();
        let client_public = RsaPublicKey::from(&client_key);
        let client = PubKeyAuth::new(client_key, PubKeyLookup::gated(Vec::new()));
        let admitting = PubKeyAuth::new(key(), PubKeyLookup::gated(alloc::vec![client_public]));
        assert_eq!(
            handshake(
                client.method(SessionRole::Initiator),
                admitting.method(SessionRole::Acceptor)
            ),
            Ok(())
        );
        let admitting_none = PubKeyAuth::new(key(), PubKeyLookup::gated(Vec::new()));
        assert!(handshake(
            client.method(SessionRole::Initiator),
            admitting_none.method(SessionRole::Acceptor)
        )
        .is_err());
    }

    /// A key added to the session's set after a link's method was made is admitted by that
    /// method's handshake: every link reads the one set. Turned red by a method built over a copy
    /// of the set.
    #[test]
    fn a_key_the_session_admits_later_is_admitted_by_a_link_already_made() {
        let client_key = key();
        let client_public = RsaPublicKey::from(&client_key);
        let client = PubKeyAuth::new(client_key, PubKeyLookup::gated(Vec::new()));
        let listener = PubKeyAuth::new(key(), PubKeyLookup::gated(Vec::new()));
        let made_before = listener.clone().method(SessionRole::Acceptor);
        assert!(listener.lookup().add_pubkey(client_public));
        assert_eq!(
            handshake(client.method(SessionRole::Initiator), made_before),
            Ok(())
        );
    }

    /// The printed form names how many keys the session admits and nothing of its own key.
    /// Turned red by a derived `Debug`, which prints the private key's parts.
    #[test]
    fn the_printed_form_holds_no_key() {
        let auth = PubKeyAuth::new(key(), PubKeyLookup::gated(Vec::new()));
        assert_eq!(
            alloc::format!("{auth:?}"),
            "PubKeyAuth { admits: Some(0), .. }"
        );
    }
}
