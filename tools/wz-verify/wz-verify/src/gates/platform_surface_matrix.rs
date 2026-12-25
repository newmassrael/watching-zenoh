// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `platform-surface-matrix`: which hosts a surface runs on is upstream's answer, and wz has to
//! give the same one, built and run.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate (`--check`) as `scripts/wz-verify.sh
//! platform_surface_matrix`, in place of its script's pure modes. `--run` drives a leg's tests on a
//! host, so it, the script's selftest that covers it and the platform workflow's calls stay with
//! the script.
//!
//! The port of `scripts/lib/platform_surface_matrix.py`, whose docstring states the five arms.
//! `--check`, `--selftest`, `--legs HOST` and `--promoted HOST` print what the script prints: the
//! script's own Rust masker, its cfg evaluator, its module walk and every arm are ported whole,
//! since the verdicts depend on how they read a file (a span the grammar would give differently is
//! a different verdict). The link population and the kind table are the ones
//! `upstream_link_axis_gate.py` holds, copied here as [`AXIS_KINDS`] until that module's port
//! exports them.
//!
//! Deliberate differences:
//!
//! 1. `--run HOST` is a driver: it builds a leg's cargo tests and runs them on the host. The port
//!    answers the argument errors the script gives first (`--only` without `--run`, an empty
//!    `--only`), then refuses with exit 2 and one line naming the script. What only `--run` uses
//!    (the relay of cargo's output, the stall diagnostics, the colour of the leg's cargo, the
//!    attribution of cargo's results, a narrowed leg) and its selftest cases stay with the script.
//! 2. The files read are the corpus's: a crate target, a `mod` file or a host-interop test that
//!    git does not track is not there, where the script asks the disk.
//! 3. The upstream checkout is the anchor gate's [`pinned`], read through `Corpus::external`; the
//!    link crates are there when a file under `io/zenoh-links` is, where the script asks whether
//!    the directory exists.
//! 4. Where the script dies with a traceback (a resolver error, an unreadable upstream registry, a
//!    cfg the evaluator cannot place in a host-interop test's reach, an upstream crate root the
//!    predicate grammar refuses), the port refuses with the message on stderr, exit 1.
//! 5. A failing selftest names its values in Rust's notation, not Python's `repr`.
//! 6. A host name is lowered by `str::to_lowercase`, Python's `str.lower` by its own table; the two
//!    differ only on characters no host name has.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, LazyLock};

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::pyre::{self, Caps, Re};
use wz_corpus::trace::LOCATION;
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::pinned;
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[
        ".github/workflows/platform.yml",
        "crates",
        "scripts/lib/upstream_feature_census.py",
    ],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &["the location of the tree", "the pinned upstream checkout"],
};

/// The hosts graded, in the order every set of them is printed.
pub const HOSTS: [&str; 3] = ["linux", "macos", "windows"];
/// The hosts this gate carries an execution leg for.
pub const LEG_HOSTS: [&str; 2] = ["macos", "windows"];

pub const RUNTIME: &str = "wz-runtime-tokio";
pub const RUNTIME_LIB: &str = "crates/wz-runtime-tokio/src/lib.rs";
pub const RUNTIME_TESTS: &str = "crates/wz-runtime-tokio/tests";
pub const HOST_INTEROP_TESTS: &str = "crates/wz-host-interop-tests/tests";
pub const PLATFORM_WORKFLOW: &str = ".github/workflows/platform.yml";
/// wz's link module, whose `pub enum LinkKind` is the link population.
pub const WZ_LINK: &str = "crates/wz-session-core/src/link.rs";

/// Upstream's link registry, joined by part as the script joins it: a path to read, not a claim
/// about upstream.
fn registry() -> String {
    ["io", "zenoh-link", "src", "lib.rs"].join("/")
}

/// The pin's manifest that names what `zenohd` is built with by default.
fn zenoh_manifest() -> String {
    ["zenoh", "Cargo.toml"].join("/")
}

/// `upstream_link_axis_gate.KINDS`: wz kind, its row in wz's doc table, and the upstream link
/// crate it mirrors (its directory suffix), none for a kind of wz's own.
pub const AXIS_KINDS: [(&str, &str, Option<&str>); 12] = [
    ("Tcp", "tcp", Some("tcp")),
    ("Udp", "udp", Some("udp")),
    ("UdpReliable", "udp-reliable", Some("udp")),
    ("Tls", "tls", Some("tls")),
    ("Quic", "quic", Some("quic")),
    ("QuicDatagram", "quic-datagram", Some("quic-datagram")),
    ("Serial", "serial", Some("serial")),
    ("Unixpipe", "unixpipe", Some("unixpipe")),
    ("UnixsockStream", "unixsock-stream", Some("unixsock-stream")),
    ("Vsock", "vsock", Some("vsock")),
    ("Ws", "ws", Some("ws")),
    ("Dtls", "dtls", None),
];

/// The upstream crate `AXIS_KINDS` maps `kind` to: none for a kind it does not map, some none
/// for a kind of wz's own.
fn axis_crate(kind: &str) -> Option<Option<&'static str>> {
    AXIS_KINDS
        .iter()
        .find(|(k, _, _)| *k == kind)
        .map(|(_, _, krate)| *krate)
}

/// `own_kinds`: the kinds of wz's own, which no upstream link stands for. No pin serves them on
/// any host, so this matrix, which grades wz's hosts against the pin's, holds no row of them and
/// RUNTIME_LINKS maps none.
fn is_own_kind(kind: &str) -> bool {
    axis_crate(kind) == Some(None)
}

/// wz kind -> (its wz-runtime-tokio feature, the `pub mod` that implements it).
pub const RUNTIME_LINKS: [(&str, &str, &str); 11] = [
    ("Tcp", "transport-link-tcp", "link_pipeline"),
    ("Udp", "transport-link-udp", "udp_pipeline"),
    (
        "UdpReliable",
        "transport-link-udp-reliable",
        "udp_reliable_pipeline",
    ),
    ("Tls", "transport-link-tls", "tls_pipeline"),
    ("Quic", "transport-link-quic", "quic_pipeline"),
    (
        "QuicDatagram",
        "transport-link-quic-datagram",
        "quic_datagram_pipeline",
    ),
    ("Serial", "transport-link-serial", "serial_pipeline"),
    ("Unixpipe", "transport-link-unixpipe", "unixpipe_pipeline"),
    (
        "UnixsockStream",
        "transport-link-unixsock",
        "unixsock_pipeline",
    ),
    ("Vsock", "transport-link-vsock", "vsock_pipeline"),
    ("Ws", "transport-link-ws", "ws_pipeline"),
];

fn is_runtime_link(kind: &str) -> bool {
    RUNTIME_LINKS.iter().any(|(k, _, _)| *k == kind)
}

/// Host-restricted wz-runtime-tokio features that are not links -> (feature, its `pub mod`, the
/// upstream crate it mirrors).
pub const RUNTIME_FEATURES: [(&str, &str, &str, &str); 1] = [(
    "Uring",
    "runtime-tokio-uring",
    "uring",
    "commons/zenoh-uring",
)];

/// A surface and a host.
pub type KindHost<'a> = (&'a str, &'a str);
/// A row of `SERVE_GAPS` or `EXEC_GAPS`: (surface, host) -> (open-debt item, why).
pub type Debt<'a> = (KindHost<'a>, (i64, &'a str));
/// A row of `INTEROP_GAPS`: (kind, host) -> (reason, why).
pub type Omission<'a> = (KindHost<'a>, (&'a str, &'a str));
/// A row of a promotion table: (kind, host) -> the two hosted runs.
pub type Promotion<'a> = (KindHost<'a>, (i64, i64));
/// A table from a kind to a test (or a target).
pub type Table<'a> = [(&'a str, &'a str)];
/// A row of `HOST_EVIDENCE`: (kind, host) -> the tests that host alone runs.
pub type HostTests<'a> = (KindHost<'a>, &'a [&'a str]);
/// A surface that is not a link, the hosts that owe it and its opt-in targets.
pub type Plane<'a> = (&'a str, Hosts, &'a [&'a str]);

/// (surface, host) where upstream serves it and wz does not. Empty: every row is a debt.
pub const SERVE_GAPS: [Debt<'static>; 0] = [];

/// wz kind -> what runs it: a wz-runtime-tokio integration-test target by its name, or one test of
/// another package as `package/target/test` ([`Witness`]), whose target is `lib` for a test of its
/// library. The C ABI's system tests open both ends of a session on the cooperative engine over the
/// link and carry a put across it. No line is there to lend a serial link on every host, so what
/// each host reads is the link over a line in memory, and [`HOST_EVIDENCE`] adds the host's own.
///
/// The cooperative engine has no reliable-datagram link, so `UdpReliable` is witnessed where one is.
/// `Vsock` is served on no host with a leg, and has no row.
pub const EVIDENCE: [(&str, &[&str]); 10] = [
    (
        "Tcp",
        &["wz-capi-c/wz_capi_c_system/files::links::a_client_reaches_a_peer_over_tcp"],
    ),
    (
        "Udp",
        &["wz-capi-c/wz_capi_c_system/files::links::a_client_reaches_a_peer_over_udp"],
    ),
    ("UdpReliable", &["udp_reliable_e2e"]),
    (
        "Tls",
        &[
            "wz-capi-c/wz_capi_c_system/files::tls::a_client_that_trusts_the_peers_certificate_reaches_it_over_tls",
        ],
    ),
    (
        "Quic",
        &[
            "wz-capi-c/wz_capi_c_system/files::quic::a_client_that_trusts_the_peers_certificate_reaches_it_over_quic",
        ],
    ),
    (
        "QuicDatagram",
        &[
            "wz-capi-c/wz_capi_c_system/files::quic::a_client_reaches_its_peer_over_a_link_of_quic_datagrams",
        ],
    ),
    (
        "Serial",
        &[
            "wz-runtime-coop/lib/serial_link::links::tests::a_dial_that_waits_is_made_once_the_peer_answers_on_the_line",
            "wz-runtime-coop/lib/serial_link::links::tests::a_link_frames_each_batch_and_hands_over_each_whole_frame_it_reads",
        ],
    ),
    (
        "Unixpipe",
        &["wz-capi-c/wz_capi_c_system/files::unixpipe::a_client_reaches_a_peer_over_unixpipe"],
    ),
    (
        "UnixsockStream",
        &[
            "wz-capi-c/wz_capi_c_system/files::links::a_client_reaches_a_peer_over_a_unix_socket_until_it_closes",
        ],
    ),
    (
        "Ws",
        &["wz-capi-c/wz_capi_c_system/files::links::a_client_reaches_a_peer_over_ws"],
    ),
];

/// (wz kind, host) -> what runs it there beside its EVIDENCE, for a test that only that host
/// compiles. A Windows runner has no COM port, so what it can be asked is whether the build reaches
/// the host's ports at all.
pub const HOST_EVIDENCE: [HostTests<'static>; 2] = [
    (
        ("Serial", "macos"),
        &["wz-capi-c/wz_capi_c_system/files::serial::a_client_reaches_a_peer_over_a_serial_line"],
    ),
    (
        ("Serial", "windows"),
        &[
            "wz-capi-c/lib/session::coop_engine::tests::serial::a_serial_listener_on_a_port_the_host_has_not_is_refused_as_a_line",
        ],
    ),
];

/// Surfaces that are not links, and the opt-in targets that witness them on a host.
pub const PLANES: [Plane<'static>; 2] = [
    ("UdpMulticast", Hosts::ALL, &["multicast_host_roundtrip"]),
    ("InterfaceTable", Hosts::ALL, &["link_interfaces_host"]),
];

/// (kind, host) that wz serves and builds in the leg but no target can run there. Empty.
pub const EXEC_GAPS: [Debt<'static>; 0] = [];

/// wz link kind -> the opt-in test of the host-interop crate that dials a stock `zenohd` over it.
pub const INTEROP: [(&str, &str); 8] = [
    (
        "Tcp",
        "wz_client_reaches_established_against_a_stock_zenohd_on_this_host",
    ),
    (
        "Udp",
        "wz_client_reaches_established_against_a_stock_zenohd_over_udp_on_this_host",
    ),
    (
        "UdpReliable",
        "wz_client_reaches_established_against_a_stock_zenohd_over_udp_reliable_on_this_host",
    ),
    (
        "Tls",
        "wz_client_reaches_established_against_a_stock_zenohd_over_tls_on_this_host",
    ),
    (
        "Quic",
        "wz_client_reaches_established_against_a_stock_zenohd_over_quic_on_this_host",
    ),
    (
        "QuicDatagram",
        "wz_client_reaches_established_against_a_stock_zenohd_over_quic_datagram_on_this_host",
    ),
    (
        "UnixsockStream",
        "wz_client_reaches_established_against_a_stock_zenohd_over_unixsock_on_this_host",
    ),
    (
        "Ws",
        "wz_client_reaches_established_against_a_stock_zenohd_over_ws_on_this_host",
    ),
];

/// The one reason a served link may have no interop test: the default `zenohd` omits it.
pub const ROUTER_OMITS: &str = "router-omits";

pub const INTEROP_GAPS: [Omission<'static>; 3] = [
    (
        ("Serial", "macos"),
        (
            ROUTER_OMITS,
            r#"the serial link (`io/zenoh-link/src/lib.rs` @ `#[cfg(feature = "transport_serial")]`) is not a default feature of the zenoh crate"#,
        ),
    ),
    (
        ("Serial", "windows"),
        (
            ROUTER_OMITS,
            r#"the serial link (`io/zenoh-link/src/lib.rs` @ `#[cfg(feature = "transport_serial")]`) is not a default feature of the zenoh crate"#,
        ),
    ),
    (
        ("Unixpipe", "macos"),
        (
            ROUTER_OMITS,
            r#"the named-pipe link (`io/zenoh-link/src/lib.rs` @ `#[cfg(feature = "transport_unixpipe")]`) is not a default feature of the zenoh crate"#,
        ),
    ),
];

/// (kind, host) -> the two consecutive green hosted runs that promoted its handshake test.
pub const INTEROP_PROMOTED: [Promotion<'static>; 15] = [
    (("Tcp", "macos"), (37102598609, 37105204094)),
    (("Tcp", "windows"), (37102598609, 37105204094)),
    (("Ws", "macos"), (37105204094, 37109725746)),
    (("Ws", "windows"), (37105204094, 37109725746)),
    (("Udp", "macos"), (37105204094, 37109725746)),
    (("Udp", "windows"), (37105204094, 37109725746)),
    (("Tls", "macos"), (37105204094, 37109725746)),
    (("Tls", "windows"), (37105204094, 37109725746)),
    (("Quic", "macos"), (37105204094, 37109725746)),
    (("Quic", "windows"), (37105204094, 37109725746)),
    (("UdpReliable", "macos"), (37109725746, 37111623432)),
    (("UdpReliable", "windows"), (37109725746, 37111623432)),
    (("QuicDatagram", "macos"), (37109725746, 37111623432)),
    (("QuicDatagram", "windows"), (37109725746, 37111623432)),
    (("UnixsockStream", "macos"), (37109725746, 37111623432)),
];

/// wz link kind -> the opt-in test that carries a publication across that link.
pub const INTEROP_DATA: [(&str, &str); 8] = [
    (
        "Tcp",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_tcp_on_this_host",
    ),
    (
        "Udp",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_udp_on_this_host",
    ),
    (
        "UdpReliable",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_udp_reliable_on_this_host",
    ),
    (
        "Tls",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_tls_on_this_host",
    ),
    (
        "Quic",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_quic_on_this_host",
    ),
    (
        "QuicDatagram",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_quic_datagram_on_this_host",
    ),
    (
        "UnixsockStream",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_unixsock_on_this_host",
    ),
    (
        "Ws",
        "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_ws_on_this_host",
    ),
];

/// The prefix every data test's name carries.
pub const DATA_STEM: &str = "wz_publisher_reaches_a_subscriber_through_a_stock_zenohd_over_";

/// (kind, host) -> the two consecutive green hosted runs of that host's data test.
pub const INTEROP_DATA_PROMOTED: [Promotion<'static>; 15] = [
    (("Tcp", "macos"), (37158440974, 37160712846)),
    (("Ws", "macos"), (37158440974, 37160712846)),
    (("Udp", "macos"), (37158440974, 37160712846)),
    (("UdpReliable", "macos"), (37158440974, 37160712846)),
    (("Tls", "macos"), (37158440974, 37160712846)),
    (("Quic", "macos"), (37158440974, 37160712846)),
    (("QuicDatagram", "macos"), (37158440974, 37160712846)),
    (("UnixsockStream", "macos"), (37158440974, 37160712846)),
    (("Tcp", "windows"), (37160712846, 37167490616)),
    (("Ws", "windows"), (37160712846, 37167490616)),
    (("Udp", "windows"), (37160712846, 37167490616)),
    (("UdpReliable", "windows"), (37160712846, 37167490616)),
    (("Tls", "windows"), (37160712846, 37167490616)),
    (("Quic", "windows"), (37160712846, 37167490616)),
    (("QuicDatagram", "windows"), (37160712846, 37167490616)),
];

/// The value of a key in an ordered table, the first row's.
fn lookup<'t, K: PartialEq + ?Sized, V>(rows: &'t [(&K, V)], key: &K) -> Option<&'t V> {
    rows.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

fn lookup_pair<'t, V>(rows: &'t [(KindHost, V)], kind: &str, host: &str) -> Option<&'t V> {
    rows.iter()
        .find(|((k, h), _)| *k == kind && *h == host)
        .map(|(_, v)| v)
}

// ─── hosts ───────────────────────────────────────────────────────────────────

/// A set of graded hosts (`frozenset` of their names).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Hosts(u8);

impl Hosts {
    pub const NONE: Hosts = Hosts(0);
    pub const ALL: Hosts = Hosts(0b111);
    pub const UNIX: Hosts = Hosts(0b011);

    fn bit(host: &str) -> u8 {
        match host {
            "linux" => 1,
            "macos" => 2,
            "windows" => 4,
            _ => 0,
        }
    }

    pub fn of(hosts: &[&str]) -> Hosts {
        let mut bits = 0;
        for host in hosts {
            bits |= Hosts::bit(host);
        }
        Hosts(bits)
    }

    pub fn has(self, host: &str) -> bool {
        self.0 & Hosts::bit(host) != 0
    }

    pub fn and(self, other: Hosts) -> Hosts {
        Hosts(self.0 & other.0)
    }

    pub fn minus(self, other: Hosts) -> Hosts {
        Hosts(self.0 & !other.0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `_fmt`: `{linux, macos}`, in [`HOSTS`] order.
    pub fn fmt(self) -> String {
        let names: Vec<&str> = HOSTS.iter().copied().filter(|h| self.has(h)).collect();
        format!("{{{}}}", names.join(", "))
    }
}

fn host_arch(host: &str) -> &'static str {
    if host == "macos" {
        "aarch64"
    } else {
        "x86_64"
    }
}

// ─── Rust text: comments and literals masked, offsets kept ──────────────────

static RAW_OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r#"(?:br|rb|r)(#*)""#, pyre::NONE));

/// `mask`: `text` with every comment and, with `literals`, every literal's body blanked.
///
/// The script walks code points; a blanked character becomes as many spaces as its UTF-8
/// length, so every byte offset of the mask indexes the text, as every code point offset of the
/// script's mask does.
pub fn mask(text: &str, literals: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut at: Vec<usize> = Vec::with_capacity(chars.len() + 1);
    let mut offset = 0;
    for c in &chars {
        at.push(offset);
        offset += c.len_utf8();
    }
    at.push(offset);
    let n = chars.len();
    let mut blanked = vec![false; n];
    let blank = |blanked: &mut [bool], a: usize, b: usize| {
        for k in a..b.min(n) {
            if chars[k] != '\n' {
                blanked[k] = true;
            }
        }
    };
    let starts = |i: usize, s: &str| -> bool {
        s.chars()
            .enumerate()
            .all(|(offset, c)| chars.get(i + offset) == Some(&c))
    };
    let find = |from: usize, s: &str| -> Option<usize> { (from..n).find(|&k| starts(k, s)) };
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if c == '/' && starts(i, "//") {
            let j = find(i, "\n").unwrap_or(n);
            blank(&mut blanked[..], i, j);
            i = j;
            continue;
        }
        if c == '/' && starts(i, "/*") {
            let (mut depth, mut j) = (1, i + 2);
            while j < n && depth > 0 {
                if starts(j, "/*") {
                    depth += 1;
                    j += 2;
                } else if starts(j, "*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut blanked[..], i, j);
            i = j;
            continue;
        }
        if (c == 'r' || c == 'b') && (i == 0 || !ident_char(chars[i - 1])) {
            if let Some(m) = RAW_OPEN.match_(&text[at[i]..]) {
                let end = i + m.whole().chars().count();
                let close = format!("\"{}", m.g(1));
                let width = close.chars().count();
                let j = find(end, &close).map_or(n, |j| j + width);
                if literals {
                    blank(&mut blanked[..], end, j.saturating_sub(width));
                }
                i = j;
                continue;
            }
        }
        if c == '"' {
            let mut j = i + 1;
            while j < n && chars[j] != '"' {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            if literals {
                blank(&mut blanked[..], i + 1, j);
            }
            i = j + 1;
            continue;
        }
        if c == '\'' {
            if i + 1 < n && chars[i + 1] == '\\' {
                let j = find(i + 3, "'").unwrap_or(n);
                if literals {
                    blank(&mut blanked[..], i + 1, j);
                }
                i = j + 1;
                continue;
            }
            if i + 2 < n && chars[i + 2] == '\'' {
                if literals {
                    blank(&mut blanked[..], i + 1, i + 2);
                }
                i += 3;
                continue;
            }
        }
        i += 1;
    }
    let mut out = String::with_capacity(text.len());
    for (k, c) in chars.iter().enumerate() {
        if blanked[k] {
            for _ in 0..c.len_utf8() {
                out.push(' ');
            }
        } else {
            out.push(*c);
        }
    }
    out
}

fn ident_char(c: char) -> bool {
    py::is_alnum(c) || c == '_'
}

/// The number of code points before byte `pos`: the offset the script would print.
fn char_offset(text: &str, pos: usize) -> usize {
    text[..pos.min(text.len())].chars().count()
}

// ─── cfg predicates ──────────────────────────────────────────────────────────

/// `UnknownCfg` (a cfg atom this evaluator has no host answer for) or a `ValueError`; both are
/// `ValueError`s to the script, and its message is the error's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CfgError {
    Unknown(String),
    Value(String),
}

impl fmt::Display for CfgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CfgError::Unknown(text) | CfgError::Value(text) => f.write_str(text),
        }
    }
}

