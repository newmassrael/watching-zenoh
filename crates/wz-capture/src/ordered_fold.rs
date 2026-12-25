// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A FOLD OVER A CAPTURE THAT REMEMBERS WHERE IT STOPPED.
//!
//! # What this is for
//!
//! Every census plane is one fold over the messages of a capture in capture
//! order: a table, the keyexpr id spaces, and a selector read against the zids the
//! capture names. Asked again after a few more packets, a plane that starts over
//! pays for the whole capture each time, so the cost of drawing a census grows with
//! the capture and a consumer that draws it every step saturates a core. Measured
//! by that consumer: 0.8 ms at 8,000 records, 57 ms at 40,000, 131 ms at 87,000,
//! for a document that stayed 31 KB.
//!
//! A [`Resumable`] keeps the fold between calls and feeds it only the messages
//! that arrived since, which is the same fold over the same messages in the same
//! order and therefore the same table.
//!
//! # When it may continue, and what it does when it may not
//!
//! The fold continues only when the capture it stopped in is still a PREFIX of the
//! capture now: the same lists, every new
//! message sorting after the last one folded (`Dissection::capture_order_since`
//! says both), the
//! session grouping equal to the one the fold was made against, and the capture's
//! origin unchanged. The lists are the same by what they are and not by where
//! they stand: a flow that appears in front of one moves its place, and the
//! place is what a fold's tables name it by, so the tables are renamed first
//! (`OrderedFold::relist`) and the fold goes on. Any other state starts the fold
//! again from the first message, which is what every plane always did, so the
//! fallback is the old cost and cannot be a wrong answer.
//!
//! One state that breaks the prefix is ordinary: a stream's message is read when
//! its last byte arrives, and one behind a lost segment when the wait for that
//! segment is given up, by when messages of other flows that follow it have been
//! folded. Where it will stand is known while it waits
//! (`Dissection::unread_places`), so a walk that passes such a place leaves a
//! copy of the fold there, and the walk that finds the message goes on from the
//! copy: it folds the message and what followed it, and not the capture before.
//! A copy shares what was folded before it ([`crate::overlay_map`],
//! [`crate::verdict_column`]), so keeping one costs the recent writes.
//!
//! A list a ceiling trimmed at its front is the same list. What a fold took of it
//! stays folded, so a kept fold is the fold of the HISTORY it has taken and not of
//! what the lists hold now (`Dissection::goes_on_since` says why no reader wants
//! the other), and there is no way to ask for another: a fold that began again at
//! a trim would cost the whole holding at every call once a list is full.
//!
//! The grouping is compared because it is an INPUT of every message the fold
//! took: which session owns a list, which zids a direction announced, and which
//! zids a selector's prefix is read against. A handshake that arrives after the
//! messages it names changes all of them for messages already folded, and a fold
//! that kept going would hold the old reading. A handshake that arrives before
//! any message it would change does not: a fold whose selector reads no zid
//! (`OrderedFold::regroups`) goes on when a later grouping only gives a session
//! to lists whose folded messages carry no network message, which is every
//! session after the first opening as the capture grows.
//!
//! # What proves it
//!
//! Not a timing. [`FoldStats`] counts the messages a memory folded and the times
//! it had to start over, so a test states the contract in work: after a step that
//! adds `n` messages the memory has folded `n` more, and after a step that
//! violates a condition above it has started over once. The other half is
//! equality: at every step of a growing capture the resumed document is the
//! document a fresh fold writes, byte for byte, and that is held across
//! captures built to violate each condition.

use alloc::vec::Vec;

use crate::agg::{IdReaders, KeyexprSpaces};
use crate::bounded_slots::BoundedSlots;
use crate::link::FlowKey;
use crate::list_moves::ListMoves;
use crate::node::SessionGrouping;
use crate::progress::Progress;
use crate::{Dissection, NewMessages, OrderMarks};

/// What a plane keeps while it folds a capture in capture order.
pub(crate) trait OrderedFold: Clone {
    /// How many planes one message feeds. A fold that is several planes fed by
    /// one walk ([`CensusFold`]) counts each message once per plane, in the
    /// progress it reports and in [`FoldStats`], which is what the planes counted
    /// when each walked the capture on its own.
    const PLANES: u64 = 1;

    /// Which row facts that MOVE after a row was judged what this fold folds
    /// was judged by ([`crate::filter::MovingFacts`]): a flow's word for whether
    /// its bytes are zenoh, which moves as Inits arrive, and the interfaces a
    /// direction was read off, which grow as its packets arrive. The fold cannot
    /// be continued across a move of a fact it has already read, and is begun
    /// again. A fold whose selector names no such term continues as the capture
    /// grows, whatever those facts do.
    ///
    /// Required of every fold, with no default: "none" is a claim about the
    /// fold, and a plane that was never asked would claim it by silence.
    fn moving_facts(&self) -> crate::filter::MovingFacts;

    /// Whether what this fold folds was judged by a selector that names a path
    /// into a record's tree ([`crate::filter::Filter::reads_tree`]): then the
    /// walk hands each frame that carried a batch the bytes of its transport
    /// message, which the `Frame` around a record is read from.
    ///
    /// Required for the reason [`Self::moving_facts`] is.
    fn reads_tree(&self) -> bool;

    /// Whether this fold is handed the bytes of `frame`'s transport message.
    ///
    /// By default where it reads a tree and the frame carried a batch: the
    /// census planes read the `Frame` around a record from them and nothing
    /// else. A fold that judges the transport messages themselves (the row plane
    /// a selection fold carries) wants them for more frames, and says which.
    fn wants_message(&self, frame: &crate::messages::Row<'_>) -> bool {
        self.reads_tree() && crate::field_path::records_carrier(frame).is_some()
    }

