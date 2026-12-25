//! The blocking scouting window over sockets a test owns: a responder on loopback stands in for a
//! node that answers the group, so the window's reading, sending and ending are checked without a
//! multicast host.
//!
//! The system layer (`docs/deterministic-tests.md` section 4): the host's datagram sockets are the
//! subject. That a window ran to its deadline is read between two readings of the clock it runs
//! on, made around it ([`ran_to_its_deadline`]); that it ended early is read from what it
//! recorded, never from a while of the wall clock.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_runtime_posix::host;
use wz_runtime_posix::scouting::ScoutMember;
use wz_session_core::caps;
use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};
#[cfg(feature = "scout-rx-verdicts")]
use wz_session_core::scout_initiator::ScoutRxIgnored;
use wz_session_core::scouting_host::decode_scouted_hello;
use wz_session_core::scouting_host::hello_list::HelloList;
use wz_session_core::scouting_host::hello_table::{
    hello_wire_bytes, HelloSummary, HelloTable, MARKS_BYTES,
};
use wz_session_core::scouting_host::window::{HelloRecord, ScoutWindow};

use super::*;

const WHAT: u8 = 0x03;

/// The grain of a window's deadline: it counts its budget in whole milliseconds of its own clock,
/// from an epoch of its own, so it ends no sooner than its budget less one grain after its first
/// reading.
const GRAIN_US: u64 = 1_000;

/// Whether a window of `budget_ms` ran to its deadline, read between the readings `before_us` and
/// `after_us` of the clock it runs on, the one made before it began and the other after it ended.
fn ran_to_its_deadline(before_us: u64, after_us: u64, budget_ms: u64) -> bool {
    after_us.saturating_sub(before_us) + GRAIN_US > budget_ms * 1_000
}

/// A clock that never moves: a window on it whose deadline was ever waited for never ends.
#[derive(Clone, Copy)]
struct FrozenClock;

impl ClockSource for FrozenClock {
    fn now_us(&self) -> u64 {
        0
    }
}

/// The bytes a test's table is lent: its marks, and `MAX_SCOUT_HELLOS` Hellos of the largest whose
/// every locator a reader lends.
const TABLE_BYTES: usize = MARKS_BYTES
    + caps::MAX_SCOUT_HELLOS * hello_wire_bytes(caps::SCOUT_HELLO_LOCATORS, caps::MAX_LOCATOR_LEN);

/// One window over `members` on `clock`, recording in a list, as the host's loop runs it.
fn run_window<S: ReadableAmong, C: ClockSource>(
    clock: &C,
    members: ScoutMembers<S>,
    params: ScoutParams,
) -> (ScoutWindow, HelloList) {
    let mut window = ScoutWindow::new(params);
    let mut list = HelloList::new();
    // The most a single datagram can carry over UDP.
    let mut buffer = vec![0u8; 65_507];
    window.run(&mut HostIo { members, clock }, &mut list, &mut buffer);
    (window, list)
}

/// What a recorded Hello says, and the locators it lends, read as a delivery reads them.
fn read(hello: TableHello<'_>) -> (HelloSummary<'_>, Vec<String>) {
    let mut views = [""; caps::SCOUT_HELLO_LOCATORS];
    let summary = hello.read(&mut views).expect("a recorded Hello reads");
    let locators = views[..summary.kept]
        .iter()
        .map(|view| view.to_string())
        .collect();
    (summary, locators)
}

/// A window to `at` asking for `WHAT`, naming `zid`, open for `budget_ms`.
fn ask(
    at: SocketAddr,
    zid: Option<wz_session_core::session_zid::SessionZid>,
    budget_ms: u64,
) -> ScoutAsk {
    ScoutAsk {
        group: at.ip(),
        port: at.port(),
        what: WHAT,
        zid,
        budget_ms,
        on_group: false,
        rx_verdicts: false,
        chains: ScoutingExtRule::Refuse,
        chain_rules: wz_session_core::ext_admit::ChainRules::PICO,
        wildcard: false,
        multicast_interfaces: false,
    }
}

/// A Hello datagram `[S_MID_HELLO | L][version][cbyte][zid][n][len][locator]...`: `whatami` in the
/// low two bits of the cbyte and the zid length less one in the high nibble, as the wire spells
/// them. Checked through the decode the window itself uses.
fn hello_datagram(whatami: u8, zid: &[u8], locators: &[&str]) -> Vec<u8> {
    const S_MID_HELLO: u8 = 0x02;
    const L_FLAG: u8 = 0x20;
    let header = S_MID_HELLO | if locators.is_empty() { 0 } else { L_FLAG };
    let cbyte = (whatami & 0x03) | (((zid.len() - 1) as u8) << 4);
    let mut bytes = vec![header, 0x09, cbyte];
    bytes.extend_from_slice(zid);
    if !locators.is_empty() {
        bytes.push(locators.len() as u8);
        for locator in locators {
            bytes.push(locator.len() as u8);
            bytes.extend_from_slice(locator.as_bytes());
        }
    }
    assert!(
        decode_scouted_hello(&bytes).is_some(),
        "the test's own Hello must decode: {bytes:02x?}"
    );
    bytes
}

