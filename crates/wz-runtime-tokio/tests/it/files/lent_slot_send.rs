// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(feature = "codec-push")]

//! ARCHITECTURE section 9.1 on the session's own send path: a link that lends a
//! slot is handed the frame IN that slot, and a link that does not (or cannot)
//! is handed the same frame on the heap.
//!
//! The session is the production `SessionLinkActions`; the link is a fake that
//! records which of its two doors a frame came through (`tx_slot_send` for a
//! lent slot, `send_prioritized` for bytes) and keeps count of every slot it
//! lent against every slot that came back. What is pinned:
//!
//! * the lent frame is byte-for-byte the frame the heap path writes, so a link
//!   that opts in changes where the codec writes and nothing on the wire;
//! * the lend is the DEFAULT-OFF seam it claims to be: a link that lends
//!   nothing, or has no free slot, or whose slot is too small, gets the heap
//!   frame, never an error and never a lost frame;
//! * a frame past the MTU leaves as a chain whose fragments are each written
//!   straight into a slot of their own, the heap chain byte for byte, the stop
//!   fragment of an abandoned chain included; a fragment the link has no
//!   usable slot for is written on the heap, counted, with the same bytes;
//! * no path leaks a slot.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_glue::new_session_actions;
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::link::{BoxedLinkDriver, LinkDropCause, LinkSendOutcome, TxSlot, TxSlotGrant};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

/// One slot's memory. Shared between the fake link and the session's lease, one
/// party at a time: the link lends it and does not touch it until the slot is
/// sent or aborted, which is the contract `tx_slot_storage` states.
struct SlotMem(UnsafeCell<Box<[u8]>>);

// SAFETY: see the type's doc; the fake link upholds the same exclusivity a real
// one must, and the tests are single-threaded around each send.
unsafe impl Sync for SlotMem {}
unsafe impl Send for SlotMem {}

/// A link with a small pool of slots it may or may not lend.
struct LendingLink {
    /// `false` leaves every slot method at its default: the link of every
    /// driver that has not opted in.
    lends: bool,
    headroom: usize,
    slots: Vec<SlotMem>,
    taken: Mutex<Vec<bool>>,
    /// Frames that arrived as bytes, through `send_prioritized`.
    heap: Mutex<Vec<Vec<u8>>>,
    /// Frames that arrived as a lent slot: the bytes after the headroom.
    lent: Mutex<Vec<Vec<u8>>>,
    /// Every frame in arrival order, whichever door it came through (`true`
    /// for the slot door), so an order across the two doors can be read.
    doors: Mutex<Vec<(bool, Vec<u8>)>>,
    grants: AtomicUsize,
    aborts: AtomicUsize,
    /// Times the session asked where a slot's memory is (`tx_slot_storage`).
    #[cfg(feature = "transport-batching")]
    storage_asks: AtomicUsize,
    /// Grants left before the link stops lending (a pool that runs dry part
    /// way through a send); `usize::MAX` for a link that never does.
    grants_left: AtomicUsize,
    /// What the link answers when asked whether a slot it lent may stay open
    /// past the call (`tx_slot_spare`): `false` for a link of a pool with none
    /// free besides.
    spare: core::sync::atomic::AtomicBool,
    /// Whether a frame handed over as bytes is copied into a free slot of the link's, as the
    /// cooperative runtime's links send one, so that it is refused while every slot is out.
    copies: core::sync::atomic::AtomicBool,
}

impl LendingLink {
    fn new(lends: bool, n_slots: usize, slot_len: usize, headroom: usize) -> Arc<Self> {
        Arc::new(Self {
            lends,
            grants_left: AtomicUsize::new(usize::MAX),
            spare: core::sync::atomic::AtomicBool::new(true),
            copies: core::sync::atomic::AtomicBool::new(false),
            headroom,
            slots: (0..n_slots)
                .map(|_| SlotMem(UnsafeCell::new(vec![0u8; slot_len].into_boxed_slice())))
                .collect(),
            taken: Mutex::new(vec![false; n_slots]),
            heap: Mutex::new(Vec::new()),
            lent: Mutex::new(Vec::new()),
            doors: Mutex::new(Vec::new()),
            grants: AtomicUsize::new(0),
            aborts: AtomicUsize::new(0),
            #[cfg(feature = "transport-batching")]
            storage_asks: AtomicUsize::new(0),
        })
    }

    fn free(&self) -> usize {
        self.taken
            .lock()
            .expect("taken")
            .iter()
            .filter(|t| !**t)
            .count()
    }
    fn heap(&self) -> Vec<Vec<u8>> {
        self.heap.lock().expect("heap").clone()
    }
    fn lent(&self) -> Vec<Vec<u8>> {
        self.lent.lock().expect("lent").clone()
    }
    fn aborts(&self) -> usize {
        self.aborts.load(Ordering::SeqCst)
    }
    #[cfg(any(feature = "transport-batching", feature = "transport-fragmentation"))]
    fn doors(&self) -> Vec<(bool, Vec<u8>)> {
        self.doors.lock().expect("doors").clone()
    }
    /// The slot lifecycle balances and every slot is back: each slot granted
    /// was sent or aborted exactly once (`granted - aborted - sent` is what is
    /// still out, and that is what the pool misses), and nothing is still out.
    #[track_caller]
    fn assert_every_slot_home(&self) {
        let granted = self.grants.load(Ordering::SeqCst);
        let out = granted - self.aborts() - self.lent().len();
        assert_eq!(
            out,
            self.slots.len() - self.free(),
            "the lifecycle balances"
        );
        assert_eq!(out, 0, "and no slot is still lent");
    }
}

impl BoxedLinkDriver for LendingLink {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        if self.copies.load(Ordering::SeqCst) && self.free() == 0 {
            return LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
        }
        self.heap.lock().expect("heap").push(bytes.to_vec());
        self.doors
            .lock()
            .expect("doors")
            .push((false, bytes.to_vec()));
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}

    fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
        // `want` is a hint (the codec's worst case, far past any ordinary frame):
        // this link has one slot size and lends it whatever is asked, so a frame
        // that does not fit is found out by the encode, as it is on a real link.
        if !self.lends {
            return None;
        }
        if self
            .grants_left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_err()
        {
            return None;
        }
        let mut taken = self.taken.lock().expect("taken");
        let idx = taken.iter().position(|t| !*t)?;
        taken[idx] = true;
        self.grants.fetch_add(1, Ordering::SeqCst);
        Some(TxSlotGrant {
            slot: TxSlot(idx as u32),
            headroom: self.headroom,
        })
    }

    fn tx_slot_spare(&self) -> bool {
        self.spare.load(Ordering::SeqCst)
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        #[cfg(feature = "transport-batching")]
        self.storage_asks.fetch_add(1, Ordering::SeqCst);
        let mem = &self.slots[slot.0 as usize];
        // SAFETY: the slot was granted and neither sent nor aborted, so no one
        // else is touching it; the pointer and length are of the boxed slice.
        unsafe {
            let bytes = &mut *mem.0.get();
            (bytes.as_mut_ptr(), bytes.len())
        }
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        _reliability: Reliability,
        _priority: Priority,
    ) -> LinkSendOutcome {
        let idx = slot.0 as usize;
        // SAFETY: the session handed the slot over, so this is its only reader.
        let frame = unsafe { (&*self.slots[idx].0.get())[start..start + len].to_vec() };
        self.doors
            .lock()
            .expect("doors")
            .push((true, frame.clone()));
        self.lent.lock().expect("lent").push(frame);
        // The link has "written" the slot and returns it to its pool.
        self.taken.lock().expect("taken")[idx] = false;
        LinkSendOutcome::Sent
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.aborts.fetch_add(1, Ordering::SeqCst);
        self.taken.lock().expect("taken")[slot.0 as usize] = false;
    }
}

