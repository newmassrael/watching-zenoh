// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish carried to all of the faces it reaches or to none (policy `multi-route-atomic-tx`):
//! the passes this engine makes of the two phases `wz_session_core::atomic_tx` decides, apart
//! from the faces they ask, so that the order of the asking, the sending and the giving back is
//! one function a test drives without a link. A publish to a set of nodes (`publish-targets`) is
//! sent under the same promises, every face of the set or none, each pass judged by
//! `wz_session_core::atomic_tx::Rooms::decide_set`.
//!
//! Every link the publish reaches, a group's among them, is asked for room before any is sent it,
//! and it is sent to all of them or to none. A link that keeps frames holds the records it promised
//! from every other sender. A socket that keeps nothing, a datagram link's or a group's, promises
//! what it takes at that moment, and before the write another put, a keep-alive or another session
//! on the same socket may take that room: the send made under the promise then waits in the socket
//! until it is taken, so the link is sent the publish late and is not left out. No lock is kept over
//! the asking and the sending for it. The first frame of a chain counts as begun, and the rest goes
//! on to its end whatever the publish's own deadline. Where a link takes nothing of a begun chain
//! for a whole lease, a peer's link is given up, and on a group the rest is cut, counted a drop and
//! answered `FanoutError::Expired`, the group staying open.
//!
//! Upstream has no such form: its router sends a publish to each face on its own terms. The
//! form is wz's, and a session whose policy does not admit it refuses it by name.

use alloc::boxed::Box;

use wz_capi_port::FanoutError;
#[cfg(wz_atomic_tx)]
use wz_session_core::admission_retry::AdmissionRetry;
#[cfg(not(wz_face_places))]
use wz_session_core::atomic_tx::LegRoom;
#[cfg(wz_atomic_tx)]
use wz_session_core::atomic_tx::{AllOrNone, Rooms};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::session_actions::{FramesRoom, PushRoom};
use wz_session_core::session_tables::Presence;

use crate::arena::{FACE_SLOT_WORDS, MAX_FACE_SETS};

/// The puts this build sends a link as an owned message under a promise, as a kind: the descriptor
/// of a buffer of shared memory, and a Push its link does not take from the put's parts. A build
/// with neither keeps none, so no promise holds a message, and the owned send and the drop of a
/// message are not in it.
#[cfg(feature = "transport-shm")]
pub(in crate::engine) type OwnedPushes = wz_session_core::session_tables::Present;
/// See the form of a build with `transport-shm`.
#[cfg(not(feature = "transport-shm"))]
pub(in crate::engine) type OwnedPushes = wz_session_core::lent_push::DeclinedPublications;

/// One face's promise, given back as it drops unless the put's Push is sent under it: the room its
/// link promised for the Push the link writes from the put's parts, which holds nothing of the
/// Push; or, for a put the link is sent as an owned message, that message and its room, in a build
/// that sends one ([`OwnedPushes`]). Kept past the send by a face whose link has more of the Push
/// to take (`SendWait::go_to_the_end`), its room spent.
pub(in crate::engine) enum Promised {
    Parts(PushRoom),
    Owned(<OwnedPushes as Presence>::Record<Box<OwnedPush>>),
}

impl Promised {
    /// The promise that holds `push`: `None`, the message and its room given back, in a build
    /// that sends no owned message under a promise, which makes none to hold.
    pub(in crate::engine) fn owned(push: OwnedPush) -> Option<Self> {
        <OwnedPushes as Presence>::record(Box::new(push)).map(Self::Owned)
    }

    /// The Push is sent to a group, `over` where the wait for its room is spent
    /// (`FramesRoom::on_group`).
    #[cfg(all(wz_atomic_tx, feature = "group"))]
    pub(in crate::engine) fn on_group(&mut self, over: bool) {
        match self {
            Self::Parts(room) => room.on_group(over),
            Self::Owned(owned) => <OwnedPushes as Presence>::read_mut(owned)
                .room
                .on_group(over),
        }
    }
}

