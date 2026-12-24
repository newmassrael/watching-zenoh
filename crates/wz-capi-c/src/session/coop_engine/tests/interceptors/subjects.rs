// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An access-control rule scoped to a USERNAME holds for the peer that authenticated as that user
//! and for no other. The authenticated username is the one subject a peer cannot choose for itself,
//! so the legs put each of two users on a listener that holds both, under a rule for one of them.

use super::*;
use std::io::Write as _;

const ALICE: (&str, &str) = ("alice", "alice-pw");
const BOB: (&str, &str) = ("bob", "bob-pw");

/// What the listener's subscribers are handed of what a client that authenticates as `who` sends by
/// `via`, under a rule that denies the governed puts of the user `named`.
fn arrivals_of(who: (&str, &str), named: &str, via: Via) -> Arrived {
    let mut dictionary = tempfile::NamedTempFile::new().expect("a temp file");
    for (user, password) in [ALICE, BOB] {
        writeln!(dictionary, "{user}:{password}").expect("write the dictionary");
    }
    let mut at_listener = denying("put", "ingress", &format!("usernames: [{named:?}]"));
    at_listener.push((
        "transport/auth/usrpwd/dictionary_file",
        format!("{:?}", dictionary.path().to_str().expect("a utf-8 path")),
    ));
    let at_client = [
        ("transport/auth/usrpwd/user", format!("{:?}", who.0)),
        ("transport/auth/usrpwd/password", format!("{:?}", who.1)),
    ];
    arrivals(&at_listener, &at_client, via, 5, 7)
}

/// The named user's governed puts are dropped and the other user's identical ones arrive, whichever
/// of the two the rule names, so the outcome follows the subject and not a fixed user; a name that
/// nobody holds drops nothing. Turned red by a rule that is applied to every peer that
/// authenticated, or to none.
#[test]
fn a_rule_scoped_to_a_username_governs_that_user_alone_on_both_paths() {
    for via in BOTH_PATHS {
        for (named, who, governed) in [
            ("bob", BOB, 0),
            ("bob", ALICE, 5),
            ("alice", ALICE, 0),
            ("alice", BOB, 5),
            ("mallory", BOB, 5),
        ] {
            assert_eq!(
                arrivals_of(who, named, via),
                Arrived { governed, free: 1 },
                "{via:?}: {} under a rule for {named}",
                who.0
            );
        }
    }
}
