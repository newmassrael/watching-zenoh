// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node of a group ends without a word and starts again under its id at another port, with another
//! token, and a session reads its first words by a step that finds the lease of its address of
//! before over: the end and the new start are two things, each told.

use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_session_core::declare::liveliness_sample::{
    LivelinessSample,
    LivelinessSampleKind::{self, Delete, Put},
};
use wz_session_core::frame_encode::encode_frame_with_declare;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::policy::{SessionPolicy, TokenEndOnLinkLoss};
use wz_session_core_test_support as fx;

use super::group_stack::{member_config, Network, Turns, GROUP};
#[cfg(feature = "liveliness-get")]
use super::group_wire::asks_what_stands;
use super::group_wire::{asks_by_a_number, hand_in_from, params, vle, walk_datagram, Ask};
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
use super::group_wire::{beacon, hand_in};

mod life;

const OLD: &str = "demo/alive/old";
const NEW: &str = "demo/alive/new";
/// The key of the session's liveliness subscriber.
const WATCHED: &str = "demo/alive/**";
const OLD_AT: &str = "udp/198.51.100.7:40001";
const NEW_AT: &str = "udp/198.51.100.7:40002";
/// The lease of the scene whose steps are walked, and zenoh-pico's own.
const LEASE_MS: u64 = 1_000;
const PICO_LEASE_MS: u64 = 10_000;
const NODE: u8 = 11;

/// How often a member says a JOIN: past the lease, so what keeps the node in it is its KeepAlives,
/// and what waits for its next JOIN waits longer than the test allows.
const JOIN_MS: u64 = 2_500;
/// How long after its lease, counted from the last word of the old life or from the JOIN of the new one
/// read within it, the old one is told gone at the latest.
const GONE_MS: u64 = 200;
/// How long after the session read it the new token is told: a few steps.
const SOON_MS: u64 = 25;
/// How long past the lease's end the session may not have stepped as the new life is read.
const STEPLESS_MS: u64 = 4;

/// When each thing was told, in ms from the last word of the old life.
type Told = Vec<(u64, LivelinessSampleKind, String)>;

/// How the JOIN and the token of the node's new life come to the session: of one that says no token
/// the JOIN alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    OneDatagram,
    TwoDatagrams,
    /// The second once the session read the first.
    TwoReads,
}

/// The JOIN of the node, of the lease `lease_ms`, whose next number is `next`.
fn join(lease_ms: u64, next: u64) -> Vec<u8> {
    join_of(NODE, lease_ms, next)
}

/// [`join`] of the node `id`.
fn join_of(id: u8, lease_ms: u64, next: u64) -> Vec<u8> {
    let mut stated = params(id);
    stated.lease_ms = lease_ms;
    joined(&stated, next)
}

/// The JOIN of the node `stated` describes, whose next number is `next`.
fn joined(stated: &wz_session_core::multicast_params::MulticastParams, next: u64) -> Vec<u8> {
    let mask = wz_session_core::sn::mask_from_res(stated.seq_num_res);
    let conduits = wz_session_core::sn::MulticastTxConduits::new(mask);
    let mut join = wz_session_core::multicast_join::encode_join(stated, &conduits);
    // The header of the extension that carries the patch level, and the level.
    let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
    let patch = if join.ends_with(&level) {
        level.len()
    } else {
        0
    };
    let at = join.len() - patch - 2;
    assert_eq!(join[at..at + 2], [0, 0], "CONTROL: the numbers' place");
    join.splice(at..at + 2, [vle(next), vle(next)].concat());
    join
}

fn token(sn: u64, held: (u64, &str), asked: Option<u64>) -> Vec<u8> {
    says(sn, Kind::Token, held, asked)
}

/// What a node declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Token,
    #[cfg(all(
        feature = "connectivity",
        feature = "filter-listeners",
        feature = "push"
    ))]
    Subscriber,
    #[cfg(all(
        feature = "connectivity",
        feature = "filter-listeners",
        feature = "push",
        feature = "query"
    ))]
    Queryable,
}

/// The frame `sn` that declares a `kind` on `key` by `id`, in answer to the Interest `asked`.
fn says(sn: u64, kind: Kind, (id, key): (u64, &str), asked: Option<u64>) -> Vec<u8> {
    let said = match kind {
        Kind::Token => fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(key))),
        #[cfg(all(
            feature = "connectivity",
            feature = "filter-listeners",
            feature = "push"
        ))]
        Kind::Subscriber => {
            fx::declare_envelope_decl_subscriber(fx::decl_subscriber(id, 0, Some(key)))
        }
        #[cfg(all(
            feature = "connectivity",
            feature = "filter-listeners",
            feature = "push",
            feature = "query"
        ))]
        Kind::Queryable => {
            fx::declare_envelope_decl_queryable(fx::decl_queryable(id, 0, Some(key)))
        }
    };
    let said = match asked {
        Some(asked) => fx::answering(said, asked),
        None => said,
    };
    encode_frame_with_declare(sn, fx::stamped(said), true)
}

/// The frame `sn` that ends the answer to the Interest `asked`.
fn ends(sn: u64, asked: u64) -> Vec<u8> {
    let ends = fx::declare_envelope_decl_final_with_interest(asked);
    encode_frame_with_declare(sn, fx::stamped(ends), true)
}

/// What of the asks reaches the node's new life, and of its answers the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Answers,
    /// The first ask for its tokens is lost on the way, with those made beside it.
    LosesFirst,
    /// The end of its answer to one ask is lost on the way, and nothing else: the first, or of a node
    /// at another address the first behind the lease of the one it left.
    LosesEnd,
    /// It answers none, as a node that knows no Interest does.
    Silent,
}

/// One run: a node whose old life said [`OLD`] by the id 1 and was heard last at 0.
#[derive(Clone, Copy, Debug)]
struct Run {
    /// Of both and of the session.
    lease_ms: u64,
    new_at: &'static str,
    comes: Comes,
    /// When the first of the new life is read.
    past_ms: u64,
    /// The next number the last JOIN of the old life stated; the first of the new one states 0.
    stated: u64,
    /// The id the new life says [`NEW`] by, where it says a token.
    id: Option<u64>,
    asked: Asked,
    /// Whether it reads the ask for its tokens made where one may be lost ([`Ask::again`]), which
    /// zenoh-pico's members answer nothing.
    reads: bool,
    /// How many times the session is stepped each millisecond.
    steps: usize,
}

/// What the session was told of from the end of the old life on.
fn runs(run: Run) -> Told {
    let Run {
        lease_ms,
        new_at,
        comes,
        past_ms,
        stated,
        id,
        steps,
        ..
    } = run;
    let join = |next| join(lease_ms, next);
    let turns = Turns::new(1);
    let network = Arc::new(Network::default());
    let mut config = member_config(1, GROUP);
    config.groups[0].profile.lease_ms = lease_ms;
    config.groups[0].profile.join_interval_ms = JOIN_MS;
    let session = turns.open(&network, 1, config).expect("the member joins");
    let told: Arc<Mutex<Told>> = Arc::default();
    let now = Arc::new(Mutex::new(0));
    let (into, at) = (Arc::clone(&told), Arc::clone(&now));
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        let at = *at.lock().unwrap();
        into.lock()
            .unwrap()
            .push((at, sample.kind, sample.keyexpr.to_owned()));
    });
    session
        .declare_entity_on_wire(
            "demo/alive/**",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(true, sink),
        )
        .expect("the engine has liveliness");
    turns.for_ms(1_500);
    hand_in_from(&network, 1, OLD_AT, &join(0));
    turns.turn_of(3, 1);
    hand_in_from(&network, 1, OLD_AT, &token(0, (1, OLD), None));
    turns.turn_of(3, 0);
    assert_eq!(
        core::mem::take(&mut *told.lock().unwrap()),
        [(0, Put, OLD.to_owned())],
        "CONTROL: the old life's token"
    );
    if stated != 0 {
        hand_in_from(&network, 1, OLD_AT, &join(stated));
        turns.turn_of(3, 0);
    }
    // Up to three before it the session is stepped as time passes, and not from there, but of one
    // that comes long after the lease ended.
    let unread_ms = if past_ms > lease_ms + STEPLESS_MS {
        past_ms
    } else {
        past_ms.min(lease_ms) - 3
    };
    for _ in 0..unread_ms {
        turns.turn_of(steps, 1);
        *now.lock().unwrap() += 1;
    }
    turns.turn_of(0, past_ms - unread_ms);
    *now.lock().unwrap() = past_ms;
    let mut read = network.datagrams.lock().unwrap().len();
    let mut next = 1;
    let mut knows = false;
    let mut loses = run.asked == Asked::LosesFirst;
    let mut loses_end = run.asked == Asked::LosesEnd;
    let says = |next, asked| id.map(|id| token(next, (id, NEW), asked));
    let first = says(0, None).unwrap_or_default();
    match comes {
        Comes::OneDatagram => {
            let mut both = join(0);
            both.extend(first);
            hand_in_from(&network, 1, new_at, &both);
        }
        Comes::TwoDatagrams | Comes::TwoReads => {
            hand_in_from(&network, 1, new_at, &join(0));
            if comes == Comes::TwoReads {
                turns.turn_of(1, 0);
            }
            if !first.is_empty() {
                hand_in_from(&network, 1, new_at, &first);
            }
        }
    }
    if id.is_none() {
        next = 0;
    }
    // The new life goes on: it answers what it is asked, and keeps its lease.
    let lasts_ms = lease_ms + JOIN_MS + 500;
    for ms in 0..lasts_ms {
        turns.turn_of(steps, 1);
        *now.lock().unwrap() += 1;
        if ms % JOIN_MS == JOIN_MS - 1 {
            hand_in_from(&network, 1, new_at, &join(next));
        } else if ms % 250 == 249 {
            let alive = wz_session_core::wire_const::T_MID_KEEP_ALIVE;
            hand_in_from(&network, 1, new_at, &[alive]);
        }
        let mut asked = Vec::new();
        {
            let said = network.datagrams.lock().unwrap();
            for (_, datagram) in &said[read..] {
                walk_datagram(datagram, |message| {
                    // It takes nothing of a member whose JOIN it did not hear.
                    knows |= message.is_none();
                    let Some(NetworkMessage::Interest(interest)) = message else {
                        return;
                    };
                    asked.extend(Ask::of(&interest).filter(|_| knows));
                });
            }
            read = said.len();
        }
        let loses = asked.iter().any(|ask| ask.tokens) && core::mem::take(&mut loses);
        if loses || run.asked == Asked::Silent {
            continue;
        }
        for ask in asked.into_iter().filter(|ask| run.reads || !ask.again) {
            if let Some(said) = says(next, Some(ask.id)).filter(|_| ask.tokens) {
                hand_in_from(&network, 1, new_at, &said);
                next += 1;
            }
            let ends = fx::declare_envelope_decl_final_with_interest(ask.id);
            let ends = encode_frame_with_declare(next, fx::stamped(ends), true);
            next += 1;
            let late = new_at == OLD_AT || *now.lock().unwrap() >= lease_ms;
            if !(late && core::mem::take(&mut loses_end)) {
                hand_in_from(&network, 1, new_at, &ends);
            }
        }
    }
    let heard = told.lock().unwrap().clone();
    SessionDrive::close(&*session);
    heard
}

/// Hold what was told in `run`, of a node that reads the ask for its tokens and of one that does not,
/// to the end of the old life, told by `gone_ms`, and to the new token, told as it is read and behind
/// the end of one of its id: into `wrong` what is not so.
fn judges(wrong: &mut Vec<String>, gone_ms: u64, run: Run) {
    for reads in [false, true] {
        judges_one(wrong, gone_ms, Run { reads, ..run });
    }
}

fn judges_one(wrong: &mut Vec<String>, gone_ms: u64, run: Run) {
    let told = runs(run);
    let of = |kind, key: &str| {
        let mut of = told.iter().filter(|(_, was, on)| *was == kind && on == key);
        let at = of.next().map(|(at, _, _)| *at);
        at.filter(|_| of.next().is_none())
    };
    let (gone, there) = (of(Delete, OLD), of(Put, NEW));
    // A life begun again at its address whose JOIN states what the last one of the life before did is
    // told from a JOIN come late by the number of the first it says, a token or an answer, which was heard
    // of the node before: the old one of a node that says nothing stands on.
    let doubted = run.new_at == OLD_AT
        && run.stated == 0
        && run.id != Some(1)
        && run.past_ms <= run.lease_ms + STEPLESS_MS;
    let shows = run.id.is_some() || run.asked != Asked::Silent;
    // What the life before said has its lease from the JOIN that put it in doubt.
    let gone_ms = if run.past_ms <= run.lease_ms + STEPLESS_MS {
        run.past_ms + run.lease_ms + GONE_MS
    } else {
        gone_ms
    };
    let right = if doubted && !shows {
        told.is_empty()
    } else {
        told.len() == 1 + usize::from(run.id.is_some())
            && gone.is_some_and(|at| at <= gone_ms)
            && there.is_some() == run.id.is_some()
            && there.is_none_or(|at| at <= run.past_ms + SOON_MS)
            && (run.id != Some(1) || run.new_at != OLD_AT || told[0].1 == Delete)
    };
    if !right {
        wrong.push(format!("by {gone_ms}: {run:?}: {told:?}"));
    }
}