/// The promise of a face whose Push is an owned message: the descriptor of a buffer of shared
/// memory, or the Push of a link that does not take the put from its parts
/// (`lent_push::LENT_PUBLICATION_MAY_DECLINE`). The Push as the link's egress gate left it, the
/// express flag and the band it leaves with, the room its link promised for it and the reference of
/// shared memory it names.
pub(in crate::engine) struct OwnedPush {
    pub(in crate::engine) msg: NetworkMessage,
    pub(in crate::engine) express: bool,
    pub(in crate::engine) priority: Priority,
    pub(in crate::engine) room: FramesRoom,
    pub(in crate::engine) shm: HeldShm,
}

/// The reference a Push that is the descriptor of a buffer of shared memory carries for its peer
/// (`LinkLeg::shm_push`), taken before the face is asked for room: the link's to keep once the
/// Push is sent under the promise, and given back as it drops otherwise, as when another face had
/// too little room. Nothing for a Push of bytes, and in a build without `transport-shm`.
#[derive(Default)]
pub(in crate::engine) struct HeldShm(
    #[cfg(feature = "transport-shm")]
    Option<alloc::boxed::Box<dyn wz_session_core::extshm::ShmReservation>>,
);

impl HeldShm {
    /// The reference `reservation` carries, held until the Push is sent.
    #[cfg(feature = "transport-shm")]
    pub(in crate::engine) fn of(
        reservation: alloc::boxed::Box<dyn wz_session_core::extshm::ShmReservation>,
    ) -> Self {
        Self(Some(reservation))
    }

    /// The Push left on its link: the peer now holds the reference and releases it.
    pub(in crate::engine) fn sent(self) {
        #[cfg(feature = "transport-shm")]
        if let Some(reservation) = self.0 {
            reservation.commit();
        }
    }
}

/// The promises of a publish of this engine, what each holds being [`Promised`]: a row for each face
/// a session holds at most, on the publishing thread's stack.
pub(in crate::engine) type Promises<H = Promised> =
    wz_session_core::promises::Promises<H, MAX_FACE_SETS, FACE_SLOT_WORDS>;

/// What each face's egress gate answered of a publish's Push, over this engine's faces.
pub(in crate::engine) type Verdicts = wz_session_core::promises::Verdicts<FACE_SLOT_WORDS>;

/// The passes of a publish that reaches all of its faces or none. `ask` makes one pass of
/// phase one, every face asked for its promise, which it keeps in `promises`; when no face had too
/// little (`Rooms::decide`), `send` is handed them and sends each face its frames under its own,
/// and its answer ends the publish as `Some`, what it left of them still in `promises`. A pass
/// that found a face short of room gives every promise back before anything else, and ends the
/// publish as `None`, sent to no face, unless `retry` states further passes: `wait` is then asked
/// for its delay and the faces are asked again. A refusal from `ask` or `send` ends the publish
/// with it.
#[cfg(wz_atomic_tx)]
pub(in crate::engine) fn passes<H>(
    retry: Option<AdmissionRetry>,
    promises: &mut Promises<H>,
    mut ask: impl FnMut(&mut Promises<H>) -> Result<Rooms, FanoutError>,
    mut send: impl FnMut(&mut Promises<H>) -> Result<usize, FanoutError>,
    mut wait: impl FnMut(u32),
) -> Result<Option<usize>, FanoutError> {
    let mut passes_left = retry.map_or(0, |retry| retry.attempts.get());
    loop {
        match ask(promises)?.decide() {
            AllOrNone::Commit => return send(promises).map(Some),
            AllOrNone::Abort => {
                // Given back before the wait, so that the room is free for others meanwhile.
                promises.give_back();
                let (Some(retry), Some(left)) = (retry, passes_left.checked_sub(1)) else {
                    return Ok(None);
                };
                passes_left = left;
                wait(retry.delay_us);
            }
        }
    }
}

/// What a publish that reaches all of its faces or none answers once its last pass left it sent to
/// none (`passes`): dropped, as a put is, and where it stated a retry, told that the retry's passes
/// are spent.
#[cfg(wz_atomic_tx)]
pub(in crate::engine) fn unsent(retry: Option<AdmissionRetry>) -> Result<usize, FanoutError> {
    #[cfg(feature = "admission-retry")]
    if retry.is_some() {
        return Err(FanoutError::RetrySpent);
    }
    // A build that carries no retry out refuses one by name before any pass.
    #[cfg(not(feature = "admission-retry"))]
    let _ = retry;
    Ok(0)
}

