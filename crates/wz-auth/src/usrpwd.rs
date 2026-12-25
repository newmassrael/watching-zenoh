// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The usrpwd auth method (`access-extauth-usrpwd`) — the wz mirror of zenoh
//! `establishment/ext/auth/usrpwd.rs`. A username/password challenge-response
//! [`AuthMethod`] on the Z_EXT_AUTH dispatch (method id `0x2`).
//!
//! # Wire (zenoh-faithful, cross-impl with zenohd)
//!
//! - InitSyn = `Unit`         — the open side offers usrpwd (it has credentials)
//! - InitAck = `Z64(nonce)`   — the accept side's challenge
//! - OpenSyn = `Zbuf{user, hmac}` — `hmac = HMAC-SHA3-256(nonce.to_le_bytes(), password)`
//! - OpenAck = `Unit`         — accepted
//!
//! zenoh's `zenoh_crypto::hmac::sign` is `Hmac::<Sha3_256>` (commons/zenoh-crypto/
//! src/hmac.rs:19) — SHA3-256, NOT the SHA-2 the session cookie (`wz_session_core::signing_key`)
//! uses — so usrpwd pulls the `sha3` crate. The OpenSyn
//! `{user, hmac}` body is zenoh `Zenoh080`'s two-`ZBuf` encoding (a VLE length
//! then the bytes, twice), the read twin of [`SceCursor::read_vle_u64`].
//!
//! # Scope
//!
//! This is the method KERNEL: the credential logic + the wire codec + the HMAC,
//! unit-tested through [`AuthDispatch`](wz_session_core::auth_dispatch::AuthDispatch). The challenge nonce is INJECTED at
//! construction (the no_std core carries no RNG — `getrandom` has no bare-metal
//! backend; the live handshake wiring supplies a per-handshake random nonce).
//! Wiring `AuthDispatch` into the live Init/Open exchange + a wz<->zenohd
//! interop e2e are follow-on atoms.

use alloc::boxed::Box;
use alloc::vec::Vec;

use hmac::{Hmac, Mac};
use sce_forge_runtime::codec::SceCursor;
use sha3::Sha3_256;

use wz_session_core::auth_dispatch::{id, AuthError, AuthIdentity, AuthMethod, AuthSubExt};
use wz_session_core::handshake_bound::{
    auth_zbuf_bytes, slice_bytes, AuthChains, AUTH_UNIT_BYTES, AUTH_Z64_BYTES,
};
use wz_session_core::vle::{read_zbuf, write_zbuf};

/// A fixed dummy password the unknown-user reject path HMACs over so its cost
/// matches a known user's verify (the timing-oracle close in
/// [`UsrPwdMethod::accept_recv_open_syn`]). The value is irrelevant — only the
/// constant HMAC work matters; the verdict is always reject.
const UNKNOWN_USER_DUMMY_PWD: &[u8] = b"wz-usrpwd-unknown-user-dummy";

/// HMAC-SHA3-256 sign — zenoh `zenoh_crypto::hmac::sign` (`Hmac::<Sha3_256>`);
/// key = the InitAck nonce's little-endian bytes, msg = the password.
fn hmac_sha3_256(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut mac =
        <Hmac<Sha3_256> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(msg);
    mac.finalize().into_bytes().to_vec()
}

/// Constant-time HMAC-SHA3-256 TAG verify (`Mac::verify_slice`). Hardened over
/// zenoh's plain `!=` (identical wire; the tag comparison is timing-safe). NOTE:
/// this hardens ONLY the tag compare — the surrounding user lookup still returns
/// early on an unknown user (a username-enumeration timing oracle, the same as
/// zenoh `usrpwd.rs:418`). Closing that needs a dummy-HMAC on the miss path; it
/// is deferred to the live-handshake atom (it matters only over a real network,
/// which usrpwd assumes is already TLS/QUIC-encrypted underneath).
fn hmac_sha3_256_verify(key: &[u8], msg: &[u8], tag: &[u8]) -> bool {
    let mut mac =
        <Hmac<Sha3_256> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(msg);
    mac.verify_slice(tag).is_ok()
}

/// Encode the OpenSyn body `{user, hmac}` — two zenoh `ZBuf`s, via the
/// [`wz_session_core::vle`] `write_zbuf` SSOT (shared with the pubkey method's body codec).
fn encode_open_syn(user: &[u8], hmac: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(user.len() + hmac.len() + 4);
    write_zbuf(&mut out, user);
    write_zbuf(&mut out, hmac);
    out
}

