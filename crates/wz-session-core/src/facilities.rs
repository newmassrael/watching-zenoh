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
//! endpoint's text with a grammar of its own (the pico C ABI on the cooperative engine) reads each
//! endpoint with that grammar into [`ReadFacts`] and asks [`device_requires_of`], so no second
//! grammar judges what the open has already judged.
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
    const FILESYSTEM: Self = Self(0x002);
    const INTERFACE_LIST: Self = Self(0x004);
    const MULTICAST: Self = Self(0x008);
    const NAME_RESOLUTION: Self = Self(0x010);
    const RAW_ETHERNET: Self = Self(0x020);
    const SOCKETS_TCP: Self = Self(0x040);
    const SOCKETS_UDP: Self = Self(0x080);
    const UNIX_SOCKETS: Self = Self(0x200);
    const WALL_CLOCK: Self = Self(0x400);

    /// The set of those of `words` the vocabulary has.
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
    fn words(self) -> Vec<&'static str> {
        SORTED
            .iter()
            .zip(0u32..)
            .filter(|(_, bit)| self.0.wrapping_shr(*bit) & 1 != 0)
            .map(|(word, _)| *word)
            .collect()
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
        let mut out = String::from("{\"requires\": ");
        push_words(&mut out, &self.requires);
        out.push_str(", \"may_require\": ");
        match &self.may_require {
            Some(may) => push_words(&mut out, may),
            None => out.push_str("null"),
        }
        out.push_str(", \"unknown\": [");
        for (at, reason) in self.unknown.iter().enumerate() {
            if at > 0 {
                out.push_str(", ");
            }
            push_json_string(&mut out, reason);
        }
        out.push_str("]}");
        out
    }
}

