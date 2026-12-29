// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `dtls/` link on the cooperative engine, reached through the exported `z_*` symbols as a C
//! program would reach it: a session listens on `dtls/<address>` with a pre-shared key its
//! endpoint states, a second dials it with the same key, and what each puts reaches the other over
//! the DTLS session. A dial of another key opens no session, and an endpoint that states no key is
//! refused at the open with pico's invalid-value code. A `tls/` endpoint whose transport is `dtls`
//! is that `dtls/` link, beside a `tls/` link of a key in the same session.
//!
//! RED reproduction: with the `dtls/` links left out of the session's links, a
//! `dtls/` endpoint is the host stack's `Unsupported` and the listener's `z_open` fails.

#[cfg(feature = "connectivity")]
use std::ffi::c_void;
#[cfg(feature = "connectivity")]
use std::sync::Mutex;

use wz_capi_pico::{ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY};
use wz_host_test_support::kept_port::KeptPort;
#[cfg(all(feature = "connectivity", feature = "config-policy"))]
use wz_host_test_support::socket_place::datagram_port_on_every_address;
use wz_host_test_support::socket_place::{datagram_port_at, own_address};

use crate::links::program_time::ProgramTime;
use crate::links::session::{a_put_reaches, config, value, while_time_passes, Opened, Subscriber};

/// The key both ends of the sessions that meet prove, as hex: 16 bytes.
const KEY: &str = "000102030405060708090a0b0c0d0e0f";

/// Another key of the same length.
const OTHER_KEY: &str = "f0e0d0c0b0a090807060504030201000";

/// The open of a session of the config `keys` on `time`.
fn open(time: &ProgramTime, keys: &[(u8, &str)]) -> Result<Opened, ZResult> {
    let entries: Vec<_> = keys.iter().map(|&(key, at)| (key, value(at))).collect();
    Opened::asked(config(time, &entries))
}

/// The session of an open that must open, and is `what`.
fn opened(open: Result<Opened, ZResult>, what: &str) -> Opened {
    open.unwrap_or_else(|code| panic!("{what} does not open: {code}"))
}

/// `dtls/<at>` with the key `key` named `wz-node`.
fn keyed(at: &str, key: &str) -> String {
    format!("dtls/{at}#psk={key};psk_identity=wz-node")
}

/// A session listening on a `dtls/` port the kernel chose, with [`KEY`], and where it listens.
fn listening(time: &ProgramTime) -> (Opened, String) {
    let address = own_address();
    let listen = keyed(&format!("{address}:0"), KEY);
    let session = opened(
        open(time, &[(Z_CONFIG_LISTEN_KEY, &listen)]),
        "the dtls/ listener",
    );
    (session, format!("{address}:{}", datagram_port_at(address)))
}

#[test]
fn a_dial_of_the_listeners_key_opens_a_session_that_carries_a_put_each_way() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (listener, at) = listening(&time);
    let listener_hears = Subscriber::of(&listener, c"demo/from/client");
    let client = opened(
        open(&time, &[(Z_CONFIG_CONNECT_KEY, &keyed(&at, KEY))]),
        "the dial over dtls/",
    );
    let client_hears = Subscriber::of(&client, c"demo/from/listener");
    a_put_reaches(&client, c"demo/from/client", &[&listener_hears]);
    a_put_reaches(&listener, c"demo/from/listener", &[&client_hears]);
}

/// The two ends of one link, as `z_link_src` and `z_link_dst` name them.
#[cfg(feature = "connectivity")]
type Ends = (String, String);

#[cfg(feature = "connectivity")]
unsafe extern "C" fn read_ends(
    link: *mut wz_capi_pico::connectivity::z_loaned_link_t,
    context: *mut c_void,
) {
    use wz_capi_pico::connectivity::{z_link_dst, z_link_src};
    use wz_capi_pico::{
        z_owned_string_t, z_string_data, z_string_drop, z_string_len, z_string_loan, z_string_move,
        Z_OK,
    };
    let [src, dst] = [z_link_src, z_link_dst].map(|end| {
        let mut out: z_owned_string_t = std::mem::zeroed();
        assert_eq!(end(link, &mut out), Z_OK);
        let string = z_string_loan(&out);
        let (data, len) = (z_string_data(string), z_string_len(string));
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len).to_vec();
        z_string_drop(z_string_move(&mut out));
        String::from_utf8(bytes).expect("a locator of UTF-8")
    });
    let read = &*context.cast::<Mutex<Vec<Ends>>>();
    read.lock().unwrap().push((src, dst));
}

