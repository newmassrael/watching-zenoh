// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an open asks of the operating system: the configuration-aware half of the device
//! requirement (docs/target-build-contract.md T9), for every ABI, engine and executable.
//!
//! A manifest's `requires` and `may_require` bound every run of a BUILD. A configuration narrows
//! them: a node told to dial `tcp/192.0.2.1:7447` and nothing else needs a TCP socket and no name
//! resolution, one told to dial `tcp/router.lan:7447` needs both. Each reader of a configuration
//! (the zenoh-c open plan, the pico C ABI, the demo's sessions document) reads it into
//! [`OpenFacts`], the same reading its open acts on, and [`device_requires`] answers from it, so
//! the answer cannot read a configuration differently from the open. A reader whose open reads an
//! endpoint's text with a grammar of its own (the pico C ABI on the cooperative engine) hands each
//! endpoint, read with that grammar, to a [`RequirementReader`] as its open reads it, so no second
//! grammar judges what the open has already judged, and writes the [`Requirement`] it answers.
//!
//! The two sets keep the manifest's meanings. `requires` is what the open cannot go on without:
//! the engine's threads and entropy, each file the run reads and cannot go on without, each
//! endpoint the open fails without (a listener or a group whose bind fails the open, the facilities
//! EVERY dial target needs when a failed dial fails it, since one success suffices), and the group
//! scouting of an open that has no other way to a node. `may_require` is everything else a run of
//! the configuration may ask for. `requires` is a lower bound as the manifest's is: an
//! intersection over the dial targets is below "at least one" and below "all of them" alike.
//!
//! An endpoint of a scheme no facility names (serial, vsock) makes `may_require` UNKNOWN (`None`)
//! with the reason in `unknown`, never a guess.
//!
//! [`FACILITIES`] is the vocabulary of `scripts/lib/wz_config.py` (`OS_FACILITIES`), and
//! [`ENGINE`] its `[os] always`; `wz_config.py --check` holds both to the declaration.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::locator::{parse_any_locator, AnyLocator, Proto};

/// The facility vocabulary, in `OS_FACILITIES`' order.
pub const FACILITIES: [&str; 11] = [
    "threads",
    "sockets-tcp",
    "sockets-udp",
    "multicast",
    "raw-ethernet",
    "unix-sockets",
    "filesystem",
    "entropy",
    "wall-clock",
    "interface-list",
    "name-resolution",
];

/// What the engine itself asks of every run, whatever the configuration: its threads and the
/// entropy every handshake draws (the `[os] always` of `deploy/wz-config.toml`).
pub const ENGINE: [&str; 2] = ["threads", "entropy"];

/// The vocabulary's words in sorted order: bit `i` of [`Facilities`] is the word at `i`.
const SORTED: [&str; 11] = [
    "entropy",
    "filesystem",
    "interface-list",
    "multicast",
    "name-resolution",
    "raw-ethernet",
    "sockets-tcp",
    "sockets-udp",
    "threads",
    "unix-sockets",
    "wall-clock",
];

/// A set of the vocabulary's facilities, one bit per word. The bits follow the words' sorted
/// order, so the set's walk from its lowest bit lists them sorted, as the manifest's lists are,
/// and a set is a word that is copied, joined and met with no ordered map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Facilities(u16);

impl Facilities {
    const NONE: Self = Self(0);
    const ENTROPY: Self = Self(0x001);
    const FILESYSTEM: Self = Self(0x002);
    const INTERFACE_LIST: Self = Self(0x004);
    const MULTICAST: Self = Self(0x008);
    const NAME_RESOLUTION: Self = Self(0x010);
    const RAW_ETHERNET: Self = Self(0x020);
    const SOCKETS_TCP: Self = Self(0x040);
    const SOCKETS_UDP: Self = Self(0x080);
    const THREADS: Self = Self(0x100);
    const UNIX_SOCKETS: Self = Self(0x200);
    const WALL_CLOCK: Self = Self(0x400);
    /// [`ENGINE`] as a set, so no answer matches words against the vocabulary.
    const ENGINE: Self = Self::ENTROPY.with(Self::THREADS);

    /// The set of those of `words` the vocabulary has.
    #[cfg(test)]
    fn named(words: &[&str]) -> Self {
        SORTED
            .iter()
            .zip(0u32..)
            .filter(|(word, _)| words.contains(*word))
            .fold(Self::NONE, |set, (_, bit)| {
                set.with(Self(1u16.wrapping_shl(bit)))
            })
    }

    /// This set and `other`.
    const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// What this set and `other` both hold.
    const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// This set without what `other` holds.
    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The words of the set, sorted.
    fn words(self) -> impl Iterator<Item = &'static str> {
        SORTED
            .iter()
            .zip(0u32..)
            .filter(move |(_, bit)| self.0.wrapping_shr(*bit) & 1 != 0)
            .map(|(word, _)| *word)
    }
}

