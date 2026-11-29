// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sealed command end to end: the pinned object an independent signer made, each refusal, and
//! (with `ring`) the round trip through a real key.

use core::cell::RefCell;
use std::string::String;
use std::vec::Vec;

use crate::key::tests::{pinned_point, zid_text, PINNED_ZID_TEXT};
use crate::*;

/// The x and y of the pinned key (`key::tests::PINNED_PUBLIC_KEY_PEM`).
const X_HEX: &str = "333f5ee6fc796c5e6045f76fafd5a7361c4b7557f8ef612248193043ce62dcbe";
const Y_HEX: &str = "399d08a53d08e963ec2da93d7c414249ef4a80d801d9c321d0bd6da7eb12fd38";

const NODE: Zid = [
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f,
];
const NODE_HEX: &str = "101112131415161718191a1b1c1d1e1f";
const PEER: Zid = [
    0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x2c, 0x2d, 0x2e, 0x2f,
];
const PEER_HEX: &str = "202122232425262728292a2b2c2d2e2f";

/// `"reset"` and `"close"` as CBOR text strings.
const RESET_HEX: &str = "657265736574";
const CLOSE_HEX: &str = "65636c6f7365";

/// `reset` of generation 7 for [`PEER`] at [`NODE`], counter 42, sealed by the pinned key. The
/// object was assembled by hand from `docs/command-seal.md` and its Sig_structure signed by
/// `openssl dgst -sha256 -sign`, whose DER signature was rewritten as r then s; nothing of this
/// crate made it.
const PINNED_SEALED_HEX: &str = concat!(
    "d2845853a201260ea108a101a401022001215820333f5ee6fc796c5e6045f76f",
    "afd5a7361c4b7557f8ef612248193043ce62dcbe225820399d08a53d08e963ec",
    "2da93d7c414249ef4a80d801d9c321d0bd6da7eb12fd38a0582d846572657365",
    "7450101112131415161718191a1b1c1d1e1f8250202122232425262728292a2b",
    "2c2d2e2f07182a5840b0215a5cda4b52472696d381a3f18369606b280215f91a",
    "69fa332ccd1863d87bba57a17ea7399b81b6a905335892b273e2322feee6ad4d",
    "e583c10dc3397be220",
);

/// The signature in [`PINNED_SEALED_HEX`].
const PINNED_SIGNATURE_HEX: &str = concat!(
    "b0215a5cda4b52472696d381a3f18369606b280215f91a69fa332ccd1863d87b",
    "ba57a17ea7399b81b6a905335892b273e2322feee6ad4de583c10dc3397be220",
);

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
        .collect()
}

fn protected_hex() -> String {
    std::format!("a201260ea108a101a401022001215820{X_HEX}225820{Y_HEX}")
}

fn payload_hex(verb: &str, generation: &str, counter: &str) -> String {
    std::format!("84{verb}50{NODE_HEX}8250{PEER_HEX}{generation}{counter}")
}

fn pinned_payload_hex() -> String {
    payload_hex(RESET_HEX, "07", "182a")
}

fn pinned_signature() -> [u8; SIGNATURE_LEN] {
    hex(PINNED_SIGNATURE_HEX).try_into().expect("64 bytes")
}

/// A COSE_Sign1 of these headers and payload, as the format writes one.
fn assemble(protected: &[u8], payload: &[u8], signature: &[u8; SIGNATURE_LEN]) -> Vec<u8> {
    let mut out = [0u8; 512];
    let len = write_sign1(protected, payload, signature, &mut out).expect("fits");
    out[..len].to_vec()
}

/// The Sig_structure of these headers and payload.
fn to_be_signed(protected: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = [0u8; 512];
    let len = write_to_be_signed(protected, payload, &mut out).expect("fits");
    out[..len].to_vec()
}

/// The window of a node whose policy grants `commanders`, one slot each (decision D19).
fn granting(commanders: &[Zid]) -> ReplayWindow<Vec<Slot>> {
    ReplayWindow::granting(commanders.iter().copied().map(Slot::granted).collect())
}

/// The zid of the pinned key, the commander of the pinned object.
fn pinned_commander() -> Zid {
    zid_of_point(&pinned_point())
}

/// What a verifier was asked: the point, the message and the signature.
type Asked = (Vec<u8>, Vec<u8>, Vec<u8>);

/// A verifier that answers `answer` and records what it was asked.
struct Recording {
    answer: bool,
    asked: RefCell<Vec<Asked>>,
}

impl Recording {
    fn answering(answer: bool) -> Self {
        Self {
            answer,
            asked: RefCell::new(Vec::new()),
        }
    }
}

impl Es256 for Recording {
    fn verify(
        &self,
        point: &[u8; POINT_LEN],
        message: &[u8],
        signature: &[u8; SIGNATURE_LEN],
    ) -> bool {
        self.asked
            .borrow_mut()
            .push((point.to_vec(), message.to_vec(), signature.to_vec()));
        self.answer
    }
}

