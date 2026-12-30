// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session sends on a datagram link whose program's stack is full. The program answers a
//! send it has no room for with a would-block, and the session makes that send again, with the same
//! bytes, once the program says the link is writable: nothing of the session's is lost for it and
//! nothing is sent before it, as on a stream's link. The sessions are driven by the program's own
//! steps, so none of their sends can wait for the room.

use super::*;

/// Where the session reported on listens for datagrams.
const DATAGRAMS_AT: &str = "udp/192.0.2.9:7447";

/// The session reported on, listening for datagrams, and one peer that dials it.
fn world() -> World {
    let mut world = alone();
    world.joins(None);
    world
}

/// The session reported on, which no peer dialled yet.
fn alone() -> World {
    World::listening(
        DATAGRAMS_AT,
        1,
        client_config().limits,
        SessionPolicy::defaults(),
        true,
        None,
        READ_MS,
    )
}

/// The place of the one peer among the sessions of the [`Net`].
const PEER: usize = SUBJECT + 1;

/// A put the program has no room for is sent once it has, whole and before the puts after it: the
/// one it refused is the link's to send again, and the next is refused for room, to be made again.
/// The CONTROL is that nothing is heard while it is full. Turned red by a link that loses what the
/// program refuses (`Opening::holding`).
#[test]
fn a_put_a_full_stack_refuses_is_sent_once_it_has_room_and_in_its_order() {
    let world = world();
    let heard = world.subscribed();
    world.net.take_only(PEER, 0);
    let peer = &world.peers[0];
    assert!(peer.try_put(&[1]), "the put is taken: the link keeps it");
    assert!(!peer.try_put(&[2]), "the link has no room behind it");
    for _ in 0..4 {
        let _ = peer.step();
        let _ = world.subject.step();
    }
    assert!(
        heard.lock().unwrap().is_empty(),
        "CONTROL: the stack is full"
    );
    world.net.take_again(PEER);
    world.settles("the refused put to arrive", |_| {
        *heard.lock().unwrap() == [1]
    });
    assert!(peer.try_put(&[2]), "the link has room again");
    world.settles("the put after it to arrive", |_| {
        *heard.lock().unwrap() == [1, 2]
    });
}

/// A put in fragments whose first one alone the program has room for goes on from where it
/// stopped once it has room again, and is heard once and whole. The CONTROL is the same put made
/// with room for all of it. Turned red by a link that loses what the program refuses.
#[test]
fn a_put_in_fragments_a_full_stack_stops_goes_on_where_it_stopped() {
    /// Longer than two of the sessions' batches, so it crosses in three fragments.
    const LONG: usize = 2_500;
    let world = world();
    let heard = world.subscribed();
    let peer = &world.peers[0];
    assert!(peer.try_put(&[6; LONG]), "CONTROL: room for all of it");
    world.settles("it to arrive", |_| *heard.lock().unwrap() == [6]);
    world.net.take_only(PEER, 1);
    assert!(!peer.try_put(&[7; LONG]), "the stack takes one fragment");
    world.net.take_again(PEER);
    for _ in 0..STEPS {
        peer.steps_until_not_due("the fragment kept");
        if peer.try_put(&[7; LONG]) {
            break;
        }
    }
    world.settles("the put to arrive", |_| *heard.lock().unwrap() == [6, 7]);
}

/// The link's KeepAlive that a stack full for longer than a tick has no room for waits for that room:
/// the session asks for no step at once meanwhile, loses no frame for it however often it is
/// stepped, and goes on once the stack has room. The CONTROL is that the link keeps no more behind
/// what the program refused. Turned red by an owed KeepAlive that waits for room read as due at once
/// (`SessionLinkActions::keep_alive_kept_out`), and by one counted as a frame the link did not write
/// (`Handover::to`).
#[test]
fn a_keep_alive_a_full_stack_has_no_room_for_asks_for_no_step_at_once_and_loses_nothing() {
    let world = world();
    let heard = world.subscribed();
    world.net.take_only(PEER, 0);
    let peer = &world.peers[0];
    let kept = (0..STEPS).take_while(|_| peer.try_put(&[1])).count();
    assert!(kept < STEPS, "CONTROL: the link is full");
    #[cfg(feature = "link-facts")]
    let lost = || peer.engine.session_link_counts().frames_lost_this_life;
    #[cfg(feature = "link-facts")]
    let before = lost();
    // The puts spoke in the tick that ends first, and nothing does in the one after it.
    for _ in 0..8 {
        world.clock.advance_ms(1_000);
        world.subject.steps_until_not_due("the session it dialled");
        peer.steps_until_not_due("a KeepAlive with no room");
    }
    #[cfg(feature = "link-facts")]
    assert_eq!(lost(), before, "a KeepAlive that waits for room is no loss");
    assert!(heard.lock().unwrap().is_empty(), "CONTROL: still full");
    world.net.take_again(PEER);
    world.settles("what the link kept to arrive", |_| {
        heard.lock().unwrap().len() == kept
    });
    assert_eq!(peer.engine.faces_up(), 1, "the link stands");
}

/// The first message of a dial that the program has no room for is sent once it has, and the link
/// comes up. The CONTROL is that it does not while the stack is full. Turned red by a link that
/// loses what the program refuses, or by one told no time before it is established
/// (`transport_tx::keeps_frames`).
#[test]
fn a_dial_whose_first_message_a_full_stack_refuses_comes_up_once_it_has_room() {
    let mut world = alone();
    world.net.take_only(PEER, 0);
    world.dials(None);
    for _ in 0..4 {
        let _ = world.peers[0].step();
        let _ = world.subject.step();
    }
    assert_eq!(world.subject.engine.faces_up(), 0, "CONTROL: nothing left");
    world.net.take_again(PEER);
    world.settles("the link to come up", |world| {
        world.subject.engine.faces_up() == 1
    });
}
