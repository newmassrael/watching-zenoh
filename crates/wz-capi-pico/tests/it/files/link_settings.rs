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
use wz_host_test_support::free_port;

/// A loopback endpoint on `port`, as a config writes it.
#[cfg(feature = "link-tcp")]
fn loopback(port: u16) -> CString {
    CString::new(format!("tcp/127.0.0.1:{port}")).unwrap()
}

/// A statement of every member the session's, as the door's default writes it.
fn session_statement() -> zext_link_settings_t {
    // SAFETY: all-zero bytes are a statement, and the default writes within its size.
    unsafe {
        let mut settings: zext_link_settings_t = std::mem::zeroed();
        settings.struct_size = std::mem::size_of::<zext_link_settings_t>();
        zext_link_settings_default(&mut settings);
        settings
    }
}

/// A statement of `width` and `origin`, every other member the session's.
fn width_and_origin(width: zext_sn_resolution_t, origin: Option<u64>) -> zext_link_settings_t {
    let mut settings = session_statement();
    settings.sn_resolution = width;
    if let Some(origin) = origin {
        settings.initial_sn_stated = 1;
        settings.initial_sn = origin;
    }
    settings
}

/// State `settings` for the link to `locator` of `cfg`.
unsafe fn state_whole(
    cfg: &mut z_owned_config_t,
    locator: &CStr,
    settings: &zext_link_settings_t,
) -> i8 {
    zext_config_set_link_settings(z_config_loan_mut(cfg), locator.as_ptr(), settings)
}