/// A signer whose key is the pinned one and whose signature is fixed, so what [`seal`] writes
/// around it can be compared byte for byte.
struct Fixed {
    point: [u8; POINT_LEN],
    signature: Option<[u8; SIGNATURE_LEN]>,
    signed: RefCell<Vec<Vec<u8>>>,
}

impl Fixed {
    fn pinned() -> Self {
        Self {
            point: pinned_point(),
            signature: Some(pinned_signature()),
            signed: RefCell::new(Vec::new()),
        }
    }
}

impl Es256Signer for Fixed {
    fn point(&self) -> [u8; POINT_LEN] {
        self.point
    }
    fn sign(&self, message: &[u8]) -> Option<[u8; SIGNATURE_LEN]> {
        self.signed.borrow_mut().push(message.to_vec());
        self.signature
    }
}

fn pinned_command() -> Command<'static> {
    Command {
        verb: Verb::Reset,
        node: NODE,
        object: Object::Peer {
            peer: PEER,
            generation: Some(7),
        },
        counter: 42,
        echo: None,
    }
}

/// A key of the node's configuration, as a sealed write names it.
const CONFIG_KEY: &str = "@/101112131415161718191a1b1c1d1e1f/peer/config/connect/endpoints";

/// The value written to [`CONFIG_KEY`] in the tests.
const CONFIG_VALUE: &[u8] = br#"["tls/192.168.100.1:7449"]"#;

/// An object that fits `verb`: a write of [`CONFIG_VALUE`] to [`CONFIG_KEY`], or [`PEER`] with
/// `generation` on a reset.
fn object_of(verb: Verb, generation: u64) -> Object<'static> {
    if verb.writes() {
        Object::Write {
            key: CONFIG_KEY,
            value: digest_of(CONFIG_VALUE),
        }
    } else {
        Object::Peer {
            peer: PEER,
            generation: verb.takes_generation().then_some(generation),
        }
    }
}

/// Open an object of these headers and payload, signed with zeros, under a verifier that accepts
/// every signature: what the reader refuses on its own, or the verb, the generation and the echo
/// of what it opened.
fn open_unsigned(
    protected: &str,
    payload: &str,
) -> Result<(Verb, Option<u64>, Option<Echo>), SealError> {
    let bytes = assemble(&hex(protected), &hex(payload), &[0u8; SIGNATURE_LEN]);
    open_sealed(
        &bytes,
        &NODE,
        &mut granting(&[pinned_commander()]),
        &Recording::answering(true),
    )
    .map(|sealed| (sealed.verb, sealed.object.generation(), sealed.echo))
}

#[test]
fn the_test_helpers_assemble_the_pinned_object() {
    assert_eq!(
        assemble(
            &hex(&protected_hex()),
            &hex(&pinned_payload_hex()),
            &pinned_signature()
        ),
        hex(PINNED_SEALED_HEX)
    );
}

#[test]
fn the_pinned_object_opens_to_its_commander_and_its_command() {
    let verifier = Recording::answering(true);
    let mut window = granting(&[pinned_commander()]);
    let bytes = hex(PINNED_SEALED_HEX);
    let sealed =
        open_sealed(&bytes, &NODE, &mut window, &verifier).expect("the pinned object opens");
    assert_eq!(zid_text(&sealed.commander), PINNED_ZID_TEXT);
    assert_eq!(sealed.verb, Verb::Reset);
    assert_eq!(
        sealed.object,
        Object::Peer {
            peer: PEER,
            generation: Some(7)
        }
    );
    assert_eq!(sealed.counter, 42);
    assert_eq!(window.last(&sealed.commander), Some(42));

    let asked = verifier.asked.borrow();
    assert_eq!(asked.len(), 1);
    let (point, message, signature) = &asked[0];
    assert_eq!(point.as_slice(), pinned_point().as_slice());
    assert_eq!(
        *message,
        hex(&std::format!(
            "846a5369676e61747572653158{:02x}{}4058{:02x}{}",
            PROTECTED_LEN,
            protected_hex(),
            pinned_payload_hex().len() / 2,
            pinned_payload_hex()
        )),
        "the Sig_structure of RFC 9052, section 4.4, the bytes openssl signed"
    );
    assert_eq!(signature.as_slice(), pinned_signature().as_slice());
}

#[test]
fn seal_writes_the_pinned_object_byte_for_byte() {
    let signer = Fixed::pinned();
    let mut out = [0u8; MAX_SEALED_LEN];
    let len = seal(&pinned_command(), &signer, &mut out).expect("seals");
    assert_eq!(out[..len], hex(PINNED_SEALED_HEX)[..]);
    let signed = signer.signed.borrow();
    assert_eq!(
        signed.as_slice(),
        [to_be_signed(
            &hex(&protected_hex()),
            &hex(&pinned_payload_hex())
        )]
    );
}

