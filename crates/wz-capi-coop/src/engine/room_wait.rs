// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one wait of a send that may not be dropped for its links' room. Every form of such a send
//! calls it: a put's faces each sent apart (`Session::legs_unheld`), a plan written after the
//! session's lock (`Session::write_plan`), the dial role's one face
//! (`Session::on_dial_unheld`), and faces sent under the session's lock, as their one send
//! place or in the one-lock form (`Session::fan_out_unheld`). Each tries once, and what
//! differs between them is only what it lets go of before it waits, which its pass holds and lets
//! go of itself.

use super::*;
use wz_capi_port::EngineCallbacks;
#[cfg(all(wz_send_waits, not(wz_one_link)))]
use wz_session_core::tx_deadline::PushDeadline;
use wz_session_core::tx_deadline::PROGRAM_SENDER;

/// The bit every name `Session::chain_sender` gives is marked by, which no plan's leg's name
/// carries.
#[cfg(any(
    wz_owes_answers,
    all(
        any(wz_send_legs, all(wz_plans, feature = "queryable")),
        wz_send_waits,
        not(wz_one_link)
    )
))]
const NAMED_SENDER: u64 = 1 << 63;

/// The next name `count` gives, which no other send is given. A send is made in the library's
/// calls alone, so in a build of `one_thread` no other is counted between the read and the write.
#[cfg(all(
    any(wz_send_legs, all(wz_plans, feature = "queryable")),
    wz_send_waits,
    not(wz_one_link)
))]
fn next_sender(count: &AtomicU64, one_thread: bool) -> u64 {
    let relaxed = core::sync::atomic::Ordering::Relaxed;
    let sender = if one_thread {
        let sender = count.load(relaxed);
        count.store(sender.wrapping_add(1), relaxed);
        sender
    } else {
        count.fetch_add(1, relaxed)
    };
    sender | NAMED_SENDER
}

/// The one name of every send of a put of a run that puts (`answered`), which comes back for the
/// links that had no room: one such run has its turn at a time.
#[cfg(all(feature = "replay-cache", wz_owes_answers))]
pub(super) const COMES_BACK: u64 = u64::MAX;

/// The first of the names of the sends that come back, as many as stand below it: a word every
/// comparison takes as the constant of one instruction.
#[cfg(any(feature = "replay-cache", wz_put_rings))]
const COMES_BACK_FIRST: u64 = u64::MAX - 0x3fff_ffff;

/// The name of every send of a put of the run of the node `number` that stands for a link
/// (`answered`), whose chain its link keeps beside those of the others that stand for it.
#[cfg(all(feature = "replay-cache", wz_owes_answers))]
pub(super) const fn link_sender(number: u32) -> u64 {
    (COMES_BACK - 1).wrapping_sub(number as u64)
}

/// The program's name, and those of the answers' sends past it, stand past the names the count gives.
#[cfg(any(
    wz_owes_answers,
    all(
        any(wz_send_legs, all(wz_plans, feature = "queryable")),
        wz_send_waits,
        not(wz_one_link)
    )
))]
const _: () = assert!(PROGRAM_SENDER > NAMED_SENDER | (1 << 62));

/// The one name of the sends of the puts laid for a link's place (`laid::LaidPuts`), whichever thread
/// makes them: whoever sends what the link is owed goes on with the chain of the first of them.
#[cfg(wz_put_rings)]
pub(super) const KEPT_PUTS: u64 = (u32::MAX as u64) << 32;

/// The names of a router's offers to a face (`Offer::chain_sender`) stand past those of the answers'
/// sends and are neither the kept puts' nor one that comes back, and each names every message of its
/// lane.
#[cfg(feature = "router")]
const _: () = {
    use wz_router_core::face_io::Offer;
    use wz_session_core::tx_deadline::{answer_sender, same_sender, MANY_MESSAGES};
    let (data, control) = (
        Offer::DataAgain.chain_sender(),
        Offer::ControlAgain.chain_sender(),
    );
    assert!(data > answer_sender(u32::MAX) && control > data);
    assert!(data & control & MANY_MESSAGES != 0 && !same_sender(data, control));
    #[cfg(wz_put_rings)]
    assert!(data > KEPT_PUTS);
    #[cfg(any(feature = "replay-cache", wz_put_rings))]
    assert!(control < COMES_BACK_FIRST);
};

/// Past the names of the answers' sends and before those of the puts that come back, and of many
/// messages, so a chain kept under it is told by its bytes.
#[cfg(wz_put_rings)]
const _: () = {
    use wz_session_core::tx_deadline::{answer_sender, MANY_MESSAGES};
    assert!(KEPT_PUTS > answer_sender(u32::MAX) && KEPT_PUTS < COMES_BACK_FIRST);
    assert!(KEPT_PUTS & MANY_MESSAGES != 0);
};

/// Whether `sender` names a send that comes back: one refused where it would be dropped, its chain
/// kept.
#[cfg(feature = "replay-cache")]
#[inline(always)]
pub(super) const fn names_one_back(sender: u64) -> bool {
    sender >= COMES_BACK_FIRST
}

/// Whether `sender` names a send whose thread waits for its link's room itself and comes back as soon
/// as there is some (`Session::until_room`), which ends its chain whatever the session's reader does:
/// one the count or a plan's leg named. The names past those are of senders that wait for no room:
/// the program's of a session it drives, an answer's, the router's, and those that come back.
#[cfg(any(wz_place_waits, all(wz_face_places, wz_send_waits, feature = "group")))]
pub(super) fn waits_itself(sender: u64) -> bool {
    sender != 0 && sender < PROGRAM_SENDER
}

/// The faces a wait found with no room and is yet to settle: those whose links refused a put past its
/// wait, for its passes to count once they are over (`Fan::refused`), and those whose batch window a
/// close still waits to send (`direct::last_writes::LinksWait`).
#[cfg(any(
    wz_windows_wait,
    all(
        feature = "push",
        wz_send_waits,
        wz_counts_refused,
        not(wz_face_places)
    )
))]
pub(super) struct Unsettled(DroppedOn);

#[cfg(any(
    wz_windows_wait,
    all(
        feature = "push",
        wz_send_waits,
        wz_counts_refused,
        not(wz_face_places)
    )
))]
impl Unsettled {
    /// None yet, of a table whose mark stands at `as_of`.
    pub(super) const fn none(as_of: u64) -> Self {
        Self(DroppedOn::none(as_of))
    }

    /// The faces a look found.
    #[cfg(wz_windows_wait)]
    pub(super) fn found(faces: DroppedOn) -> Self {
        Self(faces)
    }

    /// Whether the face at place `at` is one of them.
    #[cfg(all(wz_windows_wait, any(feature = "group", wz_window_waits)))]
    pub(super) fn contains(&self, at: usize) -> bool {
        self.0.contains(at)
    }

    /// Add the face at place `at`.
    #[cfg(all(
        feature = "push",
        wz_send_waits,
        wz_counts_refused,
        not(wz_face_places)
    ))]
    pub(super) fn insert(&mut self, at: usize) {
        self.0.insert(at);
    }

    /// The faces, to count what each of them lost.
    #[cfg(all(
        feature = "push",
        wz_send_waits,
        wz_counts_refused,
        not(wz_face_places)
    ))]
    pub(super) fn faces(&self) -> &DroppedOn {
        &self.0
    }
}

/// How the passes of a send that waits for its links' room ended (`Session::passes_until_room`):
/// with the last pass's outcome as it is, or with it handed to the answer of a sender that waits
/// for no room and found none, with what its caller is told: a drop (`FanoutError::HeldConduit`)
/// or a refusal (`FanoutError::NoRoom`).
#[cfg(all(wz_send_waits, not(wz_one_link)))]
#[derive(Clone, Copy)]
enum PassesEnded {
    Done,
    ToReader(wz_capi_port::FanoutError),
}

// A thin callback: the passes after the first are one body in the image, not a second copy behind
// a vtable's `call_once`.
#[cfg(all(wz_send_waits, not(wz_one_link)))]
wz_session_core::thin_fn_mut! {
    /// A pass of [`Session::passes_until_room`], after the first: whether the wait is spent, what
    /// the passes before it found, and the set it puts the faces that had no room in; its outcome
    /// kept by the caller.
    struct LaterPass: FnMut(spent: bool, again: &Again, no_room: &mut DroppedOn);
}

// The pass a caller of `Session::until_room` hands it: one body for its passes after the first,
// with no second copy behind a vtable's `call_once`.
#[cfg(all(wz_send_waits, not(wz_one_link)))]
wz_session_core::thin_fn_mut! {
    /// A pass of a send that waits for its links' room ([`Session::until_room`]): whether the wait
    /// is spent, the faces of the passes before it (`None` on the first), and the set it puts the
    /// faces that had no room in; what it came to.
    pub(super) struct EachPass<O>: FnMut(spent: bool, again: Option<&Again>, no_room: &mut DroppedOn) -> O;
}

/// What the links of a send that waits for room name to wait on where no other thread sends: each of
/// those that owe their stack bytes (`Session::look_for_room`).
#[cfg(all(wz_send_waits, not(any(wz_behind_waiters, wz_one_link))))]
type Owing = wz_runtime_coop::faces::OwingWaits;

/// As above where other threads send, whose sends the bell beside these wakes.
#[cfg(all(
    wz_behind_waiters,
    any(wz_reads_on, wz_runtime_link_owes, feature = "group")
))]
type Owing = NamedWaits;

/// How long a send waits for its links' room with nothing held (`Session::until_room`): its
/// message's own deadline (`PushDeadline`). A message that may not be dropped waits its
/// `wait_before_close`, within the lease (`wait_within_lease_us`), and under
/// `tx-no-progress-deadline` no longer than its window with nothing of it leaving: the window is
/// whole again after any pass in which something of the message left on any face, a fragment of
/// a chain a face's link keeps for it or the leg of a face whose link took it, never a face whose
/// link is down, and the whole wait never is. A droppable one waits its `wait_before_drop`, what it
/// waited behind another's wait among it ([`DropWait`]), and a peer is waited for in vain no more than
/// once for each message it reads: a link it was dropped on is waited for again once the peer took one
/// message more (`Session::is_behind`). That wait is extended for each fragment that left of such a chain
/// (`PushDeadline::fragments_out`), as upstream's queue extends a droppable message's deadline for
/// each fragment it pushed
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `// adopt deadline for the next fragment`):
/// upstream drops a droppable message only once that deadline passes, never at a link's first
/// want of room. The wait is spent once over the faces it is made for, so the face whose chain
/// went furthest names the extension. Where one thread runs one link, and where every send ends in
/// its call (`wz_in_place`), the link waits in place within the message's own deadline instead
/// (`Session::on_dial`): what is left here is whether a face's link took the message.
#[cfg(all(any(wz_send_waits, wz_send_legs), not(wz_one_link)))]
pub(super) struct SendWait {
    #[cfg(all(feature = "push", not(all(wz_in_place, wz_send_lock))))]
    droppable: core::cell::Cell<bool>,
    /// When the message's own time ends, on the session's clock: a get's deadline
    /// ([`Self::ends_by`]), `u64::MAX` for a message that has none, and zero once it ended the wait
    /// ([`Self::is_over`]).
    #[cfg(wz_request_waits)]
    until_us: core::cell::Cell<u64>,
    /// The one wait of a message that may be dropped, which a wait it made before this one began.
    #[cfg(any(
        all(feature = "push", wz_send_waits),
        wz_waits_in_turn,
        wz_groups_in_turn
    ))]
    began: DropWait,
    /// Whether the message is block-first and waits for its priority's place at a link
    /// ([`Self::goes_first`]).
    #[cfg(all(feature = "push", wz_link_pipeline, wz_send_waits))]
    first: core::cell::Cell<bool>,
    /// Whether it is longer than any store keeps for the end of a link's declarations
    /// ([`Self::outlasts_declarations`]).
    #[cfg(wz_keeps_puts)]
    past_kept: core::cell::Cell<bool>,
    /// Whether nothing but the loss of its links ends it ([`Self::go_to_the_end`]).
    #[cfg(wz_promises)]
    to_end: core::cell::Cell<bool>,
    /// Whether it turned into such a wait since its deadline was last read
    /// ([`Self::turned_to_the_end`]).
    #[cfg(wz_promises)]
    turned: core::cell::Cell<bool>,
    /// The most fragments that left of a chain a face's link keeps for the send.
    #[cfg(wz_send_waits)]
    sent: Tally,
    /// Whether something of the message left on a face since the wait last read it.
    #[cfg(wz_send_waits)]
    left: core::cell::Cell<bool>,
    /// Whether a face's link took the message on any pass.
    #[cfg(all(wz_send_legs, not(wz_dial_alone)))]
    took: core::cell::Cell<bool>,
    /// Whether it was dropped on every face as one, not each link asked ([`Self::dropped_as_one`]).
    #[cfg(all(wz_drops_whole, not(wz_one_lock)))]
    as_one: core::cell::Cell<bool>,
    /// Whether every link is owed the message, as one that may not be dropped is
    /// ([`Self::owed`]).
    #[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
    owes: bool,
    /// What the links that did not take the message, though it is owed to them, came to
    /// ([`Self::failed_on`]).
    #[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
    missed: core::cell::Cell<Missed>,
    /// Whether a link the message waited on is gone and did not take it: `None` for none gone, else
    /// whether the session answers such a send as the failed one it is
    /// ([`Session::lost_in_wait`]).
    #[cfg(wz_waits_find_lost)]
    lost: core::cell::Cell<Option<bool>>,
    /// The legs offered to the pass at hand that did not say yet what became of them
    /// ([`Self::offered`]).
    #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
    legs: Tally,
    /// Those of them whose send noted that its link is lost ([`Self::failed_on`]).
    #[cfg(all(
        feature = "push",
        feature = "call-cause",
        wz_waits_find_lost,
        not(wz_dial_alone)
    ))]
    noted: Tally,
    /// The legs offered to the pass at hand that no link was asked to send yet ([`Self::met`]).
    #[cfg(all(feature = "link-facts", wz_waits_find_lost, not(wz_dial_alone)))]
    unmet: Tally,
    /// What the passes say of their legs.
    #[cfg(wz_legs_said)]
    says: LegsSaid,
    /// The faces whose links refused the message while it goes on to others past this wait, which
    /// are judged once it is over, in the frame that judges them
    /// ([`Session::judged_at_its_end`], which alone names it, for as long as it stands): `None`
    /// where each is judged as the wait ends.
    // A name of the set and not the set, which would lie in the frame of every message sent.
    #[cfg(wz_judges_later)]
    refused: wz_heap::lent::Lent<core::cell::Cell<DroppedOn>>,
    /// Whether the message goes to every face of its set or to none ([`Self::every_face_or_none`]).
    #[cfg(all(
        any(wz_links_end_apart, feature = "link-facts", feature = "call-cause"),
        feature = "publish-targets",
        wz_promises
    ))]
    whole: core::cell::Cell<bool>,
    /// Whether the message is a reply past what the session holds for its link
    /// ([`Self::past_the_store`]).
    #[cfg(wz_replies_wait)]
    past_store: bool,
    /// The place of the link the message waits on, where the thread that waits is the one that would
    /// read the session's links meanwhile ([`Self::reads_on`]).
    #[cfg(wz_reads_on)]
    reads: Option<u16>,
    /// Whether the message is an answer made outside every callback ([`Self::of_a_late_answer`]).
    #[cfg(wz_replies_wait)]
    late_answer: bool,
    /// Whether the message is an answer ([`Self::of_an_answer`]).
    #[cfg(all(wz_behind_waiters, wz_replies_wait))]
    answer: bool,
    /// Whether the message restates the present ([`Self::restating`]).
    #[cfg(wz_beats_wait)]
    restates: bool,
}

/// A count a wait keeps of its message's fragments or legs, in half a word: the wait lies in the frame of
/// every message sent.
#[cfg(any(wz_send_waits, all(wz_waits_find_lost, not(wz_dial_alone))))]
struct Tally(core::cell::Cell<u32>);

#[cfg(any(wz_send_waits, all(wz_waits_find_lost, not(wz_dial_alone))))]
impl Tally {
    // A new one each time it is named, which no other wait counts in.
    #[allow(clippy::declare_interior_mutable_const)]
    const NONE: Self = Self(core::cell::Cell::new(0));

    fn get(&self) -> usize {
        usize::try_from(self.0.get()).unwrap_or(usize::MAX)
    }

    /// No message is cut in as many fragments, nor sent on as many faces, as it cannot hold.
    fn set(&self, count: usize) {
        self.0.set(u32::try_from(count).unwrap_or(u32::MAX));
    }
}

/// The one wait of a message that may be dropped for its links' room, whatever it waits behind and
/// however often it is asked: when it began, on the session's clock. A turn on a
/// held send place, or on the send lock the faces share, is of it too (`Session::place_in_turn`,
/// `Session::send_to_publish`), so all a put is held for is one wait.
#[cfg(all(
    any(
        wz_face_writes,
        all(feature = "push", wz_send_waits),
        wz_waits_in_turn,
        wz_groups_in_turn
    ),
    not(wz_one_link)
))]
pub(super) struct DropWait {
    /// Zero before the wait began, and one more than the clock read then once it did: the clock may
    /// read zero.
    began_us: core::cell::Cell<u64>,
    /// The bytes the message carries ([`SendWait::carrying`]), zero where its sender names none.
    #[cfg(wz_drop_marks)]
    bytes: u32,
    /// Whether the session was held for the whole of a wait for it (`Session::live_in_turn`): every
    /// take after that one only tries, so a message that takes the session more than once waits for
    /// it once.
    #[cfg(wz_session_turns)]
    kept_out: core::cell::Cell<bool>,
    /// Whether the message found its links with no room once and comes back to them
    /// (`Session::passes_until_room`): it stands in their lines itself then, and each pass asks who
    /// stands ahead of it there (`Session::passes_over`), where a first one is dropped behind any.
    #[cfg(wz_legs_come_back)]
    comes_back: core::cell::Cell<bool>,
}

/// How a take of the session made for a message waits for it (`Session::live_by`): as any take does,
/// its default, or within what is left of the one wait of a message that may be dropped, where a
/// build bounds that (`wz_session_turns`).
#[cfg(wz_state_turns)]
#[derive(Clone, Copy, Default)]
pub(super) struct StateTurn<'w> {
    #[cfg(wz_session_turns)]
    drops: Drops<'w>,
    #[cfg(not(wz_session_turns))]
    of: core::marker::PhantomData<&'w ()>,
}

#[cfg(all(
    wz_state_turns,
    any(wz_face_writes, all(feature = "push", wz_send_waits), wz_waits_in_turn),
    not(wz_one_link)
))]
impl<'w> From<Option<&'w DropWait>> for StateTurn<'w> {
    fn from(drops: Option<&'w DropWait>) -> Self {
        #[cfg(not(wz_session_turns))]
        let _ = drops;
        Self {
            #[cfg(wz_session_turns)]
            drops,
            #[cfg(not(wz_session_turns))]
            of: core::marker::PhantomData,
        }
    }
}

#[cfg(any(
    all(feature = "gossip", not(wz_told_at_once)),
    all(wz_tokens_first, wz_plans),
    wz_group_tokens_first
))]
impl StateTurn<'_> {
    /// Whether the take, and every other lock taken for the message, is waited for within a bound.
    pub(super) const fn is_bounded(self) -> bool {
        #[cfg(wz_session_turns)]
        {
            self.drops.is_some()
        }
        #[cfg(not(wz_session_turns))]
        {
            false
        }
    }
}

/// Why a message came to nothing of the session's state (`Session::live_by`).
#[cfg(wz_state_turns)]
pub(super) enum NoTake {
    /// The session is closed.
    Closed,
    /// The message may be dropped, and another thread held the session for the whole of its wait.
    #[cfg(wz_session_turns)]
    Held,
}

/// The one wait of a leg that may be dropped; `None` for one that may not be.
#[cfg(any(
    wz_face_writes,
    wz_session_turns,
    all(feature = "push", wz_dial_alone, not(wz_one_link))
))]
pub(super) type Drops<'w> = Option<&'w DropWait>;

#[cfg(all(
    any(
        wz_face_writes,
        all(feature = "push", wz_send_waits),
        wz_waits_in_turn,
        wz_groups_in_turn
    ),
    not(wz_one_link)
))]
impl DropWait {
    /// A wait that has not begun.
    pub(super) const fn new() -> Self {
        Self {
            began_us: core::cell::Cell::new(0),
            #[cfg(wz_drop_marks)]
            bytes: 0,
            #[cfg(wz_session_turns)]
            kept_out: core::cell::Cell::new(false),
            #[cfg(wz_legs_come_back)]
            comes_back: core::cell::Cell::new(false),
        }
    }

    /// Whether the message comes back to links it found with no room.
    #[cfg(wz_legs_come_back)]
    #[inline(always)]
    pub(super) fn comes_back(&self) -> bool {
        self.comes_back.get()
    }

    /// Go on from `before`, a wait of the same message that came first: one wait of both.
    #[cfg(any(
        wz_session_turns,
        all(wz_face_places, wz_send_waits, feature = "group")
    ))]
    #[inline(always)]
    pub(super) fn goes_on_from(&self, before: &Self) {
        self.began_us.set(before.began_us.get());
        #[cfg(wz_session_turns)]
        self.kept_out.set(before.kept_out.get());
    }

    /// [`Self::new`] of a message that carries `bytes` ([`SendWait::carrying`]).
    #[cfg(any(wz_drop_marks, all(wz_face_places, feature = "group")))]
    #[inline(always)]
    pub(super) fn carrying(bytes: usize) -> Self {
        #[cfg(not(wz_drop_marks))]
        let _ = bytes;
        Self {
            #[cfg(wz_drop_marks)]
            bytes: u32::try_from(bytes).unwrap_or(u32::MAX),
            ..Self::new()
        }
    }

    /// What is left of `whole_us` at `now_us`, the wait begun now where it had not.
    #[cfg(any(wz_behind_waiters, wz_waits_in_turn, wz_groups_in_turn))]
    pub(super) fn left_us(&self, whole_us: u64, now_us: u64) -> u64 {
        whole_us.saturating_sub(now_us.saturating_sub(self.start_us(now_us)))
    }

    /// When the wait began, which it does at `now_us` where it had not: a wait for the links' room
    /// (`Spending`) goes on from there, and every turn and wait of the message after it from there too.
    #[cfg(any(wz_behind_waiters, wz_send_waits, wz_waits_in_turn, wz_groups_in_turn))]
    fn start_us(&self, now_us: u64) -> u64 {
        if self.began_us.get() == 0 {
            self.began_us.set(now_us.saturating_add(1));
        }
        self.began_us.get().saturating_sub(1).min(now_us)
    }

    /// What of `whole_us` a turn on a held send place, on the held send lock or on the held session
    /// may take at `now_us`: what is left of it, and a look (`session_drive::LOOK_US`) where less
    /// is. The write or the step that holds it ends within the look, so a peer that takes what it is
    /// sent loses nothing to a wait spent on another.
    #[cfg(any(
        all(
            wz_behind_waiters,
            any(wz_session_turns, wz_place_turns, wz_lock_turns)
        ),
        wz_held_turns
    ))]
    fn turn_us(&self, whole_us: u64, now_us: u64) -> u64 {
        let look_us = wz_runtime_coop::session_drive::LOOK_US.min(whole_us);
        self.left_us(whole_us, now_us).max(look_us)
    }
}

/// Whether `outcome` is a link's failure to take a message, which leaves the message to the
/// other links of its send: one dropped behind another sender (`FanoutError::HeldConduit`), a
/// group lost (`FanoutError::LinkLost`), a wait for room spent (`FanoutError::Expired`), a send
/// the link refused (`FanoutError::ExceedsCapacity`), no room for a sender that waits for none
/// (`FanoutError::NoRoom`) and a chain a retried send would begin on a link whose queue is too
/// short for it (`FanoutError::RetriedChain`). Where another link took the message it is answered
/// by [`folded`]; where none did, the session's `send-without-link` policy
/// says whether its own subscribers are handed it (`Session::put_on_links`).
#[cfg(all(
    feature = "push",
    any(
        feature = "local-subscriber",
        feature = "group",
        all(any(wz_send_waits, wz_send_legs), not(wz_one_link), not(wz_dial_alone))
    )
))]
pub(in crate::engine) fn of_a_link(outcome: &Result<usize, FanoutError>) -> bool {
    // Equalities, not one pattern of them all: the pattern decodes the error's niche first.
    *outcome == Err(FanoutError::HeldConduit)
        || *outcome == Err(FanoutError::LinkLost)
        || *outcome == Err(FanoutError::Expired)
        || *outcome == Err(FanoutError::ExceedsCapacity)
        || *outcome == Err(FanoutError::NoRoom)
        || *outcome == Err(FanoutError::RetriedChain)
}

