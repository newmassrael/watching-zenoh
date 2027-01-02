// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Pushes of one publisher on one link handed as a run
//! (`docs/design/one-message-paths.md`, R1 and R2): the read of a link keeps the bytes before the body
//! of one Push it read (`wz_session_core::pubsub::RepeatedPush`), and hands every Push that says the
//! same but for its key and its body. What the key names and which rows hear it are read as the key
//! changes, or as what it was read from does (`Session::name_repeat`), so the publishers of one link
//! are known however many they are. Where one row alone hears it, the Pushes on that key that follow
//! each other are handed by one call begun on it; where several do, each is handed by the walk that
//! hands every other record (`Session::call_pinned`).
//!
//! In a build whose threads read the links side by side (`wz_pushes_apart`) none of this takes the
//! session's lock for a key a Push says whole, nor for one told before, the keys named by an id alone
//! being kept as they are told, some of them at once (`names`): a lock taken for each Push would make a
//! convoy of the links' reads, and a peer whose keys take turns would pay for each what the first of
//! its key costs.
//!
//! What the key told of the Push kept stands on, and what forgets it where that changes:
//!
//! - the key its peer names by an id, which only the link's own records change: every record and
//!   event of the link but a Push (`PushRepeats::forget`), and a new link's records start with none;
//! - the face's link and class, which its handshake makes: an event of the link;
//! - the rows its key reaches and the key gate: the count the session's tables move as a
//!   subscriber's row is written and before it goes, and as a gate replaces another
//!   (`Session::rows_moves`);
//! - the peer naming its keys over one link: a second link that joins the face
//!   (`DirectSink::one_link`);
//! - the session standing open, asked before each run.
//!
//! Between two Pushes of a run one count is asked (`Session::runs_cut`), which every change of
//! the rows moves, and the session's close, a let-go deferred and a link joining a face move too:
//! each ends the run before its next Push, and the next run asks what it stands on again.
//!
//! A row stands where the tables wrote it until they tell that it goes, which they do before it is
//! retired, with the session held: a call is begun on it with nothing of the session held, the
//! read counted in as a reader of the count and the count unmoved ([`Session::begin_repeat`]), and a
//! row told gone waits for the readers counted in (`rows_moved`). A read team counts itself on a
//! list of the rows held in their places (`published`), which no row leaves while a reader holds
//! it. The call is ended before the next Push after the count moved, before any record read
//! otherwise, and at the frame's end, so it is never held while a callback but its own row's runs,
//! and an undeclaration waits for one callback at most, as it does for a Push read otherwise.
//!
//! The Pushes of one publisher that follow each other and begin alike up to their body's header are
//! handed in one delivery of the thread's (`Session::hand_stretch`), another header beginning the next
//! on the same call. It ends before the next Push where a let-go is deferred, so one a callback
//! defers runs as soon as that callback returned, as it does for a Push read otherwise.

use core::hint::cold_path;
#[cfg(test)]
use core::sync::atomic::Ordering;

use super::super::pinned::{FirstPin, Walk};
use super::super::registry::NOTHING_CAME;
use super::*;
use wz_capi_port::EngineCallbacks;
use wz_session_core::callbacks::SampleStretch;
use wz_session_core::link::UnitFrame;
// The keys a link's peer named by an id alone: with their texts, where a read team's thread hands them
// with no lock taken, and elsewhere by where each lies.
#[cfg(wz_pushes_apart)]
use wz_session_core::pubsub::KeptNames;
use wz_session_core::pubsub::{FrameRepeat, RepeatedPush};
#[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
use wz_session_core::pubsub::{KeyLists, PlacedName, PlacedNames, KEPT_BYTES, PLACED_NAMES_BYTES};
use wz_session_core::qos::Priority;
use wz_session_core::row_callback::{Listener, RowCall};
use wz_session_core::session_tables::{PinReach, PinnedFanOut, PinnedSubscribers};
use wz_session_core::wireexpr_resolve::ViewedParts;

/// The Push a link's read keeps: in a room of its own, the names where a read team's thread hands them
/// kept apart.
#[cfg(not(all(wz_names_kept, not(wz_pushes_apart))))]
type KeptPush = RepeatedPush;
/// The Push a link's read keeps, and in the bytes it leaves the names ([`PlacedNames`]): with a Push of
/// more than 56 bytes no name is kept, and its room is what makes the record two lines.
#[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
type KeptPush = RepeatedPush<{ KEPT_BYTES + 16 }, PLACED_NAMES_BYTES>;

/// What the name of a key told is kept by: the place of the row that alone hears it, or, by where the
/// key lies, the name itself.
#[cfg(not(all(wz_names_kept, not(wz_pushes_apart))))]
type Named = Option<usize>;
#[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
type Named = Option<PlacedName>;