#[test]
fn a_signature_that_does_not_verify_is_refused_and_takes_no_counter() {
    let mut window = granting(&[pinned_commander()]);
    assert_eq!(
        open_sealed(
            &hex(PINNED_SEALED_HEX),
            &NODE,
            &mut window,
            &Recording::answering(false)
        ),
        Err(SealError::BadSignature)
    );
    assert_eq!(window.last(&pinned_commander()), None);
}

#[test]
fn a_command_for_another_node_is_refused_before_its_signature_is_checked() {
    let verifier = Recording::answering(true);
    let mut window = granting(&[pinned_commander()]);
    assert_eq!(
        open_sealed(&hex(PINNED_SEALED_HEX), &PEER, &mut window, &verifier),
        Err(SealError::WrongNode)
    );
    assert!(verifier.asked.borrow().is_empty());
    assert_eq!(window.last(&pinned_commander()), None);
}

#[test]
fn a_verified_command_takes_no_counter_until_it_is_taken() {
    let verifier = Recording::answering(true);
    let mut window = granting(&[pinned_commander()]);
    let bytes = hex(PINNED_SEALED_HEX);
    let verified = verify_sealed(&bytes, &NODE, &verifier).expect("verifies");
    assert_eq!(verified.sealed().counter, 42);
    assert_eq!(zid_text(&verified.sealed().commander), PINNED_ZID_TEXT);
    assert_eq!(
        window.last(&pinned_commander()),
        None,
        "verifying took nothing"
    );
    let again = verify_sealed(&bytes, &NODE, &verifier).expect("a replay verifies too");
    assert_eq!(verified.take(&mut window), Ok(*verified.sealed()));
    assert_eq!(again.take(&mut window), Err(SealError::Replay { last: 42 }));
}

#[test]
fn a_verified_command_of_a_commander_no_grant_names_takes_no_slot() {
    let verifier = Recording::answering(true);
    let other: Zid = [0x77; 16];
    let mut window = granting(&[other]);
    assert_eq!(window.accept(&other, 1), Ok(()));
    let bytes = hex(PINNED_SEALED_HEX);
    let verified = verify_sealed(&bytes, &NODE, &verifier).expect("verifies");
    assert_eq!(verified.take(&mut window), Err(SealError::NoContext));
    assert_eq!(window.last(&other), Some(1));
    assert_eq!(
        verify_sealed(&hex(PINNED_SEALED_HEX), &PEER, &verifier),
        Err(SealError::WrongNode)
    );
}

#[test]
fn the_same_object_twice_is_a_replay() {
    let verifier = Recording::answering(true);
    let mut window = granting(&[pinned_commander()]);
    let bytes = hex(PINNED_SEALED_HEX);
    assert!(open_sealed(&bytes, &NODE, &mut window, &verifier).is_ok());
    assert_eq!(
        open_sealed(&bytes, &NODE, &mut window, &verifier),
        Err(SealError::Replay { last: 42 })
    );
}

#[test]
fn a_head_longer_than_its_value_needs_is_refused_wherever_it_is() {
    let pinned = hex(PINNED_SEALED_HEX);
    let mut longer_array = std::vec![0xd2, 0x98, 0x04];
    longer_array.extend_from_slice(&pinned[2..]);
    assert_eq!(
        open_sealed(
            &longer_array,
            &NODE,
            &mut granting(&[pinned_commander()]),
            &Recording::answering(true)
        ),
        Err(SealError::NonCanonical)
    );

    let protected = protected_hex().replacen("a2", "b802", 1);
    assert_eq!(
        open_unsigned(&protected, &pinned_payload_hex()),
        Err(SealError::NonCanonical)
    );
    let payload = payload_hex(RESET_HEX, "07", "19002a");
    assert_eq!(
        open_unsigned(&protected_hex(), &payload),
        Err(SealError::NonCanonical)
    );
    let payload = payload_hex(RESET_HEX, "1807", "182a");
    assert_eq!(
        open_unsigned(&protected_hex(), &payload),
        Err(SealError::NonCanonical)
    );
}

#[test]
fn an_algorithm_other_than_es256_is_refused() {
    let es384 = protected_hex().replacen("a20126", "a2013822", 1);
    assert_eq!(
        open_unsigned(&es384, &pinned_payload_hex()),
        Err(SealError::Algorithm)
    );
    let named = protected_hex().replacen("a20126", "a201654553323536", 1);
    assert_eq!(
        open_unsigned(&named, &pinned_payload_hex()),
        Err(SealError::Malformed),
        "an algorithm named by text is not the format"
    );
}

