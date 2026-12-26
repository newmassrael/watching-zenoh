// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session puts on the wire when its peer's lease expires. zenoh's receive task ends the
//! link with nothing sent. The lease's tracker fails the task:
//! `io/zenoh-transport/src/unicast/universal/link.rs` @
//! `lease_tracker.timeout().as_millis());`. The task's error deletes the link:
//! `io/zenoh-transport/src/unicast/universal/link.rs` @
//! `.del_link(Link::new_unicast(&rx.link, priorities, reliability))`. The link is closed with no
//! reason: `io/zenoh-transport/src/unicast/universal/link.rs` @ `self.link.close(None).await`.
//! No Close is sent without one: `io/zenoh-transport/src/unicast/link.rs` @
//! `if let Some(reason) = reason {`. zenoh-c's session is zenoh's, so this library does the same.
//! A peer session writes nothing for an expiry under any `loss-close` value, so a build that
//! names `lease-expiry-close`, which carries the Close a client's session writes, writes none
//! here either. zenoh-pico's peer is the same: its lease task drops an expired peer with no Close
//! (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `_Z_INFO("Deleting peer because it has expired after %zums", ztu->_common._lease);`); only its
//! client closes its transport with EXPIRED.
//!
//! The session under test listens in the simulated world (`crate::sim_world`) and a peer dials it,
//! stating a short lease, which the session judges it by. The world then loses what the dialler
//! writes and still carries what the session does, so the dialler's lease of the session holds while
//! the session's lease of the dialler runs out, in the world's time. What the session wrote is read on
//! its way, as a peer on the far end would read it.
//!
//! How often a session writes on an idle link, so that its peer's lease of it holds, is held here to
//! what the conformance suite's PICS answers of this library, and so is which thread writes it: one
//! beside the session's read, so a callback that blocks leaves the peers hearing the session.

use std::cell::Cell;

use wz_codecs::wire_const::{T_MID_CLOSE, T_MID_KEEP_ALIVE};
use wz_conformance_suite::upper::number_answered;

use super::pair::met;
use super::*;
use crate::sim_world::World;

/// The lease each end states, in milliseconds: the session judges the dialler by the dialler's, and
/// sends its keep-alives by its own.
const LEASE_MS: u64 = 1_000;

/// The batches of what was written to a stream link, each without the 2-byte little-endian length
/// zenoh writes in front of it.
pub(super) fn batches(mut stream: &[u8]) -> Vec<&[u8]> {
    let mut batches = Vec::new();
    while let Some((len, rest)) = stream.split_first_chunk::<2>() {
        let (batch, rest) = rest.split_at(usize::from(u16::from_le_bytes(*len)));
        batches.push(batch);
        stream = rest;
    }
    batches
}

/// Whether a batch is a Close, by its first message's id.
fn is_close(batch: &[u8]) -> bool {
    batch
        .first()
        .is_some_and(|header| header & 0x1f == T_MID_CLOSE)
}

/// A peer session lets the link to a peer whose lease expired go with nothing on the wire for it, in
/// a build that carries `lease-expiry-close` and in one that does not: the link goes as the lease
/// runs out, counted from the last the dialler was heard, and what the session wrote until then is
/// its keep-alives. The CONTROL is the same session closed by its program, whose Close is read. Turned
/// red by an engine that writes the Close of a client's loss on a peer's expiry, or one that judges
/// the dialler by another lease.
#[test]
fn a_peer_whose_lease_expired_is_let_go_with_nothing_on_the_wire() {
    let lease = ("transport/link/tx/lease", LEASE_MS.to_string());
    let dialler = [
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", "[]".to_owned()),
        lease.clone(),
    ];
    let listener = [lease];
    for closed in [true, false] {
        let (world, mut session, peer) = met(&listener, &dialler);
        // The dialler dials again a link that went, which is no part of what is read.
        world.refuse_dials(0, u32::MAX);
        world.tap(&session);
        let from = world.now_ms();
        if closed {
            assert_eq!(world.close(&mut session), Z_OK);
        } else {
            world.silence(&peer);
            world.turns_until("the silent peer's link goes", || world.streams().1 == 0);
            // The world moves on by a millisecond where a session is due at once, so the pass that
            // finds the lease run out may be the one after.
            let went_after = world.now_ms() - from;
            assert!(
                (LEASE_MS..=LEASE_MS + 1).contains(&went_after),
                "the link went after {went_after} ms"
            );
        }
        let wrote = world.tapped();
        let wrote = batches(&wrote);
        assert!(
            !wrote.is_empty(),
            "CONTROL: a Close, or keep-alives, was read"
        );
        assert_eq!(
            wrote.iter().any(|batch| is_close(batch)),
            closed,
            "closed by its program: {closed}, wrote {wrote:?}"
        );
        world.end([session, peer]);
    }
}

