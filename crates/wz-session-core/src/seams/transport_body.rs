// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The body of the seam `transport_seam`: the link a transport row holds.
//!
//! [`TransportRowBody`] keeps only whether the row holds a link, the seam's abstract state `open`. The
//! codec, the link seam below and the stack that dials, takes and lets go of links are its world.
//! Each send has the codec write one frame of the operation's kind, hands that frame to the link
//! below and answers what the link answered; each life operation asks the stack below once and
//! records whether the row holds a link after it.
//!
//! The frame bound of this seam is the limit `frame_max` (2048 in this build), while the link
//! seam below writes its frame as `bytes[64]`, a bound no limit moves. A frame longer than the
//! link's bound is answered `dropped` and never reaches the link: the contract holds (nothing new
//! was sent), but a handshake frame that carries a cookie is refused until the link seam names its
//! bound, so that `frame_max` moves both.

use wz_codecs::wire_const::{T_MID_INIT, T_MID_JOIN, T_MID_KEEP_ALIVE, T_MID_OPEN};

use super::transport_generated::init_outcome::InitOutcome;
use super::transport_generated::link_tx::LinkTxBytes64;
use super::transport_generated::transport_seam::{
    TransportSeam, TransportSeamAbstraction, TransportSeamState, TransportSeamWorld,
};
use super::transport_generated::tx_result::TxResult;

/// Hands the link below the frame `$encoded` and answers what it answered; `dropped` for a
/// frame longer than the link's bound, which the link is never handed, and for a call the link's
/// checked caller refused. A macro, not a function: a body calls only its world, its own
/// operations and a closed list (SCE ADR 0170 D5, clause 4), and the rule reads the expansion.
macro_rules! transmit {
    ($world:ident, $encoded:ident) => {
        match LinkTxBytes64::from_slice($encoded.as_slice()) {
            Ok(frame) => match $world.link().tx(&frame) {
                Ok(result) => result,
                Err(_) => TxResult::Dropped,
            },
            Err(_) => TxResult::Dropped,
        }
    };
}

/// The link a transport row holds, as the seam `transport_seam` states it.
#[derive(Debug)]
pub struct TransportRowBody {
    open: bool,
}

impl<W: TransportSeamWorld> TransportSeam<W> for TransportRowBody {
    fn init(_world: &mut W) -> Result<Self, InitOutcome> {
        Ok(Self { open: false })
    }

    fn send_init_syn(&mut self, world: &mut W) -> TxResult {
        let encoded = world.encode(T_MID_INIT, false);
        transmit!(world, encoded)
    }

    fn send_open_syn(&mut self, world: &mut W) -> TxResult {
        let encoded = world.encode(T_MID_OPEN, false);
        transmit!(world, encoded)
    }

    fn send_init_ack_with_cookie(&mut self, world: &mut W) -> TxResult {
        let encoded = world.encode(T_MID_INIT, true);
        transmit!(world, encoded)
    }

    fn send_open_ack(&mut self, world: &mut W) -> TxResult {
        let encoded = world.encode(T_MID_OPEN, true);
        transmit!(world, encoded)
    }

    fn send_keep_alive(&mut self, world: &mut W) -> TxResult {
        let encoded = world.encode(T_MID_KEEP_ALIVE, false);
        transmit!(world, encoded)
    }

    fn send_close_frame_with_reason(&mut self, world: &mut W, reason: u8) -> TxResult {
        let encoded = world.encode_close(reason);
        transmit!(world, encoded)
    }

    fn send_join(&mut self, world: &mut W) -> TxResult {
        let encoded = world.encode(T_MID_JOIN, false);
        transmit!(world, encoded)
    }

    fn dial_endpoint(&mut self, world: &mut W) {
        world.dial();
        self.open = true;
    }

    fn take_link(&mut self, world: &mut W) {
        world.take();
        self.open = true;
    }

    fn give_up_dial(&mut self, world: &mut W) {
        world.abandon_dial();
        self.open = false;
    }

    fn release_link(&mut self, world: &mut W) {
        world.release();
        self.open = false;
    }

    fn let_go(&mut self, world: &mut W) {
        world.discard();
        self.open = false;
    }

    fn lose_link(&mut self, world: &mut W) {
        world.lose();
        self.open = false;
    }

    fn open_multicast_link(&mut self, world: &mut W) {
        world.open_group();
        self.open = true;
    }

    fn release_multicast_link(&mut self, world: &mut W) {
        world.release_group();
        self.open = false;
    }

    fn end_session(&mut self, world: &mut W) {
        world.end();
        self.open = false;
    }
}