/// A cfg predicate: `("all"|"any"|"not", args)`, `("id", name)` or `("kv", key, value)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pred {
    Op(&'static str, Vec<Pred>),
    Id(String),
    Kv(String, String),
}

static TOKEN: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\s*(?:(?P<id>[A-Za-z_][A-Za-z0-9_]*)|(?P<str>"(?:[^"\\]|\\.)*")|(?P<p>[(),=]))"#,
        pyre::S,
    )
});

const ID: u8 = 1;
const STR: u8 = 2;

#[derive(Clone, Debug)]
struct Token {
    kind: u8,
    val: String,
    end: usize,
}

/// `_tokens` with the one token of look-ahead `parse_cfg` keeps.
struct Tokens<'t> {
    text: &'t str,
    pos: usize,
    look: Option<Token>,
}

impl Tokens<'_> {
    fn next_token(&mut self) -> Result<Token, CfgError> {
        let rest = self.text.get(self.pos..).unwrap_or("");
        let Some(m) = TOKEN.match_(rest) else {
            return Err(CfgError::Value(format!(
                "unreadable cfg predicate at offset {}",
                char_offset(self.text, self.pos)
            )));
        };
        let kind = (1..=3).find(|&g| m.get(g).is_some()).unwrap_or(3) as u8;
        let token = Token {
            kind,
            val: m.g(usize::from(kind)).to_string(),
            end: self.pos + m.end(),
        };
        self.pos = token.end;
        Ok(token)
    }

    fn peek(&mut self) -> Result<String, CfgError> {
        if self.look.is_none() {
            self.look = Some(self.next_token()?);
        }
        Ok(self
            .look
            .as_ref()
            .map(|t| t.val.clone())
            .unwrap_or_default())
    }

    fn take(&mut self) -> Result<Token, CfgError> {
        self.peek()?;
        Ok(self.look.take().expect("peek filled the look-ahead"))
    }

    fn pred(&mut self) -> Result<Pred, CfgError> {
        let Token { kind, val, .. } = self.take()?;
        if kind != ID {
            return Err(CfgError::Value(format!(
                "cfg predicate expected a name, got {}",
                py_str(&val)
            )));
        }
        let op = match val.as_str() {
            "all" => Some("all"),
            "any" => Some("any"),
            "not" => Some("not"),
            _ => None,
        };
        if let Some(op) = op {
            if self.peek()? == "(" {
                self.take()?;
                let mut args = Vec::new();
                while self.peek()? != ")" {
                    args.push(self.pred()?);
                    if self.peek()? == "," {
                        self.take()?;
                    } else if self.peek()? != ")" {
                        return Err(CfgError::Value(format!(
                            "cfg `{val}(..)` expected `,` or `)`"
                        )));
                    }
                }
                self.take()?;
                if op == "not" && args.len() != 1 {
                    return Err(CfgError::Value(
                        "cfg `not(..)` takes exactly one predicate".to_string(),
                    ));
                }
                return Ok(Pred::Op(op, args));
            }
        }
        if self.peek()? == "=" {
            self.take()?;
            let Token {
                kind: skind,
                val: sval,
                ..
            } = self.take()?;
            if skind != STR {
                return Err(CfgError::Value(format!(
                    "cfg `{val} = ..` expected a string"
                )));
            }
            return Ok(Pred::Kv(val, sval[1..sval.len() - 1].to_string()));
        }
        Ok(Pred::Id(val))
    }
}

/// `parse_cfg`: the predicate that starts at byte `pos` (just after `cfg(`), and the offset just
/// past its closing `)`.
pub fn parse_cfg(text: &str, pos: usize) -> Result<(Pred, usize), CfgError> {
    let mut toks = Tokens {
        text,
        pos,
        look: None,
    };
    let tree = toks.pred()?;
    let Token { val, end, .. } = toks.take()?;
    if val != ")" {
        return Err(CfgError::Value(format!(
            "cfg predicate did not close, got {}",
            py_str(&val)
        )));
    }
    Ok((tree, end))
}

/// The bare cfg names that are the same on every graded host.
fn bare(name: &str) -> Option<bool> {
    match name {
        "test" | "debug_assertions" => Some(true),
        "doc" | "docsrs" | "miri" => Some(false),
        _ => None,
    }
}

