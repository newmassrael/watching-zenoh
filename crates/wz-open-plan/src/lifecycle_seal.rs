// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sealed lifecycle commands of a node of the heap profile (decision D17 of
//! `docs/session-lifecycle-intent.md`, the format `docs/command-seal.md`): the node's zid, ES256 by
//! `ring`, which the TLS links of a host already link, the freshness of each commander,
//! started with an echo drawn from the OS when the node starts, and the key of the node's zid,
//! which seals every reply to a command whose signature verified (decision D21).
//!
//! The replay window holds one slot for each commander the node's declaration grants a verb to,
//! made here once, when the declaration is read (decision D19 of
//! `docs/session-lifecycle-intent.md`): OSCORE establishes a recipient context with the security
//! context, before the first message (RFC 8613, section 3). No slot is free and none is evicted,
//! so the window has no bound of its own to refuse a declaration by: it is as long as the grants.
//!
//! A node verifies sealed commands only with the key of its zid: [`lifecycle_seal_from_os_entropy`]
//! takes the key and refuses one of another zid, so a node that holds no such key verifies none,
//! and every query that carries an attachment is refused there by name.

use std::fmt;

use rustls_pki_types::pem::{Error as PemError, PemObject};
use rustls_pki_types::PrivateKeyDer;
use wz_command_seal::{RingEs256, RingSigner};
use wz_session_core::credential_identity::zid_from_key_text;
use wz_session_core::lifecycle_monitor::HeapGrants;
use wz_session_core::reset_generations::MapSeed;
use wz_session_core::sealed_command::seal::{Echo, Freshness, ReplayWindow, Slot, Zid, ECHO_LEN};
use wz_session_core::sealed_command::SealedCommands;

/// The key of a heap node's zid, which seals its replies to sealed commands: a P-256 key `ring`
/// signs with, the key of the node's TLS identity.
pub type NodeKey = RingSigner;

/// The sealed commands `LifecycleQueries::with_seal` takes on the heap profile: a slot for each
/// commander the declaration grants, in a slice as long as they are, and the key of the node's zid.
pub type HeapSeal = SealedCommands<RingEs256, Box<[Slot]>, NodeKey>;

/// Why a heap node verifies no sealed command.
#[derive(Debug)]
pub enum LifecycleSealError {
    /// The node's zid is not spelled as a lifecycle key spells one, so no command names it.
    NotAZid,
    /// The key given is not the key of the node's zid, so the node could seal no reply its
    /// commanders take (decision D21).
    KeyOfAnotherZid,
    /// The PEM of the node's key holds no private key.
    KeyPem(PemError),
    /// The node's key is not a P-256 key in a PKCS#8 document, which is the key `ring` signs
    /// ES256 with.
    NotAP256Key,
    /// The OS gave no entropy for the echo of this start.
    Entropy(getrandom::Error),
}

impl fmt::Display for LifecycleSealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAZid => {
                f.write_str("the node's zid is not lowercase hex with no leading zero")
            }
            Self::KeyOfAnotherZid => f.write_str(
                "the node's key is not the key of its zid, so it can seal no reply to a sealed \
                 command",
            ),
            Self::KeyPem(why) => write!(f, "the node's key could not be read ({why})"),
            Self::NotAP256Key => f.write_str("the node's key is not a P-256 key in PKCS#8"),
            Self::Entropy(why) => {
                write!(f, "no entropy for the echo of the sealed commands ({why})")
            }
        }
    }
}

/// The key a PEM private key holds (`BEGIN PRIVATE KEY`, PKCS#8), as the node's TLS identity
/// is read: the key a node seals its replies with when its zid is that key's.
pub fn node_key_from_pem(pem: &[u8]) -> Result<NodeKey, LifecycleSealError> {
    let key = PrivateKeyDer::from_pem_slice(pem).map_err(LifecycleSealError::KeyPem)?;
    RingSigner::from_pkcs8(key.secret_der()).map_err(|_| LifecycleSealError::NotAP256Key)
}

