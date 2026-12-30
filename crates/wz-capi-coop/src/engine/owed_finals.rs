// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ends a group owes its members while its socket takes nothing
//! (docs/design/reader-stops-for-room.md, section "A group's read is not stopped"): the Final of each
//! query refused or answered meanwhile, with the Err that leaves before it, kept as the numbers it is
//! written from and never as a message. A group's read goes on whatever the group owes, so an end is
//! kept with no lock and no wait, by the read that refuses a query as by the holder of the group's send
//! place that ends an answer; and as each is a few bytes on the wire, all that is owed leaves together,
//! in as few datagrams as hold it, before whatever else the holder of that place sends
//! (`group::GroupTx::send_finals`).

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use sce_forge_runtime::codec::CodecError;
use wz_session_core::lent_control::ResponseFinalOf;
use wz_session_core::lent_response::ResponseWriter;
use wz_session_core::policy::ErrForm;
use wz_session_core::query_plane::UnsentFinal;
use wz_session_core::reply_stage::ReplyParts;
use wz_session_core::sample::QosLevel;
use wz_session_core::tx_buf::{encoded_len, Layout, WireWriter};

use crate::atomic::portable::{AtomicU32, AtomicU8};
use crate::atomic::{AtomicUsize, Ordering};

/// How many ends a group keeps at once. Past them a refused query's end is dropped and counted, as the
/// group's congestion drops a reply, and an answered one's waits in its query's row.
pub(crate) const OWED_FINALS: usize = if cfg!(feature = "group-host") {
    256
} else {
    32
};

// The places are counted by words that wrap.
const _: () = assert!(OWED_FINALS.is_power_of_two());

/// The bits of a kept end's tag its QoS takes: every field the byte has.
const QOS: u8 = 0b11_1111;
/// Above them, what the end is: nought while the place is not written.
const ALONE: u8 = 1 << 6;
const REFUSED: u8 = 2 << 6;
const CUT: u8 = 3 << 6;

/// The ends a group owes, in the order they were kept: written by any thread, each in the place it
/// reserved, and read and let go of by the holder of the group's send place alone.
pub(super) struct OwedFinals {
    /// The first place kept, moved by the holder of the group's send place.
    head: AtomicUsize,
    /// The place past the last reserved.
    tail: AtomicUsize,
    rids: [AtomicU32; OWED_FINALS],
    /// Written after the request id of its place, and cleared before the head moves past it.
    tags: [AtomicU8; OWED_FINALS],
}

impl Together {
    /// None: the first leaves in datagrams of its own.
    pub(super) const NONE: Self = Self { ends: 0, bytes: 0 };
}