#[test]
fn a_key_that_is_not_an_uncompressed_p256_key_is_refused() {
    let p384 = protected_hex().replacen("2001", "2002", 1);
    assert_eq!(
        open_unsigned(&p384, &pinned_payload_hex()),
        Err(SealError::Key)
    );
    let okp = protected_hex().replacen("a40102", "a40101", 1);
    assert_eq!(
        open_unsigned(&okp, &pinned_payload_hex()),
        Err(SealError::Key)
    );
    let compressed = protected_hex().replacen(&std::format!("225820{Y_HEX}"), "22f5", 1);
    assert_eq!(
        open_unsigned(&compressed, &pinned_payload_hex()),
        Err(SealError::Key)
    );
    let short_x = protected_hex().replacen(
        &std::format!("5820{X_HEX}"),
        &std::format!("581f{}", &X_HEX[2..]),
        1,
    );
    assert_eq!(
        open_unsigned(&short_x, &pinned_payload_hex()),
        Err(SealError::Key)
    );
}

#[test]
fn a_header_out_of_order_or_unprotected_is_not_the_format() {
    let protected = protected_hex();
    let swapped = std::format!("a2{}0126", &protected[6..]);
    assert_eq!(
        open_unsigned(&swapped, &pinned_payload_hex()),
        Err(SealError::Malformed)
    );

    let pinned = hex(PINNED_SEALED_HEX);
    let unprotected_at = 2 + 2 + PROTECTED_LEN;
    assert_eq!(pinned[unprotected_at], 0xa0);
    let mut with_kid = pinned[..unprotected_at].to_vec();
    with_kid.extend_from_slice(&[0xa1, 0x04, 0x41, 0x00]);
    with_kid.extend_from_slice(&pinned[unprotected_at + 1..]);
    assert_eq!(
        open_sealed(
            &with_kid,
            &NODE,
            &mut granting(&[pinned_commander()]),
            &Recording::answering(true)
        ),
        Err(SealError::Malformed)
    );
}

#[test]
fn an_object_untagged_detached_or_followed_by_bytes_is_not_the_format() {
    let pinned = hex(PINNED_SEALED_HEX);
    // A function and not a closure: the object it opens borrows the bytes it is handed, and a
    // closure's signature cannot say so.
    fn open(bytes: &[u8]) -> Result<Sealed<'_>, SealError> {
        open_sealed(
            bytes,
            &NODE,
            &mut granting(&[pinned_commander()]),
            &Recording::answering(true),
        )
    }
    assert_eq!(open(&pinned[1..]), Err(SealError::Malformed), "untagged");
    let mut trailing = pinned.clone();
    trailing.push(0x00);
    assert_eq!(
        open(trailing.as_slice()),
        Err(SealError::Malformed),
        "a byte after it"
    );
    assert_eq!(open(&[]), Err(SealError::Malformed), "nothing");

    let payload_at = 2 + 2 + PROTECTED_LEN + 1;
    let payload_len = pinned_payload_hex().len() / 2;
    let mut detached = pinned[..payload_at].to_vec();
    detached.push(0xf6);
    detached.extend_from_slice(&pinned[payload_at + 2 + payload_len..]);
    assert_eq!(
        open(detached.as_slice()),
        Err(SealError::Malformed),
        "a detached payload"
    );
}

#[test]
fn a_payload_that_does_not_match_its_verb_is_not_the_format() {
    let protected = protected_hex();
    let cases = [
        (
            payload_hex(RESET_HEX, "f6", "182a"),
            "a reset with no generation",
        ),
        (
            payload_hex(CLOSE_HEX, "07", "182a"),
            "a close with a generation",
        ),
        (
            payload_hex("6468616c74", "f6", "182a"),
            "a word that is no verb",
        ),
        (payload_hex(RESET_HEX, "07", "382a"), "a negative counter"),
        (
            payload_hex(RESET_HEX, "07", "182a").replacen(
                &std::format!("50{NODE_HEX}"),
                &std::format!("4f{}", &NODE_HEX[2..]),
                1,
            ),
            "a node zid of fifteen bytes",
        ),
    ];
    for (payload, why) in cases {
        assert_eq!(
            open_unsigned(&protected, &payload),
            Err(SealError::Malformed),
            "{why}"
        );
    }
    let close = payload_hex(CLOSE_HEX, "f6", "182a");
    assert_eq!(
        open_unsigned(&protected, &close).map(|(verb, generation, _)| (verb, generation)),
        Ok((Verb::Close, None)),
        "the control: the same shape with null opens"
    );
}

#[test]
fn every_verb_seals_and_opens_with_its_word() {
    for (at, verb) in Verb::ALL.into_iter().enumerate() {
        assert_eq!(Verb::of_word(verb.word().as_bytes()), Some(verb));
        let command = Command {
            verb,
            node: NODE,
            object: object_of(verb, 3),
            counter: at as u64,
            echo: None,
        };
        let mut out = [0u8; MAX_SEALED_LEN];
        let len = seal(&command, &Fixed::pinned(), &mut out).expect("seals");
        let sealed = open_sealed(
            &out[..len],
            &NODE,
            &mut granting(&[pinned_commander()]),
            &Recording::answering(true),
        )
        .expect("opens");
        assert_eq!(sealed.verb, verb);
        assert_eq!(sealed.object, command.object);
        assert_eq!(sealed.counter, command.counter);
    }
    assert_eq!(Verb::of_word(b"open/passive"), None);
}

