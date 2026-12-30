// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The facts of a link the session reads while it sends and while it negotiates, written from the
//! link's driver once, where the link is placed, and read after that with no driver asked.
//!
//! A link's frame bounds, its batch framing, whether it reports its wire writes, the key its peer
//! proved and its kind do not change for the life of the link: each is settled before the link is
//! handed to a session (a stream is placed once it is made and its channel's handshake is over).
//! So the session holds them as its own ([`PlacedFacts`]), written by the placement and again by
//! the placement of the link a reconnect dials, and none is borrowed from the driver: the facts are
//! there whether or not the link they came from can still be reached. Each lies in one of a few
//! words a send reads with a load ([`FactWords`]), and a placement writes each word straight from
//! the driver's answers ([`FactWords::place`]), with no copy of the facts between the driver and
//! the words.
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
#[cfg(feature = "tcp-mss-batch")]
use crate::session_init_params::{TcpConnection, TcpMss};

/// The facts a session holds of the link placed under it, as words ([`FactWords`]), written by
/// the placement from the link in the session's place.
pub struct PlacedFacts<R: SessionRuntime> {
    words: FactWords<R::Word>,
}

impl<R: SessionRuntime> PlacedFacts<R> {
    /// The facts of the link `place` holds, read through its hold; the facts of no link
    /// ([`FactWords::none`]) for a place that resolves to none.
    pub fn placed_in(place: &R::LinkPlace) -> Self {
        let words = FactWords::none();
        if let Some(link) = R::hold_link(place) {
            words.place(&*link);
        }
        Self { words }
    }

    /// Write the facts of the link `place` holds now over those held: the placement of the next
    /// link, a reconnect's. A place that resolves to no link leaves the facts of none.
    pub fn place_in(&self, place: &R::LinkPlace) {
        match R::hold_link(place) {
            Some(link) => self.words.place(&*link),
            None => self.words.clear(),
        }
    }

    /// The facts, each read with a load.
    #[inline]
    pub fn words(&self) -> &FactWords<R::Word> {
        &self.words
    }
}

/// The flags' bits, the low byte of [`FactWords`]'s link word: a send tests one with a short
/// immediate.
const RELIABLE_PREFIXED: u64 = 1 << 0;
const BEST_EFFORT_PREFIXED: u64 = 1 << 1;
#[cfg(feature = "link-wire-reports")]
const REPORTS_WIRE_WRITES: u64 = 1 << 2;
#[cfg(feature = "link-wire-reports")]
const RELIABLE_APART: u64 = 1 << 3;
#[cfg(feature = "link-wire-reports")]
const BEST_EFFORT_APART: u64 = 1 << 4;
const HAS_CREDENTIAL: u64 = 1 << 5;
#[cfg(all(feature = "transport-keepalive", feature = "codec-frame", wz_data_send))]
const NUMBERED_DEFAULT: u64 = 1 << 6;
#[cfg(all(feature = "transport-keepalive", feature = "codec-frame", wz_data_send))]
const NUMBERED_CONTROL: u64 = 1 << 7;
/// Where the kind's byte lies in the link word: past the flags'.
const KIND_SHIFT: u32 = 8;
/// The link is written by a program's steps ([`BoxedLinkDriver::is_stepped`]): a bit past the
/// kind's byte, whose low neighbours are taken.
#[cfg(feature = "app-link")]
const STEPPED: u64 = 1 << 16;
/// Where the high half of the link word lies: the receive bound's.
const HIGH_HALF: u32 = 32;

// The kind is a byte of the link word: its place in the kinds past one, `0` for none.
const _: () = assert!(LinkKind::ALL.len() < u8::MAX as usize);

/// The bytes of the credential's zid one word holds: a word's.
const ZID_HALF: usize = core::mem::size_of::<u64>();