/// A node that answers: it reads Scouts on a loopback socket, counts them, and answers each with
/// every datagram in `reply`, written back to whoever asked.
struct Responder {
    at: SocketAddr,
    scouts: Arc<AtomicUsize>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Responder {
    fn start(reply: Vec<Vec<u8>>) -> Self {
        Self::start_at(IpAddr::V4(Ipv4Addr::LOCALHOST), reply)
    }

    /// A responder bound on `ip`, on a port the host picks.
    fn start_at(ip: IpAddr, reply: Vec<Vec<u8>>) -> Self {
        let socket = UdpSocket::bind((ip, 0)).expect("bind the responder");
        socket
            .set_read_timeout(Some(Duration::from_millis(20)))
            .expect("a read timeout");
        let at = socket.local_addr().expect("the responder's address");
        let scouts = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (seen, halted) = (scouts.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            let mut buffer = [0u8; 2048];
            while !halted.load(Ordering::Acquire) {
                let Ok((n, asker)) = socket.recv_from(&mut buffer) else {
                    continue;
                };
                // A Scout is the scouting MID with the version after it.
                if n >= 2 && buffer[0] & 0x1f == 0x01 {
                    seen.fetch_add(1, Ordering::SeqCst);
                    for datagram in &reply {
                        let _ = socket.send_to(datagram, asker);
                    }
                }
            }
        });
        Self {
            at,
            scouts,
            stop,
            thread: Some(thread),
        }
    }