/// How an open uses multicast scouting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scouting {
    /// It does not scout.
    Off,
    /// It scouts beside the endpoints it was told of, or answers others' scouts.
    Beside,
    /// It has no other way to a node: a scout that finds nobody fails the open.
    OnlyWay,
}

/// What an open does, as each reader reads it from its configuration.
#[derive(Clone, Debug)]
pub struct OpenFacts<'a> {
    /// The endpoints dialled.
    pub connect: &'a [String],
    /// Whether a dial that reaches none of them fails the open.
    pub dial_must_succeed: bool,
    /// The unicast endpoints bound.
    pub listen: &'a [String],
    /// The multicast groups joined.
    pub groups: Vec<&'a str>,
    /// Whether an endpoint or group that cannot be bound fails the open.
    pub bind_must_succeed: bool,
    /// How the open scouts.
    pub scouting: Scouting,
    /// Whether the run reads a file it cannot go on without: certificate or credential material
    /// named by path, or the configuration document itself.
    pub reads_files: bool,
    /// Whether the run reads the calendar time besides its links: a session that stamps what it
    /// publishes, a program that stamps its log lines.
    pub reads_calendar: bool,
}

/// One configuration's device requirement, in the manifest's terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRequires {
    /// What every run of the configuration asks for and cannot go on without, sorted.
    pub requires: Vec<&'static str>,
    /// The rest of what a run may ask for, sorted, or `None` when part of it has no name.
    pub may_require: Option<Vec<&'static str>>,
    /// Why `may_require` is unknown, one reason per endpoint; empty when it is known.
    pub unknown: Vec<String>,
}

impl DeviceRequires {
    /// The requirement of a run that is all of `parts`, each of which must run (the sessions of
    /// one program, each a part the program reports failed without): what any part cannot go on
    /// without, and the rest any part may ask for; unknown when any part's is.
    pub fn all_of(parts: &[DeviceRequires]) -> DeviceRequires {
        let mut requires: BTreeSet<&'static str> = ENGINE.into_iter().collect();
        let mut may: BTreeSet<&'static str> = BTreeSet::new();
        let mut unknown: Vec<String> = Vec::new();
        for part in parts {
            requires.extend(part.requires.iter().copied());
            may.extend(part.may_require.iter().flatten().copied());
            unknown.extend(part.unknown.iter().cloned());
        }
        may.retain(|facility| !requires.contains(facility));
        let known = parts.iter().all(|part| part.may_require.is_some());
        DeviceRequires {
            requires: requires.into_iter().collect(),
            may_require: known.then(|| may.into_iter().collect()),
            unknown,
        }
    }

    /// The requirement as one JSON object with the manifest's keys and `unknown`.
    pub fn to_json(&self) -> String {
        write_json(
            self.requires.iter().copied(),
            self.may_require.as_ref().map(|may| may.iter().copied()),
            &self.unknown,
        )
    }
}

impl From<Requirement> for DeviceRequires {
    fn from(requirement: Requirement) -> Self {
        DeviceRequires {
            requires: requirement.requires.words().collect(),
            may_require: requirement.may.map(|may| may.words().collect()),
            unknown: requirement.unknown,
        }
    }
}

/// One configuration's device requirement as the sets of the vocabulary it names, the answer a
/// [`RequirementReader`] gives; [`DeviceRequires`] is the same answer as lists of words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    requires: Facilities,
    /// Never holding what `requires` holds; `None` when part of it has no name.
    may: Option<Facilities>,
    unknown: Vec<String>,
}

impl Requirement {
    /// The requirement as the JSON object [`DeviceRequires::to_json`] writes for its words.
    pub fn to_json(&self) -> String {
        write_json(
            self.requires.words(),
            self.may.map(Facilities::words),
            &self.unknown,
        )
    }
}

/// The one writer of a requirement's JSON object, from its sorted words, whether a reader holds
/// them as sets or as lists.
fn write_json<'w>(
    requires: impl Iterator<Item = &'w str>,
    may: Option<impl Iterator<Item = &'w str>>,
    unknown: &[String],
) -> String {
    let mut out = String::from("{\"requires\": ");
    push_words(&mut out, requires);
    out.push_str(", \"may_require\": ");
    match may {
        Some(may) => push_words(&mut out, may),
        None => out.push_str("null"),
    }
    out.push_str(", \"unknown\": [");
    for (at, reason) in unknown.iter().enumerate() {
        if at > 0 {
            out.push_str(", ");
        }
        push_json_string(&mut out, reason);
    }
    out.push_str("]}");
    out
}

/// `words` as a JSON array of strings; a word of the vocabulary needs no escape.
fn push_words<'w>(out: &mut String, words: impl Iterator<Item = &'w str>) {
    out.push('[');
    for (at, word) in words.enumerate() {
        if at > 0 {
            out.push_str(", ");
        }
        out.push('"');
        out.push_str(word);
        out.push('"');
    }
    out.push(']');
}

