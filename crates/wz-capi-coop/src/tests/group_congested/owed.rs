// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An answer the group's socket refuses part of, under the policy that keeps a datagram the socket
//! refused (`multicast-send-hold`, on): what a member is answered is owed, never queued, and gone
//! on with by a later walk from where it stopped, its `DeclareFinal` last, or, where the build goes
//! on with none, declared to the group again; a Final a query owes stays in the group's row. Member
//! 1's stack refuses datagrams as its [`Gate`] says, on the simulated world's clock and under each
//! seed of `SEEDS`, stepped by the test's turns in every form of the engine's calls.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use wz_capi_port::SessionDrive;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::multicast_params::MulticastParams;
#[cfg(any(
    feature = "queryable",
    all(feature = "liveliness", not(feature = "group-answer-resume"))
))]
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::policy::MulticastSendHold;

use crate::tests::app_links;
use crate::tests::group_said::{
    ask, declarations, said, said_in, subscribe, subscribers_on, Said, ASKING,
};
use crate::tests::group_stack::{
    member_config, MemberStack, Network, Turns, WorldMember, GROUP, TURN_MS,
};
#[cfg(any(
    feature = "queryable",
    all(feature = "liveliness", not(feature = "group-answer-resume"))
))]
use crate::tests::group_wire::walk_datagram;
use crate::tests::group_wire::{beacon_under, hand_in, params};
use crate::tests::sim::each_seed;
use crate::EngineHold;

/// The JOINs a session says as it opens: the first, and those close behind it. A test that reads a
/// group at rest begins behind the last of them.
#[cfg(any(feature = "listen", feature = "threads"))]
const OPENING_JOINS: usize = 1 + wz_session_core::multicast_dispatch::JOINS_BEGUN as usize;

/// The group socket of member 1's stack: it takes every datagram until the one that
/// carries the `fill_at`th declaration answering `interest` (from 1; none at `0`), which
/// fills it, and takes none while it is full, answering would-block.
#[derive(Default)]
struct Gate {
    interest: u64,
    fill_at: usize,
    answered: AtomicUsize,
    full: AtomicBool,
    /// How many KeepAlives it refused.
    #[cfg(any(feature = "listen", feature = "threads"))]
    kept_silent: AtomicUsize,
    link: Mutex<Option<LinkHandle>>,
}

impl Gate {
    /// Count the declarations answering the gate's Interest that `bytes` carries, and say
    /// whether this datagram is the one that fills the socket.
    fn fills(&self, bytes: &[u8]) -> bool {
        let mut said = Vec::new();
        said_in(bytes, Some(self.interest), &mut said);
        let answers = declarations(&said).len();
        let before = self.answered.fetch_add(answers, SeqCst);
        answers > 0 && before < self.fill_at && self.fill_at <= before + answers
    }
}

/// Member 1's stack behind its [`Gate`].
struct Refusing {
    stack: MemberStack,
    gate: Arc<Gate>,
}

impl AppPort for Refusing {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        let opened = self.stack.open(link, kind, locator);
        if opened == ProgramOpen::Up {
            *self.gate.link.lock().unwrap() = Some(link);
        }
        opened
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        if !self.gate.full.load(SeqCst) && self.gate.fills(bytes) {
            self.gate.full.store(true, SeqCst);
        }
        if self.gate.full.load(SeqCst) {
            #[cfg(any(feature = "listen", feature = "threads"))]
            if bytes == [wz_session_core::wire_const::T_MID_KEEP_ALIVE] {
                self.gate.kept_silent.fetch_add(1, SeqCst);
            }
            return ProgramSend::WouldBlock;
        }
        self.stack.send(link, bytes)
    }

    fn close(&self, link: LinkHandle) {
        self.stack.close(link);
    }
}

/// The transport of member 1's stack behind `gate`.
fn refusing(network: &Arc<Network>, gate: &Arc<Gate>) -> TransportHold {
    let own = Arc::new(Mutex::new(None));
    let transport = AppTransport::over_port(
        AppLinkTable::new(),
        Refusing {
            stack: MemberStack {
                network: Arc::clone(network),
                member: 1,
                transport: Arc::clone(&own),
            },
            gate: Arc::clone(gate),
        },
        None,
    );
    *own.lock().unwrap() = Some(TransportHold::loose(&transport));
    transport
}

