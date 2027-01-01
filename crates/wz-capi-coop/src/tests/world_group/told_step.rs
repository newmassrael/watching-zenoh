// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The members of a group that each put a value at set times and step their sessions between them,
//! by the two steps a program has: one told how long until its next value, and one told nothing.
//! The members are sessions of the simulated world, and each runs on a processor of its own: what a
//! put and a read take passes for the member that makes it alone.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::super::sim::{SetClock, Sim};
use super::{open_member_on, IpAddr, Ipv4Addr, MemberEngine, SocketAddr, WorldGroups, GROUP_AT};
use crate::EngineHold;

const KEY: &str = "demo/told/step";

/// The values each member puts, and how long it goes on stepping after the last was due.
const VALUES: u64 = 300;
const AFTER_US: u64 = 400_000;

/// What a put, the read of one datagram and the wake of a waiting program take, and the datagrams
/// the receive buffer of a host's socket holds, its own sends among them.
const PUT_US: u64 = 15;
const READ_US: u64 = 4;
const WAKE_US: u64 = 30;
const ROOM: usize = 221;

/// How a member's program steps its session where no value is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// `zext_session_step`, given the milliseconds until the next value.
    Told,
    /// `zp_spin_once`, which takes none.
    Spun,
}

/// What a member's program does next, and when, in microseconds of the world's clock.
#[derive(Clone, Copy, Debug)]
enum Next {
    /// Looks at the time: a value that is due, or a step.
    Looks(u64),
    /// Reads, in the step it is in, what came.
    Reads(u64),
    /// Waits in its step, with nothing to read, until then at the latest.
    Waits(u64),
    Over,
}

impl Next {
    fn at_us(self) -> Option<u64> {
        match self {
            Self::Looks(at) | Self::Reads(at) | Self::Waits(at) => Some(at),
            Self::Over => None,
        }
    }
}

struct Member {
    engine: EngineHold<MemberEngine>,
    receives_at: SocketAddr,
    heard: Arc<AtomicUsize>,
    began_us: u64,
    apart_us: u64,
    sent: u64,
    late_us: u64,
    /// Its own sends its socket holds, as a host whose group loops back hands them. They take their
    /// room and their time here; that a session reads past them is the subject of other tests.
    own: usize,
    next: Next,
}

impl Member {
    /// When its next value is due, or its run ends once it put them all.
    fn due_us(&self) -> u64 {
        if self.sent < VALUES {
            self.began_us + (self.sent + 1) * self.apart_us
        } else {
            self.began_us + VALUES * self.apart_us + AFTER_US
        }
    }

    /// The whole milliseconds until then, as a program tells its step.
    fn due_in_ms(&self, now_us: u64) -> u32 {
        u32::try_from(self.due_us().saturating_sub(now_us) / 1_000).expect("a scene of seconds")
    }

    fn unread(&self, sim: &Sim) -> usize {
        sim.unread_datagrams_at(self.receives_at)
    }

    /// Its socket holds `own` of its own sends, and as many fewer of the others'.
    fn hold_own(&mut self, sim: &Sim, own: usize) {
        self.own = own;
        sim.hold_at_most(self.receives_at, ROOM - own);
    }

    /// Put the value that is due.
    fn put(&mut self, sim: &Sim, now_us: u64) {
        self.late_us += now_us.saturating_sub(self.due_us());
        self.sent += 1;
        let options = PublishOptions::put().with_locality(Locality::Remote);
        self.engine
            .publish_on_wire_all(KEY, &WireKey::literal(), b"value", &options)
            .expect("the group takes the value");
        if self.unread(sim) + self.own < ROOM {
            self.hold_own(sim, self.own + 1);
        }
        self.next = Next::Looks(now_us + PUT_US);
    }

    /// Step the session where something came, or nothing can before the step's time is out.
    fn step(&mut self, by: By, now_us: u64) {
        match by {
            By::Told => assert_eq!(self.engine.step_once(self.due_in_ms(now_us)), Ok(())),
            By::Spun => assert!(SessionDrive::spin_once(&*self.engine)),
        }
    }
}

/// The sizes of the groups the tests run, each put at a value a millisecond and at two.
const MEMBERS: [usize; 5] = [3, 4, 5, 6, 8];
const APART_US: [u64; 2] = [1_000, 500];

/// Members that tell each step how long until their next value hear every value of the others and
/// put none of their own late, however many they are: none sleeps past its value, so none has more
/// than one to put at once, and no receive buffer fills. Turned red by a step that waits past the
/// time it is told, or one that returns with what came unread.
#[test]
fn members_that_tell_a_step_when_their_next_value_is_due_hear_all_and_put_none_late() {
    for apart_us in APART_US {
        for count in MEMBERS {
            for draw in 0..2 {
                assert_eq!(
                    run(By::Told, count, apart_us, draw),
                    Came {
                        heard: 100,
                        late_ms: 0
                    },
                    "{count} members, a value each {apart_us} us, begun as {draw} draws"
                );
            }
        }
    }
}

/// The CONTROL of the test above, the same programs with a step that takes no time: `zp_spin_once`
/// keeps zenoh-pico's promise, a wait as long as the config's read wait that the first input ends.
/// All sleep while each owes values, the first to wake wakes the others, and what they then put at
/// once is more than a receive buffer holds. Turned red by a spin that waits less than its config
/// says, or that reads on for the whole of its wait.
#[test]
fn members_that_spin_between_their_values_put_them_late_and_overrun_each_other() {
    /// The values heard, in percent, by the sizes of `MEMBERS`.
    const HEARD: [[u64; 5]; 2] = [[75, 57, 46, 38, 29], [51, 40, 33, 28, 21]];
    for (apart_us, heard) in APART_US.into_iter().zip(HEARD) {
        for (count, heard) in MEMBERS.into_iter().zip(heard) {
            let came = run(By::Spun, count, apart_us, 0);
            assert!(
                came.heard.abs_diff(heard) <= 1 && (45..60).contains(&came.late_ms),
                "{count} members, a value each {apart_us} us: {came:?}"
            );
        }
    }
}

