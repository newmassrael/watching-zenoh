// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that two links to one peer carry: which of them each send leaves by, as zenoh's
//! transport chooses among its links
//! (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `fn select(`), by the class and the band
//! the handshake of each settled; and what a Close of the session on one link does to the others.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Wake, Waker};

use super::world::{
    drive_to_established, fixture_session_init_params, new_session_actions, new_session_engine,
    SessionLinkActions, SetClock, TestRuntime,
};
use wz_session_core::drive::check_out_of_band;
use wz_session_core::driver_loop::Unread;
use wz_session_core::extqos::{
    encode_qos_ext, encode_qos_link_ext, qos_state_to_u64, QosLinkState,
};
use wz_session_core::link::{
    BoxedLinkDriver, Carried, CloseWait, LinkKind, LinkSendOutcome, LinkSubject, TxSlot,
    TxSlotGrant,
};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_actions::LinkPriorityRange;
use wz_session_core::session_fsm_unicast::SessionFsmUnicastState;
use wz_session_core::transport_profile::ExtEntryOwned;

/// The key both links' peer offered.
const KEY: [u8; 4] = [0x0A, 0x0B, 0x0C, 0x0D];

/// Slot memory by slot number, `Some` while lent.
type Slots = Vec<Option<Box<[u8]>>>;

/// A link of a stated kind that counts the frames it is handed, and lends its outbound slots where
/// it is told to: which door each frame came through is read apart.
pub(super) struct CountingLink {
    subject: LinkSubject,
    frames: AtomicUsize,
    /// The slots it lends, none at all on a link that lends none.
    slots: Option<Mutex<Slots>>,
    /// The frames that left as the slot they were written in.
    pub(super) by_slot: AtomicUsize,
    /// The slots given back unsent.
    pub(super) aborted: AtomicUsize,
    /// Whether the link begins no frame handed over as bytes to be kept.
    pub(super) busy: AtomicBool,
}

impl CountingLink {
    pub(super) fn over(kind: LinkKind, lends: bool) -> Arc<Self> {
        Arc::new(Self {
            subject: LinkSubject {
                kind: Some(kind),
                ..LinkSubject::UNKNOWN
            },
            frames: AtomicUsize::new(0),
            slots: lends.then(|| Mutex::new(Vec::new())),
            by_slot: AtomicUsize::new(0),
            aborted: AtomicUsize::new(0),
            busy: AtomicBool::new(false),
        })
    }

    /// The frames this link was handed, by whichever door.
    pub(super) fn frames(&self) -> usize {
        self.frames.load(Ordering::SeqCst)
    }

    /// The slots lent and neither sent nor given back.
    pub(super) fn outstanding(&self) -> usize {
        self.with_slots(|slots| slots.iter().filter(|slot| slot.is_some()).count())
    }

