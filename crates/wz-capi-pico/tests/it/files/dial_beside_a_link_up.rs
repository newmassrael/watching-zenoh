// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session that listens and dials a node which dials it at the same moment, where the node keeps
//! the first link it holds up and cuts a second one: it answers the session's InitSyn, completes
//! its own dial to the session while the session's dial waits in its handshake, and then closes
//! the session's dial with no OpenAck, as a node of that kind does once it holds a link up.
//!
//! The node here is the test, which plays those steps in that order on the streams of the program's
//! transport (`crate::streams`) with the session stepped between them (`crate::world`), so the
//! order is the test's and not a race: the session's dial has read the node's zid from the InitAck
//! when the node's own link comes up at the session. The session's zid is the lower one, so a
//! session that judged the two links by the zids while its own was still in its handshake would end
//! the link the node holds up, and with the node then cutting its dial the pair would hold none,
//! the session dialling the node again for as long as its open retries.
//!
//! What is held: the link the node dialled stays up (the session sends it no Close and does not
//! end its stream), and the session does not dial the node again while that link holds it, however
//! long its open retries, under either `crossing-links` policy: under `keep-each`, zenoh-pico's and
//! a pico build's default, no link is judged by its node, but the dial role dials for a session
//! with the node, which stands, as zenoh-pico's peer dials no node again while it holds a link to
//! it.

#![cfg(all(
    feature = "link-tcp",
    feature = "peer",
    feature = "unstable-api",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    any(feature = "multi-thread", feature = "single-thread")
))]

use std::ffi::CStr;

use wz_capi_pico::app_transport::zext_link_t;
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_CONNECT_TIMEOUT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_SESSION_ZID_KEY, Z_OK,
};
use wz_session_core::policy::{CrossingLinks, Original, SessionPolicy};

use crate::streams::{Answers, Handed, Streams};
use crate::wire::{
    batches, on_a_stream, past_zid, put_zint, zint, FLAG_ACK, FLAG_SIZE, MID, MID_CLOSE, MID_INIT,
    MID_KEEP_ALIVE, MID_OPEN,
};
use crate::world::World;

/// The protocol version every Init carries.
const VERSION: u8 = 0x09;
/// The node's zid, four bytes, a higher number than the session's.
const NODE_ZID: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];
/// The session's zid as its config names it: its first byte 1 and the rest 0.
const SESSION_ZID: &CStr = c"01000000-0000-0000-0000-000000000000";
/// How long the open retries its dial, as the program this stands for states it.
const CONNECT_TIMEOUT: &CStr = c"10000";
const CONNECT_TIMEOUT_MS: u64 = 10_000;
/// The lease the node states, and how often it says that it lives.
const NODE_LEASE_MS: u64 = 10_000;
const NODE_KEEP_ALIVE_MS: u64 = 2_000;

/// An Init of the node's: `ack` an InitAck carrying `cookie`, an InitSyn otherwise, with the
/// sizes `sizes` names (the resolutions byte and the batch size) where it names them.
fn node_init(ack: bool, sizes: Option<(u8, u16)>, cookie: &[u8]) -> Vec<u8> {
    let mut header = MID_INIT;
    if ack {
        header |= FLAG_ACK;
    }
    if sizes.is_some() {
        header |= FLAG_SIZE;
    }
    // The zid's length less one in the high nibble, whatami peer in the low bits.
    let mut frame = vec![header, VERSION, 0x31];
    frame.extend_from_slice(&NODE_ZID);
    if let Some((resolutions, batch)) = sizes {
        frame.push(resolutions);
        frame.extend_from_slice(&batch.to_le_bytes());
    }
    if ack {
        put_zint(&mut frame, cookie.len() as u64);
        frame.extend_from_slice(cookie);
    }
    frame
}