/// Whether `outcome` is a standing link's want of room for a message that may not be dropped: its
/// wait spent (`FanoutError::Expired`) or never made (`FanoutError::NoRoom`), which no other
/// message comes to.
#[cfg(all(
    feature = "push",
    any(
        feature = "group",
        all(any(wz_send_waits, wz_send_legs), not(wz_one_link), not(wz_dial_alone))
    )
))]
fn kept_waiting(outcome: &Result<usize, FanoutError>) -> bool {
    *outcome == Err(FanoutError::Expired) || *outcome == Err(FanoutError::NoRoom)
}

/// What a message sent to several links answers its caller, `outcome` being the failure one of
/// them came to, or none, and `took` whether a link took it: the failure where none did, and where
/// one did, sent, whichever failed (`of_a_link`), but for a message that may not be dropped and
/// that a standing link had no room for ([`kept_waiting`]), which every link is owed
/// (`FanoutError::TookInPart`), and one the session's close came before on another link, which nothing
/// counts (`FanoutError::LostInPart`). The one fold of several links' answers, which the faces' sends
/// (`SendWait::answer`), a put to a set of nodes (`Session::nodes_answer`), an all-or-none put and
/// the groups' rows (`GroupsSent::answer`) read, so a caller told of any other failure sent nothing.
#[cfg(all(
    feature = "push",
    any(
        feature = "group",
        all(any(wz_send_waits, wz_send_legs), not(wz_one_link), not(wz_dial_alone))
    )
))]
fn folded(took: bool, outcome: Result<usize, FanoutError>) -> Result<usize, FanoutError> {
    if took && kept_waiting(&outcome) {
        return Err(FanoutError::TookInPart);
    }
    #[cfg(wz_lays_puts)]
    if took && outcome == Err(FanoutError::SessionClosed) {
        return Err(FanoutError::LostInPart);
    }
    if took && of_a_link(&outcome) {
        #[cfg(feature = "call-cause")]
        wz_session_core::write_failure::forget();
        return Ok(0);
    }
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    if took && outcome == Err(FanoutError::RetrySpent) {
        #[cfg(feature = "call-cause")]
        wz_session_core::write_failure::forget();
        return Ok(0);
    }
    outcome
}

/// Why a link did not take a message whose send on it came to `failed`, where the link itself did
/// not fail: no room to send within the message's wait, more bytes than a message carries, or
/// another reason.
#[cfg(all(feature = "push", feature = "call-cause"))]
pub(super) fn cause_of_unsent(failed: FanoutError) -> wz_session_core::link::LinkCause {
    use wz_session_core::link::{LinkCause, LinkCauseKind};
    let kind = match failed {
        FanoutError::HeldConduit | FanoutError::Expired | FanoutError::NoRoom => {
            LinkCauseKind::SendRoom
        }
        FanoutError::ExceedsCapacity => LinkCauseKind::TooLong,
        _ => LinkCauseKind::Other,
    };
    LinkCause::new(kind, 0)
}

/// The link of `actions` stands and did not take the calling thread's message, whose send on it came
/// to `failed`: noted for what its stack refused the send for where that is why it found no room,
/// which a send that ends in its call answers of any datagram lost alone.
#[cfg(all(feature = "push", feature = "call-cause"))]
#[cold]
#[inline(never)]
pub(super) fn note_leg<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    failed: FanoutError,
) {
    let cause = cause_of_unsent(failed);
    if cause.kind == wz_session_core::link::LinkCauseKind::SendRoom {
        actions.note_send_failed(cause.kind);
    } else {
        actions.note_unsent(cause);
    }
}

/// What the links a message is owed to, and that did not take it, came to: a miss of one that
/// stands hides that of one that is gone, as the first is told whatever `send-without-link` says.
#[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Missed {
    /// None of them failed.
    None,
    /// One was lost as the message waited in it.
    Gone,
    /// One stands.
    Stands,
}

/// What the passes of a message's wait say of its legs.
#[cfg(wz_legs_said)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum LegsSaid {
    /// What became of each, of a put.
    OfAPut,
    /// What became of each, of what the session asks ([`SendWait::of_an_ask`]).
    #[cfg(any(
        wz_request_places,
        wz_request_passes,
        all(wz_send_lock, feature = "query")
    ))]
    OfAnAsk,
    /// Nothing ([`SendWait::says_no_leg`]).
    #[cfg(any(
        wz_plans,
        wz_replies_wait,
        wz_windows_wait,
        all(any(wz_one_lock, wz_send_lock), wz_behind_waiters)
    ))]
    Nothing,
}

#[cfg(all(any(wz_send_waits, wz_send_legs), not(wz_one_link)))]
impl SendWait {
    /// The wait of a message that may be dropped when `droppable`.
    #[cfg(any(wz_send_waits, feature = "push", all(feature = "query", wz_send_lock)))]
    pub(super) const fn of(droppable: bool) -> Self {
        #[cfg(any(not(feature = "push"), all(wz_in_place, wz_send_lock)))]
        let _ = droppable;
        Self {
            #[cfg(all(feature = "push", not(all(wz_in_place, wz_send_lock))))]
            droppable: core::cell::Cell::new(droppable),
            #[cfg(wz_request_waits)]
            until_us: core::cell::Cell::new(u64::MAX),
            #[cfg(any(
                all(feature = "push", wz_send_waits),
                wz_waits_in_turn,
                wz_groups_in_turn
            ))]
            began: DropWait::new(),
            #[cfg(all(feature = "push", wz_link_pipeline, wz_send_waits))]
            first: core::cell::Cell::new(false),
            #[cfg(wz_keeps_puts)]
            past_kept: core::cell::Cell::new(false),
            #[cfg(wz_promises)]
            to_end: core::cell::Cell::new(false),
            #[cfg(wz_promises)]
            turned: core::cell::Cell::new(false),
            #[cfg(wz_send_waits)]
            sent: Tally::NONE,
            #[cfg(wz_send_waits)]
            left: core::cell::Cell::new(false),
            #[cfg(all(wz_send_legs, not(wz_dial_alone)))]
            took: core::cell::Cell::new(false),
            #[cfg(all(wz_drops_whole, not(wz_one_lock)))]
            as_one: core::cell::Cell::new(false),
            #[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
            owes: !droppable,
            #[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
            missed: core::cell::Cell::new(Missed::None),
            #[cfg(wz_waits_find_lost)]
            lost: core::cell::Cell::new(None),
            #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
            legs: Tally::NONE,
            #[cfg(all(
                feature = "push",
                feature = "call-cause",
                wz_waits_find_lost,
                not(wz_dial_alone)
            ))]
            noted: Tally::NONE,
            #[cfg(all(feature = "link-facts", wz_waits_find_lost, not(wz_dial_alone)))]
            unmet: Tally::NONE,
            #[cfg(wz_legs_said)]
            says: LegsSaid::OfAPut,
            #[cfg(wz_judges_later)]
            refused: wz_heap::lent::Lent::none(),
            #[cfg(all(
                any(wz_links_end_apart, feature = "link-facts", feature = "call-cause"),
                feature = "publish-targets",
                wz_promises
            ))]
            whole: core::cell::Cell::new(false),
            #[cfg(wz_replies_wait)]
            past_store: false,
            #[cfg(wz_reads_on)]
            reads: None,
            #[cfg(wz_replies_wait)]
            late_answer: false,
            #[cfg(all(wz_behind_waiters, wz_replies_wait))]
            answer: false,
            #[cfg(wz_beats_wait)]
            restates: false,
        }
    }

    /// The wait of a message that restates the present, where `restates`: none, as the link's room has
    /// it made again (`Session::beat_fell_short`).
    #[cfg(wz_beats_wait)]
    #[inline(always)]
    pub(super) fn restating(self, restates: bool) -> Self {
        Self { restates, ..self }
    }

    /// Whether the message restates the present ([`Self::restating`]).
    #[cfg(wz_beats_wait)]
    #[inline(always)]
    pub(super) fn restates(&self) -> bool {
        self.restates
    }

    /// The wait of a message that carries `bytes`, by which a peer that has not taken one message more
    /// is told from one that has (`Session::is_behind`).
    #[cfg(all(feature = "push", not(wz_send_lock)))]
    #[inline(always)]
    pub(super) fn carrying(self, bytes: usize) -> Self {
        #[cfg(not(wz_drop_marks))]
        let _ = bytes;
        Self {
            #[cfg(wz_drop_marks)]
            began: DropWait::carrying(bytes),
            ..self
        }
    }

    /// The wait of a put its groups had no room for on a first pass made with no wait: `began` is the
    /// put's own where it may be dropped, `took` says whether a group took the put, and `chain`
    /// how many fragments left of the furthest chain a group keeps for it, `None` where none does.
    #[cfg(all(wz_face_places, wz_send_waits, feature = "group"))]
    pub(super) fn after_first(self, began: Drops<'_>, took: bool, chain: Option<usize>) -> Self {
        if let Some(began) = began {
            self.began.goes_on_from(began);
        }
        if took {
            self.answered(LegFate::Took, None, || None);
        }
        self.kept(None, chain);
        self
    }

    /// The wait of what the session asks, whose issue counts the links that refused it
    /// (`Session::count_full_legs`): it alone knows whether anyone took it, a group and the
    /// session's own among them.
    #[cfg(any(
        wz_request_places,
        wz_request_passes,
        all(wz_send_lock, feature = "query")
    ))]
    pub(super) fn of_an_ask(self) -> Self {
        Self {
            #[cfg(wz_legs_said)]
            says: LegsSaid::OfAnAsk,
            ..self
        }
    }

    /// Whether the passes say nothing of their legs ([`Self::says_no_leg`]).
    #[cfg(all(feature = "link-facts", wz_waits_find_lost, not(wz_dial_alone)))]
    fn says_nothing(&self) -> bool {
        #[cfg(any(
            wz_plans,
            wz_replies_wait,
            wz_windows_wait,
            all(any(wz_one_lock, wz_send_lock), wz_behind_waiters)
        ))]
        {
            self.says == LegsSaid::Nothing
        }
        #[cfg(not(any(
            wz_plans,
            wz_replies_wait,
            wz_windows_wait,
            all(any(wz_one_lock, wz_send_lock), wz_behind_waiters)
        )))]
        false
    }

    /// Whether the message, given up where some links had no room for it, is lost on each of them
    /// whatever its caller is told: it may be dropped, or another link took it, and one made again is
    /// another message.
    #[cfg(wz_counts_refused)]
    pub(super) fn settles_refused(&self) -> bool {
        #[cfg(all(feature = "push", not(all(wz_in_place, wz_send_lock))))]
        let settled = self.droppable.get();
        #[cfg(all(feature = "push", wz_in_place, wz_send_lock))]
        let settled = !self.owes;
        #[cfg(not(feature = "push"))]
        let settled = false;
        #[cfg(all(wz_send_legs, not(wz_dial_alone)))]
        let settled = settled || self.took.get();
        settled
    }

    /// The wait, its passes saying nothing of what became of their legs, so none of them is counted
    /// lost (`Session::count_lost_waiting`): a plan's and an answer's, whose links' own sends say it,
    /// one that stands behind other sends, which sends nothing, and a batch window's.
    #[cfg(any(
        wz_plans,
        wz_replies_wait,
        wz_windows_wait,
        all(any(wz_one_lock, wz_send_lock), wz_behind_waiters)
    ))]
    pub(super) fn says_no_leg(self) -> Self {
        Self {
            #[cfg(wz_legs_said)]
            says: LegsSaid::Nothing,
            ..self
        }
    }

    /// The wait begun at `from_us`, on the session's clock: one that goes on with what an earlier wait
    /// of the same call left, by one deadline of both.
    #[cfg(wz_windows_wait)]
    pub(super) fn begun_at(self, from_us: u64) -> Self {
        #[cfg(feature = "push")]
        // Zero says it has not begun.
        self.began.began_us.set(from_us.max(1));
        #[cfg(not(feature = "push"))]
        let _ = from_us;
        self
    }

    /// The wait of an answer where `answer`: one spent is refused alone, and leaves what the session
    /// holds for its link, each told its maker as sent, to the read (`Session::settle_unread`).
    #[cfg(all(wz_plans, wz_behind_waiters, wz_replies_wait))]
    pub(super) fn of_an_answer(self, answer: bool) -> Self {
        Self { answer, ..self }
    }

    /// The wait of an answer the program makes outside every callback, where `late`: its peer may rest
    /// for a wait of its own ([`LATE_ANSWER_US`]) where the link states none, whatever the session's
    /// `wait_before_close` is.
    #[cfg(wz_replies_wait)]
    pub(super) fn of_a_late_answer(self, late: bool) -> Self {
        Self {
            late_answer: late,
            ..self
        }
    }

    /// The wait of a reply past what the session holds for its link, which its maker makes having
    /// found that it may (`Session::reply_lacks_room`): in its query's callback the reader waits it
    /// out where it waits for no other send. One that may be dropped when `droppable` waits as a put
    /// that may be does.
    /// `reads`: the place of that link, where the calling thread is that reader, or the build's one
    /// thread, and so reads the session's links on while it waits.
    #[cfg(wz_replies_wait)]
    pub(super) fn past_the_store(droppable: bool, reads: Option<usize>) -> Self {
        #[cfg(not(wz_reads_on))]
        let _ = reads;
        Self {
            past_store: true,
            #[cfg(wz_reads_on)]
            reads: reads.and_then(|at| u16::try_from(at).ok()),
            #[cfg(all(wz_behind_waiters, wz_replies_wait))]
            answer: true,
            ..Self::of(droppable).says_no_leg()
        }
    }

    /// The place of the link the message waits on, where the thread that waits is the one that reads
    /// the session's links: it reads them on meanwhile (`Session::read_on`), for their next turns.
    #[cfg(wz_reads_on)]
    fn reads_on(&self) -> Option<usize> {
        self.reads.map(usize::from)
    }

    /// Whether the calling thread waits with the message, the session's reader among them, and has the
    /// answers that would hold it up give way already.
    #[cfg(wz_send_waits)]
    const fn is_past_store(&self) -> bool {
        #[cfg(wz_replies_wait)]
        {
            self.past_store
        }
        #[cfg(not(wz_replies_wait))]
        false
    }

    /// Whether each link the message waits on is waited on for as long as its peer takes what it was
    /// sent (`Session::progress_left_us`), however long the wait is in all: a message that may not be
    /// dropped, until it goes on to the end of its chains.
    #[cfg(wz_peer_progress)]
    fn waits_for_progress(&self) -> bool {
        #[cfg(wz_promises)]
        if self.to_end.get() {
            return false;
        }
        #[cfg(feature = "push")]
        let drops = self.drops_past_its_wait();
        #[cfg(not(feature = "push"))]
        let drops = false;
        !drops
    }

    /// The session's router sent the message as it routed it, and a link of a face took it where
    /// `took`.
    #[cfg(feature = "router")]
    pub(super) fn routed(&self, took: bool) {
        self.took.set(self.took.get() || took);
    }

    /// Wait as a `first` message, one sent block-first: a link with no room keeps the one that asks
    /// first and lets its sender go on, so a send still waiting has another of its priority before
    /// it, and waits for that one's place as long as a message that may be dropped does
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    /// `.wait_timeout(self.manager.config.wait_before_drop)`).
    #[cfg(all(feature = "push", wz_link_pipeline, wz_send_waits))]
    pub(super) fn goes_first(&self, first: bool) {
        self.first
            .set(first && wz_session_core::session_actions::KEEPS_FIRSTS);
    }

    /// Whether the message is dropped once its wait is spent: one that may be, or a block-first one
    /// that waits for its priority's place.
    #[cfg(all(feature = "push", wz_send_waits))]
    fn drops_past_its_wait(&self) -> bool {
        #[cfg(wz_link_pipeline)]
        if self.first.get() {
            return true;
        }
        self.droppable.get()
    }

    /// Whether the end of its wait drops the message: not one that goes on to the end of a chain
    /// begun, which nothing but the loss of its links ends.
    #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
    fn ends_in_a_drop(&self) -> bool {
        #[cfg(wz_promises)]
        if self.to_end.get() {
            return false;
        }
        #[cfg(wz_send_waits)]
        let drops = self.drops_past_its_wait();
        #[cfg(not(wz_send_waits))]
        let drops = false;
        drops
    }

    /// The put is dropped on every face behind a send on one of them
    /// (`held-publish-drop = every-face`), the links not asked for room each.
    #[cfg(all(wz_drops_whole, not(wz_one_lock)))]
    pub(super) fn drop_as_one(&self) {
        self.as_one.set(true);
    }

    /// Whether the put was dropped so ([`Self::drop_as_one`]): no link counted it, and its caller
    /// alone is told.
    #[cfg(all(feature = "push", any(wz_face_places, wz_send_lock)))]
    pub(super) fn dropped_as_one(&self) -> bool {
        #[cfg(wz_drops_whole)]
        {
            self.as_one.get()
        }
        #[cfg(not(wz_drops_whole))]
        {
            false
        }
    }

    /// Wait as a message sent to every face of its set or to none: the first link whose own wait
    /// is spent ends it for all of them.
    #[cfg(all(
        any(wz_links_end_apart, feature = "link-facts", feature = "call-cause"),
        feature = "publish-targets",
        wz_promises
    ))]
    pub(super) fn every_face_or_none(&self) {
        self.whole.set(true);
    }

    /// Whether each link the message waits on is waited on within what its own lease leaves its
    /// KeepAlive (`SessionLinkActions::lease_left_us`), and for the wait its statement names
    /// (`SessionLinkActions::stated_send_wait_us`), which bounds a droppable one's
    /// (`PushDeadline::left_on_link`): until every link promised it room.
    #[cfg(all(feature = "link-settings", wz_send_waits))]
    fn waits_by_link(&self) -> bool {
        #[cfg(wz_promises)]
        let to_end = self.to_end.get();
        #[cfg(not(wz_promises))]
        let to_end = false;
        !to_end
    }

    /// Whether the message waits for the peer of a link once, whatever is sent there after it, and is
    /// dropped there past its wait (`Session::falls_behind`): not one that goes on to the end of a
    /// chain begun.
    #[cfg(wz_drop_marks)]
    fn waits_once(&self) -> bool {
        #[cfg(wz_promises)]
        if self.to_end.get() {
            return false;
        }
        self.drops_past_its_wait()
    }

    /// The message is longer than any store keeps for the end of a link's declarations
    /// (`Session::keep_put`): its wait for room, one that may be dropped among them, counts from
    /// that end, as it can be sent no sooner.
    #[cfg(wz_keeps_puts)]
    pub(super) fn outlasts_declarations(&self) {
        self.past_kept.set(true);
    }

    /// Whether the time its links take to be told their declarations is none of the message's wait
    /// (`Session::tells_on`): not of one that is dropped past its wait, which waits for the end of
    /// them no longer than for any other room, but for one no store may keep
    /// ([`Self::outlasts_declarations`]).
    #[cfg(wz_holds_chains)]
    fn waits_out_declarations(&self) -> bool {
        #[cfg(wz_keeps_puts)]
        if self.past_kept.get() {
            return true;
        }
        #[cfg(wz_promises)]
        if self.to_end.get() {
            return true;
        }
        #[cfg(feature = "push")]
        let drops = self.drops_past_its_wait();
        #[cfg(not(feature = "push"))]
        let drops = false;
        !drops
    }

    /// The message's one wait where it may be dropped, begun or not: asked by every walk that may find
    /// another send's wait before it, whatever lock the faces share, and by each that waits for its
    /// turn on a face's own place.
    #[cfg(any(
        wz_behind_waiters,
        all(feature = "push", wz_face_places),
        wz_held_turns
    ))]
    pub(super) const fn began(&self) -> &DropWait {
        &self.began
    }

    /// Whether the links whose own wait is spent end the wait of every other.
    #[cfg(all(wz_links_end_apart, wz_send_waits))]
    fn ends_whole(&self) -> bool {
        #[cfg(all(feature = "publish-targets", wz_promises))]
        {
            self.whole.get()
        }
        #[cfg(not(all(feature = "publish-targets", wz_promises)))]
        false
    }

    /// Wait to the end from here, whatever of the wait is spent, as a put sent under promises does
    /// for the rest of the chains its links began: past its first fragment a chain cannot be taken
    /// back, and one cut breaks the message behind it, so neither the message's deadline nor its
    /// congestion control ends the wait. What ends it is the loss of the links it waits on, and
    /// links on none of which anything of the message left for a whole lease are lost: in a session
    /// whose read does not run beside the send, no one else is there to say so.
    #[cfg(wz_promises)]
    pub(super) fn go_to_the_end(&self) {
        self.to_end.set(true);
        self.turned.set(true);
    }

    /// Whether the wait turned into one to the end since its deadline was last read, so the pass
    /// that turned it is not its last, nor that deadline its own.
    #[cfg(wz_send_waits)]
    fn turned_to_the_end(&self) -> bool {
        #[cfg(wz_promises)]
        {
            self.turned.get()
        }
        #[cfg(not(wz_promises))]
        false
    }

    /// How a take of the session made for the message waits for it: within its one wait where it may be
    /// dropped. Not one that goes on to the end of a chain begun, which nothing but the loss of its
    /// links ends.
    #[cfg(all(
        wz_state_turns,
        any(
            wz_send_waits,
            wz_counts_refused,
            wz_waits_find_lost,
            wz_behind_waiters
        )
    ))]
    pub(super) fn turn(&self) -> StateTurn<'_> {
        #[cfg(wz_session_turns)]
        {
            #[cfg(wz_promises)]
            let to_end = self.to_end.get();
            #[cfg(not(wz_promises))]
            let to_end = false;
            StateTurn {
                drops: (self.droppable() && !to_end).then(|| self.began()),
            }
        }
        #[cfg(not(wz_session_turns))]
        {
            StateTurn::default()
        }
    }

    /// Whether the message may be dropped.
    #[cfg(all(feature = "push", not(all(wz_in_place, wz_send_lock))))]
    pub(super) fn droppable(&self) -> bool {
        self.droppable.get()
    }

    /// When the wait for the links' room a hold of the session at `now_us` makes the deadline of began:
    /// where the one wait of a message that may be dropped did, whatever of it went by on a turn, behind
    /// another's wait or on other links before ([`DropWait`]), and now for any other.
    #[cfg(wz_send_waits)]
    fn start_us(&self, now_us: u64) -> u64 {
        #[cfg(feature = "push")]
        if self.droppable() {
            return self.began.start_us(now_us);
        }
        now_us
    }

    /// None of what the wait spent is the message's: it is whole again from its next hold of the session
    /// on.
    #[cfg(wz_send_waits)]
    fn begins_anew(&self, spending: &mut Option<Spending>) {
        #[cfg(feature = "push")]
        if spending.is_some() {
            self.began.began_us.set(0);
        }
        *spending = None;
    }

    /// Whether a link keeps a chain of the message, whose next fragment only its sender sends.
    #[cfg(wz_lays_puts)]
    pub(super) fn has_begun(&self) -> bool {
        self.sent.get() != 0
    }

    /// The message may be dropped, as its sender finds only once it waits: a get's request, whose
    /// first pass goes out without asking.
    #[cfg(all(feature = "push", wz_request_waits))]
    pub(super) fn may_be_dropped(&self) {
        self.droppable.set(true);
    }

    /// Wait no longer than to `until_us`, on the session's clock, whatever is left of the wait for
    /// the links' room: the message is of no use after it, as a get's request is after the get's
    /// deadline. The links did not fail it, so none of them is made to pay for it: the last pass
    /// asks each for room once more, and leaves the message unsent where there is none.
    #[cfg(wz_request_waits)]
    pub(super) fn ends_by(&self, until_us: u64) {
        self.until_us.set(until_us);
    }

    /// Whether the message's own time ended its wait ([`Self::ends_by`]): the pass at hand is its last,
    /// and nothing of it is kept for another.
    #[cfg(all(
        wz_send_waits,
        any(wz_request_waits, all(wz_send_lock, feature = "link-report"))
    ))]
    pub(super) fn is_over(&self) -> bool {
        #[cfg(wz_request_waits)]
        {
            self.until_us.get() == 0
        }
        #[cfg(not(wz_request_waits))]
        false
    }

    /// A face's link had no room for the send and keeps a chain of it of which `after`
    /// fragments left (`SessionLinkActions::kept_chain_sent`), where it kept `before` of it
    /// ahead of the send, `None` where it keeps none: fragments of the message left on that face
    /// where the chain is longer than it was.
    #[cfg(all(wz_send_legs, wz_send_waits))]
    pub(super) fn kept(&self, before: Option<usize>, after: Option<usize>) {
        if let Some(sent) = after {
            self.sent.set(self.sent.get().max(sent));
        }
        if after > before {
            self.left.set(true);
        }
    }

    /// What a face's link made of a send of the message (`LegFate`), the link keeping `before`
    /// fragments of the send's chain ahead of the send and `after` once it was made, read only of
    /// a link that had no room: a link that took the leg is something of the message leaving, one
    /// with no room is where the chain went on or did not, and one that took nothing, being down
    /// or refusing the send, gives the window nothing back.
    #[cfg(all(wz_send_legs, wz_send_waits, any(test, not(wz_dial_alone))))]
    pub(super) fn answered(
        &self,
        fate: LegFate,
        before: Option<usize>,
        after: impl FnOnce() -> Option<usize>,
    ) {
        match fate {
            LegFate::Took => {
                self.left.set(true);
                #[cfg(not(wz_dial_alone))]
                self.took.set(true);
                #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
                self.settled();
            }
            LegFate::NoRoom => self.kept(before, after()),
            LegFate::TookNothing => {
                #[cfg(all(feature = "link-facts", wz_waits_find_lost, not(wz_dial_alone)))]
                self.met();
            }
            #[cfg(feature = "push")]
            LegFate::Refused => {
                #[cfg(all(feature = "link-facts", wz_waits_find_lost, not(wz_dial_alone)))]
                self.met();
            }
        }
    }

    /// Whether a face's link, or a group beside the faces, took the message on any pass.
    #[cfg(wz_puts_let_go)]
    pub(super) fn took(&self) -> bool {
        self.took.get()
    }

    /// A face's link, or a group beside the faces, took the message.
    #[cfg(all(
        feature = "push",
        feature = "admission-retry",
        feature = "listen",
        not(wz_face_places)
    ))]
    pub(super) fn taken(&self) {
        self.took.set(true);
        self.settled();
    }

    /// Whether a link the message waited on is gone and did not take it, whatever ended the wait,
    /// in a session that answers such a send as the failed one it is.
    #[cfg(wz_waits_find_lost)]
    pub(super) fn lost(&self) -> bool {
        self.lost.get() == Some(true)
    }

    /// Whether a link the message waited on, or the session, is gone with no link having taken the
    /// message, whatever the session answers.
    #[cfg(all(feature = "publish-targets", wz_promises))]
    pub(super) fn gone(&self) -> bool {
        self.lost.get().is_some() && !self.took.get()
    }

    /// Whether such a link is gone ([`Self::gone`]) and no other took the message, which then went to
    /// nobody.
    #[cfg(all(feature = "publish-targets", wz_promises))]
    pub(super) fn gone_untaken(&self) -> bool {
        self.gone() && !self.took.get()
    }

    /// A pass of the message is made to `legs` faces, those it waited on: each says what became of
    /// its leg, by its link taking it (`Self::answered`) or refusing it (`Self::failed_on`), or by
    /// being found with no room again. One that says none of it is gone (`Self::left_by`).
    #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
    pub(super) fn offered(&self, legs: usize) {
        self.legs.set(legs);
        // A set's lost links are counted once for all its passes.
        #[cfg(all(feature = "push", feature = "call-cause"))]
        if !self.is_of_a_set() {
            self.noted.set(0);
        }
        #[cfg(feature = "link-facts")]
        self.unmet.set(if self.says_nothing() { 0 } else { legs });
    }

    /// Whether the message goes to a set of faces: a face of it lost may be none of those the message
    /// waits on, so its sender notes the lost ones once the wait is over (`Session::note_lost_of`), and
    /// the reading of the wait's legs notes none.
    #[cfg(all(feature = "push", feature = "call-cause", wz_waits_find_lost))]
    fn is_of_a_set(&self) -> bool {
        #[cfg(all(feature = "publish-targets", wz_promises))]
        {
            self.whole.get()
        }
        #[cfg(not(all(feature = "publish-targets", wz_promises)))]
        false
    }

    /// How many legs of the pass at hand noted, as their send failed, that their link is lost.
    #[cfg(all(feature = "push", feature = "call-cause", wz_waits_find_lost))]
    fn told_lost(&self) -> usize {
        #[cfg(not(wz_dial_alone))]
        {
            self.noted.get()
        }
        // The one link of the one face is asked by no pass once it is gone.
        #[cfg(wz_dial_alone)]
        {
            0
        }
    }

    /// One leg of the pass at hand said what became of it.
    #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
    pub(super) fn settled(&self) {
        self.legs.set(self.legs.get().saturating_sub(1));
        #[cfg(feature = "link-facts")]
        self.met();
    }

    /// A link was asked to send one leg of the pass at hand, and counts what it did not send
    /// itself.
    #[cfg(all(feature = "link-facts", wz_waits_find_lost, not(wz_dial_alone)))]
    pub(super) fn met(&self) {
        self.unmet.set(self.unmet.get().saturating_sub(1));
    }

    /// Whether the pass at hand, which found `no_room` with no room again, leaves a leg that said
    /// nothing of itself: its link is gone.
    #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
    fn left_by(&self, no_room: &DroppedOn) -> bool {
        self.legs.get() > no_room.len()
    }

    /// What the message has left of its one wait of `whole_us` at `now_us` for the link or group it is
    /// sent on next, each waiting for its room in the send itself: the wait begins at the first. `None`
    /// for one that may not be dropped, whose wait is each link's.
    #[cfg(any(wz_waits_in_turn, wz_groups_in_turn))]
    pub(super) fn left_in_turn(&self, whole_us: u64, now_us: impl FnOnce() -> u64) -> Option<u64> {
        (!self.owes).then(|| self.began.left_us(whole_us, now_us()))
    }

    /// Whether the one wait of the message began before it is sent on its last link, or on its only
    /// one: where nothing waits before the send, that link's wait is the whole of it and no clock is
    /// read.
    #[cfg(any(all(wz_send_legs, wz_send_lock, wz_waits_in_turn), wz_groups_in_turn))]
    #[inline(always)]
    pub(super) fn has_begun(&self) -> bool {
        #[cfg(wz_held_turns)]
        {
            self.began.began_us.get() != 0
        }
        #[cfg(not(wz_held_turns))]
        false
    }

    /// What a face's link made of a send of the message that waited for its room in place
    /// (`LegFate`): whether it took it.
    #[cfg(all(wz_send_legs, wz_in_place, not(wz_dial_alone)))]
    pub(super) fn made(&self, fate: LegFate) {
        if fate == LegFate::Took {
            self.took.set(true);
        }
    }

    /// Whether the message may not be dropped, as its sender said of it.
    #[cfg(all(
        feature = "push",
        any(wz_send_lock, wz_face_places),
        wz_peer_puts_go_on
    ))]
    pub(super) fn may_not_drop(&self) -> bool {
        self.owes
    }

    /// Whether every link the message is sent on is owed it: one that may not be dropped, nor is
    /// dropped behind another of its priority.
    #[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
    fn owed(&self) -> bool {
        #[cfg(all(wz_link_pipeline, wz_send_waits))]
        if self.first.get() {
            return false;
        }
        self.owes
    }

    /// Whether `failed` is that of a link that stands and is owed the message. A link that is lost
    /// (`FanoutError::LinkLost`) is read by the wait that was made for it (`Self::lost`), and by
    /// nothing where none was; a retry tells its own chain (`FanoutError::RetriedChain`).
    #[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
    fn misses(&self, failed: Option<FanoutError>) -> bool {
        failed.is_some_and(|error| {
            let refused =
                error == FanoutError::HeldConduit || error == FanoutError::ExceedsCapacity;
            kept_waiting(&Err(error)) || (refused && self.owed())
        })
    }

    /// A face's send of the message came to `failed`, or to no failure: kept where its link missed
    /// the message ([`Self::misses`]), which no later failure of another link hides.
    #[cfg(all(feature = "push", wz_send_legs, not(wz_dial_alone)))]
    pub(super) fn failed_on(&self, failed: Option<FanoutError>) {
        let Some(error) = failed else {
            return;
        };
        let lost = error == FanoutError::LinkLost;
        // What asked the link said that it did (`Self::met`).
        #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
        if !lost {
            self.legs.set(self.legs.get().saturating_sub(1));
        } else {
            #[cfg(feature = "call-cause")]
            self.noted.set(self.noted.get().saturating_add(1));
        }
        // A link the close ends before this message, which another's may have taken by now.
        let closed = cfg!(wz_lays_puts) && error == FanoutError::SessionClosed;
        if self.misses(failed) {
            self.missed.set(Missed::Stands);
        } else if (closed || lost && cfg!(wz_in_place)) && self.missed.get() == Missed::None {
            // A send that waits in place waited inside the link that says it is lost.
            self.missed.set(Missed::Gone);
        }
    }

    /// What the message's send answers its caller once its passes are done, `outcome` being what
    /// they came to: a drop on a face behind another sender that the queue profile tells
    /// (`FanoutError::HeldConduit`, which a peer's put goes on past, `Session::past_its_drop`), a group whose link was lost (`FanoutError::LinkLost`), a
    /// face whose wait for room was spent (`FanoutError::Expired`), whose link refused the send
    /// (`FanoutError::ExceedsCapacity`, `leg_failure`) or had no room for a sender that waits for
    /// none (`FanoutError::NoRoom`). A message every face is owed ([`Self::owed`]) that a standing
    /// link did not take is told so where another face's took it (`FanoutError::TookInPart`), as no
    /// one else says that its peer never reads it, and any message that waited for a link that is
    /// gone ([`Self::lost`]) is told that loss (`FanoutError::LostInPart`), where no standing link
    /// missed it as well. Any other failure is answered as sent there,
    /// and told only where no face's link took the message, as zenoh-pico's put fails only where
    /// it wrote the message to no peer: it writes each peer of its transport and answers by none
    /// of their writes (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_flush_buffer(_z_transport_common_t *ztc, _z_transport_peer_unicast_slist_t *peers) {`),
    /// and hands its own subscribers what it so sent. A chain a retried send would begin on a link
    /// whose queue is too short for it (`FanoutError::RetriedChain`) is one more such failure
    /// ([`of_a_link`]). A retry spent
    /// with no face's link taking the message (`FanoutError::RetrySpent`) is answered so too where
    /// a group beside the faces took it. A message whose links were lost as it waited on them, none
    /// having taken it, is answered as one its link failed ([`Self::lost`]): its deadline is a
    /// live link's, and a message no link took is no message sent. A caller told of
    /// a drop sends again, which would hand the faces that took the message a second copy: that of
    /// a message told as taken in part is its caller's to weigh.
    #[cfg(all(feature = "push", not(wz_dial_alone)))]
    pub(super) fn answer(&self, outcome: Result<usize, FanoutError>) -> Result<usize, FanoutError> {
        // Most messages fail on no link, and nothing of the rest is read for one of them.
        if outcome.is_ok() && self.none_missed() {
            return outcome;
        }
        #[cfg(wz_waits_find_lost)]
        let lost = self.lost();
        #[cfg(not(wz_waits_find_lost))]
        let lost = false;
        self.answer_short(outcome, lost)
    }

    /// Whether no link that the message is owed to missed it, and none it waited on is gone.
    #[cfg(all(feature = "push", not(wz_dial_alone)))]
    #[inline(always)]
    pub(super) fn none_missed(&self) -> bool {
        #[cfg(wz_waits_find_lost)]
        if self.lost() {
            return false;
        }
        self.missed.get() == Missed::None
    }

    /// [`Self::answer`] of a message some link did not take, `lost` saying whether one it waited on
    /// is gone.
    #[cfg(all(feature = "push", not(wz_dial_alone)))]
    #[cold]
    #[inline(never)]
    fn answer_short(
        &self,
        outcome: Result<usize, FanoutError>,
        lost: bool,
    ) -> Result<usize, FanoutError> {
        if self.took.get() {
            let missed = self.missed.get();
            if missed == Missed::Stands || self.misses(outcome.err()) {
                return Err(FanoutError::TookInPart);
            }
            if lost || missed == Missed::Gone {
                return Err(FanoutError::LostInPart);
            }
        }
        if lost && outcome.is_ok() {
            return Err(FanoutError::LinkLost);
        }
        folded(self.took.get(), outcome)
    }

    /// What the message's legs on the groups beside its faces came to (`GroupsSent`), as the
    /// faces' passes read it: a group that took the message is as a face's link that took it, so
    /// a drop told on a face, or on another group, is answered as sent (`Self::answer`).
    #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
    pub(super) fn beside(&self, groups: GroupsSent) -> Result<usize, FanoutError> {
        if groups.took {
            self.took.set(true);
        }
        #[cfg(wz_lays_on_groups)]
        if groups.failed == Some(FanoutError::SessionClosed) && self.missed.get() == Missed::None {
            self.missed.set(Missed::Gone);
        }
        groups.outcome()
    }

    /// Whether something of the message left since the last reading, which this one ends.
    #[cfg(wz_send_waits)]
    fn take_left(&self) -> bool {
        self.left.replace(false)
    }

    /// The message's deadline under the session's queue `conf`, before any of its wait is spent or
    /// any fragment of it left, a blocking one's no-progress window as `conf` names it: a wait to
    /// the end is given up a lease of `lease_ms` after the last of it left. Any other is bounded by
    /// what a lease leaves its KeepAlive, whether it may be dropped or not: by `lease_left_us` here
    /// (`PushDeadline::within`) where every link's is the session's, and link by link where a link
    /// may state its own (`Spending::left_on`).
    #[cfg(wz_send_waits)]
    fn deadline(
        &self,
        conf: &TxQueueConf,
        lease_ms: impl FnOnce() -> u64,
        #[cfg(not(feature = "link-settings"))] lease_left_us: impl FnOnce() -> u64,
    ) -> PushDeadline {
        #[cfg(not(wz_promises))]
        let _ = lease_ms;
        #[cfg(wz_promises)]
        self.turned.set(false);
        #[cfg(wz_promises)]
        if self.to_end.get() {
            let until_lost = TxQueueConf {
                wait_before_close_us: u64::MAX,
                no_progress_us: Some(lease_ms().saturating_mul(1_000)),
                ..*conf
            };
            return PushDeadline::new(false, &until_lost);
        }
        #[cfg(feature = "push")]
        let droppable = self.drops_past_its_wait();
        #[cfg(not(feature = "push"))]
        let droppable = false;
        let deadline = PushDeadline::new(droppable, conf);
        #[cfg(not(feature = "link-settings"))]
        let deadline = deadline.within(true, lease_left_us);
        deadline
    }
}

