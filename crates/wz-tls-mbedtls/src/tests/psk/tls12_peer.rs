// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of a key that takes TLS 1.2 against a peer that speaks no TLS 1.3: the peer is made
//! here, over `ring`, of TLS 1.2's messages (RFC 5246), RFC 4279's exchange of a key and the one
//! suite TLS_PSK_WITH_AES_128_GCM_SHA256 (RFC 5487), so nothing of the library under test is on
//! both ends.

use std::vec::Vec;

use ring::{aead, digest, hmac};

use super::*;

/// TLS_PSK_WITH_AES_128_GCM_SHA256.
const SUITE: [u8; 2] = [0x00, 0xa8];
/// The identity both ends name [`KEY`] by.
const IDENTITY: &[u8] = b"wz-node";
/// renegotiation_info of a first handshake (RFC 5746 section 3.2), as the bytes of an extension
/// list: the one extension the peer states.
const EXTENSIONS: [u8; 7] = [0, 5, 0xff, 0x01, 0, 1, 0];
/// The end of the random of a server that speaks TLS 1.3 and answers on TLS 1.2 (RFC 8446 section
/// 4.1.3).
const DOWNGRADED: &[u8; 8] = b"DOWNGRD\x01";

const CLIENT_HELLO: u8 = 1;
const SERVER_HELLO: u8 = 2;
const SERVER_HELLO_DONE: u8 = 14;
const CLIENT_KEY_EXCHANGE: u8 = 16;
const FINISHED: u8 = 20;

const CHANGE_CIPHER_SPEC: u8 = 20;
const HANDSHAKE: u8 = 22;
const APPLICATION_DATA: u8 = 23;

/// The first `len` bytes of TLS 1.2's PRF over HMAC-SHA-256 (RFC 5246 section 5).
fn prf(secret: &[u8], label: &[u8], seed: &[u8], len: usize) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let labelled = [label, seed].concat();
    let mut out = Vec::new();
    let mut step = hmac::sign(&key, &labelled);
    while out.len() < len {
        out.extend_from_slice(hmac::sign(&key, &[step.as_ref(), &labelled].concat()).as_ref());
        step = hmac::sign(&key, step.as_ref());
    }
    out.truncate(len);
    out
}

/// The records of one direction, sealed by AES-128-GCM (RFC 5288 section 3).
struct Sealing {
    key: aead::LessSafeKey,
    salt: [u8; 4],
    sequence: u64,
}

impl Sealing {
    fn new(key: &[u8], salt: &[u8]) -> Self {
        Self {
            key: aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, key).unwrap()),
            salt: salt.try_into().unwrap(),
            sequence: 0,
        }
    }

    /// The nonce of a record whose explicit part is `explicit`.
    fn nonce(&self, explicit: &[u8]) -> aead::Nonce {
        let whole = [&self.salt[..], explicit].concat();
        aead::Nonce::try_assume_unique_for_key(&whole).unwrap()
    }

    /// What the next record of `kind` holding `len` bytes is bound to.
    fn bound_to(&mut self, kind: u8, len: usize) -> aead::Aad<Vec<u8>> {
        let mut bound = self.sequence.to_be_bytes().to_vec();
        bound.extend_from_slice(&[kind, 3, 3]);
        bound.extend_from_slice(&u16::try_from(len).unwrap().to_be_bytes());
        self.sequence += 1;
        aead::Aad::from(bound)
    }

    fn seal(&mut self, kind: u8, body: &[u8]) -> Vec<u8> {
        let explicit = self.sequence.to_be_bytes();
        let bound = self.bound_to(kind, body.len());
        let mut sealed = body.to_vec();
        self.key
            .seal_in_place_append_tag(self.nonce(&explicit), bound, &mut sealed)
            .unwrap();
        [&explicit[..], &sealed].concat()
    }

    fn open(&mut self, kind: u8, sealed: &[u8]) -> Vec<u8> {
        let (explicit, body) = sealed.split_at(8);
        let bound = self.bound_to(kind, body.len() - aead::AES_128_GCM.tag_len());
        let mut body = body.to_vec();
        self.key
            .open_in_place(self.nonce(explicit), bound, &mut body)
            .expect("a record sealed by the keys of the handshake")
            .to_vec()
    }
}

/// The peer: its end of the pipe and its handshake so far.
struct Peer<'a> {
    role: Role,
    end: End<'a>,
    /// Bytes of the handshake read and not yet taken as a message.
    heard: Vec<u8>,
    /// Every message of the handshake either end sent.
    transcript: Vec<u8>,
    client_random: Vec<u8>,
    server_random: Vec<u8>,
    master: Vec<u8>,
    writes: Option<Sealing>,
    reads: Option<Sealing>,
    /// Whether the session's records are sealed now: it said ChangeCipherSpec.
    reads_sealed: bool,
    writes_sealed: bool,
}

impl<'a> Peer<'a> {
    fn new(role: Role, end: End<'a>) -> Self {
        Self {
            role,
            end,
            heard: Vec::new(),
            transcript: Vec::new(),
            client_random: std::vec![0x5a; 32],
            server_random: std::vec![0xa5; 32],
            master: Vec::new(),
            writes: None,
            reads: None,
            reads_sealed: false,
            writes_sealed: false,
        }
    }

