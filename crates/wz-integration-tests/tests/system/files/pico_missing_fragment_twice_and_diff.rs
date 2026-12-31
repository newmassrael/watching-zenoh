// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A subscriber whose peer's message lost a Fragment on the way, or came with one twice, on wz's pico
//! ABI and on the real `libzenohpico.so`: the cell `z_declare_subscriber 0 scene-fragment-missing` and
//! the cell `z_declare_subscriber 0 scene-fragment-twice`.
//!
//! The test is the peer the program dials. It agrees no patch, so no Fragment is marked as a
//! message's first, and sends three of a put's four Fragments, or the four with the first sent twice,
//! and then another put whole.

use std::io::{ErrorKind, Read};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_wire_fixtures::{craft_fragment_wire, craft_frame_wire};

use super::one_dialled_peer::{send, session_of};
use super::pico_node_lists_twice_and_diff::compiled;

/// A client that says over its link that its subscriber stands, and then that the subscriber was
/// handed a sample, of so many bytes, or a delete, beside an attachment of so many.
pub(super) const PROBE: &str = r#"#include <stdatomic.h>
#include <stdio.h>
#include "zenoh-pico.h"

static atomic_int heard;

/* The first sample alone, before it is said: a put by the bytes of its payload, a delete by one more
   than those of its attachment, below zero. */
static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)context;
    int none = 0;
    int what = (int)z_bytes_len(z_sample_payload(sample));
    if (z_sample_kind(sample) == Z_SAMPLE_KIND_DELETE) {
        const z_loaned_bytes_t *attachment = z_sample_attachment(sample);
        what = -1 - (attachment == NULL ? 0 : (int)z_bytes_len(attachment));
    }
    atomic_compare_exchange_strong(&heard, &none, what);
}

static void say(const z_loaned_session_t *session, const char *word) {
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "says");
    z_owned_bytes_t payload;
    z_bytes_copy_from_str(&payload, word);
    z_put(session, z_loan(key), z_move(payload), NULL);
}

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: probe <endpoint>\n"); return 2; }

    z_owned_config_t config;
    z_config_default(&config);
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "client") < 0) return 1;
    if (zp_config_insert(z_loan_mut(config), Z_CONFIG_CONNECT_KEY, argv[1]) < 0) return 1;
    z_owned_session_t session;
    if (z_open(&session, z_move(config), NULL) < 0) return 1;
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "a/b");
    z_owned_closure_sample_t callback;
    z_closure_sample(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t subscriber;
    if (z_declare_subscriber(z_loan(session), &subscriber, z_loan(key), z_move(callback), NULL) < 0) return 1;

    say(z_loan(session), "subscribed");
    while (atomic_load(&heard) == 0) z_sleep_ms(1);
    char word[32];
    int what = atomic_load(&heard);
    if (what < 0) snprintf(word, sizeof word, "deleted beside %d", -1 - what);
    else snprintf(word, sizeof word, "handed %d", what);
    say(z_loan(session), word);
    getchar();
    return 0;
}
"#;

/// A put of sixteen bytes on `a/b`, in the four Fragments the peer cut it into.
const CUT: [&[u8]; 4] = [b"\x3D\x00\x03a/b\x01\x10", b"abcdef", b"ghijkl", b"mnop"];

/// A put of four bytes on `a/b`.
pub(super) const WHOLE: &[u8] = b"\x3D\x00\x03a/b\x01\x04next";

/// The program's word that its subscriber was handed [`WHOLE`].
pub(super) const HANDED_WHOLE: &[u8] = b"handed 4";

/// A Close of the whole session for a message the node could not read, behind its two bytes of
/// length.
pub(super) const CLOSED: &[u8] = b"\x02\x00\x23\x05";

