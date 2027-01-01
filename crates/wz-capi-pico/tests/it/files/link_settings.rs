// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What one link states apart from its session (`zext_config_set_link_settings`), read on the wire:
//! the width of the sequence numbers the link offers in its Init, and the first sequence number it
//! announces in its Open and numbers its first frame with. Two sessions of the simulated world
//! (`crate::world`) over streams of the program's transport, which records what each sends, so what
//! is compared is the bytes the peer reads and not a value a session reports about itself. A group
//! joined over the program's transport, whose datagrams the program records, is held to the same for
//! its JOIN and its first frame. The readers of the bytes are `crate::wire`'s. The session whose
//! links ride both stacks is `tests/system/files/link_settings.rs`'s.
//!
//! The cooperative engine opens each link as stated; the tokio engine opens every link with the
//! session's own, so its `z_open` refuses a config that states one rather than open a link
//! otherwise than stated.
#![cfg(feature = "link-settings")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{CStr, CString};

use wz_capi_pico::link_settings::{
    zext_config_set_link_settings, zext_link_settings_default, zext_link_settings_t,
    zext_sn_resolution_t, ZEXT_SN_RESOLUTION_BITS_16,
};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, z_owned_session_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_OK,
};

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

mod cooperative {
    use std::sync::Arc;

    use wz_capi_pico::link_settings::{ZEXT_SN_RESOLUTION_BITS_8, ZEXT_SN_RESOLUTION_SESSION};
    use wz_capi_pico::{
        z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
        z_owned_subscriber_t, z_session_loan, z_subscriber_move, z_undeclare_subscriber,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, Z_CONFIG_LISTEN_KEY,
    };

    use super::*;
    use crate::streams::Streams;
    use crate::wire::{
        batch_size, frame_sn, join_numbers, joins, keep_alives, open_initial_sn, open_lease_ms,
        resolutions, session_width_code, Handshake, FLAG_ACK,
    };
    use crate::world::{Node, World};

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
    unsafe fn close(world: &World, node: Node, mut subscriber: z_owned_subscriber_t) {
        let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        world.close(node);
    }

    /// The endpoint `Streams::LOCATOR` written with the config part `tail` (`#key=value;...`).
    #[cfg(feature = "link-tcp")]
    fn tailed(tail: &str) -> CString {
        let at = Streams::LOCATOR.to_str().expect("a locator");
        CString::new(format!("{at}{tail}")).expect("an endpoint")
    }

    /// The first reliable frame's number of `side`, whose exchange waited for it.
    fn first_frame_sn(side: &Handshake) -> u64 {
        side.first_frame_sn.expect("a frame was waited for")
    }

    /// A width and an origin stated for one side's endpoint.
    type Stated = Option<(zext_sn_resolution_t, u64)>;

    /// One end of a link of the streams: its session, the subscriber whose declaration is its first
    /// frame, and its index among the sessions of the streams, which record it.
    #[cfg(feature = "link-tcp")]
    struct End {
        node: Node,
        subscriber: z_owned_subscriber_t,
        session: usize,
    }

    #[cfg(feature = "link-tcp")]
    impl End {
        /// Open the session that holds the streams' locator, written with the config part `tail`,
        /// under `key`, its config stating what `state` states of that endpoint.
        fn open(
            world: &World,
            streams: &Arc<Streams>,
            key: u8,
            tail: &str,
            state: impl FnOnce(&mut z_owned_config_t, &CStr),
        ) -> Self {
            let endpoint = tailed(tail);
            let session = streams.next_session();
            streams.record_next();
            // SAFETY: a config made here, which the open consumes.
            unsafe {
                let mut cfg = config_of(&[(key, &endpoint)]);
                state(&mut cfg, &endpoint);
                streams.carry(&mut cfg);
                let node = world.open(&mut cfg).expect("the session opens");
                let subscriber = subscribe(&node);
                Self {
                    node,
                    subscriber,
                    session,
                }
            }
        }