    /// The next record the session sent, opened, its kind before its bytes.
    fn record(&mut self) -> (u8, Vec<u8>) {
        let mut sent = self.end.inn.bytes.borrow_mut();
        assert!(sent.len() >= 5, "the session sent a record");
        let header: Vec<u8> = sent.drain(..5).collect();
        let len = usize::from(u16::from_be_bytes([header[3], header[4]]));
        let body: Vec<u8> = sent.drain(..len).collect();
        drop(sent);
        let kind = header[0];
        let body = match &mut self.reads {
            Some(reads) if self.reads_sealed => reads.open(kind, &body),
            _ => body,
        };
        self.reads_sealed |= kind == CHANGE_CIPHER_SPEC;
        (kind, body)
    }

    /// The next message of the handshake the session sent, which is of `kind`.
    fn message(&mut self, kind: u8) -> Vec<u8> {
        loop {
            if let Some((&[was, a, b, c], rest)) = self.heard.split_first_chunk::<4>() {
                let len = u32::from_be_bytes([0, a, b, c]) as usize;
                if rest.len() >= len {
                    let whole: Vec<u8> = self.heard.drain(..4 + len).collect();
                    self.transcript.extend_from_slice(&whole);
                    assert_eq!(was, kind, "the session's next message");
                    return whole[4..].to_vec();
                }
            }
            let (record, body) = self.record();
            match record {
                HANDSHAKE => self.heard.extend_from_slice(&body),
                CHANGE_CIPHER_SPEC => {}
                other => panic!("a record of {other}: {body:x?}"),
            }
        }
    }

    fn send(&mut self, kind: u8, body: &[u8]) {
        let body = match &mut self.writes {
            Some(writes) if self.writes_sealed => writes.seal(kind, body),
            _ => body.to_vec(),
        };
        let mut sent = self.end.out.bytes.borrow_mut();
        sent.extend([kind, 3, 3]);
        sent.extend(u16::try_from(body.len()).unwrap().to_be_bytes());
        sent.extend(body);
    }

    fn say(&mut self, kind: u8, body: &[u8]) {
        let len = u32::try_from(body.len()).unwrap().to_be_bytes();
        let message = [&[kind, len[1], len[2], len[3]], body].concat();
        self.transcript.extend_from_slice(&message);
        self.send(HANDSHAKE, &message);
    }

    /// The hello of the peer's side, on TLS 1.2 and the one suite.
    fn hello(&mut self) {
        match self.role {
            Role::Client => {
                let suites = [0, 2, SUITE[0], SUITE[1], 1, 0];
                let body = [&[3, 3], &self.client_random[..], &[0], &suites, &EXTENSIONS].concat();
                self.say(CLIENT_HELLO, &body);
            }
            Role::Server => {
                let body = [
                    &[3, 3],
                    &self.server_random[..],
                    &[0, SUITE[0], SUITE[1], 0],
                    &EXTENSIONS,
                ]
                .concat();
                self.say(SERVER_HELLO, &body);
            }
        }
    }

    /// Both directions' keys of the pre-shared key and the two randoms (RFC 4279 section 2, RFC
    /// 5246 sections 6.3 and 8.1).
    fn agree(&mut self) {
        let len = u16::try_from(KEY.len()).unwrap().to_be_bytes();
        let premaster = [&len[..], &[0; KEY.len()], &len, &KEY].concat();
        let randoms = [&self.client_random[..], &self.server_random].concat();
        self.master = prf(&premaster, b"master secret", &randoms, 48);
        let randoms = [&self.server_random[..], &self.client_random].concat();
        let keys = prf(&self.master, b"key expansion", &randoms, 40);
        let client = Sealing::new(&keys[..16], &keys[32..36]);
        let server = Sealing::new(&keys[16..32], &keys[36..]);
        let (writes, reads) = match self.role {
            Role::Client => (client, server),
            Role::Server => (server, client),
        };
        (self.writes, self.reads) = (Some(writes), Some(reads));
    }

    /// What the Finished of the end of `role` holds after the messages so far.
    fn verify_data(&self, role: Role) -> Vec<u8> {
        let label: &[u8] = match role {
            Role::Client => b"client finished",
            Role::Server => b"server finished",
        };
        let seen = digest::digest(&digest::SHA256, &self.transcript);
        prf(&self.master, label, seen.as_ref(), 12)
    }

    fn finish(&mut self) {
        self.send(CHANGE_CIPHER_SPEC, &[1]);
        self.writes_sealed = true;
        let finished = self.verify_data(self.role);
        self.say(FINISHED, &finished);
    }

    fn finished_by(&mut self, role: Role) {
        let expected = self.verify_data(role);
        assert_eq!(self.message(FINISHED), expected, "the session's Finished");
    }
}