    fn scouts(&self) -> usize {
        self.scouts.load(Ordering::SeqCst)
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A fresh loopback socket of the host's for a window member.
fn member_socket() -> host::UdpSocket {
    host::UdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("bind a member")
}

/// An ask member on a fresh loopback socket that writes its Scout to `peer`.
fn asking(peer: SocketAddr) -> ScoutMember<host::UdpSocket> {
    ScoutMember::new(member_socket(), peer)
}

fn params(timeout_ms: u64, exit_on_first: bool) -> ScoutParams {
    ScoutParams {
        what: WHAT,
        zid: Some([0xAA, 0xBB, 0xCC, 0xDD].into()),
        timeout_ms,
        exit_on_first,
    }
}

/// The survey asks once and keeps listening for its whole budget: every responder is recorded, in
/// arrival order, and the window ends at its deadline and not before. Two responders' worth of
/// Hellos from one node, with different zids, are two peers.
#[test]
fn a_survey_collects_every_answer_for_its_whole_budget() {
    let responder = Responder::start(vec![
        hello_datagram(0, &[0x11; 4], &["tcp/10.0.0.1:7447"]),
        hello_datagram(1, &[0x22; 4], &["tcp/10.0.0.2:7447", "udp/10.0.0.2:7447"]),
    ]);
    let members = ScoutMembers::asking([asking(responder.at)]);
    let before = host::Clock.now_us();
    let (_, list) = run_window(&host::Clock, members, params(300, false));
    let after = host::Clock.now_us();

    let hellos = list.hellos();
    assert_eq!(
        hellos.iter().map(|h| h.zid[0]).collect::<Vec<_>>(),
        [0x11, 0x22],
        "both answered, in arrival order"
    );
    assert_eq!(
        hellos[1].locators,
        ["tcp/10.0.0.2:7447", "udp/10.0.0.2:7447"],
        "every locator the Hello advertised"
    );
    assert_eq!(responder.scouts(), 1, "one Scout for the whole window");
    assert!(
        ran_to_its_deadline(before, after, 300),
        "a survey runs to its deadline, ended within {} us",
        after - before
    );
}

/// The open-time lookup ends at the FIRST Hello, well before its budget, and records only it.
#[test]
fn a_lookup_ends_at_the_first_answer() {
    let responder = Responder::start(vec![
        hello_datagram(0, &[0x11; 4], &["tcp/10.0.0.1:7447"]),
        hello_datagram(0, &[0x22; 4], &["tcp/10.0.0.2:7447"]),
    ]);
    let members = ScoutMembers::asking([asking(responder.at)]);
    let (_, list) = run_window(&host::Clock, members, params(5_000, true));

    assert_eq!(list.discovered_locator(), Some("tcp/10.0.0.1:7447"));
    // The second Hello came in the same answer as the first: a window that went on to its
    // deadline would have recorded it.
    assert_eq!(list.hellos().len(), 1, "the window stopped at the first");
}

/// The answers a window over one datagram socket of a stack hands over for `ask`, each Hello read
/// into `bytes`, which its table records in: its zid's first byte and its locators, in the order
/// delivered.
fn datagram_answers(ask: ScoutAsk, bytes: &mut [u8]) -> Vec<(u8, Vec<String>)> {
    let mut seen = Vec::new();
    let delivered = crate::scout_datagram::run_scout::<host::UdpSocket, _>(
        &host::Clock,
        ask,
        &mut HelloTable::over(bytes).expect("the bytes hold the marks"),
        |hello| {
            let (summary, locators) = read(hello);
            seen.push((summary.zid[0], locators));
        },
    );
    assert_eq!(
        delivered,
        seen.len(),
        "the count is of the Hellos handed over"
    );
    seen
}

/// The window over one datagram socket of a stack (`scout_datagram`, zenoh-pico's on a platform with
/// no interface iterator) asks once from a socket the stack binds, reads the responders' unicast
/// Hellos back on it, and hands each over after the window, the last responder first.
#[test]
fn the_window_over_one_datagram_socket_finds_who_answers() {
    let responder = Responder::start(vec![
        hello_datagram(0, &[0x11; 4], &["udp/10.0.0.1:7447"]),
        hello_datagram(1, &[0x22; 4], &["tcp/10.0.0.2:7447"]),
    ]);
    let seen = datagram_answers(
        ask(responder.at, Some([0xAA, 0xBB].into()), 300),
        &mut [0u8; 2048],
    );
    assert_eq!(
        seen,
        [
            (0x22, vec!["tcp/10.0.0.2:7447".to_owned()]),
            (0x11, vec!["udp/10.0.0.1:7447".to_owned()]),
        ],
        "after the window, last responder first"
    );
    assert_eq!(responder.scouts(), 1, "one Scout for the window");
}

/// Two nodes that answer: one whose Hello is followed by a chain of the one entry `entry`, and a
/// plain one beside it.
fn chained_beside_plain(entry: u8) -> Responder {
    let mut chained = hello_datagram(0, &[0x11; 4], &["udp/10.0.0.1:7447"]);
    // Z: a chain follows the body.
    chained[0] |= 0x80;
    chained.push(entry);
    Responder::start(vec![
        chained,
        hello_datagram(1, &[0x22; 4], &["tcp/10.0.0.2:7447"]),
    ])
}

/// A window reads past a Hello's unknown mandatory extension only where its host asks (the
/// session's `scouting-ext-read-past` policy): under `Refuse`, as zenoh-pico's scout reads the
/// chain, such a Hello is not taken and the plain one beside it is; under `ReadPast` both are.
/// Turned red by a window that reads chains by the build's rule rather than its ask's
/// (`scout_datagram::window`, `HelloTable::stage`).
#[test]
fn a_window_reads_past_a_hellos_mandatory_extension_only_where_its_host_asks() {
    // Id 5, unit, mandatory, the last.
    let responder = chained_beside_plain(0x15);
    for chains in [ScoutingExtRule::Refuse, ScoutingExtRule::ReadPast] {
        let mut seen = Vec::new();
        crate::scout_datagram::run_scout::<host::UdpSocket, _>(
            &host::Clock,
            ScoutAsk {
                chains,
                ..ask(responder.at, None, 300)
            },
            &mut HelloTable::over(&mut [0u8; 2048]).expect("the bytes hold the marks"),
            |hello| seen.push(read(hello).0.zid[0]),
        );
        let taken: &[u8] = if chains == ScoutingExtRule::ReadPast {
            &[0x22, 0x11]
        } else {
            &[0x22]
        };
        assert_eq!(seen, taken, "{chains:?}");
    }
}

/// A window judges a Hello's chain by the rules its host asks (the session's `ext-body-rules`
/// policy): an entry of the reserved encoding is taken under zenoh-pico's rules and refused under
/// the build's where they add C33's. Turned red by a window that judges by the build's rules rather
/// than its ask's (`scout_datagram::window`, `HelloTable::read_chains_by`).
#[test]
fn a_window_judges_a_hellos_chain_by_the_rules_its_host_asks() {
    // Id 15, the reserved encoding, the last.
    let responder = chained_beside_plain(0x6F);
    for chain_rules in [ChainRules::PICO, ChainRules::BUILD] {
        let mut seen = Vec::new();
        crate::scout_datagram::run_scout::<host::UdpSocket, _>(
            &host::Clock,
            ScoutAsk {
                chain_rules,
                ..ask(responder.at, None, 300)
            },
            &mut HelloTable::over(&mut [0u8; 2048]).expect("the bytes hold the marks"),
            |hello| seen.push(read(hello).0.zid[0]),
        );
        let taken: &[u8] = if chain_rules.adds_body_rules() {
            &[0x22]
        } else {
            &[0x22, 0x11]
        };
        assert_eq!(seen, taken, "{chain_rules:?}");
    }
}

/// The same window asked of an IPv6 address: its socket is of the address's family, so the Scout
/// leaves from an IPv6 socket and the responder's Hello, which advertises an IPv6 locator, comes
/// back on it. Needs the host's IPv6 loopback, which the responder binds.
#[test]
fn the_window_over_one_datagram_socket_asks_an_ipv6_responder() {
    let responder = Responder::start_at(
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        vec![hello_datagram(1, &[0x66; 4], &["tcp/[::1]:7447"])],
    );
    assert!(responder.at.is_ipv6());
    let seen = datagram_answers(
        ask(responder.at, Some([0xAA, 0xBB].into()), 300),
        &mut [0u8; 2048],
    );
    assert_eq!(seen, [(0x66, vec!["tcp/[::1]:7447".to_owned()])]);
    assert_eq!(responder.scouts(), 1);
}

/// A window over a datagram socket that nobody answers ends with nothing.
#[test]
fn the_window_over_one_datagram_socket_finds_nothing_when_nobody_answers() {
    let seen = datagram_answers(
        // The discard port: nothing listens there on a test host.
        ask(SocketAddr::from((Ipv4Addr::LOCALHOST, 9)), None, 100),
        &mut [0u8; 2048],
    );
    assert!(seen.is_empty());
}

/// A window nobody answers ends at its deadline with nothing, and says it asked once.
#[test]
fn a_window_nobody_answers_ends_empty_at_its_deadline() {
    let responder = Responder::start(Vec::new());
    let members = ScoutMembers::asking([asking(responder.at)]);
    let before = host::Clock.now_us();
    let (_, list) = run_window(&host::Clock, members, params(200, false));
    let after = host::Clock.now_us();

    assert!(list.hellos().is_empty());
    assert_eq!(list.discovered_locator(), None);
    assert_eq!(responder.scouts(), 1);
    assert!(
        ran_to_its_deadline(before, after, 200),
        "a window nobody answers runs to its deadline, ended within {} us",
        after - before
    );
}

/// A datagram that is not an answer is named and dropped, and neither ends an exit-on-first window
/// nor counts as a Hello: our own Scout looped back, a Hello that does not decode, and one that
/// advertises no address. Every datagram lands in exactly one of the two records.
#[test]
fn a_datagram_that_is_not_an_answer_is_named_and_the_window_goes_on() {
    // The Scout the window itself sends, as a host that loops its multicast back hears it.
    let own_scout = ScoutWindow::new(params(3_000, true))
        .open()
        .expect("a window opens with a Scout")
        .to_vec();
    let truncated = vec![0x22, 0x09];
    let locatorless = hello_datagram(0, &[0x33; 4], &[]);
    let answer = hello_datagram(0, &[0x44; 4], &["tcp/10.0.0.4:7447"]);
    let responder = Responder::start(vec![own_scout, truncated, locatorless, answer]);
    let members = ScoutMembers::asking([asking(responder.at)]);
    let (window, list) = run_window(&host::Clock, members, params(3_000, true));

    assert_eq!(
        list.discovered_locator(),
        Some("tcp/10.0.0.4:7447"),
        "the window went past all three and took the real answer"
    );
    assert_eq!(
        window.ignored_counts().total(),
        3,
        "each datagram not taken is counted once, with or without its verdict"
    );
    #[cfg(feature = "scout-rx-verdicts")]
    {
        let ignored = list.ignored();
        assert!(
            ignored.contains(&ScoutRxIgnored::SelfEcho),
            "our own Scout: {ignored:?}"
        );
        assert!(
            ignored.contains(&ScoutRxIgnored::Undecodable),
            "the truncated Hello: {ignored:?}"
        );
        assert!(
            ignored.contains(&ScoutRxIgnored::LocatorlessHello),
            "the Hello with no address: {ignored:?}"
        );
    }
    assert_eq!(list.hellos().len(), 1, "only the answer was recorded");
}

/// The Scout counts as sent when ONE ask member sent it, and a member that cannot send does not
/// end the window: a node with one dead interface among two still discovers.
#[test]
fn a_dead_ask_member_does_not_end_the_window() {
    let responder = Responder::start(vec![hello_datagram(0, &[0x55; 4], &["tcp/10.0.0.5:7447"])]);
    // A member whose peer is an address nothing can be sent to from an IPv4 socket.
    let dead = asking(SocketAddr::from(([0, 0, 0, 0], 0)));
    let members = ScoutMembers::asking([dead, asking(responder.at)]);
    let (_, list) = run_window(&host::Clock, members, params(3_000, true));

    assert_eq!(list.discovered_locator(), Some("tcp/10.0.0.5:7447"));
}

/// With no ask member the group socket asks, the floor a host whose interface enumeration fails
/// still scouts on where the session's `scout-group-socket` policy opens the group socket.
#[cfg(feature = "scout-group-socket")]
#[test]
fn the_group_socket_asks_when_nothing_else_can() {
    let responder = Responder::start(vec![hello_datagram(0, &[0x66; 4], &["tcp/10.0.0.6:7447"])]);
    let members = ScoutMembers::asking(Vec::new()).listening_on_group(
        wz_runtime_posix::multicast::ScoutGroupSocket {
            socket: member_socket(),
            peer: responder.at,
            keeps: wz_runtime_posix::multicast::Destinations::unjudged(),
        },
    );
    assert_eq!(
        members.askers(),
        1,
        "the group socket asks because there is no ask socket"
    );
    let (_, list) = run_window(&host::Clock, members, params(3_000, true));
    assert_eq!(list.discovered_locator(), Some("tcp/10.0.0.6:7447"));
}

/// With no member at all there is no window, and it ends at once with nothing: on a clock that
/// never moves, so a window that waited for its deadline would never end. A stall guard bounds the
/// wait for its end, on a thread of its own, and is no verdict.
#[test]
fn no_member_is_no_window() {
    const STALL: Duration = Duration::from_secs(10);
    let window = std::thread::spawn(|| {
        run_window(
            &FrozenClock,
            ScoutMembers::<host::UdpSocket>::asking(Vec::new()),
            params(5_000, false),
        )
        .1
        .hellos()
        .is_empty()
    });
    let deadline = Instant::now() + STALL;
    while !window.is_finished() {
        assert!(
            Instant::now() < deadline,
            "stalled: a window with no member waits for a deadline its clock never reaches"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        window.join().expect("the window's thread"),
        "no member, no window: nothing recorded"
    );
}

/// Sockets that name no interface, so a scout asks by what the host's walk finds, each set as the
/// system sets it.
fn auto() -> AskSockets<'static> {
    AskSockets {
        interface: None,
        ttl: None,
        loopback: MulticastLoopback::OsDefault,
    }
}

/// A window whose host has no list of interfaces to walk (Windows) asks by the wildcard, whatever
/// the session's `scout-wildcard-ask` policy says, as zenoh-pico's scout opens its one link on no
/// interface where it has no interface iterator; one whose walk found no interface of the group's
/// family asks by it only under that policy, and one whose walk found an interface asks by that
/// alone. Turned red by a window that asks nobody where the walk could not be made (the `None` arm
/// of `members_walked`'s walk), the window an open with no locator scouts with on Windows, which
/// then fails at once instead of after its budget; by the wildcard asked beside an address found;
/// and by a walk asked for the interfaces of the other family than the group's.
#[test]
fn a_window_with_no_list_to_walk_asks_by_the_wildcard() {
    let group = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 91, 81)), 47_481);
    let pico = ask(group, None, 100);
    let zenoh = ScoutAsk {
        wildcard: true,
        multicast_interfaces: true,
        ..pico
    };
    let over = |asked: &ScoutAsk, walked: Option<&[Ipv4Addr]>| {
        members_walked::<host::UdpSocket>(asked, &auto(), |v6, ask_by| {
            assert_eq!(
                v6,
                asked.group.is_ipv6(),
                "the walk is of the group's family"
            );
            for local in walked.unwrap_or_default() {
                ask_by((*local).into());
            }
            walked.is_some()
        })
    };
    for asked in [&pico, &zenoh] {
        assert_eq!(
            over(asked, None).askers(),
            1,
            "wildcard policy {}: no list to walk, one ask socket on the wildcard",
            asked.wildcard
        );
        assert_eq!(
            over(asked, Some(&[Ipv4Addr::LOCALHOST])).askers(),
            1,
            "wildcard policy {}: an interface found is asked by alone",
            asked.wildcard
        );
    }
    assert!(
        over(&pico, Some(&[])).is_empty(),
        "a walk that found no interface asks nobody under the default policy"
    );
    assert_eq!(
        over(&zenoh, Some(&[])).askers(),
        1,
        "a walk that found no interface asks by the wildcard under the policy"
    );
    let v6 = ask(
        SocketAddr::new(
            IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x91)),
            47_481,
        ),
        None,
        100,
    );
    assert!(
        over(&v6, Some(&[])).is_empty(),
        "an IPv6 group's walk that found no interface asks nobody"
    );
}