        /// The stream it sent so far.
        fn sent(&self, streams: &Streams) -> Vec<u8> {
            streams.sent_by(self.session).concat()
        }

        fn close(self, world: &World) {
            // SAFETY: the subscriber is let go of once, before its session.
            unsafe { close(world, self.node, self.subscriber) };
        }
    }

    /// What the dialler and the listener sent, each read once its handshake and a frame are in:
    /// a listener stated `listener`, dialled by a session stated `dialler`, each for its endpoint.
    #[cfg(feature = "link-tcp")]
    fn exchange(dialler: Stated, listener: Stated) -> (Handshake, Handshake) {
        let whole =
            |stated: Stated| stated.map(|(width, origin)| width_and_origin(width, Some(origin)));
        exchange_whole(whole(dialler), whole(listener))
    }

    /// The statement `settings` made for a side's endpoint, none where it is `None`.
    #[cfg(feature = "link-tcp")]
    fn stating(
        settings: Option<zext_link_settings_t>,
    ) -> impl FnOnce(&mut z_owned_config_t, &CStr) {
        move |cfg, endpoint| {
            if let Some(settings) = settings {
                // SAFETY: a live config, its endpoint and a whole statement.
                assert_eq!(unsafe { state_whole(cfg, endpoint, &settings) }, Z_OK);
            }
        }
    }

    /// [`exchange`] of two whole statements.
    #[cfg(feature = "link-tcp")]
    fn exchange_whole(
        dialler: Option<zext_link_settings_t>,
        listener: Option<zext_link_settings_t>,
    ) -> (Handshake, Handshake) {
        exchange_configured(stating(dialler), stating(listener))
    }

    /// [`exchange_whole`] of a dialler and a listener whose configs `dialler` and `listener`
    /// state what they will, each handed its config and the endpoint it dials or listens on.
    #[cfg(feature = "link-tcp")]
    fn exchange_configured(
        dialler: impl FnOnce(&mut z_owned_config_t, &CStr),
        listener: impl FnOnce(&mut z_owned_config_t, &CStr),
    ) -> (Handshake, Handshake) {
        let (up, down, _) = exchange_tailed(("", dialler), ("", listener), 0);
        (up, down)
    }

    /// [`exchange_configured`] of a dialler and a listener whose endpoints are written with the
    /// config parts `dialler.0` and `listener.0` after their addresses, and the keep-alives the
    /// dialler sent in `idle_ms` of the program's time once its link had nothing more to carry.
    #[cfg(feature = "link-tcp")]
    fn exchange_tailed(
        dialler: (&str, impl FnOnce(&mut z_owned_config_t, &CStr)),
        listener: (&str, impl FnOnce(&mut z_owned_config_t, &CStr)),
        idle_ms: u64,
    ) -> (Handshake, Handshake, usize) {
        let ((dial_tail, dialler), (listen_tail, listener)) = (dialler, listener);
        let world = World::new();
        let streams = Streams::new();
        let listening = End::open(&world, &streams, Z_CONFIG_LISTEN_KEY, listen_tail, listener);
        let dialling = End::open(&world, &streams, Z_CONFIG_CONNECT_KEY, dial_tail, dialler);
        let whole = |end: &End| {
            Handshake::read(&end.sent(&streams)).filter(|side| side.first_frame_sn.is_some())
        };
        world.until("a handshake and a frame each way", || {
            whole(&dialling).is_some() && whole(&listening).is_some()
        });
        let (up, down) = (whole(&dialling), whole(&listening));
        let before = keep_alives(&dialling.sent(&streams));
        world.for_ms(idle_ms);
        let idle = keep_alives(&dialling.sent(&streams)) - before;
        dialling.close(&world);
        listening.close(&world);
        (up.expect("it was read"), down.expect("it was read"), idle)
    }