/// The seed of a lifecycle node's table of reset generations (`LifecycleQueries::new`), drawn from
/// OS-backed entropy: sixteen bytes from `getrandom`, so a peer cannot choose zids that crowd one
/// chain of that table. A sandbox without entropy sees the typed error rather than a fixed seed.
pub fn lifecycle_reset_seed_from_os_entropy() -> Result<MapSeed, getrandom::Error> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes)?;
    Ok(MapSeed::new(bytes))
}

/// The sealed commands of the node `zid_hex` (zenoh's spelling, as the node's lifecycle keys
/// carry it) for the commanders `grants` names, answered under `key`, after a start that
/// remembers no counter: each commander's first command carries an echo drawn here from the OS
/// (RFC 8613, appendix B.1.2). Refused when `key` is not the key of the node's zid.
pub fn lifecycle_seal_from_os_entropy(
    zid_hex: &str,
    grants: &HeapGrants,
    key: NodeKey,
) -> Result<HeapSeal, LifecycleSealError> {
    let mut echo: Echo = [0u8; ECHO_LEN];
    getrandom::getrandom(&mut echo).map_err(LifecycleSealError::Entropy)?;
    lifecycle_seal_with_echo(zid_hex, grants, key, echo)
}

/// [`lifecycle_seal_from_os_entropy`] with the echo given.
fn lifecycle_seal_with_echo(
    zid_hex: &str,
    grants: &HeapGrants,
    key: NodeKey,
    echo: Echo,
) -> Result<HeapSeal, LifecycleSealError> {
    let node = zid_from_key_text(zid_hex).ok_or(LifecycleSealError::NotAZid)?;
    let slots: Box<[Slot]> = granted_commanders(grants)
        .into_iter()
        .map(Slot::granted)
        .collect();
    SealedCommands::new(
        node,
        RingEs256,
        key,
        Freshness::started(ReplayWindow::granting(slots), echo),
    )
    .map_err(|_| LifecycleSealError::KeyOfAnotherZid)
}

