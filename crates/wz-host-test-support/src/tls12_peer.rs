// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer of a pre-shared key that speaks no TLS 1.3, for a link that says it takes TLS 1.2: made
//! here, over `ring`, of TLS 1.2's messages (RFC 5246), RFC 4279's exchange of a key and the one
//! suite TLS_PSK_WITH_AES_128_GCM_SHA256 (RFC 5487), so nothing of the library under test is on
//! both ends.
//!
//! Its handshake is made of steps ([`Tls12Peer::ask`], [`Tls12Peer::answer_hello`] and the rest)
//! for a test that turns both ends in one thread, and of whole calls ([`Tls12Peer::accept`],
//! [`Tls12Peer::connect`]) over streams that wait. What the other end does that the peer does not
//! expect, a link of TLS 1.3 alone ending the handshake among them, is an error of the call.

use std::io::{self, Read, Write};

use ring::{aead, digest, hmac};

/// TLS_PSK_WITH_AES_128_GCM_SHA256.
const SUITE: [u8; 2] = [0x00, 0xa8];
/// renegotiation_info of a first handshake (RFC 5746 section 3.2), as the bytes of an extension
/// list: the one extension the peer states.
const EXTENSIONS: [u8; 7] = [0, 5, 0xff, 0x01, 0, 1, 0];

const CLIENT_HELLO: u8 = 1;
const SERVER_HELLO: u8 = 2;
const SERVER_HELLO_DONE: u8 = 14;
const CLIENT_KEY_EXCHANGE: u8 = 16;
const FINISHED: u8 = 20;

const CHANGE_CIPHER_SPEC: u8 = 20;
const HANDSHAKE: u8 = 22;
const APPLICATION_DATA: u8 = 23;

fn unexpected(what: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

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
        let key = aead::UnboundKey::new(&aead::AES_128_GCM, key).expect("a key of 16 bytes");
        Self {
            key: aead::LessSafeKey::new(key),
            salt: salt.try_into().expect("a salt of 4 bytes"),
            sequence: 0,
        }
    }

    /// The nonce of a record whose explicit part is `explicit`.
    fn nonce(&self, explicit: &[u8]) -> aead::Nonce {
        let whole = [&self.salt[..], explicit].concat();
        aead::Nonce::try_assume_unique_for_key(&whole).expect("a nonce of 12 bytes")
    }

    /// What the next record of `kind` holding `len` bytes is bound to.
    fn bound_to(&mut self, kind: u8, len: usize) -> aead::Aad<Vec<u8>> {
        let mut bound = self.sequence.to_be_bytes().to_vec();
        bound.extend_from_slice(&[kind, 3, 3]);
        bound.extend_from_slice(&length(len));
        self.sequence += 1;
        aead::Aad::from(bound)
    }

    fn seal(&mut self, kind: u8, body: &[u8]) -> Vec<u8> {
        let explicit = self.sequence.to_be_bytes();
        let bound = self.bound_to(kind, body.len());
        let mut sealed = body.to_vec();
        self.key
            .seal_in_place_append_tag(self.nonce(&explicit), bound, &mut sealed)
            .expect("a record short enough to seal");
        [&explicit[..], &sealed].concat()
    }

    fn open(&mut self, kind: u8, sealed: &[u8]) -> io::Result<Vec<u8>> {
        let least = 8 + aead::AES_128_GCM.tag_len();
        if sealed.len() < least {
            return Err(unexpected("a sealed record with no room for its tag"));
        }
        let (explicit, body) = sealed.split_at(8);
        let bound = self.bound_to(kind, sealed.len() - least);
        let mut body = body.to_vec();
        let opened = self
            .key
            .open_in_place(self.nonce(explicit), bound, &mut body)
            .map_err(|_| unexpected("a record not sealed by the handshake's keys"))?;
        Ok(opened.to_vec())
    }
}

/// A length as two bytes of the wire.
fn length(len: usize) -> [u8; 2] {
    u16::try_from(len)
        .expect("a length of the wire's two bytes")
        .to_be_bytes()
}

/// What the peer reads: the other end's records.
pub struct Reads<R> {
    from: R,
    sealing: Option<Sealing>,
    /// Whether the records are sealed now: the other end said ChangeCipherSpec.
    sealed: bool,
}

impl<R: Read> Reads<R> {
    /// The other end's next record, opened, its kind before its bytes.
    fn record(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let mut header = [0u8; 5];
        self.from.read_exact(&mut header)?;
        let mut body = vec![0; usize::from(u16::from_be_bytes([header[3], header[4]]))];
        self.from.read_exact(&mut body)?;
        let kind = header[0];
        if let Some(sealing) = self.sealing.as_mut().filter(|_| self.sealed) {
            body = sealing.open(kind, &body)?;
        }
        self.sealed |= kind == CHANGE_CIPHER_SPEC;
        Ok((kind, body))
    }

