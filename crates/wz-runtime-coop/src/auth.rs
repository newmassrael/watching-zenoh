// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The user-password authentication a session's links run in their handshake (zenoh's
//! `transport/auth/usrpwd`): a dictionary makes each link the session takes a RESPONDER, which
//! reaches Established only with a peer that presents a user of it; a user and a password make
//! each link the session dials an INITIATOR, which presents them to a peer that asks. The methods
//! are `wz-auth`'s and the handshake's half is the session core's (`AuthDispatch`); this is
//! where a session's statement becomes a fresh dispatch for each link, by the side it is on, as
//! upstream's transport manager builds the state of each handshake from its one configuration
//! (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs`).

use alloc::boxed::Box;
use alloc::vec::Vec;

use wz_auth::usrpwd::{CredentialTable, UsrPwdMethod};
use wz_session_core::auth_dispatch::AuthDispatch;

use crate::session_drive::SessionRole;

/// The user-password authentication of one session: what each link it takes asks of its peer and
/// what each link it dials presents. Never printed: it holds passwords.
#[derive(Clone, Default)]
pub struct UsrPwdAuth {
    /// The users a peer one of the session's links takes must present one of, `None` for a
    /// session that asks none.
    dictionary: Option<CredentialTable>,
    /// The user and the password each link the session dials presents, `None` for a session
    /// that presents none.
    credential: Option<(Vec<u8>, Vec<u8>)>,
}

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

    /// The dispatch a link on the `role` side of its handshake runs, built for that link alone so
    /// no two handshakes share a challenge: the responder's method on a link the session takes,
    /// the initiator's on one it dials, and `None` for a side the session states nothing for,
    /// whose link runs no authentication. The responder's challenge is drawn by the session core
    /// at each InitAck; the `0` is the value the method is built with until then.
    pub(crate) fn dispatch(&self, role: SessionRole) -> Option<AuthDispatch> {
        let method = match role {
            SessionRole::Acceptor => UsrPwdMethod::responder(self.dictionary.clone()?, 0),
            SessionRole::Initiator => {
                let (user, password) = self.credential.clone()?;
                UsrPwdMethod::initiator(user, password)
            }
        };
        Some(AuthDispatch::new(alloc::vec![Box::new(method) as _]))
    }
}

impl core::fmt::Debug for UsrPwdAuth {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UsrPwdAuth")
            .field("asks", &self.asks())
            .field("presents", &self.presents())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> CredentialTable {
        alloc::vec![(b"alice".to_vec(), b"secret".to_vec())]
    }

    /// A session that states nothing runs no authentication on either side. Turned red by a
    /// dispatch built from nothing, which would make a responder that admits no peer.
    #[test]
    fn a_session_that_states_nothing_runs_no_authentication() {
        let auth = UsrPwdAuth::default();
        assert!(auth.dispatch(SessionRole::Acceptor).is_none());
        assert!(auth.dispatch(SessionRole::Initiator).is_none());
    }

    /// A dictionary is asked on the links the session takes and a credential presented on those it
    /// dials, each on its own side alone. Turned red by a dispatch that runs a method on the side
    /// the session stated nothing for.
    #[test]
    fn each_side_runs_the_method_of_what_the_session_states_for_it() {
        let asking = UsrPwdAuth::default().asking(table());
        assert_eq!(
            asking
                .dispatch(SessionRole::Acceptor)
                .map(|d| d.method_count()),
            Some(1)
        );
        assert!(asking.dispatch(SessionRole::Initiator).is_none());
        let presenting = UsrPwdAuth::default().presenting(b"alice".to_vec(), b"secret".to_vec());
        assert!(presenting.dispatch(SessionRole::Acceptor).is_none());
        assert_eq!(
            presenting
                .dispatch(SessionRole::Initiator)
                .map(|d| d.method_count()),
            Some(1)
        );
    }

    /// An empty dictionary asks nothing, as upstream folds one with no user. Turned red by a
    /// responder over no user, which refuses every peer.
    #[test]
    fn an_empty_dictionary_asks_nothing() {
        let auth = UsrPwdAuth::default().asking(CredentialTable::new());
        assert!(!auth.asks());
        assert!(auth.dispatch(SessionRole::Acceptor).is_none());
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