/// The rule a window and a survey both ask by the wildcard under: always where the walk could not
/// be made, under the policy where it found nothing, never beside an address it found. Turned red
/// by a rule that leaves a host with no list to walk asking nobody.
#[test]
fn the_wildcard_stands_in_for_a_walk_that_could_not_be_made() {
    assert!(asks_by_the_wildcard(None, false));
    assert!(asks_by_the_wildcard(None, true));
    assert!(!asks_by_the_wildcard(Some(false), false));
    assert!(asks_by_the_wildcard(Some(false), true));
    assert!(!asks_by_the_wildcard(Some(true), false));
    assert!(!asks_by_the_wildcard(Some(true), true));
}

/// The public entry points hand the peers over after the window, last responder first, and count
/// them. Over the host's own multicast sockets, so it runs where a group can be joined; it asserts
/// only what must hold anywhere: a window nobody answers delivers nothing and returns on time.
#[test]
fn the_public_window_finds_nothing_on_a_group_nobody_answers() {
    let before = host::Clock.now_us();
    let mut seen = 0usize;
    // A group and port nothing else is expected to use.
    let delivered = run_scout::<host::UdpSocket, _>(
        &host::Clock,
        ask(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 91, 77)), 47_477),
            Some([0x77; 16].into()),
            150,
        ),
        auto(),
        &mut HelloTable::over(&mut [0u8; 2048]).expect("the bytes hold the marks"),
        |_| seen += 1,
    );
    let after = host::Clock.now_us();
    assert_eq!((delivered, seen), (0, 0));
    assert!(
        ran_to_its_deadline(before, after, 150),
        "a public window nobody answers runs to its deadline, ended within {} us",
        after - before
    );
}