/// How a pass of a publish sent under promises reads its faces
/// (`Session::promise_faces`, `Session::promise_links`).
#[derive(Debug, Clone, Copy)]
pub(in crate::engine) enum Promising {
    /// All of the faces the publish reaches or none (`atomic-tx`): the first face short of room
    /// ends the pass, and a face whose link is not lent takes no part.
    #[cfg(wz_atomic_tx)]
    AllOrNone,
    /// Every face of a set of nodes or none (`publish-targets`): every face is asked, for the
    /// wait to know each face short of room; one a wait ahead of the publish stands on, or whose
    /// link is not lent now, is short of room and asked again after the wait.
    #[cfg(feature = "publish-targets")]
    Set,
}

impl Promising {
    /// Whether the first face short of room ends the pass.
    pub(in crate::engine) fn ends_short(self) -> bool {
        !self.waits_in_line()
    }

    /// Whether the publish waits in the line of each face and is short of room behind a wait
    /// ahead of it.
    pub(in crate::engine) fn waits_in_line(self) -> bool {
        match self {
            #[cfg(wz_atomic_tx)]
            Self::AllOrNone => false,
            #[cfg(feature = "publish-targets")]
            Self::Set => true,
        }
    }

    /// What a face whose link is not lent now answers.
    #[cfg(not(wz_face_places))]
    pub(in crate::engine) fn unlent(self) -> LegRoom {
        if self.waits_in_line() {
            LegRoom::NoRoom
        } else {
            LegRoom::Absent
        }
    }
}

/// What a publish to a set of nodes came to over its passes (`Session::nodes_on_faces`,
/// `Session::nodes_on_links`).
#[cfg(feature = "publish-targets")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum NodesPass {
    /// Every face of the set was sent its Push under its promise, or a refusal ended the publish
    /// before any was sent (a Push no face could carry): what the sends came to.
    Ended(Result<usize, FanoutError>),
    /// A face had too little room on the last pass the publish's wait allowed: nothing was sent.
    Short,
    /// A droppable publish found another sender holding a face's place on its first pass, or
    /// under `every-face` a send waiting for room on any face before it asked one
    /// (`Session::nodes_dropped_whole`), and was dropped on every face: whether its caller is
    /// told (`FanoutError::HeldConduit`). Where the faces share one send place a droppable put
    /// is dropped behind its holder whole, before any face is asked.
    #[cfg(any(wz_face_places, wz_drops_whole))]
    Held(bool),
    /// A face of a node of the set was lost since the take that judged it, or its link's egress
    /// gate refused the Push: nothing was sent.
    Lost,
}

#[cfg(feature = "publish-targets")]
impl NodesPass {
    /// The faces of the set the pass found lost, of which it counts no more than one.
    pub(in crate::engine) fn lost_a_face(self) -> usize {
        usize::from(self == Self::Lost)
    }

    /// What the publish came to where its sender waits for no room and its links had none, `why`
    /// being what its caller is told: a droppable one no face was sent stays short of room, which
    /// is answered as its drop, and any other ends with the refusal.
    pub(in crate::engine) fn refused(self, why: FanoutError) -> Self {
        if self == Self::Short && why == FanoutError::HeldConduit {
            self
        } else {
            Self::Ended(Err(why))
        }
    }
}

#[cfg(test)]
mod promises_tests {
    use super::*;

    /// A promise holds an owned message exactly where a build may send one under it: a link that
    /// may decline a put's parts, or the descriptor of a buffer of shared memory. Turned red by a
    /// build that links the owned send for puts it never sends so, or by one that has no promise
    /// to keep a declined put by.
    #[test]
    fn a_promise_holds_a_message_only_where_the_build_sends_one() {
        let sends_one = wz_session_core::lent_push::LENT_PUBLICATION_MAY_DECLINE
            || cfg!(feature = "transport-shm");
        assert_eq!(<OwnedPushes as Presence>::KEPT, sends_one);
        assert_eq!(<OwnedPushes as Presence>::record(()).is_some(), sends_one);
        if !sends_one {
            assert_eq!(
                core::mem::size_of::<Promised>(),
                core::mem::size_of::<PushRoom>(),
                "the room alone"
            );
        }
    }
}