/// Move the world's clock on to `at_us`, and what it reads then.
fn reach(clock: &SetClock, at_us: u64) -> u64 {
    clock.advance_us(at_us.saturating_sub(clock.now_us()));
    clock.now_us()
}

/// What came of a run: the values heard of those meant for a member, in percent, and how late a value
/// was put, in milliseconds, each over all the members.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Came {
    heard: u64,
    late_ms: u64,
}

/// Run `count` members that each put `VALUES` values `apart_us` apart and step `by` between them,
/// begun up to five milliseconds apart as `draw` has it.
fn run(by: By, count: usize, apart_us: u64, draw: u64) -> Came {
    let sim = Sim::new(0x7e11 + draw);
    let clock = sim.clock();
    let mut members: Vec<Member> = (0u8..)
        .take(count)
        .map(|nth| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 1, 1 + nth));
            let groups = WorldGroups::on(host, |groups| groups.waits = true);
            let alone = |config: &mut crate::tests::Stated| {
                config.max_faces = 0;
                config.groups[0].profile.lease_ms = 60_000;
                config.groups[0].profile.join_interval_ms = 20_000;
            };
            let engine = open_member_on(&sim, groups, 0xa1 + nth, alone, |_| {});
            let heard = Arc::new(AtomicUsize::new(0));
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |_: &SampleRef<'_>| {
                into.fetch_add(1, Ordering::Relaxed);
            });
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("a session with ids left declares");
            Member {
                engine,
                receives_at: SocketAddr::new(host, GROUP_AT.port()),
                heard,
                began_us: 0,
                apart_us,
                sent: 0,
                late_us: 0,
                own: 0,
                next: Next::Over,
            }
        })
        .collect();
    {
        let _turned: Vec<_> = members.iter().map(|m| sim.beside(&m.engine)).collect();
        sim.turns_with_time(5, "each to know the others", || {
            let known = |m: &Member| m.engine.group_member_zids().len() == count - 1;
            members.iter().all(known)
        });
        sim.turns_to_rest();
        // What each said before another knew it is asked for, after a while drawn by their number.
        for _ in 0..30 {
            sim.advance_ms(10);
            sim.turns_to_rest();
        }
    }
    // From here on a member is stepped by its own program alone.
    sim.waits_block();
    let begins_us = clock.now_us();
    for (nth, member) in (1u64..).zip(&mut members) {
        member.began_us = begins_us + nth * (1_237 + 977 * draw) % 5_000;
        member.next = Next::Looks(member.began_us);
        member.hold_own(&sim, 0);
    }

    let soonest = |members: &[Member]| {
        let next = members.iter().enumerate();
        next.filter_map(|(nth, member)| Some((member.next.at_us()?, nth)))
            .min()
    };
    while let Some((at_us, nth)) = soonest(&members) {
        let member = &mut members[nth];
        match member.next {
            Next::Looks(_) if at_us >= member.due_us() && member.sent == VALUES => {
                member.next = Next::Over;
            }
            Next::Looks(_) => {
                let now_us = reach(&clock, at_us);
                if member.sent < VALUES && member.due_in_ms(now_us) == 0 {
                    member.put(&sim, now_us);
                    for other in &mut members {
                        if matches!(other.next, Next::Waits(_)) && other.unread(&sim) > 0 {
                            other.next = Next::Reads(now_us + WAKE_US);
                        }
                    }
                } else if member.unread(&sim) > 0 {
                    member.next = Next::Reads(now_us);
                } else if member.own > 0 {
                    member.next = Next::Looks(now_us + member.own as u64 * READ_US);
                    member.hold_own(&sim, 0);
                } else {
                    member.next = Next::Waits(match by {
                        By::Told => member.due_us(),
                        By::Spun => {
                            now_us + u64::from(crate::tests::client_config().idle_wait_ms) * 1_000
                        }
                    });
                }
            }
            Next::Reads(_) => {
                let now_us = reach(&clock, at_us);
                let took = (member.unread(&sim) + member.own) as u64;
                member.step(by, now_us);
                assert_eq!(member.unread(&sim), 0, "a step reads what is there");
                assert_eq!(clock.now_us(), now_us, "and waits for no more");
                member.hold_own(&sim, 0);
                member.next = Next::Looks(now_us + took * READ_US);
            }
            // The first of all to have something to do: nothing comes before its wait ends, so what is
            // left of the wait is made whole.
            Next::Waits(until_us) => {
                let now_us = clock.now_us();
                if now_us >= until_us || (by == By::Told && member.due_in_ms(now_us) == 0) {
                    member.next = Next::Looks(until_us);
                    continue;
                }
                member.step(by, now_us);
                let ended_us = clock.now_us();
                assert!(ended_us > now_us, "a step with nothing to read waits");
                assert!(
                    by == By::Spun || ended_us <= until_us,
                    "a step told of {until_us} us ended at {ended_us}"
                );
                member.next = Next::Looks(ended_us);
            }
            Next::Over => {}
        }
    }

    let puts = count as u64 * VALUES;
    let heard: usize = members
        .iter()
        .map(|m| m.heard.load(Ordering::Relaxed))
        .sum();
    let late_us: u64 = members.iter().map(|m| m.late_us).sum();
    for member in &members {
        SessionDrive::close(&*member.engine);
    }
    Came {
        heard: heard as u64 * 100 / (puts * (count as u64 - 1)),
        late_ms: late_us / puts / 1_000,
    }
}
