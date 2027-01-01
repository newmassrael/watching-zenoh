// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the real `libzenohpico.so` reads where wz dials it and cuts a message's chain of fragments
//! for want of room: a peer of zenoh-pico's that listens, and a client session of wz's whose bursts
//! of droppable puts its link does not take whole.
//!
//! A listening zenoh-pico answers the patch level it was offered
//! (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `iam._body._init._patch = tmsg._body._init._patch;`) and then reads the fragments of the link it
//! accepted without the start and stop markers, so what it says of itself does not tell a sender how
//! it reads. It appends the fragment that carries the number it waits for to what it staged
//! (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//! `if (!consecutive && _z_wbuf_len(dbuf) > 0) {`): the chain after a cut one would be read as the end
//! of the cut message.
//!
//! This test stands between the two and carries the link's units, so it holds them back while a burst
//! is made and sees that a chain was cut. Each put is of one octet repeated, the burst's own, so a
//! value of two octets is one no put carried.

use std::io::{BufReader, Read};
use std::net::{Shutdown, TcpListener, TcpStream};

use wz_codegen_build::{enter_network, libtest_name, NetworkRun, BASE_NETWORK};
use wz_host_test_support::stall::until;
use wz_integration_tests::common::{
    compile_pico_source, zenoh_pico_integration_library_dir, PicoHeaderArm,
};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use zenoh::qos::CongestionControl;
use zenoh::{Config, Session, Wait};

use super::four_libraries::Running;
use super::one_dialled_peer::send;

/// A peer that listens at `argv[1]` and says of each value it takes whether its octets are all one:
/// that octet and the length, or `torn`. The put of `demo/end` is said by its value.
const LISTENER: &str = r#"
#include <stdio.h>
#include <string.h>
#include <zenoh-pico.h>

static void on_sample(z_loaned_sample_t *sample, void *context) {
    (void)context;
    z_view_string_t key;
    z_keyexpr_as_view_string(z_sample_keyexpr(sample), &key);
    z_owned_slice_t value;
    if (z_bytes_to_slice(z_sample_payload(sample), &value) < 0) { printf("unread\n"); return; }
    const uint8_t *at = z_slice_data(z_loan(value));
    size_t len = z_slice_len(z_loan(value));
    if (z_string_len(z_loan(key)) == strlen("demo/end")) {
        printf("end %.*s\n", (int)len, (const char *)at);
    } else {
        size_t same = 0;
        while (same < len && at[same] == at[0]) same++;
        if (len != 0 && same == len) printf("whole %c %zu\n", at[0], len);
        else printf("torn at %zu of %zu\n", same, len);
    }
    z_drop(z_move(value));
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 2) return 2;
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, "peer");
    zp_config_insert(z_loan_mut(config), Z_CONFIG_LISTEN_KEY, argv[1]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) return 1;
    z_view_keyexpr_t key;
    z_view_keyexpr_from_str(&key, "demo/**");
    z_owned_closure_sample_t callback;
    z_closure_sample(&callback, on_sample, NULL, NULL);
    z_owned_subscriber_t subscriber;
    if (z_declare_subscriber(z_loan(s), &subscriber, z_loan(key), z_move(callback), NULL) < 0) return 1;
    printf("listening\n");
    getchar();
    z_drop(z_move(subscriber));
    z_drop(z_move(s));
    return 0;
}
"#;

/// The receive buffer of this test's end of the publisher's link, which the kernel doubles.
const RECEIVES: usize = 4096;

/// The octets of one put: three fragments, so the link that fills within a put mostly fills before
/// its last one. What came of a cut put, two fragments at most, and a whole one behind it are below
/// what the listener's library joins, so it reads two joined ones as a value and drops neither.
const LONGEST: usize = 148_000;

/// How many puts one burst holds: twice the octets the kernel keeps of one link to send, so the link
/// fills within the burst whatever the library holds beside it.
fn burst(len: usize) -> usize {
    let limits =
        std::fs::read_to_string("/proc/sys/net/ipv4/tcp_wmem").expect("the kernel's limits");
    let most = limits.split_whitespace().nth(2).expect("a third limit");
    2 * most.parse::<usize>().expect("a number of octets") / len + 2
}

/// Put `len` octets of `octet` under `key`, or drop them where `congestion` lets the session.
fn put(session: &Session, key: &str, octet: char, len: usize, congestion: CongestionControl) {
    let octet = u8::try_from(octet).expect("a letter of ASCII");
    session
        .put(key, vec![octet; len])
        .congestion_control(congestion)
        .wait()
        .expect("a put of a session that is up");
}

/// What this test saw of the units it carried.
#[derive(Default)]
struct Carried {
    /// Whether the last fragment said that more of its message follows.
    under_way: bool,
    /// How many chains ended before their last fragment.
    cut: usize,
}

impl Carried {
    /// Carry the units of `from` to `to` up to the put of `demo/end`, and count the chains cut.
    fn carry_to_the_end(&mut self, from: &mut impl Read, to: &mut TcpStream) {
        loop {
            let mut len = [0; 2];
            from.read_exact(&mut len).expect("the length of a unit");
            let mut unit = vec![0; usize::from(u16::from_le_bytes(len))];
            from.read_exact(&mut unit).expect("the unit");
            send(to, &unit);
            match parse_inbound(&unit) {
                Ok(InboundFrame::Fragment { more, markers, .. }) => {
                    self.cut += usize::from(self.under_way && (markers.first || markers.dropped));
                    self.under_way = more && !markers.dropped;
                }
                Ok(InboundFrame::Frame { payload, .. })
                    if payload.windows(8).any(|octets| octets == b"demo/end") =>
                {
                    return;
                }
                _ => {}
            }
        }
    }
}