/// The records of a frame not read yet, and the frame they lie in.
type Unread<'f> = (&'f [u8], UnitFrame<'f>);

/// A call begun on a subscriber's row.
type SubscriberCall<Abi> = RowCall<EntityLatched<Abi>>;

/// The lists of key ids the session and every node hold, off the one the session's tables hold.
#[cfg(all(wz_names_kept, not(wz_pushes_apart), feature = "shared-key-ids"))]
#[inline(always)]
fn key_lists<Abi: EngineCallbacks>(app: &App<Abi>) -> KeyLists<'_> {
    KeyLists::new(tables(app).shared_key_ids())
}

/// The lists of key ids every node holds, in a build whose sessions are handed none.
#[cfg(all(wz_names_kept, not(wz_pushes_apart), not(feature = "shared-key-ids")))]
#[inline(always)]
fn key_lists<Abi: EngineCallbacks>(_: &App<Abi>) -> KeyLists<'_> {
    KeyLists::default()
}

/// The Pushes of a frame behind the first of a stretch ([`Session::hand_stretch`]), each written over
/// the sample of the one before it.
struct FrameStretch<
    'a,
    'f,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    engine: &'a Session<L, C, Abi>,
    /// The row handed them, while each is handed by its callback's own loop: a machine it takes up
    /// ends the stretch.
    #[cfg(feature = "advanced")]
    looped: Option<&'a SubscriberRow<Abi>>,
    /// The count of [`Session::runs_cut`] the stretch stands on.
    cut_at: usize,
    frame: FrameRepeat<'f>,
    /// The records not handed yet, and where they are told as the stretch ends.
    after: &'f [u8],
    left: &'a mut &'f [u8],
}

impl<
        's,
        'f: 's,
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    > SampleStretch<'s> for FrameStretch<'_, 'f, L, C, Abi>
{
    #[inline(always)]
    fn next(&mut self, sample: &mut SampleRef<'s>) -> bool {
        let stands = self.engine.runs_cut() == self.cut_at;
        // A machine taken up by the row since hands the rest by its walk.
        #[cfg(feature = "advanced")]
        let stands = stands && self.looped.is_none_or(|row| row.column().is_none());
        if stands {
            if let Some(behind) = self.frame.next(self.after, sample) {
                self.after = behind;
                #[cfg(test)]
                self.engine.count_repeat(true);
                return true;
            }
        }
        cold_path();
        *self.left = self.after;
        false
    }

    // A stretch whose records are all handed ends here, asked for no other.
    #[inline(always)]
    fn more(&mut self) -> bool {
        if self.after.is_empty() {
            *self.left = self.after;
            return false;
        }
        self.engine.keep_links();
        true
    }
}

/// How a run of Pushes goes on (`Session::hand_repeats`), as the step it is handed in judges the calls
/// so far (`StepCalls`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum RunGoes {
    /// None is handed from the next on.
    Stops,
    /// The next is handed alone, and the calls are judged behind it.
    #[cfg(wz_step_ends)]
    One,
    /// Those of one key are handed in one call.
    On,
}

/// The Push a link's read keeps, with the one subscriber's row it reached.
///
/// Laid out as declared (`repr(C)`; `peer_row`, "Lines"): from the marks that end `push` on, what each
/// step reads.
#[repr(C)]
pub(crate) struct PushRepeats<Abi: EngineCallbacks> {
    /// The class the face's peer is gated by and the link it is heard through, where a Push's key was
    /// read with the session held (`read_held`): what a key is walked by with nothing of it held.
    #[cfg(wz_pushes_apart)]
    heard: (
        Option<wz_session_core::key_gate::ClassId>,
        wz_session_core::link_restriction::FaceLink,
    ),
    /// The link, where the node at its far end was still to end its initial declarations
    /// (`LinkPeer::untold_link`), read with the key.
    #[cfg(wz_samples_say_peer)]
    untold_link: u32,
    /// That node, zeros for none (`SessionZid::of_padded`). Whether it says it once it told all
    /// (`LinkPeer::until_it_ends`) is the mark of `push`.
    #[cfg(wz_samples_say_peer)]
    link_peer: [u8; wz_session_core::session_zid::ZID_MAX],
    push: KeptPush,
    /// The row of the one subscriber the key told reaches; none where several hear it, or no one.
    row: Option<NonNull<EntityLatched<Abi>>>,
    /// The count (`Session::rows_moves`) the row was reached at, and the rows of the names kept.
    reached_at: usize,
    /// How many links had joined the face as it was kept (`DirectFace::joins`).
    #[cfg(wz_face_joins)]
    joins: usize,
    /// The keys named by an id alone that were told of the Push kept last.
    #[cfg(wz_pushes_apart)]
    names: KeptNames,
    /// Whether `heard` says anything.
    #[cfg(wz_pushes_apart)]
    read_held: bool,
}

