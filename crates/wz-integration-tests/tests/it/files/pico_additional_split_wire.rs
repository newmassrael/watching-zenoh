// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two forms of the pico library put the same bytes on the wire.
//!
//! The doors of the additional features build into the core library (the default form) or into a
//! library of their own beside the core, from the same sources and one feature list
//! (`docs/capi-pico-additional-library.md`). What the second form adds is a boundary: every call a
//! door makes into the core crosses it through C, every type it allocates is the core's size by
//! declaration, and every handle, string and callback mark goes through the extension interface.
//! A mistake there (a declaration that drifted, a value read past its end, a callback that waits on
//! itself) changes what the sessions do, and what they do is what goes on the wire.
//!
//! So one scenario (`crates/wz-capi-pico/tests/c/additional_split_scenario.c`: the interface
//! version, an end-to-end sender and receiver, a replay cache served to a subscriber that comes
//! later, a subscriber let go of while its query stands) is compiled against each form and run
//! through a recording relay between its two sessions, and the network messages each side sent are
//! compared. The zenoh ids are fixed in the scenario, so the sequence numbers derived from them are
//! the same in every run. A session opened under an id of the program's numbers its entities from a
//! place it draws, so its life is told apart from the one before under that id; an entity is named
//! here by how far its number lies from the least its side states.
//!
//! The messages of each side are compared as a multiset, each with its channel (reliability and
//! priority), and not in their order: a session sends from the program's calls and from its own
//! answers to its peer, on two threads, and which of two of those goes first is the scheduler's,
//! in either form. Transport messages (the handshake, keep-alives) are not compared: a keep-alive
//! goes out on a timer, and the handshake's cookie is the listener's own.
//!
//! The forms are the `pico-forms` test fixture (`scripts/lib/fixtures.toml`), which
//! `scripts/pico-additional-forms.sh` builds under the artifact root (`target/pico-forms`).
//! The test asks for it, and fails with the reason when it cannot be made.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use wz_capture::Dissection;
use wz_codecs::declare::DeclareOwnedVariant;
use wz_integration_tests::bounded::{BoundedOutput as _, BoundedStatus as _};
use wz_integration_tests::common::{artifact, baked_library_dir, read_captured, PortReservation};
use wz_integration_tests::wire_tap::{synthesise_pcap, tap_relay, Side};
use wz_session_core::inbound::InboundFrame;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::passive::{Carried, Direction, PassiveFrame};

/// The synthesised endpoint ports; only their order matters to the dissector.
const DIALER_PORT: u16 = 40_000;
const LISTENER_PORT: u16 = 7447;

/// Where `scripts/pico-additional-forms.sh` puts the two forms and their headers.
fn forms_dir() -> PathBuf {
    artifact("target/pico-forms")
}

/// The forms, made present by their fixture.
fn forms() -> PathBuf {
    wz_codegen_build::ensure_fixture("pico-forms");
    let dir = forms_dir();
    for rel in [
        "single/libwz_capi_pico.so",
        "split/libwz_capi_pico.so",
        "split/libzext_pico.so",
        "include",
    ] {
        assert!(
            dir.join(rel).exists(),
            "{} is absent although the pico-forms fixture (scripts/lib/fixtures.toml) was made",
            dir.join(rel).display()
        );
    }
    dir
}