/// The ends of the one link of `session`, once it holds it.
#[cfg(feature = "connectivity")]
fn ends_of(session: &Opened) -> Ends {
    use wz_capi_pico::connectivity::{
        z_closure_link, z_closure_link_move, z_info_links, z_owned_closure_link_t,
    };
    use wz_capi_pico::Z_OK;
    wz_host_test_support::stall::until("a link to come up", || {
        let read: Mutex<Vec<Ends>> = Mutex::new(Vec::new());
        // SAFETY: a local closure whose context outlives the walk, which consumes it.
        unsafe {
            let mut closure: z_owned_closure_link_t = std::mem::zeroed();
            let context = std::ptr::from_ref(&read).cast_mut().cast();
            assert_eq!(
                z_closure_link(&mut closure, Some(read_ends), None, context),
                Z_OK
            );
            assert_eq!(
                z_info_links(
                    session.loan(),
                    z_closure_link_move(&mut closure),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
        }
        read.into_inner().unwrap().pop()
    })
}

/// A dialled `dtls/` link names its own end by the address its datagrams leave from, though the
/// program stated none: the locator the listener names its peer by. Turned red by a dial that
/// leaves its socket on every address, whose end reads `0.0.0.0`.
#[cfg(feature = "connectivity")]
#[test]
fn a_dialled_link_names_the_address_it_sends_from() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (listener, at) = listening(&time);
    let client = opened(
        open(&time, &[(Z_CONFIG_CONNECT_KEY, &keyed(&at, KEY))]),
        "the dial over dtls/",
    );
    let (own, dialled) = ends_of(&client);
    let (_, seen) = ends_of(&listener);
    assert_eq!(dialled, format!("dtls/{at}"), "CONTROL: the end it dialled");
    assert_eq!(own, seen, "one end, one name");
}

/// The endpoint of one kind of link at an address.
#[cfg(all(feature = "connectivity", feature = "config-policy"))]
type Endpoint<'a> = &'a dyn Fn(&str) -> String;

/// A session listening on every address of the host at `endpoint`, on a port the kernel chose, and
/// that port.
#[cfg(all(feature = "connectivity", feature = "config-policy"))]
fn listening_everywhere(time: &ProgramTime, endpoint: Endpoint<'_>) -> (Opened, u16) {
    let mut cfg = config(
        time,
        &[(Z_CONFIG_LISTEN_KEY, value(&endpoint("0.0.0.0:0")))],
    );
    // SAFETY: the config made above, and C strings.
    let stated = unsafe {
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(&mut cfg),
            c"listen-port-zero".as_ptr(),
            c"on".as_ptr(),
        )
    };
    assert_eq!(stated, wz_capi_pico::Z_OK, "a port of 0 is listened on");
    let session = Opened::of(cfg, "the listener on every address");
    (session, datagram_port_on_every_address())
}

/// The addresses of the loopback a dial of this host reaches: one its routes answer from, and, where
/// the host's loopback is the whole of `127.0.0.0/8`, one they do not.
#[cfg(all(feature = "connectivity", feature = "config-policy"))]
const REACHED: &[&str] = if cfg!(target_os = "macos") {
    &["127.0.0.1"]
} else {
    &["127.0.0.1", "127.77.0.5"]
};