impl TransportSeamAbstraction for TransportRowBody {
    fn abstract_state(&self) -> TransportSeamState {
        TransportSeamState { open: self.open }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use wz_codecs::wire_const::T_MID_CLOSE;

    use super::super::transport_generated::link_tx::{
        LinkTx, LinkTxCaller, LinkTxCalls, LinkTxWorld,
    };
    use super::super::transport_generated::transport_seam::{
        TransportSeamBytes2048, TransportSeamCaller, TransportSeamCalls, TransportSeamFault,
    };
    use super::*;

    /// The link below: sends the frame it is handed when it accepts, and counts what it is handed.
    struct Wire {
        sent: LinkTxBytes64,
        accepts: bool,
        handed: u32,
    }

    impl LinkTxWorld for Wire {
        type FrameBuffer = ();

        fn transmit(&mut self, bytes: &LinkTxBytes64) -> TxResult {
            self.handed += 1;
            if self.accepts {
                self.sent = bytes.clone();
                TxResult::Sent
            } else {
                TxResult::Dropped
            }
        }
    }

    struct PassThrough;

    impl LinkTx<Wire> for PassThrough {
        fn init(_world: &mut Wire) -> Result<Self, InitOutcome> {
            Ok(Self)
        }

        fn tx(&mut self, world: &mut Wire, frame: &LinkTxBytes64) -> TxResult {
            world.transmit(frame)
        }
    }

    fn no_clock() -> u64 {
        0
    }

    /// The world of a row: a codec that writes frames of `frame_len` bytes headed by the message
    /// id and its A flag, the link below, and the life calls in the order they were made.
    struct Stack {
        link: LinkTxCaller<PassThrough, Wire, fn() -> u64>,
        encoded: TransportSeamBytes2048,
        encoded_mid: u8,
        encoded_ack: bool,
        encoded_reason: u8,
        frame_len: usize,
        calls: Vec<&'static str>,
    }

    impl Stack {
        fn new(frame_len: usize, accepts: bool, sent: &[u8]) -> Self {
            let wire = Wire {
                sent: LinkTxBytes64::from_slice(sent).expect("a frame within the link's bound"),
                accepts,
                handed: 0,
            };
            Self {
                link: LinkTxCaller::new(PassThrough, wire, no_clock as fn() -> u64),
                encoded: TransportSeamBytes2048::new(),
                encoded_mid: 0,
                encoded_ack: false,
                encoded_reason: 0,
                frame_len,
                calls: Vec::new(),
            }
        }

        fn wire(&self) -> &Wire {
            self.link.world()
        }

        fn write(&mut self, header: u8, filler: u8) -> TransportSeamBytes2048 {
            let mut frame = TransportSeamBytes2048::new();
            for at in 0..self.frame_len {
                let byte = if at == 0 { header } else { filler };
                frame.push(byte).expect("a frame within the codec's bound");
            }
            self.encoded = frame.clone();
            frame
        }
    }

    impl TransportSeamWorld for Stack {
        fn encode(&mut self, mid: u8, ack: bool) -> TransportSeamBytes2048 {
            self.encoded_mid = mid;
            self.encoded_ack = ack;
            self.write(mid | if ack { 0x20 } else { 0 }, 0xA5)
        }

        fn encode_close(&mut self, reason: u8) -> TransportSeamBytes2048 {
            self.encoded_mid = T_MID_CLOSE;
            self.encoded_ack = false;
            self.encoded_reason = reason;
            self.write(T_MID_CLOSE, reason)
        }

        fn dial(&mut self) {
            self.calls.push("dial");
        }

        fn abandon_dial(&mut self) {
            self.calls.push("abandon_dial");
        }

        fn take(&mut self) {
            self.calls.push("take");
        }

        fn release(&mut self) {
            self.calls.push("release");
        }

        fn discard(&mut self) {
            self.calls.push("discard");
        }

        fn lose(&mut self) {
            self.calls.push("lose");
        }

        fn open_group(&mut self) {
            self.calls.push("open_group");
        }

        fn release_group(&mut self) {
            self.calls.push("release_group");
        }

        fn end(&mut self) {
            self.calls.push("end");
        }

        fn link(&mut self) -> &mut dyn LinkTxCalls {
            &mut self.link
        }
    }

    type SendOp = fn(&mut TransportRowBody, &mut Stack) -> TxResult;
    type LifeOp = fn(&mut TransportRowBody, &mut Stack);

    fn sends() -> [(&'static str, SendOp, u8, bool); 6] {
        [
            (
                "send_init_syn",
                TransportRowBody::send_init_syn,
                T_MID_INIT,
                false,
            ),
            (
                "send_open_syn",
                TransportRowBody::send_open_syn,
                T_MID_OPEN,
                false,
            ),
            (
                "send_init_ack_with_cookie",
                TransportRowBody::send_init_ack_with_cookie,
                T_MID_INIT,
                true,
            ),
            (
                "send_open_ack",
                TransportRowBody::send_open_ack,
                T_MID_OPEN,
                true,
            ),
            (
                "send_keep_alive",
                TransportRowBody::send_keep_alive,
                T_MID_KEEP_ALIVE,
                false,
            ),
            ("send_join", TransportRowBody::send_join, T_MID_JOIN, false),
        ]
    }

    fn open_row() -> TransportRowBody {
        TransportRowBody { open: true }
    }

    #[test]
    fn row_link_init_holds_no_link() {
        let mut stack = Stack::new(8, true, &[]);
        let row = <TransportRowBody as TransportSeam<Stack>>::init(&mut stack)
            .expect("init never refuses");
        assert_eq!(row.abstract_state(), TransportSeamState::initial());
        assert!(row.invariant());
        assert!(stack.calls.is_empty());
    }

    #[test]
    fn row_link_each_life_operation_asks_its_call_and_moves_open() {
        let lives: [(LifeOp, &str, bool); 9] = [
            (TransportRowBody::dial_endpoint, "dial", true),
            (TransportRowBody::take_link, "take", true),
            (TransportRowBody::give_up_dial, "abandon_dial", false),
            (TransportRowBody::release_link, "release", false),
            (TransportRowBody::let_go, "discard", false),
            (TransportRowBody::lose_link, "lose", false),
            (TransportRowBody::open_multicast_link, "open_group", true),
            (
                TransportRowBody::release_multicast_link,
                "release_group",
                false,
            ),
            (TransportRowBody::end_session, "end", false),
        ];
        for (operation, call, opens) in lives {
            let mut stack = Stack::new(8, true, &[]);
            let mut row = TransportRowBody { open: !opens };
            operation(&mut row, &mut stack);
            assert_eq!(stack.calls, [call], "the world call of {call}");
            assert_eq!(row.abstract_state().open, opens, "open after {call}");
            assert_eq!(stack.wire().handed, 0, "{call} sends no frame");
        }
    }

    #[test]
    fn row_link_each_send_hands_the_link_the_frame_of_its_kind() {
        for (name, send, mid, ack) in sends() {
            let mut stack = Stack::new(8, true, &[]);
            let mut row = open_row();
            assert_eq!(send(&mut row, &mut stack), TxResult::Sent, "{name}");
            assert_eq!(stack.encoded_mid, mid, "{name}");
            assert_eq!(stack.encoded_ack, ack, "{name}");
            assert_eq!(stack.wire().handed, 1, "{name}");
            assert_eq!(
                stack.wire().sent.as_slice(),
                stack.encoded.as_slice(),
                "{name}"
            );
            assert!(row.abstract_state().open, "{name} keeps the link");
        }
    }

    #[test]
    fn row_link_close_carries_the_reason_it_is_given() {
        let mut stack = Stack::new(4, true, &[]);
        let mut row = open_row();
        assert_eq!(
            row.send_close_frame_with_reason(&mut stack, 5),
            TxResult::Sent
        );
        assert_eq!(stack.encoded_mid, T_MID_CLOSE);
        assert!(!stack.encoded_ack);
        assert_eq!(stack.encoded_reason, 5);
        assert_eq!(stack.wire().sent.as_slice(), [T_MID_CLOSE, 5, 5, 5]);
    }

    #[test]
    fn row_link_a_frame_the_link_drops_is_answered_dropped() {
        let before = [9_u8, 9];
        for (name, send, _, _) in sends() {
            let mut stack = Stack::new(8, false, &before);
            let mut row = open_row();
            assert_eq!(send(&mut row, &mut stack), TxResult::Dropped, "{name}");
            assert_eq!(stack.wire().handed, 1, "{name} hands the link its frame");
            assert_eq!(
                stack.wire().sent.as_slice(),
                before,
                "{name} leaves sent as it was"
            );
        }
        let mut stack = Stack::new(8, false, &before);
        let mut row = open_row();
        assert_eq!(
            row.send_close_frame_with_reason(&mut stack, 0),
            TxResult::Dropped
        );
        assert_eq!(stack.wire().sent.as_slice(), before);
    }

    #[test]
    fn row_link_a_frame_past_the_link_bound_never_reaches_the_link() {
        let before = [7_u8];
        let past = LinkTxBytes64::CAPACITY + 1;
        for (name, send, _, _) in sends() {
            let mut stack = Stack::new(past, true, &before);
            let mut row = open_row();
            assert_eq!(send(&mut row, &mut stack), TxResult::Dropped, "{name}");
            assert_eq!(stack.wire().handed, 0, "{name} hands the link nothing");
            assert_eq!(stack.wire().sent.as_slice(), before, "{name}");
        }
    }

    #[test]
    fn row_link_a_frame_at_the_link_bound_is_sent() {
        let mut stack = Stack::new(LinkTxBytes64::CAPACITY, true, &[]);
        let mut row = open_row();
        assert_eq!(row.send_keep_alive(&mut stack), TxResult::Sent);
        assert_eq!(stack.wire().sent.as_slice().len(), LinkTxBytes64::CAPACITY);
        assert_eq!(stack.wire().sent.as_slice(), stack.encoded.as_slice());
    }

    #[test]
    fn row_link_checked_caller_refuses_a_close_reason_past_seven() {
        let mut stack = Stack::new(4, true, &[]);
        let row = <TransportRowBody as TransportSeam<Stack>>::init(&mut stack)
            .expect("init never refuses");
        let mut caller = TransportSeamCaller::new(row, stack, no_clock);
        assert!(matches!(
            caller.send_close_frame_with_reason(8),
            Err(TransportSeamFault::Contract { .. })
        ));
        assert_eq!(caller.world().encoded_mid, 0, "the body never ran");
        assert_eq!(caller.send_close_frame_with_reason(7), Ok(TxResult::Sent));
        assert_eq!(caller.world().encoded_reason, 7);
    }
}