/// `holds`: whether `tree` holds on `host` with the features `feat` turns on; `all` and `any`
/// stop where Python's do, so an atom after the deciding one is never asked.
pub fn holds(tree: &Pred, host: &str, feat: &dyn Fn(&str) -> bool) -> Result<bool, CfgError> {
    match tree {
        Pred::Op("all", args) => {
            for a in args {
                if !holds(a, host, feat)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Pred::Op("any", args) => {
            for a in args {
                if holds(a, host, feat)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Pred::Op(_, args) => Ok(!holds(&args[0], host, feat)?),
        Pred::Id(name) => match name.as_str() {
            "unix" => Ok(Hosts::UNIX.has(host)),
            "windows" => Ok(host == "windows"),
            other => bare(other).ok_or_else(|| CfgError::Unknown(other.to_string())),
        },
        Pred::Kv(key, value) => match key.as_str() {
            "feature" => Ok(feat(value)),
            "target_os" => Ok(host == value),
            "target_family" => Ok(match value.as_str() {
                "unix" => Hosts::UNIX.has(host),
                "windows" => host == "windows",
                _ => false,
            }),
            "target_arch" => Ok(host_arch(host) == value),
            "target_pointer_width" => Ok(value == "64"),
            _ => Err(CfgError::Unknown(format!("{key} = \"{value}\""))),
        },
    }
}

/// `hosts_of`: the hosts on which every predicate holds.
pub fn hosts_of<'p>(
    preds: impl IntoIterator<Item = &'p Pred> + Clone,
    feat: &dyn Fn(&str) -> bool,
) -> Result<Hosts, CfgError> {
    let mut out = Vec::new();
    for host in HOSTS {
        let mut all = true;
        for p in preds.clone() {
            if !holds(p, host, feat)? {
                all = false;
                break;
            }
        }
        if all {
            out.push(host);
        }
    }
    Ok(Hosts::of(&out))
}

/// `features_named`.
pub fn features_named(tree: &Pred) -> BTreeSet<String> {
    match tree {
        Pred::Op(_, args) => args.iter().flat_map(features_named).collect(),
        Pred::Kv(key, value) if key == "feature" => BTreeSet::from([value.clone()]),
        _ => BTreeSet::new(),
    }
}

/// `render`.
pub fn render(tree: &Pred) -> String {
    match tree {
        Pred::Op(op, args) => {
            let inner: Vec<String> = args.iter().map(render).collect();
            format!("{op}({})", inner.join(", "))
        }
        Pred::Id(name) => name.clone(),
        Pred::Kv(key, value) => format!("{key} = \"{value}\""),
    }
}

fn everything(_feature: &str) -> bool {
    true
}

fn render_all(preds: &[Pred]) -> String {
    preds.iter().map(render).collect::<Vec<_>>().join(" & ")
}

// ─── gated spans inside one file ─────────────────────────────────────────────

static ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#(!?)\[\s*cfg\s*\(", pyre::NONE));
static KEYWORD_ITEM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:pub(?:\s*\([^)]*\))?\s+)?(?:fn|mod|impl|struct|enum|trait|const|static|type|use|extern|unsafe|async|union|macro_rules|let)\b",
        pyre::NONE,
    )
});
static MOD_DECL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bmod\s+(?:r#)?([A-Za-z_]\w*)\s*;", pyre::NONE));
static MOD_INLINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bmod\s+(?:r#)?([A-Za-z_]\w*)\s*\{", pyre::NONE));
static PATH_ATTR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"#\[\s*path\s*=\s*"([^"]+)"\s*\]"#, pyre::NONE));
static MACRO_RULES: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bmacro_rules!\s*[A-Za-z_]\w*\s*([({\[])", pyre::NONE));

/// `_close_bracket`: the offset just past the bracket that closes the one at `i`.
fn close_bracket(masked: &str, i: usize) -> usize {
    let mut depth = 0i64;
    for (j, b) in masked.bytes().enumerate().skip(i) {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
    }
    masked.len()
}

fn space_at(masked: &str, i: usize) -> Option<usize> {
    masked
        .get(i..)
        .and_then(|rest| rest.chars().next())
        .filter(|c| py::is_space(*c))
        .map(char::len_utf8)
}

fn skip_attrs(masked: &str, mut i: usize) -> usize {
    loop {
        while let Some(width) = space_at(masked, i) {
            i += width;
        }
        if masked.get(i..).is_some_and(|rest| rest.starts_with("#[")) {
            i = close_bracket(masked, i + 1);
            continue;
        }
        return i;
    }
}

/// `item_span`: the item an outer attribute ending at `i` gates.
pub fn item_span(masked: &str, i: usize) -> (usize, usize) {
    let start = skip_attrs(masked, i);
    let keyword = KEYWORD_ITEM.match_(&masked[start..]).is_some();
    let mut depth = 0i64;
    for (j, b) in masked.bytes().enumerate().skip(start) {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    return (start, j);
                }
                depth -= 1;
                if depth == 0 && b == b'}' {
                    return (start, j + 1);
                }
            }
            b';' if depth == 0 => return (start, j + 1),
            b',' if depth == 0 && !keyword => return (start, j + 1),
            _ => {}
        }
    }
    (start, masked.len())
}

/// `_block_rest`: from `i` to the end of the block enclosing it.
fn block_rest(masked: &str, i: usize) -> (usize, usize) {
    let mut depth = 0i64;
    for (j, b) in masked.bytes().enumerate().skip(i) {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    return (i, j);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    (i, masked.len())
}

/// One cfg attribute: its line, its predicate, the span it gates and whether it is inner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub line: usize,
    pub tree: Pred,
    pub span: (usize, usize),
    pub inner: bool,
}

/// `cfg_sites`: every cfg attribute that gates compiled code.
pub fn cfg_sites(text: &str, masked: &str) -> Result<Vec<Site>, CfgError> {
    let code = mask(text, false);
    let templates: Vec<(usize, usize)> = MACRO_RULES
        .finditer(masked)
        .iter()
        .map(|m| (m.end() - 1, close_bracket(masked, m.end() - 1)))
        .collect();
    let mut sites = Vec::new();
    for m in ATTR.finditer(masked) {
        if templates
            .iter()
            .any(|&(a, b)| a < m.start() && m.start() < b)
        {
            continue;
        }
        let (tree, end) = parse_cfg(&code, m.end())?;
        let Some(close) = masked.get(end..).and_then(|rest| rest.find(']')) else {
            return Err(CfgError::Value("cfg attribute never closes".to_string()));
        };
        let close = end + close;
        let inner = !m.g(1).is_empty();
        let span = if inner {
            block_rest(masked, close + 1)
        } else {
            item_span(masked, close + 1)
        };
        sites.push(Site {
            line: text[..m.start()].matches('\n').count() + 1,
            tree,
            span,
            inner,
        });
    }
    Ok(sites)
}

/// `context_at`: the predicates whose span holds `pos`.
pub fn context_at(sites: &[Site], pos: usize) -> Vec<Pred> {
    sites
        .iter()
        .filter(|s| s.span.0 <= pos && pos < s.span.1)
        .map(|s| s.tree.clone())
        .collect()
}

/// One file as the gate reads it.
#[derive(Debug)]
pub struct SourceFile {
    /// As the script names it (`str(Path)`).
    pub path: String,
    pub text: String,
    pub masked: String,
    pub sites: Vec<Site>,
}

/// `source`.
pub fn source(text: &str, path: &str) -> Result<SourceFile, CfgError> {
    let masked = mask(text, true);
    let sites = cfg_sites(text, &masked).map_err(|e| CfgError::Value(format!("{path}: {e}")))?;
    Ok(SourceFile {
        path: path.to_string(),
        text: text.to_string(),
        masked,
        sites,
    })
}

/// The files of one crate target, each with the cfg context it is reached under.
pub type Files = Vec<(Arc<SourceFile>, Vec<Pred>)>;

/// `_attr_run_start`: walk back from `pos` over whitespace and complete `#[..]` groups.
fn attr_run_start(masked: &str, pos: usize) -> usize {
    let bytes = masked.as_bytes();
    let mut i = pos;
    loop {
        let mut j = i;
        while let Some(c) = masked[..j].chars().next_back().filter(|c| py::is_space(*c)) {
            j -= c.len_utf8();
        }
        if j > 0 && bytes[j - 1] == b']' {
            let mut depth = 0i64;
            let mut k = j as i64 - 1;
            while k >= 0 {
                match bytes[k as usize] {
                    b']' => depth += 1,
                    b'[' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                k -= 1;
            }
            if k > 0 && bytes[k as usize - 1] == b'#' {
                i = k as usize - 1;
                continue;
            }
        }
        return i;
    }
}

// ─── paths as pathlib writes them ───────────────────────────────────────────

/// `str(PurePosixPath(p))`: empty and `.` components dropped, `..` kept.
fn pathlib(p: &str) -> String {
    let absolute = p.starts_with('/');
    let parts: Vec<&str> = p
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    match (absolute, parts.is_empty()) {
        (true, _) => format!("/{}", parts.join("/")),
        (false, true) => ".".to_string(),
        (false, false) => parts.join("/"),
    }
}

/// `a / b`.
fn pjoin(a: &str, b: &str) -> String {
    if b.starts_with('/') {
        pathlib(b)
    } else {
        pathlib(&format!("{a}/{b}"))
    }
}

/// `Path.parent`.
fn parent(p: &str) -> String {
    let p = pathlib(p);
    match p.rfind('/') {
        Some(0) => "/".to_string(),
        Some(k) => p[..k].to_string(),
        None => ".".to_string(),
    }
}

/// `Path.name`.
fn name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// `Path.stem`.
fn stem(p: &str) -> &str {
    let name = name(p);
    match name.rfind('.') {
        Some(k) if k > 0 && k + 1 < name.len() => &name[..k],
        _ => name,
    }
}

// ─── the module tree of a crate target ──────────────────────────────────────

/// The tree's files as the script reads them from the disk, by the paths it names them with.
pub struct Reader<'c> {
    corpus: &'c Corpus,
    /// `ROOT`: the resolved root, and the root as given, either of which a path may start with.
    roots: Vec<String>,
    cache: HashMap<String, Arc<SourceFile>>,
}

impl<'c> Reader<'c> {
    pub fn new(corpus: &'c Corpus, root: &str, given: &str) -> Reader<'c> {
        let mut roots = vec![root.to_string()];
        if given != root {
            roots.push(given.to_string());
        }
        Reader {
            corpus,
            roots,
            cache: HashMap::new(),
        }
    }

    /// The resolved root the script's `ROOT` is.
    pub fn root(&self) -> &str {
        &self.roots[0]
    }

    /// The tracked file a path names, if it is under the root.
    fn key(&self, path: &str) -> Option<String> {
        let path = if path.starts_with('/') {
            self.roots.iter().find_map(|root| {
                path.strip_prefix(root.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
            })?
        } else {
            path
        };
        let normal = py::normpath(path);
        (!normal.starts_with("../") && normal != "..").then_some(normal)
    }

    /// `path.is_file()`.
    pub fn exists(&self, path: &str) -> bool {
        self.key(path)
            .is_some_and(|key| self.corpus.file(&key).is_some())
    }

    /// `load`: the file at `path`, read once.
    pub fn load(&mut self, path: &str) -> Result<Arc<SourceFile>, CfgError> {
        if let Some(src) = self.cache.get(path) {
            return Ok(Arc::clone(src));
        }
        let text = self
            .key(path)
            .and_then(|key| self.corpus.text(&key).ok().flatten())
            .ok_or_else(|| CfgError::Value(format!("{path}: unreadable")))?;
        let src = Arc::new(source(text, path)?);
        self.cache.insert(path.to_string(), Arc::clone(&src));
        Ok(src)
    }

    /// `rel`: a path relative to the root, or as given when it is outside it.
    pub fn rel(&self, path: &str) -> String {
        if path.starts_with('/') {
            let normal = py::normpath(path);
            for root in &self.roots {
                if let Some(rest) = normal
                    .strip_prefix(root.as_str())
                    .and_then(|r| r.strip_prefix('/'))
                {
                    return rest.to_string();
                }
            }
        }
        path.to_string()
    }
}

/// `walk`: every file one crate target compiles, with the cfg context it is reached under, and
/// the `mod` declarations that resolve to no file.
pub fn walk(root: &str, reader: &mut Reader) -> Result<(Files, Vec<String>), CfgError> {
    let mut out: Files = Vec::new();
    let mut findings = Vec::new();
    let mut seen: HashSet<(String, Vec<Pred>)> = HashSet::new();
    let mut stack: Vec<(String, Vec<Pred>, bool)> = vec![(root.to_string(), Vec::new(), true)];
    while let Some((path, ctx, is_root)) = stack.pop() {
        if !seen.insert((path.clone(), ctx.clone())) {
            continue;
        }
        let src = reader.load(&path)?;
        out.push((Arc::clone(&src), ctx.clone()));
        let mut inline: Vec<(String, usize, usize)> = MOD_INLINE
            .finditer(&src.masked)
            .iter()
            .map(|m| {
                (
                    m.g(1).to_string(),
                    m.end() - 1,
                    close_bracket(&src.masked, m.end() - 1),
                )
            })
            .collect();
        inline.sort_by_key(|t| t.1);
        let mod_root = is_root || matches!(name(&path), "lib.rs" | "main.rs" | "mod.rs");
        let base = if mod_root {
            parent(&path)
        } else {
            pjoin(&parent(&path), stem(&path))
        };
        for m in MOD_DECL.finditer(&src.masked) {
            let decl = m.g(1);
            let run = &src.text[attr_run_start(&src.masked, m.start())..m.start()];
            let explicit = PATH_ATTR.search(run);
            let nested: Vec<&str> = inline
                .iter()
                .filter(|(_, a, b)| *a < m.start() && m.start() < *b)
                .map(|(n, _, _)| n.as_str())
                .collect();
            let mut here = base.clone();
            for n in &nested {
                here = pjoin(&here, n);
            }
            let cands: Vec<String> = match &explicit {
                Some(e) => vec![pjoin(&parent(&path), e.g(1))],
                None => vec![
                    pjoin(&here, &format!("{decl}.rs")),
                    pjoin(&pjoin(&here, decl), "mod.rs"),
                ],
            };
            let Some(child) = cands.iter().find(|c| reader.exists(c)) else {
                findings.push(format!(
                    "{path}: `mod {decl};` resolves to none of {}, so its sites are ungraded",
                    py_str_list(&cands)
                ));
                continue;
            };
            let mut child_ctx = ctx.clone();
            child_ctx.extend(context_at(&src.sites, m.start()));
            stack.push((child.clone(), child_ctx, false));
        }
    }
    Ok((out, findings))
}

// ─── cargo's feature graph ───────────────────────────────────────────────────

/// What a witness names a package's library by, and the kinds cargo gives one.
const LIB: &str = "lib";
const LIB_KINDS: [&str; 6] = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];

/// One workspace package, as `cargo metadata` gives it.
#[derive(Clone, Debug, Default)]
pub struct Package {
    pub features: BTreeMap<String, Vec<String>>,
    /// The name a dependency is written by (its rename), to its package name.
    pub deps: BTreeMap<String, String>,
    /// Its targets' root files, as cargo names them.
    pub roots: Vec<String>,
    /// Its integration-test targets' root files, by target name, and its library's under `lib`.
    pub tests: BTreeMap<String, String>,
}

/// The packages, by name.
pub type Packages = BTreeMap<String, Package>;

/// `workspace_packages` of a `cargo metadata --no-deps` document.
pub fn workspace_packages(meta: &serde_json::Value) -> Result<Packages, String> {
    let Some(items) = meta.get("packages").and_then(|p| p.as_array()) else {
        return Err("'packages'".to_string());
    };
    let mut out = Packages::new();
    for p in items {
        let name = p.get("name").and_then(|v| v.as_str()).unwrap_or_default();
        let mut package = Package::default();
        if let Some(deps) = p.get("dependencies").and_then(|d| d.as_array()) {
            for d in deps {
                let real = d.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                let written = d
                    .get("rename")
                    .and_then(|v| v.as_str())
                    .filter(|r| !r.is_empty())
                    .unwrap_or(real);
                package.deps.insert(written.to_string(), real.to_string());
            }
        }
        if let Some(targets) = p.get("targets").and_then(|t| t.as_array()) {
            for t in targets {
                if let Some(src) = t.get("src_path").and_then(|v| v.as_str()) {
                    package.roots.push(pathlib(src));
                    let kinds = t.get("kind").and_then(|k| k.as_array());
                    let is = |of: &[&str]| {
                        let mut kinds = kinds.into_iter().flatten().filter_map(|k| k.as_str());
                        kinds.any(|k| of.contains(&k))
                    };
                    if is(&LIB_KINDS) {
                        package.tests.insert(LIB.to_string(), pathlib(src));
                    } else if is(&["test"]) {
                        let target = t.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                        package.tests.insert(target.to_string(), pathlib(src));
                    }
                }
            }
        }
        if let Some(features) = p.get("features").and_then(|f| f.as_object()) {
            for (feature, members) in features {
                let members = members
                    .as_array()
                    .map(|m| {
                        m.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                package.features.insert(feature.clone(), members);
            }
        }
        out.insert(name.to_string(), package);
    }
    Ok(out)
}

/// `reach`: every (package, feature) that enabling `pkg/feat` turns on.
pub fn reach(pkgs: &Packages, pkg: &str, feat: &str) -> HashSet<(String, String)> {
    let mut seen = HashSet::new();
    let mut stack = vec![(pkg.to_string(), feat.to_string())];
    while let Some((p, f)) = stack.pop() {
        let Some(package) = pkgs.get(&p) else {
            continue;
        };
        if !seen.insert((p.clone(), f.clone())) {
            continue;
        }
        for entry in package.features.get(&f).into_iter().flatten() {
            if entry.starts_with("dep:") {
                continue;
            }
            if let Some((dep, sub)) = entry.split_once('/') {
                let target = package.deps.get(dep.trim_end_matches('?'));
                if let Some(target) = target.filter(|t| pkgs.contains_key(t.as_str())) {
                    stack.push((target.clone(), sub.to_string()));
                }
            } else if package.features.contains_key(entry) {
                stack.push((p.clone(), entry.clone()));
            }
        }
    }
    seen
}

/// `own_closure`: the features of `pkg` itself that `feats` turn on.
pub fn own_closure(pkgs: &Packages, pkg: &str, feats: &[String]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for f in feats {
        out.extend(
            reach(pkgs, pkg, f)
                .into_iter()
                .filter(|(p, _)| p == pkg)
                .map(|(_, g)| g),
        );
    }
    out
}

/// `bounded_features`: package -> {feature: the hosts every restricted runtime feature it turns
/// on is served on}.
pub fn bounded_features(
    pkgs: &Packages,
    restricted: &BTreeMap<String, Hosts>,
) -> BTreeMap<String, BTreeMap<String, Hosts>> {
    let mut out: BTreeMap<String, BTreeMap<String, Hosts>> = BTreeMap::new();
    for (name, pkg) in pkgs {
        for f in pkg.features.keys() {
            let hit: Vec<String> = reach(pkgs, name, f)
                .into_iter()
                .filter(|(p, g)| p == RUNTIME && restricted.contains_key(g))
                .map(|(_, g)| g)
                .collect();
            if hit.is_empty() {
                continue;
            }
            let mut bound = Hosts::ALL;
            for g in &hit {
                bound = bound.and(restricted[g]);
            }
            out.entry(name.clone())
                .or_default()
                .insert(f.clone(), bound);
        }
    }
    out
}

// ─── arm 1 / arm 2: who serves what where ───────────────────────────────────

fn link_crate(kind: &str) -> String {
    format!(
        "zenoh_link_{}",
        axis_crate(kind)
            .flatten()
            .unwrap_or_default()
            .replace('-', "_")
    )
}

/// `crate_hosts`: every `mod` a crate's lib.rs declares, and the hosts all of them compile on.
pub fn crate_hosts(crate_lib: &str) -> Result<(Vec<Pred>, Hosts), CfgError> {
    let src = source(crate_lib, "lib.rs")?;
    let mut preds = Vec::new();
    for m in MOD_DECL.finditer(&src.masked) {
        preds.extend(context_at(&src.sites, m.start()));
    }
    let hosts = hosts_of(&preds, &everything)?;
    Ok((preds, hosts))
}

/// `upstream_link_served`: (hosts, how) for one upstream link crate, or (None, why).
pub fn upstream_link_served(
    registry_text: &str,
    crate_lib: &str,
    krate: &str,
) -> Result<(Option<Hosts>, String), CfgError> {
    let reg = source(registry_text, &registry())?;
    let pattern = format!(r"\bpub use {} as \w+\s*;", pyre::escape(krate));
    let Some(found) = Re::new(&pattern, pyre::NONE).search(&reg.masked) else {
        return Ok((None, format!("no `pub use {krate} as ..` in the registry")));
    };
    let mut preds = context_at(&reg.sites, found.start());
    let (mods, _) = crate_hosts(crate_lib)?;
    preds.extend(mods);
    let how = render_all(&preds);
    let hosts = hosts_of(&preds, &everything)?;
    Ok((
        Some(hosts),
        if how.is_empty() {
            "ungated".to_string()
        } else {
            how
        },
    ))
}

/// `wz_served`: the hosts wz compiles `pub mod <module>` on, every feature on.
pub fn wz_served(lib: &str, module: &str) -> Result<(Option<Hosts>, String), CfgError> {
    let src = source(lib, RUNTIME_LIB)?;
    let pattern = format!(r"\bpub mod {}\s*;", pyre::escape(module));
    let Some(decl) = Re::new(&pattern, pyre::NONE).search(&src.masked) else {
        return Ok((None, format!("no `pub mod {module};` in {RUNTIME_LIB}")));
    };
    let preds = context_at(&src.sites, decl.start());
    let hosts = hosts_of(&preds, &everything)?;
    Ok((Some(hosts), render_all(&preds)))
}

/// `matrix_findings`.
pub fn matrix_findings(
    names: &[String],
    upstream: &BTreeMap<String, Hosts>,
    wz: &BTreeMap<String, Hosts>,
    gaps: &[Debt],
) -> Vec<String> {
    let mut out = Vec::new();
    for name in names {
        let (up, mine) = (upstream[name], wz[name]);
        for h in HOSTS {
            let gap = lookup_pair(gaps, name, h);
            if up.has(h) && !mine.has(h) && gap.is_none() {
                out.push(format!(
                    "upstream serves {name} on {h} and wz does not, and no SERVE_GAPS row names \
                     the debt -- build it, or register the gap"
                ));
            } else if mine.has(h) && !up.has(h) {
                out.push(format!(
                    "wz serves {name} on {h}, where upstream's is inert -- wz must compile to \
                     what upstream does there, not to something of its own"
                ));
            } else if let Some((item, _)) = gap.filter(|_| !(up.has(h) && !mine.has(h))) {
                out.push(format!(
                    "SERVE_GAPS names ({name}, {h}) as item {item}, but wz and upstream now \
                     agree there -- the gap is closed: drop the row and close the item"
                ));
            }
        }
    }
    for ((name, _h), _) in gaps {
        if !names.iter().any(|n| n == name) {
            out.push(format!(
                "SERVE_GAPS names {name}, which is not a graded surface"
            ));
        }
    }
    out
}

// ─── arm 3: every cfg site a restricted feature switches ────────────────────

/// `site_findings`: (findings, sites graded) for one package's reached files.
pub fn site_findings(
    files: &Files,
    bounded: &BTreeMap<String, Hosts>,
    rel: &dyn Fn(&str) -> String,
) -> Result<(Vec<String>, usize), CfgError> {
    let mut out = Vec::new();
    let mut graded = 0;
    let mut reported: HashSet<(String, usize, String)> = HashSet::new();
    for (src, ctx) in files {
        for site in &src.sites {
            let names: Vec<String> = features_named(&site.tree)
                .into_iter()
                .filter(|f| bounded.contains_key(f))
                .collect();
            if names.is_empty() {
                continue;
            }
            let mut full = ctx.clone();
            full.extend(context_at(&src.sites, site.span.0));
            full.push(site.tree.clone());
            for f in &names {
                graded += 1;
                let on = hosts_of(&full, &everything)?;
                let off = hosts_of(&full, &|g: &str| g != f.as_str())?;
                let key = (rel(&src.path), site.line, f.clone());
                if reported.contains(&key) {
                    continue;
                }
                let bound = bounded[f];
                let gained = on.minus(off).minus(bound);
                let lost = off.minus(on).minus(bound);
                if !gained.is_empty() {
                    out.push(format!(
                        "{}:{}: `cfg({})` switches ON with `{f}` on {}, where what it turns on is \
                         not served (served {}) -- a build naming the feature there compiles this \
                         site against a module that is not there. Gate it on the host too.",
                        key.0,
                        site.line,
                        render(&site.tree),
                        gained.fmt(),
                        bound.fmt()
                    ));
                    reported.insert(key);
                } else if !lost.is_empty() {
                    out.push(format!(
                        "{}:{}: `cfg({})` switches OFF with `{f}` on {}, where it is not served \
                         (served {}) -- there the feature must be inert, and this fallback \
                         vanishes instead. Negate the feature AND its host together.",
                        key.0,
                        site.line,
                        render(&site.tree),
                        lost.fmt(),
                        bound.fmt()
                    ));
                    reported.insert(key);
                }
            }
        }
    }
    Ok((out, graded))
}

// ─── arm 4: the execution legs ───────────────────────────────────────────────

static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[\s*(?:tokio::)?test\b", pyre::NONE));
static FN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(?:async\s+)?fn\s+([A-Za-z_]\w*)", pyre::NONE));
static IGNORE: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[\s*ignore\b", pyre::NONE));

/// `pattern.match(text, pos)`: a match that starts at `pos`, its assertions reading the text
/// before it.
fn match_at<'t>(re: &Re, text: &'t str, pos: usize) -> Option<Caps<'t>> {
    re.search_in(text, pos, text.len())
        .filter(|m| m.start() == pos)
}

/// `head_of`: the predicates of a file's inner `#![cfg]`.
fn head_of(src: &SourceFile) -> Vec<Pred> {
    src.sites
        .iter()
        .filter(|s| s.inner && s.span.1 == src.masked.len())
        .map(|s| s.tree.clone())
        .collect()
}

/// `gate_features`: the features the gates `trees` need, when they can be read, and how they are
/// gated. An `any` over features has no single answer; a `not` asks for nothing to be enabled, and
/// the leg's selection of the test answers whether the build leaves it true.
fn gate_features(trees: &[Pred]) -> (Option<BTreeSet<String>>, String) {
    fn conj(tree: &Pred, feats: &mut BTreeSet<String>) -> bool {
        match tree {
            Pred::Op("all", args) => args.iter().all(|a| conj(a, feats)),
            Pred::Op("any", _) => features_named(tree).is_empty(),
            Pred::Kv(key, value) if key == "feature" => {
                feats.insert(value.clone());
                true
            }
            _ => true,
        }
    }
    let mut feats = BTreeSet::new();
    for t in trees {
        if !conj(t, &mut feats) {
            return (None, render(t));
        }
    }
    let how: Vec<String> = trees.iter().map(render).collect();
    let how = how.join(" & ");
    (
        Some(feats),
        if how.is_empty() {
            "ungated".to_string()
        } else {
            how
        },
    )
}

/// `head_features`: the features a test target's inner `#![cfg]` needs, when it can be read,
/// and how it is gated.
pub fn head_features(src: &SourceFile) -> (Option<BTreeSet<String>>, String) {
    gate_features(&head_of(src))
}

/// `DeclaredTest`.
struct DeclaredTest {
    name: String,
    /// The inline modules of its file it lies in, outermost first.
    modules: Vec<String>,
    /// Every gate over it: its file's, its modules' and its own.
    gates: Vec<Pred>,
}

/// `declared_tests`: the tests `src` declares, reached under `ctx`: the plain ones, or the
/// `#[ignore]` ones.
fn declared_tests(src: &SourceFile, ctx: &[Pred], ignored: bool) -> Vec<DeclaredTest> {
    let mut inline: Vec<(usize, usize, String)> = MOD_INLINE
        .finditer(&src.masked)
        .iter()
        .map(|m| {
            let open = m.end() - 1;
            (open, close_bracket(&src.masked, open), m.g(1).to_string())
        })
        .collect();
    inline.sort();
    let mut out = Vec::new();
    for m in TEST_ATTR.finditer(&src.masked) {
        let run_end = skip_attrs(&src.masked, m.start());
        let run = &src.masked[attr_run_start(&src.masked, m.start())..run_end];
        if IGNORE.search(run).is_some() != ignored {
            continue;
        }
        let Some(func) = match_at(&FN, &src.masked, run_end) else {
            continue;
        };
        let around = inline
            .iter()
            .filter(|(a, b, _)| *a < m.start() && m.start() < *b);
        let mut gates = ctx.to_vec();
        gates.extend(context_at(&src.sites, run_end));
        out.push(DeclaredTest {
            name: func.g(1).to_string(),
            modules: around.map(|(_, _, name)| name.clone()).collect(),
            gates,
        });
    }
    out
}

/// `selected`: the names of `tests` that a build of `enabled` compiles on `host`.
fn selected(
    tests: Vec<DeclaredTest>,
    host: &str,
    enabled: &BTreeSet<String>,
) -> Result<Vec<String>, CfgError> {
    let mut out = Vec::new();
    for t in tests {
        if hosts_of(&t.gates, &|f: &str| enabled.contains(f))?.has(host) {
            out.push(t.name);
        }
    }
    Ok(out)
}

/// `runnable_tests`: the tests a target selects on `host` under `enabled` (the opt-in
/// `#[ignore]` ones when `ignored`).
pub fn runnable_tests(
    files: &Files,
    host: &str,
    enabled: &BTreeSet<String>,
    ignored: bool,
) -> Result<Vec<String>, CfgError> {
    let mut out = Vec::new();
    for (src, ctx) in files {
        out.extend(selected(declared_tests(src, ctx, ignored), host, enabled)?);
    }
    Ok(out)
}

/// `Witness`: an EVIDENCE name, read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Witness<'a> {
    pub package: &'a str,
    /// The integration-test target, or [`LIB`] for the package's library.
    pub target: &'a str,
    /// The test's path in the target; empty for a wz-runtime-tokio target, run whole.
    pub test: &'a str,
    /// The name a leg holds the target by.
    pub key: &'a str,
}

impl Witness<'_> {
    fn shown(&self) -> String {
        if self.package == RUNTIME {
            format!("tests/{}.rs", self.target)
        } else {
            format!("{}/{}", self.key, self.test)
        }
    }

    /// What names the target to cargo.
    fn flags(&self) -> Vec<String> {
        if self.target == LIB {
            vec!["--lib".to_string()]
        } else {
            vec!["--test".to_string(), self.target.to_string()]
        }
    }
}

/// `witness_of`.
pub fn witness_of(name: &str) -> Witness<'_> {
    let Some((package, rest)) = name.split_once('/') else {
        return Witness {
            package: RUNTIME,
            target: name,
            test: "",
            key: name,
        };
    };
    let (target, test) = rest.split_once('/').unwrap_or((rest, ""));
    Witness {
        package,
        target,
        test,
        key: &name[..package.len() + 1 + target.len()],
    }
}

/// `named_test`: the test `w` names, once for each context its file is reached under; empty when
/// there is none. A test's path is the modules of its file, then the inline ones around it.
fn named_test(files: &Files, w: &Witness) -> Vec<DeclaredTest> {
    let root = files.first().map_or("", |(src, _)| src.path.as_str());
    let base = parent(root);
    let mut modules: Vec<&str> = w.test.split("::").collect();
    let name = modules.pop().unwrap_or_default();
    let mut out = Vec::new();
    for n in 0..=modules.len() {
        let (of_file, inline) = modules.split_at(n);
        let held = if of_file.is_empty() {
            vec![root.to_string()]
        } else {
            let at = pjoin(&base, &of_file.join("/"));
            vec![format!("{at}.rs"), format!("{at}/mod.rs")]
        };
        for (src, ctx) in files.iter().filter(|(src, _)| held.contains(&src.path)) {
            let declared = declared_tests(src, ctx, false).into_iter();
            out.extend(declared.filter(|t| t.name == name && t.modules == inline));
        }
    }
    out
}

/// `witness_features`: the features the build of `w` needs, its target's and those of the test it
/// names.
fn witness_features(files: &Files, w: &Witness) -> (Option<BTreeSet<String>>, String) {
    let mut gates = head_of(&files[0].0);
    if w.package != RUNTIME {
        let named = named_test(files, w).into_iter().next();
        gates.extend(named.into_iter().flat_map(|t| t.gates));
    }
    gate_features(&gates)
}

/// `witness_tests`: the tests of `w` that a plain run selects on `host`, the one it names or the
/// target's.
fn witness_tests(
    files: &Files,
    w: &Witness,
    host: &str,
    enabled: &BTreeSet<String>,
) -> Result<Vec<String>, CfgError> {
    if w.package == RUNTIME {
        return runnable_tests(files, host, enabled, false);
    }
    selected(named_test(files, w), host, enabled)
}

/// `evidence_on`: what runs each kind on `host`, its EVIDENCE and then what that host alone can
/// run.
fn evidence_on<'a>(
    host: &str,
    evidence: &[(&'a str, &'a [&'a str])],
    of_host: &[HostTests<'a>],
) -> BTreeMap<&'a str, Vec<&'a str>> {
    let mut out: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (kind, names) in evidence {
        out.entry(*kind).or_default().extend(names.iter());
    }
    for ((kind, _), names) in of_host.iter().filter(|((_, h), _)| *h == host) {
        out.entry(*kind).or_default().extend(names.iter());
    }
    out
}

/// `host_evidence_findings`: a row for a host the kind is not served on names a test no leg would
/// run.
fn host_evidence_findings(served: &BTreeMap<String, Hosts>, of_host: &[HostTests]) -> Vec<String> {
    let mut rows: Vec<KindHost> = of_host.iter().map(|(at, _)| *at).collect();
    rows.sort_unstable();
    rows.into_iter()
        .filter(|(kind, host)| !served.get(*kind).is_some_and(|h| h.has(host)))
        .map(|(kind, host)| {
            format!("HOST_EVIDENCE names ({kind}, {host}), and wz does not serve {kind} there")
        })
        .collect()
}

/// The leg of one host: the targets it runs, each by its [`Witness::key`], the features each
/// package's one build enables, what it defers, the targets run with `--ignored`, and the tests a
/// target runs by name (a target that is not there runs whole).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Leg {
    pub host: String,
    pub targets: Vec<String>,
    pub features: BTreeMap<String, BTreeSet<String>>,
    pub deferred: Vec<String>,
    pub ignored: BTreeSet<String>,
    pub tests: BTreeMap<String, Vec<String>>,
}

/// What `leg_findings` asks for a target's files: none when there is no such target.
pub type TargetFiles<'f> = dyn FnMut(&str) -> Result<Option<Files>, CfgError> + 'f;

/// `leg_findings`.
pub fn leg_findings(
    host: &str,
    served: &BTreeMap<String, Hosts>,
    target_files: &mut TargetFiles,
    closure: &dyn Fn(&str, &BTreeSet<String>) -> BTreeSet<String>,
    evidence: &[(&str, &[&str])],
    exec_gaps: &[Debt],
    planes: &[Plane],
) -> Result<(Leg, Vec<String>), CfgError> {
    let mut out = Vec::new();
    let mut targets: Vec<String> = Vec::new();
    let mut wanted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut deferred = Vec::new();
    let mut rows: Vec<(&str, Witness)> = Vec::new();
    for (kind, hosts) in served {
        if !hosts.has(host) {
            if lookup_pair(exec_gaps, kind, host).is_some() {
                out.push(format!(
                    "EXEC_GAPS names ({kind}, {host}), but wz does not serve {kind} there at all \
                     -- that is a SERVE question, not an execution one"
                ));
            }
            continue;
        }
        let names = evidence
            .iter()
            .find(|(k, _)| k == kind)
            .map(|(_, names)| *names)
            .unwrap_or_default();
        if names.is_empty() {
            out.push(format!(
                "wz serves {kind} on {host} and EVIDENCE names no target that runs it"
            ));
            continue;
        }
        rows.extend(names.iter().map(|name| (kind.as_str(), witness_of(name))));
    }
    let unreadable = |how: &str, shown: &str| {
        format!(
            "{shown} is gated `{how}`, which names no single feature set -- the leg \
             cannot say what to enable for it"
        )
    };
    let mut heads: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (kind, w) in &rows {
        let Some(files) = target_files(w.key)? else {
            out.push(format!(
                "EVIDENCE names `{}` for {kind}, and there is no {}",
                w.key,
                w.shown()
            ));
            continue;
        };
        match witness_features(&files, w) {
            (Some(feats), _) => heads.entry(w.key).or_default().extend(feats),
            (None, how) => out.push(unreadable(&how, &w.shown())),
        }
    }
    let mut plane_rows: Vec<(String, String)> = Vec::new();
    let mut plane_heads: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut sorted_planes: Vec<&Plane> = planes.iter().collect();
    sorted_planes.sort_by_key(|p| p.0);
    for (plane, plane_hosts, names) in sorted_planes {
        if !plane_hosts.has(host) {
            continue;
        }
        for name in names.iter() {
            plane_rows.push((plane.to_string(), name.to_string()));
            let Some(files) = target_files(name)? else {
                out.push(format!(
                    "PLANES names `{name}` for {plane}, and there is no tests/{name}.rs"
                ));
                continue;
            };
            match head_features(&files[0].0) {
                (Some(feats), _) => {
                    plane_heads.insert(name.to_string(), feats);
                }
                (None, how) => out.push(unreadable(&how, &format!("tests/{name}.rs"))),
            }
        }
    }
    for (_, w) in &rows {
        if let Some(feats) = heads.get(w.key) {
            let of = wanted.entry(w.package.to_string()).or_default();
            of.extend(feats.iter().cloned());
        }
    }
    for feats in plane_heads.values() {
        let of = wanted.entry(RUNTIME.to_string()).or_default();
        of.extend(feats.iter().cloned());
    }
    let enabled: BTreeMap<&str, BTreeSet<String>> = wanted
        .iter()
        .map(|(package, feats)| (package.as_str(), closure(package, feats)))
        .collect();
    let mut named: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (kind, w) in &rows {
        if !heads.contains_key(w.key) {
            continue;
        }
        let files = target_files(w.key)?.unwrap_or_default();
        let tests = witness_tests(&files, w, host, &enabled[w.package])?;
        if let Some((item, why)) = lookup_pair(exec_gaps, kind, host) {
            if !tests.is_empty() {
                out.push(format!(
                    "EXEC_GAPS names ({kind}, {host}) as item {item}, but {} now \
                     selects {} test(s) there -- put it in the leg and close the item",
                    w.shown(),
                    tests.len()
                ));
            } else {
                deferred.push(format!("{kind} ({}): item {item} -- {why}", w.key));
            }
            continue;
        }
        if tests.is_empty() {
            out.push(format!(
                "{} is {kind}'s evidence on {host} and selects NO runnable test there \
                 under the leg's features -- the leg would pass it on an empty selection",
                w.shown()
            ));
            continue;
        }
        if !targets.iter().any(|t| t == w.key) {
            targets.push(w.key.to_string());
        }
        if !w.test.is_empty() {
            let of = named.entry(w.key.to_string()).or_default();
            if !of.iter().any(|t| t == w.test) {
                of.push(w.test.to_string());
            }
        }
    }
    let mut ignored_targets = BTreeSet::new();
    for (plane, name) in &plane_rows {
        if !plane_heads.contains_key(name) {
            continue;
        }
        let files = target_files(name)?.unwrap_or_default();
        let tests = runnable_tests(&files, host, &enabled[RUNTIME], true)?;
        if tests.is_empty() {
            out.push(format!(
                "tests/{name}.rs is {plane}'s evidence on {host} and selects NO opt-in \
                 (`#[ignore]`) test there under the leg's features -- the leg would pass it on \
                 an empty selection"
            ));
            continue;
        }
        if targets.contains(name) {
            out.push(format!(
                "`{name}` is both a link's evidence and {plane}'s; a target runs one way"
            ));
            continue;
        }
        targets.push(name.clone());
        ignored_targets.insert(name.clone());
    }
    for ((kind, _h), _) in exec_gaps {
        if !served.contains_key(*kind) {
            out.push(format!(
                "EXEC_GAPS names {kind}, which `LinkKind` does not have"
            ));
        }
    }
    let leg = Leg {
        host: host.to_string(),
        targets,
        features: wanted,
        deferred,
        ignored: ignored_targets,
        tests: named,
    };
    Ok((leg, out))
}

fn leg_cargo(leg: &Leg, package: &str, extra: &[&str]) -> Vec<String> {
    let mut cmd: Vec<String> = vec!["cargo".to_string(), "test".to_string()];
    cmd.extend(extra.iter().map(|s| s.to_string()));
    cmd.push("-p".to_string());
    cmd.push(package.to_string());
    if let Some(features) = leg.features.get(package).filter(|f| !f.is_empty()) {
        cmd.push("--features".to_string());
        cmd.push(features.iter().cloned().collect::<Vec<_>>().join(","));
    }
    cmd
}

/// `leg_build_commands`: build every target of the leg once, one command a package.
pub fn leg_build_commands(leg: &Leg) -> Vec<Vec<String>> {
    let mut held: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for t in &leg.targets {
        let w = witness_of(t);
        let of = held
            .entry(w.package)
            .or_insert_with(|| leg_cargo(leg, w.package, &["--no-run"]));
        of.extend(w.flags());
    }
    held.into_values().collect()
}

/// `leg_target_command`: run one target, with the features the build used.
pub fn leg_target_command(leg: &Leg, target: &str) -> Vec<String> {
    let w = witness_of(target);
    let mut cmd = leg_cargo(leg, w.package, &[]);
    cmd.extend(w.flags());
    cmd.extend(["--".to_string(), "--nocapture".to_string()]);
    if leg.ignored.contains(target) {
        cmd.push("--ignored".to_string());
    }
    if let Some(tests) = leg.tests.get(target) {
        cmd.push("--exact".to_string());
        cmd.extend(tests.iter().cloned());
    }
    cmd
}

// ─── arm 5: the router interop a host owes ──────────────────────────────────

static OVER: LazyLock<Re> = LazyLock::new(|| Re::new(r"_over_(\w+)_on_this_host$", pyre::NONE));
static LINKS_ASSIGN: LazyLock<Re> = LazyLock::new(|| Re::new(r#"^\s*links="([^"]*)""#, pyre::M));
static STEP: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?m)^      - name: ", pyre::NONE));
static CONTINUES: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?m)^\s*continue-on-error:\s*true\b", pyre::NONE));

/// `scheme_of`: the link a host-interop test's name says it dials, or none for the TCP one.
pub fn scheme_of(test: &str) -> Option<String> {
    OVER.search(test).map(|m| m.g(1).replace('_', "-"))
}

fn link_tokens(workflow: &str) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    for m in LINKS_ASSIGN.finditer(workflow) {
        tokens.extend(py::split_ws(m.g(1)).into_iter().map(str::to_string));
    }
    tokens
}

/// `workflow_runs`: whether the interop job runs `test`.
pub fn workflow_runs(test: &str, workflow: &str) -> bool {
    match scheme_of(test) {
        None => workflow.contains(test),
        Some(scheme) => link_tokens(workflow).contains(&scheme),
    }
}

/// `workflow_runs_data`: whether the interop job runs the data test `test`.
pub fn workflow_runs_data(test: &str, workflow: &str) -> bool {
    let Some(scheme) = scheme_of(test) else {
        return false;
    };
    if !workflow.contains(DATA_STEM) {
        return false;
    }
    let mut tokens = link_tokens(workflow);
    tokens.insert("tcp".to_string());
    tokens.contains(&scheme)
}

/// `re.split` of a pattern with no group.
fn split<'t>(re: &Re, text: &'t str) -> Vec<&'t str> {
    let mut out = Vec::new();
    let mut last = 0;
    for m in re.finditer(text) {
        out.push(&text[last..m.start()]);
        last = m.end();
    }
    out.push(&text[last..]);
    out
}

/// `gate_step_findings`: whether the promoted tests (`promoted` of them) are run by a step that
/// can fail the job.
pub fn gate_step_findings(workflow: &str, promoted: usize) -> Vec<String> {
    if promoted == 0 {
        return Vec::new();
    }
    let code: Vec<&str> = py::splitlines(workflow)
        .into_iter()
        .filter(|l| !py::lstrip(l).starts_with('#'))
        .collect();
    let code = code.join("\n");
    let blocks = split(&STEP, &code);
    let asking: Vec<&str> = blocks
        .iter()
        .skip(1)
        .copied()
        .filter(|b| b.contains("--promoted"))
        .collect();
    if asking.is_empty() {
        return vec![format!(
            "INTEROP_PROMOTED names {promoted} test(s) and no step of {PLATFORM_WORKFLOW} asks \
             `--promoted` for the list -- nothing gates them"
        )];
    }
    let mut out = Vec::new();
    for block in asking {
        if CONTINUES.search(block).is_some() {
            out.push(format!(
                "the step of {PLATFORM_WORKFLOW} that runs the promoted tests is \
                 `continue-on-error`, so a red there cannot fail the job: that is an \
                 observation, not a gate"
            ));
        }
        if !block.contains("cargo test") || !block.contains("--ignored") {
            out.push(format!(
                "the promoted-tests step of {PLATFORM_WORKFLOW} does not run `cargo test ... \
                 --ignored`, which is how an opt-in test runs"
            ));
        }
    }
    out
}

static FEATURES_SECTION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\[features\]\s*$(.*?)(?=^\[)", pyre::MS));
static DEFAULT_LIST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^default\s*=\s*\[(.*?)\]", pyre::MS));
static QUOTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));

/// `router_default_kinds` of the pin's `zenoh/Cargo.toml` (none when it is not there): the wz
/// link kinds the default `zenohd` serves, or none when the manifest says nothing readable.
pub fn router_default_kinds(manifest: Option<&str>) -> Option<BTreeSet<String>> {
    let text = manifest?;
    let section = FEATURES_SECTION.search(text)?;
    let default = DEFAULT_LIST.search(section.g(1))?;
    let served: BTreeSet<String> = QUOTED
        .findall(default.g(1))
        .into_iter()
        .map(|t| t.replace('-', "_"))
        .collect();
    Some(
        AXIS_KINDS
            .iter()
            .filter(|(_, _, krate)| {
                krate.is_some_and(|krate| {
                    served.contains(&format!("transport_{}", krate.replace('-', "_")))
                })
            })
            .map(|(kind, _, _)| kind.to_string())
            .collect(),
    )
}

/// `promotion_findings` of one promotion table, `label` naming it.
pub fn promotion_findings(
    label: &str,
    table: &Table,
    promoted: &[Promotion],
    served: &BTreeMap<String, Hosts>,
) -> Vec<String> {
    let mut out = Vec::new();
    for ((kind, host), (a, b)) in promoted {
        let in_table = table.iter().any(|(k, _)| k == kind);
        if !in_table || !served.get(*kind).is_some_and(|h| h.has(host)) {
            out.push(format!(
                "{label} names ({kind}, {host}), which has no interop test there"
            ));
        }
        if a == b || *a <= 0 || *b <= 0 {
            out.push(format!(
                "{label} ({kind}, {host}) needs two DISTINCT hosted run ids, got ({a}, {b})"
            ));
        } else if a > b {
            out.push(format!(
                "{label} ({kind}, {host}) lists its runs newest first; oldest first"
            ));
        }
    }
    out
}

/// The interop tables `interop_findings` grades.
pub struct Interop<'a> {
    pub interop: &'a Table<'a>,
    pub gaps: &'a [Omission<'a>],
    pub promoted: &'a [Promotion<'a>],
    pub data: &'a Table<'a>,
    pub data_promoted: &'a [Promotion<'a>],
}