/// Decode the OpenSyn body into `(user, hmac)` via the `read_zbuf` SSOT.
fn decode_open_syn(bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>), AuthError> {
    let mut cursor = SceCursor::new(bytes);
    let user = read_zbuf(&mut cursor).ok_or(AuthError::Decode)?;
    let hmac = read_zbuf(&mut cursor).ok_or(AuthError::Decode)?;
    Ok((user, hmac))
}

/// Where a responder's `(user, password)` table LIVES — the seam that lets the
/// table be SHARED and MUTATED while this `no_std` core stays ignorant of locks.
///
/// R2567. wz previously had no such seam: `UsrPwdMethod` OWNED its table by
/// value, so every session got a private copy and runtime mutation was not
/// expressible at all. zenoh's per-handshake FSM instead holds a REFERENCE to a
/// shared store (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs`
///  @ `inner: &'a RwLock<AuthUsrPwd>`), which is precisely why its `add_user` /
/// `del_user` take effect. Both of this atom's remaining residuals -- the config
/// dictionary and runtime user mutation -- were consequences of that absence.
///
/// ⚠ THE ACCESSOR IS A CALLBACK, NOT A GETTER, AND THAT IS A SECURITY CHOICE.
/// A `-> Option<Vec<u8>>` would copy a password into a fresh, un-zeroized heap
/// buffer on every handshake -- strictly worse exposure than the borrow it
/// replaces. Upstream does not do that either: it takes its read lock and passes
/// the BORROWED password straight to `hmac::sign`, owning only the username,
/// which is public. Lending under the lock is the shape that matches.
///
/// ⚠⚠ AND IT IS SYNCHRONOUS ON PURPOSE. Upstream's `recv_open_syn` is `async`
/// and takes an async lock, but [`AuthMethod::accept_recv_open_syn`] is a sync
/// trait method; following upstream here would force the whole auth plane async
/// for one lookup. The runtime abstraction already offers exactly this shape --
/// `wz_runtime_core`'s `with_mutex_mut` is a synchronous scoped callback -- so a
/// runtime store implements this trait by lending through it.
pub trait CredentialSource: Send {
    /// Lend the password registered for `user`, if any, to `f`.
    ///
    /// Returns `f`'s value, or `None` when the user is unknown. The password
    /// must not escape `f`: implementations may be holding a lock for exactly
    /// as long as this call.
    fn with_password_for(&self, user: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> Option<bool>;
}

/// An in-memory `(user, password)` table — the source a caller-supplied `Vec`
/// becomes, and the only one this `no_std` core provides.
///
/// A linear scan: auth dictionaries are small and this keeps the core free of
/// hashing, exactly as the owned table it replaces did.
pub struct InMemoryCredentials(CredentialTable);

impl InMemoryCredentials {
    pub fn new(table: CredentialTable) -> Self {
        Self(table)
    }
}

impl CredentialSource for InMemoryCredentials {
    fn with_password_for(&self, user: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> Option<bool> {
        self.0
            .iter()
            .find(|(u, _)| u.as_slice() == user)
            .map(|(_, p)| f(p.as_slice()))
    }
}

pub use wz_session_core::usrpwd_dictionary::{parse_dictionary, CredentialTable, DictionaryError};

/// The bytes of the OpenSyn's HMAC-SHA3-256, the digest's length.
const HMAC_BYTES: usize = 32;

/// The bytes usrpwd's sub-extension takes in the authentication extension of each handshake
/// message of a link whose user name is at most `user` bytes, on either side: the offer, a unit,
/// on the InitSyn; the challenge, a `u64`, on the InitAck; the user and the HMAC on the OpenSyn
/// (`encode_open_syn`); and the acceptance, a unit, on the OpenAck.
pub const fn handshake_chains(user: usize) -> AuthChains {
    AuthChains {
        init_syn: AUTH_UNIT_BYTES,
        init_ack: AUTH_Z64_BYTES,
        open_syn: auth_zbuf_bytes(slice_bytes(user).saturating_add(slice_bytes(HMAC_BYTES))),
        open_ack: AUTH_UNIT_BYTES,
    }
}

/// The usrpwd auth method — the wz mirror of zenoh `AuthUsrPwd`. A node holds
/// `credentials` to authenticate AS an initiator, and/or a credential SOURCE to
/// authenticate peers AS a responder (a node may be both, like zenoh's
/// `AuthUsrPwd { credentials, lookup }`).
pub struct UsrPwdMethod {
    /// Initiator side: this peer's `(user, password)`; `None` = does not
    /// initiate usrpwd.
    credentials: Option<(Vec<u8>, Vec<u8>)>,
    /// Responder side: where the `(user, password)` table lives; `None` = does
    /// not respond to usrpwd.
    ///
    /// R2567 — this was `Vec<(Vec<u8>, Vec<u8>)>` and its EMPTINESS was the
    /// sentinel for "not a responder", read at four sites. `Option` makes that
    /// a type instead of a length, and lets the table be shared rather than
    /// copied per session. ⚠ An EMPTY table must still fold to `None`, or an
    /// unconfigured responder silently inverts into one that rejects everybody;
    /// upstream agrees, its `from_config` returns `None` in exactly that case.
    source: Option<Box<dyn CredentialSource>>,
    /// Responder side: the challenge nonce sent on InitAck, INJECTED (no RNG
    /// in the no_std core) — at construction, and then per handshake by the
    /// dispatch's draw.
    ///
    /// R2779 — an `Option` because the acceptor now LETS GO of it between
    /// InitAck and OpenSyn: the cookie carries it and puts it back
    /// (`AuthMethod::restore_accept_challenge`). A `u64` had no way to say
    /// "no challenge is outstanding", so a responder with none would have
    /// verified against whatever value was last in the slot.
    nonce: Option<u64>,
    /// Initiator side: the nonce received from the peer's InitAck.
    recv_nonce: Option<u64>,
}

impl UsrPwdMethod {
    /// An INITIATOR-side method authenticating with `(user, password)`.
    pub fn initiator(user: Vec<u8>, password: Vec<u8>) -> Self {
        Self {
            credentials: Some((user, password)),
            source: None,
            nonce: None,
            recv_nonce: None,
        }
    }