/// `text` as a JSON string: a quote, a backslash and a control character escaped.
fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    let mut rest = text;
    // Each byte escaped is an ASCII one, so the text on either side of it is whole characters,
    // and the run up to it is copied whole.
    while let Some((run, escaped)) = rest
        .bytes()
        .position(|byte| matches!(byte, b'"' | b'\\' | 0..=0x1f))
        .and_then(|at| rest.split_at_checked(at))
    {
        out.push_str(run);
        out.push_str(escape_of(
            escaped.as_bytes().first().copied().unwrap_or_default(),
        ));
        rest = escaped.get(1..).unwrap_or_default();
    }
    out.push_str(rest);
    out.push('"');
}

/// Each control character's escape in a JSON string, in the order of their codes: six bytes each.
const CONTROL_ESCAPES: &str = concat!(
    "\\u0000\\u0001\\u0002\\u0003\\u0004\\u0005\\u0006\\u0007",
    "\\u0008\\u0009\\u000a\\u000b\\u000c\\u000d\\u000e\\u000f",
    "\\u0010\\u0011\\u0012\\u0013\\u0014\\u0015\\u0016\\u0017",
    "\\u0018\\u0019\\u001a\\u001b\\u001c\\u001d\\u001e\\u001f",
);

/// What a JSON string holds for `byte`, one a string must escape: a quote, a backslash or a
/// control character.
fn escape_of(byte: u8) -> &'static str {
    match byte {
        b'"' => "\\\"",
        b'\\' => "\\\\",
        control => {
            let at = usize::from(control).saturating_mul(6);
            CONTROL_ESCAPES
                .get(at..at.saturating_add(6))
                .unwrap_or_default()
        }
    }
}

/// `endpoint` and the reason after it.
fn reason_of(endpoint: &str, why: &str) -> String {
    let mut out = String::with_capacity(endpoint.len().saturating_add(why.len()));
    out.push_str(endpoint);
    out.push_str(why);
    out
}

/// What one endpoint is, as the open that dials, binds or joins it reads it: the facts of it the
/// facility vocabulary answers from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// An IP link of `proto`, to a host name the resolver turns into an address when `named`.
    Ip {
        /// The protocol of the link.
        proto: Proto,
        /// Whether the address is a host name rather than an address.
        named: bool,
    },
    /// pico's raw Ethernet transport, a link-layer socket on the interface the locator names.
    RawEthernet,
    /// A Unix domain socket.
    UnixSocket,
    /// A pair of named pipes, made and opened by their paths.
    UnixPipe,
}

/// One endpoint as its reader read it: what it is, or why what it asks has no name in the
/// vocabulary.
pub type EndpointReading = Result<Endpoint, String>;

/// What one endpoint asks for: `strict`, without which its link cannot be made, and `loose`, which
/// its link may ask for and goes on without.
#[derive(Clone, Copy, Default)]
struct EndpointNeeds {
    strict: Facilities,
    loose: Facilities,
}

/// The socket an IP link of `proto` opens, and what its link may ask besides.
fn ip_link(proto: Proto) -> EndpointNeeds {
    let strict = match proto {
        Proto::Tcp | Proto::Tls | Proto::Ws => Facilities::SOCKETS_TCP,
        Proto::Udp | Proto::Quic | Proto::QuicDatagram | Proto::UdpReliable => {
            Facilities::SOCKETS_UDP
        }
    };
    // Every IP link reads the interfaces its local address sits on, for the access-control
    // subject, and goes on with an indeterminate set when it cannot. An `#iface=` asks nothing
    // stricter: a unicast link hands the name to the kernel (`SO_BINDTODEVICE`) and lists nothing,
    // and a group looks a named interface up in the listing but, when the listing cannot be made,
    // joins on the kernel's default interface and goes on (`wz-host-net`'s
    // `multicast_iface_selector_v4` and `_v6`).
    let mut loose = Facilities::INTERFACE_LIST;
    // The certificate-bearing links check a peer certificate's validity against the calendar.
    if matches!(proto, Proto::Tls | Proto::Quic | Proto::QuicDatagram) {
        loose = loose.with(Facilities::WALL_CLOCK);
    }
    EndpointNeeds { strict, loose }
}

/// pico's raw Ethernet transport (`reth/<interface>...`): a link-layer socket on the interface the
/// locator names, looked up by that name.
const RAW_ETHERNET_SCHEME: &str = "reth/";

