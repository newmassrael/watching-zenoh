// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node's reply to a sealed command, sealed with the node's key and bound to the request it
//! answers: ruling D21 of `docs/session-lifecycle-intent.md`, the format `docs/command-seal.md`.
//!
//! A plain reply lets whoever carries it write what the commander acts on: a router that forges
//! the `"last"` of a replay refusal moves the commander's counter to the top of its range, after
//! which the node refuses every command that key seals. OSCORE protects a response and binds it to
//! its request by the request's `kid` and Partial IV in its additional data (RFC 8613, sections
//! 5.4 and 7.1). A sealed reply does the same with a signature: a COSE_Sign1 whose protected
//! header carries the node's key, as a sealed command carries its commander's, whose payload is
//! the reply's body as the node wrote it, and whose external data is the request,
//! `[commander, counter]`. The commander takes a reply only when the key's zid is the node it
//! sealed for and the signature verifies over its own request ([`open_reply`]), so a reply a
//! carrier wrote, or the node's reply to another request, is refused, and only a reply it took can
//! move its counter ([`Sequence::past`]).

use crate::cbor::{head_len, Reader, Writer, MAJOR_ARRAY, MAJOR_MAP, MAJOR_TAG, MAJOR_UINT};
use crate::key::{zid_of_point, Zid};
use crate::{
    read_protected, write_protected, write_sign1, write_to_be_signed_with, Es256, Es256Signer,
    SealError, Sealed, COSE_SIGN1_TAG, PROTECTED_LEN, SIGNATURE_LEN,
};

/// The most bytes [`seal_reply`] adds to a body: the tag, the array, the protected header, the
/// empty unprotected header, the longest head of the payload and the signature. A buffer this much
/// longer than the body always holds its sealed reply.
pub const REPLY_OVERHEAD: usize = 163;

/// What a sealed reply takes besides the body and the head of the payload: the tag (1), the
/// array (1), the protected header as a byte string (2 + 83), the empty unprotected header (1) and
/// the signature as a byte string (2 + 64).
const SIGN1_FIXED_LEN: usize = 154;

/// The longest external data: the array (1), the commander's zid as a byte string (1 + 16) and a
/// counter that takes eight bytes (9).
const MAX_EXTERNAL_LEN: usize = 27;

/// The request a reply answers: what the node's reply is bound to, and what the commander opens
/// it against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    /// The node the command was sealed for: the zid of the key that seals the reply.
    pub node: Zid,
    /// The zid of the commander's key: OSCORE's `request_kid`.
    pub commander: Zid,
    /// The command's counter: OSCORE's request Partial IV.
    pub counter: u64,
}

impl Request {
    /// The request `sealed` made of the node `node`.
    pub const fn answering(node: Zid, sealed: &Sealed) -> Self {
        Self {
            node,
            commander: sealed.commander,
            counter: sealed.counter,
        }
    }
}

/// How many bytes the sealed reply of a body of `body_len` bytes takes, never more than
/// [`REPLY_OVERHEAD`] past it; `None` for a length no buffer holds.
pub fn sealed_reply_len(body_len: usize) -> Option<usize> {
    let head = head_len(u64::try_from(body_len).ok()?);
    SIGN1_FIXED_LEN.checked_add(head)?.checked_add(body_len)
}