/// What a put's legs on the groups' rows came to: the failure of the last group that failed, if one
/// did, and whether a group took the put, its link open and the send answered without a
/// failure. A group's own queue drops for want of room as it judges and answers as one that took
/// the put, as a face's link does; the put's report alone reads the drop.
#[cfg(feature = "group")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GroupsSent {
    // Held as a failure or none, which a register answers whole: a count beside it is sent nowhere,
    // and each of the frames a send lies on would hold the answer in memory.
    failed: Option<FanoutError>,
    pub(super) took: bool,
    /// Whether one group's row's send was dropped for want of room with its caller told nothing
    /// (`Self::dropped_where`).
    #[cfg(wz_write_reports)]
    dropped: bool,
    /// Whether no join of one group's row carried the put, and nothing said so (`Self::MISSED`).
    missed: bool,
}

#[cfg(feature = "group")]
impl GroupsSent {
    /// No group sent the put, and none failed: a put that reached no group.
    pub(super) const NONE: Self = Self {
        failed: None,
        took: false,
        #[cfg(wz_write_reports)]
        dropped: false,
        missed: false,
    };

    /// One group's row no join carried the put on, whose caller is told nothing of it: none stands,
    /// or its first JOIN is yet to leave. The pass that finds it counts it lost once it let go of the
    /// row (`Session::count_missed_on`).
    pub(super) const MISSED: Self = Self {
        missed: true,
        ..Self::NONE
    };

    /// One group's row's send of the put: what it came to, and whether the group took it.
    pub(super) const fn row(outcome: Result<usize, FanoutError>, took: bool) -> Self {
        let failed = match outcome {
            Ok(_) => None,
            Err(why) => Some(why),
        };
        Self {
            failed,
            took,
            ..Self::NONE
        }
    }

    /// Whether no join of the row's group carried the put (`Self::MISSED`).
    pub(super) const fn is_missed(&self) -> bool {
        self.missed
    }

    /// This row's send, which the group `dropped` for want of room or not, whatever it answers its
    /// caller.
    #[cfg(wz_write_reports)]
    pub(super) const fn dropped_where(self, dropped: bool) -> Self {
        Self { dropped, ..self }
    }

    /// Whether a group's send of the put failed.
    #[cfg(feature = "call-cause")]
    pub(super) const fn failed(&self) -> bool {
        self.failed.is_some()
    }

    /// Tell `wait`, a pass of which offered one group the put, what the group made of it. One whose
    /// link carries nothing says nothing, as a link that is gone.
    #[cfg(all(wz_face_places, wz_send_waits))]
    pub(super) fn settle(&self, wait: &SendWait) {
        let fate = if self.took {
            LegFate::Took
        } else {
            LegFate::TookNothing
        };
        wait.answered(fate, None, || None);
        wait.failed_on(self.failed);
    }

    /// Whether a group refused the put, which may not be dropped, once its wait was spent, and left it
    /// uncounted (`GroupTx::publish`).
    #[cfg(all(wz_face_places, wz_send_waits))]
    pub(super) fn is_refused(&self) -> bool {
        self.failed == Some(FanoutError::Expired)
    }

    /// What one group's row's send of the put reads as in the put's report of its sends.
    #[cfg(wz_write_reports)]
    pub(super) fn link_outcome(&self) -> super::link_report::LinkOutcome {
        if self.dropped {
            return super::link_report::LinkOutcome::Dropped;
        }
        super::link_report::of_leg(self.took, self.failed)
    }

    /// A further group's row's send `row`: its failure, where it failed, replaces the one before,
    /// but for a want of room a message every group is owed came to ([`kept_waiting`]).
    /// Only a put that may reach more than one group, or that waits, adds rows.
    #[cfg(any(feature = "multicast-beside-unicast", wz_send_lock, wz_face_places))]
    pub(super) fn and_row(&mut self, row: Self) {
        // One the close came before is told by the put's answer alone, and counted nowhere.
        let closed = cfg!(wz_lays_on_groups) && self.failed == Some(FanoutError::SessionClosed);
        if row.failed.is_some() && !kept_waiting(&self.outcome()) && !closed {
            self.failed = row.failed;
        }
        self.took |= row.took;
    }

    /// What the put answers its caller where its groups are all it reaches: one group's failure is
    /// answered where another group took the put as a put on faces is ([`folded`]). A put
    /// whose send lock sends the groups beside the links reads them through its wait
    /// (`SendWait::beside`); one kept for the groups alone (`Session::put_prepared_group`) and an
    /// admission's retry (`Session::retry_on_links`) call this.
    pub(super) fn answer(self) -> Result<usize, FanoutError> {
        folded(self.took, self.outcome())
    }

    /// The failure of the last group that failed, else `Ok(0)`, as a send's answer is read.
    fn outcome(&self) -> Result<usize, FanoutError> {
        self.failed.map_or(Ok(0), Err)
    }
}

/// The wait of a get's leg to a group for the group's room, made between the rounds of the get's
/// issue with nothing held ([`Session::rest_for_group`]).
#[cfg(all(feature = "group", feature = "query", wz_send_waits, not(wz_one_link)))]
#[derive(Clone, Copy)]
pub(super) struct AskWait {
    /// Whether the get may be dropped for want of room, which a build that reads what the peers take
    /// asks of it.
    #[cfg(wz_peer_progress)]
    pub(super) droppable: bool,
    /// The wait of its class, and the window of it with no progress, `u64::MAX` where none is stated.
    pub(super) whole_us: u64,
    pub(super) window_us: u64,
    /// When it began, on the session's clock.
    pub(super) from_us: u64,
    /// The get's own deadline there ([`SendWait::ends_by`]).
    pub(super) until_us: u64,
}

/// How long the peer of an answer made outside every callback may rest where its link states no wait:
/// what `zext/links.h` says. A host whose receive buffer filled tells of room again only once about all
/// of it was read, which one that reads slowly takes longer for than a put may hold its caller.
#[cfg(wz_replies_wait)]
pub(super) const LATE_ANSWER_US: u64 = 5_000_000;

/// How many times in the bound of a peer's rest a wait reads what the peer took: the rest is found
/// begun no later than a part of so many after it did, and each reading is a call of the system.
#[cfg(wz_peer_progress)]
const RESTS_READ: u64 = 8;

/// A send's deadline as its wait for room spends it (`Session::until_room`): spent by the
/// session's clock up to `at_us`, extended by the fragments of the furthest chain kept for the
/// send up to `counted` of them, and its window whole again after a pass in which something of
/// the message left.
#[cfg(all(wz_send_waits, not(wz_one_link)))]
pub(super) struct Spending {
    deadline: PushDeadline,
    at_us: u64,
    counted: usize,
    /// When the wait began, on the session's clock, which a link's own bound counts from.
    #[cfg(any(feature = "link-settings", wz_holds_chains, wz_drop_marks))]
    from_us: u64,
    /// When something of the message last left, on the session's clock, which a link that states
    /// a window of its own counts from.
    #[cfg(feature = "link-times")]
    moved_us: u64,
    /// When the wait next asks its links' peers what they took (`Session::progress_left_us`), on the
    /// session's clock: zero before it asked first.
    #[cfg(wz_peer_progress)]
    asks_at_us: u64,
}

#[cfg(all(wz_send_waits, not(wz_one_link)))]
impl Spending {
    /// The message's deadline (`SendWait::deadline`) from `now_us` on, nothing of it spent.
    const fn new(deadline: PushDeadline, now_us: u64) -> Self {
        Self {
            deadline,
            at_us: now_us,
            counted: 0,
            #[cfg(any(feature = "link-settings", wz_holds_chains, wz_drop_marks))]
            from_us: now_us,
            #[cfg(feature = "link-times")]
            moved_us: now_us,
            #[cfg(wz_peer_progress)]
            asks_at_us: 0,
        }
    }

    /// Spend the session's clock from the last reading to `now_us`.
    fn spend_to(&mut self, now_us: u64) {
        self.deadline.spend(now_us.saturating_sub(self.at_us));
        self.at_us = now_us;
    }

    /// A pass of the send that found no room on some face ended at `now_us`: the clock to it is
    /// spent, the fragments of the furthest chain kept for the send past those counted move the
    /// deadline (`PushDeadline::fragments_out`), and where something of the message left in the
    /// pass the window is whole again (`PushDeadline::progressed`).
    fn after_pass(&mut self, now_us: u64, wait: &SendWait) {
        self.spend_to(now_us);
        let sent = wait.sent.get();
        self.deadline
            .fragments_out(sent.saturating_sub(self.counted));
        self.counted = self.counted.max(sent);
        if wait.take_left() {
            self.deadline.progressed();
            #[cfg(feature = "link-times")]
            {
                self.moved_us = now_us;
            }
        }
    }

    /// How long the send may still wait for room.
    fn left_us(&self) -> u64 {
        self.deadline.left_us()
    }

    /// How long the send may still wait on a link whose lease leaves its KeepAlive
    /// `lease_left_us` and that states `own_us` for its whole wait and `window_us` for its window
    /// with no progress, either `None` for the session's. The lease bounds the whole wait, what the
    /// fragments of a droppable message add to it and what the link states with it.
    #[cfg(feature = "link-settings")]
    fn left_on(
        &self,
        lease_left_us: u64,
        #[cfg(feature = "link-times")] own_us: Option<u64>,
        #[cfg(feature = "link-times")] window_us: Option<u64>,
    ) -> u64 {
        let waited_us = self.at_us.saturating_sub(self.from_us);
        #[cfg(feature = "link-times")]
        let left_us = self.deadline.left_on_link(
            own_us.map(|own_us| (own_us, waited_us)),
            window_us.map(|window_us| (window_us, self.at_us.saturating_sub(self.moved_us))),
        );
        #[cfg(not(feature = "link-times"))]
        let left_us = self.left_us();
        left_us.min(lease_left_us.saturating_sub(waited_us))
    }
}

/// Count a message dropped on the face at place `at` before its link was asked for room, on that
/// link, a group's or a face's: whether the place holds one.
#[cfg(all(
    feature = "link-facts",
    any(wz_behind_waiters, wz_face_writes, feature = "group")
))]
pub(super) fn count_dropped_in<L, C, Abi>(core: &super::EngineState<L, C, Abi>, at: usize) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    #[cfg(feature = "group")]
    if let Some(group) = super::group_at(&core.faces, at) {
        return group.count_dropped();
    }
    core.faces
        .face(at)
        .and_then(|face| face.link.placed())
        .is_some_and(wz_runtime_coop::faces::LinkCounts::count_lost)
}