/// The Rust preset's window keeps zenoh's collection: it records every Hello, past what a table
/// holds, each with its locators. A window recording in a table records `MAX_SCOUT_HELLOS` and
/// counts the rest. Turned red by a bound on the collection, or a table that grows past its count.
#[test]
fn the_collection_has_no_bound_and_a_table_counts_past_its_count() {
    let past = caps::MAX_SCOUT_HELLOS + 2;
    let hellos: Vec<Vec<u8>> = (1..=past)
        .map(|zid| hello_datagram(1, &[zid as u8], &["tcp/10.0.0.1:7447"]))
        .collect();
    let params = ScoutParams {
        what: WHAT,
        zid: Some([0xAA].into()),
        timeout_ms: 1_000,
        exit_on_first: false,
    };
    let pump = |record: &mut dyn HelloRecord| {
        let mut window = ScoutWindow::new(params.clone());
        assert!(window.open().is_some());
        window.sent(0, true);
        for datagram in &hellos {
            window.datagram(record, datagram);
        }
    };

    let mut collected = HelloList::new();
    pump(&mut collected);
    let all = collected.hellos();
    assert_eq!(all.len(), past, "the collection records every Hello");
    assert_eq!(all[past - 1].locators, ["tcp/10.0.0.1:7447"]);

    let mut bytes = vec![0u8; TABLE_BYTES];
    let mut kept = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    pump(&mut kept);
    assert_eq!(kept.len(), caps::MAX_SCOUT_HELLOS);
    assert_eq!(kept.refused(), 2);
    assert_eq!(kept.first().map(|hello| read(hello).0.zid[0]), Some(1));
}

/// A window holds no table and no buffer: what it records and reads into are its host's, lent
/// to each call, so the window a host keeps on a stack is smaller than one Hello's record. Turned
/// red by a table, or a row of one, moved into the window.
#[test]
fn a_window_holds_no_table() {
    let window = core::mem::size_of::<ScoutWindow>();
    let record = hello_wire_bytes(caps::SCOUT_HELLO_LOCATORS, caps::MAX_LOCATOR_LEN);
    assert!(
        window < record,
        "the window ({window} B) is smaller than one Hello's record ({record} B)"
    );
}

