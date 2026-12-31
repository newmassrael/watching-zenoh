// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Shared memory between sessions of this library that meet in the simulated world
//! (`crate::sim_world`): what a put of a chunk, and a put the session makes a chunk of, is handed as
//! to the other session's subscriber, by the descriptor of the chunk or by its bytes. The chunks are
//! the process's; the links that carry their descriptors are the world's.

use super::pair::{
    across, lent_as, listens, on_key, undeclare_subscriber, Sender, BOTH_PATHS, LISTENERS,
};
use super::*;
use std::sync::Mutex;

use crate::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_ring_handler_sample_t,
    z_moved_sample_t, z_owned_bytes_t, z_owned_closure_sample_t, z_owned_ring_handler_sample_t,
    z_owned_sample_t, z_owned_subscriber_t,
};
use crate::result::Z_EUNAVAILABLE;
use crate::shm::*;
use crate::sim_world::World;

const ON: &str = "wz/coop/shm";

/// The length of a chunk put as one, far under the length the session itself makes a chunk of.
const CHUNK: usize = 32;

/// Past the default `transport_optimization/message_size_threshold` (3072).
const LARGE: usize = 4096;

/// What a subscriber was handed, in order: how long each payload was, and whether it was a chunk of
/// shared memory (`z_bytes_as_loaned_shm`).
type Handed = Mutex<Vec<(usize, bool)>>;

unsafe extern "C" fn note(sample: *const z_loaned_sample_t, context: *mut std::ffi::c_void) {
    // SAFETY: the context is a leaked `Handed` of the test's; the sample is the door's, live for
    // the call.
    unsafe {
        let payload = crate::sample::z_sample_payload(sample);
        let mut chunk: *const z_loaned_shm_t = std::ptr::null();
        let is_chunk = z_bytes_as_loaned_shm(payload, &mut chunk) == Z_OK;
        (*context.cast::<Handed>())
            .lock()
            .unwrap()
            .push((crate::bytes::z_bytes_len(payload), is_chunk));
    }
}

/// How the payload of each sample was lent to its callback ([`lent_as`]), in order.
type Lent = Mutex<Vec<(bool, bool)>>;

unsafe extern "C" fn note_lent(sample: *const z_loaned_sample_t, context: *mut std::ffi::c_void) {
    // SAFETY: the context is a leaked `Lent` of the test's; the sample is the door's, live for the
    // call and lent to it.
    unsafe {
        let lent = lent_as(crate::sample::z_sample_payload_mut(sample.cast_mut()));
        (*context.cast::<Lent>()).lock().unwrap().push(lent);
    }
}

/// A subscriber of [`ON`] on `session`, and what it is handed.
fn noting(session: &z_owned_session_t) -> (z_owned_subscriber_t, &'static Handed) {
    let handed: &'static Handed = Box::leak(Box::default());
    // SAFETY: the closure is a local the call overwrites, and its context is 'static.
    let closure = unsafe {
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        crate::sub::z_closure_sample(
            &mut closure,
            Some(note),
            None,
            (handed as *const Handed).cast_mut().cast(),
        );
        closure
    };
    (subscribed(session, closure), handed)
}

/// A subscriber of [`ON`] on `session` that calls `closure`.
fn subscribed(
    session: &z_owned_session_t,
    mut closure: z_owned_closure_sample_t,
) -> z_owned_subscriber_t {
    on_key(ON, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the session and the key
        // stand for the call.
        unsafe {
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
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
    })
}

/// A payload that is a chunk of [`CHUNK`] bytes of `provider`'s.
///
/// # Safety
/// `provider` is a live provider's loan.
unsafe fn chunk_of(provider: *const z_loaned_shm_provider_t) -> z_owned_bytes_t {
    // SAFETY: the allocation and the payload are locals the calls overwrite; the chunk is written
    // within its length and moved into the payload.
    unsafe {
        let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
        z_shm_provider_alloc(&mut alloc, provider, CHUNK);
        assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
        std::ptr::write_bytes(
            z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
            b'c',
            CHUNK,
        );
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_from_shm_mut(
                &mut payload,
                (&mut alloc.buf as *mut z_owned_shm_mut_t).cast::<z_moved_shm_mut_t>(),
            ),
            Z_OK
        );
        payload
    }
}

