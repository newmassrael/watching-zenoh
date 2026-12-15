// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A node that restarts and dials the peer that had dialled it ends with ONE transport on each
//! side, and what each puts reaches the other.
//!
//! A pico config carrying `listen` and `connect` opens a session that is a peer. Session `a`
//! listens and dials `b`, a plain listener, and `b` goes. Under the `reconnect` policy
//! `at-once-then-interval` `a` dials the lost node again every second, as `zext/transport.h`
//! promises a dialled session: a node that listens on `b`'s port meanwhile is reached by that
//! redial. With nothing stated, or under `none`, `a` dials the lost node no more, as zenoh-pico's
//! peer, whose lease task only drops a peer it lost
//! (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `_zp_unicast_report_disconnected_peers(ztu, &dropped_peers);`): such a node is reached by
//! nothing. `b` then comes back, a node of a new zid on the same port, and dials `a`; where `a`
//! still redials, the two ends are each other's dialler and, admitting their links under the
//! `link-admission` policy, must keep the SAME one link, or each closes the link the other kept.
//! Either way each lists the other as its one transport.
//!
//! Two sessions cannot be opened at one moment to dial each other: a `z_open` that dials a port
//! nothing listens on yet fails, one attempt, as pico's does, and whichever opens first dials a
//! port the other has not bound. The restart is how this ABI reaches a pair whose first dialler
//! is the other node.
//!
//! The listing is read twice, with a pause between, because a pair that closed its link late
//! reads one first and none after.

// Two sessions that each listen and each dial the other: one transport apiece, whichever engine.
#![cfg(feature = "link-tcp")]
#![cfg(all(feature = "peer", feature = "connectivity"))]

use std::ffi::{CStr, CString};

use wz_capi_pico::abi::z_loaned_config_t;
use wz_capi_pico::zid::z_info_zid;
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_SESSION_ZID_KEY,
    Z_EINVAL, Z_OK,
};
use wz_host_test_support::free_port;

/// A session that listens on `listen`, dials `connect` when given, and opens on `zid`: the id
/// `Z_CONFIG_SESSION_ZID_KEY` names, as a UUID.
unsafe fn open(listen: u16, connect: Option<u16>, zid: &CStr) -> z_owned_session_t {
    open_stating(listen, connect, zid, |_| {})
}

/// [`open`] of a config `state` writes in before the open, handed it loaned.
unsafe fn open_stating(
    listen: u16,
    connect: Option<u16>,
    zid: &CStr,
    state: impl FnOnce(*mut z_loaned_config_t),
) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    state(z_config_loan_mut(&mut cfg));
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_SESSION_ZID_KEY,
            zid.as_ptr()
        ),
        Z_OK
    );
    let ends = [
        (Z_CONFIG_LISTEN_KEY, Some(listen)),
        (Z_CONFIG_CONNECT_KEY, connect),
    ];
    for (key, port) in ends {
        let Some(port) = port else { continue };
        let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    if rc != Z_OK {
        // The code names no cause (a bind that failed and a scouting socket that failed are both
        // `Z_ERR_GENERIC`), and a hosted macOS run has failed here twice without one. Bound the
        // way the engine binds (the address reusable), the port answers whether it is still held.
        let probe = std::net::TcpListener::bind(("127.0.0.1", listen))
            .map(|_| "free")
            .map_err(|e| e.to_string());
        panic!(
            "the open of listen {listen} and connect {connect:?} answered {rc}, not {Z_OK}; \
             binding the listen port now: {probe:?}"
        );
    }
    session
}

unsafe fn close_session(session: &mut z_owned_session_t) {
    z_close(z_session_loan_mut(session), std::ptr::null());
    z_session_drop(z_session_move(session));
}

/// The restart race and the reads it makes: the transports each session lists and the samples
/// each hears, built where the test is: a build that admits its links, and whose config states
/// the policies each round opens under.
#[cfg(all(feature = "link-admission", feature = "config-policy"))]
mod restart {
    use super::*;