/// A window over a table counts each verdict of the datagrams it drops, records its answer in the
/// table, and the table's first Hello is what it discovered. Turned red by a window over a table
/// that records elsewhere, or counts a datagram twice.
#[test]
fn a_window_over_a_table_records_in_it() {
    let mut bytes = vec![0u8; TABLE_BYTES];
    let mut kept = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    let mut window = ScoutWindow::new(params(1_000, false));
    let scout = window.open().expect("a window opens with a Scout");
    window.sent(0, true);
    // Its own Scout looped back, a Hello cut short, and an answer.
    window.datagram(&mut kept, &scout);
    window.datagram(&mut kept, &[0x22, 0x09]);
    window.datagram(
        &mut kept,
        &hello_datagram(1, &[0x44; 4], &["tcp/10.0.0.4:7447"]),
    );
    let counts = window.ignored_counts();
    #[cfg(feature = "scout-rx-verdicts")]
    assert_eq!((counts.self_echo, counts.undecodable), (1, 1));
    assert_eq!(
        counts.total(),
        2,
        "every datagram not taken is counted once"
    );
    assert_eq!((kept.len(), kept.refused()), (1, 0));
    let (first, locators) = read(kept.first().expect("the answer is recorded"));
    assert_eq!(first.zid[0], 0x44);
    assert_eq!(locators, ["tcp/10.0.0.4:7447"]);
}

/// A window over a table reads a datagram it does not take for its verdict only when its host
/// asks (the session's `scout-rx-verdicts` policy): off, as zenoh-pico's one error, its own Scout
/// looped back and a Hello cut short are counted in one count and under no verdict; on, each under
/// its own. Turned red by a window that reads verdicts whatever `read_verdicts` was told, or never.
#[cfg(feature = "scout-rx-verdicts")]
#[test]
fn a_window_reads_verdicts_only_where_its_host_asks() {
    for verdicts in [false, true] {
        let mut bytes = vec![0u8; TABLE_BYTES];
        let mut kept = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
        let mut window = ScoutWindow::new(params(1_000, false));
        window.read_verdicts(verdicts);
        let scout = window.open().expect("a window opens with a Scout");
        window.sent(0, true);
        window.datagram(&mut kept, &scout);
        window.datagram(&mut kept, &[0x22, 0x09]);
        let counts = window.ignored_counts();
        assert_eq!(
            counts.total(),
            2,
            "every datagram not taken is counted once"
        );
        let by_verdict = if verdicts { (1, 1) } else { (0, 0) };
        assert_eq!(
            (counts.self_echo, counts.undecodable),
            by_verdict,
            "verdicts read: {verdicts}"
        );
    }
}

/// The window reads each datagram into the bytes its caller lends the table and no further: a Hello
/// longer than them is read cut short and recorded nowhere, as zenoh-pico's read into its multicast
/// batch cuts one. Turned red by a window that reads into a buffer of its own.
#[test]
fn the_window_reads_into_the_bytes_its_caller_lends() {
    let responder = Responder::start(vec![hello_datagram(1, &[0x55; 4], &["tcp/10.0.0.5:7447"])]);
    let short = datagram_answers(
        ask(responder.at, Some([0xAA, 0xBB].into()), 300),
        &mut [0u8; MARKS_BYTES + 8],
    );
    assert!(
        short.is_empty(),
        "a Hello cut to the bytes is recorded nowhere"
    );
    let whole = datagram_answers(
        ask(responder.at, Some([0xAA, 0xBB].into()), 300),
        &mut [0u8; 2048],
    );
    assert_eq!(
        whole.first().map(|(zid, _)| *zid),
        Some(0x55),
        "CONTROL: bytes of the batch read the whole Hello"
    );
}

/// A survey asks again at the start of each window and lends each Hello of a role it asked for as
/// the window takes it: a budget past the first period is two windows and two Scouts, the peer that
/// answers both is lent twice, the first time inside the first window, and the client the survey
/// did not ask for never. Turned red by a survey that asked once, held its Hellos to a window's
/// end, lent a role it was not asked for, or returned before its budget.
#[cfg(feature = "scout-survey")]
#[test]
fn a_survey_asks_each_window_and_lends_each_hello_as_it_arrives() {
    let responder = Responder::start(vec![
        hello_datagram(1, &[0x22; 4], &["tcp/10.0.0.2:7447"]),
        hello_datagram(2, &[0x33; 4], &["tcp/10.0.0.3:7447"]),
    ]);
    let members = ScoutMembers::asking([asking(responder.at)]);
    let budget_ms = SCOUT_INITIAL_PERIOD_MS + 300;
    let mut lent = Vec::new();
    let mut buffer = vec![0u8; 65_507];
    let before = host::Clock.now_us();
    survey_over(
        &mut HostIo {
            members,
            clock: &host::Clock,
        },
        ask(responder.at, None, budget_ms),
        &mut buffer,
        |hello| {
            lent.push((hello.zid[0], host::Clock.now_us()));
            true
        },
    );
    let after = host::Clock.now_us();

    assert_eq!(responder.scouts(), 2, "a Scout at the start of each window");
    assert_eq!(
        lent.iter().map(|(zid, _)| *zid).collect::<Vec<_>>(),
        [0x22, 0x22],
        "the peer once for each Scout, the client never"
    );
    assert!(
        lent[0].1 - before < SCOUT_INITIAL_PERIOD_MS * 1_000,
        "the first Hello is lent inside the first window, {} us in",
        lent[0].1 - before
    );
    assert!(
        ran_to_its_deadline(before, after, budget_ms),
        "a survey runs to its budget, ended within {} us",
        after - before
    );
}

/// A survey with no socket to ask on finds nobody and still returns only once its budget has
/// passed, as zenoh-c's `z_scout` sleeps its timeout whatever its scout finds. Turned red by a
/// survey that returned when it had no socket.
#[cfg(feature = "scout-survey")]
#[test]
fn a_survey_with_no_socket_waits_out_its_budget() {
    let mut lent = 0usize;
    let before = host::Clock.now_us();
    survey_over(
        &mut HostIo {
            members: ScoutMembers::<host::UdpSocket>::asking([]),
            clock: &host::Clock,
        },
        ask(SocketAddr::from((Ipv4Addr::LOCALHOST, 9)), None, 150),
        &mut [0u8; 64],
        |_| {
            lent += 1;
            true
        },
    );
    let after = host::Clock.now_us();

    assert_eq!(lent, 0);
    assert!(
        ran_to_its_deadline(before, after, 150),
        "ended within {} us",
        after - before
    );
}

