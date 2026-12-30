// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one datagram in which a member of a group says something is lost, and the member says nothing
//! more but what keeps it a member: its next JOIN, whose number is one past the lost one, tells the
//! others of the loss, and they ask it for its subscribers and queryables, and for no token. The two members are sessions of the simulated world.

use std::sync::{Arc, Mutex};

use wz_capi_port::{
    EntityRow, FilterPlane, ListenerAsk, LivelinessSink, MatchingSink, SessionDrive,
    SubscriberSink, WireKey,
};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::locality::Locality;
#[cfg(feature = "interest-answer")]
use wz_session_core::policy::InterestAnswer;
#[cfg(feature = "keep-alive-after-send")]
use wz_session_core::policy::KeepAlivePace;
use wz_session_core::policy::{GroupJoinRule, ReliableGapReconnect, SessionPolicy};
use wz_session_core::sink::SampleRef;
use wz_session_core::wire_dialect::WireDialect;

use super::super::sim::{each_seed, Sim, SESSION_HOST};
use super::{open_member_under, IpAddr, Ipv4Addr, MemberEngine, GROUP_AT};
use crate::EngineHold;

/// How long a member may be silent, and how often it beacons: a quarter of the first, which is the
/// longest it is silent for, lies well inside the second.
const LEASE_MS: u64 = 4_000;
const JOIN_MS: u64 = 2_500;

/// How long the clock moves between two looks at the world, and how far apart in a JOIN interval the
/// words are said.
const STEP_MS: u64 = 100;
const PHASE_MS: usize = 400;

/// The member that says, on the key, and the one that hears.
const SAYS: u8 = 0xa1;
const HEARS: u8 = 0xb2;
const KEY: &str = "demo/last/word";

/// What the member says in the datagram that is lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    Token,
    TokenTakenBack,
    Subscriber,
    SubscriberTakenBack,
}

impl Word {
    const ALL: [Self; 4] = [
        Self::Token,
        Self::TokenTakenBack,
        Self::Subscriber,
        Self::SubscriberTakenBack,
    ];

    /// Whether the word takes back what was said.
    fn takes_back(self) -> bool {
        matches!(self, Self::TokenTakenBack | Self::SubscriberTakenBack)
    }

    /// Whether the word is of a token, which a member that was not let go of is asked for by no other: its
    /// answer may end a third.
    fn of_a_token(self) -> bool {
        matches!(self, Self::Token | Self::TokenTakenBack)
    }

    /// What `member` declares for the word to be about.
    fn declared(self, member: &MemberEngine) -> EntityRow {
        let ask = match self {
            Self::Token | Self::TokenTakenBack => ListenerAsk::token(()),
            Self::Subscriber | Self::SubscriberTakenBack => ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        };
        member
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
            .expect("a session with ids left declares")
            .id
    }

    /// Everything `member` is told of what the word is about, in order: `true` for one that stands.
    fn told_to(self, member: &MemberEngine) -> Arc<Mutex<Vec<bool>>> {
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&told);
        if self.of_a_token() {
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let alive = sample.kind == LivelinessSampleKind::Put;
                into.lock().unwrap().push(alive);
            });
            let ask = ListenerAsk::liveliness_subscriber(false, sink);
            member
                .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
                .expect("a session with ids left declares");
            return told;
        }
        let filter = member
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        member
            .declare_filter_matching_listener(
                filter,
                MatchingSink::shared(move |matching: bool| into.lock().unwrap().push(matching)),
            )
            .expect("a row is free");
        told
    }
}

/// The member `id` of the world's group, a zenoh-pico member that keeps itself alive between its
/// JOINs, under `gap`, answering Interests or not and paced as `select` says.
fn member(
    sim: &Sim,
    id: u8,
    gap: ReliableGapReconnect,
    select: impl FnOnce(&mut SessionPolicy),
) -> EngineHold<MemberEngine> {
    let at = match id {
        SAYS => SESSION_HOST,
        _ => IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
    };
    open_member_under(
        sim,
        at,
        id,
        |config| {
            config.wire_dialect = WireDialect::Pico;
            config.groups[0].profile.lease_ms = LEASE_MS;
            config.groups[0].profile.join_interval_ms = JOIN_MS;
        },
        |policy| {
            policy
                .select_group_join_rule(GroupJoinRule::Pico)
                .expect("a test build carries every value");
            policy
                .select_reliable_gap_reconnect(gap)
                .expect("a test build carries every value");
            select(policy);
        },
    )
}