/// The batch of member 1's group, which holds one declaration of a [`long`] key and no two: an answer
/// is told in as few datagrams as hold it, and one the socket refuses part of takes more than one.
const BATCH: u16 = 400;

/// The key `name` under `of`, longer than half of [`BATCH`].
fn long(of: &str, name: &str) -> String {
    format!("{of}/{}/{name}", "k".repeat(usize::from(BATCH) / 2))
}

/// The JOIN of the member that asks, of the group's batch.
fn join() -> Vec<u8> {
    beacon_under(&MulticastParams {
        batch_size: BATCH,
        ..params(ASKING)
    })
}

/// A session of member 1, telling the group its entities, over a stack behind `gate`,
/// whose group keeps what its full socket refuses; and its transport.
fn open_refusing(
    turns: &Turns,
    network: &Arc<Network>,
    gate: &Arc<Gate>,
) -> (EngineHold<WorldMember>, TransportHold) {
    open_refusing_under(turns, network, gate, MulticastSendHold::On)
}

/// [`open_refusing`], whose group does with what its full socket refuses as `hold` says. The member
/// that asks was heard long enough ago that the group was told what a member met anew is: what is
/// said from here on is said to its asks.
fn open_refusing_under(
    turns: &Turns,
    network: &Arc<Network>,
    gate: &Arc<Gate>,
    hold: MulticastSendHold,
) -> (EngineHold<WorldMember>, TransportHold) {
    let transport = refusing(network, gate);
    let mut config = member_config(1, GROUP);
    config.groups[0].profile.batch_size = BATCH;
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_multicast_send_hold(hold)
        .expect("the build carries the hold");
    let links = app_links(SessionTransport::new(transport.clone(), &config.limits));
    let member = turns
        .open_links_under(links, config, policy)
        .expect("the member joins");
    hand_in(network, 1, ASKING, &join());
    for _ in 0..1_000 / TURN_MS {
        turns.turn();
    }
    (member, transport)
}

/// The socket behind `gate` takes datagrams again, and `transport` is told so.
fn writable(gate: &Gate, transport: &AppTransport) {
    gate.full.store(false, SeqCst);
    let link = gate.link.lock().unwrap().expect("the group was joined");
    let _ = transport.event(link, ProgramEvent::Writable);
}

/// A few of the row's ticks past what a test waited for: what a step that owed more would send.
fn read_on(turns: &Turns) {
    for _ in 0..4 * u64::from(crate::engine::GROUP_TICK_MS) / TURN_MS {
        turns.turn();
    }
}

/// A KeepAlive the socket refuses, in a session that keeps no refused datagram for its group, is
/// owed the session's next step, whose JOIN is as good a sign of life: it leaves by the first step
/// after the socket takes datagrams again, not an interval later. The CONTROLS are that the socket
/// refused one KeepAlive and that no JOIN left meanwhile. Turned red by a refused KeepAlive left to
/// the next tick (`GroupTx::own_sends`), or by a tick that does not tell one was refused
/// (`drive::end_group_tick`). Run under each seed of `SEEDS`, on the simulated world's clock.
#[cfg(any(feature = "listen", feature = "threads"))]
#[test]
fn a_keep_alive_the_socket_refuses_leaves_as_a_join_by_the_next_step() {
    use wz_session_core::multicast_params::GroupJoinRule;
    use wz_session_core::policy::SessionPolicy;

    each_seed(|seed| {
        let mut policy = SessionPolicy::defaults();
        // Only a pico group keeps itself alive between its JOINs with nothing stated.
        if policy.select_group_join_rule(GroupJoinRule::Pico).is_err() {
            return;
        }
        policy
            .select_multicast_send_hold(MulticastSendHold::Off)
            .expect("a group may keep nothing its socket refused");
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate::default());
        let transport = refusing(&network, &gate);
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 3_000;
        config.groups[0].profile.join_interval_ms = 600_000;
        let turns = Turns::new(seed);
        let links = app_links(SessionTransport::new(transport.clone(), &config.limits));
        let member = turns
            .open_links_under(links, config, policy)
            .expect("the member joins");
        turns.until("the JOINs of the open", || {
            network.beacons_of(1) == OPENING_JOINS
        });
        gate.full.store(true, SeqCst);
        turns.until("the socket to refuse a KeepAlive", || {
            gate.kept_silent.load(SeqCst) > 0
        });
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS,
            "CONTROL: no JOIN left meanwhile"
        );
        writable(&gate, &transport);
        turns.turn();
        assert_eq!(
            network.beacons_of(1),
            OPENING_JOINS + 1,
            "the JOIN owed for the KeepAlive"
        );
        SessionDrive::close(&*member);
    });
}