/// A listening zenoh-pico takes no value that is part of one put and part of the next from a wz that
/// dialled it and cut a chain for want of room, and takes the put behind the cut whole. CONTROL: a
/// chain was cut, as this test sees of the units it carries. Turned red by a chain that begins on
/// the number of the fragment that did not leave, whatever the listener said of the markers it
/// reads (`PlaceState::chain`). It runs in a network of the test's own, whose ports no one else
/// takes.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_listening_pico_joins_no_put_with_the_one_whose_chain_wz_cut() {
    if enter_network(
        BASE_NETWORK,
        &libtest_name!(a_listening_pico_joins_no_put_with_the_one_whose_chain_wz_cut),
        &[wz_codegen_build::ZENOH_PICO_FIXTURE],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir for the compiled program");

    // The port the kernel chose, given back for the listener to take.
    let at = TcpListener::bind("127.0.0.1:0")
        .and_then(|free| free.local_addr())
        .expect("a port of this network");
    let source = dir.path().join("listener.c");
    std::fs::write(&source, LISTENER).expect("the listener's source is written");
    // The build upstream's own tests run on: another of its builds drops a message of more than
    // 4096 octets, cut or whole.
    let program = compile_pico_source(
        &source,
        dir.path(),
        &PicoHeaderArm::Integration.include_dirs(),
        &zenoh_pico_integration_library_dir(),
        "zenohpico",
    )
    .unwrap_or_else(|diag| panic!("the listener does not build against zenoh-pico\n{diag}"));
    let mut listener = Running::of(&program, &[format!("tcp/{at}")]);
    until("the listener", || {
        listener.printed().contains("listening") || listener.has_ended()
    });
    if listener.has_ended() {
        listener.fail("the listener ended");
    }

    let between = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    // Before the dial: a connection takes its window from the listener's buffer.
    socket2::SockRef::from(&between)
        .set_recv_buffer_size(RECEIVES)
        .expect("a small receive buffer");
    let address = between.local_addr().expect("the port the kernel chose");
    let dial = std::thread::spawn(move || {
        let config = Config::from_json5(&format!(
            r#"{{ mode: "client",
                  connect: {{ endpoints: ["tcp/{address}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("the session's configuration");
        let session = zenoh::open(config).wait().expect("the listener answers");
        put(&session, "demo/end", '0', 1, CongestionControl::Block);
        session
    });
    let (link, _) = between.accept().expect("the session's dial");
    let mut listens = TcpStream::connect(at).expect("the listener takes a dial");
    let (mut answers, mut asks) = (
        listens.try_clone().expect("the listener's end"),
        link.try_clone().expect("the session's end"),
    );
    // What the listener says goes back as it comes, and the end of its link behind it.
    let back = std::thread::spawn(move || {
        let _ = std::io::copy(&mut answers, &mut asks);
        let _ = asks.shutdown(Shutdown::Write);
    });

    // The handshake, up to the session's first put.
    let mut units = BufReader::new(link);
    let mut carried = Carried::default();
    carried.carry_to_the_end(&mut units, &mut listens);
    let session = dial.join().expect("the session opened");

    // Where in a put the link fills is the kernel's to say, and a put it fills in the last fragment
    // of is not cut: another length moves it.
    let mut bursts = Vec::new();
    for (octet, len) in ('a'..='h').zip((0..).map(|shorter| LONGEST - shorter * 2_000)) {
        for _ in 0..burst(len) {
            put(&session, "demo/chain", octet, len, CongestionControl::Drop);
        }
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let last = octet.to_ascii_uppercase();
                put(&session, "demo/chain", last, len, CongestionControl::Block);
                put(&session, "demo/end", octet, 1, CongestionControl::Block);
            });
            carried.carry_to_the_end(&mut units, &mut listens);
        });
        bursts.push((octet, len));
        if carried.cut > 0 {
            break;
        }
    }
    let ended = format!("end {}\n", bursts.last().expect("a burst was made").0);
    until("the listener's last put", || {
        listener.printed().contains(&ended) || listener.has_ended()
    });
    let said = listener.printed();
    // The close asks the listener whether it read what went before, so the units are carried until
    // the session's end of the link.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = std::io::copy(&mut units, &mut listens);
        });
        session.close().wait().expect("the session closes");
        drop(session);
    });
    let _ = listens.shutdown(Shutdown::Both);
    back.join().expect("the listener's answers were carried");
    listener.let_go();
    let _ = listener.its_end();

    assert!(
        carried.cut > 0,
        "CONTROL: no chain was cut in {} bursts, so this run tells nothing:\n{said}",
        bursts.len()
    );
    assert!(
        !said.contains("torn") && !said.contains("unread"),
        "the listener read a value no put carried:\n{said}"
    );
    for (octet, len) in bursts {
        let last = format!("whole {} {len}\n", octet.to_ascii_uppercase());
        assert!(
            said.contains(&last),
            "the listener did not read the put behind the burst of {octet}:\n{said}"
        );
    }
}