/// Data crosses both ways between `session`, whose handshake is done, and `peer`.
fn carry<'a>(session: &mut Session<'_, End<'a>>, end: &End<'a>, peer: &mut Peer<'a>) {
    assert_eq!(
        session.suite().and_then(|suite| suite.to_str().ok()),
        Some("TLS-PSK-WITH-AES-128-GCM-SHA256")
    );
    let mut buf = [0u8; 64];
    peer.send(APPLICATION_DATA, b"there");
    assert_eq!(session.read(end, &mut buf), Ok(Step::Done(5)));
    assert_eq!(&buf[..5], b"there");
    assert_eq!(session.write(end, b"back"), Ok(Step::Done(4)));
    assert_eq!(peer.record(), (APPLICATION_DATA, b"back".to_vec()));
}

/// A listener that takes TLS 1.2 meets a dial that speaks no other, and carries data both ways; its
/// answer tells that it speaks TLS 1.3, by which a dial that does too would end the handshake.
/// Turned red by `FromTls12` not reaching the session's least version (`conf_stream_psk`).
#[test]
fn a_listener_that_takes_tls12_meets_a_dial_of_tls12_alone() {
    let _library = library();
    let psk = Psk::new(&KEY, IDENTITY).unwrap();
    let (to_server, to_client) = (Ring::default(), Ring::default());
    let end = End {
        out: &to_client,
        inn: &to_server,
    };
    let mut peer = Peer::new(
        Role::Client,
        End {
            out: &to_server,
            inn: &to_client,
        },
    );
    let mut server = Session::open_psk(Role::Server, &psk, PskVersions::FromTls12).unwrap();
    peer.hello();
    assert_eq!(server.handshake(&end), Ok(Step::Wait(Want::Read)));
    let hello = peer.message(SERVER_HELLO);
    assert_eq!(hello[..2], [3, 3], "TLS 1.2");
    peer.server_random = hello[2..34].to_vec();
    assert_eq!(&peer.server_random[24..], DOWNGRADED);
    let suite = 35 + usize::from(hello[34]);
    assert_eq!(hello[suite..suite + 2], SUITE);
    peer.message(SERVER_HELLO_DONE);

    let named = [&[0, u8::try_from(IDENTITY.len()).unwrap()], IDENTITY].concat();
    peer.say(CLIENT_KEY_EXCHANGE, &named);
    peer.agree();
    peer.finish();
    assert_eq!(server.handshake(&end), Ok(Step::Done(())));
    peer.finished_by(Role::Server);
    carry(&mut server, &end, &mut peer);
}

/// What a dial that takes `versions` comes to against a listener that answers on TLS 1.2 with a
/// random that ends in `tail`: met, its data carried both ways, or the dial's own error.
fn dial_of_a_tls12_listener(versions: PskVersions, tail: &[u8; 8]) -> Result<(), TlsError> {
    let psk = Psk::new(&KEY, IDENTITY).unwrap();
    let (to_server, to_client) = (Ring::default(), Ring::default());
    let end = End {
        out: &to_server,
        inn: &to_client,
    };
    let mut peer = Peer::new(
        Role::Server,
        End {
            out: &to_client,
            inn: &to_server,
        },
    );
    let mut client = Session::open_psk(Role::Client, &psk, versions).unwrap();
    assert_eq!(client.handshake(&end), Ok(Step::Wait(Want::Read)));
    peer.client_random = peer.message(CLIENT_HELLO)[2..34].to_vec();
    peer.server_random[24..].copy_from_slice(tail);
    peer.hello();
    peer.say(SERVER_HELLO_DONE, &[]);
    client.handshake(&end)?;
    let named = peer.message(CLIENT_KEY_EXCHANGE);
    assert_eq!(&named[2..], IDENTITY, "the identity the dial names");
    peer.agree();
    peer.finished_by(Role::Client);
    peer.finish();
    assert_eq!(client.handshake(&end), Ok(Step::Done(())));
    carry(&mut client, &end, &mut peer);
    Ok(())
}

/// A dial that takes TLS 1.2 meets a listener that speaks no other, and one that takes TLS 1.3
/// alone ends the handshake at its answer. Turned red by `FromTls12` not reaching the session's
/// least version, or by a session that takes TLS 1.2 unasked (`conf_stream_psk`).
#[test]
fn a_dial_meets_a_listener_of_tls12_alone_only_when_it_takes_tls12() {
    let _library = library();
    assert_eq!(
        dial_of_a_tls12_listener(PskVersions::FromTls12, &[0xa5; 8]),
        Ok(())
    );
    assert!(dial_of_a_tls12_listener(PskVersions::Tls13, &[0xa5; 8]).is_err());
}

/// A dial that takes TLS 1.2 ends the handshake with a listener that answers on it and tells that it
/// speaks TLS 1.3: whoever stands between two such ends brings them to TLS 1.2 by no change of a
/// hello. The CONTROL is the test above, whose listener tells nothing. Turned red by a dial that
/// offers TLS 1.2 alone, to which that random means nothing (`conf_stream_psk`).
#[test]
fn a_dial_that_takes_tls12_is_not_brought_down_to_it_by_a_listener_of_tls13() {
    let _library = library();
    assert!(dial_of_a_tls12_listener(PskVersions::FromTls12, DOWNGRADED).is_err());
}