/// The commanders `grants` names, each once, in the order of their first row: a zid granted on
/// several rows takes one slot.
fn granted_commanders(grants: &HeapGrants) -> Vec<Zid> {
    let mut commanders: Vec<Zid> = Vec::new();
    for grant in grants.grants() {
        if !commanders.contains(&grant.commander) {
            commanders.push(grant.commander);
        }
    }
    commanders
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_command_seal::{
        open_reply, seal, zid_of_point, Command, Es256Signer, Object, Request, SealError, Verb,
        MAX_SEALED_LEN, REPLY_OVERHEAD,
    };
    use wz_session_core::sealed_command::{ReplyTo, SealHost, SealRefused, SealVerifier};

    /// The peer the tests' commands name.
    const PEER: &str = "d4";

    fn zid(text: &str) -> Zid {
        zid_from_key_text(text).expect("a zid")
    }

    fn zid_text(zid: &Zid) -> String {
        format!("{:x}", u128::from_le_bytes(*zid))
    }

    /// A node's key and the zid it names, as the node's lifecycle keys spell it.
    fn node_key() -> (NodeKey, String) {
        let key = RingSigner::generate().expect("a key");
        let text = zid_text(&zid_of_point(&key.point()));
        (key, text)
    }

    /// The grants of `commanders`, `close` and `status` each.
    fn grants(commanders: &[Zid]) -> HeapGrants {
        let rows: Vec<String> = commanders
            .iter()
            .map(|commander| format!("{}=close,status", zid_text(commander)))
            .collect();
        HeapGrants::parse(rows.iter().map(String::as_str)).expect("grants")
    }

    /// `signer`'s `status` of [`PEER`] at `node`, sealed.
    fn status(signer: &RingSigner, node: Zid, counter: u64, echo: Option<Echo>) -> Vec<u8> {
        let command = Command {
            verb: Verb::Status,
            node,
            object: Object::Peer {
                peer: zid(PEER),
                generation: None,
            },
            counter,
            echo,
        };
        let mut out = [0u8; MAX_SEALED_LEN];
        let len = seal(&command, signer, &mut out).expect("seals");
        out.get(..len).expect("the sealed length").to_vec()
    }

    /// A granted commander's command, sealed with `ring`, verifies for this node's zid and is
    /// challenged for the echo of this start; carrying it, the command is taken once. Red if the
    /// verifier were built for another zid, verified with another ES256 or started remembering a
    /// counter.
    #[test]
    fn a_granted_commanders_command_verifies_and_carries_the_echo_of_this_start() {
        let signer = RingSigner::generate().expect("a key");
        let commander = zid_of_point(&signer.point());
        let (key, node) = node_key();
        let echo = [0x3c; ECHO_LEN];
        let verifier =
            lifecycle_seal_with_echo(&node, &grants(&[commander]), key, echo).expect("a verifier");

        let first_bytes = status(&signer, zid(&node), 1, None);
        let first = verifier
            .verify(&first_bytes)
            .expect("a command for this node verifies");
        assert_eq!(first.sealed().commander, commander);
        assert_eq!(
            verifier.check(first.sealed()),
            Err(SealRefused::EchoRequired { echo })
        );

        let repeat_bytes = status(&signer, zid(&node), 2, Some(echo));
        let repeat = verifier.verify(&repeat_bytes).expect("the repeat verifies");
        assert_eq!(verifier.check(repeat.sealed()), Ok(()));
        assert!(verifier.take(repeat).is_ok(), "the repeat is taken");
        let again_bytes = status(&signer, zid(&node), 2, Some(echo));
        let again = verifier
            .verify(&again_bytes)
            .expect("the same command verifies");
        assert_eq!(
            verifier.check(again.sealed()),
            Err(SealRefused::Replay { last: 2 })
        );
    }

    /// A command for another node is refused by the verifier, whoever sealed it. Red if the
    /// verifier were built for a zid other than the one the node's keys spell.
    #[test]
    fn a_command_for_another_node_is_refused() {
        let signer = RingSigner::generate().expect("a key");
        let commander = zid_of_point(&signer.point());
        let (key, node) = node_key();
        let verifier = lifecycle_seal_with_echo(&node, &grants(&[commander]), key, [0; ECHO_LEN])
            .expect("a verifier");
        let (_, other) = node_key();
        assert_eq!(
            verifier
                .verify(&status(&signer, zid(&other), 1, None))
                .err(),
            Some(SealRefused::WrongNode)
        );
    }

    /// The node seals its reply with the key of its zid, bound to the request: the commander
    /// opens it with `ring` as the answer to its own command and to no other. Red if the heap
    /// node signed with another key or bound the reply to nothing.
    #[test]
    fn the_node_seals_its_reply_with_the_key_of_its_zid_for_the_request() {
        let (key, node) = node_key();
        let commander = [0x0c; 16];
        let host = lifecycle_seal_with_echo(&node, &grants(&[commander]), key, [0; ECHO_LEN])
            .expect("a verifier");
        let body = b"{\"verdict\":\"refused\",\"last\":2}";
        let mut out = vec![0u8; body.len() + REPLY_OVERHEAD];
        let len = host
            .seal_reply(
                &ReplyTo {
                    commander,
                    counter: 3,
                },
                body,
                &mut out,
            )
            .expect("sealed");
        let reply = out.get(..len).expect("the sealed length");
        let asked = Request {
            node: zid(&node),
            commander,
            counter: 3,
        };
        let mut scratch = vec![0u8; len];
        assert_eq!(
            open_reply(reply, &asked, &RingEs256, &mut scratch)
                .expect("the node's reply to this request")
                .body(),
            body
        );
        assert_eq!(
            open_reply(
                reply,
                &Request {
                    counter: 4,
                    ..asked
                },
                &RingEs256,
                &mut scratch
            )
            .err(),
            Some(SealError::BadSignature)
        );
    }

    /// A node verifies sealed commands only with the key of its zid: a key of another zid is
    /// refused when the sealed commands are made, before any command. Red if a node could verify
    /// commands it cannot answer under the key its commanders hold it to.
    #[test]
    fn a_key_of_another_zid_is_refused() {
        let (_, node) = node_key();
        let (other, _) = node_key();
        assert!(matches!(
            lifecycle_seal_with_echo(&node, &HeapGrants::default(), other, [0; ECHO_LEN]),
            Err(LifecycleSealError::KeyOfAnotherZid)
        ));
    }

    /// The window holds a slot for each commander the declaration grants and for no other, made
    /// before any command: a zid granted on two rows takes one, and a declaration of a hundred
    /// commanders is read whole. Red if a slot were made per row, or a bound refused a declaration.
    #[test]
    fn the_window_holds_a_slot_for_each_granted_commander() {
        let commanders: Vec<Zid> = (1..=100u128).map(u128::to_le_bytes).collect();
        let mut rows: Vec<String> = commanders
            .iter()
            .map(|commander| format!("{}=close", zid_text(commander)))
            .collect();
        let again = commanders.first().expect("a commander");
        rows.push(format!("{}=status", zid_text(again)));
        let granted = HeapGrants::parse(rows.iter().map(String::as_str)).expect("grants");
        assert_eq!(granted_commanders(&granted), commanders);
        let (key, node) = node_key();
        assert!(lifecycle_seal_with_echo(&node, &granted, key, [0; ECHO_LEN]).is_ok());
    }

    /// A node whose zid no lifecycle key can spell verifies nothing, and no grant is read for it.
    /// Red if a zid with a leading zero or an uppercase digit were taken.
    #[test]
    fn a_zid_no_key_spells_is_refused() {
        for text in ["0a1b", "A1B2", ""] {
            let (key, _) = node_key();
            assert!(matches!(
                lifecycle_seal_with_echo(text, &HeapGrants::default(), key, [0; ECHO_LEN]),
                Err(LifecycleSealError::NotAZid)
            ));
        }
    }

    /// A node's key is read out of the PEM its TLS identity is written in, and a text that holds no
    /// key, or a key `ring` signs no ES256 with, is refused by name. Turned red by a reading that
    /// takes a certificate for a key or a refusal under the other's name.
    #[test]
    fn a_nodes_key_is_read_from_its_pem_and_another_text_is_refused_by_name() {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let read = node_key_from_pem(key.serialize_pem().as_bytes()).expect("the key's PEM");
        assert_eq!(read.point().as_slice(), key.public_key_raw());
        assert!(matches!(
            node_key_from_pem(b"no key"),
            Err(LifecycleSealError::KeyPem(PemError::NoItemsFound))
        ));
        assert!(matches!(
            node_key_from_pem(b"-----BEGIN PRIVATE KEY-----\nMAA=\n-----END PRIVATE KEY-----\n"),
            Err(LifecycleSealError::NotAP256Key)
        ));
    }

    /// Two starts draw two echoes from the OS, so a command sealed for one start carries no echo
    /// the next one takes. Red if the echo were a constant.
    #[test]
    fn each_start_draws_its_own_echo() {
        let signer = RingSigner::generate().expect("a key");
        let commander = zid_of_point(&signer.point());
        let granted = grants(&[commander]);
        let challenge = || {
            let (key, node) = node_key();
            let verifier =
                lifecycle_seal_from_os_entropy(&node, &granted, key).expect("a verifier");
            let bytes = status(&signer, zid(&node), 1, None);
            let verified = verifier.verify(&bytes).expect("verifies");
            match verifier.check(verified.sealed()) {
                Err(SealRefused::EchoRequired { echo }) => echo,
                other => panic!("a started node challenges a new commander: {other:?}"),
            }
        };
        assert_ne!(challenge(), challenge());
    }
}