impl OwedFinals {
    /// A group that owes none, made in `slot` where it stays, so no value of the whole lies in a frame.
    pub(super) fn init_in(slot: &mut MaybeUninit<Self>) {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` is storage for one value, each field of which is written once here, its arrays
        // place by place.
        unsafe {
            addr_of_mut!((*at).head).write(AtomicUsize::new(0));
            addr_of_mut!((*at).tail).write(AtomicUsize::new(0));
            let rids = addr_of_mut!((*at).rids).cast::<AtomicU32>();
            let tags = addr_of_mut!((*at).tags).cast::<AtomicU8>();
            for place in 0..OWED_FINALS {
                rids.add(place).write(AtomicU32::new(0));
                tags.add(place).write(AtomicU8::new(0));
            }
        }
    }

    /// Whether the group owes none.
    #[inline(always)]
    pub(super) fn is_empty(&self) -> bool {
        self.tail.load(Ordering::Acquire) == self.head.load(Ordering::Acquire)
    }

    /// Keep `end`, with no lock and no wait: whether there was a place for it.
    pub(super) fn keep(&self, end: &UnsentFinal) -> bool {
        // The head's move is read before the place is reserved, so its tag was cleared. The tail may be
        // read older than the head, which then stands past it: full is the one distance of the two.
        let reserved = self
            .tail
            .try_update(Ordering::AcqRel, Ordering::Acquire, |tail| {
                (tail != self.head.load(Ordering::Acquire).wrapping_add(OWED_FINALS))
                    .then(|| tail.wrapping_add(1))
            });
        let Ok(at) = reserved else {
            return false;
        };
        let kind = if end.is_refusal() {
            REFUSED
        } else if end.is_cut() {
            CUT
        } else {
            ALONE
        };
        if let (Some(rid), Some(tag)) = (
            self.rids.get(at % OWED_FINALS),
            self.tags.get(at % OWED_FINALS),
        ) {
            rid.store(end.rid(), Ordering::Relaxed);
            tag.store(kind | end.qos().raw & QOS, Ordering::Release);
        }
        true
    }

    /// The end kept `nth` from the first, for the holder of the group's send place: `None` past the
    /// last, and at one its thread is writing still, which has the group's ends sent after it.
    pub(super) fn nth(&self, nth: usize) -> Option<UnsentFinal> {
        let head = self.head.load(Ordering::Relaxed);
        if nth >= self.tail.load(Ordering::Acquire).wrapping_sub(head) {
            return None;
        }
        let at = head.wrapping_add(nth) % OWED_FINALS;
        let tag = self.tags.get(at)?.load(Ordering::Acquire);
        let rid = self.rids.get(at)?.load(Ordering::Relaxed);
        let end = UnsentFinal::of(0, rid, 0, QosLevel::from_raw(tag & QOS));
        match tag & !QOS {
            ALONE => Some(end),
            REFUSED => Some(end.refusal()),
            CUT => Some(end.cut()),
            _ => None,
        }
    }

    /// The Err of the first end left apart from its Final, which is owed alone from here on: said by the
    /// holder of the group's send place.
    pub(super) fn err_told(&self) {
        let at = self.head.load(Ordering::Relaxed) % OWED_FINALS;
        if let Some(tag) = self.tags.get(at) {
            tag.store(ALONE | tag.load(Ordering::Relaxed) & QOS, Ordering::Relaxed);
        }
    }

    /// Let go of the first `ends`, which left, by the holder of the group's send place that read them.
    pub(super) fn let_go(&self, ends: usize) {
        let head = self.head.load(Ordering::Relaxed);
        for nth in 0..ends {
            if let Some(tag) = self.tags.get(head.wrapping_add(nth) % OWED_FINALS) {
                tag.store(0, Ordering::Relaxed);
            }
        }
        self.head.store(head.wrapping_add(ends), Ordering::Release);
    }

    /// Let go of every end kept, whose join is over: how many.
    pub(super) fn let_go_all(&self) -> usize {
        let mut gone = 0;
        while self.nth(gone).is_some() {
            gone = gone.wrapping_add(1);
        }
        self.let_go(gone);
        gone
    }

    /// How many ends from the first leave in one message of a frame that `holds` as many bytes as it is
    /// asked of: those of the first's QoS, which is the frame's, each with an Err of the same priority,
    /// and none where the frame does not take even the first so.
    pub(super) fn together(&self, form: ErrForm, holds: impl Fn(usize) -> bool) -> Together {
        let mut fit = Together::NONE;
        let Some(first) = self.nth(0) else {
            return fit;
        };
        let rides = |end: &UnsentFinal| {
            end.qos() == first.qos()
                && err_before(end).is_none_or(|err| {
                    err.with_err_form(form).qos.priority() == first.qos().priority()
                })
        };
        while let Some(end) = self.nth(fit.ends).filter(rides) {
            let write = |out: &mut Layout<'_>| write_end(&end, form, out);
            let bytes = fit
                .bytes
                .saturating_add(encoded_len(WireWriter::new(&write)));
            if !holds(bytes) {
                break;
            }
            fit = Together {
                ends: fit.ends.wrapping_add(1),
                bytes,
            };
        }
        fit
    }

    /// Write the first `ends` into `out`, each behind the Err it leaves after.
    pub(super) fn write(
        &self,
        ends: usize,
        form: ErrForm,
        out: &mut Layout<'_>,
    ) -> Result<(), CodecError> {
        for nth in 0..ends {
            if let Some(end) = self.nth(nth) {
                write_end(&end, form, out)?;
            }
        }
        Ok(())
    }
}

/// The ends one frame takes ([`OwedFinals::together`]), and the bytes they are written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Together {
    pub(super) ends: usize,
    pub(super) bytes: usize,
}

/// The Err `end` leaves behind: why its query was refused, or that its answer was cut. `None` for a
/// Final that leaves alone, and in a build that writes no Err.
pub(super) fn err_before(end: &UnsentFinal) -> Option<ReplyParts<'static>> {
    if end.is_refusal() {
        ReplyParts::refusal(end.rid(), end.qos())
    } else if end.is_cut() {
        ReplyParts::cut(end.rid(), end.qos())
    } else {
        None
    }
}

/// Write `end` into `out`: its Err, named as `form` says, and its Final.
fn write_end(end: &UnsentFinal, form: ErrForm, out: &mut Layout<'_>) -> Result<(), CodecError> {
    if let Some(err) = err_before(end) {
        let err = err.with_err_form(form);
        if let Ok(writer) = ResponseWriter::new(&err) {
            writer.write_wire(out)?;
        }
    }
    let last = ResponseFinalOf {
        request_id: end.rid(),
        qos: end.qos(),
    };
    last.write_wire(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none_owed() -> OwedFinals {
        let mut place = MaybeUninit::uninit();
        OwedFinals::init_in(&mut place);
        // SAFETY: written whole just above.
        unsafe { place.assume_init() }
    }

    fn end(rid: u32) -> UnsentFinal {
        UnsentFinal::of(0, rid, 0, QosLevel::DEFAULT)
    }

    const FORM: ErrForm = ErrForm::of(&wz_session_core::policy::SessionPolicy::defaults());

    /// The ends kept leave in the order they were kept, each as it was kept, across more than twice the
    /// places, so the places come round; one past them is kept nowhere and the others stay. The CONTROL
    /// is a group that owes none. Turned red by an end read back without its Err or its QoS, by one read
    /// out of order, and by one kept over the first where there is no place.
    #[test]
    fn the_ends_kept_leave_in_order_and_one_past_the_places_is_not_kept() {
        let owed = none_owed();
        assert!(owed.is_empty() && owed.nth(0).is_none(), "CONTROL");
        let express = QosLevel::from_raw(0b01_1101);
        let of = |rid: u32| match rid % 3 {
            0 => UnsentFinal::of(0, rid, 0, express),
            1 => end(rid).refusal(),
            _ => end(rid).cut(),
        };
        let mut rid = u32::MAX - 2 * OWED_FINALS as u32;
        for _ in 0..5 {
            for nth in 0..OWED_FINALS as u32 {
                assert!(owed.keep(&of(rid.wrapping_add(nth))), "a place for each");
            }
            assert!(!owed.keep(&end(0)), "one past the places");
            for nth in 0..OWED_FINALS / 2 {
                let kept = of(rid.wrapping_add(nth as u32));
                assert_eq!(owed.nth(nth), Some(kept));
            }
            owed.let_go(OWED_FINALS / 2);
            assert_eq!(owed.let_go_all(), OWED_FINALS / 2, "the rest stayed");
            assert!(owed.is_empty());
            rid = rid.wrapping_add(OWED_FINALS as u32);
        }
    }

    /// An Err that left apart leaves its Final owed alone, of the same QoS, first still, and the next
    /// one's Err owed as it was. Turned red by an Err read as owed again, or by the next one's told.
    #[test]
    fn an_err_that_left_apart_leaves_its_final_owed_alone() {
        let owed = none_owed();
        assert!(owed.keep(&end(1).refusal()) && owed.keep(&end(2).cut()));
        owed.err_told();
        assert_eq!(owed.nth(0), Some(end(1)));
        assert_eq!(owed.nth(1), Some(end(2).cut()), "CONTROL");
    }

    /// As many ends leave together as the frame holds, the bytes counted those written, and none of
    /// another QoS with them. The CONTROL is a frame that holds them all. Turned red by a count that
    /// leaves the Errs out, or by ends of two priorities in one frame.
    #[test]
    fn the_ends_of_one_qos_leave_together_as_far_as_the_frame_holds_them() {
        let owed = none_owed();
        for rid in 0..5 {
            assert!(owed.keep(&end(rid)));
        }
        let urgent = QosLevel::DEFAULT.with_priority(wz_session_core::qos::Priority::RealTime);
        assert!(owed.keep(&UnsentFinal::of(0, 5, 0, urgent)));
        let all = owed.together(FORM, |_| true);
        assert_eq!(all.ends, 5, "CONTROL: those of the first's QoS");
        let write = |out: &mut Layout<'_>| owed.write(all.ends, FORM, out);
        assert_eq!(encoded_len(WireWriter::new(&write)), all.bytes);
        let part = owed.together(FORM, |bytes| bytes < all.bytes);
        assert_eq!(part.ends, 4);
        assert_eq!(owed.together(FORM, |_| false), Together::NONE);
        owed.let_go(5);
        assert_eq!(owed.together(FORM, |_| true).ends, 1, "the urgent one");
    }

    /// The ends kept by the read of a group beside the holder of its send place that reads them, every
    /// schedule of the threads and every stale read the memory model allows them run by the model
    /// checker.
    #[cfg(all(feature = "threads", feature = "model"))]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};

        /// Two ends are kept at once by `keep` while a third thread reads what is owed and lets go of
        /// it, and what it left is read after: each end is read once, as it was kept.
        fn two_ends_kept_at_once_are_each_read_once(keep: fn(&OwedFinals, &UnsentFinal) -> bool) {
            check(move || {
                let owed = none_owed();
                let take = |read: &mut std::vec::Vec<UnsentFinal>| {
                    if let Some(end) = owed.nth(0) {
                        read.push(end);
                        owed.let_go(1);
                    }
                };
                let mut read = std::vec::Vec::new();
                scope(|threads| {
                    threads.spawn(|| assert!(keep(&owed, &end(1))));
                    threads.spawn(|| assert!(keep(&owed, &end(2).refusal())));
                    take(&mut read);
                });
                take(&mut read);
                take(&mut read);
                read.sort_unstable_by_key(UnsentFinal::rid);
                assert_eq!(read, [end(1), end(2).refusal()], "an end lost or torn");
            });
        }

        /// Turned red by a place two threads write, by an end read before its thread wrote it, and by
        /// one refused with places left, its thread having read the tail older than the head
        /// (`OwedFinals::keep`).
        #[test]
        fn ends_kept_by_two_threads_at_once_are_each_read_once() {
            two_ends_kept_at_once_are_each_read_once(OwedFinals::keep);
        }

        /// CONTROL of the test above: an end whose tag is written before its request id is read with
        /// the request id its place held before.
        #[test]
        #[should_panic(expected = "an end lost or torn")]
        fn an_end_whose_tag_is_written_first_is_read_torn() {
            two_ends_kept_at_once_are_each_read_once(|owed, end| {
                let at = owed.tail.fetch_add(1, Ordering::AcqRel);
                let kind = if end.is_refusal() { REFUSED } else { ALONE };
                owed.tags[at].store(kind | end.qos().raw & QOS, Ordering::Release);
                owed.rids[at].store(end.rid(), Ordering::Relaxed);
                true
            });
        }

        /// An end kept in the place another is let go of meanwhile is kept whole or finds none, and is
        /// never read as the one before it. Turned red by a place given again before it is cleared
        /// (`OwedFinals::let_go`), whose old tag stands over the new request id.
        #[test]
        fn an_end_kept_in_a_place_let_go_of_meanwhile_is_read_as_itself() {
            check(|| {
                let owed = none_owed();
                for rid in 0..OWED_FINALS as u32 {
                    assert!(owed.keep(&end(rid)));
                }
                let new = end(u32::MAX).refusal();
                let mut kept = false;
                scope(|threads| {
                    threads.spawn(|| kept = owed.keep(&new));
                    owed.let_go(1);
                    let read = owed.nth(OWED_FINALS - 1);
                    assert!(read.is_none() || read == Some(new), "{read:?}");
                });
                let read = owed.nth(OWED_FINALS - 1);
                assert_eq!(read, kept.then_some(new));
            });
        }
    }
}
