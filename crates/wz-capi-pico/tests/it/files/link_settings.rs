// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What one link states apart from its session (`zext_config_set_link_settings`), read on the wire:
//! the width of the sequence numbers the link offers in its Init, and the first sequence number it
//! announces in its Open and numbers its first frame with. Two sessions over loopback TCP, through
//! a relay that records what each sends, so what is compared is the bytes the peer reads and not a
//! value a session reports about itself. A group joined over the program's transport, whose
//! datagrams the program records, is held to the same for its JOIN and its first frame.
//!
//! zenoh's layouts: a stream batch is its two-byte little-endian length and its bytes; an INIT is
//! a header `|Z|S|A| INIT`, the version, a byte whose high nibble is the zid's length less one, the
//! zid and, when `S` is set, the resolutions (`|x|x|x|x|RID|FSN|`) and the batch size; an OPEN is
//! a header `|Z|T|A| OPEN`, the lease and the initial sequence number, each a zint; a FRAME's or a
//! FRAGMENT's sequence number follows its header; a JOIN is laid as an INIT up to the batch size,
//! then the lease and the next sequence numbers, reliable and best effort.
//!
//! The cooperative engine opens each link as stated; the tokio engine opens every link with the
//! session's own, so its `z_open` refuses a config that states one rather than open a link
//! otherwise than stated.
#![cfg(all(feature = "link-settings", feature = "peer"))]

use std::ffi::{CStr, CString};

use wz_capi_pico::link_settings::{
    zext_config_set_link_settings, zext_link_settings_default, zext_link_settings_t,
    zext_sn_resolution_t, ZEXT_SN_RESOLUTION_BITS_16,
};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_move, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

/// A loopback endpoint on `port`, as a config writes it.
fn loopback(port: u16) -> CString {
    CString::new(format!("tcp/127.0.0.1:{port}")).unwrap()
}

/// State `width` and `origin` for the link to `locator` of `cfg`, every other member the
/// session's.
unsafe fn state_for(
    cfg: &mut z_owned_config_t,
    locator: &CStr,
    width: zext_sn_resolution_t,
    origin: Option<u64>,
) -> i8 {
    let mut settings: zext_link_settings_t = std::mem::zeroed();
    settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
    zext_link_settings_default(&mut settings);
    settings.sn_resolution = width;
    if let Some(origin) = origin {
        settings.initial_sn_stated = 1;
        settings.initial_sn = origin;
    }
    zext_config_set_link_settings(z_config_loan_mut(cfg), locator.as_ptr(), &settings)
}

/// A config that holds `entries`.
unsafe fn config_of(entries: &[(u8, &CStr)]) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
            Z_OK
        );
    }
    cfg
}

/// The answer of `z_open` for `cfg`, the session closed again when it opened.
unsafe fn open_answer(mut cfg: z_owned_config_t) -> i8 {
    let mut session: z_owned_session_t = std::mem::zeroed();
    let code = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    if code == Z_OK {
        z_session_drop(z_session_move(&mut session));
    }
    code
}

/// The tokio engine opens every link with the session's width, origin and carrier, so a config
/// that states any link apart is refused at the open, a well-formed statement included. Turned
/// red by an engine that reads the statement and opens the link otherwise.
#[cfg(feature = "engine-tokio")]
#[test]
fn the_tokio_engine_refuses_a_link_stated_apart() {
    let _program = crate::programs::admit();
    let dial = loopback(free_port());
    unsafe {
        let mut cfg = config_of(&[(Z_CONFIG_CONNECT_KEY, &dial)]);
        assert_eq!(
            state_for(&mut cfg, &dial, ZEXT_SN_RESOLUTION_BITS_16, Some(1)),
            Z_OK
        );
        assert_eq!(open_answer(cfg), wz_capi_pico::result::ZEXT_ERR_UNSUPPORTED);
    }
}

#[cfg(not(feature = "engine-tokio"))]
mod cooperative {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use wz_capi_pico::{
        z_close, z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
        z_owned_subscriber_t, z_session_loan, z_session_loan_mut, z_subscriber_move,
        z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
        Z_CONFIG_LISTEN_KEY,
    };

    use wz_capi_pico::link_settings::{ZEXT_SN_RESOLUTION_BITS_8, ZEXT_SN_RESOLUTION_SESSION};

    use super::*;