    /// A RESPONDER-side method with a `(user, password)` `lookup` table and the
    /// challenge `nonce` (INJECTED — the kernel keeps it deterministic +
    /// testable).
    ///
    /// SECURITY CONTRACT (the live-handshake atom MUST honor this): the `nonce`
    /// is the ONLY replay defense — a captured OpenSyn `{user, hmac}` replays
    /// against any responder reusing the same nonce. The live wiring MUST draw a
    /// FRESH cryptographically-random `nonce` PER accepted handshake (the AP
    /// `signing_key_from_os_entropy` / `getrandom` source), never a constant or a
    /// per-process value. A fixed / zero nonce here is a replay hole. usrpwd also
    /// assumes the transport beneath is already encrypted (TLS / QUIC), as zenoh
    /// does — it is not confidential on its own.
    ///
    /// ⚠ R2567 — an EMPTY `lookup` folds to NO SOURCE, preserving the exact
    /// meaning the empty-vec sentinel carried before. Wrapping it in a source
    /// instead would turn "not configured as a responder" into "a responder
    /// with zero users", i.e. one that rejects every peer — a silent inversion
    /// of an authentication default that compiles and type-checks. Upstream
    /// folds the same way: `from_config` yields `None`, not an empty table.
    pub fn responder(lookup: CredentialTable, nonce: u64) -> Self {
        match lookup.is_empty() {
            true => Self {
                credentials: None,
                source: None,
                nonce: Some(nonce),
                recv_nonce: None,
            },
            false => Self::responder_with_source(Box::new(InMemoryCredentials::new(lookup)), nonce),
        }
    }

    /// A RESPONDER-side method reading a SHARED credential source.
    ///
    /// R2567 — the constructor residuals 2 and 3 need: the store outlives this
    /// method and can be mutated (`add_user` / `del_user`) or loaded from a
    /// dictionary file by the runtime, while each session's method merely
    /// BORROWS through it. That is zenoh's arrangement, where the FSM holds
    /// `&RwLock<AuthUsrPwd>` rather than a copy.
    pub fn responder_with_source(source: Box<dyn CredentialSource>, nonce: u64) -> Self {
        Self {
            credentials: None,
            source: Some(source),
            nonce: Some(nonce),
            recv_nonce: None,
        }
    }

    /// Lend the password for `user` to `f`, or `None` when unknown / no source.
    fn with_password_for(&self, user: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> Option<bool> {
        self.source.as_ref()?.with_password_for(user, f)
    }
}

impl AuthMethod for UsrPwdMethod {
    fn id(&self) -> u8 {
        id::USRPWD
    }

    fn open_init_syn(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        // Offer usrpwd iff this node has credentials to present.
        Ok(self.credentials.as_ref().map(|_| AuthSubExt::Unit))
    }