    /// What `z_open` answers `cfg`, and the dials it made of the streams' locator, where nobody
    /// listens. The world's program drives its sessions, whose open returns before its links and
    /// so opens though its dial was refused: a config the open takes is told by its dial, one it
    /// refuses by its code.
    #[cfg(feature = "link-tcp")]
    fn opening_alone(mut cfg: z_owned_config_t) -> (i8, usize) {
        let world = World::new();
        let streams = Streams::new();
        let session = streams.next_session();
        // SAFETY: a config made by the caller, which the open consumes.
        let answer = unsafe {
            streams.carry(&mut cfg);
            world.open(&mut cfg)
        };
        let dials = streams.dials(session, Streams::LOCATOR).len();
        let code = match answer {
            Ok(node) => {
                world.close(node);
                Z_OK
            }
            Err(code) => code,
        };
        (code, dials)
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
            first_frame_sn(&up),
            origin,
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
        assert_eq!(first_frame_sn(&down), origin);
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
        assert_eq!(first_frame_sn(&up), origin & 0x7F);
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
        let (control, _) = exchange_whole(None, None);
        let session_batch = batch_size(&control.init);
        let session_lease = open_lease_ms(&control.open);
        let stated = zext_link_settings_t {
            batch_size: 1024,
            lease_ms: 4_500,
            ..session_statement()
        };
        assert!(
            session_batch > stated.batch_size && session_lease != u64::from(stated.lease_ms),
            "CONTROL: the session's own differ from the statement's: {session_batch} {session_lease}"
        );
        let (up, down) = exchange_whole(Some(stated), None);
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
        let (up, down) = exchange_whole(None, Some(stated));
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
            )
        };
        let (_, down) = answered(dialler);
        assert_eq!(batch_size(&down.init), 1024);
        assert_eq!(open_lease_ms(&down.open), 4_500);
        let (_, control) = answered(other);
        assert!(
            batch_size(&control.init) > 1024,
            "CONTROL: another node's statement leaves the session's batch"
        );
        assert_ne!(open_lease_ms(&control.open), 4_500);
    }

    /// What the dialler and the listener sent in their handshakes, their endpoints written with
    /// the config parts `dial_tail` and `listen_tail`, nothing stated through the door.
    #[cfg(feature = "link-tcp")]
    fn exchange_written(dial_tail: &str, listen_tail: &str) -> (Handshake, Handshake) {
        let unstated = |_: &mut z_owned_config_t, _: &CStr| {};
        let (up, down, _) = exchange_tailed((dial_tail, unstated), (listen_tail, unstated), 0);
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
    /// bytes it hands its transport, where the session offers its own; the listener, which states none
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
    /// session's batch, 0, a value that is no `u16`, and a word for its batching that is none. The
    /// CONTROL is the same endpoint with none
    /// stated, which is dialled. Turned red by a value cut to the bound, or a refusal that lets the
    /// open dial or answer that it opened.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn an_endpoint_batch_the_open_cannot_honour_dials_nothing() {
        use wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED;

        let _program = crate::programs::admit();
        // SAFETY: a config of one NUL-terminated endpoint.
        let dialling = |tail: &str| unsafe {
            opening_alone(config_of(&[(Z_CONFIG_CONNECT_KEY, &tailed(tail))]))
        };
        let (_, dials) = dialling("");
        assert!(dials > 0, "CONTROL: an endpoint it takes is dialled");
        let past = format!("#batch_size={}", u32::from(session_batch()) + 1);
        for tail in [
            &past,
            "#batch_size=70000",
            "#batch_size=0",
            "#batch_size=2k",
            "#batching=on",
        ] {
            assert_eq!(
                dialling(tail),
                (Z_ERR_TRANSPORT_OPEN_FAILED, 0),
                "the answer and the dials of {tail}"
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
            ("#batch_size=1024", stating(Some(stated))),
            ("", stating(None)),
            0,
        );
        assert_eq!(batch_size(&up.init), 512);
    }

    /// A link whose endpoint states more keep-alives in a lease sends them more often on an idle
    /// link than one that states only the lease: one every tenth of its second, where the session's
    /// count sends fewer over the same lease. Turned red by a link that keeps the session's count
    /// where its endpoint states its own.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_link_sends_as_many_keep_alives_in_a_lease_as_its_endpoint_states() {
        let _program = crate::programs::admit();
        /// The time a link stands idle: a lease and a half.
        const IDLE_MS: u64 = 1_500;
        let lease = zext_link_settings_t {
            lease_ms: 1_000,
            ..session_statement()
        };
        let often = zext_link_settings_t {
            keep_alive: 10,
            ..lease
        };
        let idle = |settings| {
            let ends = (("", stating(Some(settings))), ("", stating(None)));
            exchange_tailed(ends.0, ends.1, IDLE_MS).2
        };
        let (stated, control) = (idle(often), idle(lease));
        // One each 100 ms, of which a turn of the world may put the last past the time read.
        assert!(
            (14..=15).contains(&stated),
            "a keep-alive every 100 ms over 1.5 s: {stated}"
        );
        assert!(
            control > 0 && control < stated / 2,
            "CONTROL: the session's count sends fewer over the same lease: {control} against {stated}"
        );
    }

    /// `z_open` refuses a statement it cannot honour before anything is dialled: one for an
    /// endpoint the config does not name, and an origin past the session's ring where the
    /// statement leaves the width to the session. The CONTROL is the same statement for the
    /// endpoint the config names, which is dialled. Turned red by an open that dials and drops the
    /// statement.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn an_open_that_cannot_honour_a_statement_dials_nothing() {
        use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;

        let _program = crate::programs::admit();
        let session = wz_session_core::policy::SessionPolicy::from_build().sn_resolution();
        let past = wz_session_core::link_settings::ring_of(session) + 1;
        // SAFETY: a config made here, NUL-terminated endpoints.
        let stating = |at: &CStr, width, origin| unsafe {
            let mut cfg = config_of(&[(Z_CONFIG_CONNECT_KEY, Streams::LOCATOR)]);
            assert_eq!(state_for(&mut cfg, at, width, origin), Z_OK);
            opening_alone(cfg)
        };
        let (_, dials) = stating(Streams::LOCATOR, ZEXT_SN_RESOLUTION_BITS_16, None);
        assert!(dials > 0, "CONTROL: a statement it honours is dialled");
        assert_eq!(
            stating(&Streams::at(7448), ZEXT_SN_RESOLUTION_BITS_16, None),
            (Z_ERR_CONFIG_INVALID_VALUE, 0),
            "an endpoint the config does not name"
        );
        assert_eq!(
            stating(Streams::LOCATOR, ZEXT_SN_RESOLUTION_SESSION, Some(past)),
            (Z_ERR_CONFIG_INVALID_VALUE, 0),
            "an origin past the session's ring"
        );
    }

    /// A group joined over the program's transport, whose datagrams the program records: the
    /// group `GROUP` names, stated `settings` for its endpoint, its session of the simulated
    /// world's datagrams read until `done` holds of them, and what the program's `open` read of the group's binding.
    #[cfg(feature = "multicast-transport")]
    mod over_program {
        use std::ffi::CStr;
        use std::sync::{Arc, Mutex};

        use wz_capi_pico::app_transport::{
            zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
            zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
            zext_transport_new_in, zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED,
            ZEXT_LINK_GROUP, ZEXT_LINK_OK,
        };
        use wz_capi_pico::group_binding::{zext_group_binding_from_locator, zext_group_binding_t};
        use wz_capi_pico::link_settings::zext_link_settings_t;
        use wz_capi_pico::{
            z_config_loan_mut, z_owned_config_t, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
        };
        use wz_host_test_support::program_storage::ProgramStorage;

        use super::{close, config_of, state_whole, subscribe};
        use crate::world::World;

        /// The group, which the program carries. Synthetic.
        pub(super) const GROUP: &CStr = c"udp/239.7.7.9:7447#iface=lan9";

        /// What the program's transport was asked, its context.
        #[derive(Default)]
        struct Asked {
            /// The datagrams it was given to send.
            sent: Mutex<Vec<Vec<u8>>>,
            /// What its `open` read of the group's binding: the door's answer and the interface
            /// it named.
            bound: Mutex<Option<(i8, String)>>,
        }

        unsafe extern "C" fn open(
            context: *mut std::ffi::c_void,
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
                let asked = &*(context as *const Asked);
                *asked.bound.lock().unwrap() = Some((code, named));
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
            let asked = &*(context as *const Asked);
            asked
                .sent
                .lock()
                .unwrap()
                .push(std::slice::from_raw_parts(data, len).to_vec());
            *written = len;
            ZEXT_LINK_OK
        }
        unsafe extern "C" fn closed(_context: *mut std::ffi::c_void, _link: zext_link_t) {}
        unsafe extern "C" fn dropped(context: *mut std::ffi::c_void) {
            drop(Arc::from_raw(context as *const Asked));
        }

        /// The config that joins the group over a transport of the program recording in `asked`,
        /// `settings` stated for the group's endpoint, and that transport.
        unsafe fn joining(
            asked: &Arc<Asked>,
            settings: &zext_link_settings_t,
        ) -> (z_owned_config_t, zext_owned_transport_t) {
            let calls = zext_transport_t {
                struct_size: std::mem::size_of::<zext_transport_t>(),
                context: Arc::into_raw(Arc::clone(asked)) as *mut std::ffi::c_void,
                open: Some(open),
                send: Some(send),
                close: Some(closed),
                drained: None,
                drop: Some(dropped),
                datagram_facts: 0,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            };
            let mut transport: zext_owned_transport_t = std::mem::zeroed();
            let storage = ProgramStorage::leaked(zext_transport_storage_size);
            assert_eq!(
                zext_transport_new_in(&mut transport, storage.at(), storage.bytes(), &calls),
                Z_OK
            );
            let mut cfg = config_of(&[(Z_CONFIG_MODE_KEY, c"peer"), (Z_CONFIG_LISTEN_KEY, GROUP)]);
            assert_eq!(
                zext_config_set_transport(
                    z_config_loan_mut(&mut cfg),
                    zext_transport_loan(&transport)
                ),
                Z_OK
            );
            assert_eq!(state_whole(&mut cfg, GROUP, settings), Z_OK);
            (cfg, transport)
        }

        /// What `z_open` answers the config of the group stated `settings`, whose session must
        /// not open, and whether it asked the program to open the group first.
        pub(super) fn refused(settings: &zext_link_settings_t) -> (i8, bool) {
            let asked: Arc<Asked> = Arc::default();
            // SAFETY: a config made here, which the open consumes, and a transport dropped once.
            unsafe {
                let (mut cfg, mut transport) = joining(&asked, settings);
                let world = World::new();
                let code = world.open(&mut cfg).err().expect("the group is not joined");
                zext_transport_drop(zext_transport_move(&mut transport));
                let opened = asked.bound.lock().unwrap().is_some();
                (code, opened)
            }
        }

        /// The datagrams the session sent on the group once `done` holds of them and it stood
        /// `beaconing_ms` of the program's time more, and what the program's `open` read of the
        /// group's binding.
        pub(super) fn joined(
            settings: &zext_link_settings_t,
            done: impl Fn(&[Vec<u8>]) -> bool,
            beaconing_ms: u64,
        ) -> (Vec<Vec<u8>>, Option<(i8, String)>) {
            let asked: Arc<Asked> = Arc::default();
            unsafe {
                let (mut cfg, mut transport) = joining(&asked, settings);
                let world = World::new();
                let session = world
                    .open(&mut cfg)
                    .expect("the group is joined over the program's transport");
                let subscriber = subscribe(&session);
                let read = || asked.sent.lock().unwrap().clone();
                world.until("the group's datagrams", || done(&read()));
                world.for_ms(beaconing_ms);
                let datagrams = read();
                close(&world, session, subscriber);
                zext_transport_drop(zext_transport_move(&mut transport));
                let bound = asked.bound.lock().unwrap().take();
                (datagrams, bound)
            }
        }
    }

    /// A group joined over the program's transport with a width and an origin stated for its
    /// endpoint: its JOIN states the width and the origin as each channel's next number, and its
    /// first frame is numbered with it; the program's `open` of the group reads its binding with
    /// `zext_group_binding_from_locator`. Turned red by a group whose conduits start where the session would
    /// start them, or a binding door that cannot read the locator `open` is handed.
    #[cfg(feature = "multicast-transport")]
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
            0,
        );
        let join = joins(&datagrams)[0];
        let first_frame_sn = first_frame(&datagrams).expect("a frame");

        assert_eq!(resolutions(join) & 0x03, 0x01, "the JOIN states 16 bits");
        let (_, reliable, best_effort) = join_numbers(join);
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

    /// `z_open` refuses a statement that asks more members of a group than a session holds in
    /// one, before the program is asked to open the group, where the group states no cap of its
    /// own. The CONTROL is as many as it holds, which the group joins with. Turned red by a cap
    /// judged where the group states one alone, whose join then refuses it as an unreached group.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn a_member_cap_past_a_groups_rows_opens_nothing() {
        use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;

        let _program = crate::programs::admit();
        let rows = u16::try_from(wz_session_core::caps::MAX_GROUP_MEMBERS).expect("a table's rows");
        let holding = |max_members| zext_link_settings_t {
            max_members,
            ..session_statement()
        };
        let first = |datagrams: &[Vec<u8>]| !joins(datagrams).is_empty();
        let (datagrams, _) = over_program::joined(&holding(rows), first, 0);
        assert!(!datagrams.is_empty(), "CONTROL: every row asked for");
        assert_eq!(
            over_program::refused(&holding(rows + 1)),
            (Z_ERR_CONFIG_INVALID_VALUE, false)
        );
    }

    /// A group whose endpoint states a batch, a lease and a beacon interval beacons at that
    /// interval once the JOINs its opening says close together are said, each JOIN stating the batch
    /// and the lease, where the group's own beacons once at the most in the same time. Turned red by a group opened with its profile's batch, lease or interval
    /// where its endpoint states its own.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn a_group_beacons_with_the_batch_lease_and_interval_its_endpoint_states() {
        let _program = crate::programs::admit();
        /// The time a group beacons past the last JOIN of its opening.
        const BEACONING_MS: u64 = 1_000;
        /// The first JOIN, and those close behind it.
        const OPENING: usize = 1 + wz_session_core::multicast_dispatch::JOINS_BEGUN as usize;
        let beacons_for = |settings: &zext_link_settings_t| {
            let opened = |datagrams: &[Vec<u8>]| joins(datagrams).len() >= OPENING;
            over_program::joined(settings, opened, BEACONING_MS).0
        };
        let control = beacons_for(&session_statement());
        let control_joins = joins(&control);
        let profile = (
            batch_size(control_joins[0]),
            join_numbers(control_joins[0]).0,
        );
        let stated = zext_link_settings_t {
            batch_size: 1024,
            lease_ms: 4_500,
            join_interval_ms: 100,
            ..session_statement()
        };
        assert!(
            profile.0 > stated.batch_size && profile.1 != u64::from(stated.lease_ms),
            "CONTROL: the profile's own differ from the statement's: {profile:?}"
        );
        let beacons = beacons_for(&stated);
        let stated_joins = joins(&beacons);
        // One each 100 ms after the opening's, of which a turn may put the last past the time read.
        let past = stated_joins.len() - OPENING;
        assert!(
            (9..=10).contains(&past),
            "a JOIN every 100 ms over 1 s: {past}"
        );
        let past = control_joins.len() - OPENING;
        assert!(
            past <= 1,
            "CONTROL: the profile's interval beacons once at the most in 1 s: {past}"
        );
        for join in stated_joins {
            assert_eq!(batch_size(join), 1024, "the JOIN states the batch");
            assert_eq!(join_numbers(join).0, 4_500, "the JOIN states the lease");
        }
    }
}