    fn with_slots<T>(&self, f: impl FnOnce(&mut Slots) -> T) -> T {
        let slots = self.slots.as_ref().expect("a link that lends");
        f(&mut slots.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn take(&self, slot: TxSlot) -> Box<[u8]> {
        self.with_slots(|slots| slots[slot.0 as usize].take().expect("a lent slot"))
    }

    fn wrote(&self) -> LinkSendOutcome {
        self.frames.fetch_add(1, Ordering::SeqCst);
        LinkSendOutcome::Sent
    }
}

impl BoxedLinkDriver for CountingLink {
    fn send_blocking(&self, _: &[u8], _: Reliability) -> LinkSendOutcome {
        self.wrote()
    }

    fn open_blocking(&self) {}

    fn close(&self, _: CloseWait) {}

    fn link_subject(&self) -> Option<&LinkSubject> {
        Some(&self.subject)
    }

    fn tx_slot_acquire(&self, want: usize, _: Priority) -> Option<TxSlotGrant> {
        self.slots.as_ref()?;
        self.with_slots(|slots| {
            slots.push(Some(vec![0u8; want].into_boxed_slice()));
            Some(TxSlotGrant {
                slot: TxSlot((slots.len() - 1) as u32),
                headroom: 0,
            })
        })
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        // The boxed slice does not move while it is lent.
        self.with_slots(|slots| {
            let memory = slots[slot.0 as usize].as_mut().expect("a lent slot");
            (memory.as_mut_ptr(), memory.len())
        })
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        _start: usize,
        _len: usize,
        _: Reliability,
        _: Priority,
    ) -> LinkSendOutcome {
        self.take(slot);
        self.by_slot.fetch_add(1, Ordering::SeqCst);
        self.wrote()
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.take(slot);
        self.aborted.fetch_add(1, Ordering::SeqCst);
    }

    fn tx_offer_copied(
        &self,
        _: &[u8],
        _: Reliability,
        _: Priority,
        _: Carried,
    ) -> Option<LinkSendOutcome> {
        (!self.busy.load(Ordering::SeqCst)).then(|| self.wrote())
    }
}

/// A session over `driver` that read its peer's key.
fn session_over(driver: Arc<CountingLink>) -> Arc<SessionLinkActions> {
    let actions = new_session_actions(driver, fixture_session_init_params(), SetClock::new())
        .expect("the heap has room");
    actions
        .core
        .fact_multilink_pubkey(|key| *key = Some(KEY.to_vec()));
    actions
}

/// `joining`'s link joins `first`'s session by the key both read: the link's own binding to it.
fn join(
    first: &Arc<SessionLinkActions>,
    joining: &Arc<SessionLinkActions>,
) -> Arc<SessionLinkActions> {
    let key = joining.multilink_pubkey().expect("the joining link's key");
    let bound = first.authorize_link(&key).expect("one key of one peer");
    first.register_first_link(first.link.clone());
    let joined =
        wz_session_core::session_actions::SessionLinkActions::<TestRuntime, SetClock>::joined(
            first.core.clone(),
            joining.link.clone(),
        )
        .expect("the heap has room");
    first.add_link(joining.link.clone(), bound);
    joined
}

/// An established session of QoS over two links, the first and the one that joined it.
pub(super) struct TwoLinks {
    pub(super) session: Arc<SessionLinkActions>,
    pub(super) joining: Arc<SessionLinkActions>,
    pub(super) first: Arc<CountingLink>,
    pub(super) second: Arc<CountingLink>,
}

impl TwoLinks {
    pub(super) fn over(kinds: [LinkKind; 2], lends: bool) -> Self {
        let [first, second] = kinds.map(|kind| CountingLink::over(kind, lends));
        let [session, joining] = [&first, &second].map(|link| session_over(link.clone()));
        join(&session, &joining);
        session.enter_established();
        joining.enter_established();
        assert!(session.set_qos_offer(true), "the session offers QoS");
        session.negotiate_qos_against_peer(true);
        Self {
            session,
            joining,
            first,
            second,
        }
    }

    /// The first link's band and the second's.
    pub(super) fn bands(&self, first: [Priority; 2], second: [Priority; 2]) {
        for (link, [low, high]) in [(&self.session, first), (&self.joining, second)] {
            link.set_link_priority_range(Some(LinkPriorityRange::new(low, high)));
        }
    }

    pub(super) fn put(&self, reliable: bool, priority: Priority) {
        self.session
            .send_push_literal_qos("lab/links", b"x", reliable, priority)
            .expect("a put is sent");
    }

    /// The frames each link was handed.
    pub(super) fn frames(&self) -> [usize; 2] {
        [self.first.frames(), self.second.frames()]
    }

    /// The first link's handshake read a peer that stated `theirs`, as an acceptor reads it.
    fn settle(&self, theirs: &[ExtEntryOwned]) {
        self.session
            .negotiate_qos_link_against_peer(false, theirs)
            .expect("the peer's statement is taken");
    }

    /// The first link offers `band` in its handshake and is chosen by it until that settles.
    fn offer(&self, band: LinkPriorityRange) {
        self.session.set_qos_link_metadata(QosLinkState {
            priorities: Some(band),
            reliability: None,
        });
        self.session.set_link_priority_range(Some(band));
    }
}

/// The bands of the tests here: the more urgent half, the less urgent one, and both.
pub(super) const URGENT: [Priority; 2] = [Priority::Control, Priority::InteractiveLow];
pub(super) const LATER: [Priority; 2] = [Priority::DataHigh, Priority::Background];
const EVERY: [Priority; 2] = [Priority::Control, Priority::Background];

/// Each send leaves by the link whose band holds its priority, the same one each time; of two that
/// hold it, by the narrower; and of two as wide, by the one that came first. Turned red by a choice
/// that reads no band, or one that lets the later of two equal bands displace the first.
#[test]
fn a_send_leaves_by_the_narrowest_band_that_holds_its_priority() {
    let links = TwoLinks::over([LinkKind::Tcp; 2], false);
    links.bands(URGENT, LATER);
    for (priority, frames) in [
        (Priority::RealTime, [1, 0]),
        (Priority::Background, [1, 1]),
        (Priority::RealTime, [2, 1]),
    ] {
        links.put(true, priority);
        assert_eq!(links.frames(), frames, "{priority:?}");
    }

    let links = TwoLinks::over([LinkKind::Tcp; 2], false);
    links.bands(EVERY, [Priority::InteractiveHigh, Priority::InteractiveLow]);
    links.put(true, Priority::InteractiveHigh);
    assert_eq!(links.frames(), [0, 1], "the narrower of two that hold it");

    let links = TwoLinks::over([LinkKind::Tcp; 2], false);
    links.bands(EVERY, EVERY);
    links.put(true, Priority::Data);
    assert_eq!(links.frames(), [1, 0], "the first of two as wide");
}

/// A link that stated no class is in its protocol's, as zenoh's is
/// (`io/zenoh-transport/src/unicast/universal/tx.rs` @
/// `.unwrap_or(Reliability::from(tl.link.link.is_reliable())),`): a best-effort put leaves by the
/// UDP link and a reliable one by the TCP link, though the UDP link came first. Turned red by a link
/// of no class where none is stated, whose reliable put leaves by the first link too.
#[test]
fn a_link_that_stated_no_class_is_in_its_protocols() {
    let links = TwoLinks::over([LinkKind::Udp, LinkKind::Tcp], false);
    links.put(false, Priority::DEFAULT);
    assert_eq!(links.frames(), [1, 0], "best effort");
    links.put(true, Priority::DEFAULT);
    assert_eq!(links.frames(), [1, 1], "reliable");
}

/// The band a send is chosen by is the one the handshake settled and not the one the link offered,
/// as zenoh makes the link again of what its handshake settled
/// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
/// `let a_link = link_unicast.reconfigure(`): a priority the settled band gave up leaves by the
/// other link, and one it keeps by this one. The CONTROL is the same priority before the handshake
/// settled. Turned red by a settlement that does not write the link's band.
#[test]
fn a_send_is_chosen_by_the_band_the_handshake_settled() {
    let links = TwoLinks::over([LinkKind::Tcp; 2], false);
    links.bands(LATER, EVERY);
    links.offer(LinkPriorityRange::new(LATER[0], LATER[1]));
    links.put(true, Priority::Background);
    assert_eq!(links.frames(), [1, 0], "CONTROL: the band offered");
    let theirs = QosLinkState {
        priorities: Some(LinkPriorityRange::new(Priority::DataHigh, Priority::Data)),
        reliability: None,
    };
    links.settle(&[encode_qos_link_ext(qos_state_to_u64(&theirs))]);
    assert_eq!(
        links.session.qos_link_metadata().priorities,
        theirs.priorities
    );
    links.put(true, Priority::Background);
    assert_eq!(links.frames(), [1, 1], "given up");
    links.put(true, Priority::Data);
    assert_eq!(links.frames(), [2, 1], "kept");
}

/// The class a link inherits of its peer is the one it is chosen by: a TCP link whose peer stated
/// best effort takes the best-effort puts and gives the reliable ones up, its band standing. The
/// CONTROL is a reliable put before. Turned red by a settlement that does not write the class.
#[test]
fn a_send_is_chosen_by_the_class_the_handshake_settled() {
    let links = TwoLinks::over([LinkKind::Tcp; 2], false);
    links.bands(LATER, EVERY);
    links.offer(LinkPriorityRange::new(LATER[0], LATER[1]));
    links.put(true, Priority::Background);
    assert_eq!(links.frames(), [1, 0], "CONTROL: reliable by its protocol");
    links.settle(&[encode_qos_link_ext(qos_state_to_u64(&QosLinkState {
        priorities: None,
        reliability: Some(Reliability::BestEffort),
    }))]);
    links.put(true, Priority::Background);
    assert_eq!(links.frames(), [1, 1], "reliable");
    links.put(false, Priority::Background);
    assert_eq!(links.frames(), [2, 1], "best effort");
}

/// Of a peer that states no band, a link keeps the one it stated itself and no other: a band
/// nothing offered goes, and so does a stated one where the peer has no QoS at all
/// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @
/// `*state_self = State::NoQoS.into();`). Turned red by a settlement that drops the link's own
/// statement, or one that returns before it writes the band.
#[test]
fn a_link_keeps_a_band_it_stated_of_a_peer_of_qos_that_states_none() {
    let later = LinkPriorityRange::new(LATER[0], LATER[1]);
    let qos: &[ExtEntryOwned] = &[encode_qos_ext()];
    for (offered, theirs, kept) in [(true, qos, true), (false, qos, false), (true, &[], false)] {
        let links = TwoLinks::over([LinkKind::Tcp; 2], false);
        links.bands(LATER, EVERY);
        if offered {
            links.offer(later);
        }
        links.settle(theirs);
        assert_eq!(
            links.session.qos_link_metadata().priorities,
            kept.then_some(later)
        );
        links.put(true, Priority::Background);
        assert_eq!(
            links.frames(),
            if kept { [1, 0] } else { [0, 1] },
            "offered {offered}, of {} statement(s)",
            theirs.len()
        );
    }
}

/// A batch keeps a frame of each priority open, so a put of one neither sends nor joins the frame
/// of another, and the flush hands each frame to the link of its own band. Turned red by a put that
/// flushes the frame of another priority, or a flush that hands each to the link of the last put.
#[test]
fn a_batch_hands_each_frame_to_the_link_of_its_own_priority() {
    let links = TwoLinks::over([LinkKind::Tcp; 2], false);
    links.bands(URGENT, LATER);
    links.session.batch_start().expect("a batch starts");
    links.put(true, Priority::RealTime);
    links.put(true, Priority::Background);
    assert_eq!(links.frames(), [0, 0], "both frames are open");
    links.session.batch_flush().expect("the batch is flushed");
    assert_eq!(links.frames(), [1, 1]);
}

/// The first session and one joined binding for each further link, `joined` of them.
fn session_of(joined: usize) -> (Arc<SessionLinkActions>, Vec<Arc<SessionLinkActions>>) {
    let link = || session_over(CountingLink::over(LinkKind::Tcp, false));
    let session = link();
    let joined = (0..joined).map(|_| join(&session, &link())).collect();
    (session, joined)
}

/// A Close of the session on one link is owed once to each other link of it, and never to the one
/// it came on. Turned red by a deletion the link of the Close is told again, or one told twice.
#[test]
fn a_deleted_transport_is_owed_once_to_each_other_link() {
    let (session, joined) = session_of(2);
    assert!(joined.iter().all(|link| !link.take_transport_deleted()));
    session.peer_deleted_transport();
    assert!(session.transport_deleted());
    assert!(!session.take_transport_deleted(), "it came on this link");
    for link in &joined {
        assert!(link.transport_deleted());
        assert!(link.take_transport_deleted(), "owed");
        assert!(!link.take_transport_deleted(), "once");
    }
}

/// The other link takes the deletion as its peer's Close: its machine closes and writes no Close of
/// its own, as zenoh closes the links that are left without one. Turned red by a link that goes on,
/// or by one that answers with a Close.
#[test]
fn the_other_link_of_a_deleted_transport_closes_and_says_nothing() {
    let session = session_over(CountingLink::over(LinkKind::Tcp, false));
    let other = CountingLink::over(LinkKind::Tcp, false);
    let joined = join(&session, &session_over(other.clone()));
    let mut engine = new_session_engine(&joined);
    engine.initialize().unwrap_or_else(|never| match never {});
    drive_to_established(&mut engine);
    let before = other.frames();
    assert!(
        !check_out_of_band(&joined, &mut engine, &mut Unread),
        "CONTROL: nothing is asked yet"
    );
    session.peer_deleted_transport();
    assert!(check_out_of_band(&joined, &mut engine, &mut Unread));
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Closed);
    assert_eq!(other.frames(), before, "no Close of its own");
    assert!(
        !check_out_of_band(&joined, &mut engine, &mut Unread),
        "once"
    );
}

/// The deletion wakes the loop of every link that waits on the session, not the last to wait alone.
/// Turned red by a session that holds one waker.
#[test]
fn a_deleted_transport_wakes_the_loop_of_every_link() {
    struct Count(AtomicUsize);
    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let (session, joined) = session_of(2);
    let woken: Vec<Arc<Count>> = joined
        .iter()
        .map(|link| {
            let count = Arc::new(Count(AtomicUsize::new(0)));
            let waker = Waker::from(count.clone());
            let mut waits = std::pin::pin!(link.out_of_band_signalled());
            assert!(waits
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending());
            count
        })
        .collect();
    session.peer_deleted_transport();
    for count in woken {
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
    }
}
