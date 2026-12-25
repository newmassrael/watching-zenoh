// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Pushes of one publisher on one link handed as a run
//! (`docs/design/one-message-paths.md`, R1 and R2): the read of a link keeps the last few Pushes
//! it handed to one subscriber each, known again by the bytes before their bodies
//! (`wz_session_core::pubsub::RepeatedPush`), and hands a Push that begins with one's bytes to that
//! one's subscriber, whatever its body says, its call begun once for the Pushes that follow each
//! other.
//!
//! What a Push kept stands on, and what forgets it where that changes:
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
//! The Pushes of one publisher that follow each other are handed in one delivery of the thread's
//! (`Session::hand_stretch`), which ends before the next Push where a let-go is deferred, so one
//! a callback defers runs as soon as that callback returned, as it does for a Push read otherwise.

use core::hint::cold_path;
use core::sync::atomic::Ordering;

use super::*;
use wz_capi_port::EngineCallbacks;
use wz_session_core::callbacks::SampleStretch;
use wz_session_core::driver_loop::InPlaceRecord;
use wz_session_core::pubsub::{FrameRepeat, RepeatedPush};
use wz_session_core::qos::Priority;
use wz_session_core::row_callback::{Listener, RowCall};

/// How many Pushes a link's read keeps: the publishers on one link it hands runs of at once. One in
/// a build of one thread, whose sessions are sized for the least memory.
const KEPT: usize = if cfg!(feature = "threads") { 4 } else { 1 };

/// How many Pushes of one frame are read alone to be kept: past them its records are read through,
/// so a frame of more publishers than are kept costs these reads and no more.
pub(in crate::engine) const KEPT_A_FRAME: usize = KEPT;

/// A call begun on a subscriber's row.
type SubscriberCall<Abi> = RowCall<EntityLatched<Abi>>;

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
    /// The records behind the one handed last, and where they are told as the stretch ends.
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
                self.engine.count_repeat();
                return true;
            }
        }
        cold_path();
        *self.left = self.after;
        false
    }
}

/// The Pushes a link's read keeps, each with the one subscriber's row it reached.
pub(crate) struct PushRepeats<Abi: EngineCallbacks> {
    kept: [Kept<Abi>; KEPT],
    /// The count (`Session::rows_moves`) the rows kept were reached at.
    reached_at: usize,
    /// The place the next Push is kept in.
    next: u8,
    /// The place of the Push noted whose bytes its read has not told yet.
    noted: Option<u8>,
    /// The place of the Push the last record that repeated one repeated, which the next is compared
    /// with first ([`Self::find`]).
    found: u8,
    /// Whether any is kept, so a read that keeps none asks nothing more of a record.
    holds: bool,
    /// How many links had joined the face as these were kept (`DirectFace::joins`).
    #[cfg(wz_face_joins)]
    joins: usize,
}