/// `endpoint` read by the grammar of every scheme the tree knows (`parse_any_locator`), the
/// reading of an open that dials and binds with that grammar; a scheme no facility names, or a text
/// the grammar refuses, is the reason.
pub fn read_any_endpoint(endpoint: &str) -> EndpointReading {
    if endpoint.starts_with(RAW_ETHERNET_SCHEME) {
        return Ok(Endpoint::RawEthernet);
    }
    match parse_any_locator(endpoint) {
        Ok(AnyLocator::Ip(parsed)) => Ok(Endpoint::Ip {
            proto: parsed.proto,
            named: false,
        }),
        Ok(AnyLocator::Named { proto, .. }) => Ok(Endpoint::Ip { proto, named: true }),
        Ok(AnyLocator::Unixsock(_)) => Ok(Endpoint::UnixSocket),
        Ok(AnyLocator::Unixpipe(_)) => Ok(Endpoint::UnixPipe),
        Ok(AnyLocator::Serial(_)) => serial_reading(endpoint),
        Ok(AnyLocator::Vsock(_)) => vsock_reading(endpoint),
        Err(error) => Err(format!(
            "{endpoint}: not a locator this build reads ({error:?})"
        )),
    }
}

/// A serial line, `endpoint` the text it was read from: a request no facility of the vocabulary
/// names, so the reading is the reason. A reader whose own grammar has read a serial line answers
/// with this rather than reading the text again.
pub fn serial_reading(endpoint: &str) -> EndpointReading {
    Err(reason_of(
        endpoint,
        ": a serial device is a request no facility of the vocabulary names",
    ))
}

/// A vsock socket, `endpoint` the text it was read from: a request no facility of the vocabulary
/// names, so the reading is the reason, as [`serial_reading`] gives a serial line's.
pub fn vsock_reading(endpoint: &str) -> EndpointReading {
    Err(reason_of(
        endpoint,
        ": a vsock socket is a request no facility of the vocabulary names",
    ))
}

/// What dialling or binding `endpoint` asks for.
// One body for the binds and the dials an open reads, rather than a copy at each.
#[inline(never)]
fn needs_of(endpoint: Endpoint) -> EndpointNeeds {
    match endpoint {
        Endpoint::Ip { proto, named } => {
            let mut needs = ip_link(proto);
            // A host rather than an address goes through the resolver before any socket.
            if named {
                needs.strict = needs.strict.with(Facilities::NAME_RESOLUTION);
            }
            needs
        }
        Endpoint::RawEthernet => EndpointNeeds {
            strict: Facilities::RAW_ETHERNET.with(Facilities::INTERFACE_LIST),
            loose: Facilities::NONE,
        },
        Endpoint::UnixSocket => EndpointNeeds {
            strict: Facilities::UNIX_SOCKETS,
            loose: Facilities::NONE,
        },
        Endpoint::UnixPipe => EndpointNeeds {
            strict: Facilities::FILESYSTEM,
            loose: Facilities::NONE,
        },
    }
}

/// What joining the group `endpoint` asks for: a UDP socket that has joined an IP multicast group,
/// or for pico's raw Ethernet group the link-layer socket alone.
fn group_needs(endpoint: Endpoint) -> EndpointNeeds {
    let mut needs = needs_of(endpoint);
    if endpoint != Endpoint::RawEthernet {
        needs.strict = needs.strict.with(Facilities::MULTICAST);
    }
    needs
}

/// What a run of an open of `facts` asks of the operating system, each endpoint read with
/// [`read_any_endpoint`]. See the module documentation.
pub fn device_requires(facts: &OpenFacts<'_>) -> DeviceRequires {
    let mut reader = RequirementReader::new(OpenTerms {
        dial_must_succeed: facts.dial_must_succeed,
        bind_must_succeed: facts.bind_must_succeed,
        scouting: facts.scouting,
        reads_files: facts.reads_files,
        reads_calendar: facts.reads_calendar,
    });
    for endpoint in facts.listen {
        reader.bound(read_any_endpoint(endpoint));
    }
    for group in &facts.groups {
        reader.joined(read_any_endpoint(group));
    }
    for endpoint in facts.connect {
        reader.dialled(read_any_endpoint(endpoint));
    }
    reader.requirement().into()
}

/// What an open does besides its endpoints, as its reader reads it from its configuration: the
/// terms a [`RequirementReader`] reads its endpoints under, each as [`OpenFacts`] states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenTerms {
    /// As [`OpenFacts::dial_must_succeed`].
    pub dial_must_succeed: bool,
    /// As [`OpenFacts::bind_must_succeed`].
    pub bind_must_succeed: bool,
    /// As [`OpenFacts::scouting`].
    pub scouting: Scouting,
    /// As [`OpenFacts::reads_files`].
    pub reads_files: bool,
    /// As [`OpenFacts::reads_calendar`].
    pub reads_calendar: bool,
}

/// What a run of an open asks of the operating system, read one endpoint at a time, each handed
/// in as the grammar of the open that acts on it read it, so the answer cannot read an endpoint
/// differently from the open and no list of the endpoints is made. The reasons of an endpoint no
/// facility names keep the order the endpoints are handed in. See the module documentation.
#[derive(Clone, Debug)]
pub struct RequirementReader {
    terms: OpenTerms,
    requires: Facilities,
    may: Facilities,
    /// What every dial target handed in so far needs; `None` before the first.
    dialled: Option<Facilities>,
    unknown: Vec<String>,
}

