// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish carried to all of the faces it reaches or to none (policy `multi-route-atomic-tx`):
//! the passes this engine makes of the two phases `wz_session_core::atomic_tx` decides, apart
//! from the faces they ask, so that the order of the asking, the sending and the giving back is
//! one function a test drives without a link. A publish to a set of nodes (`publish-targets`) is
//! sent under the same promises, every face of the set or none, each pass judged by
//! `wz_session_core::atomic_tx::Rooms::decide_set`.
//!
//! Upstream has no such form: its router sends a publish to each face on its own terms. The
//! form is wz's, and a session whose policy does not admit it refuses it by name.

use alloc::boxed::Box;
#[cfg(wz_on_use)]
use alloc::vec::Vec;
#[cfg(not(wz_on_use))]
use core::mem::MaybeUninit;

use wz_capi_port::FanoutError;
#[cfg(wz_atomic_tx)]
use wz_session_core::admission_retry::AdmissionRetry;
#[cfg(not(wz_face_places))]
use wz_session_core::atomic_tx::LegRoom;
#[cfg(wz_atomic_tx)]
use wz_session_core::atomic_tx::{AllOrNone, Rooms};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::session_actions::{EgressAsk, FramesRoom, PushRoom};
use wz_session_core::session_tables::Presence;

use crate::arena::DroppedOn;
#[cfg(not(wz_on_use))]
use crate::arena::MAX_FACE_SETS;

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
/// to take (`SendWait::to_the_end`), its room spent.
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

/// The promises a publish holds between asking its faces for room and sending to them, each at its
/// face's place: one for every pass of the publish, emptied by each pass that sends nothing
/// ([`Self::give_back`]).
///
/// A row for each face a session holds at most, on the publishing thread's stack, so a publish
/// sent under promises takes nothing of the heap after the open. A build whose tables take their
/// memory on use, whose bound on the faces is no size it reserves, takes the rows it uses from the
/// allocator.
pub(in crate::engine) struct Promises<H = Promised> {
    /// The name the publish's promises are asked and its sends made under
    /// (`SessionLinkActions::set_chain_sender`), zero for a publish that waits for no room: such a
    /// one cannot come back for the rest of a chain, and is promised every frame or none.
    sender: u64,
    /// The places whose rows were written since the last [`Self::give_back`].
    on: DroppedOn,
    #[cfg(not(wz_on_use))]
    rows: [MaybeUninit<Option<H>>; MAX_FACE_SETS],
    #[cfg(wz_on_use)]
    rows: Vec<(usize, H)>,
}

impl<H> Promises<H> {
    /// No promise, of a publish whose sends are named `sender`.
    pub(in crate::engine) fn of_sender(sender: u64) -> Self {
        Self {
            sender,
            on: DroppedOn::none(0),
            #[cfg(not(wz_on_use))]
            rows: [const { MaybeUninit::uninit() }; MAX_FACE_SETS],
            #[cfg(wz_on_use)]
            rows: Vec::new(),
        }
    }

    /// The name the publish's sends are made under.
    pub(in crate::engine) const fn sender(&self) -> u64 {
        self.sender
    }

    /// The places of the faces that promised since the last [`Self::give_back`].
    #[cfg(wz_face_places)]
    pub(in crate::engine) fn places(&self) -> &DroppedOn {
        &self.on
    }

    /// Keep `held`, the promise of the face at place `at`, in place of one kept for it before:
    /// whether it was kept. A place past the build's faces is no face's, and its promise is given
    /// back.
    #[cfg(not(wz_on_use))]
    pub(in crate::engine) fn keep(&mut self, at: usize, held: H) -> bool {
        self.give_back_at(at);
        let Some(row) = self.rows.get_mut(at) else {
            return false;
        };
        row.write(Some(held));
        self.on.insert(at);
        true
    }

    /// The promise of the face at place `at`, taken out: `None` for a face that made none, or
    /// whose promise was taken already.
    #[cfg(not(wz_on_use))]
    pub(in crate::engine) fn take(&mut self, at: usize) -> Option<H> {
        if !self.on.contains(at) {
            return None;
        }
        let row = self.rows.get_mut(at)?;
        // SAFETY: a place enters `on` only once its row is written (`Self::keep`).
        unsafe { row.assume_init_mut() }.take()
    }

    /// See the form of a build that reserves its rows.
    #[cfg(wz_on_use)]
    pub(in crate::engine) fn keep(&mut self, at: usize, held: H) -> bool {
        self.give_back_at(at);
        self.rows.push((at, held));
        self.on.insert(at);
        true
    }

    /// See the form of a build that reserves its rows.
    #[cfg(wz_on_use)]
    pub(in crate::engine) fn take(&mut self, at: usize) -> Option<H> {
        let row = self.rows.iter().position(|(place, _)| *place == at)?;
        Some(self.rows.swap_remove(row).1)
    }

