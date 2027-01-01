// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose links declare a key expression only at its first use (the `on-use` value of
//! the `key-wire-form` policy, the `keyexpr-declare-on-use` capability), against a stock
//! zenoh-pico listener and against wz's Rust preset, read off the relayed wire.
//!
//! Each leg declares two key expressions, puts on one of them by its declaration until the
//! listener hears it, and reads the dialler's half of the wire. Under `on-use` the key the
//! session never puts on is never declared, and the one it puts on is declared before the first
//! put that names it by its id. The control is the same session under `declared`, upstream's
//! form, which declares both as it makes them, before any put, so the absence the witness reads
//! is the form's doing.
//!
//! A token, a get and an Interest name their key whole under `on-use`, and a retraction goes
//! only where its declaration went; their unit tests are the cooperative engine's
//! `tests::declare_on_use` and the session core's `shared_key_ids::forms_tests`.

use std::process::{Command, Stdio};
use std::time::Duration;

use wz_capture::Dissection;
use wz_codecs::declare::DeclareOwnedVariant;
use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    read_captured, wait_for_substring, zenoh_pico_cli_binary, ChildGuard, PortReservation,
};
use wz_integration_tests::wire_tap::{synthesise_pcap, tap_relay, Side};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::passive::{Carried, Direction, PassiveFrame};
use wz_session_core::wireexpr_resolve::id_and_suffix;
use zenoh::Wait;

use super::router_events::until_said;

/// The synthesised endpoint ports; the lower one is `Direction::A`, so the dialler is B.
const DIALER_PORT: u16 = 40_000;
const LISTENER_PORT: u16 = 7447;

/// The key the session puts on, and the one it declares and never names on the link.
const KEY: &str = "demo/on-use/k";
const UNUSED: &str = "demo/on-use/unused";

/// A node in `mode` that looks for nobody, listening on `listen` and dialling `connect` (each a
/// quoted endpoint or nothing), under the key-wire form `form`.
fn node(mode: &str, listen: &str, connect: &str, form: &str) -> zenoh::Config {
    zenoh::Config::from_json5(&format!(
        r#"{{ mode: "{mode}",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              zext: {{ policies: {{ "key-wire-form": "{form}" }} }} }}"#
    ))
    .expect("a configuration the preset reads")
}

/// The key expression declarations and puts on the dialler's half of `segments`, in the order
/// they crossed: `("keyexpr", its id, the key)` and `("push", the id its key is named by, the
/// text after it)`.
fn dialler_declarations_and_puts(segments: &[(Side, Vec<u8>)]) -> Vec<(&'static str, u64, String)> {
    let pcap = synthesise_pcap(segments, DIALER_PORT, LISTENER_PORT);
    let dissection = Dissection::from_pcap(&pcap).expect("the synthesised pcap parses");
    let flows = dissection.flows();
    assert_eq!(flows.len(), 1, "one relayed connection is one flow");
    let mut crossed = Vec::new();
    let rows: Vec<_> = flows[0].frames().iter().collect();
    for row in &rows {
        let frame: &PassiveFrame = row;
        if frame.direction != Direction::B {
            continue;
        }
        let Carried::Batch(batch) = &frame.carried else {
            continue;
        };
        for message in &batch.messages {
            match message {
                NetworkMessage::Declare(declare) => {
                    if let DeclareOwnedVariant::CodecZenohDeclKexpr(key) = &declare.body {
                        let (_, text) = id_and_suffix(&key.keyexpr.body);
                        crossed.push(("keyexpr", key.id, text.unwrap_or_default().to_owned()));
                    }
                }
                NetworkMessage::Push(push) => {
                    let (id, text) = id_and_suffix(&push.keyexpr.body);
                    crossed.push(("push", u64::from(id), text.unwrap_or_default().to_owned()));
                }
                _ => {}
            }
        }
    }
    crossed
}