/// A link's facts as words of the runtime's (an atomic where threads hold the link, a cell
/// where one task does), so a send reads one with a load and takes no lock. Written by a
/// placement, which runs while no frame is being sent on the link: the first before the link's
/// half exists, a reconnect's while its send gate is closed.
///
/// Each class's MTU, which every send reads, is a word of its own, so its read is the load alone.
/// `link` holds the flags' byte, then the kind's, and the receive bound in its high half, a half
/// word. The zid takes two more, and the TCP connection the link runs over the last
/// (`tcp_word`), in a build whose batch rule reads it (`tcp-mss-batch`).
pub struct FactWords<W: WordCell> {
    reliable_mtu: W,
    best_effort_mtu: W,
    link: W,
    zid: [W; 2],
    #[cfg(feature = "tcp-mss-batch")]
    tcp: W,
}

/// `value` as a word; a bound past a word's reads as the word's largest, which bounds nothing.
fn size_word(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// The size a word holds; written from a `usize` ([`size_word`]), so it fits one.
fn word_size(word: u64) -> usize {
    usize::try_from(word).unwrap_or(usize::MAX)
}

/// `value` as a half word; a bound past a half's is held as the half's largest, four GiB, which
/// no frame and no receive reaches.
fn size_half(value: usize) -> u64 {
    u64::from(u32::try_from(value).unwrap_or(u32::MAX))
}

/// The size the low half of `word` holds ([`size_half`]).
fn half_size(word: u64) -> usize {
    usize::try_from(word & u64::from(u32::MAX)).unwrap_or(usize::MAX)
}

/// `kind` as the kind's byte: its place in [`LinkKind::ALL`] past one, `0` for none.
fn kind_word(kind: Option<LinkKind>) -> u64 {
    kind.and_then(|kind| LinkKind::ALL.iter().position(|each| *each == kind))
        .and_then(|at| u64::try_from(at).ok())
        .map_or(0, |at| at.saturating_add(1))
}

/// The kind a byte holds ([`kind_word`]).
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

/// The TCP connection word's bits above the MSS it read, which its low half holds: that there is
/// a connection, that it is IPv6, and whether the MSS was read or the read failed (neither is a
/// platform that reads none).
#[cfg(feature = "tcp-mss-batch")]
const TCP_HELD: u64 = 1 << 32;
#[cfg(feature = "tcp-mss-batch")]
const TCP_V6: u64 = 1 << 33;
#[cfg(feature = "tcp-mss-batch")]
const MSS_READ: u64 = 1 << 34;
#[cfg(feature = "tcp-mss-batch")]
const MSS_FAILED: u64 = 1 << 35;

/// `connection` as its word, `0` for none.
#[cfg(feature = "tcp-mss-batch")]
fn tcp_word(connection: Option<TcpConnection>) -> u64 {
    let Some(connection) = connection else {
        return 0;
    };
    TCP_HELD
        | bit(connection.v6, TCP_V6)
        | match connection.mss {
            TcpMss::Read(mss) => MSS_READ | u64::from(mss),
            TcpMss::Failed => MSS_FAILED,
            TcpMss::Unread => 0,
        }
}

/// The connection a word holds ([`tcp_word`]).
#[cfg(feature = "tcp-mss-batch")]
fn word_tcp(word: u64) -> Option<TcpConnection> {
    if word & TCP_HELD == 0 {
        return None;
    }
    let mss = if word & MSS_READ != 0 {
        TcpMss::Read(u32::try_from(word & u64::from(u32::MAX)).unwrap_or(u32::MAX))
    } else if word & MSS_FAILED != 0 {
        TcpMss::Failed
    } else {
        TcpMss::Unread
    };
    Some(TcpConnection {
        v6: word & TCP_V6 != 0,
        mss,
    })
}

/// The zid's bytes as two words, little-endian.
fn zid_words(zid: [u8; CREDENTIAL_ZID_BYTES]) -> [u64; 2] {
    let mut words = [0u64; 2];
    for (word, half) in words.iter_mut().zip(zid.as_chunks::<ZID_HALF>().0) {
        *word = u64::from_le_bytes(*half);
    }
    words
}

impl<W: WordCell> FactWords<W> {
    /// The words of no link: one that carries and receives nothing, frames no batch, proved no
    /// key and names no kind. What a half reads whose link resolved to nothing where it was made.
    pub fn none() -> Self {
        Self {
            reliable_mtu: W::new(0),
            best_effort_mtu: W::new(0),
            link: W::new(0),
            zid: [W::new(0), W::new(0)],
            #[cfg(feature = "tcp-mss-batch")]
            tcp: W::new(0),
        }
    }

    /// The words of the link `driver` drives, as it answers now.
    pub fn of<D: BoxedLinkDriver + ?Sized>(driver: &D) -> Self {
        let words = Self::none();
        words.place(driver);
        words
    }

    /// Write the facts `driver` answers now over the words: each asked of the driver once and
    /// each word written once, the link word, which holds the flags, last.
    pub fn place<D: BoxedLinkDriver + ?Sized>(&self, driver: &D) {
        let zid = driver.peer_credential_zid();
        let flags = bit(
            driver.batch_length_prefixed_for(Reliability::Reliable),
            RELIABLE_PREFIXED,
        ) | bit(
            driver.batch_length_prefixed_for(Reliability::BestEffort),
            BEST_EFFORT_PREFIXED,
        ) | bit(zid.is_some(), HAS_CREDENTIAL);
        #[cfg(feature = "link-wire-reports")]
        let flags = flags
            | bit(driver.reports_wire_writes(), REPORTS_WIRE_WRITES)
            | bit(driver.carries_apart(Reliability::Reliable), RELIABLE_APART)
            | bit(
                driver.carries_apart(Reliability::BestEffort),
                BEST_EFFORT_APART,
            );
        #[cfg(feature = "app-link")]
        let flags = flags | bit(driver.is_stepped(), STEPPED);
        #[cfg(feature = "alloc")]
        let kind = driver.link_kind();
        #[cfg(not(feature = "alloc"))]
        let kind = None;
        self.reliable_mtu.store(
            size_word(driver.link_mtu_for(Reliability::Reliable)),
            Ordering::Release,
        );
        self.best_effort_mtu.store(
            size_word(driver.link_mtu_for(Reliability::BestEffort)),
            Ordering::Release,
        );
        self.write_zid(zid_words(zid.unwrap_or_default()));
        #[cfg(feature = "tcp-mss-batch")]
        self.tcp
            .store(tcp_word(driver.tcp_connection()), Ordering::Release);
        self.link.store(
            flags
                | (kind_word(kind) << KIND_SHIFT)
                | (size_half(driver.link_rx_capacity()) << HIGH_HALF),
            Ordering::Release,
        );
    }

    /// Write the facts of no link over the words ([`Self::none`]): a placement whose place
    /// resolved to no link.
    pub fn clear(&self) {
        self.reliable_mtu.store(0, Ordering::Release);
        self.best_effort_mtu.store(0, Ordering::Release);
        self.write_zid([0; 2]);
        #[cfg(feature = "tcp-mss-batch")]
        self.tcp.store(0, Ordering::Release);
        self.link.store(0, Ordering::Release);
    }

    /// Write the zid's two words.
    fn write_zid(&self, [low, high]: [u64; 2]) {
        let [zid_low, zid_high] = &self.zid;
        zid_low.store(low, Ordering::Release);
        zid_high.store(high, Ordering::Release);
    }

    /// Whether the link word holds the flag `bit`.
    #[inline]
    fn flag(&self, bit: u64) -> bool {
        self.link.load(Ordering::Acquire) & bit != 0
    }

    /// The largest frame of `class` the link carries
    /// ([`BoxedLinkDriver::link_mtu_for`]).
    #[inline]
    pub fn mtu_for(&self, class: Reliability) -> usize {
        let word = match class {
            Reliability::Reliable => &self.reliable_mtu,
            Reliability::BestEffort => &self.best_effort_mtu,
        };
        word_size(word.load(Ordering::Acquire))
    }

    /// The largest frame the link receives ([`BoxedLinkDriver::link_rx_capacity`]).
    #[inline]
    pub fn rx_capacity(&self) -> usize {
        half_size(self.link.load(Ordering::Acquire) >> HIGH_HALF)
    }

    /// The TCP connection the link runs over ([`BoxedLinkDriver::tcp_connection`]), `None` for
    /// a link over none.
    #[cfg(feature = "tcp-mss-batch")]
    #[inline]
    pub fn tcp_connection(&self) -> Option<TcpConnection> {
        word_tcp(self.tcp.load(Ordering::Acquire))
    }

    /// Whether the link writes each batch of `class` behind its length
    /// ([`BoxedLinkDriver::batch_length_prefixed_for`]).
    #[inline]
    pub fn length_prefixed_for(&self, class: Reliability) -> bool {
        self.flag(match class {
            Reliability::Reliable => RELIABLE_PREFIXED,
            Reliability::BestEffort => BEST_EFFORT_PREFIXED,
        })
    }

    /// Note the lane whose last number the keep-alives of the link repeat, `None` where they say
    /// none: as the link is established, before a frame is sent on it.
    #[cfg(all(feature = "transport-keepalive", feature = "codec-frame", wz_data_send))]
    pub(crate) fn number_lane(&self, lane: Option<crate::qos::Priority>) {
        let numbered = match lane {
            None => 0,
            Some(crate::qos::Priority::Control) => NUMBERED_CONTROL,
            Some(_) => NUMBERED_DEFAULT,
        };
        let rest = self.link.load(Ordering::Acquire) & !(NUMBERED_DEFAULT | NUMBERED_CONTROL);
        self.link.store(rest | numbered, Ordering::Release);
    }

    /// The lane whose last number the keep-alives of the link repeat ([`Self::number_lane`]).
    #[cfg(all(feature = "transport-keepalive", feature = "codec-frame", wz_data_send))]
    #[inline]
    pub(crate) fn numbered_lane(&self) -> Option<crate::qos::Priority> {
        let word = self.link.load(Ordering::Acquire);
        if word & (NUMBERED_DEFAULT | NUMBERED_CONTROL) == 0 {
            None
        } else if word & NUMBERED_CONTROL != 0 {
            Some(crate::qos::Priority::Control)
        } else {
            Some(crate::qos::Priority::DEFAULT)
        }
    }

    /// Whether the link is written by a program's steps ([`BoxedLinkDriver::is_stepped`]).
    #[cfg(feature = "app-link")]
    #[inline]
    pub fn is_stepped(&self) -> bool {
        self.flag(STEPPED)
    }

    /// Whether the link reports when its writer put bytes on the wire
    /// ([`BoxedLinkDriver::reports_wire_writes`]).
    #[cfg(feature = "link-wire-reports")]
    #[inline]
    pub fn reports_wire_writes(&self) -> bool {
        self.flag(REPORTS_WIRE_WRITES)
    }

    /// Whether frames of `class` leave by a carriage of their own
    /// ([`BoxedLinkDriver::carries_apart`]).
    #[cfg(feature = "link-wire-reports")]
    #[inline]
    pub fn carries_apart(&self, class: Reliability) -> bool {
        self.flag(match class {
            Reliability::Reliable => RELIABLE_APART,
            Reliability::BestEffort => BEST_EFFORT_APART,
        })
    }

    /// The zid of the key the link's peer proved inside a secure channel
    /// ([`BoxedLinkDriver::peer_credential_zid`]), `None` where it proved none.
    pub fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        if !self.flag(HAS_CREDENTIAL) {
            return None;
        }
        let mut zid = [0u8; CREDENTIAL_ZID_BYTES];
        for (half, word) in zid.as_chunks_mut::<ZID_HALF>().0.iter_mut().zip(&self.zid) {
            *half = word.load(Ordering::Acquire).to_le_bytes();
        }
        Some(zid)
    }

    /// The kind its subject names (`LinkSubject::kind`),
    /// `None` for a link that names no subject, as every link of a build without `alloc` is.
    #[inline]
    pub fn kind(&self) -> Option<LinkKind> {
        word_kind((self.link.load(Ordering::Acquire) >> KIND_SHIFT) & u64::from(u8::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "alloc")]
    use crate::link::LinkSubject;
    use crate::link::{LinkEnds, LinkSendOutcome};
    use crate::session_init_params::{TcpConnection, TcpMss};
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
        fn close(&self, _: crate::link::CloseWait) {}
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
        fn tcp_connection(&self) -> Option<TcpConnection> {
            Some(TcpConnection {
                v6: true,
                mss: TcpMss::Read(65_483),
            })
        }
    }

    /// A link that answers nothing of its own: every fact the trait's default.
    struct Plain;

    impl BoxedLinkDriver for Plain {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: crate::link::CloseWait) {}
    }

    /// How many words hold the TCP connection, and how often a placement asks the link for it.
    const TCP_WORDS: usize = if crate::session_init_params::TcpLinkMtu::READS_CONNECTION {
        1
    } else {
        0
    };

    fn zid() -> [u8; CREDENTIAL_ZID_BYTES] {
        core::array::from_fn(|at| {
            u8::try_from(at)
                .unwrap_or(0)
                .wrapping_mul(17)
                .wrapping_add(1)
        })
    }

    /// Each fact the words hold, read back as `driver` answers it.
    fn assert_words_hold<W: WordCell, D: BoxedLinkDriver + ?Sized>(
        words: &FactWords<W>,
        driver: &D,
    ) {
        for class in [Reliability::Reliable, Reliability::BestEffort] {
            assert_eq!(
                words.mtu_for(class),
                driver.link_mtu_for(class),
                "{class:?}"
            );
            assert_eq!(
                words.length_prefixed_for(class),
                driver.batch_length_prefixed_for(class),
                "{class:?}"
            );
            #[cfg(feature = "link-wire-reports")]
            assert_eq!(
                words.carries_apart(class),
                driver.carries_apart(class),
                "{class:?}"
            );
        }
        assert_eq!(words.rx_capacity(), driver.link_rx_capacity());
        #[cfg(feature = "link-wire-reports")]
        assert_eq!(words.reports_wire_writes(), driver.reports_wire_writes());
        assert_eq!(words.peer_credential_zid(), driver.peer_credential_zid());
        #[cfg(feature = "tcp-mss-batch")]
        assert_eq!(words.tcp_connection(), driver.tcp_connection());
        #[cfg(feature = "alloc")]
        assert_eq!(
            words.kind(),
            driver.link_subject().and_then(|subject| subject.kind)
        );
        #[cfg(not(feature = "alloc"))]
        assert_eq!(words.kind(), None, "no subject names a kind without alloc");
    }

    /// The words hold the driver's answers, class by class. Turned red by a class written to the
    /// other's word, or by a flag, a zid byte or the kind lost in the writing.
    #[test]
    fn the_words_hold_each_fact_the_driver_answered() {
        let link = Particular::proving(Some(zid()));
        let words = FactWords::<Cell<u64>>::of(&link);
        assert_eq!(words.mtu_for(Reliability::Reliable), 9_000);
        assert_eq!(words.mtu_for(Reliability::BestEffort), 1_200);
        assert_eq!(words.rx_capacity(), 256);
        assert!(words.length_prefixed_for(Reliability::Reliable));
        assert!(!words.length_prefixed_for(Reliability::BestEffort));
        #[cfg(feature = "link-wire-reports")]
        {
            assert!(words.reports_wire_writes());
            assert!(!words.carries_apart(Reliability::Reliable));
            assert!(words.carries_apart(Reliability::BestEffort));
        }
        assert_eq!(words.peer_credential_zid(), Some(zid()));
        #[cfg(feature = "alloc")]
        assert_eq!(words.kind(), Some(LinkKind::Quic));
        assert_words_hold(&words, &link);
        #[cfg(target_has_atomic = "64")]
        assert_words_hold(
            &FactWords::<core::sync::atomic::AtomicU64>::of(&link),
            &link,
        );
    }

    /// A link whose bounds are past a half word's and whose every flag is set.
    struct Unbounded;

    impl BoxedLinkDriver for Unbounded {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: crate::link::CloseWait) {}
        fn link_mtu_for(&self, class: Reliability) -> usize {
            match class {
                Reliability::Reliable => usize::MAX,
                Reliability::BestEffort => 65_535,
            }
        }
        fn link_rx_capacity(&self) -> usize {
            usize::MAX
        }
        fn batch_length_prefixed_for(&self, _class: Reliability) -> bool {
            true
        }
        #[cfg(feature = "link-wire-reports")]
        fn reports_wire_writes(&self) -> bool {
            true
        }
        #[cfg(feature = "link-wire-reports")]
        fn carries_apart(&self, _class: Reliability) -> bool {
            true
        }
        fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
            Some([0xFF; CREDENTIAL_ZID_BYTES])
        }
    }

    /// A receive bound past a half word is held as the half's largest, an MTU as large as a word
    /// as it is, and the facts that share a word keep apart: a bound at its largest leaves the
    /// flags and the kind as they were. Turned red by a half that wraps rather than saturates (a small bound read
    /// back), or by a half, the flags or the kind written over another's bits.
    #[test]
    fn a_bound_past_a_half_bounds_nothing_and_leaves_its_neighbours() {
        let words = FactWords::<Cell<u64>>::of(&Unbounded);
        let largest = usize::try_from(u32::MAX).unwrap_or(usize::MAX);
        assert_eq!(words.mtu_for(Reliability::Reliable), usize::MAX);
        assert_eq!(words.mtu_for(Reliability::BestEffort), 65_535);
        assert_eq!(words.rx_capacity(), largest);
        for class in [Reliability::Reliable, Reliability::BestEffort] {
            assert!(words.length_prefixed_for(class), "{class:?}");
            #[cfg(feature = "link-wire-reports")]
            assert!(words.carries_apart(class), "{class:?}");
        }
        #[cfg(feature = "link-wire-reports")]
        assert!(words.reports_wire_writes());
        assert_eq!(words.kind(), None, "no subject, no kind");
        assert_eq!(
            words.peer_credential_zid(),
            Some([0xFF; CREDENTIAL_ZID_BYTES])
        );
        assert_eq!(
            core::mem::size_of::<FactWords<Cell<u64>>>(),
            (5 + TCP_WORDS) * core::mem::size_of::<u64>(),
            "a word for each bound and the flags, two for the key and the connection's"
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
        let none = FactWords::<Cell<u64>>::of(&Particular::proving(None));
        assert_eq!(none.peer_credential_zid(), None);
        let zeros = [0u8; CREDENTIAL_ZID_BYTES];
        let proved = FactWords::<Cell<u64>>::of(&Particular::proving(Some(zeros)));
        assert_eq!(proved.peer_credential_zid(), Some(zeros));
    }

    /// A placement asks the driver its facts and not its ends, in every build: no copy of the ends
    /// is made at a placement, whichever readers of them the build compiles, and the facts of the
    /// next link are asked the same way. Turned red by a placement that asks `link_ends`.
    #[test]
    fn a_placement_asks_the_link_for_no_ends() {
        /// A link that counts how often it is asked its ends, and names them.
        struct Counting(Cell<usize>);

        impl BoxedLinkDriver for Counting {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: crate::link::CloseWait) {}
            fn link_ends(&self) -> Option<LinkEnds<'_>> {
                self.0.set(self.0.get().saturating_add(1));
                Some(LinkEnds::named(LinkKind::UnixsockStream, LOCAL, PEER))
            }
        }

        let link = Counting(Cell::new(0));
        let words = FactWords::<Cell<u64>>::of(&link);
        words.place(&link);
        assert_eq!(link.0.get(), 0, "the ends were asked at a placement");
        assert_eq!(
            link.link_ends(),
            Some(LinkEnds::named(LinkKind::UnixsockStream, LOCAL, PEER)),
            "CONTROL: the link names its ends when asked"
        );
        assert_eq!(link.0.get(), 1);
    }

    /// A word of the test's that counts the writes made to it after it was made.
    struct CountedWord {
        value: Cell<u64>,
        writes: Cell<usize>,
    }

    impl CountedWord {
        fn wrote(&self, value: u64) {
            self.value.set(value);
            self.writes.set(self.writes.get().saturating_add(1));
        }
    }

    impl WordCell for CountedWord {
        fn new(value: u64) -> Self {
            Self {
                value: Cell::new(value),
                writes: Cell::new(0),
            }
        }
        fn load(&self, _order: Ordering) -> u64 {
            self.value.get()
        }
        fn store(&self, value: u64, _order: Ordering) {
            self.wrote(value);
        }
        fn fetch_add(&self, value: u64, _order: Ordering) -> u64 {
            let was = self.value.get();
            self.wrote(was.wrapping_add(value));
            was
        }
        fn fetch_sub(&self, value: u64, _order: Ordering) -> u64 {
            let was = self.value.get();
            self.wrote(was.wrapping_sub(value));
            was
        }
        fn compare_exchange(
            &self,
            current: u64,
            new: u64,
            _success: Ordering,
            _failure: Ordering,
        ) -> Result<u64, u64> {
            let was = self.value.get();
            if was != current {
                return Err(was);
            }
            self.wrote(new);
            Ok(was)
        }
    }

    /// A link that counts each fact it is asked, the subject among them.
    #[derive(Default)]
    struct Asked {
        mtu: [Cell<usize>; 2],
        rx: Cell<usize>,
        prefixed: [Cell<usize>; 2],
        wire_writes: Cell<usize>,
        apart: [Cell<usize>; 2],
        zid: Cell<usize>,
        subject: Cell<usize>,
        tcp: Cell<usize>,
    }

    /// One more ask of the fact `cell` counts.
    fn ask(cell: &Cell<usize>) {
        cell.set(cell.get().saturating_add(1));
    }

    /// The counter of `class` among a pair kept per class.
    fn of_class(pair: &[Cell<usize>; 2], class: Reliability) -> &Cell<usize> {
        let [reliable, best_effort] = pair;
        match class {
            Reliability::Reliable => reliable,
            Reliability::BestEffort => best_effort,
        }
    }

    impl BoxedLinkDriver for Asked {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: crate::link::CloseWait) {}
        fn link_mtu_for(&self, class: Reliability) -> usize {
            ask(of_class(&self.mtu, class));
            1_500
        }
        fn link_rx_capacity(&self) -> usize {
            ask(&self.rx);
            2_048
        }
        fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
            ask(of_class(&self.prefixed, class));
            true
        }
        #[cfg(feature = "link-wire-reports")]
        fn reports_wire_writes(&self) -> bool {
            ask(&self.wire_writes);
            true
        }
        #[cfg(feature = "link-wire-reports")]
        fn carries_apart(&self, class: Reliability) -> bool {
            ask(of_class(&self.apart, class));
            true
        }
        fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
            ask(&self.zid);
            Some([7; CREDENTIAL_ZID_BYTES])
        }
        #[cfg(feature = "alloc")]
        fn link_subject(&self) -> Option<&LinkSubject> {
            ask(&self.subject);
            None
        }
        fn tcp_connection(&self) -> Option<TcpConnection> {
            ask(&self.tcp);
            None
        }
    }

    /// A placement asks the driver each fact once and writes each word once, straight from the
    /// answer: no copy of the facts stands between the driver and the words. The link answers its
    /// key itself, as a driver of the slot profile does; the trait's default answer reads the
    /// subject again (`BoxedLinkDriver::peer_credential_zid`), a read of the driver's own.
    /// Turned red by a fact asked twice (a copy beside the word), or a word written twice or not
    /// at all, or by a build with no rule over the TCP connection that asks for it all the same.
    #[test]
    fn a_placement_reads_each_fact_once_and_writes_each_word_once() {
        let link = Asked::default();
        let words = FactWords::<CountedWord>::none();
        words.place(&link);

        let [zid_low, zid_high] = &words.zid;
        for (name, word) in [
            ("reliable mtu", &words.reliable_mtu),
            ("best-effort mtu", &words.best_effort_mtu),
            ("link facts", &words.link),
            ("zid low", zid_low),
            ("zid high", zid_high),
            #[cfg(feature = "tcp-mss-batch")]
            ("tcp connection", &words.tcp),
        ] {
            assert_eq!(word.writes.get(), 1, "{name} written once");
        }

        let wire_reports = usize::from(cfg!(feature = "link-wire-reports"));
        for class in [Reliability::Reliable, Reliability::BestEffort] {
            assert_eq!(of_class(&link.mtu, class).get(), 1, "{class:?} mtu");
            assert_eq!(
                of_class(&link.prefixed, class).get(),
                1,
                "{class:?} framing"
            );
            assert_eq!(
                of_class(&link.apart, class).get(),
                wire_reports,
                "{class:?} carriage"
            );
        }
        assert_eq!(link.rx.get(), 1, "rx capacity");
        assert_eq!(link.wire_writes.get(), wire_reports, "wire reports");
        assert_eq!(link.zid.get(), 1, "key");
        assert_eq!(link.tcp.get(), TCP_WORDS, "tcp connection");
        assert_eq!(
            link.subject.get(),
            usize::from(cfg!(feature = "alloc")),
            "subject, for the kind"
        );
        assert_eq!(words.mtu_for(Reliability::BestEffort), 1_500);
        assert_eq!(words.peer_credential_zid(), Some([7; CREDENTIAL_ZID_BYTES]));
    }

    /// A placement asks a link that answers its kind by itself for that alone, and never for the
    /// subject, which names another kind here. Turned red by a placement that reads the kind out
    /// of the subject.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_placement_asks_a_link_its_kind_and_not_its_subject() {
        struct Kinded;

        impl BoxedLinkDriver for Kinded {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: crate::link::CloseWait) {}
            fn link_subject(&self) -> Option<&LinkSubject> {
                static OTHER: LinkSubject = LinkSubject {
                    kind: Some(LinkKind::Quic),
                    ..LinkSubject::UNKNOWN
                };
                Some(&OTHER)
            }
            fn link_kind(&self) -> Option<LinkKind> {
                Some(LinkKind::Tcp)
            }
        }

        assert_eq!(
            FactWords::<Cell<u64>>::of(&Kinded).kind(),
            Some(LinkKind::Tcp)
        );
    }

    /// A placement writes the next link's facts over every word, so nothing of the link before
    /// stays: the reconnect's placement. Turned red by a word `place` leaves as it was.
    #[test]
    fn a_placement_writes_every_fact_of_the_next_link() {
        let first = Particular::proving(Some(zid()));
        let words = FactWords::<Cell<u64>>::of(&first);
        words.place(&Plain);
        assert_words_hold(&words, &Plain);
        assert_eq!(
            words.mtu_for(Reliability::Reliable),
            crate::link::DEFAULT_LINK_MTU
        );
        assert_eq!(words.peer_credential_zid(), None);
        assert_eq!(words.kind(), None);
        words.place(&first);
        assert_words_hold(&words, &first);
    }

    /// The words of no link carry nothing: no frame of either class, no receive, no framing, no
    /// key or kind; and clearing the words of a link leaves the same. Turned red by `none` or
    /// `clear` answering a fact a link that carries nothing would not, such as the default MTU a
    /// driver answers, or by `clear` leaving a word of the link before.
    #[test]
    fn the_words_of_no_link_carry_nothing() {
        let cleared = FactWords::<Cell<u64>>::of(&Particular::proving(Some(zid())));
        cleared.clear();
        for words in [&FactWords::<Cell<u64>>::none(), &cleared] {
            for class in [Reliability::Reliable, Reliability::BestEffort] {
                assert_eq!(words.mtu_for(class), 0);
                assert!(!words.length_prefixed_for(class));
                #[cfg(feature = "link-wire-reports")]
                assert!(!words.carries_apart(class));
            }
            assert_eq!(words.rx_capacity(), 0);
            #[cfg(feature = "link-wire-reports")]
            assert!(!words.reports_wire_writes());
            assert_eq!(words.peer_credential_zid(), None);
            assert_eq!(words.kind(), None);
            #[cfg(feature = "tcp-mss-batch")]
            assert_eq!(words.tcp_connection(), None);
        }
    }

    /// Every TCP connection a link answers is held by its word and read back as it was answered,
    /// the MSS of a read at its bounds among them, and none is the word of no connection. Turned
    /// red by a word whose MSS spills into its flags, or that reads a failed read or a platform
    /// that reads none as another.
    #[cfg(feature = "tcp-mss-batch")]
    #[test]
    fn every_tcp_connection_round_trips_through_its_word() {
        assert_eq!(word_tcp(tcp_word(None)), None);
        for v6 in [false, true] {
            for mss in [
                TcpMss::Read(0),
                TcpMss::Read(32_768),
                TcpMss::Read(u32::MAX),
                TcpMss::Failed,
                TcpMss::Unread,
            ] {
                let connection = Some(TcpConnection { v6, mss });
                assert_eq!(word_tcp(tcp_word(connection)), connection, "{connection:?}");
            }
        }
    }
}
