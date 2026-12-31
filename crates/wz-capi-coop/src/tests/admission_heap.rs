// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listening session's link admission allocates once the session is open: nothing. The
//! admission its links ask while their handshakes run reserves, when the session opens, a row for
//! each link the session may hold, and each link keeps the node it names in place, so a link
//! taken off a port and admitted, two links to one node that cross, and a link past the rows take
//! no memory of the heap. The allocations counted are the calling thread's.

use wz_session_core::link_admission::LinkLease;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::WhatAmI;

use super::redial_heap::counted;
use super::sim::{Sim, SESSION_HOST};
use super::{admitting, client_config, config_zid};
use crate::CoopConfig;

/// A node whose zid is a lower number than the session's (`0xa1` four times).
const LOWER: [u8; 1] = [0x01];

/// The zid of the `at`-th node that dials the session: none is `LOWER`, as each has a second
/// byte that is not zero.
fn dialler(at: usize) -> [u8; 4] {
    let at = u32::try_from(at).expect("a session's links fit in 32 bits");
    at.saturating_add(0x100).to_le_bytes()
}

/// The admission of a listening session whose `link-admission` policy is on, asked as its links'
/// handshakes ask it, admits a link from each of as many nodes as it has rows, refuses the one
/// past them, and judges two links to one node that cross (the session dials a node that dials it
/// at once: the link the lower zid dialled waits for the end of the session's own dial, refused
/// where the dial came up and admitted where it did not), all with no memory of the heap. Turned
/// red by an admission whose rows grow when a link takes one, by a judgement that collects the
/// links that wait in memory of its own, or by a lease that copies the node it names out of the
/// handshake.
#[test]
fn a_listening_sessions_admission_takes_no_memory_once_it_is_open() {
    let sim = Sim::new(0x5eed_ad01);
    let config = listening();
    let rows = config.shape().links().expect("a session the build admits");
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, admitting(), crate::OpenKeyIds::none())
        .expect("the session opens");
    let admission = engine.link_admission();
    let spelled = |bytes: &[u8]| SessionZid::new(bytes).expect("a zid");
    let zids: Vec<SessionZid> = (0..rows).map(|at| spelled(&dialler(at))).collect();
    let past = spelled(&dialler(rows));
    let lower = spelled(&LOWER);
    let mut held = Vec::with_capacity(rows);
    let mut admitted = 0usize;
    let mut past_refused = false;
    let mut crossings = [Crossing::default(); 2];

    let allocations = counted(|| {
        for zid in &zids {
            let mut lease = LinkLease::placed(admission, false);
            if lease.reserve(Some(zid)) {
                admitted += 1;
            }
            held.push(lease);
        }
        let mut refused = LinkLease::placed(admission, false);
        past_refused = !refused.reserve(Some(&past));
        drop(refused);
        held.clear();

        for (dial_comes_up, crossing) in [true, false].into_iter().zip(&mut crossings) {
            let mut dial = LinkLease::placed(admission, true);
            let mut inbound = LinkLease::placed(admission, false);
            crossing.dial_reserved = dial.reserve(Some(&lower));
            crossing.inbound_waited = !inbound.reserve(Some(&lower)) && inbound.waits();
            if dial_comes_up {
                crossing.dial_kept = dial.confirm();
            } else {
                dial.release();
            }
            crossing.inbound_admitted = inbound.reserve(Some(&lower));
            crossing.inbound_waits_on = inbound.waits();
        }
    });

    assert_eq!(
        allocations, 0,
        "admitting, judging and refusing links takes no memory of the heap"
    );
    assert_eq!(
        admitted, rows,
        "CONTROL: a link from each of as many nodes as the rows is admitted"
    );
    assert!(past_refused, "CONTROL: the link past the rows is refused");
    let waited = Crossing {
        dial_reserved: true,
        inbound_waited: true,
        ..Crossing::default()
    };
    assert_eq!(
        crossings,
        [
            Crossing {
                dial_kept: true,
                ..waited
            },
            Crossing {
                inbound_admitted: true,
                ..waited
            },
        ],
        "CONTROL: the lower node's link waits for the session's dial, and its end answers it"
    );
}

/// What the admission answered two links to one node that cross.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Crossing {
    dial_reserved: bool,
    /// The node's link was let through neither past the dial nor refused.
    inbound_waited: bool,
    dial_kept: bool,
    /// The node's link was let through once the dial ended.
    inbound_admitted: bool,
    /// The node's link still waits past the dial's end.
    inbound_waits_on: bool,
}

/// A session that listens on a port of the simulated world.
fn listening() -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{SESSION_HOST}:7447")])
}

/// A listening session's admission lies in the session's own arena. Turned red by an admission
/// made anywhere but the place its plan laid out for it.
#[test]
fn a_listening_sessions_admission_lies_in_its_own_arena() {
    let sim = Sim::new(0x5eed_ad02);
    let engine = sim.open_ip(listening());
    let admission = engine.link_admission();
    assert!(
        engine.arena_holds(admission.place()),
        "the admission lies in the arena"
    );
}
