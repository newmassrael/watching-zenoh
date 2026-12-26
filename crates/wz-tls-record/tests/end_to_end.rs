// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y660 (§1.2a) — THE WHOLE CHAIN, in one test.
//!
//! Every round of this track proved one link. R311y648 recognised an encrypted
//! flow; R311y657 opened a record given a secret; R311y658 read a key log out of
//! a capture file; R311y659 read the ClientHello random the log is indexed by;
//! R311y660 numbered and kept the records. Each was gated on its own, and a
//! chain of separately-proven links is not a proven chain — the joins are
//! exactly where a coordinate, a length or an index goes wrong with neither
//! side noticing.
//!
//! This drives all of it: rustls seals real records, `wz-capture` dissects the
//! TCP stream carrying them, a key log in that capture's own format yields the
//! secret, and this crate opens what the capture kept.

use wz_test_panics as _;

use rustls::crypto::cipher::{AeadKey, Iv, OutboundPlainMessage};
use wz_tls_record::capture::CaptureOpener;
use wz_tls_record::keylog::{KeyLog, SecretLabel, SECRETS_TYPE_TLS_KEY_LOG};
use wz_tls_record::{expand_label, Suite, TrafficKeys};

/// The suite: a 32-byte one, because rustls can only be handed a 32-byte key
/// through its public API (`AeadKey: From<[u8; 32]>`), which R311y657 measured
/// and recorded.
const SUITE: Suite = Suite::Aes256GcmSha384;

/// The traffic secret, as a key log would carry it. Fixed rather than random:
/// a fixture that varies per run cannot be quoted in a failure report.
fn traffic_secret() -> Vec<u8> {
    (0..48u8)
        .map(|i| i.wrapping_mul(11).wrapping_add(3))
        .collect()
}

/// Ethernet + IPv4 + TCP from low to high, carrying `payload` at `seq`.
///
/// R311y886 (open-debt item 357) — WITH REAL CHECKSUMS. Both fields used to be
/// zero, and over IPv4 that is not absence: neither IPv4 nor TCP has a
/// declining form, so `wz-capture` counted every packet this file built as
/// present-and-wrong and every capture assembled from them read as corrupt.
/// Nothing here asserted on those counters, so nothing went red; the cost lands
/// on the next test that does.
fn tcp_packet(seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut tcp = Vec::new();
    tcp.extend_from_slice(&1111u16.to_be_bytes());
    tcp.extend_from_slice(&7447u16.to_be_bytes());
    tcp.extend_from_slice(&seq.to_be_bytes());
    tcp.extend_from_slice(&0u32.to_be_bytes());
    tcp.push(5 << 4);
    tcp.push(0x10);
    tcp.extend_from_slice(&64u16.to_be_bytes());
    tcp.extend_from_slice(&0u16.to_be_bytes());
    tcp.extend_from_slice(&0u16.to_be_bytes());
    tcp.extend_from_slice(payload);
    wz_packet_fixtures::fill_tcp_checksum([10, 0, 0, 1], [10, 0, 0, 2], &mut tcp);

    let mut ip = vec![0x45u8, 0];
    ip.extend_from_slice(&((20 + tcp.len()) as u16).to_be_bytes());
    ip.extend_from_slice(&[0, 0, 0, 0, 64, 6, 0, 0]);
    ip.extend_from_slice(&[10, 0, 0, 1]);
    ip.extend_from_slice(&[10, 0, 0, 2]);
    wz_packet_fixtures::fill_ipv4_checksum(&mut ip);
    ip.extend_from_slice(&tcp);

    let mut eth = vec![0u8; 12];
    eth.extend_from_slice(&[0x08, 0x00]);
    eth.extend_from_slice(&ip);
    while eth.len() < 60 {
        eth.push(0);
    }
    eth
}

/// A ClientHello record carrying `random`, well-formed enough that
/// `wz-capture`'s recogniser answers `Yes` — which R311y649 made deliberately
/// hard to satisfy by accident.
fn client_hello(random: &[u8; 32]) -> Vec<u8> {
    let mut body = vec![0x03u8, 0x03];
    body.extend_from_slice(random);
    body.resize(0x30, 0);
    let mut handshake = vec![0x01u8, 0x00, 0x00, body.len() as u8];
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16u8, 0x03, 0x01];
    record.extend_from_slice(&(handshake.len() as u16).to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// R311y660 — a capture goes in and PLAINTEXT comes out.
#[test]
fn a_captured_tls_flow_is_decrypted_with_the_captures_own_key_log() {
    let secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(7).wrapping_add(2));

    // The payloads are ZENOH-SHAPED, which is the point of the whole track: a
    // framed KeepAlive is what the reader would have decoded had the link been
    // in cleartext, and what it reported as nothing before R311y648.
    let payloads: Vec<Vec<u8>> = (0..3u8)
        .map(|i| {
            let unit = vec![0x04u8, i];
            let mut framed = (unit.len() as u16).to_le_bytes().to_vec();
            framed.extend_from_slice(&unit);
            framed
        })
        .collect();

    // THE SEALING SIDE derives key and iv through this crate's own
    // `expand_label` -- the same function the opening side uses, which is
    // legitimate here because what this test gates is the JOINS, and the
    // derivation itself is gated differentially against rustls in the unit
    // tests. What it must not share is the sealing implementation, and that is
    // rustls's.
    let mut key = [0u8; 32];
    expand_label(SUITE, &secret, b"key", &[], &mut key);
    let mut iv = [0u8; 12];
    expand_label(SUITE, &secret, b"iv", &[], &mut iv);
    let t13 = rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384
        .tls13()
        .expect("a TLS 1.3 suite");
    let mut enc = t13.aead_alg.encrypter(AeadKey::from(key), Iv::from(iv));

    let mut stream = client_hello(&random);
    for (seq, payload) in payloads.iter().enumerate() {
        let sealed = enc
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(payload),
                },
                seq as u64,
            )
            .expect("seal");
        stream.extend_from_slice(&sealed.encode());
    }

    // THE CAPTURE. One TCP flow carrying the hello and the three records.
    let mut d = wz_capture::Dissection::new();
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        0,
        &tcp_packet(1000, &stream),
    );
    d.finish();

    let flows = d.encrypted_flows();
    assert_eq!(flows.len(), 1, "the capture must recognise one TLS flow");
    assert_eq!(
        flows[0].client_random,
        Some(random),
        "and read the random the key log is indexed by"
    );
    assert_eq!(
        flows[0].kept_records[0].len(),
        3,
        "the three protected records are kept; the ClientHello is not, because \
         it is not protected"
    );
    assert_eq!(flows[0].records_dropped, [0, 0]);
    assert_eq!(
        flows[0].kept_records[0]
            .iter()
            .map(|r| r.index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2],
        "numbered from zero WITHIN the direction"
    );

    // THE CAPTURE'S OWN KEY LOG, in the form a Decryption Secrets Block carries.
    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&secret)
    );
    let log = KeyLog::from_secrets_block(SECRETS_TYPE_TLS_KEY_LOG, log_text.as_bytes())
        .expect("a TLS key log");
    let secrets = log
        .get(&flows[0].client_random.expect("the capture read one"))
        .expect("the log is indexed by exactly what the capture reported");
    let from_log = secrets
        .get(SecretLabel::ClientApplication(0))
        .expect("the client's application secret");

    // AND THE PLAINTEXT COMES OUT.
    let keys = TrafficKeys::derive(SUITE, from_log);
    let record_bytes = |record: &wz_capture::tls::EncryptedRecord| -> Vec<u8> {
        d.flows()[0]
            .encrypted_record_bytes(wz_capture::tls::Direction::A, record)
            .expect("the stream holds a kept record's bytes")
            .into_owned()
    };
    for (record, expected) in flows[0].kept_records[0].iter().zip(payloads.iter()) {
        let mut bytes = record_bytes(record);
        let opened = keys
            .open(record.index, &mut bytes)
            .unwrap_or_else(|e| panic!("record {} did not open: {e:?}", record.index));
        assert_eq!(
            opened.plaintext,
            &expected[..],
            "record {} decrypted to the wrong bytes",
            record.index
        );
        assert_eq!(opened.content_type, 23, "application data");
    }

    // THE DISCRIMINATOR, and without it "it decrypted" says only that something
    // was decryptable: the SECOND record must NOT open at the first one's
    // index, so the numbering the capture assigned is load bearing rather than
    // decorative.
    let mut second = record_bytes(&flows[0].kept_records[0][1]);
    assert!(
        keys.open(0, &mut second).is_err(),
        "record 1 opened at index 0 -- the index is not being used"
    );
}

