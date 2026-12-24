// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a genuine zenohd writes when its reader stops inside a fragment chain, and what the census
//! says of it, read from two recorded wires.
//!
//! `captures/upstream/zenoh-1-10-2-chain-abandoned.pcap` and `…-chain-waited-out.pcap` are one
//! topology, one router configuration and one publisher. They differ in how long the relay in front
//! of the router stopped reading: longer than the router's own budget for a droppable chain
//! (`max_wait_before_drop_fragments`, 50 ms), and shorter. Which side of the budget a hold falls on
//! is the host's clock's to say, so it was settled when they were recorded
//! (`crates/wz-integration-tests/examples/record_stalled_chains.rs`), and nothing here runs a
//! router or waits.
//!
//! ## The marker upstream means to write and does not
//!
//! A chain given up is meant to end in a stop fragment with the ext `0x3 Drop`. Upstream has one
//! place that sets it, and there the buffer it encodes from has just been emptied
//! (`io/zenoh-transport/src/common/pipeline.rs` @ `self.fragbuf.clear();`):
//!
//! ```text
//!   self.fragbuf.clear();
//!   fragment.ext_drop = Some(fragment::ext::Drop::new());
//!   let _ = batch.encode((&mut self.fragbuf.reader(), &mut fragment));
//!   self.s_out.move_batch(batch);
//! ```
//!
//! A reader with nothing in it has nothing to siphon
//! (`commons/zenoh-buffers/src/zbuf.rs` @ `NonZeroUsize::new(read).ok_or(DidntSiphon)`), so the
//! encode takes back the header it wrote, its error is dropped, and an EMPTY batch goes out where
//! the marker should be. So a chain a zenohd gives up reads on the wire as an empty batch and a
//! chain left open, which its next chain start restarts over. A recording of a later zenohd that
//! holds the marker makes the first test below red, and is then the genuine witness
//! `aborted_sender_dropped` has none of today.
//!
//! The wire is read twice: by the census, and by a walk of the ext chain that is not the census's
//! (`wz_integration_tests::fragment_ext`), so the census does not vouch for itself.

use wz_capture::Dissection;
use wz_codecs::wire_const::T_MID_FRAGMENT;
use wz_integration_tests::fragment_ext::{
    chain_started_after_empty_batch, drop_reader_alive_on, ext_marked_batches, EXT_ID_DROP,
    EXT_ID_FIRST,
};
use wz_integration_tests::wire_tap::Side;

/// The port the captures write the router at.
const ROUTER_PORT: u16 = 7447;

/// One recorded wire.
struct Wire {
    /// What each side wrote, in order: each a batch behind its two length bytes.
    segments: Vec<(Side, Vec<u8>)>,
    /// The census document of it.
    census: String,
}

impl Wire {
    fn read(path: &'static str) -> Self {
        /// Ethernet, IPv4 and TCP, each without options, as the recorder writes them.
        const HEADERS: usize = 14 + 20 + 20;
        let bytes = std::fs::read(wz_codegen_build::data(path)).expect("the capture is read");
        let file = wz_capture::pcap::parse(&bytes).expect("the capture reads as a pcap");
        let segments = file
            .packets
            .iter()
            .map(|packet| {
                let from = u16::from_be_bytes([packet.data[34], packet.data[35]]);
                let side = if from == ROUTER_PORT {
                    Side::FromListener
                } else {
                    Side::FromDialer
                };
                (side, packet.data[HEADERS..].to_vec())
            })
            .collect();
        let dissection = Dissection::from_pcap(&bytes).expect("the capture dissects");
        Wire {
            segments,
            census: wz_capture::census_json::census_json(&dissection),
        }
    }

    /// The zero-length batches the router wrote.
    fn empty_batches(&self) -> usize {
        self.segments
            .iter()
            .filter(|(side, segment)| *side == Side::FromListener && segment[..] == [0, 0])
            .count()
    }

    /// The batches the router wrote that carry the fragment ext `id`.
    fn marked(&self, id: u8) -> usize {
        ext_marked_batches(&self.segments, T_MID_FRAGMENT, id)
    }

    /// Holds the census's fragment chains to `want`, the plane whole.
    #[track_caller]
    fn chains_are(&self, want: &str) {
        let at = self
            .census
            .find("\"fragment_chains\":")
            .expect("the census has a plane of fragment chains");
        let plane = &self.census[at..];
        let plane = &plane[..=plane.find('}').expect("the plane is an object")];
        assert_eq!(plane, format!("\"fragment_chains\":{{{want}}}"));
    }
}

/// The router stopped for longer than its budget gives its chain up: it writes one empty batch, no
/// `0x3 Drop`, and starts its next chain over the open one. The census says that and no more: a
/// chain superseded, none dropped by its sender and none out of order, as a lossy link would leave
/// them. Turned red by a reader that counts the restart as another ending, or that ends the
/// direction at the empty batch and never sees the restart.
#[test]
fn a_chain_the_router_gave_up_reads_as_one_empty_batch_and_a_restart() {
    let wire = Wire::read("captures/upstream/zenoh-1-10-2-chain-abandoned.pcap");
    assert_eq!(wire.empty_batches(), 1, "the sign of the abandon");
    assert_eq!(wire.marked(EXT_ID_FIRST), 2, "the chain and the one after");
    assert!(chain_started_after_empty_batch(
        &wire.segments,
        T_MID_FRAGMENT
    ));
    assert_eq!(wire.marked(EXT_ID_DROP), 0, "the marker never left");
    // Without this the zero above could be the walk's: the router's own chain start, its ext
    // re-labelled `0x3`, is found by the same walk.
    assert_eq!(
        drop_reader_alive_on(&wire.segments, T_MID_FRAGMENT),
        Some(true)
    );
    wire.chains_are(
        "\"begun\":2,\"continued\":14,\"completed\":0,\"aborted_out_of_order\":0,\
         \"aborted_capacity_overflow\":0,\"aborted_sender_dropped\":0,\"aborted_superseded\":1,\
         \"aborted_unresolvable\":0,\"refused_peer_quota\":0,\"refused_pool_exhausted\":0,\
         \"refused_missing_start_marker\":0",
    );
}

/// The control: the same stop, shorter than the budget. The router waits it out and finishes the
/// chain, so what the wire above shows is the router's deadline and not the back-pressure, the
/// buffers or the relay, which the two wires share.
#[test]
fn a_chain_the_router_waited_out_is_completed() {
    let wire = Wire::read("captures/upstream/zenoh-1-10-2-chain-waited-out.pcap");
    assert_eq!(wire.empty_batches(), 0);
    assert_eq!(wire.marked(EXT_ID_FIRST), 1);
    assert_eq!(wire.marked(EXT_ID_DROP), 0);
    wire.chains_are(
        "\"begun\":1,\"continued\":27,\"completed\":1,\"aborted_out_of_order\":0,\
         \"aborted_capacity_overflow\":0,\"aborted_sender_dropped\":0,\"aborted_superseded\":0,\
         \"aborted_unresolvable\":0,\"refused_peer_quota\":0,\"refused_pool_exhausted\":0,\
         \"refused_missing_start_marker\":0",
    );
}
