// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Congestion control at the engine: a publish that may be dropped is not held behind one that
//! may not. A blocking publish holds the session while it waits for room on its link, up to
//! `wait_before_close`; a droppable one beside it asks the links for room itself, with nothing of
//! the session held, and is dropped within its own `wait_before_drop`, as zenoh bounds the two
//! (`commons/zenoh-config/src/defaults.rs` @ `wait_before_drop: 1000,` and
//! `commons/zenoh-config/src/defaults.rs` @ `wait_before_close: 5000000,`). It is dropped on the
//! faces the holder waits on and on no other, as each of zenoh's transports drops on its own
//! queue: the session's other faces are still sent it.
//!
//! The tests of a session run in the simulated world (`tests::sim`) under each seed of its list:
//! a full link is a stream whose room the world withholds, and a publish made beside another is made
//! inside the other's wait, on the test's own thread, so the time each took is the session's
//! clock and the interleaving is the script's.

// The stack whose rooms the tests of a held session ask serves no test of a build that asks none.
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use core::ptr::NonNull;
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use std::sync::Arc;

#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};

#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use crate::arena::{AllocatorMemory, AnyMemory, SessionArena};
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use crate::engine::RoomPlace;
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use crate::engine::{LinkRooms, Room, RoomPlaces};
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use wz_session_core::bounded::Arena;
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
use wz_session_core::face_send::Holder;

/// One face's handle in a test stack: the room it answers, as the test set it, and how long each
/// ask of it was for.
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
struct Face {
    handle: usize,
    room: bool,
    asked: Vec<u64>,
    /// How many sleeps named it.
    slept_on: usize,
}

/// The waits of a test stack: its faces' handles.
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
#[derive(Clone, Default)]
struct Answers(Arc<wz_host_sync::Mutex<Vec<Face>>>);

#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
impl Answers {
    /// A face's handle, `handle`, whose room answers `room`.
    fn face(&self, handle: usize, room: bool) -> WaitOn {
        self.0.lock().push(Face {
            handle,
            room,
            asked: Vec::new(),
            slept_on: 0,
        });
        WaitOn::Socket(handle)
    }

    /// How long each ask of `handle` was for.
    fn asked(&self, handle: usize) -> Vec<u64> {
        self.0
            .lock()
            .iter()
            .find(|face| face.handle == handle)
            .map(|face| face.asked.clone())
            .unwrap_or_default()
    }

    /// How long the first ask of `handle` was for.
    #[cfg(wz_held_waits)]
    fn first_ask(&self, handle: usize) -> Option<u64> {
        self.asked(handle).first().copied()
    }

    /// How many sleeps named `handle`.
    #[cfg(all(wz_held_waits, wz_waits_beside, wz_behind_waiters))]
    fn slept_on(&self, handle: usize) -> usize {
        let faces = self.0.lock();
        let face = faces.iter().find(|face| face.handle == handle);
        face.map_or(0, |face| face.slept_on)
    }
}

/// How long a wait of `wait_us` asks a link for first: nothing where another thread may end the link,
/// as the wait then sleeps between its looks, and all of it in a build of one thread.
#[cfg(wz_held_waits)]
const fn look(wait_us: u64) -> u64 {
    if cfg!(feature = "threads") {
        0
    } else {
        wait_us
    }
}

/// The links of a test's rooms as their session holds them for a wait: how many holds were given and
/// let go of, and a clock that each reading moves on.
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
#[derive(Default)]
struct Links {
    #[cfg(wz_waits_beside)]
    refuses: bool,
    #[cfg(wz_waits_beside)]
    holds: core::cell::Cell<usize>,
    #[cfg(wz_waits_beside)]
    lets_go: core::cell::Cell<usize>,
    #[cfg(all(wz_waits_beside, wz_behind_waiters))]
    now_us: core::cell::Cell<u64>,
}

#[cfg(all(wz_held_waits, wz_waits_beside, wz_behind_waiters))]
impl Links {
    /// Links a wait may hold, or none of which it may.
    fn refusing(refuses: bool) -> Self {
        Self {
            refuses,
            ..Self::default()
        }
    }

    /// How many holds were given, and how many let go of.
    fn counts(&self) -> (usize, usize) {
        (self.holds.get(), self.lets_go.get())
    }
}

#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
impl crate::engine::LinkHolds for Links {
    #[cfg(wz_waits_beside)]
    fn hold_link(&self, _at: usize) -> bool {
        if !self.refuses {
            self.holds.set(self.holds.get() + 1);
        }
        !self.refuses
    }

    #[cfg(wz_waits_beside)]
    fn let_go_link(&self, _at: usize) {
        self.lets_go.set(self.lets_go.get() + 1);
    }

    #[cfg(all(wz_waits_beside, wz_behind_waiters))]
    fn clock_us(&self) -> Option<u64> {
        self.now_us.set(self.now_us.get() + 250);
        Some(self.now_us.get())
    }
}

#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
impl LinkWaits for Answers {
    type Wake = wz_runtime_coop::session_drive::StackWake;

    fn wait(&self, on: &[LinkWait], _timeout_us: u64) {
        for face in self.0.lock().iter_mut() {
            let named = |wait: &LinkWait| wait.on == WaitOn::Socket(face.handle);
            face.slept_on += usize::from(on.iter().any(named));
        }
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        let WaitOn::Socket(handle) = on else {
            return true;
        };
        let mut faces = self.0.lock();
        match faces.iter_mut().find(|face| face.handle == handle) {
            Some(face) => {
                face.asked.push(timeout_us);
                face.room
            }
            None => true,
        }
    }
}

/// `count` places of the table of rooms lent from an arena the test leaks, as the open lends them
/// where it lays them out: as many as a build has faces where it has fewer.
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
fn places(count: usize) -> RoomPlaces {
    let count = count.min(crate::arena::MAX_FACE_SETS);
    let bytes =
        Arena::table_bytes::<Option<RoomPlace>>(count).expect("places the address space holds");
    let arena: &'static mut SessionArena = Box::leak(Box::new(
        SessionArena::of_bytes(bytes, AnyMemory::of(&AllocatorMemory))
            .expect("the host has the memory"),
    ));
    arena
        .arena_mut()
        .lend(count)
        .expect("the arena has the places")
}

/// The rooms of a session over a stack whose waits are `answers`: four places, or the one of a
/// build that takes no face beside its dial role's, which holds no more.
#[cfg(any(feature = "group", feature = "listen", wz_held_waits))]
fn rooms<W: LinkWaits + Clone>(answers: &W) -> Box<LinkRooms<W>> {
    let places = places(crate::arena::MAX_FACE_SETS.min(4));
    let mut place = Box::<LinkRooms<W>>::new_uninit();
    // SAFETY: the box's place is valid for writes of the rooms, which stay there.
    unsafe {
        LinkRooms::init_at(
            NonNull::from(&mut *place).cast::<LinkRooms<W>>(),
            || answers.clone(),
            places,
        );
        place.assume_init()
    }
}

/// An open writes no place of the table of rooms, however many faces it has room for: a face that
/// takes a place writes the ones before it free and its own, and none past it. Turned red by
/// rooms made with their places written, or by a face that writes the table whole.
#[cfg(any(feature = "group", feature = "listen"))]
#[test]
fn an_open_writes_no_place_of_the_rooms() {
    const UNWRITTEN: u8 = 0xa5;
    const FACES: usize = 4;
    let size = core::mem::size_of::<Option<RoomPlace>>();
    let mut lent = places(FACES);
    let at = lent.as_mut_ptr().cast::<u8>();
    // SAFETY: the rows are the lent table's, which holds none of them yet, in an arena the test
    // leaked.
    unsafe { at.write_bytes(UNWRITTEN, FACES * size) };
    let answers = Answers::default();
    let mut place = Box::<LinkRooms<Answers>>::new_uninit();
    // SAFETY: the box's place is valid for writes of the rooms, which stay there.
    let rooms = unsafe {
        LinkRooms::init_at(
            NonNull::from(&mut *place).cast::<LinkRooms<Answers>>(),
            || answers.clone(),
            lent,
        );
        place.assume_init()
    };
    let unwritten_from = |row: usize| {
        (row * size..FACES * size).all(|byte| {
            // SAFETY: a byte of a row that nothing but the write above is to have written, in memory
            // that stands.
            unsafe { at.add(byte).read() == UNWRITTEN }
        })
    };
    assert!(unwritten_from(0), "the open wrote a place");
    rooms.forget(1);
    assert!(unwritten_from(0), "a place no face took was freed");
    rooms.hold(1, answers.face(10, true));
    assert!(unwritten_from(2), "a place past the face's was written");
    rooms.hold(0, answers.face(20, true));
    assert!(unwritten_from(2), "the place before it was there to take");
}

/// The places of the faces `room` names congested, or `None` for another answer.
#[cfg(wz_held_waits)]
fn congested(room: Room) -> Option<Vec<usize>> {
    match room {
        Room::Congested(set) => Some((0..64).filter(|at| set.contains(*at)).collect()),
        _ => None,
    }
}

/// A session none of whose links gives a wait cannot be asked: the publish waits for the session.
#[cfg(wz_held_waits)]
#[test]
fn a_session_whose_links_give_no_wait_is_not_asked() {
    assert_eq!(
        rooms(&Answers::default()).within(1_000, &Links::default()),
        Room::Unasked
    );
}

/// Each link that is up is asked, for the wait it is handed, and one that takes no bytes within it
/// is the congestion; with room on every link, whoever holds the session is not waiting on one.
#[cfg(wz_held_waits)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn each_link_is_asked_and_one_without_room_is_congestion() {
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, true));
    assert_eq!(
        rooms.within(1_234, &links),
        Room::Free,
        "CONTROL: one link with room"
    );
    assert_eq!(answers.first_ask(10), Some(look(1_234)));

    rooms.hold(1, answers.face(20, false));
    assert_eq!(
        congested(rooms.within(1_234, &links)),
        Some(vec![1]),
        "the second face's place"
    );
    assert_eq!(
        answers.first_ask(20),
        Some(look(1_234)),
        "the full link was asked"
    );
}

/// The congestion is the faces without room and no other: a face with room beside a full one is
/// not dropped on. The first face without room spends the wait, and the faces asked after it are
/// asked without one, so the publish spends one deadline however many faces the session has.
#[cfg(wz_held_waits)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn only_the_faces_without_room_are_the_congestion() {
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, true));
    rooms.hold(2, answers.face(30, false));
    assert_eq!(congested(rooms.within(1_000, &links)), Some(vec![0, 2]));
    assert_eq!(
        answers.first_ask(10),
        Some(look(1_000)),
        "the first spends the wait"
    );
    assert_eq!(
        answers.asked(20),
        [0],
        "a face asked after the wait was spent is asked without one"
    );
    assert_eq!(answers.asked(30), [0]);
}

/// A close's rest for room makes no wait of the stack's where the table rang since the look it follows:
/// what was waited for may have gone, and its bound is no look. The CONTROL is the wait it makes where
/// nothing rang. Turned red by a rest that does not ask the count its caller read
/// (`LinkRooms::rest_in_stack`).
#[cfg(all(wz_held_waits, wz_waits_beside, wz_behind_waiters, feature = "group"))]
#[test]
fn a_rest_rung_for_since_its_look_makes_no_wait() {
    for rung in [false, true] {
        let answers = Answers::default();
        let rooms = rooms(&answers);
        rooms.hold(0, answers.face(10, false));
        let seen = rooms.rings_now();
        if rung {
            rooms.ring();
        }
        let mut on = crate::engine::WaitsOf::<2>::new_static();
        assert!(on.push(LinkWait::room(WaitOn::Socket(10))).is_ok());
        let moved = rooms.rest_in_stack(seen, &mut on, 1_000_000);
        assert!(moved || !rung, "rung: {rung}");
        assert_eq!(answers.slept_on(10), usize::from(!rung), "rung: {rung}");
    }
}

/// A wait behind a full link holds it from its first look to its last, naming its socket in each sleep,
/// and lets go of it once: the end of the link meanwhile closes the socket after the wait
/// (`HeldLinks`). One that cannot be held is asked while its end cannot come, and no sleep names it.
/// Turned red by a sleep that names a socket the wait does not hold, or by a hold kept or let go of twice.
#[cfg(all(wz_held_waits, wz_waits_beside, wz_behind_waiters))]
#[test]
fn a_wait_names_a_links_socket_only_while_it_holds_the_link() {
    for refuses in [false, true] {
        let answers = Answers::default();
        let (rooms, links) = (rooms(&answers), Links::refusing(refuses));
        rooms.hold(0, answers.face(10, false));
        assert_eq!(
            congested(rooms.within_face(0, 1_000, &links)),
            Some(vec![0])
        );
        assert_eq!(answers.slept_on(10) > 0, !refuses, "refused: {refuses}");
        assert!(answers.asked(10).len() > 1, "CONTROL: looked at again");
        assert!(
            answers.asked(10).iter().all(|&us| us == 0),
            "asked without a wait"
        );
        let (holds, lets_go) = links.counts();
        assert_eq!((holds, lets_go), if refuses { (0, 0) } else { (1, 1) });
    }
}

/// A group between two joins names nothing: the socket of the join it left is not asked, and the next
/// join's is. Turned red by a place that keeps the name of a socket closed (`LinkRooms::unname`).
#[cfg(all(feature = "group", feature = "threads", wz_held_waits))]
#[test]
fn a_group_between_two_joins_is_asked_for_nothing() {
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, false));
    rooms.unname(0);
    assert_eq!(rooms.within_face(0, 1_000, &links), Room::Unasked);
    assert_eq!(rooms.within(1_000, &links), Room::Unasked);
    assert!(answers.asked(10).is_empty(), "the socket it left was asked");
    rooms.hold(0, answers.face(11, true));
    assert_eq!(rooms.within_face(0, 1_000, &links), Room::Free);
}

/// Under the pico profile a publish that finds the session held by another publish sending on a
/// face is a congestion drop at once on that face, as pico's try-lock drops the message behind a
/// transmit lock another send holds: no link is asked for room, though one has room to give, and
/// the drop names the face the holder sends on and no other. A session held by a publish between
/// its sends is tried again, and one held by what is not a publish (a read step, a timer) is waited
/// for, blocked, with nothing asked either. Under zenoh's profile the same publish asks the link.
#[cfg(wz_held_waits)]
#[test]
fn under_the_pico_profile_a_held_session_drops_without_asking() {
    use wz_session_core::session_init_params::HeldDrop;
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, true));
    assert_eq!(
        rooms.for_held(
            HeldDrop::DropAtOnce,
            Holder::Sending(7),
            1_000,
            None,
            &links
        ),
        Room::Held(7)
    );
    assert_eq!(
        rooms.for_held(HeldDrop::DropAtOnce, Holder::Publish, 1_000, None, &links),
        Room::Free,
        "a publish between its sends is tried again"
    );
    assert_eq!(
        rooms.for_held(HeldDrop::DropAtOnce, Holder::Step, 1_000, None, &links),
        Room::Stepping,
        "a holder that is not a publish is waited for"
    );
    assert!(answers.asked(10).is_empty(), "the link was asked for room");
    assert_eq!(
        rooms.for_held(HeldDrop::WaitForRoom, Holder::Step, 1_000, None, &links),
        Room::Free,
        "CONTROL: zenoh's profile asks the link"
    );
    assert_eq!(answers.first_ask(10), Some(look(1_000)));
}

/// A session held by a read working out its wait is tried again at once under either profile,
/// with no link asked for room: the read holds no send and lets go within its take, so zenoh's
/// profile has no room to ask after and pico's nothing to wait for blocked. CONTROL: zenoh's
/// profile behind a read step asks the link.
#[cfg(wz_held_waits)]
#[test]
fn a_session_held_by_a_read_working_out_its_wait_is_tried_again_without_asking() {
    use wz_session_core::session_init_params::HeldDrop;
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, true));
    for profile in [HeldDrop::DropAtOnce, HeldDrop::WaitForRoom] {
        assert_eq!(
            rooms.for_held(profile, Holder::Waiting, 1_000, None, &links),
            Room::Free,
            "{profile:?} tries the session again"
        );
    }
    assert!(answers.asked(10).is_empty(), "no link was asked for room");
    assert_eq!(
        rooms.for_held(HeldDrop::WaitForRoom, Holder::Step, 1_000, None, &links),
        Room::Free
    );
    assert_eq!(
        answers.first_ask(10),
        Some(look(1_000)),
        "CONTROL: behind a read step zenoh's profile asks the link"
    );
}

/// A leg that holds the send place of its one face answers behind a held session for that face
/// alone: under zenoh's profile it asks that face, and no other, for room, and is dropped on it
/// when it took none; under pico's it is dropped at once only behind a send on that face, and
/// tries the session again behind a send on another. CONTROL: a publish that holds no face asks
/// every face. Turned red by a leg that asks every face's room, where a full face it is not sent
/// on drops it, or by one dropped behind another face's send.
#[cfg(wz_held_waits)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_leg_held_alone_answers_for_its_own_face_behind_a_held_session() {
    use wz_session_core::session_init_params::HeldDrop;
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(11, true));
    assert_eq!(
        rooms.for_held(HeldDrop::WaitForRoom, Holder::Step, 1_000, Some(1), &links),
        Room::Free,
        "the leg's own face has room"
    );
    assert!(
        answers.asked(10).is_empty(),
        "the full face the leg is not sent on was asked"
    );
    assert_eq!(answers.first_ask(11), Some(look(1_000)));
    assert_eq!(
        congested(rooms.for_held(HeldDrop::WaitForRoom, Holder::Step, 1_000, Some(0), &links)),
        Some(vec![0]),
        "the leg's own face took no bytes"
    );
    assert_eq!(
        congested(rooms.for_held(HeldDrop::WaitForRoom, Holder::Step, 1_000, None, &links)),
        Some(vec![0]),
        "CONTROL: a publish that holds no face asks every face"
    );
    assert_eq!(
        rooms.for_held(
            HeldDrop::DropAtOnce,
            Holder::Sending(0),
            1_000,
            Some(1),
            &links
        ),
        Room::Free,
        "behind a send on another face the leg tries the session again"
    );
    assert_eq!(
        rooms.for_held(
            HeldDrop::DropAtOnce,
            Holder::Sending(1),
            1_000,
            Some(1),
            &links
        ),
        Room::Held(1),
        "behind a send on its own face the leg is dropped at once"
    );
}

/// A droppable publish whose face's send place another holder has answers as a leg behind a send
/// on that face: under zenoh's profile it asks that face alone for room and is dropped on it when
/// it took none, a place no face holds naming no wait; under pico's it is dropped on the face at
/// once, with no face asked. Turned red by `LinkRooms::for_held_place` reading the held place as
/// a holder other than a send on its own face, or asking past the leg's face. A build whose sends
/// wait for no room with a face's place held asks no held face place (`wz_put_marks`).
#[cfg(all(wz_put_marks, wz_held_waits))]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_held_face_place_answers_as_a_send_on_that_face() {
    use wz_session_core::session_init_params::HeldDrop;
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(11, true));
    assert_eq!(
        rooms.for_held_place(HeldDrop::DropAtOnce, 1, 1_000, &links),
        Room::Held(1),
        "pico's profile drops on the held face at once"
    );
    assert!(
        answers.asked(11).is_empty(),
        "pico's profile asked the held face for room"
    );
    assert_eq!(
        rooms.for_held_place(HeldDrop::WaitForRoom, 1, 1_000, &links),
        Room::Free,
        "the held face has room"
    );
    assert_eq!(answers.first_ask(11), Some(look(1_000)));
    assert!(
        answers.asked(10).is_empty(),
        "a full face the publish is not sent on was asked"
    );
    assert_eq!(
        congested(rooms.for_held_place(HeldDrop::WaitForRoom, 0, 1_000, &links)),
        Some(vec![0]),
        "the held face took no bytes"
    );
    assert_eq!(
        rooms.for_held_place(HeldDrop::WaitForRoom, 2, 1_000, &links),
        Room::Unasked,
        "a place no face holds names no wait"
    );
}

/// Without the held-conduit wait (`tx-held-wait`) every profile answers a held session as
/// zenoh-pico's: a publish behind another publish's send on its face is dropped at once, one
/// behind a publish between its sends or behind a read working out its wait tries again, one
/// behind a step waits for the session, a leg held alone is dropped only behind a send on its own
/// face, and no link is asked for room. Turned red by `for_held` asking a face's room in this
/// build, or answering zenoh's profile otherwise than pico's.
#[cfg(not(wz_held_waits))]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn without_the_held_wait_every_profile_answers_as_pico() {
    use wz_session_core::session_init_params::HeldDrop;
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(11, true));
    for profile in [HeldDrop::DropAtOnce, HeldDrop::WaitForRoom] {
        assert_eq!(
            rooms.for_held(profile, Holder::Sending(7), 1_000, None, &links),
            Room::Held(7),
            "{profile:?} behind a send"
        );
        assert_eq!(
            rooms.for_held(profile, Holder::Publish, 1_000, None, &links),
            Room::Free,
            "{profile:?} behind a publish between its sends"
        );
        assert_eq!(
            rooms.for_held(profile, Holder::Step, 1_000, None, &links),
            Room::Stepping,
            "{profile:?} behind a step"
        );
        assert_eq!(
            rooms.for_held(profile, Holder::Waiting, 1_000, None, &links),
            Room::Free,
            "{profile:?} behind a read working out its wait"
        );
        assert_eq!(
            rooms.for_held(profile, Holder::Sending(0), 1_000, Some(1), &links),
            Room::Free,
            "{profile:?} behind a send on another face"
        );
        assert_eq!(
            rooms.for_held(profile, Holder::Sending(1), 1_000, Some(1), &links),
            Room::Held(1),
            "{profile:?} behind a send on its own face"
        );
    }
    assert!(
        answers.asked(10).is_empty(),
        "the full face was asked for room"
    );
    assert!(
        answers.asked(11).is_empty(),
        "the face with room was asked for room"
    );
}

/// Without the held-conduit wait a publish whose face's send place another holder has is dropped
/// on that face at once under either profile, with no face asked for room, as zenoh-pico's try of
/// a transport's transmit lock fails while another send holds it. Turned red by
/// `LinkRooms::for_held_place` asking the face's room in this build, or answering otherwise than
/// a drop on the held face. A build whose sends wait for no room with a face's place held asks no
/// held face place (`wz_put_marks`).
#[cfg(all(wz_put_marks, not(wz_held_waits)))]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn without_the_held_wait_a_held_face_place_drops_at_once() {
    use wz_session_core::session_init_params::HeldDrop;
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(11, true));
    for profile in [HeldDrop::DropAtOnce, HeldDrop::WaitForRoom] {
        for (at, face) in [(0, 0), (1, 1), (2, 2)] {
            assert_eq!(
                rooms.for_held_place(profile, at, 1_000),
                Room::Held(face),
                "{profile:?} at place {at}"
            );
        }
    }
    assert!(
        answers.asked(10).is_empty(),
        "the full face was asked for room"
    );
    assert!(
        answers.asked(11).is_empty(),
        "the face with room was asked for room"
    );
}

/// A face whose link was lost is not asked: its handle is let go of with the link, and what is
/// left is a session with no wait to ask; a face's link made again names its handle anew, in place
/// of the one before. Turned red by a handle kept past its link, or held twice for one face.
#[cfg(wz_held_waits)]
#[test]
fn a_link_that_has_gone_is_not_asked() {
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, false));
    assert_eq!(
        congested(rooms.within(1_000, &links)),
        Some(vec![0]),
        "CONTROL: while it is up"
    );
    rooms.forget(0);
    assert_eq!(rooms.within(1_000, &links), Room::Unasked);
    rooms.hold(0, answers.face(11, false));
    rooms.hold(0, answers.face(12, true));
    assert_eq!(
        rooms.within(1_000, &links),
        Room::Free,
        "the face's last link alone"
    );
    rooms.forget(0);
    assert_eq!(rooms.within(1_000, &links), Room::Unasked);
}

/// A face's room lies at the face's own place, which its tables and its link keep, whatever
/// places are free before it: a drop on it names that place. Turned red by a room put at the
/// first free place of the table.
#[cfg(wz_held_waits)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_faces_room_lies_at_its_own_place() {
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(2, answers.face(20, false));
    assert_eq!(congested(rooms.within(1_000, &links)), Some(vec![2]));
    rooms.hold(9, answers.face(90, false));
    assert_eq!(
        congested(rooms.within(1_000, &links)),
        Some(vec![2]),
        "a place past the table holds no room"
    );
    assert!(answers.asked(90).is_empty());
}

/// A face keeps its place while it is up, and a publish dropped on a set read at one mark is sent
/// to the faces that held their places then and are not in it: one it was dropped on, and one
/// that takes a freed place after the drop, are passed over, as a transport that opened after a
/// publish is not sent it. A face that holds no place is named as every face, which drops the
/// publish on all. Turned red by a place reused without its mark, or a face with no place the set
/// leaves out.
#[cfg(all(wz_one_lock, wz_held_waits, any(feature = "listen", feature = "group")))]
#[test]
fn a_face_that_takes_a_place_after_a_drop_is_not_sent_it() {
    let answers = Answers::default();
    let (rooms, links) = (rooms(&answers), Links::default());
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, true));
    let Room::Congested(dropped) = rooms.within(1_000, &links) else {
        panic!("the first face is congested");
    };
    assert!(rooms.skips(&dropped, 0), "the face it was dropped on");
    assert!(!rooms.skips(&dropped, 1), "a face with room is sent it");
    rooms.forget(0);
    rooms.hold(0, answers.face(30, true));
    assert!(
        rooms.skips(&dropped, 0),
        "the face that took the first face's place came after the drop"
    );
    assert!(
        !rooms.skips(&rooms.dropped_on(1), 0),
        "CONTROL: a set read now owes it"
    );
    assert!(
        rooms.dropped_on(9).is_every(),
        "a face with no place is every face"
    );
}

/// A publish dropped on a set is owed to a face only where one holds a place outside the set,
/// taken before the set was read: with no face holding a place, or the one face that holds one in
/// the set, it is owed to none, and with a second face holding one before the drop it is owed to
/// that face; a face that takes a place after the drop is owed nothing. Turned red by an answer
/// that keeps a put for the others where no other face holds a place
/// (`LinkRooms::owes_any` read as `!DroppedOn::is_every`).
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
#[test]
fn a_put_dropped_on_each_face_holding_a_place_is_owed_to_none() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    assert!(
        !rooms.owes_any(&rooms.dropped_on(1)),
        "no face holds a place: the set is every face"
    );
    rooms.hold(1, answers.face(20, true));
    let alone = rooms.dropped_on(1);
    assert!(!alone.is_every(), "CONTROL: the set names the one face");
    assert!(
        !rooms.owes_any(&alone),
        "the one face that holds a place is the set"
    );
    rooms.hold(0, answers.face(10, true));
    assert!(
        !rooms.owes_any(&alone),
        "a face that took its place after the drop is owed nothing"
    );
    assert!(
        rooms.owes_any(&rooms.dropped_on(1)),
        "a second face that held its place when the set was read is owed it"
    );
}

/// The counts of the generations of the line of the face at place `at`.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
fn counted(
    rooms: &LinkRooms<Answers>,
    at: usize,
) -> (crate::engine::LineCount, crate::engine::LineCount) {
    let (first, second, _) = rooms.line_of(at);
    (first, second)
}

/// The set of the one place `at`.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
fn only(at: usize) -> crate::arena::DroppedOn {
    let mut set = crate::arena::DroppedOn::none(0);
    set.insert(at);
    set
}

/// A send that waits on the faces of `set`, standing in their lines.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
fn waiting_on<'r, W: LinkWaits>(
    rooms: &'r LinkRooms<W>,
    set: &crate::arena::DroppedOn,
) -> crate::engine::WaitingOnSet<'r, W> {
    let mut waiting = rooms.waiting();
    waiting.stand(set);
    waiting
}