/// Read `link` until it held one of `words`, and say which. The link's end is the failure.
pub(super) fn which<'w>(link: &mut TcpStream, words: &[&'w [u8]]) -> &'w [u8] {
    link.set_nonblocking(true).expect("a link that is asked");
    let mut read = Vec::new();
    let found = until("one of the program's words", || {
        let mut chunk = [0; 1024];
        match link.read(&mut chunk) {
            Ok(0) => panic!("the program let go of its link, and said {read:02x?}"),
            Ok(count) => read.extend_from_slice(&chunk[..count]),
            Err(why) if why.kind() == ErrorKind::WouldBlock => {}
            Err(why) => panic!("the link does not read: {why}"),
        }
        words
            .iter()
            .copied()
            .find(|word| read.windows(word.len()).any(|bytes| bytes == *word))
    });
    link.set_nonblocking(false).expect("a link that blocks");
    found
}

/// The pieces of [`CUT`] `sent` names, each the Fragment of its own number, and the put whole behind
/// them.
fn pieces(sent: &[u64]) -> Vec<Vec<u8>> {
    let mut batches: Vec<_> = sent
        .iter()
        .map(|&sn| {
            let piece = CUT[usize::try_from(sn).expect("a small number")];
            craft_fragment_wire(true, sn < 3, sn, piece)
        })
        .collect();
    batches.push([&craft_frame_wire(4, true), WHOLE].concat());
    batches
}

/// Which of `words` the program of the library in `libdir` says first once `batches` came to it.
fn answer<'w>(
    dir: &Path,
    libdir: &Path,
    name: &str,
    batches: &[Vec<u8>],
    words: &[&'w [u8]],
) -> &'w [u8] {
    let program = compiled(dir, libdir, name, PROBE);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let child = Command::new(&program)
        .arg(format!("tcp/{address}"))
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the subscriber's program", child);
    let mut link = session_of(program.child_mut(), &listener)
        .unwrap_or_else(|status| panic!("the program ended ({status}) and never dialled"));
    which(&mut link, &[b"subscribed"]);

    for batch in batches {
        send(&mut link, batch);
    }
    which(&mut link, words)
}

/// Each library held in `cell` to the word its own program says to `batches`, of the two of them.
pub(super) fn each_answers(cell: JudgedCell, batches: &[Vec<u8>], pico: &[u8], wz: &[u8]) {
    // Through the registered resolver, not a path join: Layer A4 reads a test's foreign class off
    // the resolver functions its call graph names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    let dir = tempfile::tempdir().expect("tempdir for the compiled probes");
    let cdylib = wz_capi_pico_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent");
    let words = [pico, wz];
    each_its_own(
        &[cell],
        Answer {
            said: answer(
                dir.path(),
                &zenoh_pico_library_dir(),
                "zenohpico",
                batches,
                &words,
            ),
            own: pico,
        },
        Answer {
            said: answer(dir.path(), wz_libdir, "wz_capi_pico", batches, &words),
            own: wz,
        },
    );
}

/// wz drops the message a Fragment is missing of and hands the subscriber the put after it, as
/// zenoh does; zenoh-pico reads the Fragments it kept as a message and closes the session. Turned
/// red by a wz whose session ends with a message it could not join.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_missing_fragment_costs_its_message_alone_on_wz() {
    each_answers(
        JudgedCell::named("z_declare_subscriber 0 scene-fragment-missing"),
        &pieces(&[0, 2, 3]),
        CLOSED,
        HANDED_WHOLE,
    );
}

/// wz passes over a Fragment that came twice and hands the subscriber the put its four were cut from,
/// as zenoh does; zenoh-pico lets go of what it had joined, reads the Fragments after it as a message
/// and closes the session. Turned red by a wz that drops the message, or ends the session, for a
/// Fragment it already has.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_fragment_that_comes_twice_costs_nothing_on_wz() {
    each_answers(
        JudgedCell::named("z_declare_subscriber 0 scene-fragment-twice"),
        &pieces(&[0, 0, 1, 2, 3]),
        CLOSED,
        b"handed 16",
    );
}