    /// The most bytes this fold reads of the payload a row ends in, and
    /// `usize::MAX` for one that reads payloads whole: the walk that feeds it
    /// reads each row that far and no further ([`Self::feed`]'s `frame` then
    /// says how much of the payload it is without), so a fold that asks a
    /// payload its length alone does not pay for its bytes.
    ///
    /// Required for the reason [`Self::moving_facts`] is: a fold that was never
    /// asked would be handed payloads cut short, or pay for every one whole.
    fn payload_bytes_read(&self) -> usize;

    /// Take one message: the row `frame` of the list at `list`, its position in
    /// [`Dissection::message_lists_with_origin`], and `packet` the capture packet
    /// it resolves to; `grouping` is the capture's session grouping. `message`
    /// is the bytes the capture holds of the frame's transport message, where
    /// [`Self::wants_message`] says so, and `None` otherwise. The ROW and not its frame, because a fold that keys what it
    /// says by row keys it by the row's place in its list
    /// ([`crate::payload::RowKey`]).
    fn feed(
        &mut self,
        flow: &FlowKey,
        list: usize,
        packet: usize,
        frame: &crate::messages::Row<'_>,
        message: Option<&[u8]>,
        grouping: &SessionGrouping,
    );

    /// Whether this fold may go on under a later session grouping that only
    /// attributes lists whose messages it took carry no network message
    /// ([`SessionGrouping::goes_on_as`]): a fold whose readings of a list's
    /// messages depend on the list's owners and zids only through the records,
    /// declarations and requests it carries, and whose selector reads no zid
    /// the capture names ([`crate::filter::Filter::reads_zid`]), so that no
    /// transport message it judged is judged otherwise either. Such a fold goes
    /// on across the handshake of every session after the first.
    ///
    /// Required for the reason [`Self::moving_facts`] is, the other way round:
    /// a fold that says `false` begins again at every handshake, which is never
    /// a wrong answer and costs the whole capture each time, so a plane that was
    /// never asked would pay that in silence.
    fn regroups(&self) -> bool;

    /// Name what this fold keeps by a list's place, or by the token of a
    /// session's side, by the ones `moves` gives them now: called before the
    /// fold is fed on, when the lists it stopped at stand elsewhere or their
    /// sessions are numbered again. The messages already taken are the ones
    /// they were, so nothing of them is read again.
    ///
    /// Required for the reason [`Self::moving_facts`] is. An implementation
    /// takes its fold apart field by field, so that one a fold gains is a
    /// compile error until someone says whether it names a list.
    fn relist(&mut self, moves: &ListMoves);

    /// The table of key ids each plane of this fold reads references by: what it
    /// learnt of them is a fact about the capture and not about its selector, so
    /// it is handed to a fold that begins over the same lists, and kept to what the
    /// messages held can read ([`Resumable`]). None for a fold that has no table.
    ///
    /// Required for the reason [`Self::moving_facts`] is: a table nobody was told
    /// of grows with the capture.
    fn key_ids_mut(&mut self) -> Vec<&mut KeyexprSpaces>;

    /// One of those tables, where there is one: every plane is fed every
    /// declaration, whatever its selector, so each holds the same bindings.
    fn key_ids(&self) -> Option<&KeyexprSpaces>;

    /// A ceiling took messages of the list at `list` before any walk of this
    /// fold read them: called before the walk that finds them gone feeds what
    /// follows, and of a fold that begins, for every list whose front is gone. A
    /// fold whose readings depend on what came before says so by it. Nothing by
    /// default: a table counts what it took, and `Observed` says what it did not.
    fn let_go(&mut self, _list: usize) {}

    /// Called once a walk has fed every message it took, before the fold is
    /// kept and read: where a fold settles what a reading would otherwise work
    /// out again at every call from what it holds (the exchange plane's verdict
    /// on each exchange still open). Nothing by default.
    fn settle(&mut self) {}
}

/// Feed `fold` every message of `dissection` in capture order, once: the walk
/// a plane makes when it keeps nothing between calls. The same feeding as
/// [`Resumable::advance`]'s, the bytes of each transport message included, so
/// a plane drawn whole and one continued read a record alike.
pub(crate) fn fold_whole_capture<F: OrderedFold>(
    fold: &mut F,
    dissection: &Dissection,
    grouping: &SessionGrouping,
) {
    let order = dissection
        .message_frames_in_capture_order()
        .reading(fold.payload_bytes_read());
    for (flow, list, packet, frame) in order.iter() {
        let held = held_for_fold(&*fold, &order, dissection, list, &frame);
        fold.feed(&flow, list, packet, &frame, held.as_deref(), grouping);
    }
}

/// The bytes `fold` is handed for `frame`: its transport message's, where
/// [`OrderedFold::wants_message`] says so, and `None` otherwise.
fn held_for_fold<'d, F: OrderedFold>(
    fold: &F,
    order: &crate::OrderedFrames<'d>,
    dissection: &'d Dissection,
    list: usize,
    frame: &crate::messages::Row<'_>,
) -> Option<alloc::borrow::Cow<'d, [u8]>> {
    fold.wants_message(frame)
        .then(|| order.held_message_bytes(dissection, list, frame))
        .flatten()
}

/// Work a memory has done: the numbers a test reads instead of a clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FoldStats {
    /// Messages fed to a fold, summed over every plane that has run.
    pub messages_folded: u64,
    /// Times a fold began from the first message because it could not continue.
    pub restarts: u64,
    /// Times a fold continued from where it stopped.
    pub resumes: u64,
}

/// What a fold has taken since it began: how many messages, and the capture
/// packets the first and the last of them resolve to. A census states it as
/// `observed`, so a reader can tell a census of what is held from one that went
/// on across trims.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Observed {
    /// Messages taken since the fold began.
    pub(crate) messages: u64,
    /// The packets of the first and the last message taken, in capture order;
    /// `None` while nothing has been taken.
    pub(crate) packets: Option<(usize, usize)>,
    /// Messages the lists produced since the fold began that a front trim took
    /// before a walk reached them: the hole a fold that goes on across trims
    /// has when it is asked less often than its lists turn over.
    pub(crate) unobserved: u64,
}