#[cfg(all(test, wz_atomic_tx))]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};
    use wz_session_core::atomic_tx::LegRoom;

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

    /// A pass whose faces answer `rooms`, each that had room keeping its promise in `promises`.
    fn pass<'a>(
        rooms: &[LegRoom],
        count: &'a Cell<usize>,
        promises: &mut Promises<Held<'a>>,
    ) -> Rooms {
        for (at, room) in rooms.iter().enumerate() {
            if *room == LegRoom::Granted {
                assert!(promises.keep(at, Held::new(count)));
            }
        }
        rooms.iter().copied().collect()
    }

    /// How many of the first faces hold a promise, each taken out.
    fn taken(promises: &mut Promises<Held<'_>>) -> usize {
        (0..4).filter(|at| promises.take(*at).is_some()).count()
    }

    /// Every face promised room: every promise is handed to the send, which is the publish's
    /// answer. Turned red by a send that is not handed every promise.
    #[test]
    fn a_pass_with_room_on_every_face_sends_under_every_promise() {
        let count = Cell::new(0);
        let mut promises = Promises::of_sender(0);
        let answer = passes(
            None,
            &mut promises,
            |promises| {
                Ok(pass(
                    &[LegRoom::Granted, LegRoom::Absent, LegRoom::Granted],
                    &count,
                    promises,
                ))
            },
            |promises| {
                assert_eq!(taken(promises), 2, "each face that promised room");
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
        let mut promises = Promises::of_sender(0);
        let answer = passes(
            None,
            &mut promises,
            |promises| Ok(pass(&[LegRoom::Granted, LegRoom::NoRoom], &count, promises)),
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
        let mut promises = Promises::of_sender(0);
        let answer = passes(
            Some(AdmissionRetry::new(2, 5_000).expect("a further pass")),
            &mut promises,
            |promises| {
                passes_made.set(passes_made.get() + 1);
                let rooms = if passes_made.get() < 3 {
                    [LegRoom::Granted, LegRoom::NoRoom]
                } else {
                    [LegRoom::Granted, LegRoom::Granted]
                };
                Ok(pass(&rooms, &count, promises))
            },
            |promises| Ok(taken(promises)),
            |delay_us| {
                assert_eq!(count.get(), 0, "nothing is held across the wait");
                waits.borrow_mut().push(delay_us);
            },
        );
        assert_eq!(answer, Ok(Some(2)));
        assert_eq!(*waits.borrow(), [5_000, 5_000]);

        let spent = Cell::new(0);
        let mut promises = Promises::of_sender(0);
        let answer = passes(
            Some(AdmissionRetry::new(1, 3_000).expect("a further pass")),
            &mut promises,
            |promises| {
                spent.set(spent.get() + 1);
                Ok(pass(&[LegRoom::NoRoom], &count, promises))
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
        #[cfg(feature = "admission-retry")]
        assert_eq!(
            unsent(AdmissionRetry::new(1, 0).ok()),
            Err(FanoutError::RetrySpent)
        );
        assert_eq!(unsent(None), Ok(0), "a drop with no retry is as a put's");
    }

    /// A refusal while asking ends the publish with it, nothing sent. Turned red by a refusal
    /// read as a face short of room.
    #[test]
    fn a_refusal_while_asking_ends_the_publish_with_it() {
        let mut promises = Promises::<()>::of_sender(0);
        let answer = passes(
            None,
            &mut promises,
            |_| Err(FanoutError::ExceedsCapacity),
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
        let mut promises = Promises::of_sender(0);
        let answer = passes(
            None,
            &mut promises,
            |promises| Ok(pass(&[LegRoom::Absent], &count, promises)),
            |promises| Ok(taken(promises)),
            |_| {},
        );
        assert_eq!(answer, Ok(Some(0)));
    }
}