/// The tables of the tree.
pub const TABLES: Interop<'static> = Interop {
    interop: &INTEROP,
    gaps: &INTEROP_GAPS,
    promoted: &INTEROP_PROMOTED,
    data: &INTEROP_DATA,
    data_promoted: &INTEROP_DATA_PROMOTED,
};

/// `interop_findings`.
pub fn interop_findings(
    served: &BTreeMap<String, Hosts>,
    tests_on_host: &BTreeMap<String, BTreeSet<String>>,
    all_tests: &BTreeSet<String>,
    workflow: &str,
    router_default: Option<&BTreeSet<String>>,
    tables: &Interop,
) -> Vec<String> {
    let empty = BTreeSet::new();
    let mut out = Vec::new();
    for (kind, kind_hosts) in served {
        for host in LEG_HOSTS {
            if !kind_hosts.has(host) {
                continue;
            }
            let on_host = tests_on_host.get(host).unwrap_or(&empty);
            let test = lookup(tables.interop, kind.as_str());
            let gap = lookup_pair(tables.gaps, kind, host);
            if let (Some(_), None) = (test, gap) {
                match lookup(tables.data, kind.as_str()) {
                    None => out.push(format!(
                        "INTEROP dials a stock router over {kind} and INTEROP_DATA has no row for \
                         it: a link that connects also owes a publication carried across it"
                    )),
                    Some(dtest) => {
                        if !on_host.contains(*dtest) {
                            out.push(format!(
                                "INTEROP_DATA names `{dtest}` for {kind}, and the host-interop \
                                 crate has no opt-in test of that name that compiles on {host}"
                            ));
                        }
                        if !workflow_runs_data(dtest, workflow) {
                            out.push(format!(
                                "`{dtest}` is {kind}'s data test and the `interop` job of \
                                 {PLATFORM_WORKFLOW} never runs it -- a test nothing runs \
                                 reports nothing"
                            ));
                        }
                    }
                }
            }
            match (test, gap) {
                (Some(test), Some(_)) => out.push(format!(
                    "INTEROP_GAPS names ({kind}, {host}), but INTEROP now dials it with `{test}` \
                     -- the gap is closed: drop the row"
                )),
                (Some(test), None) => {
                    if !on_host.contains(*test) {
                        out.push(format!(
                            "INTEROP names `{test}` for {kind}, and the host-interop crate has no \
                             opt-in test of that name that compiles on {host}"
                        ));
                    }
                    if !workflow_runs(test, workflow) {
                        out.push(format!(
                            "`{test}` is {kind}'s interop test and the `interop` job of \
                             {PLATFORM_WORKFLOW} never runs it -- a test nothing runs reports \
                             nothing"
                        ));
                    }
                    if router_default.is_some_and(|d| !d.contains(kind)) {
                        out.push(format!(
                            "INTEROP dials a stock router over {kind}, and the pin's default \
                             `zenohd` does not serve it -- the test cannot pass"
                        ));
                    }
                }
                (None, Some((reason, _why))) => {
                    if *reason != ROUTER_OMITS {
                        out.push(format!(
                            "INTEROP_GAPS gives ({kind}, {host}) the reason `{reason}`, which is \
                             none this gate knows"
                        ));
                    } else if router_default.is_some_and(|d| d.contains(kind)) {
                        out.push(format!(
                            "INTEROP_GAPS says the default `zenohd` omits {kind}, and the pin's \
                             default feature list carries it -- build the row"
                        ));
                    }
                }
                (None, None) => out.push(format!(
                    "wz serves {kind} on {host} and nothing dials a stock router over it: add an \
                     INTEROP row, or an INTEROP_GAPS row that says why not"
                )),
            }
        }
    }
    for ((kind, host), _) in tables.gaps {
        if !served.get(*kind).is_some_and(|h| h.has(host)) {
            out.push(format!(
                "INTEROP_GAPS names ({kind}, {host}), which wz does not serve"
            ));
        }
    }
    for (kind, test) in tables.interop {
        if !served.contains_key(*kind) {
            out.push(format!(
                "INTEROP names {kind}, which is not a link wz serves"
            ));
        } else if !all_tests.contains(*test) {
            out.push(format!(
                "INTEROP names `{test}` for {kind}, and no host-interop test has that name"
            ));
        }
    }
    for (kind, test) in tables.data {
        if lookup(tables.interop, kind).is_none() {
            out.push(format!(
                "INTEROP_DATA names {kind}, which INTEROP does not dial -- a data row needs its \
                 handshake row"
            ));
        } else if !all_tests.contains(*test) {
            out.push(format!(
                "INTEROP_DATA names `{test}` for {kind}, and no host-interop test has that name"
            ));
        }
    }
    let named: BTreeSet<&str> = tables
        .interop
        .iter()
        .chain(tables.data.iter())
        .map(|(_, t)| *t)
        .collect();
    for test in all_tests {
        if !named.contains(test.as_str()) {
            out.push(format!(
                "the host-interop crate has the opt-in test `{test}` and INTEROP names it for no \
                 link -- the tables are the index of what a host owes, so add the row or drop the \
                 test"
            ));
        }
    }
    out.extend(promotion_findings(
        "INTEROP_PROMOTED",
        tables.interop,
        tables.promoted,
        served,
    ));
    out.extend(promotion_findings(
        "INTEROP_DATA_PROMOTED",
        tables.data,
        tables.data_promoted,
        served,
    ));
    let mut seen = HashSet::new();
    out.retain(|f| seen.insert(f.clone()));
    out
}

/// The opt-in tests of the host-interop crate: those that compile on each leg host, every one
/// on any host, the test target each lives in, and what could not be read.
pub struct HostInterop {
    pub on_host: BTreeMap<String, BTreeSet<String>>,
    pub every: BTreeSet<String>,
    pub target_of: BTreeMap<String, String>,
    pub findings: Vec<String>,
}

/// `host_interop_tests`.
pub fn host_interop_tests(reader: &mut Reader) -> Result<HostInterop, CfgError> {
    let mut found = HostInterop {
        on_host: LEG_HOSTS
            .iter()
            .map(|h| (h.to_string(), BTreeSet::new()))
            .collect(),
        every: BTreeSet::new(),
        target_of: BTreeMap::new(),
        findings: Vec::new(),
    };
    let prefix = format!("{HOST_INTEROP_TESTS}/");
    let listed = reader.corpus.under(HOST_INTEROP_TESTS);
    if listed.is_empty() {
        found.findings.push(format!(
            "there is no {HOST_INTEROP_TESTS}: the router interop a host owes has no crate"
        ));
        return Ok(found);
    }
    let mut paths: Vec<String> = listed
        .into_iter()
        .filter(|p| {
            p.strip_prefix(&prefix)
                .is_some_and(|rest| !rest.contains('/') && rest.ends_with(".rs"))
        })
        .collect();
    paths.sort();
    for rel in paths {
        let path = format!("{}/{rel}", reader.root());
        let (files, missing) = match walk(&path, reader) {
            Ok(walked) => walked,
            Err(e) => {
                found.findings.push(format!("{}: {e}", reader.rel(&path)));
                continue;
            }
        };
        let fresh: Vec<String> = missing
            .into_iter()
            .filter(|m| !found.findings.contains(m))
            .collect();
        found.findings.extend(fresh);
        for host in HOSTS {
            for test in runnable_tests(&files, host, &BTreeSet::new(), true)? {
                found.every.insert(test.clone());
                found
                    .target_of
                    .insert(test.clone(), stem(&path).to_string());
                if let Some(set) = found.on_host.get_mut(host) {
                    set.insert(test);
                }
            }
        }
    }
    Ok(found)
}

/// `interop_summary`: where each host stands on the router interop it owes.
pub fn interop_summary(
    served: &BTreeMap<String, Hosts>,
    tables: &Interop,
    data: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    for host in LEG_HOSTS {
        let owed: Vec<&String> = served
            .iter()
            .filter(|(k, h)| h.has(host) && lookup(tables.interop, k.as_str()).is_some())
            .map(|(k, _)| k)
            .collect();
        let gated: Vec<&String> = owed
            .iter()
            .copied()
            .filter(|k| lookup_pair(tables.promoted, k, host).is_some())
            .collect();
        let observed: Vec<&str> = owed
            .iter()
            .filter(|k| lookup_pair(tables.promoted, k, host).is_none())
            .map(|k| k.as_str())
            .collect();
        let mut omitted: Vec<&str> = tables
            .gaps
            .iter()
            .filter(|((_, h), _)| *h == host)
            .map(|((k, _), _)| *k)
            .collect();
        omitted.sort();
        let mut line = format!("interop {host}: {} owed, {} gated", owed.len(), gated.len());
        if observed.is_empty() {
            line.push_str(", none observed only");
        } else {
            line.push_str(&format!(
                ", {} observed ({})",
                observed.len(),
                observed.join(", ")
            ));
        }
        if !omitted.is_empty() {
            line.push_str(&format!("; router omits {}", omitted.join(", ")));
        }
        if data {
            let owed_data: Vec<&String> = owed
                .iter()
                .copied()
                .filter(|k| lookup(tables.data, k.as_str()).is_some())
                .collect();
            let gated_data = owed_data
                .iter()
                .filter(|k| lookup_pair(tables.data_promoted, k, host).is_some())
                .count();
            line.push_str(&format!(
                "; data plane: {} owed, {gated_data} gated",
                owed_data.len()
            ));
            if gated_data < owed_data.len() {
                line.push_str(&format!(", {} observed", owed_data.len() - gated_data));
            }
        }
        out.push(line);
    }
    out
}