/// Count lost a put the group at place `at` did not carry: on the link of the join that stands
/// there, else among what the session's links that went had lost.
#[cfg(all(feature = "link-facts", feature = "group"))]
#[cold]
#[inline(never)]
pub(super) fn count_missed_in<L, C, Abi>(core: &super::EngineState<L, C, Abi>, at: usize)
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    if !count_dropped_in(core, at) {
        core.engine.transport.links.retire_lost(1);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Send by `pass` until its links had room or its wait is spent: each pass asks every link
    /// for room once, with no wait (`RoomAsk::Tries`), and puts the place of each face that had
    /// none in the set it is handed, numbered at `mark`; it is handed too what the passes before
    /// it found ([`Again`], `None` on the first). A pass that found room on every face ends the send. One
    /// that did not waits with nothing of the session or of any face held, on the session's clock,
    /// as a wait under a face's place or the session's lock would hold up the read that steps
    /// the link, which takes them to answer its peer, and two peers so held would wait on each
    /// other. The wait is the message's own deadline (`wait`), counted from the first pass that
    /// found no room and moved after each pass by what of the message left in it, which extends a
    /// droppable one's and gives a blocking one's no-progress window back (`Spending`);
    /// once it is spent the last pass asks again with the wait spent (`RoomAsk::Spent`),
    /// whose want of room is a blocking message's expiry, which the session's
    /// `tx-expiry-keeps-session` policy settles, and a droppable message's drop, its chain cut
    /// there. What the last pass came to.
    ///
    /// The time a link is still told the declarations of its coming up, before whose end it begins
    /// no chain (`Self::hold_chains_of`), is no wait for its room and none of the message's: the
    /// deadline counts from when that end left, or from when the link took no more of them
    /// (`Self::tells_on`).
    ///
    /// A sender that waits for no room (`Self::waits_for_no_room`) has a pass that found no room
    /// end the send as `to_reader` answers it, handed what its caller is told, the session kept
    /// whatever its expiry policy; a droppable message is dropped there, and where the queue profile
    /// tells no drop it is counted there and ends as its last pass came to.
    ///
    /// Where other threads send, the send waits in the line of each face it waits on
    /// (`LinkRooms::waiting`) from its first wait until its wait is spent, and sleeps between its passes
    /// until something it waits for moves (`Self::sleep_for_room`). A pass passes over a face a wait ahead of
    /// the send's own stands on (`Self::passes_over`), as one with no room: the room a waiting
    /// send is owed is not taken by one that came after it. A send passed over on every face it
    /// waits on sleeps until the line moves, as the generation ahead of it leaves by its own
    /// sends or expiries, or the answers its face's link is owed left, which it writes itself where no other thread reads
    /// (`Self::unread_debts`). Once its wait is spent the send is counted out of every line at once
    /// (`WaitingOnSet::leave_every_line`) and its last pass asks each face as a send in no line:
    /// its expiry is settled at its deadline whether or not the line ahead of it moved.
    ///
    /// A pass that turns the wait into one to the end (`SendWait::go_to_the_end`), as the one a set
    /// of nodes is sent on does, is not the send's last though the wait was spent: the passes after
    /// it go on for what is left of the message, the wait counted anew.
    ///
    /// `first` is the send's first pass, made by its caller with no wait (`again` `None`): what
    /// it came to and the faces it found no room on, which the passes here go on from. The caller
    /// makes it so a send its links took at once runs no pass behind a callback. `pass` is the
    /// same pass, handed thin so the later passes are one body in the image. A caller whose first
    /// pass is on the path of every put hands a closure that calls its pass instead, so the first
    /// call inlines the pass rather than calling the body the callback made of it.
    #[cfg(all(wz_send_waits, not(wz_one_link)))]
    pub(super) fn until_room<O>(
        &self,
        mark: u64,
        wait: &SendWait,
        first: (O, DroppedOn),
        mut pass: EachPass<'_, O>,
        to_reader: impl FnOnce(O, wz_capi_port::FanoutError) -> O,
    ) -> O {
        let (mut out, no_room) = first;
        if no_room.is_empty() {
            return out;
        }
        #[cfg(test)]
        self.takes.room_waits.fetch_add(1, Ordering::Relaxed);
        // An answer waits for the one link its query came by.
        #[cfg(wz_replies_in_line)]
        let answer_at = no_room.next_from(0).filter(|_| wait.answer);
        #[cfg(all(feature = "group", wz_behind_waiters))]
        let waited = no_room;
        let ended = self.passes_until_room(
            mark,
            wait,
            no_room,
            LaterPass::new(&mut |spent, again, no_room| {
                out = pass.call(spent, Some(again), no_room);
            }),
        );
        #[cfg(all(feature = "group", wz_behind_waiters))]
        if self.joins_groups {
            self.leave_room_to_the_read(&waited, wait.turn());
        }
        match ended {
            PassesEnded::Done => {
                #[cfg(wz_replies_in_line)]
                if let Some(at) = answer_at {
                    self.wake_owed_after(at);
                }
                out
            }
            PassesEnded::ToReader(why) => to_reader(out, why),
        }
    }

    /// The passes of [`Self::until_room`] after its first, which found no room on `no_room`, each
    /// handed to `pass`: how they ended. One body for every send that waits for its links' room.
    #[cfg(all(wz_send_waits, not(wz_one_link)))]
    #[inline(never)]
    fn passes_until_room(
        &self,
        mark: u64,
        wait: &SendWait,
        mut no_room: DroppedOn,
        mut pass: LaterPass<'_>,
    ) -> PassesEnded {
        #[cfg(wz_legs_come_back)]
        wait.began().comes_back.set(true);
        #[cfg(all(test, feature = "std"))]
        if let Some(found_none) = self.takes.found_no_room.take() {
            found_none();
        }
        // The faces that hold the send back behind what their peers are told first are written it and
        // asked again, before a sender that waits for no room is refused: where another thread wrote
        // it since the pass found it owed, none is left to write, and the link has the room the send
        // was held back from.
        #[cfg(wz_holds_sends)]
        if self.tell_first(wait, &no_room)
            || (self.waits_for_no_room_rarely() && self.tells_first(wait))
        {
            let again = Again::outside_the_lines(no_room, false);
            no_room = self.pass_over(mark, wait, (false, false), &again, &mut pass);
            if no_room.is_empty() {
                return PassesEnded::Done;
            }
        }
        // One that restates waits for no link and is dropped on none: each that had no room is owed it,
        // and the wait is for the groups alone. A chain begun goes on, as nothing else ends it.
        #[cfg(wz_beats_wait)]
        if wait.restates() && wait.sent.get() == 0 {
            no_room = self.beat_fell_short(&no_room);
            if no_room.is_empty() {
                return PassesEnded::Done;
            }
        }
        if !wait.is_past_store() && self.waits_for_no_room_rarely() {
            #[cfg(feature = "push")]
            if wait.drops_past_its_wait() {
                // One that comes back is dropped nowhere (`Self::count_unsent_drop`).
                if self.comes_back() {
                    if self.held_drop.tells() {
                        #[cfg(feature = "call-cause")]
                        self.note_no_room(&no_room, wz_capi_port::FanoutError::HeldConduit);
                        return PassesEnded::ToReader(wz_capi_port::FanoutError::HeldConduit);
                    }
                    return PassesEnded::Done;
                }
                // The program may make the put again, so no pass cuts what a link keeps of its
                // chain, and each link that had no room counts this one here. Told as dropped only
                // where no link took it: one made again would reach the others twice.
                if wait.droppable() && self.program_drives() {
                    #[cfg(feature = "link-facts")]
                    self.count_refused(wait, &no_room);
                    #[cfg(not(wz_dial_alone))]
                    if wait.took.get() {
                        self.count_unsent_drop();
                        return PassesEnded::Done;
                    }
                    #[cfg(feature = "call-cause")]
                    self.note_no_room(&no_room, wz_capi_port::FanoutError::HeldConduit);
                    return PassesEnded::ToReader(wz_capi_port::FanoutError::HeldConduit);
                }
                // Its drop is the pass of a spent wait, as a sender's that waited is: each link
                // that has no room counts it lost.
                let again = Again::outside_the_lines(no_room, true);
                let left = self.pass_over(mark, wait, (true, true), &again, &mut pass);
                self.set_refused(wait, &left);
                return PassesEnded::Done;
            }
            #[cfg(all(feature = "push", feature = "replay-cache"))]
            if self.comes_back() {
                #[cfg(not(wz_dial_alone))]
                self.answered.lacks(&no_room, wait.took.get());
                #[cfg(wz_dial_alone)]
                self.answered.lacks_dial();
            }
            #[cfg(feature = "link-facts")]
            self.count_refused(wait, &no_room);
            #[cfg(all(feature = "push", feature = "call-cause"))]
            self.note_no_room(&no_room, wz_capi_port::FanoutError::NoRoom);
            return PassesEnded::ToReader(wz_capi_port::FanoutError::NoRoom);
        }
        // No other thread makes an answer go on while this one waits, so a chain kept of one would hold
        // the send up for its whole wait: it gives way. Those a reply past the store meets gave way
        // before it (`Self::reply_lacks_room`), its own kept.
        #[cfg(all(wz_owes_answers, not(wz_behind_waiters)))]
        if !wait.is_past_store() {
            self.answers_give_way(&no_room);
        }
        #[cfg(all(test, feature = "std", feature = "listen", feature = "push"))]
        let _counted = SlotWaiting::begin(&self.takes);
        let mut waiting = self.rooms.waiting();
        #[cfg(wz_replies_in_line)]
        waiting.of_an_answer(wait.answer);
        let mut spending: Option<Spending> = None;
        loop {
            #[cfg(wz_holds_chains)]
            let untold = self.untold_of(&no_room);
            #[cfg(all(wz_holds_chains, wz_behind_waiters))]
            waiting.stand_but(&no_room, &untold);
            #[cfg(all(wz_behind_waiters, not(wz_holds_chains)))]
            waiting.stand(&no_room);
            #[cfg(not(wz_behind_waiters))]
            let behind = waiting.stand(&no_room);
            #[cfg(not(wz_behind_waiters))]
            let mut owing = Owing::default();
            // The links whose own wait is spent before another's, for a pass of their own.
            #[cfg(wz_links_end_apart)]
            let mut ended = Again::outside_the_lines(DroppedOn::none(mark), true);
            let Some(left_us) = self.spend_at_links(
                wait,
                &mut spending,
                false,
                #[cfg(not(wz_behind_waiters))]
                Some(&mut owing),
                #[cfg(wz_holds_chains)]
                &untold,
                #[cfg(wz_links_end_apart)]
                (&mut no_room, &mut ended.faces),
            ) else {
                #[cfg(wz_waits_find_lost)]
                self.lost_in_wait(wait, None);
                return PassesEnded::Done;
            };
            #[cfg(wz_request_waits)]
            let left_us = left_us.min(self.own_left_us(wait));
            // No bound of the message's is the lease of a peer it does not wait on.
            #[cfg(wz_keeps_between)]
            let left_us = self.keep_in_wait(left_us);
            #[cfg(wz_behind_waiters)]
            let looks = self.sleep_for_room(
                &mut waiting,
                wait,
                &no_room,
                #[cfg(wz_holds_chains)]
                &untold,
                left_us,
            );
            #[cfg(not(wz_behind_waiters))]
            {
                #[cfg(all(wz_reads_on, wz_waits_beside))]
                let mut held = HeldLinks::none(self);
                #[cfg(wz_holds_reads)]
                let mut beside = HeldReads::none(self);
                #[cfg(wz_reads_on)]
                let left_us = match wait.reads_on() {
                    Some(at) => {
                        // Where no link owes, nothing names the room it waits for.
                        let looks = owing.is_empty();
                        let left_us = self.read_on_by(
                            at,
                            &mut owing,
                            #[cfg(wz_waits_beside)]
                            &mut held,
                            #[cfg(wz_holds_reads)]
                            &mut beside,
                            left_us,
                        );
                        if looks {
                            left_us.min(wz_runtime_coop::session_drive::LOOK_US)
                        } else {
                            left_us
                        }
                    }
                    None => left_us,
                };
                #[cfg(wz_holds_chains)]
                let waits_end = !untold.is_empty() && {
                    self.rest_a_look(left_us);
                    true
                };
                #[cfg(not(wz_holds_chains))]
                let waits_end = false;
                if !behind && !waits_end && left_us > 0 {
                    self.look_for_room(&no_room, owing, left_us);
                }
            }
            let Some(left_us) = self.spend_at_links(
                wait,
                &mut spending,
                true,
                #[cfg(not(wz_behind_waiters))]
                None,
                #[cfg(wz_holds_chains)]
                &untold,
                #[cfg(wz_links_end_apart)]
                (&mut no_room, &mut ended.faces),
            ) else {
                #[cfg(wz_waits_find_lost)]
                self.lost_in_wait(wait, None);
                return PassesEnded::Done;
            };
            let spent = left_us == 0;
            // A link whose own wait is spent before the others' is settled by a pass of its own,
            // as the last pass settles every link, and the send goes on waiting on the rest.
            #[cfg(wz_links_end_apart)]
            let apart = !ended.faces.is_empty() && !no_room.is_empty() && !wait.ends_whole();
            #[cfg(not(wz_links_end_apart))]
            let apart = false;
            // The message's own time ended first: no link's wait did, so none is asked as one whose
            // wait is spent.
            #[cfg(wz_request_waits)]
            let over = !spent && !apart && self.own_left_us(wait) == 0;
            #[cfg(not(wz_request_waits))]
            let over = false;
            #[cfg(wz_request_waits)]
            if over {
                wait.ends_by(0);
            }
            #[cfg(wz_behind_waiters)]
            if !(looks || spent || over || apart) {
                continue;
            }
            // A send whose wait is spent is owed no room any more, and holds no send behind it.
            if (spent || over) && !apart {
                waiting.leave_every_line();
            }
            let again = waiting.again();
            #[cfg(wz_links_end_apart)]
            let again = if apart { Some(&ended) } else { again };
            let Some(again) = again else {
                return PassesEnded::Done;
            };
            #[cfg(wz_holds_sends)]
            self.tell_first(wait, &no_room);
            #[cfg(wz_holds_chains)]
            self.tell_untold(&untold, wait.turn());
            let found = self.pass_over(
                mark,
                wait,
                (spent, spent || apart || over),
                again,
                &mut pass,
            );
            if apart {
                continue;
            }
            no_room = found;
            if no_room.is_empty() {
                return PassesEnded::Done;
            }
            if over {
                #[cfg(feature = "link-facts")]
                self.count_refused(wait, &no_room);
                return PassesEnded::Done;
            }
            if spent && !wait.turned_to_the_end() {
                self.set_refused(wait, &no_room);
                return PassesEnded::Done;
            }
        }
    }

    /// How long the message of `wait` may wait by its own time ([`SendWait::ends_by`]), `u64::MAX` for one
    /// that has none, whose clock is not read.
    #[cfg(wz_request_waits)]
    fn own_left_us(&self, wait: &SendWait) -> u64 {
        match wait.until_us.get() {
            u64::MAX => u64::MAX,
            until_us => until_us.saturating_sub(self.due.now_us()),
        }
    }

    /// What the passes of a put's `wait` were refused for want of room on `refused`, no pass of it to
    /// come and no send of those links having counted it: lost on each (`Self::lost_on`). Of what the
    /// session asks its issue says so (`SendWait::of_an_ask`), and of a message whose links' own sends
    /// say what became of it, they (`SendWait::says_no_leg`). A group counts its own.
    #[cfg(all(feature = "link-facts", wz_send_waits, not(wz_one_link)))]
    #[cold]
    #[inline(never)]
    fn count_refused(&self, wait: &SendWait, refused: &DroppedOn) {
        #[cfg(wz_waits_find_lost)]
        let put = wait.says == LegsSaid::OfAPut;
        #[cfg(not(wz_waits_find_lost))]
        let put = cfg!(feature = "push");
        if put {
            self.lost_on(wait, refused);
        }
    }

    /// Count the message of `wait`, which each link of `refused` refused for want of room and which
    /// comes to none of them again, lost once on each, unless its sender keeps it
    /// (`Self::keeps_refused`): now, or once the message is over where it goes on past this wait
    /// (`Self::judged_at_its_end`), as a link it goes to yet may take it.
    #[cfg(wz_counts_refused)]
    #[cold]
    #[inline(never)]
    pub(super) fn lost_on(&self, wait: &SendWait, refused: &DroppedOn) {
        #[cfg(wz_judges_later)]
        let noted = wait.refused.with(|judged| {
            let mut kept = judged.get();
            let mut from = 0;
            while let Some(at) = refused.next_from(from) {
                from = at.saturating_add(1);
                kept.insert(at);
            }
            judged.set(kept);
        });
        #[cfg(wz_judges_later)]
        if noted.is_some() {
            return;
        }
        if !self.keeps_refused(wait.settles_refused()) {
            self.count_refused_on(wait, refused);
        }
    }

    /// Count one message lost on each link of `refused`, which its sender does not keep.
    #[cfg(wz_counts_refused)]
    pub(super) fn count_refused_on(&self, wait: &SendWait, refused: &DroppedOn) {
        if refused.is_empty() {
            return;
        }
        let Some(core) = self.live_to_count(wait.turn(), refused.len()) else {
            return;
        };
        let mut from = 0;
        while let Some(at) = refused.next_from(from) {
            from = at.saturating_add(1);
            self.of_waited_link(&core.0, at, |link| link.count_refused_lost(1));
        }
    }

    /// Whether a message the calling thread is refused for want of room is lost on no link: it
    /// comes back with it (`Self::comes_back`), or it is its caller's still, which the call refuses
    /// it. One `settled` (`SendWait::settles_refused`), as it may be dropped or was taken elsewhere, is
    /// lost where it is refused. The one rule of a put and of a get, whoever drives the session.
    #[cfg(any(wz_counts_refused, all(feature = "link-facts", wz_room_asks)))]
    pub(super) fn keeps_refused(&self, settled: bool) -> bool {
        self.comes_back() || !settled
    }

    /// Count the request of a get lost once on each link of `full`, which had no room for it to the
    /// end of its issue and did not count it, by the rule of a put (`Self::keeps_refused`):
    /// `settled` where the get may be dropped, or its caller is not refused it.
    #[cfg(all(wz_counts_refused, wz_request_waits))]
    #[cold]
    #[inline(never)]
    pub(super) fn count_full_legs(
        &self,
        core: &EngineState<L, C, Abi>,
        full: &registry::LinkLegs,
        settled: bool,
    ) {
        if self.keeps_refused(settled) {
            return;
        }
        let mut from = 0;
        while let Some(at) = full.next_from(from) {
            from = at.saturating_add(1);
            self.of_waited_link(core, at, |link| link.count_refused_lost(1));
        }
    }

    /// `send`, the sends of the put of `wait`, which goes to more faces than one wait's passes ask:
    /// what each of those waits' links refused is judged once here, when all of them are over, by
    /// what the message came to on every link.
    #[cfg(all(
        feature = "push",
        any(
            feature = "router",
            all(feature = "gossip", any(wz_face_places, wz_send_lock))
        )
    ))]
    #[inline(always)]
    pub(super) fn judged_at_its_end<T>(&self, wait: &SendWait, send: impl FnOnce() -> T) -> T {
        // One made inside another's sends is judged with them.
        #[cfg(wz_judges_later)]
        if !wait.refused.is_lent() {
            let refused = core::cell::Cell::new(DroppedOn::none(0));
            let sent = wait.refused.lend(&refused, send);
            self.lost_on(wait, &refused.get());
            return sent;
        }
        #[cfg(not(wz_judges_later))]
        let _ = wait;
        send()
    }

    /// [`Self::count_refused`] of a message for every face of its set or for none, given up with
    /// no room on `no_room` before any face was sent it: its passes ask for promises, which count
    /// nothing, where the last pass of any other message is its send, which its link counts.
    #[cfg(all(wz_send_waits, not(wz_one_link)))]
    #[inline(always)]
    fn set_refused(&self, wait: &SendWait, no_room: &DroppedOn) {
        #[cfg(all(feature = "link-facts", feature = "publish-targets", wz_promises))]
        if wait.whole.get() && !wait.to_end.get() {
            self.count_refused(wait, no_room);
        }
        #[cfg(not(all(feature = "link-facts", feature = "publish-targets", wz_promises)))]
        let _ = (wait, no_room);
    }

    /// One pass of [`Self::passes_until_room`], made to the faces of `again` alone and handed
    /// `spent`: the faces it found no room on again. `last` where the wait on those faces is spent,
    /// so that the pass settles each of them.
    #[cfg(all(wz_send_waits, not(wz_one_link)))]
    #[inline(always)]
    fn pass_over(
        &self,
        mark: u64,
        wait: &SendWait,
        (spent, last): (bool, bool),
        again: &Again,
        pass: &mut LaterPass<'_>,
    ) -> DroppedOn {
        #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
        wait.offered(again.faces.len());
        #[cfg(not(all(wz_waits_find_lost, not(wz_dial_alone))))]
        let _ = (wait, last);
        let mut found = DroppedOn::none(mark);
        pass.call(spent, again, &mut found);
        #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
        self.legs_left(wait, last, &again.faces, &found);
        found
    }

    /// The one reading of the legs a send waited to make, after each pass it made to them alone
    /// and which found `no_room` with no room again: a leg its link neither took nor refused was
    /// waited for on a link that is gone, whatever ended it (`Self::lost_in_wait`). The `last` pass
    /// of a message that is dropped past its wait is its drop, which its profile tells or does not,
    /// on a link that stands or not.
    #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
    pub(super) fn legs_left(
        &self,
        wait: &SendWait,
        last: bool,
        asked: &DroppedOn,
        no_room: &DroppedOn,
    ) {
        #[cfg(feature = "link-facts")]
        {
            let unmet = wait.unmet.get().saturating_sub(no_room.len());
            if unmet != 0 {
                self.count_lost_waiting(wait, unmet, asked);
            }
        }
        if wait.left_by(no_room) && !(last && wait.ends_in_a_drop()) {
            self.lost_in_wait(wait, Some((asked, no_room)));
        }
    }

    /// Rest a look, `left_us` at most, for the end of a link's declarations, which leaves at the
    /// time of its turn, or for the puts laid for its place, neither of which a wait for the link's room
    /// or input names.
    #[cfg(any(all(wz_holds_chains, not(wz_behind_waiters)), wz_put_rings))]
    pub(super) fn rest_a_look(&self, left_us: u64) {
        #[cfg(wz_behind_waiters)]
        self.rooms.sleep_a_look(left_us);
        #[cfg(not(wz_behind_waiters))]
        super::wait_owed(self.rooms.waits(), None, left_us);
    }

    /// Write each of `faces`, where a send found no room, what its peer is told first
    /// (`Replays::sends_first_at`), its list behind the older faces' (`Self::tell_older_lists`):
    /// whether any was owed some. A send held behind that alone finds its room once it is written, so
    /// it writes it as an operation that stands behind the declarations writes those, and waits for
    /// no turn of the reader: it may be the reader's own.
    #[cfg(all(wz_holds_sends, wz_send_waits, not(wz_one_link)))]
    #[inline(never)]
    fn tell_first(&self, wait: &SendWait, faces: &DroppedOn) -> bool {
        let turn = wait.turn();
        let (mut owed, mut from) = (false, 0);
        while let Some(at) = faces.next_from(from) {
            from = at.saturating_add(1);
            #[cfg(wz_group_tokens_first)]
            if self.tell_group_first(at, turn) {
                owed = true;
                continue;
            }
            if !self
                .live_by(turn)
                .is_ok_and(|mut live| live.0.ask_first(at))
            {
                continue;
            }
            #[cfg(feature = "gossip")]
            if !owed && !self.tell_older_lists(None, turn) {
                return true;
            }
            owed = true;
            // A place the program keeps across its own calls (`transmit-hold`) is tried, and one
            // another send holds is left to that send by a message whose waits are bounded.
            #[cfg(all(wz_tokens_first, wz_plans))]
            {
                #[cfg(wz_transmit_hold)]
                let wait = self
                    .transmit_holder
                    .load(core::sync::atomic::Ordering::Acquire)
                    == 0;
                #[cfg(not(wz_transmit_hold))]
                let wait = true;
                let _ = self.write_told_of(at, wait && !turn.is_bounded(), None, None, turn);
            }
            #[cfg(all(wz_tokens_first, not(wz_plans)))]
            self.write_told_at(at);
        }
        owed
    }

    /// Whether the session tells a peer anything its sends stand behind
    /// (`Replays::sends_first_at`): one that gossips, or holds a token.
    #[cfg(all(wz_holds_sends, wz_send_waits, not(wz_one_link)))]
    fn tells_first(&self, wait: &SendWait) -> bool {
        self.live_by(wait.turn()).is_ok_and(|live| {
            #[cfg(feature = "gossip")]
            if live.0.engine.gossip.is_some() {
                return true;
            }
            !super::tables(&live.0.app).tokens().is_empty()
        })
    }

    /// Whether a link of `untold` (`Self::untold_of`), read before the wait at hand, was told its
    /// declarations on in it: it was told the end, it takes them at their pace, or it took one since
    /// `from_us`. What a send waits for there is that end, and no room.
    #[cfg(wz_holds_chains)]
    fn tells_on(
        &self,
        core: &super::EngineState<L, C, Abi>,
        untold: &DroppedOn,
        from_us: Option<u64>,
    ) -> bool {
        let (mut tells, mut from) = (false, 0);
        while let Some(at) = untold.next_from(from) {
            from = at.saturating_add(1);
            let told = core
                .stalled_since_ms(at)
                .is_none_or(|told_ms| from_us.is_some_and(|from_us| told_ms >= from_us / 1_000));
            #[cfg(wz_peer_progress)]
            if told {
                self.rests_anew(at);
            }
            tells |= told;
        }
        tells
    }

    /// A link the message of `wait` waited on is gone, or the session with it: the message is one
    /// that link failed, where the session answers such a write (`Session::answers_unsent`),
    /// whether or not another link took it (`SendWait::answer`). `legs` are the places it was
    /// waited for on and those of them found with no room again, `None` where the session ended.
    #[cfg(wz_waits_find_lost)]
    #[cold]
    pub(super) fn lost_in_wait(&self, wait: &SendWait, legs: Option<(&DroppedOn, &DroppedOn)>) {
        let fails = self.answers_unsent();
        #[cfg(all(feature = "push", feature = "call-cause"))]
        if fails {
            match legs {
                _ if wait.is_of_a_set() => {}
                Some((asked, no_room)) => self.note_went(wait, asked, no_room),
                None => self.note_last_end(),
            }
        }
        #[cfg(not(all(feature = "push", feature = "call-cause")))]
        let _ = legs;
        wait.lost.set(Some(fails));
    }

    /// Note the links that went of the faces `of` the message of `wait` is made to, or to none, where
    /// its wait found one lost: each that says so, one unknown where none does, or the end of the
    /// session where that is what went. The sends noted some of them as they failed
    /// (`SendWait::told_lost`): those are counted already, whichever they were.
    #[cfg(all(
        feature = "publish-targets",
        feature = "call-cause",
        wz_promises,
        wz_waits_find_lost
    ))]
    #[cold]
    #[inline(never)]
    pub(super) fn note_lost_of(&self, wait: &SendWait, of: &DroppedOn) {
        let mut told = wait.told_lost();
        let mut unsaid = told == 0;
        if matches!(self.live_by(wait.turn()), Err(NoTake::Closed)) {
            if unsaid {
                self.note_last_end();
            }
            return;
        }
        let mut from = 0;
        while let Some(at) = of.next_from(from) {
            from = at.saturating_add(1);
            let Some(cause) = self.lost_at(at, wait.turn()) else {
                continue;
            };
            if told == 0 {
                self.note_link_at(at, cause);
                unsaid = false;
            } else {
                told = told.saturating_sub(1);
            }
        }
        if unsaid {
            let unknown = cause_of_unsent(FanoutError::LinkLost);
            wz_session_core::write_failure::on_link(None, unknown);
        }
    }

    /// Note the links that went of those at the places `asked` a message of the calling thread's
    /// waited on, one at least: the one place not of `no_room`, or each such place whose link is
    /// gone, or says that it takes no more, where others of them took the message or refused it; and
    /// one unknown where none does. The sends of the pass noted some of them as they failed
    /// (`SendWait::told_lost`): those
    /// are counted already, whichever they were.
    #[cfg(all(feature = "push", feature = "call-cause", wz_waits_find_lost))]
    #[cold]
    #[inline(never)]
    fn note_went(&self, wait: &SendWait, asked: &DroppedOn, no_room: &DroppedOn) {
        let mut told = wait.told_lost();
        let next = |mut from: usize| loop {
            let at = asked.next_from(from)?;
            from = at.saturating_add(1);
            if !no_room.contains(at) {
                return Some((at, from));
            }
        };
        let Some((mut at, mut from)) = next(0) else {
            return;
        };
        let alone = next(from).is_none();
        let mut unsaid = told == 0;
        let unknown = cause_of_unsent(FanoutError::LinkLost);
        loop {
            #[cfg(not(wz_dial_alone))]
            let went = alone || self.link_went(at, asked);
            #[cfg(wz_dial_alone)]
            let went = alone;
            let lost = self.lost_at(at, wait.turn());
            if went || lost.is_some() {
                if told == 0 {
                    self.note_link_at(at, lost.unwrap_or(unknown));
                    unsaid = false;
                } else {
                    told = told.saturating_sub(1);
                }
            }
            match next(from) {
                Some(then) => (at, from) = then,
                None => break,
            }
        }
        if unsaid {
            wz_session_core::write_failure::on_link(None, unknown);
        }
    }

    /// The links of `no_room` have no room for a message of the calling thread's, which waits for
    /// none and comes to `failed`.
    #[cfg(all(
        feature = "push",
        feature = "call-cause",
        wz_send_waits,
        not(wz_one_link)
    ))]
    #[cold]
    fn note_no_room(&self, no_room: &DroppedOn, failed: FanoutError) {
        let mut from = 0;
        while let Some(at) = no_room.next_from(from) {
            from = at.saturating_add(1);
            self.note_unsent_at(at, failed);
        }
    }

    /// Count lost the `legs` of a message that waited for the room of links let go of before they
    /// were asked again, each once and whatever the message's caller is told: a link that is asked
    /// counts what it does not send. `asked` are the faces the message waited on: the loss is one
    /// of the lives a face's dial ended, where its face stands with no link, and of the session's
    /// totals.
    #[cfg(all(feature = "link-facts", wz_waits_find_lost))]
    #[cold]
    #[inline(never)]
    pub(super) fn count_lost_waiting(&self, wait: &SendWait, legs: usize, asked: &DroppedOn) {
        let Some(mut core) = self.live_to_count(wait.turn(), legs) else {
            return;
        };
        let core = &mut core.0;
        let lost = u64::try_from(legs).unwrap_or(u64::MAX);
        core.engine.transport.links.retire_lost(lost);
        let (mut left, mut from) = (legs, 0);
        while let Some(at) = asked.next_from(from).filter(|_| left != 0) {
            from = at.saturating_add(1);
            let face = core.engine.transport.links.face_mut(&mut core.faces, at);
            if let Some(face) = face.filter(|face| face.facts.standing().is_none()) {
                face.lost = face.lost.saturating_add(1);
                left = left.saturating_sub(1);
            }
        }
    }

    /// One hold of the session of a send that waits for room: its links asked what they owe for
    /// the wait to come (`owing`), or, the wait made (`None`), made to write it, and the wait
    /// spent up to the session's clock then (`Spending::after_pass`; `spending` is made by the
    /// first hold, at that clock). How long the send may still wait, or `None` once the session
    /// is closed. Under `link-settings` each of the faces waited on, the first of `faces`, is
    /// waited on within what its link's lease leaves its KeepAlive, for the wait its statement
    /// names (`LinkSettings::send_ms`) or else for the message's; a message that may be dropped is
    /// waited on there no longer than the peer may rest (`Self::rests_left_us`); and the send for
    /// the least left of them: the wait made, a face it is spent on goes to the second. A wait in
    /// which a link of `untold` was told its declarations on spends nothing (`Self::tells_on`): the
    /// deadline is whole again after it, but for a message dropped past its wait
    /// (`SendWait::waits_out_declarations`).
    // Out of line: a wait takes the session before it and after it.
    #[cfg(all(wz_send_waits, not(wz_one_link)))]
    #[inline(never)]
    fn spend_at_links(
        &self,
        wait: &SendWait,
        spending: &mut Option<Spending>,
        waited_out: bool,
        #[cfg(not(wz_behind_waiters))] owing: Option<&mut Owing>,
        #[cfg(wz_holds_chains)] untold: &DroppedOn,
        #[cfg(wz_links_end_apart)] faces: (&mut DroppedOn, &mut DroppedOn),
    ) -> Option<u64> {
        let core = match self.live_by(wait.turn()) {
            Ok(core) => core,
            Err(NoTake::Closed) => return None,
            // The message's wait is over, for the links' room as for the session.
            #[cfg(wz_session_turns)]
            Err(NoTake::Held) => return Some(0),
        };
        #[cfg(not(any(wz_behind_waiters, wz_runtime_link_owes)))]
        let _ = owing;
        #[cfg(wz_runtime_link_owes)]
        let links = &core.0.engine.transport.links;
        // A link whose stack failed the write writes nothing more, and the next pass's send on it
        // answers the failure.
        #[cfg(all(wz_runtime_link_owes, wz_behind_waiters))]
        if waited_out {
            let _ = links.write_owed_now(&core.0.faces);
        }
        #[cfg(all(wz_runtime_link_owes, not(wz_behind_waiters)))]
        match owing {
            // The wait is the only reader of the links it waits on, and what it read is told their
            // rows beside the seat. The next pass answers a link whose peer left, with no wait
            // before it.
            Some(owing) => {
                // Where threads call the session a link is read under its face's read slot, and the
                // wait looks at it again in a while (`Self::read_on`).
                #[cfg(all(wz_reads_on, not(feature = "threads")))]
                let reads = wait
                    .reads_on()
                    .map(|at| super::direct::WaitReads { engine: self, at });
                #[cfg(all(wz_reads_on, not(feature = "threads")))]
                let reads_on = reads
                    .as_ref()
                    .map(|reads| reads as &dyn wz_runtime_coop::faces::ReadsOn);
                #[cfg(not(all(wz_reads_on, not(feature = "threads"))))]
                let reads_on = None;
                let waits = links.owing_waits(&core.0.faces, reads_on);
                #[cfg(any(feature = "listen", feature = "group"))]
                self.look_moved();
                match waits {
                    Some(waits) => *owing = waits,
                    None => return Some(0),
                }
            }
            None => {
                let _ = links.write_owed_now(&core.0.faces);
            }
        }
        let now_us = core.0.now_us();
        let config = &core.0.engine.config;
        if wait.turned_to_the_end() {
            wait.begins_anew(spending);
        }
        #[cfg(wz_holds_chains)]
        if wait.waits_out_declarations()
            && self.tells_on(
                &core.0,
                untold,
                spending.as_ref().map(|spent| spent.from_us),
            )
        {
            wait.begins_anew(spending);
        }
        // A lowlatency transport has no block-first
        // (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `pub(super) fn send(`): its links
        // keep none.
        #[cfg(all(feature = "push", feature = "transport-lowlatency", wz_link_pipeline))]
        if config.transport_mode == Some(crate::engine::TransportMode::LowLatency) {
            wait.goes_first(false);
        }
        #[cfg(wz_drop_marks)]
        let begins = spending.is_none();
        let spending = spending.get_or_insert_with(|| {
            let from_us = wait.start_us(now_us);
            Spending::new(
                wait.deadline(
                    &config.tx_queue,
                    || {
                        #[cfg(feature = "link-settings")]
                        {
                            self.longest_lease_ms(&core.0, faces.0)
                        }
                        #[cfg(not(feature = "link-settings"))]
                        config.lease_ms
                    },
                    #[cfg(not(feature = "link-settings"))]
                    || Self::session_lease_left_us(&core.0),
                ),
                from_us,
            )
        });
        spending.after_pass(now_us, wait);
        // A set that names every face names no place to read a peer's rest at.
        #[cfg(wz_peer_progress)]
        if wait.waits_for_progress() && !faces.0.is_every() {
            let queue = &config.tx_queue;
            let close_us = queue.wait_before_close_us;
            #[cfg(wz_replies_wait)]
            let close_us = if wait.late_answer {
                LATE_ANSWER_US
            } else {
                close_us
            };
            let bounds = (close_us, queue.no_progress_us);
            // What a peer acknowledged is read under its link's send place, which is taken before the
            // session's lock.
            drop(core);
            let (waited, ended) = faces;
            let begins = spending.asks_at_us == 0;
            let asks = now_us >= spending.asks_at_us;
            let (mut least_us, mut next_us, mut from) = (u64::MAX, u64::MAX, 0);
            while let Some(at) = waited.next_from(from) {
                from = at.saturating_add(1);
                let limit_us = self.rest_bound_us(at, bounds);
                next_us = next_us.min(limit_us / RESTS_READ);
                let left_us = self
                    .progress_left_us(at, limit_us, now_us, (asks, begins))
                    .unwrap_or(limit_us);
                #[cfg(all(wz_behind_waiters, wz_replies_wait))]
                if left_us == 0 && !wait.answer {
                    self.settle_unread(at, now_us);
                }
                if left_us == 0 && waited_out {
                    ended.insert(at);
                    waited.set(at, false);
                }
                least_us = least_us.min(left_us);
            }
            if asks {
                spending.asks_at_us = now_us.saturating_add(next_us.max(1));
            }
            return Some(least_us.min(spending.asks_at_us.saturating_sub(now_us)));
        }
        #[cfg(wz_links_end_apart)]
        let (waited, ended) = faces;
        #[cfg(not(feature = "link-settings"))]
        let left_us = spending.left_us();
        #[cfg(feature = "link-settings")]
        let left_us = if !wait.waits_by_link() {
            spending.left_us()
        } else if waited.is_every() {
            // A set that names every face names no place to read a link's own wait at.
            spending.left_on(
                Self::session_lease_left_us(&core.0),
                #[cfg(feature = "link-times")]
                None,
                #[cfg(feature = "link-times")]
                None,
            )
        } else {
            let (mut least_us, mut from) = (u64::MAX, 0);
            while let Some(at) = waited.next_from(from) {
                from = at.saturating_add(1);
                #[cfg(feature = "link-times")]
                let face = self.direct.get(at);
                let left_us = spending.left_on(
                    self.lease_left_on(&core.0, at),
                    #[cfg(feature = "link-times")]
                    face.and_then(|face| face.stated_send_wait_us()),
                    #[cfg(feature = "link-times")]
                    face.and_then(|face| face.stated_no_progress_us()),
                );
                if left_us == 0 && waited_out {
                    ended.insert(at);
                    waited.set(at, false);
                }
                least_us = least_us.min(left_us);
            }
            least_us
        };
        // A message that may be dropped waits no longer than what is left of its peer's one wait, which
        // the messages before it began and it goes on with, whichever of them it ends in.
        #[cfg(wz_drop_marks)]
        if (left_us != 0 || (waited_out && !begins)) && wait.waits_once() && !waited.is_every() {
            // Read under the links' send places, as above.
            drop(core);
            let bytes = wait.began.bytes;
            if left_us == 0 {
                let alone = ended.is_empty();
                self.fall_behind(if alone { waited } else { ended }, bytes);
                if alone {
                    return Some(0);
                }
            }
            let (mut left_us, mut from) = (left_us, 0);
            while let Some(at) = waited.next_from(from) {
                from = at.saturating_add(1);
                let whole_us = self.whole_wait_us(spending, at);
                let rest_us = self.drop_rest_left_us(at, bytes, whole_us, now_us, begins);
                if rest_us == 0 && waited_out {
                    ended.insert(at);
                    waited.set(at, false);
                }
                left_us = left_us.min(rest_us);
            }
            return Some(left_us);
        }
        #[cfg(all(wz_links_end_apart, not(any(feature = "link-settings", wz_drop_marks))))]
        let _ = (waited, ended, waited_out);
        Some(left_us)
    }

    /// The whole wait of the message of `spending` on the link at place `at`, what its lease leaves of it
    /// aside: how long the link's peer may rest while messages that may be dropped wait for it.
    #[cfg(wz_drop_marks)]
    fn whole_wait_us(&self, spending: &Spending, at: usize) -> u64 {
        #[cfg(feature = "link-times")]
        let face = self.direct.get(at);
        #[cfg(not(feature = "link-times"))]
        let _ = at;
        #[cfg(feature = "link-settings")]
        let left_us = spending.left_on(
            u64::MAX,
            #[cfg(feature = "link-times")]
            face.and_then(|face| face.stated_send_wait_us()),
            #[cfg(feature = "link-times")]
            None,
        );
        #[cfg(not(feature = "link-settings"))]
        let left_us = spending.left_us();
        left_us.saturating_add(spending.at_us.saturating_sub(spending.from_us))
    }

    /// The links of `faces` were waited for in vain by a message of `bytes` that is dropped there
    /// (`Self::falls_behind`), asked with nothing held.
    #[cfg(wz_drop_marks)]
    #[cold]
    #[inline(never)]
    fn fall_behind(&self, faces: &DroppedOn, bytes: u32) {
        if faces.is_every() {
            return;
        }
        let mut from = 0;
        while let Some(at) = faces.next_from(from) {
            from = at.saturating_add(1);
            self.falls_behind(at, bytes);
        }
    }

    /// How long a message that may be dropped, whose one wait is `wait`, may still wait for room: all
    /// of its `wait_before_drop` where that wait has not begun, which begins it, and none on a closed
    /// session.
    #[cfg(all(wz_behind_waiters, not(wz_one_lock)))]
    pub(super) fn drop_left_us(&self, wait: &DropWait) -> u64 {
        self.wait_clock_us()
            .map_or(0, |now_us| wait.left_us(self.wait_before_drop_us, now_us))
    }

    /// The session's clock as a wait made with nothing of the session held reads it: `None` on a closed
    /// session whose clock lies under its lock.
    #[cfg(any(
        all(wz_behind_waiters, any(not(wz_one_lock), wz_waits_beside)),
        all(wz_send_legs, wz_send_lock, wz_waits_in_turn),
        wz_held_turns
    ))]
    pub(super) fn wait_clock_us(&self) -> Option<u64> {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            Some(self.due.now_us())
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            self.live().map(|core| core.0.now_us())
        }
    }

    /// How long a message that may be dropped, whose one wait is `wait`, waits for its turn on the
    /// held send place of the face at place `at`, or on the send lock every face shares or the
    /// session (`None`) (`DropWait::turn_us`): no more than the link states, the least of what any
    /// states for `None`.
    #[cfg(any(
        all(
            wz_behind_waiters,
            any(wz_session_turns, wz_place_turns, wz_lock_turns)
        ),
        wz_held_turns
    ))]
    pub(super) fn turn_left_us(&self, at: Option<usize>, wait: &DropWait) -> u64 {
        let left_us = self
            .wait_clock_us()
            .map_or(0, |now_us| wait.turn_us(self.wait_before_drop_us, now_us));
        self.at_most_stated(at, left_us)
    }

    /// [`Self::live`], waited for as `turn` says.
    #[cfg(wz_state_turns)]
    #[inline(always)]
    #[cfg_attr(all(test, feature = "std"), track_caller)]
    pub(super) fn live_by(&self, turn: StateTurn<'_>) -> Result<LiveCore<'_, L, C, Abi>, NoTake> {
        #[cfg(wz_session_turns)]
        {
            self.live_in_turn(turn.drops)
        }
        #[cfg(not(wz_session_turns))]
        {
            let _ = turn;
            self.live().ok_or(NoTake::Closed)
        }
    }

    /// The session's state to count `lost` legs of a message in, each on its link: `None` once the
    /// session is closed, and where `turn` bounds the wait and another thread held the session for
    /// all of it, the legs then counted in the session's totals alone (`Self::count_kept_out`).
    #[cfg(all(wz_state_turns, feature = "link-facts"))]
    pub(super) fn live_to_count(
        &self,
        turn: StateTurn<'_>,
        lost: usize,
    ) -> Option<LiveCore<'_, L, C, Abi>> {
        #[cfg(not(wz_session_turns))]
        let _ = lost;
        match self.live_by(turn) {
            Ok(core) => Some(core),
            Err(NoTake::Closed) => None,
            #[cfg(wz_session_turns)]
            Err(NoTake::Held) => {
                self.count_kept_out(lost);
                None
            }
        }
    }

    /// The session's state for a message whose one wait before a drop is `drops`, `None` for one that
    /// may not be dropped, which waits for the session as [`Self::live`] does. One that may be dropped
    /// waits for its turn in the line of the session's lock within what is left of that wait
    /// (`Self::turn_left_us`), whoever holds it: zenoh bounds a droppable message's wait by
    /// `wait_before_drop` (`commons/zenoh-config/src/defaults.rs` @ `wait_before_drop: 1000,`)
    /// whatever it waits for. Every holder lets go once its step is done, so a turn that did not
    /// come is no want of room: the holder's thread does not run. The caller settles what the
    /// message is then, told as its drop on a link is and counted (`Self::count_kept_out`).
    // Out of line: each of its callers is asked it where the session may be held.
    #[cfg(wz_session_turns)]
    #[inline(never)]
    #[cfg_attr(all(test, feature = "std"), track_caller)]
    pub(super) fn live_in_turn(&self, drops: Drops<'_>) -> Result<LiveCore<'_, L, C, Abi>, NoTake> {
        let Some(wait) = drops else {
            return self.live().ok_or(NoTake::Closed);
        };
        if self.shut().is_some() {
            return Err(NoTake::Closed);
        }
        let guard = match self.try_lock() {
            Some(guard) => guard,
            None => self.held_in_turn(wait).ok_or(NoTake::Held)?,
        };
        #[cfg(test)]
        self.takes.core.fetch_add(1, Ordering::Relaxed);
        // A close that took the session first is seen under it, as `live` sees it.
        if self.shut().is_some() {
            return Err(NoTake::Closed);
        }
        Ok(LiveCore {
            core: core::mem::ManuallyDrop::new(guard),
            #[cfg(wz_send_lock)]
            send: core::mem::ManuallyDrop::new(None),
        })
    }

    /// The held session's lock within what is left of `wait`, where no wait for it was spent in vain
    /// before.
    #[cfg(wz_session_turns)]
    #[cold]
    #[inline(never)]
    #[cfg_attr(all(test, feature = "std"), track_caller)]
    fn held_in_turn(&self, wait: &DropWait) -> Option<super::CoreGuard<'_, L, C, Abi>> {
        if wait.kept_out.get() {
            return None;
        }
        // A session or a link that states no wait for room states none of a step of the session: it
        // is waited for a look.
        let look_us = wz_runtime_coop::session_drive::LOOK_US;
        let wait_us = self.turn_left_us(None, wait).max(look_us);
        let held = self.lock_within(wait_us.saturating_mul(1_000));
        wait.kept_out.set(held.is_none());
        held
    }

    /// Whether a message that may be dropped is dropped on the face at place `at` for another's wait
    /// for its room (`BehindWaiters::drops`), asked with nothing of the session or the face held: at
    /// once where the link's peer took no whole message since it was last waited for in vain.
    #[cfg(all(wz_behind_waiters, not(wz_one_lock)))]
    pub(super) fn drops_behind(&self, behind: &mut BehindWaiters<'_>, at: usize) -> bool {
        #[cfg(wz_drop_marks)]
        let bytes = behind.wait.map_or(0, |wait| wait.bytes);
        behind.drops(
            (&self.rooms, self),
            self.held_drop,
            at,
            |wait| {
                #[cfg(wz_drop_marks)]
                if self.is_behind(at, bytes) {
                    return 0;
                }
                let left_us = wait.map_or(self.wait_before_drop_us, |wait| self.drop_left_us(wait));
                self.at_most_stated(Some(at), left_us)
            },
            |waited_us| {
                #[cfg(wz_drop_marks)]
                if waited_us != 0 {
                    self.falls_behind(at, bytes);
                }
                #[cfg(not(wz_drop_marks))]
                let _ = waited_us;
            },
        )
    }

    /// Whether a message that may be dropped is dropped behind another's wait for room with no link
    /// asked, as the session's queue profile says or as a build that asks none does.
    #[cfg(wz_behind_waiters)]
    #[inline]
    pub(super) fn drops_at_once(&self) -> bool {
        !cfg!(wz_held_waits) || !self.held_drop.waits()
    }

    /// [`Self::drops_behind`], the drop counted on the face's link.
    #[cfg(all(wz_behind_waiters, wz_send_legs, wz_send_lock, not(wz_in_place)))]
    pub(super) fn dropped_behind(&self, behind: &mut BehindWaiters<'_>, at: usize) -> bool {
        let dropped = self.drops_behind(behind, at);
        #[cfg(feature = "link-facts")]
        if dropped {
            self.count_dropped_on(at, StateTurn::from(behind.wait));
        }
        dropped
    }

    /// Count a message dropped on the face at place `at` before its link was asked for room, on that
    /// link, or on the lives of the face where it holds none by now: a link that is asked counts
    /// what it does not send. One that comes back is dropped nowhere.
    #[cfg(all(
        feature = "link-facts",
        not(wz_one_lock),
        any(wz_behind_waiters, wz_face_writes)
    ))]
    #[cold]
    #[inline(never)]
    pub(super) fn count_dropped_on(&self, at: usize, turn: StateTurn<'_>) {
        if self.comes_back() {
            return;
        }
        let Some(mut core) = self.live_to_count(turn, 1) else {
            return;
        };
        let core = &mut core.0;
        if count_dropped_in(core, at) {
            return;
        }
        core.engine.transport.links.retire_lost(1);
        if let Some(face) = core.engine.transport.links.face_mut(&mut core.faces, at) {
            face.lost = face.lost.saturating_add(1);
        }
    }

    /// [`count_missed_in`] under a hold of its own. A run that puts again comes back to no group it
    /// missed, so its put is counted as any other.
    #[cfg(all(
        feature = "link-facts",
        feature = "group",
        any(wz_face_places, wz_send_lock)
    ))]
    #[cold]
    #[inline(never)]
    pub(super) fn count_missed_on(&self, at: usize, turn: StateTurn<'_>) {
        if let Some(core) = self.live_to_count(turn, 1) {
            count_missed_in(&core.0, at);
        }
    }

    /// What the session's own lease leaves its KeepAlive (`KeepAliveConf::lease_left_us`): the bound
    /// of a wait on what is no one link of a face's.
    #[cfg(all(wz_send_waits, not(wz_one_link)))]
    fn session_lease_left_us(core: &super::EngineState<L, C, Abi>) -> u64 {
        let config = &core.engine.config;
        let pace = core.engine.policy.keep_alive_pace();
        config.keep_alive.lease_left_us(config.lease_ms, pace)
    }

    /// What the lease of the link of the face at place `at` leaves its KeepAlive
    /// (`SessionLinkActions::lease_left_us`), which a wait made in the link's own send is bounded
    /// by too; the session's for a group and for a link that went.
    #[cfg(all(feature = "link-settings", wz_send_waits, not(wz_one_link)))]
    fn lease_left_on(&self, core: &super::EngineState<L, C, Abi>, at: usize) -> u64 {
        self.of_waited_link(core, at, |link| link.lease_left_us())
            .unwrap_or_else(|| Self::session_lease_left_us(core))
    }

    /// The longest lease a link of `waited` advertises, the session's among them where one of them
    /// is no link of a face's or none is named.
    #[cfg(all(feature = "link-settings", wz_send_waits, not(wz_one_link)))]
    fn longest_lease_ms(&self, core: &super::EngineState<L, C, Abi>, waited: &DroppedOn) -> u64 {
        let session_ms = core.engine.config.lease_ms;
        if waited.is_every() {
            return session_ms;
        }
        let (mut longest_ms, mut from) = (None, 0);
        while let Some(at) = waited.next_from(from) {
            from = at.saturating_add(1);
            let lease_ms = self.of_waited_link(core, at, |link| link.own_lease_ms());
            longest_ms = longest_ms.max(Some(lease_ms.unwrap_or(session_ms)));
        }
        longest_ms.unwrap_or(session_ms)
    }

    /// Rest with nothing held until the group at place `at`, which the leg of a get that waits by `wait`
    /// found no room on, may have some: whether the wait is spent. The get stands in the group's line and
    /// sleeps as a put that waits for the group does (`Self::sleep_for_room`), and the room it leaves
    /// untaken is the session's read's again. The wait is spent as a put's on the
    /// group is: a get that may not be dropped waits for as long as the group's link goes on
    /// (`Self::progress_left_us`), and one that may be waits once for a link that takes nothing
    /// (`Self::drop_rest_left_us`). No rest is made past the get's own deadline, which spends no wait.
    #[cfg(all(feature = "group", feature = "query", wz_send_waits, not(wz_one_link)))]
    #[cold]
    #[inline(never)]
    pub(super) fn rest_for_group(&self, at: usize, wait: &AskWait) -> bool {
        let mut left_us = self.ask_left_us(at, wait);
        if left_us == 0 {
            return true;
        }
        let mut group = DroppedOn::none(0);
        group.insert(at);
        #[cfg(wz_behind_waiters)]
        let mut waiting = self.rooms.waiting();
        #[cfg(wz_behind_waiters)]
        {
            waiting.stand(&group);
            // The round before this rest was the pass that found no room.
            waiting.begins();
        }
        let spent = loop {
            let rest_us = left_us.min(wait.until_us.saturating_sub(self.due.now_us()));
            if rest_us == 0 {
                break false;
            }
            #[cfg(wz_keeps_between)]
            let rest_us = self.keep_in_wait(rest_us);
            #[cfg(wz_behind_waiters)]
            let asks = self.sleep_for_room(
                &mut waiting,
                &SendWait::of(false),
                &group,
                #[cfg(wz_holds_chains)]
                &DroppedOn::none(0),
                rest_us,
            );
            #[cfg(not(wz_behind_waiters))]
            let asks = {
                self.look_for_room(&group, Owing::default(), rest_us);
                true
            };
            left_us = self.ask_left_us(at, wait);
            if asks || left_us == 0 {
                break left_us == 0;
            }
        };
        #[cfg(wz_behind_waiters)]
        {
            drop(waiting);
            self.leave_room_to_the_read(&group, StateTurn::default());
        }
        #[cfg(wz_drop_marks)]
        if spent && wait.droppable {
            self.falls_behind(at, 0);
        }
        spent
    }

    /// What is left of `wait`, a get's for the room of the group at place `at`.
    #[cfg(all(feature = "group", feature = "query", wz_send_waits, not(wz_one_link)))]
    fn ask_left_us(&self, at: usize, wait: &AskWait) -> u64 {
        let now_us = self.due.now_us();
        #[cfg(wz_peer_progress)]
        if !wait.droppable {
            let window_us = (wait.window_us != u64::MAX).then_some(wait.window_us);
            let limit_us = self.rest_bound_us(at, (wait.whole_us, window_us));
            return self
                .progress_left_us(at, limit_us, now_us, (true, false))
                .unwrap_or(0);
        }
        #[cfg(not(wz_peer_progress))]
        let _ = (at, wait.window_us);
        let left_us = wait
            .whole_us
            .saturating_sub(now_us.saturating_sub(wait.from_us));
        #[cfg(wz_drop_marks)]
        if wait.droppable && left_us != 0 {
            return left_us.min(self.drop_rest_left_us(at, 0, wait.whole_us, now_us, true));
        }
        left_us
    }

    /// Whether the peer of the link at place `at` rested for its whole bound, so a send waits for it
    /// no more until it takes something (`Self::progress_left_us`); `None` of a link that is gone.
    #[cfg(wz_replies_wait)]
    pub(super) fn peer_rests(&self, at: usize) -> Option<bool> {
        let (bounds, now_us) = {
            let core = self.live()?;
            let queue = &core.0.engine.config.tx_queue;
            let bounds = (queue.wait_before_close_us, queue.no_progress_us);
            (bounds, core.0.now_us())
        };
        let limit_us = self.rest_bound_us(at, bounds);
        let left_us = self.progress_left_us(at, limit_us, now_us, (true, true))?;
        Some(left_us == 0)
    }

    /// How long the peer of the link at place `at` may rest while a blocking message waits for it:
    /// its `wait_before_close`, the link's own or else `close_us`, and no longer than its window with
    /// no progress where one is stated, the link's own or else `window_us`.
    #[cfg(wz_peer_progress)]
    fn rest_bound_us(&self, at: usize, (close_us, window_us): (u64, Option<u64>)) -> u64 {
        #[cfg(not(feature = "link-times"))]
        let _ = at;
        #[cfg(feature = "link-times")]
        let (close_us, window_us) = {
            let face = self.direct.get(at);
            let own_us = face.and_then(|face| face.stated_send_wait_us());
            let own_window_us = face.and_then(|face| face.stated_no_progress_us());
            (own_us.unwrap_or(close_us), own_window_us.or(window_us))
        };
        window_us.map_or(close_us, |window_us| close_us.min(window_us))
    }

    /// Stand behind the sends that wait for their room on the session's faces now, before an
    /// operation of the one-lock form takes the session's lock: such an operation makes its sends
    /// at once under that lock (`Self::live_on_link`), so one made while a blocking send waits
    /// with nothing held would take the room that send is owed. It waits in the line of each face
    /// a send waits on, as a pass of a blocking send does (`Self::until_room`), until the sends
    /// ahead of it there have left or its own wait is spent, as zenoh's later message queues
    /// behind the waiting one on its transport's pipeline
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `let mut queue = zlock!(self.stage_in[idx]);`).
    /// It stands behind a wait on a face it may send nothing to, as it decides its faces only
    /// under the lock. The session's reader stands behind no one (`Self::passes_over`).
    #[cfg(all(any(wz_one_lock, wz_send_lock), wz_behind_waiters))]
    pub(super) fn behind_waiting_sends(&self) {
        let waited = self.rooms.waited();
        if waited.is_empty() || self.is_in_program_call() || self.comes_back() {
            return;
        }
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            if spent {
                return;
            }
            let faces = again.map_or(&waited, |again| &again.faces);
            for at in (0..crate::arena::MAX_FACE_SETS).filter(|&at| faces.contains(at)) {
                if self.passes_over(at, again, false, || false) {
                    no_room.insert(at);
                }
            }
        };
        let mut no_room = DroppedOn::none(waited.as_of());
        pass(false, None, &mut no_room);
        self.until_room(
            waited.as_of(),
            &SendWait::of(false).says_no_leg(),
            ((), no_room),
            EachPass::new(&mut pass),
            |out, _| out,
        );
    }

    /// The line of the face at place `at`, as a test reads it (`LinkRooms::line_of`).
    #[cfg(all(test, feature = "std", wz_behind_waiters))]
    pub(crate) fn line_of(&self, at: usize) -> (LineCount, LineCount, bool) {
        self.rooms.line_of(at)
    }

    /// A send's place in the line of the face at place `at`, as a test stands one there: counted
    /// in until it is dropped, as the wait of a send whose thread does not move.
    #[cfg(all(test, feature = "std", wz_behind_waiters))]
    pub(crate) fn waits_in_line(&self, at: usize) -> WaitingOnSet<'_, L::Waits> {
        let mut set = DroppedOn::none(0);
        set.insert(at);
        let mut waiting = self.rooms.waiting();
        waiting.stand(&set);
        waiting
    }

    /// The bound of the last sleep of a send its faces' lines or answers owed there held back.
    #[cfg(all(test, feature = "std", wz_behind_waiters))]
    pub(crate) fn last_sleep_us(&self) -> u64 {
        self.rooms.sleep_us()
    }

    /// How many times the answers a link was owed left it and rang the sends they held back.
    #[cfg(all(test, feature = "std", wz_behind_waiters, feature = "queryable"))]
    pub(crate) fn rings_of_answers_owed(&self) -> usize {
        self.rooms.rings()
    }

    /// Sleep between two passes of a send that waits for room on `no_room`, `left_us` at most, with
    /// nothing of the session or of any face held, until what it waits for moves: the stack of a link
    /// that owes it a frame takes bytes, input comes on a link the wait reads on, or the table rings
    /// for the rest (`LinkRooms::ring`): a line that moves, the answers owed ahead of it that left, a
    /// face that went, the session closed, bytes the session's reader wrote. Not at all before the
    /// send's first pass in its faces' lines, nor where a link has room now.
    ///
    /// What no wait names bounds the sleep at a look: a link that owes nothing and lacks a slot another
    /// send holds, one told its declarations still (`untold`), one whose stack's waits end before its room
    /// comes (`LinkWaits::parks_for_room`), a send in no line, and more links than one sleep names
    /// (`NAMED_WAITS`). A group is waited for by the socket it sends by, or the link of the program's it
    /// runs over (`Self::names_group`).
    ///
    /// Whether the send looks at its links again: not where it waits for such groups alone and the sleep
    /// ended at its bound, by which the caller looks at its own dues.
    #[cfg(wz_behind_waiters)]
    #[inline(never)]
    fn sleep_for_room(
        &self,
        waiting: &mut WaitingOnSet<'_, L::Waits>,
        wait: &SendWait,
        no_room: &DroppedOn,
        #[cfg(wz_holds_chains)] untold: &DroppedOn,
        left_us: u64,
    ) -> bool {
        #[cfg(wz_holds_reads)]
        if wait.reads_on().is_some() {
            return self.sleep_reading_on(
                waiting,
                wait,
                no_room,
                #[cfg(wz_holds_chains)]
                untold,
                left_us,
            );
        }
        self.sleep_on_what_is_named(
            waiting,
            wait,
            no_room,
            #[cfg(wz_holds_chains)]
            untold,
            #[cfg(wz_holds_reads)]
            None,
            left_us,
        )
    }

    /// [`Self::sleep_for_room`] of a wait that reads on, in a frame of its own: what it holds beside the
    /// links of its session is kept past the sleep, and no other wait's frame has the room of it.
    #[cfg(all(wz_behind_waiters, wz_holds_reads))]
    #[cold]
    #[inline(never)]
    fn sleep_reading_on(
        &self,
        waiting: &mut WaitingOnSet<'_, L::Waits>,
        wait: &SendWait,
        no_room: &DroppedOn,
        #[cfg(wz_holds_chains)] untold: &DroppedOn,
        left_us: u64,
    ) -> bool {
        let mut beside = HeldReads::none(self);
        self.sleep_on_what_is_named(
            waiting,
            wait,
            no_room,
            #[cfg(wz_holds_chains)]
            untold,
            Some(&mut beside),
            left_us,
        )
    }

    /// The sleep [`Self::sleep_for_room`] is, what it names beside the links of its session held in
    /// `beside` where it reads on.
    #[cfg(wz_behind_waiters)]
    #[inline(never)]
    fn sleep_on_what_is_named(
        &self,
        waiting: &mut WaitingOnSet<'_, L::Waits>,
        wait: &SendWait,
        no_room: &DroppedOn,
        #[cfg(wz_holds_chains)] untold: &DroppedOn,
        #[cfg(wz_holds_reads)] beside: Option<&mut HeldReads<'_, L, C, Abi>>,
        left_us: u64,
    ) -> bool {
        use wz_runtime_coop::session_drive::{LinkWait, LOOK_US};
        let passed = waiting.passed_over();
        let mut on = NamedWaits::new_static();
        let mut unnamed = waiting.is_unlined() || no_room.is_every();
        // The reader that waits with an answer of its own is who sends those owed before it.
        #[cfg(wz_replies_in_line)]
        let sends_owed = wait.is_past_store() && self.sends_owed_in_wait(no_room);
        #[cfg(not(wz_replies_in_line))]
        let sends_owed = false;
        // Each link whose socket the sleep names is held from the look that named it to the sleep's
        // end, and let go of after the session's lock.
        #[cfg(wz_waits_beside)]
        let mut held = HeldLinks::none(self);
        #[cfg(all(wz_reads_on, not(wz_holds_reads)))]
        let left_us = match wait.reads_on() {
            Some(at) => self.read_on_by(at, &mut on, &mut held, left_us),
            None => left_us,
        };
        #[cfg(wz_holds_reads)]
        let left_us = match wait.reads_on().zip(beside) {
            Some((at, beside)) => self.read_on_by(at, &mut on, &mut held, beside, left_us),
            None => left_us,
        };
        #[cfg(not(any(wz_replies_in_line, wz_reads_on)))]
        let _ = wait;
        let (left_us, writes_owed) = self.unread_debts(no_room, left_us);
        if waiting.begins() || left_us == 0 {
            return true;
        }
        #[cfg(feature = "group")]
        let mut links = no_room.is_every();
        #[cfg(any(wz_runtime_link_owes, feature = "group"))]
        {
            #[cfg(wz_runtime_link_owes)]
            use wz_runtime_coop::faces::RoomOwed;
            // One kept out of the session has no wait left, and its next pass is its last.
            let Ok(core) = self.live_by(wait.turn()) else {
                return true;
            };
            let mut from = 0;
            while let Some(at) = no_room.next_from(from).filter(|_| !no_room.is_every()) {
                from = at.saturating_add(1);
                #[cfg(feature = "group")]
                let group = core.0.faces.kind(at) == Some(FaceKind::Group);
                #[cfg(feature = "group")]
                {
                    links |= !group;
                }
                #[cfg(wz_holds_chains)]
                if untold.contains(at) {
                    unnamed = true;
                    continue;
                }
                // What goes before the send there rings as it leaves.
                if passed.contains(at) && !(sends_owed || writes_owed) {
                    continue;
                }
                #[cfg(feature = "group")]
                if group {
                    // Held as a link's socket is: the group's link lies in the row's place too.
                    unnamed |= !(held.hold(at) && self.names_group(at, &mut on));
                    continue;
                }
                #[cfg(wz_runtime_link_owes)]
                let named = match self.room_named(&core.0, at, &mut held) {
                    RoomOwed::Written => return true,
                    RoomOwed::On(room) => {
                        self.rooms.parks_for_room(room) && names(&mut on, LinkWait::room(room))
                    }
                    RoomOwed::Unnamed => false,
                };
                #[cfg(not(wz_runtime_link_owes))]
                let named = false;
                unnamed |= !named;
            }
            // A link that paces its fragments frees its room at the due of the frame it keeps first,
            // while its socket takes bytes at every ask.
            #[cfg(feature = "fragment-pacing")]
            if core.0.engine.policy.datagram_fragment_pacing() {
                on.clear();
                unnamed = true;
            }
        }
        #[cfg(not(any(wz_runtime_link_owes, feature = "group")))]
        {
            let _ = (passed, sends_owed, writes_owed);
            unnamed = true;
        }
        let bound_us = if unnamed {
            left_us.min(LOOK_US)
        } else {
            left_us
        };
        #[cfg(all(test, feature = "listen", feature = "push"))]
        self.takes.slot_wait(
            (0..crate::arena::MAX_FACE_SETS)
                .filter(|&at| no_room.contains(at))
                .count(),
            wz_runtime_coop::session_drive::wait_ms(bound_us),
        );
        let moved = waiting.sleep(&mut on, bound_us);
        #[cfg(feature = "group")]
        if !(moved || unnamed || links) {
            waiting.passed_again(passed);
            return false;
        }
        let _ = moved;
        true
    }

    /// Read the links on for a wait on the link at place `at` (`Self::read_on`), what finds their next
    /// input named by `on`, each link of the session's under a hold in `held` and what else names a
    /// socket under one in `beside`: how long the wait sleeps at most, of the `left_us` it may, for what
    /// none finds, and for what cannot be held.
    #[cfg(wz_reads_on)]
    #[cold]
    #[inline(never)]
    fn read_on_by(
        &self,
        at: usize,
        on: &mut Owing,
        #[cfg(wz_waits_beside)] held: &mut HeldLinks<'_, Self>,
        #[cfg(wz_holds_reads)] beside: &mut HeldReads<'_, L, C, Abi>,
        left_us: u64,
    ) -> u64 {
        use super::direct::NextRead;
        #[cfg(wz_waits_beside)]
        use super::direct::ReadIn;
        use wz_runtime_coop::session_drive::{LinkWait, LOOK_US};
        let mut within_us = left_us;
        self.read_on(at, &mut |of, next| {
            #[cfg(wz_waits_beside)]
            let mut open = |on| {
                !is_given_again(on)
                    || match of {
                        Some(ReadIn::Link(row)) => held.hold(row),
                        #[cfg(feature = "group")]
                        Some(ReadIn::Group(at)) => beside.hold(at),
                        None => false,
                    }
            };
            #[cfg(not(wz_waits_beside))]
            let (open, _) = (|_| true, of);
            within_us = within_us.min(match next {
                NextRead::Input(input) if open(input) && names(on, LinkWait::input(input)) => {
                    u64::MAX
                }
                NextRead::Input(_) => LOOK_US,
                NextRead::Within(us) => us,
            });
        });
        within_us
    }

    /// One look of a send that waits for a slot on the face at place `at`, no link owing
    /// (`Self::sleep_for_room`).
    #[cfg(all(test, feature = "std", wz_behind_waiters, wz_held_waits))]
    pub(crate) fn looks_for_a_slot(&self, at: usize, left_us: u64) {
        let mut set = DroppedOn::none(0);
        set.insert(at);
        let mut waiting = self.rooms.waiting();
        waiting.stand(&set);
        waiting.begins();
        self.sleep_for_room(
            &mut waiting,
            &SendWait::of(false),
            &set,
            #[cfg(wz_holds_chains)]
            &DroppedOn::none(0),
            left_us,
        );
    }

    /// Whether a pass of a send that may not be dropped passes over the face at place `at` for
    /// another send's wait ahead of it there, standing in the faces' lines as `again` says
    /// (`LinkRooms::behind`): the face is then one it found no room on. Where no other thread
    /// sends, no send waits beside it. The session's reader is passed over on no face: it waits
    /// for nothing and stands in no line (`Self::until_room`), and the room its links lack is
    /// made by reads of peers that may wait for its own. Nor is a send the face's link keeps a
    /// chain for, as `keeps_chain` answers (`SessionLinkActions::keeps_chain_for`): the link
    /// writes nothing else until that send comes back, so a send ahead of it in the line waits on
    /// its chain, and it would wait on that send in turn until one of the two spent its wait.
    /// What the reader owes a face's link stands first in its line (`Self::owed_first`): a send
    /// that waits takes the room only once those answers left, since the reader asks the link once
    /// a pass and a send that waits beside it would take each room the link makes. Where an answer
    /// stands in the line the two take turns (`FaceLine::goes_first`), and one the reader waits with
    /// in its query's callback stands there as any thread's does.
    ///
    /// The last pass of a send, its wait spent, passes over none (`Again::last`): a face passed
    /// over is a later pass's to ask, and none comes. Each link is asked, and one with no room
    /// answers for the message as a full one does.
    ///
    /// No pass of a build of each face's own place that plans no write, promises no room and
    /// writes no get's request after its take asks it: that build's one walk, a put's, reads
    /// what the face owes off the face ([`Self::passes_over_owing`]).
    #[cfg(wz_passes_over)]
    #[inline(always)]
    pub(super) fn passes_over(
        &self,
        at: usize,
        again: Option<&Again>,
        droppable: bool,
        keeps_chain: impl FnOnce() -> bool,
    ) -> bool {
        self.passes_over_owing(at, again, droppable, || self.owed_first(at), keeps_chain)
    }

    /// [`Self::passes_over`], `owed_first` answering whether the session's reader owes the link
    /// what goes first (`Self::owed_first`): what a send that holds the face reads off it rather
    /// than finds by its place again, and `droppable` whether the message may be dropped.
    #[cfg(all(wz_send_waits, not(wz_one_link)))]
    #[inline(always)]
    pub(super) fn passes_over_owing(
        &self,
        at: usize,
        again: Option<&Again>,
        droppable: bool,
        owed_first: impl FnOnce() -> bool,
        keeps_chain: impl FnOnce() -> bool,
    ) -> bool {
        #[cfg(wz_behind_waiters)]
        {
            if again.is_some_and(|again| again.last) {
                return false;
            }
            // The first pass of one that is dropped at once behind a wait read the line already, and
            // found none there: a send that came to stand since stands behind it.
            let stands = self.rooms.behind(at, again.map(|again| &again.line))
                && !(droppable && again.is_none() && self.drops_at_once());
            // Read here, ahead of the call: a send with no wait and no answer ahead of it, as most
            // have, asks no more.
            if !stands && !owed_first() {
                return false;
            }
            if !self.line_holds(at, again, stands) || keeps_chain() {
                return false;
            }
            #[cfg(test)]
            self.takes
                .passed_behind
                .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            if let Some(again) = again {
                again.passes(at);
            }
            true
        }
        #[cfg(not(wz_behind_waiters))]
        {
            let _ = (at, again, droppable, owed_first, keeps_chain);
            false
        }
    }

    /// The rest of [`Self::passes_over_owing`] where something stands ahead of the send on the face
    /// at place `at`: a wait of another send, `stands`, or else what the session's reader owes the
    /// link. One body for every send that asks, out of line: each of them inlines the first question
    /// alone.
    #[cfg(wz_behind_waiters)]
    #[cold]
    #[inline(never)]
    fn line_holds(&self, at: usize, again: Option<&Again>, stands: bool) -> bool {
        (stands || !self.rooms.line_goes_first(at)) && !self.reads_past_the_lines(again)
    }

    /// Whether the calling thread is the session's reader and sends past every line: all but the
    /// answer it waits with in its query's callback (`Self::reply_lacks_room`), handed `again`.
    #[cfg(wz_behind_waiters)]
    #[inline(always)]
    fn reads_past_the_lines(&self, again: Option<&Again>) -> bool {
        #[cfg(wz_replies_in_line)]
        if again.is_some_and(Again::is_answer) {
            return false;
        }
        let _ = again;
        self.reads_here_rarely()
    }

    /// Send the answers owed the links of `no_room`, for the session's reader as it waits with one of
    /// its own in a callback, where no read comes to: whether some are left whose turn it is, so what
    /// it waits for is their links' room.
    #[cfg(wz_replies_in_line)]
    #[cold]
    #[inline(never)]
    fn sends_owed_in_wait(&self, no_room: &DroppedOn) -> bool {
        if !self.reads_here_rarely() {
            return false;
        }
        let mut left = false;
        let mut from = 0;
        while let Some(at) = no_room.next_from(from) {
            from = at.saturating_add(1);
            if self.face_owes(at) {
                self.send_owed_at(at);
                left |= self.face_owes(at) && !self.rooms.line_goes_first(at);
            }
        }
        left
    }

    /// What the link of a face kept of a send's chain before the pass that sends to it, `again`
    /// what the passes before it found and `kept` the link's answer, asked on no first pass: no
    /// link has kept a chain under the send's name (`Self::chain_sender`) then but the program's
    /// own, which waits for no room and so reads none of it.
    #[cfg(all(
        wz_send_waits,
        any(all(wz_send_legs, wz_send_lock), all(feature = "push", wz_face_places))
    ))]
    #[inline(always)]
    pub(super) fn kept_before(
        &self,
        again: Option<&Again>,
        kept: impl FnOnce() -> Option<usize>,
    ) -> Option<usize> {
        again?;
        #[cfg(test)]
        self.takes
            .chain_reads
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        kept()
    }

    /// Whether the session's reader owes the link of the face at place `at` answers it had no room
    /// for (`Self::face_owes`): a reply it held and a Final left in its query's row, which no send
    /// that waits for room goes before (`Self::passes_over`). Its read of that link stops until
    /// they left, so a peer that waits on that read for room of its own would otherwise wait on
    /// the sends of this side's program, and a get there for its Final, for as long as they keep
    /// the link full.
    #[cfg(all(wz_behind_waiters, feature = "queryable"))]
    pub(super) fn owed_first(&self, at: usize) -> bool {
        self.face_owes(at)
    }

    /// How long a send held back on `no_room` for what the session's reader owes those links
    /// (`Self::owed_first`) sleeps of its `left_us`: until it is rung, as the read task writes that
    /// and rings. In a session with no read task, or one a driver of the program's turns, the thread
    /// that reads may be this very one, so no ring comes: what is owed is written here first, as that
    /// read would, and the send looks again after a look at most. It writes alone, so nothing is read
    /// here, and holds nothing. Whether it writes so, where what it waits for is those links' room.
    #[cfg(all(wz_behind_waiters, feature = "queryable"))]
    fn unread_debts(&self, no_room: &DroppedOn, left_us: u64) -> (u64, bool) {
        let owed = || {
            (0..crate::arena::MAX_FACE_SETS).any(|at| no_room.contains(at) && self.owed_first(at))
        };
        if !owed() || self.is_read_elsewhere() {
            return (left_us, false);
        }
        self.send_answers_owed();
        (left_us.min(wz_runtime_coop::session_drive::LOOK_US), true)
    }

    /// The peer of the link at place `at` rested for the whole bound of a send that waits, by `now_us`:
    /// what the reader owes the link is settled here where no read comes to do it (`Self::unread_debts`),
    /// as that read would (`Self::settle_owed`). Not by an answer that waits (`SendWait::of_an_answer`).
    #[cfg(all(wz_behind_waiters, wz_replies_wait))]
    fn settle_unread(&self, at: usize, now_us: u64) {
        if self.owed_first(at) && !self.is_read_elsewhere() && !self.reads_here_rarely() {
            let wait_us = self.rest_bound_us(at, (self.owed_wait_us, None));
            self.settle_owed(at, wait_us, now_us);
        }
    }

    /// Whether a thread that is not the caller's reads the session: its read task's, asked by a send
    /// that waits, which no callback of that task's makes. A driven read is turned between the calls
    /// of the thread that turns it.
    #[cfg(all(wz_behind_waiters, feature = "queryable"))]
    fn is_read_elsewhere(&self) -> bool {
        #[cfg(feature = "driven-reader")]
        if self.driven_read_armed() {
            return false;
        }
        self.read_task_is_running()
    }

    /// A build that owes no answer has its reader owe no send a ring.
    #[cfg(all(wz_behind_waiters, not(feature = "queryable")))]
    #[inline(always)]
    fn unread_debts(&self, _no_room: &DroppedOn, left_us: u64) -> (u64, bool) {
        (left_us, false)
    }

    /// A build that keeps no answer for its link's room sends each as it is made, and one whose
    /// sends drop behind no wait reads none.
    #[cfg(all(
        any(wz_passes_over, wz_behind_waiters),
        not(all(wz_behind_waiters, feature = "queryable"))
    ))]
    pub(super) fn owed_first(&self, _at: usize) -> bool {
        false
    }

    /// [`Self::passes_over`] of a send standing in the faces' lines as `again` says, the face's
    /// link keeping a chain for it where `keeps_chain`, as a test of a stalled link asks it
    /// (`tests::congestion::stalled_link`, built with `tx-held-wait`).
    #[cfg(all(test, feature = "std", wz_behind_waiters, wz_held_waits))]
    pub(crate) fn passes_over_as(&self, at: usize, again: &Again, keeps_chain: bool) -> bool {
        self.passes_over(at, Some(again), false, || keeps_chain)
    }

    /// A blocking send (`Self::until_room`) whose passes find no room on the face at place `at`
    /// until its wait is spent, the last of them turning the wait into one to the end
    /// (`SendWait::go_to_the_end`), and which finds room on the pass `further` past that one: how
    /// many passes were made after the one that turned it.
    #[cfg(all(
        test,
        feature = "std",
        feature = "publish-targets",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn passes_after_the_turn(&self, at: usize, further: usize) -> usize {
        let wait = SendWait::of(false);
        let mut after: Option<usize> = None;
        let mut pass = |spent: bool, _: Option<&Again>, no_room: &mut DroppedOn| {
            after = after.map(|made| made + 1);
            if after.is_none() && spent {
                wait.go_to_the_end();
                after = Some(0);
            }
            if after.is_none_or(|made| made < further) {
                no_room.insert(at);
            }
        };
        let mut no_room = DroppedOn::none(0);
        pass(false, None, &mut no_room);
        self.until_room(
            0,
            &wait,
            ((), no_room),
            EachPass::new(&mut pass),
            |(), _| (),
        );
        after.unwrap_or(0)
    }

    /// The name a send that waits for room with nothing held (`Self::until_room`) gives each of
    /// its sends (`SessionLinkActions::set_chain_sender`): a link's send place keeps a blocking
    /// message's chain whose fragment past its first found no room for the sender of that name,
    /// which comes back to the place with the message once it waited, and goes on with it then,
    /// so the chain waits for room between its fragments within the message's one wait with
    /// nothing held. The top bit is set: a plan's leg names its sends by its slot and its ticket,
    /// below it (`Self::write_leg_on`). The session's reader, which waits for no room and does not
    /// come back, names none; a session its program drives names every send alike
    /// (`Self::program_sender`).
    #[cfg(all(
        any(wz_send_legs, all(wz_plans, feature = "queryable")),
        wz_send_waits,
        not(wz_one_link)
    ))]
    pub(super) fn chain_sender(&self) -> u64 {
        if let Some(named) = self.named_sender() {
            return named;
        }
        if self.reads_here() {
            return 0;
        }
        next_sender(&self.chain_senders, wz_host_sync::ONE_THREAD)
    }

    /// [`Self::chain_sender`] named off a put's way, by a get, an answer or a put that asks for a
    /// promise: one body out of line, as [`Self::waits_for_no_room_rarely`] is.
    #[cfg(all(
        any(wz_send_legs, all(wz_plans, feature = "queryable")),
        wz_send_waits,
        not(wz_one_link)
    ))]
    #[allow(dead_code, reason = "each form asks from its own of these places")]
    #[inline(never)]
    pub(super) fn chain_sender_rarely(&self) -> u64 {
        self.chain_sender()
    }

    /// The name of the sends of the answer to the query of `rid` on its link by a sender that waits for
    /// no room (`Self::waits_for_no_room`), and of a reply held for the link whoever sends it: its
    /// reply cut at a fragment its link had no room for goes on from there as it is made again, by the
    /// program that asked for the room (`Self::ask_room`) or off the store. The program's own in a
    /// session it drives, whose every send comes back by that one.
    #[cfg(wz_owes_answers)]
    pub(super) fn answer_sender(&self, rid: wz_session_core::wire_id::RequestId) -> u64 {
        self.program_sender()
            .unwrap_or_else(|| wz_session_core::tx_deadline::answer_sender(rid))
    }

    /// The name of a send that comes back whatever thread makes it: a put's of a run that puts
    /// (`Self::comes_back`), and any of a session its program drives.
    #[cfg(all(
        any(wz_send_legs, all(wz_plans, feature = "queryable")),
        wz_send_waits,
        not(wz_one_link)
    ))]
    fn named_sender(&self) -> Option<u64> {
        #[cfg(feature = "replay-cache")]
        if self.comes_back() {
            return Some(self.answered.sender());
        }
        self.program_sender()
    }

    /// Whether the calling thread makes a put of a run that puts what its program held back for an
    /// answer (`answered::Answered::run`). Such a put waits for no room and is dropped for want of none:
    /// the run comes again for the links that had none, the put then gone on with there.
    #[cfg(any(wz_room_asks, feature = "push"))]
    #[inline(always)]
    pub(super) fn comes_back(&self) -> bool {
        #[cfg(feature = "replay-cache")]
        {
            self.answered.comes_back()
        }
        #[cfg(not(feature = "replay-cache"))]
        {
            false
        }
    }

    /// The name of every send of a session its program drives (`Self::program_drives`), `None`
    /// in any other. Its links are given room only by the program's steps, so a send there waits
    /// for nothing and is refused what they have no room for; the program comes back after a step
    /// with the put it was refused, and a chain cut at a fragment its link had no room for goes on
    /// from that fragment then, as upstream's queue waits for each fragment's batch, rather than
    /// being sent again from its first: a chain past the link's bound is sent whole once over the
    /// steps it takes. The program is the one sender that comes back, so one name serves all of
    /// its sends. Nothing says whether it will: any other message its link takes, whoever sends it and
    /// on whichever channel, lets the cut chain go (`tx_deadline::waits_for_no_maker`), so no send of
    /// the session waits on a put the program gave up; one its link has no room for either is
    /// refused and leaves the cut chain to go on.
    pub(super) fn program_sender(&self) -> Option<u64> {
        self.program_drives().then_some(PROGRAM_SENDER)
    }

    /// Whether a send of the calling thread waits for no room on the session's links, and gives up
    /// what they have no room for: on the session's reader (`Self::reads_here`), as the room its
    /// links lack is made by the reads of peers that may be waiting for this reader's own; and on
    /// any thread of a session its program drives over its own transport
    /// (`Self::program_drives`), whose links are given room only by the program's steps on its
    /// drive thread, so a wait there would hold up the step it waits for, and one on another
    /// thread would wait on the program, which no call of such a session does (`zext/session.h`,
    /// THE DRIVE OF A SESSION): what such a link cannot take now is held up to its bound by the
    /// link itself and refused past it.
    ///
    /// Where every send ends in its call (`wz_in_place`) each waits there, the reader's among them.
    #[cfg(wz_room_asks)]
    pub(super) fn waits_for_no_room(&self) -> bool {
        self.program_drives() || self.reads_here() || self.comes_back()
    }

    /// [`Self::waits_for_no_room`] asked off a put's way, by a wait, a get, a reply or a close: one
    /// body out of line, where each of them would carry the inlined one.
    #[cfg(wz_room_asks)]
    #[allow(dead_code, reason = "each form asks from its own of these places")]
    #[inline(never)]
    pub(super) fn waits_for_no_room_rarely(&self) -> bool {
        self.waits_for_no_room()
    }

    /// Whether a droppable put that no link took answers its drop, which a peer's then goes on past
    /// (`Self::past_its_drop`): where the queue profile tells it (`HeldDrop::tells`), and in a session
    /// its program drives, which waits for no room and makes again what it was refused.
    #[cfg(all(
        feature = "push",
        any(
            wz_place_turns,
            wz_lock_turns,
            wz_held_turns,
            wz_keeps_puts,
            wz_one_link,
            all(feature = "publish-targets", wz_promises)
        )
    ))]
    pub(super) fn tells_drop(&self) -> bool {
        self.held_drop.tells() || self.program_drives()
    }

    /// What a droppable put dropped for want of room answers its caller (`Self::tells_drop`).
    #[cfg(all(
        feature = "push",
        any(wz_one_link, all(feature = "publish-targets", wz_promises))
    ))]
    pub(super) fn dropped_for_room(&self) -> Result<usize, wz_capi_port::FanoutError> {
        if self.tells_drop() {
            Err(wz_capi_port::FanoutError::HeldConduit)
        } else {
            Ok(0)
        }
    }

    /// `wait_us`, a droppable put's wait for room behind another sender, or as much of it as the
    /// link of the face at place `at` states for a message on it (`link-times`); as the least of
    /// what any face's link states where every face is asked together (`None`).
    #[cfg(any(
        wz_behind_waiters,
        wz_held_turns,
        all(wz_place_turns, not(wz_one_link))
    ))]
    pub(super) fn at_most_stated(&self, at: Option<usize>, wait_us: u64) -> u64 {
        #[cfg(all(feature = "link-times", wz_held_waits))]
        {
            let stated = match at {
                Some(at) => self
                    .direct
                    .get(at)
                    .and_then(|face| face.stated_send_wait_us()),
                None => self
                    .direct
                    .iter()
                    .filter_map(|face| face.stated_send_wait_us())
                    .min(),
            };
            stated.map_or(wait_us, |stated_us| wait_us.min(stated_us))
        }
        #[cfg(not(all(feature = "link-times", wz_held_waits)))]
        {
            let _ = at;
            wait_us
        }
    }

    /// Whether a send `reliable` under `congestion` is dropped on a link with no room for it:
    /// one the queue's `droppable` policy lets drop (`TxQueueConf::drops`), whoever drives the
    /// session.
    #[cfg(feature = "push")]
    pub(super) fn drops(
        &self,
        reliable: bool,
        congestion: wz_session_core::qos::CongestionControl,
    ) -> bool {
        self.droppable.get().drops(reliable, congestion) && !self.comes_back()
    }

    /// Whether the program drives the session over its own transport: opened with
    /// `OpenUntil::DialBegun`, its links stepped by the program's own calls on its drive thread.
    #[cfg(feature = "app-transport")]
    pub(super) fn program_drives(&self) -> bool {
        self.program_drive
            .drives
            .load(core::sync::atomic::Ordering::Relaxed)
    }

    /// `false` in a build without the program's transport: a session its program drives runs over
    /// the host's links, whose room the host's stack makes whatever the program's steps, so a
    /// wait for it ends without them and its sends wait as those of a session the library drives.
    #[cfg(not(feature = "app-transport"))]
    pub(super) fn program_drives(&self) -> bool {
        false
    }

    /// Whether the read whose callback asks is a step the program makes on its own cycle
    /// (`Session::step_once`), which returns at once whatever a peer does, so a reply there waits for no
    /// room. Asked on the session's reader alone (`Self::reads_here`). Where threads call the session it
    /// is one that no read task serves, as a step beside a task is refused; a task being stopped serves
    /// it until its last callback returned.
    #[cfg(wz_replies_wait)]
    pub(super) fn steps_for_program(&self) -> bool {
        #[cfg(feature = "threads")]
        {
            let run = self.reader_run.load(core::sync::atomic::Ordering::Acquire);
            run & (super::TASK_RUNS | super::STOPS) == 0
        }
        #[cfg(not(feature = "threads"))]
        {
            self.deliveries.steps()
        }
    }

    /// Whether the calling thread is the session's reader: it sits in the reader's seat, or it
    /// hands out what a read read, its callbacks' sends among them, which a read that leads its
    /// pass does after it stood up from the seat (`leader_seat`). Asked on every put
    /// (`Self::chain_sender`, `Self::waits_for_no_room`), so the thread's word is read once for
    /// the seat and the deliveries both, and the deliveries answer inline
    /// (`Deliveries::delivers_as`).
    #[inline(always)]
    #[cfg(wz_room_asks)]
    pub(super) fn reads_here(&self) -> bool {
        let me = super::seat::this_thread();
        self.seat.sits(me) || self.deliveries.delivers_as(me)
    }

    /// [`Self::reads_here`] asked off a put's way, by a pass that found a wait ahead of it
    /// (`Self::passes_over`): the deliveries' one body out of line, where each of the many sends
    /// that inline the pass would carry the inlined one.
    #[cfg(wz_behind_waiters)]
    fn reads_here_rarely(&self) -> bool {
        self.seat.sits_here() || self.deliveries.delivers_here()
    }

    /// The most waits a send makes while links alone hold it `wait_us`: one after each reading of what
    /// their peers took, and one more for each look at the KeepAlives, which ends a wait where it falls,
    /// the first due as the wait begins.
    #[cfg(all(
        test,
        feature = "push",
        feature = "listen",
        feature = "group",
        feature = "multicast-beside-unicast",
        wz_face_places,
        wz_peer_progress
    ))]
    pub(crate) fn most_waits(wait_us: u64) -> u64 {
        #[cfg(wz_keeps_between)]
        let looks = {
            let units = u64::from(super::direct::SessionDue::<L, C, Abi>::KEEP_LOOK);
            wait_us.div_euclid(units << 10).saturating_add(1)
        };
        #[cfg(not(wz_keeps_between))]
        let looks = {
            let _ = wait_us;
            0
        };
        RESTS_READ.saturating_add(looks)
    }

    /// Have `on` name the room of the group in row `at`, by the socket it sends by or the link of the
    /// program's it runs over: whether a wait on it ends as the group has room. Not where the stack's
    /// waits end before that room comes (`LinkWaits::parks_for_room`). What the group's link keeps of
    /// what its socket refused waits for the same room, and the send that waited offers it first.
    #[cfg(all(feature = "group", wz_send_waits, not(wz_one_link)))]
    fn names_group(&self, at: usize, on: &mut Owing) -> bool {
        let room = (self.rooms.room_of(at)).filter(|&on| self.rooms.parks_for_room(on));
        room.is_some_and(|room| names(on, wz_runtime_coop::session_drive::LinkWait::room(room)))
    }

    /// [`Self::names_group`] for each group of `waited`, beside what `owing` names of its links: whether
    /// a wait on them ends as any of `waited` may have room. No wait ends at the slot of a link that owes
    /// nothing.
    #[cfg(all(
        feature = "group",
        wz_send_waits,
        not(any(wz_one_link, wz_behind_waiters))
    ))]
    fn names_groups(
        &self,
        core: &EngineState<L, C, Abi>,
        waited: &DroppedOn,
        owing: &mut Owing,
    ) -> bool {
        if !self.joins_groups {
            return true;
        }
        let links_owe = !owing.is_empty();
        let mut groups = 0_usize;
        let mut named = true;
        let mut links = false;
        for at in (0..crate::arena::MAX_FACE_SETS).filter(|&at| waited.contains(at)) {
            if core.faces.kind(at) == Some(FaceKind::Group) {
                groups = groups.saturating_add(1);
                named &= self.names_group(at, owing);
            } else {
                links = true;
            }
        }
        groups == 0 || named && (links_owe || !links)
    }

    /// Wait where no other thread sends, with nothing of the session or of any face held, within
    /// `left_us`, on the stack's own waits, whose time is the session's clock: for the links that owe
    /// their stack (`owing`) to take bytes, or, where none owes, for the slot the send lacks. A link's
    /// readiness to be written is reported only once its stack takes a share of what it holds, below which the link would
    /// wait on its stack long after it could take bytes: past the look the waiter has every link
    /// write what it owes itself, as far as each stack takes it now, so a slot a stack took the
    /// bytes of is back. Where nothing names a wait, a tick passes, as nothing names the release.
    ///
    /// The look is the send's whole wait left, for room on every link that owes at once: a face whose peer reads again while another's
    /// stays full ends the wait there, and the pass after it gives the send's window back, where a
    /// wait on the first link alone would spend the window to its end and expire the send. Input
    /// ends it too, while the link has room to read it ahead
    /// (`LinkSupervisor::owing_waits`): no read runs beside the send, so the peer's leaving is
    /// found by the wait alone.
    #[cfg(all(wz_send_waits, not(any(wz_one_link, wz_behind_waiters))))]
    fn look_for_room(&self, waited: &DroppedOn, owing: Owing, left_us: u64) {
        // A link that paces its fragments frees its room at the due of the frame it keeps first,
        // which no wait below ends at: under the policy a look is a millisecond at most.
        #[cfg(feature = "fragment-pacing")]
        let left_us = match self.live() {
            Some(core) if core.0.engine.policy.datagram_fragment_pacing() => left_us.min(1_000),
            _ => left_us,
        };
        #[cfg(feature = "group")]
        let mut owing = owing;
        #[cfg(feature = "group")]
        let left_us = match self.live() {
            Some(core) if !self.names_groups(&core.0, waited, &mut owing) => left_us.min(1_000),
            _ => left_us,
        };
        #[cfg(all(test, feature = "listen", feature = "push"))]
        self.takes.slot_wait(
            (0..crate::arena::MAX_FACE_SETS)
                .filter(|&at| waited.contains(at))
                .count(),
            wz_runtime_coop::session_drive::wait_ms(left_us),
        );
        if !owing.is_empty() {
            #[cfg(all(test, feature = "std", feature = "app-transport", feature = "group"))]
            if super::passed_in_the_world(self.rooms.waits(), &owing, left_us).is_some() {
                return;
            }
            self.rooms.waits().wait(&owing, left_us);
            return;
        }
        // The input of a face names nothing this send waits for: the read of it may stand behind
        // this very thread, and its input would end each wait at once.
        let _ = waited;
        super::wait_owed(self.rooms.waits(), None, left_us);
    }
}