/// A survey that can be stopped and has no budget ends once it is told to, whether it is told
/// within a window, as it reads a socket nobody answers on, or between windows, with no socket to
/// read: only the stop ends it, so a survey that did not look at it would not return. Turned red
/// by a window that waits past its stop, or a wait between windows that does not look.
#[cfg(feature = "scout-survey")]
#[test]
fn a_survey_for_a_sessions_life_ends_once_it_is_told_to_stop() {
    for members in [
        ScoutMembers::<host::UdpSocket>::asking([asking(SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            9,
        )))]),
        ScoutMembers::<host::UdpSocket>::asking([]),
    ] {
        let looks = core::cell::Cell::new(0usize);
        let stop = || {
            looks.set(looks.get() + 1);
            looks.get() > 3
        };
        let mut lent = 0usize;
        survey_over_until::<true, _>(
            &mut HostIo {
                members,
                clock: &host::Clock,
            },
            ask(SocketAddr::from((Ipv4Addr::LOCALHOST, 9)), None, u64::MAX),
            &mut [0u8; 64],
            |_| {
                lent += 1;
                true
            },
            &stop,
        );
        assert_eq!(lent, 0);
        assert!(looks.get() > 3, "the survey ended before it was told to");
    }
}

/// A survey ends as soon as its hand-off declines: on a clock that never moves its budget never
/// passes, so only the decline ends it, after one Scout and with the Hello it declined at the only
/// one lent. Turned red by a survey that went on reading, or asking, after the hand-off declined.
#[cfg(feature = "scout-survey")]
#[test]
fn a_survey_ends_when_its_hand_off_declines() {
    let responder = Responder::start(vec![
        hello_datagram(0, &[0x11; 4], &["tcp/10.0.0.1:7447"]),
        hello_datagram(1, &[0x22; 4], &["tcp/10.0.0.2:7447"]),
    ]);
    let members = ScoutMembers::asking([asking(responder.at)]);
    let mut lent = Vec::new();
    let mut buffer = vec![0u8; 65_507];
    survey_over(
        &mut HostIo {
            members,
            clock: &FrozenClock,
        },
        ask(responder.at, None, 5_000),
        &mut buffer,
        |hello| {
            lent.push(hello.zid[0]);
            false
        },
    );

    assert_eq!(lent, [0x11], "nothing is lent after the decline");
    assert_eq!(responder.scouts(), 1, "no Scout after the decline");
}

/// `scouting/multicast/interface` names its interfaces by address of the group's family or by name,
/// comma-separated and trimmed; a name the host does not know names none. Turned red by a reading
/// that kept the spaces, named an interface for a group of the other family, or fell back on the
/// wildcard where the names name none.
#[cfg(feature = "scout-survey")]
#[test]
fn a_survey_names_its_interfaces_by_address_and_leaves_out_what_names_none() {
    let addresses =
        |text, v6| -> Vec<IpAddr> { named(text, v6).iter().map(|held| held.address).collect() };
    let items = " 127.0.0.1,203.0.113.9 , ::1, wz-no-such-interface";
    assert_eq!(
        addresses(items, false),
        [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9)),
        ]
    );
    assert_eq!(addresses(items, true), [IpAddr::V6(Ipv6Addr::LOCALHOST)]);
    let group = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 255, 91, 82)), 47_482);
    let zenoh = ScoutAsk {
        wildcard: true,
        multicast_interfaces: true,
        ..ask(group, None, 100)
    };
    let none = AskSockets {
        interface: Some("wz-no-such-interface"),
        ..auto()
    };
    assert!(
        members_by::<host::UdpSocket>(&zenoh, &none).is_empty(),
        "a name that names none is not the wildcard"
    );
    #[cfg(target_os = "linux")]
    assert_eq!(
        addresses("lo", false),
        [IpAddr::V4(Ipv4Addr::LOCALHOST)],
        "a name is its interface's first IPv4 address"
    );
}

/// A survey of an IPv6 group named by the IPv6 address of an interface asks by that interface and
/// lends the Hello its responder answers with; an IPv4 address it is named by asks nobody, beside
/// the IPv6 one or alone. Needs the host's IPv6 loopback, which stands in for the group. Turned red
/// by a survey that asked an IPv6 group by no socket, or by an IPv4 one.
#[cfg(feature = "scout-survey")]
#[test]
fn a_survey_asks_an_ipv6_group_by_the_interface_named_by_its_address() {
    let responder = Responder::start_at(
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        vec![hello_datagram(1, &[0x66; 4], &["tcp/[::1]:7447"])],
    );
    let sockets = |interface| AskSockets {
        interface: Some(interface),
        ttl: None,
        loopback: MulticastLoopback::OsDefault,
    };
    let scout = ask(responder.at, None, 300);
    assert_eq!(
        members_by::<host::UdpSocket>(&scout, &sockets("127.0.0.1")).askers(),
        0,
        "an IPv4 address asks no IPv6 group"
    );
    assert_eq!(
        members_by::<host::UdpSocket>(&scout, &sockets("127.0.0.1, ::1")).askers(),
        1,
        "the IPv6 address of the two asks"
    );
    let members = members_by::<host::UdpSocket>(&scout, &sockets("::1"));
    assert_eq!(members.askers(), 1);
    let mut lent = Vec::new();
    survey_over(
        &mut HostIo {
            members,
            clock: &host::Clock,
        },
        scout,
        &mut vec![0u8; 65_507],
        |hello| {
            lent.push(hello.zid[0]);
            true
        },
    );
    assert_eq!(lent, [0x66]);
    assert_eq!(responder.scouts(), 1);
}