/// `promoted_tests`: the (target, test) pairs the interop job gates on `host`, the handshake
/// rows in kind order, then the data rows.
pub fn promoted_tests(
    host: &str,
    tables: &Interop,
    target_of: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for (table, earned) in [
        (tables.interop, tables.promoted),
        (tables.data, tables.data_promoted),
    ] {
        let mut kinds: Vec<&(&str, &str)> = table.iter().collect();
        kinds.sort_by_key(|(k, _)| *k);
        for (kind, test) in kinds {
            if lookup_pair(earned, kind, host).is_some() {
                if let Some(target) = target_of.get(*test) {
                    rows.push((target.clone(), test.to_string()));
                }
            }
        }
    }
    rows
}

// ─── the real tree ───────────────────────────────────────────────────────────

static ENUM: LazyLock<Re> = LazyLock::new(|| Re::new(r"pub enum LinkKind \{(.*?)\n\}", pyre::S));
static DOC_LINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*(///|//|#\[).*$", pyre::M));
static VARIANT: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*([A-Z][A-Za-z0-9]*)\s*,", pyre::M));

/// `upstream_link_axis_gate.wz_kinds`: the variants of `pub enum LinkKind`, in order.
pub fn wz_kinds(text: &str) -> Vec<String> {
    let Some(m) = ENUM.search(text) else {
        return Vec::new();
    };
    let body = DOC_LINE.sub_str(m.g(1), "");
    VARIANT.findall(&body)
}

/// `upstream_link_axis_gate.population_findings` over [`AXIS_KINDS`].
pub fn population_findings(kinds: &[String]) -> Vec<String> {
    if kinds.is_empty() {
        return vec![format!(
            "no `pub enum LinkKind` variant was read in {WZ_LINK}, so the gate's population is \
             ZERO -- that is a failed reading, not a clean grade"
        )];
    }
    let mut findings = Vec::new();
    let unmapped: Vec<&String> = kinds.iter().filter(|k| axis_crate(k).is_none()).collect();
    if !unmapped.is_empty() {
        findings.push(format!(
            "`LinkKind` has {}, which `KINDS` does not map -- say which upstream link (and, where \
             it answers with a `match`, which arm) each one stands for, or it is graded against \
             nothing",
            py_str_list(&unmapped)
        ));
    }
    let stale: Vec<&str> = AXIS_KINDS
        .iter()
        .map(|(k, _, _)| *k)
        .filter(|k| !kinds.iter().any(|x| x == k))
        .collect();
    if !stale.is_empty() {
        findings.push(format!(
            "`KINDS` maps {}, which `LinkKind` does not have",
            py_str_list(&stale)
        ));
    }
    findings
}

/// What `read_tree` reads of the tree.
pub struct Tree {
    pub kinds: Vec<String>,
    /// surface -> the wz-runtime-tokio feature that names it, in the script's order.
    pub feature_of: Vec<(String, String)>,
    pub served: BTreeMap<String, Hosts>,
    pub pkgs: Packages,
    pub findings: Vec<String>,
}

impl Tree {
    pub fn names(&self) -> Vec<String> {
        let mut names = self.kinds.clone();
        names.extend(RUNTIME_FEATURES.iter().map(|(n, _, _, _)| n.to_string()));
        names
    }
}

/// The text of a tracked file, or the `OSError` text `read_text` would raise.
fn read_tracked<'c>(corpus: &'c Corpus, root: &str, rel: &str) -> Result<&'c str, String> {
    match corpus.text(rel) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(format!(
            "[Errno 2] No such file or directory: {}",
            py_str(&format!("{root}/{rel}"))
        )),
        Err(e) => Err(e.to_string()),
    }
}

/// `read_tree`: the link population, the packages and what wz serves where.
pub fn read_tree(corpus: &Corpus, root: &str) -> Result<Tree, String> {
    let mut findings = Vec::new();
    let link_text = read_tracked(corpus, root, WZ_LINK)?;
    let kinds = wz_kinds(link_text);
    findings.extend(population_findings(&kinds));
    let unmapped: Vec<&String> = kinds
        .iter()
        .filter(|k| !is_runtime_link(k) && !is_own_kind(k))
        .collect();
    if !unmapped.is_empty() {
        findings.push(format!(
            "`LinkKind` has {}, which RUNTIME_LINKS does not map",
            py_str_list(&unmapped)
        ));
    }
    let stale: Vec<&str> = RUNTIME_LINKS
        .iter()
        .map(|(k, _, _)| *k)
        .filter(|k| !kinds.iter().any(|x| x == k))
        .collect();
    if !stale.is_empty() {
        findings.push(format!(
            "RUNTIME_LINKS maps {}, which `LinkKind` does not have",
            py_str_list(&stale)
        ));
    }
    let graded: Vec<&str> = RUNTIME_LINKS
        .iter()
        .map(|(k, _, _)| *k)
        .filter(|k| is_own_kind(k))
        .collect();
    if !graded.is_empty() {
        findings.push(format!(
            "RUNTIME_LINKS maps {}, which no upstream link stands for, so no pin's hosts grade it",
            py_str_list(&graded)
        ));
    }
    let kinds: Vec<String> = kinds.into_iter().filter(|k| !is_own_kind(k)).collect();
    let run = corpus
        .cargo_metadata("", &["--no-deps", "--format-version", "1"])
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        let stderr = py::strip(&run.stderr);
        let why = if stderr.is_empty() {
            run.code
                .map_or_else(|| "None".to_string(), |c| c.to_string())
        } else {
            stderr.to_string()
        };
        return Err(format!("`cargo metadata` failed: {why}"));
    }
    let pkgs = workspace_packages(run.json()?)?;
    let Some(runtime) = pkgs.get(RUNTIME) else {
        return Err(format!("`{RUNTIME}` is not a workspace member"));
    };
    let lib = read_tracked(corpus, root, RUNTIME_LIB)?;
    let mut feature_of: Vec<(String, String)> = Vec::new();
    let mut modules: BTreeMap<String, String> = BTreeMap::new();
    for kind in &kinds {
        if let Some((_, feat, module)) = RUNTIME_LINKS.iter().find(|(k, _, _)| k == kind) {
            feature_of.retain(|(n, _)| n != kind);
            feature_of.push((kind.clone(), feat.to_string()));
            modules.insert(kind.clone(), module.to_string());
        }
    }
    for (name, feat, module, _) in RUNTIME_FEATURES {
        feature_of.retain(|(n, _)| n != name);
        feature_of.push((name.to_string(), feat.to_string()));
        modules.insert(name.to_string(), module.to_string());
    }
    let mut served = BTreeMap::new();
    for (name, feat) in &feature_of {
        if !runtime.features.contains_key(feat) {
            findings.push(format!(
                "{name}'s feature `{feat}` is not a {RUNTIME} feature"
            ));
            continue;
        }
        let module = &modules[name];
        let (hosts, how) = wz_served(lib, module).map_err(|e| e.to_string())?;
        let Some(hosts) = hosts else {
            findings.push(format!("{name}: {how}"));
            continue;
        };
        if hosts.is_empty() {
            findings.push(format!(
                "{name}'s `pub mod {module}` is served on NO host ({how})"
            ));
        }
        served.insert(name.clone(), hosts);
    }
    Ok(Tree {
        kinds,
        feature_of,
        served,
        pkgs,
        findings,
    })
}

/// `upstream_matrix`: the hosts upstream serves each surface on, from the pinned checkout.
pub fn upstream_matrix(
    upstream: &Corpus,
    tree: &Tree,
) -> Result<(BTreeMap<String, Hosts>, Vec<String>), String> {
    let mut findings = Vec::new();
    let mut out = BTreeMap::new();
    let registry_rel = registry();
    let registry_text = match upstream.text(&registry_rel) {
        Ok(Some(text)) => text,
        _ => {
            return Err(format!(
                "FileNotFoundError: the pinned checkout has no {registry_rel}"
            ))
        }
    };
    for name in tree.names() {
        let link = is_runtime_link(&name);
        let lib = if link {
            let krate = link_crate(&name);
            let dir = krate.replace("zenoh_link_", "zenoh-link-");
            ["io", "zenoh-links", dir.as_str(), "src", "lib.rs"].join("/")
        } else {
            let upstream_crate = RUNTIME_FEATURES
                .iter()
                .find(|(n, _, _, _)| *n == name)
                .map_or("", |(_, _, _, c)| *c);
            [upstream_crate, "src", "lib.rs"].join("/")
        };
        let Ok(Some(text)) = upstream.text(&lib) else {
            findings.push(format!("{name}: upstream has no {lib}"));
            continue;
        };
        let answer = if link {
            upstream_link_served(registry_text, text, &link_crate(&name))
        } else {
            crate_hosts(text).map(|(preds, hosts)| {
                if preds.is_empty() {
                    (
                        None,
                        format!("{lib} declares no gated `mod`, so it says nothing about hosts"),
                    )
                } else {
                    (Some(hosts), render_all(&preds))
                }
            })
        };
        let (hosts, how) = match answer {
            Ok(answer) => answer,
            Err(CfgError::Unknown(e)) => {
                findings.push(format!(
                    "{name}: upstream gates it on `{e}`, which this gate cannot place"
                ));
                continue;
            }
            Err(CfgError::Value(e)) => return Err(format!("ValueError: {e}")),
        };
        let Some(hosts) = hosts else {
            findings.push(format!("{name}: {how}"));
            continue;
        };
        out.insert(name, hosts);
    }
    Ok((out, findings))
}

/// What `check` leaves for the modes that follow it.
pub struct Checked<'c> {
    pub reader: Option<Reader<'c>>,
    pub legs: Vec<(String, Leg)>,
    pub code: u8,
}

fn push_new(findings: &mut Vec<String>, found: Vec<String>) {
    let fresh: Vec<String> = found
        .into_iter()
        .filter(|f| !findings.contains(f))
        .collect();
    findings.extend(fresh);
}

/// `check`: grade the tree; its lines go to `out`. An error is what the script dies on.
pub fn check<'c>(
    cx: &Context,
    corpus: &'c Corpus,
    require: bool,
    quiet: bool,
    out: &mut Vec<String>,
) -> Result<Checked<'c>, String> {
    let given = cx.root().to_string_lossy().into_owned();
    let root = cx
        .tracer()
        .outside(LOCATION)
        .canonicalize(cx.root())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| given.clone());
    let tree = match read_tree(corpus, &root) {
        Ok(tree) => tree,
        Err(e) => {
            out.push(format!(
                "platform-surface-matrix: FAIL -- cannot read the tree: {e}"
            ));
            return Ok(Checked {
                reader: None,
                legs: Vec::new(),
                code: 1,
            });
        }
    };
    let mut reader = Reader::new(corpus, &root, &given);
    let mut findings = tree.findings.clone();
    let names = tree.names();

    // arm 1 + 2
    let pin = pinned(cx)?;
    let upstream_tree = match &pin {
        Some(pin) => {
            let checkout = pin.tree()?;
            let linked = !checkout.under("io/zenoh-links").is_empty();
            linked.then_some((pin.shown().to_string(), checkout))
        }
        None => None,
    };
    let mut upstream: BTreeMap<String, Hosts> = BTreeMap::new();
    match &upstream_tree {
        None => {
            if require {
                findings.push(
                    "the UPSTREAM arm needs a checkout of the pinned zenoh and found none, and \
                     `--require` was given -- a skip must not report green"
                        .to_string(),
                );
            } else if !quiet {
                out.push(
                    "  platform-surface-matrix: the UPSTREAM arm (which hosts upstream serves \
                     each surface on) is SKIPPED -- no checkout of the pinned zenoh here. The wz \
                     arms graded only; do not read this as 'wz matches upstream'."
                        .to_string(),
                );
            }
        }
        Some((_, checkout)) => {
            let (got, more) = upstream_matrix(checkout, &tree)?;
            upstream = got;
            findings.extend(more);
            if upstream.len() == names.len() && tree.served.len() == names.len() {
                findings.extend(matrix_findings(
                    &names,
                    &upstream,
                    &tree.served,
                    &SERVE_GAPS,
                ));
            }
        }
    }

    // arm 3
    let feature_of: BTreeMap<&str, &str> = tree
        .feature_of
        .iter()
        .map(|(n, f)| (n.as_str(), f.as_str()))
        .collect();
    let restricted: BTreeMap<String, Hosts> = tree
        .served
        .iter()
        .filter(|(_, h)| **h != Hosts::ALL)
        .map(|(n, h)| (feature_of[n.as_str()].to_string(), *h))
        .collect();
    let bounded = bounded_features(&tree.pkgs, &restricted);
    let mut graded = 0;
    let mut reached: BTreeSet<String> = BTreeSet::new();
    for (name, features) in &bounded {
        for target_root in &tree.pkgs[name].roots {
            if !reader.exists(target_root) {
                continue;
            }
            let walked = walk(target_root, &mut reader).and_then(|(files, missing)| {
                let rel = |p: &str| reader.rel(p);
                site_findings(&files, features, &rel).map(|got| (files, missing, got))
            });
            let (files, missing, (got, n)) = match walked {
                Ok(walked) => walked,
                Err(e) => {
                    findings.push(format!("{}: {e}", reader.rel(target_root)));
                    continue;
                }
            };
            push_new(&mut findings, missing);
            push_new(&mut findings, got);
            graded += n;
            reached.extend(files.iter().map(|(src, _)| src.path.clone()));
        }
    }

    // arm 4
    let closure = |package: &str, feats: &BTreeSet<String>| -> BTreeSet<String> {
        let mut all: Vec<String> = feats.iter().cloned().collect();
        all.push("default".to_string());
        own_closure(&tree.pkgs, package, &all)
    };
    let links: BTreeMap<String, Hosts> = tree
        .served
        .iter()
        .filter(|(k, _)| is_runtime_link(k))
        .map(|(k, h)| (k.clone(), *h))
        .collect();
    let mut legs: Vec<(String, Leg)> = Vec::new();
    findings.extend(host_evidence_findings(&links, &HOST_EVIDENCE));
    for host in LEG_HOSTS {
        let tests_root = format!("{root}/{RUNTIME_TESTS}");
        let mut target_files = |name: &str| -> Result<Option<Files>, CfgError> {
            let w = witness_of(name);
            let path = if w.package == RUNTIME {
                format!("{tests_root}/{name}.rs")
            } else {
                let package = tree.pkgs.get(w.package);
                let Some(path) = package.and_then(|p| p.tests.get(w.target)) else {
                    return Ok(None);
                };
                path.clone()
            };
            if !reader.exists(&path) {
                return Ok(None);
            }
            let (files, missing) = walk(&path, &mut reader)?;
            for m in missing {
                if !findings.contains(&m) {
                    findings.push(m);
                }
            }
            Ok(Some(files))
        };
        let evidence = evidence_on(host, &EVIDENCE, &HOST_EVIDENCE);
        let evidence: Vec<(&str, &[&str])> =
            evidence.iter().map(|(k, v)| (*k, v.as_slice())).collect();
        let got = leg_findings(
            host,
            &links,
            &mut target_files,
            &closure,
            &evidence,
            &EXEC_GAPS,
            &PLANES,
        );
        match got {
            Ok((leg, got)) => {
                findings.extend(got);
                legs.push((host.to_string(), leg));
            }
            Err(e) => findings.push(format!("the {host} leg: {e}")),
        }
    }

    // arm 5
    let interop = host_interop_tests(&mut reader).map_err(|e| e.to_string())?;
    findings.extend(interop.findings.iter().cloned());
    let workflow = match corpus.text(PLATFORM_WORKFLOW) {
        Ok(Some(text)) => text.to_string(),
        Ok(None) => {
            findings.push(format!(
                "cannot read {PLATFORM_WORKFLOW}: [Errno 2] No such file or directory: {}",
                py_str(&format!("{root}/{PLATFORM_WORKFLOW}"))
            ));
            String::new()
        }
        Err(e) => {
            findings.push(format!("cannot read {PLATFORM_WORKFLOW}: {e}"));
            String::new()
        }
    };
    let router_default = upstream_tree.as_ref().and_then(|(_, checkout)| {
        router_default_kinds(checkout.text(&zenoh_manifest()).ok().flatten())
    });
    findings.extend(interop_findings(
        &links,
        &interop.on_host,
        &interop.every,
        &workflow,
        router_default.as_ref(),
        &TABLES,
    ));
    findings.extend(gate_step_findings(
        &workflow,
        INTEROP_PROMOTED.len() + INTEROP_DATA_PROMOTED.len(),
    ));

    if !findings.is_empty() {
        out.push(format!(
            "platform-surface-matrix: FAIL -- {} finding(s)",
            findings.len()
        ));
        out.extend(findings.iter().map(|f| format!("  {f}")));
        return Ok(Checked {
            reader: Some(reader),
            legs,
            code: 1,
        });
    }
    if !quiet {
        let against = match &upstream_tree {
            Some((shown, _)) => format!("graded against {shown}"),
            None => "upstream arm SKIPPED".to_string(),
        };
        out.push(format!(
            "  platform-surface-matrix: {} surface(s) x {} hosts, {against}; {graded} cfg site(s) \
             naming a host-restricted feature, over {} reached file(s) in {} crate(s), inert \
             where unserved",
            names.len(),
            HOSTS.len(),
            reached.len(),
            bounded.len()
        ));
        for name in &names {
            let up = upstream
                .get(name)
                .map_or_else(|| "?".to_string(), |h| h.fmt());
            let mine = tree.served.get(name).copied().unwrap_or_default().fmt();
            out.push(format!("    {name:<15} upstream {up:<24} wz {mine}"));
        }
        for ((name, h), (item, _why)) in SERVE_GAPS {
            out.push(format!(
                "    SERVE GAP {name} on {h}: open-debt item {item}"
            ));
        }
        for (host, leg) in &legs {
            out.push(format!(
                "    leg {host}: {} target(s): {}",
                leg.targets.len(),
                leg.targets.join(", ")
            ));
            for d in &leg.deferred {
                out.push(format!("    leg {host} DOES NOT EXECUTE {d}"));
            }
        }
        for line in interop_summary(&links, &TABLES, true) {
            out.push(format!("    {line}"));
        }
    }
    Ok(Checked {
        reader: Some(reader),
        legs,
        code: 0,
    })
}

// ─── the command line ────────────────────────────────────────────────────────

/// The script's docstring, the description its `-h` prints as written.
const DESCRIPTION: Docstring =
    "R2973 (no register item) — WHICH HOSTS A SURFACE RUNS ON IS UPSTREAM'S
ANSWER, AND WZ HAS TO GIVE THE SAME ONE, BUILD AND RUN.

## Why the citation says no item while the file answers for two

The two gaps this gate was written to carry are open-debt items 851 and 852,
which live in the half of the register that is not the store, so there is no
`debt-` id to cite -- the standing `upstream_link_axis_gate.py` is in for item
593. Item 851 is BUILT (R2994: unixpipe is served on macOS, and `SERVE_GAPS` is
empty); item 852 is BUILT too (R2995: the serial link's logic is witnessed over
an in-memory stream on every host, and `EXEC_GAPS` is empty). Both tables stay,
and stay selftested, because a gap is how this gate is told about the next
host-restricted surface.

## What was wrong, measured at R2973

`platform-macos` and `platform-windows` claim wz runs on those hosts. The only
execution evidence was the `portability` job, and it ran ONE link: TCP. Nothing
said which host-restricted surfaces those hosts should carry, so nothing could
say what was missing, and five defects sat in that silence:

  * `transport-link-unixsock` compiled only on a Unix, yet every cfg site naming
    it named the feature alone. A Windows build that enabled it did not compile
    at all -- twelve errors against `x86_64-pc-windows-gnu` -- where upstream's
    crate declares its implementation under `target_family = \"unix\"` and simply
    serves nothing there.
  * `runtime-tokio-uring` did not compile off Linux either -- 54 errors, the
    `io-uring` crate itself, which sat in the host-independent dependency
    table. Upstream's `uring` puts its whole implementation under
    `target_os = \"linux\"` (`commons/zenoh-uring/src/lib.rs` @ `mod linux;`) and
    is inert elsewhere.
  * a vsock-only uring accessor in `stream_link.rs` named its feature and not
    the Linux host its one consumer lives on.
  * wz's unixpipe is `target_os = \"linux\"` while upstream's is `unix`: macOS is a
    host upstream runs that link on and wz does not (item 851).
  * the serial tests all open an `openpty` pair, which does not exist on
    Windows, so a Windows test build naming the feature did not compile, and
    upstream serves serial there (item 852 was the half that stayed open for a
    round: nothing could EXECUTE a serial link on a Windows runner, until R2995
    made the link's logic generic over its byte stream and ran it over an
    in-memory one).

The population is the thing that was missing, so the population is derived.