    fn open_recv_init_ack(&mut self, sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        if self.credentials.is_none() {
            return Ok(());
        }
        match sub {
            Some(AuthSubExt::Z64(nonce)) => {
                self.recv_nonce = Some(nonce);
                Ok(())
            }
            _ => Err(AuthError::Rejected("usrpwd: missing InitAck nonce")),
        }
    }

    fn open_open_syn(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        let Some((user, password)) = self.credentials.as_ref() else {
            return Ok(None);
        };
        let nonce = self
            .recv_nonce
            .ok_or(AuthError::Rejected("usrpwd: no nonce for OpenSyn"))?;
        let hmac = hmac_sha3_256(&nonce.to_le_bytes(), password);
        Ok(Some(AuthSubExt::Zbuf(encode_open_syn(user, &hmac))))
    }

    fn open_recv_open_ack(&mut self, _sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        // Receiving the OpenAck means the responder accepted; a denial arrives
        // as a transport Close, not an OpenAck, so there is nothing to check.
        Ok(())
    }

    fn accept_recv_init_syn(&mut self, sub: Option<AuthSubExt<&[u8]>>) -> Result<(), AuthError> {
        // A configured usrpwd RESPONDER (a non-empty lookup) REQUIRES the
        // initiator to OFFER usrpwd on InitSyn (the Unit marker) — zenoh
        // usrpwd.rs:372 bails "Expected extension" when configured and the offer
        // is absent. Without this, a peer presenting no usrpwd ext would silently
        // bypass usrpwd auth. The challenge itself is issued on InitAck.
        if self.source.is_some() && sub.is_none() {
            return Err(AuthError::Rejected("usrpwd: missing InitSyn offer"));
        }
        Ok(())
    }

    fn accept_init_ack(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        if self.source.is_none() {
            return Ok(None);
        }
        // R2779 — a responder with no challenge issues none. That is the arm
        // a failed draw leaves, and sending the last handshake's value instead
        // would be the replay the draw exists to stop.
        let Some(nonce) = self.nonce else {
            return Err(AuthError::Rejected("usrpwd: no challenge to issue"));
        };
        Ok(Some(AuthSubExt::Z64(nonce)))
    }

    fn accept_recv_open_syn(
        &mut self,
        sub: Option<AuthSubExt<&[u8]>>,
    ) -> Result<Option<AuthIdentity>, AuthError> {
        if self.source.is_none() {
            // An initiator-role method authenticates nobody on this side.
            return Ok(None);
        }
        // R2779 — the challenge this OpenSyn answers is the one the cookie
        // brought back. With none outstanding there is nothing to verify
        // against, and that refuses rather than verifying against a stale one.
        let Some(nonce) = self.nonce else {
            return Err(AuthError::Rejected("usrpwd: no challenge outstanding"));
        };
        let Some(AuthSubExt::Zbuf(body)) = sub else {
            return Err(AuthError::Rejected("usrpwd: missing OpenSyn"));
        };
        let (user, hmac) = decode_open_syn(body)?;
        let key = nonce.to_le_bytes();
        // R3b timing-oracle close (the hardening the R311wy security contract
        // deferred to this live atom): on an UNKNOWN user, run a dummy HMAC
        // over a fixed secret before rejecting, so the reject path costs the
        // same whether or not the username exists. zenoh usrpwd.rs:418
        // early-returns on the lookup miss (a username-enumeration timing
        // oracle); wz hardens beyond it with IDENTICAL wire (both reject the
        // handshake — the difference is only timing, observable solely over a
        // real network, which usrpwd already assumes is TLS/QUIC-encrypted).
        //
        // R2567 — the password is BORROWED for the length of the verify and
        // never copied out. `with_password_for` lends it under whatever lock the
        // source holds, so a shared runtime store can back this without the
        // secret ever landing in a fresh, un-zeroized buffer. zenoh does the
        // same: it takes its read lock and hands the borrowed password straight
        // to `hmac::sign`, owning only the username.
        let mut verified = false;
        let found = self.with_password_for(&user, &mut |password| {
            verified = hmac_sha3_256_verify(&key, password, &hmac);
            verified
        });
        match found {
            Some(_) => {
                if !verified {
                    return Err(AuthError::Rejected("usrpwd: bad password"));
                }
                // R2566 — the username is RETURNED, not dropped. It is
                // authenticated exactly here and nowhere later: past this
                // point the credential is gone and no layer can re-derive who
                // the peer is. zenoh carries the same value out of the same
                // stage as `UsrPwdId(Some(username))`, and it is what feeds the
                // ACL username subject, which is why `access-acl`'s Subject gap
                // was rooted in this function rather than at the ACL layer.
                Ok(Some(AuthIdentity(user)))
            }
            None => {
                // Discarded — the verdict is fixed (reject); only the work
                // matters, equalising the unknown-user branch's HMAC cost.
                let _ = hmac_sha3_256_verify(&key, UNKNOWN_USER_DUMMY_PWD, &hmac);
                Err(AuthError::Rejected("usrpwd: unknown user"))
            }
        }
    }