/// A send that waits on two faces and is passed over on one of them alone is not passed over on
/// every one: it looks at its links for the room of the other. It is once it waits on the
/// first alone. The CONTROL is the send ahead of it there, which is passed over nowhere. Turned
/// red by a stand that answers for any face of its set, or for the faces it stood on before.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_send_passed_over_on_one_of_its_faces_is_not_passed_over_on_all() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, false));
    let mut ahead = waiting_on(&rooms, &only(0));
    assert!(!ahead.stand(&only(0)), "CONTROL: the send ahead is served");
    let mut both = only(0);
    both.insert(1);
    let mut later = waiting_on(&rooms, &both);
    assert!(!later.stand(&both), "its other face has no send ahead");
    assert!(later.stand(&only(0)), "passed over on all it waits on");
    assert_eq!(counted(&rooms, 1), (0, 0), "and out of the other's line");
}

/// A face's line serves its generations in turn: the first send that waits on a face is served,
/// one that comes while it waits counts in the next generation and is passed over there, and a
/// send in no line (a droppable one, or a first pass) is passed over on a face any send waits on.
/// The next generation is served once every send of the served one has gone, by its send (the
/// face left out of the next pass's set) or its expiry (the wait's end), and one of its own found
/// no room; a send of the next generation that gives up first leaves the served one served. The CONTROL is a face out of
/// every set, never waited on. Turned red by a generation served while the one before still
/// counts a send, one never served once that one is empty, or a count left past its send's end.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_faces_line_serves_its_generations_in_turn() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, false));
    rooms.hold(2, answers.face(30, false));
    let mut both = only(0);
    both.insert(1);
    let mut first = waiting_on(&rooms, &both);
    assert_eq!(rooms.line_of(0), (1, 0, false), "the first send is served");
    assert!(!first.stand(&both), "and passed over on neither face");
    assert!(
        rooms.behind(0, None) && rooms.behind(1, None),
        "a send in no line is passed over where a send waits"
    );
    assert!(!rooms.behind(2, None), "CONTROL: a face no send waits on");
    let mut later = waiting_on(&rooms, &only(0));
    let given_up = waiting_on(&rooms, &only(0));
    assert_eq!(
        rooms.line_of(0),
        (1, 2, false),
        "the sends that came while it waits count in the next generation"
    );
    assert!(later.stand(&only(0)), "and are passed over");
    drop(given_up);
    assert_eq!(
        rooms.line_of(0),
        (1, 1, false),
        "a send of the next generation that gives up first leaves the served one served"
    );
    assert!(later.stand(&only(0)));
    first.stand(&only(1));
    assert_eq!(
        rooms.line_of(0),
        (0, 1, false),
        "the first send's send on the face leaves its line to the next generation"
    );
    assert!(!later.stand(&only(0)), "which is passed over no more");
    assert_eq!(
        rooms.line_of(0),
        (0, 1, true),
        "and is served once its send found no room"
    );
    assert_eq!(
        rooms.line_of(1),
        (1, 0, false),
        "the first send still waits on its other face"
    );
    drop(first);
    assert_eq!(counted(&rooms, 1), (0, 0), "its expiry leaves that one");
    let mut after = waiting_on(&rooms, &only(0));
    assert_eq!(
        rooms.line_of(0),
        (1, 1, true),
        "a send that comes while the second generation is served counts in the first"
    );
    assert!(after.stand(&only(0)));
    drop(later);
    assert!(!after.stand(&only(0)), "and is passed over no more");
    assert_eq!(
        rooms.line_of(0),
        (1, 0, false),
        "served once that one is empty"
    );
    drop(after);
    assert_eq!(counted(&rooms, 0), (0, 0), "no send is left counted");
    assert!(!rooms.behind(0, None), "and none is passed over there");
}

/// A generation whose turn came holds back no send that comes after it until one of its sends
/// found no room: the sends it counts sleep then, passed over until that turn, on a link that may
/// have room. A send that comes and finds no room meanwhile joins it, and it is served. Once one
/// found none, a later send is held back behind it as behind any. CONTROL: the send ahead, which
/// found no room as it joined, holds back a later one. Turned red by a generation served as the
/// one before it empties (`FaceLine::leave`), or one never served (`RoomTable::stand`).
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_generation_asleep_on_its_turn_holds_back_no_later_send() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    let ahead = waiting_on(&rooms, &only(0));
    assert!(
        rooms.behind(0, None),
        "CONTROL: the send ahead holds back a later one"
    );
    let mut asleep = waiting_on(&rooms, &only(0));
    drop(ahead);
    assert_eq!(counted(&rooms, 0), (0, 1), "its generation is alone");
    assert!(
        !rooms.behind(0, None),
        "and holds back no send until one of its own found no room"
    );
    let mut beside = waiting_on(&rooms, &only(0));
    assert_eq!(
        rooms.line_of(0),
        (0, 2, false),
        "a send that comes meanwhile joins it"
    );
    assert!(!beside.stand(&only(0)) && !asleep.stand(&only(0)));
    assert_eq!(
        rooms.line_of(0),
        (0, 2, true),
        "which is served once that send looked and found no room"
    );
    assert!(
        rooms.behind(0, None),
        "and a later one is held back from then on"
    );
    let after = waiting_on(&rooms, &only(0));
    assert_eq!(rooms.line_of(0), (1, 2, true), "in the next generation");
    drop(beside);
    assert!(
        rooms.behind(0, None),
        "for as long as one that looked waits"
    );
    drop(asleep);
    assert_eq!(counted(&rooms, 0), (1, 0), "the send after alone");
    drop(after);
    assert_eq!(counted(&rooms, 0), (0, 0), "no send is left counted");
}

/// A send passed over for the one ahead, which left before the send stood in the line, has looked at
/// no link: its stand serves no generation that counts a send asleep, so a later send is held back
/// by none. The steps are those of two threads in the one order that shows it: the question that
/// finds the send ahead, that send's end, the stand. CONTROL: once the send stood with none ahead
/// and stands again, it looked between the two and found no room, and a later send is held back.
/// Turned red by a generation served as a send joins it behind another (`RoomTable::stand`).
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_send_passed_over_that_stands_once_the_one_ahead_left_has_no_sleeper_served() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    let ahead = waiting_on(&rooms, &only(0));
    assert!(
        rooms.behind(0, None),
        "the send's first pass is passed over for the one ahead"
    );
    let asleep = waiting_on(&rooms, &only(0));
    drop(ahead);
    let mut passed_over = waiting_on(&rooms, &only(0));
    assert_eq!(counted(&rooms, 0), (0, 2), "it stands beside the sleeper");
    assert!(
        !rooms.behind(0, None),
        "and neither, having looked at no link, holds back a later send"
    );
    assert!(!passed_over.stand(&only(0)), "no send is ahead of it");
    assert!(
        rooms.behind(0, None),
        "CONTROL: a send that looked and found no room holds back a later one"
    );
    drop(passed_over);
    drop(asleep);
    assert_eq!(counted(&rooms, 0), (0, 0), "no send is left counted");
}

/// A send held back on one of its faces at a stand serves its generation at its next stand on no
/// face where a sleeper counts beside it, though none is ahead of it there: the line keeps one flag
/// of whether its pass looked, not one for each face. CONTROL: once it stood with none ahead of it
/// on any face, its next stand serves its generation there, and a later send is held back. Turned
/// red by a look kept face by face, or a send held back on every face it waits on taken as looking.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_send_held_back_on_one_face_serves_no_sleeper_beside_it_on_another() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, false));
    let mut both = only(0);
    both.insert(1);
    let ahead = waiting_on(&rooms, &only(0));
    let gone = waiting_on(&rooms, &only(1));
    let asleep = waiting_on(&rooms, &only(1));
    let mut held = waiting_on(&rooms, &both);
    drop(gone);
    assert_eq!(counted(&rooms, 1), (0, 2), "it counts beside the sleeper");
    assert!(
        !held.stand(&both),
        "no send is ahead of it on its other face"
    );
    assert!(!held.stand(&both), "nor at its next stand");
    assert_eq!(
        rooms.line_of(1),
        (0, 2, false),
        "held back on the first face, it serves no generation on the other"
    );
    assert!(
        !rooms.behind(1, None),
        "so no sleeper there holds back a later send"
    );
    drop(ahead);
    assert!(
        !held.stand(&both),
        "CONTROL: no send is ahead of it on any face"
    );
    assert!(!held.stand(&both));
    assert_eq!(
        rooms.line_of(1),
        (0, 2, true),
        "and its next stand serves its generation"
    );
    assert!(
        rooms.behind(1, None),
        "CONTROL: a later send is held back there"
    );
    drop(held);
    drop(asleep);
    assert_eq!(counted(&rooms, 0), (0, 0), "no send is left counted");
    assert_eq!(counted(&rooms, 1), (0, 0));
}

/// The answers the session's reader holds for a link and the one that waits in its line take turns:
/// those held as that one comes to stand go first, as many as are held once the next of them left, then
/// the line's, and after an answer of it left those held by then. One the link keeps the chain of goes
/// before the line whoever's turn it was. The CONTROL is a put that waits, which is no answer. Turned red
/// by a turn the line never gets, or never gives back (`FaceLine::owed_left`, `answer_leaves`).
#[cfg(wz_replies_in_line)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn the_answers_held_for_a_link_and_the_one_in_its_line_take_turns() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    let put = waiting_on(&rooms, &only(0));
    rooms.owed_left(0, || 0);
    assert!(
        !rooms.line_goes_first(0) && !rooms.an_answer_waits(0),
        "CONTROL: a put's wait is no answer's"
    );
    let answer = || {
        let mut waiting = rooms.waiting();
        waiting.of_an_answer(true);
        waiting.stand(&only(0));
        waiting
    };
    let first = answer();
    let turn = || rooms.line_goes_first(0);
    assert!(rooms.an_answer_waits(0) && !turn(), "those held go first");
    rooms.owed_left(0, || 2);
    assert!(!turn(), "two are held still");
    // Held meanwhile, they wait for the line's turn.
    rooms.owed_left(0, || 9);
    assert!(!turn());
    rooms.owed_left(0, || 9);
    assert!(turn(), "then the line's");
    rooms.owed_goes_on(0);
    assert!(!turn(), "the link keeps the chain of one");
    rooms.owed_left(0, || 9);
    assert!(turn());
    let second = answer();
    assert!(turn(), "one more in the line");
    drop(first);
    assert!(
        rooms.an_answer_waits(0) && !turn(),
        "an answer of the line left: those held by then"
    );
    rooms.owed_left(0, || 0);
    assert!(turn());
    drop(second);
    assert!(!rooms.an_answer_waits(0) && !turn(), "none waits");
    drop(put);
    assert_eq!(counted(&rooms, 0), (0, 0), "no send is left counted");
}

/// A send asks the lines of the faces with no read of the table of rooms where no send stands in
/// any line, and reads the table where one does. No send waits: a send in no line is behind none
/// and no face is waited on, with the table not read; a send waits on the first face (the
/// CONTROL): it is behind there and on no other, the table read for each answer. Once the last
/// send in a line leaves it, by its end, its face's going or the session's end, the answers are
/// again behind none, and the table is not read for them. Turned red by a question that takes the
/// table's lock where no send stands in a line, or a summary of the lines left standing past the
/// last send's leaving.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_send_reads_no_table_where_no_send_stands_in_a_line() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, false));
    assert!(
        !rooms.behind(0, None) && !rooms.behind(1, None),
        "no send waits on either face"
    );
    #[cfg(any(wz_one_lock, wz_send_lock))]
    assert!(rooms.waited().is_empty(), "and no face is waited on");
    assert_eq!(rooms.table_reads(), 0, "the table is not read for it");
    let waiting = waiting_on(&rooms, &only(0));
    assert!(
        rooms.behind(0, None),
        "CONTROL: a send waits on the first face"
    );
    assert!(!rooms.behind(1, None), "and on no other");
    assert_eq!(
        rooms.table_reads(),
        2,
        "CONTROL: the table is read for each"
    );
    drop(waiting);
    let reads = rooms.table_reads();
    assert!(!rooms.behind(0, None), "the send's end ends its wait");
    let gone = waiting_on(&rooms, &only(1));
    rooms.forget(1);
    assert!(
        !rooms.behind(1, None),
        "the face's going ends the wait on it"
    );
    let ended = waiting_on(&rooms, &only(0));
    rooms.forget(0);
    assert!(
        !rooms.behind(0, None),
        "the last face's going ends its wait"
    );
    #[cfg(any(wz_one_lock, wz_send_lock))]
    assert!(rooms.waited().is_empty(), "and no face is waited on");
    assert_eq!(
        rooms.table_reads(),
        reads,
        "no answer after the last send left a line read the table"
    );
    drop(gone);
    drop(ended);
    assert!(!rooms.behind(0, None) && !rooms.behind(1, None));
    assert_eq!(
        rooms.table_reads(),
        reads,
        "nor after the waits that outlived their faces"
    );
}

/// The lines of a session's faces end with them: a face's place let go of (its link lost, or the
/// session closed) holds none of the counts of the sends that waited on it, a send's end counts
/// nothing out of the line of a face that took the place since, and a send that comes after is
/// served. The CONTROL is the face's line before it goes: a send waits there. Turned red by a
/// count kept past its face, or one a send counts out of a later face's line.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_faces_line_ends_with_the_face() {
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, false));
    let waiting = waiting_on(&rooms, &only(0));
    let behind = waiting_on(&rooms, &only(0));
    assert_eq!(rooms.line_of(0), (1, 1, false), "CONTROL: two sends wait");
    rooms.forget(0);
    rooms.hold(0, answers.face(30, false));
    assert_eq!(
        counted(&rooms, 0),
        (0, 0),
        "the face's going ended its line"
    );
    let mut next = waiting_on(&rooms, &only(0));
    assert!(!next.stand(&only(0)), "a send that comes after is served");
    drop(waiting);
    drop(behind);
    assert_eq!(
        rooms.line_of(0),
        (1, 0, false),
        "the earlier sends' ends count nothing out of the later face's line"
    );
    let on_one = waiting_on(&rooms, &only(1));
    rooms.forget(1);
    assert_eq!(
        counted(&rooms, 1),
        (0, 0),
        "the other face's going ends its line"
    );
    drop(on_one);
    drop(next);
}

/// A send that would count past [`LINE_SENDS`](crate::engine::LINE_SENDS) in a face's generation
/// waits outside every line, as a blocking send waited before there were lines: it counts in no
/// line, the one it joined before the full one included, and is passed over on no face, the full
/// one included. CONTROL: a send that comes while the next generation has room counts in it.
/// Turned red by a count that wraps past its word, or a full line that keeps the send in a line.
#[cfg(wz_behind_waiters)]
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_send_past_a_full_generation_waits_outside_every_line() {
    use crate::engine::LINE_SENDS;
    let answers = Answers::default();
    let rooms = rooms(&answers);
    rooms.hold(0, answers.face(10, false));
    rooms.hold(1, answers.face(20, false));
    let served = waiting_on(&rooms, &only(1));
    let mut next = Vec::new();
    for _ in 1..LINE_SENDS {
        next.push(waiting_on(&rooms, &only(1)));
    }
    assert_eq!(
        rooms.line_of(1),
        (1, LINE_SENDS - 1, false),
        "CONTROL: the next generation counts each send while it has room"
    );
    next.push(waiting_on(&rooms, &only(1)));
    assert_eq!(
        rooms.line_of(1),
        (1, LINE_SENDS, false),
        "the next generation is full"
    );
    let mut both = only(0);
    both.insert(1);
    let mut outside = waiting_on(&rooms, &both);
    assert_eq!(
        rooms.line_of(1),
        (1, LINE_SENDS, false),
        "the send past it counts in no generation"
    );
    assert_eq!(
        counted(&rooms, 0),
        (0, 0),
        "nor in the line it joined before the full one"
    );
    assert!(
        !outside.stand(&both),
        "and it is passed over on no face, the full one included"
    );
    drop(outside);
    assert_eq!(
        rooms.line_of(1),
        (1, LINE_SENDS, false),
        "its end counts nothing out"
    );
    drop(next);
    drop(served);
    assert_eq!(counted(&rooms, 1), (0, 0));
}

/// A send with nothing to do sleeps until what it waits for moves, and no longer: the model's clock moves only where every thread of a run sleeps, so a wake lost in any
/// schedule is a sleep to its bound, an hour here.
#[cfg(all(
    wz_behind_waiters,
    any(feature = "listen", feature = "group"),
    feature = "model"
))]
mod searches {
    use super::*;
    use crate::engine::{NamedWaits, WaitingOnSet};
    use std::sync::Arc;
    use wz_host_sync::atomic::{AtomicBool, Ordering};
    use wz_host_sync::model::{check, now_ns, scope};
    use wz_runtime_coop::session_drive::{BellSleepers, LinkWait, SessionWake};

    const HOUR_US: u64 = 3_600_000_000;

    /// A wake whose waits of the model's end on it alone: the wait that finds it takes it from the
    /// others, as a host's does.
    #[derive(Clone)]
    struct ModelBell(Arc<(wz_host_sync::Mutex<bool>, wz_host_sync::Condvar)>);

    impl SessionWake for ModelBell {
        fn on(&self) -> WaitOn {
            WaitOn::Wake(1)
        }

        fn wake(&self) {
            *self.0 .0.lock() = true;
            self.0 .1.notify_one();
        }

        unsafe fn waker(&self) -> core::task::Waker {
            unreachable!("the rooms ring their bell themselves")
        }
    }

    /// A stack whose links never have room, and whose waits end on the bell.
    #[derive(Clone)]
    struct Belled(ModelBell);

    impl LinkWaits for Belled {
        type Wake = ModelBell;

        fn wait(&self, on: &[LinkWait], timeout_us: u64) {
            assert!(
                on.iter().any(|wait| wait.input && wait.on == self.0.on()),
                "a sleep in the stack's waits names the bell"
            );
            let (rung, changed) = &*self.0 .0;
            let mut rung = rung.lock();
            let mut ran_out = false;
            while !*rung && !ran_out {
                (rung, ran_out) = changed.wait_timeout_ms(rung, timeout_us / 1_000);
            }
            *rung = false;
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }

        fn bell(&self) -> Result<Option<ModelBell>, wz_runtime_coop::session_drive::WakeRefused> {
            Ok(Some(self.0.clone()))
        }
    }

    /// [`Belled`] whose bell something beside the session rings as well, for the sends that sleep as it
    /// does, as the program's links do beside the system's (`wz_runtime_coop::either_links`), and
    /// whether what it rings for came, which a sleep looks at once it is counted.
    #[derive(Clone)]
    struct RungBeside(Belled, Arc<(wz_host_sync::Mutex<BellSleepers>, AtomicBool)>);

    impl RungBeside {
        fn ring(&self, came: bool) {
            self.1 .1.store(came, Ordering::Release);
            let mut sleepers = self.1 .0.lock();
            if sleepers.ring() {
                self.0 .0.wake();
            }
        }
    }

    impl LinkWaits for RungBeside {
        type Wake = ModelBell;

        fn wait(&self, on: &[LinkWait], timeout_us: u64) {
            let rings = self.1 .0.lock().sleeps();
            if !self.1 .1.load(Ordering::Acquire) {
                self.0.wait(on, timeout_us);
            }
            let mut sleepers = self.1 .0.lock();
            if sleepers.wakes(rings) {
                self.0 .0.wake();
            }
        }

        fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
            self.0.wait_room(on, timeout_us)
        }

        fn bell(&self) -> Result<Option<ModelBell>, wz_runtime_coop::session_drive::WakeRefused> {
            self.0.bell()
        }

        fn bell_owed(&self) -> Option<bool> {
            Some(self.1 .0.lock().owes_a_ring())
        }
    }

    fn belled() -> Belled {
        let made = (
            wz_host_sync::Mutex::new(false),
            wz_host_sync::Condvar::new(),
        );
        Belled(ModelBell(Arc::new(made)))
    }

    /// Sends that wait on one face, one for each of `named` and in the stack's waits, its link's
    /// room among what they name, where that says so, look at `moved` and sleep again until it is
    /// so, beside `moves`, which is handed what stands ahead of them in the line. The model's clock
    /// says how long they slept past it, and each counts the sleeps it made: [`MOST_SLEEPS`] where
    /// every one of them ended for a cause.
    fn sleep_beside(
        named: &'static [bool],
        moves: fn(&LinkRooms<Belled>, &AtomicBool, WaitingOnSet<'_, Belled>),
    ) {
        sleep_over(belled, named, moves);
    }

    /// [`sleep_beside`] over the stack `made` makes.
    fn sleep_over<W: LinkWaits + Clone + Sync + 'static>(
        made: fn() -> W,
        named: &'static [bool],
        moves: fn(&LinkRooms<W>, &AtomicBool, WaitingOnSet<'_, W>),
    ) where
        W::Wake: Sync,
    {
        check(move || {
            let mut rooms = rooms(&made());
            rooms.hang_bell().expect("the stack makes one");
            let rooms = &rooms;
            rooms.hold(0, WaitOn::Socket(10));
            let moved = &AtomicBool::new(false);
            let ahead = waiting_on(rooms, &only(0));
            let began = now_ns();
            scope(|threads| {
                for &named in named {
                    let mut waiting = waiting_on(rooms, &only(0));
                    threads.spawn(move || {
                        assert!(waiting.begins(), "it passes once standing in the line");
                        let mut sleeps = 0;
                        while !moved.load(Ordering::Acquire) {
                            sleeps += 1;
                            assert!(sleeps <= MOST_SLEEPS, "a send that waits does not sleep");
                            let mut on = NamedWaits::new_static();
                            if named {
                                let room = LinkWait::room(WaitOn::Socket(10));
                                assert!(on.push(room).is_ok());
                            }
                            waiting.sleep(&mut on, HOUR_US);
                        }
                        // One that goes on leaves its lines, which rings the rest again.
                        core::mem::forget(waiting);
                    });
                }
                moves(rooms, moved, ahead);
            });
            assert_eq!(now_ns() - began, 0, "asleep past what held it back");
        });
    }

    /// The most sleeps a send makes in a scene here: two that the scene's rings end, two at most, and
    /// between them one for as long as the first ring is still to wake the send beside it.
    const MOST_SLEEPS: usize = 3;

    /// Each way a send sleeps.
    const EITHER: [&[bool]; 2] = [&[false], &[true]];

    /// The send ahead of it leaves the line. Turned red by a leave that rings no one, and by a sleep
    /// begun after the look that found nothing with no regard to what rang since.
    #[test]
    fn a_send_behind_a_line_wakes_as_the_send_ahead_leaves() {
        for named in EITHER {
            sleep_beside(named, |_, moved, ahead| {
                moved.store(true, Ordering::Release);
                drop(ahead);
            });
        }
    }

    /// What the send waits for moves with no change to its line: the answers its face's link is owed
    /// leave, or the session's reader writes what the link owes. Turned red by a sleep that reads
    /// the rings after its look.
    #[test]
    fn a_send_wakes_as_what_it_waits_for_moves() {
        for named in EITHER {
            sleep_beside(named, |rooms, moved, ahead| {
                moved.store(true, Ordering::Release);
                rooms.ring();
                core::mem::forget(ahead);
            });
        }
    }

    /// CONTROL of the tests here: what moves and rings no one leaves the send asleep.
    #[test]
    #[should_panic(expected = "asleep past what held it back")]
    fn a_send_no_one_rings_for_sleeps_to_its_bound() {
        sleep_beside(&[false], |_, moved, ahead| {
            moved.store(true, Ordering::Release);
            core::mem::forget(ahead);
        });
    }

    /// CONTROL of the one above, for a send asleep in the stack's waits.
    #[test]
    #[should_panic(expected = "asleep past what held it back")]
    fn a_send_in_the_stacks_waits_no_one_rings_for_sleeps_to_its_bound() {
        sleep_beside(&[true], |_, moved, ahead| {
            moved.store(true, Ordering::Release);
            core::mem::forget(ahead);
        });
    }

    /// A wait for what was sent beside a reader whose pass writes it, which `pass` is handed the word of,
    /// wakes as the pass ends and sleeps past no more: nothing tells it but the pass.
    #[cfg(feature = "send-wait")]
    fn watched_beside(pass: fn(&LinkRooms<Belled>, &AtomicBool)) {
        check(move || {
            let rooms = &*rooms(&belled());
            let written = &AtomicBool::new(false);
            let began = now_ns();
            scope(|threads| {
                threads.spawn(move || {
                    let watched = rooms.watch_passes();
                    let mut sleeps = 0;
                    loop {
                        let seen = watched.rings();
                        if written.load(Ordering::Acquire) {
                            break;
                        }
                        sleeps += 1;
                        assert!(
                            sleeps <= MOST_SLEEPS,
                            "a wait for what was sent does not sleep"
                        );
                        watched.rest(seen, HOUR_US);
                    }
                });
                pass(rooms, written);
            });
            assert_eq!(now_ns() - began, 0, "asleep past what was written");
        });
    }

    /// A wait for what was sent misses the end of no pass that wrote it, whether the pass began before
    /// the wait or beside one of its looks. Turned red by a pass that ends and rings no one, by one that
    /// does not order its write ahead of the count it reads (`LinkRooms::pass_ended`), and by a wait
    /// that reads the rings after its look.
    #[cfg(feature = "send-wait")]
    #[test]
    fn a_wait_for_what_was_sent_wakes_as_the_pass_that_wrote_it_ends() {
        watched_beside(|rooms, written| {
            written.store(true, Ordering::Release);
            rooms.pass_ended();
        });
    }

    /// CONTROL of the one above: a pass told of before it wrote leaves the wait asleep.
    #[cfg(feature = "send-wait")]
    #[test]
    #[should_panic(expected = "asleep past what was written")]
    fn a_wait_told_of_a_pass_before_it_wrote_sleeps_to_its_bound() {
        watched_beside(|rooms, written| {
            rooms.pass_ended();
            written.store(true, Ordering::Release);
        });
    }

    /// One ring wakes every send that sleeps, those in the stack's waits by the one bell, which the
    /// first of them to wake takes from the other, and one on the lock's own wait beside them. Turned
    /// red by a send that wakes and rings on no other.
    #[test]
    fn one_ring_wakes_every_send_that_sleeps() {
        for named in [&[true, true][..], &[true, false]] {
            sleep_beside(named, |rooms, moved, ahead| {
                moved.store(true, Ordering::Release);
                rooms.ring();
                core::mem::forget(ahead);
            });
        }
    }

    /// A ring that brings no send what it waits for leaves each asleep again, whichever wakes first
    /// and however late the other runs: the second ring ends their waits. Turned red by a send that
    /// takes the bell again of one the ring is still to wake, which rings it again for that one and
    /// does not sleep until it ran.
    #[test]
    fn a_send_woken_first_leaves_the_bell_to_the_rest() {
        sleep_beside(&[true, true], |rooms, moved, ahead| {
            rooms.ring();
            moved.store(true, Ordering::Release);
            rooms.ring();
            core::mem::forget(ahead);
        });
    }

    /// As the one above, for a bell something beside the session rings. Turned red by a send that asks
    /// the session's own rings alone whether the bell is another's, and by one that wakes last of those
    /// and leaves a send asleep that left the bell to it.
    #[test]
    fn a_send_woken_first_from_beside_leaves_the_bell_to_the_rest() {
        let made = || {
            let sleepers = wz_host_sync::Mutex::new(BellSleepers::none());
            RungBeside(belled(), Arc::new((sleepers, AtomicBool::new(false))))
        };
        sleep_over(made, &[true, true], |rooms, moved, ahead| {
            rooms.waits().ring(false);
            moved.store(true, Ordering::Release);
            rooms.waits().ring(true);
            core::mem::forget(ahead);
        });
    }

    /// The face goes, the send ahead still in the line. Turned red by a face that goes and rings no
    /// one.
    #[test]
    fn a_send_passed_over_wakes_as_its_face_goes() {
        for named in EITHER {
            sleep_beside(named, |rooms, moved, ahead| {
                moved.store(true, Ordering::Release);
                rooms.forget(0);
                core::mem::forget(ahead);
            });
        }
    }

    /// The session closes, whatever holds the send back still there. Turned red by a close that
    /// says it to no sleeper, or a sleep that begins after it.
    #[test]
    fn a_send_passed_over_wakes_as_its_session_closes() {
        for named in EITHER {
            sleep_beside(named, |rooms, moved, ahead| {
                moved.store(true, Ordering::Release);
                rooms.close();
                core::mem::forget(ahead);
            });
        }
    }
}