impl RequirementReader {
    /// A reader of an open under `terms`, no endpoint handed in yet.
    pub fn new(terms: OpenTerms) -> Self {
        let requires = if terms.reads_files {
            Facilities::ENGINE.with(Facilities::FILESYSTEM)
        } else {
            Facilities::ENGINE
        };
        Self {
            terms,
            requires,
            may: Facilities::NONE,
            dialled: None,
            unknown: Vec::new(),
        }
    }

    /// A unicast endpoint the open binds, as its reader read it.
    pub fn bound(&mut self, reading: EndpointReading) {
        self.bind(reading.map(needs_of));
    }

    /// A group the open joins, as its reader read it.
    pub fn joined(&mut self, reading: EndpointReading) {
        self.bind(reading.map(group_needs));
    }

    /// An endpoint or a group the open binds, which fails the open when it cannot be bound and
    /// the terms say so.
    fn bind(&mut self, needs: Result<EndpointNeeds, String>) {
        match needs {
            Ok(needs) => {
                if self.terms.bind_must_succeed {
                    self.requires = self.requires.with(needs.strict);
                } else {
                    self.may = self.may.with(needs.strict);
                }
                self.may = self.may.with(needs.loose);
            }
            Err(reason) => self.unknown.push(reason),
        }
    }

    /// An endpoint the open dials, as its reader read it.
    pub fn dialled(&mut self, reading: EndpointReading) {
        let strict = match reading {
            Ok(endpoint) => {
                let needs = needs_of(endpoint);
                self.may = self.may.with(needs.loose);
                needs.strict
            }
            Err(reason) => {
                self.unknown.push(reason);
                Facilities::NONE
            }
        };
        self.may = self.may.with(strict);
        // One dial target that answers is enough, so what the open cannot go on without is what
        // every target needs.
        self.dialled = Some(self.dialled.map_or(strict, |every| every.and(strict)));
    }