/// State `width` and `origin` for the link to `locator` of `cfg`, every other member the
/// session's.
unsafe fn state_for(
    cfg: &mut z_owned_config_t,
    locator: &CStr,
    width: zext_sn_resolution_t,
    origin: Option<u64>,
) -> i8 {
    state_whole(cfg, locator, &width_and_origin(width, origin))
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

    /// An OPEN's `T` flag: the lease is in seconds.
    const FLAG_OPEN_SECONDS: u8 = 0x40;
    /// A JOIN's `T` flag: the lease is in seconds.
    #[cfg(all(feature = "app-transport", feature = "multicast-transport"))]
    const FLAG_JOIN_SECONDS: u8 = 0x20;
    /// The batch an INIT or a JOIN without `S` stands for.
    const PROTOCOL_DEFAULT_BATCH: u16 = u16::MAX;

    /// The batch an INIT or a JOIN states: the two bytes after its resolutions.
    fn batch_size(message: &[u8]) -> u16 {
        if message[0] & FLAG_SIZE == 0 {
            return PROTOCOL_DEFAULT_BATCH;
        }
        let at = past_zid(message) + 1;
        u16::from_le_bytes([message[at], message[at + 1]])
    }

    /// The lease an OPEN advertises, in milliseconds.
    fn open_lease_ms(message: &[u8]) -> u64 {
        assert_eq!(message[0] & 0x1F, MID_OPEN, "an OPEN: {message:02x?}");
        let mut at = 1;
        let lease = zint(message, &mut at);
        if message[0] & FLAG_OPEN_SECONDS != 0 {
            lease * 1_000
        } else {
            lease
        }
    }

    /// The batches of a stream that carry a keep-alive alone.
    fn keep_alives(stream: &[u8]) -> usize {
        batches(stream)
            .iter()
            .filter(|batch| batch.len() == 1 && batch[0] & 0x1F == MID_KEEP_ALIVE)
            .count()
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
        #[cfg(feature = "link-tcp")]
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
    #[cfg(feature = "link-tcp")]
    fn exchange(dialler: Stated, listener: Stated) -> (Read3, Read3) {
        let whole =
            |stated: Stated| stated.map(|(width, origin)| width_and_origin(width, Some(origin)));
        let (up, down, _) = exchange_whole(whole(dialler), whole(listener), Duration::ZERO);
        (up, down)
    }

    /// What the dialler and the listener sent, each read once its handshake and a frame are in,
    /// and the whole stream the dialler sent once the link has stood `hold` more: a listener on
    /// loopback stated `listener`, dialled through a relay by a session stated `dialler` for the
    /// relay's endpoint.
    #[cfg(feature = "link-tcp")]
    fn exchange_whole(
        dialler: Option<zext_link_settings_t>,
        listener: Option<zext_link_settings_t>,
        hold: Duration,
    ) -> (Read3, Read3, Vec<u8>) {
        let stated = |settings: Option<zext_link_settings_t>| {
            move |cfg: &mut z_owned_config_t, endpoint: &CStr| {
                if let Some(settings) = settings {
                    // SAFETY: a live config, its endpoint and a whole statement.
                    assert_eq!(unsafe { state_whole(cfg, endpoint, &settings) }, Z_OK);
                }
            }
        };
        exchange_configured(stated(dialler), stated(listener), hold)
    }

    /// [`exchange_whole`] of a dialler and a listener whose configs `dialler` and `listener`
    /// state what they will, each handed its config and the endpoint it dials or listens on.
    #[cfg(feature = "link-tcp")]
    fn exchange_configured(
        dialler: impl FnOnce(&mut z_owned_config_t, &CStr),
        listener: impl FnOnce(&mut z_owned_config_t, &CStr),
        hold: Duration,
    ) -> (Read3, Read3, Vec<u8>) {
        exchange_tailed(("", dialler), ("", listener), hold)
    }

    /// [`exchange_configured`] of a dialler and a listener whose endpoints are written with the
    /// config parts `dialler.0` and `listener.0` after their addresses (`#key=value;...`).
    #[cfg(feature = "link-tcp")]
    fn exchange_tailed(
        dialler: (&str, impl FnOnce(&mut z_owned_config_t, &CStr)),
        listener: (&str, impl FnOnce(&mut z_owned_config_t, &CStr)),
        hold: Duration,
    ) -> (Read3, Read3, Vec<u8>) {
        let ((dial_tail, dialler), (listen_tail, listener)) = (dialler, listener);
        let tailed = |endpoint: &CStr, tail: &str| {
            CString::new(format!("{}{tail}", endpoint.to_str().unwrap())).unwrap()
        };
        let port = free_port();
        let listen = tailed(loopback(port).as_c_str(), listen_tail);
        let relay = Relay::to(port);
        let dial = tailed(relay.at.as_c_str(), dial_tail);
        unsafe {
            let mut cfg = config_of(&[(Z_CONFIG_LISTEN_KEY, &listen)]);
            listener(&mut cfg, &listen);
            let mut listening: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut listening, z_config_move(&mut cfg), std::ptr::null()),
                Z_OK,
                "the listener opens"
            );
            let heard_by_listener = subscribe(&listening);
            let mut cfg = config_of(&[(Z_CONFIG_CONNECT_KEY, &dial)]);
            dialler(&mut cfg, &dial);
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
            std::thread::sleep(hold);
            let sent = relay.toward_listener.lock().unwrap().clone();
            close(dialling, heard_by_dialler);
            close(listening, heard_by_listener);
            relay.thread.join().expect("the relay ends");
            (read.0, read.1, sent)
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
    #[cfg(feature = "link-tcp")]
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
    #[cfg(feature = "link-tcp")]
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
    #[cfg(feature = "link-tcp")]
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

    /// A dialler that states a batch and a lease for its endpoint offers the batch in its InitSyn,
    /// is answered the smaller of its batch and the listener's, and advertises the lease in its
    /// OpenSyn; a listener that states nothing answers with the session's lease. Turned red by a
    /// link opened with the session's batch or lease where its endpoint states its own.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_dialled_link_offers_the_batch_and_lease_its_endpoint_states() {
        let _program = crate::programs::admit();
        let (control, _, _) = exchange_whole(None, None, Duration::ZERO);
        let session_batch = batch_size(&control.init);
        let session_lease = open_lease_ms(&control.open);
        let stated = zext_link_settings_t {
            batch_size: 1024,
            lease_ms: 4_500,
            ..session_statement()
        };
        assert!(
            session_batch > stated.batch_size && session_lease != stated.lease_ms,
            "CONTROL: the session's own differ from the statement's: {session_batch} {session_lease}"
        );
        let (up, down, _) = exchange_whole(Some(stated), None, Duration::ZERO);
        assert_eq!(
            batch_size(&up.init),
            1024,
            "the InitSyn offers the stated batch"
        );
        assert_eq!(
            batch_size(&down.init),
            1024,
            "the InitAck answers the smaller"
        );
        assert_eq!(
            open_lease_ms(&up.open),
            4_500,
            "the OpenSyn advertises the stated lease"
        );
        assert_eq!(open_lease_ms(&down.open), session_lease);
    }

    /// A link taken on a listener that states a batch and a lease answers the dialler's InitSyn
    /// with that batch and advertises that lease in its OpenAck. Turned red by an accepted link
    /// opened with the session's own.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_link_taken_on_a_listener_answers_with_the_batch_and_lease_it_states() {
        let _program = crate::programs::admit();
        let stated = zext_link_settings_t {
            batch_size: 1024,
            lease_ms: 4_500,
            ..session_statement()
        };
        let (up, down, _) = exchange_whole(None, Some(stated), Duration::ZERO);
        assert!(
            batch_size(&up.init) > 1024,
            "the dialler offers the session's"
        );
        assert_eq!(batch_size(&down.init), 1024);
        assert_eq!(open_lease_ms(&down.open), 4_500);
    }

    /// A link taken on a listener answers the node its InitSyn names by the statement made for
    /// that node: its InitAck offers the node's batch and its OpenAck advertises the node's lease,
    /// while a statement made for another node leaves the session's own. Turned red by a taken link
    /// that answers with the session's own, or by a statement read for any node.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_link_taken_on_a_listener_answers_a_node_by_the_statement_made_for_it() {
        use wz_capi_pico::link_settings::zext_config_set_node_settings;
        use wz_capi_pico::zid::z_id_t;
        use wz_capi_pico::Z_CONFIG_SESSION_ZID_KEY;
        let _program = crate::programs::admit();
        // The dialler's zid as its config names it, and the same node as the door takes it.
        const DIALLER_ZID: &CStr = c"01000000-0000-0000-0000-000000000000";
        let dialler = z_id_t {
            id: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let other = z_id_t {
            id: [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let stated = zext_link_settings_t {
            batch_size: 1024,
            lease_ms: 4_500,
            ..session_statement()
        };
        let answered = |node: z_id_t| {
            exchange_configured(
                |cfg, _| {
                    // SAFETY: a live config and a NUL-terminated value.
                    let named = unsafe {
                        zp_config_insert(
                            z_config_loan_mut(cfg),
                            Z_CONFIG_SESSION_ZID_KEY,
                            DIALLER_ZID.as_ptr(),
                        )
                    };
                    assert_eq!(named, Z_OK);
                },
                |cfg, _| {
                    // SAFETY: a live config, a whole zid and a whole statement.
                    let held = unsafe {
                        zext_config_set_node_settings(z_config_loan_mut(cfg), &node, &stated)
                    };
                    assert_eq!(held, Z_OK);
                },
                Duration::ZERO,
            )
        };
        let (_, down, _) = answered(dialler);
        assert_eq!(batch_size(&down.init), 1024);
        assert_eq!(open_lease_ms(&down.open), 4_500);
        let (_, control, _) = answered(other);
        assert!(
            batch_size(&control.init) > 1024,
            "CONTROL: another node's statement leaves the session's batch"
        );
        assert_ne!(open_lease_ms(&control.open), 4_500);
    }

    /// What the dialler and the listener sent in their handshakes, their endpoints written with
    /// the config parts `dial_tail` and `listen_tail`, nothing stated through the door.
    #[cfg(feature = "link-tcp")]
    fn exchange_written(dial_tail: &str, listen_tail: &str) -> (Read3, Read3) {
        let unstated = |_: &mut z_owned_config_t, _: &CStr| {};
        let (up, down, _) = exchange_tailed(
            (dial_tail, unstated),
            (listen_tail, unstated),
            Duration::ZERO,
        );
        (up, down)
    }

    /// The batch both sessions offer where no endpoint states one: the session's, which each
    /// side offers and the listener answers.
    #[cfg(feature = "link-tcp")]
    fn session_batch() -> u16 {
        let (up, down) = exchange_written("", "");
        assert_eq!(
            batch_size(&up.init),
            batch_size(&down.init),
            "both sessions offer the session's batch"
        );
        let batch = batch_size(&up.init);
        assert!(
            batch > 1024,
            "CONTROL: the session's batch is past the stated: {batch}"
        );
        batch
    }

    /// A dialled endpoint written with `#batch_size=1024` offers 1024 in its InitSyn, read off the
    /// bytes the relay carried, where the session offers its own; the listener, which states none
    /// and offers the session's, answers the smaller. Turned red by a dial that offers the
    /// session's batch where its endpoint states its own, or a key the open does not read.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_dialled_endpoint_offers_the_batch_its_config_part_states() {
        let _program = crate::programs::admit();
        session_batch();
        let (up, down) = exchange_written("#batch_size=1024", "");
        assert_eq!(up.init[0] & FLAG_ACK, 0, "the dialler's INIT is an InitSyn");
        assert_eq!(batch_size(&up.init), 1024, "the InitSyn offers the stated");
        assert_eq!(
            batch_size(&down.init),
            1024,
            "the InitAck answers the smaller"
        );
    }

    /// A link taken on a listener whose endpoint is written with `#batch_size=1024` answers the
    /// dialler's InitSyn with 1024, and the dialler, whose endpoint states none, offers the
    /// session's batch. Turned red by an accepted link that answers with the session's batch, or
    /// a listener endpoint whose batch is not read.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_link_taken_on_a_listener_answers_with_the_batch_its_config_part_states() {
        let _program = crate::programs::admit();
        let session = session_batch();
        let (up, down) = exchange_written("", "#batch_size=1024");
        assert_eq!(
            batch_size(&up.init),
            session,
            "the dialler offers the session's"
        );
        assert_eq!(
            down.init[0] & FLAG_ACK,
            FLAG_ACK,
            "the listener's INIT is an InitAck"
        );
        assert_eq!(batch_size(&down.init), 1024);
    }

    /// Two endpoints that each state a batch on their config part use the smaller, whichever
    /// side states it: each offers its own, and the listener answers the smaller of the two.
    /// Turned red by a negotiation that keeps the dialler's or the listener's whatever the other
    /// offers.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_smaller_of_two_stated_batches_is_the_one_both_use() {
        let _program = crate::programs::admit();
        let (up, down) = exchange_written("#batch_size=1024", "#batch_size=512");
        assert_eq!(batch_size(&up.init), 1024);
        assert_eq!(batch_size(&down.init), 512, "the listener's is the smaller");
        let (up, down) = exchange_written("#batch_size=512", "#batch_size=1024");
        assert_eq!(batch_size(&up.init), 512);
        assert_eq!(batch_size(&down.init), 512, "the dialler's is the smaller");
    }

    /// `z_open` refuses a batch an endpoint's config part states that it cannot honour, before
    /// anything is dialled, as it refuses any value of an endpoint its reader refuses: one past the
    /// session's batch, 0, and a value that is no `u16`. The endpoint the config dials sees no
    /// connection. Turned red by a value cut to the bound, or a refusal that lets the open dial.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn an_endpoint_batch_the_open_cannot_honour_dials_nothing() {
        let _program = crate::programs::admit();
        let past = u32::from(session_batch()) + 1;
        let peer = TcpListener::bind("127.0.0.1:0").expect("a listener");
        peer.set_nonblocking(true).unwrap();
        let port = peer.local_addr().unwrap().port();
        for tail in [
            format!("#batch_size={past}"),
            "#batch_size=70000".to_owned(),
            "#batch_size=0".to_owned(),
            "#batch_size=2k".to_owned(),
        ] {
            let dial = CString::new(format!("tcp/127.0.0.1:{port}{tail}")).unwrap();
            // SAFETY: a config of one NUL-terminated endpoint.
            let answer = unsafe { open_answer(config_of(&[(Z_CONFIG_CONNECT_KEY, &dial)])) };
            assert_eq!(
                answer,
                wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED,
                "{tail}"
            );
            assert!(
                matches!(peer.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
                "a refused open dials nothing: {tail}"
            );
        }
    }

    /// A statement made through the door for an endpoint whose config part states a batch is the
    /// one its link offers: the door's 512 over the config's 1024. Turned red by the config's
    /// batch read over the statement's.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_door_statement_keeps_its_batch_over_the_endpoints_config_part() {
        let _program = crate::programs::admit();
        let stated = zext_link_settings_t {
            batch_size: 512,
            ..session_statement()
        };
        let (up, _, _) = exchange_tailed(
            (
                "#batch_size=1024",
                |cfg: &mut z_owned_config_t, endpoint: &CStr| {
                    // SAFETY: a live config, its endpoint and a whole statement.
                    assert_eq!(unsafe { state_whole(cfg, endpoint, &stated) }, Z_OK);
                },
            ),
            ("", |_: &mut z_owned_config_t, _: &CStr| {}),
            Duration::ZERO,
        );
        assert_eq!(batch_size(&up.init), 512);
    }

    /// A link whose endpoint states more keep-alives in a lease sends them more often on an idle
    /// link than one that states only the lease. Turned red by a link that keeps the session's
    /// count where its endpoint states its own.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_link_sends_as_many_keep_alives_in_a_lease_as_its_endpoint_states() {
        let _program = crate::programs::admit();
        // One lease and a keep-alive every tenth of it, against the session's count of the same
        // lease; the listener's lease is longer, so the shorter is the one both adopt or own.
        let hold = Duration::from_millis(1_500);
        let lease = zext_link_settings_t {
            lease_ms: 1_000,
            ..session_statement()
        };
        let often = zext_link_settings_t {
            keep_alive: 10,
            ..lease
        };
        let (_, _, stated) = exchange_whole(Some(often), None, hold);
        let (_, _, control) = exchange_whole(Some(lease), None, hold);
        let (stated, control) = (keep_alives(&stated), keep_alives(&control));
        assert!(
            stated >= 7,
            "a keep-alive every 100 ms over 1.5 s: {stated}"
        );
        assert!(
            control < stated / 2,
            "CONTROL: the session's count sends fewer over the same lease: {control} against {stated}"
        );
    }

    /// `z_open` refuses a statement it cannot honour before anything is dialled: one for an
    /// endpoint the config does not name, and an origin past the session's ring where the
    /// statement leaves the width to the session. The endpoint the config dials sees no
    /// connection. Turned red by an open that dials and drops the statement.
    #[test]
    #[cfg(feature = "link-tcp")]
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

    /// A group joined over the program's transport, whose datagrams the program records: the
    /// group `GROUP` names, stated `settings` for its endpoint, its session's datagrams read
    /// until `done` holds of them, and what the program's `open` read of the group's binding.
    #[cfg(all(feature = "app-transport", feature = "multicast-transport"))]
    mod over_program {
        use std::ffi::CStr;
        use std::sync::{Arc, Mutex};
        use std::time::Instant;

        use wz_capi_pico::app_transport::{
            zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
            zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
            zext_transport_new, zext_transport_storage_t, zext_transport_t, ZEXT_LINK_CLOSED,
            ZEXT_LINK_GROUP, ZEXT_LINK_OK,
        };
        use wz_capi_pico::group_binding::{zext_group_binding_from_locator, zext_group_binding_t};
        use wz_capi_pico::link_settings::zext_link_settings_t;
        use wz_capi_pico::{
            z_config_loan_mut, z_config_move, z_open, z_owned_session_t, Z_CONFIG_LISTEN_KEY,
            Z_CONFIG_MODE_KEY, Z_OK,
        };

        use super::{close, config_of, state_whole, subscribe, WAIT_BOUND};

        /// The group, which the program carries. Synthetic.
        pub(super) const GROUP: &CStr = c"udp/239.7.7.9:7447#iface=lan9";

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

        /// The datagrams the session sent on the group once `done` holds of them, and what the
        /// program's `open` read of the group's binding.
        pub(super) fn joined(
            settings: &zext_link_settings_t,
            done: impl Fn(&[Vec<u8>]) -> bool,
        ) -> (Vec<Vec<u8>>, Option<(i8, String)>) {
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
                    datagram_facts: 0,
                    reserved: 0,
                };
                let mut transport: zext_owned_transport_t = std::mem::zeroed();
                assert_eq!(
                    zext_transport_new(
                        &mut transport,
                        Box::leak(Box::new(zext_transport_storage_t::new())),
                        &calls
                    ),
                    Z_OK
                );
                let mut cfg =
                    config_of(&[(Z_CONFIG_MODE_KEY, c"peer"), (Z_CONFIG_LISTEN_KEY, GROUP)]);
                assert_eq!(
                    zext_config_set_transport(
                        z_config_loan_mut(&mut cfg),
                        zext_transport_loan(&transport)
                    ),
                    Z_OK
                );
                assert_eq!(state_whole(&mut cfg, GROUP, settings), Z_OK);
                let mut session: z_owned_session_t = std::mem::zeroed();
                assert_eq!(
                    z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                    Z_OK,
                    "the group is joined over the program's transport"
                );
                let subscriber = subscribe(&session);
                let deadline = Instant::now() + WAIT_BOUND;
                let datagrams = loop {
                    let datagrams = sent.lock().unwrap().clone();
                    if done(&datagrams) {
                        break datagrams;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "the group's datagrams not in within {WAIT_BOUND:?}"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(5));
                };
                close(session, subscriber);
                zext_transport_drop(zext_transport_move(&mut transport));
                (datagrams, BOUND.lock().unwrap().take())
            }
        }
    }

    /// The JOINs among a group's datagrams.
    #[cfg(all(feature = "app-transport", feature = "multicast-transport"))]
    fn joins(datagrams: &[Vec<u8>]) -> Vec<&Vec<u8>> {
        datagrams
            .iter()
            .filter(|datagram| datagram.first().is_some_and(|h| h & 0x1F == MID_JOIN))
            .collect()
    }

    /// The lease a JOIN advertises, in milliseconds: the zint after its batch.
    #[cfg(all(feature = "app-transport", feature = "multicast-transport"))]
    fn join_lease_ms(join: &[u8]) -> u64 {
        let mut at = past_zid(join) + if join[0] & FLAG_SIZE != 0 { 3 } else { 0 };
        let lease = zint(join, &mut at);
        if join[0] & FLAG_JOIN_SECONDS != 0 {
            lease * 1_000
        } else {
            lease
        }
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
        let origin = 0x2A;
        let first_frame = |datagrams: &[Vec<u8>]| {
            datagrams
                .iter()
                .filter_map(|datagram| frame_sn(datagram))
                .find(|(_, reliable)| *reliable)
                .map(|(sn, _)| sn)
        };
        let (datagrams, bound) = over_program::joined(
            &width_and_origin(ZEXT_SN_RESOLUTION_BITS_16, Some(origin)),
            |datagrams| !joins(datagrams).is_empty() && first_frame(datagrams).is_some(),
        );
        let join = joins(&datagrams)[0];
        let first_frame_sn = first_frame(&datagrams).expect("a frame");

        assert_eq!(resolutions(join) & 0x03, 0x01, "the JOIN states 16 bits");
        let mut at = past_zid(join) + 3;
        let _lease = zint(join, &mut at);
        let reliable = zint(join, &mut at);
        let best_effort = zint(join, &mut at);
        assert!(
            (origin..origin + 8).contains(&reliable),
            "the JOIN's reliable next number counts from the origin: {reliable:#x}"
        );
        assert_eq!(best_effort, origin, "nothing was sent best effort");
        assert_eq!(
            first_frame_sn, origin,
            "the first frame is numbered from it"
        );
        assert_eq!(
            bound,
            Some((Z_OK, "lan9".to_owned())),
            "the program's open reads the group's binding by the session's reader"
        );
    }

    /// A group whose endpoint states a batch, a lease and a beacon interval beacons at that
    /// interval, each JOIN stating the batch and the lease, where the group's own beacons once in
    /// the same time. Turned red by a group opened with its profile's batch, lease or interval
    /// where its endpoint states its own.
    #[cfg(all(feature = "app-transport", feature = "multicast-transport"))]
    #[test]
    fn a_group_beacons_with_the_batch_lease_and_interval_its_endpoint_states() {
        let _program = crate::programs::admit();
        let window = Duration::from_millis(1_000);
        let beacons_for = |settings: &zext_link_settings_t| {
            let started = Instant::now();
            let (datagrams, _) = over_program::joined(settings, |datagrams| {
                !joins(datagrams).is_empty() && started.elapsed() >= window
            });
            datagrams
        };
        let control = beacons_for(&session_statement());
        let control_joins = joins(&control);
        let profile_batch = batch_size(control_joins[0]);
        let profile_lease = join_lease_ms(control_joins[0]);
        let stated = zext_link_settings_t {
            batch_size: 1024,
            lease_ms: 4_500,
            join_interval_ms: 100,
            ..session_statement()
        };
        assert!(
            profile_batch > stated.batch_size && profile_lease != stated.lease_ms,
            "CONTROL: the profile's own differ from the statement's: {profile_batch} {profile_lease}"
        );
        let beacons = beacons_for(&stated);
        let stated_joins = joins(&beacons);
        assert!(
            stated_joins.len() >= 5,
            "a JOIN every 100 ms over 1 s: {}",
            stated_joins.len()
        );
        assert!(
            control_joins.len() <= 2,
            "CONTROL: the profile's interval beacons once or twice in 1 s: {}",
            control_joins.len()
        );
        for join in stated_joins {
            assert_eq!(batch_size(join), 1024, "the JOIN states the batch");
            assert_eq!(join_lease_ms(join), 4_500, "the JOIN states the lease");
        }
    }

    /// One session over both stacks: it dials its peer over the program's transport, a bridge of
    /// the test's that carries each stream over a TCP connection of its own, and listens on the
    /// system's sockets as its endpoint states, where a third session dials it.
    #[cfg(feature = "app-transport")]
    #[cfg(feature = "link-tcp")]
    mod both_stacks {
        use std::collections::HashMap;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use wz_capi_pico::app_transport::{
            zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
            zext_loaned_transport_t, zext_owned_transport_t, zext_transport_drop,
            zext_transport_event, zext_transport_loan, zext_transport_move, zext_transport_new,
            zext_transport_received, zext_transport_storage_t, zext_transport_t, ZEXT_LINK_CLOSED,
            ZEXT_LINK_EVENT_CLOSED, ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL,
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
                    datagram_facts: 0,
                    reserved: 0,
                };
                let transport: *mut zext_owned_transport_t =
                    Box::into_raw(Box::new(std::mem::zeroed()));
                assert_eq!(
                    zext_transport_new(
                        transport,
                        Box::leak(Box::new(zext_transport_storage_t::new())),
                        &calls
                    ),
                    Z_OK
                );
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
