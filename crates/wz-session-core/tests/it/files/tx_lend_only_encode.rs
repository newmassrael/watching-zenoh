// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lend-only encoders write the bytes the heap encoders write
//! (fixed-memory step S4, ARCHITECTURE section 9.1).
//!
//! Under `tx-lend-only` a handshake message is encoded into a slot the link
//! lends, from the parameters where they lie and the codec's borrowed view of the
//! body, with its extension chain written straight after it and the accept cookie
//! minted into a stack array. None of that may change a byte on the wire, and the
//! wire is what a peer judges, so each encoder is held here against an ORACLE
//! WRITTEN IN THIS FILE from the codec's own `encode_to_vec` facade, the way the
//! heap encoders built a message before the `_into` forms existed: the header
//! byte, the body, and the chain with its continuation bit patched on every entry
//! but the last. A bug in the shared writer cannot also be in the oracle.
//!
//! A buffer too short for a message refuses it with `BufferOverflow` at every
//! length below the message's own, so a lent slot that does not hold a handshake
//! message is a refusal the sender can count, never a message cut short.
//!
//! The inputs are the ones the build admits, read from its own bounds rather than
//! chosen here, so a build that moves a bound moves the inputs with it: the widest
//! zid (`ZID_MAX`), the longest cookie a session keeps (`COOKIE_MAX`), and chains
//! by boundary value on the longest a session stages (`STAGED_CHAIN_MAX`, one
//! entry per place of the staged chain): none, one, one under it, it, and one
//! past it, which each form refuses unwritten where the build bounds the chain
//! (`HANDSHAKE_CHAIN_MAX`) and writes where it does not.
//!
//! Compiles empty without the lend-only profile and the three message codecs,
//! so no other leg of this crate's suite counts it, and without `alloc`, whose
//! heap encoders (`encode_init`, `encode_open`, `encode_close`) are what the
//! lend-only ones are held to. The slot profile's encoders are the same code with
//! or without `alloc` (`session-fixed-storage` picks their storage), so a slot
//! leg with `alloc` holds them.
#![cfg(all(
    feature = "alloc",
    feature = "tx-lend-only",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close"
))]

use sce_forge_runtime::codec::{Bytes, CodecError};
use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
use wz_codecs::init_body::{InitBody, InitBodyS};
use wz_codecs::open_body::OpenBody;
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;
// The accept cookie is the stateless acceptor's (`accept-cookie`), which mints it into the array
// below; a build without it mints none and holds no cookie codec.
#[cfg(feature = "accept-cookie")]
use wz_session_core::accept_cookie::{
    decode_accept_cookie, encode_accept_cookie, encode_accept_cookie_into, AcceptCookieState,
    AcceptCookieView, MultilinkAcceptState, ACCEPT_COOKIE_MAX_BYTES,
};
#[cfg(feature = "accept-cookie")]
use wz_session_core::accept_state::NegotiatedExtensions;
use wz_session_core::handshake_encode::{
    encode_close, encode_close_into, encode_init, encode_init_into, encode_open, encode_open_into,
    ChainRef, InitCaps, HANDSHAKE_CHAIN_MAX, STAGED_CHAIN_MAX,
};
use wz_session_core::session_init_params::{
    session_bytes, LinkRxConf, SessionInitParams, TxQueueConf, COOKIE_MAX, ZID_MAX,
};
#[cfg(feature = "accept-cookie")]
use wz_session_core::session_zid::SessionZid;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::tx_buf::{EncodeBuf, SliceTxBuf, TxBuf};

fn params(zid: &[u8], cookie: &[u8]) -> SessionInitParams {
    SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: wz_session_core::session_zid::SessionZid::new(zid)
            .expect("a 1 to 16 byte zid, not all zero"),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 1,
        batch_size: 1472,
        lease_ms: 10_000,
        keep_alive: wz_session_core::session_init_params::KeepAliveConf::default(),
        initial_sn: 77,
        cookie: session_bytes::<COOKIE_MAX>(cookie).expect("a test cookie fits COOKIE_MAX"),
        tx_queue: TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: LinkRxConf::default(),
        cookie_signing_key: SigningKey::new(vec![7u8; 32]).expect("key").into(),
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        limits: wz_session_core::limits::SessionLimits::BUILD,
        region: None,
        key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
    }
}