#[test]
fn the_longest_command_fills_the_stated_bounds_exactly() {
    let command = Command {
        verb: Verb::Reset,
        node: NODE,
        object: Object::Peer {
            peer: PEER,
            generation: Some(u64::MAX),
        },
        counter: u64::MAX,
        echo: Some([0xee; ECHO_LEN]),
    };
    let signer = Fixed::pinned();
    let mut out = [0u8; MAX_SEALED_LEN];
    assert_eq!(seal(&command, &signer, &mut out), Ok(233));
    assert_eq!(signer.signed.borrow()[0].len(), 177);

    // The longest command of all is a write of the longest key.
    let longest_key = "k".repeat(MAX_KEY_LEN);
    let write = Command {
        verb: Verb::Configure,
        object: Object::Write {
            key: &longest_key,
            value: digest_of(b"v"),
        },
        ..command
    };
    let signer = Fixed::pinned();
    assert_eq!(seal(&write, &signer, &mut out), Ok(MAX_SEALED_LEN));
    assert_eq!(signer.signed.borrow()[0].len(), MAX_TO_BE_SIGNED_LEN);
    let mut short = [0u8; MAX_SEALED_LEN - 1];
    assert_eq!(
        seal(&write, &signer, &mut short),
        Err(SealError::BufferTooSmall)
    );
}

#[test]
fn seal_refuses_a_command_it_could_not_open_and_a_signer_that_does_not_sign() {
    let mut out = [0u8; MAX_SEALED_LEN];
    let mut no_generation = pinned_command();
    no_generation.object = Object::Peer {
        peer: PEER,
        generation: None,
    };
    assert_eq!(
        seal(&no_generation, &Fixed::pinned(), &mut out),
        Err(SealError::Malformed)
    );
    let mut close_with_generation = pinned_command();
    close_with_generation.verb = Verb::Close;
    assert_eq!(
        seal(&close_with_generation, &Fixed::pinned(), &mut out),
        Err(SealError::Malformed)
    );

    let mut compressed = Fixed::pinned();
    compressed.point[0] = 0x02;
    assert_eq!(
        seal(&pinned_command(), &compressed, &mut out),
        Err(SealError::Key)
    );

    let mut silent = Fixed::pinned();
    silent.signature = None;
    assert_eq!(
        seal(&pinned_command(), &silent, &mut out),
        Err(SealError::Signer)
    );
}

/// The payload of a write of [`CONFIG_VALUE`] to [`CONFIG_KEY`] at [`NODE`], counter 42, as
/// `docs/command-seal.md` spells it: `["configure", node, [key, digest], counter]`, the key in its
/// two-byte text head and the digest a byte string of 32.
fn configure_payload_hex(key: &str, digest: &[u8]) -> String {
    let mut text = std::format!("8469{}50{NODE_HEX}82", hex_of(b"configure"));
    text.push_str(&std::format!(
        "78{:02x}{}",
        key.len(),
        hex_of(key.as_bytes())
    ));
    text.push_str(&std::format!("58{:02x}{}", digest.len(), hex_of(digest)));
    text.push_str("182a");
    text
}

fn hex_of(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| std::format!("{byte:02x}"))
        .collect()
}