/// How long a node is down, from its last word to the first of its next life.
const DOWN_MS: [u64; 4] = [3, 300, 700, 2_000];

/// The old life's token is told gone and the new one's there, each once, whether the new life comes
/// at the old one's address or at another, long before its lease ends, after it, or as it does, says
/// a token or none, and whichever of the JOIN, that end and the new token the session reads in one
/// step, and in which order: the clock its steps read is the test's, so each order is one run. The
/// old one is told gone by a lease after the JOIN of the new one that is read within its own, or by the
/// end of its own, and ahead of the new one said by its id at its address, as a node may number what it
/// says at each address apart: the one of a life no
/// JOIN tells from the next as the first the node says does
/// (`docs/group-token-knowledge.md`, rows 3 and 11). Turned red by a token of the address that ended held at the new one
/// (`MulticastDispatcher::renumbers`), by a number said again that shows nothing
/// (`group_member.scxml`), by a life begun again where the old one was asked of at a JOIN alone (the
/// same), or by the
/// old one's id said on another key read as the old one said again (`registry::name_entity`).
#[test]
fn a_node_that_starts_again_as_its_lease_ends_is_told_gone_and_there() {
    let mut wrong = Vec::new();
    let as_it_ends = (LEASE_MS - 2..=LEASE_MS + STEPLESS_MS).flat_map(|at| [(at, 1), (at, 3)]);
    for (past_ms, steps) in as_it_ends.chain(DOWN_MS.map(|down| (down, 1))) {
        for new_at in [OLD_AT, NEW_AT] {
            let stated = if new_at == OLD_AT { 0..=1 } else { 0..=0 };
            for (stated, (comes, id)) in stated.flat_map(|stated| {
                [
                    (Comes::TwoDatagrams, None),
                    (Comes::OneDatagram, Some(1)),
                    (Comes::OneDatagram, Some(2)),
                    (Comes::TwoDatagrams, Some(1)),
                    (Comes::TwoDatagrams, Some(2)),
                    (Comes::TwoReads, Some(1)),
                    (Comes::TwoReads, Some(2)),
                ]
                .map(|run| (stated, run))
            }) {
                let run = Run {
                    lease_ms: LEASE_MS,
                    new_at,
                    comes,
                    past_ms,
                    stated,
                    id,
                    asked: Asked::Answers,
                    reads: true,
                    steps,
                };
                judges(&mut wrong, LEASE_MS + GONE_MS, run);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// The same of a node that loses the first ask or answers none, and under zenoh-pico's own lease: the
/// end of the old life comes from the lease, and not from how often the node says a JOIN. Turned red by an ask made once
/// (`MulticastDispatcher::takes_ask`), or by what no answer named held on
/// (`group_member.scxml`).
#[test]
fn the_end_of_a_life_no_answer_names_comes_from_its_lease() {
    let mut wrong = Vec::new();
    for past_ms in DOWN_MS {
        for new_at in [OLD_AT, NEW_AT] {
            let run = Run {
                lease_ms: LEASE_MS,
                new_at,
                comes: Comes::TwoDatagrams,
                past_ms,
                stated: 1,
                id: None,
                asked: Asked::Answers,
                reads: true,
                steps: 1,
            };
            let slow = Run {
                lease_ms: PICO_LEASE_MS,
                ..run
            };
            judges(&mut wrong, PICO_LEASE_MS + GONE_MS, slow);
            for (asked, id) in [
                (Asked::LosesFirst, None),
                (Asked::LosesFirst, Some(2)),
                (Asked::Silent, None),
                (Asked::Silent, Some(2)),
            ] {
                judges(&mut wrong, LEASE_MS + GONE_MS, Run { id, asked, ..run });
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// A node that starts again within its lease, in place or at another address, and whose answer comes but
/// for its end: what its old life said is told gone as that life's lease ends at the latest, whatever of
/// the asks and answers is out by then, whenever in the lease it starts again. Turned red by a time to
/// answer counted in beats of the asks (`Standing::former_ends`), or by a token of an address that ended
/// held at the other until an answer comes whole (`MulticastDispatcher::moved_to`).
#[test]
fn a_life_whose_answer_lost_its_end_is_over_by_its_lease() {
    let mut wrong = Vec::new();
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        // The last is 10 ms ahead of the lease's end.
        let parts = (0..20).map(|part| 7 + part * lease_ms / 20);
        for past_ms in parts.chain([lease_ms - 10]) {
            for (id, new_at) in [None, Some(2)]
                .into_iter()
                .flat_map(|id| [(id, OLD_AT), (id, NEW_AT)])
            {
                let run = Run {
                    lease_ms,
                    new_at,
                    comes: Comes::TwoDatagrams,
                    past_ms,
                    stated: 1,
                    id,
                    asked: Asked::LosesEnd,
                    reads: true,
                    steps: 1,
                };
                judges(&mut wrong, lease_ms + GONE_MS, run);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// A node that answers no Interest and goes on where it stands, one JOIN of which came behind the
/// frame sent after it, and so states what the JOIN before it did: what it declared stands, however
/// many leases pass, as the next JOIN goes on within one. The CONTROLs are the same node begun again, whose JOIN states less than the one
/// before, told gone as the lease of the life before ends, and one that leaves. Turned red by what no
/// answer named let go of where the JOIN says no more than the one before
/// (`group_member.scxml`).
#[test]
fn what_a_silent_node_declared_stands_where_a_join_of_it_came_late() {
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        for ends in ["begins again", "leaves"] {
            let turns = Turns::new(1);
            let network = Arc::new(Network::default());
            let mut config = member_config(1, GROUP);
            config.groups[0].profile.lease_ms = lease_ms;
            config.groups[0].profile.join_interval_ms = JOIN_MS;
            let session = turns.open(&network, 1, config).expect("the member joins");
            let told: Arc<Mutex<Vec<LivelinessSampleKind>>> = Arc::default();
            let into = Arc::clone(&told);
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                into.lock().unwrap().push(sample.kind);
            });
            session
                .declare_entity_on_wire(
                    "demo/alive/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::liveliness_subscriber(true, sink),
                )
                .expect("the engine has liveliness");
            turns.for_ms(1_500);
            let says = |datagram: &[u8]| {
                hand_in_from(&network, 1, OLD_AT, datagram);
                turns.turn_of(3, 1);
            };
            let lasts = |ms: u64| {
                for _ in 0..ms / 100 {
                    turns.for_ms(100);
                    says(&[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
                }
            };
            says(&join(lease_ms, 0));
            says(&token(0, (1, OLD), None));
            says(&join(lease_ms, 0));
            lasts(lease_ms / 2);
            for _ in 0..2 {
                says(&join(lease_ms, 1));
                lasts(3 * lease_ms);
            }
            assert_eq!(*told.lock().unwrap(), [Put], "{lease_ms}: it stands");
            if ends == "begins again" {
                says(&join(lease_ms, 0));
                lasts(lease_ms + GONE_MS);
            } else {
                turns.for_ms(lease_ms + GONE_MS);
            }
            assert_eq!(
                *told.lock().unwrap(),
                [Put, Delete],
                "{lease_ms}: it {ends}"
            );
            SessionDrive::close(&*session);
        }
    }
}

/// A session that hears tokens, and what it was told of, each at its ms of [`Hears::now`].
struct Hears {
    turns: Turns,
    network: Arc<Network>,
    session: crate::EngineHold<super::group_stack::WorldMember>,
    told: Arc<Mutex<Told>>,
    now: Arc<Mutex<u64>>,
    /// How many of the session's datagrams the node read.
    read: usize,
}

/// A node that answers what it is asked, the ask for its tokens made where one may be lost
/// ([`Ask::again`]) too, as it stands in one life at one address.
struct Node {
    at: &'static str,
    /// The next number of its reliable channel.
    next: u64,
    holds: Option<(u64, &'static str)>,
}

impl Hears {
    fn opens(lease_ms: u64) -> Self {
        Self::opens_deaf(lease_ms).watches(true)
    }

    /// With a subscriber that asks for what stands as it is declared (`history`) or not.
    fn watches(self, history: bool) -> Self {
        self.watches_on(WATCHED, history)
    }

    /// [`Self::watches`], of the tokens `key` meets.
    fn watches_on(self, key: &str, history: bool) -> Self {
        let (into, at) = (Arc::clone(&self.told), Arc::clone(&self.now));
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            let at = *at.lock().unwrap();
            into.lock()
                .unwrap()
                .push((at, sample.kind, sample.keyexpr.to_owned()));
        });
        self.session
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                ListenerAsk::liveliness_subscriber(history, sink),
            )
            .expect("the engine has liveliness");
        self
    }

    /// Of a session that hears no tokens.
    fn opens_deaf(lease_ms: u64) -> Self {
        Self::joins(member_config(1, GROUP), lease_ms)
    }

    /// Of a session of `config`, whose lease is `lease_ms`.
    fn joins(config: crate::tests::Stated, lease_ms: u64) -> Self {
        Self::joins_under(config, lease_ms, SessionPolicy::defaults())
    }

    fn joins_under(mut config: crate::tests::Stated, lease_ms: u64, policy: SessionPolicy) -> Self {
        let turns = Turns::new(1);
        let network = Arc::new(Network::default());
        config.groups[0].profile.lease_ms = lease_ms;
        config.groups[0].profile.join_interval_ms = JOIN_MS;
        let session = (turns.open_under(&network, 1, config, policy)).expect("the member joins");
        let told: Arc<Mutex<Told>> = Arc::default();
        Self {
            turns,
            network,
            session,
            told,
            now: Arc::default(),
            read: 0,
        }
    }

    /// Tell of a subscriber the others hold on `key` that came, and that went, as of a token.
    #[cfg(all(
        feature = "connectivity",
        feature = "filter-listeners",
        feature = "push"
    ))]
    fn watches_subscribers(&self, key: &'static str) {
        self.watches_entities(wz_capi_port::FilterPlane::Subscribers, key);
    }

    /// [`Self::watches_subscribers`], of the entities `plane` counts.
    #[cfg(all(
        feature = "connectivity",
        feature = "filter-listeners",
        feature = "push"
    ))]
    fn watches_entities(&self, plane: wz_capi_port::FilterPlane, key: &'static str) {
        let filter = self
            .session
            .declare_write_filter(
                plane,
                key,
                &WireKey::literal(),
                None,
                wz_session_core::locality::Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let (into, at) = (Arc::clone(&self.told), Arc::clone(&self.now));
        let sink = wz_capi_port::MatchingSink::shared(move |matching: bool| {
            let at = *at.lock().unwrap();
            let kind = if matching { Put } else { Delete };
            into.lock().unwrap().push((at, kind, key.to_owned()));
        });
        self.session
            .declare_filter_matching_listener(filter, sink)
            .expect("a row is free");
    }

    fn hears(&self, node: &Node, datagram: &[u8]) {
        hand_in_from(&self.network, 1, node.at, datagram);
        self.turns.turn_of(3, 0);
    }

    /// As long passes, in which the session is heard by none.
    fn passes(&mut self, ms: u64) {
        self.passes_heard(ms);
        self.read = self.network.datagrams.lock().unwrap().len();
    }

    fn passes_heard(&self, ms: u64) {
        for _ in 0..ms {
            self.turns.turn_of(1, 1);
            *self.now.lock().unwrap() += 1;
        }
    }

    /// The node goes on for `ms` from here, and hears of the session what `deaf` leaves.
    fn goes_on(&mut self, node: &mut Node, lease_ms: u64, ms: u64, deaf: Deaf) {
        let mut loses = matches!(deaf, Deaf::FirstAsk);
        for ms in 0..ms {
            if ms % JOIN_MS == 0 {
                let next = node.next;
                self.hears(node, &join(lease_ms, next));
            } else if ms % 100 == 0 {
                self.hears(node, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
            }
            self.turns.turn_of(1, 1);
            *self.now.lock().unwrap() += 1;
            let asked = self.takes_asked();
            let lost = match deaf {
                Deaf::For(deaf_ms) => ms < deaf_ms,
                Deaf::FirstAsk => !asked.is_empty() && core::mem::take(&mut loses),
            };
            if lost {
                continue;
            }
            for ask in asked {
                if let Some(held) = node.holds.filter(|_| ask.tokens) {
                    self.hears(node, &token(node.next, held, Some(ask.id)));
                    node.next += 1;
                }
                self.hears(node, &ends(node.next, ask.id));
                node.next += 1;
            }
        }
    }

    /// The Interests the session asked by since the last time.
    fn takes_asked(&mut self) -> Vec<Ask> {
        let mut asked = Vec::new();
        let said = self.network.datagrams.lock().unwrap();
        for (_, datagram) in &said[self.read..] {
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Interest(interest)) = message {
                    asked.extend(Ask::of(&interest));
                }
            });
        }
        self.read = said.len();
        asked
    }

    /// What was told since the last time, counted from here on anew.
    fn takes_told(&self) -> Vec<(u64, LivelinessSampleKind, String)> {
        *self.now.lock().unwrap() = 0;
        core::mem::take(&mut *self.told.lock().unwrap())
    }
}

/// What of the session's asks is lost on the way to a node, from when it is met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deaf {
    For(u64),
    FirstAsk,
}

