// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What stack a planner on the heap takes, answered by the kernel: a thread of a stated stack
//! makes one or dies on the guard page.
#![cfg(all(feature = "alloc", feature = "session-unicast"))]

use wz_session_core::locator_directory::DirectoryZid;
use wz_session_core::peer_connection::PeerConnectionState;
use wz_session_core::peer_planner::{PeerAction, PeerPlanner, PeerPorts};

/// A planner that holds its rows inline for as many peers as a host is asked to hold.
type Planner = PeerPlanner<DirectoryZid, u64, 256, 512>;

/// A host that dials every peer.
struct Host;

impl PeerPorts<DirectoryZid> for Host {
    type Target = ();

    fn dialable(&self, _key: &DirectoryZid) -> Option<()> {
        Some(())
    }

    fn retry_wait_ms(&mut self, _key: &DirectoryZid) -> u64 {
        0
    }

    fn retry_restart(&mut self, _key: &DirectoryZid) {}
}

/// A planner is made in its block of the heap and never as a value: a thread whose whole stack is
/// one planner's size makes one, dials a peer with it and lets go of it. Turned red, as an aborted
/// test process, by a planner built on the stack and moved to the heap.
///
/// The join ends: the thread runs the calls and waits for nothing.
#[test]
fn a_planner_is_made_and_dials_in_less_stack_than_one_planner() {
    std::thread::Builder::new()
        .stack_size(core::mem::size_of::<Planner>())
        .spawn(|| {
            let peer = [0xa1; 16];
            let mut planner = Planner::try_boxed().expect("the heap has room");
            let mut dialled = 0;
            planner
                .open(peer, &mut Host, &mut 0, &mut |action| {
                    dialled += usize::from(matches!(action, PeerAction::Dial { .. }));
                })
                .expect("a row for the peer");
            assert_eq!(dialled, 1);
            assert_eq!(planner.state(&peer), Some(PeerConnectionState::Connecting));
        })
        .expect("spawn the planner's thread")
        .join()
        .expect("the planner is made inside one planner's stack");
}