    /// The requirement of the open, every endpoint handed in.
    pub fn requirement(self) -> Requirement {
        let Self {
            terms,
            mut requires,
            mut may,
            dialled,
            unknown,
        } = self;
        if terms.dial_must_succeed {
            requires = requires.with(dialled.unwrap_or_default());
        }
        if terms.scouting != Scouting::Off {
            let scout = Facilities::SOCKETS_UDP.with(Facilities::MULTICAST);
            if terms.scouting == Scouting::OnlyWay {
                requires = requires.with(scout);
            } else {
                may = may.with(scout);
            }
            // The interface scouting goes out on, and the links to what it finds, whose schemes
            // are the found node's and not the configuration's.
            may = may.with(
                Facilities::INTERFACE_LIST
                    .with(Facilities::SOCKETS_TCP)
                    .with(Facilities::SOCKETS_UDP),
            );
        }
        // A stamp read from an unset clock is a wrong stamp and not a stopped node.
        if terms.reads_calendar {
            may = may.with(Facilities::WALL_CLOCK);
        }
        Requirement {
            requires,
            may: unknown.is_empty().then(|| may.without(requires)),
            unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::borrow::ToOwned;
    use alloc::vec;

    fn facts<'a>(connect: &'a [String], listen: &'a [String]) -> OpenFacts<'a> {
        OpenFacts {
            connect,
            dial_must_succeed: true,
            listen,
            groups: Vec::new(),
            bind_must_succeed: true,
            scouting: Scouting::Off,
            reads_files: false,
            reads_calendar: false,
        }
    }

    fn owned(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn a_group_requires_its_socket_and_the_membership() {
        let none = owned(&[]);
        let mut open = facts(&none, &none);
        open.groups = vec!["udp/224.0.0.224:7447"];
        let got = device_requires(&open);
        assert_eq!(
            got.requires,
            ["entropy", "multicast", "sockets-udp", "threads"]
        );
    }

    #[test]
    fn a_raw_ethernet_group_requires_the_link_layer_socket_and_no_ip_membership() {
        let none = owned(&[]);
        let mut open = facts(&none, &none);
        open.groups = vec!["reth/eth0#ethtype=72e1"];
        let got = device_requires(&open);
        assert_eq!(
            got.requires,
            ["entropy", "interface-list", "raw-ethernet", "threads"]
        );
        assert_eq!(got.may_require, Some(vec![]));
    }

    #[test]
    fn a_file_read_requires_the_file_system() {
        let connect = owned(&["tcp/192.0.2.1:7447"]);
        let none = owned(&[]);
        let mut open = facts(&connect, &none);
        open.reads_files = true;
        assert!(device_requires(&open).requires.contains(&"filesystem"));
    }

    #[test]
    fn scouting_beside_a_target_is_only_may() {
        let connect = owned(&["tcp/192.0.2.1:7447"]);
        let none = owned(&[]);
        let mut open = facts(&connect, &none);
        open.scouting = Scouting::Beside;
        let got = device_requires(&open);
        assert_eq!(got.requires, ["entropy", "sockets-tcp", "threads"]);
        assert_eq!(
            got.may_require,
            Some(vec!["interface-list", "multicast", "sockets-udp"])
        );
    }

    #[test]
    fn a_vsock_endpoint_leaves_the_bound_unknown() {
        let connect = owned(&["vsock/1:7447"]);
        let none = owned(&[]);
        let got = device_requires(&facts(&connect, &none));
        assert_eq!(got.may_require, None);
        assert!(got.unknown[0].contains("vsock"), "{got:?}");
    }

    #[test]
    fn a_run_of_several_opens_requires_what_any_of_them_requires() {
        let tcp = owned(&["tcp/192.0.2.1:7447"]);
        let udp = owned(&["udp/192.0.2.1:7447"]);
        let none = owned(&[]);
        let got = DeviceRequires::all_of(&[
            device_requires(&facts(&tcp, &none)),
            device_requires(&facts(&udp, &none)),
        ]);
        assert_eq!(
            got.requires,
            ["entropy", "sockets-tcp", "sockets-udp", "threads"]
        );
        assert_eq!(got.may_require, Some(vec!["interface-list"]));
        let vsock = owned(&["vsock/1:7447"]);
        let unknown = DeviceRequires::all_of(&[
            device_requires(&facts(&tcp, &none)),
            device_requires(&facts(&vsock, &none)),
        ]);
        assert_eq!(unknown.may_require, None);
        assert_eq!(unknown.unknown.len(), 1);
    }

    /// The terms of an open that fails when a dial reaches no target or a bind fails, and does
    /// nothing else.
    const TERMS: OpenTerms = OpenTerms {
        dial_must_succeed: true,
        bind_must_succeed: true,
        scouting: Scouting::Off,
        reads_files: false,
        reads_calendar: false,
    };

    /// The requirement of an open under `terms` that binds `listen` and dials `connect`, each as
    /// its reader read it.
    fn read_by(
        terms: OpenTerms,
        connect: Vec<EndpointReading>,
        listen: Vec<EndpointReading>,
    ) -> Requirement {
        let mut reader = RequirementReader::new(terms);
        for reading in listen {
            reader.bound(reading);
        }
        for reading in connect {
            reader.dialled(reading);
        }
        reader.requirement()
    }

    /// As [`read_by`], as the lists of words.
    fn device_requires_of(
        terms: OpenTerms,
        connect: Vec<EndpointReading>,
        listen: Vec<EndpointReading>,
    ) -> DeviceRequires {
        read_by(terms, connect, listen).into()
    }

    /// The answer is read off the reader's own reading of each endpoint, not off its text: an
    /// address read as one asks for no resolver, and a reading the reader could not name leaves
    /// `may_require` unknown with the reader's reason.
    #[test]
    fn a_reading_the_reader_gives_is_answered_from() {
        let address = Endpoint::Ip {
            proto: Proto::Tcp,
            named: false,
        };
        let got = device_requires_of(TERMS, vec![Ok(address)], Vec::new());
        assert_eq!(got.requires, ["entropy", "sockets-tcp", "threads"]);
        assert_eq!(got.may_require, Some(vec!["interface-list"]));
        let listened = device_requires_of(
            TERMS,
            Vec::new(),
            vec![Ok(Endpoint::Ip {
                proto: Proto::Udp,
                named: false,
            })],
        );
        assert_eq!(listened.requires, ["entropy", "sockets-udp", "threads"]);
        let refused = device_requires_of(
            TERMS,
            vec![Err("tcp/x: no name for it".to_owned())],
            Vec::new(),
        );
        assert_eq!(refused.may_require, None);
        assert_eq!(refused.unknown, ["tcp/x: no name for it"]);
    }

    /// The grammar of every scheme reads a host name as one the resolver must answer, a raw
    /// Ethernet locator by its scheme, and a scheme the vocabulary has no word for as the reason.
    #[test]
    fn the_reading_of_every_scheme_names_what_each_endpoint_is() {
        assert_eq!(
            read_any_endpoint("tcp/router.example:7447"),
            Ok(Endpoint::Ip {
                proto: Proto::Tcp,
                named: true
            })
        );
        assert_eq!(
            read_any_endpoint("udp/192.0.2.1:7447"),
            Ok(Endpoint::Ip {
                proto: Proto::Udp,
                named: false
            })
        );
        assert_eq!(
            read_any_endpoint("reth/eth0#ethtype=72e1"),
            Ok(Endpoint::RawEthernet)
        );
        let vsock = read_any_endpoint("vsock/1:7447").unwrap_err();
        assert!(vsock.contains("vsock"), "{vsock}");
    }

    /// The bits follow the vocabulary's words sorted, so a set's walk is the sorted list the
    /// manifest's keys hold.
    #[test]
    fn the_sorted_words_are_the_vocabulary_sorted() {
        let mut sorted = FACILITIES.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, SORTED);
    }

    #[test]
    fn each_facility_of_the_set_is_its_word() {
        let named = [
            (Facilities::FILESYSTEM, "filesystem"),
            (Facilities::INTERFACE_LIST, "interface-list"),
            (Facilities::MULTICAST, "multicast"),
            (Facilities::NAME_RESOLUTION, "name-resolution"),
            (Facilities::RAW_ETHERNET, "raw-ethernet"),
            (Facilities::SOCKETS_TCP, "sockets-tcp"),
            (Facilities::SOCKETS_UDP, "sockets-udp"),
            (Facilities::UNIX_SOCKETS, "unix-sockets"),
            (Facilities::WALL_CLOCK, "wall-clock"),
        ];
        for (set, word) in named {
            assert_eq!(set.words().collect::<Vec<_>>(), [word]);
            assert_eq!(Facilities::named(&[word]), set);
        }
        assert_eq!(Facilities::named(&ENGINE), Facilities::ENGINE);
        assert_eq!(
            Facilities::ENGINE.words().collect::<Vec<_>>(),
            ["entropy", "threads"]
        );
        assert_eq!(Facilities::named(&["serial"]), Facilities::NONE);
        assert_eq!(Facilities::NONE.words().count(), 0);
    }

    #[test]
    fn a_set_joins_meets_and_takes_away() {
        let tcp_and_list = Facilities::SOCKETS_TCP.with(Facilities::INTERFACE_LIST);
        let udp_and_list = Facilities::SOCKETS_UDP.with(Facilities::INTERFACE_LIST);
        assert_eq!(tcp_and_list.and(udp_and_list), Facilities::INTERFACE_LIST);
        assert_eq!(tcp_and_list.without(udp_and_list), Facilities::SOCKETS_TCP);
        assert_eq!(
            tcp_and_list.with(udp_and_list).words().collect::<Vec<_>>(),
            ["interface-list", "sockets-tcp", "sockets-udp"]
        );
    }

    /// The answer's text, byte for byte: the lists in order, `null` for an unknown bound, and
    /// each reason a JSON string with its quote, backslash and control characters escaped.
    #[test]
    fn the_answer_is_written_as_its_json_text() {
        let known = DeviceRequires {
            requires: vec!["entropy", "sockets-tcp", "threads"],
            may_require: Some(vec!["interface-list"]),
            unknown: Vec::new(),
        };
        assert_eq!(
            known.to_json(),
            r#"{"requires": ["entropy", "sockets-tcp", "threads"], "may_require": ["interface-list"], "unknown": []}"#
        );
        let unknown = DeviceRequires {
            requires: vec!["entropy", "threads"],
            may_require: None,
            unknown: vec!["a\"b\\c\x01\n\x1f".to_owned(), "d".to_owned()],
        };
        assert_eq!(
            unknown.to_json(),
            r#"{"requires": ["entropy", "threads"], "may_require": null, "unknown": ["a\"b\\c\u0001\u000a\u001f", "d"]}"#
        );
        let empty = DeviceRequires {
            requires: Vec::new(),
            may_require: Some(Vec::new()),
            unknown: Vec::new(),
        };
        assert_eq!(
            empty.to_json(),
            r#"{"requires": [], "may_require": [], "unknown": []}"#
        );
    }

    /// A scheme the vocabulary has no word for is named in the reason after the endpoint's text.
    #[test]
    fn a_serial_endpoint_is_read_as_a_request_with_no_word() {
        assert_eq!(
            read_any_endpoint("serial//dev/ttyUSB0#baudrate=115200"),
            Err(
                "serial//dev/ttyUSB0#baudrate=115200: a serial device is a request no facility \
                 of the vocabulary names"
                    .to_owned()
            )
        );
    }

    /// A reader's own reading of a vsock socket gives the reason the grammar of every scheme
    /// gives. Turned red by a reader that words it otherwise, or reads it as a facility.
    #[test]
    fn a_vsock_socket_read_by_its_reader_is_the_same_reason() {
        let text = "vsock/VMADDR_CID_LOCAL:7447";
        assert_eq!(vsock_reading(text), read_any_endpoint(text));
        assert_eq!(
            vsock_reading(text),
            Err(
                "vsock/VMADDR_CID_LOCAL:7447: a vsock socket is a request no facility of the \
                 vocabulary names"
                    .to_owned()
            )
        );
    }

    /// A reader's own reading of a serial line gives the reason the grammar of every scheme gives.
    #[test]
    fn a_serial_line_read_by_its_reader_is_the_same_reason() {
        let text = "serial/12.13#baudrate=115200";
        assert_eq!(serial_reading(text), read_any_endpoint(text));
        assert_eq!(
            serial_reading(text),
            Err(
                "serial/12.13#baudrate=115200: a serial device is a request no facility of the \
                 vocabulary names"
                    .to_owned()
            )
        );
    }

    /// A listener that may fail to bind leaves its socket in `may_require`, and what an open
    /// requires is never repeated there.
    #[test]
    fn a_bind_that_may_fail_is_only_may() {
        let got = device_requires_of(
            OpenTerms {
                bind_must_succeed: false,
                ..TERMS
            },
            vec![Ok(Endpoint::Ip {
                proto: Proto::Tls,
                named: true,
            })],
            vec![Ok(Endpoint::Ip {
                proto: Proto::Tcp,
                named: false,
            })],
        );
        assert_eq!(
            got.requires,
            ["entropy", "name-resolution", "sockets-tcp", "threads"]
        );
        assert_eq!(got.may_require, Some(vec!["interface-list", "wall-clock"]));
    }

    /// A requirement read as sets is written byte for byte as its lists of words are, for every
    /// kind of endpoint in each role an open gives one, a reason no facility names among them,
    /// under each of the terms; the words are sorted, and `may_require` holds none of `requires`.
    /// Turned red by a set walked out of the vocabulary's sorted order, or by a writer of the sets'
    /// own that writes other bytes.
    #[test]
    fn a_requirement_is_written_as_its_words_are() {
        let ip = |proto, named| Ok(Endpoint::Ip { proto, named });
        let kinds: [EndpointReading; 9] = [
            ip(Proto::Tcp, false),
            ip(Proto::Udp, true),
            ip(Proto::Tls, false),
            ip(Proto::Quic, true),
            ip(Proto::Ws, false),
            Ok(Endpoint::RawEthernet),
            Ok(Endpoint::UnixSocket),
            Ok(Endpoint::UnixPipe),
            Err("serial/0: no word".to_owned()),
        ];
        let terms = [
            TERMS,
            OpenTerms {
                bind_must_succeed: false,
                ..TERMS
            },
            OpenTerms {
                dial_must_succeed: false,
                ..TERMS
            },
            OpenTerms {
                scouting: Scouting::Beside,
                ..TERMS
            },
            OpenTerms {
                scouting: Scouting::OnlyWay,
                reads_files: true,
                reads_calendar: true,
                ..TERMS
            },
        ];
        for terms in terms {
            for kind in &kinds {
                for role in [
                    RequirementReader::bound,
                    RequirementReader::joined,
                    RequirementReader::dialled,
                ] {
                    let mut reader = RequirementReader::new(terms);
                    role(&mut reader, kind.clone());
                    // A second target, so what every dial target needs is a meet of two.
                    reader.dialled(ip(Proto::Udp, false));
                    let requirement = reader.requirement();
                    let words = DeviceRequires::from(requirement.clone());
                    assert_eq!(requirement.to_json(), words.to_json(), "{terms:?} {kind:?}");
                    assert!(words.requires.windows(2).all(|pair| pair[0] < pair[1]));
                    if let Some(may) = &words.may_require {
                        assert!(may.windows(2).all(|pair| pair[0] < pair[1]));
                        assert!(may.iter().all(|word| !words.requires.contains(word)));
                    }
                }
            }
        }
        let mut reader = RequirementReader::new(OpenTerms {
            reads_calendar: true,
            ..TERMS
        });
        reader.bound(ip(Proto::Udp, false));
        reader.dialled(ip(Proto::Tcp, true));
        reader.dialled(ip(Proto::Tls, false));
        assert_eq!(
            reader.requirement().to_json(),
            r#"{"requires": ["entropy", "sockets-tcp", "sockets-udp", "threads"], "may_require": ["interface-list", "name-resolution", "wall-clock"], "unknown": []}"#
        );
    }

    /// The reasons of endpoints no facility names are kept in the order they are handed in, and
    /// leave `may_require` unknown whatever else is known; a file read is required. Turned red by
    /// a reason dropped or reordered, or by a bound written while a reason stands.
    #[test]
    fn the_reasons_keep_the_order_the_endpoints_are_handed_in() {
        let mut reader = RequirementReader::new(OpenTerms {
            scouting: Scouting::Beside,
            reads_files: true,
            ..TERMS
        });
        reader.bound(Ok(Endpoint::UnixSocket));
        reader.joined(Err("serial/1: a".to_owned()));
        reader.dialled(Err("vsock/1: b".to_owned()));
        let requirement = reader.requirement();
        assert_eq!(
            requirement.to_json(),
            r#"{"requires": ["entropy", "filesystem", "threads", "unix-sockets"], "may_require": null, "unknown": ["serial/1: a", "vsock/1: b"]}"#
        );
        let words = DeviceRequires::from(requirement);
        assert_eq!(words.may_require, None);
        assert_eq!(words.unknown, ["serial/1: a", "vsock/1: b"]);
    }
}
