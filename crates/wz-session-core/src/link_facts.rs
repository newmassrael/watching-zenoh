// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The facts of a link the session reads while it sends and while it negotiates, copied from the
//! link's driver once, where the link is placed, and read after that with no driver asked.
//!
//! A link's frame bounds, its batch framing, whether it reports its wire writes, the key its peer
//! proved and its kind do not change for the life of the link: each is settled before the link is
//! handed to a session (a stream is placed once it is made and its channel's handshake is over).
//! So the session holds them as its own ([`PlacedFacts`]), written by the placement and again by
//! the placement of the link a reconnect dials, and none is borrowed from the driver: the facts are
//! there whether or not the link they came from can still be reached. Each is a word a send reads
//! with a load ([`FactWords`]).
//!
//! The link's two ends and its subject are not copied: no send and no negotiation reads them, and
//! their readers (the faces' rows, the admin space, the stats labels, an interceptor's rule) ask
//! the link itself when they read (`crate::transport_tx::LinkTx::with_ends`, `with_subject`),
//! so a build that compiles none of those readers copies neither at any placement.

use core::sync::atomic::Ordering;

use crate::credential_identity::CREDENTIAL_ZID_BYTES;
use crate::link::{BoxedLinkDriver, LinkKind, SessionRuntime};
use crate::reliability::Reliability;
use crate::runtime_cell::WordCell;

/// The facts of one link, as its driver answers them where the link is placed
/// ([`Self::of`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkFacts {
    reliable_mtu: usize,
    best_effort_mtu: usize,
    rx_capacity: usize,
    reliable_prefixed: bool,
    best_effort_prefixed: bool,
    #[cfg(feature = "link-wire-reports")]
    reports_wire_writes: bool,
    #[cfg(feature = "link-wire-reports")]
    reliable_apart: bool,
    #[cfg(feature = "link-wire-reports")]
    best_effort_apart: bool,
    peer_credential_zid: Option<[u8; CREDENTIAL_ZID_BYTES]>,
    kind: Option<LinkKind>,
}

impl LinkFacts {
    /// The facts `driver` answers now: what the session reads of its link from here on.
    pub fn of<D: BoxedLinkDriver + ?Sized>(driver: &D) -> Self {
        #[cfg(feature = "alloc")]
        let kind = driver.link_subject().and_then(|subject| subject.kind);
        #[cfg(not(feature = "alloc"))]
        let kind = None;
        Self {
            reliable_mtu: driver.link_mtu_for(Reliability::Reliable),
            best_effort_mtu: driver.link_mtu_for(Reliability::BestEffort),
            rx_capacity: driver.link_rx_capacity(),
            reliable_prefixed: driver.batch_length_prefixed_for(Reliability::Reliable),
            best_effort_prefixed: driver.batch_length_prefixed_for(Reliability::BestEffort),
            #[cfg(feature = "link-wire-reports")]
            reports_wire_writes: driver.reports_wire_writes(),
            #[cfg(feature = "link-wire-reports")]
            reliable_apart: driver.carries_apart(Reliability::Reliable),
            #[cfg(feature = "link-wire-reports")]
            best_effort_apart: driver.carries_apart(Reliability::BestEffort),
            peer_credential_zid: driver.peer_credential_zid(),
            kind,
        }
    }

    /// The facts of the link `place` holds, read through its hold; the facts of no link
    /// ([`Self::none`]) for a place that resolves to none.
    pub fn placed_in<R: SessionRuntime>(place: &R::LinkPlace) -> Self {
        match R::hold_link(place) {
            Some(link) => Self::of(&*link),
            None => Self::none(),
        }
    }

    /// The facts of no link: one that carries and receives nothing, frames no batch, proved no key
    /// and names no kind, end or subject. What a half reads whose link resolved to nothing where it
    /// was made.
    pub fn none() -> Self {
        Self {
            reliable_mtu: 0,
            best_effort_mtu: 0,
            rx_capacity: 0,
            reliable_prefixed: false,
            best_effort_prefixed: false,
            #[cfg(feature = "link-wire-reports")]
            reports_wire_writes: false,
            #[cfg(feature = "link-wire-reports")]
            reliable_apart: false,
            #[cfg(feature = "link-wire-reports")]
            best_effort_apart: false,
            peer_credential_zid: None,
            kind: None,
        }
    }

