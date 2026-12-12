// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Oversize-payload delivery gate for §5.27 api-compat-pico.
//!
//! R311y484 measured, through a recording TCP relay, that `wz-capi-pico`
//! composes no `transport-fragmentation`: a `z_put` above the negotiated
//! 65535-byte batch produced ZERO wire bytes while `z_put` still returned
//! `Z_OK`, so a C caller could not distinguish a delivered put from a
//! discarded one. That measurement observed the WIRE; this gate observes the
//! only thing a pico C program can actually observe — whether the subscriber
//! closure fires with the bytes that were published.
//!
//! Both peers are the exported C ABI (an acceptor that subscribes, a dialer
//! that publishes), so this is the drop-in program's own view. Each size is
//! put once, after the subscription has crossed the link, and its arrival is
//! waited for in turns of the simulated world, so a genuine loss fails fast.
//!
//! The acceptor is this crate, so it rejoins what pico rejoins: no message past
//! pico's `FRAG_MAX_SIZE` as the build states it
//! (`wz_session_core::caps::PICO_FRAG_MAX_BYTES`, 4096 by default). A chain past
//! that is dropped on arrival and the session goes on, as pico drops it
//! (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//! `if ((_z_wbuf_len(dbuf) + msg->_payload.len) > Z_FRAG_MAX_SIZE) {`), and its
//! `z_put` still returns `Z_OK`: pico's sender fragments a message of any size
//! and cannot know the peer's ceiling. So this file asserts both halves of pico's
//! behaviour. Chains past the ceiling and up to the slot a wz receiver rejoins are
//! measured where the receiver rejoins them, the zenoh-c ABI's
//! `tests/fragmentation_roundtrip.rs`.
//!
//! The 200-byte case rides a single batch and passed before the fix; it stays in
//! the table as the calibration that the harness itself delivers, so a red on the
//! fragmented size is the fragmentation gap and not a broken fixture.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use wz_capi_pico::result::Z_ERR_TRANSPORT_TX_FAILED;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_to_slice, z_closure_sample, z_config_default,
    z_declare_subscriber, z_loaned_bytes_t, z_loaned_sample_t, z_owned_config_t, z_owned_session_t,
    z_owned_slice_t, z_owned_subscriber_t, z_put, z_sample_payload, z_session_loan, z_slice_data,
    z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

/// The largest message the acceptor rejoins from fragments, in bytes.
const CEILING: usize = wz_session_core::caps::PICO_FRAG_MAX_BYTES;

/// The payload of the largest put the test expects rejoined: the ceiling less
/// the message's encoding beside its payload (the key and the headers, a few
/// dozen bytes), so its message is within the ceiling whatever the key costs.
const UNDER: usize = CEILING - 256;

/// Payload sizes the acceptor must rejoin, in publish order: 200 rides one
/// batch, and [`UNDER`] needs TX fragmentation on the publisher and reassembly
/// on the subscriber.
const SIZES: &[usize] = &[200, UNDER];

/// A payload whose message is past the ceiling by its whole encoding: dropped.
const PAST: usize = CEILING + 1;

/// The put after the dropped one, which shows the session survived the drop.
const AFTER: usize = 300;

/// The puts of a chain past the link's bound, each made after the world turned, by which the
/// link has taken it whole: each places a bound's worth of it at the least.
const PUTS_PAST_THE_LINKS_BOUND: usize = 16;

/// The fixture's sizes are what it claims of them, for the numbers this build
/// states: [`UNDER`] fragments.
const _: () = assert!(
    UNDER > wz_session_core::caps::PICO_UNICAST_BATCH_BYTES,
    "the rejoined size must be past one batch, or nothing fragments"
);