impl Observed {
    /// What a walk over all of `order` takes.
    pub(crate) fn of(order: &crate::OrderedFrames<'_>) -> Self {
        Self::default().then(order, 0..order.messages(), 0)
    }

    /// This, followed by what a walk over the messages `taken` of `order`
    /// takes, after `unobserved` messages that left the lists before it reached
    /// them.
    fn then(
        self,
        order: &crate::OrderedFrames<'_>,
        taken: core::ops::Range<usize>,
        unobserved: u64,
    ) -> Self {
        let messages = taken.len() as u64;
        Self {
            messages: self.messages + messages,
            packets: match (self.packets, order.packet_range(taken)) {
                (Some((first, _)), Some((_, last))) => Some((first, last)),
                (earlier, later) => later.or(earlier),
            },
            unobserved: self.unobserved + unobserved,
        }
    }
}

/// What a fold stopped at, so the next call can tell whether it may continue.
#[derive(Debug, Clone)]
struct Saved<F> {
    fold: F,
    grouping: SessionGrouping,
    origin_ms: Option<u64>,
    marks: OrderMarks,
    observed: Observed,
}

impl<F: OrderedFold> Saved<F> {
    /// The messages of `dissection` this has not taken, when it may take them.
    fn goes_on<'d>(
        &self,
        dissection: &'d Dissection,
        grouping: &SessionGrouping,
        origin_ms: Option<u64>,
    ) -> Option<crate::GoingOn<'d>> {
        if self.origin_ms != origin_ms {
            return None;
        }
        dissection.goes_on_since(
            &self.grouping,
            &self.marks,
            grouping,
            self.fold.moving_facts(),
            self.fold.regroups(),
        )
    }

    /// This, naming the lists and the sessions as `dissection` does now: an
    /// owner names a row by where its list stands, in a copy as in the fold.
    /// `None` when it could not go on, and no message can be read into it.
    fn named_as_now(
        mut self,
        dissection: &Dissection,
        grouping: &SessionGrouping,
        origin_ms: Option<u64>,
    ) -> Option<Self> {
        let going = self.goes_on(dissection, grouping, origin_ms)?;
        self.fold.relist(&going.moves);
        self.observed.unobserved += self.step_over(dissection);
        self.marks = going.new.marks_after(0);
        self.grouping = grouping.clone();
        Some(self)
    }

    /// Tell the fold, which names the lists as they stand now, of the messages a
    /// ceiling took past where it stopped, and say how many they are.
    fn step_over(&mut self, dissection: &Dissection) -> u64 {
        let mut all = 0;
        for (list, gone) in dissection.trimmed_unwalked(&self.marks) {
            self.fold.let_go(list);
            all += gone;
        }
        all
    }
}

/// The key ids a fold had read when it stopped, for one that begins over the same
/// lists: the rows that declared them may be held no more.
#[derive(Debug, Clone)]
struct Known {
    ids: KeyexprSpaces,
    grouping: SessionGrouping,
    marks: OrderMarks,
}

impl Known {
    fn of<F: OrderedFold>(saved: &Saved<F>) -> Option<Self> {
        Some(Self {
            ids: saved.fold.key_ids()?.clone(),
            grouping: saved.grouping.clone(),
            marks: saved.marks.clone(),
        })
    }

    /// The ids, their spaces named as `dissection` does now. A table of ids is
    /// judged by no selector, so it goes on wherever a fold that reads nothing that
    /// moves would.
    fn named_as_now(
        mut self,
        dissection: &Dissection,
        grouping: &SessionGrouping,
    ) -> Option<KeyexprSpaces> {
        let going = dissection.goes_on_since(
            &self.grouping,
            &self.marks,
            grouping,
            crate::filter::MovingFacts::default(),
            true,
        )?;
        self.ids.relist(&going.moves);
        Some(self.ids)
    }
}

/// How many copies of a fold are kept below it at most ([`Resumable::below`]).
/// One stands where the stream being read is; the others are for streams that
/// wait, each behind a loss of its own.
const COPIES_KEPT: usize = 3;

/// A fold of one plane, kept between calls.
#[derive(Debug, Clone)]
pub(crate) struct Resumable<F> {
    /// The fold as the last call left it, having taken every message there was.
    saved: Option<Saved<F>>,
    /// The fold as it was at places a message can still take, ascending: each
    /// is where a stream has bytes that have been read into no message
    /// ([`Dissection::unread_places`]), and later messages were taken since. A
    /// message read there goes on from the copy, and only what follows it is
    /// folded again.
    below: Vec<Saved<F>>,
    /// What the last call renamed in the fold it went on with; nothing where it
    /// began one.
    moves: ListMoves,
    /// What the next fold to begin here knows of the key ids, where no fold is
    /// kept that would say.
    known: Option<Known>,
    /// The rows the last call folded again ([`Self::folded_again`]).
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    again: Vec<crate::payload::RowKey>,
}

impl<F> Default for Resumable<F> {
    fn default() -> Self {
        Self {
            saved: None,
            below: Vec::new(),
            moves: ListMoves::default(),
            known: None,
            #[cfg(all(feature = "dissect", feature = "network-codecs"))]
            again: Vec::new(),
        }
    }
}

/// Which copy of a fold goes on, and with what.
struct GoesOn<'d> {
    /// Its place among the copies, the last call's own after them all.
    copy: usize,
    going: crate::GoingOn<'d>,
    /// Why it is not the last call's own.
    late: Option<Late>,
}

/// A message that sorts before the last one a call took.
struct Late {
    /// Its place.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    place: crate::OrderKey,
    /// What that call had taken of each list, by the list's place now.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    taken: Vec<Option<crate::ListMark>>,
    /// What renames what that call named.
    moves: ListMoves,
}

impl Late {
    /// Whether the row that sorts at `(packet, list, produced)` was taken by
    /// the call, and follows the message.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    fn put_back(&self, place: crate::OrderKey) -> bool {
        let (_, list, produced) = place;
        place > self.place
            && matches!(self.taken.get(list), Some(Some(mark)) if mark.took(produced))
    }
}