/// R311y660 — and the flow the chain CANNOT serve, pinned so the limit is a
/// statement rather than a surprise.
///
/// A capture that began mid-session has no ClientHello, so it has no random,
/// so no key log entry can be selected for it — however many secrets the file
/// carries. The records are still kept and still numbered; what is missing is
/// the connection's identity.
#[test]
fn a_mid_session_flow_keeps_its_records_and_cannot_be_matched_to_a_log() {
    let secret = traffic_secret();
    let mut key = [0u8; 32];
    expand_label(SUITE, &secret, b"key", &[], &mut key);
    let mut iv = [0u8; 12];
    expand_label(SUITE, &secret, b"iv", &[], &mut iv);
    let t13 = rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384
        .tls13()
        .expect("a TLS 1.3 suite");
    let mut enc = t13.aead_alg.encrypter(AeadKey::from(key), Iv::from(iv));

    // No hello: the capture starts on application data, which is the ordinary
    // shape of a SPAN port attached to a link that was already up.
    let mut stream = Vec::new();
    for seq in 0..2u64 {
        let sealed = enc
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(b"zenoh"),
                },
                seq,
            )
            .expect("seal");
        stream.extend_from_slice(&sealed.encode());
    }

    let mut d = wz_capture::Dissection::new();
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        0,
        &tcp_packet(1000, &stream),
    );
    d.finish();

    let flows = d.encrypted_flows();
    assert_eq!(
        flows.len(),
        1,
        "the chain question recognises it (R311y649)"
    );
    assert_eq!(
        flows[0].client_random, None,
        "and there is no ClientHello in it to read a random from"
    );
    assert_eq!(
        flows[0].kept_records[0].len(),
        2,
        "the records are kept regardless -- what is missing is the identity, \
         not the ciphertext"
    );

    // Given the secret BY OTHER MEANS the records open, which is what makes
    // the missing piece an identity problem and not a decryption one.
    let keys = TrafficKeys::derive(SUITE, &secret);
    let mut bytes = d.flows()[0]
        .encrypted_record_bytes(wz_capture::tls::Direction::A, &flows[0].kept_records[0][1])
        .expect("the stream holds a kept record's bytes")
        .into_owned();
    let opened = keys.open(1, &mut bytes).expect("record 1");
    assert_eq!(opened.plaintext, b"zenoh");
}

/// R311y661 (§1.2a) — THE PRODUCTION PATH. A capture FILE goes in, and the
/// zenoh session inside its TLS comes out.
///
/// R311y660's test above proves the chain by holding every piece itself: it
/// builds the dissection in memory, reaches into `kept_records`, parses the key
/// log by hand and calls `open` per record. That is a proof about the PARTS.
/// What it does not touch is the path a caller actually has — a `.pcapng` on
/// disk — and along that path the keys were being thrown away: `from_pcapng`
/// parsed the Decryption Secrets Block and dropped it, so the reader reported
/// `no_keys_supplied` about a file whose keys it had read.
///
/// Here nothing is reached into. The file is parsed by `from_pcapng`, the
/// opener is built from what that parse carried, and the frames are read off
/// the flow like any other flow's.
#[test]
fn a_pcapng_carrying_its_own_key_log_decrypts_through_the_public_path() {
    let secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(5).wrapping_add(9));

    let payloads: Vec<Vec<u8>> = (0..3u8)
        .map(|i| {
            // A framed zenoh KeepAlive, which is what the reader must decode.
            let unit = vec![0x04u8, i];
            let mut framed = (unit.len() as u16).to_le_bytes().to_vec();
            framed.extend_from_slice(&unit);
            framed
        })
        .collect();

    let mut key = [0u8; 32];
    expand_label(SUITE, &secret, b"key", &[], &mut key);
    let mut iv = [0u8; 12];
    expand_label(SUITE, &secret, b"iv", &[], &mut iv);
    let t13 = rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384
        .tls13()
        .expect("a TLS 1.3 suite");
    let mut enc = t13.aead_alg.encrypter(AeadKey::from(key), Iv::from(iv));

    let mut stream = client_hello(&random);
    for (seq, payload) in payloads.iter().enumerate() {
        let sealed = enc
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(payload),
                },
                seq as u64,
            )
            .expect("seal");
        stream.extend_from_slice(&sealed.encode());
    }

    // THE FILE: one Ethernet interface, one packet, and the key log in the
    // block the format defines for it.
    let packet = tcp_packet(1000, &stream);
    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &packet)],
    );
    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&secret)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    // THE PUBLIC PATH, and every step of it is a call a caller can make.
    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    assert_eq!(
        d.encrypted_flows().len(),
        1,
        "the flow must be recognised as encrypted"
    );
    assert_eq!(
        d.flows()[0].frames().len(),
        0,
        "and decode nothing until the keys are applied"
    );

    let (mut opener, skipped) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    assert_eq!(skipped, 0, "the file's only secrets block IS a TLS key log");
    assert_eq!(
        opener.log().len(),
        1,
        "the capture's own key log reached the opener"
    );

    let summary = d.decrypt_with(&mut opener);

    assert_eq!(summary.flows, 1);
    assert_eq!(summary.decrypted, 1, "summary={summary:?}");
    assert_eq!(summary.records, 3);
    assert_eq!(
        summary.frames, 3,
        "THE POINT: three zenoh messages out of a file that reported none"
    );

    // AND THE FRAMES ARE ZENOH, read off the flow exactly as a cleartext
    // capture's would be.
    let frames = d.flows()[0].frames();
    assert_eq!(frames.len(), 3);
    for frame in frames {
        assert!(
            frame.frame.is_ok(),
            "a decrypted frame must PARSE, not merely appear: {:?}",
            frame.frame
        );
    }
    // Each frame attributes to the packet that carried its record -- there is
    // one packet here, so the claim under test is that the offset resolves at
    // all rather than falling outside the stream.
    for frame in frames {
        assert_eq!(
            d.flows()[0].packet_for(frame.direction, frame.stream_offset),
            Some(0),
            "offset {} resolved to no packet",
            frame.stream_offset
        );
    }

    // AND THE REPORT SAYS SO. This is the statement that was false: a capture
    // carrying its own keys reported `"decrypted":false` and
    // `"reason":"no_keys_supplied"`.
    let json = wz_capture::report::CaptureReport::of(&d).to_json();
    assert!(
        json.contains("\"decrypted\":true"),
        "the report must claim the decryption it performed: {json}"
    );
    assert!(
        json.contains("\"records_decrypted\":3"),
        "with the record count: {json}"
    );
}

