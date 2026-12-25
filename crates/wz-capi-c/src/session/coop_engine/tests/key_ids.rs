// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session put names its key on a link as the link's key-wire form says. A listener that holds no
//! dictionary of key ids subscribes under `lab/**`, and a dialler that holds one states a form for
//! the endpoint between them, in the simulated world (`crate::sim_world`).
//!
//! Upstream's session put is named on each face by the best declaration that face holds and by
//! the whole key otherwise (`zenoh/src/net/routing/dispatcher/resource.rs` @
//! `pub fn get_best_key<'a>(&self, suffix: &'a str, sid: usize) -> WireExpr<'a> {`): the name is
//! the face's, not the put's. The ids and keys are synthetic.

use super::pair::{met, on_key, undeclare_subscriber, Sender, Via};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use crate::abi::{
    z_loaned_sample_t, z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t,
    z_view_string_t,
};
use crate::sim_world::World;

/// The keys every leg puts: one the dictionary holds, one below an entry of it, one it does not
/// cover.
const KEYS: [&str; 3] = ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"];

/// How many samples of each of [`KEYS`] a subscriber heard, and how many of any other key.
#[derive(Default)]
struct ByKey {
    keys: [AtomicUsize; KEYS.len()],
    others: AtomicUsize,
}

unsafe extern "C" fn count_by_key(
    sample: *const z_loaned_sample_t,
    context: *mut std::ffi::c_void,
) {
    use crate::string::{z_string_data, z_string_len, z_view_string_loan};
    // SAFETY: the context is a leaked `ByKey` of the test's; the sample is live for the call, and
    // the text of its key with it.
    unsafe {
        let heard = &*(context as *const ByKey);
        let mut view: z_view_string_t = std::mem::zeroed();
        crate::sample::z_keyexpr_as_view_string(crate::sample::z_sample_keyexpr(sample), &mut view);
        let text = z_view_string_loan(&view);
        let key = std::slice::from_raw_parts(z_string_data(text).cast::<u8>(), z_string_len(text));
        let count = KEYS
            .iter()
            .position(|known| known.as_bytes() == key)
            .map_or(&heard.others, |at| &heard.keys[at]);
        count.fetch_add(1, SeqCst);
    }
}

/// What the listener hears of one put on each of [`KEYS`], and of any other key, when the dialler
/// holds a dictionary covering the first two and states `form` for the endpoint between them.
fn heard_under(form: &str) -> ([usize; KEYS.len()], usize) {
    let key_ids = format!(
        r#"{{ dictionary: [ {{ id: 40, key: "lab/rig" }}, {{ id: 41, key: "lab/rig/alpha" }} ],
              links: [ {{ locator: "{}", form: "{form}" }} ] }}"#,
        World::locator(0)
    );
    let quiet = || ("scouting/gossip/enabled", "false".to_owned());
    let (world, listener, dialler) = met(
        &[quiet()],
        &[
            quiet(),
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", "[]".to_owned()),
            ("zext/key-ids", key_ids),
        ],
    );
    let heard: &'static ByKey = Box::leak(Box::default());
    let subscriber = on_key("lab/**", |ke| {
        // SAFETY: the closure and the subscriber are locals; the context is 'static, and the
        // session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(count_by_key),
                None,
                (heard as *const ByKey).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&*listener),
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
    for key in KEYS {
        let sender = Sender::new(&dialler, Via::SessionPut, key);
        sender.put(1);
        sender.end();
    }
    world.turns_to_rest();
    let came = (
        std::array::from_fn(|at| heard.keys[at].load(SeqCst)),
        heard.others.load(SeqCst),
    );
    undeclare_subscriber(subscriber);
    world.end([dialler, listener]);
    came
}

/// Under `shared` the dialler names the two keys the dictionary covers by its ids, which the
/// listener holds no dictionary to read and drops, and the uncovered key by its text. Under
/// `literal`, the CONTROL, every key goes as its text and the listener hears each once. Turned red
/// by a put that sends its key as the text whatever the link's form, or by its id whatever it is.
#[test]
fn a_put_names_its_key_as_the_links_form_says() {
    assert_eq!(heard_under("shared"), ([0, 0, 1], 0));
    assert_eq!(heard_under("literal"), ([1, 1, 1], 0), "CONTROL");
}

/// A session told to name its links' keys by shared ids holds the dictionary they are named from, or
/// it is not opened: a `shared` form with no dictionary is a setting the open cannot honour,
/// `Z_EINVAL`, and the same document with the dictionary opens. Turned red by an open that drops the
/// document's key ids (the CONTROL is refused too) and by one that opens a session told to name keys
/// by ids it does not hold.
#[test]
fn a_shared_key_form_opens_only_with_its_dictionary() {
    let shared = r#"{ policies: { "key-wire-form": "shared" } }"#;
    let with_dictionary = r#"{ policies: { "key-wire-form": "shared" },
        "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } }"#;
    let world = World::new();
    for (n, zext, opens) in [(0, shared, Z_EINVAL), (1, with_dictionary, Z_OK)] {
        let (code, node) = world.open(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(n))),
            ("zext", zext.to_owned()),
        ]);
        assert_eq!(code, opens, "{zext}");
        world.let_go([node]);
    }
    world.end([]);
}