    /// The largest frame of `class` the link carries
    /// ([`BoxedLinkDriver::link_mtu_for`]).
    pub fn mtu_for(&self, class: Reliability) -> usize {
        match class {
            Reliability::Reliable => self.reliable_mtu,
            Reliability::BestEffort => self.best_effort_mtu,
        }
    }

    /// The largest frame the link receives ([`BoxedLinkDriver::link_rx_capacity`]).
    pub fn rx_capacity(&self) -> usize {
        self.rx_capacity
    }

    /// Whether the link writes each batch of `class` behind its length
    /// ([`BoxedLinkDriver::batch_length_prefixed_for`]).
    pub fn length_prefixed_for(&self, class: Reliability) -> bool {
        match class {
            Reliability::Reliable => self.reliable_prefixed,
            Reliability::BestEffort => self.best_effort_prefixed,
        }
    }

    /// Whether the link reports when its writer put bytes on the wire
    /// ([`BoxedLinkDriver::reports_wire_writes`]).
    #[cfg(feature = "link-wire-reports")]
    pub fn reports_wire_writes(&self) -> bool {
        self.reports_wire_writes
    }

    /// Whether frames of `class` leave by a carriage of their own
    /// ([`BoxedLinkDriver::carries_apart`]).
    #[cfg(feature = "link-wire-reports")]
    pub fn carries_apart(&self, class: Reliability) -> bool {
        match class {
            Reliability::Reliable => self.reliable_apart,
            Reliability::BestEffort => self.best_effort_apart,
        }
    }

    /// The zid of the key the link's peer proved inside a secure channel
    /// ([`BoxedLinkDriver::peer_credential_zid`]), `None` where it proved none.
    pub fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.peer_credential_zid
    }

    /// The kind its subject names ([`LinkSubject::kind`](crate::link::LinkSubject::kind)),
    /// `None` for a link that names no subject, as every link of a build without `alloc` is.
    pub fn kind(&self) -> Option<LinkKind> {
        self.kind
    }
}

/// The facts a session holds of the link placed under it, as words ([`FactWords`]). Written whole
/// by a placement ([`Self::place`]).
pub struct PlacedFacts<R: SessionRuntime> {
    words: FactWords<R::Word>,
}

impl<R: SessionRuntime> PlacedFacts<R> {
    /// The facts of the first link placed.
    pub fn of(facts: LinkFacts) -> Self {
        Self {
            words: FactWords::of(&facts),
        }
    }

    /// Write `facts` over those held: the placement of the next link, a reconnect's.
    pub fn place(&self, facts: LinkFacts) {
        self.words.place(&facts);
    }

    /// The scalar facts, each read with a load.
    #[inline]
    pub fn words(&self) -> &FactWords<R::Word> {
        &self.words
    }
}

/// The bits of [`FactWords`]'s flag word.
const RELIABLE_PREFIXED: u64 = 1 << 0;
const BEST_EFFORT_PREFIXED: u64 = 1 << 1;
#[cfg(feature = "link-wire-reports")]
const REPORTS_WIRE_WRITES: u64 = 1 << 2;
#[cfg(feature = "link-wire-reports")]
const RELIABLE_APART: u64 = 1 << 3;
#[cfg(feature = "link-wire-reports")]
const BEST_EFFORT_APART: u64 = 1 << 4;
const HAS_CREDENTIAL: u64 = 1 << 5;

/// The bytes of the credential's zid one word holds: a word's.
const ZID_HALF: usize = core::mem::size_of::<u64>();

/// A link's scalar facts as words of the runtime's (an atomic where threads hold the link, a cell
/// where one task does), so a send reads one with a load and takes no lock. Written by a
/// placement, which runs while no frame is being sent on the link: the first before the link's
/// half exists, a reconnect's while its send gate is closed.
pub struct FactWords<W: WordCell> {
    reliable_mtu: W,
    best_effort_mtu: W,
    rx_capacity: W,
    flags: W,
    zid: [W; 2],
    kind: W,
}

