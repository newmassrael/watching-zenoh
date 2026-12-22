// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The put each write filter's plan prepared ([`HeldPuts`]): kept and read as plain values under
//! one lock, the session's send lock where every send holds it and a lock of the puts' own where
//! each face's send is apart, beside a mark of the places that keep one, which a hold of the
//! session's lock alone clears.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

use super::*;
use crate::handed::FaceSlots;
use crate::lent_push::KeptHead;
use crate::named_key::NamedKey;
use crate::publish_options::PlainPutParams;

/// How a kept put is written: from the head, to the faces its take reached, or to the session's
/// groups, its key named by a declaration.
#[derive(Clone, Copy)]
enum Goes {
    Faces(KeptHead),
    Groups(crate::wire_id::ExprId),
}

/// One row's put, as the take that kept it read it ([`HeldPuts::read`]): the facts it is sent from,
/// and either the head it is written from and the faces it goes to, or the declaration the
/// session's groups are told its key by.
#[derive(Clone, Copy)]
pub struct Kept<const WORDS: usize> {
    filter: WriteFilterHandle,
    /// The text of the row's key, where the session's key arena keeps it.
    key: NonNull<str>,
    params: PlainPutParams,
    goes: Goes,
    /// The faces the take reached, none for a put of the groups. Beside `goes` and not in it: the
    /// set is aligned as a word, and in the enum its place past the head's bytes cost each slot two
    /// words of padding.
    reached: FaceSlots<WORDS>,
}

impl<const WORDS: usize> Kept<WORDS> {
    /// The text of the filter's key.
    ///
    /// # Safety
    /// The row the put was kept for stands for `'k`: its text lies in the session's key arena,
    /// unmoved while the row stands. A put of the row's own entity holds this, as the entity's
    /// owner, the one that lets the row go, cannot while its put runs.
    #[inline(always)]
    pub unsafe fn text<'k>(&self) -> &'k str {
        // SAFETY: the caller's contract.
        unsafe { self.key.as_ref() }
    }

    /// The filter's key, named by the declaration the head was written for: `None` for a put of
    /// the groups, and for a head that names no declaration.
    ///
    /// # Safety
    /// As for [`Self::text`].
    #[inline(always)]
    pub unsafe fn named<'k>(&self) -> Option<NamedKey<'k>> {
        // SAFETY: the caller's contract.
        NamedKey::by_head(unsafe { self.text() }, &self.head()?.0)
    }

    /// The Put's head, as a link judged it, `None` for a put of the groups.
    #[inline(always)]
    pub fn head(&self) -> Option<KeptHead> {
        match self.goes {
            Goes::Faces(head) => Some(head),
            Goes::Groups(_) => None,
        }
    }

    /// The declaration the groups are told the key by, `0` for the literal key: `None` for a put
    /// of the faces.
    #[inline(always)]
    pub fn group_mapping(&self) -> Option<crate::wire_id::ExprId> {
        match self.goes {
            Goes::Groups(mapping_id) => Some(mapping_id),
            Goes::Faces(_) => None,
        }
    }

    /// The facts the Put is sent from.
    #[inline(always)]
    pub fn params(&self) -> &PlainPutParams {
        &self.params
    }

    /// The faces the take that kept it reached.
    #[inline(always)]
    pub fn reached(&self) -> &FaceSlots<WORDS> {
        &self.reached
    }
}

/// The put each write filter's plan prepared, a slot a row, every one kept and read under one lock
/// of the session's (the puts' lock), `WORDS` the words of a set of the session's faces. A hold of
/// the session's lock that moves what a plan stands on forgets every one without that lock
/// ([`Self::forget_all`]): a read sees the mark, which is cleared, and a read that saw it before
/// is of a put sent as one taken before the hold was.
///
/// A slot is written the first time a put is kept in it, not with the puts: a session's open makes
/// the marks alone. Laid out as declared (`repr(C)`), what the open writes first and the slots
/// last, so the pages of the slots are not touched until a put is kept.
#[repr(C)]
pub struct HeldPuts<const WORDS: usize> {
    /// The places whose slot keeps a put.
    kept: Places,
    /// Set while a thread is at a slot, so that a run of the model checker in which two are there
    /// at once, one of them without the puts' lock, fails ([`Self::at_slots`]).
    #[cfg(feature = "model")]
    reached_now: crate::atomic::AtomicBool,
    slots: [UnsafeCell<MaybeUninit<Kept<WORDS>>>; FILTER_ROWS],
}

/// A thread at the puts' slots in a run of the model checker ([`HeldPuts::at_slots`]).
#[cfg(feature = "model")]
struct AtSlots<'a>(&'a crate::atomic::AtomicBool);