    /// The promise of the face at place `at`, kept as the face's Push is sent under it: `None` for
    /// a face that made none, or whose promise was taken or given back.
    pub(in crate::engine) fn held_mut(&mut self, at: usize) -> Option<&mut H> {
        #[cfg(not(wz_on_use))]
        {
            if !self.on.contains(at) {
                return None;
            }
            let row = self.rows.get_mut(at)?;
            // SAFETY: a place enters `on` only once its row is written (`Self::keep`).
            unsafe { row.assume_init_mut() }.as_mut()
        }
        #[cfg(wz_on_use)]
        self.rows
            .iter_mut()
            .find(|(place, _)| *place == at)
            .map(|(_, held)| held)
    }

    /// Give the promise of the face at place `at` back, where one is held.
    // Out of line: every way a promise ends drops it here, so the image holds its drop once.
    #[inline(never)]
    pub(in crate::engine) fn give_back_at(&mut self, at: usize) {
        drop(self.take(at));
    }

    /// Whether the face at place `at` has a promise still held: one it made that was not taken.
    #[cfg(any(test, not(wz_face_places)))]
    pub(in crate::engine) fn holds(&self, at: usize) -> bool {
        #[cfg(not(wz_on_use))]
        {
            // SAFETY: a place enters `on` only once its row is written (`Self::keep`).
            self.on.contains(at)
                && self
                    .rows
                    .get(at)
                    .is_some_and(|row| unsafe { row.assume_init_ref() }.is_some())
        }
        #[cfg(wz_on_use)]
        self.rows.iter().any(|(place, _)| *place == at)
    }

    /// Give every promise still held back.
    pub(in crate::engine) fn give_back(&mut self) {
        #[cfg(not(wz_on_use))]
        if let Some(last) = self.on.last() {
            for at in 0..=last {
                self.give_back_at(at);
            }
        }
        #[cfg(wz_on_use)]
        self.rows.clear();
        self.on = DroppedOn::none(0);
    }
}

impl<H> Drop for Promises<H> {
    fn drop(&mut self) {
        self.give_back();
    }
}

/// What each face's egress gate answered of a publish's Push when a pass first asked it, by the
/// face's place. A rule that keeps what it admitted (a rate limit) counts a Push each time it is
/// asked whether it leaves, so a further pass asks a face its gate admitted for the QoS alone and
/// does not ask one it refused: the Push is one message, however many passes offer it.
pub(in crate::engine) struct Verdicts {
    answered: DroppedOn,
    /// The faces of those whose gate admitted it.
    admitted: DroppedOn,
}

impl Verdicts {
    /// No face asked yet.
    pub(in crate::engine) const fn none() -> Self {
        Self {
            answered: DroppedOn::none(0),
            admitted: DroppedOn::none(0),
        }
    }

    /// How the gate of the face at `at` is asked on this pass: whole when no pass asked it yet,
    /// its QoS alone once it admitted the Push, and not at all once it refused it (`None`).
    pub(in crate::engine) fn ask_at(&self, at: usize) -> Option<EgressAsk> {
        if !self.answered.contains(at) {
            Some(EgressAsk::Admission)
        } else if self.admitted.contains(at) {
            Some(EgressAsk::Qos)
        } else {
            None
        }
    }

    /// Keep what the gate of the face at `at` answered when it was first asked: a later answer
    /// does not replace it.
    pub(in crate::engine) fn note(&mut self, at: usize, admitted: bool) {
        if !self.answered.contains(at) {
            self.answered.insert(at);
            if admitted {
                self.admitted.insert(at);
            }
        }
    }
}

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
    mut wait: impl FnMut(u16),
) -> Result<Option<usize>, FanoutError> {
    let mut passes_left = retry.map_or(0, |retry| retry.attempts);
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
                wait(retry.delay_ms);
            }
        }
    }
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

#[cfg(test)]
mod promises_tests {
    use super::*;
    use core::cell::Cell;