/// The scenario compiled against one form: `libs` are the libraries of the form, linked in that
/// order from `libdir`, whose directory is baked into the program so it runs with them whatever
/// its environment names.
fn compile(forms: &Path, libdir: &Path, libs: &[&str], out_dir: &Path, form: &str) -> PathBuf {
    let src = wz_codegen_build::data("crates/wz-capi-pico/tests/c/additional_split_scenario.c");
    let exe = out_dir.join(format!("additional_split_scenario_{form}"));
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut cmd = Command::new(&cc);
    cmd.arg("-std=gnu11")
        .arg("-DZENOH_LINUX")
        .arg(format!("-I{}", forms.join("include").display()))
        .arg(src)
        .arg("-o")
        .arg(&exe)
        .arg(format!("-L{}", libdir.display()));
    for lib in libs {
        cmd.arg(format!("-l{lib}"));
    }
    cmd.arg(baked_library_dir(libdir));
    let out = cmd
        .output_bounded()
        .unwrap_or_else(|e| panic!("failed to spawn the C compiler {cc:?}: {e}"));
    assert!(
        out.status.success(),
        "{form}: the scenario did not compile against the form\n--- stderr ---\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

/// Run the scenario through a relay in front of its listening session, and return what the relay
/// recorded.
fn record(program: &Path, form: &str) -> Vec<(Side, Vec<u8>)> {
    // Held until the scenario has run: its listening session binds the port at its start.
    let reservation = PortReservation::pick();
    let listen = reservation.port();
    let relay = tap_relay(listen);
    let proxy = relay.port;
    let mut capture = tempfile::tempfile().expect("the scenario's output");
    let status = Command::new(program)
        .arg(format!("tcp/127.0.0.1:{listen}"))
        .arg(format!("tcp/127.0.0.1:{proxy}"))
        .stdout(capture.try_clone().expect("dup stdout handle"))
        .stderr(capture.try_clone().expect("dup stderr handle"))
        .status_bounded()
        .unwrap_or_else(|e| panic!("{form}: the scenario did not run: {e}"));
    drop(reservation);
    assert!(
        status.success(),
        "{form}: the scenario exited {status:?}\n--- its output ---\n{}",
        read_captured(&mut capture)
    );
    // The recording is read once the relay has seen both streams end.
    let segments = relay.ended();
    assert!(
        !segments.is_empty(),
        "{form}: the relay recorded nothing, and two empty recordings are equal"
    );
    segments
}

/// The direction the dialler wrote: the one that opened with an `InitSyn`.
fn dialer_direction(frames: &[&PassiveFrame]) -> Direction {
    let first_init = frames.iter().find_map(|f| match &f.frame {
        Ok(InboundFrame::Init { is_ack, .. }) => Some((f.direction, *is_ack)),
        _ => None,
    });
    match first_init {
        Some((direction, false)) => direction,
        Some((_, true)) => panic!("the first Init in the capture is an InitAck"),
        None => panic!("the capture carries no Init, so there is no handshake to orient by"),
    }
}

/// The number a side declares an entity under, or takes one back by; `None` for any other message.
fn entity_number(message: &NetworkMessage) -> Option<u64> {
    let NetworkMessage::Declare(declare) = message else {
        return None;
    };
    match &declare.body {
        DeclareOwnedVariant::CodecZenohDeclSubscriber(of) => Some(of.id),
        DeclareOwnedVariant::CodecZenohUndeclSubscriber(of) => Some(of.id),
        DeclareOwnedVariant::CodecZenohDeclQueryable(of) => Some(of.id),
        DeclareOwnedVariant::CodecZenohUndeclQueryable(of) => Some(of.id),
        DeclareOwnedVariant::CodecZenohDeclToken(of) => Some(of.id),
        DeclareOwnedVariant::CodecZenohUndeclToken(of) => Some(of.id),
        _ => None,
    }
}

/// Each network message either side sent, with its side and channel, and how many times.
fn messages(segments: &[(Side, Vec<u8>)]) -> BTreeMap<String, usize> {
    let pcap = synthesise_pcap(segments, DIALER_PORT, LISTENER_PORT);
    let dissection = Dissection::from_pcap(&pcap).expect("the synthesised pcap parses");
    let flows = dissection.flows();
    assert_eq!(flows.len(), 1, "one relayed connection is one flow");
    let rows: Vec<_> = flows[0].frames().iter().collect();
    let frames: Vec<&PassiveFrame> = rows.iter().map(|row| &**row).collect();
    let dialer = dialer_direction(&frames);
    let mut sent = Vec::new();
    for frame in &frames {
        let Carried::Batch(batch) = &frame.carried else {
            continue;
        };
        let side = if frame.direction == dialer {
            "subscriber"
        } else {
            "publisher"
        };
        let channel = match &frame.frame {
            Ok(InboundFrame::Frame {
                reliable, priority, ..
            }) => format!(
                "{} p{}",
                if *reliable { "reliable" } else { "best-effort" },
                priority.wire_byte()
            ),
            _ => String::from("not a frame"),
        };
        for message in &batch.messages {
            sent.push((side, channel.clone(), message));
        }
    }
    let mut firsts = BTreeMap::new();
    for (side, _, message) in &sent {
        if let Some(number) = entity_number(message) {
            let first = firsts.entry(*side).or_insert(number);
            *first = number.min(*first);
        }
    }
    let mut seen = BTreeMap::new();
    for (side, channel, message) in &sent {
        let mut said = format!("{message:?}");
        if let Some(number) = entity_number(message) {
            let named = format!(" id: first + {},", number - firsts[side]);
            said = said.replacen(&format!(" id: {number},"), &named, 1);
        }
        *seen
            .entry(format!("{side} [{channel}] {said}"))
            .or_insert(0) += 1;
    }
    seen
}

/// The lines one rendering has more of than the other, for the failure message.
fn surplus(of: &BTreeMap<String, usize>, over: &BTreeMap<String, usize>) -> Vec<String> {
    of.iter()
        .filter(|(line, n)| over.get(*line).copied().unwrap_or(0) < **n)
        .map(|(line, n)| format!("{n} x {line}"))
        .collect()
}

#[test]
fn the_one_library_and_the_two_put_the_same_messages_on_the_wire() {
    let forms = forms();
    let out_dir = tempfile::tempdir().expect("a directory for the programs");
    let single = compile(
        &forms,
        &forms.join("single"),
        &["wz_capi_pico"],
        out_dir.path(),
        "single",
    );
    let split = compile(
        &forms,
        &forms.join("split"),
        &["wz_capi_pico", "zext_pico"],
        out_dir.path(),
        "split",
    );

    let one = messages(&record(&single, "single"));
    let two = messages(&record(&split, "split"));

    // What the scenario does is on the wire at all, so an equality below is of something: the
    // live frames are pushes, the history a get's request and its responses.
    for kind in ["Push", "Request", "Response"] {
        assert!(
            one.keys().any(|line| line.contains(kind)),
            "the one library's run carries no {kind}:\n{one:#?}"
        );
    }
    assert!(
        one == two,
        "the two forms put different messages on the wire\n--- only the one library's ---\n{}\n\
         --- only the two libraries' ---\n{}",
        surplus(&one, &two).join("\n"),
        surplus(&two, &one).join("\n")
    );
}