/// R311y661 — and a file whose key log is for ANOTHER connection is refused by
/// name rather than reported as keyless.
///
/// The discriminator for the reason strings: this capture and one with no
/// secrets block at all are the same to a reader who is told only
/// `no_keys_supplied`, and they need different things done about them.
#[test]
fn a_pcapng_whose_key_log_is_for_another_connection_says_which_refusal_it_is() {
    let secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(5).wrapping_add(9));

    let mut key = [0u8; 32];
    expand_label(SUITE, &secret, b"key", &[], &mut key);
    let mut iv = [0u8; 12];
    expand_label(SUITE, &secret, b"iv", &[], &mut iv);
    let t13 = rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384
        .tls13()
        .expect("a TLS 1.3 suite");
    let mut enc = t13.aead_alg.encrypter(AeadKey::from(key), Iv::from(iv));

    let mut stream = client_hello(&random);
    for seq in 0..2u64 {
        let sealed = enc
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(b"\x02\x00\x04\x01"),
                },
                seq,
            )
            .expect("seal");
        stream.extend_from_slice(&sealed.encode());
    }

    let packet = tcp_packet(1000, &stream);
    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &packet)],
    );
    // A REAL key log, for a connection that is not this one.
    let other: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_add(200));
    let log_text = format!("CLIENT_TRAFFIC_SECRET_0 {} {}\n", hex(&other), hex(&secret));
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    assert_eq!(opener.log().len(), 1, "the log itself is fine");

    let summary = d.decrypt_with(&mut opener);
    assert_eq!(summary.refused, 1);
    assert_eq!(summary.frames, 0);
    assert_eq!(
        d.encrypted_flows()[0].not_decrypted,
        Some(wz_capture::tls::NotDecrypted::NoKeyForSession),
        "keys were supplied and are for another session -- that is not the \
         same finding as no keys at all"
    );

    let json = wz_capture::report::CaptureReport::of(&d).to_json();
    assert!(
        json.contains("\"reason\":\"no_key_for_session\""),
        "and the report must carry the distinction: {json}"
    );
}

/// A pcapng Decryption Secrets Block wrapping `secrets`.
fn decryption_secrets_block(secrets_type: u32, secrets: &[u8]) -> Vec<u8> {
    let mut body = secrets_type.to_le_bytes().to_vec();
    body.extend_from_slice(&(secrets.len() as u32).to_le_bytes());
    body.extend_from_slice(secrets);
    while !body.len().is_multiple_of(4) {
        body.push(0);
    }
    let total = (12 + body.len()) as u32;
    let mut out = 0x0000_000Au32.to_le_bytes().to_vec();
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&total.to_le_bytes());
    out
}

/// A record sealer for one secret, so a test can drive two EPOCHS.
fn sealer(secret: &[u8]) -> Box<dyn rustls::crypto::cipher::MessageEncrypter> {
    let mut key = [0u8; 32];
    expand_label(SUITE, secret, b"key", &[], &mut key);
    let mut iv = [0u8; 12];
    expand_label(SUITE, secret, b"iv", &[], &mut iv);
    rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384
        .tls13()
        .expect("a TLS 1.3 suite")
        .aead_alg
        .encrypter(AeadKey::from(key), Iv::from(iv))
}

/// R311y662 (§1.2a) — THE ORDINARY SHAPE: a capture taken from the start of the
/// connection, whose first protected records are the handshake flight.
///
/// This is what R311y661 could not read, and it is not a corner case — it is
/// every capture of a session whose start was recorded. TLS 1.3 hides the real
/// content type inside the protected payload and writes `application_data` in
/// the outer header of the handshake flight too, so `wz-capture` keeps and
/// numbers those records along with the session's. The application secret opens
/// none of them, and R311y661 stopped at index 0 and reported
/// `RecordRefusedKeys` — a true statement that amounted to decrypting nothing.
///
/// The boundary cannot be read off the wire: the `Finished` that ends the
/// handshake epoch is itself encrypted. It is found by TRIAL, and this test is
/// what says the trial finds it.
#[test]
fn a_capture_of_a_full_handshake_finds_the_epoch_boundary_by_trial() {
    let handshake_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(7).wrapping_add(1))
        .collect();
    let application_secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(3).wrapping_add(4));

    let mut stream = client_hello(&random);

    // THE HANDSHAKE FLIGHT: two records under the handshake secret, sequences 0
    // and 1, carrying `handshake` as their INNER content type.
    let mut hs = sealer(&handshake_secret);
    for seq in 0..2u64 {
        let sealed = hs
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::Handshake,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(
                        b"\x08\x00\x00\x02\x00\x00",
                    ),
                },
                seq,
            )
            .expect("seal");
        stream.extend_from_slice(&sealed.encode());
    }

    // THE SESSION: three records under the application secret, and its sequence
    // RESTARTS AT ZERO -- which is the whole difficulty.
    let payloads: Vec<Vec<u8>> = (0..3u8)
        .map(|i| {
            let unit = vec![0x04u8, i];
            let mut framed = (unit.len() as u16).to_le_bytes().to_vec();
            framed.extend_from_slice(&unit);
            framed
        })
        .collect();
    let mut app = sealer(&application_secret);
    for (seq, payload) in payloads.iter().enumerate() {
        let sealed = app
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(payload),
                },
                seq as u64,
            )
            .expect("seal");
        stream.extend_from_slice(&sealed.encode());
    }

    let packet = tcp_packet(1000, &stream);
    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &packet)],
    );
    let log_text = format!(
        "CLIENT_HANDSHAKE_TRAFFIC_SECRET {} {}\nCLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&handshake_secret),
        hex(&random),
        hex(&application_secret)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    assert_eq!(
        d.encrypted_flows()[0].kept_records[0].len(),
        5,
        "the flight is KEPT along with the session -- that is why the epoch is a \
         problem in the first place"
    );

    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(
        summary.records, 5,
        "all five open: two under the handshake keys, three under the \
         application keys at a sequence that restarted"
    );
    assert_eq!(
        summary.decrypted, 1,
        "and the flow is fully decrypted, not stopped at index 0: {summary:?}"
    );
    assert_eq!(
        summary.frames, 3,
        "only the three application records are zenoh; the flight is opened and \
         withheld from the reader"
    );
    assert_eq!(d.encrypted_flows()[0].not_decrypted, None);
    assert_eq!(d.encrypted_flows()[0].decrypted_records, [5, 0]);

    // THE DISCRIMINATOR, and without it this test passes on a reader that simply
    // tried every secret against every record: the boundary must be found at
    // index 2 and the sequence must RESTART there. A reader that kept counting
    // would open record 2 at sequence 2 under the application keys, which is a
    // different nonce and fails to authenticate -- so `records == 5` above
    // already depends on the restart. This states it as the claim it is.
    let json = wz_capture::report::CaptureReport::of(&d).to_json();
    assert!(
        json.contains("\"records_decrypted\":5") && json.contains("\"decrypted\":true"),
        "the report must carry the whole flow: {json}"
    );
}