/// Seal `body`, the node's reply to `request`, with `signer`, the node's key, into `out`: how
/// many bytes the sealed reply took.
///
/// Refused as [`SealError::Key`] for a signer whose point is not uncompressed, as
/// [`SealError::WrongNode`] for a signer whose key is not the key of `request.node` (a node seals
/// with the key of its own zid, or the commander refuses the reply), as
/// [`SealError::BufferTooSmall`] when `out` is shorter than [`sealed_reply_len`] says, and as
/// [`SealError::Signer`] when the signer does not sign.
pub fn seal_reply<S>(
    signer: &S,
    request: &Request,
    body: &[u8],
    out: &mut [u8],
) -> Result<usize, SealError>
where
    S: Es256Signer + ?Sized,
{
    let point = signer.point();
    let mut protected = [0u8; PROTECTED_LEN];
    let protected_len = write_protected(&point, &mut protected)?;
    let protected = protected.get(..protected_len).ok_or(SealError::Malformed)?;
    if zid_of_point(&point) != request.node {
        return Err(SealError::WrongNode);
    }
    let len = sealed_reply_len(body.len()).ok_or(SealError::BufferTooSmall)?;
    if out.len() < len {
        return Err(SealError::BufferTooSmall);
    }
    let mut external = [0u8; MAX_EXTERNAL_LEN];
    let external_len = write_external(request, &mut external)?;
    let external = external.get(..external_len).ok_or(SealError::Malformed)?;
    // The Sig_structure is shorter than the object that carries its signature, so it is written
    // where the object goes and the body needs no second buffer.
    let signed = write_to_be_signed_with(protected, external, body, out)?;
    let message = out.get(..signed).ok_or(SealError::Malformed)?;
    let signature = signer.sign(message).ok_or(SealError::Signer)?;
    write_sign1(protected, body, &signature, out)
}

/// A reply its commander opened: the body the node sealed, and the request it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an opened reply is the only reply a commander acts on"]
pub struct OpenedReply<'b> {
    body: &'b [u8],
    request: Request,
}

impl<'b> OpenedReply<'b> {
    /// The body the node sealed: a lifecycle verb's document.
    pub const fn body(&self) -> &'b [u8] {
        self.body
    }

    /// The request the reply answers: the one it was opened against.
    pub const fn request(&self) -> &Request {
        &self.request
    }
}

/// Open `bytes`, a sealed reply, as the reply to `request`: the body, when the reply is a
/// COSE_Sign1 whose key is the key of `request.node` and whose signature verifies over this
/// request. `scratch` holds the Sig_structure; one as long as `bytes` always does.
///
/// Refused, in this order: bytes that are not the format or not its deterministic encoding, an
/// algorithm other than ES256 and a key that is not P-256 (as a sealed command is), a key of
/// another node ([`SealError::WrongNode`]), a `scratch` too short for the Sig_structure
/// ([`SealError::BufferTooSmall`]), and a signature that does not verify
/// ([`SealError::BadSignature`]): a reply the node sealed to another request, of this commander
/// or another, fails there, since its external data is not this request.
pub fn open_reply<'b, E>(
    bytes: &'b [u8],
    request: &Request,
    es256: &E,
    scratch: &mut [u8],
) -> Result<OpenedReply<'b>, SealError>
where
    E: Es256 + ?Sized,
{
    let mut reader = Reader::new(bytes);
    reader.expect((MAJOR_TAG, COSE_SIGN1_TAG))?;
    reader.expect((MAJOR_ARRAY, 4))?;
    let protected = reader.bstr()?;
    let point = read_protected(protected)?;
    reader.expect((MAJOR_MAP, 0))?;
    let body = reader.bstr()?;
    let signature = reader.bstr_array::<SIGNATURE_LEN>()?;
    reader.end()?;
    if zid_of_point(&point) != request.node {
        return Err(SealError::WrongNode);
    }
    let mut external = [0u8; MAX_EXTERNAL_LEN];
    let external_len = write_external(request, &mut external)?;
    let external = external.get(..external_len).ok_or(SealError::Malformed)?;
    let signed = write_to_be_signed_with(protected, external, body, scratch)?;
    let message = scratch.get(..signed).ok_or(SealError::Malformed)?;
    if !es256.verify(&point, message, &signature) {
        return Err(SealError::BadSignature);
    }
    Ok(OpenedReply {
        body,
        request: *request,
    })
}

/// The external data of a reply: `[commander: bstr .size 16, counter: uint]`.
fn write_external(request: &Request, out: &mut [u8]) -> Result<usize, SealError> {
    let mut writer = Writer::new(out);
    writer.head((MAJOR_ARRAY, 2))?;
    writer.bstr(&request.commander)?;
    writer.head((MAJOR_UINT, request.counter))?;
    Ok(writer.len())
}