impl<Abi: EngineCallbacks> PushRepeats<Abi> {
    /// Nothing kept.
    #[inline(always)]
    pub(in crate::engine) fn new() -> Self {
        Self {
            push: KeptPush::new(),
            row: None,
            reached_at: 0,
            #[cfg(wz_pushes_apart)]
            names: KeptNames::new(),
            #[cfg(wz_samples_say_peer)]
            link_peer: [0; wz_session_core::session_zid::ZID_MAX],
            #[cfg(wz_samples_say_peer)]
            untold_link: 0,
            #[cfg(wz_pushes_apart)]
            heard: (NOTHING_CAME.1, NOTHING_CAME.2),
            #[cfg(wz_pushes_apart)]
            read_held: false,
            #[cfg(wz_face_joins)]
            joins: 0,
        }
    }

    /// `joins` links have joined the face by now: what was told before the last of them is
    /// forgotten, the peer having named its keys over it as well.
    #[cfg(wz_face_joins)]
    pub(in crate::engine) fn joined_at(&mut self, joins: usize) {
        if self.joins != joins {
            self.forget();
            self.joins = joins;
        }
    }

    /// How many links had joined the face when what is kept was last judged by it ([`Self::joined_at`]).
    #[cfg(wz_face_joins)]
    pub(in crate::engine) fn joins(&self) -> usize {
        self.joins
    }

    /// Keep what the link of `face` says of each sample as `core` tells it ([`Self::link_told`]).
    // Out of line: the node told would stand under the callbacks of a key that several rows hear.
    #[cfg(wz_samples_say_peer)]
    #[inline(never)]
    fn hear_link<L: CoopLinks + 'static, C: ClockSource + 'static>(
        &mut self,
        core: &EngineState<L, C, Abi>,
        face: HeldFace,
    ) {
        let peer = link_told_of(core, face);
        self.link_peer = peer.map_or(Default::default(), |peer| peer.zid.into_padded());
        self.untold_link = peer.map_or(0, |peer| peer.untold_link());
        self.push.mark(peer.is_some_and(|peer| peer.ends()));
    }

    /// What the link says of each sample: the node at its far end, and the link while that may still
    /// declare.
    #[cfg(wz_samples_say_peer)]
    fn link_told(&self) -> Option<wz_session_core::sink::LinkPeer> {
        let zid = SessionZid::of_padded(self.link_peer)?;
        let peer = wz_session_core::sink::LinkPeer::over(zid, self.untold_link);
        Some(match self.push.marked() {
            true => peer.until_it_ends(),
            false => peer,
        })
    }

    /// Whether a Push is kept, which a record may repeat.
    #[inline(always)]
    pub(in crate::engine) fn holds(&self) -> bool {
        self.push.holds()
    }

    /// Forget what was told of the Push kept: a record or event of the link that is no Push may change
    /// what its key names and what it is read by. What its own bytes say stands.
    #[inline]
    pub(in crate::engine) fn forget(&mut self) {
        self.push.unname();
        #[cfg(wz_pushes_apart)]
        {
            self.read_held = false;
        }
        self.forget_names();
    }

    /// Forget every key kept by its id.
    #[inline(always)]
    fn forget_names(&mut self) {
        #[cfg(wz_pushes_apart)]
        self.names.forget();
        #[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
        if let Some(names) = self.push.beside_mut() {
            PlacedNames(names).forget();
        }
    }

    /// Keep the Push read last, `wire`, off a frame of `reliable` and `priority`
    /// ([`RepeatedPush::learn`]).
    pub(in crate::engine) fn learn(&mut self, wire: &[u8], reliable: bool, priority: Priority) {
        self.push.learn(wire, reliable, priority);
    }
}