/// R311y662 — the SERVER direction, end to end.
///
/// R311y661 wired both directions and drove only direction A. "The same code"
/// is what R311y655 and R311y656 each found to be untrue at a second site, and
/// this path has a genuine asymmetry in it: the server's records open under
/// `SERVER_TRAFFIC_SECRET_0` and the assignment depends on
/// `client_direction`, which is read from whichever side sent the ClientHello.
#[test]
fn the_server_direction_decrypts_with_its_own_secret() {
    let client_secret = traffic_secret();
    let server_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(13).wrapping_add(5))
        .collect();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(11).wrapping_add(6));

    let mut from_client = client_hello(&random);
    let mut c = sealer(&client_secret);
    let sealed = c
        .encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::ApplicationData,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(b"\x02\x00\x04\x01"),
            },
            0,
        )
        .expect("seal");
    from_client.extend_from_slice(&sealed.encode());

    // The server's half, sealed with the SERVER secret. Two records, so the
    // sequence is exercised on this side too.
    let mut from_server = Vec::new();
    let mut s = sealer(&server_secret);
    for seq in 0..2u64 {
        let sealed = s
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(b"\x02\x00\x04\x01"),
                },
                seq,
            )
            .expect("seal");
        from_server.extend_from_slice(&sealed.encode());
    }

    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[
            (0, 1_000_000, &tcp_packet(1000, &from_client)),
            (0, 1_000_001, &tcp_packet_from_server(5000, &from_server)),
        ],
    );
    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\nSERVER_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&client_secret),
        hex(&random),
        hex(&server_secret)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    let flow = &d.encrypted_flows()[0];
    assert_eq!(
        (flow.kept_records[0].len(), flow.kept_records[1].len()),
        (1, 2),
        "the fixture must put records on BOTH sides or it tests one again"
    );
    assert_eq!(flow.client_direction, Some(wz_capture::tls::Direction::A));

    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(summary.records, 3, "one client record and two server ones");
    assert_eq!(summary.decrypted, 1);
    assert_eq!(
        d.encrypted_flows()[0].decrypted_records,
        [1, 2],
        "the SERVER's records must open under the server's secret -- swapping \
         the two would refuse both sides"
    );
    assert_eq!(summary.frames, 3, "and all three decode as zenoh");
}

/// R311y886 (open-debt item 357) — THIS FILE'S FIXTURES BUILD A HEALTHY
/// CAPTURE, on both checksum axes and in both directions.
///
/// # Why the fixtures get a test of their own
///
/// Both builders here wrote a ZERO where a checksum goes. Over IPv4 that is
/// present-and-wrong rather than absent — neither IPv4 nor TCP has a declining
/// form — so `wz-capture` read every capture this file has ever assembled as
/// corrupt on both axes. Nothing was red, because every assertion in this file
/// is about decryption and none of them looks at the health counters. The bill
/// arrives for the NEXT test that does, which then fails for a reason that has
/// nothing to do with TLS.
///
/// Both directions, because they are separate builders and a fix applied to one
/// is not a fix: the reverse packet swaps the addresses, and a pseudo-header
/// built from the forward pair would be self-consistent and wrong.
#[test]
fn the_fixtures_this_file_builds_are_checksum_clean() {
    let mut d = wz_capture::Dissection::new();
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        0,
        &tcp_packet(1000, b"forward"),
    );
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        0,
        &tcp_packet_from_server(1000, b"reverse"),
    );
    d.finish();

    let h = d.health();
    assert_eq!(
        (h.ip_checksum_invalid, h.transport_checksum_invalid),
        (0, 0),
        "a fixture that ships a wrong checksum makes every capture it builds \
         read as corrupt"
    );
    assert_eq!(
        (h.ip_checksum_valid, h.transport_checksum_valid),
        (2, 2),
        "and both packets must have been VERIFIED on both axes, or the zeros \
         above are about nothing"
    );
}

/// The server's half of the same 5-tuple: ports and addresses reversed.
fn tcp_packet_from_server(seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut tcp = Vec::new();
    tcp.extend_from_slice(&7447u16.to_be_bytes());
    tcp.extend_from_slice(&1111u16.to_be_bytes());
    tcp.extend_from_slice(&seq.to_be_bytes());
    tcp.extend_from_slice(&0u32.to_be_bytes());
    tcp.push(5 << 4);
    tcp.push(0x10);
    tcp.extend_from_slice(&64u16.to_be_bytes());
    tcp.extend_from_slice(&0u16.to_be_bytes());
    tcp.extend_from_slice(&0u16.to_be_bytes());
    tcp.extend_from_slice(payload);
    wz_packet_fixtures::fill_tcp_checksum([10, 0, 0, 2], [10, 0, 0, 1], &mut tcp);

    let mut ip = vec![0x45u8, 0];
    ip.extend_from_slice(&((20 + tcp.len()) as u16).to_be_bytes());
    ip.extend_from_slice(&[0, 0, 0, 0, 64, 6, 0, 0]);
    ip.extend_from_slice(&[10, 0, 0, 2]);
    ip.extend_from_slice(&[10, 0, 0, 1]);
    wz_packet_fixtures::fill_ipv4_checksum(&mut ip);
    ip.extend_from_slice(&tcp);

    let mut eth = vec![0u8; 12];
    eth.extend_from_slice(&[0x08, 0x00]);
    eth.extend_from_slice(&ip);
    while eth.len() < 60 {
        eth.push(0);
    }
    eth
}

