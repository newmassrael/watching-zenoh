// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client whose node is looked up in its dial walk (`crate::look_up`), in the simulated world
//! (`tests::sim`): its walk scouts the world's group over a datagram socket of the world
//! (`scout_datagram::LookSocket`), a node of the world answers (`Sim::hello_responder`), and the
//! walk dials where it answered, for that node, as zenoh-pico's open does; under the session's
//! `lookup-after-loss` policy it looks again after a loss, as zenoh-pico's reopen does.

use std::cell::RefCell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{ScoutAsk, SessionDrive};
use wz_runtime_coop::ClockSource;
use wz_session_core::policy::{MulticastLoopback, SessionPolicy};
use wz_session_core::transport_refusal::LinkOpenError;

use super::redial_heap::counted;
use super::sim::{turn_beside, SetClock, Sim, SimEngine, SimUdpSocket, STAND_IN_AT};
use super::{CatchAll, Command, ROUTER_ZID};
use crate::look_up::{LookAsk, LookSockets, LookupPort, LookupSockets};
use crate::scout_datagram::LookSocket;
use crate::scout_port::{AskSockets, OfLocator, Taker};
use crate::{CoopConfig, DialFrom, EndpointAt, EndpointRefusal, OpenError, Refusal};

/// The simulation's seed: the session draws nothing the test reads.
const SEED: u64 = 0x1c;

/// The world's scouting group, zenoh's default.
const GROUP: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)), 7446);

/// A look's budget: `scouting/timeout`.
const BUDGET_MS: u64 = 50;

/// The calls of the world's lookup socket.
const SIM_LOOKUP: LookupPort = LookupPort::of::<LookSocket<SimUdpSocket>>();

/// A client of the world that states nothing to dial and looks its node up, looking again after a
/// loss where `after_loss`, its walk started again at the smallest wait after a loss.
fn looking(sim: &Sim, after_loss: bool) -> crate::tests::Stated {
    looking_as(sim, after_loss, false)
}

/// [`looking`], each Scout naming the session's own zid where `names_session`.
fn looking_as(sim: &Sim, after_loss: bool, names_session: bool) -> crate::tests::Stated {
    sim.config()
        .with(|config| CoopConfig {
            dial_from: DialFrom::LookedUp(LookAsk {
                port: SIM_LOOKUP,
                // A router is asked for, naming no asker.
                scout: ScoutAsk::under(
                    (GROUP.ip(), GROUP.port()),
                    0x01,
                    None,
                    BUDGET_MS,
                    &SessionPolicy::defaults(),
                ),
                sockets: LookSockets {
                    interface: None,
                    of_locator: OfLocator::NO,
                    ttl: None,
                    loopback: MulticastLoopback::OsDefault,
                },
                names_session,
                asks_again: false,
                after_loss,
                dials: LookAsk::dials_under(&wz_session_core::limits::RuntimeLimits::BUILD),
            }),
            redial_ms: after_loss.then_some(core::num::NonZeroU64::MIN),
            ..config
        })
        .dial(Vec::<String>::new())
}

/// The open judges the room its plan gives the looks before it takes anything: cells that hold a
/// look's place admit the session, cells a byte shorter, or none, refuse it as no memory of the
/// place's bytes, and a session that looks nothing up is admitted with no room. Turned red by a
/// judgment other than the one a lookup's holder is made by (`PlaceHolder::over`), whose make
/// after the take would then find no room the open did not refuse.
#[test]
fn the_looks_room_is_judged_before_the_open_takes_anything() {
    use crate::arena::ArenaRefused;
    use crate::look_up::{admit, cell_holding, lookup_place};

    let sim = Sim::new(SEED);
    let config = looking(&sim, false);
    let ask = config.look_ask();
    let holds = cell_holding(lookup_place(SIM_LOOKUP));
    assert_eq!(
        admit(ask, holds),
        Ok(()),
        "CONTROL: a cell that holds the place"
    );
    let short = Err(ArenaRefused::NoMemory {
        bytes: lookup_place(SIM_LOOKUP).size(),
    });
    assert_eq!(admit(ask, holds - 1), short);
    assert_eq!(admit(ask, 0), short);
    assert_eq!(admit(None, 0), Ok(()), "a session that looks nothing up");
}