impl<F: OrderedFold> Resumable<F> {
    /// The fold as it stands, or `None` before any call has made one.
    pub(crate) fn fold(&self) -> Option<&F> {
        self.saved.as_ref().map(|saved| &saved.fold)
    }

    /// The fold as it stands and every copy kept below it, for what an owner
    /// does to a fold between two calls: hand it what the next one reads, or
    /// give up what it no longer needs of it (the values door's records a cursor
    /// has passed), which must be nothing a later message's folding reads. A
    /// copy the next call goes on from has then had done to it what the fold
    /// has.
    #[cfg(feature = "network-codecs")]
    pub(crate) fn copies_mut(&mut self) -> impl Iterator<Item = &mut F> {
        self.below
            .iter_mut()
            .chain(&mut self.saved)
            .map(|saved| &mut saved.fold)
    }

    /// The fold as it stands, for a reader that sets in it only what no message's
    /// folding reads.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn fold_mut(&mut self) -> Option<&mut F> {
        self.saved.as_mut().map(|saved| &mut saved.fold)
    }

    /// The fold as it stands after every copy kept below it. A copy shares what
    /// it can with the fold, so what the two hold is not the sum of what each
    /// says it holds.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn copies(&self) -> impl Iterator<Item = &F> {
        self.below
            .iter()
            .chain(&self.saved)
            .map(|saved| &saved.fold)
    }

    /// What a fold that begins is told of the key ids.
    fn known(&self) -> Option<Known> {
        let of_the_fold = self.saved.as_ref().and_then(Known::of);
        of_the_fold.or_else(|| self.known.clone())
    }

    /// Nothing folded, for another question asked of the capture `other` is folded
    /// over: the fold the next call begins knows the key ids that one read.
    pub(crate) fn following(other: &Self) -> Self {
        Self {
            known: other.known(),
            ..Self::default()
        }
    }

    /// Give the fold up: the next call begins one, which knows the key ids this
    /// one read.
    pub(crate) fn begin_again(&mut self) {
        *self = Self::following(self);
    }

    /// The rows an earlier call took that the last one folded again, their lists
    /// named as they stand now: the ones that follow a message read since. What
    /// was said of any other row still stands, but for what the fold says of a
    /// row when a later message settles it. A call that began the fold folded
    /// every row, and names none here.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn folded_again(&self) -> &[crate::payload::RowKey] {
        &self.again
    }

    /// What the last call renamed in the fold ([`OrderedFold::relist`]), for an
    /// owner that keeps something of its rows beside it. It stands where that
    /// call began the fold, which leaves what was kept beside it of no use.
    #[cfg(all(feature = "dissect", feature = "network-codecs"))]
    pub(crate) fn moves(&self) -> &ListMoves {
        &self.moves
    }

    /// The fold as it stands and what it has taken since it began, or `None`
    /// before any call has made one.
    fn folded(&self) -> Option<(&F, Observed)> {
        self.saved
            .as_ref()
            .map(|saved| (&saved.fold, saved.observed))
    }

    /// Bring the fold up to `dissection`, continuing when it may and starting over
    /// when it may not, and hand it back.
    ///
    /// `begin` makes an empty fold against the grouping, and is called only for a
    /// start. The fold is returned by reference: a plane's reading of it is a
    /// copy, so continuing it afterwards is not disturbed.
    ///
    /// `progress` is asked once per message folded, and may stop the walk: then the
    /// answer is `None`. A continuing fold that was stopped has taken some of the
    /// new messages and not recorded where it stopped, so it is DROPPED and the next
    /// call begins it again; folding the messages it had already taken a second time
    /// would be a wrong table. A fold that was beginning keeps whatever it held
    /// before, which the stop did not touch.
    pub(crate) fn advance(
        &mut self,
        dissection: &Dissection,
        grouping: &SessionGrouping,
        stats: &mut FoldStats,
        progress: Option<&Progress<'_>>,
        begin: impl FnOnce() -> F,
    ) -> Option<&F> {
        let origin_ms = dissection.capture_origin_ms();
        let places = dissection.unread_places();
        let goes_on = self.goes_on(dissection, grouping, origin_ms);
        self.moves = ListMoves::default();
        #[cfg(all(feature = "dissect", feature = "network-codecs"))]
        self.again.clear();
        #[cfg(all(feature = "dissect", feature = "network-codecs"))]
        let mut behind: Option<Late> = None;
        let begins = goes_on.is_none();
        let (mut saved, mut below, new, unobserved) = match goes_on {
            Some(GoesOn { copy, going, late }) => {
                let mut copies = core::mem::take(&mut self.below);
                copies.extend(self.saved.take());
                // What stood above goes before the walk, which is then the only
                // holder of what the copies shared with it.
                copies.truncate(copy + 1);
                let mut saved = copies.pop().expect("the copy the fold goes on from");
                if !going.moves.stand() {
                    saved.fold.relist(&going.moves);
                }
                self.moves = match &late {
                    Some(late) => late.moves.clone(),
                    None => going.moves,
                };
                #[cfg(all(feature = "dissect", feature = "network-codecs"))]
                {
                    behind = late;
                }
                // What the fold goes on under: the grouping it was made under, its
                // lists and sessions named as they are now, or one that beside that
                // only gave quiet lists their sessions.
                if saved.grouping != *grouping {
                    saved.grouping = grouping.clone();
                }
                if !self.moves.stand() {
                    copies = copies
                        .into_iter()
                        .filter_map(|copy| copy.named_as_now(dissection, grouping, origin_ms))
                        .collect();
                }
                let unobserved = saved.step_over(dissection);
                (saved, copies, going.new, unobserved)
            }
            None => {
                let new = dissection
                    .new_messages_since(None)
                    .expect("a walk with nothing remembered has nothing to disagree with");
                let mut fold = begin();
                let known = self.known();
                if let Some(known) = known.and_then(|k| k.named_as_now(dissection, grouping)) {
                    for ids in fold.key_ids_mut() {
                        ids.know(&known);
                    }
                }
                let mut saved = Saved {
                    fold,
                    grouping: grouping.clone(),
                    origin_ms,
                    marks: OrderMarks::default(),
                    observed: Observed::default(),
                };
                // Gone before the fold began, so no hole in what it observed.
                let _ = saved.step_over(dissection);
                (saved, Vec::new(), new, 0)
            }
        };
        let messages = new.frames.messages();
        if let Some(p) = progress {
            p.expect(messages as u64 * F::PLANES);
        }
        // Where a stream still has a message to read, a copy of the fold is left
        // before the first one that follows it.
        let mut cuts: Vec<usize> = places
            .iter()
            .filter(|place| new.before.is_none_or(|before| before < **place))
            .map(|place| new.before(*place))
            .filter(|at| *at < messages)
            .collect();
        cuts.dedup();
        while cuts.len() > COPIES_KEPT {
            // The oldest place is the one nothing below would answer for.
            cuts.remove(1);
        }
        let mut cuts = cuts
            .into_iter()
            .map(|at| (at, new.marks_after(at)))
            .collect::<Vec<_>>()
            .into_iter()
            .peekable();
        let NewMessages { frames, marks, .. } = new;
        let frames = frames.reading(saved.fold.payload_bytes_read());
        let before = saved.observed;
        for (taken, (flow, list, packet, frame)) in frames.iter().enumerate() {
            if !steps(progress, F::PLANES) {
                // A fold that was beginning touched nothing of what was held;
                // one that went on has taken some of the new messages, and is
                // gone with the copies it went on from, but for the key ids.
                if !begins {
                    self.known = saved.fold.key_ids().cloned().map(|ids| Known {
                        ids,
                        grouping: grouping.clone(),
                        marks,
                    });
                }
                return None;
            }
            if let Some((_, marks)) = cuts.next_if(|(at, _)| *at == taken) {
                saved.fold.settle();
                below.push(Saved {
                    marks,
                    observed: before.then(&frames, 0..taken, unobserved),
                    ..saved.clone()
                });
            }
            let held = held_for_fold(&saved.fold, &frames, dissection, list, &frame);
            saved
                .fold
                .feed(&flow, list, packet, &frame, held.as_deref(), grouping);
            #[cfg(all(feature = "dissect", feature = "network-codecs"))]
            if behind
                .as_ref()
                .is_some_and(|late| late.put_back((packet, list, frame.produced())))
            {
                self.again.push(crate::payload::RowKey::of(list, &frame));
            }
            stats.messages_folded += F::PLANES;
        }
        saved.fold.settle();
        saved.observed = before.then(&frames, 0..messages, unobserved);
        saved.marks = marks;
        if begins {
            stats.restarts += F::PLANES;
        } else {
            stats.resumes += F::PLANES;
        }
        // The bindings that a later one took the place of are kept for the rows
        // that were read under them, and those are what a ceiling takes.
        if saved.fold.key_ids_mut().iter().any(|ids| ids.outgrown()) {
            let readers = IdReaders::of(dissection, grouping);
            for ids in saved.fold.key_ids_mut() {
                ids.forget_unread(&readers);
            }
        }
        if saved.fold.key_ids().is_some() {
            self.known = None;
        }
        self.below = copies_to_keep(below, &saved.marks, &places);
        self.saved = Some(saved);
        self.saved.as_ref().map(|saved| &saved.fold)
    }
    /// The copy of the fold that goes on over `dissection`: the last call's own
    /// when every new message follows what it took, and otherwise the nearest
    /// one below the first of them. `None` when the fold begins again.
    fn goes_on<'d>(
        &self,
        dissection: &'d Dissection,
        grouping: &SessionGrouping,
        origin_ms: Option<u64>,
    ) -> Option<GoesOn<'d>> {
        let ask = |saved: &Saved<F>| saved.goes_on(dissection, grouping, origin_ms);
        let last = self.saved.as_ref()?;
        let going = ask(last)?;
        if going.new.late.is_none() {
            return Some(GoesOn {
                copy: self.below.len(),
                going,
                late: None,
            });
        }
        let late = Late {
            #[cfg(all(feature = "dissect", feature = "network-codecs"))]
            place: going.new.late?,
            #[cfg(all(feature = "dissect", feature = "network-codecs"))]
            taken: {
                let mut taken = alloc::vec![None; going.new.marks.lists.len()];
                for (at, mark) in last.marks.lists.iter().enumerate() {
                    taken[going.moves.list(at)] = Some(mark.clone());
                }
                taken
            },
            moves: going.moves,
        };
        let (copy, going) = self.below.iter().enumerate().rev().find_map(|(at, copy)| {
            let going = ask(copy).filter(|going| going.new.late.is_none())?;
            Some((at, going))
        })?;
        Some(GoesOn {
            copy,
            going,
            late: Some(late),
        })
    }
}

