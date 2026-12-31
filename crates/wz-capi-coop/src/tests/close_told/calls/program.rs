// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session over the links of its program's own transport, a stream and datagrams of the world the
//! program carries, and what a call beside its close is answered under every schedule: such a link
//! holds what another thread than the drive thread sends.

use std::net::SocketAddr;
use std::sync::Arc;

use wz_capi_port::SessionDrive;
use wz_host_sync::Mutex;
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::stream_link::{StreamDial, StreamSocket};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::limit_binding::Quota;

use super::super::super::sim::{
    Sim, SimStream, SimTcpDial, SimUdpSocket, SESSION_HOST, STAND_IN_AT,
};
use super::super::super::{app_links, CatchAll, ROUTER_ZID};
use super::{of_one_link, scene, told_over, up, Act, Call, Over, STEPS};

/// What the program carries a session's one link over: the world's stream or its datagrams.
enum Wire {
    Stream(SimStream),
    Datagrams(SimUdpSocket),
}

/// The program of a session whose one link is to the stand-in, over a [`Wire`].
#[derive(Default)]
struct Port(Mutex<Option<(LinkHandle, Wire)>>);

/// [`Port`] as the session's transport calls it.
struct Calls(Arc<Port>);

impl AppPort for Calls {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        let wire = match kind {
            AppLinkKind::StreamDial => Wire::Stream(
                SimTcpDial::on(SESSION_HOST)
                    .dial(STAND_IN_AT)
                    .expect("the stand-in listens"),
            ),
            AppLinkKind::Datagram => Wire::Datagrams(
                SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a free port"),
            ),
            other => panic!("the session dials one link: {other:?}"),
        };
        *self.0 .0.lock() = Some((link, wire));
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        match &*self.0 .0.lock() {
            Some((_, Wire::Stream(stream))) => {
                ProgramSend::Wrote(stream.write(bytes).expect("the stream is up"))
            }
            Some((_, Wire::Datagrams(socket))) => {
                socket
                    .send_to(STAND_IN_AT, bytes)
                    .expect("the world takes a datagram");
                ProgramSend::Wrote(bytes.len())
            }
            None => ProgramSend::Closed,
        }
    }

    fn close(&self, _link: LinkHandle) {
        if let Some((_, Wire::Stream(stream))) = self.0 .0.lock().take() {
            stream.shutdown();
        }
    }
}

impl Port {
    /// Hand `transport` what the stand-in wrote.
    fn hands_in(&self, transport: &TransportHold) {
        let mut buf = [0; 2_048];
        loop {
            let read = match &*self.0.lock() {
                // SAFETY: the port reads its wire here alone.
                Some((link, Wire::Stream(stream))) => stream
                    .try_read_by(unsafe { ReadRight::of_one_socket() }, &mut buf)
                    .ok()
                    .flatten()
                    .map(|len| (*link, len)),
                // SAFETY: as above.
                Some((link, Wire::Datagrams(socket))) => socket
                    .try_recv_by(unsafe { ReadRight::of_one_socket() }, &mut buf)
                    .ok()
                    .flatten()
                    .map(|received| (*link, received.len)),
                None => None,
            };
            let Some((link, len @ 1..)) = read else {
                return;
            };
            transport
                .received(link, &buf[..len], None)
                .expect("room for what the stand-in wrote");
        }
    }
}

/// What a link of the program's transport queues here: a whole batch, and more than the calls send.
const QUEUE: usize = 128 * 1024;

/// `act` on the scene of a session over `over`, one of the program's links.
pub(super) fn on_scene<A: Act>(sim: &Sim, over: Over, act: A) -> A::Out {
    let config = of_one_link(sim);
    let (router, kind) = if matches!(over, Over::ProgramDatagrams) {
        (sim.stand_in(CatchAll::Held), "udp")
    } else {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        (router, "tcp")
    };
    let mut config = config.dial(vec![format!("{kind}/{STAND_IN_AT}")]);
    // Every run lays out its link's queue: the room these calls need, where the build's own bound
    // may be stated.
    let _ = (config.limits).select_app_link_queue_bytes(Quota::at_most(QUEUE));
    let port = Arc::new(Port::default());
    let transport = AppTransport::over_port(
        AppLinkTable::new(),
        Calls(Arc::clone(&port)),
        Some(crate::calling_thread),
    );
    let links =
        SessionTransport::new(transport.clone(), &config.limits).driven_on(crate::calling_thread());
    let engine = sim.open_begun_over(app_links(links).waited_by_owner(), config);
    let hands_in = || port.hands_in(&transport);
    up(sim, &engine, hands_in);
    let scene = scene(router, engine, |engine| {
        let rested = (0..STEPS).any(|_| {
            let at_rest = sim.rests(engine);
            SessionDrive::step_once(engine, 0).expect("the session stands");
            sim.turn();
            hands_in();
            at_rest && sim.rests(engine)
        });
        assert!(rested, "CONTROL: the program's steps leave nothing to do");
    });
    let out = act.on(sim, scene, over);
    transport.end_drive(crate::calling_thread());
    out
}

/// `call` beside the close of a session over the program's links.
fn told_what_became_of_it(call: Call) {
    told_over([Over::Program, Over::ProgramDatagrams], call);
}

#[test]
fn a_put_beside_a_close() {
    told_what_became_of_it(Call::Put);
}

#[test]
fn a_delete_beside_a_close() {
    told_what_became_of_it(Call::Delete);
}

#[test]
fn a_publishers_put_beside_a_close() {
    told_what_became_of_it(Call::PublishersPut);
}

#[test]
fn a_get_beside_a_close() {
    told_what_became_of_it(Call::Get);
}

#[test]
fn a_reply_beside_a_close() {
    told_what_became_of_it(Call::Reply);
}

#[test]
fn a_declaration_beside_a_close() {
    told_what_became_of_it(Call::Subscriber);
}

#[test]
fn a_token_beside_a_close() {
    told_what_became_of_it(Call::Token);
}

#[test]
fn a_keys_declaration_beside_a_close() {
    told_what_became_of_it(Call::Key);
}

#[test]
fn a_retraction_beside_a_close() {
    told_what_became_of_it(Call::Retraction);
}

#[test]
fn a_queriers_get_beside_a_close() {
    told_what_became_of_it(Call::QueriersGet);
}

#[test]
fn a_queryable_beside_a_close() {
    told_what_became_of_it(Call::Queryable);
}

#[test]
fn a_write_filter_beside_a_close() {
    told_what_became_of_it(Call::WriteFilter);
}

#[test]
fn a_liveliness_subscriber_beside_a_close() {
    told_what_became_of_it(Call::LivelinessSubscriber);
}

#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listener_beside_a_close() {
    told_what_became_of_it(Call::MatchingListener);
}

#[cfg(feature = "liveliness-get")]
#[test]
fn a_get_of_the_tokens_beside_a_close() {
    told_what_became_of_it(Call::TokensGet);
}

#[test]
fn a_redeclaration_beside_a_close() {
    told_what_became_of_it(Call::Redeclaration);
}

#[test]
fn a_redeclaration_of_all_beside_a_close() {
    told_what_became_of_it(Call::RedeclarationOfAll);
}

#[cfg(feature = "entity-change")]
#[test]
fn a_change_beside_a_close() {
    told_what_became_of_it(Call::Change);
}

#[test]
fn a_keys_release_beside_a_close() {
    told_what_became_of_it(Call::KeyRelease);
}