/// A session whose node is looked up holds a dial row for each endpoint its look asks for, not the
/// build's count: the CONTROL is the look of the build's limits, and a look asking for one is held
/// one row. Turned red by dial rows sized from the build whatever the look asks
/// (`engine::dial_rows`).
#[test]
fn a_looked_up_sessions_dial_rows_are_those_its_look_asks_for() {
    let sim = Sim::new(SEED);
    let mut config = looking(&sim, false);
    assert_eq!(
        crate::engine::dial_rows(&config, &config.asks),
        LookAsk::dials_under(&wz_session_core::limits::RuntimeLimits::BUILD),
        "CONTROL: the build's limits"
    );
    let DialFrom::LookedUp(ask) = &mut config.dial_from else {
        panic!("a session that states nothing to dial looks its node up");
    };
    ask.dials = 1;
    assert_eq!(crate::engine::dial_rows(&config, &config.asks), 1);
}

/// A region laid out for a session that looks its node up takes no byte more than one laid out for
/// a session that dials the endpoints its config lists, each look taking a transmit slot; where
/// the slots are too short for a look, the first alone holds a place for it. Links that bring
/// buffers of their own have no slot in the region, which then holds a place for every look.
/// Turned red by a place laid out beside slots that hold a look (`ArenaPlan::lay_lookup`), by
/// none laid out beside slots too short for one, or by a place laid out for every region that
/// holds the ABI's (`HeldPlaces::lookup_of`).
#[test]
fn a_look_takes_a_transmit_slot_and_the_region_of_one_no_place_where_a_slot_holds_it() {
    use crate::arena::{HeldPlaces, OpenRegions, PlanShape};

    let sim = Sim::new(SEED);
    let listed = sim.config();
    let looked = looking(&sim, false);
    assert!(
        !listed.looks_up() && looked.looks_up(),
        "CONTROL: one session of each"
    );
    let looked_shape = looked.shape();
    let listed_shape = PlanShape {
        looks_up: false,
        ..looked_shape
    };
    assert_eq!(looked_shape, listed_shape.looking_up());
    let shapes = || [Ok(listed_shape), Ok(looked_shape)];
    let slot = crate::arena::ArenaPlan::planned(looked_shape, &looked.limits)
        .expect("the shape lays out")
        .slot_bytes();
    let held_in = |bytes: usize| {
        let place = core::alloc::Layout::from_size_align(bytes, 1).expect("a layout");
        HeldPlaces::NONE.with_lookup(place)
    };
    // A slot holds a look wherever the slot starts.
    let held_at_most = slot + 1 - wz_session_core::bounded::ARENA_ALIGN;
    let held = held_in(held_at_most);
    let both = SimEngine::open_regions(looked.limits, shapes(), held);
    let apart = SimEngine::open_regions(looked.limits, shapes(), held_in(held_at_most + 1));
    let set: &OpenRegions = &both;
    let apart: &OpenRegions = &apart;
    let ([Ok(first), Ok(second)], [Ok(first_apart), Ok(second_apart)]) =
        (set.regions(), apart.regions())
    else {
        panic!(
            "every shape lays out: {:?}, {:?}",
            set.regions(),
            apart.regions()
        );
    };
    let reserved =
        |region: &crate::arena::ShapeRegion| region.reserved_bytes().expect("the region's bytes");
    if cfg!(wz_links_lent) {
        assert_eq!(reserved(second), reserved(first), "a slot holds a look");
    } else {
        assert!(
            reserved(second) > reserved(first),
            "no slot of the region's, so the look has a place in it"
        );
    }
    assert_eq!(reserved(first_apart), reserved(first), "no look, no place");
    assert!(
        reserved(second_apart) > reserved(first) + slot,
        "a look past a slot takes a place of its own"
    );
}

/// The open of `config` on the world's links, its waits spending the world's clock.
fn opened(
    sim: &Sim,
    config: crate::tests::Stated,
) -> Result<crate::EngineHold<SimEngine>, OpenError> {
    sim.spend_idle_waits();
    let policy = crate::engine::resolve_policy(&config);
    SimEngine::open_stated_under(sim.links(), sim.clock(), sim.entropy(), config, policy)
}