/// A chain one entry longer than the longest a session of this build stages,
/// whose prefixes are the chains the encoders are handed: the patch announcement
/// (a z64) first, then units whose headers differ from their neighbours', so every
/// prefix of two or more entries carries both body forms.
fn chain_past_the_staged() -> Vec<ExtEntryOwned> {
    let unit = |header: u8| ExtEntryOwned {
        header,
        body: ExtEntryOwnedVariant::CodecZenohExtUnit(wz_codecs::ext_unit::ExtUnit {}),
    };
    core::iter::once(wz_session_core::extpatch::encode_patch_ext())
        .chain((0x01..=0x06u8).cycle().map(unit))
        .take(STAGED_CHAIN_MAX + 1)
        .collect()
}

/// The chains each encoder is handed, by boundary value on the longest a
/// session stages: none, one entry, one under the longest, the longest, and one
/// entry past it.
fn chains(past: &[ExtEntryOwned]) -> [&[ExtEntryOwned]; 5] {
    [
        0,
        1,
        STAGED_CHAIN_MAX - 1,
        STAGED_CHAIN_MAX,
        STAGED_CHAIN_MAX + 1,
    ]
    .map(|len| &past[..len])
}

/// Whether the build writes a chain of `len` entries, as it states it
/// (`HANDSHAKE_CHAIN_MAX`).
fn admitted(len: usize) -> bool {
    HANDSHAKE_CHAIN_MAX.is_none_or(|max| len <= max)
}

/// The chain as the heap encoders built it: each entry's own encoding, the
/// continuation bit set on every entry but the last and clear on it.
fn oracle_chain(entries: &[ExtEntryOwned]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let mut bytes = entry.as_borrowed().encode_to_vec();
        if i + 1 == entries.len() {
            bytes[0] &= !0x80;
        } else {
            bytes[0] |= 0x80;
        }
        out.extend_from_slice(&bytes);
    }
    out
}

/// What an Init message is: the header, the body, the chain.
fn oracle_init(
    p: &SessionInitParams,
    caps: InitCaps,
    is_ack: bool,
    entries: &[ExtEntryOwned],
    cookie: Option<&[u8]>,
) -> Vec<u8> {
    let mut flags = wire_const::FLAG_T_INIT_S;
    if is_ack {
        flags |= wire_const::FLAG_T_INIT_A;
    }
    if !entries.is_empty() {
        flags |= wire_const::FLAG_T_Z;
    }
    let cookie = if is_ack { cookie } else { None };
    let body = InitBody {
        version: wire_const::PROTOCOL_VERSION,
        cbyte: p.whatami.to_wire() | (((p.zid.len() as u8 - 1) & 0x0F) << 4),
        zid: Bytes::try_from(p.zid.as_slice()).expect("a session zid is 1..=16 bytes"),
        s: Some(InitBodyS {
            sn_res: (caps.seq_num_res & 0x03) | ((caps.req_id_res & 0x03) << 2),
            batch_size: caps.batch_size,
        }),
        cookie_len: cookie.map(|c| c.len() as u64).into(),
        cookie: cookie
            .map(|c| Bytes::try_from(c).expect("a test cookie fits the field"))
            .into(),
    };
    let mut out = vec![flags | wire_const::T_MID_INIT];
    out.extend_from_slice(&body.encode_to_vec());
    out.extend_from_slice(&oracle_chain(entries));
    out
}

/// What an Open message is: the header, the body, the chain.
fn oracle_open(
    p: &SessionInitParams,
    initial_sn: u64,
    is_ack: bool,
    cookie: Option<&[u8]>,
    entries: &[ExtEntryOwned],
) -> Vec<u8> {
    let (in_seconds, lease) = wz_session_core::lease::lease_to_wire(p.lease_ms);
    let mut flags = 0u8;
    if in_seconds {
        flags |= wire_const::FLAG_T_OPEN_T;
    }
    if is_ack {
        flags |= wire_const::FLAG_T_OPEN_A;
    }
    if !entries.is_empty() {
        flags |= wire_const::FLAG_T_Z;
    }
    let cookie: &[u8] = if is_ack {
        &[]
    } else {
        cookie.unwrap_or(&p.cookie)
    };
    let body = OpenBody {
        lease,
        initial_sn,
        cookie_len: (!is_ack).then_some(cookie.len() as u64).into(),
        cookie: (!is_ack)
            .then(|| Bytes::try_from(cookie).expect("a test cookie fits the field"))
            .into(),
    };
    let mut out = vec![flags | wire_const::T_MID_OPEN];
    out.extend_from_slice(&body.encode_to_vec());
    out.extend_from_slice(&oracle_chain(entries));
    out
}