/// A KeepAlive a program sends at a full socket, in a session that keeps no refused datagram for its
/// group, is owed the session's next step as its JOIN is, which is as good a sign of life: it leaves by
/// the first step after the socket takes datagrams again. The CONTROLs are that the socket refused the
/// KeepAlive and that no JOIN left meanwhile. Turned red by a KeepAlive a program sent that is refused
/// and owed by none (`GroupTx::keep_alive_now`). Run under each seed of `SEEDS`.
#[cfg(any(feature = "listen", feature = "threads"))]
#[test]
fn a_keep_alive_a_program_sends_at_a_full_socket_leaves_as_a_join() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate::default());
        let (member, transport) =
            open_refusing_under(&turns, &network, &gate, MulticastSendHold::Off);
        let before = network.beacons_of(1);
        gate.full.store(true, SeqCst);
        assert_eq!(SessionDrive::send_keep_alive(&*member), Ok(()));
        assert_eq!(gate.kept_silent.load(SeqCst), 1, "CONTROL: refused");
        turns.turn();
        assert_eq!(network.beacons_of(1), before, "CONTROL: no JOIN left");
        writable(&gate, &transport);
        turns.turn();
        assert_eq!(network.beacons_of(1), before + 1, "the JOIN owed for it");
        SessionDrive::close(&*member);
    });
}

/// A group whose program's stack has no room for a datagram keeps it, and its row is due when it
/// would be with nothing kept: what the read waits for is the stack's room beside the group's
/// input, and the program's word that it takes datagrams again is what the next step sends the kept
/// one by, once. The CONTROLS are the wait and the due with nothing kept, which the group is back at once
/// the datagram left. Turned red by a row due again a
/// tick after each step (`GroupPump::due_us`), by a wait for the group's input alone
/// (`GroupFace::input`), or by a step that waits for nothing left to stand though the room it names
/// has no mark (`Session::look_stands`). Run under each seed of `SEEDS`, on the simulated world's
/// clock.
#[cfg(all(feature = "push", any(feature = "listen", feature = "threads")))]
#[test]
fn a_group_whose_stack_is_full_is_due_no_step_until_it_has_room() {
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate::default());
        let transport = refusing(&network, &gate);
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = 600_000;
        config.groups[0].profile.join_interval_ms = 600_000;
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_multicast_send_hold(MulticastSendHold::On)
            .expect("the build carries the hold");
        let turns = Turns::new(seed);
        let links = app_links(SessionTransport::new(transport.clone(), &config.limits));
        let member = turns
            .open_links_under(links, config, policy)
            .expect("the member joins");
        turns.until("the JOINs of the open", || {
            network.beacons_of(1) == OPENING_JOINS
        });
        for _ in 0..2 {
            turns.turn();
        }
        let sent = || network.datagrams.lock().unwrap().len();
        let waits_room = || {
            let waits = member.group_waits();
            assert_eq!(waits.len(), 1, "the one group's wait");
            assert!(waits[0].input, "the group is read meanwhile");
            waits[0].room
        };
        // Whether the group's row is due no sooner than with nothing kept, half a minute aside: a
        // send may move the group's own due, and moves it by less.
        let row_due = || member.group_row_due_us().expect("the group's row");
        let quiet_us = row_due();
        let rests = || row_due().saturating_add(30_000_000) > quiet_us;
        let before = sent();
        assert!(
            quiet_us > turns.now_us().saturating_add(60_000_000),
            "CONTROL: nothing is due for a minute"
        );
        assert!(!waits_room(), "CONTROL: nothing kept");

        gate.full.store(true, SeqCst);
        member
            .publish_on_wire_all(
                "demo/group/kept",
                &WireKey::literal(),
                b"kept",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the group's link keeps");
        for _ in 0..3 {
            turns.turn();
            assert!(
                rests(),
                "seed {seed:#x}: nothing more is due for the kept datagram: {} against {quiet_us}",
                row_due()
            );
            assert!(waits_room(), "seed {seed:#x}: its room is waited for");
        }
        assert_eq!(sent(), before, "CONTROL: the stack took nothing");

        writable(&gate, &transport);
        turns.turn();
        assert_eq!(sent(), before + 1, "seed {seed:#x}: sent by the next step");
        turns.turn();
        assert_eq!(sent(), before + 1, "seed {seed:#x}: once");
        assert!(rests(), "seed {seed:#x}: {} against {quiet_us}", row_due());
        assert!(!waits_room(), "seed {seed:#x}: nothing is kept");
        SessionDrive::close(&*member);
    });
}