/// A walk that looks its node up opens to the node that answers, where it answered, with its one
/// Scout; with nobody answering, the open ends at the lookup's budget, refused as no node found
/// (the CONTROL, read first). Turned red by a lookup that writes no row (`lookup_turn`'s `Found`),
/// a walk that ends at the lookup's row before it is looked up (`walk_over` at the look's start
/// left out), a refusal named as a dial's, or a dialled text that is not the row the walk wrote.
#[test]
fn a_walk_that_looks_its_node_up_opens_to_the_node_that_answers() {
    let sim = Sim::new(SEED);
    let silent = sim.hello_responder(GROUP, None);
    let refused = opened(&sim, looking(&sim, false)).err();
    assert_eq!(
        refused,
        Some(OpenError::Unreachable(EndpointRefusal::new(
            EndpointAt::Dial(0),
            Refusal::NoNodeFound
        ))),
        "CONTROL: nobody answers"
    );
    assert!(silent.scouts() >= 1, "CONTROL: the walk scouted");
    drop(silent);

    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
    let engine = opened(&sim, looking(&sim, false)).expect("the walk opens to the node found");
    assert_eq!(engine.faces_up(), 1);
    assert_eq!(node.scouts(), 1, "one Scout, answered at once");
    assert_eq!(
        engine.read_dialled(str::to_owned),
        Some(format!("udp/{STAND_IN_AT}")),
        "the dial role's link is to where the node answered"
    );
}

std::thread_local! {
    /// The world's clock, which the opening of an [`Opening`] socket spends.
    static SPENT: RefCell<Option<SetClock>> = const { RefCell::new(None) };
}

/// The world's lookup socket on a host that takes `TAKES_MS` to open it, sends nothing by it where
/// not `SENDS`, and loses it before it is read where not `KEEPS`.
struct Opening<const TAKES_MS: u64, const SENDS: bool, const KEEPS: bool>(LookSocket<SimUdpSocket>);

impl<const TAKES_MS: u64, const SENDS: bool, const KEEPS: bool> LookupSockets
    for Opening<TAKES_MS, SENDS, KEEPS>
{
    fn open(ask: &ScoutAsk, sockets: &AskSockets<'_>) -> Result<Self, LinkOpenError> {
        SPENT.with(|clock| {
            if let Some(clock) = &*clock.borrow() {
                clock.advance_ms(TAKES_MS);
            }
        });
        LookSocket::open(ask, sockets).map(Self)
    }

    fn send(&mut self, scout: &[u8]) -> bool {
        SENDS && self.0.send(scout)
    }

    fn drain(&mut self, buffer: &mut [u8], taker: &mut Taker<'_>) {
        if KEEPS {
            self.0.drain(buffer, taker);
        }
    }

    fn gone(&self) -> bool {
        !KEEPS || self.0.gone()
    }

    fn wait(&mut self, ms: u32) {
        self.0.wait(ms);
    }
}

/// [`looking`] by the sockets `port` calls.
fn looking_by(sim: &Sim, port: LookupPort) -> crate::tests::Stated {
    looking(sim, false).with(|mut config| {
        let DialFrom::LookedUp(ask) = &mut config.dial_from else {
            panic!("a session that states nothing to dial looks its node up");
        };
        ask.port = port;
        config
    })
}

/// An open whose host takes longer than the whole of the look's budget to open its sockets finds
/// the node that answers, as the budget runs from the Scout. Turned red by a budget counted from
/// before the sockets opened, which ends the look at its first step.
#[test]
fn a_walk_whose_sockets_open_slowly_opens_to_the_node_that_answers() {
    let sim = Sim::new(SEED);
    SPENT.with(|clock| *clock.borrow_mut() = Some(sim.clock()));
    let _router = sim.stand_in(CatchAll::None);
    let node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
    let slow = LookupPort::of::<Opening<{ BUDGET_MS + 20 }, true, true>>();
    let engine = opened(&sim, looking_by(&sim, slow)).expect("the walk opens to the node found");
    assert_eq!((engine.faces_up(), node.scouts()), (1, 1));
    SPENT.with(|clock| *clock.borrow_mut() = None);
}

