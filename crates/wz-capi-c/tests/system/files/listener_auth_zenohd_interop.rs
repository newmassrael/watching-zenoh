// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config's credential and identity do between this library and a stock zenohd, on each side
//! of the handshake: the peer on the other end of each leg is upstream's, so a defect wz's two ends
//! share cannot pass. That a config whose material a node cannot hold fails its open is
//! `tests/it/files/listener_auth.rs`'s.
//!
//! Every node dials through a relay (`crate::handshake_relay`), which reads the listener's answer off
//! the link: an `OpenAck`, or the end of the link without one. A listener is then asked what a C
//! program can ask it, whether it holds the router, and a zenohd is read for the reason it gave once
//! it has ended.
//!
//! With `auth_pubkey`, a node that states an RSA identity uses it on both sides, as upstream's does.
//! A listener with one admits no node, presenting a key or none: the set of peer keys a node builds
//! from its config is empty upstream (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs`
//! @ `fn from_config`, which reads no file of known keys).
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set `WZ_ZENOHD_BIN` or run
//! `scripts/build-zenohd.sh`). Run via Layer Z / `--ignored`. This file is in wz-capi-c because
//! wz-capi-c is no dependency of `wz-integration-tests`, whose zenoh-pico has its symbols.

use std::ffi::c_void;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use tempfile::{NamedTempFile, TempDir};
use wz_capi_c::abi::z_owned_session_t;
use wz_capi_c::result::{ZResult, Z_OK};
use wz_capi_c::session::z_session_loan;
use wz_capi_c::zid::{
    z_closure_zid, z_id_t, z_info_routers_zid, z_moved_closure_zid_t, z_owned_closure_zid_t,
};
use wz_host_test_support::dial_back::{spawn_up, UpChild};
use wz_host_test_support::stall::until;

use crate::handshake_relay::HandshakeRelay;
use crate::opened::Opened;
use crate::session::{dialling, listening};
use crate::zenohd::{zenohd, Written};

const USER: &str = "alice";
const PASSWORD: &str = "interop-secret";
/// A password the dictionary does not hold for `USER`.
const WRONG_PASSWORD: &str = "definitely-the-wrong-password";

/// Entries of a config, each a key and its JSON5 value: a C config's, and a zenohd's `--cfg`.
type Entries = Vec<(&'static str, String)>;

/// Where a node listens: a socket in a directory of its own.
struct Place {
    dir: TempDir,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a directory for a socket");
        Self { dir }
    }

    fn socket(&self) -> PathBuf {
        self.dir.path().join("listener")
    }

    fn locator(&self) -> String {
        format!("unixsock-stream/{}", self.socket().display())
    }
}

/// The arguments of a zenohd that listens at `listens` and states `entries`.
fn args(listens: &str, entries: &Entries) -> Vec<String> {
    let mut args = ["-l", listens, "--no-multicast-scouting"]
        .map(str::to_owned)
        .to_vec();
    for (key, value) in entries {
        args.extend(["--cfg".to_owned(), format!("{key}:{value}")]);
    }
    args
}

/// A zenohd that listens at a place of its own and states `entries`, its listener open.
struct ZenohdListener {
    zenohd: UpChild,
    written: Written,
    at: Place,
}

impl ZenohdListener {
    fn stating(entries: &Entries) -> Self {
        let at = Place::new();
        let (mut command, written) = zenohd(args(&at.locator(), entries));
        let zenohd = spawn_up("the zenohd listener", &mut command);
        Self {
            zenohd,
            written,
            at,
        }
    }

    /// What it wrote, once it has ended.
    fn over(self) -> String {
        self.written.once_over(self.zenohd)
    }
}

/// A zenohd that dials `relay` and states `entries`.
fn dials(relay: &HandshakeRelay, entries: &Entries) -> UpChild {
    let mut args = args("tcp/127.0.0.1:0", entries);
    args.extend(["-e".to_owned(), relay.locator().to_owned()]);
    spawn_up("the zenohd that dials", &mut zenohd(args).0)
}

/// Whether the listener at the socket `listener` admits a zenohd that states `entries`, the zenohd
/// that asked besides, which still runs.
fn admits(listener: &Path, what: &str, entries: &Entries) -> (bool, UpChild) {
    let relay = HandshakeRelay::to(listener);
    let mut zenohd = dials(&relay, entries);
    (relay.admits(what, &mut zenohd), zenohd)
}

/// What the open of a client that dials the listener at the socket `listener` and states `entries`
/// answers, and whether that listener admitted it.
fn opens(listener: &Path, what: &str, entries: &Entries) -> (ZResult, bool, Opened) {
    let relay = HandshakeRelay::to(listener);
    let (code, client) = dialling(relay.locator(), entries);
    (code, relay.admitted(what), client)
}