/// A commander's counter: the one its next command is sealed under, kept by the commander, which
/// starts above every counter it sealed before (RFC 8613, appendix B.1.1, ruling D20).
///
/// A node's replay refusal names the last counter it took from the commander, and the commander
/// moves past it; it does so only for a reply it opened ([`open_reply`]) as the answer to one of
/// its own requests ([`Self::past`]), so a `"last"` a carrier wrote moves nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sequence {
    commander: Zid,
    next: u64,
}

impl Sequence {
    /// The counter of the commander `commander`, whose next command is sealed under `next`.
    pub const fn new(commander: Zid, next: u64) -> Self {
        Self { commander, next }
    }

    /// The counter the next command is sealed under.
    pub const fn next(&self) -> u64 {
        self.next
    }

    /// Take the next counter; `None` once every counter is spent (`u64::MAX` is never sealed
    /// under, so a sequence that reached it stays spent).
    pub fn take(&mut self) -> Option<u64> {
        let counter = self.next;
        self.next = counter.checked_add(1)?;
        Some(counter)
    }

    /// Move past `last`, the counter the opened `reply` names as the last the node took: whether
    /// the counter moved. It moves only for a reply to a request of this commander under a counter
    /// this sequence handed out, and only forward.
    pub fn past(&mut self, reply: &OpenedReply<'_>, last: u64) -> bool {
        let request = reply.request();
        if request.commander != self.commander || request.counter >= self.next {
            return false;
        }
        let next = last.saturating_add(1);
        if next <= self.next {
            return false;
        }
        self.next = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{POINT_LEN, UNCOMPRESSED};
    use sha2::{Digest, Sha256};
    use std::vec::Vec;

    /// A stand-in for ES256: the signature of a message is the SHA-256 of the key's point and the
    /// message, twice over, so it binds the key and every signed byte. It proves nothing about
    /// anyone, so it lives in the tests.
    #[derive(Debug, Clone, Copy)]
    struct Digested(u8);

    fn digest_of(point: &[u8; POINT_LEN], message: &[u8]) -> [u8; SIGNATURE_LEN] {
        let digest = Sha256::new()
            .chain_update(point)
            .chain_update(message)
            .finalize();
        let mut out = [0u8; SIGNATURE_LEN];
        for (into, byte) in out.iter_mut().zip(digest.iter().chain(digest.iter())) {
            *into = *byte;
        }
        out
    }

    impl Es256Signer for Digested {
        fn point(&self) -> [u8; POINT_LEN] {
            let mut point = [self.0; POINT_LEN];
            point[0] = UNCOMPRESSED;
            point
        }

        fn sign(&self, message: &[u8]) -> Option<[u8; SIGNATURE_LEN]> {
            Some(digest_of(&self.point(), message))
        }
    }

    impl Digested {
        fn zid(&self) -> Zid {
            zid_of_point(&self.point())
        }
    }

    struct DigestedEs256;

    impl Es256 for DigestedEs256 {
        fn verify(
            &self,
            point: &[u8; POINT_LEN],
            message: &[u8],
            signature: &[u8; SIGNATURE_LEN],
        ) -> bool {
            *signature == digest_of(point, message)
        }
    }

    const NODE: Digested = Digested(0x4e);
    const ROUTER: Digested = Digested(0x52);
    const COMMANDER: Digested = Digested(0x43);
    const BODY: &[u8] = b"{\"verdict\":\"refused\",\"last\":41}";

    fn request(counter: u64) -> Request {
        Request {
            node: NODE.zid(),
            commander: COMMANDER.zid(),
            counter,
        }
    }

    fn sealed(signer: &Digested, request: &Request, body: &[u8]) -> Vec<u8> {
        let mut out = std::vec![0u8; body.len() + REPLY_OVERHEAD];
        let len = seal_reply(signer, request, body, &mut out).expect("seals");
        out.truncate(len);
        out
    }

    fn opened<'b>(bytes: &'b [u8], request: &Request) -> Result<&'b [u8], SealError> {
        let mut scratch = std::vec![0u8; bytes.len()];
        open_reply(bytes, request, &DigestedEs256, &mut scratch).map(|reply| reply.body())
    }

    /// The node's reply opens to its body as the answer to the request it was sealed to. Red if
    /// the reply were not a COSE_Sign1 its commander can open, or carried another body.
    #[test]
    fn a_sealed_reply_opens_to_its_body_for_its_request() {
        let reply = sealed(&NODE, &request(7), BODY);
        assert_eq!(reply.len(), sealed_reply_len(BODY.len()).expect("a length"));
        assert_eq!(
            &reply[..2],
            &[0xd2, 0x84],
            "a tagged COSE_Sign1 of four items"
        );
        assert_eq!(opened(&reply, &request(7)), Ok(BODY));
    }

    /// A reply sealed by a key other than the node's is refused, whatever it says: a carrier's.
    /// Red if the commander took a reply without holding its key to the node it sealed for.
    #[test]
    fn a_reply_of_another_key_is_refused() {
        let forged = sealed(
            &ROUTER,
            &Request {
                node: ROUTER.zid(),
                ..request(7)
            },
            BODY,
        );
        assert_eq!(opened(&forged, &request(7)), Err(SealError::WrongNode));
    }

    /// The node's genuine reply to one request is refused as the reply to another: another
    /// counter of the same commander, or the same counter of another commander. Red if the
    /// external data did not bind the request.
    #[test]
    fn a_reply_to_another_request_is_refused() {
        let reply = sealed(&NODE, &request(7), BODY);
        assert_eq!(opened(&reply, &request(8)), Err(SealError::BadSignature));
        let other_commander = Request {
            commander: ROUTER.zid(),
            ..request(7)
        };
        assert_eq!(
            opened(&reply, &other_commander),
            Err(SealError::BadSignature)
        );
    }

    /// A changed byte of the body is a bad signature: the body is signed as it was written.
    #[test]
    fn a_changed_body_is_a_bad_signature() {
        let mut reply = sealed(&NODE, &request(7), BODY);
        let last_digit = reply.len() - SIGNATURE_LEN - 3;
        reply[last_digit] ^= 0x01;
        assert_eq!(opened(&reply, &request(7)), Err(SealError::BadSignature));
    }

    /// A node does not seal with a key of another zid, and refuses a buffer too short for the
    /// reply. Red if a node could answer in a key its commander will never take.
    #[test]
    fn a_node_seals_only_with_its_own_key_into_a_buffer_that_holds_the_reply() {
        let mut out = [0u8; 256];
        assert_eq!(
            seal_reply(&ROUTER, &request(7), BODY, &mut out),
            Err(SealError::WrongNode)
        );
        let short = sealed_reply_len(BODY.len()).expect("a length") - 1;
        assert_eq!(
            seal_reply(&NODE, &request(7), BODY, &mut out[..short]),
            Err(SealError::BufferTooSmall)
        );
    }

    /// The overhead is what the format says for every length of the payload's head, and the
    /// longest is [`REPLY_OVERHEAD`].
    #[test]
    fn the_overhead_is_the_one_the_format_states() {
        for body_len in [0usize, 23, 24, 255, 256, 65_535, 65_536] {
            let len = sealed_reply_len(body_len).expect("a length");
            assert!(len - body_len <= REPLY_OVERHEAD, "{body_len}");
        }
        let body = std::vec![b'x'; 300];
        let reply = sealed(&NODE, &request(u64::MAX), &body);
        assert_eq!(reply.len(), 154 + 3 + 300);
        assert_eq!(opened(&reply, &request(u64::MAX)), Ok(body.as_slice()));
        assert_eq!(sealed_reply_len(usize::MAX), None);
    }

    /// The case D21 closes: a router forges a replay refusal naming the top of the range, sealed
    /// with its own key or carrying the node's genuine reply to another request; neither opens, so
    /// neither moves the commander's counter. The node's own reply to this request does. Red if
    /// the counter moved on a reply its commander could not open.
    #[test]
    fn a_forged_last_moves_no_counter_and_the_nodes_own_moves_it() {
        let mut sequence = Sequence::new(COMMANDER.zid(), 5);
        let counter = sequence.take().expect("a counter");
        assert_eq!(counter, 5);
        let asked = request(counter);

        let forged_body = b"{\"verdict\":\"refused\",\"last\":18446744073709551614}";
        let by_router = sealed(
            &ROUTER,
            &Request {
                node: ROUTER.zid(),
                ..asked
            },
            forged_body,
        );
        let mut scratch = std::vec![0u8; 512];
        assert_eq!(
            open_reply(&by_router, &asked, &DigestedEs256, &mut scratch).err(),
            Some(SealError::WrongNode)
        );
        let to_another = sealed(&NODE, &request(4), forged_body);
        assert_eq!(
            open_reply(&to_another, &asked, &DigestedEs256, &mut scratch).err(),
            Some(SealError::BadSignature)
        );
        assert_eq!(
            sequence.next(),
            6,
            "no forged reply opened, so none moved it"
        );

        let genuine = sealed(&NODE, &asked, BODY);
        let reply = open_reply(&genuine, &asked, &DigestedEs256, &mut scratch).expect("opens");
        assert!(sequence.past(&reply, 41));
        assert_eq!(sequence.next(), 42);
        assert!(!sequence.past(&reply, 9), "a counter never moves back");
        assert_eq!(sequence.next(), 42);
    }

    /// A sequence moves only for a reply to one of its own requests: another commander's, or a
    /// counter it never handed out, moves nothing; a spent sequence hands out nothing.
    #[test]
    fn a_sequence_moves_only_for_its_own_requests_and_stays_spent() {
        let mut sequence = Sequence::new(COMMANDER.zid(), 3);
        let mut scratch = std::vec![0u8; 512];
        let not_handed = sealed(&NODE, &request(3), BODY);
        let reply =
            open_reply(&not_handed, &request(3), &DigestedEs256, &mut scratch).expect("opens");
        assert!(!sequence.past(&reply, 41), "counter 3 was never handed out");

        let other = Request {
            commander: ROUTER.zid(),
            ..request(1)
        };
        let theirs = sealed(&NODE, &other, BODY);
        let reply = open_reply(&theirs, &other, &DigestedEs256, &mut scratch).expect("opens");
        assert!(!sequence.past(&reply, 41), "another commander's reply");
        assert_eq!(sequence.next(), 3);

        let mut spent = Sequence::new(COMMANDER.zid(), u64::MAX);
        assert_eq!(spent.take(), None);
        assert_eq!(spent.next(), u64::MAX);
    }

    /// With `ring`: the node's key seals, the commander opens, and a key that is not the node's
    /// is refused, through the same ES256 a host verifies commands with.
    #[cfg(feature = "ring")]
    #[test]
    fn a_reply_sealed_with_ring_opens_with_ring_for_its_request_alone() {
        use crate::{RingEs256, RingSigner};
        let node = RingSigner::generate().expect("a key");
        let other = RingSigner::generate().expect("a key");
        let asked = Request {
            node: zid_of_point(&node.point()),
            commander: COMMANDER.zid(),
            counter: 9,
        };
        let mut out = std::vec![0u8; BODY.len() + REPLY_OVERHEAD];
        let len = seal_reply(&node, &asked, BODY, &mut out).expect("seals");
        let reply = &out[..len];
        let mut scratch = std::vec![0u8; len];
        let taken = open_reply(reply, &asked, &RingEs256, &mut scratch).expect("opens");
        assert_eq!(taken.body(), BODY);
        assert_eq!(
            open_reply(
                reply,
                &Request {
                    counter: 10,
                    ..asked
                },
                &RingEs256,
                &mut scratch
            )
            .err(),
            Some(SealError::BadSignature)
        );
        assert_eq!(
            seal_reply(&other, &asked, BODY, &mut out).err(),
            Some(SealError::WrongNode)
        );
    }
}