/// A `udp/` and a `dtls/` link accepted by a listener on every address name their own end by the
/// address their dial reached, the end the dial names the listener by, and go on naming it so once
/// messages went each way; and they answer from there, so a dial of an address the host's routes
/// would not answer from opens and carries. Turned red by a listener's link that names the end its
/// socket is bound to, `0.0.0.0`, or one that leaves the source of what it sends to the routes.
#[cfg(all(feature = "connectivity", feature = "config-policy"))]
#[test]
fn a_link_accepted_on_every_address_names_the_one_its_dial_reached() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let plain = |at: &str| format!("udp/{at}");
    let sealed = |at: &str| keyed(at, KEY);
    let kinds: [(&str, Endpoint<'_>); 2] = [("udp", &plain), ("dtls", &sealed)];
    let cases = kinds
        .into_iter()
        .flat_map(|(scheme, endpoint)| REACHED.iter().map(move |host| (scheme, endpoint, host)));
    for (scheme, endpoint, host) in cases {
        let (listener, port) = listening_everywhere(&time, endpoint);
        let listener_hears = Subscriber::of(&listener, c"demo/from/client");
        let reached = format!("{host}:{port}");
        // A dial nothing answers ends when its budget does.
        let client = opened(
            while_time_passes(&time, || {
                open(&time, &[(Z_CONFIG_CONNECT_KEY, &endpoint(&reached))])
            }),
            &format!("the dial of {scheme}/{reached}"),
        );
        let client_hears = Subscriber::of(&client, c"demo/from/listener");
        let named = format!("{scheme}/{reached}");
        let (own, dialled) = ends_of(&client);
        assert_eq!(dialled, named, "CONTROL: the end it dialled");
        assert_eq!(ends_of(&listener), (named.clone(), own.clone()), "{scheme}");
        a_put_reaches(&client, c"demo/from/client", &[&listener_hears]);
        a_put_reaches(&listener, c"demo/from/listener", &[&client_hears]);
        assert_eq!(
            ends_of(&listener),
            (named, own),
            "{scheme}: once it carried"
        );
    }
}

/// A dial of another key, and one of the listener's key by another name, end when their budget
/// does: a record sealed by a key the listener does not hold says nothing to it. Turned red by a
/// listener that takes a dial whatever key it proves, or a key whatever it is named.
#[test]
fn a_dial_of_another_key_or_another_name_does_not_open() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (_listener, at) = listening(&time);
    let dial = |key| open(&time, &[(Z_CONFIG_CONNECT_KEY, &keyed(&at, key))]);
    let refused = while_time_passes(&time, || dial(OTHER_KEY));
    assert!(refused.is_err(), "a dial of another key opened");
    let named = format!("dtls/{at}#psk={KEY};psk_identity=wz-other");
    let refused = while_time_passes(&time, || open(&time, &[(Z_CONFIG_CONNECT_KEY, &named)]));
    assert!(refused.is_err(), "a dial of another name opened");
    opened(dial(KEY), "CONTROL: the dial of the listener's key");
}

/// One session listens on a `tls/` endpoint of a key whose link is a stream and dials a `tls/`
/// endpoint of a key whose transport is `dtls`: each opens its own link, a second session's
/// stream dial reaches the first and the first's datagram dial reaches a `dtls/` listener, and a
/// put of the first is heard over each. Turned red by a transport read from the session rather
/// than the endpoint, or a `tls/` endpoint of the `dtls` transport dialled as a stream, which
/// the `dtls/` listener never answers.
#[test]
fn a_session_opens_a_stream_and_a_datagram_tls_endpoint_each_on_its_own_link() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let port = KeptPort::take();
    let (datagrams, datagrams_at) = listening(&time);
    let over_datagrams = Subscriber::of(&datagrams, c"demo/over/datagrams");

    let stream_at = format!(
        "tls/127.0.0.1:{}#psk={KEY};psk_identity=wz-node",
        port.port()
    );
    let both = opened(
        open(
            &time,
            &[
                (Z_CONFIG_MODE_KEY, "peer"),
                (Z_CONFIG_LISTEN_KEY, &format!("{stream_at};transport=tls")),
                (
                    Z_CONFIG_CONNECT_KEY,
                    &format!("tls/{datagrams_at}#psk={KEY};psk_identity=wz-node;transport=dtls"),
                ),
            ],
        ),
        "the session of both endpoints",
    );
    let stream = opened(
        open(&time, &[(Z_CONFIG_CONNECT_KEY, &stream_at)]),
        "the stream dial",
    );
    let over_stream = Subscriber::of(&stream, c"demo/over/stream");
    a_put_reaches(&both, c"demo/over/datagrams", &[&over_datagrams]);
    a_put_reaches(&both, c"demo/over/stream", &[&over_stream]);
}

/// A `dtls/` endpoint that states no key, or half of one, is refused at the open, a dial and a
/// listen alike, before any socket is bound.
#[test]
fn a_dtls_endpoint_of_no_key_refuses_the_open() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let address = own_address();
    for role in [Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY] {
        for endpoint in [
            format!("dtls/{address}:0"),
            format!("dtls/{address}:0#psk={KEY}"),
            format!("dtls/{address}:0#psk_identity=wz-node"),
        ] {
            assert_eq!(
                open(&time, &[(role, &endpoint)]).err(),
                Some(wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE),
                "{role}: {endpoint}"
            );
        }
    }
}