/// The copies among `below` a message still to be read could go on from: of
/// each place, the nearest one before it that a fold that took everything up to
/// `marks` is not.
fn copies_to_keep<F>(
    below: Vec<Saved<F>>,
    marks: &OrderMarks,
    places: &[crate::OrderKey],
) -> Vec<Saved<F>> {
    let mut above = marks.last_key;
    let mut kept: Vec<Saved<F>> = below
        .into_iter()
        .rev()
        .filter(|copy| {
            let last = copy.marks.last_key;
            let nearest = places
                .iter()
                .any(|place| last < Some(*place) && Some(*place) <= above);
            if nearest {
                above = last;
            }
            nearest
        })
        .collect();
    kept.reverse();
    while kept.len() > COPIES_KEPT {
        kept.remove(1);
    }
    kept
}

/// `n` steps of an optional [`Progress`], each asked in turn; `false` at the
/// first that says to stop.
fn steps(progress: Option<&Progress<'_>>, n: u64) -> bool {
    (0..n).all(|_| crate::progress::step(progress))
}

/// The selector-narrowed planes of a census document, folded by ONE walk.
///
/// Open-debt item 924 (`docs/dissect-row-index.md`, D6). Each plane was its own
/// fold over the whole capture, so a census walked the capture once per plane,
/// and once a list decodes a message each time it is read, that was each message
/// decoded once per plane. They are always asked together and each takes the
/// same messages in the same order, so one walk feeds them all: the tap model of
/// the reference dissector, where one pass over the capture serves every
/// listener. Each plane's fold is the one it always was.
#[derive(Debug, Clone)]
pub(crate) struct CensusFold {
    pub(crate) keyexprs: crate::agg::AggFold,
    #[cfg(feature = "network-codecs")]
    pub(crate) exchanges: crate::exchange::ExchangeFold,
    #[cfg(feature = "network-codecs")]
    pub(crate) payloads: crate::payload::PayloadFold,
    #[cfg(feature = "network-codecs")]
    pub(crate) interests: crate::interest::InterestFold,
}