    /// The next bytes the other end says over the session; an error once it ends it.
    pub fn data(&mut self) -> io::Result<Vec<u8>> {
        match self.record()? {
            (APPLICATION_DATA, body) => Ok(body),
            (other, body) => Err(unexpected(format_args!("a record of {other}: {body:x?}"))),
        }
    }
}

/// What the peer writes: its own records.
pub struct Writes<W> {
    to: W,
    sealing: Option<Sealing>,
    /// Whether the records are sealed now: the peer said ChangeCipherSpec.
    sealed: bool,
}

impl<W: Write> Writes<W> {
    fn record(&mut self, kind: u8, body: &[u8]) -> io::Result<()> {
        let sealed = match self.sealing.as_mut().filter(|_| self.sealed) {
            Some(sealing) => sealing.seal(kind, body),
            None => body.to_vec(),
        };
        let header = [&[kind, 3, 3], &length(sealed.len())[..]].concat();
        self.to.write_all(&[header, sealed].concat())
    }

    /// Say `bytes`, at most a record's 16384, over the session.
    pub fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.record(APPLICATION_DATA, bytes)
    }
}

/// Which end of the handshake the peer is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Client,
    Server,
}

/// The peer: its end of a stream and its handshake so far.
pub struct Tls12Peer<R, W> {
    reads: Reads<R>,
    writes: Writes<W>,
    key: Vec<u8>,
    identity: Vec<u8>,
    /// Bytes of the handshake read and not yet taken as a message.
    heard: Vec<u8>,
    /// Every message of the handshake either end sent.
    transcript: Vec<u8>,
    /// The random of the client's hello, the peer's own or the one it was sent.
    pub client_random: [u8; 32],
    /// The random of the server's hello, the peer's own or the one it was sent.
    pub server_random: [u8; 32],
    master: Vec<u8>,
}

impl<R: Read, W: Write> Tls12Peer<R, W> {
    /// A peer of the key `key` named `identity` that reads `from` the other end and writes `to`
    /// it, nothing said yet.
    pub fn new(key: &[u8], identity: &[u8], from: R, to: W) -> Self {
        Self {
            reads: Reads {
                from,
                sealing: None,
                sealed: false,
            },
            writes: Writes {
                to,
                sealing: None,
                sealed: false,
            },
            key: key.to_vec(),
            identity: identity.to_vec(),
            heard: Vec::new(),
            transcript: Vec::new(),
            client_random: [0x5a; 32],
            server_random: [0xa5; 32],
            master: Vec::new(),
        }
    }

    /// The whole handshake as the end that was dialled.
    pub fn accept(&mut self) -> io::Result<()> {
        self.answer_hello()?;
        self.finish_answer()
    }

    /// The whole handshake as the end that dials.
    pub fn connect(&mut self) -> io::Result<()> {
        self.ask()?;
        self.exchange()?;
        self.finished()
    }

    /// As the end that was dialled: take the hello, and answer it on TLS 1.2 and the one suite.
    pub fn answer_hello(&mut self) -> io::Result<()> {
        let hello = self.message(CLIENT_HELLO)?;
        self.client_random = random_of(&hello)?;
        let body = [
            &[3, 3],
            &self.server_random[..],
            &[0, SUITE[0], SUITE[1], 0],
            &EXTENSIONS,
        ]
        .concat();
        self.say(SERVER_HELLO, &body)?;
        self.say(SERVER_HELLO_DONE, &[])
    }

    /// As the end that was dialled: take the key's name and the client's Finished, and send the
    /// peer's own.
    pub fn finish_answer(&mut self) -> io::Result<()> {
        let named = self.message(CLIENT_KEY_EXCHANGE)?;
        if named.get(2..) != Some(&self.identity[..]) {
            return Err(unexpected(format_args!(
                "a key of another name: {named:x?}"
            )));
        }
        self.agree(End::Server);
        self.finished_by(End::Client)?;
        self.finish(End::Server)
    }

    /// As the end that dials: the hello, on TLS 1.2 and the one suite.
    pub fn ask(&mut self) -> io::Result<()> {
        let suites = [0, 2, SUITE[0], SUITE[1], 1, 0];
        let body = [&[3, 3], &self.client_random[..], &[0], &suites, &EXTENSIONS].concat();
        self.say(CLIENT_HELLO, &body)
    }

