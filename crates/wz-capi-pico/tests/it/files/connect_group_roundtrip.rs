// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session whose connect locator names a multicast group, driven through the exported `z_*`
//! symbols, as a C program drives them.
//!
//! Under the session's `connect-joins-group` policy, off as zenoh-pico's own value, the locator is
//! dialled as a unicast UDP endpoint: pico's connect opens a link of `_z_open_link`, which has no
//! multicast link (`vendor/zenoh-pico/src/link/link.c` @
//! `z_result_t _z_open_link(_z_link_t *zl, const _z_string_t *locator, const _z_config_t *session_cfg) {`),
//! whose socket is bound out of the interface the locator names, so its handshake waits for an
//! answer no member of a group sends, and the open fails as pico's read past its time fails
//! (`vendor/zenoh-pico/src/transport/common/rx.c` @
//! `ret = _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;`), as an open whose unicast endpoint nobody
//! answers fails.
//!
//! Under the policy on, which only a build with the capability of the same name allows, the session
//! joins the group as its one transport, and its puts reach the other members and theirs reach it.
//! Two shapes: a client that connects to the group beside a peer that listens on it, and two
//! clients that both connect to it.
//!
//! Each member subscribes to the whole key space of the test and puts its own payload; a
//! session also hears its own puts on its local plane, so what is asserted is that each heard the
//! payload of every OTHER member. Each put waits for the group's send place: a put that may be
//! dropped is refused with `Z_ERR_TRANSPORT_TX_FAILED` while the session's read holds that place
//! for its own sends, as pico's dropping send is refused on a held transmit lock
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_Z_INFO("Dropping zenoh message because of congestion control");`), which is not what this
//! test is about. The group is a real one on the loopback interface, so the test
//! needs a multicast route on the host, as every group test of the host's sockets does.

#![cfg(all(
    feature = "multicast-transport",
    feature = "config-policy",
    target_os = "linux"
))]

use std::ffi::{CStr, CString};

use wz_capi_pico::result::Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_host_test_support::free_port;

/// A group of this host's loopback interface on a port no other test is on.
fn loopback_group() -> CString {
    CString::new(format!("udp/224.0.0.224:{}#iface=lo", free_port())).unwrap()
}

/// A config of `entries`, under the build's policies.
unsafe fn config_of(entries: &[(u8, &CStr)]) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (config_key, value) in entries {
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), *config_key, value.as_ptr()),
            Z_OK
        );
    }
    cfg
}

/// What `z_open` answers for a client that connects to `endpoint` alone, under the build's
/// policies; a session it opened is closed.
unsafe fn client_open_code(endpoint: &CStr) -> ZResult {
    let mut cfg = config_of(&[
        (Z_CONFIG_MODE_KEY, c"client"),
        (Z_CONFIG_CONNECT_KEY, endpoint),
    ]);
    let mut session: z_owned_session_t = std::mem::zeroed();
    let code = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    if code == Z_OK {
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
    code
}

/// A client that connects to a group under `connect-joins-group` off, zenoh-pico's own value,
/// dials it as a unicast UDP endpoint out of its interface and joins nothing: its open fails as
/// pico's does, its handshake unanswered by the open's deadline, with the code of an open whose
/// unicast UDP endpoint out of that interface takes the handshake and never answers. The CONTROL
/// is that endpoint, a socket of this test that reads and sends nothing. Turned red by a connect
/// locator joined as a group under the policy off, whose open succeeds, and by a dial that refuses
/// the interface its endpoint names, whose open fails before any handshake.
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn a_client_connecting_to_a_group_dials_it_and_fails_as_an_unanswered_dial() {
    let _program = crate::programs::admit();
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_client_connecting_to_a_group_dials_it_and_fails_as_an_unanswered_dial),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").expect("a socket of the loopback");
    let unanswered = CString::new(format!(
        "udp/127.0.0.1:{}#iface=lo",
        silent.local_addr().expect("its address").port()
    ))
    .unwrap();
    let group = loopback_group();
    unsafe {
        assert_eq!(
            client_open_code(unanswered.as_c_str()),
            Z_ERR_TRANSPORT_RX_DURATION_EXPIRED,
            "CONTROL: nobody answers the socket"
        );
        assert_eq!(
            client_open_code(group.as_c_str()),
            Z_ERR_TRANSPORT_RX_DURATION_EXPIRED
        );
    }
    drop(silent);
}

/// The group joined from a connect locator, under `connect-joins-group` on.
#[cfg(all(feature = "connect-joins-group", feature = "config-policy"))]
mod joined {
    use std::ffi::{c_void, CStr};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[cfg(feature = "peer")]
    use wz_capi_pico::Z_CONFIG_LISTEN_KEY;
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
        z_closure_sample_move, z_config_loan_mut, z_config_move, z_congestion_control_t,
        z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_session_t, z_owned_slice_t,
        z_owned_subscriber_t, z_put, z_put_options_default, z_put_options_t, z_sample_payload,
        z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_slice_data,
        z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_subscriber_move,
        z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_MODE_KEY, Z_OK,
    };
    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

    use super::{config_of, loopback_group};

    /// How long the members are given to hear each other: a member's puts reach another once that
    /// one has taken its JOIN, which pico's preset sends every 2.5 s, so several intervals with room.
    const HEARD_WITHIN: Duration = Duration::from_secs(30);

    /// pico's `Z_CONGESTION_CONTROL_BLOCK`: a put that waits for the group's send place rather than
    /// being dropped while another holder has it.
    const CONGESTION_BLOCK: z_congestion_control_t = 1;

    /// What every member subscribes to.
    const EVERY_KEY: &CStr = c"demo/connect-group/**";

    /// The payloads heard by one member's subscriber, shared with its callback.
    type Heard = Mutex<Vec<Vec<u8>>>;

    unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let heard = &*(context as *const Heard);
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        if z_bytes_to_slice(z_sample_payload(sample), &mut slice) == Z_OK {
            let loaned = z_slice_loan(&slice);
            let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
            if !data.is_null() {
                if let Ok(mut heard) = heard.lock() {
                    heard.push(std::slice::from_raw_parts(data, len).to_vec());
                }
            }
            z_slice_drop(z_slice_move(&mut slice));
        }
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        drop(Arc::from_raw(context as *const Heard));
    }

    /// One session on the group: its subscriber to [`EVERY_KEY`], what it heard there, and the key and
    /// payload it puts.
    struct Member {
        session: z_owned_session_t,
        subscriber: z_owned_subscriber_t,
        heard: Arc<Heard>,
        key: &'static CStr,
        says: &'static CStr,
    }

    impl Member {
        /// Open a session from `entries`, under `connect-joins-group` on, and subscribe it to
        /// [`EVERY_KEY`].
        unsafe fn open(entries: &[(u8, &CStr)], key: &'static CStr, says: &'static CStr) -> Self {
            let mut cfg = config_of(entries);
            assert_eq!(
                wz_capi_pico::config_policy::zext_config_set_policy(
                    z_config_loan_mut(&mut cfg),
                    c"connect-joins-group".as_ptr(),
                    c"on".as_ptr(),
                ),
                Z_OK,
                "a build with the capability allows the policy on"
            );
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "the session of {entries:?} did not open on its group"
            );
            let heard = Arc::new(Heard::default());
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(on_sample),
                    Some(on_drop),
                    Arc::into_raw(Arc::clone(&heard)) as *mut c_void,
                ),
                Z_OK
            );
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, EVERY_KEY.as_ptr()), Z_OK);
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            Self {
                session,
                subscriber,
                heard,
                key,
                says,
            }
        }

        /// Put this member's payload on its key, waiting for the group's send place.
        unsafe fn put(&self) {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, self.key.as_ptr()), Z_OK);
            let mut payload = std::mem::zeroed();
            assert_eq!(
                z_bytes_copy_from_str(&mut payload, self.says.as_ptr()),
                Z_OK
            );
            let mut opts: z_put_options_t = std::mem::zeroed();
            z_put_options_default(&mut opts);
            opts.congestion_control = CONGESTION_BLOCK;
            assert_eq!(
                z_put(
                    z_session_loan(&self.session),
                    z_view_keyexpr_loan(&view),
                    z_bytes_move(&mut payload),
                    &opts,
                ),
                Z_OK,
                "a put of {:?} on its group",
                self.says
            );
        }

        /// Whether this member's subscriber heard `payload`.
        fn has_heard(&self, payload: &CStr) -> bool {
            self.heard
                .lock()
                .unwrap()
                .iter()
                .any(|heard| heard.as_slice() == payload.to_bytes())
        }

        /// Undeclare the subscriber and close the session.
        unsafe fn close(mut self) {
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber)),
                Z_OK
            );
            z_close(z_session_loan_mut(&mut self.session), std::ptr::null());
            z_session_drop(z_session_move(&mut self.session));
        }
    }

    /// Each member puts until every member has heard the payload of every other one.
    unsafe fn exchange(members: &[&Member]) {
        let deadline = Instant::now() + HEARD_WITHIN;
        let unheard = move || {
            members
                .iter()
                .flat_map(move |listener| {
                    members
                        .iter()
                        .filter(move |speaker| speaker.says != listener.says)
                        .filter(move |speaker| !listener.has_heard(speaker.says))
                        .map(move |speaker| (listener.says, speaker.says))
                })
                .collect::<Vec<_>>()
        };
        loop {
            let missing = unheard();
            if missing.is_empty() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "within {HEARD_WITHIN:?} on the group, these members (listener, speaker) did not hear \
                 each other: {missing:?}"
            );
            for member in members {
                member.put();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A client that connects to the group and a peer that listens on it hear each other's puts, the
    /// client under `connect-joins-group` on.
    #[cfg(feature = "peer")]
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn a_client_connecting_to_a_group_and_a_peer_listening_on_it_exchange_puts() {
        let _program = crate::programs::admit();
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_client_connecting_to_a_group_and_a_peer_listening_on_it_exchange_puts),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let group = loopback_group();
        unsafe {
            let peer = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"peer"),
                    (Z_CONFIG_LISTEN_KEY, group.as_c_str()),
                ],
                c"demo/connect-group/peer",
                c"from-the-listening-peer",
            );
            let client = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, group.as_c_str()),
                ],
                c"demo/connect-group/client",
                c"from-the-connecting-client",
            );
            exchange(&[&peer, &client]);
            client.close();
            peer.close();
        }
    }

    /// Two clients that both connect to the group hear each other's puts: neither listens, so the
    /// group each joined from its connect locator under `connect-joins-group` on is the only
    /// transport between them.
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn two_clients_connecting_to_one_group_exchange_puts() {
        let _program = crate::programs::admit();
        if enter_network(
            "multicast-loopback",
            &libtest_name!(two_clients_connecting_to_one_group_exchange_puts),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let group = loopback_group();
        unsafe {
            let first = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, group.as_c_str()),
                ],
                c"demo/connect-group/first",
                c"from-the-first-client",
            );
            let second = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, group.as_c_str()),
                ],
                c"demo/connect-group/second",
                c"from-the-second-client",
            );
            exchange(&[&first, &second]);
            second.close();
            first.close();
        }
    }
}