#[cfg(feature = "model")]
impl Drop for AtSlots<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

// SAFETY: a slot is written and read under one lock alone (`Self::keep`, `Self::read`), so no two
// threads reach it at once, and it is read only once its place is marked, after it was written.
// The text a slot names is read by a caller for whom it stands, as a `&str`, which is `Sync`.
unsafe impl<const WORDS: usize> Sync for HeldPuts<WORDS> {}
// SAFETY: a slot names its text by where it lies and owns nothing of it.
unsafe impl<const WORDS: usize> Send for HeldPuts<WORDS> {}

impl<const WORDS: usize> Default for HeldPuts<WORDS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const WORDS: usize> HeldPuts<WORDS> {
    /// No put kept.
    pub const fn new() -> Self {
        Self {
            kept: Places::new(),
            slots: [const { UnsafeCell::new(MaybeUninit::uninit()) }; FILTER_ROWS],
            #[cfg(feature = "model")]
            reached_now: crate::atomic::AtomicBool::new(false),
        }
    }

    /// The calling thread at the slots until the answer drops, a point of the model checker at
    /// each end. The slots are plain values, whose copy the checker passes in one step, so a copy
    /// made beside a write would go unseen; the lock both are made under is what it is asked of.
    #[cfg(feature = "model")]
    fn at_slots(&self) -> AtSlots<'_> {
        assert!(
            !self.reached_now.swap(true, Ordering::Relaxed),
            "two threads at the prepared puts' slots at once: one holds no lock of theirs"
        );
        AtSlots(&self.reached_now)
    }

    /// Make the puts at `at`, none kept, and no slot written.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing reads the puts there
    /// while they are made.
    pub unsafe fn init_at(at: NonNull<Self>) {
        // SAFETY: the caller's contract; the slots are left as they lie, which their type allows.
        unsafe {
            addr_of_mut!((*at.as_ptr()).kept).write(Places::new());
            #[cfg(feature = "model")]
            addr_of_mut!((*at.as_ptr()).reached_now).write(crate::atomic::AtomicBool::new(false));
        }
    }

    /// Keep `put` at its row's place.
    ///
    /// # Safety
    /// As for [`Self::keep`].
    unsafe fn put(&self, put: Kept<WORDS>) {
        #[cfg(feature = "model")]
        let _here = self.at_slots();
        let at = put.filter.place();
        if let Some(slot) = self.slots.get(at) {
            // SAFETY: the caller holds the lock every slot is reached under.
            unsafe { slot.get().write(MaybeUninit::new(put)) };
            self.kept.set(at, true, Ordering::Relaxed);
        }
    }

    /// Keep the bare put of write filter `filter`: on `key`, the text of the filter's key in
    /// the session's key arena, written from `head` and sent from `params`, to the faces `reached`
    /// the take that sends it found.
    ///
    /// # Safety
    /// The caller holds the puts' lock, which every other keep and read of these puts is made
    /// under, and the session's lock, which [`Self::forget_all`] is.
    pub unsafe fn keep(
        &self,
        filter: WriteFilterHandle,
        key: &str,
        head: KeptHead,
        params: PlainPutParams,
        reached: &FaceSlots<WORDS>,
    ) {
        // SAFETY: the caller's contract.
        unsafe {
            self.put(Kept {
                filter,
                key: NonNull::from(key),
                params,
                goes: Goes::Faces(head),
                reached: *reached,
            });
        }
    }

    /// Keep the put of write filter `filter` on a session whose puts go to its groups alone: on
    /// `key`, the text of the filter's key in the session's key arena, named for the groups by the
    /// declaration `mapping_id` (`0` for the literal key) and sent from `params`, as a take found
    /// it sent to every group.
    ///
    /// # Safety
    /// As for [`Self::keep`].
    pub unsafe fn keep_group(
        &self,
        filter: WriteFilterHandle,
        key: &str,
        mapping_id: crate::wire_id::ExprId,
        params: PlainPutParams,
    ) {
        // SAFETY: the caller's contract.
        unsafe {
            self.put(Kept {
                filter,
                key: NonNull::from(key),
                params,
                goes: Goes::Groups(mapping_id),
                reached: FaceSlots::none(0),
            });
        }
    }

    /// Forget every put kept: what a plan stands on, a row's way or its node, or a verdict moved.
    /// Under the session's lock, before it is let go of, and not under the puts' lock.
    pub fn forget_all(&self) {
        self.kept.clear();
    }

    /// Whether a put may be kept for the row `filter` names, read with no lock: a row whose place
    /// is not marked keeps none, and one marked is read under the lock (`Self::read`), which finds
    /// it gone where a forget cleared the mark since. What lets a put no plan stands for take no
    /// lock to learn so.
    #[inline(always)]
    pub fn marked(&self, filter: WriteFilterHandle) -> bool {
        self.kept.contains(filter.place(), Ordering::Relaxed)
    }

    /// The put kept for the row `filter` names, as it lies: `None` where none is kept for that row,
    /// or one was forgotten since.
    ///
    /// # Safety
    /// The caller holds the puts' lock, and holds it for as long as it reads the answer, which the
    /// next keep writes over: one that lets go of the lock reads a copy.
    #[inline(always)]
    pub unsafe fn read(&self, filter: WriteFilterHandle) -> Option<&Kept<WORDS>> {
        #[cfg(feature = "model")]
        let _here = self.at_slots();
        let at = filter.place();
        if !self.kept.contains(at, Ordering::Relaxed) {
            return None;
        }
        // SAFETY: the place is marked, so its slot was written, under the lock the caller holds.
        let kept = unsafe { (*self.slots.get(at)?.get()).assume_init_ref() };
        (kept.filter == filter).then_some(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qos::Priority;
    use crate::sample::QosLevel;
    use core::num::NonZeroU32;

    const WORDS: usize = 2;

    /// The handle of the row at the first place, taken at `generation`.
    fn handle(generation: u32) -> WriteFilterHandle {
        WriteFilterHandle::from_bits(
            NonZeroU32::new(generation.wrapping_shl(16) | 1).expect("an index of one"),
        )
        .expect("a handle's word")
    }

    fn params(qos: Option<QosLevel>) -> PlainPutParams {
        PlainPutParams {
            destination: Locality::Remote,
            qos,
            reliable: true,
            express: false,
            priority: Priority::Data,
        }
    }

    fn head(id: crate::wire_id::ExprId) -> KeptHead {
        KeptHead(
            crate::lent_push::PutHead::new(id, QosLevel::DEFAULT)
                .expect("a head of a declared key"),
        )
    }

    /// The faces a take read at the mark `as_of` reached: the places `at`.
    fn reached(as_of: u64, at: &[usize]) -> FaceSlots<WORDS> {
        let mut set = FaceSlots::none(as_of);
        for place in at {
            set.insert(*place);
        }
        set
    }

    /// A kept put is read back through its row's handle as the take kept it, its key named by the
    /// head's declaration; a handle of the slot's other generation reads none, nor does any after
    /// every put was forgotten, until a take keeps one again. Turned red by a read that does not
    /// compare the row's handle (`HeldPuts::read`) or a forget that leaves a mark.
    #[test]
    fn a_held_put_is_read_through_its_own_handle_until_forgotten() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(3);
        let key = "demo/held";
        // SAFETY: one thread keeps and reads, and `key` outlives every read.
        let read = |filter| unsafe { puts.read(filter) }.copied();
        // SAFETY: as above.
        let named = |put: &Kept<WORDS>| unsafe { put.named() }.expect("a put of the faces");
        // SAFETY: as above.
        let keep = |id, qos, at: &[usize]| unsafe {
            puts.keep(row, key, head(id), params(qos), &reached(5, at));
        };
        assert!(read(row).is_none(), "nothing kept yet");

        keep(7, None, &[0, 64 + 3]);
        let put = read(row).expect("the put kept");
        assert_eq!(named(&put).text(), key);
        assert!(head(7).0.names(named(&put).wire()), "named by the head");
        assert_eq!((put.head(), *put.params()), (Some(head(7)), params(None)));
        assert!(*put.reached() == reached(5, &[0, 64 + 3]));
        assert!(
            read(handle(4)).is_none(),
            "a later row at the same place reads none"
        );

        puts.forget_all();
        assert!(read(row).is_none(), "forgotten");
        keep(9, Some(QosLevel::DEFAULT), &[1]);
        let again = read(row).expect("CONTROL: kept again");
        assert_eq!(again.head(), Some(head(9)));
        assert!(*again.reached() == reached(5, &[1]), "the later take's");
    }

    /// A put of the groups is none of the faces and the other way round, and either is forgotten
    /// with every other. Turned red by a kept put that answers as the other form
    /// (`Kept::named`, `Kept::group_mapping`).
    #[test]
    fn a_held_group_put_is_read_as_the_groups_alone_until_forgotten() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(2);
        let key = "demo/group/held";
        // SAFETY: one thread keeps and reads, and `key` outlives every read.
        let faces = |filter| unsafe { puts.read(filter)?.named() };
        // SAFETY: as above.
        let groups = |filter| unsafe { puts.read(filter) }?.group_mapping();
        // SAFETY: as above.
        unsafe { puts.keep_group(row, key, 9, params(None)) };
        assert_eq!(groups(row), Some(9), "the put of the groups kept");
        // SAFETY: as above.
        let put = unsafe { puts.read(row) }.expect("the same put");
        // SAFETY: as above.
        assert_eq!((unsafe { put.text() }, *put.params()), (key, params(None)));
        assert!(faces(row).is_none(), "no put of the faces");
        assert!(
            groups(handle(3)).is_none(),
            "a later row at the same place reads none"
        );
        // SAFETY: as above.
        unsafe { puts.keep(row, key, head(7), params(None), &reached(3, &[0])) };
        assert!(groups(row).is_none(), "none of the groups");
        assert!(
            faces(row).is_some(),
            "CONTROL: the put of the faces is read"
        );
        // SAFETY: as above.
        unsafe { puts.keep_group(row, key, 0, params(None)) };
        assert_eq!(groups(row), Some(0));
        puts.forget_all();
        assert!(groups(row).is_none(), "forgotten");
    }

    /// The mark a put reads with no lock says whether a put may be kept at a row's place: none
    /// before a keep, one from the keep until every put is forgotten. It names the place alone, so
    /// a later row at the same place is marked, and the read under the lock reads none for it.
    /// Turned red by a mark a keep leaves unset or a forget leaves set (`HeldPuts::marked`).
    #[test]
    fn a_held_put_is_marked_from_its_keep_until_it_is_forgotten() {
        let puts = HeldPuts::<WORDS>::new();
        let row = handle(3);
        assert!(!puts.marked(row), "nothing kept yet");
        // SAFETY: one thread keeps and reads, and the key outlives every read.
        unsafe { puts.keep(row, "demo/marked", head(7), params(None), &reached(1, &[0])) };
        assert!(puts.marked(row), "kept");
        assert!(
            puts.marked(handle(4)),
            "the place's mark, whichever row stands there"
        );
        // SAFETY: as above.
        assert!(
            unsafe { puts.read(handle(4)) }.is_none(),
            "which the read under the lock tells apart"
        );
        puts.forget_all();
        assert!(!puts.marked(row), "forgotten");
    }

    /// A slot of a set of one word is eight words, no more than its parts and no padding, on a
    /// target of 64-bit words: a session reserves one for each filter it may declare, whether or
    /// not a put is ever kept there. Turned red by a set of faces laid where the head's bytes or a
    /// count as wide as a pointer leave room unused before it.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_slot_of_one_word_of_faces_is_eight_words() {
        assert_eq!(core::mem::size_of::<Kept<1>>(), 64);
        assert_eq!(core::mem::size_of::<Kept<2>>(), 64 + 8, "a word a word");
    }

    /// Puts made again where others lay keep none of them, though the slots lie as they were.
    /// Turned red by puts made again with the marks they were kept by (`HeldPuts::init_at`).
    #[test]
    fn held_puts_made_again_where_they_lay_read_none_of_what_was_kept() {
        let mut lay = MaybeUninit::<HeldPuts<WORDS>>::uninit();
        let at = NonNull::from(&mut lay).cast::<HeldPuts<WORDS>>();
        let key = "demo/again";
        let read = || {
            // SAFETY: made below before each call, and read on this thread alone.
            unsafe { at.as_ref().read(handle(3)) }.is_some()
        };
        // SAFETY: `at` is a place of a `HeldPuts`, which nothing reads while it is made.
        unsafe { HeldPuts::init_at(at) };
        assert!(!read());
        // SAFETY: made above, and reached on this thread alone.
        unsafe {
            at.as_ref()
                .keep(handle(3), key, head(7), params(None), &reached(1, &[0]));
        }
        assert!(read(), "CONTROL: the put kept is read");
        // SAFETY: as above.
        unsafe { HeldPuts::init_at(at) };
        assert!(!read(), "the same handle, of puts made again");
    }

    /// The marks, which a session's open writes, lie before the slots, which it does not, and the
    /// slots end the puts. Turned red by the compiler's order of the fields, which laid the marks
    /// after the slots.
    #[test]
    fn the_marks_lie_before_the_slots() {
        type Puts = HeldPuts<WORDS>;
        let slots = core::mem::offset_of!(Puts, slots);
        assert!(core::mem::offset_of!(Puts, kept) < slots);
        let end =
            slots + core::mem::size_of::<[UnsafeCell<MaybeUninit<Kept<WORDS>>>; FILTER_ROWS]>();
        assert!(core::mem::size_of::<Puts>() - end < core::mem::align_of::<Puts>());
    }
}