const SLOT_LEN: usize = 256;
const HEADROOM: usize = 4;

/// The frame the heap path writes for `payload`: the control every lent frame
/// is compared with.
fn heap_frame(payload: &[u8]) -> Vec<u8> {
    let link = LendingLink::new(false, 0, 0, 0);
    let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    actions
        .send_push_literal("home/lent", payload, true)
        .expect("push");
    let mut frames = link.heap();
    assert_eq!(frames.len(), 1, "one push is one frame");
    frames.remove(0)
}

fn params_with_sn_7(batch: Option<u16>) -> wz_session_core::session_init_params::SessionInitParams {
    let mut params = fixture_session_init_params();
    params.initial_sn = 7;
    if let Some(batch) = batch {
        params.batch_size = batch;
    }
    params
}

#[test]
fn a_push_over_a_lending_link_is_written_into_its_slot_and_not_copied() {
    let link = LendingLink::new(true, 2, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    actions
        .send_push_literal("home/lent", b"payload", true)
        .expect("push");
    assert_eq!(link.lent().len(), 1, "the frame went through the slot door");
    assert!(
        link.heap().is_empty(),
        "and no byte copy of it went through the other"
    );
    assert_eq!(link.aborts(), 0, "a sent slot is not also given back");
    assert_eq!(link.free(), 2, "the link returned the slot it was handed");
}

#[test]
fn the_lent_frame_is_byte_for_byte_the_frame_the_heap_path_writes() {
    for payload in [&b"x"[..], &b"payload"[..], &[0xA5u8; 100][..]] {
        let link = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
        let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
            .expect("the heap has room");
        actions.enter_established();
        actions
            .send_push_literal("home/lent", payload, true)
            .expect("push");
        assert_eq!(
            link.lent(),
            vec![heap_frame(payload)],
            "payload of {} bytes",
            payload.len()
        );
    }
}

#[test]
fn a_link_that_lends_nothing_is_handed_the_same_frame_on_the_heap() {
    let link = LendingLink::new(false, 1, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    actions
        .send_push_literal("home/lent", b"payload", true)
        .expect("push");
    assert!(link.lent().is_empty());
    assert_eq!(link.heap(), vec![heap_frame(b"payload")]);
    assert_eq!(link.aborts(), 0, "nothing was lent, so nothing came back");
}

#[test]
fn a_link_with_no_free_slot_gets_the_frame_on_the_heap_and_loses_nothing() {
    let link = LendingLink::new(true, 0, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    actions
        .send_push_literal("home/lent", b"payload", true)
        .expect("a dry pool is a fallback, not an error");
    assert!(link.lent().is_empty());
    assert_eq!(link.heap(), vec![heap_frame(b"payload")]);
}

#[test]
fn a_frame_that_overflows_its_slot_goes_on_the_heap_and_the_slot_comes_back() {
    // The link grants a 24-byte slot whatever it is asked: the push's frame does
    // not fit what is left after the headroom, and the encode finds that out.
    let link = LendingLink::new(true, 1, 24, HEADROOM);
    let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    let payload = [0x3Cu8; 80];
    actions
        .send_push_literal("home/lent", &payload, true)
        .expect("push");
    assert!(link.lent().is_empty(), "nothing fitted the slot");
    assert_eq!(link.heap(), vec![heap_frame(&payload)]);
    assert_eq!(link.aborts(), 1, "the lent slot was given back unsent");
    assert_eq!(link.free(), 1, "and it is free to be lent again");
    link.assert_every_slot_home();
}

/// The SAME session sends a small frame through the slot and, when the link has
/// no slot left to lend, the next one on the heap, with consecutive SNs: the
/// fallback does not skip or repeat a sequence number.
#[test]
fn the_fallback_keeps_the_sequence_numbers_gapless() {
    let link = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    actions
        .send_push_literal("home/lent", b"one", true)
        .expect("first");
    // Hold the only slot so the second push finds the pool dry.
    link.taken.lock().expect("taken")[0] = true;
    actions
        .send_push_literal("home/lent", b"two", true)
        .expect("second");
    link.taken.lock().expect("taken")[0] = false;
    actions
        .send_push_literal("home/lent", b"three", true)
        .expect("third");

    let lent = link.lent();
    let heap = link.heap();
    assert_eq!((lent.len(), heap.len()), (2, 1));
    // Frame byte 1 is `VLE(sn)`: 7, 8, 9 in send order.
    assert_eq!(lent[0][1], 7);
    assert_eq!(heap[0][1], 8);
    assert_eq!(lent[1][1], 9);
}

/// A message its encoder refuses (a key past the protocol's u16 length), sent with no window open
/// over a lending link: the slot comes back, the send is refused typed rather than handed to the
/// heap encode, and the SN minted for it is given back, so the next frame carries it.
#[test]
fn a_single_frame_its_encoder_refuses_is_refused_and_spends_no_sn() {
    let link = LendingLink::new(true, 2, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(link.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    let long_key = "k".repeat(usize::from(u16::MAX) + 1);
    let refused = actions.send_plain_put_qos(
        wz_session_core::named_key::NamedKey::literal(&long_key).expect("a key"),
        b"v",
        None,
        wz_session_core::session_actions::SendAs {
            reliable: true,
            priority: Priority::DEFAULT,
        },
    );
    assert!(
        matches!(
            refused,
            Some(Err(wz_session_core::send_wire_error::SendWireError::Codec(
                _
            )))
        ),
        "the encoder's refusal is the send's answer: {refused:?}"
    );
    actions
        .send_push_literal("home/lent", b"after", true)
        .expect("push");
    let lent = link.lent();
    assert_eq!(lent.len(), 1);
    // Frame byte 1 is `VLE(sn)`.
    assert_eq!(lent[0][1], 7, "the frame after carries the SN given back");
    assert!(link.heap().is_empty());
    link.assert_every_slot_home();
}

// transport-lowlatency: the bare network message with no Frame wrapper, no SN and
// no fragmentation. The lend is the same one with nothing in front of the payload
// but the link's own framing.

/// A session that has negotiated lowlatency with its peer, over `link`.
#[cfg(feature = "transport-lowlatency")]
fn lowlatency_session(
    link: Arc<LendingLink>,
) -> Arc<
    wz_session_core::session_actions::SessionLinkActions<
        wz_runtime_tokio::runtime_impl::TokioRuntime,
        TokioTime,
    >,
> {
    let actions = new_session_actions(link, params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    assert!(
        actions.set_lowlatency_offer(true),
        "lowlatency offer applies"
    );
    actions.negotiate_lowlatency_against_peer(true);
    // After the negotiation, as the handshake orders them: the send limits are settled from it.
    actions.enter_established();
    assert!(actions.is_lowlatency(), "both sides offered it");
    actions
}

/// The bare message the heap path writes for `payload` under lowlatency.
#[cfg(feature = "transport-lowlatency")]
fn heap_bare_message(payload: &[u8]) -> Vec<u8> {
    let link = LendingLink::new(false, 0, 0, 0);
    let actions = lowlatency_session(link.clone());
    actions
        .send_push_literal("home/lent", payload, true)
        .expect("push");
    let mut frames = link.heap();
    assert_eq!(frames.len(), 1, "one push is one message");
    frames.remove(0)
}

#[cfg(feature = "transport-lowlatency")]
#[test]
fn a_lowlatency_push_is_written_into_the_lent_slot_as_the_bare_message() {
    for payload in [&b"x"[..], &b"payload"[..], &[0xA5u8; 100][..]] {
        let link = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
        let actions = lowlatency_session(link.clone());
        actions
            .send_push_literal("home/lent", payload, true)
            .expect("push");
        assert_eq!(
            link.lent(),
            vec![heap_bare_message(payload)],
            "payload of {} bytes",
            payload.len()
        );
        assert!(link.heap().is_empty(), "no byte copy of it");
        assert_eq!(link.aborts(), 0);
        assert_eq!(link.free(), 1);
    }
}

#[cfg(feature = "transport-lowlatency")]
#[test]
fn a_lowlatency_message_that_overflows_its_slot_goes_on_the_heap_and_the_slot_returns() {
    let link = LendingLink::new(true, 1, 12, HEADROOM);
    let actions = lowlatency_session(link.clone());
    let payload = [0x3Cu8; 80];
    actions
        .send_push_literal("home/lent", &payload, true)
        .expect("push");
    assert!(link.lent().is_empty());
    assert_eq!(link.heap(), vec![heap_bare_message(&payload)]);
    assert_eq!(link.aborts(), 1);
    assert_eq!(link.free(), 1);
}

#[cfg(feature = "transport-lowlatency")]
#[test]
fn a_lowlatency_link_that_lends_nothing_gets_the_heap_message() {
    let link = LendingLink::new(false, 1, SLOT_LEN, HEADROOM);
    let actions = lowlatency_session(link.clone());
    actions
        .send_push_literal("home/lent", b"payload", true)
        .expect("push");
    assert!(link.lent().is_empty());
    assert_eq!(link.heap(), vec![heap_bare_message(b"payload")]);
    assert_eq!(link.aborts(), 0);
}

// A reconnect's placement. A session that reconnects sends by the link its
// reconnect placed in the session's row: the lend is that link's, a lease taken of
// the link before it holds that link until it is settled, and a frame open in a
// slot the link before it lent leaves the slot before the link goes.

use wz_runtime_tokio::runtime_impl::TokioRuntime;
use wz_runtime_tokio::session_glue::place_next_link;
use wz_session_core::tx_lease::TxLease;

type Sink = Arc<dyn BoxedLinkDriver + Send + Sync>;

/// A session's actions as this file's placements take them.
type Placed = Arc<wz_session_core::session_actions::SessionLinkActions<TokioRuntime, TokioTime>>;

/// Place `next` under `actions` as a reconnect places it, and establish the session over it.
fn place_and_establish(actions: &Placed, next: Sink) {
    assert!(
        place_next_link(actions, next).is_ok(),
        "no send holds the link placed before"
    );
    actions.enter_established();
}

#[test]
fn a_lender_placed_by_a_reconnect_lends() {
    let plain = LendingLink::new(false, 0, 0, 0);
    let link = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(plain.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    place_and_establish(&actions, link.clone());
    actions
        .send_push_literal("home/lent", b"payload", true)
        .expect("push");
    assert_eq!(link.lent(), vec![heap_frame(b"payload")]);
    assert!(link.heap().is_empty(), "no byte copy over the placed link");
    assert!(
        plain.heap().is_empty(),
        "the link placed before is handed nothing"
    );
    assert_eq!(link.free(), 1);
}

/// A placement asked while a lease of the link is in flight waits for it: the ask is refused
/// with the next link handed back, the frame is sent on the link that lent its slot, and the
/// placement asked once the lease and its hold went places the next link, which is handed no
/// number it never gave. Turned red by a placement that drops or replaces a link a send holds.
#[test]
fn a_placement_waits_for_a_lease_in_flight_and_its_frame_leaves_on_its_lender() {
    let old = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
    let new = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(old.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    let held = actions.link.tx.hold().expect("the placed link resolves");
    let mut lease = TxLease::acquire(&*held, 64, Priority::DEFAULT).expect("old link lends");
    lease.frame_mut().append(b"in flight").expect("fits");

    let next: Sink = new.clone();
    let back = place_next_link(&actions, next).expect_err("the lease holds the link placed before");
    assert_eq!(
        lease.send(Reliability::Reliable, Priority::DEFAULT),
        LinkSendOutcome::Sent
    );
    drop(held);
    place_and_establish(&actions, back);
    assert_eq!(old.lent(), vec![b"in flight".to_vec()]);
    assert!(new.lent().is_empty() && new.heap().is_empty());
    assert_eq!((old.free(), new.free()), (1, 1), "nothing is left lent");
}

/// The same when the lease is given back unsent: it is aborted on the link that lent it.
#[test]
fn a_lease_given_back_across_a_placement_is_aborted_on_its_lender() {
    let old = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
    let new = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
    let actions = new_session_actions(old.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    let held = actions.link.tx.hold().expect("the placed link resolves");
    let lease = TxLease::acquire(&*held, 64, Priority::DEFAULT).expect("old link lends");
    let next: Sink = new.clone();
    let back = place_next_link(&actions, next).expect_err("the lease holds the link placed before");
    drop(lease);
    drop(held);
    place_and_establish(&actions, back);
    assert_eq!((old.aborts(), new.aborts()), (1, 0));
    assert_eq!((old.free(), new.free()), (1, 1));
}

#[test]
fn a_placement_of_a_link_that_lends_nothing_takes_the_heap_afterwards() {
    let old = LendingLink::new(true, 1, SLOT_LEN, HEADROOM);
    let plain = LendingLink::new(false, 0, 0, 0);
    let actions = new_session_actions(old.clone(), params_with_sn_7(None), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    actions
        .send_push_literal("home/lent", b"one", true)
        .expect("first");
    place_and_establish(&actions, plain.clone());
    actions
        .send_push_literal("home/lent", b"two", true)
        .expect("second");
    assert_eq!(old.lent().len(), 1);
    assert_eq!(plain.heap().len(), 1, "the new link's frame came as bytes");
    assert!(plain.lent().is_empty());
}

// ARCHITECTURE section 9.1 on the FRAGMENTED send. Every test runs the same push
// over a link that lends nothing (the heap chain, the control) and compares the
// wire frame by frame.

/// The batch budget the chains below are cut at.
#[cfg(feature = "transport-fragmentation")]
const FRAG_BUDGET: u16 = 64;

/// What a push of `payload` puts on the wire over `link`, frame by frame and in
/// order whichever door each frame came through, with the session's answer.
/// `fragment_budget` is the session's fragment TX budget (`usize::MAX` for
/// none).
#[cfg(feature = "transport-fragmentation")]
fn chain_over(
    link: Arc<LendingLink>,
    payload: &[u8],
    fragment_budget: usize,
) -> (
    Vec<Vec<u8>>,
    Result<(), wz_session_core::send_wire_error::SendWireError>,
    wz_session_core::transport_tx::FragmentLendCounts,
) {
    let actions = new_session_actions(
        link.clone(),
        params_with_sn_7(Some(FRAG_BUDGET)),
        TokioTime::new(),
    )
    .expect("the heap has room");
    actions.enter_established();
    actions.set_fragment_tx_budget(fragment_budget);
    let sent = actions.send_push_literal("home/lent", payload, true);
    let wire = link.doors().into_iter().map(|(_, frame)| frame).collect();
    (wire, sent, actions.fragment_lend_counts())
}

/// THE CLAIM: a message past the budget leaves as a chain whose every fragment
/// is a lent slot, and the chain is the heap chain byte for byte. Swept over
/// every payload length across the budget, so the frame that exactly fits, the
/// first that does not, a last fragment that is full and one that is a single
/// byte are all among the cases.
#[cfg(feature = "transport-fragmentation")]
#[test]
fn a_frame_past_the_mtu_leaves_as_a_chain_of_lent_slots_the_heap_chain_byte_for_byte() {
    let mut chains = 0;
    for len in 20..=200usize {
        let payload: Vec<u8> = (0..len).map(|i| i as u8).collect();
        let (control, sent, _) = chain_over(LendingLink::new(false, 0, 0, 0), &payload, usize::MAX);
        sent.expect("the heap chain is sent");

        let link = LendingLink::new(true, 2, SLOT_LEN, HEADROOM);
        let (wire, sent, counts) = chain_over(link.clone(), &payload, usize::MAX);
        sent.expect("the lent chain is sent");
        assert_eq!(wire, control, "payload of {len} bytes");
        assert!(link.heap().is_empty(), "nothing crossed the byte door");
        link.assert_every_slot_home();
        if control.len() > 1 {
            chains += 1;
            // The whole frame's slot, lent before the frame was known to be
            // past the budget, carries the chain's first fragment: no slot
            // comes back.
            assert_eq!(
                link.aborts(),
                0,
                "the whole frame's slot was not given back"
            );
            assert_eq!(
                counts,
                wz_session_core::transport_tx::FragmentLendCounts {
                    slot_fragments: control.len() as u32,
                    ..Default::default()
                },
                "payload of {len} bytes"
            );
        }
    }
    assert!(
        chains > 100,
        "CONTROL: the sweep crossed the budget: {chains} chains"
    );
}

/// A pool that runs dry part way through a chain: the fragments it lent for
/// leave as slots, the rest leave through the byte door, the wire is the heap
/// chain's in order, and each heap fragment is counted with its reason.
#[cfg(feature = "transport-fragmentation")]
#[test]
fn a_pool_that_runs_dry_mid_chain_sends_the_rest_from_the_heap_and_counts_it() {
    let payload = [0x5Au8; 300];
    let (control, _, _) = chain_over(LendingLink::new(false, 0, 0, 0), &payload, usize::MAX);
    assert!(control.len() > 3, "CONTROL: a chain of {}", control.len());

    let link = LendingLink::new(true, 2, SLOT_LEN, HEADROOM);
    // One grant for the whole frame, whose slot carries the chain's first
    // fragment, then two fragments.
    link.grants_left.store(3, Ordering::SeqCst);
    let (wire, sent, counts) = chain_over(link.clone(), &payload, usize::MAX);
    sent.expect("a dry pool is a fallback, not an error");
    assert_eq!(wire, control);
    let doors: Vec<bool> = link.doors().into_iter().map(|(lent, _)| lent).collect();
    let mut expected = vec![true, true, true];
    expected.resize(control.len(), false);
    assert_eq!(doors, expected, "three lent, then the heap");
    assert_eq!(
        counts,
        wz_session_core::transport_tx::FragmentLendCounts {
            slot_fragments: 3,
            heap_no_slot: control.len() as u32 - 3,
            heap_short_slot: 0,
        }
    );
    link.assert_every_slot_home();
}

/// A slot too short for a fragment is given back and the fragment written on
/// the heap: the same bytes, every slot home, each refusal counted.
#[cfg(feature = "transport-fragmentation")]
#[test]
fn a_slot_too_short_for_a_fragment_is_given_back_and_the_fragment_sent_from_the_heap() {
    let payload = [0xC3u8; 300];
    let (control, _, _) = chain_over(LendingLink::new(false, 0, 0, 0), &payload, usize::MAX);
    // Holds a fragment's head and not its chunk.
    let link = LendingLink::new(true, 1, HEADROOM + 24, HEADROOM);
    let (wire, sent, counts) = chain_over(link.clone(), &payload, usize::MAX);
    sent.expect("push");
    assert_eq!(wire, control);
    assert!(link.lent().is_empty());
    assert_eq!(counts.heap_short_slot as usize, control.len());
    assert_eq!(
        link.aborts(),
        control.len(),
        "each lent slot came back unsent: the whole frame's, and one per fragment after the \
         first, which is written in the bytes the frame was"
    );
    link.assert_every_slot_home();
}

/// The abandoned chain: a fragment budget spent mid-chain stops it with the
/// `0x3 Drop` stop fragment, which is lent like any other fragment and is the
/// heap path's stop fragment byte for byte, and the send is refused alike.
#[cfg(feature = "transport-fragmentation")]
#[test]
fn an_abandoned_chain_ends_in_the_heap_paths_stop_fragment_written_into_a_slot() {
    let payload = [0x7Eu8; 300];
    let (control, refused, _) = chain_over(LendingLink::new(false, 0, 0, 0), &payload, 2);
    assert_eq!(
        refused,
        Err(wz_session_core::send_wire_error::SendWireError::FragmentTxBudgetExhausted)
    );
    assert_eq!(
        control.len(),
        3,
        "CONTROL: two fragments and the stop fragment"
    );

    let link = LendingLink::new(true, 2, SLOT_LEN, HEADROOM);
    let (wire, sent, counts) = chain_over(link.clone(), &payload, 2);
    assert_eq!(sent, refused);
    assert_eq!(wire, control);
    assert_eq!(counts.slot_fragments, 3, "the stop fragment was lent too");
    assert!(link.heap().is_empty());
    link.assert_every_slot_home();
}

// The batching window. Its frame stays open across the calls that fill it, so
// the stage buffer IS a slot the link lends, held from the frame's first message
// to its flush: each message is encoded straight into it and the flush hands the
// slot over. Every test runs the same window over a link that lends nothing (the
// heap stage, the control) and compares the wire, frame by frame.

/// The batch budget the windows below negotiate (the session's own batch size;
/// no peer has answered, so it is the whole budget).
#[cfg(feature = "transport-batching")]
const BUDGET: u16 = 200;
/// A slot that holds a whole batch after the headroom.
#[cfg(feature = "transport-batching")]
const BATCH_SLOT: usize = BUDGET as usize + HEADROOM;

#[cfg(feature = "transport-batching")]
type Actions = Arc<wz_session_core::session_actions::SessionLinkActions<TokioRuntime, TokioTime>>;

#[cfg(feature = "transport-batching")]
fn batching_session(link: Sink) -> Actions {
    let actions = new_session_actions(link, params_with_sn_7(Some(BUDGET)), TokioTime::new())
        .expect("the heap has room");
    actions.enter_established();
    actions
}

/// Open a window, push each payload, and close it.
#[cfg(feature = "transport-batching")]
fn run_window(actions: &Actions, payloads: &[&[u8]]) {
    actions.batch_start().expect("batch_start");
    for payload in payloads {
        actions
            .send_push_literal("home/batch", payload, true)
            .expect("push");
    }
    actions.batch_stop().expect("batch_stop");
}

/// The frames the heap stage puts on the wire for the same window.
#[cfg(feature = "transport-batching")]
fn heap_window(payloads: &[&[u8]]) -> Vec<Vec<u8>> {
    let link = LendingLink::new(false, 0, 0, 0);
    run_window(&batching_session(link.clone()), payloads);
    link.heap()
}

/// THE CLAIM: a window of messages leaves as ONE lent slot, the frame the heap
/// stage builds byte for byte, and the flush copies nothing. The bytes copied at
/// flush are what crosses the byte door, `send_prioritized`, which copies a
/// frame out of the session's buffer into the link's: the batch size for the
/// heap stage, zero here.
#[cfg(feature = "transport-batching")]
#[test]
fn a_window_leaves_as_one_lent_slot_and_its_flush_copies_nothing() {
    let payloads: [&[u8]; 5] = [b"one", b"two", b"three", b"four", b"five"];
    let control = heap_window(&payloads);
    assert_eq!(
        control.len(),
        1,
        "CONTROL: the heap stage coalesced the window"
    );
    let copied_by_heap_stage: usize = control.iter().map(Vec::len).sum();
    assert!(copied_by_heap_stage > 0);

    let link = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    run_window(&actions, &payloads);
    assert_eq!(link.lent(), control, "the slot is the heap stage's frame");
    let copied_at_flush: usize = link.heap().iter().map(Vec::len).sum();
    assert_eq!(copied_at_flush, 0, "nothing crossed the byte door");
    assert_eq!(
        link.grants.load(Ordering::SeqCst),
        1,
        "one slot for the whole window, not one per message"
    );
    assert_eq!(
        actions.batch_lend_counts(),
        wz_session_core::transport_tx::BatchLendCounts {
            slot_frames: 1,
            ..Default::default()
        }
    );
    link.assert_every_slot_home();
}

/// A link whose slots come from a pool with none free besides the one a window's frame takes
/// says it cannot keep it (`tx_slot_spare`): each message of the window leaves at once in a slot
/// of its own, every slot is back when the window closes, and nothing crosses the byte door. The
/// CONTROL is the same window on a link that may keep its slot, which leaves as one frame.
#[cfg(all(feature = "transport-batching", feature = "session-unicast-accept"))]
#[test]
fn a_window_on_a_link_with_no_slot_to_spare_sends_each_message_at_once() {
    let payloads: [&[u8]; 3] = [b"one", b"two", b"three"];
    let roomy = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    run_window(&batching_session(roomy.clone()), &payloads);
    assert_eq!(roomy.lent().len(), 1, "CONTROL: one frame for the window");

    let short = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    short.spare.store(false, Ordering::SeqCst);
    let actions = batching_session(short.clone());
    run_window(&actions, &payloads);
    assert_eq!(short.lent().len(), 3, "a frame for each message");
    assert_eq!(short.grants.load(Ordering::SeqCst), 3);
    assert!(short.heap().is_empty(), "nothing crossed the byte door");
    assert_eq!(actions.batch_lend_counts().slot_frames, 3);
    short.assert_every_slot_home();
}

/// An open frame is filled without asking its link where the slot is: the grant asks once, and
/// each message after the first is appended to the slot the conduit keeps, with no lock of the
/// link's taken. CONTROL: a window of one message asks once too, so the count is one a frame and
/// not one a message.
#[cfg(feature = "transport-batching")]
#[test]
fn a_window_asks_its_link_where_the_slot_is_once_whatever_its_messages() {
    let link = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    run_window(&batching_session(link.clone()), &[b"one"]);
    assert_eq!(
        link.storage_asks.load(Ordering::SeqCst),
        1,
        "CONTROL: one frame, one question"
    );

    let link = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    let payloads: [&[u8]; 8] = [b"a", b"b", b"c", b"d", b"e", b"f", b"g", b"h"];
    run_window(&batching_session(link.clone()), &payloads);
    assert_eq!(
        link.lent().len(),
        1,
        "CONTROL: the window left as one frame"
    );
    assert_eq!(
        link.storage_asks.load(Ordering::SeqCst),
        1,
        "seven appends and the flush asked nothing"
    );
    link.assert_every_slot_home();
}

/// A link whose writer pulls what the session stages keeps the link's window open for good
/// (`set_auto_batching`), and the writer flushes it when it falls idle (`flush_staged`). The
/// caller's window (`batch_start` .. `batch_stop`) is not the writer's to drain: pico drains it
/// on an overflow, an express message, a keepalive, or the caller's flush or stop, and never
/// for being idle (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_send_n_msg_inner(`). So the idle flush sends nothing
/// while the caller's window is open, and the window leaves as one frame when the caller
/// stops it. CONTROL: with only the link's window open the same idle flush sends the frame.
#[cfg(feature = "transport-batching")]
#[test]
fn the_writer_at_idle_leaves_a_callers_window_alone() {
    let control_link = LendingLink::new(false, 0, 0, 0);
    let control = batching_session(control_link.clone());
    control.set_auto_batching(true);
    control
        .send_push_literal("home/batch", b"one", true)
        .expect("push");
    assert!(
        control_link.heap().is_empty(),
        "CONTROL: the link's window staged the message"
    );
    control.flush_staged();
    assert_eq!(
        control_link.heap().len(),
        1,
        "CONTROL: with no caller window the idle flush sends the staged frame"
    );

    let link = LendingLink::new(false, 0, 0, 0);
    let actions = batching_session(link.clone());
    actions.set_auto_batching(true);
    actions.batch_start().expect("batch_start");
    for payload in [b"one".as_slice(), b"two"] {
        actions
            .send_push_literal("home/batch", payload, true)
            .expect("push");
        actions.flush_staged();
    }
    assert!(
        link.heap().is_empty(),
        "the idle flush sent the caller's open window: {} frame(s) went out before the stop",
        link.heap().len()
    );
    actions.batch_stop().expect("batch_stop");
    assert_eq!(
        link.heap().len(),
        1,
        "the caller's stop sends the window as one frame"
    );
}

/// A message that does not fit what the slot has left closes the batch: the
/// slot leaves as the frame and the message opens the next one. Nothing is lost
/// or reordered, and the boundaries are the heap stage's, because a slot is
/// only used when it holds the whole budget.
#[cfg(feature = "transport-batching")]
#[test]
fn a_message_past_the_slot_closes_the_batch_and_opens_the_next() {
    let payloads: Vec<Vec<u8>> = (0..12u8).map(|i| vec![i; 30]).collect();
    let payloads: Vec<&[u8]> = payloads.iter().map(Vec::as_slice).collect();
    let control = heap_window(&payloads);
    assert!(
        control.len() >= 3,
        "CONTROL: the window spans frames: {}",
        control.len()
    );

    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    run_window(&actions, &payloads);
    assert_eq!(link.lent(), control, "same frames, same order, same bytes");
    assert!(link.heap().is_empty());
    assert_eq!(
        actions.batch_lend_counts().slot_frames as usize,
        control.len(),
        "each frame in a slot of its own, one at a time"
    );
    link.assert_every_slot_home();
}

/// Messages appended to a frame keep their sequence: the frame is a slot, the
/// next frame is the next SN, with the window's messages in between.
#[cfg(feature = "transport-batching")]
#[test]
fn consecutive_windows_number_their_frames_without_a_gap() {
    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    run_window(&actions, &[b"a", b"b"]);
    run_window(&actions, &[b"c"]);
    let lent = link.lent();
    assert_eq!(lent.len(), 2);
    // Frame byte 1 is `VLE(sn)`: one SN per frame, not per message.
    assert_eq!((lent[0][1], lent[1][1]), (7, 8));
    link.assert_every_slot_home();
}

/// A message past the batch budget in the middle of a window: the open frame
/// leaves as its slot WITHOUT the message (its partial encode rolled back), and
/// the message is answered as the heap stage answers it: with fragmentation a
/// chain whose first fragment is written in the slot lent for the message, and
/// without it a refusal as a message no batch holds, that slot given back. The wire,
/// across both doors, is the heap stage's.
#[cfg(feature = "transport-batching")]
#[test]
fn a_message_past_the_budget_mid_window_leaves_no_frame_half_built() {
    let big = [0x77u8; 300];
    let payloads: [&[u8]; 3] = [b"before", &big, b"after"];
    let window = |link: Sink| {
        let actions = batching_session(link);
        actions.batch_start().expect("batch_start");
        let answers: Vec<_> = payloads
            .iter()
            .map(|payload| actions.send_push_literal("home/batch", payload, true))
            .collect();
        actions.batch_stop().expect("batch_stop");
        (actions, answers)
    };
    let heap = LendingLink::new(false, 0, 0, 0);
    let (_, heap_answers) = window(heap.clone());
    let control = heap.heap();

    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let (actions, answers) = window(link.clone());
    assert_eq!(
        answers, heap_answers,
        "each push answered as the heap stage's"
    );
    let wire: Vec<Vec<u8>> = link.doors().into_iter().map(|(_, bytes)| bytes).collect();
    assert_eq!(wire, control, "the same frames in the same order");
    let lent_doors: Vec<bool> = link.doors().into_iter().map(|(lent, _)| lent).collect();
    assert_eq!(
        (lent_doors.first(), lent_doors.last()),
        (Some(&true), Some(&true)),
        "the two small frames left as slots"
    );
    // ARCHITECTURE section 9.1 -- and so did the oversize message's chain: it is
    // never staged whole on the heap, each fragment is written into a slot.
    #[cfg(feature = "transport-fragmentation")]
    {
        assert!(
            link.heap().is_empty(),
            "every frame of the window, the chain included, left as a slot"
        );
        assert!(
            actions.fragment_lend_counts().slot_fragments >= 2,
            "the 300-byte message left as a lent chain over a 200-byte budget"
        );
        assert_eq!(
            link.aborts(),
            0,
            "the slot lent for the oversize message carried its first fragment"
        );
    }
    #[cfg(not(feature = "transport-fragmentation"))]
    {
        let _ = &actions;
        assert_eq!(
            answers[1],
            Err(wz_session_core::send_wire_error::SendWireError::Codec(
                sce_forge_runtime::codec::CodecError::BufferOverflow
            )),
            "no frame past the batch is sent"
        );
        assert!(
            link.aborts() >= 1,
            "the slot lent for the oversize message came back"
        );
    }
    link.assert_every_slot_home();
}

/// A message its encoder refuses (a key past the protocol's u16 length) inside a window over a
/// lending link: the slot the window opens for it answers the refusal as a message past the
/// budget, which takes the fragment path. The send is refused typed, the slot comes back, and the
/// SN minted for it is given back: the next message's frame is the one a window holding only that
/// message writes. CONTROL: that window, alone, on a fresh session.
#[cfg(all(feature = "transport-batching", feature = "transport-fragmentation"))]
#[test]
fn a_message_its_encoder_refuses_mid_window_is_refused_and_spends_no_sn() {
    let control_link = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    run_window(&batching_session(control_link.clone()), &[b"after"]);
    let control = control_link.lent();
    assert_eq!(control.len(), 1, "CONTROL: one frame, lent");

    let link = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    actions.batch_start().expect("batch_start");
    let long_key = "k".repeat(usize::from(u16::MAX) + 1);
    let refused = actions.send_plain_put_qos(
        wz_session_core::named_key::NamedKey::literal(&long_key).expect("a key"),
        b"v",
        None,
        wz_session_core::session_actions::SendAs {
            reliable: true,
            priority: Priority::DEFAULT,
        },
    );
    assert!(
        matches!(
            refused,
            Some(Err(wz_session_core::send_wire_error::SendWireError::Codec(
                _
            )))
        ),
        "the encoder's refusal is the send's answer: {refused:?}"
    );
    actions
        .send_push_literal("home/batch", b"after", true)
        .expect("push");
    actions.batch_stop().expect("batch_stop");
    assert_eq!(
        link.lent(),
        control,
        "the next frame carries the SN given back"
    );
    assert!(link.heap().is_empty());
    link.assert_every_slot_home();
}

/// A link with no slot free: the window is staged on the heap as it always was,
/// with the same bytes, and the fallback is counted, not silent.
#[cfg(feature = "transport-batching")]
#[test]
fn a_dry_pool_stages_the_window_on_the_heap_and_counts_it() {
    let payloads: [&[u8]; 3] = [b"x", b"y", b"z"];
    let control = heap_window(&payloads);

    let link = LendingLink::new(true, 0, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    run_window(&actions, &payloads);
    assert_eq!(link.heap(), control);
    assert!(link.lent().is_empty());
    assert_eq!(
        actions.batch_lend_counts(),
        wz_session_core::transport_tx::BatchLendCounts {
            heap_no_slot: 1,
            ..Default::default()
        }
    );

    // A link that lends nothing at all is the same fallback, counted the same.
    let plain = LendingLink::new(false, 0, 0, 0);
    let actions = batching_session(plain.clone());
    run_window(&actions, &payloads);
    assert_eq!(actions.batch_lend_counts().heap_no_slot, 1);
}

/// Two conduits alternate reliable messages in one window over a link of ONE slot that also copies
/// a frame handed over as bytes into a slot of its own, as the cooperative runtime's links do:
/// every message reaches the link once, each conduit's in the order they were sent, and nothing
/// is refused, as before such a link sent its bytes through its slots. A conduit that finds the
/// slot held by another conduit's open batch sends that batch first and takes the slot. Turned red
/// by a lend that gives up on a held slot (`lease_on` without `send_open_lent_batches`): the
/// second conduit's frame is staged on the heap and refused at the byte door.
#[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
#[test]
fn two_conduits_alternating_over_one_slot_lose_no_message() {
    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    link.copies.store(true, Ordering::SeqCst);
    // The offer is settled before establishment, as a handshake settles it, so the session
    // carries a conduit for each priority.
    let actions = new_session_actions(
        link.clone(),
        params_with_sn_7(Some(BUDGET)),
        TokioTime::new(),
    )
    .expect("the heap has room");
    assert!(
        actions.set_qos_offer(true),
        "the session carries a conduit for each priority"
    );
    actions.enter_established();
    let payloads: Vec<Vec<u8>> = (0..6u8).map(|n| vec![0xE0 | n; 4]).collect();
    actions.batch_start().expect("batch_start");
    for (n, payload) in payloads.iter().enumerate() {
        let priority = if n % 2 == 0 {
            Priority::Data
        } else {
            Priority::DataHigh
        };
        actions
            .send_push_literal_qos("home/two", payload, true, priority)
            .expect("push");
    }
    actions.batch_stop().expect("batch_stop");
    let frames: Vec<Vec<u8>> = link.doors().into_iter().map(|(_, frame)| frame).collect();
    let holds = |frame: &Vec<u8>, payload: &[u8]| {
        frame.windows(payload.len()).any(|bytes| bytes == payload)
    };
    for payload in &payloads {
        assert_eq!(
            frames.iter().filter(|frame| holds(frame, payload)).count(),
            1,
            "{payload:?} reaches the link once"
        );
    }
    for lane in 0..2 {
        let order: Vec<usize> = payloads
            .iter()
            .skip(lane)
            .step_by(2)
            .filter_map(|payload| frames.iter().position(|frame| holds(frame, payload)))
            .collect();
        assert!(
            order.windows(2).all(|pair| pair[0] <= pair[1]),
            "conduit {lane} leaves in the order it was sent: {order:?}"
        );
    }
    link.assert_every_slot_home();
}

/// A slot that cannot hold the whole budget is refused: a frame built in it
/// would close earlier than the heap frame and change the wire. Counted.
#[cfg(feature = "transport-batching")]
#[test]
fn a_slot_short_of_the_budget_is_given_back_and_the_window_staged_on_the_heap() {
    let payloads: [&[u8]; 2] = [b"short", b"slot"];
    let control = heap_window(&payloads);

    let link = LendingLink::new(true, 1, BATCH_SLOT - 1, HEADROOM);
    let actions = batching_session(link.clone());
    run_window(&actions, &payloads);
    assert_eq!(link.heap(), control);
    assert!(link.lent().is_empty());
    assert_eq!(link.aborts(), 1, "the short slot went back unused");
    assert_eq!(actions.batch_lend_counts().heap_short_slot, 1);
    link.assert_every_slot_home();
}

/// A placement in the middle of a window: the open frame is in the slot the link placed before
/// lent, so the placement moves it off that slot to the heap stage, the slot goes back to its
/// lender, and the frame leaves on the link placed when the window closes, the heap stage's frame
/// byte for byte. Turned red by a placement that leaves the record of the old link's slot for the
/// next link to send by.
#[cfg(feature = "transport-batching")]
#[test]
fn a_placement_mid_window_moves_the_open_frame_off_the_slot_its_link_lent() {
    let payloads: [&[u8]; 2] = [b"in", b"flight"];
    let control = heap_window(&payloads);

    let old = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let new = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(old.clone());
    actions.batch_start().expect("batch_start");
    for payload in payloads {
        actions
            .send_push_literal("home/batch", payload, true)
            .expect("push");
    }
    assert_eq!(old.free(), 0, "CONTROL: the open frame holds the slot");
    place_and_establish(&actions, new.clone());
    assert_eq!(old.aborts(), 1, "the slot went back to its lender");
    actions.batch_stop().expect("batch_stop");
    assert!(old.lent().is_empty() && old.heap().is_empty());
    assert_eq!(new.heap(), control, "the frame left on the link placed");
    assert_eq!(actions.batch_lend_counts().moved_to_heap, 1);
    old.assert_every_slot_home();
    new.assert_every_slot_home();
}

/// A reopen in the middle of a window discards the open frame, as it discards a
/// heap frame (the sequence numbers start over): the slot goes back to the link
/// that lent it, and nothing half built reaches the wire.
#[cfg(all(feature = "transport-batching", feature = "session-reconnect"))]
#[test]
fn a_reopen_mid_window_gives_the_open_frames_slot_back() {
    let old = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let new = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(old.clone());
    actions.batch_start().expect("batch_start");
    actions
        .send_push_literal("home/batch", b"discarded", true)
        .expect("push");
    assert_eq!(old.free(), 0, "CONTROL: the open frame holds the slot");
    // The supervisor's order: reset first, then place the re-dialled link.
    actions.reset_for_reopen();
    place_and_establish(&actions, new.clone());
    actions.batch_stop().expect("batch_stop");
    assert_eq!(old.aborts(), 1, "the slot went back to its lender");
    assert!(
        old.doors().is_empty() && new.doors().is_empty(),
        "nothing was sent"
    );
    old.assert_every_slot_home();
    new.assert_every_slot_home();
}

/// A close in the middle of a window drains the open frame first, as its slot,
/// and only then sends the close: data batched before the close is not lost
/// behind it.
#[cfg(all(feature = "transport-batching", feature = "codec-close"))]
#[test]
fn a_close_mid_window_sends_the_open_slot_before_the_close() {
    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    actions.batch_start().expect("batch_start");
    actions
        .send_push_literal("home/batch", b"last words", true)
        .expect("push");
    actions.send_close_with_reason(wz_session_core::close_reason::CloseReason::Generic);
    let doors: Vec<bool> = link.doors().into_iter().map(|(lent, _)| lent).collect();
    assert_eq!(
        doors,
        vec![true, false],
        "the slot, then the close as bytes"
    );
    link.assert_every_slot_home();
}

/// A session dropped with a window open gives the slot back: the link holding
/// the record returns it as it goes, and nothing is sent.
#[cfg(feature = "transport-batching")]
#[test]
fn a_session_dropped_mid_window_gives_the_slot_back() {
    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    actions.batch_start().expect("batch_start");
    actions
        .send_push_literal("home/batch", b"never flushed", true)
        .expect("push");
    assert_eq!(link.free(), 0, "CONTROL: the open frame holds the slot");
    drop(actions);
    assert_eq!(link.aborts(), 1);
    assert!(link.doors().is_empty(), "nothing half built was sent");
    link.assert_every_slot_home();
}

/// THE CLAIM of a burst (`ResponseSink::begin_burst`): what a drain sends, the replies and the
/// `Final` that ends them, leaves as ONE frame in ONE slot, the frame a window of the same
/// messages makes, where without it each message is a frame of its own.
#[cfg(feature = "transport-batching")]
#[test]
fn a_burst_gathers_what_a_drain_sends_into_one_frame() {
    use wz_session_core::response_sink::ResponseSink;

    // CONTROL: no burst, two messages, two frames, two grants.
    let alone = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(alone.clone());
    for payload in [&b"reply"[..], &b"final"[..]] {
        actions
            .send_push_literal("home/batch", payload, true)
            .expect("push");
    }
    assert_eq!(alone.lent().len(), 2, "CONTROL: a frame to each message");

    let control = heap_window(&[b"reply", b"final"]);
    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    let opened = actions.begin_burst();
    assert!(opened, "nobody had a window open, so the burst opened one");
    for payload in [&b"reply"[..], &b"final"[..]] {
        actions
            .send_push_literal("home/batch", payload, true)
            .expect("push");
    }
    assert!(
        link.doors().is_empty(),
        "nothing leaves while the burst gathers"
    );
    actions.end_burst(opened);
    assert_eq!(link.lent(), control, "the frame a window of both makes");
    assert!(link.heap().is_empty());
    assert_eq!(
        link.grants.load(Ordering::SeqCst),
        1,
        "one slot for the burst"
    );
    link.assert_every_slot_home();

    // The burst closed its window: the next message is a frame of its own again.
    actions
        .send_push_literal("home/batch", b"after", true)
        .expect("push");
    assert_eq!(link.lent().len(), 2, "the window is closed, not left open");
}

/// A window somebody else opened is not the burst's to close: the burst reports that it opened
/// nothing, and ending it sends nothing and leaves the window as it was.
#[cfg(feature = "transport-batching")]
#[test]
fn a_burst_inside_a_window_of_the_applications_leaves_that_window_open() {
    use wz_session_core::response_sink::ResponseSink;

    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    actions.batch_start().expect("batch_start");
    let opened = actions.begin_burst();
    assert!(!opened, "the application's window is already open");
    actions
        .send_push_literal("home/batch", b"inside", true)
        .expect("push");
    actions.end_burst(opened);
    assert!(
        link.doors().is_empty(),
        "ending a burst that opened nothing sends nothing"
    );
    // The application's window is still its own, and still gathering.
    actions
        .send_push_literal("home/batch", b"more", true)
        .expect("push");
    actions.batch_stop().expect("batch_stop");
    assert_eq!(
        link.lent(),
        heap_window(&[b"inside", b"more"]),
        "both messages left in the application's one frame"
    );
    link.assert_every_slot_home();
}

/// THE CLAIM of a reply hold (`SessionLinkActions::hold_replies`): the replies sent while it is
/// raised wait in one open frame and leave in one send at its release, the frame a window of the
/// same messages makes, where without the hold each is a send of its own.
#[cfg(all(feature = "transport-batching", feature = "codec-response-final"))]
#[test]
fn held_replies_leave_in_one_send_at_the_release() {
    use wz_session_core::sample::QosLevel;

    // CONTROL: no hold, two Finals, two sends.
    let alone = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(alone.clone());
    actions.send_response_final(1, QosLevel::DEFAULT);
    actions.send_response_final(2, QosLevel::DEFAULT);
    assert_eq!(alone.lent().len(), 2, "CONTROL: a send to each Final");

    // CONTROL: the frame a window of both makes.
    let windowed = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(windowed.clone());
    actions.batch_start().expect("batch_start");
    actions.send_response_final(1, QosLevel::DEFAULT);
    actions.send_response_final(2, QosLevel::DEFAULT);
    actions.batch_stop().expect("batch_stop");
    assert_eq!(
        windowed.lent().len(),
        1,
        "CONTROL: a window makes one frame"
    );

    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    let raised = actions.hold_replies();
    assert!(
        raised,
        "nothing held the replies, so this call raised the hold"
    );
    actions.send_response_final(1, QosLevel::DEFAULT);
    actions.send_response_final(2, QosLevel::DEFAULT);
    assert!(
        link.doors().is_empty(),
        "nothing leaves while the replies are held"
    );
    actions.release_replies(raised);
    assert_eq!(link.lent(), windowed.lent(), "one send, the window's frame");
    assert!(link.heap().is_empty());
    link.assert_every_slot_home();

    // The release ended the hold: the next reply is a send of its own.
    actions.send_response_final(3, QosLevel::DEFAULT);
    assert_eq!(link.lent().len(), 2, "the hold is not left raised");
}

/// The hold a holder of the answer route reaches through it (`ResponseSink::hold_replies`), a
/// trait object, is the face's own: the replies sent through the route wait, and its release sends
/// them in one send. Turned red by a sink whose forward is the provided form, which holds
/// nothing, so each Final leaves at once.
#[cfg(all(feature = "transport-batching", feature = "codec-response-final"))]
#[test]
fn the_answer_route_holds_the_faces_replies() {
    use wz_session_core::response_sink::ResponseSink;
    use wz_session_core::sample::QosLevel;

    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    let route: &dyn ResponseSink = &*actions;
    let raised = route.hold_replies();
    assert!(
        raised,
        "nothing held the replies, so the route raised the hold"
    );
    route.send_response_final(1, QosLevel::DEFAULT);
    route.send_response_final(2, QosLevel::DEFAULT);
    assert!(
        link.doors().is_empty(),
        "nothing leaves while the replies are held"
    );
    route.release_replies(raised);
    assert_eq!(link.lent().len(), 1, "one send for both");
    link.assert_every_slot_home();
}

/// A message that is not a reply is not held: sent during a hold it leaves at once, and the frame
/// the held reply left open leaves before it, so the wire is the one the two make with no hold,
/// SN for SN.
#[cfg(all(feature = "transport-batching", feature = "codec-response-final"))]
#[test]
fn a_put_during_a_reply_hold_leaves_at_once_after_the_held_frame() {
    use wz_session_core::sample::QosLevel;

    // CONTROL: the Final, then the put, each a send of its own.
    let unheld = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    let actions = batching_session(unheld.clone());
    actions.send_response_final(1, QosLevel::DEFAULT);
    actions
        .send_push_literal("home/batch", b"not held", true)
        .expect("push");
    assert_eq!(unheld.lent().len(), 2, "CONTROL: two sends");

    let link = LendingLink::new(true, 2, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    let raised = actions.hold_replies();
    actions.send_response_final(1, QosLevel::DEFAULT);
    assert!(link.doors().is_empty(), "CONTROL: the Final is held");
    actions
        .send_push_literal("home/batch", b"not held", true)
        .expect("push");
    assert_eq!(
        link.lent(),
        unheld.lent(),
        "the held frame first, then the put, with the SNs they take unheld"
    );
    actions.release_replies(raised);
    assert_eq!(
        link.lent().len(),
        2,
        "the release found nothing left to send"
    );
    link.assert_every_slot_home();
}

/// A hold already raised is its raiser's: a second hold reports that it raised nothing, and its
/// release sends nothing and leaves the replies held.
#[cfg(all(feature = "transport-batching", feature = "codec-response-final"))]
#[test]
fn a_hold_inside_a_hold_leaves_the_replies_held() {
    use wz_session_core::sample::QosLevel;

    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    let raised = actions.hold_replies();
    assert!(raised);
    let inner = actions.hold_replies();
    assert!(!inner, "the replies are held already");
    actions.send_response_final(1, QosLevel::DEFAULT);
    actions.release_replies(inner);
    assert!(
        link.doors().is_empty(),
        "a release of a hold that raised nothing sends nothing"
    );
    actions.release_replies(raised);
    assert_eq!(link.lent().len(), 1, "the raiser's release sends the Final");
    link.assert_every_slot_home();
}

/// A window the application opened is its own to drain: the replies held inside it join its
/// frame, and the hold's release leaves that window open and gathering.
#[cfg(all(feature = "transport-batching", feature = "codec-response-final"))]
#[test]
fn a_reply_hold_inside_a_window_of_the_applications_leaves_that_window_open() {
    use wz_session_core::sample::QosLevel;

    let link = LendingLink::new(true, 1, BATCH_SLOT, HEADROOM);
    let actions = batching_session(link.clone());
    actions.batch_start().expect("batch_start");
    let raised = actions.hold_replies();
    assert!(raised, "a window does not hold replies");
    actions.send_response_final(1, QosLevel::DEFAULT);
    actions.release_replies(raised);
    assert!(
        link.doors().is_empty(),
        "the release does not drain the application's window"
    );
    actions
        .send_push_literal("home/batch", b"more", true)
        .expect("push");
    actions.batch_stop().expect("batch_stop");
    assert_eq!(
        link.lent().len(),
        1,
        "the Final and the put left in the application's one frame"
    );
    link.assert_every_slot_home();
}