## Five arms

  1. UPSTREAM, from the pin. A LINK is served on a host when BOTH the registry's
     `pub use zenoh_link_<crate> as ..` in `io/zenoh-link/src/lib.rs` @
     `pub use zenoh_link_tcp as tcp;` and every
     `mod` the crate's own `src/lib.rs` declares are compiled there. The two are
     read together because each gates alone: unixsock is gated in the registry,
     unixpipe only inside its crate (`#[cfg(unix)] mod unix;`). A non-link
     FEATURE (`RUNTIME_FEATURES`) is served where every `mod` of the upstream
     crate it mirrors is compiled.
  2. WZ, from the cfg on the surface's `pub mod` in wz-runtime-tokio's
     `lib.rs`, with every feature on (the question is the HOST, not the
     feature). The link population is `pub enum LinkKind`, read by
     `upstream_link_axis_gate`, and `RUNTIME_LINKS` must cover it exactly but
     for a kind of wz's own, which no upstream link stands for. The
     two matrices must agree host by host, except where `SERVE_GAPS` names the
     debt -- and a gap row whose two sides have come to agree is a finding too,
     so a closed gap cannot linger as a stated one.
  3. SITES. In every workspace crate whose features REACH a host-restricted
     wz-runtime-tokio feature (cargo's own feature graph, through `dep/feat`
     forwards), naming such a feature must be INERT on a host that does not
     serve it -- upstream's rule. \"Because of the feature\" is measured, not
     guessed: each site's full predicate -- its file's context, every enclosing
     gated item, and itself -- is evaluated with every feature on, and again
     with that one feature off. On an unserved host the two must agree: a site
     that switches ON there compiles against a module that is not there (the
     twelve errors), one that switches OFF loses its fallback and leaves that
     host with neither arm.
  4. EVIDENCE. For macOS and Windows -- the two hosts no other lane runs -- each
     link wz serves names what exercises it: an integration-test target of
     wz-runtime-tokio, whose own cfg must select at least one non-ignored test on
     that host under the leg's features, or one test of another package, in a
     test target or in the library, which must be selected there itself. The
     features a build enables are the ones the gates over its tests name.
     `HOST_EVIDENCE` adds what one host alone can run. `--run <host>` builds each
     package's union feature set ONCE, then runs each target on its own deadline and
     requires every target to report a passing count of at least one, and of every
     test it was asked for by name; a target that stalls is killed
     with its tree and named by its last line, and the targets after it still
     report. `EXEC_GAPS` names what cannot run there, and a gap whose target
     now selects a test is stale. R3014: `PLANES` carries the surfaces that are
     not links (UDP multicast), each witnessed by an OPT-IN (`#[ignore]`) target
     that must select at least one opt-in test on the host and runs with
     `--ignored`, under the same one build, one deadline and one-pass rule.
  5. INTEROP. R3020. What a host owes the router interop is the part of it whose
     subject depends on the host, and the host-dependent surface of a transport is
     its links. So every link wz serves on a leg host has an opt-in test in
     `crates/wz-host-interop-tests` that dials a stock `zenohd` over it (`INTEROP`),
     or a row that says why not (`INTEROP_GAPS`, one reason: the pin's default
     `zenohd` omits the link, checked against the pin's own default feature list).
     Each test must exist, compile on the host, and be run by the Platform
     workflow's `interop` job. `INTEROP_PROMOTED` holds the two consecutive green
     hosted runs that turn a test from an observation into a gate, and a promoted
     test must be run by a step that is not `continue-on-error`; `--promoted HOST`
     prints the list that step runs, so the workflow holds no second copy.

The three graded hosts are the CI runners': Linux and Windows on x86_64, macOS
on aarch64 (`macos-latest`). Linux is the reference host: its links are graded
by the lanes that own each (C1al, C1ab, the E-layer interop), so no Linux leg is
declared here.

## What this does NOT see

A dependency API that exists only on some hosts (`SerialStream::pair` is
`#[cfg(unix)]` inside tokio-serial). No cfg in this tree names it, so arm 3
cannot; arm 4's `--run` on the real host is what catches it, which is why the
leg compiles every link it lists rather than only the ones it can execute.
Nor does it see a site inside a `macro_rules!` body: that is a template until
it expands.

## Arms by lane

`--selftest` needs nothing. `--check` grades arms 2-5 everywhere and arm 1
where a checkout of the pinned zenoh is reachable, and SAYS so when it is not;
`--require` turns that into a FAIL, which is how Layer Z runs it.
";

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("grade the real tree"),
    Arg::flag(&["--selftest"], "selftest").help("drive every verdict on fixtures"),
    Arg::value(&["--legs"], "legs")
        .metavar("HOST")
        .help("print HOST's leg command without running it"),
    Arg::value(&["--run"], "run")
        .metavar("HOST")
        .help("run HOST's leg; must be run ON that host"),
    Arg::value(&["--promoted"], "promoted")
        .metavar("HOST")
        .help(
        "print the router-interop tests promoted to a gate on HOST, one `target<TAB>test` per line",
    ),
    Arg::flag(&["--require"], "require").help("the upstream arm must run"),
    Arg::value(&["--only"], "only")
        .metavar("TARGET[,TARGET...]")
        .help("with --run: run only these targets of the leg (a diagnosis, reported PARTIAL)"),
])
.description(DESCRIPTION)
.raw_description()
.groups(&[Group {
    dests: &["check", "selftest", "legs", "run", "promoted"],
    required: true,
}]);

/// The gate.
pub struct PlatformSurfaceMatrix;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &PlatformSurfaceMatrix;

fn lines_into(text: &mut String, lines: &[String]) {
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
}

/// A run the script ends with a traceback: its message on stderr, exit 1.
fn died(message: &str) -> Report {
    Report::refused(format!("platform-surface-matrix: {message}"))
}

fn grade(cx: &Context, require: bool) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let mut lines = Vec::new();
    match check(cx, corpus, require, false, &mut lines) {
        Ok(checked) => {
            let mut report = Report::default();
            lines_into(&mut report.stdout, &lines);
            report.code = checked.code;
            report
        }
        Err(e) => {
            let mut report = died(&e);
            let mut stdout = String::new();
            lines_into(&mut stdout, &lines);
            report.stdout = stdout;
            report
        }
    }
}

impl Gate for PlatformSurfaceMatrix {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/platform_surface_matrix.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        grade(cx, false)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        if failures.is_empty() {
            report.out("  platform-surface-matrix selftest: OK");
            return report;
        }
        report.out(format!(
            "platform-surface-matrix selftest: FAIL -- {}",
            failures.len()
        ));
        for f in &failures {
            report.out(format!("  {f}"));
        }
        report.code = 1;
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let cli = self.cli();
        let args = match cli.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let run_given = args.value("run").is_some_and(|r| !r.is_empty());
        if args.value("only").is_some() && !run_given {
            return cli
                .error(prog, "--only narrows a run; it needs --run HOST")
                .into();
        }
        if let Some(only) = args.value("only") {
            if only.split(',').all(str::is_empty) {
                return cli.error(prog, "--only named no target").into();
            }
        }
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        if args.flag("check") {
            return grade(cx, args.flag("require"));
        }
        if let Some(asked) = args.value("promoted").filter(|h| !h.is_empty()) {
            return promoted(cx, &cli, prog, asked);
        }
        if run_given {
            let mut report = Report::default();
            report.err(format!(
                "{prog}: error: --run is served by {}",
                match self.origin() {
                    Origin::Script(script) | Origin::Retired(script) => script,
                }
            ));
            report.code = 2;
            return report;
        }
        let host = args.value("legs").unwrap_or_default().to_lowercase();
        legs(cx, &host)
    }
}

/// `--promoted HOST`: the tree graded first, its lines on stderr, then the gated list.
fn promoted(cx: &Context, cli: &Cli, prog: &str, asked: &str) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let mut lines = Vec::new();
    let mut report = Report::default();
    let checked = check(cx, corpus, false, true, &mut lines);
    lines_into(&mut report.stderr, &lines);
    let checked = match checked {
        Ok(checked) => checked,
        Err(e) => {
            report.err(format!("platform-surface-matrix: {e}"));
            report.code = 1;
            return report;
        }
    };
    let Some(mut reader) = checked.reader.filter(|_| checked.code == 0) else {
        report.code = if checked.code != 0 { checked.code } else { 2 };
        return report;
    };
    let interop = match host_interop_tests(&mut reader) {
        Ok(interop) => interop,
        Err(e) => {
            report.err(format!("platform-surface-matrix: {e}"));
            report.code = 1;
            return report;
        }
    };
    let host = asked.to_lowercase();
    if !LEG_HOSTS.contains(&host.as_str()) {
        let refusal = cli.error(
            prog,
            &format!(
                "--promoted names {}; the hosts with a leg are ({})",
                py_str(&host),
                LEG_HOSTS.map(py_str).join(", ")
            ),
        );
        report.stderr.push_str(&refusal.stderr);
        report.code = refusal.code;
        return report;
    }
    for (target, test) in promoted_tests(&host, &TABLES, &interop.target_of) {
        report.out(format!("{target}\t{test}"));
    }
    report
}

/// `--legs HOST`: the tree graded quietly, then the leg's commands.
fn legs(cx: &Context, host: &str) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let mut lines = Vec::new();
    let mut report = Report::default();
    let checked = check(cx, corpus, false, true, &mut lines);
    lines_into(&mut report.stdout, &lines);
    let checked = match checked {
        Ok(checked) => checked,
        Err(e) => {
            report.err(format!("platform-surface-matrix: {e}"));
            report.code = 1;
            return report;
        }
    };
    let leg = checked.legs.iter().find(|(h, _)| h == host).map(|(_, l)| l);
    let Some(leg) = leg.filter(|_| checked.code == 0) else {
        report.code = if checked.code != 0 { checked.code } else { 2 };
        return report;
    };
    for build in leg_build_commands(leg) {
        report.out(build.join(" "));
    }
    for target in &leg.targets {
        report.out(leg_target_command(leg, target).join(" "));
    }
    report
}

// ─── selftest ────────────────────────────────────────────────────────────────

fn fixture(text: &str, path: &str) -> Arc<SourceFile> {
    Arc::new(source(text, path).expect("a selftest fixture reads"))
}