    /// zenoh's transport message ids, the low five bits of a header.
    const MID_INIT: u8 = 0x01;
    const MID_OPEN: u8 = 0x02;
    const MID_KEEP_ALIVE: u8 = 0x04;
    const MID_FRAME: u8 = 0x05;
    const MID_FRAGMENT: u8 = 0x06;
    #[cfg(all(feature = "app-transport", feature = "multicast-transport"))]
    const MID_JOIN: u8 = 0x07;
    /// An INIT's or an OPEN's `A` flag: the answer, not the opening message.
    const FLAG_ACK: u8 = 0x20;
    /// An INIT's or a JOIN's `S` flag: the resolutions and the batch size follow the zid.
    const FLAG_SIZE: u8 = 0x40;
    /// A FRAME's or a FRAGMENT's `R` flag: the reliable channel.
    const FLAG_RELIABLE: u8 = 0x20;
    /// The resolutions an INIT without `S` stands for: 32 bits for both.
    const PROTOCOL_DEFAULT_RESOLUTIONS: u8 = 0x0A;
    /// How long a run waits for the frames it reads.
    const WAIT_BOUND: Duration = Duration::from_secs(10);

    /// A zint at `at`, which is moved past it.
    fn zint(bytes: &[u8], at: &mut usize) -> u64 {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = bytes[*at];
            *at += 1;
            value |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        value
    }

    /// The whole batches of a stream, each without its length.
    fn batches(stream: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let mut at = 0;
        while at + 2 <= stream.len() {
            let len = usize::from(u16::from_le_bytes([stream[at], stream[at + 1]]));
            if at + 2 + len > stream.len() {
                break;
            }
            out.push(&stream[at + 2..at + 2 + len]);
            at += 2 + len;
        }
        out
    }

    /// The place past an INIT's or a JOIN's zid.
    fn past_zid(message: &[u8]) -> usize {
        3 + usize::from(message[2] >> 4) + 1
    }

    /// The resolutions an INIT or a JOIN states.
    fn resolutions(message: &[u8]) -> u8 {
        if message[0] & FLAG_SIZE == 0 {
            return PROTOCOL_DEFAULT_RESOLUTIONS;
        }
        message[past_zid(message)]
    }

    /// The initial sequence number an OPEN announces: the zint after the lease.
    fn open_initial_sn(message: &[u8]) -> u64 {
        assert_eq!(message[0] & 0x1F, MID_OPEN, "an OPEN: {message:02x?}");
        let mut at = 1;
        let _lease = zint(message, &mut at);
        zint(message, &mut at)
    }

    /// The sequence number of the frame a batch carries, and whether it is reliable, past any
    /// keep-alive before it; `None` for a batch that carries no frame.
    fn frame_sn(batch: &[u8]) -> Option<(u64, bool)> {
        let mut at = 0;
        while at < batch.len() {
            let header = batch[at];
            match header & 0x1F {
                MID_KEEP_ALIVE if header & 0x80 == 0 => at += 1,
                MID_FRAME | MID_FRAGMENT => {
                    let mut sn_at = at + 1;
                    return Some((zint(batch, &mut sn_at), header & FLAG_RELIABLE != 0));
                }
                _ => return None,
            }
        }
        None
    }

    /// What a stream recorded once the session's handshake and a frame are in it: its INIT, its
    /// OPEN and the number of its first reliable frame.
    struct Read3 {
        init: Vec<u8>,
        open: Vec<u8>,
        first_frame_sn: u64,
    }

    /// The handshake and the first reliable frame of `stream`, when all are in it.
    fn read3(stream: &[u8]) -> Option<Read3> {
        let batches = batches(stream);
        let init = batches.first()?;
        let open = batches.get(1)?;
        let first_frame_sn = batches[2..]
            .iter()
            .filter_map(|batch| frame_sn(batch))
            .find(|(_, reliable)| *reliable)?
            .0;
        assert_eq!(init[0] & 0x1F, MID_INIT, "an INIT first: {init:02x?}");
        Some(Read3 {
            init: init.to_vec(),
            open: open.to_vec(),
            first_frame_sn,
        })
    }

    /// Copy what `from` sends to `to`, recording it, until either end closes.
    fn pump(mut from: TcpStream, mut to: TcpStream, seen: Arc<Mutex<Vec<u8>>>) {
        let mut buffer = [0u8; 4096];
        loop {
            let n = match from.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            seen.lock().unwrap().extend_from_slice(&buffer[..n]);
            if to.write_all(&buffer[..n]).is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Both);
        let _ = from.shutdown(Shutdown::Both);
    }