/// The session's counters are its links': the handshake's messages and bytes both ways, and each put
/// it sent on the link it holds, one network message on the network and one user put of its payload's
/// bytes and of nothing else, are counted there and reported through the engine; a session that
/// dropped nothing reports no drop. Turned red by a handshake left uncounted, or a put counted under
/// another medium, space or message, or by its envelope's bytes. Run in the simulated world under
/// each seed of its list.
#[cfg(feature = "transport-stats")]
#[test]
fn the_sessions_counters_are_its_links_counters() {
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::stats::{StatMedium, StatMessage, StatSpace};

    use super::sim::{each_seed, Sim};
    use super::CatchAll;

    /// The payload of each put.
    const PAYLOAD: &[u8] = b"twelve bytes";

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let before = engine.transport_stats();
        for (way, counted) in [("sent", &before.tx), ("received", &before.rx)] {
            assert!(
                counted.t_msgs >= 2 && counted.bytes > 0,
                "the handshake's two messages {way}: {counted:?}"
            );
        }
        for _ in 0..3 {
            engine
                .publish_on_wire_all(
                    "demo/stats",
                    &WireKey::literal(),
                    PAYLOAD,
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put the link carries");
        }
        let after = engine.transport_stats();
        assert!(
            after.tx.n_msgs_total() >= before.tx.n_msgs_total() + 3,
            "three puts were counted on the link: {} before, {} after",
            before.tx.n_msgs_total(),
            after.tx.n_msgs_total()
        );
        assert_eq!(after.tx.n_dropped, 0, "nothing was dropped");
        assert_eq!(
            after.tx.n_msgs_on(StatMedium::Shm),
            0,
            "none in shared memory"
        );
        let moved = |message, space| {
            let (was, is) = (
                before.tx.payload_of(message, space),
                after.tx.payload_of(message, space),
            );
            (is.msgs - was.msgs, is.pl_bytes - was.pl_bytes)
        };
        assert_eq!(
            moved(StatMessage::Put, StatSpace::User),
            (3, 3 * PAYLOAD.len()),
            "three user puts of their payloads' bytes"
        );
        assert_eq!(moved(StatMessage::Put, StatSpace::Admin), (0, 0));
        for other in [StatMessage::Del, StatMessage::Query, StatMessage::Reply] {
            assert_eq!(moved(other, StatSpace::User), (0, 0), "{other:?}");
        }
    });
}

/// The session's message reading is its links': each message the router sent in the handshake is
/// counted and each after the first is spaced from the one before it by the session's clock, the
/// engine answers it through the port as `Some`, and the reading does not fall from one read
/// to the next. Turned red by an engine that leaves `wz_capi_port::SessionApi::message_reading` to the
/// port's provided `None`, by a link that counts nothing it receives, or by one that spaces its
/// first message from the clock's start. Run in the simulated world under each seed of its list.
#[cfg(feature = "resource-snapshot")]
#[test]
fn the_sessions_message_reading_counts_what_its_link_received() {
    use super::sim::{each_seed, Sim};
    use super::CatchAll;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let own = engine.message_reading();
        assert!(
            own.messages >= 2,
            "the router's two answers to the handshake were received and counted: {own:?}"
        );
        assert_eq!(
            own.intervals.iter().sum::<u64>(),
            own.messages - 1,
            "the first message has none before it: {own:?}"
        );
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            own.messages,
            engine.transport_stats().rx.t_msgs as u64,
            "one seam counts the messages of both"
        );
        let ported = wz_capi_port::SessionApi::message_reading(&*engine)
            .expect("an engine built with the snapshot answers a reading");
        assert!(
            ported.messages >= own.messages,
            "the port reads the same counter, which only grows: {ported:?} after {own:?}"
        );
    });
}

/// A droppable publish that finds the send place of the session's one face held by another holder
/// and has no wait for its turn there is not held behind it: under the pico profile, which the tests' sessions open with, it is
/// dropped at once and its caller told, as pico's put fails when its try of the transmit lock
/// finds it held. The place is held by the test's own thread, as a send holds it, and the publish
/// is made inside that hold, so the one interleaving the test is about is the script's. A wait on
/// the place there would never end on the one thread, so the hold bars a wait on a face
/// (`NoFaceWait`, as the session's lock does): a regression is a panic of the wait, not a hang.
/// The test runs where the bar is kept, a debug build on `std`'s thread-locals; a
/// build whose face's lend never waits cannot hang either. CONTROL: with the place free the same
/// publish is sent, and inside the hold a wait on a face is refused where a face's lend waits.
/// Turned red by a droppable leg that waits for the place past its own wait
/// (`Session::place_in_turn`). Run in the simulated world under each seed of its list.
#[cfg(all(feature = "threads", feature = "std", debug_assertions, wz_dial_alone))]
#[test]
fn a_droppable_publish_behind_the_one_faces_held_send_place_is_dropped_at_once() {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    use wz_capi_port::{FanoutError, WireKey};
    use wz_runtime_coop::sync::FacePlace;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::HeldDrop;

    use super::sim::{each_seed, Sim, SimEngine};
    use super::CatchAll;
    use crate::form::SessionLock;
    use crate::EngineHold;

    assert_eq!(
        super::client_config().tx_queue.held_drop,
        HeldDrop::DropAtOnce,
        "CONTROL: the tests' sessions drop at once"
    );
    let publish = |engine: &EngineHold<SimEngine>| {
        engine.publish_on_wire_all(
            "demo/held",
            &WireKey::literal(),
            b"v",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        )
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let mut config = sim.config();
        config.tx_queue.wait_before_drop_us = 0;
        let engine = sim.open(config);
        assert!(
            publish(&engine).is_ok(),
            "CONTROL: with the place free the publish is sent"
        );
        // A face's place of its own, which no session holds: a wait on it inside the hold is the
        // wait the bar refuses, whichever face it is on.
        let other = FacePlace::<SessionLock, u32>::empty();
        other.hold(1);
        let held = engine.holding_the_dial_send_place(|| {
            let waited = catch_unwind(AssertUnwindSafe(|| other.lend(|value| *value)));
            (waited.is_err(), publish(&engine))
        });
        let (barred, dropped) = held.expect("the dial role's place holds the link");
        assert_eq!(
            barred,
            FacePlace::<SessionLock, u32>::WAITS,
            "CONTROL: a wait on a face inside the hold is refused where a face's lend waits"
        );
        assert_eq!(
            dropped,
            Err(FanoutError::HeldConduit),
            "the publish was dropped at once and told, not held behind the place"
        );
    });
}

/// A droppable publish that finds the send place of the session's one face held by a hold of the
/// session's own (a read's look or step, an operation), not a publish's, waits for the place,
/// however long the hold, within its own wait before a drop
/// (`a_droppable_publish_behind_the_one_faces_held_send_place_is_dropped_at_once` has none). The
/// place is
/// held by the test's own thread, unmarked as a publish's, and the publish is made inside that
/// hold, barred from a wait on a face (`NoFaceWait`): the wait it makes is refused there, a
/// panic, which is the witness that it waited rather than dropped. CONTROL: with the place free
/// the publish is sent. Turned red by a droppable leg answered as behind a send whoever holds the
/// place (`Session::leg_place_of`). Run in the simulated world under each seed of its list.
#[cfg(all(feature = "threads", feature = "std", debug_assertions, wz_dial_alone))]
#[test]
fn a_droppable_publish_waits_out_the_sessions_own_hold_of_the_one_faces_place() {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    use wz_capi_port::WireKey;
    use wz_runtime_coop::sync::FacePlace;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    use super::sim::{each_seed, Sim, SimEngine};
    use super::CatchAll;
    use crate::form::SessionLock;
    use crate::EngineHold;

    let publish = |engine: &EngineHold<SimEngine>| {
        engine.publish_on_wire_all(
            "demo/held",
            &WireKey::literal(),
            b"v",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        )
    };
    // A face's lend that never waits cannot be refused a wait: the witness is a wait refused.
    if !FacePlace::<SessionLock, u32>::WAITS {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert!(
            publish(&engine).is_ok(),
            "CONTROL: with the place free the publish is sent"
        );
        let held = engine.holding_the_dial_send_place_as_its_read(|| {
            catch_unwind(AssertUnwindSafe(|| publish(&engine)))
        });
        let answered = held.expect("the dial role's place holds the link");
        assert!(
            answered.is_err(),
            "the publish waited for the place the session's own hold has, not dropped: {answered:?}"
        );
    });
}

// A blocking publish holds its link waiting for room the world withholds (`Sim::withhold_room`),
// and the droppable publish each test is about is made inside that wait, on the test's thread
// (`Sim::beside_withheld_room`): the one interleaving the tests are about is the script's, and the
// time each publish took is the session's clock, which a wait for room withheld spends whole.
// Its droppable publishes behind a held session are zenoh's queue profile's, which asks for room.
// The link is a stream to a stand-in listening on TCP, as a link that fills is: a datagram socket
// takes each datagram whole, and a stream link keeps what its stream did not take, so the session
// waits for room within `wait_before_close` rather than inside a write. Every build with a read
// task beside the program's calls and a blocking send that waits for its room with nothing held
// runs them: one that takes faces past the dial role's (each face's send place apart, or every
// face under the session's one lock) and one that dials alone. A build whose every send ends in
// its call waits for room under the send lock, which `tests::ends_in_the_call` holds.
#[cfg(all(feature = "threads", wz_held_waits, not(wz_in_place)))]
mod stalled_link {
    use std::cell::RefCell;
    #[cfg(feature = "listen")]
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::rc::Rc;

    use wz_capi_port::{
        FanoutError, FilterId, FilterPlane, FilteredPut, KeyHold, SessionApi, SessionDrive, WireKey,
    };
    use wz_runtime_coop::ClockSource;
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::HeldPublishDrop;
    use wz_session_core::policy::{SessionPolicy, WriteFilterScope};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::{
        HeldDrop, KeepAliveConf, TxQueueConf, WAIT_BEFORE_CLOSE_US,
    };