/// What a wait that reads on holds beside the links of its session (`HeldLinks`), from the look that
/// named its input to the wait's end: what the session's groups receive by, each by its place. An end of
/// one meanwhile goes on, and the last holder closes the socket.
#[cfg(wz_holds_reads)]
struct HeldReads<'s, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
{
    of: &'s Session<L, C, Abi>,
    groups: wz_session_core::handed::FaceSlots<{ crate::arena::FACE_SLOT_WORDS }>,
}

#[cfg(wz_holds_reads)]
impl<'s, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    HeldReads<'s, L, C, Abi>
{
    /// Nothing yet, for a wait of the session `of`.
    const fn none(of: &'s Session<L, C, Abi>) -> Self {
        Self {
            of,
            groups: wz_session_core::handed::FaceSlots::none(0),
        }
    }

    /// Hold what the group at place `at` receives by until this goes: whether it is held.
    fn hold(&mut self, at: usize) -> bool {
        if !self.groups.contains(at) {
            if !self.of.hold_read(at) {
                return false;
            }
            self.groups.insert(at);
        }
        true
    }
}

#[cfg(wz_holds_reads)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for HeldReads<'_, L, C, Abi>
{
    fn drop(&mut self) {
        let mut from = 0;
        while let Some(at) = self.groups.next_from(from) {
            from = at.saturating_add(1);
            self.of.let_go_read(at);
        }
    }
}