/// An ask socket's loopback is set as the session's policy says and left alone where it says the
/// system's. Turned red by `On` and `Off` read the other way round, or a socket set where the policy
/// leaves it. A value the build's domain leaves out reaches no socket, so it is not asked here.
#[test]
fn an_ask_sockets_loopback_is_the_policys() {
    let mut asked = 0;
    for (loopback, set) in [
        (MulticastLoopback::On, Some(true)),
        (MulticastLoopback::Off, Some(false)),
        (MulticastLoopback::OsDefault, None),
    ] {
        if MulticastLoopback::DOMAIN.contains(loopback) {
            assert_eq!(loopback_set(loopback), set, "{loopback:?}");
            asked += 1;
        }
    }
    assert!(asked > 0, "a build's domain holds a value");
}

/// An ask socket takes the hop limit and the loopback a survey states, and a hop limit no
/// socket can carry is refused, which leaves that socket out of the survey. Turned red by a hop
/// limit cut to a byte rather than refused.
#[cfg(feature = "scout-survey")]
#[test]
fn an_ask_socket_takes_the_hop_limit_and_loopback_it_is_set() {
    let options = |ttl| AskSockets {
        interface: None,
        ttl,
        loopback: MulticastLoopback::OsDefault,
    };
    let socket = member_socket();
    assert!(takes_options(&socket, &options(None)));
    assert!(
        takes_options(&socket, &options(Some(1))),
        "CONTROL: a hop of one"
    );
    assert!(
        !takes_options(&socket, &options(Some(256))),
        "a hop limit past a byte is refused"
    );
    assert!(takes_options(
        &socket,
        &AskSockets {
            loopback: MulticastLoopback::Off,
            ..options(None)
        }
    ));
}

/// Whether the host loops the multicast datagrams of `socket` back to its own members, read of the
/// kernel through a descriptor of this call's own for the socket, found by the port it alone holds.
#[cfg(feature = "scout-survey")]
fn loops_back(socket: &host::UdpSocket) -> bool {
    use std::os::fd::{BorrowedFd, RawFd};

    use wz_runtime_coop::udp_link::DatagramSocket;

    let at = socket.local();
    std::fs::read_dir("/dev/fd")
        .expect("the process's descriptors")
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<RawFd>().ok())
        .filter_map(|fd| {
            // SAFETY: the borrow lasts for the call, which duplicates the descriptor or answers
            // an error where another thread closed it.
            let held = unsafe { BorrowedFd::borrow_raw(fd) };
            held.try_clone_to_owned().ok().map(UdpSocket::from)
        })
        .find(|held| held.local_addr().is_ok_and(|bound| bound == at))
        .expect("the socket is among the process's descriptors")
        .multicast_loop_v4()
        .expect("the socket's loopback is read")
}

/// An ask socket is looped back as the session's `multicast-loopback` policy says, each value the
/// build holds: `os-default` leaves the socket as the system makes one. Turned red by a socket
/// left on the system's loopback whatever the policy, or by the two values set the other way round.
#[cfg(feature = "scout-survey")]
#[test]
fn an_ask_socket_is_looped_back_as_its_sessions_policy_says() {
    use wz_session_core::policy::SessionPolicy;

    let made = loops_back(&member_socket());
    for value in [
        MulticastLoopback::OsDefault,
        MulticastLoopback::On,
        MulticastLoopback::Off,
    ] {
        let mut policy = SessionPolicy::defaults();
        if policy.select_multicast_loopback(value).is_err() {
            continue;
        }
        let socket = member_socket();
        let sockets = AskSockets {
            interface: None,
            ttl: None,
            loopback: policy.multicast_loopback(),
        };
        assert!(takes_options(&socket, &sockets));
        let expected = match value {
            MulticastLoopback::OsDefault => made,
            MulticastLoopback::On => true,
            MulticastLoopback::Off => false,
        };
        assert_eq!(loops_back(&socket), expected, "{value:?}");
    }
}

/// The sockets a survey of a plan asks by are the plan's interfaces and hop limit and the session's
/// loopback policy, and no value of the build. Turned red by any of the three left at its default.
#[cfg(all(feature = "scout-survey", feature = "open-plan"))]
#[test]
fn a_plans_ask_sockets_are_its_own_and_its_sessions() {
    use wz_open_plan::scouting_plan::ScoutingPlan;
    use wz_open_plan::zenoh_config::ZenohNodeConfig;
    use wz_session_core::policy::SessionPolicy;

    let mut node = ZenohNodeConfig::default();
    node.scout_multicast_interface = Some(String::from("lo"));
    node.scout_multicast_ttl = Some(4);
    let plan = ScoutingPlan::for_scout(&node, WHAT).expect("a plan");
    for value in [MulticastLoopback::On, MulticastLoopback::Off] {
        let mut policy = SessionPolicy::defaults();
        if policy.select_multicast_loopback(value).is_err() {
            continue;
        }
        let sockets = sockets_of(&plan, &policy);
        assert_eq!((sockets.interface, sockets.ttl), (Some("lo"), Some(4)));
        assert_eq!(sockets.loopback, value);
    }
}