/// A member's Interest whose second declaration the socket refuses is owed, with no Final sent. Once the
/// socket takes datagrams again, the refused declaration leaves from where the group kept it, and the
/// answer goes on past it, as a link's does: its one Final last. Where a member's Interest is kept until
/// it is answered (`interest-answer`) each declaration is told once; where it is not, the answer was
/// begun again apart from what else is told, as what left of it is not known, and those before the
/// refusal are told twice. Nothing of it is counted as dropped. CONTROL: the first declaration left
/// before the socket filled. Turned red by an answer that sends its Final past the refusal
/// (`MemberAnswer::step`), by an owed answer no step goes on with (`GroupNotes::answers_go_on`), by one
/// written again from its first row, or by a refusal counted as a drop.
#[cfg(feature = "group-answer-resume")]
#[test]
fn an_answer_the_socket_refuses_part_of_is_owed_and_goes_on_with_one_final() {
    const INTEREST: u64 = 11;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate {
            interest: INTEREST,
            fill_at: 2,
            ..Gate::default()
        });
        let (session, transport) = open_refusing(&turns, &network, &gate);
        let _first = subscribe(&session, &long("demo/owed", "a"));
        let _second = subscribe(&session, &long("demo/owed", "b"));
        let _third = subscribe(&session, &long("demo/owed", "c"));
        let since = network.datagrams.lock().unwrap().len();
        let drops = session.group_drops();
        ask(&network, join(), subscribers_on(INTEREST, "demo/owed/**"));
        turns.until("the socket to refuse the second declaration", || {
            gate.full.load(SeqCst)
        });
        read_on(&turns);
        assert_eq!(
            declarations(&said(&network, since, Some(INTEREST))),
            [Said::Subscriber],
            "CONTROL: the first declaration, and no Final while the answer is owed"
        );
        writable(&gate, &transport);
        turns.until("the answer's Final", || {
            said(&network, since, Some(INTEREST)).contains(&Said::Final)
        });
        read_on(&turns);
        let twice = if cfg!(feature = "interest-answer") {
            0
        } else {
            2
        };
        let mut whole = vec![Said::Subscriber; 3 + twice];
        whole.push(Said::Final);
        assert_eq!(
            declarations(&said(&network, since, Some(INTEREST))),
            whole,
            "the refused declaration as the socket took it, then the answer, one Final"
        );
        assert_eq!(
            session.group_drops(),
            drops,
            "nothing of the answer was dropped"
        );
        SessionDrive::close(&*session);
    });
}