/// A router of this library that listens at `at` and states `entries`.
fn c_listener(at: &Place, entries: &Entries) -> Opened {
    let mut stated = vec![("mode", "\"router\"".to_owned())];
    stated.extend_from_slice(entries);
    listening(&at.locator(), &stated)
}

unsafe extern "C" fn count(_zid: *const z_id_t, context: *mut c_void) {
    // SAFETY: the context is the counter `routers` hands the closure, which outlives its call.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// How many routers `session` holds a link to.
fn routers(session: &z_owned_session_t) -> usize {
    let held = AtomicUsize::new(0);
    let context = (&raw const held).cast_mut().cast();
    // SAFETY: the closure is a local handed on by move, called within the call alone, and the session
    // is live for it.
    unsafe {
        let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
        z_closure_zid(&mut closure, Some(count), None, context);
        let moved = (&raw mut closure).cast::<z_moved_closure_zid_t>();
        assert_eq!(z_info_routers_zid(z_session_loan(session), moved), Z_OK);
    }
    held.load(Ordering::SeqCst)
}

/// Holds `listener`, at `at`, to its answer to a zenohd that states `entries`: admitted, the zenohd
/// is a router of the listener's until it ends, and refused it is none.
fn is_held_to(listener: &Opened, at: &Place, what: &str, entries: &Entries, admitted: bool) {
    let (answer, zenohd) = admits(&at.socket(), what, entries);
    assert_eq!(answer, admitted, "the C listener's answer to {what}");
    if admitted {
        until(format_args!("the router {what} is"), || {
            routers(listener) == 1
        });
        drop(zenohd);
        until("the router that ended to go", || routers(listener) == 0);
    } else {
        assert_eq!(routers(listener), 0, "{what} is a router of the listener's");
    }
}

/// The credential of `USER` with `password`, as a config states it.
fn credential(password: &str) -> Entries {
    vec![
        ("transport/auth/usrpwd/user", format!("{USER:?}")),
        ("transport/auth/usrpwd/password", format!("{password:?}")),
    ]
}

/// The file of a dictionary that holds `USER` with `PASSWORD`, and the entry that names it.
fn dictionary() -> (NamedTempFile, Entries) {
    let mut file = NamedTempFile::new().expect("a file for the dictionary");
    writeln!(file, "{USER}:{PASSWORD}").expect("the dictionary is written");
    let named = format!("{:?}", file.path().to_str().expect("a path in UTF-8"));
    let entries = vec![("transport/auth/usrpwd/dictionary_file", named)];
    (file, entries)
}

/// The nodes a dictionary is asked about, each by what it presents: the credential it holds, a wrong
/// password, and no credential at all, which is the case a check left out lets through.
fn presented() -> [(&'static str, Entries, bool); 3] {
    [
        ("the right password", credential(PASSWORD), true),
        ("a wrong password", credential(WRONG_PASSWORD), false),
        ("no credential", Vec::new(), false),
    ]
}

/// One dictionary file, handed to a zenohd listener and then to a C listener, and the same three
/// stock zenohds at each: the C listener admits and refuses the ones the zenohd does. The zenohd that
/// is admitted is a router of the C listener's, as a C program reads it, and the refused are none.
/// Turned red by a listener that opens unprotected, or one that refuses a credential it holds.
#[test]
#[ignore = "binary-dep e2e (zenohd, usrpwd initiator and responder); Layer Z runs via --ignored"]
fn one_dictionary_admits_and_refuses_the_same_zenohds_at_a_zenohd_and_at_a_c_listener() {
    let (_dictionary, named) = dictionary();
    let upstream = ZenohdListener::stating(&named);
    for (what, entries, admitted) in &presented() {
        let (answer, _) = admits(&upstream.at.socket(), what, entries);
        assert_eq!(answer, *admitted, "CONTROL: the zenohd listener, {what}");
    }

    let at = Place::new();
    let listener = c_listener(&at, &named);
    for (what, entries, admitted) in &presented() {
        is_held_to(&listener, &at, what, entries, *admitted);
    }
}

/// The credential a client's config states is what it presents when it dials, judged by a zenohd that
/// holds the dictionary: the right one opens, and a wrong one or none does not, on either side.
/// Turned red by a client that dials with no credential, or whose open answers without the listener.
#[test]
#[ignore = "binary-dep e2e (zenohd, usrpwd responder); Layer Z runs via --ignored"]
fn a_c_client_presents_the_credential_its_config_states_to_a_stock_zenohd() {
    let (_dictionary, named) = dictionary();
    let upstream = ZenohdListener::stating(&named);
    for (what, entries, admitted) in &presented() {
        let (code, answer, _client) = opens(&upstream.at.socket(), what, entries);
        assert_eq!(answer, *admitted, "the zenohd listener, {what}");
        assert_eq!(code == Z_OK, *admitted, "the client's open, {what}: {code}");
    }
}

#[cfg(feature = "auth_pubkey")]
mod pubkey {
    use wz_auth::pubkey::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
    use wz_auth::pubkey::rsa::rand_core::{impls, CryptoRng, Error, RngCore};
    use wz_auth::pubkey::rsa::{RsaPrivateKey, RsaPublicKey};

    use super::*;

    /// What a zenohd with an identity says of a node whose key it decoded and does not hold
    /// (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs`
    /// @ `bail!("{S} Unauthorized PubKey.");`).
    const KEY_REFUSED: &str = "Unauthorized PubKey";

    /// What it says of a node that presented none
    /// (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs`
    /// @ `.ok_or_else(|| zerror!("{S} Missing PubKey extension."))?;`).
    const KEY_MISSING: &str = "Missing PubKey extension";

    /// The draws an identity is made of, the same at every run: SplitMix64.
    struct Draws(u64);

    impl RngCore for Draws {
        fn next_u32(&mut self) -> u32 {
            impls::next_u32_via_fill(self)
        }

        fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn fill_bytes(&mut self, bytes: &mut [u8]) {
            impls::fill_bytes_via_next(self, bytes);
        }

        fn try_fill_bytes(&mut self, bytes: &mut [u8]) -> Result<(), Error> {
            self.fill_bytes(bytes);
            Ok(())
        }
    }

    impl CryptoRng for Draws {}

    /// The identity `seed` makes, as the entries that state it inline. 512 bits keep the search for
    /// its primes short: every node refuses the other's key where it looks it up, before the step
    /// that encrypts under it.
    fn identity(seed: u64) -> Entries {
        let key = RsaPrivateKey::new(&mut Draws(seed), 512).expect("a key of 512 bits");
        let public = RsaPublicKey::from(&key).to_pkcs1_pem(LineEnding::LF);
        let private = key.to_pkcs1_pem(LineEnding::LF);
        // `{:?}` writes each text as a JSON5 string, its line breaks escaped.
        vec![
            (
                "transport/auth/pubkey/public_key_pem",
                format!("{:?}", public.expect("the public half")),
            ),
            (
                "transport/auth/pubkey/private_key_pem",
                format!("{:?}", private.expect("the private half").as_str()),
            ),
        ]
    }

    /// The two nodes an identity is asked about, and why a zenohd refuses each.
    fn presented() -> [(&'static str, Entries, &'static str); 2] {
        [
            ("a key", identity(1), KEY_REFUSED),
            ("no key", Vec::new(), KEY_MISSING),
        ]
    }

    /// A listener that states an identity admits no peer, whether it presents a key or none, and a
    /// zenohd listener with one is the reference: it refuses each for its reason. The C listener is
    /// then held to the same two answers, beside one that states no identity, which admits the zenohd
    /// that presents none. Turned red by a listener that opens without its identity.
    #[test]
    #[ignore = "binary-dep e2e (zenohd, pubkey initiator and responder); Layer Z runs via --ignored"]
    fn a_c_listener_with_a_pubkey_identity_admits_no_stock_zenohd_as_a_zenohd_listener_does() {
        let upstream = ZenohdListener::stating(&identity(2));
        for (what, entries, _) in &presented() {
            let (answer, _) = admits(&upstream.at.socket(), what, entries);
            assert!(!answer, "CONTROL: the zenohd listener admits {what}");
        }
        let said = upstream.over();
        for (what, _, reason) in &presented() {
            assert!(said.contains(reason), "CONTROL: {what}: {reason}\n{said}");
        }

        let at = Place::new();
        let plain = c_listener(&at, &Vec::new());
        is_held_to(&plain, &at, "CONTROL: no key", &Vec::new(), true);
        drop(plain);

        let at = Place::new();
        let listener = c_listener(&at, &identity(2));
        for (what, entries, _) in &presented() {
            is_held_to(&listener, &at, what, entries, false);
        }
    }

    /// A client that states an identity presents it when it dials. The judge is a zenohd with one of
    /// its own, which decodes the key and refuses it at its empty set of peer keys, and refuses a
    /// client that states none for presenting none. Neither opens, as upstream's own client would not:
    /// the reason is what tells the two apart. Turned red by a client that dials without its key.
    #[test]
    #[ignore = "binary-dep e2e (zenohd, pubkey responder); Layer Z runs via --ignored"]
    fn a_c_client_presents_the_pubkey_identity_its_config_states_to_a_stock_zenohd() {
        for (what, entries, reason) in &presented() {
            let upstream = ZenohdListener::stating(&identity(2));
            let (code, answer, _client) = opens(&upstream.at.socket(), what, entries);
            assert!(!answer, "the zenohd listener admits {what}");
            assert_ne!(code, Z_OK, "the client's open with {what}");
            let said = upstream.over();
            let reasons = [KEY_REFUSED, KEY_MISSING].map(|one| said.contains(one));
            let owed = [KEY_REFUSED, KEY_MISSING].map(|one| one == *reason);
            assert_eq!(reasons, owed, "why {what} was refused\n{said}");
        }
    }
}