/// `run` with a provider of the program's own.
fn with_a_provider(run: impl FnOnce(*const z_loaned_shm_provider_t)) {
    // SAFETY: the provider is a local the call overwrites, lent to `run` and dropped once.
    unsafe {
        let mut provider = z_owned_shm_provider_t::null_value();
        assert_eq!(z_shm_provider_default_new(&mut provider, 1 << 16), Z_OK);
        run(z_shm_provider_loan(&provider));
        z_shm_provider_drop(
            (&mut provider as *mut z_owned_shm_provider_t).cast::<z_moved_shm_provider_t>(),
        );
    }
}

/// A chunk put by one of two sessions that meet is handed to the other's subscriber as the chunk,
/// whichever way it was put; bytes put the same way are handed as bytes, the CONTROL. Turned red by
/// a way of putting that sends a chunk as its bytes, or a session that says of its peer it cannot
/// read one.
#[test]
fn a_chunk_crosses_two_sessions_as_a_chunk() {
    across(|world, putting, hearing| {
        let (subscriber, handed) = noting(hearing);
        with_a_provider(|provider| {
            for via in BOTH_PATHS {
                let sender = Sender::new(putting, via, ON);
                world.turns_to_rest();
                sender.put(CHUNK);
                // SAFETY: the provider's loan, live for the call.
                sender.hand(unsafe { chunk_of(provider) });
                world.turns_to_rest();
                assert_eq!(
                    std::mem::take(&mut *handed.lock().unwrap()),
                    [(CHUNK, false), (CHUNK, true)],
                    "{via:?}"
                );
                sender.end();
            }
        });
        undeclare_subscriber(subscriber);
    });
}

/// One chunk handed to two subscribers of one session is lent to be written to the last alone, which
/// holds it alone by then, however it was put. Turned red by a payload lent to be written while
/// another of the session is still to read it, whose bytes the last would then find changed, or by a
/// session whose own bytes keep the chunk past its last call (`Payload::received`).
#[test]
fn a_chunk_two_subscribers_are_handed_is_written_by_the_last_alone() {
    across(|world, putting, hearing| {
        let lent: &'static Lent = Box::leak(Box::default());
        let subscribers = [(); 2].map(|()| {
            // SAFETY: the closure is a local the call overwrites, and its context is 'static.
            let closure = unsafe {
                let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
                crate::sub::z_closure_sample(
                    &mut closure,
                    Some(note_lent),
                    None,
                    (lent as *const Lent).cast_mut().cast(),
                );
                closure
            };
            subscribed(hearing, closure)
        });
        with_a_provider(|provider| {
            for via in BOTH_PATHS {
                let sender = Sender::new(putting, via, ON);
                world.turns_to_rest();
                // SAFETY: the provider's loan, live for the call.
                sender.hand(unsafe { chunk_of(provider) });
                world.turns_to_rest();
                assert_eq!(
                    std::mem::take(&mut *lent.lock().unwrap()),
                    [(true, false), (true, true)],
                    "{via:?}"
                );
                sender.end();
            }
        });
        for subscriber in subscribers {
            undeclare_subscriber(subscriber);
        }
    });
}

