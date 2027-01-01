// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The turns the faces of a listener take at the receive buffers they share, where the pool holds
//! fewer than the faces. The listener is read on the test's thread in the simulated world
//! (`tests::sim`), so these run in a build of one thread too.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, host, world_listener_under, HandedSession, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::EngineHold;

/// What each pass of the reads of a listener with three client faces hands out, in the order it hands
/// it: the client of each run of puts, a run a step of the client's face. The listener shares
/// `pool` receive buffers among its faces where the build lends its links their buffers
/// (`LINKS_SHARE_POOLS`). Each client writes [`TURN_PUTS`] puts before the listener reads, more
/// than one step of its face takes, so every face holds input until its last put is read; the
/// listener is read on the test's thread. Each client's puts are checked handed once, in order.
/// `backlog` says what each put weighs and what handing one costs.
pub(super) fn passes_of_three_faces(seed: u64, pool: usize, backlog: Backlog) -> Vec<Vec<u8>> {
    const CLIENTS: u8 = 3;
    let sim = Sim::new(seed);
    let tune = |config: &mut super::Stated| {
        config.max_faces = usize::from(CLIENTS);
        if let Some(batch) = backlog.batch {
            config.batch_size = batch;
        }
        config.limits = super::entity_tables::lowered(|limits| limits.select_rx_pool_buffers(pool));
    };
    let (listener, endpoint) =
        world_listener_under(&sim, SESSION_HOST, tune, crate::engine::resolve_policy);
    // Each put with the pass that handed it, which a read of what is there makes several of.
    type Handed = Vec<(usize, Vec<u8>)>;
    let heard: Arc<wz_host_sync::Mutex<Handed>> = Arc::default();
    let (into, hears) = (heard.clone(), EngineHold::downgrade(&listener));
    let clock = sim.clock();
    listener
        .declare_entity_on_wire(
            "demo/f/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let listener = hears.upgrade().expect("the listener stands");
                    let pass = listener.takes.passes_ended.load(Ordering::SeqCst);
                    into.lock().push((pass, sample.payload.to_vec()));
                    clock.advance_ms(backlog.cost_ms);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    // The listener is the world's to turn while the clients' opens wait on its answers.
    let turned = sim.beside(&listener);
    let clients: Vec<HandedSession> = (0..CLIENTS)
        .map(|at| {
            let asks = |asks| crate::OpenAsks {
                zid: config_zid(0xc1 + at),
                ..asks
            };
            let config = client_config().asking(asks).dial(vec![endpoint.clone()]);
            sim.open_handed(host(3 + at), config)
        })
        .collect();
    sim.turns_until("the listener to take the clients", || {
        listener.faces_up() == usize::from(CLIENTS)
    });
    sim.turns_to_rest();
    drop(turned);
    for seq in 0..TURN_PUTS {
        for (at, client) in (0u8..).zip(&clients) {
            let mut payload = vec![b'.'; backlog.payload];
            payload[0] = at;
            payload[1] = seq;
            client
                .publish_on_wire_all(
                    "demo/f/x",
                    &WireKey::literal(),
                    &payload,
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put the link carries");
        }
    }
    let all = usize::from(TURN_PUTS) * usize::from(CLIENTS);
    let mut reads = 0;
    while heard.lock().len() < all {
        let so_far = heard.lock().len();
        assert!(
            reads < all,
            "every put within as many reads as puts (pool {pool}, seed {seed:#x}): {so_far}"
        );
        let _ = SessionDrive::read(&*listener, false);
        reads += 1;
    }
    let heard = heard.lock();
    // From the first pass that handed a put to the last, one that handed none among them.
    let (first, last) = (heard[0].0, heard[all - 1].0);
    let passes: Vec<Vec<u8>> = (first..=last)
        .map(|pass| {
            let of_it = heard.iter().filter(|(at, _)| *at == pass);
            let mut runs: Vec<u8> = of_it.map(|(_, payload)| payload[0]).collect();
            runs.dedup();
            runs
        })
        .collect();
    let heard: Vec<&Vec<u8>> = heard.iter().map(|(_, payload)| payload).collect();
    for at in 0..CLIENTS {
        let seqs: Vec<u8> = heard
            .iter()
            .filter(|payload| payload[0] == at)
            .map(|payload| payload[1])
            .collect();
        assert_eq!(
            seqs,
            (0..TURN_PUTS).collect::<Vec<u8>>(),
            "client {at}'s puts each handed once, in order (pool {pool}, seed {seed:#x})"
        );
    }
    passes
}

/// The puts each client of [`passes_of_three_faces`] writes.
const TURN_PUTS: u8 = 48;

/// What the clients of [`passes_of_three_faces`] write, and what its listener's callback takes.
#[derive(Clone, Copy)]
pub(super) struct Backlog {
    /// The bytes of each put: the client and the put's place in its order lead them.
    pub(super) payload: usize,
    /// The batch the listener advertises; the default's where none is stated.
    pub(super) batch: Option<u16>,
    /// How far the session's clock goes on in each callback.
    pub(super) cost_ms: u64,
}

/// The passes, of those [`passes_of_three_faces`] recorded, in which client `at` still had puts
/// waiting when the pass began and was handed none.
pub(super) fn passed_over(passes: &[Vec<u8>], at: u8) -> Vec<usize> {
    let last = passes
        .iter()
        .rposition(|runs| runs.contains(&at))
        .unwrap_or_default();
    (0..last)
        .filter(|&pass| !passes[pass].contains(&at))
        .collect()
}

/// A face that finds the pool dry is read once a face that holds a buffer has handed what it holds,
/// however long their peers go on sending: a face gives its buffer back spent, and the face that
/// waits takes it, where the one that gave it back would take it again in the same walk and keep
/// the waiting peer's sends out for as long as its own peer sends. Each backlog is several buffers
/// long, and a buffer of [`BATCH`] holds fewer puts than a run takes, so each buffer is read to its
/// end. With a callback that takes time a walk hands one put, and with one that takes none a walk
/// runs on. The wait is judged in passes, each of which hands a put at least of every face that
/// holds a buffer. CONTROL: with a buffer for each face none waits. Turned red by a link that reads
/// on into the buffer it just gave back while another waits for one
/// (`StreamFlow::unit_after_read`). Run under each seed of `SEEDS`.
#[test]
fn a_face_that_waits_for_a_buffer_is_read_once_one_is_spent() {
    const BATCH: u16 = 512;
    const PAYLOAD: usize = 64;
    // The puts a buffer can hold, and the one its end cuts, which is read to its own end.
    const SPENT_IN: usize = crate::arena::LINK_RX_BATCHES * BATCH as usize / PAYLOAD + 1;
    const _: () = assert!(3 * SPENT_IN <= TURN_PUTS as usize, "a backlog of buffers");
    /// The most passes in a row a face that still had puts waiting was handed none in.
    fn longest_wait(passes: &[Vec<u8>], at: u8) -> usize {
        let over = passed_over(passes, at);
        over.chunk_by(|one, next| next - one == 1)
            .map(<[usize]>::len)
            .max()
            .unwrap_or(0)
    }
    each_seed(|seed| {
        for cost_ms in [1, 0] {
            let backlog = Backlog {
                payload: PAYLOAD,
                batch: Some(BATCH),
                cost_ms,
            };
            let own = passes_of_three_faces(seed, 3, backlog);
            let pooled = passes_of_three_faces(seed, 2, backlog);
            for at in 0..3 {
                assert_eq!(
                    longest_wait(&own, at),
                    0,
                    "CONTROL: client {at} waits with a buffer for each face: {own:?} \
                     (a callback of {cost_ms} ms, seed {seed:#x})"
                );
                let waited = longest_wait(&pooled, at);
                assert!(
                    waited <= SPENT_IN,
                    "client {at} waited {waited} passes in a row for a buffer spent in {SPENT_IN}: \
                     {pooled:?} (a callback of {cost_ms} ms, seed {seed:#x})"
                );
            }
        }
    });
}
