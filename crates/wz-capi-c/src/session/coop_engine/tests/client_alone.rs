// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client and nothing else, which is all a build without `peer` opens: it dials a listener,
//! publishes to it and hears from it, and is refused every role it does not have. Such a build has no
//! session to listen for it, so what it dials in the simulated world (`crate::sim_world`) is the
//! test, which answers as a peer does in the bytes of zenoh's protocol.

use super::*;
use std::cell::RefCell;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;

use crate::sim_world::{Stranger, World};

const SAID: &str = "wz/coop/alone/said";
const PUT: &str = "wz/coop/alone/put";

/// The ids of the transport messages the test reads and writes, in the low bits of a header.
const INIT: u8 = 0x01;
const OPEN: u8 = 0x02;
const FRAME: u8 = 0x05;
/// The header flag of an `Init` or an `Open` that answers one, and of a frame that is reliable.
const ANSWERS: u8 = 0x20;
const RELIABLE: u8 = 0x20;

/// Turn `world` until `far` has heard a batch whose first message is `id` and which `holds` holds.
fn heard(world: &World, far: Stranger, what: &str, id: u8, holds: impl Fn(&[u8]) -> bool) {
    let stream = RefCell::new(Vec::new());
    world.turns_until(what, || {
        let mut stream = stream.borrow_mut();
        stream.extend(world.heard(far));
        let mut rest = &stream[..];
        while let Some((len, behind)) = rest.split_first_chunk::<2>() {
            let Some((batch, behind)) = behind.split_at_checked(u16::from_le_bytes(*len).into())
            else {
                break;
            };
            if batch.first().is_some_and(|header| header & 0x1f == id) && holds(batch) {
                return true;
            }
            rest = behind;
        }
        false
    });
}

/// A key as a message writes one in full: no declared id, its length and its text.
fn literal(key: &str) -> Vec<u8> {
    let len = u8::try_from(key.len()).expect("a short key");
    [&[0, len][..], key.as_bytes()].concat()
}

/// A client that dialled the test, which answered both halves of its handshake as a peer.
fn a_client_of_the_test() -> (Arc<World>, Stranger, crate::sim_world::Node) {
    let world = World::new();
    let far = world.stranger_listens(0);
    let client = world.opened(
        &[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
        ],
        "a client opens to a listener",
    );
    heard(&world, far, "the client's InitSyn", INIT, |_| true);
    // The protocol's version, a peer of a four-byte zid, its zid, sequence numbers and request ids of
    // 32 bits, batches of 1024 bytes, and a cookie of one byte.
    world.says(
        far,
        &[
            INIT | ANSWERS | 0x40,
            0x09,
            0x31,
            0x5a,
            0x11,
            0x0d,
            0x0e,
            0x0a,
            0x00,
            0x04,
            1,
            0xc0,
        ],
    );
    heard(&world, far, "the client's OpenSyn", OPEN, |_| true);
    // A lease of ten seconds, and frames numbered from 0.
    world.says(far, &[OPEN | ANSWERS | 0x40, 10, 0]);
    world.turns_to_rest();
    (world, far, client)
}

/// A client is handed what a peer it dialled publishes, once, and what it publishes on a key the peer
/// subscribes to reaches that peer. Turned red by a build without `peer` whose session leaves out a
/// part of the dial, the handshake, the declarations or the data that the builds with it have.
#[test]
fn a_client_publishes_to_a_listener_and_hears_from_it() {
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let (world, far, client) = a_client_of_the_test();
    let told: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let named = |key: &CString| {
            let mut view: crate::abi::z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            view
        };
        let (said, put) = (CString::new(SAID).unwrap(), CString::new(PUT).unwrap());
        let (said, put) = (named(&said), named(&put));
        let mut subscriber = subscribe(&client, z_view_keyexpr_loan(&said), told);
        world.turns_to_rest();

        // A frame of two messages: a subscriber of `PUT`, declared under the id 1, and a put of five
        // bytes on `SAID`.
        let frame = [
            &[FRAME | RELIABLE, 0, 0x1e, 0x62, 1][..],
            &literal(PUT),
            &[0x7d],
            &literal(SAID),
            &[0x01, 5],
            b"value",
        ]
        .concat();
        world.says(far, &frame);
        world.turns_to_rest();
        assert_eq!(told.samples.load(SeqCst), 1, "the peer's put");
        assert_eq!(told.bytes.load(SeqCst), 5, "the peer's put arrives whole");

        let mut payload = payload_of(7);
        assert_eq!(
            crate::put::z_put(
                z_session_loan(&*client),
                z_view_keyexpr_loan(&put),
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let on_the_wire = [PUT.as_bytes(), b"ppppppp"];
        heard(&world, far, "the client's put", FRAME, |batch| {
            on_the_wire
                .iter()
                .all(|part| batch.windows(part.len()).any(|bytes| bytes == *part))
        });

        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                    .cast::<crate::abi::z_moved_subscriber_t>()
            ),
            Z_OK
        );
    }
    world.end([client]);
}

/// A listener, a router or a peer is a role this build does not have: the open is refused, and
/// nothing is dialled for it as the client it was not asked to be. The role is the library's feature,
/// whatever its engine's crate was built with. The CONTROL is the test above, whose client opens.
#[cfg(not(feature = "peer"))]
#[test]
fn a_listener_or_another_role_is_refused() {
    let at = format!("[\"{}\"]", World::locator(0));
    let mode = |role: &str| ("mode", format!("\"{role}\""));
    for entries in [
        vec![("listen/endpoints", at.clone())],
        vec![mode("peer"), ("connect/endpoints", at.clone())],
        vec![mode("router"), ("connect/endpoints", at.clone())],
    ] {
        let world = World::new();
        let (code, session) = world.open(&entries);
        assert_eq!(code, Z_EINVAL, "{entries:?}");
        assert_eq!((world.asks(0), world.dials(0)), (0, 0), "{entries:?}");
        world.end([session]);
    }
}