impl CensusFold {
    /// Every plane empty, against `filter` and `grouping`.
    fn begin(
        dissection: &Dissection,
        filter: &crate::filter::Filter,
        grouping: &SessionGrouping,
    ) -> Self {
        Self {
            keyexprs: crate::agg::AggFold::begin(dissection, filter, grouping),
            #[cfg(feature = "network-codecs")]
            exchanges: crate::exchange::ExchangeFold::begin(dissection, filter, grouping),
            #[cfg(feature = "network-codecs")]
            payloads: crate::payload::PayloadFold::begin(dissection, filter, grouping),
            #[cfg(feature = "network-codecs")]
            interests: crate::interest::InterestFold::begin(),
        }
    }
}

impl OrderedFold for CensusFold {
    const PLANES: u64 = if cfg!(feature = "network-codecs") {
        4
    } else {
        1
    };

    fn moving_facts(&self) -> crate::filter::MovingFacts {
        self.keyexprs.moving_facts()
    }

    fn regroups(&self) -> bool {
        let regroups = self.keyexprs.regroups();
        #[cfg(feature = "network-codecs")]
        let regroups = regroups
            && self.exchanges.regroups()
            && self.payloads.regroups()
            && self.interests.regroups();
        regroups
    }

    fn reads_tree(&self) -> bool {
        let reads = self.keyexprs.reads_tree();
        #[cfg(feature = "network-codecs")]
        let reads = reads
            || self.exchanges.reads_tree()
            || self.payloads.reads_tree()
            || self.interests.reads_tree();
        reads
    }

    fn payload_bytes_read(&self) -> usize {
        let read = self.keyexprs.payload_bytes_read();
        #[cfg(feature = "network-codecs")]
        let read = read
            .max(self.exchanges.payload_bytes_read())
            .max(self.payloads.payload_bytes_read())
            .max(self.interests.payload_bytes_read());
        read
    }

    fn feed(
        &mut self,
        flow: &FlowKey,
        list: usize,
        packet: usize,
        frame: &crate::messages::Row<'_>,
        message: Option<&[u8]>,
        grouping: &SessionGrouping,
    ) {
        self.keyexprs
            .feed(flow, list, packet, frame, message, grouping);
        #[cfg(feature = "network-codecs")]
        {
            self.exchanges
                .feed(flow, list, packet, frame, message, grouping);
            self.payloads
                .feed(flow, list, packet, frame, message, grouping);
            self.interests
                .feed(flow, list, packet, frame, message, grouping);
        }
    }

    fn relist(&mut self, moves: &ListMoves) {
        let Self {
            keyexprs,
            #[cfg(feature = "network-codecs")]
            exchanges,
            #[cfg(feature = "network-codecs")]
            payloads,
            #[cfg(feature = "network-codecs")]
            interests,
        } = self;
        keyexprs.relist(moves);
        #[cfg(feature = "network-codecs")]
        {
            exchanges.relist(moves);
            payloads.relist(moves);
            interests.relist(moves);
        }
    }

    fn key_ids_mut(&mut self) -> Vec<&mut KeyexprSpaces> {
        let Self {
            keyexprs,
            #[cfg(feature = "network-codecs")]
            exchanges,
            #[cfg(feature = "network-codecs")]
            payloads,
            #[cfg(feature = "network-codecs")]
            interests,
        } = self;
        #[allow(unused_mut)]
        let mut ids = keyexprs.key_ids_mut();
        #[cfg(feature = "network-codecs")]
        {
            ids.extend(exchanges.key_ids_mut());
            ids.extend(payloads.key_ids_mut());
            ids.extend(interests.key_ids_mut());
        }
        ids
    }

    fn key_ids(&self) -> Option<&KeyexprSpaces> {
        self.keyexprs.key_ids()
    }

    fn settle(&mut self) {
        #[cfg(feature = "network-codecs")]
        {
            self.exchanges.settle();
            self.payloads.settle();
        }
    }
}

impl CensusFold {
    /// The entries the planes keep that grow with the messages taken: the
    /// verdict of each row the payload and exchange planes judged, and the
    /// exchanges still open.
    fn kept_entries(&self) -> usize {
        #[cfg(feature = "network-codecs")]
        let kept = self.payloads.kept_entries() + self.exchanges.kept_entries();
        #[cfg(not(feature = "network-codecs"))]
        let kept = 0;
        kept
    }

    /// Give up the verdicts of the rows no list holds any more. No table a
    /// census document writes is read off them, and a later message is folded
    /// against the exchanges still open, which stay.
    #[cfg(feature = "network-codecs")]
    fn forget_rows_not_held(&mut self, dissection: &Dissection) {
        let first = first_held(dissection);
        let keep = |key: &crate::payload::RowKey| is_held(&first, key);
        self.payloads.forget_rows(&keep);
        self.exchanges.forget_rows(&keep);
    }
}