    /// As the end that dials: take the answer, name the key and send the peer's Finished.
    pub fn exchange(&mut self) -> io::Result<()> {
        let hello = self.message(SERVER_HELLO)?;
        self.server_random = random_of(&hello)?;
        let suite = 35 + usize::from(*hello.get(34).unwrap_or(&0));
        if hello.get(suite..suite + 2) != Some(&SUITE[..]) {
            return Err(unexpected(format_args!("another suite: {hello:x?}")));
        }
        self.message(SERVER_HELLO_DONE)?;
        let named = [&length(self.identity.len())[..], &self.identity].concat();
        self.say(CLIENT_KEY_EXCHANGE, &named)?;
        self.agree(End::Client);
        self.finish(End::Client)
    }

    /// As the end that dials: take the server's Finished.
    pub fn finished(&mut self) -> io::Result<()> {
        self.finished_by(End::Server)
    }

    /// The next bytes the other end says over the session ([`Reads::data`]).
    pub fn read(&mut self) -> io::Result<Vec<u8>> {
        self.reads.data()
    }

    /// Say `bytes` over the session ([`Writes::data`]).
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.writes.data(bytes)
    }

    /// The two directions of a session whose handshake is done, each for a thread of its own.
    pub fn into_halves(self) -> (Reads<R>, Writes<W>) {
        (self.reads, self.writes)
    }

    /// The other end's next message of the handshake, which is of `kind`.
    fn message(&mut self, kind: u8) -> io::Result<Vec<u8>> {
        loop {
            if let Some((&[was, a, b, c], rest)) = self.heard.split_first_chunk::<4>() {
                let len = u32::from_be_bytes([0, a, b, c]) as usize;
                if rest.len() >= len {
                    let whole: Vec<u8> = self.heard.drain(..4 + len).collect();
                    self.transcript.extend_from_slice(&whole);
                    if was != kind {
                        return Err(unexpected(format_args!("message {was}, not {kind}")));
                    }
                    return Ok(whole[4..].to_vec());
                }
            }
            match self.reads.record()? {
                (HANDSHAKE, body) => self.heard.extend_from_slice(&body),
                (CHANGE_CIPHER_SPEC, _) => {}
                (other, body) => {
                    return Err(unexpected(format_args!("a record of {other}: {body:x?}")))
                }
            }
        }
    }

    fn say(&mut self, kind: u8, body: &[u8]) -> io::Result<()> {
        let message = [&[kind, 0], &length(body.len())[..], body].concat();
        self.transcript.extend_from_slice(&message);
        self.writes.record(HANDSHAKE, &message)
    }

    /// Both directions' keys of the pre-shared key and the two randoms (RFC 4279 section 2, RFC
    /// 5246 sections 6.3 and 8.1), the peer being `end`.
    fn agree(&mut self, end: End) {
        let len = length(self.key.len());
        let premaster = [&len[..], &vec![0; self.key.len()], &len, &self.key].concat();
        let randoms = [self.client_random, self.server_random].concat();
        self.master = prf(&premaster, b"master secret", &randoms, 48);
        let randoms = [self.server_random, self.client_random].concat();
        let keys = prf(&self.master, b"key expansion", &randoms, 40);
        let client = Sealing::new(&keys[..16], &keys[32..36]);
        let server = Sealing::new(&keys[16..32], &keys[36..]);
        let (writes, reads) = match end {
            End::Client => (client, server),
            End::Server => (server, client),
        };
        (self.writes.sealing, self.reads.sealing) = (Some(writes), Some(reads));
    }

    /// What the Finished of `end` holds after the messages so far.
    fn verify_data(&self, end: End) -> Vec<u8> {
        let label: &[u8] = match end {
            End::Client => b"client finished",
            End::Server => b"server finished",
        };
        let seen = digest::digest(&digest::SHA256, &self.transcript);
        prf(&self.master, label, seen.as_ref(), 12)
    }

    /// Send the Finished of the peer, which is `end`.
    fn finish(&mut self, end: End) -> io::Result<()> {
        self.writes.record(CHANGE_CIPHER_SPEC, &[1])?;
        self.writes.sealed = true;
        let finished = self.verify_data(end);
        self.say(FINISHED, &finished)
    }

    fn finished_by(&mut self, end: End) -> io::Result<()> {
        let expected = self.verify_data(end);
        if self.message(FINISHED)? != expected {
            return Err(unexpected("a Finished of another handshake"));
        }
        Ok(())
    }
}

/// The random of a hello, client's or server's, on TLS 1.2.
fn random_of(hello: &[u8]) -> io::Result<[u8; 32]> {
    match hello.split_first_chunk::<34>() {
        Some(([3, 3, random @ ..], _)) => Ok(*random),
        _ => Err(unexpected(format_args!("no hello of TLS 1.2: {hello:x?}"))),
    }
}