/// A second member's Interest that comes while the first's answer is owed goes on with the
/// owed answer first; still refused, the second is answered with nothing, no declaration
/// and no Final, and counted as one dropped reply, so a group row owes one answer at most:
/// every declaration is told the group again instead, answering no Interest, once it has room.
/// The first, begun again as it was cut, goes on from there once the socket takes datagrams again,
/// each declaration told once from then on. Turned red by a second answer written past the owed one, by one
/// kept beside it, by a drop left uncounted (`GroupNotes::answer_member`), by an owed
/// answer written again from its first row, or by a dropped one nothing is told again for
/// (`GroupTx::owe_declarations`). Where a member's Interest is kept until it is answered
/// (`interest-answer`, `GroupNotes::keep_asked`), the second waits instead and is answered to its
/// Final, and nothing is dropped.
#[cfg(feature = "group-answer-resume")]
#[test]
fn an_interest_that_comes_while_an_answer_is_owed_is_dropped_and_counted() {
    use wz_session_core::frame_encode::encode_frame_with_interest;
    const FIRST: u64 = 12;
    const SECOND: u64 = 13;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate {
            interest: FIRST,
            fill_at: 2,
            ..Gate::default()
        });
        let (session, transport) = open_refusing(&turns, &network, &gate);
        let _first = subscribe(&session, &long("demo/owed", "a"));
        let _second = subscribe(&session, &long("demo/owed", "b"));
        let _third = subscribe(&session, &long("demo/owed", "c"));
        let since = network.datagrams.lock().unwrap().len();
        let drops = session.group_drops();
        ask(&network, join(), subscribers_on(FIRST, "demo/owed/**"));
        turns.until("the socket to refuse the first answer", || {
            gate.full.load(SeqCst)
        });
        hand_in(
            &network,
            1,
            ASKING,
            &encode_frame_with_interest(1, subscribers_on(SECOND, "demo/owed/**"), true),
        );
        if cfg!(feature = "interest-answer") {
            read_on(&turns);
            assert_eq!(
                declarations(&said(&network, since, Some(SECOND))),
                [],
                "CONTROL: the second waits while the socket is full"
            );
            writable(&gate, &transport);
            for (which, id) in [("first", FIRST), ("second", SECOND)] {
                turns.until(&format!("the {which} answer's Final"), || {
                    said(&network, since, Some(id)).contains(&Said::Final)
                });
            }
            assert_eq!(session.group_drops(), drops, "nothing was dropped");
            SessionDrive::close(&*session);
            return;
        }
        turns.until("the second Interest's answer dropped", || {
            session.group_drops() > drops
        });
        read_on(&turns);
        assert_eq!(
            session.group_drops(),
            drops + 1,
            "one drop: the second answer"
        );
        writable(&gate, &transport);
        turns.until("the first answer's Final", || {
            said(&network, since, Some(FIRST)).contains(&Said::Final)
        });
        read_on(&turns);
        assert_eq!(
            declarations(&said(&network, since, Some(FIRST))),
            [
                Said::Subscriber,
                Said::Subscriber,
                Said::Subscriber,
                Said::Subscriber,
                Said::Subscriber,
                Said::Final
            ],
            "the first, begun again as it was cut, went on once the socket took datagrams"
        );
        assert_eq!(
            declarations(&said(&network, since, Some(SECOND))),
            [],
            "the second answered with nothing, no Final"
        );
        assert_eq!(
            declarations(&said(&network, since, None)),
            [Said::Subscriber, Said::Subscriber, Said::Subscriber],
            "what the second asked, declared to the group again, once each"
        );
        assert_eq!(session.group_drops(), drops + 1, "no other drop");
        SessionDrive::close(&*session);
    });
}

/// Without `group-answer-resume`, a member's Interest whose second declaration the socket
/// refuses has its answer begun again apart from what else is told, as what left of it is not known
/// (`answer_awaited`), and stop before its first, for which there is no room. Once the socket takes
/// datagrams again the refused declaration leaves from where the group's send kept it, and nothing
/// after it: no third declaration, no Final, on any later walk, and nothing counted as dropped. CONTROL: the first declaration left before
/// the socket filled. Turned red by an answer kept past the call that began it
/// (`GroupNotes::answer_member`, `KEEPS_ANSWERS`), by a walk that goes on with it
/// (`GroupNotes::owes_members`), or by a Final sent past the refusal.
#[cfg(not(feature = "group-answer-resume"))]
#[test]
fn an_answer_the_socket_refuses_part_of_stops_there_with_no_final() {
    const INTEREST: u64 = 14;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate {
            interest: INTEREST,
            fill_at: 2,
            ..Gate::default()
        });
        let (session, transport) = open_refusing(&turns, &network, &gate);
        let _first = subscribe(&session, &long("demo/cut", "a"));
        let _second = subscribe(&session, &long("demo/cut", "b"));
        let _third = subscribe(&session, &long("demo/cut", "c"));
        let since = network.datagrams.lock().unwrap().len();
        let drops = session.group_drops();
        ask(&network, join(), subscribers_on(INTEREST, "demo/cut/**"));
        turns.until("the socket to refuse the second declaration", || {
            gate.full.load(SeqCst)
        });
        read_on(&turns);
        assert_eq!(
            declarations(&said(&network, since, Some(INTEREST))),
            [Said::Subscriber],
            "CONTROL: the first declaration, and no Final"
        );
        writable(&gate, &transport);
        turns.until("the refused declaration to leave", || {
            declarations(&said(&network, since, Some(INTEREST))).len() > 1
        });
        read_on(&turns);
        assert_eq!(
            declarations(&said(&network, since, Some(INTEREST))),
            [Said::Subscriber, Said::Subscriber],
            "the refused declaration as the socket took it, and nothing after it"
        );
        assert_eq!(
            session.group_drops(),
            drops,
            "nothing of the answer was counted as dropped"
        );
        SessionDrive::close(&*session);
    });
}