/// A fixed buffer of `len` bytes and what writing `f` into it left: the bytes on
/// success, the refusal otherwise.
fn into_fixed(
    len: usize,
    f: impl FnOnce(&mut EncodeBuf<'_>) -> Result<(), CodecError>,
) -> Result<Vec<u8>, CodecError> {
    let mut storage = vec![0u8; len];
    let mut buf = SliceTxBuf::new(&mut storage);
    f(&mut EncodeBuf::from(&mut buf))?;
    Ok(buf.as_slice().to_vec())
}

/// A chain past the build's bound is refused with `CapacityExceeded` by the
/// buffer form before a byte is written, even into a buffer as long as the
/// message it would make: the refusal is the chain's, not the room's.
fn assert_refuses_the_chain_unwritten(
    what: &str,
    expected: &[u8],
    write: impl FnOnce(&mut EncodeBuf<'_>) -> Result<(), CodecError>,
) {
    let mut storage = vec![0u8; expected.len()];
    let mut buf = SliceTxBuf::new(&mut storage);
    assert_eq!(
        write(&mut EncodeBuf::from(&mut buf)),
        Err(CodecError::CapacityExceeded),
        "{what}: a chain past the build's bound is refused"
    );
    assert!(
        buf.as_slice().is_empty(),
        "{what}: nothing is written before the refusal"
    );
}

/// Every buffer shorter than the message refuses it, and the one exactly its
/// length holds it.
fn assert_refuses_every_shorter_buffer(
    what: &str,
    expected: &[u8],
    write: impl Fn(&mut EncodeBuf<'_>) -> Result<(), CodecError>,
) {
    assert_eq!(
        into_fixed(expected.len(), &write),
        Ok(expected.to_vec()),
        "{what}: a buffer exactly the message's length holds it"
    );
    for len in 0..expected.len() {
        assert_eq!(
            into_fixed(len, &write),
            Err(CodecError::BufferOverflow),
            "{what}: a {len}-byte buffer cannot hold a {}-byte message",
            expected.len()
        );
    }
}

#[test]
fn an_init_message_written_into_a_buffer_is_the_message_the_heap_encoder_builds() {
    let past = chain_past_the_staged();
    for (zid, cookie) in [
        (vec![0xA1u8], vec![]),
        (vec![0xB2; 4], vec![0x11; 16]),
        (vec![0xC3; ZID_MAX], vec![0x22; COOKIE_MAX]),
    ] {
        let p = params(&zid, &cookie);
        let caps = InitCaps::of(&p);
        for is_ack in [false, true] {
            for exts in chains(&past) {
                for override_cookie in [None, Some(&[0x33u8; 40][..])] {
                    let expected = oracle_init(
                        &p,
                        caps,
                        is_ack,
                        exts,
                        override_cookie.or(Some(p.cookie.as_slice())),
                    );
                    let what = format!(
                        "init zid {} bytes, ack {is_ack}, {} ext(s), override {}",
                        zid.len(),
                        exts.len(),
                        override_cookie.is_some()
                    );
                    if !admitted(exts.len()) {
                        assert_eq!(
                            encode_init(&p, is_ack, exts, override_cookie),
                            Err(CodecError::CapacityExceeded),
                            "{what}: the heap form refuses a chain past the build's bound"
                        );
                        assert_refuses_the_chain_unwritten(&what, &expected, |buf| {
                            encode_init_into(buf, &p, caps, is_ack, exts.into(), override_cookie)
                        });
                        continue;
                    }
                    assert_eq!(
                        encode_init(&p, is_ack, exts, override_cookie).expect("heap"),
                        expected,
                        "{what}: the heap encoder is the oracle"
                    );
                    assert_refuses_every_shorter_buffer(&what, &expected, |buf| {
                        encode_init_into(buf, &p, caps, is_ack, exts.into(), override_cookie)
                    });
                }
            }
        }
    }
}

#[test]
fn an_ack_advertises_the_sizes_it_is_given_and_never_the_unset_sentinel() {
    let mut p = params(&[0xA1; 4], &[]);
    p.batch_size = 0;
    assert_eq!(
        InitCaps::of(&p).batch_size,
        65535,
        "the wire never carries the internal 0 = unset sentinel"
    );
    let capped = InitCaps {
        seq_num_res: 0,
        req_id_res: 3,
        batch_size: 512,
    };
    let expected = oracle_init(&p, capped, true, &[], Some(&[]));
    let written = into_fixed(64, |buf| {
        encode_init_into(buf, &p, capped, true, ChainRef::Slice(&[]), None)
    })
    .expect("fits");
    assert_eq!(written, expected, "an InitAck capped to the peer's sizes");
}

#[test]
fn an_open_message_written_into_a_buffer_is_the_message_the_heap_encoder_builds() {
    let past = chain_past_the_staged();
    let echoed = [0x55u8; 50];
    for lease_ms in [10_000u64, 1_500] {
        let mut p = params(&[0xA1; 4], &[0x66; 8]);
        p.lease_ms = lease_ms;
        for is_ack in [false, true] {
            for exts in chains(&past) {
                for cookie in [None, Some(&echoed[..])] {
                    let expected = oracle_open(&p, 1234, is_ack, cookie, exts);
                    let what = format!(
                        "open lease {lease_ms} ms, ack {is_ack}, {} ext(s), echo {}",
                        exts.len(),
                        cookie.is_some()
                    );
                    // The heap encoder reads the ring origin from the
                    // parameters, so it is given a copy that says 1234.
                    let mut heap = p.clone();
                    heap.initial_sn = 1234;
                    if !admitted(exts.len()) {
                        assert_eq!(
                            encode_open(&heap, is_ack, cookie, exts),
                            Err(CodecError::CapacityExceeded),
                            "{what}: the heap form refuses a chain past the build's bound"
                        );
                        assert_refuses_the_chain_unwritten(&what, &expected, |buf| {
                            encode_open_into(buf, &p, 1234, is_ack, cookie, exts.into())
                        });
                        continue;
                    }
                    assert_eq!(
                        encode_open(&heap, is_ack, cookie, exts).expect("heap"),
                        expected,
                        "{what}: the heap encoder is the oracle"
                    );
                    assert_refuses_every_shorter_buffer(&what, &expected, |buf| {
                        encode_open_into(buf, &p, 1234, is_ack, cookie, exts.into())
                    });
                }
            }
        }
    }
}

#[test]
fn a_close_written_into_a_buffer_is_the_close_the_heap_encoder_builds() {
    for reason in [0u8, 1, 0x7f, 0xff] {
        for session in [false, true] {
            let expected = encode_close(reason, session);
            assert_eq!(expected.len(), 2, "a close is a header and a reason byte");
            assert_refuses_every_shorter_buffer(
                &format!("close reason {reason} session {session}"),
                &expected,
                |buf| encode_close_into(buf, reason, session),
            );
        }
    }
}

#[cfg(feature = "accept-cookie")]
fn key() -> SigningKey {
    SigningKey::new(vec![9u8; 32]).expect("key")
}

#[cfg(feature = "accept-cookie")]
fn cookie_state(zid_len: usize, multilink: Option<(u64, Vec<u8>)>) -> AcceptCookieState {
    AcceptCookieState {
        peer_zid: SessionZid::new(&(1..=zid_len as u8).collect::<Vec<u8>>())
            .expect("a zid of 1 to 16 bytes"),
        peer_whatami: 1,
        sn_res: 0x0A,
        batch_size: 1472,
        nonce: 0x0102_0304_0506_0708,
        negotiated: NegotiatedExtensions::default(),
        multilink: MultilinkAcceptState(multilink),
    }
}

#[cfg(feature = "accept-cookie")]
fn view_of(state: &AcceptCookieState) -> AcceptCookieView<'_> {
    AcceptCookieView {
        peer_zid: &state.peer_zid,
        peer_whatami: state.peer_whatami,
        sn_res: state.sn_res,
        batch_size: state.batch_size,
        nonce: state.nonce,
        negotiated: state.negotiated,
        multilink: state.multilink.0.as_ref().map(|(c, k)| (*c, k.as_slice())),
    }
}

/// The cookie minted into a stack array is the cookie the owned form mints, for
/// every zid width the wire admits, and it verifies and decodes back to the state
/// that made it.
#[cfg(feature = "accept-cookie")]
#[test]
fn a_cookie_minted_into_an_array_is_the_cookie_the_owned_form_mints() {
    let k = key();
    for zid_len in 1..=16usize {
        let state = cookie_state(zid_len, None);
        let owned = encode_accept_cookie(&k, &state).expect("owned");
        let mut array = [0u8; ACCEPT_COOKIE_MAX_BYTES];
        let minted = encode_accept_cookie_into(&k, &view_of(&state), &mut array)
            .expect("the widest cookie without a multilink key fits the array");
        assert_eq!(minted, owned.as_slice(), "zid {zid_len} bytes");
        assert_eq!(
            decode_accept_cookie(&k, minted).expect("verifies"),
            state,
            "zid {zid_len} bytes: what was minted decodes to what was asked"
        );
    }
}

/// The array is the width of the widest cookie without a multilink key (a 16-byte
/// zid and the longest region name a peer announces, which the cookie writes at its
/// length), and the generated `cookie` field caps at 128: the array must fit the
/// field.
#[cfg(feature = "accept-cookie")]
#[test]
fn the_cookie_array_fits_the_generated_field() {
    const {
        assert!(
            ACCEPT_COOKIE_MAX_BYTES <= 128,
            "the widest array cookie exceeds the 128 bytes the generated field caps at"
        )
    };
    let mut widest = cookie_state(16, None);
    let longest = "z".repeat(wz_session_core::extregion::MAX_REGION_NAME_LEN);
    widest.negotiated.region = wz_session_core::accept_state::RegionAcceptState::new(Some(
        &wz_session_core::extregion::RegionName::new(&longest).expect("a region name"),
    ));
    let owned = encode_accept_cookie(&key(), &widest).expect("owned");
    assert_eq!(
        owned.len(),
        ACCEPT_COOKIE_MAX_BYTES,
        "the array constant is exactly the widest cookie without a key"
    );
}

/// A multilink key makes the cookie wider than the array on the widest zid: it is
/// refused (`None`, which the acceptor reads as "no cookie" and fails closed),
/// not truncated; a short one that does fit is the owned form's bytes.
#[cfg(feature = "accept-cookie")]
#[test]
fn a_cookie_that_does_not_fit_the_array_is_refused_not_truncated() {
    let k = key();
    let wide = cookie_state(16, Some((7, vec![0xEE; 40])));
    let mut array = [0u8; ACCEPT_COOKIE_MAX_BYTES];
    assert!(
        encode_accept_cookie_into(&k, &view_of(&wide), &mut array).is_none(),
        "a 16-byte zid and a 40-byte key do not fit the widest-no-key array"
    );
    assert!(
        encode_accept_cookie(&k, &wide).is_some(),
        "the owned form takes it: the refusal is the array's, not the state's"
    );

    let narrow = cookie_state(1, Some((7, vec![0xEE; 4])));
    let owned = encode_accept_cookie(&k, &narrow).expect("owned");
    let mut array = [0u8; ACCEPT_COOKIE_MAX_BYTES];
    let minted =
        encode_accept_cookie_into(&k, &view_of(&narrow), &mut array).expect("a narrow one fits");
    assert_eq!(minted, owned.as_slice());
}

/// Nothing is minted for a zid the wire cannot carry, in either form. The owned
/// state cannot hold one at all: its zid is a `SessionZid`, refused where it is
/// made. The view the array form reads is bytes, and the encoder refuses them.
#[cfg(feature = "accept-cookie")]
#[test]
fn no_cookie_is_minted_for_a_zid_outside_one_to_sixteen() {
    let k = key();
    let mut array = [0u8; ACCEPT_COOKIE_MAX_BYTES];
    let state = cookie_state(1, None);
    for zid_len in [0usize, 17] {
        let zid = vec![1u8; zid_len];
        assert!(SessionZid::new(&zid).is_err(), "owned, {zid_len}");
        let view = AcceptCookieView {
            peer_zid: &zid,
            ..view_of(&state)
        };
        assert!(
            encode_accept_cookie_into(&k, &view, &mut array).is_none(),
            "array, {zid_len}"
        );
    }
}