/// A sample a channel took out of its callback holds its chunk alone, as one moved out of the call
/// does: it may be written once received. Turned red by a channel that copies what it was handed, whose
/// copy the callback's own payload would share, or by a payload that is the chunk's bytes.
#[test]
fn a_sample_a_channel_took_holds_its_chunk_alone() {
    across(|world, putting, hearing| {
        // SAFETY: the two halves of the channel are locals the call overwrites.
        let (closure, mut handler) = unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            let mut handler: z_owned_ring_handler_sample_t = std::mem::zeroed();
            crate::handlers::z_ring_channel_sample_new(&mut closure, &mut handler, 4);
            (closure, handler)
        };
        let subscriber = subscribed(hearing, closure);
        let sender = Sender::new(putting, BOTH_PATHS[0], ON);
        world.turns_to_rest();
        with_a_provider(|provider| {
            // SAFETY: the provider's loan, live for the call.
            sender.hand(unsafe { chunk_of(provider) });
            world.turns_to_rest();
            // SAFETY: the handler is live; the sample is a local the call overwrites, dropped once.
            unsafe {
                let mut sample: z_owned_sample_t = std::mem::zeroed();
                assert_eq!(
                    crate::handlers::z_ring_handler_sample_try_recv(
                        crate::handlers::z_ring_handler_sample_loan(&handler),
                        &mut sample,
                    ),
                    Z_OK
                );
                let payload = crate::sample::z_sample_payload_mut(
                    crate::sample::z_sample_loan_mut(&mut sample),
                );
                assert_eq!(lent_as(payload), (true, true));
                crate::sample::z_sample_drop(
                    (&mut sample as *mut z_owned_sample_t).cast::<z_moved_sample_t>(),
                );
            }
        });
        sender.end();
        undeclare_subscriber(subscriber);
        // SAFETY: the handler is moved in once.
        unsafe {
            crate::handlers::z_ring_handler_sample_drop(
                (&mut handler as *mut z_owned_ring_handler_sample_t)
                    .cast::<z_moved_ring_handler_sample_t>(),
            );
        }
    });
}

/// An advanced publisher gated on each link by its cache (`link-history-gate`), its samples put as
/// bytes and as chunks: an advanced publisher has a door of the session for each.
#[cfg(all(
    feature = "advanced",
    feature = "link-history-gate",
    feature = "query",
    feature = "queryable",
    feature = "time-base"
))]
mod link_gate {
    use super::*;
    use crate::advanced::*;

    /// The wait of the gated publisher: longer than anything here takes, and the world's time
    /// stands still but where the test moves it.
    const GATE_MS: u32 = 2_000;