/// The call the Pushes of a run are handed by, begun on one subscriber's row, while there is one:
/// ended as another row's begins ([`Self::on`]) and as this drops, with no lock of the session
/// held.
struct PushRun<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    engine: &'a Session<L, C, Abi>,
    call: Option<SubscriberCall<Abi>>,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    PushRun<'a, L, C, Abi>
{
    /// No call begun.
    fn none(engine: &'a Session<L, C, Abi>) -> Self {
        Self { engine, call: None }
    }

    /// The call on `row`, begun now where the run's is on another: `None` where none begins.
    fn on(
        &mut self,
        row: NonNull<EntityLatched<Abi>>,
        reached_at: usize,
    ) -> Option<&SubscriberCall<Abi>> {
        if self
            .call
            .as_ref()
            .is_none_or(|call| call.place() != row.cast())
        {
            self.end();
            self.call = self.engine.begin_repeat(row, reached_at);
        }
        self.call.as_ref()
    }

    /// End the call, where one is begun.
    #[inline]
    fn end(&mut self) {
        if let Some(call) = self.call.take() {
            // SAFETY: the call was begun on its row (`Session::begin_repeat`) and is ended once,
            // with no lock held.
            let end = unsafe { super::finish(call) };
            self.engine.entity_call_ended(end);
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for PushRun<'_, L, C, Abi>
{
    fn drop(&mut self) {
        self.end();
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How often the subscribers' rows and the key gate moved by now, read with or without the
    /// session held.
    #[inline]
    fn rows_moves(&self) -> usize {
        #[cfg(not(wz_pushes_apart))]
        {
            self.rows_moved.now()
        }
        #[cfg(wz_pushes_apart)]
        {
            self.published.moves()
        }
    }

    /// How many events a run of Pushes ends at were told by now: each move of [`Self::rows_moves`],
    /// and what [`Self::cut_runs`] tells.
    #[inline]
    fn runs_cut(&self) -> usize {
        #[cfg(not(wz_pushes_apart))]
        {
            self.rows_moved.cuts()
        }
        #[cfg(wz_pushes_apart)]
        {
            self.published.cuts()
        }
    }

    /// Tell every run of Pushes to end before its next Push: the session closed, a let-go was
    /// deferred, or a link joined a face, each written before this is told. A run asks this one
    /// count between two Pushes, rather than each thing it stands on.
    pub(in crate::engine) fn cut_runs(&self) {
        #[cfg(not(wz_pushes_apart))]
        self.rows_moved.cut();
        #[cfg(wz_pushes_apart)]
        self.published.cut();
    }

    /// Hand the Pushes at the front of `rest`, the records of a frame of face `face` not read yet, for
    /// as long as each says what the one `repeats` keeps says but for its key and its body, until the
    /// frame's records end or `goes` answers that none is handed so from the next on, or one alone, told
    /// whether one was handed since: how many bytes those handed lie in. Each is handed with its payload
    /// named as its range of `frame`, where the link lent the records in one. The run's call ends here, so none is held as another record is read.
    pub(in crate::engine) fn hand_repeats<'f>(
        &self,
        repeats: &mut PushRepeats<Abi>,
        (rest, frame): Unread<'f>,
        (face, reliable, priority): (HeldFace, bool, Priority),
        goes: impl Fn(bool) -> RunGoes,
    ) -> usize {
        // What a judge or a clock that stamps says of one Push it does not say of the next.
        let runs = true;
        #[cfg(feature = "sample-verdict")]
        let runs = runs && self.sample_judge.is_none();
        #[cfg(feature = "stamp-received")]
        let runs = runs && !self.node_clock.view().is_stamping();
        // One thread asks a link that keeps no name for none, as one whose peer spells its keys out: read
        // here and not of each Push, so a name learned in this frame is known from the next on.
        #[cfg(wz_pushes_apart)]
        let named_before = runs;
        #[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
        let named_before = runs
            && repeats
                .push
                .beside()
                .is_some_and(|names| PlacedNames(names).any());
        let mut run = PushRun::none(self);
        let mut left = rest;
        // The arms said cold (`cold_path`) lie behind the body, so that the lines a repeat passes hold
        // what it runs. A stretch that ends at the frame's end leaves nothing to ask another of.
        while !left.is_empty() {
            // Read before what a stretch stands on: an event told after this is read between two
            // Pushes, and one told before it wrote what is asked below before it was told.
            let cut_at = self.runs_cut();
            let goes = goes(left.len() != rest.len());
            if self.shut().is_some() || goes == RunGoes::Stops {
                cold_path();
                break;
            }
            if !(runs
                && repeats.row.is_some()
                && repeats.push.repeated_by(left, reliable, priority)
                && repeats.reached_at == self.rows_moves())
            {
                cold_path();
                // No call of the run's is held while the session is, nor while another row's is made.
                run.end();
                let of = (face, reliable, priority);
                let Some(named) = repeats.push.renamed_by(left, reliable, priority) else {
                    break;
                };
                #[cfg(wz_names_kept)]
                let known = named_before && self.name_known(repeats, &mut run, face, &named);
                #[cfg(not(wz_names_kept))]
                let known = false;
                if !known {
                    let Some(after) =
                        self.name_repeat(repeats, &mut run, (left, frame), &named, of, runs)
                    else {
                        break;
                    };
                    left = after;
                    if repeats.row.is_none() {
                        if !left.is_empty() {
                            self.keep_links();
                        }
                        continue;
                    }
                }
            }
            let before = left.len();
            #[cfg(wz_step_ends)]
            let one = goes == RunGoes::One;
            #[cfg(not(wz_step_ends))]
            let one = false;
            self.hand_stretch(repeats, &mut run, cut_at, &mut left, frame, one);
            // Nothing handed: the read of the whole Push says what becomes of it.
            if left.len() == before {
                cold_path();
                break;
            }
        }
        rest.len().saturating_sub(left.len())
    }

    /// The Push kept is on the key `parts` name from here, the record's beginning with `front`, where that
    /// is an id whose name is kept, and `run`'s call is begun on the row it reaches
    /// ([`Self::begin_named`]). Whether it is; the key is else to be told by [`Self::name_repeat`], and
    /// no row is kept until it is.
    #[cfg(wz_names_kept)]
    #[inline(never)]
    fn name_known(
        &self,
        repeats: &mut PushRepeats<Abi>,
        run: &mut PushRun<'_, L, C, Abi>,
        face: HeldFace,
        (parts, front): &(ViewedParts<'_>, &[u8]),
    ) -> bool {
        #[cfg(test)]
        self.takes.names_asked.fetch_add(1, Ordering::Relaxed);
        if parts.suffix.is_some() {
            return false;
        }
        // The row kept is of the key before.
        repeats.row = None;
        let Some(call) = self.begin_named(repeats, face, parts, front) else {
            return false;
        };
        repeats.row = Some(call.place().cast());
        run.call = Some(call);
        true
    }

    /// The Push kept is on the key kept of the id `parts` name, beginning with `front`, and a call is begun on
    /// the row that key reaches, off the list the rows are told to with nothing of the session held: `None`
    /// where none is kept of it, where the rows moved since, and where that row begins no more calls.
    #[cfg(wz_pushes_apart)]
    #[inline(always)]
    fn begin_named(
        &self,
        repeats: &mut PushRepeats<Abi>,
        _: HeldFace,
        parts: &ViewedParts<'_>,
        front: &[u8],
    ) -> Option<SubscriberCall<Abi>> {
        let (key, at) = repeats.names.of(parts.id)?;
        if !repeats.push.rename(key, front) {
            return None;
        }
        // Begun while the list is held, which keeps the row until the call does.
        let reading = self.published.read();
        if reading.moves() != repeats.reached_at {
            cold_path();
            return None;
        }
        let call = reading.row_of(at)?.callback().begin();
        drop(reading);
        call
    }

    /// The Push kept is on the key kept of the id `parts` name, beginning with `front`, and a call is begun on
    /// the row that key reaches, both read in one hold of the session that changes nothing of it: `None`
    /// where none is kept of it, where the rows moved since, where that row begins no more calls, and for a
    /// session that closed. The key of a name its peer declared is read off the row `face` keeps of it. No
    /// hold is taken where no name may be kept.
    #[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
    #[inline(always)]
    fn begin_named(
        &self,
        repeats: &mut PushRepeats<Abi>,
        face: HeldFace,
        parts: &ViewedParts<'_>,
        front: &[u8],
    ) -> Option<SubscriberCall<Abi>> {
        // Read before the key they name lies where they do.
        let names = PlacedNames(*repeats.push.beside()?);
        if !names.may_hold(parts.id) {
            return None;
        }
        let live = self.live()?;
        let mut begin = || {
            if self.rows_moves() != repeats.reached_at {
                return None;
            }
            let state = &live.0;
            let declared = || {
                let row = state.faces.set(face)?;
                row.peer.subscribers().declared_key(parts)
            };
            let lists = key_lists(&state.app);
            let (key, mut at) = names.of(lists, parts.id, declared)?;
            if !repeats.push.rename(key, front) {
                return None;
            }
            let (_, row) = tables(&state.app).next_entity(&mut at)?;
            row.callback().begin()
        };
        let call = begin();
        live.into_guard().let_go_read();
        call
    }

    /// The Push kept is on the key the record at the front of `rest` names from here, where it says all
    /// else the same (`named`, [`RepeatedPush::renamed_by`]): what the key names and the rows that hear it
    /// are read together, a call begun on each. The call of a row alone is `run`'s, for the record and those
    /// behind it, where `runs` lets one call hand them; elsewhere the record is handed here
    /// ([`Self::hand_named`]). The records left to hand; `None`, with nothing handed, for a record that
    /// is no whole read of what a repeat says, and a key the peer never named or the Push kept has no
    /// room for: the read of the whole Push says what becomes of those.
    ///
    /// A key its peer declared is read off the peer's row of it, its text and the rows it reaches in one
    /// lookup, and where one row alone hears a key its call is begun there, in a hold of the session that
    /// changes nothing of it: a peer whose keys take turns pays that for each message where no name is kept
    /// ([`Self::name_known`]).
    #[inline(never)]
    fn name_repeat<'f>(
        &self,
        repeats: &mut PushRepeats<Abi>,
        run: &mut PushRun<'_, L, C, Abi>,
        (rest, frame): Unread<'f>,
        (parts, front): &(ViewedParts<'f>, &'f [u8]),
        of: (HeldFace, bool, Priority),
        runs: bool,
    ) -> Option<&'f [u8]> {
        let push = &mut repeats.push;
        let mut came = NOTHING_CAME;
        #[cfg(wz_pushes_apart)]
        if repeats.read_held {
            let (class, link) = repeats.heard;
            if push.repeated_by(rest, of.1, of.2)
                || (parts.id == 0 && push.rename(parts.suffix?, front))
            {
                repeats.row = None;
                let key = repeats.push.sample().keyexpr;
                let mut fan = PinnedFanOut::of_peer(key, class, None).through(link);
                if runs {
                    if let Some((at, call, reached_at)) = self.begin_told_alone(&mut fan) {
                        self.reached_alone(repeats, run, parts, (Some(at), call), reached_at);
                        return Some(rest);
                    }
                }
                return self.hand_named(repeats, run, (rest, frame), (&mut fan, None));
            }
        }
        let mut live = self.live()?;
        #[cfg(test)]
        self.takes.keys_named.fetch_add(1, Ordering::Relaxed);
        let told = |key: &str| push.rename(key, front);
        if !live.0.hand().push_key(of.0, parts, &mut came, told)? {
            return None;
        }
        #[cfg(wz_samples_say_peer)]
        repeats.hear_link(&live.0, of.0);
        #[cfg(wz_pushes_apart)]
        {
            (repeats.heard, repeats.read_held) = ((came.1, came.2), true);
        }
        // The row kept is of the key before.
        repeats.row = None;
        // A key a plan was read for is one its peer declared.
        #[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
        let declared = came.0.is_some();
        let key = repeats.push.sample().keyexpr;
        let mut fan = PinnedFanOut::of_peer(key, came.1, came.0).through(came.2);
        if runs {
            let rows = tables(&live.0.app);
            if let Some((at, call)) = rows.begin_alone(&mut fan, |row| row.begin()) {
                #[cfg(not(all(wz_names_kept, not(wz_pushes_apart))))]
                let named = Some(at);
                #[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
                let named = if parts.suffix.is_some() {
                    None
                } else if declared {
                    PlacedName::declared(parts.id, at)
                } else {
                    let id = (parts.id, parts.senders);
                    PlacedName::listed(key_lists(&live.0.app), id, key, at)
                };
                let reached_at = self.rows_moves();
                live.into_guard().let_go_read();
                self.reached_alone(repeats, run, parts, (named, call), reached_at);
                return Some(rest);
            }
        }
        self.hand_named(repeats, run, (rest, frame), (&mut fan, Some(live)))
    }

    /// The call begun on the one row `fan` reaches among the rows the tables told, read with nothing of
    /// the session held, with that row's place and the count of the rows' moves it was read under. `None`
    /// where it reaches none or several, and where the rows told do not say.
    #[cfg(wz_pushes_apart)]
    #[inline(always)]
    fn begin_told_alone(
        &self,
        fan: &mut PinnedFanOut<'_>,
    ) -> Option<(usize, SubscriberCall<Abi>, usize)> {
        let reading = self.published.read();
        if !reading.gate_open() {
            return None;
        }
        let (at, row) = fan.alone(reading.rows())?;
        Some((at, row.callback().begin()?, reading.moves()))
    }

    /// The Push kept is on the key `parts` name, which `call`'s row alone hears, reached when the rows had
    /// moved `reached_at` times: the row is `repeats`' and the call `run`'s, and a key named by its id alone
    /// is kept by `named`.
    #[inline(always)]
    fn reached_alone(
        &self,
        repeats: &mut PushRepeats<Abi>,
        run: &mut PushRun<'_, L, C, Abi>,
        parts: &ViewedParts<'_>,
        (named, call): (Named, SubscriberCall<Abi>),
        reached_at: usize,
    ) {
        if repeats.reached_at != reached_at {
            cold_path();
            repeats.forget_names();
        }
        #[cfg(wz_pushes_apart)]
        if let (None, Some(at)) = (parts.suffix, named) {
            let key = repeats.push.sample().keyexpr;
            repeats.names.keep(parts.id, key, at);
        }
        #[cfg(all(wz_names_kept, not(wz_pushes_apart)))]
        if let (Some(named), Some(names)) = (named, repeats.push.beside_mut()) {
            PlacedNames(names).keep(named);
        }
        #[cfg(not(wz_pushes_apart))]
        let _ = parts;
        #[cfg(not(wz_names_kept))]
        let _ = named;
        repeats.row = Some(call.place().cast());
        repeats.reached_at = reached_at;
        run.call = Some(call);
    }

    /// Hand the record at the front of `rest`, a repeat of the Push kept, to the rows `fan` reaches, no one
    /// or several, each found by the walk that finds any record's (`Self::call_pinned`): in the hold
    /// `held` that told its key or, with none, among the rows the tables told. The records left to hand, as
    /// [`Self::name_repeat`] answers.
    // Out of line: a key of one row alone passes none of it.
    #[inline(never)]
    fn hand_named<'f>(
        &self,
        repeats: &PushRepeats<Abi>,
        run: &mut PushRun<'_, L, C, Abi>,
        (rest, frame): Unread<'f>,
        (fan, held): (&mut PinnedFanOut<'_>, Option<LiveCore<'_, L, C, Abi>>),
    ) -> Option<&'f [u8]> {
        let push = &repeats.push;
        let mut sample = push.sample();
        #[cfg(wz_samples_say_peer)]
        {
            sample.link_peer = repeats.link_told();
        }
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let whole = match held {
            Some(mut held) => {
                let rows = tables_mut(&mut held.0.app);
                rows.pin(PinReach::Fan(fan), &mut calls, |row| row.begin())
            }
            #[cfg(wz_pushes_apart)]
            None => self.pin_told(fan, &mut calls),
            #[cfg(not(wz_pushes_apart))]
            None => return None,
        };
        let read = push.reads(rest, frame, &mut sample);
        #[cfg(feature = "gossip")]
        let read = read.filter(|read| !self.asks_name(read));
        let behind = read.and_then(|read| read.next(rest, &mut sample));
        #[cfg(wz_links_lent)]
        {
            sample.payload_cell = self.rx_shares.cell();
        }
        let handed = behind.is_some();
        #[cfg(feature = "stamp-received")]
        let mut stamp = None;
        #[cfg(feature = "stamp-received")]
        let handed = handed && self.stamp_received(&mut sample, &mut stamp);
        if !handed {
            cold_path();
            while calls.first().is_some() {
                run.call = calls.take();
                run.end();
            }
            return behind;
        }
        let reached = self.call_pinned(
            &mut calls,
            FirstPin::Made(whole),
            &mut Walk::Sample(&sample, fan),
            false,
        );
        #[cfg(test)]
        self.count_repeat(reached > 0);
        #[cfg(not(test))]
        let _ = reached;
        behind
    }

    /// Whether the Pushes read as `repeat` are asked one by one whether they came by another link first
    /// (`EngineHalf::heard_again`), which the read of a whole Push asks.
    #[cfg(feature = "gossip")]
    #[inline(always)]
    fn asks_name(&self, repeat: &FrameRepeat<'_>) -> bool {
        self.gateways.hears_twice() && repeat.may_be_named()
    }

    /// Hand the Pushes at the front of `left`, the first of which repeats the one `repeats` keeps, in
    /// one delivery of this thread's, or that first alone (`one`), `left` moved past those handed: it
    /// stands where none was. What the stretch stands on was asked after `cut_at` was read: the session open, no link joined, the rows
    /// unmoved. Before each Push that one count is asked, which whatever changes those moves
    /// ([`Self::runs_cut`]).
    #[inline(always)]
    fn hand_stretch<'f>(
        &self,
        repeats: &PushRepeats<Abi>,
        run: &mut PushRun<'_, L, C, Abi>,
        cut_at: usize,
        left: &mut &'f [u8],
        frame: UnitFrame<'f>,
        one: bool,
    ) {
        #[cfg(test)]
        self.takes.stretches.fetch_add(1, Ordering::Relaxed);
        let mut sample = repeats.push.sample();
        #[cfg(wz_samples_say_peer)]
        {
            sample.link_peer = repeats.link_told();
        }
        let read = repeats.push.reads(left, frame, &mut sample);
        #[cfg(feature = "gossip")]
        let read = read.filter(|read| !self.asks_name(read));
        let Some(frame) = read else {
            cold_path();
            return;
        };
        let Some(call) = repeats.row.and_then(|row| run.on(row, repeats.reached_at)) else {
            cold_path();
            return;
        };
        // SAFETY: the call was begun on its row (`Self::begin_repeat`) and does not end before this
        // returns; nothing writes a row's record after it is declared.
        let entity = unsafe { call.row() };
        let Listener::Samples(row) = entity.callback() else {
            cold_path();
            return;
        };
        // The pool the record lies in is named, with a payload or none: which of its buffers it is, and
        // whether the links have another, is asked by a callback that keeps the payload.
        #[cfg(wz_links_lent)]
        {
            sample.payload_cell = self.rx_shares.cell();
        }
        // A let-go owed already waits for this delivery's end, which a second Push would put off.
        let one = one || self.deliveries.owes();
        // A side subscription, and a row whose callbacks share a machine, are handed each sample
        // by its own walk; any other row's callback is handed the stretch in one call of its own.
        #[cfg(feature = "advanced")]
        let each_alone = row.sink.column_route().is_some() || row.column().is_some();
        #[cfg(not(feature = "advanced"))]
        let each_alone = false;
        let after = *left;
        let next = FrameStretch {
            engine: self,
            #[cfg(feature = "advanced")]
            looped: (!each_alone).then_some(row),
            cut_at,
            frame,
            after,
            left,
        };
        // A read a callback makes reads nothing, as in the hand-out of every other record.
        self.deliveries.within(|| {
            #[cfg(test)]
            {
                self.takes.repeat_deliveries.fetch_add(1, Ordering::Relaxed);
            }
            if each_alone || one {
                return self.hand_apart((entity, row), &mut sample, next, one);
            }
            row.hand_each(&mut sample, next);
        });
    }

    /// Hand each Push of the stretch `next` to the subscriber `row`, the record of the row `entity`, by
    /// itself (`Self::hand_subscriber`): the first and no other for `one`.
    #[cold]
    #[inline(never)]
    fn hand_apart<'s, 'f: 's>(
        &self,
        (entity, row): (&EntityLatched<Abi>, &SubscriberRow<Abi>),
        sample: &mut SampleRef<'s>,
        mut next: FrameStretch<'_, 'f, L, C, Abi>,
        one: bool,
    ) {
        while next.next_apart(sample) {
            self.hand_subscriber(entity, row, sample);
            if one {
                // Told as one more event, a count no other asking answers.
                next.cut_at = next.cut_at.wrapping_sub(1);
            }
            if !next.more() {
                break;
            }
        }
    }

    /// A let-go owed by another thread's delivery until what this hands back is dropped.
    #[cfg(all(test, feature = "std", feature = "threads", wz_owed_let_go))]
    pub(crate) fn owe_let_go(&self) -> impl Sized + '_ {
        self.deliveries.owe()
    }

    /// Count one Push handed as a repeat, to a subscriber or, where it `reached` none, to no one.
    #[cfg(test)]
    fn count_repeat(&self, reached: bool) {
        let takes = &self.takes;
        let push = wz_session_core::driver_loop::RecordKind::Push as usize;
        for (count, counts) in [
            (&takes.repeats, true),
            (&takes.record_hands[push], true),
            (&takes.pinned_samples, reached),
            (&takes.pinned_lent, reached),
        ] {
            count.fetch_add(usize::from(counts), Ordering::Relaxed);
        }
    }

    /// Begin a call on the subscriber's row at `row`, reached when the rows had moved
    /// `reached_at` times, with nothing of the session held: `None` where they moved since, where
    /// the session closed, and where the row begins no more calls.
    // Out of line: once a run.
    #[inline(never)]
    fn begin_repeat(
        &self,
        row: NonNull<EntityLatched<Abi>>,
        reached_at: usize,
    ) -> Option<SubscriberCall<Abi>> {
        if self.shut().is_some() {
            cold_path();
            return None;
        }
        #[cfg(not(wz_pushes_apart))]
        let reading = self.rows_moved.read();
        #[cfg(wz_pushes_apart)]
        let reading = self.published.read();
        if reading.moves() != reached_at {
            cold_path();
            return None;
        }
        // SAFETY: the count was read unmoved with the read counted in, so no row was written or
        // told gone since this one was reached, and none told gone retires before the read is
        // counted out (`RowsMoved`, or the list that names it, `PublishedRows`): the row stands
        // where it lay, read shared alone.
        let call = unsafe { row.as_ref() }.begin();
        drop(reading);
        call
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use core::mem::size_of;
    use wz_capi_port::PortCallbacks;

    /// A link holds the Push its read keeps, two words and a link count that say where it goes and
    /// whether it stands, and, where the links are read side by side, the names its peer's ids were told
    /// by: nothing that says the same for every link of the session, and no second Push for a second
    /// publisher. In one thread the names lie in the Push's room, and the whole is two lines of 64 bytes.
    /// Red on the pool of the receive buffers held here again, and on names beside the room.
    #[test]
    fn a_link_holds_its_kept_push_and_two_words() {
        let word = size_of::<usize>();
        let push = size_of::<KeptPush>();
        let all = size_of::<PushRepeats<PortCallbacks>>();
        std::println!("a link's kept Push: {all} B, {push} B of them the Push");
        let joins = if cfg!(wz_face_joins) { word } else { 0 };
        #[cfg(not(wz_pushes_apart))]
        let names = 0;
        #[cfg(wz_pushes_apart)]
        let names = size_of::<KeptNames>().next_multiple_of(word);
        let heard = if cfg!(wz_pushes_apart) { word } else { 0 };
        #[cfg(not(wz_samples_say_peer))]
        let peer = 0;
        #[cfg(wz_samples_say_peer)]
        let peer = (size_of::<SessionZid>() + size_of::<u32>()).next_multiple_of(word);
        assert!(all <= push.next_multiple_of(word) + 2 * word + joins + names + heard + peer);
        #[cfg(all(wz_names_kept, not(wz_pushes_apart), target_pointer_width = "64"))]
        assert_eq!(all, 128 + joins + peer);
    }
}