const DEAF: [Deaf; 4] = [
    Deaf::For(0),
    Deaf::FirstAsk,
    Deaf::For(4_000),
    Deaf::For(60_000),
];

impl Deaf {
    /// By when a node that answers is asked in the hearing of it, the lease being `lease_ms`: by the first
    /// of the asks of a beat it is not deaf to, and behind them all by the first of those that follow one,
    /// two and four leases apart and then every eight, where it answered before (`answers`). No ask follows
    /// the last one of a node never heard to answer (`docs/group-token-knowledge.md`, row 10).
    fn heard_by(self, lease_ms: u64, answers: bool) -> Option<u64> {
        let asks = [0, 1, 3, 9].map(|nth| nth * lease_ms / 8);
        let later = [1, 2, 4].into_iter().chain(core::iter::repeat(8));
        let later = later.scan(asks[3], |at, leases| {
            *at += leases * lease_ms;
            Some(*at)
        });
        let mut all = (asks.into_iter()).chain(later.take_while(|_| answers));
        let heard = match self {
            Self::For(ms) => all.find(|at| *at >= ms),
            Self::FirstAsk => Some(asks[1]),
        };
        Some(heard? + SOON_MS)
    }

    /// From when a node hears every ask.
    fn over_ms(self) -> u64 {
        match self {
            Self::For(ms) => ms,
            Self::FirstAsk => 0,
        }
    }
}

/// When the session reads the ask of another member, beside the two datagrams a third answers it by.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    Ahead,
    Between,
}