    /// What three peers of a gated advanced publisher are handed of its three puts, each a chunk of
    /// shared memory where `chunk` says so and bytes where not: how many samples each peer was
    /// handed after each put, the one that stood at the declaration first, and whether every sample
    /// was handed as it was put. The second peer asks the history between the first two puts, and
    /// the wait passes before the third.
    fn handed_through_a_gate(chunk: bool) -> ([[usize; 3]; 3], bool) {
        let world = World::new();
        let writer = listens(&world, None);
        let joins = |what| {
            world.opened(
                &[
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
                ],
                what,
            )
        };
        let before = joins("a client opens before the gate");
        world.turns_to_rest();
        let mut publisher = on_key(ON, |ke| {
            // SAFETY: the options, the extension and the publisher are locals; the session and the
            // key stand for the call.
            unsafe {
                let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
                ze_advanced_publisher_options_default(&mut options);
                options.cache.is_enabled = true;
                options.cache.max_samples = 4;
                options.sample_miss_detection.is_enabled = true;
                let ext = wz_capi_c_advanced_publisher_options_t {
                    struct_size: std::mem::size_of::<wz_capi_c_advanced_publisher_options_t>(),
                    link_history_ms: GATE_MS,
                    reserved: [0; 4],
                };
                let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
                assert_eq!(
                    wz_capi_c_declare_advanced_publisher(
                        z_session_loan(&*writer),
                        &mut publisher,
                        ke,
                        &mut options,
                        &ext,
                    ),
                    Z_OK
                );
                publisher
            }
        });
        let asking = joins("a client opens after the gate");
        let waiting = joins("another client opens after the gate");
        let (subscribers, handed): (Vec<_>, Vec<_>) = [&before, &asking, &waiting]
            .into_iter()
            .map(|node| noting(node))
            .unzip();
        world.turns_to_rest();
        assert_eq!(world.streams(), (3, 3), "CONTROL: three links are up");
        let counts = || {
            world.turns_to_rest();
            std::array::from_fn(|at| handed[at].lock().unwrap().len())
        };

        let mut seen = [[0; 3]; 3];
        let mut as_put = false;
        with_a_provider(|provider| {
            let put = || {
                let mut payload = if chunk {
                    // SAFETY: the provider's loan, live for the call.
                    unsafe { chunk_of(provider) }
                } else {
                    payload_of(CHUNK)
                };
                // SAFETY: the publisher is live; the payload is a local moved in.
                let put = unsafe {
                    ze_advanced_publisher_put(
                        ze_advanced_publisher_loan(&publisher),
                        (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                };
                assert_eq!(put, Z_OK);
            };
            put();
            seen[0] = counts();

            on_key("wz/coop/shm/@adv/**", |ke| {
                // SAFETY: the options and the closure are locals, the closure moved in; the session
                // and the key stand for the call.
                unsafe {
                    let mut replies: crate::abi::z_owned_closure_reply_t = std::mem::zeroed();
                    crate::get::z_closure_reply(&mut replies, None, None, std::ptr::null_mut());
                    let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                    crate::get::z_get_options_default(&mut options);
                    assert_eq!(
                        crate::get::z_get(
                            z_session_loan(&*asking),
                            ke,
                            std::ptr::null(),
                            (&mut replies as *mut crate::abi::z_owned_closure_reply_t)
                                .cast::<crate::abi::z_moved_closure_reply_t>(),
                            &mut options,
                        ),
                        Z_OK
                    );
                }
            });
            world.turns_to_rest();
            put();
            seen[1] = counts();

            world.run_ms(2 * u64::from(GATE_MS));
            put();
            seen[2] = counts();
            as_put = handed
                .iter()
                .flat_map(|handed| handed.lock().unwrap().clone())
                .all(|sample| sample == (CHUNK, chunk));
        });
        // SAFETY: the publisher declared above, moved in.
        let undeclared = unsafe {
            ze_undeclare_advanced_publisher(
                (&mut publisher as *mut ze_owned_advanced_publisher_t)
                    .cast::<ze_moved_advanced_publisher_t>(),
            )
        };
        assert_eq!(undeclared, Z_OK);
        for subscriber in subscribers {
            undeclare_subscriber(subscriber);
        }
        world.end([waiting, asking, before, writer]);
        (seen, as_put)
    }

    /// A link that comes up after a gated advanced publisher's declaration takes none of its puts,
    /// of bytes or of a chunk, until the cache answered a query that came over it, which opens that
    /// link's gate alone, or until the wait passed. The CONTROL is the link that stood at the
    /// declaration, which takes every put. Turned red by a put that does not name the publisher's
    /// write filter (`CPlane::publish`, `CPlane::publish_shm`), which no gate is read for.
    #[test]
    fn a_gated_advanced_publishers_put_waits_for_the_history_as_bytes_or_a_chunk() {
        let opened_one_by_one = ([[1, 0, 0], [2, 1, 0], [3, 2, 1]], true);
        assert_eq!(
            [false, true].map(handed_through_a_gate),
            [opened_one_by_one, opened_one_by_one],
            "bytes, then a chunk"
        );
    }
}

/// As [`a_chunk_crosses_two_sessions_as_a_chunk`], through an advanced publisher. Turned red by one
/// that reaches no descriptor (`CPlane::publish_shm`).
#[cfg(feature = "advanced")]
#[test]
fn a_chunk_put_through_an_advanced_publisher_crosses_as_a_chunk() {
    use crate::advanced::*;

    across(|world, putting, hearing| {
        let (subscriber, handed) = noting(hearing);
        // SAFETY: the options and the publisher are locals, the publisher undeclared once by move;
        // the session and the key stand for the call.
        let mut publisher = on_key(ON, |ke| unsafe {
            let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    z_session_loan(putting),
                    &mut publisher,
                    ke,
                    &mut options
                ),
                Z_OK
            );
            publisher
        });
        world.turns_to_rest();
        with_a_provider(|provider| {
            // SAFETY: the provider's loan, live for the call.
            for mut payload in [payload_of(CHUNK), unsafe { chunk_of(provider) }] {
                // SAFETY: the publisher is live; the payload is a local moved in.
                let put = unsafe {
                    ze_advanced_publisher_put(
                        ze_advanced_publisher_loan(&publisher),
                        (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                };
                assert_eq!(put, Z_OK);
            }
            world.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), [(CHUNK, false), (CHUNK, true)]);
        });
        // SAFETY: the publisher declared above, moved in.
        let undeclared = unsafe {
            ze_undeclare_advanced_publisher(
                (&mut publisher as *mut ze_owned_advanced_publisher_t)
                    .cast::<ze_moved_advanced_publisher_t>(),
            )
        };
        assert_eq!(undeclared, Z_OK);
        undeclare_subscriber(subscriber);
    });
}