/// Under `on-use`: one declaration crossed, of the key the first put names by its id, before
/// that put.
fn assert_declared_on_use(crossed: &[(&'static str, u64, String)]) {
    let first_push = crossed
        .iter()
        .position(|(kind, ..)| *kind == "push")
        .expect("the put crossed");
    let id = crossed[first_push].1;
    assert_ne!(id, 0, "the put names its key by the declaration");
    let declared: Vec<_> = crossed
        .iter()
        .filter(|(kind, ..)| *kind == "keyexpr")
        .collect();
    let put_on = ("keyexpr", id, KEY.to_owned());
    assert_eq!(
        declared,
        [&put_on],
        "only the key put on is declared: {crossed:?}"
    );
    assert!(
        crossed[..first_push].contains(&put_on),
        "its declaration crossed before the first put: {crossed:?}"
    );
}

/// Under `declared`: each of the two declarations crossed once before the first put, beside the
/// prefixes the admin space of the node names its own entities by, as upstream's tables declare
/// them (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `pub fn decl_key(res: &Arc<Resource>, face: &mut Arc<FaceState>)`).
fn assert_declared_as_made(crossed: &[(&'static str, u64, String)]) {
    let first_push = crossed
        .iter()
        .position(|(kind, ..)| *kind == "push")
        .expect("the put crossed");
    for key in [UNUSED, KEY] {
        let declared = crossed[..first_push]
            .iter()
            .filter(|(kind, _, text)| *kind == "keyexpr" && text == key)
            .count();
        assert_eq!(
            declared, 1,
            "{key} is declared once before any put: {crossed:?}"
        );
    }
}

/// Declare [`UNUSED`] and [`KEY`] on `session` and, once `routed` returns for the second, put on it
/// by its declaration.
fn put_on_one_of_two_declarations(
    session: &zenoh::Session,
    routed: impl FnOnce(&zenoh::key_expr::KeyExpr<'_>),
) {
    let _unused = session
        .declare_keyexpr(UNUSED)
        .wait()
        .expect("the key expression declares");
    let declared = session
        .declare_keyexpr(KEY)
        .wait()
        .expect("the key expression declares");
    routed(&declared);
    session.put(&declared, "v").wait().expect("puts");
}

/// A wz client under `form`, through the tap relay to a stock zenoh-pico `z_sub` listening as
/// a peer: what the relay carried.
fn against_a_stock_pico_listener(form: &str) -> Vec<(Side, Vec<u8>)> {
    let z_sub = zenoh_pico_cli_binary("z_sub");
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let endpoint = format!("tcp/127.0.0.1:{port}");
    let stdout = tempfile::tempfile().expect("tempfile for z_sub stdout");
    let mut z_sub_stdout = stdout.try_clone().expect("dup z_sub stdout");
    let mut z_sub_child = ChildGuard::wrap(
        "z_sub peer-listen (zenoh-pico)",
        Command::new("stdbuf")
            .args(["-oL", "-eL"])
            .arg(&z_sub)
            .args(["-m", "peer", "-l", &endpoint, "-k", "demo/on-use/**"])
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn z_sub via stdbuf"),
    );
    if let Err(captured) = wait_for_substring(
        &mut z_sub_stdout,
        "Press CTRL-C to quit",
        Duration::from_secs(5),
    ) {
        panic!("z_sub did not listen on {endpoint} within 5s:\n{captured}");
    }
    drop(reservation);
    let relay = tap_relay(port);
    let connect = format!(r#""tcp/127.0.0.1:{}""#, relay.port);
    let session = zenoh::open(node("client", "", &connect, form))
        .wait()
        .expect("the wz client opens a session to the stock listener");
    // A client puts to the one node it dialled whatever that node declared, and z_sub subscribed
    // before it said it was ready.
    put_on_one_of_two_declarations(&session, |_| {});
    // The value is the one put_on_one_of_two_declarations puts, which z_sub prints quoted.
    // barrier-origin: test-payload "'v'"
    until_said(&z_sub_child, &mut z_sub_stdout, "'v'");
    session.close().wait().expect("the wz client closes");
    let _ = z_sub_child.child_mut().kill();
    let _ = z_sub_child.child_mut().wait();
    eprintln!("--- z_sub ---\n{}", read_captured(&mut z_sub_stdout));
    relay.ended()
}

/// THE WITNESS: under `on-use` the stock subscriber hears the put, the key never put on is
/// never declared, and the one put on is declared before its first put. Turned red by a session
/// that declares a key expression as it is made under `on-use`, or puts by an id it never
/// declared.
// pico delivers a put that names its key only by the declaration the client told it first.
// wz-proves: declare-keyexpr wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI); Layer E runs via --ignored"]
fn an_on_use_client_declares_only_the_key_it_puts_on_to_a_stock_pico_listener() {
    assert_declared_on_use(&dialler_declarations_and_puts(
        &against_a_stock_pico_listener("on-use"),
    ));
}

/// THE CONTROL: the same client under `declared` declares both keys before any put.
// wz-proves: declare-keyexpr wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI); Layer E runs via --ignored"]
fn a_declared_client_declares_every_key_to_a_stock_pico_listener() {
    assert_declared_as_made(&dialler_declarations_and_puts(
        &against_a_stock_pico_listener("declared"),
    ));
}

/// A dialling wz peer under `form`, through the tap relay to a listening wz peer under
/// `declared` that subscribes to the keys: what the relay carried.
fn between_two_wz_peers(form: &str) -> Vec<(Side, Vec<u8>)> {
    let reservation = PortReservation::pick();
    let port = reservation.port();
    let listener = zenoh::open(node(
        "peer",
        &format!(r#""tcp/127.0.0.1:{port}""#),
        "",
        "declared",
    ))
    .wait()
    .expect("the listening peer opens");
    drop(reservation);
    let subscriber = listener
        .declare_subscriber("demo/on-use/**")
        .wait()
        .expect("the listener declares its subscriber");
    let relay = tap_relay(port);
    let dialler = zenoh::open(node(
        "peer",
        "",
        &format!(r#""tcp/127.0.0.1:{}""#, relay.port),
        form,
    ))
    .wait()
    .expect("the dialling peer opens");
    // A peer puts to the peers that subscribed, so the put waits for the listener's declaration.
    // The publisher that hears of it is declared on the declared key, and names no other.
    put_on_one_of_two_declarations(&dialler, |declared| {
        let publisher = dialler
            .declare_publisher(declared)
            .wait()
            .expect("the dialler declares a publisher");
        until("the dialler to know the listener's subscriber", || {
            publisher
                .matching_status()
                .wait()
                .expect("the matching status of a declared publisher")
                .matching()
        });
    });
    let sample = until("the put to arrive", || {
        subscriber
            .try_recv()
            .expect("the subscriber's channel is open")
    });
    assert_eq!(sample.payload().try_to_string().expect("the text put"), "v");
    dialler.close().wait().expect("the dialler closes");
    listener.close().wait().expect("the listener closes");
    relay.ended()
}

/// A dialler under `on-use` and a listener under `declared`: the put arrives, resolved by the
/// declaration told just before it, and the key never put on is never declared. Turned red by a
/// dialler that declares as it makes under `on-use`, or a listener that cannot resolve the put.
// wz-proves: none -- both ends are wz; the stock pico legs above are the foreign witness
#[test]
fn an_on_use_dialler_declares_only_the_key_it_puts_on_to_a_rust_preset_listener() {
    assert_declared_on_use(&dialler_declarations_and_puts(&between_two_wz_peers(
        "on-use",
    )));
}

/// CONTROL: the same dialler under `declared` declares both keys before any put.
// wz-proves: none -- both ends are wz; the stock pico legs above are the foreign witness
#[test]
fn a_rust_preset_dialler_under_declared_declares_every_key() {
    assert_declared_as_made(&dialler_declarations_and_puts(&between_two_wz_peers(
        "declared",
    )));
}