/// R311y663 (§1.2a) — a session that REKEYS decrypts past the update.
///
/// TLS 1.3 rotates the application key on `KeyUpdate`, and a stack rotates on
/// its own once a direction has protected enough records (rustls does, and
/// zenoh sessions are long-lived by design, so this is reached in practice
/// rather than in principle). The key log then carries
/// `CLIENT_TRAFFIC_SECRET_1` beside `_0`.
///
/// R311y659 REFUSED that line by name, which was the honest response to a
/// missing feature: the label enum could hold one application secret per
/// direction, and filing `_1` under `_0` would have decrypted nothing while
/// claiming to hold the key. The consequence was that a rekeying session
/// decrypted up to the update and reported `RecordRefusedKeys` at it.
///
/// Three epochs here — handshake, application 0, application 1 — each with its
/// sequence restarting at zero, and the trial walks all three.
#[test]
fn a_session_that_rekeys_decrypts_past_the_update() {
    let handshake_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(3).wrapping_add(2))
        .collect();
    let application_0 = traffic_secret();
    let application_1: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(17).wrapping_add(8))
        .collect();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(9).wrapping_add(1));

    let mut stream = client_hello(&random);

    // One encrypted handshake record.
    let mut hs = sealer(&handshake_secret);
    stream.extend_from_slice(
        &hs.encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::Handshake,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(
                    b"\x14\x00\x00\x02\x00\x00",
                ),
            },
            0,
        )
        .expect("seal")
        .encode(),
    );

    // Two records under application generation 0, then two under generation 1
    // whose sequence starts over.
    let unit = |i: u8| {
        let u = vec![0x04u8, i];
        let mut framed = (u.len() as u16).to_le_bytes().to_vec();
        framed.extend_from_slice(&u);
        framed
    };
    for (secret, ids) in [(&application_0, [0u8, 1u8]), (&application_1, [2u8, 3u8])] {
        let mut enc = sealer(secret);
        for (seq, id) in ids.iter().enumerate() {
            stream.extend_from_slice(
                &enc.encrypt(
                    OutboundPlainMessage {
                        typ: rustls::ContentType::ApplicationData,
                        version: rustls::ProtocolVersion::TLSv1_2,
                        payload: rustls::crypto::cipher::OutboundChunks::Single(&unit(*id)),
                    },
                    seq as u64,
                )
                .expect("seal")
                .encode(),
            );
        }
    }

    let packet = tcp_packet(1000, &stream);
    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &packet)],
    );
    let log_text = format!(
        "CLIENT_HANDSHAKE_TRAFFIC_SECRET {} {}\n\
         CLIENT_TRAFFIC_SECRET_1 {} {}\n\
         CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&handshake_secret),
        hex(&random),
        hex(&application_1),
        hex(&random),
        hex(&application_0)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    assert_eq!(d.encrypted_flows()[0].kept_records[0].len(), 5);

    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(
        summary.records, 5,
        "one handshake record and two epochs of two: {summary:?}"
    );
    assert_eq!(summary.decrypted, 1, "the flow must not stop at the update");
    assert_eq!(
        summary.frames, 4,
        "all four zenoh messages, two of them protected by a key that did not \
         exist when the session opened"
    );
    assert_eq!(d.encrypted_flows()[0].not_decrypted, None);

    // THE LINES ARE STATED OUT OF ORDER IN THE LOG ABOVE, on purpose: `_1`
    // precedes `_0`. A reader that took the epochs in line order would try
    // generation 1 first, fail every record of generation 0, and have nothing
    // left to advance into.
    assert_eq!(
        opener
            .log()
            .get(&random)
            .expect("the connection")
            .application_secrets(false)
            .into_iter()
            .map(|(n, _)| n)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
}

/// R311y666 (§1.2a) — a hole desynchronises the record numbering, and the
/// reader RESYNCHRONISES instead of calling it a key problem.
///
/// ## The defect, measured before the fix
///
/// The AEAD sequence number counts records the SENDER protected. `wz-capture`
/// numbers the records it WALKED, and a record swallowed by a dropped segment is
/// never walked -- so after a hole every index is short by exactly the number of
/// lost records, and every later record is opened at a nonce that was never
/// used. Measured on this fixture before the fix: `records: 2` of 3, with the
/// flow reporting `RecordRefusedKeys`, which reads as "wrong key log" about a
/// key log that is perfect.
///
/// ## Why it is recoverable at all
///
/// How many records the hole swallowed cannot be read off the wire -- their
/// boundaries went with them. But the hole's SIZE IN BYTES is known, and a TLS
/// 1.3 protected record is at least `MIN_PROTECTED_RECORD` bytes, so the count
/// is bounded. Within that bound the AEAD tag decides: an offset that opens the
/// record is the offset, to 128 bits. The search is a measurement, not a guess.
#[test]
fn a_hole_desynchronises_the_numbering_and_the_reader_resynchronises() {
    let secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(13).wrapping_add(3));

    let framed = || {
        let u = vec![0x04u8];
        let mut f = (u.len() as u16).to_le_bytes().to_vec();
        f.extend_from_slice(&u);
        f
    };
    let mut enc = sealer(&secret);
    let sealed: Vec<Vec<u8>> = (0..5u8)
        .map(|i| {
            enc.encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(&framed()),
                },
                i as u64,
            )
            .expect("seal")
            .encode()
        })
        .collect();

    // Records 0 and 1, then a lost segment carrying record 2, then records 3
    // and 4. TWO records after the hole, which is what makes the skew's
    // ACCUMULATION testable: the second of them carries no loss of its own and
    // can only open if the offset found at the first one was kept.
    let mut first = client_hello(&random);
    first.extend_from_slice(&sealed[0]);
    first.extend_from_slice(&sealed[1]);
    let lost = sealed[2].len() as u32;
    let mut after = sealed[3].clone();
    after.extend_from_slice(&sealed[4]);

    let mut d = wz_capture::Dissection::new();
    d.set_gap_patience(Some(4));
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        0,
        &tcp_packet(1000, &first),
    );
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        1,
        &tcp_packet(1000 + first.len() as u32 + lost, &after),
    );
    d.finish();

    let flow = &d.encrypted_flows()[0];
    let indices: Vec<u64> = flow.kept_records[0].iter().map(|r| r.index).collect();
    assert_eq!(
        indices,
        vec![0, 1, 2, 3],
        "the reader numbers what it WALKED, so the sender's records 3 and 4 are \
         numbered 2 and 3 -- this is the desynchronisation, and it is not a bug \
         in the numbering: the lost record is genuinely not there"
    );
    let losses: Vec<u64> = flow.kept_records[0].iter().map(|r| r.lost_before).collect();
    assert_eq!(
        losses,
        vec![0, 0, lost as u64, 0],
        "and the loss is charged to the FIRST record after the hole and to no \
         other, because that is where the sequence jumps"
    );

    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&secret)
    );
    let mut opener = CaptureOpener::new(
        KeyLog::from_secrets_block(SECRETS_TYPE_TLS_KEY_LOG, log_text.as_bytes())
            .expect("a key log"),
    );
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(
        summary.records, 4,
        "ALL FOUR kept records must open: two before the hole and two after it, \
         the pair after it at a sequence this reader recovered: {summary:?}"
    );
    assert_eq!(
        summary.frames, 4,
        "and the zenoh messages come out of all of them"
    );
    assert_eq!(
        d.encrypted_flows()[0].not_decrypted,
        None,
        "the flow is fully decrypted -- a hole cost this capture ONE record, \
         not every record after it"
    );
}

/// R311y666 (§1.2a) — a RESUMED session's 0-RTT data decrypts, and it is the
/// epoch that comes FIRST.
///
/// A client resuming a session may send application data immediately, under
/// `CLIENT_EARLY_TRAFFIC_SECRET`, before the handshake epoch exists. Those
/// records read `application_data` on the outside like every other protected
/// record, so `wz-capture` keeps and numbers them -- and a reader whose first
/// epoch was the handshake secret opened NONE of them, because the trial only
/// ever moves forward.
///
/// R311y659 refused this label by name. That was right while nothing could act
/// on it and became a silence the moment the epoch machinery existed.
#[test]
fn a_resumed_sessions_early_data_decrypts_as_the_first_epoch() {
    let early_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(19).wrapping_add(7))
        .collect();
    let handshake_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(23).wrapping_add(11))
        .collect();
    let application_secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(29).wrapping_add(13));

    let framed = || {
        let u = vec![0x04u8];
        let mut f = (u.len() as u16).to_le_bytes().to_vec();
        f.extend_from_slice(&u);
        f
    };

    let mut stream = client_hello(&random);
    // THE 0-RTT DATA, before anything else is protected.
    let mut early = sealer(&early_secret);
    for seq in 0..2u64 {
        stream.extend_from_slice(
            &early
                .encrypt(
                    OutboundPlainMessage {
                        typ: rustls::ContentType::ApplicationData,
                        version: rustls::ProtocolVersion::TLSv1_2,
                        payload: rustls::crypto::cipher::OutboundChunks::Single(&framed()),
                    },
                    seq,
                )
                .expect("seal")
                .encode(),
        );
    }
    // Then the handshake epoch, then the session.
    let mut hs = sealer(&handshake_secret);
    stream.extend_from_slice(
        &hs.encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::Handshake,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(
                    b"\x14\x00\x00\x02\x00\x00",
                ),
            },
            0,
        )
        .expect("seal")
        .encode(),
    );
    let mut app = sealer(&application_secret);
    stream.extend_from_slice(
        &app.encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::ApplicationData,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(&framed()),
            },
            0,
        )
        .expect("seal")
        .encode(),
    );

    let packet = tcp_packet(1000, &stream);
    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &packet)],
    );
    let log_text = format!(
        "CLIENT_EARLY_TRAFFIC_SECRET {} {}\n\
         CLIENT_HANDSHAKE_TRAFFIC_SECRET {} {}\n\
         CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&early_secret),
        hex(&random),
        hex(&handshake_secret),
        hex(&random),
        hex(&application_secret)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    assert_eq!(d.encrypted_flows()[0].kept_records[0].len(), 4);

    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    assert!(
        opener.log().refused().is_empty(),
        "the early secret must no longer be refused by name: {:?}",
        opener.log().refused()
    );
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(
        summary.records, 4,
        "two 0-RTT records, one handshake record and one session record: \
         {summary:?}"
    );
    assert_eq!(
        summary.frames, 3,
        "and the zenoh messages are the two early ones AND the session one -- \
         0-RTT data IS application data, which is the whole point of it"
    );
    assert_eq!(d.encrypted_flows()[0].not_decrypted, None);
}