/// Each end of an idle link of sessions nobody configures sends a keep-alive each time the lease the
/// PICS answers divided by the keep-alives it answers has passed. Turned red by a session that
/// divides its lease by another number, or keeps another lease.
#[test]
fn an_idle_link_sends_the_keep_alives_in_a_lease_that_the_pics_answers() {
    let answered = |item| number_answered("wz-zenoh-c", item).expect("a number");
    let every_ms = answered("T-LEASE") / answered("T-KA-PER-LEASE");
    let (world, listener, dialler) = met(&[], &[]);
    for (which, end) in [("listener", &listener), ("dialler", &dialler)] {
        world.tap(end);
        let sent = Cell::new(0);
        let keep_alive_at = || {
            let before = sent.get();
            world.turns_until("the idle link's keep-alive", || {
                let wrote = world.tapped();
                let wrote = batches(&wrote).into_iter();
                let alive = wrote.filter(|batch| *batch == [T_MID_KEEP_ALIVE]);
                sent.set(sent.get() + alive.count());
                sent.get() > before
            });
            world.now_ms()
        };
        let mut last = keep_alive_at();
        for _ in 0..2 {
            let next = keep_alive_at();
            // The world moves on by a millisecond where a session is due at once.
            assert!(
                (every_ms..=every_ms + 1).contains(&(next - last)),
                "the {which} sent one after {} ms, not {every_ms}",
                next - last
            );
            last = next;
        }
    }
    world.end([listener, dialler]);
}

/// A session the library drives sends its keep-alives beside its read, on a thread of their own, as
/// zenoh's transmit task sends a link's while its receive task is in a callback
/// (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `let message: TransportMessage = KeepAlive.into();`): what those turns do while a callback blocks
/// is the engine's own test (`wz-capi-coop`'s `tests::lease_turn`). CONTROL: the session its
/// application drives has no such thread, and refuses the turn. Turned red by an open that states no
/// `LeaseBesideRead`, or starts no task for it.
#[test]
fn a_session_the_library_drives_sends_its_keep_alives_beside_its_read() {
    use wz_capi_coop::LeaseTurnRefused;

    let world = World::timed_by_looks(0);
    let listens = |at| {
        [
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("{:?}", [World::locator(at)])),
        ]
    };
    let beside = |session: &z_owned_session_t| {
        // SAFETY: the session stands for the call.
        let handle = unsafe { crate::session::session_handle(z_session_loan(session)) };
        let handle = handle.expect("an open session");
        let turn = handle.engine_ref().lease_turn().map(|_| ());
        (handle.lease.is_some(), turn)
    };
    let (code, driven) = world.open_threaded(&listens(0));
    assert_eq!(code, Z_OK);
    assert_eq!(beside(&driven), (true, Ok(())), "the library drives it");
    let stepped = world.opened(&listens(1), "the application's session opens");
    assert_eq!(
        beside(&stepped),
        (false, Err(LeaseTurnRefused::InRead)),
        "CONTROL: the application drives it"
    );
    world.end([driven, stepped]);
}