#[cfg(all(test, feature = "std"))]
std::thread_local! {
    /// How many times a Push kept was compared with a record on this thread
    /// ([`Kept::known_by`]).
    static COMPARED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// How many times this thread compared a Push kept with a record.
#[cfg(all(test, feature = "std"))]
pub(crate) fn compared_here() -> usize {
    COMPARED.with(core::cell::Cell::get)
}

struct Kept<Abi: EngineCallbacks> {
    push: RepeatedPush,
    row: Option<NonNull<EntityLatched<Abi>>>,
}

impl<Abi: EngineCallbacks> Kept<Abi> {
    /// A place that keeps no Push.
    // Not a constant: one is copied whole from the image's read-only data wherever it is written,
    // the room of the bytes it holds none of with it.
    #[inline(always)]
    fn none() -> Self {
        Self {
            push: RepeatedPush::new(),
            row: None,
        }
    }

    /// Whether the record at the front of `rest`, on a frame of `reliable` and `priority`, repeats
    /// this Push.
    #[inline(always)]
    fn known_by(&self, rest: &[u8], reliable: bool, priority: Priority) -> bool {
        #[cfg(all(test, feature = "std"))]
        COMPARED.with(|count| count.set(count.get().wrapping_add(1)));
        self.push.repeated_by(rest, reliable, priority)
    }
}

impl<Abi: EngineCallbacks> PushRepeats<Abi> {
    /// Nothing kept.
    #[inline(always)]
    pub(in crate::engine) fn new() -> Self {
        Self {
            #[cfg(feature = "threads")]
            kept: [Kept::none(), Kept::none(), Kept::none(), Kept::none()],
            #[cfg(not(feature = "threads"))]
            kept: [Kept::none()],
            reached_at: 0,
            next: 0,
            noted: None,
            found: 0,
            holds: false,
            #[cfg(wz_face_joins)]
            joins: 0,
        }
    }

    /// `joins` links have joined the face by now: what was kept before the last of them is
    /// forgotten, the peer having named its keys over it as well.
    #[cfg(wz_face_joins)]
    pub(in crate::engine) fn joined_at(&mut self, joins: usize) {
        if self.joins != joins {
            self.forget();
            self.joins = joins;
        }
    }

    /// How many links had joined the face when these were last judged by it ([`Self::joined_at`]).
    #[cfg(wz_face_joins)]
    pub(in crate::engine) fn joins(&self) -> usize {
        self.joins
    }

    /// Whether any Push is kept, which a record may repeat.
    #[inline(always)]
    pub(in crate::engine) fn holds(&self) -> bool {
        self.holds
    }

    /// Keep nothing: a record or event of the link that is no Push may change what those kept
    /// are read by.
    // Asked of every record that is no Push: one of a link that keeps none writes one word.
    #[inline]
    pub(in crate::engine) fn forget(&mut self) {
        self.noted = None;
        if self.holds {
            self.holds = false;
            for kept in &mut self.kept {
                kept.push.forget();
                kept.row = None;
            }
        }
    }

    /// Note the Push `record`, handed as `sample` to the one row `call` was begun on, reached when
    /// the rows had moved `reached_at` times.
    pub(in crate::engine) fn note(
        &mut self,
        record: &InPlaceRecord<'_, '_>,
        sample: &SampleRef<'_>,
        call: &SubscriberCall<Abi>,
        reached_at: usize,
    ) {
        if self.reached_at != reached_at {
            self.forget();
            self.reached_at = reached_at;
        }
        self.noted = None;
        let Some(kept) = self.kept.get_mut(usize::from(self.next)) else {
            return;
        };
        if kept.push.note(record, sample) {
            kept.row = Some(call.place().cast());
            self.noted = Some(self.next);
        }
    }

    /// The Push noted lay in `wire`.
    pub(in crate::engine) fn keep(&mut self, wire: &[u8]) {
        let Some(at) = self.noted.take() else {
            return;
        };
        let Some(kept) = self.kept.get_mut(usize::from(at)) else {
            return;
        };
        if kept.push.keep(wire) {
            self.holds = true;
            let next = at.wrapping_add(1);
            self.next = if usize::from(next) < KEPT { next } else { 0 };
        }
    }

    /// The Push kept that the record at the front of `rest` repeats on a frame of `reliable` and
    /// `priority`: the one found last is compared first, as a publisher's Pushes follow each other, so
    /// those are compared with it alone.
    #[inline(always)]
    fn find(&mut self, rest: &[u8], reliable: bool, priority: Priority) -> Option<&Kept<Abi>> {
        if !self
            .kept
            .get(usize::from(self.found))?
            .known_by(rest, reliable, priority)
        {
            cold_path();
            self.found = self.found_beside(rest, reliable, priority)?;
        }
        self.kept.get(usize::from(self.found))
    }

    /// The place of the Push kept, another than the one found last, that the record repeats.
    // Out of line: inlined, the search is a body for each place, and the addresses all of them use
    // are made before the first is compared.
    #[inline(never)]
    fn found_beside(&self, rest: &[u8], reliable: bool, priority: Priority) -> Option<u8> {
        self.kept.iter().zip(0..).find_map(|(kept, at)| {
            (at != self.found && kept.known_by(rest, reliable, priority)).then_some(at)
        })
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

    /// Note the Push `record`, read under `held` and handed as `sample` to the rows `calls` were
    /// begun on, all the rows its key reaches (`whole`), in what its link's read keeps: where it
    /// reaches one row and the key gate asks nothing of it.
    pub(in crate::engine) fn note_repeat(
        &self,
        repeats: &mut PushRepeats<Abi>,
        held: &LiveCore<'_, L, C, Abi>,
        record: &InPlaceRecord<'_, '_>,
        sample: &SampleRef<'_>,
        calls: &wz_session_core::session_tables::PinnedSubscribers<CoopRows<Abi>>,
        whole: bool,
    ) {
        if !whole || !tables(&held.0.app).key_gate_open() {
            return;
        }
        if let Some(call) = calls.only() {
            repeats.note(record, sample, call, self.rows_moves());
        }
    }

    /// Hand the Pushes at the front of `rest`, the records of a frame not read yet, for as long as
    /// each repeats one `repeats` keeps, to their subscribers through one run, until the frame's
    /// records end or `stops` answers that none is handed so from the next on: how many bytes those
    /// handed lie in. The run's call ends here, so none is held as another record is read.
    pub(in crate::engine) fn hand_repeats(
        &self,
        repeats: &mut PushRepeats<Abi>,
        rest: &[u8],
        (reliable, priority): (bool, Priority),
        stops: impl Fn() -> bool,
    ) -> usize {
        let mut run = PushRun::none(self);
        let mut left = rest;
        // A stretch that ends at the frame's end leaves nothing to ask another of.
        while !left.is_empty() {
            let before = left.len();
            if self
                .hand_stretch(repeats, &mut run, &mut left, (reliable, priority), &stops)
                .is_none()
            {
                break;
            }
            // One that handed and left the read where it was would hand the same Pushes for ever.
            debug_assert!(left.len() < before, "a stretch handed and moved nothing");
        }
        rest.len().saturating_sub(left.len())
    }

    /// Hand the Pushes at the front of `left` that repeat the same one `repeats` keeps, in one
    /// delivery of this thread's, `left` moved past each as it is handed: `None` where the read
    /// goes on with no repeat. What the stretch stands on is asked once, before its first Push: the
    /// session open, no link joined, the rows unmoved, which Push they repeat on this frame, their
    /// subscriber's row, the pool their payloads lie in and whether a let-go is owed.
    /// Between two Pushes one count is asked, which whatever changes those moves
    /// ([`Self::runs_cut`]).
    #[inline(always)]
    fn hand_stretch(
        &self,
        repeats: &mut PushRepeats<Abi>,
        run: &mut PushRun<'_, L, C, Abi>,
        left: &mut &[u8],
        (reliable, priority): (bool, Priority),
        stops: &impl Fn() -> bool,
    ) -> Option<()> {
        #[cfg(test)]
        self.takes.stretches.fetch_add(1, Ordering::Relaxed);
        // The arms said cold (`cold_path`) lie behind the body, so that the lines a repeat passes hold
        // what it runs.
        // Read before what it stands on: an event told after this is read between two Pushes, and
        // one told before it wrote what is asked below before it was told.
        let cut_at = self.runs_cut();
        if self.closed.load(Ordering::Acquire) || stops() {
            cold_path();
            return None;
        }
        let reached_at = repeats.reached_at;
        if self.rows_moves() != reached_at {
            cold_path();
            repeats.forget();
            return None;
        }
        let front = *left;
        let Some(kept) = repeats.find(front, reliable, priority) else {
            cold_path();
            return None;
        };
        let mut sample = kept.push.sample();
        let Some((frame, after)) = kept.push.first(front, &mut sample) else {
            cold_path();
            return None;
        };
        let Some(call) = kept.row.and_then(|row| run.on(row, reached_at)) else {
            cold_path();
            return None;
        };
        // SAFETY: the call was begun on its row (`Self::begin_repeat`) and does not end before this
        // returns; nothing writes a row's record after it is declared.
        let entity = unsafe { call.row() };
        let Listener::Samples(row) = entity.callback() else {
            cold_path();
            return None;
        };
        // The pool the record lies in is named, with a payload or none: which of its buffers it is, and
        // whether the links have another, is asked by a callback that keeps the payload.
        #[cfg(wz_links_lent)]
        {
            sample.payload_cell = self.rx_shares.cell();
        }
        // A let-go owed already waits for this delivery's end, which a second Push would put off: it is
        // told as one more event, a count no other asking answers.
        let cut_at = if self.deliveries.owes() {
            cold_path();
            cut_at.wrapping_sub(1)
        } else {
            cut_at
        };
        // A side subscription, and a row whose callbacks share a machine, are handed each sample
        // by its own walk; any other row's callback is handed the stretch in one call of its own.
        #[cfg(feature = "advanced")]
        let each_alone = row.sink.column_route().is_some() || row.column().is_some();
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
        self.deliveries.hand(|| {
            #[cfg(test)]
            {
                self.takes.repeat_deliveries.fetch_add(1, Ordering::Relaxed);
                self.count_repeat();
            }
            #[cfg(feature = "advanced")]
            if each_alone {
                cold_path();
                let mut next = next;
                loop {
                    self.hand_subscriber(entity, row, &sample);
                    if !next.next_apart(&mut sample) {
                        break;
                    }
                }
                return;
            }
            row.hand_each(&mut sample, next);
        });
        Some(())
    }

    /// A let-go owed by another thread's delivery until what this hands back is dropped.
    #[cfg(all(test, feature = "threads", wz_owed_let_go))]
    pub(crate) fn owe_let_go(&self) -> impl Sized + '_ {
        self.deliveries.owe()
    }

    /// Count one Push handed as a repeat.
    #[cfg(test)]
    fn count_repeat(&self) {
        let takes = &self.takes;
        let push = wz_session_core::driver_loop::RecordKind::Push as usize;
        for count in [
            &takes.repeats,
            &takes.record_hands[push],
            &takes.pinned_samples,
            &takes.pinned_lent,
        ] {
            count.fetch_add(1, Ordering::Relaxed);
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
        if self.closed.load(Ordering::Acquire) {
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

    /// A link holds the Pushes its read keeps, each with its subscriber's row, and two words and a
    /// link count that say which stand: nothing that says the same for every link of the session.
    /// Red on the pool of the receive buffers held here again, and on a place counted in a word.
    #[test]
    fn a_link_holds_its_kept_pushes_and_two_words() {
        let word = size_of::<usize>();
        let kept = size_of::<Kept<PortCallbacks>>();
        let all = size_of::<PushRepeats<PortCallbacks>>();
        std::println!(
            "a link's kept Pushes: {all} B, {KEPT} of {kept} B, each a Push of {} B",
            size_of::<RepeatedPush>()
        );
        assert_eq!(
            kept,
            size_of::<RepeatedPush>().next_multiple_of(word) + word
        );
        let joins = if cfg!(wz_face_joins) { word } else { 0 };
        assert_eq!(all, KEPT * kept + 2 * word + joins);
    }
}