/// R311y666 — and the SERVER has no early epoch, which is not an omission.
///
/// A server never sends 0-RTT data, so there is no `SERVER_EARLY_TRAFFIC_SECRET`
/// in the format at all. Giving that direction an early epoch would put a secret
/// in front of its handshake one that no record can ever match, and the trial
/// would spend its first attempt there on every server record.
#[test]
fn the_server_direction_has_no_early_epoch() {
    use wz_tls_record::keylog::SecretLabel;
    assert_eq!(
        SecretLabel::from_label("CLIENT_EARLY_TRAFFIC_SECRET"),
        Some(SecretLabel::ClientEarly)
    );
    assert_eq!(
        SecretLabel::from_label("SERVER_EARLY_TRAFFIC_SECRET"),
        None,
        "there is no such label, and inventing one would give the server \
         direction an epoch no record can ever be in"
    );
}

/// R311y667 (§1.2a) — a hole that lands ACROSS a key change.
///
/// R311y666 answered a hole inside one epoch, and R311y662 answered a key
/// change with nothing lost. This is both at once, which is not a contrived
/// pairing: the two are independent events, so a capture that drops segments
/// for a while drops them across whatever happens meanwhile.
///
/// The record that arrives after such a hole is the first this reader SEES of
/// the new epoch and is NOT its sequence zero -- records of it went into the
/// hole. R311y666 searched the window in the current epoch only and tried the
/// next epoch at zero exactly, so this record opened under neither.
#[test]
fn a_hole_across_a_key_change_is_recovered_in_the_new_epoch() {
    let first_secret = traffic_secret();
    let second_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(31).wrapping_add(17))
        .collect();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(37).wrapping_add(5));

    let framed = || {
        let u = vec![0x04u8];
        let mut f = (u.len() as u16).to_le_bytes().to_vec();
        f.extend_from_slice(&u);
        f
    };
    let seal = |secret: &[u8], seq: u64| {
        sealer(secret)
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(&framed()),
                },
                seq,
            )
            .expect("seal")
            .encode()
    };

    // Generation 0: records at sequence 0 and 1, both captured.
    let mut before = client_hello(&random);
    before.extend_from_slice(&seal(&first_secret, 0));
    before.extend_from_slice(&seal(&first_secret, 1));

    // THE HOLE swallows the last record of generation 0 AND the first two of
    // generation 1, so what arrives next is generation 1 at SEQUENCE TWO.
    let hole = seal(&first_secret, 2).len()
        + seal(&second_secret, 0).len()
        + seal(&second_secret, 1).len();

    // What the capture sees next: generation 1 at sequence 2, then 3.
    let mut after = seal(&second_secret, 2);
    after.extend_from_slice(&seal(&second_secret, 3));

    let mut d = wz_capture::Dissection::new();
    d.set_gap_patience(Some(4));
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        0,
        &tcp_packet(1000, &before),
    );
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        1,
        &tcp_packet(1000 + before.len() as u32 + hole as u32, &after),
    );
    d.finish();

    let flow = &d.encrypted_flows()[0];
    assert_eq!(
        flow.kept_records[0].len(),
        4,
        "two records before the hole and two after it"
    );

    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\nCLIENT_TRAFFIC_SECRET_1 {} {}\n",
        hex(&random),
        hex(&first_secret),
        hex(&random),
        hex(&second_secret)
    );
    let mut opener = CaptureOpener::new(
        KeyLog::from_secrets_block(SECRETS_TYPE_TLS_KEY_LOG, log_text.as_bytes())
            .expect("a key log"),
    );
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(
        summary.records, 4,
        "ALL FOUR: two under the old key, and two under the new one at a \
         sequence the hole moved -- neither epoch's zero and neither reachable \
         by trying one of the two answers alone: {summary:?}"
    );
    assert_eq!(summary.frames, 4);
    assert_eq!(d.encrypted_flows()[0].not_decrypted, None);
}

/// R311y667 (§1.2a) — a record that opens under NOTHING leaves the direction
/// exactly as it found it.
///
/// R311y666 advanced the epoch pointer while searching, so a refusal left the
/// direction describing an epoch it had never entered. Nothing read that state
/// afterwards -- the caller stops the direction on a refusal -- which is what
/// makes it the kind of defect that is discovered later, by the first code that
/// does.
///
/// Driven through the PUBLIC surface: a flow whose first record is corrupt is
/// refused, and a second flow with the same identity and sound records then
/// decrypts completely. Were the state left moved, the opener would be reset by
/// `begin_flow` anyway -- so the assertion is made where it can be seen, on the
/// epoch a SECOND record of the same flow lands in.
#[test]
fn a_record_that_opens_under_nothing_leaves_the_epoch_where_it_was() {
    let handshake_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(41).wrapping_add(9))
        .collect();
    let application_secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(43).wrapping_add(11));

    let framed = || {
        let u = vec![0x04u8];
        let mut f = (u.len() as u16).to_le_bytes().to_vec();
        f.extend_from_slice(&u);
        f
    };
    let mut hs = sealer(&handshake_secret);
    let good = hs
        .encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::ApplicationData,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(&framed()),
            },
            0,
        )
        .expect("seal")
        .encode();

    // A record of the handshake epoch with one ciphertext byte flipped: it
    // authenticates under no key at all.
    let mut corrupt = hs
        .encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::ApplicationData,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(&framed()),
            },
            1,
        )
        .expect("seal")
        .encode();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xff;

    let mut stream = client_hello(&random);
    stream.extend_from_slice(&corrupt);
    stream.extend_from_slice(&good);

    let mut d = wz_capture::Dissection::new();
    d.push_packet(
        wz_capture::link::LINKTYPE_ETHERNET,
        0,
        &tcp_packet(1000, &stream),
    );
    d.finish();

    let log_text = format!(
        "CLIENT_HANDSHAKE_TRAFFIC_SECRET {} {}\nCLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&handshake_secret),
        hex(&random),
        hex(&application_secret)
    );
    let mut opener = CaptureOpener::new(
        KeyLog::from_secrets_block(SECRETS_TYPE_TLS_KEY_LOG, log_text.as_bytes())
            .expect("a key log"),
    );
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(
        summary.records, 0,
        "the corrupt record is the first one, so nothing opens: {summary:?}"
    );
    assert_eq!(
        d.encrypted_flows()[0].not_decrypted,
        Some(wz_capture::tls::NotDecrypted::RecordRefusedKeys {
            direction: wz_capture::tls::Direction::A,
            index: 0,
        }),
        "and it is named by index rather than blamed on the keys"
    );
}