/// `value` as a word; a bound past a word's reads as the word's largest, which bounds nothing.
fn size_word(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// The size a word holds; written from a `usize` ([`size_word`]), so it fits one.
fn word_size(word: u64) -> usize {
    usize::try_from(word).unwrap_or(usize::MAX)
}

/// `kind` as a word: its place in [`LinkKind::ALL`] past one, `0` for none.
fn kind_word(kind: Option<LinkKind>) -> u64 {
    kind.and_then(|kind| LinkKind::ALL.iter().position(|each| *each == kind))
        .and_then(|at| u64::try_from(at).ok())
        .map_or(0, |at| at.saturating_add(1))
}

/// The kind a word holds ([`kind_word`]).
fn word_kind(word: u64) -> Option<LinkKind> {
    let at = usize::try_from(word.checked_sub(1)?).ok()?;
    LinkKind::ALL.get(at).copied()
}

/// `bit` when `set`, else no bit.
const fn bit(set: bool, bit: u64) -> u64 {
    if set {
        bit
    } else {
        0
    }
}

impl<W: WordCell> FactWords<W> {
    /// The words of `facts`.
    pub fn of(facts: &LinkFacts) -> Self {
        let (flags, [low, high]) = Self::packed(facts);
        Self {
            reliable_mtu: W::new(size_word(facts.reliable_mtu)),
            best_effort_mtu: W::new(size_word(facts.best_effort_mtu)),
            rx_capacity: W::new(size_word(facts.rx_capacity)),
            flags: W::new(flags),
            zid: [W::new(low), W::new(high)],
            kind: W::new(kind_word(facts.kind)),
        }
    }

    /// Write the scalars of `facts` over the words: the placement of the link they are the facts
    /// of.
    pub fn place(&self, facts: &LinkFacts) {
        let (flags, [low, high]) = Self::packed(facts);
        self.reliable_mtu
            .store(size_word(facts.reliable_mtu), Ordering::Release);
        self.best_effort_mtu
            .store(size_word(facts.best_effort_mtu), Ordering::Release);
        self.rx_capacity
            .store(size_word(facts.rx_capacity), Ordering::Release);
        let [zid_low, zid_high] = &self.zid;
        zid_low.store(low, Ordering::Release);
        zid_high.store(high, Ordering::Release);
        self.kind.store(kind_word(facts.kind), Ordering::Release);
        self.flags.store(flags, Ordering::Release);
    }

    /// The flag word and the zid's two words of `facts`.
    fn packed(facts: &LinkFacts) -> (u64, [u64; 2]) {
        let flags = bit(facts.reliable_prefixed, RELIABLE_PREFIXED)
            | bit(facts.best_effort_prefixed, BEST_EFFORT_PREFIXED)
            | bit(facts.peer_credential_zid.is_some(), HAS_CREDENTIAL);
        #[cfg(feature = "link-wire-reports")]
        let flags = flags
            | bit(facts.reports_wire_writes, REPORTS_WIRE_WRITES)
            | bit(facts.reliable_apart, RELIABLE_APART)
            | bit(facts.best_effort_apart, BEST_EFFORT_APART);
        let zid = facts.peer_credential_zid.unwrap_or_default();
        let mut words = [0u64; 2];
        for (word, half) in words.iter_mut().zip(zid.chunks_exact(ZID_HALF)) {
            let mut bytes = [0u8; 8];
            for (to, from) in bytes.iter_mut().zip(half) {
                *to = *from;
            }
            *word = u64::from_le_bytes(bytes);
        }
        (flags, words)
    }

    /// Whether the flag word holds `bit`.
    #[inline]
    fn flag(&self, bit: u64) -> bool {
        self.flags.load(Ordering::Acquire) & bit != 0
    }

    /// See [`LinkFacts::mtu_for`].
    #[inline]
    pub fn mtu_for(&self, class: Reliability) -> usize {
        let word = match class {
            Reliability::Reliable => &self.reliable_mtu,
            Reliability::BestEffort => &self.best_effort_mtu,
        };
        word_size(word.load(Ordering::Acquire))
    }

    /// See [`LinkFacts::rx_capacity`].
    #[inline]
    pub fn rx_capacity(&self) -> usize {
        word_size(self.rx_capacity.load(Ordering::Acquire))
    }

    /// See [`LinkFacts::length_prefixed_for`].
    #[inline]
    pub fn length_prefixed_for(&self, class: Reliability) -> bool {
        self.flag(match class {
            Reliability::Reliable => RELIABLE_PREFIXED,
            Reliability::BestEffort => BEST_EFFORT_PREFIXED,
        })
    }

    /// See [`LinkFacts::reports_wire_writes`].
    #[cfg(feature = "link-wire-reports")]
    #[inline]
    pub fn reports_wire_writes(&self) -> bool {
        self.flag(REPORTS_WIRE_WRITES)
    }

    /// See [`LinkFacts::carries_apart`].
    #[cfg(feature = "link-wire-reports")]
    #[inline]
    pub fn carries_apart(&self, class: Reliability) -> bool {
        self.flag(match class {
            Reliability::Reliable => RELIABLE_APART,
            Reliability::BestEffort => BEST_EFFORT_APART,
        })
    }

    /// See [`LinkFacts::peer_credential_zid`].
    pub fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        if !self.flag(HAS_CREDENTIAL) {
            return None;
        }
        let mut zid = [0u8; CREDENTIAL_ZID_BYTES];
        for (half, word) in zid.chunks_exact_mut(ZID_HALF).zip(&self.zid) {
            let bytes = word.load(Ordering::Acquire).to_le_bytes();
            for (to, from) in half.iter_mut().zip(bytes) {
                *to = from;
            }
        }
        Some(zid)
    }

    /// See [`LinkFacts::kind`].
    #[inline]
    pub fn kind(&self) -> Option<LinkKind> {
        word_kind(self.kind.load(Ordering::Acquire))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "alloc")]
    use crate::link::LinkSubject;
    use crate::link::{LinkEnds, LinkSendOutcome};
    use core::cell::Cell;

    /// A link whose every fact differs between the two classes and from the defaults.
    struct Particular {
        zid: Option<[u8; CREDENTIAL_ZID_BYTES]>,
        #[cfg(feature = "alloc")]
        subject: LinkSubject,
    }

    impl Particular {
        fn proving(zid: Option<[u8; CREDENTIAL_ZID_BYTES]>) -> Self {
            Self {
                zid,
                #[cfg(feature = "alloc")]
                subject: LinkSubject {
                    kind: Some(LinkKind::Quic),
                    ..LinkSubject::UNKNOWN
                },
            }
        }
    }

    const LOCAL: &str = "/run/wz/local.sock";
    const PEER: &str = "/run/wz/peer.sock";

    impl BoxedLinkDriver for Particular {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close_blocking(&self) {}
        fn link_mtu_for(&self, class: Reliability) -> usize {
            match class {
                Reliability::Reliable => 9_000,
                Reliability::BestEffort => 1_200,
            }
        }
        fn link_rx_capacity(&self) -> usize {
            256
        }
        fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
            class == Reliability::Reliable
        }
        #[cfg(feature = "link-wire-reports")]
        fn reports_wire_writes(&self) -> bool {
            true
        }
        #[cfg(feature = "link-wire-reports")]
        fn carries_apart(&self, class: Reliability) -> bool {
            class == Reliability::BestEffort
        }
        fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
            self.zid
        }
        #[cfg(feature = "alloc")]
        fn link_subject(&self) -> Option<&LinkSubject> {
            Some(&self.subject)
        }
        fn link_ends(&self) -> Option<LinkEnds<'_>> {
            Some(LinkEnds::named(LinkKind::UnixsockStream, LOCAL, PEER))
        }
    }

    /// A link that answers nothing of its own: every fact the trait's default.
    struct Plain;

    impl BoxedLinkDriver for Plain {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close_blocking(&self) {}
    }

    fn zid() -> [u8; CREDENTIAL_ZID_BYTES] {
        core::array::from_fn(|at| {
            u8::try_from(at)
                .unwrap_or(0)
                .wrapping_mul(17)
                .wrapping_add(1)
        })
    }

    /// Each scalar the words hold, read back as the facts' own.
    fn assert_words_hold<W: WordCell>(words: &FactWords<W>, facts: &LinkFacts) {
        for class in [Reliability::Reliable, Reliability::BestEffort] {
            assert_eq!(words.mtu_for(class), facts.mtu_for(class), "{class:?}");
            assert_eq!(
                words.length_prefixed_for(class),
                facts.length_prefixed_for(class),
                "{class:?}"
            );
            #[cfg(feature = "link-wire-reports")]
            assert_eq!(
                words.carries_apart(class),
                facts.carries_apart(class),
                "{class:?}"
            );
        }
        assert_eq!(words.rx_capacity(), facts.rx_capacity());
        #[cfg(feature = "link-wire-reports")]
        assert_eq!(words.reports_wire_writes(), facts.reports_wire_writes());
        assert_eq!(words.peer_credential_zid(), facts.peer_credential_zid());
        assert_eq!(words.kind(), facts.kind());
    }

    /// The facts are the driver's answers, class by class, and the words give back each of them.
    /// Turned red by a class read off the other's word, or by a flag, a zid byte or the kind lost
    /// in the packing.
    #[test]
    fn the_words_hold_each_fact_the_driver_answered() {
        let facts = LinkFacts::of(&Particular::proving(Some(zid())));
        assert_eq!(facts.mtu_for(Reliability::Reliable), 9_000);
        assert_eq!(facts.mtu_for(Reliability::BestEffort), 1_200);
        assert_eq!(facts.rx_capacity(), 256);
        assert!(facts.length_prefixed_for(Reliability::Reliable));
        assert!(!facts.length_prefixed_for(Reliability::BestEffort));
        #[cfg(feature = "link-wire-reports")]
        {
            assert!(facts.reports_wire_writes());
            assert!(!facts.carries_apart(Reliability::Reliable));
            assert!(facts.carries_apart(Reliability::BestEffort));
        }
        assert_eq!(facts.peer_credential_zid(), Some(zid()));
        #[cfg(feature = "alloc")]
        assert_eq!(facts.kind(), Some(LinkKind::Quic));
        #[cfg(not(feature = "alloc"))]
        assert_eq!(facts.kind(), None, "no subject names a kind without alloc");

        assert_words_hold(&FactWords::<Cell<u64>>::of(&facts), &facts);
        #[cfg(target_has_atomic = "64")]
        assert_words_hold(
            &FactWords::<core::sync::atomic::AtomicU64>::of(&facts),
            &facts,
        );
    }

    /// Every kind a subject can name is held by its word and none is mistaken for another.
    /// Turned red by a kind word that drops the offset past none.
    #[test]
    fn every_kind_round_trips_through_its_word() {
        assert_eq!(word_kind(kind_word(None)), None);
        for kind in LinkKind::ALL {
            assert_eq!(word_kind(kind_word(Some(*kind))), Some(*kind), "{kind:?}");
        }
        assert_eq!(
            word_kind(u64::MAX),
            None,
            "a word past the kinds names none"
        );
    }

    /// A link that proves no key has none in its words, and a zid of all zeros is still a key
    /// proved: the presence is its own bit, not a zero zid. Turned red by reading the zid's
    /// presence off its bytes.
    #[test]
    fn a_proved_key_is_told_from_none_by_its_own_bit() {
        let none = FactWords::<Cell<u64>>::of(&LinkFacts::of(&Particular::proving(None)));
        assert_eq!(none.peer_credential_zid(), None);
        let zeros = [0u8; CREDENTIAL_ZID_BYTES];
        let proved = FactWords::<Cell<u64>>::of(&LinkFacts::of(&Particular::proving(Some(zeros))));
        assert_eq!(proved.peer_credential_zid(), Some(zeros));
    }

    /// A placement asks the driver its facts and not its ends, in every build: no copy of the ends
    /// is made at a placement, whichever readers of them the build compiles, and the facts of the
    /// next link are asked the same way. Turned red by a placement that copies the ends again
    /// (`LinkFacts::of` calling `link_ends`).
    #[test]
    fn a_placement_asks_the_link_for_no_ends() {
        /// A link that counts how often it is asked its ends, and names them.
        struct Counting(Cell<usize>);

        impl BoxedLinkDriver for Counting {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close_blocking(&self) {}
            fn link_ends(&self) -> Option<LinkEnds<'_>> {
                self.0.set(self.0.get().saturating_add(1));
                Some(LinkEnds::named(LinkKind::UnixsockStream, LOCAL, PEER))
            }
        }

        let link = Counting(Cell::new(0));
        let facts = LinkFacts::of(&link);
        let words = FactWords::<Cell<u64>>::of(&facts);
        words.place(&LinkFacts::of(&link));
        assert_eq!(link.0.get(), 0, "the ends were asked at a placement");
        assert_eq!(
            link.link_ends(),
            Some(LinkEnds::named(LinkKind::UnixsockStream, LOCAL, PEER)),
            "CONTROL: the link names its ends when asked"
        );
        assert_eq!(link.0.get(), 1);
    }

    /// A placement reads the link's subject for its kind and keeps nothing else of it: the kind is
    /// the subject's, and no fact of the placement names the subject, which its readers ask the link
    /// for. Turned red by a placement that asks the subject more than once (a copy beside the kind).
    #[cfg(feature = "alloc")]
    #[test]
    fn a_placement_reads_the_subject_once_for_its_kind() {
        /// A link that counts how often it is asked its subject.
        struct Counting(Cell<usize>, LinkSubject);

        impl BoxedLinkDriver for Counting {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close_blocking(&self) {}
            fn link_subject(&self) -> Option<&LinkSubject> {
                self.0.set(self.0.get().saturating_add(1));
                Some(&self.1)
            }
        }

        let link = Counting(
            Cell::new(0),
            LinkSubject {
                kind: Some(LinkKind::Quic),
                ..LinkSubject::UNKNOWN
            },
        );
        let facts = LinkFacts::of(&link);
        assert_eq!(
            facts.kind(),
            Some(LinkKind::Quic),
            "the kind is the subject's"
        );
        assert_eq!(link.0.get(), 1, "the subject is read once, for its kind");
    }

    /// A placement writes the next link's facts over every word, so nothing of the link before
    /// stays: the reconnect's placement. Turned red by a word `place` leaves as it was.
    #[test]
    fn a_placement_writes_every_fact_of_the_next_link() {
        let first = LinkFacts::of(&Particular::proving(Some(zid())));
        let words = FactWords::<Cell<u64>>::of(&first);
        let next = LinkFacts::of(&Plain);
        words.place(&next);
        assert_words_hold(&words, &next);
        assert_eq!(
            words.mtu_for(Reliability::Reliable),
            crate::link::DEFAULT_LINK_MTU
        );
        assert_eq!(words.peer_credential_zid(), None);
        assert_eq!(words.kind(), None);
        words.place(&first);
        assert_words_hold(&words, &first);
    }

    /// The facts of no link carry nothing: no frame of either class, no receive, no framing, no
    /// key or kind. Turned red by `LinkFacts::none` answering a fact a link that
    /// carries nothing would not, such as the default MTU a driver answers.
    #[test]
    fn the_facts_of_no_link_carry_nothing() {
        let none = LinkFacts::none();
        for class in [Reliability::Reliable, Reliability::BestEffort] {
            assert_eq!(none.mtu_for(class), 0);
            assert!(!none.length_prefixed_for(class));
        }
        assert_eq!(none.rx_capacity(), 0);
        assert_eq!(none.peer_credential_zid(), None);
        assert_eq!(none.kind(), None);
        assert_words_hold(&FactWords::<Cell<u64>>::of(&none), &none);
    }
}