    use super::super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT};
    use super::super::{client_config, config_zid, CatchAll, Command, ROUTER_ZID};
    use crate::engine::LineCount;
    use crate::{CoopConfig, EngineHold};

    /// How long a blocking publish waits for room before the session is closed, in microseconds.
    const CLOSE_WAIT_US: u64 = 2_000_000;
    /// zenoh's default `wait_before_drop`.
    const DROP_WAIT_US: u64 = 1_000;
    /// The session's clock a droppable publish may take and still not be held behind a blocking
    /// one: a second, half of what the blocking one waits.
    const NOT_HELD_US: u64 = 1_000_000;
    /// Where the second node accepts, beside the first stand-in's address.
    #[cfg(feature = "listen")]
    const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
    /// The most blocking publishes made before one holds the session waiting: the stream takes the
    /// first's frame or owes it, and the one after it asks for room, where the link is lent one
    /// batch of the session's tables.
    #[cfg(not(wz_link_pipeline))]
    const FILL_AT_MOST: usize = 4;
    /// The most blocking publishes made before one holds the session waiting where a link's buffers
    /// are its pipeline's (`link-pipeline`): the link takes frames into its loose records and the
    /// blocks of its lane, at most `TxQueueShape::MAX_SIZE` of them, before a send asks for room.
    #[cfg(wz_link_pipeline)]
    const FILL_AT_MOST: usize =
        wz_session_core::tx_ring::RING_RECORDS + wz_session_core::link::TxQueueShape::MAX_SIZE + 2;

    fn publish(congestion: CongestionControl) -> PublishOptions<'static> {
        PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion)
    }

    /// What the droppable publish made inside a blocking one's wait came to, `A` its answer: a
    /// publish's, or a declared publisher's put through its write filter.
    struct Dropped<A = Result<usize, FanoutError>> {
        /// Its answer.
        answer: A,
        /// The session's clock it took.
        took_us: u64,
        /// Whether the session was closed when it returned.
        closed: bool,
        /// What the publishing thread allocated while it ran.
        allocations: u64,
    }

    /// What a droppable publish did while a blocking one held the session's link waiting for room.
    struct Behind {
        /// The droppable publish, `None` when no blocking sender waited for room.
        dropped: Option<Dropped>,
        /// The session's clock the blocking publish took.
        waited_us: u64,
        /// The transport's drops the closed session reports: its links' counters left with
        /// them, so these are the publishes the engine dropped before they reached a link.
        #[cfg(feature = "transport-stats")]
        unsent_drops: usize,
    }

    /// `tx_queue` with each message written as it is sent, and a blocking publish that finds no
    /// room within [`CLOSE_WAIT_US`] closing the session. A lane holds one batch, as a link of the
    /// arena does whatever its queue says, so [`FILL_AT_MOST`] publishes fill a link with lanes of
    /// its own (`link-pipeline`) too.
    fn stalling(tx_queue: TxQueueConf) -> TxQueueConf {
        TxQueueConf {
            sizes: [1; wz_session_core::qos::Priority::NUM],
            wait_before_close_us: CLOSE_WAIT_US,
            no_progress_us: None,
            expiry_keeps_session: false,
            batching: false,
            ..tx_queue
        }
    }

    /// Have `publisher` publish `payload` on `key` with `options` inside the next wait a stream's
    /// sender makes for room withheld: what it came to, once it has run. The publish's options are
    /// made before it is counted, as a program makes them before its put.
    fn beside_the_wait(
        sim: &Sim,
        publisher: &EngineHold<IpEngine>,
        key: &'static str,
        payload: &'static [u8],
        options: PublishOptions<'static>,
    ) -> Rc<RefCell<Option<Dropped>>> {
        let wire_key = WireKey::literal();
        beside_the_wait_by(sim, publisher, move |publisher| {
            publisher.publish_on_wire_all(key, &wire_key, payload, &options)
        })
    }

    /// Have `publisher` make the put `put` inside the next wait a stream's sender makes for room
    /// withheld, as [`beside_the_wait`]: what it came to, once it has run.
    fn beside_the_wait_by<A: 'static>(
        sim: &Sim,
        publisher: &EngineHold<IpEngine>,
        put: impl FnOnce(&EngineHold<IpEngine>) -> A + 'static,
    ) -> Rc<RefCell<Option<Dropped<A>>>> {
        let kept = Rc::new(RefCell::new(None));
        let into = Rc::clone(&kept);
        let publisher = EngineHold::clone(publisher);
        let clock = sim.clock();
        sim.beside_withheld_room(move || {
            let started = clock.now_us();
            let mut answer = None;
            let allocations = super::super::redial_heap::counted(|| {
                answer = Some(put(&publisher));
            });
            *into.borrow_mut() = Some(Dropped {
                answer: answer.expect("the droppable publish ran"),
                took_us: clock.now_us() - started,
                closed: SessionDrive::is_closed(&*publisher),
                allocations,
            });
        });
        kept
    }

    /// A client publisher of `seed`'s world whose queue is `tx_queue`, dialling a stand-in that
    /// listens on TCP at [`STAND_IN_AT`] and holds the router's catch-all subscriber.
    fn stalling_publisher(sim: &Sim, zid: u8, tx_queue: TxQueueConf) -> EngineHold<IpEngine> {
        sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: stalling(tx_queue),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(zid),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        )
    }

    /// Make blocking publishes on `publisher`, whose link to [`STAND_IN_AT`] takes nothing more,
    /// until one holds the session waiting for room on it, which runs what was set beside that
    /// wait (`beside`): the session's clock that publish took. The stream takes the first frame
    /// or owes it, and a publish after it asks for room; [`FILL_AT_MOST`] bounds how many are made.
    fn hold_with_a_blocking_publish(
        sim: &Sim,
        publisher: &EngineHold<IpEngine>,
        beside: &RefCell<Option<Dropped>>,
    ) -> u64 {
        hold_with_a_blocking_put(sim, publisher, beside, |publisher| {
            let _ = publisher.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &publish(CongestionControl::Block),
            );
        })
    }

    /// [`hold_with_a_blocking_publish`] by the blocking put `blocking` makes on `publisher`.
    fn hold_with_a_blocking_put<A>(
        sim: &Sim,
        publisher: &EngineHold<IpEngine>,
        beside: &RefCell<Option<Dropped<A>>>,
        blocking: impl Fn(&EngineHold<IpEngine>),
    ) -> u64 {
        for _ in 0..FILL_AT_MOST {
            let started = sim.clock().now_us();
            blocking(publisher);
            let took_us = sim.clock().now_us() - started;
            if beside.borrow().is_some() {
                return took_us;
            }
        }
        0
    }

    /// A client publisher whose queue is `tx_queue` brings its session up with the stand-in, whose
    /// link then takes nothing more; a blocking publish holds the session waiting for room on it,
    /// and a droppable one with `options` is made inside that wait. The session opens under
    /// `held-publish-drop = held` and is stepped until it closes after the blocking publish.
    fn behind_a_blocking_publish(
        seed: u64,
        tx_queue: TxQueueConf,
        held: HeldPublishDrop,
        options: PublishOptions<'static>,
    ) -> Behind {
        let sim = Sim::new(seed);
        let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let publisher = stalling_publisher_under(&sim, 0xb7, tx_queue, held);
        sim.rest(&publisher);
        sim.withhold_room(STAND_IN_AT);
        let beside = beside_the_wait(&sim, &publisher, "demo/stall", b"dropped", options);
        let waited_us = hold_with_a_blocking_publish(&sim, &publisher, &beside);
        sim.steps_until_closed(
            &publisher,
            "the session to close after the blocking publish's wait",
        );
        let dropped = beside.borrow_mut().take();
        Behind {
            dropped,
            waited_us,
            #[cfg(feature = "transport-stats")]
            unsent_drops: publisher.transport_stats().tx.n_dropped,
        }
    }

    /// zenoh's queue profile, which asks the faces for room behind a held session.
    fn zenohs() -> TxQueueConf {
        TxQueueConf {
            wait_before_drop_us: DROP_WAIT_US,
            held_drop: HeldDrop::WaitForRoom,
            ..client_config().tx_queue
        }
    }

    /// pico's queue profile under zenoh-pico's own `tx-held-wait`, read as the session is opened.
    fn picos() -> TxQueueConf {
        TxQueueConf {
            held_drop: HeldDrop::DropAtOnce,
            ..TxQueueConf::pico_of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            )
        }
    }

    /// A publish that states a bounded retry (policy `publisher-admission-retry`), carried out
    /// where each face's legs are sent apart (`Session::retry_on_faces`) and where every face
    /// is sent under the session's lock (`Session::retry_on_links`): offered to the faces
    /// without a wait for room, and again after a pause to those that had none.
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    mod retried {
        use std::sync::atomic::Ordering;

        use wz_capi_port::{FanoutError, SessionDrive, StatementNotHonoured, WireKey};
        use wz_session_core::admission_retry::AdmissionRetry;
        use wz_session_core::locality::Locality;
        use wz_session_core::policy::PublisherAdmissionRetry;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::session_init_params::TxQueueConf;

        use super::super::super::sim::{
            each_seed, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT,
        };
        use super::super::super::{config_zid, CatchAll, ROUTER_ZID};
        use super::{publish, stalling, zenohs, FILL_AT_MOST};
        use crate::{CoopConfig, EngineHold, OpenKeyIds};

        /// The retry the publishes state: three further passes, a millisecond apart.
        const RETRY: AdmissionRetry = AdmissionRetry {
            attempts: core::num::NonZeroU32::new(3).unwrap(),
            delay_us: 1_000,
        };

        /// A blocking publish that states [`RETRY`].
        fn retried() -> PublishOptions<'static> {
            publish(CongestionControl::Block).with_admission_retry(RETRY)
        }

        /// A client publisher dialling the stand-in at [`STAND_IN_AT`], whose session's
        /// `publisher-admission-retry` is `retry` and whose blocking publish that finds no room
        /// closes the session (`stalling`).
        fn publisher(sim: &Sim, retry: PublisherAdmissionRetry) -> EngineHold<IpEngine> {
            publisher_queued(sim, retry, zenohs())
        }

        /// [`publisher`] whose links' queues are shaped as `tx_queue` says.
        fn publisher_queued(
            sim: &Sim,
            retry: PublisherAdmissionRetry,
            tx_queue: TxQueueConf,
        ) -> EngineHold<IpEngine> {
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    tx_queue: stalling(tx_queue),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xb8),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_publisher_admission_retry(retry)
                .expect("the test build's domain holds every value");
            let publisher = sim
                .open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none())
                .expect("the session opens");
            sim.rest(&publisher);
            publisher
        }

        /// The pauses the publisher's retried publishes made so far.
        fn pauses(publisher: &EngineHold<IpEngine>) -> usize {
            publisher.takes.retry_pauses.load(Ordering::Relaxed)
        }

        /// `payload` published retried on `publisher`: its answer, and the pauses it made.
        fn put(
            publisher: &EngineHold<IpEngine>,
            payload: &'static [u8],
        ) -> (Result<usize, FanoutError>, usize) {
            publish_retried(publisher, &retried(), payload)
        }

        /// `payload` published on `publisher` with `options`, which state a retry: its answer,
        /// and the pauses it made.
        fn publish_retried(
            publisher: &EngineHold<IpEngine>,
            options: &PublishOptions<'_>,
            payload: &[u8],
        ) -> (Result<usize, FanoutError>, usize) {
            let before = pauses(publisher);
            let answer =
                publisher.publish_on_wire_all("demo/retry", &WireKey::literal(), payload, options);
            (answer, pauses(publisher) - before)
        }

        /// The pushes the stand-in `peer` was sent so far.
        fn pushes(peer: &StandIn) -> usize {
            peer.seen(|seen| seen.pushes)
        }

        /// Each priority's lane two batches long, so a chain of fragments of two frames fits it
        /// whole and one of more does not (`TransportTx::admit_chain`).
        fn two_batch_lanes() -> TxQueueConf {
            TxQueueConf {
                sizes: [2; Priority::NUM],
                ..zenohs()
            }
        }

        /// A payload a little longer than a batch, which leaves in a chain of two fragments.
        static SHORT_CHAIN: [u8; 1_500] = [b's'; 1_500];

        /// A payload of some batches, which leaves in a chain longer than [`two_batch_lanes`].
        static LONG_CHAIN: [u8; 6_000] = [b'l'; 6_000];

        /// A retried publish on a link with room is taken on its first pass: it pauses for
        /// nothing, succeeds and reaches the peer once. Turned red by a pass counted as no room
        /// where the link took the frame (`LinkLeg::offer_to`), or a retry that pauses after a
        /// pass in which no face lacked room (`RetryPasses::after_pass`).
        #[test]
        fn a_retried_publish_with_room_is_taken_on_its_first_pass() {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher = publisher(&sim, PublisherAdmissionRetry::On);
                let (answer, paused) = put(&publisher, b"room");
                assert!(
                    answer.is_ok(),
                    "a retried publish with room failed: {answer:?}"
                );
                assert_eq!(paused, 0, "a publish a face took paused");
                sim.turn();
                let heard = peer.seen(|seen| {
                    seen.samples
                        .iter()
                        .filter(|(_, payload)| payload.as_slice() == b"room")
                        .count()
                });
                assert_eq!(heard, 1, "the peer heard the retried publish once");
            });
        }

        /// A retried publish on a link that takes nothing more pauses once for each further
        /// pass its retry allows, offers the frame again after each, and ends having reached no
        /// face, told so (`FanoutError::RetrySpent`) and the session open, where a blocking
        /// publish without a retry would wait out its bound and close it. The stream takes the first frame or owes it, so
        /// the publishes are made until one finds no room ([`FILL_AT_MOST`]) (CONTROL: one does).
        /// Turned red by a retry that waits for room (`Session::put_on_faces` not passing the
        /// faces by `Session::retry_on_faces`), one that stops before its passes are spent, or
        /// one that closes the session.
        #[test]
        fn a_retried_publish_on_a_full_link_spends_its_passes_and_keeps_the_session() {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher = publisher(&sim, PublisherAdmissionRetry::On);
                sim.withhold_room(STAND_IN_AT);
                let mut found_full = None;
                for _ in 0..FILL_AT_MOST {
                    let (answer, paused) = put(&publisher, b"full");
                    if paused > 0 {
                        found_full = Some((answer, paused));
                        break;
                    }
                    assert!(answer.is_ok(), "a retried publish the stream took failed");
                }
                let (answer, paused) =
                    found_full.expect("CONTROL: a retried publish found the link full");
                assert_eq!(
                    answer,
                    Err(FanoutError::RetrySpent),
                    "a retry that found no room on any pass reached none"
                );
                assert_eq!(
                    paused,
                    RETRY.attempts.get() as usize,
                    "a pause for each further pass"
                );
                assert!(
                    !SessionDrive::is_closed(&*publisher),
                    "a retried publish closed the session"
                );
            });
        }

        /// A retried publish that no link had room for on any pass goes to the session's own
        /// subscribers as one no link is up for does, and is answered as sent where one of them
        /// took it: it was told unsent only where nothing took it, which the publishes that reach
        /// the peers alone are (CONTROL). Turned red by a put that ends at its links' answer, which
        /// hands the subscriber none, or one told unsent after a subscriber took it, which its
        /// caller sends again.
        #[cfg(feature = "local-subscriber")]
        #[test]
        fn a_retried_publish_no_link_took_is_sent_where_a_subscriber_of_the_session_took_it() {
            use std::sync::atomic::AtomicUsize;
            use std::sync::Arc;
            use wz_capi_port::{ListenerAsk, SubscriberSink};
            use wz_session_core::policy::LocalSubscriber;
            use wz_session_core::sink::SampleRef;
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let config = sim
                    .config()
                    .with(|config| CoopConfig {
                        tx_queue: stalling(zenohs()),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xb8),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]);
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                    .expect("the test build's domain holds every value");
                policy
                    .select_local_subscriber(LocalSubscriber::On)
                    .expect("the test build's domain holds every value");
                let publisher = sim
                    .open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none())
                    .expect("the session opens");
                sim.rest(&publisher);
                let heard = Arc::new(AtomicUsize::new(0));
                let count = Arc::clone(&heard);
                publisher
                    .declare_entity_on_wire(
                        "demo/retry",
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                count.fetch_add(1, Ordering::SeqCst);
                            }),
                        ),
                    )
                    .expect("the session declares the subscriber");
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                let full = (0..FILL_AT_MOST).any(|_| {
                    let (answer, paused) = put(&publisher, b"fill");
                    assert_eq!(
                        answer.is_err(),
                        paused > 0,
                        "a put to the peers alone is told unsent where its retry was spent"
                    );
                    paused > 0
                });
                assert!(full, "CONTROL: a retried publish found the link full");
                assert_eq!(heard.load(Ordering::SeqCst), 0, "CONTROL: none was its own");
                let (answer, paused) =
                    publish_retried(&publisher, &retried().with_locality(Locality::Any), b"own");
                assert_eq!((answer, paused), (Ok(1), RETRY.attempts.get() as usize));
                assert_eq!(heard.load(Ordering::SeqCst), 1, "handed over once");
            });
        }

        /// The puts [`a_retried_publish_offers_again_only_the_face_that_had_no_room`] makes, one
        /// payload each.
        static FILLS: [[u8; 6]; FILL_AT_MOST] = fills();

        /// [`FILLS`]: `fill-` and a letter of its own each.
        const fn fills() -> [[u8; 6]; FILL_AT_MOST] {
            let mut all = [*b"fill-a"; FILL_AT_MOST];
            let mut at = 0;
            while at < FILL_AT_MOST {
                all[at][5] = b'a' + at as u8;
                at += 1;
            }
            all
        }

        /// A retried publish on two faces, the link of one taking nothing more, is carried out on
        /// each face apart, as upstream's router sends each face its own push and judges a face's
        /// congestion on that face's queue alone (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
        /// `if dst_face.primitives.send_push(msg, reliability) {`): the face with room takes the
        /// put on the first pass and is offered it no more, and the full face is offered it again on
        /// each further pass the retry states. The full link takes the first frame or owes it, so
        /// the puts are made until one pauses ([`FILL_AT_MOST`]). Turned red by a face that took
        /// the put ending the other face's retry (`RetryPasses::after_pass`), which pauses for
        /// none, or by a further pass offered to the face that took it, which hears it twice.
        #[test]
        fn a_retried_publish_offers_again_only_the_face_that_had_no_room() {
            use super::SECOND_AT;
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _full = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let free = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
                let publisher = publisher(&sim, PublisherAdmissionRetry::On);
                publisher
                    .attach_face(&format!("tcp/{SECOND_AT}"))
                    .expect("the second stand-in is dialled");
                sim.steps_until(&publisher, 0, "both faces to be up", || {
                    publisher.faces_up() == 2
                });
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                let mut paused = Vec::new();
                for payload in &FILLS {
                    let (answer, pauses) = put(&publisher, payload);
                    assert!(answer.is_ok(), "a retried publish failed: {answer:?}");
                    paused.push(pauses);
                    if pauses > 0 {
                        break;
                    }
                }
                assert_eq!(
                    paused.last(),
                    Some(&(RETRY.attempts.get() as usize)),
                    "the full face is offered the put on each further pass: {paused:?}"
                );
                sim.turn();
                for payload in &FILLS[..paused.len()] {
                    let heard = free.seen(|seen| {
                        seen.samples
                            .iter()
                            .filter(|(_, heard)| heard.as_slice() == *payload)
                            .count()
                    });
                    assert_eq!(heard, 1, "the face with room heard {payload:?} once");
                }
                assert!(
                    !SessionDrive::is_closed(&*publisher),
                    "a retried publish closed the session"
                );
            });
        }

        /// A retried publish its link's egress rules limit to one message an hour is asked of
        /// them whether it leaves once: on a link that takes nothing more it pauses for each
        /// further pass, as one under no rule does, where a pass that asked the rule again would
        /// find the message past its limit, end the put and pause once. The CONTROL is a second
        /// publish of the key, which the rule refuses on its first pass: no pause. The stream is
        /// filled with publishes of a key no rule names ([`FILL_AT_MOST`]). Turned red by a pass
        /// after the first that asks the gate whole (`Session::retry_on_faces`,
        /// `LinkLeg::offer_to`, `SessionLinkActions::offer_push_qos`).
        #[cfg(feature = "access-downsampling")]
        #[test]
        fn a_retried_publish_is_asked_of_its_rate_limit_once() {
            use core::time::Duration;
            use wz_router_core::interceptor::{InterceptorConfig, InterceptorFlow};
            use wz_router_core::interceptor_rules::downsampling::{
                DownsamplingMessage, DownsamplingRule,
            };
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let config = sim
                    .config()
                    .with(|config| CoopConfig {
                        tx_queue: stalling(zenohs()),
                        traffic_policy: Some(InterceptorConfig::default().with_downsampling(vec![
                            DownsamplingRule {
                                key_exprs: vec!["demo/limited".to_owned()],
                                min_interval: Duration::from_secs(3600),
                                messages: vec![DownsamplingMessage::Put],
                                flows: vec![InterceptorFlow::Egress],
                                link_protocols: Vec::new(),
                                interfaces: Vec::new(),
                            },
                        ])),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xb8),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]);
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                    .expect("the test build's domain holds every value");
                let publisher = sim
                    .open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none())
                    .expect("the session opens");
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                let mut full = false;
                for _ in 0..FILL_AT_MOST {
                    let (answer, paused) = put(&publisher, b"fill");
                    if paused > 0 {
                        full = true;
                        break;
                    }
                    assert!(answer.is_ok(), "a retried publish the stream took failed");
                }
                assert!(full, "CONTROL: a retried publish found the link full");
                let limited = |payload: &[u8]| {
                    let before = pauses(&publisher);
                    let answer = publisher.publish_on_wire_all(
                        "demo/limited",
                        &WireKey::literal(),
                        payload,
                        &retried(),
                    );
                    (answer, pauses(&publisher) - before)
                };
                assert_eq!(
                    limited(b"first"),
                    (Err(FanoutError::RetrySpent), RETRY.attempts.get() as usize),
                    "a pause for each further pass"
                );
                assert_eq!(
                    limited(b"second").1,
                    0,
                    "CONTROL: a second message is past the limit on its first pass"
                );
            });
        }

        /// A retried chain of fragments its link's lane holds whole is offered as a frame is: taken
        /// on its first pass, with no pause, and heard once (CONTROL for the refusal below).
        /// Turned red by a retry that refuses every chain, not only one longer than the lane
        /// (`TransportTx::admit_chain`, `LinkLeg::offer_to`).
        #[test]
        fn a_retried_chain_the_lane_holds_is_taken_on_its_first_pass() {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher =
                    publisher_queued(&sim, PublisherAdmissionRetry::On, two_batch_lanes());
                let (answer, paused) = put(&publisher, &SHORT_CHAIN);
                assert!(answer.is_ok(), "a retried short chain failed: {answer:?}");
                assert_eq!(paused, 0, "a chain the link took paused");
                sim.turn();
                let heard = peer.seen(|seen| {
                    seen.samples
                        .iter()
                        .filter(|(_, payload)| payload.as_slice() == SHORT_CHAIN.as_slice())
                        .count()
                });
                assert_eq!(heard, 1, "the peer rejoined the retried chain once");
            });
        }

        /// A retried chain of fragments longer than its link's lane, which only a send that waits
        /// for room begins, is refused on that link by name: nothing reaches the peer, nothing is
        /// paused for, and the session stays open. Turned red by such a chain sent as the put's own
        /// send, which waits for room (`LinkLeg::offer_to`'s `Probed::Chain` arm).
        #[test]
        fn a_retried_chain_longer_than_the_lane_is_refused_by_name() {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher =
                    publisher_queued(&sim, PublisherAdmissionRetry::On, two_batch_lanes());
                let before = pushes(&peer);
                assert_eq!(
                    put(&publisher, &LONG_CHAIN),
                    (Err(FanoutError::RetriedChain), 0)
                );
                sim.turn();
                assert_eq!(pushes(&peer), before, "a refused chain reached the peer");
                assert!(
                    !SessionDrive::is_closed(&*publisher),
                    "a refused chain closed the session"
                );
            });
        }

        /// A retried delete on a link that takes nothing more pauses for each further pass and
        /// ends told unsent and the session open, as a retried put does. A build that counts its
        /// publications (`transport-stats`) writes a delete only as the owned message, which is
        /// offered without waiting as the lent one is. Turned red by an owned message sent as the
        /// put's own send, which waits for room and closes the session
        /// (`LinkLeg::offer_owned`), or a delete offered with no retry.
        #[test]
        fn a_retried_delete_on_a_full_link_spends_its_passes_and_keeps_the_session() {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher = publisher(&sim, PublisherAdmissionRetry::On);
                let delete = PublishOptions::del()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block)
                    .with_admission_retry(RETRY);
                sim.withhold_room(STAND_IN_AT);
                let mut found_full = None;
                for _ in 0..FILL_AT_MOST {
                    let (answer, paused) = publish_retried(&publisher, &delete, b"");
                    if paused > 0 {
                        found_full = Some((answer, paused));
                        break;
                    }
                    assert!(answer.is_ok(), "a retried delete the stream took failed");
                }
                let (answer, paused) =
                    found_full.expect("CONTROL: a retried delete found the link full");
                assert_eq!(
                    answer,
                    Err(FanoutError::RetrySpent),
                    "a retry that found no room on any pass reached none"
                );
                assert_eq!(
                    paused,
                    RETRY.attempts.get() as usize,
                    "a pause for each further pass"
                );
                assert!(
                    !SessionDrive::is_closed(&*publisher),
                    "a retried delete closed the session"
                );
            });
        }

        /// A session whose `publisher-admission-retry` is off refuses a retried publish by name
        /// and pauses for nothing. Turned red by a refusal that reads the build alone and not the
        /// session's policy (`Session::refuses_retry`).
        #[test]
        fn a_session_whose_policy_is_off_refuses_a_retry_by_name() {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher = publisher(&sim, PublisherAdmissionRetry::Off);
                assert_eq!(
                    put(&publisher, b"refused"),
                    (
                        Err(FanoutError::NotHonoured(
                            StatementNotHonoured::AdmissionRetry
                        )),
                        0
                    )
                );
            });
        }
    }

    /// A publish of the all-or-none form (policy `multi-route-atomic-tx`), in whichever form the
    /// build's locks take (`Session::atomic_on_faces`, `Session::atomic_on_links`): its
    /// faces are asked for room without a wait, and a face short of it sends the publish to none.
    #[cfg(wz_atomic_tx)]
    mod all_or_none {
        use wz_capi_port::{SessionDrive, WireKey};
        use wz_session_core::policy::MultiRouteAtomicTx;
        use wz_session_core::qos::CongestionControl;

        use super::super::super::sim::{each_seed, IpEngine, Sim, SESSION_HOST, STAND_IN_AT};
        use super::super::super::{config_zid, CatchAll, ROUTER_ZID};
        use super::{publish, stalling, zenohs, FILL_AT_MOST};
        use crate::{CoopConfig, EngineHold, OpenKeyIds};

        /// A client publisher dialling the stand-in at [`STAND_IN_AT`], whose session's
        /// `multi-route-atomic-tx` is on and whose blocking publish that finds no room closes the
        /// session (`stalling`).
        fn publisher(sim: &Sim) -> EngineHold<IpEngine> {
            publisher_under(sim, |_| {})
        }

        /// [`publisher`] under a policy `select` chose more of.
        fn publisher_under(
            sim: &Sim,
            select: impl FnOnce(&mut wz_session_core::policy::SessionPolicy),
        ) -> EngineHold<IpEngine> {
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    tx_queue: stalling(zenohs()),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xb9),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_multi_route_atomic_tx(MultiRouteAtomicTx::On)
                .expect("the test build's domain holds every value");
            select(&mut policy);
            let publisher = sim
                .open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none())
                .expect("the session opens");
            sim.rest(&publisher);
            publisher
        }

        /// All-or-none publishes on a link that takes nothing more each answer at once, with
        /// success and the session open: the stream takes the first frame or owes it, and each
        /// publish after it finds its one face short of room and is sent to none, where a blocking
        /// publish that states nothing waits out its bound and closes the session (CONTROL: the
        /// blocking publishes after them do). Turned red by a publish of the form sent as a
        /// blocking one is (`Session::put_leg` not passing it to
        /// `Session::atomic_on_links`), which waits for the room and closes the session.
        #[test]
        fn an_all_or_none_publish_on_a_full_link_waits_for_no_room_and_keeps_the_session() {
            let atomic = publish(CongestionControl::Block).with_atomic_tx();
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher = publisher(&sim);
                sim.withhold_room(STAND_IN_AT);
                for _ in 0..=FILL_AT_MOST {
                    assert_eq!(
                        publisher.publish_on_wire_all(
                            "demo/atomic",
                            &WireKey::literal(),
                            b"all-or-none",
                            &atomic
                        ),
                        Ok(0)
                    );
                    assert!(
                        !SessionDrive::is_closed(&*publisher),
                        "an all-or-none publish closed the session"
                    );
                }
                for _ in 0..FILL_AT_MOST {
                    if SessionDrive::is_closed(&*publisher) {
                        break;
                    }
                    let _ = publisher.publish_on_wire_all(
                        "demo/atomic",
                        &WireKey::literal(),
                        b"blocking",
                        &publish(CongestionControl::Block),
                    );
                }
                sim.steps_until_closed(
                    &publisher,
                    "CONTROL: a blocking publish on the full link to close the session",
                );
            });
        }

        /// An all-or-none publish that states a retry too and whose one face is short of room on
        /// every pass is told unsent, where the same publish stating none is answered as dropped
        /// (CONTROL). Turned red by the form answering both alike (`atomic::unsent`).
        #[cfg(feature = "admission-retry")]
        #[test]
        fn an_all_or_none_publish_is_told_its_retry_is_spent() {
            use wz_capi_port::FanoutError;
            use wz_session_core::admission_retry::AdmissionRetry;
            use wz_session_core::policy::PublisherAdmissionRetry;

            let atomic = publish(CongestionControl::Block).with_atomic_tx();
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher = publisher_under(&sim, |policy| {
                    policy
                        .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                        .expect("the test build's domain holds every value");
                });
                sim.withhold_room(STAND_IN_AT);
                let put = |options: &wz_session_core::publish_options::PublishOptions<'_>| {
                    publisher.publish_on_wire_all(
                        "demo/atomic",
                        &WireKey::literal(),
                        b"all-or-none",
                        options,
                    )
                };
                for _ in 0..=FILL_AT_MOST {
                    assert_eq!(put(&atomic), Ok(0), "CONTROL: dropped, as a put is");
                }
                let retried = atomic
                    .clone()
                    .with_admission_retry(AdmissionRetry::new(2, 0).expect("a further pass"));
                assert_eq!(put(&retried), Err(FanoutError::RetrySpent));
                assert!(
                    !SessionDrive::is_closed(&*publisher),
                    "a spent retry closed the session"
                );
            });
        }
    }

    /// What a later send made on another thread inside a blocking publish's wait for room is.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Later {
        /// None is made.
        Nothing,
        /// A blocking publish.
        Publish,
        /// A key expression's declaration, which the face is owed.
        Declaration,
    }

    /// What became of the blocking publishes a session made on a full link, the last of them held
    /// waiting for room, and of a later send made on another thread inside that wait.
    struct Overtaken {
        /// The blocking publishes the session made before the later send.
        made: usize,
        /// How many of them the peer heard once the link had room again.
        heard_first: usize,
        /// How many times the peer heard the later publish.
        heard_later: usize,
        /// Whether the later send returned.
        later_returned: bool,
        /// Whether the session was open once both returned.
        open: bool,
        /// The counts of the generations of the face's line once both returned.
        line_left: (LineCount, LineCount),
        /// How many times a pass of a send stood back from the face for a wait ahead of it.
        passed_over: usize,
        /// How many key expressions the peer was declared once the link had room again.
        declared: usize,
    }

    /// [`stalling`] with a blocking publish whose wait is spent dropped and the session kept, so
    /// what each publish came to is read from what the peer hears.
    fn keeping(tx_queue: TxQueueConf) -> TxQueueConf {
        TxQueueConf {
            expiry_keeps_session: true,
            ..stalling(tx_queue)
        }
    }

    /// A client publisher dials a stand-in on TCP whose link then takes nothing more, and makes
    /// blocking publishes until one waits for room. Inside that wait the link is given room for one
    /// write, the room the waiting publish is owed, and `later` is made on another thread: the
    /// wait goes on once the later send has returned or has been passed over for the wait, so
    /// which of the two takes the room is the engine's rule, not the threads' schedule. Where
    /// `close`, the session is closed there, with both waiting. Where `room_after`, the link has
    /// room again once the waiting publish returned, so the later send is written within its own
    /// wait; else it waits that out. Once both returned the link has room and the peer reads what
    /// it was sent.
    fn beside_a_later_send(seed: u64, later: Later, close: bool, room_after: bool) -> Overtaken {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let publisher = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: keeping(zenohs()),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xbc),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&publisher);
        sim.withhold_room(STAND_IN_AT);
        let ran = Rc::new(std::cell::Cell::new(false));
        let kept = Rc::new(RefCell::new(None));
        {
            let ran = Rc::clone(&ran);
            let kept = Rc::clone(&kept);
            let publisher = EngineHold::clone(&publisher);
            sim.beside_withheld_room(move || {
                ran.set(true);
                super::super::sim::room_for_one_write(STAND_IN_AT);
                if later == Later::Nothing {
                    return;
                }
                let behind = EngineHold::clone(&publisher);
                let send = std::thread::spawn(move || match later {
                    Later::Publish => behind
                        .publish_on_wire_all(
                            "demo/later",
                            &WireKey::literal(),
                            b"later",
                            &publish(CongestionControl::Block),
                        )
                        .is_ok(),
                    _ => behind.acquire_keyexpr("demo/declared").is_ok(),
                });
                let bound = std::time::Instant::now() + std::time::Duration::from_secs(30);
                while !send.is_finished()
                    && publisher
                        .takes
                        .passed_behind
                        .load(std::sync::atomic::Ordering::SeqCst)
                        == 0
                    && std::time::Instant::now() < bound
                {
                    std::thread::yield_now();
                }
                if close {
                    SessionDrive::close(&*publisher);
                }
                *kept.borrow_mut() = Some(send);
            });
        }
        let mut made = 0;
        for _ in 0..FILL_AT_MOST {
            let _ = publisher.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &publish(CongestionControl::Block),
            );
            made += 1;
            if ran.get() {
                break;
            }
        }
        assert!(
            ran.get(),
            "CONTROL: a blocking publish waited for room within {FILL_AT_MOST}"
        );
        if room_after {
            sim.give_room(STAND_IN_AT);
        }
        // A later send that never returns is a wait no line ends: the test fails, not hangs.
        let send = kept.borrow_mut().take();
        let mut later_returned = send.is_none();
        if let Some(send) = send {
            let bound = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while !send.is_finished() && std::time::Instant::now() < bound {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            later_returned = send.is_finished();
            if later_returned {
                let _ = send.join().expect("the later send's thread ends");
            }
        }
        let open = !SessionDrive::is_closed(&*publisher);
        let (first, second, _) = publisher.line_of(0);
        sim.give_room(STAND_IN_AT);
        if open {
            sim.rest(&publisher);
        }
        let heard = |payload: &[u8]| {
            peer.seen(|seen| {
                seen.samples
                    .iter()
                    .filter(|(_, heard)| heard.as_slice() == payload)
                    .count()
            })
        };
        Overtaken {
            made,
            heard_first: heard(b"blocking"),
            heard_later: heard(b"later"),
            later_returned,
            open,
            line_left: (first, second),
            declared: peer.seen(|seen| seen.keyexprs.len()),
            passed_over: publisher
                .takes
                .passed_behind
                .load(std::sync::atomic::Ordering::SeqCst),
        }
    }

    /// Fill the link of `sender`, whose room is withheld, with blocking publishes until one waits
    /// for room, which the link gives it for that one write: the next send finds none. CONTROL:
    /// a blocking publish waited for room within [`FILL_AT_MOST`].
    fn fill_until_a_send_waits(sim: &Sim, sender: &EngineHold<IpEngine>, seed: u64) {
        let filled = Rc::new(std::cell::Cell::new(false));
        {
            let filled = Rc::clone(&filled);
            sim.beside_withheld_room(move || {
                filled.set(true);
                super::super::sim::room_for_one_write(STAND_IN_AT);
            });
        }
        for _ in 0..FILL_AT_MOST {
            let _ = sender.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"blocking",
                &publish(CongestionControl::Block),
            );
            if filled.get() {
                break;
            }
        }
        assert!(
            filled.get(),
            "CONTROL: a blocking publish waited for room within {FILL_AT_MOST} (seed {seed:#x})"
        );
    }

    /// A try of a session's lock made inside the next wait for room on its link, as another
    /// thread's take would find it there.
    struct TriedInTheWait {
        /// Whether the lock was free, once the wait ran it.
        free: Rc<std::cell::Cell<Option<bool>>>,
    }

    impl TriedInTheWait {
        /// Inside the next wait for room on the link of `sender`, the session's lock is tried and
        /// let go of at once, and the wait then gives room for one write.
        fn arm(sim: &Sim, sender: &EngineHold<IpEngine>) -> Self {
            let free = Rc::new(std::cell::Cell::new(None));
            {
                let free = Rc::clone(&free);
                let sender = EngineHold::clone(sender);
                sim.beside_withheld_room(move || {
                    free.set(Some(sender.lock_is_free()));
                    super::super::sim::room_for_one_write(STAND_IN_AT);
                });
            }
            Self { free }
        }

        /// Whether the session's lock was free inside the wait, `None` where no wait ran.
        fn free(self) -> Option<bool> {
            self.free.get()
        }
    }

    /// Whether `sender` is still open, its link given room and the session rested where it is.
    fn rested_with_room(sim: &Sim, sender: &EngineHold<IpEngine>) -> bool {
        let open = !SessionDrive::is_closed(&**sender);
        sim.give_room(STAND_IN_AT);
        if open {
            sim.rest(sender);
        }
        open
    }

    /// A session of a client that sends each message as it is made, its link to the stand-in
    /// rested.
    fn opened_on_a_stalling_link(sim: &Sim, zid: u8) -> EngineHold<IpEngine> {
        let sender = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: keeping(zenohs()),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(zid),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&sender);
        sender
    }

    /// On a link with lanes of its own a blocking publish waits for room once every batch its
    /// queue states is full, and not before: with the link's room withheld from its open on, as
    /// many publishes as batches are answered at once, and the one after them waits. Turned red by
    /// a lane that keeps another count than its queue states (`TxLanes::shape`), and by a blocking
    /// publish that is dropped, or answered, with no batch free.
    #[cfg(wz_link_pipeline)]
    #[test]
    fn a_blocking_publish_waits_once_every_batch_of_its_queue_is_full() {
        use wz_session_core::qos::Priority;

        for batches in [1, 2, 16] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let sender = sim.open_ip(
                    sim.config()
                        .with(|config| CoopConfig {
                            tx_queue: TxQueueConf {
                                sizes: [batches; Priority::NUM],
                                ..keeping(zenohs())
                            },
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xbe),
                            ..asks
                        })
                        .dial(vec![format!("tcp/{STAND_IN_AT}")]),
                );
                sim.rest(&sender);
                sim.withhold_room(STAND_IN_AT);
                let waited = Rc::new(std::cell::Cell::new(false));
                {
                    let waited = Rc::clone(&waited);
                    sim.beside_withheld_room(move || {
                        waited.set(true);
                        super::super::sim::room_again(STAND_IN_AT);
                    });
                }
                for made in 1..=batches {
                    assert!(blocking_on_stall(&sender, b"queued").is_ok());
                    assert!(
                        !waited.get(),
                        "publish {made} of {batches} waits for none (seed {seed:#x})"
                    );
                }
                assert!(blocking_on_stall(&sender, b"queued").is_ok());
                assert!(
                    waited.get(),
                    "the publish past {batches} batches waits for room (seed {seed:#x})"
                );
                assert!(rested_with_room(&sim, &sender), "the session is kept");
                let heard = peer.seen(|seen| {
                    seen.samples
                        .iter()
                        .filter(|(_, heard)| heard.as_slice() == b"queued")
                        .count()
                });
                assert_eq!(heard, batches + 1, "each is heard once (seed {seed:#x})");
            });
        }
    }

    /// The build whose links keep a block-first publish that found no room: elsewhere its caller
    /// waits, as a blocking one's does.
    #[cfg(all(wz_link_pipeline, not(feature = "tx-lend-only")))]
    const _: () = assert!(wz_session_core::session_actions::KEEPS_FIRSTS);

    /// A block-first publish of `payload` at `priority` on the stalled link's key: its answer, and
    /// the session's clock it took.
    #[cfg(all(wz_link_pipeline, not(feature = "tx-lend-only")))]
    fn block_first(
        sim: &Sim,
        publisher: &EngineHold<IpEngine>,
        priority: wz_session_core::qos::Priority,
        payload: &'static [u8],
    ) -> (Result<usize, FanoutError>, u64) {
        let started = sim.clock().now_us();
        let answer = publisher.publish_on_wire_all(
            "demo/stall",
            &WireKey::literal(),
            payload,
            &publish(CongestionControl::BlockFirst).with_priority(priority),
        );
        (answer, sim.clock().now_us() - started)
    }

    /// Block-first on a link with no room is zenoh's
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if msg.congestion_control() == CongestionControl::BlockFirst {`):
    /// one publish of a priority waits for the room, its caller answered at once; the next of that
    /// priority waits `wait_before_drop` for the first to leave and is dropped, answered as sent,
    /// the session kept; one of another priority has a place of its own and is answered at once.
    /// Once the link has room the two that waited are heard, each once, and the dropped one is
    /// not. The time is the session's clock, the world's. Turned red by a block-first publish sent
    /// as a blocking one, by a place all priorities share, and by a second one that is kept.
    #[cfg(all(wz_link_pipeline, not(feature = "tx-lend-only")))]
    #[test]
    fn one_block_first_publish_a_priority_waits_and_the_next_is_dropped() {
        use wz_session_core::qos::Priority;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = stalling_publisher(&sim, 0xbf, zenohs());
            sim.rest(&sender);
            sim.withhold_room(STAND_IN_AT);
            // One, which the link takes: another would be waited for in vain, and a peer that is
            // behind since is waited for by no message that may be dropped (`tests::drop_waits`).
            let filled = sender.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"filled",
                &publish(CongestionControl::Drop),
            );
            assert!(filled.is_ok(), "{filled:?} (seed {seed:#x})");

            let (first, took_us) = block_first(&sim, &sender, Priority::DEFAULT, b"first");
            assert!(first.is_ok(), "{first:?} (seed {seed:#x})");
            assert_eq!(took_us, 0, "its caller waits for nothing (seed {seed:#x})");
            let (next, took_us) = block_first(&sim, &sender, Priority::DEFAULT, b"next");
            assert!(next.is_ok(), "{next:?} (seed {seed:#x})");
            assert_eq!(
                took_us, DROP_WAIT_US,
                "and is dropped then (seed {seed:#x})"
            );
            let (other, took_us) = block_first(&sim, &sender, Priority::Background, b"other");
            assert!(other.is_ok(), "{other:?} (seed {seed:#x})");
            assert_eq!(took_us, 0, "a place of its own (seed {seed:#x})");

            assert!(rested_with_room(&sim, &sender), "kept (seed {seed:#x})");
            let heard = |payload: &[u8]| {
                peer.seen(|seen| {
                    seen.samples
                        .iter()
                        .filter(|(_, heard)| heard.as_slice() == payload)
                        .count()
                })
            };
            assert_eq!(
                [&b"filled"[..], b"first", b"next", b"other"].map(heard),
                [1, 1, 0, 1],
                "what waited left and what was dropped did not (seed {seed:#x})"
            );
        });
    }

    /// The block-first publish that waits is a blocking one but for its caller, who has gone on:
    /// one that finds no room for `wait_before_close` closes the session, as zenoh's background
    /// push does, and no sooner. Turned red by one dropped when its wait is spent, and by one that
    /// waits for ever.
    #[cfg(all(wz_link_pipeline, not(feature = "tx-lend-only")))]
    #[test]
    fn a_block_first_publish_that_waits_out_its_wait_closes_the_session() {
        use wz_session_core::qos::Priority;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = stalling_publisher(&sim, 0xbe, zenohs());
            sim.rest(&sender);
            sim.withhold_room(STAND_IN_AT);
            let filled = sender.publish_on_wire_all(
                "demo/stall",
                &WireKey::literal(),
                b"filled",
                &publish(CongestionControl::Drop),
            );
            assert!(filled.is_ok(), "{filled:?} (seed {seed:#x})");

            let (first, took_us) = block_first(&sim, &sender, Priority::DEFAULT, b"first");
            assert!(first.is_ok(), "{first:?} (seed {seed:#x})");
            assert_eq!(took_us, 0, "its caller waits for nothing (seed {seed:#x})");
            assert!(
                !SessionDrive::is_closed(&*sender),
                "nor closes anything (seed {seed:#x})"
            );
            sim.advance_ms(CLOSE_WAIT_US / 1_000 - 1);
            for _ in 0..4 {
                let _ = SessionDrive::step_once(&*sender, 0);
            }
            assert!(
                !SessionDrive::is_closed(&*sender),
                "a millisecond before its wait is out (seed {seed:#x})"
            );
            sim.advance_ms(1);
            sim.steps_until_closed(&sender, "the session to close after the wait");
        });
    }

    /// A subscriber on `keyexpr` declared on the wire, which hears nothing the test reads.
    fn subscribe(
        sender: &EngineHold<IpEngine>,
        keyexpr: &str,
    ) -> Result<wz_capi_port::EntityRow, wz_capi_port::Refusal> {
        sender
            .declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    wz_capi_port::SubscriberSink::shared(
                        |_: &wz_session_core::sink::SampleRef<'_>| {},
                    ),
                ),
            )
            .map(|declared| declared.id)
    }

    /// Where each face has a place of its own a kept put waits for room as it says it rides, and not
    /// as its entity's levels did when its door read them: another thread may have changed them,
    /// and kept the put, in between. On a link with no room a put kept to be dropped is, and leaves
    /// the session open, though its door read levels that wait; CONTROL: one kept to wait does, past
    /// the deadline that closes the session, though its door read levels that drop. One that states
    /// levels of its own waits by those, whatever it was kept with. Turned red by a kept put judged
    /// by what its door read (`Session::put_prepared`), or one of its own levels by what the plan
    /// keeps (`Session::kept_drops`).
    #[cfg(wz_face_places)]
    #[test]
    fn a_kept_put_waits_for_room_as_the_put_kept_says() {
        use std::sync::atomic::Ordering::SeqCst;
        use wz_session_core::publish_options::QosLevels;
        each_seed(|seed| {
            for (kept, read, own) in [
                (CongestionControl::Drop, CongestionControl::Block, None),
                (CongestionControl::Block, CongestionControl::Drop, None),
                (
                    CongestionControl::Block,
                    CongestionControl::Block,
                    Some(CongestionControl::Drop),
                ),
                (
                    CongestionControl::Drop,
                    CongestionControl::Drop,
                    Some(CongestionControl::Block),
                ),
            ] {
                let sim = Sim::new(seed);
                let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
                let publisher = stalling_publisher_scoped(
                    &sim,
                    0xba,
                    zenohs(),
                    WriteFilterScope::Session,
                    false,
                );
                let (_hold, filter) =
                    declared_publisher(&sim, &publisher, &peer, "demo/kept", kept);
                sim.rest(&publisher);
                let first = declared_put(&publisher, filter, b"first", kept);
                assert_eq!(first, (FilteredPut::Sent(Ok(0)), false), "sent and kept");
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                fill_until_a_send_waits(&sim, &publisher, seed);
                let sent = publisher.takes.prepared.load(SeqCst);
                let levels = |congestion| {
                    let params = publish(congestion).plain_put_params();
                    QosLevels::of_plain(&params.expect("a plain put"))
                };
                let facts = crate::tests::facts_of(levels(read));
                let started = sim.clock().now_us();
                let answer = publisher.publish_kept_own(
                    filter,
                    &b"second".into(),
                    facts,
                    &wz_session_core::publish_options::WriteOwn::riding(
                        wz_session_core::qos::OwnLevels::of(own.map(levels)),
                    ),
                );
                let took_us = sim.clock().now_us() - started;
                assert!(answer.is_some(), "a kept put stands (seed {seed:#x})");
                assert_eq!(
                    publisher.takes.prepared.load(SeqCst) - sent,
                    1,
                    "CONTROL: the put is sent as kept (seed {seed:#x})"
                );
                let waits = own.unwrap_or(kept) == CongestionControl::Block;
                assert_eq!(
                    (took_us >= CLOSE_WAIT_US, took_us < NOT_HELD_US),
                    (waits, !waits),
                    "kept as {kept:?}, read as {read:?}, own {own:?}: {answer:?} in {took_us} us \
                     (seed {seed:#x})"
                );
                if waits {
                    sim.steps_until_closed(&publisher, "the session to close after the wait");
                } else {
                    assert!(
                        rested_with_room(&sim, &publisher),
                        "a dropped put leaves the session open (seed {seed:#x})"
                    );
                }
            }
        });
    }

    /// The takes of the session's lock, outside its waits for room (`room_wait`), that one
    /// blocking put on `demo/stall` made on `sender`, beside what the put answered.
    #[cfg(any(wz_face_places, wz_send_lock))]
    fn put_takes(sender: &EngineHold<IpEngine>) -> (usize, Result<usize, FanoutError>) {
        use std::sync::atomic::Ordering::SeqCst;
        sender.takes.live_sites.lock().clear();
        sender.takes.track_sites.store(true, SeqCst);
        let answer = sender.publish_on_wire_all(
            "demo/stall",
            &WireKey::literal(),
            b"blocking",
            &publish(CongestionControl::Block),
        );
        sender.takes.track_sites.store(false, SeqCst);
        let sites = std::mem::take(&mut *sender.takes.live_sites.lock());
        let takes = sites
            .into_iter()
            .filter(|((file, _), _)| !file.ends_with("room_wait.rs"))
            .map(|(_, takes)| takes)
            .sum();
        (takes, answer)
    }

    /// A blocking put whose link had no room on its first pass takes the session's lock no more
    /// often than one its link took at once: the one take that decided it read its faces and
    /// named its key, and the pass after its wait for room sends that leg under the send places
    /// alone. CONTROL: the put waited, the wait gave room for one write, and the put was taken.
    /// Turned red by a pass after a wait that takes the session again to read the put's faces or
    /// name its key (`Session::put_on_faces`).
    #[cfg(any(wz_face_places, wz_send_lock))]
    #[test]
    fn a_put_that_waits_for_room_is_decided_by_its_one_take() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xbe);
            let _ = put_takes(&sender);
            let (at_once, answer) = put_takes(&sender);
            assert!(
                answer.is_ok(),
                "a put with room failed: {answer:?} (seed {seed:#x})"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let waited = Rc::new(std::cell::Cell::new(false));
            {
                let waited = Rc::clone(&waited);
                sim.beside_withheld_room(move || {
                    waited.set(true);
                    super::super::sim::room_for_one_write(STAND_IN_AT);
                });
            }
            let (after_a_wait, answer) = put_takes(&sender);
            assert!(
                waited.get(),
                "CONTROL: the put waited for room (seed {seed:#x})"
            );
            assert!(
                answer.is_ok(),
                "CONTROL: the put was taken in its wait: {answer:?} (seed {seed:#x})"
            );
            assert_eq!(
                after_a_wait, at_once,
                "a put that waited for room took the session as often as one taken at once \
                 (seed {seed:#x})"
            );
            assert!(
                rested_with_room(&sim, &sender),
                "the session is kept (seed {seed:#x})"
            );
        });
    }

    /// A blocking put on two faces, the link of one full, is taken by the face with room on its
    /// first pass and offered after the wait for room to the full face alone: the face with room
    /// hears it once, and the full one hears it once it has room. CONTROL: the put waited. Turned
    /// red by a pass after the wait that walks every face again (the free face hears it twice), or
    /// one that leaves the full face out (it never hears it).
    #[cfg(feature = "listen")]
    #[test]
    fn a_put_that_waits_on_one_face_offers_that_face_alone_again() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let full = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let free = sim.tcp_stand_in(SECOND_AT, 0xc9, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xc4);
            sender
                .attach_face(&format!("tcp/{SECOND_AT}"))
                .expect("the second stand-in is dialled");
            sim.steps_until(&sender, 0, "both faces to be up", || sender.faces_up() == 2);
            sim.rest(&sender);
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let waited = Rc::new(std::cell::Cell::new(false));
            {
                let waited = Rc::clone(&waited);
                sim.beside_withheld_room(move || {
                    waited.set(true);
                    super::super::sim::room_for_one_write(STAND_IN_AT);
                });
            }
            let answer = sender.publish_on_wire_all(
                "demo/both",
                &WireKey::literal(),
                b"both",
                &publish(CongestionControl::Block),
            );
            assert!(
                waited.get(),
                "CONTROL: the put waited for room (seed {seed:#x})"
            );
            assert!(
                answer.is_ok(),
                "the put failed: {answer:?} (seed {seed:#x})"
            );
            assert!(
                rested_with_room(&sim, &sender),
                "the session is kept (seed {seed:#x})"
            );
            sim.turn();
            let heard = |peer: &StandIn| {
                peer.seen(|seen| {
                    seen.samples
                        .iter()
                        .filter(|(_, payload)| payload.as_slice() == b"both")
                        .count()
                })
            };
            assert_eq!(
                heard(&free),
                1,
                "the face with room heard the put once (seed {seed:#x})"
            );
            assert_eq!(
                heard(&full),
                1,
                "the full face heard the put once (seed {seed:#x})"
            );
        });
    }

    /// A blocking get whose link has no room for its request waits for that room with nothing of
    /// the session held, as a blocking publish does (`Session::until_room`): inside the wait
    /// the session's lock is free to another thread's take, and the room given there for one write
    /// takes the waiting request, so the get is issued and its peer reads it once the link has
    /// room again. CONTROL: blocking publishes filled the link's queue first. Turned red by a get
    /// whose request waits for its link's room under the session's lock, in its own send: the
    /// wait is spent there, the get refused with its link's expiry, and any other thread's
    /// take of the session waits it out.
    #[cfg(feature = "query")]
    #[test]
    fn a_get_waits_for_its_links_room_with_the_session_free() {
        use super::super::get::{ask, remote_get};

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let asker = opened_on_a_stalling_link(&sim, 0xbd);
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &asker, seed);
            let tried = TriedInTheWait::arm(&sim, &asker);
            let queries = peer.seen(|seen| seen.queries);
            // A get that may not be dropped, as zenoh-pico's default get options make it.
            let blocking = remote_get().with_congestion_control(CongestionControl::Block);
            let asked = ask(&asker, "demo/stall/q", &blocking, None).0;
            let free = tried.free();
            assert_eq!(
                asked,
                Ok(1),
                "the get's request waits for its link's room and takes the room given in that \
                 wait: the get is issued (seed {seed:#x})"
            );
            assert_eq!(
                free,
                Some(true),
                "the session's lock is free while the get waits for room (seed {seed:#x})"
            );
            let open = rested_with_room(&sim, &asker);
            let reached = peer.seen(|seen| seen.queries) - queries;
            assert_eq!(
                reached, 1,
                "the issued get's request reaches the peer (seed {seed:#x})"
            );
            assert!(open, "the session is kept (seed {seed:#x})");
        });
    }

    /// A get on one face whose link has room goes out by the one pass its decision hands it to: it
    /// enters no wait for room, and no walk of what the faces are owed is made around its
    /// decision, as none is owed anything, and its faces are walked once. The same get on a link
    /// with no room at that pass enters that wait once and answers its caller, and reaches its
    /// peer, as the first did.
    /// CONTROL: the second get waited, and was given room inside its wait. Turned red by a get
    /// with room sent through the wait (`Session::own_after_take` calling `Session::until_room`
    /// before its first pass), by a walk of the faces owed nothing (`Session::tell_faces_owed`),
    /// by a second walk of the faces to find whom it is asked of (`Session::faces_reached`),
    /// and by passes after the first that answer or write the request otherwise than it does.
    #[cfg(all(feature = "query", wz_send_lock))]
    #[test]
    fn a_get_with_room_goes_out_in_one_pass_and_one_without_answers_the_same() {
        use super::super::get::{ask, remote_get};
        use std::sync::atomic::Ordering::Relaxed;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let asker = opened_on_a_stalling_link(&sim, 0xcb);
            let counts = || {
                (
                    asker.takes.room_waits.load(Relaxed),
                    asker.takes.owed_walks.load(Relaxed),
                    asker.takes.get_face_walks.load(Relaxed),
                )
            };
            let blocking = remote_get().with_congestion_control(CongestionControl::Block);
            let before = counts();
            let with_room = ask(&asker, "demo/stall/q", &blocking, None).0;
            let after = counts();
            assert_eq!(
                (after.0 - before.0, after.1 - before.1, after.2 - before.2),
                (0, 0, 1),
                "the get with room waits for none, walks no owed face and walks its faces once \
                 (seed {seed:#x})"
            );
            sim.rest(&asker);
            assert_eq!(
                peer.seen(|seen| seen.queries),
                1,
                "the get with room reaches its peer once (seed {seed:#x})"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &asker, seed);
            let waited = Rc::new(std::cell::Cell::new(false));
            {
                let waited = Rc::clone(&waited);
                sim.beside_withheld_room(move || {
                    waited.set(true);
                    super::super::sim::room_again(STAND_IN_AT);
                });
            }
            let before = counts();
            let without_room = ask(&asker, "demo/stall/q", &blocking, None).0;
            assert!(
                waited.get(),
                "CONTROL: the second get waited for room (seed {seed:#x})"
            );
            assert_eq!(
                counts().0 - before.0,
                1,
                "it entered the wait once (seed {seed:#x})"
            );
            assert_eq!(
                without_room, with_room,
                "both gets answer their caller the same (seed {seed:#x})"
            );
            assert_eq!(with_room, Ok(1), "each on its one face (seed {seed:#x})");
            assert!(rested_with_room(&sim, &asker), "the session is kept");
            assert_eq!(
                peer.seen(|seen| seen.queries),
                2,
                "the get that waited reaches its peer once (seed {seed:#x})"
            );
        });
    }

    /// A get made while its link owes its peer a declaration it had no room for is written after
    /// it, once: inside the get's wait for room the link is given room again, and the peer reads
    /// the declaration and one query. CONTROL: blocking publishes filled the link's queue before
    /// the declaration was made. Turned red by a get written past the owed declaration, refused
    /// for it, or written both by the hold that tells the face the declaration and by the passes
    /// after it (`Session::own_after_take`).
    #[cfg(feature = "query")]
    #[test]
    fn a_get_behind_an_owed_declaration_is_written_once_after_it() {
        use super::super::get::{ask, remote_get};

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let asker = opened_on_a_stalling_link(&sim, 0xc0);
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &asker, seed);
            let before = peer.seen(|seen| (seen.subscribers.len(), seen.queries));
            subscribe(&asker, "demo/stall/s").expect("the subscriber is declared");
            let waited = Rc::new(std::cell::Cell::new(false));
            {
                let waited = Rc::clone(&waited);
                sim.beside_withheld_room(move || {
                    waited.set(true);
                    super::super::sim::room_again(STAND_IN_AT);
                });
            }
            let blocking = remote_get().with_congestion_control(CongestionControl::Block);
            let asked = ask(&asker, "demo/stall/q", &blocking, None).0;
            assert!(
                waited.get(),
                "CONTROL: the get waited for room (seed {seed:#x})"
            );
            assert_eq!(asked, Ok(1), "the get is issued (seed {seed:#x})");
            assert!(rested_with_room(&sim, &asker), "the session is kept");
            let after = peer.seen(|seen| (seen.subscribers.len(), seen.queries));
            assert_eq!(
                (after.0 - before.0, after.1 - before.1),
                (1, 1),
                "the peer reads the declaration and the query once each (seed {seed:#x})"
            );
        });
    }

    /// A get sent while no face is owed a declaration walks no face for what it is owed, before it
    /// or after it. CONTROL: the peer reads the query, and one sent while its link owes the peer a
    /// declaration it had no room for walks the faces, but where the request is written after the
    /// take, each face written what it alone is owed before it. Turned red by a send that walks the
    /// faces where none is owed anything (`Session::tell_faces_owed`), and there by a get decided
    /// under the faces' send lock (`Session::issue_order`).
    #[cfg(all(feature = "query", not(wz_plans), not(wz_told_at_once)))]
    #[test]
    fn a_get_sent_while_no_face_is_owed_walks_no_face() {
        use super::super::get::{ask, remote_get};
        use std::sync::atomic::Ordering::SeqCst;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let asker = opened_on_a_stalling_link(&sim, 0xc5);
            let walks = || asker.takes.owed_walks.load(SeqCst);
            let before = walks();
            assert_eq!(ask(&asker, "demo/q", &remote_get(), None).0, Ok(1));
            assert_eq!(
                walks() - before,
                0,
                "no face is owed anything (seed {seed:#x})"
            );
            sim.rest(&asker);
            assert_eq!(
                peer.seen(|seen| seen.queries),
                1,
                "CONTROL: the query is read"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &asker, seed);
            subscribe(&asker, "demo/stall/s").expect("the subscriber is declared");
            let before = walks();
            let _ = ask(&asker, "demo/q", &remote_get(), None);
            #[cfg(not(wz_send_lock))]
            assert!(
                walks() > before,
                "CONTROL: a declaration is owed (seed {seed:#x})"
            );
            #[cfg(wz_send_lock)]
            assert_eq!(
                walks(),
                before,
                "the request's face is written what it is owed, no other looked at (seed {seed:#x})"
            );
        });
    }

    /// A get takes no slot of the session's plans, where its request is written after the take that
    /// decided it under each face's own place: no slot another operation holds holds it up, and it
    /// copies no entry. CONTROL: the peer reads the query, and a declaration takes a slot. Turned red
    /// by a get decided through a plan (`Session::issue_order`).
    #[cfg(all(wz_request_after_take, wz_plans))]
    #[test]
    fn a_get_takes_no_slot_of_the_plans() {
        use super::super::get::{ask, remote_get};
        use std::sync::atomic::Ordering::SeqCst;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let asker = opened_on_a_stalling_link(&sim, 0xc6);
            let begun = || asker.takes.plans_begun.load(SeqCst);
            let before = begun();
            assert_eq!(ask(&asker, "demo/q", &remote_get(), None).0, Ok(1));
            assert_eq!(begun(), before, "the get takes a slot (seed {seed:#x})");
            subscribe(&asker, "demo/s").expect("the subscriber is declared");
            assert!(
                begun() > before,
                "CONTROL: a declaration takes a slot (seed {seed:#x})"
            );
            sim.rest(&asker);
            assert_eq!(
                peer.seen(|seen| seen.queries),
                1,
                "CONTROL: the query is read"
            );
        });
    }

    /// A declaration whose link has no room for it waits for none, in every form: the face is owed
    /// it, and the peer reads it once the link has room again, written by the face's read. No wait
    /// for room runs, so a try of the session's lock armed inside one never runs.
    /// CONTROL: blocking publishes filled the link's queue first. Turned red by a declaration that
    /// waits for its link's room under the take that made it, which holds every other take of the
    /// session (docs/design/kept-room-and-owed-retractions.md), and by an owed declaration the
    /// face's read never writes.
    #[test]
    fn a_declaration_with_no_room_is_owed_to_its_face() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xbe);
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let tried = TriedInTheWait::arm(&sim, &sender);
            let before = peer.seen(|seen| seen.subscribers.len());
            let declared = subscribe(&sender, "demo/stall/s");
            let free = tried.free();
            assert!(
                declared.is_ok(),
                "the subscriber is declared: {declared:?} (seed {seed:#x})"
            );
            assert_eq!(
                free, None,
                "the declaration waits for no room, its face owed it (seed {seed:#x})"
            );
            let open = rested_with_room(&sim, &sender);
            assert_eq!(
                peer.seen(|seen| seen.subscribers.len()) - before,
                1,
                "the declaration reaches the peer (seed {seed:#x})"
            );
            assert!(open, "the session is kept (seed {seed:#x})");
        });
    }

    /// A declaration one face's link has no room for is told to the other face as it is made, and to
    /// the first once its link has room, once each. CONTROL: the second face's peer has heard it
    /// before the first link is given room. Turned red by a face marked owed what another face's
    /// link had no room for, or one that took it told it again (`Replays::tell_made_faces`,
    /// `Replays::owe_made`).
    #[cfg(all(feature = "listen", not(wz_told_at_once)))]
    #[test]
    fn a_declaration_one_face_has_no_room_for_is_told_to_the_other_as_it_is_made() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let stalled = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xce);
            sender
                .attach_face(&format!("tcp/{SECOND_AT}"))
                .expect("the second stand-in is dialled");
            sim.steps_until(&sender, 0, "both faces to be up", || sender.faces_up() == 2);
            sim.rest(&sender);
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let heard =
                || [&stalled, &reading].map(|peer| peer.seen(|seen| seen.subscribers.len()));
            let before = heard();
            subscribe(&sender, "demo/stall/two").expect("the subscriber is declared");
            sim.turn();
            assert_eq!(
                heard(),
                [before[0], before[1] + 1],
                "CONTROL: the link with room is told it as it is made (seed {seed:#x})"
            );
            assert!(rested_with_room(&sim, &sender), "the session is kept");
            assert_eq!(
                heard(),
                before.map(|heard| heard + 1),
                "each is told it once (seed {seed:#x})"
            );
        });
    }

    /// A row an operation made is owed to the one face whose link was not lent for it, whichever of
    /// the two that is, and to no face that took it. Turned red by every face marked owed what one
    /// was not told (`Replays::owe_made`): the operation's own write of what is owed would let go
    /// of the mark again, so no peer would hear a difference.
    #[cfg(all(feature = "listen", not(wz_told_at_once)))]
    #[test]
    fn a_row_a_link_was_not_lent_for_is_owed_to_its_face_alone() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _first = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let _second = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xd2);
            sender
                .attach_face(&format!("tcp/{SECOND_AT}"))
                .expect("the second stand-in is dialled");
            sim.steps_until(&sender, 0, "both faces to be up", || sender.faces_up() == 2);
            let row = subscribe(&sender, "demo/stall/owed/one").expect("the subscriber");
            sim.rest(&sender);
            assert_eq!(
                sender.marked_owed().0,
                Vec::<usize>::new(),
                "CONTROL: neither face is owed anything (seed {seed:#x})"
            );
            let owed = sender.owed_where_not_lent(row);
            assert_eq!(owed.len(), 2, "CONTROL: both faces are asked for");
            for (refuses, marked) in owed {
                assert_eq!(marked, [refuses], "that face alone (seed {seed:#x})");
            }
        });
    }

    /// A declaration made while its face still owes an earlier one goes after it, though the link
    /// has room again by then and the face was not read in between. CONTROL: the link had no room
    /// for the first. Turned red by a face that owes something told a new declaration straight
    /// (`Replays::takes_changes` read for no debt in `Replays::tell_made_faces`).
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_declaration_behind_an_owed_one_goes_after_it() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xcf);
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let before = peer.seen(|seen| seen.subscribers.len());
            subscribe(&sender, "demo/stall/first").expect("the first is declared");
            assert_eq!(
                peer.seen(|seen| seen.subscribers.len()),
                before,
                "CONTROL: the first is owed (seed {seed:#x})"
            );
            sim.give_room(STAND_IN_AT);
            subscribe(&sender, "demo/stall/second").expect("the second is declared");
            sim.rest(&sender);
            let told = peer.seen(|seen| seen.subscribers[before..].to_vec());
            assert_eq!(
                told.len(),
                2,
                "each is told once: {told:?} (seed {seed:#x})"
            );
            assert!(
                told[0] < told[1],
                "in the order they were made: {told:?} (seed {seed:#x})"
            );
        });
    }

    /// A declaration each link takes as it is made leaves no face owing, so no face is walked for
    /// what it is owed. CONTROL: one whose link has no room is owed, and walked for. Turned red by
    /// a declaration marked owed before it is offered to a link (`Replays::hand_declared`).
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_declaration_its_link_takes_is_walked_for_by_none() {
        use std::sync::atomic::Ordering::Relaxed;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xd1);
            let walks = || sender.takes.owed_walks.load(Relaxed);
            let before = (walks(), peer.seen(|seen| seen.subscribers.len()));
            subscribe(&sender, "demo/stall/taken").expect("the subscriber is declared");
            assert_eq!(walks(), before.0, "none is owed anything (seed {seed:#x})");
            sim.rest(&sender);
            assert_eq!(
                peer.seen(|seen| seen.subscribers.len()),
                before.1 + 1,
                "the peer is told it (seed {seed:#x})"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let before = walks();
            subscribe(&sender, "demo/stall/owed").expect("the subscriber is declared");
            assert!(walks() > before, "CONTROL: it is owed (seed {seed:#x})");
            assert!(rested_with_room(&sim, &sender), "the session is kept");
        });
    }

    /// A retraction each link takes as its row goes leaves no face owing, so no face is walked for
    /// what it is owed, and the peer reads it once. CONTROL: one whose link has no room is owed,
    /// and walked for. Turned red by a row whose going marks the faces told it before its
    /// retraction is offered to a link (`Replays::hand_gone`).
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_retraction_its_link_takes_is_walked_for_by_none() {
        use std::sync::atomic::Ordering::Relaxed;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xd2);
            let walks = || sender.takes.owed_walks.load(Relaxed);
            let taken = subscribe(&sender, "demo/stall/taken").expect("the subscriber");
            let owed = subscribe(&sender, "demo/stall/owed").expect("the subscriber");
            sim.rest(&sender);
            let before = walks();
            let _ = sender.undeclare_entity(taken);
            assert_eq!(walks(), before, "none is owed anything (seed {seed:#x})");
            sim.rest(&sender);
            assert_eq!(
                peer.seen(|seen| seen.undeclared_subscribers.len()),
                1,
                "the peer is told it (seed {seed:#x})"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let before = walks();
            let _ = sender.undeclare_entity(owed);
            assert!(walks() > before, "CONTROL: it is owed (seed {seed:#x})");
            assert!(rested_with_room(&sim, &sender), "the session is kept");
        });
    }

    /// A retraction whose link has no room for it waits for none, in every form, as a declaration:
    /// the subscriber declared while the link had room is retracted with no room, the face is owed
    /// the retraction, and the peer reads it once the link has room again. CONTROL: the declaration
    /// reached the peer, and blocking publishes filled the link's queue. Turned red by a retraction
    /// that waits for its link's room under the take that made it, and by an owed retraction the
    /// face's read never writes.
    #[test]
    fn a_retraction_with_no_room_is_owed_to_its_face() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xbf);
            let row = subscribe(&sender, "demo/stall/r").expect("CONTROL: the subscriber");
            sim.rest(&sender);
            assert_eq!(
                peer.seen(|seen| seen.subscribers.len()),
                1,
                "CONTROL: the declaration reached the peer (seed {seed:#x})"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let tried = TriedInTheWait::arm(&sim, &sender);
            let retracted = sender.undeclare_entity(row);
            let free = tried.free();
            assert_eq!(
                retracted,
                wz_capi_port::Retraction::Retracted,
                "the subscriber is retracted (seed {seed:#x})"
            );
            assert_eq!(
                free, None,
                "the retraction waits for no room, its face owed it (seed {seed:#x})"
            );
            let open = rested_with_room(&sim, &sender);
            assert_eq!(
                peer.seen(|seen| seen.undeclared_subscribers.len()),
                1,
                "the retraction reaches the peer (seed {seed:#x})"
            );
            assert!(open, "the session is kept (seed {seed:#x})");
        });
    }

    /// A declaration made while its link has no room is owed to the face, in every form, and one
    /// retracted before the link has room is told to the peer as
    /// neither: the face was never told it, so it is owed no retraction, and its declaration is
    /// owed no more. CONTROL: a second declaration made with no room and kept is told once the
    /// link has room. Turned red by a retraction owed to a face never told the declaration (the
    /// peer is told a retraction of an id it never held), and by a declaration written after its
    /// retraction.
    #[test]
    fn a_declaration_retracted_before_its_link_has_room_is_told_to_the_peer_as_neither() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xc1);
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            let before = peer.seen(|seen| seen.subscriber_changes.len());
            let kept = subscribe(&sender, "demo/stall/kept");
            let gone = subscribe(&sender, "demo/stall/gone");
            assert!(
                kept.is_ok() && gone.is_ok(),
                "both subscribers are declared with no room: {kept:?} {gone:?} (seed {seed:#x})"
            );
            let retracted = gone.map(|row| sender.undeclare_entity(row));
            assert_eq!(
                retracted,
                Ok(wz_capi_port::Retraction::Retracted),
                "the second is retracted with no room (seed {seed:#x})"
            );
            let open = rested_with_room(&sim, &sender);
            let told = peer.seen(|seen| seen.subscriber_changes[before..].to_vec());
            assert!(
                matches!(told.as_slice(), [(true, _)]),
                "the peer is told the kept declaration and nothing of the retracted one: \
                 {told:?} (seed {seed:#x})"
            );
            assert!(open, "the session is kept (seed {seed:#x})");
        });
    }

    /// A told subscriber retracted and its key declared again while the link has no room are told in the order they were made: the
    /// retraction of the old id first, then the declaration under a new id, as the face is owed
    /// every retraction before any declaration. CONTROL: the first subscriber was told while the
    /// link had room. Turned red by a declaration written ahead of a retraction owed before it,
    /// and by a redeclaration that reuses the retracted id.
    #[test]
    fn a_retraction_and_a_redeclaration_made_with_no_room_are_told_retraction_first() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xc2);
            let first = subscribe(&sender, "demo/stall/again").expect("CONTROL: the subscriber");
            sim.rest(&sender);
            let told = peer.seen(|seen| seen.subscriber_changes.clone());
            assert_eq!(
                told.len(),
                1,
                "CONTROL: the first subscriber was told (seed {seed:#x})"
            );
            let first_id = told[0].1;
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            assert_eq!(
                sender.undeclare_entity(first),
                wz_capi_port::Retraction::Retracted,
                "the subscriber is retracted with no room (seed {seed:#x})"
            );
            let again = subscribe(&sender, "demo/stall/again");
            assert!(
                again.is_ok(),
                "the key is declared again with no room: {again:?} (seed {seed:#x})"
            );
            let open = rested_with_room(&sim, &sender);
            let told = peer.seen(|seen| seen.subscriber_changes[1..].to_vec());
            assert!(
                matches!(
                    told.as_slice(),
                    [(false, gone), (true, again)] if *gone == first_id && *again != first_id
                ),
                "the old id's retraction is told, then the new id's declaration: {told:?} \
                 (seed {seed:#x})"
            );
            assert!(open, "the session is kept (seed {seed:#x})");
        });
    }

    /// Subscribers on keys of their own, `count` of them, each told to the peer while the link has
    /// room.
    fn told_subscribers(
        sim: &Sim,
        sender: &EngineHold<IpEngine>,
        count: usize,
    ) -> Vec<wz_capi_port::EntityRow> {
        let rows = (0..count)
            .map(|n| subscribe(sender, &format!("demo/stall/told/{n:02}")).expect("CONTROL: room"))
            .collect();
        sim.rest(sender);
        rows
    }

    /// Every retraction made while the link has no room is told to the peer once the link has room, in the order made, however many there are
    /// (more than a store of sixteen would keep), and the link is kept: each retraction is read
    /// off the told set of the row it ends, whose slot no row takes until every face told the row
    /// is told its retraction. CONTROL: each subscriber was told while the link had room. Turned
    /// red by an owed retraction dropped or reordered, and by a retraction past a store of their
    /// own, which ends the link (a client's session with it).
    #[test]
    fn every_retraction_made_with_no_room_is_told_in_order_and_the_link_kept() {
        const MANY: usize = 24;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xc4);
            let rows = told_subscribers(&sim, &sender, MANY);
            let ids = peer.seen(|seen| seen.subscribers.clone());
            assert_eq!(
                ids.len(),
                MANY,
                "CONTROL: each subscriber was told (seed {seed:#x})"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            for row in rows {
                assert_eq!(
                    sender.undeclare_entity(row),
                    wz_capi_port::Retraction::Retracted,
                    "each subscriber is retracted with no room (seed {seed:#x})"
                );
            }
            let open = rested_with_room(&sim, &sender);
            assert!(open, "the session is kept (seed {seed:#x})");
            assert_eq!(
                peer.seen(|seen| seen.undeclared_subscribers.clone()),
                ids,
                "each retraction is told, in the order made (seed {seed:#x})"
            );
        });
    }

    /// A kind of entity of which a session at its bound changes the whole set at once
    /// ([`changed_whole_beside_a_peer_that_reads_nothing`]).
    #[cfg(not(wz_told_at_once))]
    struct ChangedKind {
        /// How many of them a session holds.
        bound: usize,
        declare: fn(
            &EngineHold<IpEngine>,
            &str,
        ) -> Result<wz_capi_port::EntityRow, wz_capi_port::Refusal>,
        /// Each declaration (`true`) and retraction of the kind the peer was told, in the order
        /// they arrived.
        told: fn(&super::super::Seen) -> &[(bool, u64)],
    }

    /// A session at its bound of `kind` changes them all at once beside a peer that reads nothing:
    /// as many as the table has slots idle are retracted and declared again before the peer is
    /// told any of it, and once its link has room it is told the retractions and then the
    /// declarations, each once. CONTROL: at the bound one more is refused, before the change and
    /// after it.
    #[cfg(not(wz_told_at_once))]
    fn changed_whole_beside_a_peer_that_reads_nothing(kind: &ChangedKind) {
        use wz_session_core::limits::SessionLimits;

        // The slots of the one table a session at its bound of the kind leaves idle: those of each
        // other kind the build keeps rows of.
        let rows = crate::arena::table_rows(&SessionLimits::BUILD).expect("the build's own");
        let idle = (rows.subscribers
            + rows.queryable_rows()
            + rows.tokens
            + rows.liveliness_subscribers
            + rows.matching_listeners)
            - kind.bound;
        let changed = kind.bound.min(idle);
        assert_ne!(changed, 0, "CONTROL: the table has idle slots");
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = opened_on_a_stalling_link(&sim, 0xc5);
            let rows: Vec<_> = (0..kind.bound)
                .map(|n| {
                    (kind.declare)(&sender, &format!("demo/stall/told/{n:02}"))
                        .expect("CONTROL: room")
                })
                .collect();
            sim.rest(&sender);
            let full = |when: &str| {
                assert_eq!(
                    (kind.declare)(&sender, "demo/stall/past").err(),
                    Some(wz_capi_port::Refusal::TableFull),
                    "CONTROL: one past the bound {when} (seed {seed:#x})"
                );
            };
            full("before");
            let before = peer.seen(|seen| (kind.told)(seen).len());
            assert_eq!(
                before, kind.bound,
                "CONTROL: each was told (seed {seed:#x})"
            );
            sim.withhold_room(STAND_IN_AT);
            fill_until_a_send_waits(&sim, &sender, seed);
            for row in rows.into_iter().take(changed) {
                assert_eq!(
                    sender.undeclare_entity(row),
                    wz_capi_port::Retraction::Retracted,
                    "each is retracted with no room (seed {seed:#x})"
                );
            }
            for n in 0..changed {
                let again = (kind.declare)(&sender, &format!("demo/stall/again/{n:02}"));
                assert!(
                    again.is_ok(),
                    "{n} of {changed} is declared again: {again:?} (seed {seed:#x})"
                );
            }
            full("after");
            assert_eq!(
                peer.seen(|seen| (kind.told)(seen).len()),
                before,
                "CONTROL: the peer is told none of it yet (seed {seed:#x})"
            );
            assert!(rested_with_room(&sim, &sender), "the session is kept");
            let told: Vec<bool> = peer.seen(|seen| {
                (kind.told)(seen)[before..]
                    .iter()
                    .map(|(declared, _)| *declared)
                    .collect()
            });
            let expected: Vec<bool> = [false, true]
                .iter()
                .flat_map(|declared| std::iter::repeat_n(*declared, changed))
                .collect();
            assert_eq!(told, expected, "each once, in order (seed {seed:#x})");
        });
    }

    /// A session changes a full set of subscribers at once
    /// ([`changed_whole_beside_a_peer_that_reads_nothing`]). Turned red by a retracted row counted
    /// under the subscribers' bound until its retraction is told (`SessionTables::crowded_room`): the
    /// first declared again is refused.
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_full_set_of_subscribers_is_changed_at_once_beside_a_peer_that_reads_nothing() {
        changed_whole_beside_a_peer_that_reads_nothing(&ChangedKind {
            bound: wz_session_core::caps::MAX_SUBSCRIPTIONS,
            declare: subscribe,
            told: |seen| &seen.subscriber_changes,
        });
    }

    /// The same of a full set of queryables, counted under their own bound.
    #[cfg(all(
        not(wz_told_at_once),
        feature = "listen",
        feature = "interest-answer",
        feature = "queryable"
    ))]
    #[test]
    fn a_full_set_of_queryables_is_changed_at_once_beside_a_peer_that_reads_nothing() {
        changed_whole_beside_a_peer_that_reads_nothing(&ChangedKind {
            bound: wz_session_core::caps::MAX_QUERYABLES,
            declare: |sender, keyexpr| {
                sender
                    .declare_entity_on_wire(
                        keyexpr,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::queryable(
                            Locality::Any,
                            false,
                            false,
                            wz_capi_port::QueryableSink::shared(|_, _, _| {}),
                        ),
                    )
                    .map(|declared| declared.id)
            },
            told: |seen| &seen.queryable_changes,
        });
    }

    /// The same of a full set of liveliness tokens, whose retractions the peer is told their keys
    /// by.
    #[cfg(all(
        not(wz_told_at_once),
        feature = "listen",
        feature = "interest-answer",
        feature = "liveliness"
    ))]
    #[test]
    fn a_full_set_of_tokens_is_changed_at_once_beside_a_peer_that_reads_nothing() {
        changed_whole_beside_a_peer_that_reads_nothing(&ChangedKind {
            bound: wz_session_core::caps::MAX_LOCAL_TOKENS,
            declare: |sender, keyexpr| {
                sender
                    .declare_entity_on_wire(
                        keyexpr,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .map(|declared| declared.id)
            },
            told: |seen| &seen.token_changes,
        });
    }

    /// A blocking publish waiting for room on a full link is not overtaken by a blocking publish
    /// made later on another thread: the room for one write that comes during the wait is the
    /// waiting publish's, and the peer hears every publish made before the later one. Both leave
    /// the face's line, the first by its send and the later one by its expiry, which it reaches in
    /// the served generation once the first has gone. CONTROL: with no later publish the room is
    /// the waiting one's, and the session stays open. Turned red by a later blocking publish that
    /// takes the room a send waits for (the waiting one spends its wait and is dropped, and the
    /// peer hears the later one in its place), or a send left counted in the line.
    #[test]
    fn a_blocking_publish_is_not_overtaken_by_a_later_blocking_one() {
        each_seed(|seed| {
            let control = beside_a_later_send(seed, Later::Nothing, false, false);
            assert_eq!(
                (control.heard_first, control.heard_later),
                (control.made, 0),
                "CONTROL: the room for one write is the waiting publish's"
            );
            assert!(control.open, "CONTROL: the session is kept");
            let seen = beside_a_later_send(seed, Later::Publish, false, false);
            assert!(seen.later_returned, "the later publish returned");
            assert!(seen.passed_over >= 1, "the later publish stood back");
            assert_eq!(
                seen.heard_first, seen.made,
                "the publishes made before the later one, the waiting one among them, are each \
                 heard: {} of {} heard, the later one heard {} times",
                seen.heard_first, seen.made, seen.heard_later
            );
            assert!(seen.open, "the session is kept");
            assert_eq!(seen.line_left, (0, 0), "both sends left the face's line");
        });
    }

    /// A declaration made on another thread while a blocking publish waits for room on the same
    /// face stands back and returns, and does not take the waiting publish's room: the face is
    /// owed the declaration, whose write passes over the face as a plan's leg does (in the one-lock
    /// form the operation stands in the face's line before it takes the session's lock), and once
    /// the publish is written and the link has room again the face's read writes it, so the peer
    /// hears the publish and the declaration, and the line is empty after them. CONTROL: the
    /// waiting publish is heard with no declaration beside it. Turned red by an owed declaration
    /// written over a waiting send (`Session::write_told`; the publish unheard), a declaration and
    /// a put that wait on each other (the declaration never returns), or an owed declaration never
    /// written.
    #[test]
    fn a_declaration_and_a_blocking_publish_on_one_face_both_end() {
        each_seed(|seed| {
            let control = beside_a_later_send(seed, Later::Nothing, false, true);
            assert_eq!(
                control.heard_first, control.made,
                "CONTROL: the waiting publish is heard"
            );
            assert_eq!(control.declared, 0, "CONTROL: no declaration is heard");
            let seen = beside_a_later_send(seed, Later::Declaration, false, true);
            assert!(seen.later_returned, "the declaration returned");
            assert!(seen.passed_over >= 1, "the declaration stood back");
            assert_eq!(
                seen.heard_first, seen.made,
                "the waiting publish's room was not taken by the declaration"
            );
            assert_eq!(seen.declared, 1, "the owed declaration reaches the peer");
            assert!(seen.open, "the session is kept");
            assert_eq!(seen.line_left, (0, 0), "both left the face's line");
        });
    }

    /// A session closed while a blocking publish waits for room and a later one stands behind it
    /// in the face's line ends both waits: the later one returns, and the line holds no send.
    /// CONTROL: the later publish stood back behind the first, and the session is closed after.
    /// Turned red by a send that waits in a line past its session's end.
    #[test]
    fn a_session_closed_under_a_faces_line_ends_every_wait_in_it() {
        each_seed(|seed| {
            let seen = beside_a_later_send(seed, Later::Publish, true, false);
            assert!(!seen.open, "CONTROL: the session was closed");
            assert!(
                seen.passed_over >= 1,
                "CONTROL: the later publish stood back"
            );
            assert!(seen.later_returned, "the later publish returned");
            assert_eq!(seen.line_left, (0, 0), "no send is left in the line");
        });
    }

    /// A blocking publish made while the one send of its face's line sleeps on its turn, the link
    /// with room, is sent at once, passed over for none. CONTROL: made while the send ahead waits
    /// for room, it is passed over. Turned red by a generation served as the one before it empties
    /// (`FaceLine::leave`): puts made one after another from several threads then each wait a tick
    /// behind the others, on a link with room, for as long as they put.
    #[test]
    fn a_blocking_publish_is_not_passed_over_for_a_send_asleep_on_its_turn() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let publisher = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        tx_queue: keeping(zenohs()),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xbe),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            sim.rest(&publisher);
            let passes = || {
                publisher
                    .takes
                    .passed_behind
                    .load(std::sync::atomic::Ordering::SeqCst)
            };
            let bound = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let put = || {
                let held = EngineHold::clone(&publisher);
                std::thread::spawn(move || blocking_on_stall(&held, b"later"))
            };
            let ahead = publisher.waits_in_line(0);
            let (from, held_back) = (passes(), put());
            next_pass_or_end(&publisher, &held_back, from, bound);
            let passed_over = passes() > from;
            let asleep = publisher.waits_in_line(0);
            drop(ahead);
            assert_eq!(held_back.join().expect("it ends"), Ok(0));
            assert!(passed_over, "CONTROL: passed over for the send ahead");
            let (from, later) = (passes(), put());
            next_pass_or_end(&publisher, &later, from, bound);
            let passed_over = passes() > from;
            drop(asleep);
            assert_eq!(later.join().expect("it ends"), Ok(0));
            assert!(!passed_over, "the send asleep on its turn holds it back");
            assert_eq!(
                counted_line(&publisher),
                (0, 0),
                "no send is left in the line"
            );
        });
    }

    /// A send that waits for a slot, no link owing its stack, passes the time of each look with input
    /// unread on the face it waits on: the read of that input names nothing the send waits for, and
    /// may stand behind the send's own thread. CONTROL: the input lay unread throughout. Turned red
    /// by a look that waits on the face's input (`Session::sleep_for_room`), which ends at once.
    #[cfg(wz_behind_waiters)]
    #[test]
    fn a_look_for_a_slot_is_not_ended_by_input_unread() {
        const LOOKS: u64 = 16;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            sim.spend_idle_waits();
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let sender = sim.open_ip(client_config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
            sim.rest(&sender);
            peer.send(Command::PushBatch("demo/unread", 1));
            let looks = || {
                let from = sim.clock().now_us();
                for _ in 0..LOOKS {
                    sender.looks_for_a_slot(0, 1_000_000);
                }
                sim.clock().now_us() - from
            };
            // The input comes within these.
            looks();
            assert!(looks() > 0, "no time passed in a send's looks for a slot");
        });
    }

    /// The looks at the clock a send that sleeps `us` may make: one for each sleep the KeepAlives
    /// bound, and those of the passes before the first and after the last.
    #[cfg(feature = "listen")]
    fn looks_for(us: u64) -> usize {
        /// Under half the longest of those bounds, as a KeepAlive due inside one cuts it in two.
        const KEEPS_US: u64 = 100_000;
        usize::try_from(us / KEEPS_US).unwrap_or(usize::MAX) + 4
    }

    /// A publisher whose one link is full of blocking publishes, its peer's room withheld.
    #[cfg(feature = "listen")]
    fn full_of_blocking(sim: &Sim) -> EngineHold<IpEngine> {
        let publisher = opened_on_a_stalling_link(sim, 0xbf);
        sim.withhold_room(STAND_IN_AT);
        fill_until_a_send_waits(sim, &publisher, 0);
        // The room that ended that wait is taken up again.
        let filled = Rc::new(std::cell::Cell::new(false));
        let into = Rc::clone(&filled);
        sim.beside_withheld_room(move || {
            into.set(true);
            super::super::sim::room_again(STAND_IN_AT);
        });
        for _ in 0..FILL_AT_MOST {
            let came = blocking_on_stall(&publisher, b"fill");
            assert!(came.is_ok(), "CONTROL: {came:?}");
            sim.withhold_room(STAND_IN_AT);
            if filled.get() {
                return publisher;
            }
        }
        panic!("CONTROL: a blocking publish waited for room within {FILL_AT_MOST}")
    }

    /// A send that waits for its link's room sleeps until the room comes, or for its whole wait where
    /// none does, and looks at the clock for the KeepAlives alone. Turned red by a wait that looks at
    /// its links every so often (`Session::sleep_for_room`): a thousand
    /// looks for each second of it.
    #[cfg(feature = "listen")]
    #[test]
    fn a_send_asleep_for_room_looks_at_no_clock() {
        use std::sync::atomic::Ordering::SeqCst;
        const ROOM_US: u64 = 500_000;
        for comes in [true, false] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let publisher = full_of_blocking(&sim);
                let filled = (0..FILL_AT_MOST)
                    .take_while(|_| publisher.links_owing() == 0)
                    .all(|_| blocking_on_stall(&publisher, b"fill").is_ok());
                assert!(filled, "CONTROL: the link owes");
                let from_us = sim.clock().now_us();
                if comes {
                    sim.room_again_at(STAND_IN_AT, from_us + ROOM_US);
                }
                let looks = || publisher.takes.slot_waits_made.load(SeqCst);
                let before = looks();
                // Those the link's buffers take wait for nothing.
                let answer = (0..FILL_AT_MOST)
                    .map(|_| blocking_on_stall(&publisher, b"asleep"))
                    .find(|answer| answer.is_err() || looks() > before)
                    .expect("CONTROL: one of them waits");
                let took_us = sim.clock().now_us() - from_us;
                let made = looks() - before;
                assert!(
                    made <= looks_for(took_us),
                    "{made} looks in {took_us} us, seed {seed:#x}"
                );
                if comes {
                    assert_eq!((answer, took_us), (Ok(0), ROOM_US), "seed {seed:#x}");
                } else {
                    assert_eq!(answer, Err(FanoutError::Expired), "seed {seed:#x}");
                    assert!(took_us > ROOM_US, "CONTROL: {took_us} us, seed {seed:#x}");
                }
            });
        }
    }

    /// The session's reader writes what the link owes while a send sleeps for its room, and the stack
    /// is full again before the send looks: the send goes on at once, with the room of the batch that
    /// left. Turned red by a reader that rings no send for what it wrote (`LinkRooms::ring`): the send
    /// sleeps on until the KeepAlives' next look, the stack telling it of no room.
    #[cfg(all(wz_behind_waiters, feature = "listen"))]
    #[test]
    fn a_send_asleep_for_room_goes_on_as_the_reader_writes_what_the_link_owes() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let publisher = full_of_blocking(&sim);
            let wrote_us = Rc::new(std::cell::Cell::new(None));
            let (into, clock) = (Rc::clone(&wrote_us), sim.clock());
            let reader = publisher.clone();
            sim.beside_withheld_room(move || {
                super::super::sim::room_for_one_write(STAND_IN_AT);
                assert!(reader.links_owing() > 0, "CONTROL: the link owes");
                let _ = wz_capi_port::SessionDrive::read(&*reader, false);
                assert_eq!(reader.links_owing(), 0, "CONTROL: the reader wrote it");
                into.set(Some(clock.now_us()));
            });
            for _ in 0..FILL_AT_MOST {
                let came = blocking_on_stall(&publisher, b"asleep");
                assert_eq!(came, Ok(0), "seed {seed:#x}");
                if wrote_us.get().is_some() {
                    break;
                }
            }
            let wrote_us = wrote_us.get().expect("CONTROL: one of them waited");
            let after_us = sim.clock().now_us() - wrote_us;
            let most_us = wz_runtime_coop::session_drive::LOOK_US;
            assert!(after_us < most_us, "{after_us} us, seed {seed:#x}");
        });
    }

    /// A blocking publish of `publisher` on its stalled link's key.
    fn blocking_on_stall(
        publisher: &EngineHold<IpEngine>,
        payload: &'static [u8],
    ) -> Result<usize, FanoutError> {
        publisher.publish_on_wire_all(
            "demo/stall",
            &WireKey::literal(),
            payload,
            &publish(CongestionControl::Block),
        )
    }

    /// Wait, out of the real time up to `bound`, until the send `send` on `publisher` makes
    /// a pass that stands back from a face past `from` such passes, or ends.
    fn next_pass_or_end<T>(
        publisher: &EngineHold<IpEngine>,
        send: &std::thread::JoinHandle<T>,
        from: usize,
        bound: std::time::Instant,
    ) {
        while !send.is_finished()
            && publisher
                .takes
                .passed_behind
                .load(std::sync::atomic::Ordering::SeqCst)
                <= from
            && std::time::Instant::now() < bound
        {
            std::thread::yield_now();
        }
    }

    /// A blocking publish behind a line that does not move, the send ahead of it one whose thread
    /// never goes on, stands back until its wait is spent and then, its link full, returns as an
    /// expiry within a tick of the session's clock of its deadline, counted out of the line: the
    /// line ahead of a send holds it no longer than its own wait. The publish is made on the test's own
    /// thread, whose sleeps spend the world's clock. CONTROL: the link is full (a blocking publish
    /// expired on it), and the publish stood back behind the line. Turned red by a send whose wait is
    /// spent waiting on for the line ahead of it to move (`Session::until_room`: the world says that
    /// it waits on nothing that moves), or one left counted in the line.
    #[test]
    fn a_blocking_publish_behind_a_line_that_does_not_move_expires_at_its_deadline() {
        let tick_us = wz_runtime_coop::session_drive::LOOK_US;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    tx_queue: keeping(zenohs()),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xbe),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let wait_us = CLOSE_WAIT_US.min(config.lease_ms.saturating_mul(1_000));
            let publisher = sim.open_ip(config);
            sim.rest(&publisher);
            sim.withhold_room(STAND_IN_AT);
            let fills = (0..FILL_AT_MOST)
                .position(|_| blocking_on_stall(&publisher, b"fill") == Err(FanoutError::Expired))
                .expect("CONTROL: a blocking publish found the link full and expired");
            // Full again, of a peer that read since: one that takes nothing is waited for once.
            sim.give_room(STAND_IN_AT);
            sim.rest(&publisher);
            sim.withhold_room(STAND_IN_AT);
            for _ in 0..fills {
                let filled = blocking_on_stall(&publisher, b"fill");
                assert!(filled.is_ok(), "CONTROL: {filled:?}");
            }
            let ahead = publisher.waits_in_line(0);
            let ahead_alone = counted_line(&publisher);
            let passes = || {
                publisher
                    .takes
                    .passed_behind
                    .load(std::sync::atomic::Ordering::SeqCst)
            };
            let before = passes();
            let clock = sim.clock();
            let started = clock.now_us();
            let answer = blocking_on_stall(&publisher, b"later");
            let took_us = clock.now_us() - started;
            assert!(
                passes() >= before + 2,
                "CONTROL: the publish stood back behind the line"
            );
            let line_left = publisher.line_of(0);
            drop(ahead);
            assert_eq!(
                answer,
                Err(FanoutError::Expired),
                "its want of room on the full link is its expiry"
            );
            assert!(
                (wait_us..=wait_us + tick_us).contains(&took_us),
                "the publish returned after {took_us} us, not within a tick of its {wait_us} us"
            );
            assert_eq!(
                (line_left.0, line_left.1),
                ahead_alone,
                "the expired publish left the line, the one ahead of it kept"
            );
            assert_eq!(
                counted_line(&publisher),
                (0, 0),
                "no send is left in the line"
            );
        });
    }

    /// A send whose chain the face's link keeps (`SessionLinkActions::keeps_chain_for`) is not
    /// passed over there for a send ahead of it in the face's line: the link writes nothing else
    /// until that chain goes on, so the send ahead waits on it, and a keeper passed over would
    /// wait on that send in turn until one of the two spent its whole wait. The line stands as
    /// it is where a send's pass kept its chain and another send, refused room behind that chain,
    /// joined the line before the keeper did. CONTROL: the send ahead is served, and a send
    /// behind it whose chain the link does not keep is passed over. Turned red by a pass that
    /// stands a keeper back behind the line (`Session::passes_over` not asking
    /// `keeps_chain`).
    #[test]
    fn a_send_whose_chain_the_link_keeps_is_not_passed_over_by_the_line_ahead() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let publisher = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        tx_queue: keeping(zenohs()),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xbf),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            sim.rest(&publisher);
            let ahead = publisher.waits_in_line(0);
            let behind = publisher.waits_in_line(0);
            fn in_line<'a, W: wz_runtime_coop::session_drive::LinkWaits>(
                waiting: &'a crate::engine::WaitingOnSet<'_, W>,
            ) -> &'a crate::engine::Again {
                waiting.again().expect("a send that stands in the line")
            }
            assert_eq!(
                counted_line(&publisher),
                (1, 1),
                "CONTROL: one send ahead in the line and one behind it"
            );
            assert!(
                !publisher.passes_over_as(0, in_line(&ahead), false),
                "CONTROL: the send ahead is served"
            );
            assert!(
                publisher.passes_over_as(0, in_line(&behind), false),
                "CONTROL: a send behind it whose chain the link does not keep is passed over"
            );
            assert!(
                !publisher.passes_over_as(0, in_line(&behind), true),
                "the send whose chain the link keeps is not passed over"
            );
            drop(behind);
            drop(ahead);
            assert_eq!(
                counted_line(&publisher),
                (0, 0),
                "no send is left in the line"
            );
        });
    }

    /// A payload of some batches, which leaves in a chain longer than a lane of two batches and
    /// short enough for the stand-in to rejoin (its chains are held to zenoh-pico's bound,
    /// `PICO_FRAG_MAX_BYTES`).
    static DROPPABLE_CHAIN: [u8; 3_500] = [b'd'; 3_500];

    /// When the link of [`droppable_chain_on_a_link`] has room for the publish.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ChainRoom {
        /// Throughout.
        Always,
        /// From the publish's first wait for it.
        Back,
        /// Not until the publish returned.
        Never,
    }

    /// What a droppable publish of [`DROPPABLE_CHAIN`] came to.
    struct DroppableChain {
        /// Its answer.
        answer: Result<usize, FanoutError>,
        /// The session's clock it took.
        took_us: u64,
        /// How many times the peer rejoined the chain once the link had room again.
        heard: usize,
        /// How many pushes reached the peer.
        pushes: usize,
        /// Whether the session was closed when it returned.
        closed: bool,
    }

    /// How far into a droppable publish's wait its peer reads again, in microseconds: within
    /// zenoh's `wait_before_drop` of a millisecond.
    const CHAIN_READ_US: u64 = 100;

    /// A client publisher whose queue is `tx_queue`, each lane two batches long, dials a
    /// stand-in on TCP and publishes [`DROPPABLE_CHAIN`] droppable. Unless the link has room
    /// throughout, it takes nothing more from before the publish, so the chain fills the lane and
    /// finds no room for a fragment past it; where `room` is [`ChainRoom::Back`] the stand-in
    /// reads again inside the publish's first wait for that room. Once the publish returned the
    /// link has room and the peer reads what it was sent.
    fn droppable_chain_on_a_link(
        seed: u64,
        tx_queue: TxQueueConf,
        room: ChainRoom,
    ) -> DroppableChain {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let lanes = TxQueueConf {
            sizes: [2; wz_session_core::qos::Priority::NUM],
            ..tx_queue
        };
        let publisher = stalling_publisher(&sim, 0xbd, lanes);
        sim.rest(&publisher);
        if room != ChainRoom::Always {
            sim.withhold_room(STAND_IN_AT);
        }
        let clock = sim.clock();
        let started = clock.now_us();
        if room == ChainRoom::Back {
            sim.room_again_at(STAND_IN_AT, started + CHAIN_READ_US);
        }
        let answer = publisher.publish_on_wire_all(
            "demo/chain",
            &WireKey::literal(),
            &DROPPABLE_CHAIN,
            &publish(CongestionControl::Drop),
        );
        let took_us = clock.now_us() - started;
        let closed = SessionDrive::is_closed(&*publisher);
        sim.give_room(STAND_IN_AT);
        sim.rest(&publisher);
        let (heard, pushes) = peer.seen(|seen| {
            let heard = seen
                .samples
                .iter()
                .filter(|(_, payload)| payload.as_slice() == DROPPABLE_CHAIN.as_slice())
                .count();
            (heard, seen.pushes)
        });
        DroppableChain {
            answer,
            took_us,
            heard,
            pushes,
            closed,
        }
    }

    /// Under either profile a droppable publish whose chain finds its link full past the first
    /// fragments waits for the link's room with nothing held, its chain kept for it, and once the
    /// peer reads again within that wait the chain leaves whole, as upstream's queue waits for each
    /// fragment's batch within a droppable message's deadline: the peer rejoins it once, the
    /// publish succeeds and the session stays open. CONTROL: the same chain on a link with room
    /// throughout is rejoined once, and the publish found no room at first and waited for it.
    /// Turned red by a droppable publish dropped at the link's first want of room
    /// (`Session::on_dial_unheld` and `Session::legs_unheld` sending it once), or its
    /// chain cut where its sender would come back for it (`PushDeadline::keeps_chain`).
    #[test]
    fn a_droppable_chain_leaves_whole_once_room_returns_within_its_wait() {
        each_seed(|seed| {
            for (profile, tx_queue) in [("zenoh", zenohs()), ("pico", picos())] {
                let control = droppable_chain_on_a_link(seed, tx_queue, ChainRoom::Always);
                assert_eq!(
                    (control.answer, control.heard),
                    (Ok(0), 1),
                    "CONTROL ({profile}): the chain on a link with room is rejoined once \
                     ({} pushes)",
                    control.pushes
                );
                let sent = droppable_chain_on_a_link(seed, tx_queue, ChainRoom::Back);
                assert!(
                    sent.took_us > 0,
                    "CONTROL ({profile}): the publish waited for the link's room"
                );
                assert_eq!(
                    (sent.answer, sent.heard, sent.closed),
                    (Ok(0), 1, false),
                    "({profile}) the publish succeeds, the peer rejoins the chain once and the \
                     session stays open (took {} us, {} pushes)",
                    sent.took_us,
                    sent.pushes
                );
            }
        });
    }

    /// Under either profile a droppable publish whose chain finds its link full and no room
    /// within its wait is dropped once that wait is spent, and not before: its `wait_before_drop`
    /// extended for the fragments that left, as upstream extends it for each (zenoh's queue up to
    /// its `max_wait_before_drop_fragments`, pico's not at all) and never past what the lease
    /// leaves, and within a look of its deadline. Its caller is told of the drop by pico's queue and
    /// not by zenoh's, the session stays open, and the peer rejoins nothing of the cut chain.
    /// Turned red by a drop at the first want of room (a publish that took none of its wait), by a
    /// wait that ignores the fragments that left (`SendWait::deadline`), or by one past the
    /// message's own bound.
    #[test]
    fn a_droppable_chain_with_no_room_is_dropped_at_its_own_deadline() {
        each_seed(|seed| {
            for (profile, tx_queue) in [("zenoh", zenohs()), ("pico", picos())] {
                let left_us = KeepAliveConf::default().lease_left_us(
                    wz_session_core::caps::PICO_LEASE_MS as u64,
                    wz_session_core::policy::SessionPolicy::defaults().keep_alive_pace(),
                );
                let floor = wz_session_core::tx_deadline::PushDeadline::drop_wait_us(&tx_queue, 1)
                    .min(left_us);
                let ceiling = (tx_queue.wait_before_drop_us
                    + tx_queue.max_wait_before_drop_fragments_us)
                    .min(left_us)
                    + wz_runtime_coop::session_drive::LOOK_US;
                let dropped = droppable_chain_on_a_link(seed, tx_queue, ChainRoom::Never);
                assert!(
                    (floor..=ceiling).contains(&dropped.took_us),
                    "({profile}) the droppable chain was dropped after {} us, not within \
                     {floor}..={ceiling}",
                    dropped.took_us
                );
                let told = if tx_queue.held_drop.tells() {
                    Err(FanoutError::HeldConduit)
                } else {
                    Ok(0)
                };
                assert_eq!(
                    (dropped.answer, dropped.heard, dropped.closed),
                    (told, 0, false),
                    "({profile}) the drop is answered as its queue answers one, its cut chain \
                     reaches no subscriber and the session stays open"
                );
            }
        });
    }

    /// The numbers of the frames and fragments of a client's reliable channel in `stream`, what it
    /// wrote to its peer, in order, and how many of the fragments carry nothing.
    #[cfg(feature = "listen")]
    fn numbered(stream: &[u8]) -> (Vec<u64>, usize) {
        use wz_session_core::frame_encode::{build_fragment_drop_wire, build_fragment_wire};
        use wz_session_core::wire_const::{T_MID_FRAGMENT, T_MID_FRAME};

        let (mut rest, mut numbers, mut empty) = (stream, Vec::new(), 0);
        while let Some((&[low, high], tail)) = rest.split_first_chunk::<2>() {
            let (unit, tail) = tail.split_at(usize::from(u16::from_le_bytes([low, high])));
            rest = tail;
            if !matches!(unit[0] & 0x1f, T_MID_FRAME | T_MID_FRAGMENT) {
                continue;
            }
            let mut sn = 0;
            for (at, byte) in unit[1..].iter().enumerate() {
                sn |= u64::from(byte & 0x7f) << (7 * at);
                if byte & 0x80 == 0 {
                    break;
                }
            }
            numbers.push(sn);
            empty += usize::from(
                unit == build_fragment_wire(sn, &[], true, true, true, false, None)
                    || unit == build_fragment_drop_wire(sn, true, None),
            );
        }
        (numbers, empty)
    }

    /// A chain cut on a full link ends for its peer once: with one fragment that carries nothing,
    /// one number left out before it, and with no publish made after it. The link with room again,
    /// the two publishes of a chain behind it are each answered as sent and rejoined whole, and no
    /// other number is left out. Turned red by an end no step tells (`TxRoute::offer_kept`).
    #[cfg(feature = "listen")]
    #[test]
    fn the_end_of_a_chain_cut_on_a_full_link_is_told_once() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            sim.record_writes_from(SESSION_HOST);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let lanes = TxQueueConf {
                sizes: [2; wz_session_core::qos::Priority::NUM],
                ..picos()
            };
            let publisher = stalling_publisher(&sim, 0xbd, lanes);
            sim.rest(&publisher);
            let written = || {
                let streams = sim.recorded_writes();
                assert_eq!(streams.len(), 1, "CONTROL: one link");
                numbered(&streams[0])
            };
            let publish_chain = || {
                publisher.publish_on_wire_all(
                    "demo/chain",
                    &WireKey::literal(),
                    &DROPPABLE_CHAIN,
                    &publish(CongestionControl::Drop),
                )
            };
            sim.withhold_room(STAND_IN_AT);
            assert_eq!(publish_chain(), Err(FanoutError::HeldConduit), "cut");
            sim.give_room(STAND_IN_AT);
            sim.rest(&publisher);
            assert_eq!(written().1, 1, "told with no publish behind it");
            for _ in 0..2 {
                assert_eq!(publish_chain(), Ok(0));
                sim.rest(&publisher);
            }
            let (numbers, empty) = written();
            assert_eq!(empty, 1, "told once");
            let steps: Vec<u64> = numbers.windows(2).map(|pair| pair[1] - pair[0]).collect();
            assert_eq!(steps.iter().filter(|&&step| step == 2).count(), 1);
            assert!(steps.iter().all(|step| matches!(step, 1 | 2)), "{steps:?}");
            let heard = peer.seen(|seen| {
                seen.samples
                    .iter()
                    .filter(|(_, payload)| payload.as_slice() == DROPPABLE_CHAIN.as_slice())
                    .count()
            });
            assert_eq!(heard, 2, "each chain behind the cut one is rejoined");
        });
    }

    /// The counts of the generations of the line of the publisher's face at place 0.
    fn counted_line(publisher: &EngineHold<IpEngine>) -> (LineCount, LineCount) {
        let (first, second, _) = publisher.line_of(0);
        (first, second)
    }

    /// The droppable publish, which ran inside the blocking one's wait (CONTROL).
    fn ran_beside(dropped: Option<Dropped>) -> Dropped {
        dropped.expect("CONTROL: the droppable publish ran while the blocking one waited for room")
    }

    /// Under zenoh's profile and zenoh's `held-publish-drop`, `held-faces`, while a blocking
    /// publish holds the session waiting for room on the full link, a droppable one asks the link for room out of its own `wait_before_drop`, finds
    /// none, and returns with success within it, closing nothing; the blocking one waits out its
    /// `wait_before_close`, and the session is closed after it. Turned red by a droppable publish
    /// that waits for the session (the blocking one's whole wait), or one that asks no room.
    #[test]
    fn a_droppable_publish_is_not_held_behind_a_blocking_one_on_a_full_link() {
        each_seed(|seed| {
            let seen = behind_a_blocking_publish(
                seed,
                zenohs(),
                HeldPublishDrop::HeldFaces,
                publish(CongestionControl::Drop),
            );
            let dropped = ran_beside(seen.dropped);
            assert_eq!(
                dropped.answer,
                Ok(0),
                "a dropped put succeeds, as zenoh's does"
            );
            assert!(
                (DROP_WAIT_US..NOT_HELD_US).contains(&dropped.took_us),
                "a droppable publish took {} us behind a blocking one, not its own wait",
                dropped.took_us
            );
            assert!(
                !dropped.closed,
                "a dropped publish does not close the session"
            );
            assert!(
                seen.waited_us >= CLOSE_WAIT_US,
                "a blocking publish returned after {} us, before its {CLOSE_WAIT_US} us",
                seen.waited_us
            );
            #[cfg(feature = "transport-stats")]
            assert_eq!(
                seen.unsent_drops, 1,
                "the dropped publish is counted as the transport's drop"
            );
        });
    }

    /// Under zenoh's profile and `held-faces`, a droppable publish that finds the session held by a blocking one
    /// waiting for room on the full link asks the link for room and is dropped, and allocates
    /// nothing of the heap doing so: what a session does after its open takes no memory. CONTROL:
    /// the publish was dropped, the ask made. Turned red by an ask that copies the faces it asks
    /// out of their table, or a drop that lists the faces it was dropped on on the heap.
    #[test]
    fn a_droppable_publish_behind_a_held_session_allocates_nothing() {
        each_seed(|seed| {
            let seen = behind_a_blocking_publish(
                seed,
                zenohs(),
                HeldPublishDrop::HeldFaces,
                publish(CongestionControl::Drop),
            );
            let dropped = ran_beside(seen.dropped);
            assert_eq!(
                dropped.answer,
                Ok(0),
                "CONTROL: the publish found the session held and was dropped"
            );
            assert_eq!(
                dropped.allocations, 0,
                "a droppable publish behind a held session allocated"
            );
        });
    }

    /// The same publish carrying an encoding with a schema and an attachment allocates nothing
    /// either: what the session keeps of it for its other faces is kept whole, in memory the open
    /// took. CONTROL as above. Turned red by an encoding whose schema the kept publish copies onto
    /// the heap, or an attachment it copies there.
    #[test]
    fn a_droppable_publish_with_a_schema_behind_a_held_session_allocates_nothing() {
        each_seed(|seed| {
            let options = publish(CongestionControl::Drop)
                .with_encoding(wz_session_core::sample::EncodingHint {
                    packed_id: 7,
                    schema: Some(b"text".to_vec()),
                })
                .with_attachment(b"att");
            let seen =
                behind_a_blocking_publish(seed, zenohs(), HeldPublishDrop::HeldFaces, options);
            let dropped = ran_beside(seen.dropped);
            assert_eq!(
                dropped.answer,
                Ok(0),
                "CONTROL: the publish found the session held and was dropped"
            );
            assert_eq!(
                dropped.allocations, 0,
                "a droppable publish with a schema behind a held session allocated"
            );
        });
    }

    /// Under the pico profile, read when the session was opened, and zenoh-pico's
    /// `held-publish-drop`, `every-face`, a droppable publish that finds the session held is
    /// dropped at once and its caller is told, as pico's put fails when its
    /// held transmit lock drops the message. It asks the link nothing, so it takes none of the
    /// session's clock: the profile's own `wait_before_drop` is `wait_before_close`'s five
    /// seconds, which an ask on the full link would spend before it answered.
    #[test]
    fn under_the_pico_profile_a_publish_behind_a_held_session_is_dropped_at_once_and_told() {
        let pico = picos();
        assert_eq!(
            pico.held_drop,
            HeldDrop::DropAtOnce,
            "CONTROL: pico's profile"
        );
        assert_eq!(
            pico.wait_before_drop_us, WAIT_BEFORE_CLOSE_US,
            "CONTROL: an ask would wait this long"
        );
        each_seed(|seed| {
            let seen = behind_a_blocking_publish(
                seed,
                picos(),
                HeldPublishDrop::EveryFace,
                publish(CongestionControl::Drop),
            );
            let dropped = ran_beside(seen.dropped);
            assert_eq!(dropped.answer, Err(FanoutError::HeldConduit));
            assert_eq!(
                dropped.took_us, 0,
                "the droppable publish asked the full link for room"
            );
            assert!(
                !dropped.closed,
                "a dropped publish does not close the session"
            );
            assert!(
                seen.waited_us >= CLOSE_WAIT_US,
                "a blocking publish returned after {} us, before its {CLOSE_WAIT_US} us",
                seen.waited_us
            );
            #[cfg(feature = "transport-stats")]
            assert_eq!(
                seen.unsent_drops, 1,
                "the dropped publish is counted as the transport's drop"
            );
        });
    }

    /// A client publisher of `seed`'s world whose queue is `tx_queue`, as
    /// [`stalling_publisher`], under the build's policies with `write-filter-scope` at `scope`
    /// and `local-subscriber` on when `own_subscribers`.
    fn stalling_publisher_scoped(
        sim: &Sim,
        zid: u8,
        tx_queue: TxQueueConf,
        scope: WriteFilterScope,
        own_subscribers: bool,
    ) -> EngineHold<IpEngine> {
        let config = sim
            .config()
            .with(|config| CoopConfig {
                tx_queue: stalling(tx_queue),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_write_filter_scope(scope)
            .expect("the test build keeps every value of write-filter-scope in its domain");
        policy
            .select_local_subscriber(own_subscribers.into())
            .expect("a build without local-subscriber is asked for it off");
        sim.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens")
    }

    /// A publisher declared on `key` by `publisher`, whose put with no options of its own goes
    /// the plain way `congestion` names, as a pico program's declared publisher puts
    /// (`wz_capi_port::SessionApi::publish_filtered` bare): its write filter is named by the key's own
    /// declaration, counts the session's own subscribers when `count_local`, and the way, to
    /// `destination`, is kept on the filter's row. The hold of the key's declaration is the
    /// caller's.
    fn declare_bare(
        publisher: &EngineHold<IpEngine>,
        key: &'static str,
        congestion: CongestionControl,
        count_local: bool,
        destination: Locality,
    ) -> (KeyHold, FilterId) {
        let hold = publisher
            .acquire_keyexpr(key)
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        let filter = publisher
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &wire,
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(key),
                    aggregate: false,
                }),
                if count_local {
                    Locality::Any
                } else {
                    Locality::Remote
                },
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let params = publish(congestion)
            .with_locality(destination)
            .plain_put_params()
            .expect("a put with no options of its own is plain");
        publisher.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        (hold, filter)
    }

    /// [`declare_bare`], counting none of the session's own, and the session stepped until
    /// `peer`'s subscriber on `demo/**` opened the filter.
    fn declared_publisher(
        sim: &Sim,
        publisher: &EngineHold<IpEngine>,
        peer: &StandIn,
        key: &'static str,
        congestion: CongestionControl,
    ) -> (KeyHold, FilterId) {
        let (hold, filter) = declare_bare(publisher, key, congestion, false, Locality::Remote);
        peer.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.steps_until(
            publisher,
            0,
            "the peer's subscriber to open the filter",
            || !publisher.write_filter_active(filter),
        );
        (hold, filter)
    }

    /// A declared publisher's put on `filter` with no options of its own, made as pico's publisher
    /// makes it (`PlainPublisher::publish`): bare, the facts it rides by those the publisher was
    /// declared with (reliable, `congestion`), and with them as options where it is not plain
    /// here. What it came to, and whether it was sent with options.
    fn declared_put(
        publisher: &EngineHold<IpEngine>,
        filter: FilterId,
        payload: &[u8],
        congestion: CongestionControl,
    ) -> (FilteredPut, bool) {
        crate::tests::put_by_door(&**publisher, filter, payload, &publish(congestion))
    }

    /// The publisher a test's puts are made through, beside the blocking one: declared on `key`
    /// by [`declare_bare`], with `Drop` congestion.
    struct Dropping {
        key: &'static str,
        count_local: bool,
        /// Where its put with no options of its own goes.
        destination: Locality,
        /// Whether the session's own put reaches its own subscribers (its `local-subscriber`
        /// policy).
        own_subscribers: bool,
    }

    /// What a put of [`put_behind_a_blocking_one`] came to.
    struct HeldPut<A> {
        /// The put made while the session was free.
        free: A,
        /// The put made inside the blocking put's wait.
        dropped: Dropped<A>,
        /// The session's clock the blocking put took.
        waited_us: u64,
        /// How many keys the session's tables named for a bare put.
        namings: usize,
        /// The transport's drops the closed session reports: the puts the engine dropped before
        /// they reached a link.
        #[cfg(feature = "transport-stats")]
        unsent_drops: usize,
    }

    /// Under the pico profile and `write-filter-scope` at `scope`, a blocking publisher declared
    /// on one session beside the `dropping` one: `prepare` is handed the session, the stand-in
    /// and the dropping publisher's filter once both are declared, and `put` is made through that
    /// filter once with the session at rest (`b"free"`) and once inside the wait the blocking
    /// publisher's bare put makes for room on the full link (`b"dropped"`). The session is stepped
    /// until it closes after the blocking put's wait.
    fn put_behind_a_blocking_one<A: 'static>(
        seed: u64,
        scope: WriteFilterScope,
        dropping: Dropping,
        prepare: impl FnOnce(&Sim, &EngineHold<IpEngine>, &StandIn, FilterId),
        put: impl Fn(&EngineHold<IpEngine>, FilterId, &'static [u8]) -> A + 'static,
    ) -> HeldPut<A> {
        let sim = Sim::new(seed);
        // A stand-in with no catch-all of its own: a build whose stand-in answers an Interest with
        // what it declared would open every filter with it, and each test opens what it means to.
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let publisher =
            stalling_publisher_scoped(&sim, 0xb9, picos(), scope, dropping.own_subscribers);
        let (_blocking_key, blocking) = declared_publisher(
            &sim,
            &publisher,
            &peer,
            "demo/stall",
            CongestionControl::Block,
        );
        let (_dropping_key, filter) = declare_bare(
            &publisher,
            dropping.key,
            CongestionControl::Drop,
            dropping.count_local,
            dropping.destination,
        );
        sim.rest(&publisher);
        prepare(&sim, &publisher, &peer, filter);
        sim.rest(&publisher);
        let free = put(&publisher, filter, b"free");
        sim.rest(&publisher);
        sim.withhold_room(STAND_IN_AT);
        let beside = beside_the_wait_by(&sim, &publisher, move |publisher| {
            put(publisher, filter, b"dropped")
        });
        let waited_us = hold_with_a_blocking_put(&sim, &publisher, &beside, |publisher| {
            let _ = declared_put(publisher, blocking, b"blocking", CongestionControl::Block);
        });
        sim.steps_until_closed(
            &publisher,
            "the session to close after the blocking put's wait",
        );
        let dropped = beside
            .borrow_mut()
            .take()
            .expect("CONTROL: the droppable put ran while the blocking one waited for room");
        HeldPut {
            free,
            dropped,
            waited_us,
            namings: publisher
                .takes
                .namings
                .load(std::sync::atomic::Ordering::SeqCst),
            #[cfg(feature = "transport-stats")]
            unsent_drops: publisher.transport_stats().tx.n_dropped,
        }
    }

    /// A declared publisher's bare put that may be dropped, through a filter the peer's
    /// subscriber on `demo/**` opens, made as [`put_behind_a_blocking_one`] makes it.
    fn declared_put_behind_a_blocking_one(
        seed: u64,
        scope: WriteFilterScope,
    ) -> HeldPut<(FilteredPut, bool)> {
        put_behind_a_blocking_one(
            seed,
            scope,
            Dropping {
                key: "demo/dropped",
                count_local: false,
                destination: Locality::Remote,
                own_subscribers: false,
            },
            |_, _, _, _| {},
            |publisher, filter, payload| {
                declared_put(publisher, filter, payload, CongestionControl::Drop)
            },
        )
    }

    /// What every build answers a declared publisher's droppable bare put dropped on the held
    /// face: its caller is told, at once, and the put is answered once. It is the one drop the
    /// session counts.
    fn assert_dropped_at_once(held: &HeldPut<(FilteredPut, bool)>) {
        let dropped = &held.dropped;
        assert_eq!(
            dropped.answer,
            (FilteredPut::Sent(Err(FanoutError::HeldConduit)), false),
            "the droppable put was dropped on the held face and its caller told, once"
        );
        assert_eq!(
            dropped.took_us, 0,
            "the droppable put waited behind the blocking one"
        );
        assert!(!dropped.closed, "a dropped put does not close the session");
        assert!(
            held.waited_us >= CLOSE_WAIT_US,
            "CONTROL: a blocking put returned after {} us, before its {CLOSE_WAIT_US} us",
            held.waited_us
        );
        #[cfg(feature = "transport-stats")]
        assert_eq!(held.unsent_drops, 1, "the dropped put is counted once");
    }

    /// Under the pico profile, a declared publisher's bare put that may be dropped, made while a
    /// declared publisher's blocking bare put waits for room on the full link, is dropped at once
    /// and its caller told, as zenoh-pico's dropping put fails on the transmit lock the blocking
    /// send holds (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). Each goes the
    /// plain way its filter's row keeps, planned under the take, and is judged before anything is
    /// taken by how its caller says it rides. Held in every threaded build: the client-only one,
    /// one with faces of its own, and the one-lock form (`WZ_COOP_VALUE_LOCKS=off`). Turned red by
    /// a bare put judged, before the take, as one that may not be dropped, which waits for the
    /// face's place or the session behind the blocking put's whole wait.
    #[test]
    fn under_the_pico_profile_a_declared_publishers_droppable_put_is_dropped_at_once() {
        each_seed(|seed| {
            let held = declared_put_behind_a_blocking_one(seed, WriteFilterScope::Session);
            assert_dropped_at_once(&held);
        });
    }

    /// The same where the blocking put's key is named in the session's tables rather than planned
    /// (`write-filter-scope` at `Link`, under which a row that keeps a plan of its own plans none):
    /// it waits for room with nothing of the session held, so the droppable one is dropped at once
    /// all the same. CONTROL: the session named keys for the bare puts. Turned red by a blocking bare put that is sent
    /// under the session's take, which the droppable one's take then waits behind.
    #[test]
    fn under_the_pico_profile_a_named_droppable_put_is_not_held_behind_a_named_blocking_one() {
        each_seed(|seed| {
            let held = declared_put_behind_a_blocking_one(seed, WriteFilterScope::Link);
            assert!(
                held.namings > 0,
                "CONTROL: the bare puts were named in the session's tables"
            );
            assert_dropped_at_once(&held);
        });
    }

    /// A declared publisher's bare put that may be dropped, on `key`, through a filter `prepare`
    /// moved as it says, made as [`put_behind_a_blocking_one`] makes it.
    fn bare_put_on(
        seed: u64,
        key: &'static str,
        prepare: impl FnOnce(&Sim, &EngineHold<IpEngine>, &StandIn, FilterId),
    ) -> HeldPut<(FilteredPut, bool)> {
        put_behind_a_blocking_one(
            seed,
            WriteFilterScope::Session,
            Dropping {
                key,
                count_local: false,
                destination: Locality::Remote,
                own_subscribers: false,
            },
            prepare,
            |publisher, filter, payload| {
                declared_put(publisher, filter, payload, CongestionControl::Drop)
            },
        )
    }

    /// Under the pico profile a declared publisher's bare put is answered as zenoh-pico answers it
    /// in all four cases: its filter holding it back or not, the session free or held by a
    /// blocking put. pico's put reads its filter before it tries its transmit lock
    /// (`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`), so a put
    /// its filter holds back is answered `Z_OK` whether or not the lock is held, and only one it
    /// lets through is dropped and told (`Z_ERR_TRANSPORT_TX_FAILED`). CONTROL: the filter on a
    /// key no peer declares holds back, the one under the peer's `demo/**` does not. Turned red by
    /// a dropped put answered before its filter's word is read (`Session::way_of`), which
    /// answers the held-back put `HeldConduit` and counts it as a drop.
    #[test]
    fn under_the_pico_profile_a_declared_put_is_answered_as_picos_held_or_free() {
        each_seed(|seed| {
            let open = bare_put_on(seed, "demo/dropped", |_, publisher, _, filter| {
                assert!(
                    !publisher.write_filter_active(filter),
                    "CONTROL: the peer's subscriber opened the filter"
                );
            });
            assert!(
                matches!(open.free, (FilteredPut::Sent(Ok(_)), false)),
                "a put its filter lets through on a free session is sent: {:?}",
                open.free
            );
            assert_dropped_at_once(&open);
            let held_back = bare_put_on(seed, "quiet/dropped", |sim, publisher, _, filter| {
                // The peer ended its answer to the filter's Interest.
                sim.rest(publisher);
                assert!(
                    publisher.write_filter_active(filter),
                    "CONTROL: no peer declared the key, so the filter holds back"
                );
            });
            assert_eq!(
                held_back.free,
                (FilteredPut::Suppressed, false),
                "a put its filter holds back on a free session"
            );
            assert_eq!(
                held_back.dropped.answer,
                (FilteredPut::Suppressed, false),
                "a put its filter holds back is answered so on a held session too"
            );
            assert_eq!(
                held_back.dropped.took_us, 0,
                "nothing waited for the session"
            );
            #[cfg(feature = "transport-stats")]
            assert_eq!(held_back.unsent_drops, 0, "a put held back is no drop");
        });
    }

    /// A put that finds the session held reads its filter's verdict as the last transition of
    /// that filter left it, with nothing of the session taken: a peer's subscriber declared on the
    /// key opens it, so the dropped put is let through and told; the same subscriber undeclared
    /// again closes it, so the dropped put is held back. Each transition is a step of the session
    /// made before the blocking put takes it, and the put reads what that step's hold published as
    /// it let the session go (`Declarations::publish_verdicts`). Turned red by a verdict published at a
    /// filter's declaration alone, or one not published again when the peers' tables move.
    #[test]
    fn a_dropped_put_reads_the_verdict_its_filters_last_transition_published() {
        each_seed(|seed| {
            let opened = |sim: &Sim, publisher: &EngineHold<IpEngine>, peer: &StandIn, filter| {
                peer.send(Command::DeclareSubscriber(2, "quiet/**"));
                sim.steps_until(
                    publisher,
                    0,
                    "the peer's subscriber to open the filter",
                    || !publisher.write_filter_active(filter),
                );
            };
            let open = bare_put_on(seed, "quiet/dropped", opened);
            assert_dropped_at_once(&open);
            let closed = bare_put_on(seed, "quiet/dropped", |sim, publisher, peer, filter| {
                opened(sim, publisher, peer, filter);
                peer.send(Command::PushThenUndeclareSubscriber(2, "quiet/x", b"v"));
                sim.steps_until(
                    publisher,
                    0,
                    "the peer's undeclaration to close the filter",
                    || publisher.write_filter_active(filter),
                );
            });
            assert_eq!(
                closed.dropped.answer,
                (FilteredPut::Suppressed, false),
                "a filter its peer closed again holds the dropped put back"
            );
            #[cfg(feature = "transport-stats")]
            assert_eq!(closed.unsent_drops, 0, "a put held back is no drop");
        });
    }

    /// A droppable bare put dropped behind a holder of the session goes to that holder's other
    /// faces by the way its filter keeps. Where that way waits for room, the entity's levels
    /// changed since the put was judged, no dropped put rides it: the put is answered not plain,
    /// and its door makes it again. CONTROL: a way that is dropped as the put is. Turned red by a
    /// way handed on whatever it waits for (`Session::dropped_way`).
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    #[test]
    fn a_dropped_bare_put_is_not_handed_on_by_a_way_that_waits_for_room() {
        use crate::tests::DoorPut;
        use wz_capi_port::FilteredWrite;
        use wz_session_core::publish_options::QosLevels;
        fn levels(congestion: CongestionControl) -> QosLevels {
            let params = publish(congestion)
                .with_locality(Locality::Remote)
                .plain_put_params()
                .expect("a put with no options of its own is plain");
            QosLevels::of_plain(&params)
        }
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let publisher =
                stalling_publisher_scoped(&sim, 0xb9, picos(), WriteFilterScope::Session, false);
            let (hold, filter) = declared_publisher(
                &sim,
                &publisher,
                &peer,
                "demo/dropped",
                CongestionControl::Drop,
            );
            sim.rest(&publisher);
            let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
            let judged = crate::tests::facts_of(levels(CongestionControl::Drop));
            let dropped = |kept| {
                publisher.keep_write_filter_plain(filter, Some((levels(kept), wire.declared())));
                publisher.with_session_sending(0, || {
                    publisher.put_as_door(
                        filter,
                        b"dropped",
                        FilteredWrite::Bare(
                            judged,
                            wz_session_core::publish_options::WriteOwn::NONE,
                        ),
                    )
                })
            };
            assert_eq!(
                dropped(CongestionControl::Drop),
                FilteredPut::Sent(Err(FanoutError::HeldConduit)),
                "CONTROL: dropped on the held face and told"
            );
            assert_eq!(dropped(CongestionControl::Block), FilteredPut::NotPlain);
        });
    }

    /// Under the pico profile a put that may be dropped and is, behind a held conduit, reaches
    /// none of the session's own subscribers and is answered as its drop, whether made by options
    /// (`z_put`) or bare through a declared publisher whose filter counts the session's own:
    /// zenoh-pico's put fails when the transmit lock it tries is held
    /// (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
    /// `return _z_mutex_try_lock(&ztc->_mutex_tx);`), dropping the message
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_Z_INFO("Dropping zenoh message because of congestion control");`), and delivers locally
    /// only a put its transport took (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`). CONTROL: the
    /// same puts on the free session reach the subscriber, and the filter is opened by it alone.
    /// Turned red by a dropped put handed to the session's own subscribers (its answer read as
    /// let through), or a dropped bare put sent again by options, which a free session delivers.
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn under_the_pico_profile_a_dropped_put_reaches_no_subscriber_of_the_session() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use wz_capi_port::{ListenerAsk, SubscriberSink};
        use wz_session_core::sink::SampleRef;

        each_seed(|seed| {
            let heard = Arc::new(AtomicUsize::new(0));
            let into = Arc::clone(&heard);
            let counted = Arc::clone(&heard);
            let held = put_behind_a_blocking_one(
                seed,
                WriteFilterScope::Session,
                Dropping {
                    key: "own/dropped",
                    count_local: true,
                    destination: Locality::Any,
                    own_subscribers: true,
                },
                move |_, publisher, _, filter| {
                    publisher
                        .declare_entity_on_wire(
                            "own/**",
                            WireKey::literal(),
                            None,
                            ListenerAsk::subscriber(
                                Locality::Any,
                                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                    into.fetch_add(1, Ordering::SeqCst);
                                }),
                            ),
                        )
                        .expect("a session with ids left declares");
                    assert!(
                        !publisher.write_filter_active(filter),
                        "CONTROL: the session's own subscriber opened the filter that counts it"
                    );
                },
                move |publisher, filter, payload| {
                    // Every destination, the session's own among them, as pico's default put.
                    let options =
                        PublishOptions::put().with_congestion_control(CongestionControl::Drop);
                    let by_options = publisher.publish_on_wire_all(
                        "own/dropped",
                        &WireKey::literal(),
                        payload,
                        &options,
                    );
                    // A bare put not plain here is sent with options by its door, which sees that
                    // answer alone.
                    let (declared, _) =
                        crate::tests::put_by_door(&**publisher, filter, payload, &options);
                    (by_options, declared, heard_now(&counted))
                },
            );
            assert!(
                held.free.0.is_ok() && matches!(held.free.1, FilteredPut::Sent(Ok(_))),
                "CONTROL: both puts on the free session were sent: {:?}",
                (held.free.0, held.free.1)
            );
            assert_eq!(
                held.free.2, 2,
                "CONTROL: both puts on the free session reached the session's own subscriber"
            );
            let (by_options, declared, heard_after) = held.dropped.answer;
            assert_eq!(
                by_options,
                Err(FanoutError::HeldConduit),
                "a put by options is told"
            );
            assert_eq!(
                declared,
                FilteredPut::Sent(Err(FanoutError::HeldConduit)),
                "a declared publisher's put is told"
            );
            assert_eq!(
                heard_after, 2,
                "a dropped put reached a subscriber of the session"
            );
            #[cfg(feature = "transport-stats")]
            assert_eq!(held.unsent_drops, 2, "each dropped put is counted once");
        });
    }

    /// A put that may be dropped, made while another put waits for the room of the session's link,
    /// reaches no link; behind a write it waits for its turn (`Session::place_in_turn`,
    /// `Session::send_to_publish`). Whether the session's own subscriber is handed it is the session's
    /// `send-without-link`, whether the put is named by its caller or by its publisher's write
    /// filter. Under `accept` it is handed both and each is answered as sent, as zenoh's put
    /// collects the session's own subscribers before it sends and hands them the sample whatever
    /// its links did with it (`zenoh/src/api/session.rs` @
    /// `let has_local_callbacks = !callbacks.is_empty();`). CONTROL: under `refuse` each is told
    /// its drop, so neither went out, and the subscriber is handed neither, as zenoh-pico's.
    /// Turned red by a filter's put answered as its drop before its session's rule is asked.
    #[cfg(all(
        feature = "local-subscriber",
        wz_place_waits,
        not(wz_dial_alone),
        wz_runtime_link_owes
    ))]
    #[test]
    fn a_put_dropped_beside_another_reaches_the_sessions_own_subscriber_by_its_policy() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use wz_capi_port::{ListenerAsk, SubscriberSink};
        use wz_session_core::policy::SendWithoutLink;
        use wz_session_core::sink::SampleRef;

        for without_link in [SendWithoutLink::Refuse, SendWithoutLink::Accept] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let _peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
                let config = sim
                    .config()
                    .with(|config| CoopConfig {
                        tx_queue: stalling(picos()),
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xbc),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]);
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_local_subscriber(true.into())
                    .expect("the build keeps the session's own subscribers");
                policy
                    .select_send_without_link(without_link)
                    .expect("the test build's domain holds every value");
                let publisher = sim.open_ip_under(config, policy);
                let (_hold, filter) = declare_bare(
                    &publisher,
                    "own/dropped",
                    CongestionControl::Drop,
                    true,
                    Locality::Any,
                );
                let heard = Arc::new(AtomicUsize::new(0));
                let into = Arc::clone(&heard);
                publisher
                    .declare_entity_on_wire(
                        "own/**",
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                into.fetch_add(1, Ordering::SeqCst);
                            }),
                        ),
                    )
                    .expect("a session with ids left declares");
                sim.rest(&publisher);

                let made = Rc::new(RefCell::new(None));
                let (kept, beside) = (Rc::clone(&made), EngineHold::clone(&publisher));
                let counted = Arc::clone(&heard);
                let puts = move || {
                    let options =
                        PublishOptions::put().with_congestion_control(CongestionControl::Drop);
                    let named = beside.publish_on_wire_all(
                        "own/dropped",
                        &WireKey::literal(),
                        b"by its key",
                        &options,
                    );
                    let after_named = heard_now(&counted);
                    let (filtered, _) =
                        crate::tests::put_by_door(&*beside, filter, b"by its filter", &options);
                    *kept.borrow_mut() = Some((named, after_named, filtered, heard_now(&counted)));
                };
                sim.withhold_room(STAND_IN_AT);
                sim.beside_withheld_room(puts);
                for _ in 0..FILL_AT_MOST {
                    // The one that waits its room out is refused.
                    let _ = publisher.publish_on_wire_all(
                        "demo/other",
                        &WireKey::literal(),
                        b"the put that holds the link",
                        &publish(CongestionControl::Block),
                    );
                    if made.borrow().is_some() {
                        break;
                    }
                }
                let (named, after_named, filtered, after_filtered) = made
                    .borrow_mut()
                    .take()
                    .expect("CONTROL: the puts were made while the other held the link");
                if without_link == SendWithoutLink::Refuse {
                    assert_eq!(named, Err(FanoutError::HeldConduit));
                    assert_eq!(filtered, FilteredPut::Sent(Err(FanoutError::HeldConduit)));
                    assert_eq!((after_named, after_filtered), (0, 0));
                } else {
                    assert_eq!((named, after_named), (Ok(1), 1));
                    assert_eq!((filtered, after_filtered), (FilteredPut::Sent(Ok(1)), 2));
                }
            });
        }
    }

    /// How many puts the session's own subscriber counted.
    #[cfg(feature = "local-subscriber")]
    fn heard_now(heard: &std::sync::atomic::AtomicUsize) -> usize {
        heard.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// [`stalling_publisher`] opened under `held-publish-drop = held`.
    fn stalling_publisher_under(
        sim: &Sim,
        zid: u8,
        tx_queue: TxQueueConf,
        held: HeldPublishDrop,
    ) -> EngineHold<IpEngine> {
        let config = sim
            .config()
            .with(|config| CoopConfig {
                tx_queue: stalling(tx_queue),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_held_publish_drop(held)
            .expect("the build's domain holds both values");
        sim.open_ip_under(config, policy)
    }

    /// What a droppable publish did while a blocking one held the session, waiting for room on the
    /// full link of the first of its two faces, and what the peer of the other face heard of it.
    #[cfg(feature = "listen")]
    struct Beside {
        /// The droppable publish.
        dropped: Dropped,
        /// How many times the peer whose face's link has room heard the droppable publish, once
        /// the blocking one ended.
        heard_beside: usize,
    }

    /// A publisher whose queue is `tx_queue` dials two stand-ins listening on TCP as two faces,
    /// each holding the router's catch-all subscriber; the first one's link takes nothing more once both are up.
    /// A blocking publish holds the session waiting for room on it, the droppable sample is
    /// published inside that wait, and the second stand-in is heard once the blocking publish has
    /// ended.
    #[cfg(feature = "listen")]
    fn beside_a_blocking_publish(
        seed: u64,
        tx_queue: TxQueueConf,
        held: HeldPublishDrop,
    ) -> Beside {
        beside_a_blocking_publish_as(seed, tx_queue, held, publish(CongestionControl::Drop))
    }

    /// [`beside_a_blocking_publish`], the droppable publish made with `options`.
    #[cfg(feature = "listen")]
    fn beside_a_blocking_publish_as(
        seed: u64,
        tx_queue: TxQueueConf,
        held: HeldPublishDrop,
        options: PublishOptions<'static>,
    ) -> Beside {
        let sim = Sim::new(seed);
        let _stalled = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
        let publisher = stalling_publisher_under(&sim, 0xb8, tx_queue, held);
        publisher
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&publisher, 0, "both faces to be up", || {
            publisher.faces_up() == 2
        });
        sim.rest(&publisher);
        sim.withhold_room(STAND_IN_AT);
        let beside = beside_the_wait(&sim, &publisher, "demo/beside", b"beside", options);
        let _ = hold_with_a_blocking_publish(&sim, &publisher, &beside);
        // What either publish sent the second face has left: the turn hands it to the stand-in.
        sim.turn();
        let heard_beside = reading.seen(|seen| {
            seen.samples
                .iter()
                .filter(|(_, payload)| payload.as_slice() == b"beside")
                .count()
        });
        let dropped = ran_beside(beside.borrow_mut().take());
        Beside {
            dropped,
            heard_beside,
        }
    }

    /// Under zenoh's profile a droppable publish beside a blocking one that holds the session,
    /// waiting for room on one face's full link, is dropped on that face alone, as each of zenoh's
    /// transports drops on its own queue: the other face, whose link has room, is still sent it,
    /// once. The publish itself returns with success within its own wait.
    #[cfg(feature = "listen")]
    #[test]
    fn a_droppable_publish_is_dropped_on_the_full_face_alone() {
        each_seed(|seed| {
            let seen = beside_a_blocking_publish(seed, zenohs(), HeldPublishDrop::HeldFaces);
            assert_eq!(
                seen.dropped.answer,
                Ok(0),
                "a dropped put succeeds, as zenoh's does"
            );
            assert!(
                seen.dropped.took_us < NOT_HELD_US,
                "a droppable publish took {} us behind a blocking one",
                seen.dropped.took_us
            );
            assert_eq!(
                seen.heard_beside, 1,
                "the face whose link has room is sent the droppable publish, once"
            );
        });
    }

    /// Under either profile and `held-publish-drop = held-faces` a blocking publish waits for room
    /// on one face's full link with nothing of the session held, so a droppable publish made inside
    /// that wait reaches the other face,
    /// whose link has room, within the wait: that face's peer has heard it before the blocking
    /// publish returns, as each of zenoh-pico's peers is written under its own transmit lock.
    /// CONTROL: the droppable publish ran inside the blocking one's wait, which was its whole
    /// `wait_before_close`. Turned red by a blocking publish that waits for room under the
    /// session's lock, behind which the droppable publish is kept and sent only after the wait.
    #[cfg(feature = "listen")]
    #[test]
    fn a_droppable_publish_reaches_the_other_face_while_a_blocking_one_waits() {
        each_seed(|seed| {
            for (profile, tx_queue) in [("zenoh", zenohs()), ("pico", picos())] {
                let sim = Sim::new(seed);
                let _stalled = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                let reading = Rc::new(sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held));
                let publisher =
                    stalling_publisher_under(&sim, 0xba, tx_queue, HeldPublishDrop::HeldFaces);
                publisher
                    .attach_face(&format!("tcp/{SECOND_AT}"))
                    .expect("the second stand-in is dialled");
                sim.steps_until(&publisher, 0, "both faces to be up", || {
                    publisher.faces_up() == 2
                });
                sim.rest(&publisher);
                sim.withhold_room(STAND_IN_AT);
                let heard = Rc::clone(&reading);
                let beside = beside_the_wait_by(&sim, &publisher, move |publisher| {
                    let _ = publisher.publish_on_wire_all(
                        "demo/beside",
                        &WireKey::literal(),
                        b"beside",
                        &publish(CongestionControl::Drop),
                    );
                    // What the publish wrote the other face is read by its peer now, inside the
                    // blocking publish's wait.
                    super::super::sim::turn_beside();
                    heard.seen(|seen| {
                        seen.samples
                            .iter()
                            .filter(|(_, payload)| payload.as_slice() == b"beside")
                            .count()
                    })
                });
                let waited_us = hold_with_a_blocking_put(&sim, &publisher, &beside, |publisher| {
                    let _ = publisher.publish_on_wire_all(
                        "demo/stall",
                        &WireKey::literal(),
                        b"blocking",
                        &publish(CongestionControl::Block),
                    );
                });
                let dropped = beside.borrow_mut().take().unwrap_or_else(|| {
                    panic!("CONTROL ({profile}): the droppable publish ran inside the wait")
                });
                assert!(
                    waited_us >= CLOSE_WAIT_US,
                    "CONTROL ({profile}): the blocking publish returned after {waited_us} us"
                );
                assert_eq!(
                    dropped.answer, 1,
                    "({profile}) the face whose link has room heard the droppable publish \
                     inside the blocking one's wait"
                );
            }
        });
    }

    /// Under the pico queue profile and `held-publish-drop = held-faces`, zenoh's value, a
    /// droppable publish beside a blocking one that is sending on one face is dropped at once on
    /// that face alone, as each of upstream's transports drops on its own queue; the session's
    /// other face is still sent it, once, and its caller is answered as sent, as a caller told of
    /// the drop would send again and hand that face a second copy (`SendWait::answer`). Turned
    /// red by a drop told though the other face took the put, in any form of the engine's locks.
    #[cfg(feature = "listen")]
    #[test]
    fn under_the_pico_profile_a_publish_held_on_one_face_still_reaches_the_other() {
        each_seed(|seed| {
            let seen = beside_a_blocking_publish(seed, picos(), HeldPublishDrop::HeldFaces);
            assert_eq!(
                seen.dropped.answer,
                Ok(0),
                "dropped on the held face alone, and answered as sent: the other face took it"
            );
            assert_eq!(
                seen.dropped.took_us, 0,
                "the droppable publish asked the full link for room"
            );
            assert_eq!(
                seen.heard_beside, 1,
                "the face no publish held is sent the droppable publish, once"
            );
        });
    }

    /// Under the pico queue profile and `held-publish-drop = every-face`, as zenoh-pico's peers
    /// share one transmit lock (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`), a
    /// droppable publish beside a blocking one that is sending on one face is dropped on every
    /// face, the other face sent none of it, and its caller is told: each face is judged before
    /// any is sent. The CONTROL is the same publish under `held-faces`, which reaches the other
    /// face (`under_the_pico_profile_a_publish_held_on_one_face_still_reaches_the_other`). Turned
    /// red by a face sent the publish before another face dropped it, in any form of the engine's
    /// locks (`Session::held_past_first`, `BehindWaiters::judges_whole`).
    #[cfg(feature = "listen")]
    #[test]
    fn under_every_face_a_publish_held_on_one_face_reaches_no_face() {
        each_seed(|seed| {
            let seen = beside_a_blocking_publish(seed, picos(), HeldPublishDrop::EveryFace);
            assert_eq!(
                seen.dropped.answer,
                Err(FanoutError::HeldConduit),
                "dropped on every face, and told"
            );
            assert_eq!(
                seen.heard_beside, 0,
                "the face no publish held was sent none of it"
            );
        });
    }

    /// Under the pico queue profile and `held-publish-drop = every-face` a declared publisher's
    /// droppable put that reaches the second stand-in's face alone (`write-filter-scope = link`,
    /// the first stand-in declaring no subscriber of its key), made while another declared
    /// publisher's blocking put waits for room on the first stand-in's face, is dropped and its
    /// caller told though no send waits on the face it reaches, as zenoh-pico's droppable message
    /// is dropped for every peer behind the one transmit lock a blocking send holds
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). The
    /// CONTROL is the same put under `held-faces`, which reaches that face. Turned red by a
    /// judgement of the faces the put reaches alone (`BehindWaiters::judges_whole`).
    #[cfg(feature = "listen")]
    #[test]
    fn under_every_face_a_wait_on_a_face_a_put_does_not_reach_drops_it() {
        each_seed(|seed| {
            let (answer, heard) = beside_a_wait_on_the_other_face(seed, HeldPublishDrop::HeldFaces);
            assert!(
                matches!(answer, (FilteredPut::Sent(Ok(_)), false)) && heard == 1,
                "CONTROL: under held-faces the face no send waits on is sent it: {answer:?}, {heard}"
            );
            let (answer, heard) = beside_a_wait_on_the_other_face(seed, HeldPublishDrop::EveryFace);
            assert_eq!(
                answer,
                (FilteredPut::Sent(Err(FanoutError::HeldConduit)), false),
                "dropped, and told"
            );
            assert_eq!(heard, 0, "the face it reaches was sent none of it");
        });
    }

    /// Under the pico profile, `write-filter-scope = link` and `held-publish-drop` at `held`, a
    /// publisher with two faces, the first stand-in's subscribing `demo/stall` alone and the
    /// second's `demo/beside` alone: a declared publisher's droppable put on `demo/beside` made
    /// while another's blocking put on `demo/stall` waits for room on the first face. What the
    /// droppable put came to, and how many Pushes the second stand-in was sent of it.
    #[cfg(feature = "listen")]
    fn beside_a_wait_on_the_other_face(
        seed: u64,
        held: HeldPublishDrop,
    ) -> ((FilteredPut, bool), usize) {
        let sim = Sim::new(seed);
        let stalled = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let reading = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::None);
        let config = sim
            .config()
            .with(|config| CoopConfig {
                tx_queue: stalling(picos()),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xba),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_write_filter_scope(WriteFilterScope::Link)
            .expect("the test build keeps every value of write-filter-scope in its domain");
        policy
            .select_held_publish_drop(held)
            .expect("the build's domain holds both values");
        let publisher = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        publisher
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&publisher, 0, "both faces to be up", || {
            publisher.faces_up() == 2
        });
        let (_stall_key, blocking) = declare_bare(
            &publisher,
            "demo/stall",
            CongestionControl::Block,
            false,
            Locality::Remote,
        );
        let (_beside_key, dropping) = declare_bare(
            &publisher,
            "demo/beside",
            CongestionControl::Drop,
            false,
            Locality::Remote,
        );
        stalled.send(Command::DeclareSubscriber(1, "demo/stall"));
        reading.send(Command::DeclareSubscriber(1, "demo/beside"));
        sim.steps_until(
            &publisher,
            0,
            "each stand-in's subscriber to open its filter",
            || !publisher.write_filter_active(blocking) && !publisher.write_filter_active(dropping),
        );
        sim.rest(&publisher);
        let free = declared_put(&publisher, dropping, b"free", CongestionControl::Drop);
        sim.rest(&publisher);
        sim.turn();
        let heard_free = reading.seen(|seen| seen.pushes);
        assert!(
            matches!(free, (FilteredPut::Sent(Ok(_)), false)) && heard_free == 1,
            "CONTROL: the put made at rest reaches the second face once: {free:?}, {heard_free}"
        );
        sim.withhold_room(STAND_IN_AT);
        let beside = beside_the_wait_by(&sim, &publisher, move |publisher| {
            declared_put(publisher, dropping, b"beside", CongestionControl::Drop)
        });
        let _ = hold_with_a_blocking_put(&sim, &publisher, &beside, |publisher| {
            let _ = declared_put(publisher, blocking, b"blocking", CongestionControl::Block);
        });
        // What the droppable put sent the second face has left: the turn hands it to the stand-in.
        sim.turn();
        let heard = reading.seen(|seen| seen.pushes) - heard_free;
        let dropped = beside
            .borrow_mut()
            .take()
            .expect("CONTROL: the droppable put ran while the blocking one waited for room");
        (dropped.answer, heard)
    }

    /// Under the pico queue profile and `held-publish-drop = every-face` a droppable publish
    /// addressed to the second stand-in's node alone, a set of nodes all of which or none it goes
    /// to, beside a blocking publish waiting for room on the first stand-in's face, is dropped and
    /// its caller told though no send waits on the face it reaches: the set is judged once as every
    /// droppable put is, before any face is asked for its promise. The CONTROL is the same publish
    /// under `held-faces`, which reaches that face. Turned red by a set of nodes whose passes ask
    /// its faces alone (`Session::nodes_dropped_whole`).
    #[cfg(all(feature = "listen", feature = "publish-targets"))]
    #[test]
    fn under_every_face_a_wait_on_a_face_a_set_of_nodes_does_not_reach_drops_it() {
        use wz_session_core::peer_target::{TargetNodes, MAX_PEER_ID_BYTES};

        let zid = config_zid(0xc8).expect("the stand-in's id");
        let mut id = [0u8; MAX_PEER_ID_BYTES];
        id[..zid.len()].copy_from_slice(&zid);
        let set: &'static [[u8; MAX_PEER_ID_BYTES]] = Box::leak(Box::new([id]));
        let to_second = || {
            publish(CongestionControl::Drop)
                .with_target_nodes(TargetNodes::new(set).expect("a set of nodes"))
        };
        each_seed(|seed| {
            let seen = beside_a_blocking_publish_as(
                seed,
                picos(),
                HeldPublishDrop::HeldFaces,
                to_second(),
            );
            assert!(
                seen.dropped.answer.is_ok() && seen.heard_beside == 1,
                "CONTROL: under held-faces the face no send waits on is sent it: {:?}, {}",
                seen.dropped.answer,
                seen.heard_beside
            );
            let seen = beside_a_blocking_publish_as(
                seed,
                picos(),
                HeldPublishDrop::EveryFace,
                to_second(),
            );
            assert_eq!(
                seen.dropped.answer,
                Err(FanoutError::HeldConduit),
                "dropped, and told"
            );
            assert_eq!(
                seen.heard_beside, 0,
                "the face it reaches was sent none of it"
            );
        });
    }

    /// Under zenoh's queue profile and `held-publish-drop = every-face` a droppable publish beside
    /// a blocking one waiting for room on one face is dropped on every face at once and its caller
    /// told: no face is asked for room, and none of the publish's `wait_before_drop` is spent. The
    /// CONTROL is the same publish under `held-faces`, which waits within that bound and reaches
    /// the other face (`a_droppable_publish_is_dropped_on_the_full_face_alone`). Turned red by a
    /// judgement under `every-face` that asks a face for room as zenoh's profile does
    /// (`LinkRooms::within_face`).
    #[cfg(feature = "listen")]
    #[test]
    fn under_every_face_zenohs_profile_drops_at_once_and_tells() {
        each_seed(|seed| {
            let seen = beside_a_blocking_publish(seed, zenohs(), HeldPublishDrop::HeldFaces);
            assert_eq!(
                (seen.dropped.answer, seen.heard_beside),
                (Ok(0), 1),
                "CONTROL: held-faces drops on the full face alone, as sent"
            );
            let seen = beside_a_blocking_publish(seed, zenohs(), HeldPublishDrop::EveryFace);
            assert_eq!(
                seen.dropped.answer,
                Err(FanoutError::HeldConduit),
                "dropped on every face, and told"
            );
            assert_eq!(seen.heard_beside, 0, "the other face was sent none of it");
            assert_eq!(seen.dropped.took_us, 0, "no face was asked for room");
        });
    }

    /// Under `held-publish-drop = every-face` a droppable publish whose faces no other send holds
    /// reaches each face once, sent by the pass that follows its judgement of them. Turned red by
    /// a judgement that drops a publish no face held, or a send that passes over a face it judged,
    /// in any form of the engine's locks.
    #[cfg(feature = "listen")]
    #[test]
    fn under_every_face_a_publish_no_face_holds_reaches_every_face() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let first = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let second = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::Held);
            let publisher =
                stalling_publisher_under(&sim, 0xbb, picos(), HeldPublishDrop::EveryFace);
            publisher
                .attach_face(&format!("tcp/{SECOND_AT}"))
                .expect("the second stand-in is dialled");
            sim.steps_until(&publisher, 0, "both faces to be up", || {
                publisher.faces_up() == 2
            });
            sim.rest(&publisher);
            let heard = || {
                [&first, &second].map(|stand_in| {
                    stand_in.seen(|seen| {
                        seen.samples
                            .iter()
                            .filter(|(_, payload)| payload.as_slice() == b"whole")
                            .count()
                    })
                })
            };
            let answer = publisher.publish_on_wire_all(
                "demo/whole",
                &WireKey::literal(),
                b"whole",
                &publish(CongestionControl::Drop),
            );
            assert!(answer.is_ok(), "the publish is sent: {answer:?}");
            sim.steps_until(&publisher, 0, "both stand-ins to hear the publish", || {
                heard() == [1, 1]
            });
            sim.rest(&publisher);
            assert_eq!(heard(), [1, 1], "each face was sent it once");
        });
    }
}