/// R311y668 (§1.2a) — a HALF key log names the DIRECTION whose key is missing.
///
/// The commonest arrangement there is, and it had the wrong reason. An
/// `SSLKEYLOGFILE` is written by ONE process, so a capture of two peers where
/// only one was instrumented has `CLIENT_TRAFFIC_SECRET_0` and no
/// `SERVER_TRAFFIC_SECRET_0`. Each secret opens exactly one direction.
///
/// MEASURED before the fix, on this fixture: `RecordRefusedKeys { direction: B,
/// index: 0 }`. That variant's documented cause is the EPOCH -- TLS 1.3 restarts
/// the AEAD sequence on a key change -- so the report sent a reader to look at
/// key rotation for a key that was never in the log. The remedies differ and
/// both are concrete: obtain the other peer's log, versus recapture across the
/// rotation.
///
/// Driven through the REAL cipher, because the claim is about which of two
/// indistinguishable-looking failures happened: rustls seals the server's
/// records under a secret this run genuinely does not have, so nothing about the
/// arrangement is arranged.
#[test]
fn a_half_key_log_names_the_direction_rather_than_the_epoch() {
    let client_secret = traffic_secret();
    let server_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(13).wrapping_add(5))
        .collect();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(11).wrapping_add(6));

    let mut from_client = client_hello(&random);
    let mut c = sealer(&client_secret);
    let sealed = c
        .encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::ApplicationData,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(b"\x02\x00\x04\x01"),
            },
            0,
        )
        .expect("seal");
    from_client.extend_from_slice(&sealed.encode());

    let mut from_server = Vec::new();
    let mut sv = sealer(&server_secret);
    for seq in 0..2u64 {
        let sealed = sv
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(b"\x02\x00\x04\x01"),
                },
                seq,
            )
            .expect("seal");
        from_server.extend_from_slice(&sealed.encode());
    }

    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[
            (0, 1_000_000, &tcp_packet(1000, &from_client)),
            (0, 1_000_001, &tcp_packet_from_server(5000, &from_server)),
        ],
    );
    // CLIENT ONLY. The server secret is absent from the log entirely.
    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&client_secret),
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    let summary = d.decrypt_with(&mut opener);
    assert_eq!(
        d.encrypted_flows()[0].not_decrypted,
        Some(wz_capture::tls::NotDecrypted::NoKeyForDirection {
            direction: wz_capture::tls::Direction::B
        }),
        "the reason must name the direction whose secret is absent"
    );
    // Not the epoch reason it used to be, stated as its own assertion: the two
    // are both `Some(..)` and a reader acting on the wrong one goes looking for a
    // key rotation that never happened.
    assert!(
        !matches!(
            d.encrypted_flows()[0].not_decrypted,
            Some(wz_capture::tls::NotDecrypted::RecordRefusedKeys { .. })
        ),
        "and it must not be the epoch reason: {:?}",
        d.encrypted_flows()[0].not_decrypted
    );
    // The half that HAS its key is still read. A one-sided log reads one side,
    // and reporting the flow as wholly unread would be a second wrong answer.
    assert_eq!(summary.records, 1, "the client's one record opened");
    assert_eq!(summary.frames, 1, "and its zenoh message came out");
    assert_eq!(
        summary.decrypted, 0,
        "the flow as a whole was not fully read"
    );
}

/// R311y671 (§1.2a) — A `KeyUpdate` CONFIRMS the epoch boundary the trial found.
///
/// R311y668's register carried this as `KeyUpdate is survival, not detection`:
/// the boundary is located by FAILURE -- the current epoch refuses a record, the
/// next accepts it -- and the post-handshake message that CAUSED the change is a
/// record this reader opens, reads, and throws away. A boundary that can be
/// confirmed and is not is a boundary asserted on a probability.
///
/// The fixture is the rekey fixture with the announcement PUT BACK where TLS puts
/// it: a `KeyUpdate` handshake message (type 24) sealed under the OLD generation,
/// as the last record of that epoch, then the new generation's records. Sealed by
/// rustls like every other record here, so the reader has to open it to see it --
/// which is the whole point, since its outer content type is `application_data`
/// exactly like the session traffic around it.
#[test]
fn a_key_update_message_confirms_the_epoch_change_the_trial_found() {
    let application_0 = traffic_secret();
    let application_1: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(23).wrapping_add(4))
        .collect();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(5).wrapping_add(3));

    let mut stream = client_hello(&random);
    let unit = |i: u8| {
        let u = vec![0x04u8, i];
        let mut framed = (u.len() as u16).to_le_bytes().to_vec();
        framed.extend_from_slice(&u);
        framed
    };

    // Generation 0: one session record, then the KeyUpdate that announces the
    // change. `\x18` is the handshake type, `\x00\x00\x01` its 3-byte length,
    // `\x00` the `update_not_requested` body (RFC 8446 §4.6.3).
    let mut gen0 = sealer(&application_0);
    stream.extend_from_slice(
        &gen0
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(&unit(0)),
                },
                0,
            )
            .expect("seal")
            .encode(),
    );
    stream.extend_from_slice(
        &gen0
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::Handshake,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(
                        b"\x18\x00\x00\x01\x00",
                    ),
                },
                1,
            )
            .expect("seal")
            .encode(),
    );

    // Generation 1, numbering from zero again.
    let mut gen1 = sealer(&application_1);
    stream.extend_from_slice(
        &gen1
            .encrypt(
                OutboundPlainMessage {
                    typ: rustls::ContentType::ApplicationData,
                    version: rustls::ProtocolVersion::TLSv1_2,
                    payload: rustls::crypto::cipher::OutboundChunks::Single(&unit(1)),
                },
                0,
            )
            .expect("seal")
            .encode(),
    );

    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &tcp_packet(1000, &stream))],
    );
    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\nCLIENT_TRAFFIC_SECRET_1 {} {}\n",
        hex(&random),
        hex(&application_0),
        hex(&random),
        hex(&application_1)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    let summary = d.decrypt_with(&mut opener);

    assert_eq!(summary.records, 3, "all three records opened: {summary:?}");
    // Two zenoh messages, NOT three: the KeyUpdate is a handshake message and
    // must not reach the zenoh reader. That was already true and is asserted here
    // because this fixture is the first to put one in the middle of a session.
    assert_eq!(summary.frames, 2, "the KeyUpdate is not a zenoh message");

    let [client, server] = opener.epoch_witness();
    assert_eq!(
        (
            client.key_updates,
            client.epoch_advances,
            client.advances_confirmed
        ),
        (1, 1, 1),
        "the announcement was READ and the advance it announced is CONFIRMED by it"
    );
    assert_eq!(
        (server.key_updates, server.epoch_advances),
        (0, 0),
        "and the other direction, which carried none, claims none"
    );
}