/// Deterministic, size-dependent filler: a same-length payload of a different
/// size never collides, and a truncated delivery cannot masquerade as a whole
/// one because the trailing bytes are position-dependent.
fn payload_of(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

/// What the acceptor's closure records: for every delivered sample, its length
/// mapped to the payload bytes, so the test asserts on content, not just size.
type Delivered = Arc<Mutex<HashMap<usize, Vec<u8>>>>;

struct Ctx {
    delivered: Delivered,
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const Ctx);

    let payload: *const z_loaned_bytes_t = z_sample_payload(sample);
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(payload, &mut slice) == Z_OK {
        let loaned = z_slice_loan(&slice);
        let data = z_slice_data(loaned);
        let len = z_slice_len(loaned);
        if !data.is_null() {
            let bytes = std::slice::from_raw_parts(data, len).to_vec();
            ctx.delivered.lock().unwrap().insert(len, bytes);
        }
        z_slice_drop(z_slice_move(&mut slice));
    }
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *const Ctx as *mut Ctx));
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// An acceptor of `world` subscribed on `frag/**` into `delivered`, and a dialer whose link
/// is up and past which the subscription has crossed.
unsafe fn pair(
    world: &World,
    streams: &Arc<Streams>,
    delivered: &Delivered,
) -> (Node, Node, z_owned_subscriber_t) {
    let acceptor = streams.open_listening(world, &mut config());
    let ctx = Box::into_raw(Box::new(Ctx {
        delivered: delivered.clone(),
    })) as *mut c_void;
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), ctx),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"frag/**".as_ptr()), Z_OK);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(&*acceptor),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            wz_capi_pico::z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK,
        "acceptor z_declare_subscriber failed"
    );
    let dialer = streams.open_dialling(world, &mut config());
    world.until("the dialer's link to come up", || {
        world.faces_up(&dialer) > 0
    });
    world.for_ms(DECLARED_MS);
    (acceptor, dialer, subscriber)
}

/// Whether `delivered` holds a sample of `size` bytes.
fn holds(delivered: &Delivered, size: usize) -> bool {
    delivered.lock().unwrap().contains_key(&size)
}

/// One `z_put` of `payload` on `key`, asserting it returns `Z_OK`.
unsafe fn put(session: &z_owned_session_t, key: &std::ffi::CStr, payload: &[u8]) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut bytes = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut bytes, payload.as_ptr(), payload.len()),
        Z_OK,
        "z_bytes_copy_from_buf failed for {} bytes",
        payload.len()
    );
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            wz_capi_pico::z_bytes_move(&mut bytes),
            std::ptr::null(),
        ),
        Z_OK,
        "z_put returned an error for {} bytes",
        payload.len()
    );
}

/// `size` letters kept for as long as the program runs, for a payload that lends their bytes
/// rather than copies them: one past the receiving ceiling, which no payload block of the release
/// form holds, as its largest holds the largest message a session delivers.
fn lent_letters(size: usize) -> &'static std::ffi::CStr {
    let text: Vec<u8> = (0..size).map(|i| b'a' + (i % 26) as u8).collect();
    Box::leak(
        std::ffi::CString::new(text)
            .expect("letters hold no terminator")
            .into_boxed_c_str(),
    )
}

/// One `z_put` on `key` of a payload lending the bytes of `text`, asserting it returns `Z_OK`.
unsafe fn put_lent(
    session: &z_owned_session_t,
    key: &std::ffi::CStr,
    text: &'static std::ffi::CStr,
) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut bytes = std::mem::zeroed();
    assert_eq!(
        wz_capi_pico::z_bytes_from_static_str(&mut bytes, text.as_ptr()),
        Z_OK
    );
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            wz_capi_pico::z_bytes_move(&mut bytes),
            std::ptr::null(),
        ),
        Z_OK,
        "z_put returned an error for {} lent bytes",
        text.to_bytes().len()
    );
}

#[test]
fn a_fragmented_put_is_rejoined_up_to_the_ceiling_and_dropped_past_it() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let delivered: Delivered = Arc::new(Mutex::new(HashMap::new()));

    unsafe {
        let (acceptor, dialer, mut subscriber) = pair(&world, &streams, &delivered);

        // Each size once, its arrival waited for in turns. Every `z_put` return code is asserted:
        // the defect's signature is Z_OK *with* no delivery, so a silent drop fails on the
        // delivery, never on the return code.
        for &size in SIZES {
            let ke_str = std::ffi::CString::new(format!("frag/{size}")).unwrap();
            put(&dialer, &ke_str, &payload_of(size));
            world.until(
                &format!("the subscriber to receive the {size}-byte put"),
                || holds(&delivered, size),
            );
        }

        // Past the ceiling: published, accepted by `z_put` (asserted in `put_lent`), and
        // dropped by the acceptor. The put after it rides the same reliable conduit, so once it
        // has arrived the acceptor has read every fragment of the dropped chain before it, and
        // the absence below is a verdict and not an impatience.
        put_lent(&dialer, c"frag/past", lent_letters(PAST));
        put(&dialer, c"frag/after", &payload_of(AFTER));
        world.until(
            &format!(
                "the session to deliver after a chain past the {CEILING}-byte ceiling: \
                 pico drops that chain and goes on"
            ),
            || holds(&delivered, AFTER),
        );

        // Content, not just arrival: a reassembled chain must equal what was put.
        for &size in SIZES {
            let expected = payload_of(size);
            let map = delivered.lock().unwrap();
            let actual = map.get(&size).expect("received above");
            assert_eq!(actual.len(), size, "delivered length mismatch for {size}");
            assert!(
                actual == &expected,
                "delivered payload differs from the published bytes at size {size} \
                 (reassembly reordered or corrupted the chain)"
            );
        }
        assert!(
            !holds(&delivered, PAST),
            "a {PAST}-byte message was rejoined past the {CEILING}-byte ceiling \
             this build states for pico's FRAG_MAX_SIZE, which pico drops"
        );

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(acceptor);
    }
}