/// The clock moves by `ms`, the world resting after each step of it.
fn passes(sim: &Sim, ms: u64) {
    for _ in 0..ms / STEP_MS {
        sim.advance_ms(STEP_MS);
        sim.turns_to_rest();
    }
}

/// Under a policy that reacts to a loss of a link and under `off`, the word a member said in one
/// datagram the network lost, wherever between two of its JOINs, is known to the other once the next
/// JOIN came: a subscriber told, and told gone. Of a token it is not, as in the session's first
/// release. The CONTROLs are the datagram lost,
/// nothing told as it is, and a keep-alive between two JOINs. Turned red by a member that says a
/// number while it is quiet: the frame it says it in is taken for the lost one, and the JOIN, whose
/// number is then the next, shows no loss.
#[test]
fn a_word_a_group_lost_is_known_after_the_members_next_join() {
    use ReliableGapReconnect::{Off, UntilDeclarationsSynced};
    let paces: &[fn(&mut SessionPolicy)] = &[
        |_| {},
        #[cfg(feature = "keep-alive-after-send")]
        |policy| {
            policy
                .select_keep_alive_pace(KeepAlivePace::AfterLastSend)
                .expect("a build with the pace carries both values");
        },
        #[cfg(feature = "interest-answer")]
        |policy| {
            policy
                .select_interest_answer(InterestAnswer::On)
                .expect("a build with the answers carries both values");
        },
    ];
    each_seed(|seed| {
        let mut unsaid = Vec::new();
        for gap in [UntilDeclarationsSynced, Off] {
            for (select, more) in paces.iter().enumerate() {
                for word in Word::ALL {
                    for phase in (0..JOIN_MS).step_by(PHASE_MS) {
                        let what = format!("{word:?} at {phase} ms, {gap:?}, policies {select}");
                        let known = known_after_a_join(seed, (gap, more), word, phase, &what);
                        if known == word.of_a_token() {
                            unsaid.push(what);
                        }
                    }
                }
            }
        }
        assert!(
            unsaid.is_empty(),
            "(seed {seed:#x}) known where it is not to be, or not where it is: {unsaid:#?}"
        );
    });
}

/// Whether `word`, said `phase` milliseconds after a JOIN and lost, is known once the next JOIN and
/// the answer to an ask behind it had their time.
fn known_after_a_join(
    seed: u64,
    (gap, more): (ReliableGapReconnect, &fn(&mut SessionPolicy)),
    word: Word,
    phase: u64,
    what: &str,
) -> bool {
    let sim = Sim::new(seed);
    let says = member(&sim, SAYS, gap, more);
    let hears = member(&sim, HEARS, gap, more);
    let _turned = (sim.beside(&says), sim.beside(&hears));
    let told = word.told_to(&hears);
    // Both opened at one instant, so both beacon together: every multiple of the interval. A member
    // reads another's frames once it heard its JOIN.
    passes(&sim, JOIN_MS);
    let before = sim.sent_to_group(GROUP_AT);
    let row = word.takes_back().then(|| word.declared(&says));
    passes(&sim, 4 * JOIN_MS);
    assert!(
        sim.sent_to_group(GROUP_AT) - before > 2 * 4 + 2,
        "CONTROL: keep-alives between the JOINs, {what}"
    );
    let stood: &[bool] = if word.takes_back() { &[true] } else { &[] };
    let heard = || told.lock().unwrap().clone();
    assert_eq!(heard(), stood, "CONTROL: what stood, {what}");
    passes(&sim, phase);
    sim.lose_datagram(0);
    match row {
        Some(row) => {
            says.undeclare_entity(row);
        }
        None => {
            word.declared(&says);
        }
    }
    assert!(sim.lost_it(), "CONTROL: one datagram said so, {what}");
    sim.turns_to_rest();
    assert_eq!(heard(), stood, "CONTROL: it was lost, {what}");
    // The next JOIN, and as long again for the ask and its answer.
    passes(&sim, 2 * JOIN_MS);
    let heard = heard();
    let known = heard == [stood, &[!word.takes_back()]].concat();
    assert!(known || heard == stood, "CONTROL: {heard:?}, {what}");
    SessionDrive::close(&*hears);
    SessionDrive::close(&*says);
    known
}