/// The keys of `keys` that member 1 declared to the group from datagram `since` on, answering no
/// Interest, in the order they left.
#[cfg(not(feature = "group-answer-resume"))]
fn declared_again<'k>(network: &Network, since: usize, keys: &'k [String]) -> Vec<&'k str> {
    let datagrams = network.datagrams.lock().unwrap();
    let mut again = Vec::new();
    for (_, datagram) in datagrams[since..].iter().filter(|(from, _)| *from == 1) {
        let mut said = Vec::new();
        said_in(datagram, None, &mut said);
        if declarations(&said).is_empty() {
            continue;
        }
        let names = |key: &&String| datagram.windows(key.len()).any(|b| b == key.as_bytes());
        again.extend(keys.iter().filter(names).map(String::as_str));
    }
    again
}

/// Without `group-answer-resume`, what a member's answer left out where the socket refused it is
/// declared to the group once the socket takes datagrams again, each once and answering no
/// Interest, so the member that asked hears every declaration that stands, whether the group keeps what
/// its full socket refused or not: all of them, as the answer begun again after the refusal found room
/// for none. The CONTROL is that nothing is told again while the socket is full. Turned
/// red by a cut answer that owes nothing (`GroupTx::owe_declarations`), by a walk that begins at the first
/// declaration or past the refused one (`AnswerProgress::stopped_at`), or by one no step makes
/// (`GroupNotes::tell_untold`).
#[cfg(not(feature = "group-answer-resume"))]
#[test]
fn what_a_cut_answer_left_out_is_declared_again_once_the_socket_has_room() {
    const INTEREST: u64 = 15;
    let keys = ["a", "b", "c"].map(|name| long("demo/again", name));
    each_seed(|seed| {
        for hold in [MulticastSendHold::On, MulticastSendHold::Off] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let gate = Arc::new(Gate {
                interest: INTEREST,
                fill_at: 2,
                ..Gate::default()
            });
            let (session, transport) = open_refusing_under(&turns, &network, &gate, hold);
            let _heard = keys.each_ref().map(|key| subscribe(&session, key));
            let since = network.datagrams.lock().unwrap().len();
            ask(&network, join(), subscribers_on(INTEREST, "demo/again/**"));
            turns.until("the socket to refuse the second declaration", || {
                gate.full.load(SeqCst)
            });
            read_on(&turns);
            assert!(
                declared_again(&network, since, &keys).is_empty(),
                "CONTROL: the full socket takes nothing, {hold:?}"
            );
            writable(&gate, &transport);
            turns.until("what the answer left out to be told", || {
                declared_again(&network, since, &keys).len() >= keys.len()
            });
            read_on(&turns);
            assert_eq!(
                declared_again(&network, since, &keys),
                keys,
                "each once, {hold:?}"
            );
            SessionDrive::close(&*session);
        }
    });
}