/// The sizes an InitSyn states (its resolutions byte and batch size), `None` without `S`, and
/// the cookie an InitAck carries.
fn read_init(frame: &[u8]) -> (Option<(u8, u16)>, Vec<u8>) {
    assert_eq!(frame[0] & MID, MID_INIT, "an Init: {frame:02x?}");
    let mut at = past_zid(frame);
    let sizes = (frame[0] & FLAG_SIZE != 0).then(|| {
        let sizes = (
            frame[at],
            u16::from_le_bytes([frame[at + 1], frame[at + 2]]),
        );
        at += 3;
        sizes
    });
    let cookie = if frame[0] & FLAG_ACK != 0 {
        let len = zint(frame, &mut at) as usize;
        frame[at..at + len].to_vec()
    } else {
        Vec::new()
    };
    (sizes, cookie)
}

/// The node's OpenSyn echoing `cookie`: its lease in milliseconds, its initial sequence number.
fn node_open_syn(cookie: &[u8]) -> Vec<u8> {
    let mut frame = vec![MID_OPEN];
    put_zint(&mut frame, NODE_LEASE_MS);
    put_zint(&mut frame, 0);
    put_zint(&mut frame, cookie.len() as u64);
    frame.extend_from_slice(cookie);
    frame
}

/// The batches the session sent on its link `link`, and whether it ended the link: with a Close,
/// or its stream closed.
fn said_on(streams: &Streams, link: zext_link_t) -> (Vec<Vec<u8>>, bool) {
    let mut bytes = Vec::new();
    let mut ended = false;
    for (on, what) in streams.handed() {
        match what {
            _ if on != link => {}
            Handed::Bytes(sent) => bytes.extend(sent),
            Handed::Closed => ended = true,
        }
    }
    let said: Vec<Vec<u8>> = batches(&bytes).into_iter().map(<[u8]>::to_vec).collect();
    let closed = said.iter().any(|batch| batch[0] & MID == MID_CLOSE);
    (said, ended || closed)
}

/// The scenario of the module docs, the session's `crossing-links` stated as `crossing` where a
/// value is named and the build's where none is: the link the node dialled kept before and after
/// the node cut the session's dial, and the dial role standing by for the node that link holds,
/// dialling it no more. `held` names the policy the session is under.
fn play(crossing: Option<&CStr>, held: CrossingLinks) {
    let world = World::new();
    let streams = Streams::new();
    let node_at = Streams::at(7448);
    let from = streams.next_session();
    streams.answer_dials(from, &node_at, Answers::Bare);
    streams.record_next();
    // SAFETY: a config of this frame, filled by the door, and C strings; the open consumes it.
    let session = unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, value) in [
            (Z_CONFIG_SESSION_ZID_KEY, SESSION_ZID),
            (Z_CONFIG_CONNECT_TIMEOUT_KEY, CONNECT_TIMEOUT),
        ] {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut config), key, value.as_ptr()),
                Z_OK
            );
        }
        if let Some(crossing) = crossing {
            state_crossing_links(&mut config, crossing);
        }
        let ends = [
            (Z_CONFIG_LISTEN_KEY, Streams::LOCATOR),
            (Z_CONFIG_CONNECT_KEY, node_at.as_c_str()),
        ];
        streams
            .open_with(&world, &mut config, &ends)
            .expect("the session opens")
    };

    // The session's dial: the node answers its InitSyn and takes its OpenSyn, and answers that
    // with nothing yet.
    world.until("the session's InitSyn", || !streams.handed().is_empty());
    let (session_dial, _) = streams.handed()[0];
    let (sizes, _) = read_init(&said_on(&streams, session_dial).0[0]);
    streams.send_bare(
        session_dial,
        &on_a_stream(&node_init(true, sizes, &[0x5a; 8])),
    );
    world.until("what follows the InitAck", || {
        said_on(&streams, session_dial).0.len() == 2
    });
    let next = &said_on(&streams, session_dial).0[1];
    assert_eq!(
        next[0] & MID,
        MID_OPEN,
        "the session's OpenSyn: {next:02x?}"
    );

    // The node's own dial, completed while the session's waits for its OpenAck.
    let node_dial = streams.dial_bare(&on_a_stream(&node_init(false, Some((0x0a, 2048)), &[])));
    world.until("the session's InitAck", || {
        said_on(&streams, node_dial).0.len() == 1
    });
    let (_, cookie) = read_init(&said_on(&streams, node_dial).0[0]);
    streams.send_bare(node_dial, &on_a_stream(&node_open_syn(&cookie)));
    world.until("the session's OpenAck", || {
        said_on(&streams, node_dial).0.len() >= 2
    });
    let ack = &said_on(&streams, node_dial).0[1];
    assert_eq!(
        (ack[0] & MID, ack[0] & FLAG_ACK),
        (MID_OPEN, FLAG_ACK),
        "the node's dial is answered with an OpenAck: {ack:02x?}"
    );
    world.for_ms(500);
    assert!(
        !said_on(&streams, node_dial).1,
        "the session ended the link the node dialled while its own dial was in its handshake"
    );
    assert!(
        !said_on(&streams, session_dial).1,
        "CONTROL: the session's own dial still waits in its handshake"
    );

    // The node holds a link up to the session now, and cuts the session's dial; the open's
    // retries run out while the node goes on living.
    streams.end_bare(session_dial);
    for _ in 0..(CONNECT_TIMEOUT_MS + 2 * NODE_KEEP_ALIVE_MS) / NODE_KEEP_ALIVE_MS {
        streams.send_bare(node_dial, &on_a_stream(&[MID_KEEP_ALIVE]));
        world.for_ms(NODE_KEEP_ALIVE_MS);
    }
    assert!(
        !said_on(&streams, node_dial).1,
        "the session ended the link the node dialled after its own dial was cut"
    );
    assert_eq!(
        world.faces_up(&session),
        1,
        "the session holds that link up"
    );
    assert_eq!(
        streams.dials(from, &node_at).len(),
        1,
        "under {held:?} the session dials no node a link up holds, however long its open retries"
    );
    world.close(session);
}

