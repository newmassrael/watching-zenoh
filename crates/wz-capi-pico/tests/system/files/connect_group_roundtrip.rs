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

use std::ffi::CStr;

use wz_capi_pico::result::Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
    ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

/// A group of the loopback interface. Its port needs no choosing: each test here runs in a network
/// of its own ([`enter_network`]), where no other program holds one.
const LOOPBACK_GROUP: &CStr = c"udp/224.0.0.224:7447#iface=lo";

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
    // The network is this child's own, so the port is nobody else's.
    let silent = std::net::UdpSocket::bind("127.0.0.1:7448").expect("a socket of the loopback");
    unsafe {
        assert_eq!(
            client_open_code(c"udp/127.0.0.1:7448#iface=lo"),
            Z_ERR_TRANSPORT_RX_DURATION_EXPIRED,
            "CONTROL: nobody answers the socket"
        );
        assert_eq!(
            client_open_code(LOOPBACK_GROUP),
            Z_ERR_TRANSPORT_RX_DURATION_EXPIRED
        );
    }
    drop(silent);
}

/// The group joined from a connect locator, under `connect-joins-group` on.
#[cfg(all(feature = "connect-joins-group", feature = "config-policy"))]
mod joined {
    use std::collections::BTreeSet;
    use std::ffi::{c_void, CStr};
    use std::sync::{Arc, Mutex};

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
    use wz_host_test_support::stall;

    use super::{config_of, LOOPBACK_GROUP};

    /// pico's `Z_CONGESTION_CONTROL_BLOCK`: a put that waits for the group's send place rather than
    /// being dropped while another holder has it.
    const CONGESTION_BLOCK: z_congestion_control_t = 1;

    /// What every member subscribes to.
    const EVERY_KEY: &CStr = c"demo/connect-group/**";

    /// The payloads heard by one member's subscriber, shared with its callback.
    type Heard = Mutex<BTreeSet<Vec<u8>>>;

    unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let heard = &*(context as *const Heard);
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        if z_bytes_to_slice(z_sample_payload(sample), &mut slice) == Z_OK {
            let loaned = z_slice_loan(&slice);
            let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
            if !data.is_null() {
                if let Ok(mut heard) = heard.lock() {
                    heard.insert(std::slice::from_raw_parts(data, len).to_vec());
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
            self.heard.lock().unwrap().contains(payload.to_bytes())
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

    /// Both members put until each has heard the other's payload: a member's puts reach another
    /// once that one has taken its JOIN, so those before it go to nobody.
    unsafe fn exchange(one: &Member, other: &Member) {
        stall::until("each member to hear the other over the group", || {
            if one.has_heard(other.says) && other.has_heard(one.says) {
                return true;
            }
            one.put();
            other.put();
            false
        });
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
        unsafe {
            let peer = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"peer"),
                    (Z_CONFIG_LISTEN_KEY, LOOPBACK_GROUP),
                ],
                c"demo/connect-group/peer",
                c"from-the-listening-peer",
            );
            let client = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, LOOPBACK_GROUP),
                ],
                c"demo/connect-group/client",
                c"from-the-connecting-client",
            );
            exchange(&peer, &client);
            client.close();
            peer.close();
        }
    }

    /// The addresses a member's link gave, `(z_link_src, z_link_group)`, as a program reads them.
    #[cfg(all(feature = "peer", feature = "connectivity"))]
    unsafe extern "C" fn on_link(
        link: *mut wz_capi_pico::connectivity::z_loaned_link_t,
        context: *mut c_void,
    ) {
        use wz_capi_pico::connectivity::{z_link_group, z_link_src};
        use wz_capi_pico::{
            abi::z_owned_string_t, z_string_data, z_string_drop, z_string_len, z_string_loan,
            z_string_move,
        };
        let given = &*(context as *const Mutex<Vec<Vec<u8>>>);
        let mut src: z_owned_string_t = std::mem::zeroed();
        assert_eq!(z_link_src(link, &mut src), Z_OK);
        let mut group: z_owned_string_t = std::mem::zeroed();
        z_link_group(link, &mut group);
        for text in [&mut src, &mut group] {
            let (data, len) = (
                z_string_data(z_string_loan(text)),
                z_string_len(z_string_loan(text)),
            );
            given.lock().unwrap().push(if len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(data.cast::<u8>(), len).to_vec()
            });
            z_string_drop(z_string_move(text));
        }
    }

    /// Each address a group member's link gives, its source and its group, is one a session opens
    /// by: a peer that listens on it joins the group again and exchanges puts with the member that
    /// was asked. Turned red by an address that lacks the `#` its interface stands behind, whose
    /// open is refused, or by a link that names no group.
    #[cfg(all(feature = "peer", feature = "connectivity"))]
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn a_members_link_gives_addresses_that_open_its_group_again() {
        let _program = crate::programs::admit();
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_members_link_gives_addresses_that_open_its_group_again),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let listens = |at: &CStr, key: &'static CStr, says: &'static CStr| unsafe {
            Member::open(
                &[(Z_CONFIG_MODE_KEY, c"peer"), (Z_CONFIG_LISTEN_KEY, at)],
                key,
                says,
            )
        };
        unsafe {
            let asked = listens(
                LOOPBACK_GROUP,
                c"demo/connect-group/asked",
                c"from-the-asked",
            );
            let other = listens(
                LOOPBACK_GROUP,
                c"demo/connect-group/other",
                c"from-the-other",
            );
            exchange(&asked, &other);
            let given: Mutex<Vec<Vec<u8>>> = Mutex::default();
            let mut each = std::mem::zeroed();
            assert_eq!(
                wz_capi_pico::connectivity::z_closure_link(
                    &mut each,
                    Some(on_link),
                    None,
                    std::ptr::from_ref(&given).cast_mut().cast(),
                ),
                Z_OK
            );
            assert_eq!(
                wz_capi_pico::connectivity::z_info_links(
                    z_session_loan(&asked.session),
                    wz_capi_pico::connectivity::z_closure_link_move(&mut each),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            other.close();
            let given = given.into_inner().unwrap();
            assert_eq!(given.len(), 2, "one member, its source and its group");
            for (at, (key, says)) in given.iter().zip([
                (c"demo/connect-group/by-source", c"from-the-one-by-source"),
                (c"demo/connect-group/by-group", c"from-the-one-by-group"),
            ]) {
                let at = std::ffi::CString::new(at.as_slice()).expect("an address holds no NUL");
                let again = listens(&at, key, says);
                exchange(&asked, &again);
                again.close();
            }
            asked.close();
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
        unsafe {
            let first = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, LOOPBACK_GROUP),
                ],
                c"demo/connect-group/first",
                c"from-the-first-client",
            );
            let second = Member::open(
                &[
                    (Z_CONFIG_MODE_KEY, c"client"),
                    (Z_CONFIG_CONNECT_KEY, LOOPBACK_GROUP),
                ],
                c"demo/connect-group/second",
                c"from-the-second-client",
            );
            exchange(&first, &second);
            second.close();
            first.close();
        }
    }
}
