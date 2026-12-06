// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish carried to all of the faces it reaches or to none (policy `multi-route-atomic-tx`):
//! the passes this engine makes of the two phases `wz_session_core::atomic_tx` decides, apart
//! from the faces they ask, so that the order of the asking, the sending and the giving back is
//! one function a test drives without a link.
//!
//! Upstream has no such form: its router sends a publish to each face on its own terms. The
//! form is wz's, and a session whose policy does not admit it refuses it by name.

use alloc::vec::Vec;

use wz_capi_port::FanoutError;
use wz_session_core::admission_retry::AdmissionRetry;
use wz_session_core::atomic_tx::{decide, AllOrNone, LegRoom};
use wz_session_core::link::RoomPermit;
use wz_session_core::network_message::NetworkMessage;

/// One face's promise: the place of the face, the Push built for its link, the room its link
/// promised for every frame of it and the reference of shared memory the Push names, each given
/// back as it drops unless the Push is sent under it.
pub(super) struct Promised {
    pub(super) at: usize,
    pub(super) msg: NetworkMessage,
    pub(super) room: RoomPermit,
    pub(super) shm: HeldShm,
}

/// The reference a Push that is the descriptor of a buffer of shared memory carries for its peer
/// (`LinkLeg::shm_push`), taken before the face is asked for room: the link's to keep once the
/// Push is sent under the promise, and given back as it drops otherwise, as when another face had
/// too little room. Nothing for a Push of bytes, and in a build without `transport-shm`.
#[derive(Default)]
pub(super) struct HeldShm(
    #[cfg(feature = "transport-shm")]
    Option<alloc::boxed::Box<dyn wz_session_core::extshm::ShmReservation>>,
);

impl HeldShm {
    /// The reference `reservation` carries, held until the Push is sent.
    #[cfg(feature = "transport-shm")]
    pub(super) fn of(
        reservation: alloc::boxed::Box<dyn wz_session_core::extshm::ShmReservation>,
    ) -> Self {
        Self(Some(reservation))
    }

    /// The Push left on its link: the peer now holds the reference and releases it.
    pub(super) fn sent(self) {
        #[cfg(feature = "transport-shm")]
        if let Some(reservation) = self.0 {
            reservation.commit();
        }
    }
}

/// What one pass of asking the faces found: each face's answer, in the order asked, and the
/// promises of the faces that had room.
pub(super) struct Asked<H = Promised> {
    pub(super) rooms: Vec<LegRoom>,
    pub(super) held: Vec<H>,
}

impl<H> Default for Asked<H> {
    fn default() -> Self {
        Self {
            rooms: Vec::new(),
            held: Vec::new(),
        }
    }
}

impl<H> Asked<H> {
    /// Whether a face had too little room: the pass ends there, and no further face is asked.
    pub(super) fn short(&self) -> bool {
        self.rooms.last() == Some(&LegRoom::NoRoom)
    }
}

