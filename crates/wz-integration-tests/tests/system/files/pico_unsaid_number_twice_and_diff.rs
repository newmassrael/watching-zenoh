// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A subscriber whose peer names a key by a number, the datagram that said the key of that number
//! lost on the way, on wz's pico ABI and on the real `libzenohpico.so`: the cell
//! `z_declare_subscriber 0 scene-a-key-number-never-said`.
//!
//! The test is the node the program dials over `udp/`. The frame it never sends is the lost one. Asked
//! for the key of the number, it says it, and puts by the number again.

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use wz_codecs::wire_const::{T_MID_INIT, T_MID_OPEN};
use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    wz_capi_pico_cdylib, zenoh_pico_library_dir, zenoh_pico_shared_library, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_core::reask::key_ask;
use wz_session_wire_fixtures::{
    craft_frame_wire, craft_initack_wire_with_caps, craft_openack_wire_with_lease,
};

use super::one_dialled_peer::{BATCH, LEASE_MS, SN_RES};
use super::pico_missing_fragment_twice_and_diff::PROBE;
use super::pico_node_lists_twice_and_diff::compiled;

/// The number of the key `a/b`, below what one byte of the wire holds.
const NUMBER: u8 = 7;

/// A put of five bytes on the key of [`NUMBER`], a number of the node's that sends it.
const LOST: &[u8] = b"\x5D\x07\x01\x05first";

/// A put of four bytes on the key of [`NUMBER`].
const NEXT: &[u8] = b"\x5D\x07\x01\x04next";

/// The program's word that its subscriber was handed [`NEXT`].
const HANDED_NEXT: &[u8] = b"handed 4";

/// A Close of the whole session for a message the node could not read.
const CLOSED: &[u8] = b"\x23\x05";

/// `value` as the wire writes a number.
fn zint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while value > 0x7f {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
    out
}

/// Whether `datagram` holds `bytes`.
fn holds(datagram: &[u8], bytes: &[u8]) -> bool {
    datagram.windows(bytes.len()).any(|part| part == bytes)
}

/// The node `program` dials.
struct Node<'p> {
    /// The library the program runs over, as a wait for it says.
    name: &'p str,
    socket: UdpSocket,
    program: &'p mut Child,
}

impl Node<'_> {
    /// What `found` reads of the first datagram of the program's it reads something of, and where that
    /// one came from. A program that ends first fails the run.
    fn hears<T>(&mut self, what: &str, found: impl Fn(&[u8]) -> Option<T>) -> (T, SocketAddr) {
        let what = &format!("{what} of {}", self.name);
        until(what, || {
            let mut datagram = [0; 2048];
            match self.socket.recv_from(&mut datagram) {
                Ok((len, from)) => found(&datagram[..len]).map(|read| (read, from)),
                Err(why) if why.kind() == ErrorKind::WouldBlock => {
                    let ended = self.program.try_wait().expect("the program is the test's");
                    assert!(
                        ended.is_none(),
                        "the program ended before {what}: {ended:?}"
                    );
                    None
                }
                Err(why) => panic!("the node's socket does not read: {why}"),
            }
        })
    }

    /// The program's session is open and its subscriber stands; where the program is.
    fn opened(&mut self) -> SocketAddr {
        let answers = [
            (
                T_MID_INIT,
                craft_initack_wire_with_caps(&[0xC0, 0x01], SN_RES, BATCH),
            ),
            (T_MID_OPEN, craft_openack_wire_with_lease(0, LEASE_MS)),
        ];
        for (of, answer) in answers {
            let ((), at) = self.hears("the next message of the handshake", |datagram| {
                (datagram[0] & 0x1f == of).then_some(())
            });
            self.sends(at, &answer);
        }
        self.hears("the program's subscriber", |datagram| {
            holds(datagram, b"subscribed").then_some(())
        })
        .1
    }

    fn sends(&self, to: SocketAddr, datagram: &[u8]) {
        let sent = self.socket.send_to(datagram, to);
        assert_eq!(sent.expect("the datagram is sent"), datagram.len());
    }

    /// What the program says of a key whose number it was never told: [`CLOSED`] where it ends its
    /// session, [`HANDED_NEXT`] where it asked for the key and its subscriber was handed what came after.
    fn answered(&mut self) -> &'static [u8] {
        let at = self.opened();
        // Frame 0, which said the key, is the lost one.
        self.sends(at, &[&craft_frame_wire(1, true), LOST].concat());
        // An Interest that asks for key expressions alone, once, under the id the ask is known by.
        let id = zint(key_ask(NUMBER.into()));
        let ask = [&[0x39][..], &id].concat();
        let (asked, at) = self.hears("an ask for the key, or the session's end", |datagram| {
            (datagram == CLOSED)
                .then_some(false)
                .or_else(|| holds(datagram, &ask).then_some(true))
        });
        if !asked {
            return CLOSED;
        }
        // Both stamped with the ask's id: the key of the number, and the end of the answer.
        let key = [&[0x3E][..], &id, &[0x20, NUMBER, 0x00, 0x03], b"a/b"].concat();
        let end = [&[0x3E][..], &id, &[0x1A]].concat();
        self.sends(at, &[&craft_frame_wire(2, true)[..], &key, &end].concat());
        self.sends(at, &[&craft_frame_wire(3, true), NEXT].concat());
        self.hears("the program's word", |datagram| {
            [CLOSED, HANDED_NEXT]
                .into_iter()
                .find(|word| holds(datagram, word))
        })
        .0
    }
}

/// What the program of the library in `libdir` says.
fn answer(dir: &Path, libdir: &Path, name: &str) -> &'static [u8] {
    let program = compiled(dir, libdir, name, PROBE);
    let socket = UdpSocket::bind("127.0.0.1:0").expect("a socket of the kernel's port");
    socket
        .set_nonblocking(true)
        .expect("a socket that is asked");
    let address = socket.local_addr().expect("the port the kernel chose");
    let child = Command::new(&program)
        .arg(format!("udp/{address}"))
        .env("LD_LIBRARY_PATH", libdir)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
    let mut program = ChildGuard::wrap("the subscriber's program", child);
    let mut node = Node {
        name,
        socket,
        program: program.child_mut(),
    };
    node.answered()
}

/// wz asks the node for the key of a number it was never told, and hands its subscriber what the node
/// puts by the number after the answer; zenoh-pico asks for nothing and ends its session over the first
/// such put. Turned red by a wz that asks nothing, as one built without `lost-declarations-asked` does.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_key_whose_number_was_lost_is_asked_for_by_wz_alone() {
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
    each_its_own(
        &[JudgedCell::named(
            "z_declare_subscriber 0 scene-a-key-number-never-said",
        )],
        Answer {
            said: answer(dir.path(), &zenoh_pico_library_dir(), "zenohpico"),
            own: CLOSED,
        },
        Answer {
            said: answer(dir.path(), wz_libdir, "wz_capi_pico"),
            own: HANDED_NEXT,
        },
    );
}