/// An open whose Scout no socket sent, and one whose socket is lost after its Scout left, are each
/// refused as that, not as one nobody answered, though a node was there to answer. Turned red by
/// either kept as `NoNodeFound`.
#[test]
fn a_walk_that_could_hear_no_node_does_not_say_that_nobody_answered() {
    for (port, why, scouts) in [
        (
            LookupPort::of::<Opening<0, false, true>>(),
            Refusal::ScoutNotSent,
            0,
        ),
        (
            LookupPort::of::<Opening<0, true, false>>(),
            Refusal::ScoutSocketsLost,
            1,
        ),
    ] {
        let sim = Sim::new(SEED);
        let _router = sim.stand_in(CatchAll::None);
        let node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
        let refused = opened(&sim, looking_by(&sim, port)).err();
        assert_eq!(
            refused,
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                why
            )))
        );
        // The refusal may come with no wait, in which the node would have read the Scout.
        turn_beside();
        assert_eq!(node.scouts(), scouts, "CONTROL: {why:?}");
    }
}

/// A node that answers for another node than the one reached where it says is not opened to: the
/// link closes at the InitAck, which carries another zid, and the open ends there, not at its
/// time. Turned red by the node found left off the dials the walk makes (`dialled_for` read
/// without `found_node`).
#[test]
fn a_walk_opens_to_no_node_but_the_one_that_answered() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let _other = sim.hello_responder(GROUP, Some((ROUTER_ZID ^ 0xff, STAND_IN_AT)));
    let config = looking(&sim, false);
    let open_us = config.open_timeout_ms * 1000;
    let refused = opened(&sim, config).err();
    assert!(
        matches!(refused, Some(OpenError::Unreachable(ref why)) if why.why != Refusal::NoNodeFound),
        "the node found is dialled and refused at its InitAck: {refused:?}"
    );
    let took_us = sim.clock().now_us();
    assert!(
        took_us < open_us,
        "the open ended at the InitAck, not at its time: {took_us} us"
    );
}

/// A node that answers with a locator nothing listens at is no node the client opens to: its link
/// is asked for and the open ends with no session, within its time. The CONTROL is the same answer
/// with the node there. Turned red by an open that is done once its look found a node.
#[test]
fn a_walk_opens_to_no_node_that_is_not_where_it_answers() {
    let open = |there: bool| {
        let sim = Sim::new(SEED);
        let _router = there.then(|| sim.stand_in(CatchAll::None));
        let _node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
        opened(&sim, looking(&sim, false)).map(|engine| engine.faces_up())
    };
    assert_eq!(open(true), Ok(1), "CONTROL: the node is where it answers");
    let refused = open(false).err();
    assert!(
        matches!(refused, Some(OpenError::Unreachable(ref why)) if why.why != Refusal::NoNodeFound),
        "the node found is dialled and does not answer: {refused:?}"
    );
}

/// A node that names a locator the client cannot dial before one it can is opened to by the second:
/// each locator of its Hello is an endpoint of the walk, in the Hello's order. With none it can dial
/// the open ends refused, at an endpoint of the node found (the CONTROL). Turned red by a lookup
/// that writes the first locator alone, or a walk that ends at the endpoint that was refused.
#[test]
fn a_walk_opens_to_a_node_by_the_first_of_its_locators_it_can_dial() {
    const UNDIALLED: [&str; 2] = ["serial//dev/ttyUSB0", "no locator at all"];
    let reached = format!("udp/{STAND_IN_AT}");
    let open = |locators: &[&str]| {
        let sim = Sim::new(SEED);
        let _router = sim.stand_in(CatchAll::None);
        let locators = locators.iter().map(|text| String::from(*text)).collect();
        let _node = sim.hello_responder_naming(GROUP, Some((ROUTER_ZID, locators)));
        opened(&sim, looking(&sim, false)).map(|engine| engine.read_dialled(str::to_owned))
    };
    for undialled in UNDIALLED {
        assert_eq!(
            open(&[undialled, &reached]),
            Ok(Some(reached.clone())),
            "past {undialled}"
        );
    }
    let refused = open(&UNDIALLED).err();
    assert!(
        matches!(refused, Some(OpenError::Unreachable(ref why)) if why.why != Refusal::NoNodeFound),
        "CONTROL: {refused:?}"
    );
}

