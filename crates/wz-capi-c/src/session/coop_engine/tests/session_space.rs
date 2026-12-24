// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session answers and tells of itself under its session space, `@/<zid>/session`, on
//! sessions of this library that meet in the simulated world (`crate::sim_world`).

use super::pair::met;
use super::*;
use std::sync::atomic::Ordering::SeqCst;

use crate::sim_world::World;

/// The texts the replies to one get of `key` on `session` carried, the world turned until it ended.
fn texts_of_get(world: &World, session: &z_owned_session_t, key: &str) -> Vec<String> {
    // SAFETY: a live session of the test's.
    let texts = unsafe { ask_texts(session, key) };
    world.turns_until("the get ends", || texts.ended.load(SeqCst) == 1);
    let answered = texts.texts.lock().unwrap().clone();
    answered
}

/// A session answers its own get of `@/<zid>/session/**` with its transport to the peer it dialled
/// and that transport's link, in upstream's fields; the peer's get of the client's is answered
/// nothing, as the space answers its own session alone. Turned red by an open that declares no
/// session space, a transport or a link answered under another key or with other fields, or a space
/// another session reads.
#[test]
fn a_session_answers_its_own_transports_under_its_session_space() {
    let (world, peer, client) = met(&[], &[]);
    let space = format!("@/{}/session/**", zid_text(&client));
    let answered = texts_of_get(&world, &client, &space);
    assert_eq!(answered.len(), 2, "{answered:?}");
    assert!(
        answered[0].starts_with(&format!(
            "{{\"zid\":\"{}\",\"whatami\":\"peer\",\"is_qos\":",
            zid_text(&peer)
        )),
        "{answered:?}"
    );
    assert!(
        answered[1].starts_with("{\"src\":\"tcp/")
            && answered[1].contains(&format!("\"dst\":\"{}\"", World::locator(0)))
            && answered[1].contains("\"group\":null,\"mtu\":")
            && answered[1].contains("\"is_streamed\":true"),
        "{answered:?}"
    );
    assert_eq!(
        texts_of_get(&world, &peer, &space),
        Vec::<String>::new(),
        "the client's space answers the peer"
    );
    world.end([client, peer]);
}

/// What a subscriber of a session's own space heard: each key and whether it was a put.
#[cfg(feature = "local-subscriber")]
type SpaceTold = std::sync::Mutex<Vec<(String, bool)>>;

#[cfg(feature = "local-subscriber")]
unsafe extern "C" fn tell_space(
    sample: *const crate::abi::z_loaned_sample_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `SpaceTold` of the test's; the sample is live for the call.
    unsafe {
        let told = &*(context as *const SpaceTold);
        let key = crate::keyexpr::keyexpr_str(crate::sample::z_sample_keyexpr(sample))
            .unwrap_or_default()
            .to_owned();
        let put = crate::sample::z_sample_kind(sample) == crate::abi::Z_SAMPLE_KIND_PUT;
        told.lock().unwrap().push((key, put));
    }
}

/// A session's own subscriber of its space is told a transport, and its link, put when a client
/// comes, under the keys the space answers them by, and the link and then the transport deleted when
/// the client closes its session: the client's Close names its link alone, as zenoh's does, so the
/// peer loses the link and the transport with its last link, as upstream's session publishes the
/// two. Turned red by a session that tells no change, one told under another key, a departure told
/// as a put, a Close that names the session, or a transport told deleted before its link.
#[cfg(feature = "local-subscriber")]
#[test]
fn a_session_tells_its_own_space_each_transport_that_comes_and_goes() {
    use super::pair::{listens, on_key, undeclare_subscriber};
    use crate::abi::{z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t};

    let told: &'static SpaceTold = Box::leak(Box::default());
    let world = World::new();
    let peer = listens(&world, None);
    let subscriber = on_key(&format!("@/{}/session/**", zid_text(&peer)), |space| {
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static, and
        // the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(tell_space),
                None,
                (told as *const SpaceTold).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&*peer),
                    &mut subscriber,
                    space,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    });
    let mut client = world.opened(
        &[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
        ],
        "the client dials the peer",
    );
    world.turns_to_rest();
    let transport = format!(
        "@/{}/session/transport/unicast/{}",
        zid_text(&peer),
        zid_text(&client)
    );
    let link = format!("{transport}/link/");
    let heard = || core::mem::take(&mut *told.lock().unwrap());
    let came = heard();
    let is_link =
        |(key, put): &(String, bool), as_put: bool| key.starts_with(&link) && *put == as_put;
    let is_transport =
        |(key, put): &(String, bool), as_put: bool| *key == transport && *put == as_put;
    assert!(
        came.len() == 2
            && came.iter().any(|told| is_transport(told, true))
            && came.iter().any(|told| is_link(told, true)),
        "{came:?}"
    );
    assert_eq!(world.close(&mut client), Z_OK);
    world.turns_to_rest();
    let went = heard();
    assert!(
        matches!(&went[..], [first, last] if is_link(first, false) && is_transport(last, false)),
        "the link's delete and then its transport's: {went:?}"
    );
    undeclare_subscriber(subscriber);
    world.end([client, peer]);
}