/// Without `group-answer-resume`, a session whose answer to a member was cut asks the members
/// nothing again as it declares what the answer left out: a member answers each Interest it reads,
/// and two whose answers are cut would keep each other answering. The CONTROL is the Interest the
/// liveliness subscriber asked as it was declared, past the one the session asked as it joined.
/// Turned red by a walk that tells what the session asks for a cut answer too
/// (`replay::tell_group_again`).
#[cfg(all(feature = "liveliness", not(feature = "group-answer-resume")))]
#[test]
fn a_cut_answer_has_the_session_ask_the_members_nothing_again() {
    use wz_capi_port::{ListenerAsk, LivelinessSink, WireKey};

    const INTEREST: u64 = 16;
    let keys = ["a", "b", "c"].map(|name| long("demo/again", name));
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate {
            interest: INTEREST,
            fill_at: 2,
            ..Gate::default()
        });
        let (session, transport) = open_refusing(&turns, &network, &gate);
        let asked = |since: usize| {
            let datagrams = network.datagrams.lock().unwrap();
            let mut asked = 0;
            for (_, datagram) in datagrams[since..].iter().filter(|(from, _)| *from == 1) {
                walk_datagram(datagram, |message| {
                    if matches!(message, Some(NetworkMessage::Interest(_))) {
                        asked += 1;
                    }
                });
            }
            asked
        };
        let joined = network.datagrams.lock().unwrap().len();
        session
            .declare_entity_on_wire(
                "demo/alive/**",
                WireKey::literal(),
                None,
                ListenerAsk::liveliness_subscriber(true, LivelinessSink::shared(|_| {})),
            )
            .expect("the subscriber is declared");
        assert_eq!(asked(joined), 1, "CONTROL: asked as it was declared");
        let _heard = keys.each_ref().map(|key| subscribe(&session, key));
        let since = network.datagrams.lock().unwrap().len();
        ask(&network, join(), subscribers_on(INTEREST, "demo/again/**"));
        turns.until("the socket to refuse the second declaration", || {
            gate.full.load(SeqCst)
        });
        writable(&gate, &transport);
        turns.until("what the answer left out to be told", || {
            !declared_again(&network, since, &keys).is_empty()
        });
        read_on(&turns);
        assert_eq!(asked(since), 0, "the members are asked nothing again");
        SessionDrive::close(&*session);
    });
}

/// How many `ResponseFinal`s member 1 sent from datagram `since` on.
#[cfg(feature = "queryable")]
fn finals(network: &Network, since: usize) -> usize {
    let datagrams = network.datagrams.lock().unwrap();
    let mut finals = 0;
    for (_, datagram) in datagrams[since..].iter().filter(|(from, _)| *from == 1) {
        walk_datagram(datagram, |message| {
            if matches!(message, Some(NetworkMessage::ResponseFinal(_))) {
                finals += 1;
            }
        });
    }
    finals
}

/// The Final a member's query is owed, which the session has no queryable for, finds the
/// group's socket refusing a put the group keeps: it stays in the group's row, among the ends the
/// group owes, nothing of it sent or counted as dropped, and leaves by the walk after the
/// socket takes datagrams again, once. CONTROL: the Final is kept while the socket refuses.
/// Turned red by a refused Final the group lets go of (`GroupTx::send_finals`), by one no walk
/// sends again (`Session::write_owed`), or by one sent twice.
#[cfg(feature = "queryable")]
#[test]
fn a_final_the_socket_refuses_stays_in_its_row_and_leaves_on_a_later_walk() {
    use wz_capi_port::WireKey;
    use wz_session_core::frame_encode::encode_frame_with_request;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::request_build::build_request_query;

    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let gate = Arc::new(Gate::default());
        let (session, transport) = open_refusing(&turns, &network, &gate);
        let since = network.datagrams.lock().unwrap().len();
        let drops = session.group_drops();
        gate.full.store(true, SeqCst);
        session
            .publish_on_wire_all(
                "demo/owed/put",
                &WireKey::literal(),
                b"kept",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("the group keeps the put its socket refused");
        let request = build_request_query(
            5,
            wz_session_core::wire_key::WireKey::from_parts(0, Some("demo/unserved/x"))
                .expect("a key"),
        )
        .expect("a query");
        let mut datagram = join();
        datagram.extend_from_slice(&encode_frame_with_request(0, request, true));
        hand_in(&network, 1, ASKING, &datagram);
        turns.until("the Final kept in its group's row", || {
            session.finals_left_unsent()
        });
        read_on(&turns);
        assert!(
            session.finals_left_unsent(),
            "CONTROL: kept while the socket refuses"
        );
        assert_eq!(finals(&network, since), 0, "no Final left");
        writable(&gate, &transport);
        turns.until("the Final to leave", || finals(&network, since) > 0);
        read_on(&turns);
        assert_eq!(finals(&network, since), 1, "the Final left once");
        assert!(!session.finals_left_unsent(), "nothing left owed");
        assert_eq!(session.group_drops(), drops, "the Final was not dropped");
        SessionDrive::close(&*session);
    });
}
