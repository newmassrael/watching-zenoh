// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `(user, password)` table a node admits its peers by, held once for all of its sessions:
//! each session's method reads this one, so no session holds a copy of the passwords. The table
//! is what the node's document names, read by `wz_open_plan::usrpwd_file::read_dictionary`.

use std::sync::Arc;

use wz_auth::usrpwd::{CredentialSource, CredentialTable};

/// A `(user, password)` table whose clones share it.
#[derive(Clone)]
pub struct UsrPwdStore(Arc<CredentialTable>);

impl UsrPwdStore {
    /// A store of `table`. An empty one is a responder that admits nobody, which is not a node
    /// that asks for no user (`UsrPwdMethod::responder` reads an empty table as that).
    pub fn with_table(table: CredentialTable) -> Self {
        Self(Arc::new(table))
    }
}

impl CredentialSource for UsrPwdStore {
    /// Lends the password in its place: no copy of it is made.
    fn with_password_for(&self, user: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> Option<bool> {
        self.0
            .iter()
            .find(|(u, _)| u.as_slice() == user)
            .map(|(_, p)| f(p.as_slice()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_user_lends_its_password_and_an_unknown_one_nothing() {
        let store = UsrPwdStore::with_table(vec![(b"alice".to_vec(), b"s3cret".to_vec())]);
        let is_password = &mut |password: &[u8]| password == b"s3cret";
        assert_eq!(store.with_password_for(b"alice", is_password), Some(true));

        let mut called = false;
        let out = store.with_password_for(b"bob", &mut |_| {
            called = true;
            true
        });
        assert_eq!(out, None);
        assert!(!called, "the callback must not run for an unknown user");
    }
}