/// A session's own provider, waited for until it is ready, or what the session answers instead.
fn own_provider(
    session: &z_owned_session_t,
) -> Result<z_owned_shared_shm_provider_t, (ZResult, z_shm_provider_state)> {
    // SAFETY: the two are locals the call writes; the session is live.
    unsafe {
        let mut state: z_shm_provider_state = -1;
        let mut provider: z_owned_shared_shm_provider_t = std::mem::zeroed();
        match z_obtain_shm_provider(z_session_loan(session), true, &mut provider, &mut state) {
            Z_OK => {
                assert_eq!(state, Z_SHM_PROVIDER_STATE_READY);
                Ok(provider)
            }
            refused => Err((refused, state)),
        }
    }
}

/// A session has a provider of its own: what the program allocates of it crosses as a chunk, and so
/// does a put longer than the session's threshold, which it copies there; one under the threshold
/// goes as its bytes, the CONTROL. The provider is made on its first ask, and a put that finds it
/// being made goes as its bytes, as upstream's does: so it is asked for first. Turned red by a put
/// door that sends a large payload as its bytes (`crate::shm::promoted_put` reaching no provider),
/// or a session that hands out no provider.
#[test]
fn a_put_past_the_threshold_goes_as_a_chunk_of_the_sessions_own_provider() {
    across(|world, putting, hearing| {
        let mut own = own_provider(putting).expect("the session's own provider");
        let (subscriber, handed) = noting(hearing);
        let sender = Sender::new(putting, BOTH_PATHS[0], ON);
        world.turns_to_rest();
        sender.put(CHUNK);
        sender.put(LARGE);
        // SAFETY: the provider is live, lent for the call.
        sender.hand(unsafe {
            chunk_of(z_shared_shm_provider_loan_as(z_shared_shm_provider_loan(
                &own,
            )))
        });
        world.turns_to_rest();
        assert_eq!(
            *handed.lock().unwrap(),
            [(CHUNK, false), (LARGE, true), (CHUNK, true)]
        );
        sender.end();
        undeclare_subscriber(subscriber);
        // SAFETY: the provider the session handed out, dropped once by move.
        unsafe {
            z_shared_shm_provider_drop(
                (&mut own as *mut z_owned_shared_shm_provider_t)
                    .cast::<z_moved_shared_shm_provider_t>(),
            );
        }
    });
}

/// A session whose config turns shared memory off answers that it has no provider, and why. Turned
/// red by one that is given a provider whatever its config says.
#[test]
fn a_session_with_shared_memory_off_has_no_provider() {
    for &(which, gateway) in LISTENERS {
        let world = World::new();
        let mut entries = vec![
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ("transport/shared_memory/enabled", "false".to_owned()),
        ];
        entries.extend(gateway.map(|stated| ("gateway", stated.to_owned())));
        let off = world.opened(&entries, which);
        assert_eq!(
            own_provider(&off).err(),
            Some((Z_EUNAVAILABLE, Z_SHM_PROVIDER_STATE_DISABLED)),
            "{which}"
        );
        world.end([off]);
        let world = World::new();
        let on = listens(&world, gateway);
        assert!(own_provider(&on).is_ok(), "CONTROL: {which}");
        world.end([on]);
    }
}

/// The protocol of a client of the program's own, which no segment of a test is of.
const FOREIGN: z_protocol_id_t = 77;