/// The produced-index of the oldest row each list holds, by the list's place.
#[cfg(feature = "network-codecs")]
pub(crate) fn first_held(d: &Dissection) -> Vec<u64> {
    d.message_lists_with_origin()
        .map(|(_, _, frames)| frames.produced() - frames.len() as u64)
        .collect()
}

/// Whether the list of `key` still holds its row, by the produced-index of each
/// list's oldest row ([`first_held`]).
#[cfg(feature = "network-codecs")]
pub(crate) fn is_held(first: &[u64], key: &crate::payload::RowKey) -> bool {
    let (list, _, produced) = key.parts();
    first
        .get(list)
        .is_some_and(|first| produced as u64 >= *first)
}

/// The planes of a census document folded under ONE selector.
///
/// The selector is part of every fold's state (each judged its records against
/// it), so planes made under one selector are of no use under another.
#[derive(Debug, Default)]
struct SelectorPlanes {
    planes: Resumable<CensusFold>,
    /// The selector as the planes judge it: the one asked, with its `row`
    /// terms read against the places the rows had when the planes were last
    /// brought up (`crate::filter::Filter::rows_numbered_by`). Another reading
    /// is another selector for every record already folded.
    read: Option<crate::filter::Filter>,
    /// What the planes kept after they last gave up the rows no list holds:
    /// the mark that says when to give them up again.
    kept_after_forget: usize,
    /// The node census's count of beginnings when these planes were last
    /// brought up: a different count says the node census began again since,
    /// over what is held, and so must the planes.
    nodes_epoch: u64,
}

impl SelectorPlanes {
    /// Empty planes, which begin knowing the key ids of the `newest` selector's.
    fn following(newest: Option<&Self>) -> Self {
        Self {
            planes: newest.map_or_else(Resumable::default, |n| Resumable::following(&n.planes)),
            ..Self::default()
        }
    }

    /// Keep the planes near what the lists hold, and say
    /// whether they have outgrown it all the same.
    ///
    /// Each time the entries they keep doubled past the last time, or pass
    /// four times the messages held and a little more, they give up the rows
    /// no list holds, which costs one pass over what they keep per as many new
    /// entries. What is not a row's (the exchanges still open) cannot be given
    /// up that way; when it alone is past the bound the planes must begin again
    /// over what is held, which is the selection door's rule too.
    fn keep_to_what_is_held(&mut self, dissection: &Dissection) -> bool {
        let Some(fold) = self.planes.fold() else {
            return false;
        };
        let held: usize = dissection
            .message_lists_with_origin()
            .map(|(_, _, list)| list.len())
            .sum();
        let outgrown = 4 * held + 1024;
        let mut kept = fold.kept_entries();
        if kept > 2 * self.kept_after_forget + 1024 || kept > outgrown {
            #[cfg(feature = "network-codecs")]
            for copy in self.planes.copies_mut() {
                copy.forget_rows_not_held(dissection);
            }
            kept = self.planes.fold().map_or(0, CensusFold::kept_entries);
            self.kept_after_forget = kept;
        }
        kept > outgrown
    }
}

/// The planes of a census document, kept between calls for up to
/// [`Self::selector_memories`] selectors.
///
/// The selector is part of every fold's state, so each selector has its own
/// planes: asking under the same one continues them, and asking under another
/// one continues THAT one's. Only when more selectors are in use than there are
/// memories does the least recently used selector's planes go, and that selector
/// begins again the next time it is asked, which costs what it always cost.
/// One memory is the default, which is the behaviour before there were several:
/// asking under another selector starts every plane again.
///
/// The node census is shared by every selector, since no selector narrows it.
///
/// # What is held, and what a trim does
///
/// The census is of every message the memory has folded since its planes began:
/// the planes and the node census go on across a front trim, and the document's
/// `observed` says how many of the messages it counts the lists no longer hold.
/// While they hold every one, it is the whole-capture door's document for the
/// same state, byte for byte.
///
/// The planes begin again where a fold of the capture cannot go on at all (a list
/// that left or was replaced, a message that sorts before one already folded, a
/// grouping that changed the owner of a message already folded, a stopped call),
/// and where what they keep that is not a row's outgrows four times the messages
/// held; then the census is of what is held, and `observed` says so. The node
/// census begins again with them, and they with it, so every plane of one
/// document covers the same messages.
#[derive(Debug, Default)]
pub struct CensusMemory {
    /// The node census, which no selector narrows and so outlives a change of
    /// selector.
    nodes: crate::node::NodeMemory,
    /// The planes per selector, one slot unless raised.
    planes: BoundedSlots<crate::filter::Filter, SelectorPlanes>,
    stats: FoldStats,
}

/// What the resumable memories of the folds hold that follows the row count
/// (open-debt item 924, D7), by plane.
///
/// Only the planes that keep a verdict per row are named. The tables that follow
/// the count of keyexprs or nodes are not, for the reason
/// [`crate::DissectionMemory`] gives.
#[cfg(all(feature = "dissect", feature = "network-codecs"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FoldMemory {
    /// The payload plane's verdict for every record it judged.
    pub payload_rows: usize,
    /// The exchange plane's verdict for every row that ends an exchange, and the
    /// request each closing record closed.
    pub exchange_rows: usize,
    /// The digest the field walk keeps of every row it has written, by which a
    /// later call tells a row it must write again from one that has not changed.
    /// It grows with the rows a consumer has paged through, not with the window.
    pub row_digests: usize,
}

#[cfg(all(feature = "dissect", feature = "network-codecs"))]
impl FoldMemory {
    /// Every plane's bytes together.
    pub fn total(&self) -> usize {
        self.payload_rows + self.exchange_rows + self.row_digests
    }
}

#[cfg(all(feature = "dissect", feature = "network-codecs"))]
impl CensusMemory {
    /// What the memory holds that follows the row count, summed over the
    /// selectors it keeps planes for.
    pub fn memory(&self) -> FoldMemory {
        let mut memory = FoldMemory::default();
        for slot in self.planes.values() {
            if let Some(fold) = slot.planes.fold() {
                memory.payload_rows += fold.payloads.memory();
                memory.exchange_rows += fold.exchanges.memory();
                // A census keeps no digest of its rows: it is not a document of
                // rows a later call writes again.
            }
        }
        memory
    }
}