/// A put past every ceiling is sent as zenoh-pico sends it, and the receiver's
/// ceiling is what drops it.
///
/// R311y484 asked the sender to refuse a put no wz receiver could rejoin, since a
/// peer's cap is not observable. Round 4617 took that bound away: the AP sender
/// refuses no message for its size (`wz_runtime_tokio::reassembly::REASSEMBLY_CHAIN_CAP`
/// is `usize::MAX`), as upstream's sender refuses none and as zenoh-pico's fragments
/// a message of any size and returns `Z_OK` (`vendor/zenoh-pico/src/transport/common/tx.c`
/// @ `// Message still doesn't fit in buffer, send as fragments`). Both engines behind
/// this door now answer as pico does, so the contract is one: the put is `Z_OK`, the
/// receiver here (this door, which rejoins no chain past pico's `FRAG_MAX_SIZE`)
/// drops the chain, and the session goes on to carry the next put.
#[test]
fn a_put_past_every_ceiling_is_sent_as_pico_sends_it_and_dropped_by_the_receiver() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let delivered: Delivered = Arc::new(Mutex::new(HashMap::new()));

    unsafe {
        let (acceptor, dialer, mut subscriber) = pair(&world, &streams, &delivered);

        // Twice this door's receiving ceiling (pico's FRAG_MAX_SIZE): a chain only the
        // receiver's drop can answer for. Its bytes are lent, not copied: the release form keeps
        // a copied payload in a block of its process pools, the largest of which holds the
        // largest message a session delivers and so no payload past the ceiling. The size of the
        // put is not what this test asks about, the sender's answer past the ceiling is.
        const TOO_BIG: usize = 2 * CEILING;
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"frag/toobig".as_ptr()),
            Z_OK
        );
        let letters = lent_letters(TOO_BIG);
        // The sender is zenoh-pico's on either engine: it fragments the chain and answers Z_OK;
        // the drop is the receiver's ceiling, held by the test above. A chain past what one put
        // places on the link (its bound, `APP_LINK_QUEUE_BYTES`, and its slot) is the link's to
        // refuse, with Z_ERR_TRANSPORT_TX_FAILED, and goes on from where it was cut when the put
        // is made again after the world has turned: twice a host profile's ceiling of 300,000
        // bytes is past the bound of 262,144. No put is refused for its size.
        let mut answer = Z_ERR_TRANSPORT_TX_FAILED;
        for _ in 0..PUTS_PAST_THE_LINKS_BOUND {
            let mut bytes = std::mem::zeroed();
            assert_eq!(
                wz_capi_pico::z_bytes_from_static_str(&mut bytes, letters.as_ptr()),
                Z_OK
            );
            answer = z_put(
                z_session_loan(&*dialer),
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_bytes_move(&mut bytes),
                std::ptr::null(),
            );
            if answer != Z_ERR_TRANSPORT_TX_FAILED {
                break;
            }
            world.for_ms(DECLARED_MS);
        }
        assert_eq!(
            answer, Z_OK,
            "a put past every ceiling is sent as zenoh-pico sends it, and z_put answers Z_OK"
        );

        // A dropped chain must not cost the session: the receiver discards the chain's fragments
        // and the reliable conduit goes on, so an ordinary put after the dropped chain arrives,
        // and once it has, every fragment of the chain before it has been read.
        put(&dialer, c"frag/after", &payload_of(AFTER));
        world.until(
            "the session to deliver after a refused oversize put: the 1-SN gap the refusal \
             leaves in the conduit ring is NOT tolerated",
            || holds(&delivered, AFTER),
        );
        assert!(
            !holds(&delivered, TOO_BIG),
            "a {TOO_BIG}-byte chain was rejoined past this door's {CEILING}-byte receiving ceiling"
        );

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(acceptor);
    }
}