/// The node of an open session that looked it up, lost, is looked up again under the session's
/// `lookup-after-loss` policy and opened to again, as zenoh-pico's reopen does; without the policy
/// the session goes on without it and scouts no more, as zenoh's client does (the CONTROL). Turned
/// red by a walk that does not look again (`dial_row` of the first row read as a listed one), or
/// that looks again where the policy is off (`rest_when_lost` left out of the open).
#[test]
fn a_lost_node_is_looked_up_again_under_the_policy() {
    for after_loss in [false, true] {
        let sim = Sim::new(SEED);
        let router = sim.stand_in(CatchAll::None);
        let node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
        let engine = opened(&sim, looking(&sim, after_loss)).expect("the walk opens");
        assert_eq!(node.scouts(), 1);
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the node to be lost", || engine.faces_up() == 0);
        let _again = sim.stand_in(CatchAll::None);
        if after_loss {
            sim.reads_until(&engine, "the node to be found and opened to again", || {
                engine.faces_up() == 1
            });
            assert!(node.scouts() >= 2, "the walk looked again");
        } else {
            for _ in 0..50 {
                let _ = SessionDrive::read(&*engine, false);
            }
            assert_eq!(
                node.scouts(),
                1,
                "CONTROL: no look again without the policy"
            );
            assert_eq!(engine.faces_up(), 0);
            assert_eq!(
                engine.read_dialled(str::to_owned),
                None,
                "no link of the dial role is up"
            );
            assert!(
                !SessionDrive::is_closed(&*engine),
                "CONTROL: the session goes on without its node"
            );
        }
    }
}

/// A walk that looks its lost node up again, read after read, allocates nothing: the look's socket
/// and its record lie in a transmit slot of the session's links, or in the place the open laid out
/// where those are too short, and its window is a value. Where the tables take their memory on
/// use the open took the place. The CONTROL is the Scouts counted while the allocations are: the
/// reads looked again. Turned red by a lookup whose state or socket takes memory of the heap as a
/// look begins or steps.
#[test]
fn a_walk_that_looks_its_node_up_again_allocates_nothing() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
    let engine = opened(&sim, looking(&sim, true)).expect("the walk opens");
    router.send(Command::Close);
    drop(router);
    drop(node);
    // Nobody answers from now on: each look ends at its budget, and the walk looks again.
    let silent = sim.hello_responder(GROUP, None);
    sim.reads_until(&engine, "the walk to look again", || silent.scouts() >= 2);
    let before = silent.scouts();
    let allocations = counted(|| {
        sim.reads_until(&engine, "the walk to look again twice more", || {
            silent.scouts() >= before + 2
        });
    });
    assert!(
        silent.scouts() >= before + 2,
        "CONTROL: the reads looked again"
    );
    assert_eq!(allocations, 0, "a look again takes no memory of the heap");
}

/// The Scouts of a walk whose look names the session name its own zid, the one its InitSyn
/// carries, as zenoh-pico's lookup names its session's; one whose look does not names none (the
/// CONTROL). Turned red by a look that names the ask's zid where it names the session's
/// (`lookup_turn`'s `asker`).
#[test]
fn a_look_that_names_the_session_scouts_with_its_zid() {
    let named = |names_session: bool| {
        let sim = Sim::new(SEED);
        let _router = sim.stand_in(CatchAll::None);
        let node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
        let config = looking_as(&sim, false, names_session);
        let engine = opened(&sim, config).expect("the walk opens");
        let zid = engine.session_zid();
        let scout = node.last_scout();
        scout
            .windows(zid.as_slice().len())
            .any(|bytes| bytes == zid.as_slice())
    };
    assert!(!named(false), "CONTROL: a Scout that names no zid");
    assert!(named(true), "the Scout names the session's zid");
}

/// A client that looks its node up and lists a port its open does not require, which does not
/// parse: the open passes the port over and goes on to its look, which opens to the node that
/// answers, as an open with endpoints to dial goes on past such a port. The CONTROL is the port
/// required, which fails the open with the port's refusal. Turned red by an open that judges the
/// port by the endpoints written to dial, which a look has written none of yet, and not by its
/// walk (`LinkPlan::dial_walks`).
#[cfg(feature = "listen")]
#[test]
fn a_port_passed_over_at_the_open_leaves_the_look_to_open() {
    use crate::OpenPersistence;
    let open = |listen_required| {
        let sim = Sim::new(SEED);
        let _router = sim.stand_in(CatchAll::None);
        let _node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
        let config = looking(&sim, false)
            .with(|config| CoopConfig {
                persistence: OpenPersistence {
                    listen_required,
                    ..OpenPersistence::default()
                },
                ..config
            })
            .listen(vec!["tcp/127.0.0.1:no-port".to_owned()]);
        opened(&sim, config).map(|engine| engine.faces_up())
    };
    assert!(
        matches!(
            open(true),
            Err(OpenError::Listen(EndpointRefusal {
                endpoint: EndpointAt::Listen(0),
                why: Refusal::Locator(_),
                ..
            }))
        ),
        "CONTROL: a required port that does not parse fails the open"
    );
    assert_eq!(open(false), Ok(1), "the look opens past the port");
}