/// A storage of a [`FOREIGN`] client alone.
fn foreign_storage() -> z_owned_shm_client_storage_t {
    unsafe extern "C" fn attaches_none(
        _out: *mut z_shm_segment_t,
        _segment: z_segment_id_t,
        _context: *mut std::ffi::c_void,
    ) -> bool {
        false
    }
    unsafe extern "C" fn protocol(_context: *mut std::ffi::c_void) -> z_protocol_id_t {
        FOREIGN
    }
    // SAFETY: each handle is a local the call overwrites, the client and the list moved once; the
    // client's context is null, which neither callback reads.
    unsafe {
        let mut client: z_owned_shm_client_t = std::mem::zeroed();
        z_shm_client_new(
            &mut client,
            zc_threadsafe_context_t {
                context: zc_threadsafe_context_data_t {
                    ptr: std::ptr::null_mut(),
                },
                delete_fn: None,
            },
            zc_shm_client_callbacks_t {
                attach_fn: Some(attaches_none),
                id_fn: Some(protocol),
            },
        );
        let mut list: zc_owned_shm_client_list_t = std::mem::zeroed();
        zc_shm_client_list_new(&mut list);
        assert_eq!(
            zc_shm_client_list_add_client(
                zc_shm_client_list_loan_mut(&mut list),
                (&mut client as *mut z_owned_shm_client_t).cast::<z_moved_shm_client_t>(),
            ),
            Z_OK
        );
        let mut storage: z_owned_shm_client_storage_t = std::mem::zeroed();
        assert_eq!(
            z_shm_client_storage_new(&mut storage, zc_shm_client_list_loan(&list), false),
            Z_OK
        );
        zc_shm_client_list_drop(
            (&mut list as *mut zc_owned_shm_client_list_t).cast::<zc_moved_shm_client_list_t>(),
        );
        storage
    }
}

/// What the subscriber of a session opened over `storage` (`z_open_with_custom_shm_clients`) is
/// handed of a chunk another session puts.
fn handed_over(mut storage: z_owned_shm_client_storage_t) -> Vec<(usize, bool)> {
    let world = World::new();
    let at = format!("[\"{}\"]", World::locator(0));
    // SAFETY: the storage is live, lent to the open, which keeps a reference of its own, and
    // dropped once by move.
    let (code, peer) = unsafe {
        let opened = world.open_by(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", at.clone()),
            ],
            |session, config| {
                z_open_with_custom_shm_clients(session, config, z_shm_client_storage_loan(&storage))
            },
        );
        z_shm_client_storage_drop(
            (&mut storage as *mut z_owned_shm_client_storage_t)
                .cast::<z_moved_shm_client_storage_t>(),
        );
        opened
    };
    assert_eq!(code, Z_OK);
    let client = world.opened(
        &[("mode", "\"client\"".to_owned()), ("connect/endpoints", at)],
        "the client reaches the peer",
    );
    world.turns_to_rest();
    let (subscriber, handed) = noting(&peer);
    let sender = Sender::new(&client, BOTH_PATHS[0], ON);
    world.turns_to_rest();
    with_a_provider(|provider| {
        // SAFETY: the provider's loan, live for the call.
        sender.hand(unsafe { chunk_of(provider) });
        world.turns_to_rest();
    });
    sender.end();
    undeclare_subscriber(subscriber);
    world.end([client, peer]);
    std::mem::take(&mut *handed.lock().unwrap())
}

/// A session opened over the client storage the program gives it reads the other session's chunks by
/// the clients of that storage and no others: over the process's own storage a chunk of the POSIX
/// protocol is handed on as a chunk, and over one that has no client of that protocol as its bytes.
/// Turned red by a session that reads nothing of the storage it was opened over, or reads by the
/// process's whatever the program gave it.
#[test]
fn a_session_opened_over_the_programs_storage_reads_chunks_through_it() {
    // SAFETY: the storage is a local the call overwrites.
    let of_the_process = unsafe {
        let mut storage: z_owned_shm_client_storage_t = std::mem::zeroed();
        z_ref_shm_client_storage_global(&mut storage);
        storage
    };
    assert_eq!(handed_over(of_the_process), [(CHUNK, true)]);
    assert_eq!(handed_over(foreign_storage()), [(CHUNK, false)]);
}