fn try_hosts(expr: &str) -> Result<Hosts, CfgError> {
    let (tree, _) = parse_cfg(&format!("{expr})"), 0)?;
    hosts_of([&tree], &|f: &str| f == "on")
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn hosts_map(rows: &[(&str, Hosts)]) -> BTreeMap<String, Hosts> {
    rows.iter().map(|(k, h)| (k.to_string(), *h)).collect()
}

/// `{**base, **extra}` of an ordered table: a key already there keeps its place.
fn merged<K: PartialEq + Clone, V: Clone>(base: &[(K, V)], extra: &[(K, V)]) -> Vec<(K, V)> {
    let mut out = base.to_vec();
    for (k, v) in extra {
        match out.iter_mut().find(|(key, _)| key == k) {
            Some(row) => row.1 = v.clone(),
            None => out.push((k.clone(), v.clone())),
        }
    }
    out
}

fn rendered(preds: &[Pred]) -> Vec<String> {
    preds.iter().map(render).collect()
}

macro_rules! expect {
    ($failures:expr, $label:expr, $got:expr, $want:expr) => {{
        let (got, want) = ($got, $want);
        if got != want {
            $failures.push(format!("{}: got {:?}, want {:?}", $label, got, want));
        }
    }};
}

fn refused(failures: &mut Vec<String>, label: &str, got: &[String], needle: &str) {
    if !got.iter().any(|g| g.contains(needle)) {
        failures.push(format!(
            "{label}: expected a finding containing {}, got {got:?}",
            py_str(needle)
        ));
    }
}

/// The predicate and masking cases.
fn selftest_reading(f: &mut Vec<String>) {
    expect!(f, "unix", try_hosts("unix"), Ok(Hosts::UNIX));
    expect!(
        f,
        "all(feature, unix)",
        try_hosts(r#"all(feature = "on", unix)"#),
        Ok(Hosts::UNIX)
    );
    expect!(
        f,
        "feature off",
        try_hosts(r#"all(feature = "off", unix)"#),
        Ok(Hosts::NONE)
    );
    expect!(
        f,
        "not macos",
        try_hosts(r#"not(target_os = "macos")"#),
        Ok(Hosts::of(&["linux", "windows"]))
    );
    expect!(
        f,
        "family unix",
        try_hosts(r#"target_family = "unix""#),
        Ok(Hosts::UNIX)
    );
    expect!(
        f,
        "foreign os",
        try_hosts(r#"target_os = "android""#),
        Ok(Hosts::NONE)
    );
    expect!(
        f,
        "any",
        try_hosts(r#"any(windows, target_os = "linux")"#),
        Ok(Hosts::of(&["linux", "windows"]))
    );
    expect!(
        f,
        "upstream's uring gate",
        try_hosts(
            r#"all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))"#
        ),
        Ok(Hosts::of(&["linux"]))
    );
    expect!(
        f,
        "the runners' arch",
        try_hosts(r#"target_arch = "aarch64""#),
        Ok(Hosts::of(&["macos"]))
    );
    if !matches!(
        try_hosts(r#"target_endian = "little""#),
        Err(CfgError::Unknown(_))
    ) {
        f.push("an unknown cfg key was evaluated instead of refused".to_string());
    }

    let s = fixture(
        concat!(
            "// #[cfg(unix)]\n/* #[cfg(windows)] */\nconst A: &str = \"#[cfg(unix)]\";\n",
            "const B: &str = r#\"#[cfg(unix)]\"#;\nfn f<'a>(x: &'a u8) -> char { 'x' }\n",
            "#[cfg(feature = \"on\")]\nfn g() {}\n",
            "#[cfg(all(\n    unix, // a note\n    feature = \"on\"\n))]\nfn h() {}\n",
            "macro_rules! m { ($f:literal) => { #[cfg(feature = $f)] fn k() {} }; }\n",
        ),
        "x.rs",
    );
    expect!(f, "masked site count", s.sites.len(), 2);
    expect!(
        f,
        "masked site line",
        s.sites.first().map(|x| x.line),
        Some(6)
    );
    expect!(
        f,
        "a commented predicate",
        s.sites.get(1).map(|x| render(&x.tree)),
        Some(r#"all(unix, feature = "on")"#.to_string())
    );

    let s = fixture(
        "#![cfg(unix)]\nfn a() {}\n#[cfg(windows)]\nmod m {\n    fn b() {}\n}\nfn c() {}\n",
        "x.rs",
    );
    let pos_b = s.text.find("fn b").unwrap_or(0);
    let pos_c = s.text.find("fn c").unwrap_or(0);
    expect!(
        f,
        "inner reach",
        rendered(&context_at(&s.sites, pos_c)),
        ["unix"]
    );
    let mut reach_b = rendered(&context_at(&s.sites, pos_b));
    reach_b.sort();
    expect!(f, "mod reach", reach_b, ["unix", "windows"]);
    let s = fixture(
        "match x {\n    #[cfg(unix)]\n    A => 1,\n    B => 2,\n}\n",
        "x.rs",
    );
    let pos = s.text.find("B =>").unwrap_or(0);
    expect!(
        f,
        "arm ends at comma",
        context_at(&s.sites, pos),
        Vec::<Pred>::new()
    );
}

/// The registry and wz's module cfg fixtures of arms 1 and 2.
const SELFTEST_REGISTRY: &str = concat!(
    "#[cfg(feature = \"transport_tcp\")]\npub use zenoh_link_tcp as tcp;\n",
    "#[cfg(all(feature = \"transport_unixsock-stream\", target_family = \"unix\"))]\n",
    "pub use zenoh_link_unixsock_stream as unixsock_stream;\n",
    "#[cfg(feature = \"transport_unixpipe\")]\npub use zenoh_link_unixpipe as unixpipe;\n",
    "#[cfg(all(feature = \"transport_vsock\", target_os = \"linux\"))]\n",
    "pub use zenoh_link_vsock as vsock;\n",
);

const SELFTEST_LIB: &str = concat!(
    "#[cfg(all(feature = \"transport-link-unixsock\", unix))]\npub mod unixsock_pipeline;\n",
    "#[cfg(all(feature = \"transport-link-unixpipe\", target_os = \"linux\"))]\n",
    "pub mod unixpipe_pipeline;\n",
    "#[cfg(all(feature = \"runtime-tokio-uring\", feature = \"transport-link-tcp\"))]\npub mod uring;\n",
);

fn up_served(lib: &str, krate: &str) -> Result<Option<Hosts>, CfgError> {
    upstream_link_served(SELFTEST_REGISTRY, lib, krate).map(|(h, _)| h)
}

/// Arms 1 and 2.
fn selftest_matrix(f: &mut Vec<String>) {
    expect!(
        f,
        "up tcp",
        up_served("mod unicast;\nmod utils;\n", "zenoh_link_tcp"),
        Ok(Some(Hosts::ALL))
    );
    expect!(
        f,
        "up unixsock (registry gate)",
        up_served("mod unicast;\n", "zenoh_link_unixsock_stream"),
        Ok(Some(Hosts::UNIX))
    );
    expect!(
        f,
        "up unixpipe (crate gate)",
        up_served(
            "#[cfg(unix)]\nmod unix;\n#[cfg(unix)]\npub use unix::*;\n",
            "zenoh_link_unixpipe"
        ),
        Ok(Some(Hosts::UNIX))
    );
    expect!(
        f,
        "up vsock",
        up_served(
            "#[cfg(target_os = \"linux\")]\nmod unicast;\n",
            "zenoh_link_vsock"
        ),
        Ok(Some(Hosts::of(&["linux"])))
    );
    expect!(f, "up absent", up_served("", "zenoh_link_ws"), Ok(None));
    let uring = "#[cfg(all(target_os = \"linux\", any(target_arch = \"x86_64\", target_arch = \"aarch64\")))]\nmod linux;\n";
    expect!(
        f,
        "up uring",
        crate_hosts(uring).map(|(_, h)| h),
        Ok(Hosts::of(&["linux"]))
    );

    let wz = |module: &str| wz_served(SELFTEST_LIB, module).map(|(h, _)| h);
    let wz_u = wz("unixsock_pipeline");
    let wz_p = wz("unixpipe_pipeline");
    expect!(f, "wz unixsock", wz_u.clone(), Ok(Some(Hosts::UNIX)));
    expect!(
        f,
        "wz unixpipe",
        wz_p.clone(),
        Ok(Some(Hosts::of(&["linux"])))
    );
    expect!(
        f,
        "wz uring as R2973 found it",
        wz("uring"),
        Ok(Some(Hosts::ALL))
    );
    let names = strings(&["UnixsockStream", "Unixpipe", "Uring"]);
    let up = hosts_map(&[
        ("UnixsockStream", Hosts::UNIX),
        ("Unixpipe", Hosts::UNIX),
        ("Uring", Hosts::of(&["linux"])),
    ]);
    let fixed = hosts_map(&[
        ("UnixsockStream", wz_u.ok().flatten().unwrap_or_default()),
        ("Unixpipe", wz_p.ok().flatten().unwrap_or_default()),
        ("Uring", Hosts::of(&["linux"])),
    ]);
    let with = |name: &str, hosts: Hosts| {
        let mut changed = fixed.clone();
        changed.insert(name.to_string(), hosts);
        changed
    };
    let got = matrix_findings(&names, &up, &fixed, &[]);
    refused(
        f,
        "deficit without a gap",
        &got,
        "upstream serves Unixpipe on macos",
    );
    let gap: [Debt; 1] = [(("Unixpipe", "macos"), (851, "x"))];
    expect!(
        f,
        "deficit with its gap",
        matrix_findings(&names, &up, &fixed, &gap),
        Vec::<String>::new()
    );
    let got = matrix_findings(&names, &up, &with("Uring", Hosts::ALL), &gap);
    refused(f, "the uring excess", &got, "wz serves Uring on windows");
    let got = matrix_findings(&names, &up, &with("Unixpipe", Hosts::UNIX), &gap);
    refused(f, "stale gap", &got, "the gap is closed");
}

fn sites(files: &Files, bound: &BTreeMap<String, Hosts>) -> Vec<String> {
    site_findings(files, bound, &|p: &str| p.to_string())
        .map(|(got, _)| got)
        .unwrap_or_else(|e| vec![e.to_string()])
}

/// Arm 3.
fn selftest_sites(f: &mut Vec<String>) {
    let bound = hosts_map(&[("transport-link-unixsock", Hosts::UNIX)]);
    let one = |text: &str| -> Files { vec![(fixture(text, "x.rs"), Vec::new())] };
    let before = one("#[cfg(all(feature = \"transport-link-unixsock\", feature = \"transport-unicast\"))]\nfn a() {}\n");
    let got = site_findings(&before, &bound, &|p: &str| p.to_string());
    let (findings, n) = got.unwrap_or_default();
    refused(
        f,
        "the unixsock site R2973 found",
        &findings,
        "switches ON with `transport-link-unixsock` on {windows}",
    );
    expect!(f, "graded count", n, 1);
    let after = one("#[cfg(all(feature = \"transport-link-unixsock\", feature = \"transport-unicast\", unix))]\nfn a() {}\n");
    expect!(
        f,
        "the repaired site",
        sites(&after, &bound),
        Vec::<String>::new()
    );
    let either = one("#[cfg(any(feature = \"transport-link-tcp\", all(feature = \"transport-link-unixsock\", unix)))]\nfn a() {}\n");
    expect!(
        f,
        "a site the feature does not switch",
        sites(&either, &bound),
        Vec::<String>::new()
    );
    let nested = one("#[cfg(unix)]\nmod m {\n    #[cfg(feature = \"transport-link-unixsock\")]\n    fn a() {}\n}\n");
    expect!(
        f,
        "a nested site inherits its mod",
        sites(&nested, &bound),
        Vec::<String>::new()
    );
    let bare_text = "#[cfg(feature = \"transport-link-unixsock\")]\nfn a() {}\n";
    let unix_ctx = vec![parse_cfg("unix)", 0)
        .map(|(t, _)| t)
        .expect("a fixture predicate")];
    let under_unix: Files = vec![(fixture(bare_text, "x.rs"), unix_ctx)];
    expect!(
        f,
        "a file reached under unix",
        sites(&under_unix, &bound),
        Vec::<String>::new()
    );
    refused(
        f,
        "the same file reached bare",
        &sites(&one(bare_text), &bound),
        "{windows}",
    );
    let fallback = one("#[cfg(not(feature = \"transport-link-unixsock\"))]\nfn a() {}\n");
    refused(
        f,
        "a fallback that vanishes",
        &sites(&fallback, &bound),
        "switches OFF",
    );
    let kept = one("#[cfg(not(all(feature = \"transport-link-unixsock\", unix)))]\nfn a() {}\n");
    expect!(
        f,
        "the fallback negated with its host",
        sites(&kept, &bound),
        Vec::<String>::new()
    );
}

fn tests_of(files: &Files, host: &str, enabled: &BTreeSet<String>, ignored: bool) -> Vec<String> {
    runnable_tests(files, host, enabled, ignored).unwrap_or_else(|e| vec![e.to_string()])
}

type FileTable = BTreeMap<String, Files>;

/// The features of a package that a set of them turns on.
type Closure<'c> = &'c dyn Fn(&str, &BTreeSet<String>) -> BTreeSet<String>;

fn leg_of(
    host: &str,
    served: &BTreeMap<String, Hosts>,
    files: &FileTable,
    evidence: &[(&str, &[&str])],
    exec_gaps: &[Debt],
    planes: &[Plane],
) -> (Leg, Vec<String>) {
    let own = |_: &str, feats: &BTreeSet<String>| feats.clone();
    leg_under(&own, host, served, files, evidence, exec_gaps, planes)
}

/// [`leg_of`] with a package's own feature graph.
fn leg_under(
    closure: Closure,
    host: &str,
    served: &BTreeMap<String, Hosts>,
    files: &FileTable,
    evidence: &[(&str, &[&str])],
    exec_gaps: &[Debt],
    planes: &[Plane],
) -> (Leg, Vec<String>) {
    let mut target_files =
        |name: &str| -> Result<Option<Files>, CfgError> { Ok(files.get(name).cloned()) };
    leg_findings(
        host,
        served,
        &mut target_files,
        closure,
        evidence,
        exec_gaps,
        planes,
    )
    .unwrap_or_else(|e| (Leg::default(), vec![e.to_string()]))
}

/// Arm 4, a witness of another package: the one test it names, built and run with that package.
/// `files` holds the wz-runtime-tokio target beside it.
fn selftest_named_tests(f: &mut Vec<String>, files: &FileTable) {
    let abi = "wz-abi/wz_abi_system";
    let system: Files = [
        (
            "#![cfg(feature = \"os-host\")]\nmod files;\n",
            "system/main.rs",
        ),
        (
            concat!(
                "#[test]\nfn over_tcp() {}\n#[cfg(feature = \"ws\")]\n#[test]\nfn over_ws() {}\n",
                "#[cfg(unix)]\n#[test]\nfn over_a_path() {}\n",
                "#[cfg(not(feature = \"slim\"))]\n#[test]\nfn over_all() {}\n",
                "#[cfg(any(feature = \"a\", feature = \"b\"))]\n#[test]\nfn over_either() {}\n",
                "#[cfg(any(windows, target_os = \"macos\"))]\n#[test]\nfn over_a_line() {}\n",
            ),
            "system/files/links.rs",
        ),
        ("#[test]\nfn elsewhere() {}\n", "system/files/beside.rs"),
    ]
    .into_iter()
    .map(|(text, path)| (fixture(text, path), Vec::new()))
    .collect();
    let mut abi_files = files.clone();
    abi_files.insert(abi.to_string(), system);
    let both = hosts_map(&[("Serial", Hosts::ALL), ("Tcp", Hosts::ALL)]);
    let own = |_: &str, feats: &BTreeSet<String>| feats.clone();
    let abi_leg = |closure: Closure, host: &str, tests: &[&str]| {
        let named: Vec<String> = tests.iter().map(|t| format!("{abi}/{t}")).collect();
        let named: Vec<&str> = named.iter().map(String::as_str).collect();
        let table: [(&str, &[&str]); 2] = [("Serial", &["serial_link_e2e"]), ("Tcp", &named)];
        leg_under(closure, host, &both, &abi_files, &table, &[], &[])
    };
    let asked = ["files::links::over_tcp", "files::links::over_a_path"];
    let (leg, got) = abi_leg(&own, "macos", &asked);
    expect!(
        f,
        "a witness of another package joins the leg by its tests",
        (
            leg.targets.clone(),
            leg.tests.clone(),
            leg.features.clone(),
            got
        ),
        (
            strings(&["serial_link_e2e", abi]),
            BTreeMap::from([(abi.to_string(), strings(&asked))]),
            BTreeMap::from([
                (RUNTIME.to_string(), set(&["transport-link-serial"])),
                ("wz-abi".to_string(), set(&["os-host"])),
            ]),
            Vec::<String>::new()
        )
    );
    let words = |line: &str| -> Vec<String> { line.split(' ').map(str::to_string).collect() };
    expect!(
        f,
        "each package is built once, under its own features",
        leg_build_commands(&leg),
        [
            words("cargo test --no-run -p wz-abi --features os-host --test wz_abi_system"),
            words(
                "cargo test --no-run -p wz-runtime-tokio --features transport-link-serial \
                 --test serial_link_e2e"
            ),
        ]
    );
    expect!(
        f,
        "the named tests run alone",
        leg_target_command(&leg, abi),
        words(
            "cargo test -p wz-abi --features os-host --test wz_abi_system -- --nocapture \
             --exact files::links::over_tcp files::links::over_a_path"
        )
    );
    for (what, host, test) in [
        (
            "a named test another host compiles",
            "windows",
            "files::links::over_a_path",
        ),
        (
            "a named test that is gone",
            "macos",
            "files::links::renamed",
        ),
        (
            "a named test of another file",
            "macos",
            "files::links::elsewhere",
        ),
        ("a named test at the root", "macos", "over_tcp"),
    ] {
        let (_, got) = abi_leg(&own, host, &[test]);
        let why = format!("{abi}/{test} is Tcp's evidence on {host} and selects NO");
        refused(f, what, &got, &why);
    }
    let both_tests = ["files::links::over_tcp", "files::links::over_ws"];
    let (leg, got) = abi_leg(&own, "macos", &both_tests);
    expect!(
        f,
        "the features over each named test join its target's",
        (leg.features["wz-abi"].clone(), got),
        (set(&["os-host", "ws"]), Vec::<String>::new())
    );
    let over_all = ["files::links::over_all"];
    let (leg, got) = abi_leg(&own, "macos", &over_all);
    expect!(
        f,
        "a gate on a feature left out enables nothing",
        (leg.features["wz-abi"].clone(), got),
        (set(&["os-host"]), Vec::<String>::new())
    );
    let slim = |package: &str, feats: &BTreeSet<String>| {
        let mut all = feats.clone();
        if package == "wz-abi" {
            all.insert("slim".to_string());
        }
        all
    };
    let (_, got) = abi_leg(&slim, "macos", &over_all);
    refused(
        f,
        "and a build whose own graph turns it on lacks the test",
        &got,
        "over_all is Tcp's evidence on macos and selects NO",
    );
    let (_, got) = abi_leg(&own, "macos", &["files::links::over_either"]);
    refused(
        f,
        "a named test behind either of two features",
        &got,
        "over_either is gated `any(",
    );
    let (_, got) = abi_leg(&own, "macos", &["files::links::over_a_line"]);
    expect!(
        f,
        "an `any` over hosts asks for no feature",
        got,
        Vec::<String>::new()
    );
    let tcp = hosts_map(&[("Tcp", Hosts::ALL)]);
    let gone: [(&str, &[&str]); 1] = [("Tcp", &["wz-abi/wz_abi_system/files::t"])];
    let (_, got) = leg_of("macos", &tcp, files, &gone, &[], &[]);
    refused(
        f,
        "a target no package has",
        &got,
        "EVIDENCE names `wz-abi/wz_abi_system` for Tcp",
    );
}

/// A witness in a package's library, in the inline modules of a file, and what one host alone
/// runs.
fn selftest_host_witnesses(f: &mut Vec<String>) {
    let lib = "wz-abi/lib";
    let under = parse_cfg("feature = \"line\")", 0).expect("a predicate").0;
    let files: Files = vec![
        (
            fixture(
                "#[cfg(feature = \"line\")]\nmod line;\n#[test]\nfn at_the_root() {}\n",
                "src/lib.rs",
            ),
            Vec::new(),
        ),
        (
            fixture(
                concat!(
                    "#[cfg(test)]\nmod tests {\n    #[test]\n    fn plain() {}\n",
                    "    #[cfg(all(windows, feature = \"ports\"))]\n    mod ports {\n",
                    "        #[test]\n        fn refused() {}\n    }\n}\n",
                ),
                "src/line.rs",
            ),
            vec![under],
        ),
    ];
    let files: FileTable = [(lib.to_string(), files)].into();
    let serial = hosts_map(&[("Serial", Hosts::ALL)]);
    let lib_leg = |host: &str, tests: &[&str]| {
        let named: Vec<String> = tests.iter().map(|t| format!("{lib}/{t}")).collect();
        let named: Vec<&str> = named.iter().map(String::as_str).collect();
        leg_of(host, &serial, &files, &[("Serial", &named)], &[], &[])
    };
    let words = |line: &str| -> Vec<String> { line.split(' ').map(str::to_string).collect() };
    let (leg, got) = lib_leg(
        "windows",
        &["line::tests::plain", "line::tests::ports::refused"],
    );
    expect!(
        f,
        "a library's tests are built and run as its library",
        (leg_build_commands(&leg), leg_target_command(&leg, lib), got),
        (
            vec![words(
                "cargo test --no-run -p wz-abi --features line,ports --lib"
            )],
            words(
                "cargo test -p wz-abi --features line,ports --lib -- --nocapture --exact \
                 line::tests::plain line::tests::ports::refused"
            ),
            Vec::<String>::new()
        )
    );
    expect!(
        f,
        "a library's test at its root",
        lib_leg("macos", &["at_the_root"]).1,
        Vec::<String>::new()
    );
    for (what, host, test) in [
        (
            "a library's test another host compiles",
            "macos",
            "line::tests::ports::refused",
        ),
        (
            "a library's test without its inline module",
            "macos",
            "line::plain",
        ),
        (
            "a library's test in another inline module",
            "macos",
            "line::tests::ports::plain",
        ),
    ] {
        let (_, got) = lib_leg(host, &[test]);
        let why = format!("{lib}/{test} is Serial's evidence on {host} and selects NO");
        refused(f, what, &got, &why);
    }

    let alone: [HostTests; 2] = [
        (("Serial", "macos"), &["a_tty"]),
        (("Tcp", "windows"), &["a_port"]),
    ];
    let shared: [(&str, &[&str]); 1] = [("Serial", &["s"])];
    expect!(
        f,
        "a host's own evidence follows the kind's",
        (
            evidence_on("macos", &shared, &alone),
            evidence_on("windows", &shared, &alone)
        ),
        (
            BTreeMap::from([("Serial", vec!["s", "a_tty"])]),
            BTreeMap::from([("Serial", vec!["s"]), ("Tcp", vec!["a_port"])])
        )
    );
    let both = hosts_map(&[("Serial", Hosts::ALL), ("Tcp", Hosts::ALL)]);
    expect!(
        f,
        "each on a host its kind is served on",
        host_evidence_findings(&both, &alone),
        Vec::<String>::new()
    );
    let linux = hosts_map(&[("Serial", Hosts::of(&["linux"]))]);
    let got = host_evidence_findings(&linux, &alone);
    refused(
        f,
        "a host the kind is not served on",
        &got,
        "HOST_EVIDENCE names (Serial, macos)",
    );
    refused(
        f,
        "a kind nothing serves",
        &got,
        "HOST_EVIDENCE names (Tcp, windows)",
    );
}

/// Arm 4, and the plane targets.
fn selftest_legs(f: &mut Vec<String>) {
    let serial = fixture(
        concat!(
            "#![cfg(all(feature = \"transport-link-serial\", unix))]\n",
            "#[tokio::test]\nasync fn a() {}\n#[test]\n#[ignore]\nfn b() {}\n",
        ),
        "serial_link_e2e.rs",
    );
    let feats = set(&["transport-link-serial"]);
    expect!(
        f,
        "head features",
        head_features(&serial).0,
        Some(feats.clone())
    );
    let serial_files: Files = vec![(Arc::clone(&serial), Vec::new())];
    expect!(
        f,
        "runnable on macos",
        tests_of(&serial_files, "macos", &feats, false),
        ["a"]
    );
    expect!(
        f,
        "runnable on windows",
        tests_of(&serial_files, "windows", &feats, false),
        Vec::<String>::new()
    );
    let mixed: Files = vec![(
        fixture(
            concat!(
                "#![cfg(feature = \"transport-link-serial\")]\n",
                "#[tokio::test]\nasync fn everywhere() {}\n",
                "#[cfg(unix)]\n#[tokio::test]\nasync fn tty_only() {}\n",
            ),
            "serial_link_e2e.rs",
        ),
        Vec::new(),
    )];
    expect!(
        f,
        "a per-test host gate on macos",
        tests_of(&mixed, "macos", &feats, false),
        ["everywhere", "tty_only"]
    );
    expect!(
        f,
        "a per-test host gate on windows",
        tests_of(&mixed, "windows", &feats, false),
        ["everywhere"]
    );
    let either_head = fixture(
        "#![cfg(any(feature = \"a\", feature = \"b\"))]\n#[test]\nfn t() {}\n",
        "x.rs",
    );
    expect!(
        f,
        "an `any` head is refused",
        head_features(&either_head).0,
        None::<BTreeSet<String>>
    );
    let files: FileTable = [("serial_link_e2e".to_string(), serial_files.clone())].into();
    let served = hosts_map(&[("Serial", Hosts::ALL)]);
    let ev: [(&str, &[&str]); 1] = [("Serial", &["serial_link_e2e"])];
    let (_, got) = leg_of("windows", &served, &files, &ev, &[], &[]);
    refused(f, "an empty selection", &got, "selects NO runnable test");
    let xgap: [Debt; 1] = [(("Serial", "windows"), (852, "no COM pair"))];
    let (leg, got) = leg_of("windows", &served, &files, &ev, &xgap, &[]);
    expect!(f, "the declared exec gap", got, Vec::<String>::new());
    expect!(f, "the gap is reported", leg.deferred.len(), 1);
    expect!(
        f,
        "the gap's link is still built",
        leg.features,
        BTreeMap::from([(RUNTIME.to_string(), set(&["transport-link-serial"]))])
    );
    let (leg, got) = leg_of("macos", &served, &files, &ev, &[], &[]);
    expect!(
        f,
        "the macos leg",
        (leg.targets, leg.features, leg.tests, got),
        (
            strings(&["serial_link_e2e"]),
            BTreeMap::from([(RUNTIME.to_string(), set(&["transport-link-serial"]))]),
            BTreeMap::new(),
            Vec::<String>::new()
        )
    );
    let stale: [Debt; 1] = [(("Serial", "macos"), (852, "x"))];
    let (_, got) = leg_of("macos", &served, &files, &ev, &stale, &[]);
    refused(f, "a stale exec gap", &got, "now selects 1 test(s)");
    let both = hosts_map(&[("Serial", Hosts::ALL), ("Ws", Hosts::ALL)]);
    let (_, got) = leg_of("macos", &both, &files, &ev, &[], &[]);
    refused(
        f,
        "a served link with no evidence",
        &got,
        "EVIDENCE names no target",
    );

    let witness: Files = vec![(
        fixture(
            concat!(
                "#![cfg(all(feature = \"transport-multicast\", feature = \"locator-iface\"))]\n",
                "#[tokio::test]\n#[ignore = \"opt-in\"]\nasync fn round_trips() {}\n",
                "#[test]\nfn a_plain_one() {}\n",
            ),
            "multicast_host_roundtrip.rs",
        ),
        Vec::new(),
    )];
    let mc: [Plane; 1] = [("UdpMulticast", Hosts::ALL, &["multicast_host_roundtrip"])];
    let mut pfiles = files.clone();
    pfiles.insert("multicast_host_roundtrip".to_string(), witness.clone());
    let mfeats = set(&["transport-multicast", "locator-iface"]);
    expect!(
        f,
        "a plane counts its ignored tests",
        tests_of(&witness, "macos", &mfeats, true),
        ["round_trips"]
    );
    expect!(
        f,
        "and not the plain one",
        tests_of(&witness, "macos", &mfeats, false),
        ["a_plain_one"]
    );
    let (leg, got) = leg_of("macos", &served, &pfiles, &ev, &[], &mc);
    expect!(
        f,
        "the plane joins the macos leg",
        (
            leg.targets.clone(),
            leg.ignored.clone(),
            leg.features[RUNTIME].clone(),
            got
        ),
        (
            strings(&["serial_link_e2e", "multicast_host_roundtrip"]),
            set(&["multicast_host_roundtrip"]),
            set(&[
                "locator-iface",
                "transport-link-serial",
                "transport-multicast"
            ]),
            Vec::<String>::new()
        )
    );
    let has = |cmd: Vec<String>, word: &str| cmd.iter().any(|c| c == word);
    expect!(
        f,
        "only the plane runs --ignored",
        (
            has(
                leg_target_command(&leg, "multicast_host_roundtrip"),
                "--ignored"
            ),
            has(leg_target_command(&leg, "serial_link_e2e"), "--ignored")
        ),
        (true, false)
    );
    expect!(
        f,
        "the plane is built with the leg",
        has(
            leg_build_commands(&leg).concat(),
            "multicast_host_roundtrip"
        ),
        true
    );
    let no_optin: Files = vec![(
        fixture(
            "#![cfg(all(feature = \"transport-multicast\", feature = \"locator-iface\"))]\n#[test]\nfn plain() {}\n",
            "multicast_host_roundtrip.rs",
        ),
        Vec::new(),
    )];
    let mut plain_files = pfiles.clone();
    plain_files.insert("multicast_host_roundtrip".to_string(), no_optin);
    let (_, got) = leg_of("macos", &served, &plain_files, &ev, &[], &mc);
    refused(f, "a plane with no opt-in test", &got, "selects NO opt-in");
    let (_, got) = leg_of("macos", &served, &files, &ev, &[], &mc);
    refused(
        f,
        "a plane target that does not exist",
        &got,
        "no tests/multicast_host_roundtrip.rs",
    );
    let linux_only: [Plane; 1] = [(
        "UdpMulticast",
        Hosts::of(&["linux"]),
        &["multicast_host_roundtrip"],
    )];
    let (leg, got) = leg_of("macos", &served, &pfiles, &ev, &[], &linux_only);
    expect!(
        f,
        "a plane another host owes is not this host's",
        (
            leg.targets.iter().any(|t| t == "multicast_host_roundtrip"),
            got
        ),
        (false, Vec::<String>::new())
    );

    selftest_named_tests(f, &files);

    let plan = Leg {
        host: "macos".to_string(),
        targets: strings(&["a_e2e", "b_e2e"]),
        features: BTreeMap::from([(RUNTIME.to_string(), set(&["f2", "f1"]))]),
        ..Leg::default()
    };
    expect!(
        f,
        "one build covers every target",
        leg_build_commands(&plan),
        [strings(&[
            "cargo",
            "test",
            "--no-run",
            "-p",
            RUNTIME,
            "--features",
            "f1,f2",
            "--test",
            "a_e2e",
            "--test",
            "b_e2e",
        ])]
    );
    expect!(
        f,
        "a target runs alone, uncaptured, on the build's features",
        leg_target_command(&plan, "b_e2e"),
        strings(&[
            "cargo",
            "test",
            "-p",
            RUNTIME,
            "--features",
            "f1,f2",
            "--test",
            "b_e2e",
            "--",
            "--nocapture",
        ])
    );
}

/// One run of `interop_findings` over the selftest's arm-5 tables, each overridable.
struct Arm5<'a> {
    served: BTreeMap<String, Hosts>,
    on: BTreeMap<String, BTreeSet<String>>,
    every: BTreeSet<String>,
    wf: String,
    default: Option<BTreeSet<String>>,
    inter: Vec<(&'a str, &'a str)>,
    gaps: Vec<Omission<'a>>,
    promoted: Vec<Promotion<'a>>,
    data: Vec<(&'a str, &'a str)>,
    data_promoted: Vec<Promotion<'a>>,
}

impl Arm5<'_> {
    fn findings(&self) -> Vec<String> {
        let tables = Interop {
            interop: &self.inter,
            gaps: &self.gaps,
            promoted: &self.promoted,
            data: &self.data,
            data_promoted: &self.data_promoted,
        };
        interop_findings(
            &self.served,
            &self.on,
            &self.every,
            &self.wf,
            self.default.as_ref(),
            &tables,
        )
    }
}

/// Arm 5: the router interop a host owes.
fn selftest_interop(f: &mut Vec<String>) {
    let t_tcp = "wz_client_reaches_established_against_a_stock_zenohd_on_this_host";
    let t_ws = "wz_client_reaches_established_against_a_stock_zenohd_over_ws_on_this_host";
    let t_ur =
        "wz_client_reaches_established_against_a_stock_zenohd_over_udp_reliable_on_this_host";
    let t_us = "wz_client_reaches_established_against_a_stock_zenohd_over_unixsock_on_this_host";
    expect!(
        f,
        "tcp has no link in its name",
        scheme_of(t_tcp),
        None::<String>
    );
    expect!(
        f,
        "a link's underscore is the scheme's hyphen",
        scheme_of(t_ur),
        Some("udp-reliable".to_string())
    );
    expect!(
        f,
        "reliable udp is not plain udp",
        scheme_of(t_ur).as_deref() == Some("udp"),
        false
    );
    let wf = format!(
        "x\n  links=\"ws udp udp-reliable\"\n  if mac; then\n    links=\"$links unixsock\"\n  fi\n  --exact {t_tcp}\n"
    );
    expect!(
        f,
        "the workflow runs tcp by name",
        workflow_runs(t_tcp, &wf),
        true
    );
    expect!(
        f,
        "the workflow runs a link by its token",
        workflow_runs(t_ur, &wf),
        true
    );
    expect!(
        f,
        "a token is whole, not a prefix",
        workflow_runs(t_ur, "links=\"ws udp\""),
        false
    );
    expect!(
        f,
        "udp is not run because udp-reliable is",
        workflow_runs(
            "wz_client_reaches_established_against_a_stock_zenohd_over_udp_on_this_host",
            "links=\"ws udp-reliable\""
        ),
        false
    );
    expect!(
        f,
        "a link nothing names is not run",
        workflow_runs(t_ws, "links=\"udp\""),
        false
    );
    expect!(
        f,
        "the tcp test is not run by a links list",
        workflow_runs(t_tcp, "links=\"ws\""),
        false
    );

    let d_tcp = format!("{DATA_STEM}tcp_on_this_host");
    let d_ws = format!("{DATA_STEM}ws_on_this_host");
    let d_us = format!("{DATA_STEM}unixsock_on_this_host");
    let d_ur = format!("{DATA_STEM}udp_reliable_on_this_host");
    expect!(
        f,
        "a data test's scheme is read as a handshake test's is",
        (scheme_of(&d_tcp), scheme_of(&d_ur)),
        (Some("tcp".to_string()), Some("udp-reliable".to_string()))
    );
    let wfd = format!(
        "links=\"ws udp-reliable\"\n  for s in tcp $links; do --exact \"{DATA_STEM}${{s}}_on_this_host\"; done\n"
    );
    expect!(
        f,
        "the data loop covers tcp without a links token",
        workflow_runs_data(&d_tcp, &wfd),
        true
    );
    expect!(
        f,
        "the data loop covers a link by its token",
        workflow_runs_data(&d_ur, &wfd),
        true
    );
    expect!(
        f,
        "a link no links list names has no data run",
        workflow_runs_data(&d_us, &wfd),
        false
    );
    expect!(
        f,
        "no data stem, no data run",
        workflow_runs_data(&d_tcp, "links=\"ws\"\n"),
        false
    );

    let served5 = hosts_map(&[
        ("Tcp", Hosts::ALL),
        ("Ws", Hosts::ALL),
        ("Serial", Hosts::ALL),
        ("UnixsockStream", Hosts::UNIX),
    ]);
    let inter5 = vec![("Tcp", t_tcp), ("Ws", t_ws), ("UnixsockStream", t_us)];
    let data5 = vec![
        ("Tcp", d_tcp.as_str()),
        ("Ws", d_ws.as_str()),
        ("UnixsockStream", d_us.as_str()),
    ];
    let gaps5: Vec<Omission> = vec![
        (("Serial", "macos"), (ROUTER_OMITS, "x")),
        (("Serial", "windows"), (ROUTER_OMITS, "x")),
    ];
    let on5: BTreeMap<String, BTreeSet<String>> = [
        (
            "macos".to_string(),
            set(&[t_tcp, t_ws, t_us, &d_tcp, &d_ws, &d_us]),
        ),
        ("windows".to_string(), set(&[t_tcp, t_ws, &d_tcp, &d_ws])),
    ]
    .into();
    let all5 = set(&[t_tcp, t_ws, t_us, &d_tcp, &d_ws, &d_us]);
    let wf5 = format!(
        "links=\"ws unixsock\"\n--exact {t_tcp}\nfor s in tcp $links; do --exact \"{DATA_STEM}${{s}}_on_this_host\"; done\n"
    );
    let default5 = set(&["Tcp", "Ws", "UnixsockStream"]);
    let base = || Arm5 {
        served: served5.clone(),
        on: on5.clone(),
        every: all5.clone(),
        wf: wf5.clone(),
        default: Some(default5.clone()),
        inter: inter5.clone(),
        gaps: gaps5.clone(),
        promoted: Vec::new(),
        data: data5.clone(),
        data_promoted: Vec::new(),
    };
    let none = Vec::<String>::new();
    expect!(
        f,
        "a consistent interop arm is green",
        base().findings(),
        none.clone()
    );
    expect!(
        f,
        "it is also green with no upstream checkout",
        Arm5 {
            default: None,
            ..base()
        }
        .findings(),
        none.clone()
    );
    let cases: Vec<(&str, Arm5, &str)> = vec![
        (
            "a link nothing dials",
            Arm5 {
                inter: vec![("Tcp", t_tcp), ("UnixsockStream", t_us)],
                ..base()
            },
            "nothing dials a stock router over it",
        ),
        (
            "an unserved gap row",
            Arm5 {
                gaps: merged(&gaps5, &[(("Vsock", "macos"), (ROUTER_OMITS, "x"))]),
                ..base()
            },
            "which wz does not serve",
        ),
        (
            "a gap on a link that is dialed",
            Arm5 {
                gaps: merged(&gaps5, &[(("Ws", "macos"), (ROUTER_OMITS, "x"))]),
                ..base()
            },
            "the gap is closed",
        ),
        (
            "a gap whose reason is unknown",
            Arm5 {
                gaps: merged(&gaps5, &[(("Serial", "macos"), ("because", "x"))]),
                ..base()
            },
            "none this gate knows",
        ),
        (
            "router-omits is false when the pin carries the link",
            Arm5 {
                default: Some(set(&["Tcp", "Ws", "UnixsockStream", "Serial"])),
                ..base()
            },
            "build the row",
        ),
        (
            "a dialed link the router omits",
            Arm5 {
                default: Some(set(&["Tcp", "UnixsockStream"])),
                ..base()
            },
            "cannot pass",
        ),
        (
            "a test that does not compile on the host",
            Arm5 {
                on: merged_on(&on5, "windows", set(&[t_tcp])),
                ..base()
            },
            "no opt-in test of that name that compiles on windows",
        ),
        (
            "a test the workflow never runs",
            Arm5 {
                wf: format!("links=\"ws\"\n--exact {t_tcp}"),
                ..base()
            },
            "never runs it",
        ),
        (
            "a test the table does not name",
            Arm5 {
                every: all5
                    .iter()
                    .cloned()
                    .chain(["stray_on_this_host".to_string()])
                    .collect(),
                ..base()
            },
            "names it for no link",
        ),
        (
            "a table name with no test",
            Arm5 {
                every: set(&[t_tcp, t_ws]),
                ..base()
            },
            "no host-interop test has that name",
        ),
        (
            "a table kind wz does not serve",
            Arm5 {
                inter: merged(&inter5, &[("Vsock", t_ws)]),
                ..base()
            },
            "not a link wz serves",
        ),
        (
            "promotion with one run twice",
            Arm5 {
                promoted: vec![(("Tcp", "macos"), (101, 101))],
                ..base()
            },
            "two DISTINCT hosted run ids",
        ),
        (
            "promotion with a non-run",
            Arm5 {
                promoted: vec![(("Tcp", "macos"), (101, 0))],
                ..base()
            },
            "two DISTINCT hosted run ids",
        ),
        (
            "promotion newest first",
            Arm5 {
                promoted: vec![(("Tcp", "macos"), (102, 101))],
                ..base()
            },
            "oldest first",
        ),
        (
            "promotion of a link with no test",
            Arm5 {
                promoted: vec![(("Serial", "macos"), (101, 102))],
                ..base()
            },
            "no interop test there",
        ),
        (
            "promotion on a host that does not serve it",
            Arm5 {
                promoted: vec![(("UnixsockStream", "windows"), (101, 102))],
                ..base()
            },
            "no interop test there",
        ),
        (
            "a dialed link with no data row",
            Arm5 {
                data: vec![("Tcp", d_tcp.as_str()), ("Ws", d_ws.as_str())],
                ..base()
            },
            "INTEROP_DATA has no row",
        ),
        (
            "a data row for a link nothing dials",
            Arm5 {
                data: merged(&data5, &[("Vsock", d_ws.as_str())]),
                ..base()
            },
            "which INTEROP does not dial",
        ),
        (
            "a data test that does not compile on the host",
            Arm5 {
                on: merged_on(&on5, "windows", set(&[t_tcp, t_ws, &d_tcp])),
                ..base()
            },
            "INTEROP_DATA names",
        ),
        (
            "a data test the workflow never runs",
            Arm5 {
                wf: format!("links=\"ws unixsock\"\n--exact {t_tcp}\n"),
                ..base()
            },
            "is Ws's data test and the `interop` job",
        ),
        (
            "a data row whose test does not exist",
            Arm5 {
                every: set(&[t_tcp, t_ws, t_us, &d_tcp, &d_ws]),
                ..base()
            },
            "no host-interop test has that name",
        ),
        (
            "a data test the tables do not name",
            Arm5 {
                data: vec![("Tcp", d_tcp.as_str()), ("Ws", d_ws.as_str())],
                every: all5.clone(),
                ..base()
            },
            "names it for no link",
        ),
        (
            "a data promotion with one run twice",
            Arm5 {
                data_promoted: vec![(("Tcp", "macos"), (201, 201))],
                ..base()
            },
            "INTEROP_DATA_PROMOTED (Tcp, macos) needs two DISTINCT",
        ),
        (
            "a data promotion newest first",
            Arm5 {
                data_promoted: vec![(("Tcp", "macos"), (202, 201))],
                ..base()
            },
            "INTEROP_DATA_PROMOTED (Tcp, macos) lists its runs newest first",
        ),
        (
            "a data promotion with no data row",
            Arm5 {
                data_promoted: vec![(("Serial", "macos"), (201, 202))],
                ..base()
            },
            "INTEROP_DATA_PROMOTED names (Serial, macos)",
        ),
        (
            "a data promotion on a host that does not serve it",
            Arm5 {
                data_promoted: vec![(("UnixsockStream", "windows"), (201, 202))],
                ..base()
            },
            "INTEROP_DATA_PROMOTED names (UnixsockStream, windows)",
        ),
    ];
    for (label, arm, needle) in &cases {
        refused(f, label, &arm.findings(), needle);
    }
    let good: Vec<Promotion> = vec![(("Tcp", "macos"), (101, 102))];
    expect!(
        f,
        "promotion with two distinct ordered runs is green",
        Arm5 {
            promoted: good.clone(),
            ..base()
        }
        .findings(),
        none.clone()
    );
    expect!(
        f,
        "a promoted data row with two ordered runs is green",
        Arm5 {
            data_promoted: vec![(("Tcp", "macos"), (201, 202))],
            ..base()
        }
        .findings(),
        none.clone()
    );

    let target_of: BTreeMap<String, String> = [
        (t_tcp.to_string(), "a".to_string()),
        (t_ws.to_string(), "b".to_string()),
    ]
    .into();
    let both_promoted: Vec<Promotion> = vec![(("Ws", "macos"), (1, 2)), (("Tcp", "macos"), (1, 2))];
    let tables = |promoted: &'_ [Promotion<'_>]| -> Vec<(String, String)> {
        let t = Interop {
            interop: &inter5,
            gaps: &[],
            promoted,
            data: &[],
            data_promoted: &[],
        };
        promoted_tests("macos", &t, &target_of)
    };
    expect!(
        f,
        "the gated list is the promoted tests, with their targets, in kind order",
        tables(&both_promoted),
        vec![
            ("a".to_string(), t_tcp.to_string()),
            ("b".to_string(), t_ws.to_string())
        ]
    );
    let windows_table = Interop {
        interop: &inter5,
        gaps: &[],
        promoted: &good,
        data: &[],
        data_promoted: &[],
    };
    let tcp_target: BTreeMap<String, String> = [(t_tcp.to_string(), "a".to_string())].into();
    expect!(
        f,
        "another host's promotion is not this host's",
        promoted_tests("windows", &windows_table, &tcp_target),
        Vec::<(String, String)>::new()
    );
    let with_data_targets: BTreeMap<String, String> = [
        (t_tcp.to_string(), "a".to_string()),
        (d_tcp.clone(), "c".to_string()),
        (d_ws.clone(), "d".to_string()),
    ]
    .into();
    let tcp_promoted: Vec<Promotion> = vec![(("Tcp", "macos"), (1, 2))];
    let data_table = Interop {
        interop: &inter5,
        gaps: &[],
        promoted: &tcp_promoted,
        data: &data5,
        data_promoted: &both_promoted,
    };
    expect!(
        f,
        "the data rows follow the handshake rows in the gated list",
        promoted_tests("macos", &data_table, &with_data_targets),
        vec![
            ("a".to_string(), t_tcp.to_string()),
            ("c".to_string(), d_tcp.clone()),
            ("d".to_string(), d_ws.clone()),
        ]
    );
    let summary_table = Interop {
        interop: &inter5,
        gaps: &gaps5,
        promoted: &both_promoted,
        data: &[],
        data_promoted: &[],
    };
    expect!(
        f,
        "the summary counts owed, gated and observed rows and names the omitted links",
        interop_summary(&served5, &summary_table, false),
        [
            "interop macos: 3 owed, 2 gated, 1 observed (UnixsockStream); router omits Serial",
            "interop windows: 2 owed, 0 gated, 2 observed (Tcp, Ws); router omits Serial",
        ]
    );
    let data_summary = Interop {
        interop: &inter5,
        gaps: &gaps5,
        promoted: &tcp_promoted,
        data: &data5,
        data_promoted: &tcp_promoted,
    };
    expect!(
        f,
        "the summary adds the data plane's owed and gated counts when it is asked",
        interop_summary(&served5, &data_summary, true),
        [
            "interop macos: 3 owed, 1 gated, 2 observed (UnixsockStream, Ws); router omits Serial; data plane: 3 owed, 1 gated, 2 observed",
            "interop windows: 2 owed, 0 gated, 2 observed (Tcp, Ws); router omits Serial; data plane: 2 owed, 0 gated, 2 observed",
        ]
    );
    let tcp_only = [("Tcp", t_tcp)];
    let everywhere: Vec<Promotion> = vec![(("Tcp", "macos"), (1, 2)), (("Tcp", "windows"), (1, 2))];
    let full = Interop {
        interop: &tcp_only,
        gaps: &[],
        promoted: &everywhere,
        data: &[],
        data_promoted: &[],
    };
    expect!(
        f,
        "a fully gated host says so",
        interop_summary(&hosts_map(&[("Tcp", Hosts::ALL)]), &full, false),
        [
            "interop macos: 1 owed, 1 gated, none observed only",
            "interop windows: 1 owed, 1 gated, none observed only",
        ]
    );

    let gate_ok = concat!(
        "jobs:\n    steps:\n      - name: observe\n        continue-on-error: true\n        run: cargo test x\n",
        "      - name: gate\n        run: |\n          python m.py --promoted \"$h\"\n          cargo test -- --ignored --exact t\n",
    );
    expect!(
        f,
        "a promoted row with a step that can fail is green",
        gate_step_findings(gate_ok, good.len()),
        none.clone()
    );
    expect!(
        f,
        "no promotion needs no gating step",
        gate_step_findings("nothing here", 0),
        none.clone()
    );
    refused(
        f,
        "a promoted row with no step that asks for the list",
        &gate_step_findings(
            "      - name: observe\n        run: cargo test\n",
            good.len(),
        ),
        "nothing gates them",
    );
    refused(
        f,
        "a promoted row whose step is continue-on-error",
        &gate_step_findings(
            &gate_ok.replace(
                "      - name: gate\n",
                "      - name: gate\n        continue-on-error: true\n",
            ),
            good.len(),
        ),
        "an observation, not a gate",
    );
    refused(
        f,
        "a gating step that does not run the opt-in tests",
        &gate_step_findings(&gate_ok.replace("--ignored", ""), good.len()),
        "does not run `cargo test",
    );
    let commented = "      # prints --promoted HOST\n      - name: gate\n        run: |\n          python m.py --promoted h\n          cargo test -- --ignored\n";
    expect!(
        f,
        "a comment naming the flag does not move the step's boundary",
        gate_step_findings(
            &format!("      - name: before\n        run: x\n{commented}"),
            good.len()
        ),
        none.clone()
    );
    let manifest = concat!(
        "[features]\nauth = []\ndefault = [\n  \"transport_tcp\",\n  \"transport_quic_datagram\",\n",
        "  \"transport_unixsock-stream\",\n  \"transport_udp\",\n  \"transport_dtls\",\n]\n",
        "unstable = []\n[dependencies]\n",
    );
    // `transport_dtls` is no upstream feature; a kind of wz's own is never read as served.
    expect!(
        f,
        "the router's default links are read from the pin, hyphen or underscore",
        router_default_kinds(Some(manifest)),
        Some(set(&[
            "Tcp",
            "QuicDatagram",
            "UnixsockStream",
            "Udp",
            "UdpReliable"
        ]))
    );
    expect!(
        f,
        "a manifest with no feature list is unreadable, not empty",
        router_default_kinds(Some("[package]\nname = 'x'\n")),
        None::<BTreeSet<String>>
    );
    expect!(
        f,
        "no manifest is unreadable, not empty",
        router_default_kinds(None),
        None::<BTreeSet<String>>
    );
}

/// `{**on5, host: tests}`.
fn merged_on(
    on: &BTreeMap<String, BTreeSet<String>>,
    host: &str,
    tests: BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut out = on.clone();
    out.insert(host.to_string(), tests);
    out
}

/// Every case of the script's selftest this port carries (difference 1 names the rest): what
/// failed, empty when none did.
pub fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    selftest_reading(&mut failures);
    selftest_matrix(&mut failures);
    selftest_sites(&mut failures);
    selftest_legs(&mut failures);
    selftest_host_witnesses(&mut failures);
    selftest_interop(&mut failures);
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "platform_surface_matrix");
    }

    fn none(run: fn(&mut Vec<String>)) {
        let mut failures = Vec::new();
        run(&mut failures);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn platform_surface_matrix_reads_predicates_masks_and_spans() {
        none(selftest_reading);
    }

    #[test]
    fn platform_surface_matrix_grades_the_serve_matrix_both_ways() {
        none(selftest_matrix);
    }

    #[test]
    fn platform_surface_matrix_holds_a_restricted_feature_inert_where_unserved() {
        none(selftest_sites);
    }

    #[test]
    fn platform_surface_matrix_derives_each_leg_and_its_commands() {
        none(selftest_legs);
    }

    #[test]
    fn platform_surface_matrix_reads_a_librarys_tests_and_a_hosts_own() {
        none(selftest_host_witnesses);
    }

    #[test]
    fn platform_surface_matrix_grades_the_interop_a_host_owes() {
        none(selftest_interop);
    }

    #[test]
    fn platform_surface_matrix_selftest_prints_the_scripts_line() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--selftest".to_string()]);
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (0, "  platform-surface-matrix selftest: OK\n")
        );
    }

    #[test]
    fn platform_surface_matrix_refuses_the_driving_mode_and_bad_arguments() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let run = |argv: &[&str]| {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            GATE.main(&cx, &argv)
        };
        let driven = run(&["--run", "macos"]);
        assert_eq!(
            (driven.code, driven.stderr.as_str()),
            (
                2,
                "platform_surface_matrix.py: error: --run is served by \
                 scripts/lib/platform_surface_matrix.py\n"
            )
        );
        let only = run(&["--check", "--only", "a"]);
        assert_eq!(only.code, 2);
        assert!(only
            .stderr
            .ends_with("error: --only narrows a run; it needs --run HOST\n"));
        let empty = run(&["--run", "macos", "--only", ","]);
        assert!(empty.stderr.ends_with("error: --only named no target\n"));
        let neither = run(&[]);
        assert_eq!(neither.code, 2);
        assert!(neither.stderr.contains(
            "error: one of the arguments --check --selftest --legs --run --promoted is required"
        ));
    }

    #[test]
    fn platform_surface_matrix_masks_by_code_point_and_keeps_byte_offsets() {
        let text = "let s = \"é#[cfg(unix)]\"; // ü\nfn f() {}\n";
        let masked = mask(text, true);
        assert_eq!(masked.len(), text.len());
        assert!(!masked.contains("cfg"));
        assert_eq!(masked.find("fn f"), text.find("fn f"));
        assert_eq!(
            parse_cfg("all(feature = \"é\", @)", 0).err(),
            Some(CfgError::Value(
                "unreadable cfg predicate at offset 18".to_string()
            ))
        );
    }
}