impl CensusMemory {
    /// What the planes of every selector keep that grows with the messages
    /// taken: what a test reads to see that a census over its history is held
    /// near what the lists hold.
    #[cfg(all(test, feature = "network-codecs"))]
    pub(crate) fn kept_entries(&self) -> usize {
        self.planes
            .values()
            .filter_map(|slot| slot.planes.fold())
            .map(CensusFold::kept_entries)
            .sum()
    }

    /// A memory that has folded nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many selectors' planes this memory keeps at once.
    pub fn selector_memories(&self) -> usize {
        self.planes.capacity()
    }

    /// Keep the planes of up to `n` selectors at once, and return the number in
    /// effect: `n` held to `1..=`[`crate::MAX_SELECTOR_MEMORIES`]. Lowering it
    /// gives up the least recently used selectors' planes at once.
    pub fn set_selector_memories(&mut self, n: usize) -> usize {
        self.planes.set_capacity(n)
    }

    /// How many selectors hold planes now.
    pub fn selectors_in_use(&self) -> usize {
        self.planes.len()
    }

    /// How many selectors' planes have been given up to make room.
    pub fn selector_evictions(&self) -> u64 {
        self.planes.evicted()
    }

    /// The work this memory has done since it was made.
    pub fn stats(&self) -> FoldStats {
        self.stats
    }

    /// The work the node census inside this memory has done.
    pub fn node_stats(&self) -> crate::node::NodeStats {
        self.nodes.stats()
    }

    /// Make the memory the one for `filter`: the planes this selector already has
    /// are continued, and a selector with none gets empty ones, taking the place of
    /// the least recently used selector's when every memory is in use. The node
    /// census is kept, since no selector narrows it.
    ///
    /// `read` is `filter` as this call judges records by it, its `row` terms
    /// read against the places the rows have now. The planes are kept under the
    /// selector as typed, so a reading that moves does not take another selector's
    /// slot; planes folded under another reading begin again.
    pub(crate) fn for_filter(
        &mut self,
        filter: &crate::filter::Filter,
        read: crate::filter::Filter,
    ) {
        let slot = self.planes.touch(filter, SelectorPlanes::following);
        if slot.read.as_ref() != Some(&read) {
            slot.planes.begin_again();
            slot.read = Some(read);
        }
    }

    /// The selector last asked under, its planes, the work counter and the node
    /// census. The identity selector's planes are made when nothing has been
    /// asked yet.
    fn current(
        &mut self,
    ) -> (
        crate::filter::Filter,
        &mut SelectorPlanes,
        &mut FoldStats,
        &mut crate::node::NodeMemory,
    ) {
        if self.planes.is_empty() {
            self.planes
                .touch(&crate::filter::Filter::any(), SelectorPlanes::following);
        }
        let Self {
            planes,
            stats,
            nodes,
            ..
        } = self;
        let (filter, planes) = planes
            .newest_mut()
            .expect("a plane was made above when there was none");
        let read = planes.read.clone().unwrap_or_else(|| filter.clone());
        (read, planes, stats, nodes)
    }

    /// The node census and the selector-narrowed planes, brought up to
    /// `dissection` by one walk, with what the planes have taken since they
    /// began, or `None` when `progress` stopped the fold.
    pub(crate) fn census(
        &mut self,
        dissection: &Dissection,
        progress: Option<&Progress<'_>>,
    ) -> Option<(crate::node::NodeCensus, &CensusFold, Observed)> {
        let (filter, planes, stats, nodes) = self.current();
        one_scope(dissection, progress, &filter, planes, stats, nodes)
    }
}

/// [`CensusMemory::census`]: the node census and the planes, covering ONE scope
/// between them.
///
/// The planes are begun again whenever the node census began again since they
/// began (its own restart, or another selector's call that began it), and the node census is begun again whenever the planes
/// began over what is held (a fold that cannot go on, their open exchanges
/// outgrowing the holding, another selector) while it holds messages the lists
/// no longer do. A node census begun again can group the held messages
/// differently from the one the planes were folded under, and then the planes
/// are folded once more under its grouping.
fn one_scope<'m>(
    dissection: &Dissection,
    progress: Option<&Progress<'_>>,
    filter: &crate::filter::Filter,
    planes: &'m mut SelectorPlanes,
    stats: &mut FoldStats,
    nodes: &mut crate::node::NodeMemory,
) -> Option<(crate::node::NodeCensus, &'m CensusFold, Observed)> {
    let nodes_before = nodes.stats().restarts;
    let mut census = nodes.nodes(dissection);
    let nodes_began = nodes.stats().restarts != nodes_before;
    let mut grouping = SessionGrouping::of(&census);
    if planes.nodes_epoch != nodes.stats().restarts || planes.keep_to_what_is_held(dissection) {
        planes.planes.begin_again();
    }
    let planes_before = stats.restarts;
    planes
        .planes
        .advance(dissection, &grouping, stats, progress, || {
            CensusFold::begin(dissection, filter, &grouping)
        })?;
    // A node census that folded only what is held already covers the planes'
    // scope, and beginning it again would fold the same census; so would every
    // new selector's first call, which must not undo another selector's planes.
    if stats.restarts != planes_before
        && !nodes_began
        && !nodes.covers_only_what_is_held(dissection)
    {
        nodes.begin_again();
        census = nodes.nodes(dissection);
        let held = SessionGrouping::of(&census);
        if held != grouping {
            grouping = held;
            planes.planes.begin_again();
            planes
                .planes
                .advance(dissection, &grouping, stats, progress, || {
                    CensusFold::begin(dissection, filter, &grouping)
                })?;
        }
    }
    planes.nodes_epoch = nodes.stats().restarts;
    let (fold, observed) = planes.planes.folded()?;
    Some((census, fold, observed))
}