    /// A promise that counts itself held while it lives.
    pub(super) struct Held<'a>(&'a Cell<usize>);

    impl<'a> Held<'a> {
        pub(super) fn new(count: &'a Cell<usize>) -> Self {
            count.set(count.get() + 1);
            Self(count)
        }
    }

    impl Drop for Held<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }

    /// A face's promise is taken out once, at its place and no other; one kept again for a place
    /// gives the one before it back; and every promise not taken is given back as the pass gives
    /// its own back, or as the publish ends. Turned red by a row dropped twice or never, by a
    /// promise handed to another face's send, or by one taken that is still told as held.
    #[test]
    fn a_promise_is_taken_once_at_its_place_and_the_rest_are_given_back() {
        let count = Cell::new(0);
        let mut promises = Promises::of_sender(0);
        assert!(!promises.holds(0), "no face promised");
        assert!(promises.take(0).is_none(), "no face promised");
        assert!(promises.keep(0, Held::new(&count)));
        assert!(promises.keep(1, Held::new(&count)));
        assert!(promises.keep(1, Held::new(&count)), "the face asked again");
        assert_eq!(count.get(), 2, "one promise a face");
        assert!(promises.holds(0));
        drop(promises.take(0).expect("the face promised"));
        assert!(!promises.holds(0), "a promise taken is held no longer");
        assert!(promises.take(0).is_none(), "taken once");
        assert!(promises.holds(1), "the other face's");
        assert_eq!(count.get(), 1, "the other face's stays held");
        promises.give_back();
        assert_eq!(count.get(), 0, "the pass gave it back");
        assert!(promises.take(1).is_none(), "no promise outlives its pass");
        assert!(promises.keep(1, Held::new(&count)));
        drop(promises);
        assert_eq!(count.get(), 0, "the publish ended");
    }

    /// A promise a Push is sent under is reached at its face's place and no other, stays held for
    /// the rest of that Push, and is given back alone once the send is done with it. Turned red by
    /// a send that uses its face's promise up, which leaves a longer chain's second send none, or
    /// by one that gives another face's back.
    #[test]
    fn a_promise_stays_held_as_it_is_sent_under_until_it_is_given_back() {
        let count = Cell::new(0);
        let mut promises = Promises::of_sender(0);
        assert!(promises.held_mut(0).is_none(), "no face promised");
        assert!(promises.keep(0, Held::new(&count)));
        assert!(promises.keep(2, Held::new(&count)));
        assert!(promises.held_mut(0).is_some());
        assert!(promises.held_mut(0).is_some(), "the rest of the Push");
        assert!(promises.held_mut(1).is_none(), "a face that made none");
        promises.give_back_at(0);
        assert_eq!(count.get(), 1, "the other face's stays held");
        assert!(promises.held_mut(0).is_none());
        assert!(promises.held_mut(2).is_some());
        promises.give_back_at(0);
        assert_eq!(count.get(), 1, "given back once");
    }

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

    /// A place past the faces a session holds keeps no promise and gives it back at once. Turned
    /// red by a promise leaked there.
    #[cfg(not(wz_on_use))]
    #[test]
    fn a_place_past_the_faces_keeps_no_promise() {
        let count = Cell::new(0);
        let mut promises = Promises::of_sender(0);
        assert!(promises.keep(MAX_FACE_SETS - 1, Held::new(&count)));
        assert!(!promises.keep(MAX_FACE_SETS, Held::new(&count)));
        assert_eq!(count.get(), 1, "the last face's alone");
    }
}

#[cfg(all(test, wz_atomic_tx))]
mod tests {
    use super::promises_tests::Held;
    use super::*;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};
    use wz_session_core::atomic_tx::LegRoom;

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
            Some(AdmissionRetry {
                attempts: 2,
                delay_ms: 5,
            }),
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
            |delay_ms| {
                assert_eq!(count.get(), 0, "nothing is held across the wait");
                waits.borrow_mut().push(delay_ms);
            },
        );
        assert_eq!(answer, Ok(Some(2)));
        assert_eq!(*waits.borrow(), [5, 5]);

        let spent = Cell::new(0);
        let mut promises = Promises::of_sender(0);
        let answer = passes(
            Some(AdmissionRetry {
                attempts: 1,
                delay_ms: 3,
            }),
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

    /// A face's gate is asked whole on the first pass that reaches the face, its QoS alone on each
    /// pass after it admitted the Push, and not at all after it refused it; each face apart, and a
    /// later answer replaces no first one. Turned red by a pass that asks an admitting gate whole
    /// again (`Verdicts::ask_at`), which a rate limit would count as a second message, or by a
    /// refusal a later pass forgets (`Verdicts::note`).
    #[test]
    fn a_faces_gate_is_asked_whole_once_and_a_refusal_keeps_it_out() {
        let mut verdicts = Verdicts::none();
        assert_eq!(verdicts.ask_at(3), Some(EgressAsk::Admission), "first pass");
        verdicts.note(3, true);
        verdicts.note(5, false);
        assert_eq!(verdicts.ask_at(3), Some(EgressAsk::Qos), "admitted before");
        assert_eq!(verdicts.ask_at(5), None, "refused before");
        assert_eq!(
            verdicts.ask_at(4),
            Some(EgressAsk::Admission),
            "a face no pass reached"
        );
        verdicts.note(5, true);
        verdicts.note(3, false);
        assert_eq!(verdicts.ask_at(5), None, "the first answer stands");
        assert_eq!(verdicts.ask_at(3), Some(EgressAsk::Qos));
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