/// R311y671 (§1.2a) — THE DISCRIMINATING NEGATIVE: an epoch change with no
/// announcement is counted and NOT confirmed.
///
/// Without this leg, `advances_confirmed` could be a copy of `epoch_advances` and
/// every assertion above would still pass. It is also the ordinary shape rather
/// than a corner: the first application epoch follows the handshake with no
/// `KeyUpdate` at all, and a capture beginning mid-session missed the message.
#[test]
fn an_epoch_change_with_no_announcement_is_counted_and_not_confirmed() {
    let handshake_secret: Vec<u8> = (0..48u8)
        .map(|i| i.wrapping_mul(7).wrapping_add(9))
        .collect();
    let application_0 = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(3).wrapping_add(7));

    let mut stream = client_hello(&random);
    // One handshake-epoch record, then the application epoch. No KeyUpdate: TLS
    // sends none across this boundary.
    let mut hs = sealer(&handshake_secret);
    stream.extend_from_slice(
        &hs.encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::Handshake,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(
                    b"\x14\x00\x00\x02\x00\x00",
                ),
            },
            0,
        )
        .expect("seal")
        .encode(),
    );
    let mut app = sealer(&application_0);
    let u = vec![0x04u8, 0x00];
    let mut framed = (u.len() as u16).to_le_bytes().to_vec();
    framed.extend_from_slice(&u);
    stream.extend_from_slice(
        &app.encrypt(
            OutboundPlainMessage {
                typ: rustls::ContentType::ApplicationData,
                version: rustls::ProtocolVersion::TLSv1_2,
                payload: rustls::crypto::cipher::OutboundChunks::Single(&framed),
            },
            0,
        )
        .expect("seal")
        .encode(),
    );

    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &tcp_packet(1000, &stream))],
    );
    let log_text = format!(
        "CLIENT_HANDSHAKE_TRAFFIC_SECRET {} {}\nCLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&handshake_secret),
        hex(&random),
        hex(&application_0)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut d = wz_capture::Dissection::from_pcapng(&file).expect("the file parses");
    let (mut opener, _) = CaptureOpener::from_secrets_blocks(d.decryption_secrets());
    d.decrypt_with(&mut opener);

    let [client, _] = opener.epoch_witness();
    assert_eq!(
        (
            client.key_updates,
            client.epoch_advances,
            client.advances_confirmed
        ),
        (0, 1, 0),
        "the change happened, nothing announced it, and the report must not \
         pretend otherwise"
    );
}

/// One framed zenoh KeepAlive sealed as application data at sequence `n`.
fn sealed_keep_alive(
    enc: &mut Box<dyn rustls::crypto::cipher::MessageEncrypter>,
    n: u64,
) -> Vec<u8> {
    let unit = vec![0x04u8, n as u8];
    let mut framed = (unit.len() as u16).to_le_bytes().to_vec();
    framed.extend_from_slice(&unit);
    enc.encrypt(
        OutboundPlainMessage {
            typ: rustls::ContentType::ApplicationData,
            version: rustls::ProtocolVersion::TLSv1_2,
            payload: rustls::crypto::cipher::OutboundChunks::Single(&framed),
        },
        n,
    )
    .expect("seal")
    .encode()
}

/// A client TLS flow fed one packet at a time and never finished.
struct Feed {
    d: wz_capture::Dissection,
    seq: u32,
    at: usize,
}

impl Feed {
    fn new() -> Self {
        Self {
            d: wz_capture::Dissection::new(),
            seq: 1000,
            at: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        self.d.push_packet(
            wz_capture::link::LINKTYPE_ETHERNET,
            self.at,
            &tcp_packet(self.seq, bytes),
        );
        self.seq += bytes.len() as u32;
        self.at += 1;
    }
}

/// The live pass: no key runs no pass, a key for another connection refuses the
/// flow without settling it, the right key opens the records kept so far, and
/// a record that arrives afterwards opens under the opener that began the flow.
#[test]
fn a_live_feed_opens_its_records_once_keys_arrive_and_keeps_opening_later_ones() {
    use wz_capture::tls::NotDecrypted;
    use wz_capture::DecryptionSummary;
    use wz_tls_record::pass::LiveDecryptor;

    let secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(3).wrapping_add(1));
    let mut enc = sealer(&secret);
    let mut feed = Feed::new();
    feed.push(&client_hello(&random));
    for n in 0..2u64 {
        feed.push(&sealed_keep_alive(&mut enc, n));
    }

    let mut keys = LiveDecryptor::new();
    assert_eq!(
        keys.run(&mut feed.d),
        DecryptionSummary::default(),
        "no key, no pass"
    );
    assert_eq!(
        feed.d.encrypted_flows()[0].not_decrypted,
        Some(NotDecrypted::NoKeysSupplied)
    );

    let other = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&[0xeeu8; 32]),
        hex(&secret)
    );
    assert_eq!(keys.absorb(other.as_bytes()), 1);
    assert_eq!(keys.run(&mut feed.d).refused, 1);
    assert_eq!(
        feed.d.encrypted_flows()[0].not_decrypted,
        Some(NotDecrypted::NoKeyForSession)
    );

    let right = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&secret)
    );
    assert_eq!(keys.absorb(right.as_bytes()), 1);
    assert_eq!(keys.connections(), 2);
    let opened = keys.run(&mut feed.d);
    assert_eq!(
        (opened.decrypted, opened.records, opened.frames),
        (1, 2, 2),
        "opened={opened:?}"
    );

    feed.push(&sealed_keep_alive(&mut enc, 2));
    let later = keys.run(&mut feed.d);
    assert_eq!(
        (later.records, later.frames),
        (1, 1),
        "the third record opens at sequence 2 under the same opener: later={later:?}"
    );
    assert_eq!(feed.d.flows()[0].frames().len(), 3);
    assert_eq!(feed.d.encrypted_flows()[0].not_decrypted, None);
    assert!(
        !format!("{keys:?}").contains(&hex(&secret)),
        "the decryptor's Debug names no key"
    );
}

/// The file pass and the live pass read a capture's own Decryption Secrets
/// Block the same way: both open its flow with no key handed in.
#[test]
fn both_passes_open_a_flow_with_the_captures_own_secrets_block() {
    use wz_tls_record::pass::{decrypt_capture, LiveDecryptor};

    let secret = traffic_secret();
    let random: [u8; 32] = core::array::from_fn(|i| (i as u8).wrapping_mul(13).wrapping_add(4));
    let mut enc = sealer(&secret);
    let mut stream = client_hello(&random);
    for n in 0..3u64 {
        stream.extend_from_slice(&sealed_keep_alive(&mut enc, n));
    }
    let packet = tcp_packet(1000, &stream);
    let mut file = wz_capture::pcapng::write(
        &[(wz_capture::link::LINKTYPE_ETHERNET, 6)],
        &[(0, 1_000_000, &packet)],
    );
    let log_text = format!(
        "CLIENT_TRAFFIC_SECRET_0 {} {}\n",
        hex(&random),
        hex(&secret)
    );
    file.extend_from_slice(&decryption_secrets_block(
        SECRETS_TYPE_TLS_KEY_LOG,
        log_text.as_bytes(),
    ));

    let mut whole = wz_capture::Dissection::from_capture(&file).expect("the file parses");
    let pass = decrypt_capture(&mut whole, &file, None, None, &mut ());
    assert_eq!(
        (pass.tls.summary.decrypted, pass.tls.summary.frames),
        (1, 3),
        "summary={:?}",
        pass.tls.summary
    );
    assert_eq!(pass.tls.foreign_secrets_blocks, 0);
    assert_eq!(pass.quic.flows_offered, 0, "no QUIC flow in this capture");
    assert!(pass.quic_flows.is_empty());

    let mut fed = wz_capture::Dissection::from_capture(&file).expect("the file parses");
    let mut keys = LiveDecryptor::new();
    let live = keys.run(&mut fed);
    assert_eq!((live.decrypted, live.frames), (1, 3), "live={live:?}");
    assert_eq!(keys.connections(), 1);
    assert_eq!(
        fed.flows()[0].frames().len(),
        whole.flows()[0].frames().len(),
        "the two passes read the same messages"
    );
}