    fn accept_open_ack(&mut self) -> Result<Option<AuthSubExt>, AuthError> {
        if self.source.is_none() {
            return Ok(None);
        }
        Ok(Some(AuthSubExt::Unit))
    }

    fn set_challenge_nonce(&mut self, nonce: u64) {
        // Responder side: this is the InitAck challenge + the OpenSyn-verify
        // key. The dispatch calls this with a FRESH draw for this method per
        // accepted handshake (the replay-defense contract on
        // [`Self::responder`]). Harmless on an initiator-only method — the
        // initiator reads `recv_nonce`, never this slot.
        self.nonce = Some(nonce);
    }

    /// R2779 — upstream's usrpwd accept state is exactly this nonce
    /// (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `pub(crate) struct StateAccept {`),
    /// and it exists only for a method configured as a responder, which is
    /// why an initiator-only method carries nothing.
    fn accept_challenge(&self) -> Option<u64> {
        self.source.as_ref().and(self.nonce)
    }

    fn restore_accept_challenge(&mut self, challenge: Option<u64>) {
        self.nonce = challenge;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use wz_session_core::auth_dispatch::AuthDispatch;
    use wz_session_core::transport_profile::ExtEntryOwned;

    fn into_exts(ext: Option<ExtEntryOwned>) -> Vec<ExtEntryOwned> {
        ext.into_iter().collect()
    }

    /// Drive the full four-message usrpwd exchange through two dispatches and
    /// return the accept side's verdict (the OpenSyn verify is where a bad
    /// credential surfaces) TOGETHER WITH the identity it authenticated.
    ///
    /// R2566 widened the return: the OpenSyn stage is the only point at which
    /// anyone knows who the peer is, so a helper that dropped it could not tell
    /// "authenticated alice" from "authenticated somebody".
    fn run_handshake(
        initiator: UsrPwdMethod,
        responder: UsrPwdMethod,
    ) -> Result<Option<AuthIdentity>, AuthError> {
        let mut open = AuthDispatch::new(alloc::vec![Box::new(initiator) as _]);
        let mut accept = AuthDispatch::new(alloc::vec![Box::new(responder) as _]);

        let init_syn = open.open_init_syn()?;
        accept.accept_recv_init_syn(&into_exts(init_syn))?;
        let init_ack = accept.accept_init_ack()?;
        open.open_recv_init_ack(&into_exts(init_ack))?;
        let open_syn = open.open_open_syn()?;
        let who = accept.accept_recv_open_syn(&into_exts(open_syn))?;
        let open_ack = accept.accept_open_ack()?;
        open.open_recv_open_ack(&into_exts(open_ack))?;
        Ok(who)
    }

    /// The bytes of the chain of the authentication extension `ext` carries, `0` for none.
    fn chain_bytes(ext: &Option<ExtEntryOwned>) -> usize {
        use wz_session_core::transport_profile::ExtEntryOwnedVariant;
        match ext.as_ref().map(|ext| &ext.body) {
            None => 0,
            Some(ExtEntryOwnedVariant::CodecZenohExtZbuf(chain)) => chain.value.as_slice().len(),
            Some(other) => panic!("the authentication extension is a body: {other:?}"),
        }
    }

    /// Each message of a handshake whose user is as long as the bound's and whose challenge is the
    /// widest `u64` carries a chain of exactly the bytes the bound states for it. Turned red by a
    /// bound that leaves out the HMAC, a length in front of a slice, or the header of a
    /// sub-extension, or by an encoder that writes another field.
    #[test]
    fn a_handshake_carries_the_chains_its_users_length_bounds() {
        let user = alloc::vec![b'u'; 300];
        assert_eq!(hmac_sha3_256(b"key", b"password").len(), HMAC_BYTES);
        let mut open = AuthDispatch::new(alloc::vec![Box::new(UsrPwdMethod::initiator(
            user.clone(),
            b"s3cret".to_vec()
        )) as _]);
        let mut accept = AuthDispatch::new(alloc::vec![Box::new(UsrPwdMethod::responder(
            alloc::vec![(user, b"s3cret".to_vec())],
            u64::MAX
        )) as _]);
        let mut carried = AuthChains::NONE;
        let init_syn = open.open_init_syn().expect("the offer");
        carried.init_syn = chain_bytes(&init_syn);
        accept
            .accept_recv_init_syn(&into_exts(init_syn))
            .expect("the offer read");
        let init_ack = accept.accept_init_ack().expect("the challenge");
        carried.init_ack = chain_bytes(&init_ack);
        open.open_recv_init_ack(&into_exts(init_ack))
            .expect("the challenge read");
        let open_syn = open.open_open_syn().expect("the user and the HMAC");
        carried.open_syn = chain_bytes(&open_syn);
        accept
            .accept_recv_open_syn(&into_exts(open_syn))
            .expect("the user admitted");
        carried.open_ack = chain_bytes(&accept.accept_open_ack().expect("the acceptance"));
        assert_eq!(carried, handshake_chains(300));
        assert_eq!(handshake_chains(300).open_syn, 1 + 2 + (2 + 300) + (1 + 32));
    }

    #[test]
    fn matching_credentials_authenticate() {
        let r = run_handshake(
            UsrPwdMethod::initiator(b"alice".to_vec(), b"s3cret".to_vec()),
            UsrPwdMethod::responder(
                alloc::vec![(b"alice".to_vec(), b"s3cret".to_vec())],
                0x1234_5678,
            ),
        );
        assert_eq!(
            r,
            Ok(Some(AuthIdentity(b"alice".to_vec()))),
            "matching user/password authenticates, AS alice"
        );
    }

    /// R2566 — the identity that comes out is the one that was VERIFIED, not
    /// merely the one the peer claimed.
    ///
    /// The discriminator is a responder whose table holds TWO users: a helper
    /// that returned "some username" would be satisfied by either name, so the
    /// handshake is run twice against the SAME table and each run must yield
    /// its OWN principal. That is what makes this an identity assertion rather
    /// than a presence one -- the previous signature could not have failed it,
    /// because it returned nothing to compare.
    #[test]
    fn the_authenticated_username_is_the_one_returned() {
        let table = alloc::vec![
            (b"alice".to_vec(), b"s3cret".to_vec()),
            (b"bob".to_vec(), b"hunter2".to_vec()),
        ];
        let as_alice = run_handshake(
            UsrPwdMethod::initiator(b"alice".to_vec(), b"s3cret".to_vec()),
            UsrPwdMethod::responder(table.clone(), 0x1234_5678),
        );
        let as_bob = run_handshake(
            UsrPwdMethod::initiator(b"bob".to_vec(), b"hunter2".to_vec()),
            UsrPwdMethod::responder(table, 0x1234_5678),
        );
        assert_eq!(as_alice, Ok(Some(AuthIdentity(b"alice".to_vec()))));
        assert_eq!(as_bob, Ok(Some(AuthIdentity(b"bob".to_vec()))));
        assert_ne!(as_alice, as_bob, "the two runs must not agree");
    }

    /// R2566 — a REJECTED handshake surfaces no identity at all, so nothing
    /// downstream can read a principal out of a failed authentication. The
    /// error arm carries no username by construction (`Result`'s `Err` has no
    /// room for one), and this pins that it stays that way.
    #[test]
    fn a_rejected_handshake_yields_no_identity() {
        let r = run_handshake(
            UsrPwdMethod::initiator(b"alice".to_vec(), b"wrong".to_vec()),
            UsrPwdMethod::responder(
                alloc::vec![(b"alice".to_vec(), b"s3cret".to_vec())],
                0x1234_5678,
            ),
        );
        assert!(r.is_err(), "a bad password must not authenticate");
        assert_eq!(r.ok().flatten(), None, "and must name nobody");
    }

    /// R2566 — an INITIATOR-role method (empty lookup) authenticates nobody on
    /// the accept side. It is the arm that keeps `Some` meaningful: without it,
    /// "returns an identity" and "is a responder" would be indistinguishable.
    #[test]
    fn an_initiator_role_method_authenticates_nobody() {
        let mut m = UsrPwdMethod::initiator(b"alice".to_vec(), b"s3cret".to_vec());
        assert_eq!(m.accept_recv_open_syn(None), Ok(None));
    }

    /// R2567 — an EMPTY responder table means NOT CONFIGURED, not "configured
    /// with nobody".
    ///
    /// This is the arm that guards the conversion from the old empty-vec
    /// sentinel to `Option<Box<dyn CredentialSource>>`. Wrapping an empty table
    /// in a source would compile, type-check and pass every other test here,
    /// while inverting an authentication default: a node that does not respond
    /// to usrpwd would become one that rejects every peer. The previous shape
    /// could not express the bug; the new one can, so it is pinned. Upstream
    /// folds identically -- `from_config` returns `None`, never an empty table.
    #[test]
    fn an_empty_responder_table_is_not_a_responder() {
        let mut empty = UsrPwdMethod::responder(alloc::vec![], 0x1234_5678);
        assert_eq!(
            empty.accept_init_ack(),
            Ok(None),
            "an empty table must issue NO challenge -- it is not a responder"
        );
        assert_eq!(
            empty.accept_recv_open_syn(None),
            Ok(None),
            "and must admit rather than reject, exactly as before the conversion"
        );

        // The twin that keeps the assertion above from passing vacuously: a
        // NON-empty table is a responder and does issue a challenge.
        let mut configured = UsrPwdMethod::responder(
            alloc::vec![(b"alice".to_vec(), b"s3cret".to_vec())],
            0x1234_5678,
        );
        assert!(
            matches!(configured.accept_init_ack(), Ok(Some(_))),
            "a configured responder must issue its challenge"
        );
    }

    /// A table of one user, there only while the program says so.
    struct WhileAdmitted(alloc::sync::Arc<core::sync::atomic::AtomicBool>);

    impl CredentialSource for WhileAdmitted {
        fn with_password_for(&self, user: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> Option<bool> {
            let admitted = self.0.load(core::sync::atomic::Ordering::Relaxed);
            (admitted && user == b"alice").then(|| f(b"s3cret"))
        }
    }

    /// A method reads its table at the OpenSyn it judges and not when it was made: a user added
    /// after that authenticates, and one removed after it is unknown. Turned red by a method that
    /// takes a copy of its source.
    #[test]
    fn a_table_changed_after_the_method_was_made_is_the_one_read() {
        for admitted_at_first in [false, true] {
            let admitted =
                alloc::sync::Arc::new(core::sync::atomic::AtomicBool::new(admitted_at_first));
            let responder = UsrPwdMethod::responder_with_source(
                Box::new(WhileAdmitted(admitted.clone())),
                0x1234_5678,
            );
            admitted.store(!admitted_at_first, core::sync::atomic::Ordering::Relaxed);
            let who = run_handshake(
                UsrPwdMethod::initiator(b"alice".to_vec(), b"s3cret".to_vec()),
                responder,
            );
            let expected = if admitted_at_first {
                Err(AuthError::Rejected("usrpwd: unknown user"))
            } else {
                Ok(Some(AuthIdentity(b"alice".to_vec())))
            };
            assert_eq!(who, expected, "admitted at first: {admitted_at_first}");
        }
    }

    #[test]
    fn a_wrong_password_is_rejected() {
        let r = run_handshake(
            UsrPwdMethod::initiator(b"alice".to_vec(), b"wrong".to_vec()),
            UsrPwdMethod::responder(
                alloc::vec![(b"alice".to_vec(), b"s3cret".to_vec())],
                0x1234_5678,
            ),
        );
        assert_eq!(r, Err(AuthError::Rejected("usrpwd: bad password")));
    }

    #[test]
    fn an_unknown_user_is_rejected() {
        let r = run_handshake(
            UsrPwdMethod::initiator(b"mallory".to_vec(), b"s3cret".to_vec()),
            UsrPwdMethod::responder(
                alloc::vec![(b"alice".to_vec(), b"s3cret".to_vec())],
                0x1234_5678,
            ),
        );
        assert_eq!(r, Err(AuthError::Rejected("usrpwd: unknown user")));
    }

    #[test]
    fn a_responder_requires_the_initsyn_offer() {
        // A configured responder (non-empty lookup) rejects an InitSyn that
        // carries no usrpwd offer — it must not silently bypass auth.
        let mut resp =
            UsrPwdMethod::responder(alloc::vec![(b"alice".to_vec(), b"pw".to_vec())], 0x42);
        assert_eq!(
            resp.accept_recv_init_syn(None),
            Err(AuthError::Rejected("usrpwd: missing InitSyn offer"))
        );
        // An initiator-role method (empty lookup) does not require the offer.
        let mut init = UsrPwdMethod::initiator(b"bob".to_vec(), b"pw".to_vec());
        assert_eq!(init.accept_recv_init_syn(None), Ok(()));
    }

    /// R2779 — the challenge a responder issued can be let go of after InitAck
    /// and handed back at OpenSyn, and an OpenSyn that arrives with NONE handed
    /// back is refused rather than checked against a stale value.
    ///
    /// Driven at the method, with the initiator's real OpenSyn, so the verify
    /// that runs is the production HMAC over the restored key.
    #[test]
    fn a_released_challenge_verifies_only_once_it_is_restored() {
        let mut open = UsrPwdMethod::initiator(b"alice".to_vec(), b"pw".to_vec());
        let mut accept = UsrPwdMethod::responder(
            alloc::vec![(b"alice".to_vec(), b"pw".to_vec())],
            0x5151_5151,
        );
        assert_eq!(
            open.accept_challenge(),
            None,
            "an initiator-only method issues no challenge to carry"
        );
        accept
            .accept_recv_init_syn(
                open.open_init_syn()
                    .unwrap()
                    .as_ref()
                    .map(AuthSubExt::as_received),
            )
            .unwrap();
        let init_ack = accept.accept_init_ack().unwrap();
        let issued = accept.accept_challenge();
        assert_eq!(issued, Some(0x5151_5151));
        open.open_recv_init_ack(init_ack.as_ref().map(AuthSubExt::as_received))
            .unwrap();
        let open_syn = open.open_open_syn().unwrap();
        let open_syn = open_syn.as_ref().map(AuthSubExt::as_received);

        accept.restore_accept_challenge(None);
        assert_eq!(accept.accept_challenge(), None, "released");
        assert_eq!(
            accept.accept_recv_open_syn(open_syn.clone()),
            Err(AuthError::Rejected("usrpwd: no challenge outstanding"))
        );

        accept.restore_accept_challenge(issued);
        assert_eq!(
            accept.accept_recv_open_syn(open_syn),
            Ok(Some(AuthIdentity(b"alice".to_vec()))),
            "the restored challenge is the one the initiator answered"
        );
    }

    #[test]
    fn set_challenge_nonce_refreshes_the_initack_challenge() {
        // The InitAck Z64 must reflect the LATEST injected nonce — the live
        // wiring refreshes it per accepted handshake (replay defense). Tested
        // at the method (not the value-blind handshake: an initiator HMACs
        // against whatever InitAck nonce it receives, so a full round-trip
        // authenticates for ANY nonce and cannot witness the refresh).
        let mut r = UsrPwdMethod::responder(
            alloc::vec![(b"alice".to_vec(), b"pw".to_vec())],
            0x1111_1111,
        );
        assert_eq!(
            r.accept_init_ack().unwrap(),
            Some(AuthSubExt::Z64(0x1111_1111))
        );
        r.set_challenge_nonce(0x2222_2222);
        assert_eq!(
            r.accept_init_ack().unwrap(),
            Some(AuthSubExt::Z64(0x2222_2222)),
            "InitAck must carry the refreshed nonce, not the construction one"
        );
    }

    #[test]
    fn open_syn_body_round_trips() {
        let body = encode_open_syn(b"alice", &[0xAB; 32]);
        let (user, hmac) = decode_open_syn(&body).unwrap();
        assert_eq!(user, b"alice");
        assert_eq!(hmac, [0xAB; 32]);
    }

    #[test]
    fn open_syn_body_is_canonical_zenoh_two_zbuf_bytes() {
        // GOLDEN vector: zenoh `Zenoh080` writes {user, hmac} as VLE-len + bytes,
        // twice (usrpwd.rs:241-245). user="alice" (len 5), hmac=0xAB×32 (len 32)
        // — both lengths < 0x80, so single-byte VLE. This pins the exact wire,
        // the unit-level down payment on the wz<->zenohd interop e2e. (Values
        // are < 2^63, so the LEB128-vs-9-byte-cap divergence — tracked in
        // wz_session_core::vle — does not arise here.)
        let body = encode_open_syn(b"alice", &[0xAB; 32]);
        let mut expected = alloc::vec![0x05, b'a', b'l', b'i', b'c', b'e', 0x20];
        expected.extend_from_slice(&[0xAB; 32]);
        assert_eq!(
            body, expected,
            "OpenSyn body must be the canonical zenoh two-ZBuf byte sequence"
        );
    }
}