/// What a member holds is held on where the session, which lost something of it, reads another
/// member's ask behind the first datagram of the answer to it: none of its tokens or subscribers is
/// told gone, whichever of the datagrams named it. One it ended by what was lost is told gone once, by
/// the answer to the session's own ask, a beat of the lease after its last at the latest: that ask is
/// made whatever another's was for, and read in its turn or not (`docs/group-token-knowledge.md`, row 9).
/// The CONTROL is what the member declared, told. Turned red by an answer to
/// another's ask that lets go of what it did not say, or by one taken for the end of the session's own
/// (`GroupMemberTable::answers_ask`).
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
#[test]
fn an_answer_to_anothers_ask_lets_go_of_nothing() {
    use wz_session_core::frame_encode::encode_frame_with_interest;
    use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
    use wz_session_core::multicast_dispatch::group_ask_id;
    const LEASE_MS: u64 = PICO_LEASE_MS;
    const BEAT_MS: u64 = LEASE_MS / 8;
    const ASKER: u8 = 12;
    const HELD: [(u64, &str); 2] = [(1, OLD), (2, NEW)];
    /// The number the asker names every key by.
    const EVERY: wz_session_core::wire_id::ExprId = 7;
    let ask = u64::from(group_ask_id(&params(ASKER).zid, 6));
    let mut wrong = Vec::new();
    // Whether another's ask is for all that is owed: of the tokens by the two ahead of it
    // (`docs/group-token-knowledge.md`, rules 3 and 5).
    for (kind, of_all) in [
        (Kind::Token, true),
        (Kind::Token, false),
        (Kind::Subscriber, true),
    ] {
        for read in [Read::Ahead, Read::Between] {
            for ended in [false, true] {
                let case = format!("{kind:?}, all {of_all}, read {read:?}, one ended {ended}");
                let mut world = if kind == Kind::Token {
                    Hears::opens(LEASE_MS)
                } else {
                    let world = Hears::opens_deaf(LEASE_MS);
                    for (_, key) in HELD {
                        world.watches_subscribers(key);
                    }
                    world
                };
                let mut node = Node {
                    at: OLD_AT,
                    next: 0,
                    holds: None,
                };
                let mut asker_next = 0;
                let asker = |world: &Hears, next: &mut u64, frame: &dyn Fn(u64) -> Vec<u8>| {
                    hand_in(&world.network, 1, ASKER, &frame(*next));
                    *next += 1;
                };
                // The node, which says `held` of what an ask is for, and the asker, which holds
                // nothing, answer what the session asked by.
                let answers = |world: &mut Hears, node: &mut Node, next: &mut u64, held: &[_]| {
                    let asked = world.takes_asked();
                    for ask in &asked {
                        let of = ask.tokens == (kind == Kind::Token);
                        for &held in held.iter().filter(|_| of) {
                            world.hears(node, &says(node.next, kind, held, Some(ask.id)));
                            node.next += 1;
                        }
                        world.hears(node, &ends(node.next, ask.id));
                        node.next += 1;
                        asker(world, next, &|sn| ends(sn, ask.id));
                    }
                    asked.len()
                };
                world.passes(1_500);
                world.hears(&node, &join(LEASE_MS, 0));
                hand_in(&world.network, 1, ASKER, &beacon(ASKER));
                for held in HELD {
                    world.hears(&node, &says(node.next, kind, held, None));
                    node.next += 1;
                }
                for _ in 0..2 * BEAT_MS {
                    world.passes_heard(1);
                    answers(&mut world, &mut node, &mut asker_next, &HELD);
                }
                let told = world.takes_told();
                assert!(
                    matches!(told[..], [(_, Put, _), (_, Put, _)]),
                    "CONTROL: {case}: {told:?}"
                );
                // What the session does not hear, a retraction where one ended.
                node.next += 1;
                let left = &HELD[..if ended { 1 } else { 2 }];
                world.hears(&node, &join(LEASE_MS, node.next));
                // None hears what it asks by.
                let mut waits = 0..2 * BEAT_MS;
                while world.takes_asked().is_empty() {
                    assert!(waits.next().is_some(), "CONTROL: asked, {case}");
                    world.passes_heard(1);
                }
                world.passes(BEAT_MS * 3 / 4);

                let mut asks = Vec::new();
                if kind == Kind::Token && of_all {
                    asks.push((ask - 2, InterestKinds::TOKENS, true, Some((EVERY, None))));
                    asks.push((ask - 1, InterestKinds::TOKENS, false, None));
                }
                let all = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
                asks.push((ask, all, true, None));
                let hears_asks = |world: &Hears, next: &mut u64| {
                    if asks.iter().any(|(.., key)| key.is_some()) {
                        let every = fx::decl_kexpr(EVERY.into(), "**");
                        let named = fx::stamped(fx::declare_envelope_decl_kexpr(every));
                        asker(world, next, &|sn| {
                            encode_frame_with_declare(sn, named.clone(), true)
                        });
                    }
                    for &(id, kinds, stands, key) in &asks {
                        asker(world, next, &|sn| {
                            let asked = build_interest_exact(id, kinds, stands, !stands, key);
                            encode_frame_with_interest(sn, asked.expect("an Interest"), true)
                        });
                    }
                    world.turns.turn_of(3, 0);
                };
                if read == Read::Ahead {
                    hears_asks(&world, &mut asker_next);
                }
                let named = (kind == Kind::Subscriber).then_some(ask);
                for (at, held) in left.iter().enumerate() {
                    if of_all {
                        world.hears(&node, &says(node.next, kind, *held, named));
                        node.next += 1;
                    }
                    if at == 0 && read == Read::Between {
                        hears_asks(&world, &mut asker_next);
                    }
                }
                for &(id, ..) in &asks {
                    world.hears(&node, &ends(node.next, id));
                    node.next += 1;
                    asker(&world, &mut asker_next, &|sn| ends(sn, id));
                }
                world.turns.turn_of(3, 0);
                world.takes_asked();
                let told = world.takes_told();
                if !told.is_empty() {
                    wrong.push(format!("{case}: by another's ask {told:?}"));
                }
                let mut again = 0;
                for _ in 0..3 * BEAT_MS {
                    world.passes_heard(1);
                    again += answers(&mut world, &mut node, &mut asker_next, left);
                }
                let told = world.takes_told();
                let right = if ended {
                    matches!(&told[..], [(at, Delete, key)] if *at <= BEAT_MS + SOON_MS && key == NEW)
                } else {
                    told.is_empty()
                };
                if !right || again == 0 {
                    wrong.push(format!("{case}: asked {again} times: {told:?}"));
                }
                SessionDrive::close(&*world.session);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// A member that stood still past its lease, and is heard again in the life it said its token in, is
/// told there again as it is heard, whatever of the asks is lost, and once. One that took the token back
/// as it stood still is told there too, and gone as soon as it answers: one deaf to all four asks of the
/// beat, which was never heard to answer, is asked no more and its token stands. That is the group's rule and no
/// chance of its steps: what a lease told gone is told there again as its member comes back in the life
/// that said it, as nothing but that life's own word, a whole answer or its end takes it back, and a
/// member that ends no whole answer would else hide a token that stands (`PutAgain` of
/// `docs/formal/group-tokens/GroupMemberKnowledge.tla`). It is so of one that said the token in answer
/// to an ask before, which nothing says it hears the next of. The CONTROLs are its going, told as its
/// lease ends, and that answer. Turned red by a member asked at its JOINs
/// or a number of times alone (`member_due.scxml`), or by a loss that lets go of the rows (`Duty::Went`).
#[test]
fn what_a_member_heard_again_declared_is_there_again_within_a_lease() {
    let mut wrong = Vec::new();
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        for (deaf, shows) in DEAF.iter().flat_map(|deaf| [(*deaf, false), (*deaf, true)]) {
            for holds in [true, false] {
                let mut world = Hears::opens(lease_ms);
                world.passes(1_500);
                let mut node = Node {
                    at: OLD_AT,
                    next: 0,
                    holds: Some((1, OLD)),
                };
                world.hears(&node, &join(lease_ms, 0));
                world.hears(&node, &token(0, (1, OLD), None));
                node.next = 1;
                world.goes_on(&mut node, lease_ms, 1_000, Deaf::For(0));
                assert_eq!(world.takes_told().len(), 1, "CONTROL: its token");
                if shows {
                    // A datagram of it is lost, so its tokens are asked for.
                    node.next += 1;
                    let next = node.next;
                    world.goes_on(&mut node, lease_ms, 2 * JOIN_MS, Deaf::For(0));
                    assert!(node.next > next + 1, "CONTROL: it said its token in answer");
                    assert_eq!(world.takes_told(), [], "CONTROL: which was there");
                }
                world.passes(lease_ms * 3 / 2);
                let gone = world.takes_told();
                assert!(
                    matches!(&gone[..], [(at, Delete, _)] if *at <= lease_ms + GONE_MS),
                    "CONTROL: {gone:?}"
                );
                if !holds {
                    // Its retraction is lost.
                    node.holds = None;
                    node.next += 1;
                }
                let answered = deaf.heard_by(lease_ms, shows);
                let ms = answered.unwrap_or(deaf.over_ms()) + 3 * lease_ms;
                world.goes_on(&mut node, lease_ms, ms, deaf);
                let told = world.takes_told();
                let there = matches!(told.first(), Some((at, Put, _)) if *at <= SOON_MS);
                let right = there
                    && match &told[1..] {
                        [] => holds || answered.is_none(),
                        [(at, Delete, _)] => !holds && answered.is_some_and(|by| *at <= by),
                        _ => false,
                    };
                if !right {
                    wrong.push(format!(
                        "{lease_ms} {deaf:?} {shows} {holds}: by {answered:?}: {told:?}"
                    ));
                }
                SessionDrive::close(&*world.session);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// A get and a liveliness get of a group end with the one end a node says to each, though the node went
/// to another address and the lease of the one it left is not over. The CONTROL is another node met
/// at that address, which says an end of its own. Turned red by a node counted once for each of its
/// addresses (`MulticastDispatcher::members_met`).
#[cfg(feature = "liveliness-get")]
#[test]
fn a_get_is_owed_one_end_by_a_node_that_went_to_another_address() {
    use super::group_start::get;
    const OTHER: u8 = 13;
    /// Past the test.
    const WAITS_MS: u32 = 60_000;
    let mut opts = wz_session_core::query_options::QueryOptions::get();
    opts.allowed_destination = wz_session_core::locality::Locality::Remote;
    opts.timeout_ms = WAITS_MS;
    for (met, ends_at) in [(NODE, &[NEW_AT][..]), (OTHER, &[NEW_AT, OLD_AT])] {
        let mut world = Hears::opens_deaf(PICO_LEASE_MS);
        world.passes(1_500);
        let hears = |world: &Hears, at, datagram: &[u8]| {
            hand_in_from(&world.network, 1, at, datagram);
            world.turns.turn_of(3, 0);
        };
        hears(&world, OLD_AT, &join(PICO_LEASE_MS, 0));
        hears(&world, OLD_AT, &token(0, (1, OLD), None));
        world.passes_heard(100);
        let next = u64::from(met == NODE);
        hears(&world, NEW_AT, &join_of(met, PICO_LEASE_MS, next));
        world.passes(100);
        let gets = [
            get(&world.session, OLD, wz_capi_port::GetOf::Query(opts.ask())),
            get(&world.session, OLD, wz_capi_port::GetOf::tokens(WAITS_MS)),
        ];
        world.passes_heard(3);
        let mut finals = Vec::new();
        for (_, datagram) in &world.network.datagrams.lock().unwrap()[world.read..] {
            walk_datagram(datagram, |message| match message {
                Some(NetworkMessage::Request(request)) => {
                    finals.push((true, u64::from(request.rid)))
                }
                Some(NetworkMessage::Interest(interest)) => {
                    finals.extend(Ask::of(&interest).map(|ask| (false, ask.id)));
                }
                _ => {}
            });
        }
        for of_query in [true, false] {
            assert!(finals.iter().any(|end| end.0 == of_query), "CONTROL: asked");
        }
        for (nth, &at) in ends_at.iter().enumerate() {
            let over = gets.each_ref().map(|heard| heard.lock().unwrap().1);
            assert_eq!(over, [false; 2], "{met}: {nth} ends said");
            let first = if at == OLD_AT { 1 } else { next };
            for (sn, &(of_query, id)) in (first..).zip(&finals) {
                let end = if of_query {
                    let rid = u32::try_from(id).expect("a Request's id");
                    let end = wz_session_core::query::response_final_for(rid);
                    wz_session_core::frame_encode::encode_frame_with_response_final(sn, end, true)
                } else {
                    ends(sn, id)
                };
                hears(&world, at, &end);
            }
        }
        let over = gets.each_ref().map(|heard| heard.lock().unwrap().1);
        assert_eq!(over, [true; 2], "{met}: each said its end");
        SessionDrive::close(&*world.session);
    }
}

/// A node that stands at as many addresses as it may and is met at another's ends that other, whose token
/// is told gone at once, and holds on what it said itself; the address is its own from its next JOIN. The
/// CONTROL is the token that stands till then. Turned red by the JOIN that ends the other told as the end of
/// an address of the node's own (`MulticastDispatcher::meet_join_behind`).
#[test]
fn a_node_at_as_many_addresses_as_it_may_ends_the_one_whose_address_it_takes() {
    const OTHER: u8 = 13;
    const OTHER_AT: &str = "udp/198.51.100.7:40003";
    let mut world = Hears::opens(PICO_LEASE_MS);
    world.passes(1_500);
    let hears = |world: &Hears, at: &str, datagram: &[u8]| {
        hand_in_from(&world.network, 1, at, datagram);
        world.turns.turn_of(3, 0);
    };
    let told = |world: &Hears| {
        let told = core::mem::take(&mut *world.told.lock().unwrap());
        told.into_iter()
            .map(|(_, kind, key)| (kind, key))
            .collect::<Vec<_>>()
    };
    hears(&world, OTHER_AT, &join_of(OTHER, PICO_LEASE_MS, 0));
    hears(&world, OTHER_AT, &token(0, (1, NEW), None));
    hears(&world, OLD_AT, &join(PICO_LEASE_MS, 0));
    hears(&world, OLD_AT, &token(0, (1, OLD), None));
    for port in 41_001..41_012 {
        let at = format!("udp/198.51.100.8:{port}");
        hears(&world, &at, &join(PICO_LEASE_MS, 1));
    }
    let stand = [NEW, OLD].map(|key| (Put, key.to_owned()));
    assert_eq!(told(&world), stand, "CONTROL: both stand");
    hears(&world, OTHER_AT, &join(PICO_LEASE_MS, 1));
    world.passes(SOON_MS);
    assert_eq!(told(&world), [(Delete, NEW.to_owned())]);
    hears(&world, OTHER_AT, &join(PICO_LEASE_MS, 1));
    hears(&world, OTHER_AT, &token(1, (2, NEW), None));
    world.passes(SOON_MS);
    assert_eq!(told(&world), [(Put, NEW.to_owned())], "heard there since");
    SessionDrive::close(&*world.session);
}

/// What a node of two addresses lost at one of them is told with its next reply from the other, once, and
/// with no reply of another node's: it is one node that lost it. Turned red by a loss told with whichever
/// reply comes next where the one that lost stands twice, or by one kept by the address it was lost at
/// (`direct::node_of`).
#[cfg(all(feature = "advanced", feature = "query"))]
#[test]
fn a_loss_at_one_address_of_a_node_is_told_with_its_reply_from_the_other() {
    use wz_session_core::reply_sink::{LostBefore, ReplyRef};
    use wz_session_core::response_build::ResponseReplyBuilder;
    use wz_session_core::sample::SourceInfo;
    const OTHER: u8 = 13;
    const OTHER_AT: &str = "udp/198.51.100.7:40003";
    let mut opts = wz_session_core::query_options::QueryOptions::get();
    opts.allowed_destination = wz_session_core::locality::Locality::Remote;
    opts.timeout_ms = 60_000;
    opts.consolidation = Some(wz_session_core::query_mode::ConsolidationMode::None);
    let mut world = Hears::opens_deaf(PICO_LEASE_MS);
    world.passes(1_500);
    let hears = |world: &Hears, at, datagram: &[u8]| {
        hand_in_from(&world.network, 1, at, datagram);
        world.turns.turn_of(3, 0);
    };
    for (id, at) in [(NODE, OLD_AT), (NODE, NEW_AT), (OTHER, OTHER_AT)] {
        hears(&world, at, &join_of(id, PICO_LEASE_MS, 0));
    }
    world.passes(100);
    let told: Arc<Mutex<Vec<LostBefore>>> = Arc::default();
    let into = Arc::clone(&told);
    let sink = wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
        into.lock().unwrap().push(reply.after_loss);
    });
    let wire = WireKey::literal();
    let of = wz_capi_port::GetOf::Query(opts.ask());
    let order = wz_capi_port::GetOrder::plain(OLD, &wire, of);
    (world.session.issue_get(&order, None, sink)).expect("a get the group carries");
    world.passes_heard(3);
    let mut asked = None;
    for (_, datagram) in &world.network.datagrams.lock().unwrap()[world.read..] {
        walk_datagram(datagram, |message| {
            if let Some(NetworkMessage::Request(request)) = message {
                asked = Some(request.rid);
            }
        });
    }
    let asked = asked.expect("CONTROL: the query left");
    let says = |sn: u64, at, id: u8| {
        let key = wz_session_core::wire_key::WireKey::literal(OLD).expect("a key");
        let reply = ResponseReplyBuilder::new(asked, key, b"v")
            .source_info(&SourceInfo::new(&[id; 4], 1, 1))
            .build()
            .expect("a reply");
        let frame = wz_session_core::frame_encode::encode_frame_with_response(sn, reply, true);
        hears(&world, at, &frame);
        told.lock().unwrap().pop().expect("handed at once")
    };
    assert_eq!(says(0, NEW_AT, NODE), LostBefore::Nothing, "CONTROL");
    // The frame 0 is lost.
    hears(&world, OLD_AT, &token(1, (1, NEW), None));
    assert_eq!(says(0, OTHER_AT, OTHER), LostBefore::Nothing, "another's");
    assert_ne!(says(1, NEW_AT, NODE), LostBefore::Nothing, "its own");
    assert_eq!(says(2, OLD_AT, NODE), LostBefore::Nothing, "once");
    SessionDrive::close(&*world.session);
}

/// How a node that owes a liveliness get its answer is met after it: at the address it stood at or at
/// another, its JOIN read once the get was asked, or lying unread as it is, as in a session read by its
/// program's own steps.
#[cfg(feature = "liveliness-get")]
#[derive(Clone, Copy, Debug)]
struct Reopens {
    at: &'static str,
    unread: bool,
    crowd: Crowd,
}

/// Who took rows of the group's member table ahead of the node, within a lease: more of them than a get
/// keeps a bit for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "liveliness-get")]
enum Crowd {
    Nobody,
    /// The node itself, which opened its transport anew at a port of its own each time.
    Itself,
    /// Nodes that ended without a word, each in a row that remembers it.
    Others,
}

/// A node that opens its transport anew, as zenoh-pico's does at a message it cannot read
/// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @ `f._fut_fn = _z_client_reopen_task_fn;`), drops
/// what it is sent until it hears a JOIN: a liveliness get asked meanwhile is asked it once more behind
/// the JOIN its own is answered with, by the one Interest, and ends with its tokens. The member that
/// answered the first ask answers the second too, and is handed and counted once. The CONTROL is a
/// member that is slow alone: the get is asked once however many JOINs leave, and stands. Turned red by a
/// get asked once (`direct::ask_tokens_again`), by one asked behind each JOIN
/// (`RowCells::note_joined`), or by a token of a member that owes no more handed
/// (`SessionTables::said_already`).
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_get_is_asked_a_node_that_opened_anew_once_more_behind_the_next_join() {
    use super::snapshot::{ask, keys};
    const OTHER: u8 = 13;
    const OTHER_AT: &str = "udp/198.51.100.7:40003";
    /// Past the bits of every form's get.
    const CROWD: u16 = 400;
    let crowds = [Crowd::Nobody, Crowd::Itself, Crowd::Others].map(|crowd| {
        let scene = |at, unread| Reopens { at, unread, crowd };
        [NEW_AT, OLD_AT].map(|at| [false, true].map(|unread| scene(at, unread)))
    });
    let scenes = crowds.concat().concat().into_iter().map(Some);
    for scene in scenes.chain([None]) {
        let mut world = Hears::opens_deaf(PICO_LEASE_MS);
        world.passes(1_500);
        let crowd = scene.map_or(Crowd::Nobody, |scene| scene.crowd);
        let openings = match crowd {
            Crowd::Nobody => 0,
            // More often than its group has rows.
            Crowd::Itself => crate::arena::GROUP_MEMBERS as u16 + 100,
            Crowd::Others => CROWD,
        };
        for nth in 0..openings {
            let at = format!("udp/198.51.100.8:{}", 41_000 + nth);
            let mut joins = params(NODE);
            if crowd == Crowd::Others {
                joins = params(200);
                joins.zid = wz_session_core::session_zid::SessionZid::new(
                    &[&[200], &nth.to_le_bytes()[..]].concat(),
                )
                .expect("an id");
                joins.lease_ms = LEASE_MS;
            }
            hand_in_from(&world.network, 1, &at, &joined(&joins, 0));
            world.passes(1);
        }
        if crowd == Crowd::Others {
            world.passes(LEASE_MS + GONE_MS);
        }
        let hears = |world: &Hears, at, datagram: &[u8]| {
            hand_in_from(&world.network, 1, at, datagram);
            world.turns.turn_of(3, 0);
        };
        for (id, at, key) in [(NODE, OLD_AT, OLD), (OTHER, OTHER_AT, NEW)] {
            hears(&world, at, &join_of(id, PICO_LEASE_MS, 0));
            hears(&world, at, &token(0, (1, key), None));
        }
        world.passes(100);
        let anew = join(PICO_LEASE_MS, 0);
        if let Some(Reopens {
            at, unread: true, ..
        }) = scene
        {
            hand_in_from(&world.network, 1, at, &anew);
        }
        let (issued, leg) = ask(&world.session, WATCHED, 0, None);
        assert_eq!(issued, Ok(1), "{scene:?}: one leg, the group's");
        // Each ask the get made, and how many JOINs left ahead of it since the get.
        let asks = |world: &Hears| {
            let (mut joins, mut asks) = (0, Vec::new());
            for (_, datagram) in &world.network.datagrams.lock().unwrap()[world.read..] {
                walk_datagram(datagram, |message| match message {
                    None => joins += 1,
                    Some(NetworkMessage::Interest(interest)) => {
                        let of_group =
                            wz_session_core::multicast_dispatch::group_asker(interest.interest_id);
                        // A build that answers no Interest makes its own ask by an id like the get's.
                        if of_group.is_none() && !asks_what_stands(&interest) {
                            asks.push((interest.interest_id, joins));
                        }
                    }
                    Some(_) => {}
                });
            }
            asks
        };
        let first = asks(&world);
        assert_eq!(
            first.len(),
            1,
            "{scene:?}: CONTROL: asked once as it is issued"
        );
        let id = first[0].0;
        let answers = |world: &Hears, at, sn, key| {
            hears(world, at, &token(sn, (1, key), Some(id)));
            hears(world, at, &ends(sn + 1, id));
        };
        answers(&world, OTHER_AT, 1, NEW);
        assert_eq!(
            keys(&leg),
            [NEW],
            "{scene:?}: CONTROL: the member that heard"
        );
        if let Some(Reopens {
            at, unread: false, ..
        }) = scene
        {
            hears(&world, at, &anew);
        }
        world.passes_heard(GONE_MS);
        let asked = asks(&world);
        assert!(!leg.lock().ended, "{scene:?}: owed by the node");
        let Some(Reopens { at, .. }) = scene else {
            world.passes_heard(3 * JOIN_MS);
            assert_eq!(asks(&world), first, "a slow member has none asked again");
            assert!(!leg.lock().ended, "and the get stands");
            SessionDrive::close(&*world.session);
            continue;
        };
        assert_eq!(asked.len(), 2, "{scene:?}: asked once more: {asked:?}");
        assert_eq!(asked[1].0, id, "{scene:?}: by the one Interest");
        assert!(
            asked[1].1 > asked[0].1,
            "{scene:?}: behind a JOIN: {asked:?}"
        );
        answers(&world, OTHER_AT, 3, NEW);
        assert_eq!(
            keys(&leg),
            [NEW],
            "{scene:?}: what it said twice is handed once"
        );
        assert!(!leg.lock().ended, "{scene:?}: and counted once");
        answers(&world, at, 0, OLD);
        assert_eq!(keys(&leg), [NEW, OLD], "{scene:?}");
        assert!(leg.lock().ended, "{scene:?}: each said its end");
        world.passes_heard(3 * JOIN_MS);
        assert_eq!(asks(&world), asked, "{scene:?}: asked no more");
        SessionDrive::close(&*world.session);
    }
}

/// A node a session met first of all, which said something by then that was not heard, came behind the
/// session where that stood in its group for a lease: a node that stood before it says a JOIN within one
/// or is let go of. So it is asked for its tokens, and what it said as it came is told to a subscriber
/// that asked for no history. One met within the lease may have stood before, and what it holds is told to
/// none that asked for none. Turned red by a lease counted from the first node met
/// (`JoinDebt::stood`).
#[test]
fn a_token_lost_of_a_node_that_comes_to_a_session_long_alone_is_told() {
    let mut wrong = Vec::new();
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        for (alone_ms, told_soon) in [(lease_ms / 2, false), (3 * lease_ms, true)] {
            let mut world = Hears::opens_deaf(lease_ms).watches(false);
            world.passes(alone_ms);
            let mut node = Node {
                at: OLD_AT,
                next: 1,
                holds: Some((1, OLD)),
            };
            assert_eq!(world.takes_told(), [], "CONTROL: alone");
            world.goes_on(&mut node, lease_ms, 2 * lease_ms, Deaf::For(0));
            assert!(node.next > 1, "CONTROL: it is asked for what it declared");
            let told = world.takes_told();
            let right = match &told[..] {
                [(at, Put, _)] => told_soon && *at <= SOON_MS,
                told => told.is_empty() && !told_soon,
            };
            if !right {
                wrong.push(format!("{lease_ms}, alone for {alone_ms}: {told:?}"));
            }
            SessionDrive::close(&*world.session);
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// A token a node declares while the session's own link is down, or brings nothing in, is told soon
/// after the link is back, beside the one it held before, told gone meanwhile and there again. No word
/// of the node's own names it from then on, so the group is asked for the tokens that stand
/// (`docs/group-token-knowledge.md`, row 2). Beside it stands a node that puts nothing, holds no token
/// and names its keys by a list, which hears each of those asks and goes on
/// (`super::group_wire::harms`). The CONTROLs are the token held before, told and told gone, and an ask
/// for the tokens. Turned red by an ask to say them again alone (`GroupFace::ask_every_token`), which neither
/// reads, or by one in a form the second node leaves the group for (`group_ask::KeyedAsk`).
#[cfg(feature = "multicast-beside-unicast")]
#[test]
fn a_token_declared_as_the_link_was_cut_is_told_beside_a_node_of_a_list() {
    const LIST: u8 = 13;
    const LIST_AT: &str = "udp/198.51.100.9:40009";
    /// Past every lease.
    const CUT_MS: u64 = 12_000;
    /// Both go on for `ms`, and answer what they are asked, the first with the tokens it `holds`: how
    /// many asks were for tokens.
    fn go_on(
        world: &mut Hears,
        (node, holds): (&mut Node, &[(u64, &str)]),
        list: &mut Node,
        lease_ms: u64,
        ms: u64,
    ) -> usize {
        let mut asked = 0;
        for ms in 0..ms {
            if ms % JOIN_MS == 0 {
                world.hears(list, &join_of(LIST, lease_ms, list.next));
                world.hears(node, &join(lease_ms, node.next));
            } else if ms % 100 == 0 {
                for at in [&*list, &*node] {
                    world.hears(at, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
                }
            }
            world.passes_heard(1);
            for ask in world.takes_asked().into_iter().filter(|ask| !ask.again) {
                asked += usize::from(ask.tokens);
                world.hears(list, &ends(list.next, ask.id));
                list.next += 1;
                for &held in holds.iter().filter(|_| ask.tokens) {
                    world.hears(node, &token(node.next, held, Some(ask.id)));
                    node.next += 1;
                }
                world.hears(node, &ends(node.next, ask.id));
                node.next += 1;
            }
        }
        asked
    }
    let mut wrong = Vec::new();
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        for (history, down) in [(false, false), (false, true), (true, false), (true, true)] {
            let case = format!("{lease_ms}, history {history}, down {down}");
            let joins = member_config(1, GROUP).under(crate::tests::rejoined_after(1_000));
            let mut world = Hears::joins(joins, lease_ms).watches(history);
            world.passes(1_500);
            let opens = |at| Node {
                at,
                next: 0,
                holds: None,
            };
            let (mut node, mut list) = (opens(OLD_AT), opens(LIST_AT));
            world.hears(&list, &join_of(LIST, lease_ms, 0));
            world.hears(&node, &join(lease_ms, 0));
            world.hears(&node, &token(0, (1, OLD), None));
            node.next = 1;
            let holds = [(1, OLD), (2, NEW)];
            let ms = 2 * JOIN_MS;
            go_on(
                &mut world,
                (&mut node, &holds[..1]),
                &mut list,
                lease_ms,
                ms,
            );
            let one = |told: &Told, kind| {
                let [(_, of, key)] = &told[..] else {
                    return false;
                };
                *of == kind && key == OLD
            };
            let told = world.takes_told();
            assert!(one(&told, Put), "CONTROL: {case}: {told:?}");

            let joins = world.network.joins_of(1);
            if down {
                world.network.cut_off.lock().unwrap().push(1);
                world.network.cut(1);
            }
            world.passes(CUT_MS);
            world.network.cut_off.lock().unwrap().clear();
            let mut waits = 0..30_000;
            while down && world.network.joins_of(1) == joins {
                assert!(waits.next().is_some(), "CONTROL: {case}: joined again");
                world.passes(1);
            }
            let told = world.takes_told();
            assert!(one(&told, Delete), "CONTROL: {case}: {told:?}");
            // The declaration of its second token, unheard.
            node.next += 1;
            let said = world.read;
            let ms = 4 * lease_ms.max(JOIN_MS);
            let asked = go_on(&mut world, (&mut node, &holds), &mut list, lease_ms, ms);
            assert_ne!(asked, 0, "CONTROL: {case}: asked for the tokens");
            let harmed = (world.network.datagrams.lock().unwrap()[said..].iter())
                .find_map(|(_, datagram)| super::group_wire::harms(datagram));
            assert_eq!(harmed, None, "{case}: the node of a list goes on");
            let told = world.takes_told();
            let soon = |key: &str| {
                let of: Vec<_> = told.iter().filter(|(.., of)| of == key).collect();
                matches!(of[..], [(at, Put, _)] if *at <= SOON_MS)
            };
            if !soon(OLD) || !soon(NEW) {
                wrong.push(format!("{case}: {told:?}"));
            }
            SessionDrive::close(&*world.session);
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// How a node that declared a token by its own word answers an ask for the tokens it holds. None
/// reads the one made ahead of the rest ([`Ask::again`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    /// With each it holds, and the end of the answer, as zenoh-pico's do.
    Tokens,
    /// With the end alone, whatever it holds.
    EndAlone,
    /// So, where it answered another member's ask, of another form, with each it holds.
    EndAloneInThisForm,
    Nothing,
}

/// A token a node said by its own word stands as long as the node does where no answer of the node
/// ever held one: the end of such an answer reads as that of a node that took all of them back, so it
/// lets go of nothing. A number of the node is lost, beside another let go of at its lease and met
/// again, and the group is asked for its tokens. The CONTROLs are a node that was heard to answer with
/// its token, whose next answer without it, the retraction lost, tells it gone, the ask made in the
/// hearing of each, and the node's own word, which ends its token whatever it answers. What it answers
/// another member's ask is of that ask's form, and shows nothing of this one. Turned red by an answer's
/// end that lets go of the tokens of a node that said none in one (`answers` of `group_member.scxml`),
/// or by a token of any answer read as one of the group's last ask (`TokenSaid::ours`).
#[test]
fn an_answer_that_holds_no_token_ends_none_of_a_node_that_never_said_one_so() {
    use wz_session_core::multicast_dispatch::group_ask_id;
    const OTHER_AT: &str = "udp/198.51.100.9:40009";
    const OTHER: u8 = 13;
    /// The nodes of `stand`, each by its id, go on for `ms` and answer what they are asked: how many
    /// asks were for tokens.
    fn go_on(
        world: &mut Hears,
        stand: &mut [(u8, Shown, &mut Node)],
        lease_ms: u64,
        ms: u64,
    ) -> usize {
        let mut asked = 0;
        for ms in 0..ms {
            for (id, _, node) in stand.iter() {
                if ms % JOIN_MS == 0 {
                    world.hears(node, &join_of(*id, lease_ms, node.next));
                } else if ms % 100 == 0 {
                    world.hears(node, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
                }
            }
            world.passes_heard(1);
            for ask in world.takes_asked().into_iter().filter(|ask| !ask.again) {
                asked += usize::from(ask.tokens);
                for (_, shown, node) in stand.iter_mut() {
                    let held = (node.holds).filter(|_| ask.tokens && *shown == Shown::Tokens);
                    if let Some(held) = held {
                        world.hears(node, &token(node.next, held, Some(ask.id)));
                        node.next += 1;
                    }
                    if *shown != Shown::Nothing {
                        world.hears(node, &ends(node.next, ask.id));
                        node.next += 1;
                    }
                }
            }
        }
        asked
    }
    let mut wrong = Vec::new();
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        for shown in [
            Shown::Tokens,
            Shown::EndAlone,
            Shown::EndAloneInThisForm,
            Shown::Nothing,
        ] {
            let case = format!("{lease_ms} {shown:?}");
            let mut world = Hears::opens(lease_ms);
            world.passes(1_500);
            let stands = |at, held| Node {
                at,
                next: 0,
                holds: Some((1, held)),
            };
            let (mut node, mut other) = (stands(OLD_AT, OLD), stands(OTHER_AT, NEW));
            for (id, node) in [(NODE, &mut node), (OTHER, &mut other)] {
                world.hears(node, &join_of(id, lease_ms, 0));
                world.hears(node, &token(0, node.holds.expect("one"), None));
                node.next = 1;
            }
            let goes = |world: &mut Hears, node: &mut Node, other: Option<&mut Node>, ms| {
                let mut stand = vec![(NODE, shown, node)];
                stand.extend(other.map(|other| (OTHER, Shown::Tokens, other)));
                go_on(world, &mut stand, lease_ms, ms)
            };
            goes(&mut world, &mut node, Some(&mut other), 500);
            assert_eq!(world.takes_told().len(), 2, "CONTROL: {case}: their tokens");
            // One value of each is lost, and the other is silent past its lease.
            node.next += 1;
            other.next += 1;
            goes(&mut world, &mut node, None, lease_ms * 3 / 2);
            let told = world.takes_told();
            let other_gone = matches!(&told[..], [(_, Delete, key)] if key == NEW);
            assert!(other_gone, "CONTROL: {case}: {told:?}");
            if shown == Shown::EndAloneInThisForm {
                let anothers = group_ask_id(&params(OTHER).zid, 7).into();
                let held = node.holds.expect("one");
                world.hears(&node, &token(node.next, held, Some(anothers)));
                world.hears(&node, &ends(node.next + 1, anothers));
                node.next += 2;
            }
            // And another of the node: its retraction, where it says its tokens as it is asked.
            node.next += 1;
            if shown == Shown::Tokens {
                node.holds = None;
            }
            let asked = goes(&mut world, &mut node, Some(&mut other), 3 * lease_ms);
            assert_ne!(asked, 0, "CONTROL: {case}: asked for tokens");
            let of_node = |world: &Hears| {
                let told = world.takes_told().into_iter();
                let told = told.filter(|(.., key)| key == OLD).map(|(_, kind, _)| kind);
                told.collect::<Vec<_>>()
            };
            let told = of_node(&world);
            let right = if shown == Shown::Tokens {
                told == [Delete]
            } else {
                told.is_empty()
            };
            if !right {
                wrong.push(format!("{case}: {told:?}"));
            }
            if node.holds.is_some() {
                let undeclares = fx::declare_envelope_undecl_token(fx::undecl_token(1));
                let undeclares =
                    encode_frame_with_declare(node.next, fx::stamped(undeclares), true);
                world.hears(&node, &undeclares);
                let told = of_node(&world);
                if told != [Delete] {
                    wrong.push(format!("{case}: by its own word {told:?}"));
                }
            }
            SessionDrive::close(&*world.session);
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// How a node whose word is asked for comes to be met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Met {
    /// It said its token before the session joined.
    First,
    /// It starts again past its lease, having sent more than the life before had, or as much, or within
    /// it, having sent less, with another token.
    Lost,
    Alike,
    Restarts,
    /// It goes on at another address, all it holds with it.
    Moves,
}

/// A node let go of that starts again, the token it says as it opens lost, one begun again within its
/// lease and one met at another address are asked for their tokens four times in a beat while they are
/// not heard to answer, and what each holds is told there soon after it can hear; one deaf to all four is
/// asked no more. So is one met first, which the
/// subscriber's own history asks. What the life before said ends with that life and is never told there
/// again, but where the new one had sent as many datagrams by the JOIN it is met by, or more: nothing on
/// the wire tells that JOIN from one of the life before, and what a lease told gone is told there again
/// as its member comes back in the life that said it. Of one that sent more, its token is there till the
/// node's answer leaves it out; of one that sent as many, nothing says that a word of it was lost, so it
/// is not asked and its token stays. What a node said at another address and goes on holding stands, or,
/// where that was over a lease before the node answered, is told gone by it and there by the answer.
/// Turned red by an ask that is not made again (`group_member.scxml`, `Waiting`), or by the lines of a
/// life that is over told there (`known.back`).
#[test]
fn what_a_node_holds_is_asked_for_until_it_answers() {
    let mut wrong = Vec::new();
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        for deaf in DEAF {
            for met in [Met::First, Met::Lost, Met::Alike, Met::Restarts, Met::Moves] {
                let mut world = Hears::opens(lease_ms);
                let mut node = Node {
                    at: OLD_AT,
                    next: 0,
                    holds: Some((1, OLD)),
                };
                if met == Met::First {
                    node.next = 1;
                } else {
                    world.passes(1_500);
                    world.hears(&node, &join(lease_ms, 0));
                    world.hears(&node, &token(0, (1, OLD), None));
                    node.next = 1;
                    if met == Met::Restarts {
                        world.hears(&node, &token(1, (1, OLD), None));
                        node.next = 2;
                    }
                    world.goes_on(&mut node, lease_ms, 100, Deaf::For(0));
                    let let_go = matches!(met, Met::Lost | Met::Alike);
                    if let_go {
                        world.passes(lease_ms * 3 / 2);
                    }
                    let held = 1 + usize::from(let_go);
                    assert_eq!(world.takes_told().len(), held, "CONTROL: {met:?}");
                    // What it said by then is lost: its token, and one datagram more or none.
                    node.next = match met {
                        Met::Lost => node.next + 1,
                        Met::Restarts => 1,
                        _ => node.next,
                    };
                }
                match met {
                    Met::First => {}
                    Met::Lost | Met::Alike | Met::Restarts => node.holds = Some((2, NEW)),
                    Met::Moves => node.at = NEW_AT,
                }
                let answered = deaf.heard_by(lease_ms, false);
                let ms = answered.unwrap_or(deaf.over_ms()) + 3 * lease_ms;
                world.goes_on(&mut node, lease_ms, ms, deaf);
                let told = world.takes_told();
                let of = |kind, key: &str| {
                    let of = told.iter().filter(|(_, was, on)| *was == kind && on == key);
                    of.map(|(at, ..)| *at).collect::<Vec<_>>()
                };
                let (old, new) = (of(Put, OLD), of(Put, NEW));
                let gone = of(Delete, OLD);
                let soon = |at: &[u64]| match answered {
                    Some(by) => matches!(at, [at] if *at <= by),
                    None => at.is_empty(),
                };
                let there_again = matches!(old[..], [at] if at <= SOON_MS);
                let by_its_lease = matches!(gone[..], [at] if at <= lease_ms + GONE_MS);
                let right = match met {
                    Met::First => soon(&old) && gone.is_empty(),
                    Met::Lost => there_again && soon(&gone) && soon(&new),
                    Met::Alike => there_again && told.len() == 1,
                    Met::Restarts => old.is_empty() && by_its_lease && soon(&new),
                    Met::Moves if told.is_empty() => answered.is_some_and(|by| by <= lease_ms),
                    Met::Moves => {
                        answered.is_none_or(|by| by > lease_ms)
                            && by_its_lease
                            && soon(&old)
                            && told.len() == 1 + old.len()
                    }
                };
                if !right {
                    wrong.push(format!(
                        "{lease_ms} {deaf:?} {met:?}: by {answered:?}: {told:?}"
                    ));
                }
                SessionDrive::close(&*world.session);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// A session whose own link is cut as soon as it joined its group again is told what a member holds
/// as soon as the member answers it over the last one, whichever ask of it was lost on the way, where the
/// end of a link has each member end with it (`token-end-on-link-loss` of `at-once`). By the default it is
/// told nothing: the member is heard again within its lease (`docs/group-token-knowledge.md`, the end of
/// the session's own link). The CONTROL is the first cut, by which the member's token was told gone, or
/// not. Turned red by a member that stood as the session joined asked again at its own JOINs alone
/// (`group_member.scxml`, `known.back`), or by the end of a link read for the member's.
#[test]
fn what_a_member_holds_is_there_soon_where_the_link_is_cut_twice() {
    let mut wrong = Vec::new();
    let ends = [TokenEndOnLinkLoss::AtLeaseEnd, TokenEndOnLinkLoss::AtOnce];
    for (end, lease_ms) in ends
        .into_iter()
        .flat_map(|end| [(end, LEASE_MS), (end, PICO_LEASE_MS)])
    {
        for deaf in [Deaf::For(0), Deaf::FirstAsk, Deaf::For(300)] {
            for rest_ms in [0, 1, 50] {
                let at_once = end == TokenEndOnLinkLoss::AtOnce;
                let mut policy = SessionPolicy::defaults();
                policy
                    .select_token_end_on_link_loss(end)
                    .expect("a build that holds groups admits both values");
                let config = member_config(1, GROUP);
                let mut world = Hears::joins_under(config, lease_ms, policy).watches(true);
                world.passes(1_500);
                let mut node = Node {
                    at: OLD_AT,
                    next: 0,
                    holds: Some((1, OLD)),
                };
                world.hears(&node, &join(lease_ms, 0));
                world.hears(&node, &token(0, (1, OLD), None));
                node.next = 1;
                world.goes_on(&mut node, lease_ms, 1_000, Deaf::For(0));
                for cuts in 2..=3 {
                    world.network.cut(1);
                    let mut waits = 0..30_000;
                    while world.network.joins_of(1) < cuts {
                        assert!(waits.next().is_some(), "CONTROL: joined again");
                        world.passes(1);
                    }
                    if cuts == 2 {
                        world.goes_on(&mut node, lease_ms, rest_ms, Deaf::For(rest_ms));
                    }
                }
                let before = world.takes_told();
                assert_eq!(
                    before.iter().any(|told| told.1 == Delete),
                    at_once,
                    "CONTROL: {end:?}: {before:?}"
                );
                let answered = deaf.heard_by(lease_ms, false).expect("one of the asks");
                world.goes_on(&mut node, lease_ms, answered + 2 * lease_ms, deaf);
                let told = world.takes_told();
                let right = if at_once {
                    matches!(&told[..], [(at, Put, _)] if *at <= answered)
                } else {
                    told.is_empty()
                };
                if !right {
                    wrong.push(format!(
                        "{end:?} {lease_ms} {deaf:?} {rest_ms}: by {answered}: {told:?}"
                    ));
                }
                SessionDrive::close(&*world.session);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// What the last life of a node said is told gone a lease after the node starts again at another address
/// with that life's lease yet to run, whichever id the new life's own token has: a node that says no
/// life and whose numbers begin there said nothing that went unheard, so it is asked for nothing.
/// Turned red by what that life said held on at the new address (`group_member.scxml`, `doubt_life`).
#[test]
fn the_last_life_of_a_node_met_at_another_address_is_gone_by_its_lease() {
    let mut wrong = Vec::new();
    for lease_ms in [LEASE_MS, PICO_LEASE_MS] {
        for holds in [None, Some((1, NEW)), Some((2, NEW))] {
            let mut world = Hears::opens(lease_ms);
            world.passes(1_500);
            let mut node = Node {
                at: OLD_AT,
                next: 0,
                holds: Some((1, OLD)),
            };
            world.hears(&node, &join(lease_ms, 0));
            world.hears(&node, &token(0, (1, OLD), None));
            node.next = 1;
            world.goes_on(&mut node, lease_ms, 1_000, Deaf::For(0));
            assert_eq!(world.takes_told().len(), 1, "CONTROL: its token");
            world.passes(lease_ms * 3 / 10);
            assert!(world.takes_told().is_empty(), "CONTROL: its lease runs");
            let mut node = Node {
                at: NEW_AT,
                next: 0,
                holds,
            };
            world.hears(&node, &join(lease_ms, 0));
            if let Some(held) = holds {
                world.hears(&node, &token(0, held, None));
                node.next = 1;
            }
            world.goes_on(&mut node, lease_ms, 2 * lease_ms, Deaf::For(0));
            let told = world.takes_told();
            let of = |kind| told.iter().filter(move |told| told.1 == kind);
            let gone: Vec<_> = of(Delete).collect();
            let by = lease_ms + SOON_MS;
            let ends = matches!(gone[..], [(at, _, key)] if *at <= by && key == OLD);
            if !ends || of(Put).count() != usize::from(holds.is_some()) {
                wrong.push(format!("{lease_ms} {holds:?}: by {by}: {told:?}"));
            }
            SessionDrive::close(&*world.session);
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
}

/// What a node says from more than one address: a node goes to another within the lease of the one it
/// stood at, or a word of it from there comes late, and nothing on the wire says which.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
mod at_addresses {
    use super::*;

    const LEASE_MS: u64 = PICO_LEASE_MS;
    const BEAT_MS: u64 = LEASE_MS / 8;
    const THIRD_AT: &str = "udp/198.51.100.7:40003";
    const THIRD: &str = "demo/alive/third";
    const KINDS: [Kind; 2] = [Kind::Token, Kind::Subscriber];
    /// The number an entity is said by, 0 of one its key alone names, and whether its retraction names
    /// its key.
    const NAMES: [(u64, bool); 3] = [(3, false), (3, true), (0, true)];

    /// The frame `sn` that takes back the `kind` said by `id`, on `key` where it names one.
    fn unsays(sn: u64, kind: Kind, id: u64, key: Option<&str>) -> Vec<u8> {
        let said = match (kind, key) {
            (Kind::Token, None) => fx::declare_envelope_undecl_token(fx::undecl_token(id)),
            (Kind::Token, Some(key)) => {
                fx::declare_envelope_undecl_token(fx::undecl_token_naming(id, 0, key))
            }
            (Kind::Subscriber, None) => {
                fx::declare_envelope_undecl_subscriber(fx::undecl_subscriber(id))
            }
            (Kind::Subscriber, Some(key)) => {
                fx::declare_envelope_undecl_subscriber(fx::undecl_subscriber_naming(id, 0, key))
            }
            #[cfg(feature = "query")]
            (Kind::Queryable, None) => {
                fx::declare_envelope_undecl_queryable(fx::undecl_queryable(id))
            }
            #[cfg(feature = "query")]
            (Kind::Queryable, Some(key)) => {
                fx::declare_envelope_undecl_queryable(fx::undecl_queryable_naming(id, 0, key))
            }
        };
        encode_frame_with_declare(sn, fx::stamped(said), true)
    }

    /// A session that is told of what the others say of `kind` on [`OLD`].
    fn opens(kind: Kind) -> Hears {
        let mut world = match kind {
            Kind::Token => Hears::opens(LEASE_MS),
            Kind::Subscriber => {
                let world = Hears::opens_deaf(LEASE_MS);
                world.watches_subscribers(OLD);
                world
            }
            #[cfg(feature = "query")]
            Kind::Queryable => {
                let world = Hears::opens_deaf(LEASE_MS);
                let plane = wz_capi_port::FilterPlane::Queryables {
                    complete_required: false,
                };
                world.watches_entities(plane, OLD);
                world
            }
        };
        world.passes(1_500);
        world
    }

    /// A node that is asked for what was lost, and said an entity behind that: what it said is sure as the
    /// ask goes out.
    fn asked_while_sure(world: &Hears, kind: Kind, holds: bool) -> Node {
        let mut node = met(world, NEW_AT, holds.then_some((3, OLD)));
        node.next += 1;
        sends(world, &mut node, |sn| says(sn, kind, (3, OLD), None));
        node
    }

    /// What a node said in a life that is over, with nothing of it missed since, is gone as the answer of the
    /// next ends without it (`docs/group-token-knowledge.md`, row 7), where the numbers of the next go on
    /// from those of the one before. The CONTROLs are what was declared, told once, and the same node that
    /// holds it still, of which nothing more is told.
    /// Turned red by an ask that leaves what is sure out of what its answer ends
    /// (`asked_lines` of `RemoteDeclPeer`'s view, `Takes::takes`).
    fn is_gone_where_an_answer_leaves_it_out(kind: Kind) {
        let mut wrong = Vec::new();
        for (cuts, holds) in [(0, true), (0, false), (2, true), (2, false)] {
            let case = format!("{kind:?}, link cut {cuts} times, still held {holds}");
            let mut world = opens(kind);
            let mut node = asked_while_sure(&world, kind, holds);
            let told = world.takes_told();
            assert!(
                matches!(&told[..], [(_, Put, key)] if key == OLD),
                "CONTROL: {case}: {told:?}"
            );
            for _ in 0..cuts {
                let joined = world.network.joins_of(1);
                world.network.cut(1);
                while world.network.joins_of(1) == joined {
                    world.passes(10);
                }
            }
            let asked = stands(&mut world, &mut node, kind, 4 * BEAT_MS);
            let told = world.takes_told();
            let right = if holds {
                told.is_empty()
            } else {
                matches!(&told[..], [(_, Delete, key)] if key == OLD)
            };
            if asked == 0 || !right {
                wrong.push(format!("{case}: asked {asked} times: {told:?}"));
            }
            SessionDrive::close(&*world.session);
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// [`is_gone_where_an_answer_leaves_it_out`], of a token.
    #[test]
    fn a_sure_token_an_answer_leaves_out_is_gone() {
        is_gone_where_an_answer_leaves_it_out(Kind::Token);
    }

    /// [`is_gone_where_an_answer_leaves_it_out`], of a subscriber.
    #[test]
    fn a_sure_subscriber_an_answer_leaves_out_is_gone() {
        is_gone_where_an_answer_leaves_it_out(Kind::Subscriber);
    }

    /// [`is_gone_where_an_answer_leaves_it_out`], of a queryable.
    #[cfg(feature = "query")]
    #[test]
    fn a_sure_queryable_an_answer_leaves_out_is_gone() {
        is_gone_where_an_answer_leaves_it_out(Kind::Queryable);
    }

    /// A subscriber that asks for what stands while an ask is out reads the token that was sure as the ask
    /// left, as nothing of it is known to be missing, and is told by the answer with the one before it where
    /// that leaves the token out. The CONTROL is the token told to the first. Turned red by an ask that
    /// leaves what is sure unsure (`Marks::asked`).
    #[test]
    fn a_sure_token_is_read_by_a_history_as_its_ask_is_out() {
        for holds in [true, false] {
            let mut world = opens(Kind::Token);
            let mut node = asked_while_sure(&world, Kind::Token, holds);
            assert_eq!(world.takes_told().len(), 1, "CONTROL: told as it came");
            let mut out = Vec::new();
            for _ in 0..BEAT_MS {
                world.passes_heard(1);
                out = world.takes_asked();
                if out.iter().any(|ask| ask.tokens) {
                    break;
                }
            }
            assert!(out.iter().any(|ask| ask.tokens), "CONTROL: it is asked");
            world = world.watches(true);
            world.passes_heard(SOON_MS);
            let told = world.takes_told();
            assert!(
                matches!(&told[..], [(_, Put, key)] if key == OLD),
                "still held {holds}: {told:?}"
            );
            for ask in out {
                if let Some(held) = node.holds.filter(|_| ask.tokens) {
                    sends(&world, &mut node, |sn| token(sn, held, Some(ask.id)));
                }
                sends(&world, &mut node, |sn| ends(sn, ask.id));
            }
            stands(&mut world, &mut node, Kind::Token, BEAT_MS);
            let told = world.takes_told();
            let gone = told.iter().filter(|(_, kind, _)| *kind == Delete).count();
            let right = if holds { 0 } else { 2 };
            assert_eq!((gone, told.len()), (right, right), "{holds}: {told:?}");
            SessionDrive::close(&*world.session);
        }
    }

    /// The node met at `at`, whose numbers start there.
    fn met(world: &Hears, at: &'static str, holds: Option<(u64, &'static str)>) -> Node {
        let node = Node { at, next: 0, holds };
        world.hears(&node, &join(LEASE_MS, 0));
        node
    }

    fn sends(world: &Hears, node: &mut Node, frame: impl Fn(u64) -> Vec<u8>) {
        world.hears(node, &frame(node.next));
        node.next += 1;
    }

    /// The node stands at its address for `ms` and answers what it is asked by what it holds of
    /// `kind`: how many asks it answered.
    fn stands(world: &mut Hears, node: &mut Node, kind: Kind, ms: u64) -> usize {
        let mut answered = 0;
        for ms in 0..ms {
            if ms % 100 == 0 {
                world.hears(node, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
            }
            world.passes_heard(1);
            for ask in world.takes_asked() {
                let of_kind = ask.tokens == (kind == Kind::Token);
                if let Some(held) = node.holds.filter(|_| of_kind) {
                    sends(world, node, |sn| says(sn, kind, held, Some(ask.id)));
                }
                sends(world, node, |sn| ends(sn, ask.id));
                answered += 1;
            }
        }
        answered
    }

    /// A retraction from the address a node left ends nothing it said since at the one it was met at
    /// last, as it may be of a life before; the node is asked, and its answer tells. The CONTROL is what
    /// was declared, told once of both addresses. Turned red by such a word taken for one of the life the
    /// node is in (`MulticastDispatcher::is_met_last`), or by one that asks for nothing
    /// (`registry::name_entity`).
    #[test]
    fn a_retraction_from_an_address_left_behind_is_asked_about() {
        let mut wrong = Vec::new();
        for kind in KINDS {
            for (id, named) in NAMES {
                for holds in [true, false] {
                    let case = format!("{kind:?} {id}, key named {named}, still held {holds}");
                    let mut world = opens(kind);
                    let mut left = met(&world, OLD_AT, None);
                    sends(&world, &mut left, |sn| says(sn, kind, (id, OLD), None));
                    let mut node = met(&world, NEW_AT, Some((id, OLD)));
                    sends(&world, &mut node, |sn| says(sn, kind, (id, OLD), None));
                    stands(&mut world, &mut node, kind, 2 * BEAT_MS);
                    let told = world.takes_told();
                    assert!(
                        matches!(&told[..], [(_, Put, key)] if key == OLD),
                        "CONTROL: {case}: {told:?}"
                    );
                    let key = named.then_some(OLD);
                    sends(&world, &mut left, |sn| unsays(sn, kind, id, key));
                    node.holds = node.holds.filter(|_| holds);
                    let asked = stands(&mut world, &mut node, kind, 3 * BEAT_MS);
                    let told = world.takes_told();
                    let right = if holds {
                        told.is_empty()
                    } else {
                        matches!(&told[..], [(_, Delete, key)] if key == OLD)
                    };
                    if asked == 0 || !right {
                        wrong.push(format!("{case}: asked {asked} times: {told:?}"));
                    }
                    SessionDrive::close(&*world.session);
                }
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// What a node said at the address it left comes late whole, its declaration, said unasked or in the
    /// answer to an ask it had there, and then its retraction: neither ends what it said since at the one it
    /// was met at last, the node is asked, and its answer tells. The CONTROL is what was declared, told once
    /// of both addresses. Turned red by a retraction that may be late and ends what lies at its own address
    /// (`DirectSink::names_none`), where a late declaration moved it.
    #[test]
    fn a_life_that_comes_late_whole_ends_nothing_said_since() {
        let mut wrong = Vec::new();
        for kind in KINDS {
            for (id, named) in NAMES {
                for (holds, asked) in [
                    (true, None),
                    (false, None),
                    (true, Some(1)),
                    (false, Some(1)),
                ] {
                    let case = format!(
                        "{kind:?} {id}, key named {named}, still held {holds}, in answer to {asked:?}"
                    );
                    let mut world = opens(kind);
                    let mut left = met(&world, OLD_AT, None);
                    let mut node = met(&world, NEW_AT, Some((id, OLD)));
                    sends(&world, &mut node, |sn| says(sn, kind, (id, OLD), None));
                    stands(&mut world, &mut node, kind, 2 * BEAT_MS);
                    let told = world.takes_told();
                    assert!(
                        matches!(&told[..], [(_, Put, key)] if key == OLD),
                        "CONTROL: {case}: {told:?}"
                    );
                    let key = named.then_some(OLD);
                    sends(&world, &mut left, |sn| says(sn, kind, (id, OLD), asked));
                    sends(&world, &mut left, |sn| unsays(sn, kind, id, key));
                    node.holds = node.holds.filter(|_| holds);
                    let asked = stands(&mut world, &mut node, kind, 3 * BEAT_MS);
                    let told = world.takes_told();
                    let right = if holds {
                        told.is_empty()
                    } else {
                        matches!(&told[..], [(_, Delete, key)] if key == OLD)
                    };
                    if asked == 0 || !right {
                        wrong.push(format!("{case}: asked {asked} times: {told:?}"));
                    }
                    SessionDrive::close(&*world.session);
                }
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// A node that is back within the lease at the address it left says its token there again and takes it
    /// back, and answers no ask to say its tokens, as zenoh-pico's does: the token is told gone at once, as
    /// its JOIN there made that the address it was met at last, and once, whatever JOIN of either comes
    /// behind it. The CONTROL is the token, told once. Turned red by a node met last where its latest
    /// address is (`MulticastDispatcher::is_met_last`).
    #[test]
    fn what_a_node_takes_back_where_it_is_back_ends_at_once() {
        let mut wrong = Vec::new();
        for (id, named) in NAMES {
            for back in [true, false] {
                let case = format!("{id}, key named {named}, back {back}");
                let world = opens(Kind::Token);
                let mut first = met(&world, OLD_AT, None);
                let mut other = met(&world, NEW_AT, None);
                let said = |sn| says(sn, Kind::Token, (id, OLD), None);
                sends(&world, &mut other, said);
                world.hears(&first, &join(LEASE_MS, first.next));
                sends(&world, &mut first, said);
                world.hears(&first, &join(LEASE_MS, first.next));
                world.passes_heard(SOON_MS);
                let told = world.takes_told();
                assert!(
                    matches!(&told[..], [(_, Put, key)] if key == OLD),
                    "CONTROL: {case}: {told:?}"
                );
                let key = named.then_some(OLD);
                sends(&world, &mut first, |sn| unsays(sn, Kind::Token, id, key));
                world.passes_heard(SOON_MS);
                let told = world.takes_told();
                if !matches!(&told[..], [(_, Delete, key)] if key == OLD) {
                    wrong.push(format!("{case}: by its own word {told:?}"));
                }
                let at = if back { &first } else { &other };
                world.hears(at, &join(LEASE_MS, at.next));
                world.passes_heard(LEASE_MS / 2);
                let told = world.takes_told();
                if !told.is_empty() {
                    wrong.push(format!("{case}: {told:?}"));
                }
                SessionDrive::close(&*world.session);
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// What a node takes back at the address it was met at last ends at once whichever of its addresses
    /// it said it at, by its number or by its key, said again there or not, and so does what it said there
    /// before it began again. A token taken back by a number no word of it said there is left to an answer,
    /// as nothing says which it is. The CONTROL is what it declared, told. Turned red by an entity held
    /// once for each address that says it (`registry::name_entity`), or by one sought at the address of
    /// the word alone (`registry::each_named`).
    #[test]
    fn what_a_node_takes_back_where_it_was_met_last_ends_at_once() {
        let mut wrong = Vec::new();
        for kind in KINDS {
            for (id, named) in NAMES {
                for (at, again) in [
                    (NEW_AT, false),
                    (NEW_AT, true),
                    (OLD_AT, false),
                    (OLD_AT, true),
                ] {
                    if kind == Kind::Token && !named && !again {
                        continue;
                    }
                    let case = format!("{kind:?} {id}, key named {named}, at {at}, again {again}");
                    let mut world = opens(kind);
                    let mut node = met(&world, OLD_AT, Some((id, OLD)));
                    sends(&world, &mut node, |sn| says(sn, kind, (id, OLD), None));
                    stands(&mut world, &mut node, kind, 2 * BEAT_MS);
                    let told = world.takes_told();
                    assert!(
                        matches!(&told[..], [(_, Put, key)] if key == OLD),
                        "CONTROL: {case}: {told:?}"
                    );
                    let mut node = met(&world, at, None);
                    if again {
                        sends(&world, &mut node, |sn| says(sn, kind, (id, OLD), None));
                    }
                    let key = named.then_some(OLD);
                    sends(&world, &mut node, |sn| unsays(sn, kind, id, key));
                    world.passes_heard(SOON_MS);
                    let told = world.takes_told();
                    if !matches!(&told[..], [(_, Delete, key)] if key == OLD) {
                        wrong.push(format!("{case}: at once {told:?}"));
                    }
                    stands(&mut world, &mut node, kind, 2 * BEAT_MS);
                    let told = world.takes_told();
                    if !told.is_empty() {
                        wrong.push(format!("{case}: later {told:?}"));
                    }
                    SessionDrive::close(&*world.session);
                }
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// What a node says by turns from two addresses is one entity, and stands on as the one it said it
    /// from last ends, while the node stands at the other and says so as it is asked. The CONTROL is that
    /// end, told of a node that answers with nothing. Turned red by what is said at an address let go of with
    /// it while its node spoke there since it was met at another (`MulticastDispatcher::moved_to`).
    #[test]
    fn what_a_node_says_by_turns_from_two_addresses_stands_on_at_one() {
        let mut wrong = Vec::new();
        for kind in KINDS {
            for (id, holds) in [(3, true), (0, true), (3, false)] {
                let case = format!("{kind:?} {id}, still held {holds}");
                let mut world = opens(kind);
                let mut first = met(&world, OLD_AT, None);
                sends(&world, &mut first, |sn| says(sn, kind, (id, OLD), None));
                let mut other = met(&world, NEW_AT, Some((id, OLD)));
                for _ in 0..3 {
                    sends(&world, &mut other, |sn| says(sn, kind, (id, OLD), None));
                    stands(&mut world, &mut other, kind, BEAT_MS);
                    sends(&world, &mut first, |sn| says(sn, kind, (id, OLD), None));
                }
                let told = world.takes_told();
                assert!(
                    matches!(&told[..], [(_, Put, key)] if key == OLD),
                    "CONTROL: {case}: {told:?}"
                );
                other.holds = other.holds.filter(|_| holds);
                if !holds {
                    // Its retraction is lost, as its next JOIN says.
                    other.next += 1;
                    world.hears(&other, &join(LEASE_MS, other.next));
                }
                stands(&mut world, &mut other, kind, LEASE_MS + 3 * BEAT_MS);
                let told = world.takes_told();
                let right = if holds {
                    told.is_empty()
                } else {
                    matches!(&told[..], [(_, Delete, key)] if key == OLD)
                };
                if !right {
                    wrong.push(format!("{case}: {told:?}"));
                }
                SessionDrive::close(&*world.session);
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// A node of two links to the group, as one of zenoh's has them, says each word at each of its addresses
    /// and counts apart at each, from any number: its JOINs come by turns, and what it says stands. It is
    /// asked for what it may have said before it was met, and for nothing once an answer of its came whole.
    /// The CONTROL is what it declared, told once. Turned red by a JOIN of one address read by the numbers of
    /// the other.
    #[test]
    fn a_node_that_counts_apart_at_each_of_two_addresses_stands() {
        let mut wrong = Vec::new();
        for kind in KINDS {
            for answers in [true, false] {
                for starts in [[7_000_000, 90_000_000], [90_000_000, 7_000_000], [0, 0]] {
                    let case = format!("{kind:?}, answers {answers}, from {starts:?}");
                    let mut world = opens(kind);
                    let mut nodes =
                        [(OLD_AT, starts[0]), (NEW_AT, starts[1])].map(|(at, next)| Node {
                            at,
                            next,
                            holds: Some((3, OLD)),
                        });
                    for node in &mut nodes {
                        world.hears(node, &join(LEASE_MS, node.next));
                        sends(&world, node, |sn| says(sn, kind, (3, OLD), None));
                    }
                    let mut asked = Vec::new();
                    for ms in 0..4 * LEASE_MS {
                        for (nth, node) in (0..).zip(&nodes) {
                            if ms % JOIN_MS == nth * JOIN_MS / 2 {
                                world.hears(node, &join(LEASE_MS, node.next));
                            }
                        }
                        world.passes_heard(1);
                        for ask in world.takes_asked() {
                            asked.push(ms);
                            let of_kind = ask.tokens == (kind == Kind::Token);
                            for node in nodes.iter_mut().filter(|_| answers) {
                                if of_kind {
                                    let held = (3, OLD);
                                    sends(&world, node, |sn| says(sn, kind, held, Some(ask.id)));
                                }
                                sends(&world, node, |sn| ends(sn, ask.id));
                            }
                        }
                    }
                    let told = world.takes_told();
                    let late = asked.iter().filter(|&&ms| ms > 2 * LEASE_MS).count();
                    if !matches!(&told[..], [(_, Put, key)] if key == OLD) || answers && late > 0 {
                        wrong.push(format!("{case}: asked at {asked:?}: {told:?}"));
                    }
                    SessionDrive::close(&*world.session);
                }
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// Of a node that goes from address to address within a lease, and answers no ask, what it said at each
    /// that it says at none since is gone a lease after the last it was met at, which may each be of a life
    /// that goes on, and what it says at the last stands on. The CONTROL is each told as it is said. Turned
    /// red by an end that is not put off by the next doubt (`group_member.scxml`, `doubt_life`).
    #[test]
    fn what_a_node_said_at_each_address_it_left_ends_a_lease_after_it_came_to_the_last() {
        let mut world = Hears::opens(LEASE_MS);
        world.passes(1_500);
        world.takes_told();
        let mut last = None;
        for (id, at, key) in [(1, OLD_AT, OLD), (2, NEW_AT, NEW), (3, THIRD_AT, THIRD)] {
            let mut node = met(&world, at, None);
            sends(&world, &mut node, |sn| {
                says(sn, Kind::Token, (id, key), None)
            });
            last = Some(node);
            world.passes_heard(BEAT_MS);
        }
        let by = 2 * BEAT_MS + LEASE_MS + GONE_MS;
        let node = last.expect("it stands at the last");
        for ms in 0..2 * LEASE_MS {
            if ms % 100 == 0 {
                world.hears(&node, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
            }
            world.passes_heard(1);
        }
        let told = world.takes_told();
        let of = |key: &str, kind| {
            let of = told.iter().filter(|told| told.2 == key && told.1 == kind);
            of.map(|told| told.0).collect::<Vec<_>>()
        };
        for key in [OLD, NEW, THIRD] {
            assert_eq!(of(key, Put).len(), 1, "CONTROL: {key}: {told:?}");
        }
        for key in [OLD, NEW] {
            let gone = of(key, Delete);
            assert!(
                matches!(gone[..], [at] if at <= by),
                "{key} by {by}: {told:?}"
            );
        }
        assert!(of(THIRD, Delete).is_empty(), "it stands: {told:?}");
        SessionDrive::close(&*world.session);
    }
}

/// What a member that hears all of a session's datagrams knows of it by them: each JOIN says one life,
/// numbers that go on from the last frame's, and how often the session declared something or took it
/// back by a word that names no Interest, whether that was said or found no link.
#[derive(Default)]
struct HeardOf {
    read: usize,
    life: Option<u32>,
    /// How many declarations and retractions that named no Interest were heard, those of an ask's own key
    /// aside.
    changes: u32,
    /// How many more the last JOIN counted.
    unsaid: u32,
    /// How many declarations answered an ask.
    answers: usize,
    /// The number of the last frame of the best-effort channel and the reliable one.
    last: [Option<u64>; 2],
    joins: usize,
}

impl HeardOf {
    fn hears(&mut self, network: &Network) {
        use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
        let said = network.datagrams.lock().unwrap()[self.read..].to_vec();
        for (_, datagram) in &said {
            let mut rest = &datagram[..];
            if let Some((join, len)) = wz_session_core::join_decode::read_join(rest) {
                let says = wz_session_core::multicast_join::join_life(&join);
                let says = says.expect("a JOIN that says its life");
                assert_eq!(*self.life.get_or_insert(says.life), says.life, "one life");
                self.unsaid = (says.changes.checked_sub(self.changes)).expect("no count goes back");
                let next = [join.body.next_sn_best_effort, join.body.next_sn_reliable];
                for (last, next) in self.last.into_iter().zip(next) {
                    assert_eq!(next, last.map_or(0, |last| last + 1), "the numbers go on");
                }
                self.joins += 1;
                rest = &rest[len..];
            }
            if let Ok((InboundFrame::Frame { reliable, sn, .. }, _)) = parse_inbound_consuming(rest)
            {
                let last = &mut self.last[usize::from(reliable)];
                assert_eq!(sn, last.map_or(0, |last| last + 1), "each number once");
                *last = Some(sn);
            }
            walk_datagram(rest, |message| match message {
                Some(NetworkMessage::Declare(declare)) if declare.interest_id.is_some() => {
                    self.answers += 1;
                }
                Some(NetworkMessage::Declare(_)) => self.changes = self.changes.wrapping_add(1),
                // The number it names its key by was said just ahead, and is taken back just behind.
                Some(NetworkMessage::Interest(asked)) if asks_by_a_number(&asked) => {
                    self.changes = self.changes.wrapping_sub(2);
                }
                _ => {}
            });
        }
        self.read += said.len();
    }
}

/// A session is one life in its group from its open to its close, whichever joins of the group it is
/// told in: a join after its link was lost says the life, the numbers and the count of the one before,
/// so no member that kept its row drops what it says. What it declared or took back while it had no link
/// is counted though it was said to none, and an answer to an ask is not. A session opened after it is
/// another life, which counts from the start. Turned red by a life drawn for each join, by numbers or a
/// count a join begins again, by an answer counted, or by a declaration made without a link left out.
#[test]
fn a_session_is_one_life_whichever_of_its_joins_says_it() {
    use wz_session_core::frame_encode::encode_frame_with_interest;
    use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
    const ASKED: u64 = 77;
    const MADE_DOWN: [&str; 2] = ["demo/alive/down", "demo/alive/later"];

    let turns = Turns::new(1);
    let network = Arc::new(Network::default());
    let config = || {
        let mut config = member_config(1, GROUP).under(crate::tests::rejoined_after(100));
        config.groups[0].profile.join_interval_ms = 50;
        config
    };
    let session = turns.open(&network, 1, config()).expect("the member joins");
    let mut heard = HeardOf::default();
    let declares = |key: &str| {
        let ask = ListenerAsk::token(());
        let declared = session.declare_entity_on_wire(key, WireKey::literal(), None, ask);
        declared.expect("a token").id
    };
    turns.until("the first JOIN", || network.beacons_of(1) > 0);
    let old = declares(OLD);
    declares(NEW);
    turns.for_ms(120);
    let _ = session.undeclare_entity(old);
    turns.for_ms(120);
    heard.hears(&network);
    assert_eq!(heard.unsaid, 0, "all of it was heard");
    assert!(heard.changes >= 3, "CONTROL: {}", heard.changes);
    assert!(heard.life.is_some_and(|life| life != 0), "0 says no life");

    // A member asks for the tokens that stand.
    hand_in_from(&network, 1, OLD_AT, &join(PICO_LEASE_MS, 0));
    let asks = build_interest_exact(ASKED, InterestKinds::TOKENS, true, false, None);
    let asks = encode_frame_with_interest(0, asks.expect("an Interest"), true);
    let before = heard.changes;
    hand_in_from(&network, 1, OLD_AT, &asks);
    turns.for_ms(120);
    heard.hears(&network);
    assert!(heard.answers >= 2, "CONTROL: a token and the end");
    assert_eq!((heard.changes, heard.unsaid), (before, 0));

    // The first ahead of the step that reads the link lost, the rest behind it.
    network.cut_off.lock().unwrap().push(1);
    network.cut(1);
    let made = declares(MADE_DOWN[0]);
    turns.for_ms(5);
    declares(MADE_DOWN[1]);
    let _ = session.undeclare_entity(made);
    assert_eq!(network.joins_of(1), 1, "CONTROL: it is not back yet");
    network.cut_off.lock().unwrap().clear();
    heard.hears(&network);
    let (joins, before) = (heard.joins, heard.changes);
    turns.until("the group to be joined again", || network.joins_of(1) > 1);
    turns.for_ms(200);
    heard.hears(&network);
    assert!(heard.joins > joins, "CONTROL: it is back");
    assert_eq!(heard.unsaid, 3, "two made and one taken back with no link");
    assert!(heard.changes > before, "CONTROL: it says its tokens again");
    SessionDrive::close(&*session);

    let lived = heard.life;
    let read = network.datagrams.lock().unwrap().len();
    let session = turns
        .open_again(&network, 1, config())
        .expect("it joins again");
    let mut heard = HeardOf {
        read,
        ..HeardOf::default()
    };
    turns.for_ms(120);
    heard.hears(&network);
    assert!(heard.joins > 0, "CONTROL: it said a JOIN");
    assert_ne!(heard.life, lived, "a session opened again is another life");
    assert_eq!(heard.unsaid, 0, "it counts from the start");
    SessionDrive::close(&*session);
}

/// The bytes a join after the link was lost is told by: the JOIN's next numbers and the number of the
/// frame behind it are the ones the join before would have sent next. Turned red by either numbered from
/// the group's origin again.
#[test]
fn the_frames_of_a_join_after_the_link_was_lost_are_numbered_on() {
    /// A Frame of the reliable channel, with no extension.
    const RELIABLE: u8 = 0x25;
    let turns = Turns::new(1);
    let network = Arc::new(Network::default());
    let mut config = member_config(1, GROUP).under(crate::tests::rejoined_after(100));
    config.groups[0].profile.join_interval_ms = 50;
    let session = turns.open(&network, 1, config).expect("the member joins");
    let ask = ListenerAsk::token(());
    let declared = session.declare_entity_on_wire(OLD, WireKey::literal(), None, ask);
    declared.expect("a token");
    turns.for_ms(120);
    let said = |from: usize| {
        let said = network.datagrams.lock().unwrap();
        let said = said[from..].iter().map(|(_, datagram)| datagram.clone());
        said.collect::<Vec<_>>()
    };
    let numbers = |said: &[Vec<u8>]| {
        // An ask's frame lies behind a JOIN in its datagram.
        let frames = said.iter().map(|datagram| {
            let join = wz_session_core::join_decode::read_join(datagram);
            &datagram[join.map_or(0, |(_, len)| len)..]
        });
        let frames = frames.filter(|frame| frame.first() == Some(&RELIABLE));
        frames.map(|frame| frame[1]).collect::<Vec<_>>()
    };
    let before = said(0);
    let last = *numbers(&before).last().expect("CONTROL: the token's frame");
    network.cut(1);
    turns.until("the group to be joined again", || network.joins_of(1) > 1);
    turns.for_ms(60);
    let after = said(before.len());
    let join = after.first().expect("a datagram of the join");
    assert_eq!(numbers(&after).first(), Some(&(last + 1)), "{after:x?}");
    let (read, _) = wz_session_core::join_decode::read_join(join).expect("a JOIN first");
    assert_eq!(read.body.next_sn_reliable, u64::from(last) + 1);
    SessionDrive::close(&*session);
}
