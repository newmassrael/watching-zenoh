// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a value past a session's batch leaves its session as, and that it arrives whole.
//!
//! The peer is this library, which would rejoin what it would not have been sent by any other: so
//! what the dialler wrote is read on its way, as a device at the far end reads it. zenoh and
//! zenoh-pico read a batch and the two bytes of its length into one buffer of the batch's size, so
//! a batch is held to its size with its length.

use super::pair::{met, on_key, payload_in, undeclare_subscriber, Sender, Via};
use super::*;
use std::ffi::c_void;
use std::sync::Arc;

use crate::abi::{
    z_loaned_sample_t, z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t,
};
use crate::sim_world::{Node, World};

const KEY: &str = "wz/fragmentation";

/// The batch both ends state, that of a device that negotiates one.
const BATCH: usize = 1450;

/// The length a stream link writes before each batch.
const LENGTH: usize = 2;

/// The sequence numbers of a session of this library's default resolution, zenoh's 32 bits, wrap
/// here.
const SEQUENCE: u64 = 1 << 28;

/// The payloads a subscriber was handed, in order.
type Arrived = std::sync::Mutex<Vec<Vec<u8>>>;

unsafe extern "C" fn arrives(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is a leaked `Arrived` of the test's; the sample is the door's.
    unsafe {
        (*context.cast::<Arrived>())
            .lock()
            .unwrap()
            .push(payload_in(sample))
    };
}

/// `len` bytes that a chain cut short, or joined out of order, is not.
fn value_of(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// A client and the peer it dialled, whose subscriber of [`KEY`] `arrived` lists; what the client
/// writes from here on is read on its way.
struct Pair {
    world: Arc<World>,
    peer: Node,
    client: Node,
    subscriber: z_owned_subscriber_t,
    arrived: &'static Arrived,
}

impl Pair {
    fn new() -> Self {
        let stated = [
            ("transport/link/tx/batch_size", BATCH.to_string()),
            // A put this long would leave a build with shared memory as the descriptor of a chunk.
            ("transport/shared_memory/enabled", "false".to_owned()),
        ];
        let (world, peer, client) = met(&stated, &stated);
        let arrived: &'static Arrived = Box::leak(Box::default());
        let subscriber = on_key(KEY, |ke| {
            // SAFETY: the closure and the subscriber are locals handed on; the context is 'static.
            unsafe {
                let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
                crate::sub::z_closure_sample(
                    &mut closure,
                    Some(arrives),
                    None,
                    (arrived as *const Arrived).cast_mut().cast(),
                );
                let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
                assert_eq!(
                    crate::sub::z_declare_subscriber(
                        z_session_loan(&*peer),
                        &mut subscriber,
                        ke,
                        (&mut closure as *mut z_owned_closure_sample_t)
                            .cast::<z_moved_closure_sample_t>(),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
                subscriber
            }
        });
        world.turns_to_rest();
        world.carries_all();
        // The client's handshake and declarations are behind it: what it writes from here on is
        // its puts.
        world.tap(&client);
        Self {
            world,
            peer,
            client,
            subscriber,
            arrived,
        }
    }

    /// Put `len` bytes, which must arrive whole and once, and the batches they left in.
    fn puts(&self, len: usize) -> Vec<Batch> {
        let value = value_of(len);
        Sender::new(&self.client, Via::SessionPut, KEY).send(&value);
        self.world.turns_to_rest();
        let arrived = std::mem::take(&mut *self.arrived.lock().unwrap());
        assert!(
            arrived == [value],
            "{len} bytes arrived as {:?}",
            arrived.iter().map(Vec::len).collect::<Vec<_>>()
        );
        batches(&self.world.tapped())
    }

    fn end(self) {
        undeclare_subscriber(self.subscriber);
        self.world.end([self.client, self.peer]);
    }
}

/// A transport batch as it was written: its length, and the sequence number of a reliable frame or
/// fragment.
#[derive(Debug)]
struct Batch {
    len: usize,
    reliable: Option<u64>,
}

/// The batches of `stream`, each written after its length.
fn batches(mut stream: &[u8]) -> Vec<Batch> {
    let mut batches = Vec::new();
    while let Some((length, rest)) = stream.split_first_chunk::<LENGTH>() {
        let (batch, rest) = rest.split_at(usize::from(u16::from_le_bytes(*length)));
        stream = rest;
        batches.push(Batch {
            len: batch.len(),
            reliable: reliable_sequence_number(batch),
        });
    }
    batches
}

/// The sequence number of a Frame (`0x05`) or Fragment (`0x06`) whose R flag (`0x20`) is set: the
/// variable-length integer after its header.
fn reliable_sequence_number(batch: &[u8]) -> Option<u64> {
    let (header, body) = batch.split_first()?;
    if !matches!(header & 0x1f, 0x05 | 0x06) || header & 0x20 == 0 {
        return None;
    }
    let bytes = body.iter().position(|byte| byte & 0x80 == 0)? + 1;
    Some(
        body.iter()
            .take(bytes)
            .rev()
            .fold(0, |number, byte| number << 7 | u64::from(byte & 0x7f)),
    )
}

/// A value whose frame is past the batch leaves in more batches than one, each within the batch
/// with its length, and arrives whole; the values about the batch hold the largest frame that
/// leaves whole and the smallest that does not. Turned red by a frame that leaves whole past the
/// batch, a batch sized without its length, or a chain rejoined short.
#[test]
fn a_value_past_the_batch_leaves_in_batches_within_it_and_arrives_whole() {
    let pair = Pair::new();
    let mut longest = 0;
    for len in (BATCH - 64..=BATCH).chain([3027, 4123, 20_000]) {
        let batches = pair.puts(len);
        assert!(
            batches.len() >= len.div_ceil(BATCH),
            "{len} bytes left as {batches:?}"
        );
        longest = batches
            .iter()
            .map(|batch| batch.len + LENGTH)
            .fold(longest, usize::max);
    }
    assert_eq!(longest, BATCH, "the longest batch written, with its length");
    pair.end();
}

/// A chain of any length arrives whole and takes one sequence number each batch, with none left
/// out: a receiver closes the session at a hole, and none of its own bounds is reached by a chain
/// past the mebibyte a slot of the reassembly once held. Turned red by a bound on the message a
/// session sends or rejoins, and by a number taken for a batch that is not written.
#[test]
fn a_chain_past_a_mebibyte_arrives_whole_and_leaves_no_hole_in_the_sequence() {
    let pair = Pair::new();
    let mut numbers = Vec::new();
    for len in [4, 1_044_480, 1_049_600, 4_000_000, 5] {
        let batches = pair.puts(len);
        assert!(!batches.is_empty(), "CONTROL: {len} bytes were read");
        numbers.extend(batches.into_iter().filter_map(|batch| batch.reliable));
    }
    let hole = numbers
        .windows(2)
        .find(|pair| pair[1] != (pair[0] + 1) % SEQUENCE);
    assert_eq!(hole, None, "of {} numbers", numbers.len());
    pair.end();
}