/// A client that looks its node up and lists a group its open does not require, whose endpoint
/// names no group: the open passes the group over and goes on to its look, which opens to the node
/// that answers, as it goes on past such a port. The CONTROL is the group required, which fails
/// the open with the group's refusal. Turned red by an open that judges the group by the endpoints
/// written to dial, which a look has written none of yet, and not by its walk
/// (`LinkPlan::dial_walks` in `Groups::group_judged`).
#[cfg(feature = "group")]
#[test]
fn a_group_passed_over_at_the_open_leaves_the_look_to_open() {
    use crate::OpenPersistence;
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

    let open = |listen_required| {
        let sim = Sim::new(SEED);
        let _router = sim.stand_in(CatchAll::None);
        let _node = sim.hello_responder(GROUP, Some((ROUTER_ZID, STAND_IN_AT)));
        let config = looking(&sim, false)
            .with(|config| CoopConfig {
                persistence: OpenPersistence {
                    listen_required,
                    ..OpenPersistence::default()
                },
                ..config
            })
            .joining(vec![GroupJoin {
                // A unicast address: no group.
                endpoint: "udp/192.0.2.9:7447".to_owned(),
                profile: GroupProfile {
                    lease_ms: 10_000,
                    join_interval_ms: 100,
                    max_sessions: None,
                    seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                    req_id_res: 0x02,
                    batch_size: 2_048,
                    is_qos: false,
                    compression: false,
                },
                is_shm: false,
                declarations: GroupDeclarations::Entities,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                loopback: None,
            }]);
        opened(&sim, config).map(|engine| engine.faces_up())
    };
    assert!(
        matches!(
            open(true),
            Err(OpenError::Group(EndpointRefusal {
                endpoint: EndpointAt::Group(0),
                why: Refusal::GroupEndpoint(_),
                ..
            }))
        ),
        "CONTROL: a required group that names no group fails the open"
    );
    assert_eq!(open(false), Ok(1), "the look opens past the group");
}

/// A region names the place of a lookup's sockets only for a session that looks its node up: of a set
/// laid out with one, a session that dials its listed endpoints takes its region with no place asked,
/// and one that looks up takes its own where it asks the place of the set, not another. Turned red by a
/// comparison that holds every session of a set to its lookup's place, or none to it.
#[test]
fn a_sets_lookup_place_is_asked_of_the_sessions_that_look_up_alone() {
    use crate::arena::{HeldPlaces, LaidFrom, LaidOver, RegionSet};

    let place = |bytes| core::alloc::Layout::from_size_align(bytes, 8).expect("a layout");
    let own = super::arena::dialer_client(1);
    let looks = own.shape().looking_up();
    let set = SimEngine::open_regions(
        own.limits,
        [Ok(own.shape()), Ok(looks)],
        HeldPlaces::NONE.with_lookup(place(40)),
    );
    let taken = |at, shape, lookup| {
        LaidFrom {
            shape,
            over: LaidOver::of(
                wz_runtime_coop::session_drive::LinksShape::of_type::<
                    super::sim::SimLinks,
                    crate::LinkCount,
                >(),
                lookup,
                &own.limits,
            ),
        }
        .takes(
            set.region_at(at).expect("the shape lays out"),
            set.laid_over(),
        )
    };
    assert!(taken(0, own.shape(), None));
    assert!(taken(1, looks, Some(place(40))));
    assert!(!taken(1, looks, Some(place(48))), "another place");
    assert!(!taken(1, looks, None), "no place");
    assert!(!taken(0, looks, Some(place(40))), "another shape");
}