    /// A relay on a port of its own to the listener on `to`, recording each direction.
    struct Relay {
        at: CString,
        toward_listener: Arc<Mutex<Vec<u8>>>,
        toward_dialler: Arc<Mutex<Vec<u8>>>,
        thread: JoinHandle<()>,
    }

    impl Relay {
        fn to(to: u16) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a relay port");
            let at = loopback(listener.local_addr().unwrap().port());
            let toward_listener = Arc::new(Mutex::new(Vec::new()));
            let toward_dialler = Arc::new(Mutex::new(Vec::new()));
            let (up, down) = (Arc::clone(&toward_listener), Arc::clone(&toward_dialler));
            let thread = std::thread::spawn(move || {
                let Ok((dialler, _)) = listener.accept() else {
                    return;
                };
                let upstream = TcpStream::connect(("127.0.0.1", to)).expect("the listener");
                let (dialler_in, upstream_in) =
                    (dialler.try_clone().unwrap(), upstream.try_clone().unwrap());
                let back = std::thread::spawn(move || pump(upstream_in, dialler, down));
                pump(dialler_in, upstream, up);
                back.join().unwrap();
            });
            Self {
                at,
                toward_listener,
                toward_dialler,
                thread,
            }
        }
    }

    unsafe extern "C" fn ignore_sample(
        _sample: *const z_loaned_sample_t,
        _ctx: *mut std::ffi::c_void,
    ) {
    }

    /// A subscriber of `session`, whose declaration is a frame the session sends its peer.
    unsafe fn subscribe(session: &z_owned_session_t) -> z_owned_subscriber_t {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(ignore_sample),
                None,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut view, c"link-settings/**".as_ptr()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(session),
                &mut subscriber,
                z_view_keyexpr_loan(&view),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        subscriber
    }

    unsafe fn close(mut session: z_owned_session_t, mut subscriber: z_owned_subscriber_t) {
        let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }

    /// A width and an origin stated for one side's endpoint.
    type Stated = Option<(zext_sn_resolution_t, u64)>;

    /// What the dialler and the listener sent, each read once its handshake and a frame are in:
    /// a listener on loopback stated `listener`, dialled through a relay by a session stated
    /// `dialler` for the relay's endpoint.
    fn exchange(dialler: Stated, listener: Stated) -> (Read3, Read3) {
        let port = free_port();
        let listen = loopback(port);
        let relay = Relay::to(port);
        unsafe {
            let mut cfg = config_of(&[(Z_CONFIG_LISTEN_KEY, &listen)]);
            if let Some((width, origin)) = listener {
                assert_eq!(state_for(&mut cfg, &listen, width, Some(origin)), Z_OK);
            }
            let mut listening: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut listening, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "the listener opens"
            );
            let heard_by_listener = subscribe(&listening);
            let mut cfg = config_of(&[(Z_CONFIG_CONNECT_KEY, &relay.at)]);
            if let Some((width, origin)) = dialler {
                assert_eq!(state_for(&mut cfg, &relay.at, width, Some(origin)), Z_OK);
            }
            let mut dialling: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut dialling, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "the dialler opens through the relay"
            );
            let heard_by_dialler = subscribe(&dialling);
            let deadline = Instant::now() + WAIT_BOUND;
            let read = loop {
                let up = read3(&relay.toward_listener.lock().unwrap());
                let down = read3(&relay.toward_dialler.lock().unwrap());
                if let (Some(up), Some(down)) = (up, down) {
                    break (up, down);
                }
                assert!(
                    Instant::now() < deadline,
                    "no frame each way within {WAIT_BOUND:?}"
                );
                std::thread::sleep(Duration::from_millis(5));
            };
            close(dialling, heard_by_dialler);
            close(listening, heard_by_listener);
            relay.thread.join().expect("the relay ends");
            read
        }
    }

    /// The width code an INIT states for the build's `sn-resolution`.
    fn session_width_code() -> u8 {
        let stated = wz_session_core::policy::SessionPolicy::from_build().sn_resolution();
        match stated.id() {
            "bits-8" => 0x00,
            "bits-16" => 0x01,
            "bits-32" => 0x02,
            "bits-64" => 0x03,
            other => panic!("a width the declaration does not state: {other}"),
        }
    }

    /// A dialler that states 16 bits and an origin for its endpoint offers 16 bits in its InitSyn,
    /// is answered 16 bits by a listener of the session's width, announces the origin in its
    /// OpenSyn and numbers its first frame with it. Turned red by an open that offers the
    /// session's width, or derives the origin, for a link stated apart.
    #[test]
    fn a_dialled_link_offers_and_announces_what_its_endpoint_states() {
        let _program = crate::programs::admit();
        let origin = 0x1234;
        let (up, down) = exchange(Some((ZEXT_SN_RESOLUTION_BITS_16, origin)), None);
        assert_eq!(up.init[0] & FLAG_ACK, 0, "the dialler's INIT is an InitSyn");
        assert_eq!(resolutions(&up.init) & 0x03, 0x01, "16 bits offered");
        assert_eq!(resolutions(&down.init) & 0x03, 0x01, "16 bits answered");
        assert_eq!(up.open[0] & FLAG_ACK, 0, "the dialler's OPEN is an OpenSyn");
        assert_eq!(open_initial_sn(&up.open), origin);
        assert_eq!(
            up.first_frame_sn, origin,
            "the first frame is numbered from it"
        );
    }

    /// A listener that states 8 bits and an origin for its endpoint answers 8 bits to a dialler of
    /// the session's width, announces the origin in its OpenAck and numbers its first frame with
    /// it, a link taken on the listener being opened with its listener's statement; the dialler,
    /// which states nothing, offers the session's width. Turned red by an accepted link opened
    /// with the session's own, or a statement that reaches the other side's offer.
    #[test]
    fn a_link_taken_on_a_listener_is_opened_with_the_listeners_statement() {
        let _program = crate::programs::admit();
        let origin = 0x42;
        let (up, down) = exchange(None, Some((ZEXT_SN_RESOLUTION_BITS_8, origin)));
        assert_eq!(resolutions(&up.init) & 0x03, session_width_code());
        assert_eq!(
            down.init[0] & FLAG_ACK,
            FLAG_ACK,
            "the listener's INIT is an InitAck"
        );
        assert_eq!(resolutions(&down.init) & 0x03, 0x00, "8 bits answered");
        assert_eq!(
            down.open[0] & FLAG_ACK,
            FLAG_ACK,
            "the listener's OPEN is an OpenAck"
        );
        assert_eq!(open_initial_sn(&down.open), origin);
        assert_eq!(down.first_frame_sn, origin);
    }

    /// An origin the session's own width would hold, stated with a width a narrower peer
    /// narrows, is announced projected onto the negotiated ring, as zenoh projects its own.
    /// Turned red by an Open that announces a number past the ring its peer reads.
    #[test]
    fn an_origin_is_announced_on_the_ring_the_handshake_negotiated() {
        let _program = crate::programs::admit();
        let origin = 0x1234;
        let (up, down) = exchange(
            Some((ZEXT_SN_RESOLUTION_BITS_16, origin)),
            Some((ZEXT_SN_RESOLUTION_BITS_8, 0x11)),
        );
        assert_eq!(resolutions(&down.init) & 0x03, 0x00, "8 bits answered");
        assert_eq!(open_initial_sn(&up.open), origin & 0x7F);
        assert_eq!(up.first_frame_sn, origin & 0x7F);
        assert_eq!(open_initial_sn(&down.open), 0x11);
    }

    /// `z_open` refuses a statement it cannot honour before anything is dialled: one for an
    /// endpoint the config does not name, and an origin past the session's ring where the
    /// statement leaves the width to the session. The endpoint the config dials sees no
    /// connection. Turned red by an open that dials and drops the statement.
    #[test]
    fn an_open_that_cannot_honour_a_statement_dials_nothing() {
        let _program = crate::programs::admit();
        let peer = TcpListener::bind("127.0.0.1:0").expect("a listener");
        peer.set_nonblocking(true).unwrap();
        let dial = loopback(peer.local_addr().unwrap().port());
        let elsewhere = loopback(free_port());
        let session = wz_session_core::policy::SessionPolicy::from_build().sn_resolution();
        let past = wz_session_core::link_settings::ring_of(session) + 1;
        unsafe {
            let mut cfg = config_of(&[(Z_CONFIG_CONNECT_KEY, &dial)]);
            assert_eq!(
                state_for(&mut cfg, &elsewhere, ZEXT_SN_RESOLUTION_BITS_16, None),
                Z_OK
            );
            assert_eq!(
                open_answer(cfg),
                wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE
            );
            let mut cfg = config_of(&[(Z_CONFIG_CONNECT_KEY, &dial)]);
            assert_eq!(
                state_for(&mut cfg, &dial, ZEXT_SN_RESOLUTION_SESSION, Some(past)),
                Z_OK
            );
            assert_eq!(
                open_answer(cfg),
                wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE
            );
        }
        assert!(
            matches!(peer.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "a refused open dials nothing"
        );
    }

    /// A group joined over the program's transport with a width and an origin stated for its
    /// endpoint: its JOIN states the width and the origin as each channel's next number, and its
    /// first frame is numbered with it; the program's `open` of the group reads its binding with
    /// `zext_group_binding_from_locator`. Turned red by a group whose conduits start where the session would
    /// start them, or a binding door that cannot read the locator `open` is handed.
    #[cfg(all(feature = "app-transport", feature = "multicast-transport"))]
    #[test]
    fn a_group_joins_with_the_width_and_origin_its_endpoint_states() {
        let _program = crate::programs::admit();
        use wz_capi_pico::app_transport::{
            zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
            zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
            zext_transport_new, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_GROUP, ZEXT_LINK_OK,
        };
        use wz_capi_pico::group_binding::{zext_group_binding_from_locator, zext_group_binding_t};
        use wz_capi_pico::Z_CONFIG_MODE_KEY;

        /// The group, which the program carries. Synthetic.
        const GROUP: &CStr = c"udp/239.7.7.9:7447#iface=lan9";

        type Sent = Mutex<Vec<Vec<u8>>>;

        /// What the program's `open` read of the group's binding: the door's answer and the
        /// interface it named.
        static BOUND: Mutex<Option<(i8, String)>> = Mutex::new(None);

        unsafe extern "C" fn open(
            _context: *mut std::ffi::c_void,
            _link: zext_link_t,
            kind: zext_link_kind_t,
            locator: *const std::ffi::c_char,
        ) -> zext_link_result_t {
            if kind == ZEXT_LINK_GROUP {
                let mut binding: zext_group_binding_t = std::mem::zeroed();
                binding.struct_size = std::mem::size_of::<zext_group_binding_t>();
                let code = zext_group_binding_from_locator(&mut binding, locator);
                let named = if binding.iface.is_null() {
                    String::new()
                } else {
                    let bytes =
                        std::slice::from_raw_parts(binding.iface.cast::<u8>(), binding.iface_len);
                    String::from_utf8_lossy(bytes).into_owned()
                };
                *BOUND.lock().unwrap() = Some((code, named));
            }
            if kind == ZEXT_LINK_GROUP && CStr::from_ptr(locator) == GROUP {
                ZEXT_LINK_OK
            } else {
                ZEXT_LINK_CLOSED
            }
        }
        unsafe extern "C" fn send(
            context: *mut std::ffi::c_void,
            _link: zext_link_t,
            data: *const u8,
            len: usize,
            written: *mut usize,
        ) -> zext_link_result_t {
            let sent = &*(context as *const Sent);
            sent.lock()
                .unwrap()
                .push(std::slice::from_raw_parts(data, len).to_vec());
            *written = len;
            ZEXT_LINK_OK
        }
        unsafe extern "C" fn closed(_context: *mut std::ffi::c_void, _link: zext_link_t) {}
        unsafe extern "C" fn dropped(context: *mut std::ffi::c_void) {
            drop(Arc::from_raw(context as *const Sent));
        }

        let origin = 0x2A;
        let sent: Arc<Sent> = Arc::default();
        unsafe {
            let calls = zext_transport_t {
                struct_size: std::mem::size_of::<zext_transport_t>(),
                context: Arc::into_raw(Arc::clone(&sent)) as *mut std::ffi::c_void,
                open: Some(open),
                send: Some(send),
                close: Some(closed),
                drained: None,
                drop: Some(dropped),
            };
            let mut transport: zext_owned_transport_t = std::mem::zeroed();
            assert_eq!(zext_transport_new(&mut transport, &calls), Z_OK);
            let mut cfg = config_of(&[(Z_CONFIG_MODE_KEY, c"peer"), (Z_CONFIG_LISTEN_KEY, GROUP)]);
            assert_eq!(
                zext_config_set_transport(
                    z_config_loan_mut(&mut cfg),
                    zext_transport_loan(&transport)
                ),
                Z_OK
            );
            assert_eq!(
                state_for(&mut cfg, GROUP, ZEXT_SN_RESOLUTION_BITS_16, Some(origin)),
                Z_OK
            );
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "the group is joined over the program's transport"
            );
            let subscriber = subscribe(&session);
            let deadline = Instant::now() + WAIT_BOUND;
            let (join, first_frame_sn) = loop {
                let datagrams = sent.lock().unwrap().clone();
                let join = datagrams
                    .iter()
                    .find(|datagram| datagram.first().is_some_and(|h| h & 0x1F == MID_JOIN))
                    .cloned();
                let frame = datagrams
                    .iter()
                    .filter_map(|datagram| frame_sn(datagram))
                    .find(|(_, reliable)| *reliable);
                if let (Some(join), Some((sn, _))) = (join, frame) {
                    break (join, sn);
                }
                assert!(
                    Instant::now() < deadline,
                    "no JOIN and frame within {WAIT_BOUND:?}"
                );
                std::thread::sleep(Duration::from_millis(5));
            };
            close(session, subscriber);
            zext_transport_drop(zext_transport_move(&mut transport));

            assert_eq!(resolutions(&join) & 0x03, 0x01, "the JOIN states 16 bits");
            let mut at = past_zid(&join) + 3;
            let _lease = zint(&join, &mut at);
            let reliable = zint(&join, &mut at);
            let best_effort = zint(&join, &mut at);
            assert!(
                (origin..origin + 8).contains(&reliable),
                "the JOIN's reliable next number counts from the origin: {reliable:#x}"
            );
            assert_eq!(best_effort, origin, "nothing was sent best effort");
            assert_eq!(
                first_frame_sn, origin,
                "the first frame is numbered from it"
            );
        }
        assert_eq!(
            BOUND.lock().unwrap().clone(),
            Some((Z_OK, "lan9".to_owned())),
            "the program's open reads the group's binding by the session's reader"
        );
    }

    /// One session over both stacks: it dials its peer over the program's transport, a bridge of
    /// the test's that carries each stream over a TCP connection of its own, and listens on the
    /// system's sockets as its endpoint states, where a third session dials it.
    #[cfg(feature = "app-transport")]
    mod both_stacks {
        use std::collections::HashMap;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use wz_capi_pico::app_transport::{
            zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
            zext_loaned_transport_t, zext_owned_transport_t, zext_transport_drop,
            zext_transport_event, zext_transport_loan, zext_transport_move, zext_transport_new,
            zext_transport_received, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_EVENT_CLOSED,
            ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL,
        };
        use wz_capi_pico::link_settings::{zext_link_carrier_t, ZEXT_LINK_CARRIER_SYSTEM};
        use wz_capi_pico::result::ZEXT_ERR_LINK_FULL;
        use wz_capi_pico::{z_bytes_copy_from_str, z_bytes_move, z_put, Z_CONFIG_MODE_KEY};

        use super::*;

        /// The program's transport of the test: each stream it is asked to dial is a TCP
        /// connection, read by a thread of its own that hands what arrives to the transport.
        #[derive(Default)]
        struct Bridge {
            /// The loan of the transport, at the owned transport's stable address.
            loan: AtomicUsize,
            /// Each link's connection.
            streams: Mutex<HashMap<zext_link_t, TcpStream>>,
            /// What the session asked the program to open: the kind and the locator.
            asked: Mutex<Vec<(zext_link_kind_t, String)>>,
            /// The threads that read the connections.
            readers: Mutex<Vec<JoinHandle<()>>>,
        }

        impl Bridge {
            fn loan(&self) -> *const zext_loaned_transport_t {
                self.loan.load(Ordering::SeqCst) as *const zext_loaned_transport_t
            }
        }

        /// Hand what `stream`, the connection of `link`, reads to the transport until it ends,
        /// then tell the transport the link closed. A hand-over the link has no room for is made
        /// again once the session has read some of what it holds.
        fn read_into(bridge: Arc<Bridge>, link: zext_link_t, mut stream: TcpStream) {
            let mut buffer = [0u8; 512];
            loop {
                let n = match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                loop {
                    // SAFETY: the transport outlives its readers: the test joins them first.
                    let code = unsafe {
                        zext_transport_received(
                            bridge.loan(),
                            link,
                            buffer.as_ptr(),
                            n,
                            std::ptr::null(),
                        )
                    };
                    if code != ZEXT_ERR_LINK_FULL {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            // SAFETY: as above.
            let _ = unsafe { zext_transport_event(bridge.loan(), link, ZEXT_LINK_EVENT_CLOSED) };
        }

        unsafe extern "C" fn open(
            context: *mut std::ffi::c_void,
            link: zext_link_t,
            kind: zext_link_kind_t,
            locator: *const std::ffi::c_char,
        ) -> zext_link_result_t {
            let bridge = &*(context as *const Bridge);
            let locator = CStr::from_ptr(locator).to_string_lossy().into_owned();
            bridge.asked.lock().unwrap().push((kind, locator.clone()));
            let Some(address) = locator.strip_prefix("tcp/") else {
                return ZEXT_LINK_CLOSED;
            };
            if kind != ZEXT_LINK_STREAM_DIAL {
                return ZEXT_LINK_CLOSED;
            }
            let Ok(stream) = TcpStream::connect(address) else {
                return ZEXT_LINK_CLOSED;
            };
            let reading = stream.try_clone().unwrap();
            bridge.streams.lock().unwrap().insert(link, stream);
            Arc::increment_strong_count(context as *const Bridge);
            let shared = Arc::from_raw(context as *const Bridge);
            let reader = std::thread::spawn(move || read_into(shared, link, reading));
            bridge.readers.lock().unwrap().push(reader);
            ZEXT_LINK_OK
        }

        unsafe extern "C" fn send(
            context: *mut std::ffi::c_void,
            link: zext_link_t,
            data: *const u8,
            len: usize,
            written: *mut usize,
        ) -> zext_link_result_t {
            let bridge = &*(context as *const Bridge);
            let mut streams = bridge.streams.lock().unwrap();
            let Some(stream) = streams.get_mut(&link) else {
                return ZEXT_LINK_CLOSED;
            };
            if stream
                .write_all(std::slice::from_raw_parts(data, len))
                .is_err()
            {
                return ZEXT_LINK_CLOSED;
            }
            *written = len;
            ZEXT_LINK_OK
        }

        unsafe extern "C" fn close(context: *mut std::ffi::c_void, link: zext_link_t) {
            let bridge = &*(context as *const Bridge);
            if let Some(stream) = bridge.streams.lock().unwrap().remove(&link) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }

        unsafe extern "C" fn dropped(context: *mut std::ffi::c_void) {
            drop(Arc::from_raw(context as *const Bridge));
        }

        unsafe extern "C" fn count_sample(
            _sample: *const z_loaned_sample_t,
            context: *mut std::ffi::c_void,
        ) {
            (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
        }

        unsafe extern "C" fn drop_count(context: *mut std::ffi::c_void) {
            drop(Arc::from_raw(context as *const AtomicUsize));
        }

        /// A subscriber of `session` on `key` that counts what it is handed.
        unsafe fn count_on(
            session: &z_owned_session_t,
            key: &CStr,
        ) -> (Arc<AtomicUsize>, z_owned_subscriber_t) {
            let heard = Arc::new(AtomicUsize::new(0));
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(count_sample),
                    Some(drop_count),
                    Arc::into_raw(Arc::clone(&heard)) as *mut std::ffi::c_void,
                ),
                Z_OK
            );
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            (heard, subscriber)
        }

        /// Put on `key` of `session` until every one of `heard` has been handed a sample, as a
        /// subscriber's declaration takes a moment to reach the putting session.
        unsafe fn put_until_heard(session: &z_owned_session_t, key: &CStr, heard: &[&AtomicUsize]) {
            let deadline = Instant::now() + WAIT_BOUND;
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            while heard.iter().any(|heard| heard.load(Ordering::SeqCst) == 0) {
                let mut bytes = std::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut bytes, c"both".as_ptr()), Z_OK);
                let _ = z_put(
                    z_session_loan(session),
                    z_view_keyexpr_loan(&view),
                    z_bytes_move(&mut bytes),
                    std::ptr::null(),
                );
                assert!(
                    Instant::now() < deadline,
                    "{key:?} not heard within {WAIT_BOUND:?}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// A peer's config of `entries`, handed `transport` when there is one.
        unsafe fn peer_config(
            entries: &[(u8, &CStr)],
            transport: Option<*const zext_owned_transport_t>,
        ) -> z_owned_config_t {
            let mut with_mode = vec![(Z_CONFIG_MODE_KEY, c"peer")];
            with_mode.extend_from_slice(entries);
            let mut cfg = config_of(&with_mode);
            if let Some(transport) = transport {
                assert_eq!(
                    zext_config_set_transport(
                        z_config_loan_mut(&mut cfg),
                        zext_transport_loan(transport)
                    ),
                    Z_OK
                );
            }
            cfg
        }

        /// State `carrier` for the link to `locator` of `cfg`, every other member the session's.
        unsafe fn state_carrier(
            cfg: &mut z_owned_config_t,
            locator: &CStr,
            carrier: zext_link_carrier_t,
        ) -> i8 {
            let mut settings: zext_link_settings_t = std::mem::zeroed();
            settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
            zext_link_settings_default(&mut settings);
            settings.carrier = carrier;
            zext_config_set_link_settings(z_config_loan_mut(cfg), locator.as_ptr(), &settings)
        }

        /// The session `cfg` opens.
        unsafe fn opened(mut cfg: z_owned_config_t, what: &str) -> z_owned_session_t {
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "{what} opens"
            );
            session
        }

        /// One session dials its peer over the program's transport and listens on the system's
        /// sockets, as its listening endpoint states, where a third session dials it: samples
        /// pass both ways over each of its two links, and the program was asked to dial the one
        /// link and to listen on nothing. Turned red by an open refused for links on both stacks,
        /// a listener opened over the program's transport (which the bridge refuses, failing the
        /// open), or a wait over both stacks that misses the program's input.
        #[test]
        fn one_session_dials_over_the_programs_transport_and_listens_on_the_systems_sockets() {
            let _program = crate::programs::admit();
            let (peer_at, own_at) = (loopback(free_port()), loopback(free_port()));
            let bridge = Arc::new(Bridge::default());
            unsafe {
                let calls = zext_transport_t {
                    struct_size: std::mem::size_of::<zext_transport_t>(),
                    context: Arc::into_raw(Arc::clone(&bridge)) as *mut std::ffi::c_void,
                    open: Some(open),
                    send: Some(send),
                    close: Some(close),
                    drained: None,
                    drop: Some(dropped),
                };
                let transport: *mut zext_owned_transport_t =
                    Box::into_raw(Box::new(std::mem::zeroed()));
                assert_eq!(zext_transport_new(transport, &calls), Z_OK);
                bridge
                    .loan
                    .store(zext_transport_loan(transport) as usize, Ordering::SeqCst);

                let far = opened(
                    peer_config(&[(Z_CONFIG_LISTEN_KEY, &peer_at)], None),
                    "the peer on the system's sockets",
                );
                let mut cfg = peer_config(
                    &[
                        (Z_CONFIG_CONNECT_KEY, &peer_at),
                        (Z_CONFIG_LISTEN_KEY, &own_at),
                    ],
                    Some(transport.cast_const()),
                );
                assert_eq!(
                    state_carrier(&mut cfg, &own_at, ZEXT_LINK_CARRIER_SYSTEM),
                    Z_OK
                );
                let both = opened(cfg, "the session over both stacks");
                let near = opened(
                    peer_config(&[(Z_CONFIG_CONNECT_KEY, &own_at)], None),
                    "the session that dials its listener",
                );

                let (far_heard, far_sub) = count_on(&far, c"two-stacks/from-both");
                let (near_heard, near_sub) = count_on(&near, c"two-stacks/from-both");
                let (heard_far, from_far) = count_on(&both, c"two-stacks/from-far");
                let (heard_near, mut from_near) = count_on(&both, c"two-stacks/from-near");
                put_until_heard(&both, c"two-stacks/from-both", &[&*far_heard, &*near_heard]);
                put_until_heard(&far, c"two-stacks/from-far", &[&*heard_far]);
                put_until_heard(&near, c"two-stacks/from-near", &[&*heard_near]);

                let asked = bridge.asked.lock().unwrap().clone();
                let dialled = peer_at.to_str().unwrap();
                assert!(
                    !asked.is_empty()
                        && asked
                            .iter()
                            .all(|(kind, at)| *kind == ZEXT_LINK_STREAM_DIAL && at == dialled),
                    "the program was asked to dial its peer and nothing else: {asked:?}"
                );

                super::close(near, near_sub);
                let _ = z_undeclare_subscriber(z_subscriber_move(&mut from_near));
                super::close(both, from_far);
                let readers: Vec<_> = bridge.readers.lock().unwrap().drain(..).collect();
                for reader in readers {
                    reader.join().expect("a reader of the bridge");
                }
                zext_transport_drop(zext_transport_move(transport));
                drop(Box::from_raw(transport));
                super::close(far, far_sub);
            }
        }
    }
}