/// The passes of a publish that reaches all of its faces or none. `ask` makes one pass of
/// phase one, every face asked for its promise; when no face had too little (`decide`), `send`
/// is handed every promise and sends each face its frames under it, and its answer ends the
/// publish as `Some`. A pass that found a face short of room gives every promise back before
/// anything else, and ends the publish as `None`, sent to no face, unless `retry` states further
/// passes: `wait` is then asked for its delay and the faces are asked again. A refusal from
/// `ask` or `send` ends the publish with it.
pub(super) fn passes<H>(
    retry: Option<AdmissionRetry>,
    mut ask: impl FnMut() -> Result<Asked<H>, FanoutError>,
    mut send: impl FnMut(Vec<H>) -> Result<usize, FanoutError>,
    mut wait: impl FnMut(u16),
) -> Result<Option<usize>, FanoutError> {
    let mut passes_left = retry.map_or(0, |retry| retry.attempts);
    loop {
        let Asked { rooms, held } = ask()?;
        match decide(&rooms) {
            AllOrNone::Commit => return send(held).map(Some),
            AllOrNone::Abort => {
                // Given back before the wait, so that the room is free for others meanwhile.
                drop(held);
                match retry {
                    Some(retry) if passes_left > 0 => {
                        passes_left -= 1;
                        wait(retry.delay_ms);
                    }
                    _ => return Ok(None),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::{Cell, RefCell};

    /// A promise that counts itself held while it lives.
    struct Held<'a>(&'a Cell<usize>);

    impl<'a> Held<'a> {
        fn new(count: &'a Cell<usize>) -> Self {
            count.set(count.get() + 1);
            Self(count)
        }
    }

    impl Drop for Held<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }

    /// A pass whose faces answer `rooms`, each that had room holding a promise.
    fn pass<'a>(rooms: &[LegRoom], count: &'a Cell<usize>) -> Asked<Held<'a>> {
        Asked {
            rooms: rooms.to_vec(),
            held: rooms
                .iter()
                .filter(|room| **room == LegRoom::Granted)
                .map(|_| Held::new(count))
                .collect(),
        }
    }

    /// Every face promised room: every promise is handed to the send, which is the publish's
    /// answer. Turned red by a send that is not handed every promise.
    #[test]
    fn a_pass_with_room_on_every_face_sends_under_every_promise() {
        let count = Cell::new(0);
        let answer = passes(
            None,
            || {
                Ok(pass(
                    &[LegRoom::Granted, LegRoom::Absent, LegRoom::Granted],
                    &count,
                ))
            },
            |held| {
                assert_eq!(held.len(), 2, "each face that promised room");
                Ok(7)
            },
            |_| panic!("a pass that committed waits for nothing"),
        );
        assert_eq!(answer, Ok(Some(7)));
        assert_eq!(count.get(), 0, "every promise ended with the send");
    }

    /// A face short of room ends the publish sent to none, every promise given back and nothing
    /// sent. Turned red by a send made after a face had no room.
    #[test]
    fn a_face_short_of_room_sends_to_none_and_gives_every_promise_back() {
        let count = Cell::new(0);
        let answer = passes(
            None,
            || Ok(pass(&[LegRoom::Granted, LegRoom::NoRoom], &count)),
            |_| panic!("nothing is sent once a face had no room"),
            |_| panic!("a publish that states no retry does not wait"),
        );
        assert_eq!(answer, Ok(None));
        assert_eq!(count.get(), 0, "no promise stays held");
    }

    /// A stated retry asks again after its delay, the promises of the pass before given back
    /// before the wait, and sends once every face has room. Turned red by a wait made while a
    /// promise is still held, or a retry that asks more passes than it states.
    #[test]
    fn a_retry_asks_again_after_its_delay_with_no_promise_held() {
        let count = Cell::new(0);
        let waits = RefCell::new(Vec::new());
        let passes_made = Cell::new(0);
        let answer = passes(
            Some(AdmissionRetry {
                attempts: 2,
                delay_ms: 5,
            }),
            || {
                passes_made.set(passes_made.get() + 1);
                let rooms = if passes_made.get() < 3 {
                    [LegRoom::Granted, LegRoom::NoRoom]
                } else {
                    [LegRoom::Granted, LegRoom::Granted]
                };
                Ok(pass(&rooms, &count))
            },
            |held| Ok(held.len()),
            |delay_ms| {
                assert_eq!(count.get(), 0, "nothing is held across the wait");
                waits.borrow_mut().push(delay_ms);
            },
        );
        assert_eq!(answer, Ok(Some(2)));
        assert_eq!(*waits.borrow(), [5, 5]);

        let spent = Cell::new(0);
        let answer = passes(
            Some(AdmissionRetry {
                attempts: 1,
                delay_ms: 3,
            }),
            || {
                spent.set(spent.get() + 1);
                Ok(pass(&[LegRoom::NoRoom], &count))
            },
            |_| panic!("no pass had room"),
            |_| {},
        );
        assert_eq!(answer, Ok(None));
        assert_eq!(
            spent.get(),
            2,
            "the first pass and the one further pass it states"
        );
    }

    /// A refusal while asking ends the publish with it, nothing sent. Turned red by a refusal
    /// read as a face short of room.
    #[test]
    fn a_refusal_while_asking_ends_the_publish_with_it() {
        let answer = passes::<()>(
            None,
            || Err(FanoutError::ExceedsCapacity),
            |_| panic!("nothing is sent"),
            |_| {},
        );
        assert_eq!(answer, Err(FanoutError::ExceedsCapacity));
    }

    /// A publish no face takes part in commits with nothing to be partial over. Turned red by a
    /// publish with every face down read as one short of room.
    #[test]
    fn a_publish_no_face_takes_part_in_commits() {
        let count = Cell::new(0);
        let answer = passes(
            None,
            || Ok(pass(&[LegRoom::Absent], &count)),
            |held| Ok(held.len()),
            |_| {},
        );
        assert_eq!(answer, Ok(Some(0)));
    }
}