/// Have `on` name `wait`, with what it names of the same link already, one place of it left for the
/// bell where there is one: whether it does.
#[cfg(any(
    wz_reads_on,
    all(wz_behind_waiters, wz_runtime_link_owes),
    all(feature = "group", wz_send_waits, not(wz_one_link))
))]
fn names(on: &mut Owing, wait: wz_runtime_coop::session_drive::LinkWait) -> bool {
    if let Some(named) = on.iter_mut().find(|named| named.on == wait.on) {
        named.input |= wait.input;
        named.room |= wait.room;
        return true;
    }
    #[cfg(wz_behind_waiters)]
    if on.len().saturating_add(1) >= NAMED_WAITS {
        return false;
    }
    on.push(wait).is_ok()
}

#[cfg(all(test, wz_send_waits, wz_send_legs, not(wz_one_link)))]
mod tests {
    use super::{LegFate, SendWait, Spending};
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::policy::KeepAlivePace::{self, Tick};
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::session_init_params::TxQueueConf;
    use wz_session_core::tx_deadline::PushDeadline;

    /// zenoh-pico's keep-alive, three in a lease.
    #[cfg(any(feature = "push", not(feature = "link-settings")))]
    const PICO: wz_session_core::session_init_params::KeepAliveConf =
        wz_session_core::session_init_params::KeepAliveConf::PICO;