    use std::collections::BTreeSet;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use wz_capi_pico::connectivity::{
        z_closure_transport, z_closure_transport_move, z_info_transports, z_loaned_transport_t,
        z_owned_closure_transport_t,
    };
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_subscriber, z_keyexpr_as_view_string, z_loaned_sample_t, z_owned_subscriber_t,
        z_put, z_sample_keyexpr, z_string_data, z_string_len, z_subscriber_move,
        z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
        z_view_string_loan, z_view_string_t,
    };

    struct SetCtx {
        seen: Arc<Mutex<BTreeSet<String>>>,
    }

    unsafe extern "C" fn on_sample_record_keyexpr(
        sample: *const z_loaned_sample_t,
        ctx: *mut c_void,
    ) {
        let ctx = &*(ctx as *const SetCtx);
        let mut view: z_view_string_t = std::mem::zeroed();
        if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
            return;
        }
        let string = z_view_string_loan(&view);
        let (data, len) = (z_string_data(string), z_string_len(string));
        if data.is_null() {
            return;
        }
        if let Ok(key) = std::str::from_utf8(std::slice::from_raw_parts(data as *const u8, len)) {
            ctx.seen.lock().unwrap().insert(key.to_owned());
        }
    }

    unsafe extern "C" fn on_drop_set(ctx: *mut c_void) {
        drop(Box::from_raw(ctx as *mut SetCtx));
    }

    unsafe fn put(session: &z_owned_session_t, key: &CStr) {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut buf = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut buf, c"payload".as_ptr()), Z_OK);
        assert_eq!(
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut buf),
                std::ptr::null(),
            ),
            Z_OK
        );
    }

    /// A subscriber on `demo/**` of `session`, and the keys it has heard.
    unsafe fn hearing(
        session: &z_owned_session_t,
    ) -> (Arc<Mutex<BTreeSet<String>>>, z_owned_subscriber_t) {
        let seen = Arc::new(Mutex::new(BTreeSet::new()));
        let ctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample_record_keyexpr),
                Some(on_drop_set),
                ctx
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/**".as_ptr()), Z_OK);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(session),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        (seen, sub)
    }

    /// Put `key` from `from` until `seen` holds it, for at most ten seconds.
    unsafe fn put_until_seen(
        from: &z_owned_session_t,
        key: &CStr,
        seen: &Arc<Mutex<BTreeSet<String>>>,
    ) -> bool {
        let wanted = key.to_str().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if seen.lock().unwrap().contains(wanted) {
                return true;
            }
            put(from, key);
            std::thread::sleep(Duration::from_millis(20));
        }
        seen.lock().unwrap().contains(wanted)
    }

    unsafe extern "C" fn on_transport(transport: *mut z_loaned_transport_t, ctx: *mut c_void) {
        let listed = &*(ctx as *const Mutex<Vec<[u8; 16]>>);
        listed.lock().unwrap().push((*transport).zid.id);
    }

    /// The zids of the transports `session` lists now: one for each remote node it is connected to.
    unsafe fn transports(session: &z_owned_session_t) -> Vec<[u8; 16]> {
        let listed: &'static Mutex<Vec<[u8; 16]>> = Box::leak(Box::default());
        let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
        assert_eq!(
            z_closure_transport(
                &mut closure,
                Some(on_transport),
                None,
                listed as *const Mutex<Vec<[u8; 16]>> as *mut c_void
            ),
            Z_OK
        );
        assert_eq!(
            z_info_transports(
                z_session_loan(session),
                z_closure_transport_move(&mut closure)
            ),
            Z_OK
        );
        let zids = std::mem::take(&mut *listed.lock().unwrap());
        zids
    }

    /// Wait for `holds` to be true of both sessions, for at most ten seconds.
    fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if holds() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for {what}");
    }

    /// `a` listens and dials `b`; `b` goes, and under `at-once-then-interval` `a` dials again a node
    /// that listens on `b`'s port; a node of a new zid then takes the port and dials `a` while `a`
    /// redials it. Both ends dial, so the pair admits its links (`link-admission` on, as
    /// zenoh's sessions do), and keeps one transport on each side that carries what each puts.
    ///
    #[cfg(feature = "reconnect-pace")]
    #[test]
    fn a_restarted_peer_that_dials_back_while_its_old_dialler_redials_keeps_one_transport() {
        let _program = crate::programs::admit();
        restart_rounds(
            &[
                (c"link-admission", c"on"),
                (c"reconnect", c"at-once-then-interval"),
            ],
            true,
        );
    }

    /// `a`, a peer with nothing stated of its redial, or under `none`, listens and dials `b`; `b`
    /// goes, a listener on its port is reached by no redial of `a`'s, and a node of a new zid takes
    /// the port and dials `a`. The pair keeps the one transport that dial opened on each side, and
    /// the link carries what each puts.
    #[test]
    fn a_restarted_peer_that_dials_back_opens_the_one_transport_its_old_dialler_dials_no_more() {
        let _program = crate::programs::admit();
        restart_rounds(&[], false);
        #[cfg(feature = "reconnect-pace")]
        restart_rounds(&[(c"reconnect", c"none")], false);
    }

    /// Eight rounds of the restart, `a` opened under the policies `stated` names, each `(policy,
    /// value)`, which have it dial the node it lost again when `redials`, and no more otherwise.
    fn restart_rounds(stated: &[(&CStr, &CStr)], redials: bool) {
        // The zids are stated: the restarted node's is lower than `a`'s on the even rounds and
        // higher on the odd ones, which is the rule's two arms (a link refused, a held link
        // replaced) where both ends dial, and admits the one link whichever end holds the lower
        // zid where one does.
        const A: &CStr = c"80000000-0000-0000-0000-000000000001";
        const B: &CStr = c"40000000-0000-0000-0000-000000000002";
        const B_QUIET: &CStr = c"20000000-0000-0000-0000-000000000004";
        const B_AGAIN_LOWER: &CStr = c"10000000-0000-0000-0000-000000000003";
        const B_AGAIN_HIGHER: &CStr = c"f0000000-0000-0000-0000-000000000003";
        for round in 0..8 {
            let (a_port, b_port) = (free_port(), free_port());
            let b_again_text = if round % 2 == 0 {
                B_AGAIN_LOWER
            } else {
                B_AGAIN_HIGHER
            };
            // SAFETY: fresh configs and sessions, each closed before the round ends.
            unsafe {
                // Every node of the round opens under `stated`: a link is admitted at both ends.
                let opened = |listen: u16, connect: Option<u16>, zid: &CStr| {
                    open_stating(listen, connect, zid, |config| {
                        for (policy, value) in stated {
                            let set = wz_capi_pico::config_policy::zext_config_set_policy(
                                config,
                                policy.as_ptr(),
                                value.as_ptr(),
                            );
                            assert_eq!(
                                set, Z_OK,
                                "a test build's domain holds {policy:?} {value:?}"
                            );
                        }
                    })
                };
                let mut b = opened(b_port, None, B);
                let mut a = opened(a_port, Some(b_port), A);
                let a_zid = z_info_zid(z_session_loan(&a)).id;
                let b_zid = z_info_zid(z_session_loan(&b)).id;
                assert_eq!(
                    a_zid[0], 0x80,
                    "the session opened on the id its config names"
                );
                assert_eq!(
                    b_zid[0], 0x40,
                    "the session opened on the id its config names"
                );
                eventually("a to list the node it dialled", || {
                    transports(&a) == [b_zid]
                });

                // The node goes, and a node listens on its port for longer than the redial period
                // (a second): `a`'s redial reaches it, or under the policy nothing does.
                close_session(&mut b);
                eventually("a to see the node go", || transports(&a).is_empty());
                let mut b_quiet = opened(b_port, None, B_QUIET);
                let b_quiet_zid = z_info_zid(z_session_loan(&b_quiet)).id;
                if !redials {
                    std::thread::sleep(Duration::from_millis(1500));
                    assert!(
                        transports(&b_quiet).is_empty() && transports(&a).is_empty(),
                        "round {round}: a peer that does not redial dialled the node it lost again"
                    );
                } else {
                    eventually("a's redial to reach the node on the lost port", || {
                        transports(&a) == [b_quiet_zid] && transports(&b_quiet) == [a_zid]
                    });
                }
                close_session(&mut b_quiet);
                eventually("a to see the quiet node go", || transports(&a).is_empty());

                // A node of a new zid takes the port and dials `a` at once.
                let mut b_again = opened(b_port, Some(a_port), b_again_text);
                let b_again_zid = z_info_zid(z_session_loan(&b_again)).id;
                assert_eq!(
                    b_again_zid[0],
                    if round % 2 == 0 { 0x10 } else { 0xf0 },
                    "round {round}: the restarted node opened on the id its config names"
                );
                assert_ne!(b_again_zid, b_zid, "round {round}: a restart is a new node");
                let (heard_by_a, mut a_sub) = hearing(&a);
                let (heard_by_b, mut b_sub) = hearing(&b_again);

                // One transport each, and each names the OTHER node: a pair that closed both links
                // lists none, and one that kept a link its peer closed lists one that carries nothing.
                eventually("each session to list the other node", || {
                    transports(&a) == [b_again_zid] && transports(&b_again) == [a_zid]
                });
                std::thread::sleep(Duration::from_millis(2500));
                assert_eq!(
                    transports(&a),
                    [b_again_zid],
                    "round {round}: the first session holds one transport and keeps it"
                );
                assert_eq!(
                    transports(&b_again),
                    [a_zid],
                    "round {round}: the restarted session holds one transport and keeps it"
                );

                assert!(
                    put_until_seen(&a, c"demo/to-b", &heard_by_b),
                    "round {round}: nothing reached the restarted session"
                );
                assert!(
                    put_until_seen(&b_again, c"demo/to-a", &heard_by_a),
                    "round {round}: nothing reached the first session from the restarted one"
                );

                z_undeclare_subscriber(z_subscriber_move(&mut a_sub));
                z_undeclare_subscriber(z_subscriber_move(&mut b_sub));
                close_session(&mut b_again);
                close_session(&mut a);
            }
        }
    }
}

/// `Z_CONFIG_SESSION_ZID_KEY` is the id the session opens on, read as zenoh-pico's `z_open` reads
/// it (a UUID, its sixteen bytes in the order written), and a text that reader was not written
/// for fails the open and does not become an id nobody named.
#[test]
fn a_session_opens_on_the_zid_its_config_names_and_refuses_text_that_is_not_one() {
    let _program = crate::programs::admit();
    // SAFETY: fresh configs and sessions, each closed or never opened.
    unsafe {
        let mut session = open(free_port(), None, c"01020304-0506-0708-090a-0b0c0d0e0f10");
        assert_eq!(
            z_info_zid(z_session_loan(&session)).id,
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
            "the id is the UUID's bytes in the order written"
        );
        close_session(&mut session);

        for text in [
            c"not-a-uuid",
            // Thirty-two digits and no dashes: pico's reader indexes past them.
            c"01020304050607080910111213141516",
            c"00000000-0000-0000-0000-000000000000",
        ] {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_SESSION_ZID_KEY,
                    text.as_ptr()
                ),
                Z_OK
            );
            let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_LISTEN_KEY,
                    endpoint.as_ptr()
                ),
                Z_OK
            );
            let mut refused: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut refused, z_config_move(&mut cfg), std::ptr::null()),
                Z_EINVAL,
                "{text:?} names no id, so the open fails"
            );
        }
    }
}

/// A peer whose dialled link ends with no Close, its stream cut under it as a node that goes
/// without a word cuts it, dials the node no more with nothing stated of its redial, as
/// zenoh-pico's peer: its read task drops a peer whose socket failed from its list
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `ztu->_peers = _z_transport_peer_unicast_slist_drop_element(ztu->_peers, prev_drop);`)
/// and only a client reopens (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `f._fut_fn = _z_client_reopen_task_fn;`). Under zenoh's own value, `immediate-backoff`, the
/// same peer dials the node again at once. A relay between the two counts the dials and cuts.
mod cut_without_close {
    use super::*;

    use std::io::ErrorKind;
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    const A: &CStr = c"80000000-0000-0000-0000-000000000011";
    const B: &CStr = c"40000000-0000-0000-0000-000000000012";

    /// A relay on a port of its own to the node listening on `to`: each connection made to it
    /// is counted and joined to one of its own to the node, until `cut` ends them both ways.
    struct Relay {
        port: u16,
        dials: Arc<AtomicUsize>,
        held: Arc<Mutex<Vec<TcpStream>>>,
        stop: Arc<AtomicBool>,
        accepts: Option<JoinHandle<()>>,
    }

    impl Relay {
        fn to(to: u16) -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port for the relay");
            listener
                .set_nonblocking(true)
                .expect("the relay's accepts poll");
            let port = listener.local_addr().expect("the relay's port").port();
            let dials = Arc::new(AtomicUsize::new(0));
            let held = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let accepts = std::thread::spawn({
                let (dials, held, stop) =
                    (Arc::clone(&dials), Arc::clone(&held), Arc::clone(&stop));
                move || {
                    while !stop.load(Ordering::SeqCst) {
                        let inbound = match listener.accept() {
                            Ok((inbound, _)) => inbound,
                            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(2));
                                continue;
                            }
                            Err(_) => continue,
                        };
                        dials.fetch_add(1, Ordering::SeqCst);
                        let _ = inbound.set_nonblocking(false);
                        let Ok(outbound) = TcpStream::connect(("127.0.0.1", to)) else {
                            continue;
                        };
                        for (mut from, mut into) in [
                            (inbound.try_clone(), outbound.try_clone()),
                            (outbound.try_clone(), inbound.try_clone()),
                        ]
                        .into_iter()
                        .filter_map(|(from, into)| Some((from.ok()?, into.ok()?)))
                        {
                            std::thread::spawn(move || {
                                let _ = std::io::copy(&mut from, &mut into);
                                let _ = into.shutdown(Shutdown::Write);
                            });
                        }
                        held.lock().unwrap().extend([inbound, outbound]);
                    }
                }
            });
            Self {
                port,
                dials,
                held,
                stop,
                accepts: Some(accepts),
            }
        }

        /// End every stream the relay holds, both ways, with nothing written first.
        fn cut(&self) {
            for stream in self.held.lock().unwrap().drain(..) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }

        fn dials(&self) -> usize {
            self.dials.load(Ordering::SeqCst)
        }
    }

    impl Drop for Relay {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            self.cut();
            if let Some(accepts) = self.accepts.take() {
                let _ = accepts.join();
            }
        }
    }

    /// How many times a peer opened under `stated` dials a node through a relay, the link it
    /// opened once cut with no Close and the relay left listening longer than the redial period
    /// (a second) and the first wait of the connect schedule.
    unsafe fn dials_after_a_cut(stated: &[(&CStr, &CStr)]) -> usize {
        let b_port = free_port();
        let mut b = open(b_port, None, B);
        let relay = Relay::to(b_port);
        let mut a = open_stating(free_port(), Some(relay.port), A, |config| {
            #[cfg(feature = "config-policy")]
            for (policy, value) in stated {
                let set = wz_capi_pico::config_policy::zext_config_set_policy(
                    config,
                    policy.as_ptr(),
                    value.as_ptr(),
                );
                assert_eq!(
                    set, Z_OK,
                    "a test build's domain holds {policy:?} {value:?}"
                );
            }
            #[cfg(not(feature = "config-policy"))]
            let _ = (config, stated);
        });
        assert_eq!(relay.dials(), 1, "CONTROL: the open dialled the node once");
        relay.cut();
        std::thread::sleep(Duration::from_millis(2500));
        let dials = relay.dials();
        close_session(&mut a);
        close_session(&mut b);
        dials
    }

    /// Turned red by a peer given a redial with nothing stated (`Reconnect::of` reading
    /// `as-mode` past the mode), or by an end with no Close taken as a reason to dial again.
    #[test]
    fn a_peer_whose_link_is_cut_with_no_close_dials_the_node_no_more() {
        let _program = crate::programs::admit();
        // SAFETY: fresh configs and sessions, each closed before the test ends.
        let dials = unsafe { dials_after_a_cut(&[]) };
        assert_eq!(dials, 1, "a peer dialled the node it lost again");
    }

    /// The CONTROL of the test above: under zenoh's value the same peer dials the node again.
    /// Turned red by `immediate-backoff` left unread for a peer.
    #[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
    #[test]
    fn a_peer_under_zenohs_reconnect_dials_a_node_cut_with_no_close_again() {
        let _program = crate::programs::admit();
        // SAFETY: fresh configs and sessions, each closed before the test ends.
        let dials = unsafe { dials_after_a_cut(&[(c"reconnect", c"immediate-backoff")]) };
        assert!(
            dials >= 2,
            "the peer dialled the node {dials} time(s), no more after the cut"
        );
    }
}