/// States `crossing` as the session's `crossing-links` in `config`.
#[cfg(feature = "config-policy")]
fn state_crossing_links(config: &mut z_owned_config_t, crossing: &CStr) {
    // SAFETY: a live config of the caller's and two NUL-terminated strings.
    let stated = unsafe {
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(config),
            c"crossing-links".as_ptr(),
            crossing.as_ptr(),
        )
    };
    assert_eq!(
        stated, Z_OK,
        "a host build selects either value of crossing-links"
    );
}

/// A build without the policy doors states no policy; its tests name none.
#[cfg(not(feature = "config-policy"))]
fn state_crossing_links(_: &mut z_owned_config_t, crossing: &CStr) {
    panic!("crossing-links {crossing:?} is stated through the policy doors");
}

/// The scenario under the `crossing-links` a session of this ABI opens at where its config states
/// none: zenoh-pico's own, as this ABI stands in for zenoh-pico, or the build's where it states one.
#[test]
fn a_link_up_from_a_node_that_keeps_its_first_is_kept_under_the_opening_crossing_links() {
    let _program = crate::programs::admit();
    play(
        None,
        SessionPolicy::of_original(Original::ZenohPico).crossing_links(),
    );
}

/// The scenario under `tie-by-zid`, stated by the program.
#[cfg(feature = "config-policy")]
#[test]
fn a_link_up_from_a_node_that_keeps_its_first_is_kept_and_its_dial_not_redialled() {
    let _program = crate::programs::admit();
    play(Some(c"tie-by-zid"), CrossingLinks::TieByZid);
}

/// The scenario under `keep-each`, stated by the program.
#[cfg(feature = "config-policy")]
#[test]
fn a_dial_a_node_cut_beside_its_link_up_is_not_made_again_under_keep_each() {
    let _program = crate::programs::admit();
    play(Some(c"keep-each"), CrossingLinks::KeepEach);
}