    /// A droppable message's wait is one: what it waited behind another's is spent of what it waits
    /// for itself, and a wait that did not begin before is whole. Turned red by a wait of its own at
    /// each place it waits.
    #[cfg(all(feature = "push", wz_behind_waiters))]
    #[test]
    fn a_droppable_message_waits_once_in_all() {
        let wait = super::DropWait::new();
        assert_eq!(wait.left_us(100, 1_000), 100, "it begins");
        assert_eq!(wait.left_us(100, 1_060), 40);
        assert_eq!(wait.start_us(1_070), 1_000, "of its own room next");
        assert_eq!(wait.left_us(100, 1_080), 20, "and of a turn after it");
        let spent = super::DropWait::new();
        assert_eq!(spent.left_us(100, 0), 100, "at the clock's start too");
        assert_eq!(spent.left_us(100, 101), 0);
        assert_eq!(spent.left_us(100, 9_000), 0);
    }

    /// A turn on a held place, or on the held send lock, is of the message's one wait, and is a look where less of it is left:
    /// none in a message that waits for nothing. Turned red by a turn of a whole wait of its own, or
    /// by one that gives up beside a write that is ending.
    #[cfg(all(
        feature = "push",
        wz_behind_waiters,
        any(wz_place_turns, wz_lock_turns)
    ))]
    #[test]
    fn a_turn_is_of_a_droppable_messages_one_wait() {
        const LOOK_US: u64 = wz_runtime_coop::session_drive::LOOK_US;
        let whole_us = 10 * LOOK_US;
        let wait = super::DropWait::new();
        assert_eq!(wait.turn_us(whole_us, 1_000), whole_us, "it begins");
        assert_eq!(wait.turn_us(whole_us, 1_000 + 4 * LOOK_US), 6 * LOOK_US);
        assert_eq!(wait.left_us(whole_us, 1_000 + 4 * LOOK_US), 6 * LOOK_US);
        assert_eq!(wait.turn_us(whole_us, 1_000 + 20 * LOOK_US), LOOK_US);
        assert_eq!(super::DropWait::new().turn_us(0, 1_000), 0);
    }

    /// Each send is given a name of its own, marked as one the count gave, in a build of one
    /// thread too. Turned red by an arm of `next_sender` that does not count, on which a second
    /// send goes on with the first one's kept chain.
    #[test]
    fn each_send_is_named_apart() {
        for one_thread in [false, true] {
            let count = super::AtomicU64::new(0);
            let names = [(); 3].map(|()| super::next_sender(&count, one_thread));
            let marked = super::NAMED_SENDER;
            assert_eq!(names, [marked, marked | 1, marked | 2]);
        }
    }

    /// A queue whose blocking message waits 2000 us in all and a droppable one 100 us, extended
    /// up to 1000 us over its fragments, with the no-progress window `no_progress_us`.
    fn queue(no_progress_us: Option<u64>) -> TxQueueConf {
        TxQueueConf {
            wait_before_close_us: 2_000,
            wait_before_drop_us: 100,
            max_wait_before_drop_fragments_us: 1_000,
            no_progress_us,
            ..TxQueueConf::of_snapshot(&SessionPolicy::defaults(), &SessionLimits::BUILD)
        }
    }

    /// The deadline of `wait` under the queue `conf` in a session of the lease `lease_ms`, zenoh-pico's
    /// keep-alive paced by `pace`.
    fn deadline(
        wait: &SendWait,
        conf: &TxQueueConf,
        lease_ms: u64,
        pace: KeepAlivePace,
    ) -> PushDeadline {
        let _ = pace;
        wait.deadline(
            conf,
            || lease_ms,
            #[cfg(not(feature = "link-settings"))]
            || PICO.lease_left_us(lease_ms, pace),
        )
    }

    /// How long `spending` has left on a link of the lease `lease_ms` that states no time, the
    /// keep-alive as [`deadline`]'s.
    #[cfg(feature = "push")]
    fn left_under(spending: &Spending, lease_ms: u64, pace: KeepAlivePace) -> u64 {
        #[cfg(feature = "link-settings")]
        return spending.left_on(
            PICO.lease_left_us(lease_ms, pace),
            #[cfg(feature = "link-times")]
            None,
            #[cfg(feature = "link-times")]
            None,
        );
        #[cfg(not(feature = "link-settings"))]
        {
            let _ = (lease_ms, pace);
            spending.left_us()
        }
    }

    /// A blocking send's wait under a window of 500 us, read at the first pass that found no room
    /// at 10 us, as `until_room` reads it.
    fn windowed(wait: &SendWait) -> Spending {
        let mut spending = Spending::new(deadline(wait, &queue(Some(500)), 60_000, Tick), 10);
        spending.after_pass(10, wait);
        spending
    }

    /// A face whose link states its own window waits within it, counted from the last pass in which
    /// something of the message left, in place of the session's, and its own whole wait counted
    /// from the first pass; a face that states neither waits as the session's. Turned red by a
    /// face's window counted from the first pass, or read over by the session's.
    #[cfg(feature = "link-times")]
    #[test]
    fn a_faces_own_window_counts_from_the_last_progress() {
        let wait = SendWait::of(false);
        wait.kept(None, Some(1));
        let mut spending = windowed(&wait);
        /// What a lease longer than every wait here leaves.
        const LEFT: u64 = 60_000_000;
        assert_eq!(
            spending.left_on(LEFT, None, None),
            spending.left_us(),
            "CONTROL"
        );
        assert_eq!(
            spending.left_on(LEFT, None, Some(200)),
            200,
            "its own window"
        );
        wait.kept(Some(1), Some(2));
        spending.after_pass(310, &wait);
        assert_eq!(
            spending.left_on(LEFT, None, Some(200)),
            200,
            "whole again from the pass that moved"
        );
        wait.kept(Some(2), Some(2));
        spending.after_pass(460, &wait);
        assert_eq!(spending.left_on(LEFT, None, Some(200)), 50);
        assert_eq!(
            spending.left_on(LEFT, Some(400), Some(1_000)),
            0,
            "its own whole wait, from the first pass at 10"
        );
        assert_eq!(
            spending.left_on(500, Some(5_000), Some(1_000)),
            50,
            "what its lease leaves, from the first pass at 10, over a longer wait it states"
        );
    }

    /// The wait of a put's groups goes on from the pass made before it was: the time it began, the
    /// furthest chain kept and that a group took it. Turned red by a wait made anew without one of them.
    #[cfg(all(wz_face_places, wz_behind_waiters, feature = "group", feature = "push"))]
    #[test]
    fn the_wait_of_a_puts_groups_goes_on_from_the_pass_before_it() {
        let began = super::DropWait::carrying(8);
        assert_eq!(
            began.left_us(100, 1_000),
            100,
            "it begins at the first pass"
        );
        let wait = SendWait::of(true).after_first(Some(&began), true, Some(3));
        assert_eq!(wait.began.left_us(100, 1_060), 40, "one wait in all");
        assert_eq!(wait.sent.get(), 3, "the furthest chain");
        assert!(wait.left.get(), "something of the put left");
        assert_eq!(
            wait.answer(Err(wz_capi_port::FanoutError::HeldConduit)),
            Ok(0),
            "a group took it"
        );
        let none = SendWait::of(false).after_first(None, false, None);
        assert_eq!(none.sent.get(), 0);
        assert!(!none.left.get(), "nothing left on the first pass");
        assert_eq!(none.began.left_us(100, 5_000), 100, "none had begun");
    }

    /// Two faces keep a chain of the send's each, and only the second's goes on, below the first's
    /// furthest: the window is whole again, as something of the message left. Red if the window
    /// is read off the furthest chain alone.
    #[test]
    fn a_window_is_whole_again_when_only_the_second_face_goes_on() {
        let wait = SendWait::of(false);
        wait.kept(None, Some(5));
        wait.kept(None, Some(1));
        let mut spending = windowed(&wait);
        assert_eq!(spending.left_us(), 500, "the window, not the whole wait");
        wait.kept(Some(5), Some(5));
        wait.kept(Some(1), Some(1));
        spending.after_pass(410, &wait);
        assert_eq!(spending.left_us(), 100, "neither went on: the window runs");
        wait.kept(Some(5), Some(5));
        wait.kept(Some(1), Some(2));
        spending.after_pass(420, &wait);
        assert_eq!(
            spending.left_us(),
            500,
            "the second went on: the window is whole"
        );
    }

    /// A face whose link took what was left of the send's leg while another still has no room is
    /// something of the message leaving: the window is whole again. Red if only a kept chain's
    /// fragments count.
    #[test]
    fn a_window_is_whole_again_when_a_face_takes_its_leg() {
        let wait = SendWait::of(false);
        let mut spending = windowed(&wait);
        spending.after_pass(400, &wait);
        assert_eq!(spending.left_us(), 110);
        wait.answered(LegFate::Took, None, || None);
        spending.after_pass(450, &wait);
        assert_eq!(spending.left_us(), 500);
    }

    /// A face whose link is down took nothing of the leg, though the publish skips it as it passes
    /// a face that took it (`leg_failure`): the window is not given back, and the wait ends at it.
    /// CONTROL: a face that took its leg on the same pass gives it back. Red if a send to a link
    /// that is down reads as a leg taken.
    #[test]
    fn a_face_whose_link_is_down_gives_the_window_nothing_back() {
        use wz_session_core::send_wire_error::SendWireError;
        let wait = SendWait::of(false);
        let mut spending = windowed(&wait);
        let down = LegFate::of(&Err(SendWireError::TransportUnavailable));
        assert_eq!(down, LegFate::TookNothing);
        wait.answered(down, Some(4), || Some(4));
        spending.after_pass(400, &wait);
        assert_eq!(
            spending.left_us(),
            110,
            "a link that is down gave nothing back"
        );
        wait.answered(down, None, || None);
        spending.after_pass(510, &wait);
        assert_eq!(spending.left_us(), 0, "the wait ends at its window");

        let control = SendWait::of(false);
        let mut taken = windowed(&control);
        control.answered(LegFate::of(&Ok(())), None, || None);
        taken.after_pass(400, &control);
        assert_eq!(
            taken.left_us(),
            500,
            "CONTROL: a leg taken gives the window back"
        );
    }

    /// With nothing of the message leaving on any face, the wait ends at its window, the whole wait
    /// far from spent, and a reading does not count a face's going on twice. Red if a pass with no
    /// face going on gives the window back, or the window does not bound the wait.
    #[test]
    fn a_wait_with_no_face_going_on_ends_at_its_window() {
        let wait = SendWait::of(false);
        wait.kept(None, Some(3));
        wait.kept(None, Some(2));
        let mut spending = windowed(&wait);
        for at in [110, 210, 310, 410] {
            wait.kept(Some(3), Some(3));
            wait.kept(Some(2), Some(2));
            wait.kept(None, None);
            spending.after_pass(at, &wait);
        }
        assert_eq!(spending.left_us(), 100);
        spending.after_pass(510, &wait);
        assert_eq!(
            spending.left_us(),
            0,
            "spent at the window, 1500 us of the whole left"
        );
    }

    /// Going on never buys the whole wait back: a face going on every pass still ends at the
    /// whole wait. Red if progress gives back the whole wait.
    #[test]
    fn a_wait_whose_faces_go_on_ends_at_its_whole_wait() {
        let wait = SendWait::of(false);
        let mut spending = windowed(&wait);
        for (sent, at) in [(1, 410), (2, 810), (3, 1_210), (4, 1_610), (5, 2_010)] {
            wait.kept(Some(sent - 1), Some(sent));
            spending.after_pass(at, &wait);
        }
        assert_eq!(spending.left_us(), 0);
    }

    /// The wait for the rest of a begun put's chains reads neither the queue's `wait_before_close`
    /// nor its no-progress window: it lasts as long as something of the put leaves within each
    /// lease, and ends a whole lease after the last of it did. Turned red by a wait that ends at
    /// the put's own deadline, which would cut a chain its link began, or by one nothing ends.
    #[cfg(wz_promises)]
    #[test]
    fn a_wait_to_the_end_ends_only_a_lease_after_the_last_fragment_left() {
        let wait = SendWait::of(false);
        wait.go_to_the_end();
        let mut spending = Spending::new(deadline(&wait, &queue(Some(500)), 60, Tick), 0);
        for (sent, at) in [(1, 50_000), (2, 100_000), (3, 150_000)] {
            wait.kept(Some(sent - 1), Some(sent));
            spending.after_pass(at, &wait);
            assert_eq!(spending.left_us(), 60_000, "whole again at {at}");
        }
        spending.after_pass(209_999, &wait);
        assert_eq!(spending.left_us(), 1);
        spending.after_pass(210_000, &wait);
        assert_eq!(spending.left_us(), 0, "a lease with nothing leaving");
    }

    /// A wait that turns into one to the end is read anew: the deadline read next is the one to the
    /// end, however little of the message's own was left, and the turn is told until it is read and
    /// not after. Turned red by a spent wait that stays spent once its put was begun, or by a turn
    /// that no later pass is the last after.
    #[cfg(wz_promises)]
    #[test]
    fn a_wait_that_turns_to_the_end_is_read_anew_once() {
        let wait = SendWait::of(false);
        let mut spending = windowed(&wait);
        spending.after_pass(5_000, &wait);
        assert_eq!(spending.left_us(), 0, "CONTROL: the message's own is spent");
        assert!(!wait.turned_to_the_end());
        wait.go_to_the_end();
        assert!(wait.turned_to_the_end());
        let spending = Spending::new(deadline(&wait, &queue(Some(500)), 60, Tick), 5_000);
        assert_eq!(spending.left_us(), 60_000, "a whole lease");
        assert!(!wait.turned_to_the_end(), "read once");
    }

    /// Without the window a blocking send waits its whole `wait_before_close`, never past the
    /// lease; a droppable one its `wait_before_drop`, extended by the fragments of the furthest
    /// chain alone. Red if the lease no longer bounds the wait, or a droppable wait is extended by
    /// a face that went on below the furthest chain.
    #[cfg(feature = "push")]
    #[test]
    fn a_wait_without_the_window_is_the_whole_wait_or_the_drop_wait() {
        use wz_session_core::policy::KeepAlivePace::AfterLastSend;
        use wz_session_core::policy_binding::PolicyValue;

        let blocking = SendWait::of(false);
        let whole = Spending::new(deadline(&blocking, &queue(None), 60_000, Tick), 0);
        assert_eq!(left_under(&whole, 60_000, Tick), 2_000);
        let leased = [Tick, AfterLastSend].map(|pace| {
            let spending = Spending::new(deadline(&blocking, &queue(None), 3, pace), 0);
            left_under(&spending, 3, pace)
        });
        assert_eq!(
            leased,
            [Tick, AfterLastSend].map(|pace| match pace.in_build() {
                Tick => 1_000,
                AfterLastSend => 2_000,
            }),
            "what a lease of 3 ms leaves past the silence of each pace bounds the wait"
        );

        let droppable = SendWait::of(true);
        let mut drop = Spending::new(deadline(&droppable, &queue(Some(50)), 60_000, Tick), 0);
        drop.after_pass(0, &droppable);
        assert_eq!(drop.left_us(), 100, "the window bounds no droppable wait");
        droppable.kept(None, Some(1));
        droppable.kept(None, None);
        drop.after_pass(0, &droppable);
        assert_eq!(
            drop.left_us(),
            300,
            "100 extended by 200 for the fragment out"
        );
        droppable.kept(Some(1), Some(1));
        droppable.kept(None, Some(1));
        drop.after_pass(0, &droppable);
        assert_eq!(drop.left_us(), 300, "no chain went past the furthest");
    }
    /// A drop told on a face (`FanoutError::HeldConduit`), a face's spent wait, a link's refusal
    /// and a link with no room (`FanoutError::NoRoom`) are told while no face's link took the
    /// message, one with no room or one that took nothing among them. Once a face's link took it,
    /// a drop, a refusal and a lost link are answered as sent, as zenoh-pico reads none of its
    /// peers' writes, and a want of room only a message that may not be dropped comes to as taken
    /// in part. Turned red by an answer that tells every drop, or by one that hides an expiry.
    #[cfg(all(feature = "push", not(wz_dial_alone)))]
    #[test]
    fn a_drop_told_on_a_face_is_answered_sent_once_another_face_took_the_message() {
        use wz_capi_port::FanoutError;

        let wait = SendWait::of(true);
        wait.answered(LegFate::NoRoom, None, || None);
        wait.answered(LegFate::TookNothing, None, || None);
        assert_eq!(
            wait.answer(Err(FanoutError::HeldConduit)),
            Err(FanoutError::HeldConduit),
            "no face took it"
        );
        assert_eq!(
            wait.answer(Err(FanoutError::LinkLost)),
            Err(FanoutError::LinkLost),
            "no face took it past the lost group"
        );
        assert_eq!(
            wait.answer(Err(FanoutError::Expired)),
            Err(FanoutError::Expired),
            "no face took it within its wait"
        );
        assert_eq!(
            wait.answer(Err(FanoutError::ExceedsCapacity)),
            Err(FanoutError::ExceedsCapacity),
            "no face's link took it"
        );
        assert_eq!(
            wait.answer(Err(FanoutError::NoRoom)),
            Err(FanoutError::NoRoom),
            "no face's link had room for it"
        );
        assert_eq!(
            wait.answer(Err(FanoutError::RetriedChain)),
            Err(FanoutError::RetriedChain),
            "no face's link took the chain"
        );
        wait.answered(LegFate::Took, None, || None);
        assert_eq!(wait.answer(Err(FanoutError::HeldConduit)), Ok(0));
        assert_eq!(
            wait.answer(Err(FanoutError::LinkLost)),
            Ok(0),
            "a face took what the lost group could not"
        );
        assert_eq!(
            wait.answer(Err(FanoutError::ExceedsCapacity)),
            Ok(0),
            "a face took what another's link refused"
        );
        assert_eq!(
            wait.answer(Err(FanoutError::RetriedChain)),
            Ok(0),
            "a face took the chain another's queue is too short for"
        );
        assert_eq!(wait.answer(Ok(0)), Ok(0));
        for full in [FanoutError::Expired, FanoutError::NoRoom] {
            let wait = SendWait::of(false);
            wait.answered(LegFate::Took, None, || None);
            assert_eq!(wait.answer(Err(full)), Err(FanoutError::TookInPart));
        }
    }

    /// A message that may not be dropped is owed to every face that stands: each failure of one
    /// such face is told once another face took it, whichever came first and whatever failure of
    /// another link follows, and told as it is where none took it. A retry's refusal is answered as
    /// sent, and so is a lost link the message did not wait in: one a send that waits in place says
    /// is lost is one it waited in. The CONTROL is a message that may be dropped, answered as sent
    /// past a face's drop and refusal. A lost link never hides that a standing one missed the
    /// message. Turned red by a miss another face's taking hides (`SendWait::answer`), or by one
    /// told of a message that may be dropped.
    #[cfg(all(feature = "push", not(wz_dial_alone)))]
    #[test]
    fn a_message_owed_to_every_face_is_told_of_the_one_that_missed_it() {
        use wz_capi_port::FanoutError;

        let answered = |droppable, failed, last| {
            let wait = SendWait::of(droppable);
            wait.failed_on(Some(failed));
            wait.answered(LegFate::Took, None, || None);
            wait.failed_on(None);
            wait.answer(last)
        };
        let (held, large) = (FanoutError::HeldConduit, FanoutError::ExceedsCapacity);
        for failed in [FanoutError::Expired, FanoutError::NoRoom, held, large] {
            for last in [Ok(0), Err(failed), Err(FanoutError::LinkLost)] {
                assert_eq!(
                    answered(false, failed, last),
                    Err(FanoutError::TookInPart),
                    "{failed:?} then {last:?}"
                );
            }
            let wait = SendWait::of(false);
            wait.failed_on(Some(failed));
            assert_eq!(wait.answer(Err(failed)), Err(failed), "no face took it");
        }
        let (lost, chain) = (FanoutError::LinkLost, FanoutError::RetriedChain);
        assert_eq!(answered(false, chain, Err(chain)), Ok(0));
        let told = if cfg!(wz_in_place) {
            Err(FanoutError::LostInPart)
        } else {
            Ok(0)
        };
        assert_eq!(answered(false, lost, Err(lost)), told);
        for both in [[lost, large], [large, lost]] {
            let wait = SendWait::of(false);
            both.into_iter()
                .for_each(|failed| wait.failed_on(Some(failed)));
            wait.answered(LegFate::Took, None, || None);
            assert_eq!(
                wait.answer(Ok(0)),
                Err(FanoutError::TookInPart),
                "{both:?}: one that stands missed it as well"
            );
        }
        for failed in [held, large] {
            assert_eq!(answered(true, failed, Err(failed)), Ok(0), "CONTROL");
        }
    }

    /// No leg of a wait whose passes say nothing of theirs is counted lost: a plan's, an answer's and one
    /// behind other sends (`SendWait::says_no_leg`). The CONTROL is a wait whose passes do.
    #[cfg(all(
        feature = "link-facts",
        wz_waits_find_lost,
        not(wz_dial_alone),
        any(
            wz_plans,
            wz_replies_wait,
            all(any(wz_one_lock, wz_send_lock), wz_behind_waiters)
        )
    ))]
    #[test]
    fn a_wait_whose_passes_say_nothing_of_a_leg_counts_none_lost() {
        for (wait, unmet) in [
            (SendWait::of(false), 2),
            (SendWait::of(false).says_no_leg(), 0),
        ] {
            wait.offered(2);
            assert_eq!(wait.unmet.get(), unmet);
        }
    }

    /// A pass made to the legs a message waited on leaves one whose link neither took it, refused
    /// it nor lacked room again: the message is then told as lost in part where another link took
    /// it, on that pass or before, and as its link's loss where none did. Each other end of a leg is
    /// no loss. Turned red by a leg that says nothing and is not read (`SendWait::left_by`), or by one
    /// that says what became of it and is.
    #[cfg(all(wz_waits_find_lost, not(wz_dial_alone)))]
    #[test]
    fn a_leg_that_says_nothing_of_itself_is_a_link_that_is_gone() {
        use wz_capi_port::FanoutError;

        let took = |wait: &SendWait| {
            #[cfg(wz_send_waits)]
            wait.answered(LegFate::Took, None, || None);
            #[cfg(not(wz_send_waits))]
            wait.taken();
        };
        let found = |places: &[usize]| {
            let mut found = crate::arena::DroppedOn::none(0);
            places.iter().for_each(|at| found.insert(*at));
            found
        };
        for droppable in [false, true] {
            let wait = SendWait::of(droppable);
            wait.offered(3);
            took(&wait);
            wait.failed_on(Some(FanoutError::RetriedChain));
            assert!(!wait.left_by(&found(&[2])), "each leg said its own");
            assert!(wait.left_by(&found(&[])), "one said nothing");
            wait.offered(2);
            wait.failed_on(Some(FanoutError::LinkLost));
            wait.failed_on(None);
            assert!(wait.left_by(&found(&[1])), "a lost link is one gone");

            let none = SendWait::of(droppable);
            assert_eq!(none.answer(Ok(0)), Ok(0), "CONTROL: nothing was lost");
            none.lost.set(Some(true));
            assert_eq!(none.answer(Ok(0)), Err(FanoutError::LinkLost));
            took(&none);
            assert_eq!(none.answer(Ok(0)), Err(FanoutError::LostInPart));
        }
    }

    /// A put whose groups are all it reaches is told of a drop on one group only while no group
    /// took it, whichever row came first. A wait one group spent is told as taken in part once
    /// another took the put, as a put on faces is, whichever failure of another group follows.
    /// Turned red by rows whose took is lost as they are added (`GroupsSent::and_row`), or by an
    /// answer that tells every drop.
    #[cfg(all(
        feature = "group",
        any(feature = "multicast-beside-unicast", wz_send_lock)
    ))]
    #[test]
    fn a_drop_told_on_a_group_is_answered_sent_once_another_group_took_the_put() {
        use super::GroupsSent;
        use wz_capi_port::FanoutError;

        let held = GroupsSent::row(Err(FanoutError::HeldConduit), false);
        let took = GroupsSent::row(Ok(0), true);
        assert_eq!(GroupsSent::NONE.answer(), Ok(0), "no group");
        assert_eq!(
            held.answer(),
            Err(FanoutError::HeldConduit),
            "the one group dropped it"
        );
        for rows in [[held, took], [took, held]] {
            let mut sent = GroupsSent::NONE;
            for row in rows {
                sent.and_row(row);
            }
            assert_eq!(sent.answer(), Ok(0), "{rows:?}: another group took it");
        }
        let expired = GroupsSent::row(Err(FanoutError::Expired), false);
        assert_eq!(
            expired.answer(),
            Err(FanoutError::Expired),
            "the one group's wait was spent"
        );
        let lost = GroupsSent::row(Err(FanoutError::LinkLost), false);
        for rows in [[took, expired, lost], [lost, expired, took]] {
            let mut sent = GroupsSent::NONE;
            for row in rows {
                sent.and_row(row);
            }
            assert_eq!(sent.answer(), Err(FanoutError::TookInPart), "{rows:?}");
        }
    }

    /// A put whose groups are all it reaches is told that a group lost its link while no group
    /// took it, and answered as sent once another group took it, whichever row came first. Turned
    /// red by an answer that hides the loss where nothing took the put, or that tells it where
    /// another group did (`GroupsSent::answer`).
    #[cfg(all(
        feature = "group",
        any(feature = "multicast-beside-unicast", wz_send_lock)
    ))]
    #[test]
    fn a_lost_group_link_is_told_until_another_group_took_the_put() {
        use super::GroupsSent;
        use wz_capi_port::FanoutError;

        let lost = GroupsSent::row(Err(FanoutError::LinkLost), false);
        assert_eq!(lost.answer(), Err(FanoutError::LinkLost), "the one group");
        let took = GroupsSent::row(Ok(0), true);
        for rows in [[lost, took], [took, lost]] {
            let mut sent = GroupsSent::NONE;
            for row in rows {
                sent.and_row(row);
            }
            assert_eq!(sent.answer(), Ok(0), "{rows:?}: another group took it");
        }
    }

    /// A group beside the faces that took the put answers a drop told on a face as sent, and its
    /// own told drop is answered as sent once a face took the put; a group that took nothing moves
    /// nothing. Turned red by a group's took the faces' wait never reads (`SendWait::beside`).
    #[cfg(all(
        feature = "push",
        feature = "group",
        feature = "multicast-beside-unicast"
    ))]
    #[test]
    fn a_group_beside_the_faces_that_took_the_put_answers_a_faces_drop_as_sent() {
        use super::GroupsSent;
        use wz_capi_port::FanoutError;

        let wait = SendWait::of(true);
        let groups = wait.beside(GroupsSent::row(Err(FanoutError::HeldConduit), false));
        assert_eq!(
            wait.answer(groups.and(Ok(0))),
            Err(FanoutError::HeldConduit),
            "CONTROL: neither a group nor a face took it"
        );
        wait.answered(LegFate::Took, None, || None);
        assert_eq!(
            wait.answer(groups.and(Ok(0))),
            Ok(0),
            "a face took what the group dropped"
        );

        let wait = SendWait::of(true);
        let groups = wait.beside(GroupsSent::row(Ok(0), true));
        assert_eq!(
            wait.answer(groups.and(Err(FanoutError::HeldConduit))),
            Ok(0),
            "a group took what every face dropped"
        );
    }
}