/// `words` as a JSON array of strings; a word of the vocabulary needs no escape.
fn push_words(out: &mut String, words: &[&str]) {
    out.push('[');
    for (at, word) in words.iter().enumerate() {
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
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let code = u32::from(c);
                out.push_str("\\u00");
                out.push(hex_digit(code.wrapping_shr(4)));
                out.push(hex_digit(code));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The lower-case hexadecimal digit of the low four bits of `nibble`.
fn hex_digit(nibble: u32) -> char {
    char::from_digit(nibble & 0xf, 16).unwrap_or('0')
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

/// [`OpenFacts`] with every endpoint already read, each by the grammar of the open that acts on
/// it. A reader whose open reads endpoints with a grammar of its own reads them into these, so the
/// answer cannot read an endpoint differently from the open; [`device_requires`] reads them with
/// [`read_any_endpoint`].
#[derive(Clone, Debug)]
pub struct ReadFacts {
    /// The endpoints dialled.
    pub connect: Vec<EndpointReading>,
    /// Whether a dial that reaches none of them fails the open.
    pub dial_must_succeed: bool,
    /// The unicast endpoints bound.
    pub listen: Vec<EndpointReading>,
    /// The multicast groups joined.
    pub groups: Vec<EndpointReading>,
    /// Whether an endpoint or group that cannot be bound fails the open.
    pub bind_must_succeed: bool,
    /// How the open scouts.
    pub scouting: Scouting,
    /// As [`OpenFacts::reads_files`].
    pub reads_files: bool,
    /// As [`OpenFacts::reads_calendar`].
    pub reads_calendar: bool,
}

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
        Ok(AnyLocator::Vsock(_)) => Err(reason_of(
            endpoint,
            ": a vsock socket is a request no facility of the vocabulary names",
        )),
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

/// What dialling or binding `endpoint` asks for.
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
    device_requires_of(&ReadFacts {
        connect: facts
            .connect
            .iter()
            .map(|endpoint| read_any_endpoint(endpoint))
            .collect(),
        dial_must_succeed: facts.dial_must_succeed,
        listen: facts
            .listen
            .iter()
            .map(|endpoint| read_any_endpoint(endpoint))
            .collect(),
        groups: facts
            .groups
            .iter()
            .map(|group| read_any_endpoint(group))
            .collect(),
        bind_must_succeed: facts.bind_must_succeed,
        scouting: facts.scouting,
        reads_files: facts.reads_files,
        reads_calendar: facts.reads_calendar,
    })
}

/// What a run of an open of `facts` asks of the operating system, its endpoints read by the
/// reader's own grammar. See the module documentation.
pub fn device_requires_of(facts: &ReadFacts) -> DeviceRequires {
    let mut requires = Facilities::named(&ENGINE);
    let mut may = Facilities::NONE;
    let mut unknown: Vec<String> = Vec::new();

    if facts.reads_files {
        requires = requires.with(Facilities::FILESYSTEM);
    }

    // Every listener and every group is bound by the open; one that cannot be bound fails it when
    // the open says so.
    let bound = facts
        .listen
        .iter()
        .map(|read| read.as_ref().map(|endpoint| needs_of(*endpoint)))
        .chain(
            facts
                .groups
                .iter()
                .map(|read| read.as_ref().map(|endpoint| group_needs(*endpoint))),
        );
    for needs in bound {
        match needs {
            Ok(needs) => {
                if facts.bind_must_succeed {
                    requires = requires.with(needs.strict);
                } else {
                    may = may.with(needs.strict);
                }
                may = may.with(needs.loose);
            }
            Err(reason) => unknown.push(reason.clone()),
        }
    }

    // One dial target that answers is enough, so what the open cannot go on without is what every
    // target needs.
    let mut common: Option<Facilities> = None;
    for read in &facts.connect {
        let strict = match read {
            Ok(endpoint) => {
                let needs = needs_of(*endpoint);
                may = may.with(needs.loose);
                needs.strict
            }
            Err(reason) => {
                unknown.push(reason.clone());
                Facilities::NONE
            }
        };
        may = may.with(strict);
        common = Some(common.map_or(strict, |common| common.and(strict)));
    }
    if facts.dial_must_succeed {
        requires = requires.with(common.unwrap_or_default());
    }

    if facts.scouting != Scouting::Off {
        let scout = Facilities::SOCKETS_UDP.with(Facilities::MULTICAST);
        if facts.scouting == Scouting::OnlyWay {
            requires = requires.with(scout);
        } else {
            may = may.with(scout);
        }
        // The interface scouting goes out on, and the links to what it finds, whose schemes are
        // the found node's and not the configuration's.
        may = may.with(
            Facilities::INTERFACE_LIST
                .with(Facilities::SOCKETS_TCP)
                .with(Facilities::SOCKETS_UDP),
        );
    }

    // A stamp read from an unset clock is a wrong stamp and not a stopped node.
    if facts.reads_calendar {
        may = may.with(Facilities::WALL_CLOCK);
    }

    DeviceRequires {
        requires: requires.words(),
        may_require: unknown.is_empty().then(|| may.without(requires).words()),
        unknown,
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

    fn read_facts(connect: Vec<EndpointReading>, listen: Vec<EndpointReading>) -> ReadFacts {
        ReadFacts {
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

    /// The answer is read off the reader's own reading of each endpoint, not off its text: an
    /// address read as one asks for no resolver, and a reading the reader could not name leaves
    /// `may_require` unknown with the reader's reason.
    #[test]
    fn a_reading_the_reader_gives_is_answered_from() {
        let address = Endpoint::Ip {
            proto: Proto::Tcp,
            named: false,
        };
        let got = device_requires_of(&read_facts(vec![Ok(address)], Vec::new()));
        assert_eq!(got.requires, ["entropy", "sockets-tcp", "threads"]);
        assert_eq!(got.may_require, Some(vec!["interface-list"]));
        let listened = device_requires_of(&read_facts(
            Vec::new(),
            vec![Ok(Endpoint::Ip {
                proto: Proto::Udp,
                named: false,
            })],
        ));
        assert_eq!(listened.requires, ["entropy", "sockets-udp", "threads"]);
        let refused = device_requires_of(&read_facts(
            vec![Err("tcp/x: no name for it".to_owned())],
            Vec::new(),
        ));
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
            assert_eq!(set.words(), [word]);
            assert_eq!(Facilities::named(&[word]), set);
        }
        assert_eq!(Facilities::named(&ENGINE).words(), ["entropy", "threads"]);
        assert_eq!(Facilities::named(&["serial"]), Facilities::NONE);
        assert_eq!(Facilities::NONE.words(), Vec::<&str>::new());
    }

    #[test]
    fn a_set_joins_meets_and_takes_away() {
        let tcp_and_list = Facilities::SOCKETS_TCP.with(Facilities::INTERFACE_LIST);
        let udp_and_list = Facilities::SOCKETS_UDP.with(Facilities::INTERFACE_LIST);
        assert_eq!(tcp_and_list.and(udp_and_list), Facilities::INTERFACE_LIST);
        assert_eq!(tcp_and_list.without(udp_and_list), Facilities::SOCKETS_TCP);
        assert_eq!(
            tcp_and_list.with(udp_and_list).words(),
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
        let mut facts = read_facts(
            vec![Ok(Endpoint::Ip {
                proto: Proto::Tls,
                named: true,
            })],
            vec![Ok(Endpoint::Ip {
                proto: Proto::Tcp,
                named: false,
            })],
        );
        facts.bind_must_succeed = false;
        let got = device_requires_of(&facts);
        assert_eq!(
            got.requires,
            ["entropy", "name-resolution", "sockets-tcp", "threads"]
        );
        assert_eq!(got.may_require, Some(vec!["interface-list", "wall-clock"]));
    }
}