/// A write is sealed as its object says, `[key, digest]` with the key as written and the SHA-256 of
/// the value, and opens to that object. Red if the digest were of anything but the value, or the
/// object were written in another order or shape.
#[test]
fn a_write_seals_its_key_and_the_digest_of_its_value() {
    // SHA-256 of "abc" (FIPS 180-2, appendix B.1): the digest is SHA-256 and nothing else.
    assert_eq!(
        hex_of(&digest_of(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let command = Command {
        verb: Verb::Configure,
        node: NODE,
        object: object_of(Verb::Configure, 0),
        counter: 42,
        echo: None,
    };
    let signer = Fixed::pinned();
    let mut out = [0u8; MAX_SEALED_LEN];
    let len = seal(&command, &signer, &mut out).expect("seals");
    let payload = hex(&configure_payload_hex(CONFIG_KEY, &digest_of(CONFIG_VALUE)));
    assert_eq!(
        signer.signed.borrow().as_slice(),
        [to_be_signed(&hex(&protected_hex()), &payload)]
    );
    assert_eq!(
        out[..len],
        assemble(&hex(&protected_hex()), &payload, &pinned_signature())[..]
    );
    let sealed = open_sealed(
        &out[..len],
        &NODE,
        &mut granting(&[pinned_commander()]),
        &Recording::answering(true),
    )
    .expect("opens");
    assert_eq!(sealed.verb, Verb::Configure);
    assert_eq!(
        sealed.object,
        Object::Write {
            key: CONFIG_KEY,
            value: digest_of(CONFIG_VALUE),
        }
    );
    assert_eq!(sealed.object.peer(), None);
    assert_eq!(sealed.object.generation(), None);
}

/// An object of the other shape, an empty key, a key longer than the bound, a key that is not
/// UTF-8 and a digest that is not 32 bytes are each refused, sealing and opening alike.
#[test]
fn a_write_whose_object_is_not_a_key_and_a_digest_is_not_the_format() {
    let mut out = [0u8; MAX_SEALED_LEN];
    let write = Command {
        verb: Verb::Configure,
        node: NODE,
        object: object_of(Verb::Configure, 0),
        counter: 42,
        echo: None,
    };
    let long = "k".repeat(MAX_KEY_LEN + 1);
    for object in [
        object_of(Verb::Close, 0),
        Object::Write {
            key: "",
            value: digest_of(CONFIG_VALUE),
        },
        Object::Write {
            key: &long,
            value: digest_of(CONFIG_VALUE),
        },
    ] {
        let command = Command { object, ..write };
        assert_eq!(
            seal(&command, &Fixed::pinned(), &mut out),
            Err(SealError::Malformed),
            "{object:?}"
        );
    }
    // A lifecycle verb that carries a write's object.
    let close = Command {
        verb: Verb::Close,
        ..write
    };
    assert_eq!(
        seal(&close, &Fixed::pinned(), &mut out),
        Err(SealError::Malformed)
    );

    let protected = protected_hex();
    let digest = digest_of(CONFIG_VALUE);
    assert_eq!(
        open_unsigned(&protected, &configure_payload_hex(CONFIG_KEY, &digest)),
        Ok((Verb::Configure, None, None)),
        "the control: the format opens"
    );
    let cases = [
        (
            configure_payload_hex(CONFIG_KEY, &digest[..31]),
            "a digest of 31 bytes",
        ),
        (
            configure_payload_hex(&long, &digest),
            "a key longer than the bound",
        ),
        (
            configure_payload_hex(CONFIG_KEY, &digest).replacen(
                &std::format!("78{:02x}40", CONFIG_KEY.len()),
                &std::format!("78{:02x}ff", CONFIG_KEY.len()),
                1,
            ),
            "a key that is not UTF-8",
        ),
        (
            configure_payload_hex(CONFIG_KEY, &digest).replacen(
                &std::format!(
                    "78{:02x}{}",
                    CONFIG_KEY.len(),
                    hex_of(CONFIG_KEY.as_bytes())
                ),
                &std::format!("50{PEER_HEX}"),
                1,
            ),
            "a peer in place of the key",
        ),
    ];
    for (payload, why) in cases {
        assert_eq!(
            open_unsigned(&protected, &payload),
            Err(SealError::Malformed),
            "{why}"
        );
    }
}

/// The node's echo of its last start.
const BOOT_ECHO: Echo = [0x5e; ECHO_LEN];

fn sealed_with_echo(counter: u64, echo: Option<Echo>) -> Vec<u8> {
    let command = Command {
        counter,
        echo,
        ..pinned_command()
    };
    let mut out = [0u8; MAX_SEALED_LEN];
    let len = seal(&command, &Fixed::pinned(), &mut out).expect("seals");
    out[..len].to_vec()
}

/// An echo travels as the fifth item of the payload, signed with the rest, and opens as it was
/// sealed; a command without one has four items, as the pinned object does.
#[test]
fn an_echo_is_the_fifth_item_of_the_payload_and_opens_as_sealed() {
    let with = sealed_with_echo(43, Some(BOOT_ECHO));
    let without = sealed_with_echo(43, None);
    assert_eq!(with.len(), without.len() + 1 + ECHO_LEN);
    let opened = verify_sealed(&with, &NODE, &Recording::answering(true)).expect("verifies");
    assert_eq!(opened.sealed().echo, Some(BOOT_ECHO));
    let opened = verify_sealed(&without, &NODE, &Recording::answering(true)).expect("verifies");
    assert_eq!(opened.sealed().echo, None);
}

/// A fifth item that is not sixteen bytes, and a sixth item, are not the format.
#[test]
fn an_echo_of_another_length_or_a_sixth_item_is_not_the_format() {
    let base = pinned_payload_hex();
    // The pinned payload's head names four items: the same items under a head of five or six,
    // followed by what is appended.
    let items = &base[2..];
    let echo_hex = String::from("50") + &"5e".repeat(ECHO_LEN);
    let short_echo = std::format!("85{items}4f{}", "5e".repeat(ECHO_LEN - 1));
    let text_echo = std::format!("85{items}70{}", "5e".repeat(ECHO_LEN));
    let six = std::format!("86{items}{echo_hex}00");
    for payload in [short_echo, text_echo, six] {
        assert_eq!(
            open_unsigned(&protected_hex(), &payload),
            Err(SealError::Malformed),
            "{payload}"
        );
    }
    let good = std::format!("85{items}{echo_hex}");
    assert_eq!(
        open_unsigned(&protected_hex(), &good).map(|(_, _, echo)| echo),
        Ok(Some(BOOT_ECHO))
    );
}

/// After a start: a verified command of a commander the node holds no counter for is refused with
/// the echo and takes nothing; repeated with the echo it is taken; the repeat sent again is a
/// replay. Red if `Freshness::take` took a counter before `check` passed.
#[test]
fn after_a_start_the_echo_is_asked_then_taken_then_a_replay_refused() {
    let mut fresh = Freshness::started(granting(&[pinned_commander()]), BOOT_ECHO);
    let verifier = Recording::answering(true);
    let unechoed = sealed_with_echo(43, None);
    let first = verify_sealed(&unechoed, &NODE, &verifier).expect("verifies");
    assert_eq!(
        fresh.take(first),
        Err(SealError::EchoRequired { echo: BOOT_ECHO })
    );
    assert_eq!(fresh.window().last(&pinned_commander()), None);
    let repeat = sealed_with_echo(44, Some(BOOT_ECHO));
    let taken = fresh
        .take(verify_sealed(&repeat, &NODE, &verifier).expect("verifies"))
        .expect("taken with the echo");
    assert_eq!(taken.counter, 44);
    assert_eq!(
        fresh.take(verify_sealed(&repeat, &NODE, &verifier).expect("verifies")),
        Err(SealError::Replay { last: 44 })
    );
}

#[cfg(feature = "ring")]
mod with_ring {
    use super::*;

    fn sealed_by(signer: &RingSigner, command: &Command<'_>) -> Vec<u8> {
        let mut out = [0u8; MAX_SEALED_LEN];
        let len = seal(command, signer, &mut out).expect("seals");
        out[..len].to_vec()
    }

    fn reset(counter: u64) -> Command<'static> {
        Command {
            counter,
            ..pinned_command()
        }
    }

    /// Headers and a payload signed by `signer` whatever they say: what the reader refuses
    /// when the signature is genuine.
    fn signed_by(signer: &RingSigner, protected: &[u8], payload: &[u8]) -> Vec<u8> {
        let signature = signer
            .sign(&to_be_signed(protected, payload))
            .expect("signs");
        assemble(protected, payload, &signature)
    }

    fn protected_of(signer: &RingSigner) -> Vec<u8> {
        let mut out = [0u8; PROTECTED_LEN];
        let len = write_protected(&signer.point(), &mut out).expect("fits");
        out[..len].to_vec()
    }

    #[test]
    fn the_pinned_object_an_independent_signer_made_verifies() {
        let bytes = hex(PINNED_SEALED_HEX);
        let sealed = open_sealed(
            &bytes,
            &NODE,
            &mut granting(&[pinned_commander()]),
            &RingEs256,
        )
        .expect("openssl's signature verifies");
        assert_eq!(zid_text(&sealed.commander), PINNED_ZID_TEXT);
    }

    #[test]
    fn a_command_sealed_by_a_key_opens_to_that_keys_zid() {
        let signer = RingSigner::generate().expect("a key");
        let mut window = granting(&[zid_of_point(&signer.point())]);
        for (counter, verb) in Verb::ALL.into_iter().enumerate() {
            let command = Command {
                verb,
                node: NODE,
                object: object_of(verb, 9),
                counter: counter as u64,
                echo: None,
            };
            let bytes = sealed_by(&signer, &command);
            let sealed = open_sealed(&bytes, &NODE, &mut window, &RingEs256).expect("opens");
            assert_eq!(sealed.commander, zid_of_point(&signer.point()));
            assert_eq!(
                (sealed.verb, sealed.object, sealed.counter),
                (command.verb, command.object, command.counter)
            );
        }
    }

    #[test]
    fn a_flipped_bit_anywhere_signed_is_a_bad_signature() {
        let signer = RingSigner::generate().expect("a key");
        let bytes = sealed_by(&signer, &reset(1));
        let signature_at = bytes.len() - SIGNATURE_LEN;
        let counter_at = signature_at - 2 - 1;
        let x_at = 2 + 2 + 16;
        assert_eq!(bytes[counter_at], 0x01, "the counter's byte");
        for at in [signature_at, bytes.len() - 1, counter_at, x_at] {
            let mut flipped = bytes.clone();
            flipped[at] ^= 0x01;
            assert_eq!(
                open_sealed(
                    &flipped,
                    &NODE,
                    &mut granting(&[zid_of_point(&signer.point())]),
                    &RingEs256
                ),
                Err(SealError::BadSignature),
                "bit 0 of byte {at}"
            );
        }
    }

    #[test]
    fn another_key_put_in_place_of_the_signers_is_a_bad_signature() {
        let signer = RingSigner::generate().expect("a key");
        let other = RingSigner::generate().expect("a key");
        let bytes = sealed_by(&signer, &reset(1));
        let mut swapped = std::vec![0xd2, 0x84, 0x58, PROTECTED_LEN as u8];
        swapped.extend_from_slice(&protected_of(&other));
        swapped.extend_from_slice(&bytes[2 + 2 + PROTECTED_LEN..]);
        assert_eq!(
            open_sealed(
                &swapped,
                &NODE,
                &mut granting(&[zid_of_point(&signer.point())]),
                &RingEs256
            ),
            Err(SealError::BadSignature)
        );
    }

    #[test]
    fn an_older_counter_is_a_replay_and_a_forged_one_moves_nothing() {
        let signer = RingSigner::generate().expect("a key");
        let mut window = granting(&[zid_of_point(&signer.point())]);
        let mut forged = sealed_by(&signer, &reset(100));
        let last = forged.len() - 1;
        forged[last] ^= 0x01;
        assert_eq!(
            open_sealed(&forged, &NODE, &mut window, &RingEs256),
            Err(SealError::BadSignature)
        );
        assert!(open_sealed(
            &sealed_by(&signer, &reset(5)),
            &NODE,
            &mut window,
            &RingEs256
        )
        .is_ok());
        assert_eq!(
            open_sealed(
                &sealed_by(&signer, &reset(3)),
                &NODE,
                &mut window,
                &RingEs256
            ),
            Err(SealError::Replay { last: 5 })
        );
        assert_eq!(
            open_sealed(
                &sealed_by(&signer, &reset(5)),
                &NODE,
                &mut window,
                &RingEs256
            ),
            Err(SealError::Replay { last: 5 })
        );
        assert!(open_sealed(
            &sealed_by(&signer, &reset(6)),
            &NODE,
            &mut window,
            &RingEs256
        )
        .is_ok());
    }

    #[test]
    /// A key no grant names has no slot: its genuine command is refused and the granted
    /// commander is served before and after. Red if the window made a slot for a key it was sent.
    fn a_commander_no_grant_names_is_refused_and_the_granted_one_served() {
        let first = RingSigner::generate().expect("a key");
        let second = RingSigner::generate().expect("a key");
        let mut window = granting(&[zid_of_point(&first.point())]);
        assert!(open_sealed(
            &sealed_by(&first, &reset(1)),
            &NODE,
            &mut window,
            &RingEs256
        )
        .is_ok());
        assert_eq!(
            open_sealed(
                &sealed_by(&second, &reset(1)),
                &NODE,
                &mut window,
                &RingEs256
            ),
            Err(SealError::NoContext)
        );
        assert!(open_sealed(
            &sealed_by(&first, &reset(2)),
            &NODE,
            &mut window,
            &RingEs256
        )
        .is_ok());
    }

    #[test]
    fn a_genuine_signature_does_not_admit_another_encoding_or_algorithm() {
        let signer = RingSigner::generate().expect("a key");
        let protected = protected_of(&signer);
        let payload = hex(&payload_hex(RESET_HEX, "07", "19002a"));
        assert_eq!(
            open_sealed(
                &signed_by(&signer, &protected, &payload),
                &NODE,
                &mut granting(&[zid_of_point(&signer.point())]),
                &RingEs256
            ),
            Err(SealError::NonCanonical)
        );
        let mut es384 = std::vec![0xa2, 0x01, 0x38, 0x22];
        es384.extend_from_slice(&protected[3..]);
        let payload = hex(&pinned_payload_hex());
        assert_eq!(
            open_sealed(
                &signed_by(&signer, &es384, &payload),
                &NODE,
                &mut granting(&[zid_of_point(&signer.point())]),
                &RingEs256
            ),
            Err(SealError::Algorithm)
        );
        assert!(
            open_sealed(
                &signed_by(&signer, &protected, &payload),
                &NODE,
                &mut granting(&[zid_of_point(&signer.point())]),
                &RingEs256
            )
            .is_ok(),
            "the control: the same signer over the format opens"
        );
    }

    #[test]
    fn a_genuine_command_for_another_node_is_refused() {
        let signer = RingSigner::generate().expect("a key");
        assert_eq!(
            open_sealed(
                &sealed_by(&signer, &reset(1)),
                &PEER,
                &mut granting(&[zid_of_point(&signer.point())]),
                &RingEs256
            ),
            Err(SealError::WrongNode)
        );
    }

    #[test]
    fn a_pkcs8_document_that_holds_no_p256_key_is_refused() {
        assert!(matches!(
            RingSigner::from_pkcs8(&[0x30, 0x00]),
            Err(SealError::Key)
        ));
    }
}
