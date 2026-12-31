// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The state of a session whose shape the build fixes, opened in the session's image, the one block
//! its open takes: one reservation, the region zeroed in the image and the arena after it, given back
//! once when every holder is let go; a memory with none to give takes nothing.

use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::Arc;

use wz_session_core::bounded::Arena;

use super::client_config;
use super::sim::{IpEngine, Sim, SESSION_HOST};
use crate::arena::{
    AllocatorMemory, AnyMemory, ArenaMemory, ArenaPlan, ArenaRefused, HeldPlaces, OpenRegions,
    OpenStorage, PlanFrom, SessionArena,
};
use crate::image::{ImageHead, Taken};
use crate::region::StateRegion;
use crate::EngineHold;

/// A region of an engine that keeps no record of a face beside the face's row: what a test of the
/// reservation alone opens, whose shape no engine's record changes.
type Region = StateRegion<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>;

/// The allocator, counting its reservations and what it is given back, and keeping the bytes it
/// was last asked for and where it gave them.
struct Counted {
    reserves: AtomicUsize,
    releases: AtomicUsize,
    last: AtomicUsize,
    at: AtomicPtr<u8>,
}

impl Counted {
    const fn new() -> Self {
        Self {
            reserves: AtomicUsize::new(0),
            releases: AtomicUsize::new(0),
            last: AtomicUsize::new(0),
            at: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// The reservations and the releases so far.
    fn counts(&self) -> (usize, usize) {
        (
            self.reserves.load(Ordering::SeqCst),
            self.releases.load(Ordering::SeqCst),
        )
    }
}

impl ArenaMemory for Counted {
    fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
        self.reserves.fetch_add(1, Ordering::SeqCst);
        self.last.store(layout.size(), Ordering::SeqCst);
        let base = AllocatorMemory.reserve(layout)?;
        self.at.store(base.as_ptr(), Ordering::SeqCst);
        Some(base)
    }

    unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
        self.releases.fetch_add(1, Ordering::SeqCst);
        // SAFETY: the caller's contract: the allocator gave `base` for `layout`, given back once.
        unsafe { AllocatorMemory.release(base, layout) }
    }
}

/// A memory with none to give.
struct NoMemory;

impl ArenaMemory for NoMemory {
    fn reserve(&self, _layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
        None
    }

    unsafe fn release(&self, _base: core::ptr::NonNull<u8>, _layout: core::alloc::Layout) {
        unreachable!("a memory that gave nothing is given nothing back");
    }
}

/// A session of `sim`'s config opened in a block of `memory`, laid out by a region of its shape.
fn opened_in(sim: &Sim, memory: AnyMemory) -> EngineHold<IpEngine> {
    let regions = region_of(&sim.config());
    IpEngine::open_made_in(
        sim.ip_links(SESSION_HOST),
        sim.clock(),
        sim.entropy(),
        sim.config(),
        wz_session_core::policy::SessionPolicy::defaults(),
        crate::OpenKeyIds::none(),
        OpenStorage {
            memory,
            plan: PlanFrom::Regions { regions, at: 0 },
        },
    )
    .expect("the session opens in its region")
}

/// A session of `sim`'s config prepared in a block of `memory`, its links held back and none of its
/// tables made: by the rows of a region of its shape, or by those a walk of its config lays out.
fn prepared_in(
    sim: &Sim,
    memory: AnyMemory,
    walked: bool,
) -> crate::Prepared<super::sim::SimIpLinks, super::sim::SetClock> {
    let policy = wz_session_core::policy::SessionPolicy::defaults();
    prepared_under(sim, memory, walked, &policy, crate::OpenKeyIds::none())
}

/// [`prepared_in`] under `policy`, with `key_ids`.
pub(super) fn prepared_under(
    sim: &Sim,
    memory: AnyMemory,
    walked: bool,
    policy: &wz_session_core::policy::SessionPolicy,
    key_ids: crate::OpenKeyIds,
) -> crate::Prepared<super::sim::SimIpLinks, super::sim::SetClock> {
    use crate::open_source::OpenSource;

    let config = sim.config();
    let plan = if walked {
        PlanFrom::Config
    } else {
        PlanFrom::Regions {
            regions: region_of(&config),
            at: 0,
        }
    };
    config
        .open_with(|input| {
            IpEngine::prepare_at(
                crate::MadeLinks(sim.ip_links(SESSION_HOST)),
                sim.clock(),
                sim.entropy(),
                input.written_at(&mut core::mem::MaybeUninit::uninit()),
                policy,
                key_ids,
                OpenStorage { memory, plan },
            )
        })
        .expect("the session is prepared")
}

/// A prepared session let go of before it is built gives its one block back, once, whichever way its
/// rows were laid out. Turned red by a prepared session whose drop lets go of what it took and not
/// of what it wrote at the engine's place (its links, its config and its keys hold the block), or
/// by one that builds in a block of another size.
#[test]
fn a_prepared_session_let_go_of_unbuilt_gives_its_block_back() {
    for walked in [false, true] {
        let memory: &'static Counted = Box::leak(Box::new(Counted::new()));
        let sim = Sim::new(0x5eed_9e70);
        let prepared = prepared_in(&sim, AnyMemory::of(memory), walked);
        assert_eq!(memory.counts(), (1, 0), "walked {walked}: one block taken");
        drop(prepared);
        assert_eq!(memory.counts(), (1, 1), "walked {walked}: given back once");
    }
}

/// Where the prepare accepts a session, its build asks nothing of the memory and nothing of the heap,
/// so there is no place a build could be refused at; the session it makes opens its links and closes
/// as any other. Turned red by a table or a value the build takes for itself in place of the prepare.
#[test]
fn the_build_of_a_prepared_session_takes_no_memory() {
    use super::{redial_heap::counted, CatchAll};

    for walked in [false, true] {
        let memory: &'static Counted = Box::leak(Box::new(Counted::new()));
        let sim = Sim::new(0x5eed_9e71);
        let _router = sim.stand_in(CatchAll::None);
        let prepared = prepared_in(&sim, AnyMemory::of(memory), walked);
        let mut built = None;
        let allocations = counted(|| built = Some(prepared.build().engine));
        assert_eq!(allocations, 0, "walked {walked}: the heap");
        assert_eq!(memory.counts(), (1, 0), "walked {walked}: the memory");
        let engine = built.expect("CONTROL: the session was built");
        drop(IpEngine::open_assembled(engine).expect("the session opens"));
        assert_eq!(memory.counts(), (1, 1), "walked {walked}: given back once");
    }
}

/// What is declared into a prepared session stands in it as its engine is made, before anything else
/// it declares: each subscriber's row and its key's declaration in the order they were declared. The
/// session is held by nobody until then, waits for the start it was given, and gives its block back
/// with its last holder; the build asks neither the memory nor the heap for anything. A declaration
/// the session refuses leaves its order with the caller. Turned red by a holder counted before the
/// build (the weak holder reaches an engine with no tables), by a build that makes the application's
/// tables over, or one that forgets what the prepared session's links wait for.
#[test]
fn a_prepared_session_is_built_of_what_was_declared_into_it() {
    use super::{own_key, redial_heap::counted, CatchAll};
    use crate::{AfterStart, OpenUntil};
    use wz_capi_port::{ListenerAsk, OwnPrefix, SubscriberSink};
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::locality::Locality;
    use wz_session_core::session_tables::own_key::RowAsk;
    use wz_session_core::sink::SampleRef;

    let ask = || {
        let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
        Some(ListenerAsk::subscriber(Locality::Any, sink))
    };
    for walked in [false, true] {
        let memory: &'static Counted = Box::leak(Box::new(Counted::new()));
        let sim = Sim::new(0x5eed_9e72);
        let _router = sim.stand_in(CatchAll::None);
        let mut prepared = prepared_in(&sim, AnyMemory::of(memory), walked);
        prepared.hold_links_to_start(AfterStart::Open(OpenUntil::LinkUp));
        // SAFETY: the holder is read through below only once the engine is made, and is let go of
        // after that; the weak holder is the one taken of it before.
        let engine = unsafe { prepared.first_holder() };
        let weak = EngineHold::weak(&engine);
        let declared = |key: &str| {
            let mut order = ask();
            // SAFETY: the engine is not made until every declaration below returned.
            let made = unsafe {
                IpEngine::declare_prepared(
                    &engine,
                    IpEngine::prepared_rules(&engine),
                    key,
                    own_key(OwnPrefix::Whole, None),
                    EntityLinks::ANY,
                    RowAsk::Listener(&mut order),
                )
            };
            (made.map(|(row, _)| row), order.is_some())
        };
        let (first, _) = declared("demo/first");
        let (second, _) = declared("demo/second");
        let (refused, left) = declared(&"k".repeat(1 << 17));
        assert!(refused.is_err(), "walked {walked}: a key past every bound");
        assert!(left, "walked {walked}: a refused order stays its caller's");
        assert!(weak.hold().is_none(), "walked {walked}: no engine yet");

        // SAFETY: what this session answered, handed once, by the one thread that has it.
        let allocations = counted(|| unsafe { prepared.build_held(&engine) });
        assert_eq!(allocations, 0, "walked {walked}: the heap");
        assert_eq!(memory.counts(), (1, 0), "walked {walked}: the memory");
        assert!(weak.hold().is_some(), "CONTROL: walked {walked}: made");
        let mut order = ask();
        let (third, _) = engine
            .declare_row(
                "demo/third",
                own_key(OwnPrefix::Whole, None),
                EntityLinks::ANY,
                RowAsk::Listener(&mut order),
            )
            .expect("CONTROL: the made session declares");
        let texts: Vec<String> = engine
            .keyexpr_declarations()
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(texts, ["demo/first", "demo/second", "demo/third"]);
        let first = first.expect("a session prepared takes a subscriber");
        let second = second.expect("and another");
        assert!(first != second && second != third && first != third);

        assert!(engine.waits_for_start(), "walked {walked}: held back");
        engine.start_held_links().expect("the session starts");
        assert!(!engine.waits_for_start(), "walked {walked}: started");
        for row in [third, second, first] {
            engine.undeclare_entity(row);
        }
        assert!(
            engine.keyexpr_declarations().is_empty(),
            "walked {walked}: each declaration went with its entity"
        );
        drop(engine);
        assert!(weak.hold().is_none(), "walked {walked}: one holder");
        drop(weak);
        assert_eq!(memory.counts(), (1, 1), "walked {walked}: given back once");
    }
}

/// A prepared session is ruled by its policy before anything is declared into it: an entity limited to
/// a set of links is declared where `entity-link-restriction` honours one, and refused at the set
/// where it does not. Turned red by tables ruled as the session's links are opened, which refuse
/// every set an open declares.
#[cfg(feature = "link-sets")]
#[test]
fn a_set_declared_into_a_prepared_session_is_ruled_by_its_policy() {
    use super::{link_sets, own_key};
    use wz_capi_port::{ListenerAsk, OwnPrefix, SubscriberSink};
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::{EntityLinkRestriction, SessionPolicy};
    use wz_session_core::session_tables::own_key::RowAsk;
    use wz_session_core::sink::SampleRef;

    let mut refuses = SessionPolicy::defaults();
    refuses
        .select_entity_link_restriction(EntityLinkRestriction::Off)
        .expect("the test build's domain holds every value");
    for (policy, honoured) in [(link_sets::sets_policy(), true), (refuses, false)] {
        let memory: &'static Counted = Box::leak(Box::new(Counted::new()));
        let sim = Sim::new(0x5eed_9e73);
        let key_ids = crate::OpenKeyIds::none();
        let prepared = prepared_under(&sim, AnyMemory::of(memory), false, &policy, key_ids);
        // SAFETY: the holder is read through by nothing until the engine is made.
        let engine = unsafe { prepared.first_holder() };
        let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
        let mut order = Some(ListenerAsk::subscriber(Locality::Any, sink));
        // SAFETY: the engine is made below.
        let declared = unsafe {
            IpEngine::declare_prepared(
                &engine,
                IpEngine::prepared_rules(&engine),
                "demo/set",
                own_key(OwnPrefix::Whole, None),
                EntityLinks::of(link_sets::slots([1])),
                RowAsk::Listener(&mut order),
            )
        };
        assert_eq!(declared.is_ok(), honoured);
        // SAFETY: what this session answered, handed once.
        unsafe { prepared.build_held(&engine) };
        drop(engine);
        assert_eq!(memory.counts(), (1, 1), "given back once");
    }
}

/// The allocator as a memory of pages, which gives its blocks zero and is asked for one ahead of an
/// open's config, with room for as many blocks at a time as it is made with.
#[cfg(wz_open_ahead)]
pub(crate) struct Paged(Counted, usize);

#[cfg(wz_open_ahead)]
impl Paged {
    /// With room for one block.
    pub(crate) const fn new() -> Self {
        Self::of_room(1)
    }

    /// With room for `blocks`.
    const fn of_room(blocks: usize) -> Self {
        Self(Counted::new(), blocks)
    }

    /// The reservations and the releases so far.
    pub(crate) fn counts(&self) -> (usize, usize) {
        self.0.counts()
    }

    /// The addresses of the block it gave last.
    pub(crate) fn block(&self) -> core::ops::Range<usize> {
        let at = self.0.at.load(Ordering::SeqCst).addr();
        at..at + self.0.last.load(Ordering::SeqCst)
    }
}

#[cfg(wz_open_ahead)]
impl ArenaMemory for Paged {
    fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
        let (given, back) = self.0.counts();
        if given - back >= self.1 {
            return None;
        }
        let base = self.0.reserve(layout)?;
        // SAFETY: the allocator gave `layout.size()` bytes at `base` to this call alone.
        unsafe { base.as_ptr().write_bytes(0, layout.size()) };
        Some(base)
    }

    fn reserves_zeroed(&self) -> bool {
        true
    }

    fn takes_ahead(&self) -> bool {
        true
    }

    unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
        // SAFETY: the caller's contract, handed on.
        unsafe { self.0.release(base, layout) }
    }
}

/// The block of a session of `guessed` that `memory` gives before its config is read.
#[cfg(wz_open_ahead)]
pub(crate) fn taken_ahead<R>(
    guessed: &crate::tests::Stated,
    memory: AnyMemory,
) -> crate::open_ahead::OpenAhead<R> {
    let storage = OpenStorage {
        memory,
        plan: PlanFrom::Regions {
            regions: region_of(guessed),
            at: 0,
        },
    };
    let rows = IpEngine::ahead_rows(&guessed.limits).expect("a build that takes blocks ahead");
    // The region was laid out under these limits and this shape: the count is of the two.
    IpEngine::take_ahead(&storage, rows, |_| Some(guessed.shape()))
        .expect("a memory of pages gives one")
}

/// A session of `sim`'s network assembled of what `config` states, read into a block of `memory` taken
/// first for a session of `guessed`, that block let go of by its open, and its links then opened.
#[cfg(wz_open_ahead)]
fn opened_ahead(
    sim: &Sim,
    config: impl Fn() -> crate::tests::Stated,
    guessed: &crate::tests::Stated,
    memory: AnyMemory,
) -> Result<EngineHold<IpEngine>, crate::OpenError> {
    let own = region_of(&config());
    let mut ahead = Some(taken_ahead::<()>(guessed, memory));
    let engine = crate::open_ahead::read_into(&mut ahead, |places| {
        config().open_read_to(places, |input| {
            IpEngine::assemble(
                sim.ip_links(SESSION_HOST),
                sim.clock(),
                sim.entropy(),
                input,
                wz_session_core::policy::SessionPolicy::defaults(),
                crate::OpenKeyIds::none(),
                OpenStorage {
                    memory,
                    plan: PlanFrom::Regions {
                        regions: own,
                        at: 0,
                    },
                },
            )
        })
    })?;
    IpEngine::open_assembled(engine)
}

/// A session whose config was read into the block its open took ahead lies in that block, and opens
/// and closes over it as one read apart does. Turned red by an open that asks its memory for another
/// block, or by an engine that reads its config or its limits from anywhere but where they were read
/// to.
#[cfg(wz_open_ahead)]
#[test]
fn a_session_lies_in_the_block_its_config_was_read_into() {
    use super::CatchAll;

    static PAGES: Paged = Paged::new();
    let sim = Sim::new(0x5eed_9e64);
    let _router = sim.stand_in(CatchAll::None);
    let engine = opened_ahead(&sim, || sim.config(), &sim.config(), AnyMemory::of(&PAGES))
        .expect("the session opens");
    assert_eq!(PAGES.counts(), (1, 0), "one block, taken before the config");
    drop(engine);
    assert_eq!(PAGES.counts(), (1, 1));
}

/// What an open holds beside its config while it assembles the session lies in the block it took,
/// where the session's first link reads into, and leaves it zero before the session opens a link;
/// the room of a session that joins a group alone lies where the group writes its first message; and
/// an open whose room is longer than that buffer takes no block ahead, nor asks its memory for one.
/// Turned red by a room in a frame, by one that runs past the buffer, or by a buffer that is lent
/// with what the open held in it.
#[cfg(wz_open_ahead)]
#[test]
fn what_an_open_holds_beside_its_config_lies_where_its_first_link_reads() {
    use super::CatchAll;
    use crate::open_ahead::{read_into, OpenAhead, ReadPlaces};
    use core::mem::MaybeUninit;

    static PAGES: Paged = Paged::new();
    /// Whether the room of an open of what `tune` makes of a client's config lay in its block, and
    /// whether its bytes were zero once the open was assembled; none where it took no block ahead.
    /// The session then opens where it `dials`.
    fn held<const BYTES: usize>(
        seed: u64,
        dials: bool,
        tune: impl Fn(crate::tests::Stated) -> crate::tests::Stated,
    ) -> Option<(bool, bool)> {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let config = || tune(sim.config());
        let regions = region_of(&config());
        let over = || OpenStorage {
            memory: AnyMemory::of(&PAGES),
            plan: PlanFrom::Regions { regions, at: 0 },
        };
        let rows = IpEngine::ahead_rows(&config().limits).expect("a build that takes blocks");
        let mut ahead: Option<OpenAhead<[MaybeUninit<u8>; BYTES]>> =
            IpEngine::take_ahead(&over(), rows, |_| Some(config().shape()));
        ahead.as_ref()?;
        let block = PAGES.0.at.load(Ordering::SeqCst) as usize;
        let block = block..block + PAGES.0.last.load(Ordering::SeqCst);
        let mut room_at = None;
        let engine = read_into(&mut ahead, |places| {
            let (ahead, lent) = (places.ahead, places.lent());
            let limits_at = lent.limits.as_ptr() as usize;
            assert!(block.contains(&limits_at), "CONTROL: the limits do");
            let room: *mut [MaybeUninit<u8>; BYTES] = lent.room.as_mut_ptr();
            let mut places = ReadPlaces::apart(lent.limits, lent.config, lent.room);
            places.ahead = ahead;
            // SAFETY: the place of the room, as long.
            unsafe { room.cast::<u8>().write_bytes(0xa5, BYTES) };
            room_at = Some(room.cast::<u8>());
            config().open_read_to(places, |input| {
                IpEngine::assemble(
                    sim.ip_links(SESSION_HOST),
                    sim.clock(),
                    sim.entropy(),
                    input,
                    wz_session_core::policy::SessionPolicy::defaults(),
                    crate::OpenKeyIds::none(),
                    over(),
                )
            })
        })
        .expect("the session is assembled");
        let room_at = room_at.expect("the config was read");
        let within = block.contains(&(room_at as usize));
        // SAFETY: bytes of the block, which the session holds, read before it opens a link.
        let zero = within
            && unsafe { core::slice::from_raw_parts(room_at, BYTES) }
                .iter()
                .all(|byte| *byte == 0);
        if dials {
            drop(IpEngine::open_assembled(engine).expect("the session opens"));
        }
        Some((within, zero))
    }
    let lent = cfg!(wz_links_lent);
    assert_eq!(
        held::<256>(0x5eed_9e67, true, |config| config),
        Some((lent, lent))
    );
    #[cfg(feature = "group")]
    assert_eq!(
        held::<256>(0x5eed_9e69, false, |mut config| {
            config.set_dial(core::iter::empty::<&str>());
            config.joining([wz_capi_port::group::GroupJoin {
                endpoint: "udp/224.0.0.1:7447#iface=lo".to_owned(),
                profile: wz_capi_port::group::GroupProfile {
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
                declarations: wz_capi_port::group::GroupDeclarations::Entities,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                loopback: None,
            }])
        }),
        Some((lent, lent)),
        "a session of a group alone"
    );
    const PAST: usize = 1 << 18;
    let counted = PAGES.0.counts();
    let past = held::<PAST>(0x5eed_9e68, true, |config| config);
    if lent {
        assert_eq!(past, None, "no buffer holds it");
        assert_eq!(PAGES.0.counts(), counted, "and no block was asked for");
    } else {
        assert_eq!(past, Some((false, false)));
    }
}

/// A session of another shape than the region its open names, or whose limits size another block,
/// takes no block ahead: its config is read once, apart, and it opens in the one block it asks its
/// memory for. The CONTROL is the session the region was laid out for. Turned red by a count of the
/// config that leaves its endpoints or its limits out, whose open then holds two blocks at once.
#[cfg(all(wz_open_ahead, feature = "runtime-plan"))]
#[test]
fn a_session_of_another_shape_than_its_region_asks_for_one_block() {
    use super::CatchAll;

    static PAGES: Paged = Paged::new();
    let sim = Sim::new(0x5eed_9e65);
    let _router = sim.stand_in(CatchAll::None);
    let config = || {
        let first = sim.config().dials().to_vec();
        sim.config()
            .dial(first.into_iter().chain(["tcp/10.0.0.9:7447".to_owned()]))
    };
    let regions = region_of(&sim.config());
    let storage = || OpenStorage {
        memory: AnyMemory::of(&PAGES),
        plan: PlanFrom::Regions { regions, at: 0 },
    };
    let rows = IpEngine::ahead_rows(&sim.config().limits).expect("a build that takes blocks ahead");
    let ahead = |counted: &dyn Fn(
        &mut wz_session_core::limits::SessionLimits,
    ) -> Option<crate::arena::PlanShape>| {
        IpEngine::take_ahead::<_, ()>(&storage(), rows, counted)
    };
    assert!(ahead(&|_| Some(config().shape())).is_none());
    assert!(ahead(&|limits| {
        let halved = limits.select_key_arena_bytes(limits.key_arena_bytes() / 2);
        halved.expect("within the limit's domain");
        Some(sim.config().shape())
    })
    .is_none());
    assert!(ahead(&|_| None).is_none());
    assert_eq!(PAGES.counts(), (0, 0), "no block is taken for another's");
    assert!(ahead(&|_| Some(sim.config().shape())).is_some());
    let before = PAGES.counts();
    assert_eq!(before, (1, 1), "CONTROL");
    let engine =
        crate::open_ahead::read_into(&mut None::<crate::open_ahead::OpenAhead<()>>, |places| {
            config().open_read_to(places, |input| {
                IpEngine::assemble(
                    sim.ip_links(SESSION_HOST),
                    sim.clock(),
                    sim.entropy(),
                    input,
                    wz_session_core::policy::SessionPolicy::defaults(),
                    crate::OpenKeyIds::none(),
                    storage(),
                )
            })
        })
        .expect("the session is assembled");
    let engine = IpEngine::open_assembled(engine).expect("the session opens");
    assert_eq!(PAGES.counts(), (2, 1), "one block, of its own size");
    drop(engine);
    assert_eq!(PAGES.counts(), (2, 2));
}

/// An open that names no link, whose session is of another shape than the block taken for it, and one
/// whose dial is refused, once the session lies in its block, answer as one read apart does and give
/// back the block taken ahead. Turned red by a refusal that leaves the block out, or that is
/// another where the config was read into it, for want of memory among them.
#[cfg(wz_open_ahead)]
#[test]
fn an_open_refused_gives_back_the_block_it_took_ahead() {
    static PAGES: Paged = Paged::of_room(2);
    let sim = Sim::new(0x5eed_9e66);
    // Nothing of the simulated network listens at the second's address.
    for dials in [&[][..], &["tcp/10.0.0.77:7447"]] {
        let config = || client_config().dial(dials.iter().copied());
        let before = PAGES.counts();
        let apart = IpEngine::open_stated_under(
            sim.ip_links(SESSION_HOST),
            sim.clock(),
            sim.entropy(),
            config(),
            wz_session_core::policy::SessionPolicy::defaults(),
        );
        let ahead = opened_ahead(&sim, config, &sim.config(), AnyMemory::of(&PAGES));
        let (Err(apart), Err(ahead)) = (apart, ahead) else {
            panic!("both opens are refused");
        };
        assert_eq!(alloc::format!("{apart:?}"), alloc::format!("{ahead:?}"));
        let after = PAGES.counts();
        assert!(after.0 > before.0, "CONTROL: a block was taken ahead");
        assert_eq!(after.0, after.1, "each given back");
    }
}

/// A set of the one region a client of `config`'s own shape and limits lays out.
fn region_of(config: &crate::tests::Stated) -> &'static OpenRegions {
    let set = IpEngine::open_regions(config.limits, [Ok(config.shape())], HeldPlaces::NONE);
    assert_eq!(set.refused(), None, "the client's limits lay a region out");
    Box::leak(Box::new(set))
}

/// The plan of `config`'s own rows.
fn plan_of(config: &crate::tests::Stated) -> ArenaPlan {
    config
        .plan(&config.limits)
        .expect("the client's limits lay an arena out")
}

/// The state of a config lies in the session's image, placed over its rows
/// there, and is given back once, with the arena after it, when the state, the engine's place and
/// the arena are all let go: the region dropped in place first. Turned red by an open that reserves
/// the state apart from its arena, or by a region's drop that gives the block back while the arena
/// holds it.
#[test]
fn a_state_opens_in_its_image_with_its_arena_given_back_once() {
    static OPENED: Counted = Counted::new();
    let config = client_config();
    let bytes = plan_of(&config)
        .reserved_bytes()
        .expect("within the address space");
    let (Taken { state, engine }, rows, tail) =
        crate::image::take_with_arena::<Region, crate::image::NoChildren>(
            crate::engine::app_row_bytes::<wz_capi_port::PortCallbacks>(),
            bytes,
            #[cfg(wz_rows_late)]
            None,
            None,
            AnyMemory::of(&OPENED),
        )
        .expect("the host has it");
    let arena = SessionArena::over(tail);
    // The keys' blocks, apart from the block: what this test counts is the image's reservations.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Granule([u8; 16]);
    let mut blocks = vec![Granule([0; 16]); config.limits.key_arena_bytes().div_ceil(16)];
    // SAFETY: the state is a zeroed `StateRegion` this test alone reaches, its half's rows the
    // image's, after its arena; no key or table of the region outlives the block, which the arena
    // holds until it is dropped below, nor the blocks, which outlive it.
    let _keys = unsafe {
        Region::place(
            state.as_ptr(),
            &config.limits,
            rows,
            core::ptr::NonNull::from(blocks.as_mut_slice()).cast::<u8>(),
        )
    };
    assert_eq!(
        OPENED.counts(),
        (1, 0),
        "one block, the image's and the arena's"
    );
    drop((state, engine));
    assert_eq!(
        OPENED.counts(),
        (1, 0),
        "the region gives nothing back while the arena holds the block"
    );
    drop(arena);
    assert_eq!(
        OPENED.counts(),
        (1, 1),
        "the arena gives the block back once"
    );
}

/// A memory with none to give refuses the open with the bytes of the whole block, the region's and
/// the arena's. Turned red by a refusal that names the arena's bytes alone.
#[test]
fn a_state_its_memory_refuses_is_refused_by_the_bytes_of_its_whole_block() {
    let plan = plan_of(&client_config());
    let bytes = plan.reserved_bytes().expect("within the address space");
    let head =
        Arena::span(core::mem::size_of::<ImageHead<Region, ()>>()).expect("an image in the space");
    let rows = crate::engine::app_row_bytes::<wz_capi_port::PortCallbacks>();
    assert_eq!(
        crate::image::take_with_arena::<Region, crate::image::NoChildren>(
            rows,
            bytes,
            #[cfg(wz_rows_late)]
            None,
            None,
            AnyMemory::of(&NoMemory)
        )
        .err(),
        Some(ArenaRefused::NoMemory {
            bytes: head + Arena::span(rows).expect("rows in the space") + bytes,
        })
    );
}

/// An open of a session whose shape the build fixes reserves one block, and its size is the span of
/// its image (the region and the engine's place), what the open's plan lays out, the
/// application's rows past the arena (`AfterArena`) and the keys' blocks past those: none asks
/// anything apart, and the arena holds nothing the image does. Turned red by an open that reserves
/// the region, the engine, the rows or a table apart from the block, by a plan that counts the rows
/// again, or a block sized by anything but the four.
#[test]
fn an_open_reserves_one_block_of_its_region_and_its_plan() {
    use super::CatchAll;
    use wz_session_core::bounded::ARENA_ALIGN;

    static BLOCK: Counted = Counted::new();
    let sim = Sim::new(0x5eed_9e61);
    let _router = sim.stand_in(CatchAll::None);
    let engine = opened_in(&sim, AnyMemory::of(&BLOCK));
    assert_eq!(
        BLOCK.counts(),
        (1, 0),
        "one block for the image and its arena"
    );
    let head = Arena::span(IpEngine::IMAGE_BYTES).expect("an image in the space");
    let rows = crate::engine::AfterArena::<wz_capi_port::PortCallbacks>::BYTES;
    assert!(rows > 0, "CONTROL: the half lays rows out");
    let keys = Arena::span(wz_session_core::caps::KEY_ARENA_BYTES).expect("keys in the space");
    assert_eq!(
        BLOCK.last.load(Ordering::SeqCst),
        head + rows + keys + engine.arena_bytes().max(ARENA_ALIGN),
        "the block is the image's span, its half's rows, its keys and the plan's arena"
    );
}

/// The application's rows and the session's keys lie at the end of the block, past every row of the
/// arena, and the open writes none of either, nor a place between tables that no row takes, so what it
/// writes lies together ahead of them; a declaration writes its rows and its key there, and in a build
/// whose tables lie beside one another its first writes one page, where the two meet. Turned red by an
/// open that lends the application's half its rows anywhere else, that writes among them, or that
/// zeroes them, and by a first declaration that writes a page of its table's own.
#[test]
fn the_applications_rows_lie_last_and_the_open_writes_none_of_them() {
    use super::CatchAll;

    const MARK: u8 = 0x5a;

    /// The allocator, its blocks written over with [`MARK`] and not said zero.
    struct Marked(Counted);

    impl ArenaMemory for Marked {
        fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
            let base = self.0.reserve(layout)?;
            // SAFETY: the allocator gave `layout.size()` bytes at `base` to this call alone.
            unsafe { base.as_ptr().write_bytes(MARK, layout.size()) };
            Some(base)
        }

        unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
            // SAFETY: the caller's contract, handed on.
            unsafe { self.0.release(base, layout) }
        }
    }

    static BLOCK: Marked = Marked(Counted::new());
    let sim = Sim::new(0x5eed_9e63);
    let _router = sim.stand_in(CatchAll::None);
    let engine = opened_in(&sim, AnyMemory::of(&BLOCK));
    let keys = Arena::span(wz_session_core::caps::KEY_ARENA_BYTES).expect("keys in the space");
    let bytes = crate::engine::AfterArena::<wz_capi_port::PortCallbacks>::BYTES + keys;
    let ahead = BLOCK.0.last.load(Ordering::SeqCst) - bytes;
    let start = BLOCK.0.at.load(Ordering::SeqCst).wrapping_add(ahead);
    // The pages of the block's end a byte of which was written, by their place among the host's.
    let written = || {
        let rows = BLOCK.0.at.load(Ordering::SeqCst).wrapping_add(ahead);
        // SAFETY: the rows lie in the block the engine holds, written whole as it was reserved,
        // and this test's thread, the one that steps the engine, writes none of it meanwhile.
        let rows = unsafe { core::slice::from_raw_parts(rows, bytes) };
        let mut pages = Vec::new();
        for (at, _) in rows.iter().enumerate().filter(|(_, byte)| **byte != MARK) {
            let page = (start as usize + at) / 4096;
            if pages.last() != Some(&page) {
                pages.push(page);
            }
        }
        pages
    };
    assert_eq!(written(), [] as [usize; 0], "the open wrote past its arena");
    let dropped = Arc::new(AtomicUsize::new(0));
    let declare = |key: &str| {
        super::entity_tables::declare_subscriber(&engine, key, &dropped)
            .expect("a free row for the subscriber");
    };
    declare("demo/a");
    let first = written();
    assert!(!first.is_empty(), "the declaration's row lies there");
    if crate::arena::TABLES_BESIDE {
        assert_eq!(first.len(), 1, "its row and its key on one page");
    }
    for n in 1..wz_session_core::caps::MAX_SUBSCRIPTIONS {
        declare(&alloc::format!("demo/{n}"));
    }
    assert!(first.iter().all(|page| written().contains(page)));
    if crate::arena::TABLES_BESIDE {
        let low = written()[0] * 4096;
        assert!(
            low > start as usize + 4096,
            "CONTROL: the rows reach down to {low:#x} and leave the pages under them"
        );
    }
}

/// An open over memory said zero leaves every row it says it does not write ([`ArenaRun::Kept`])
/// zero, and writes some byte of the rows ahead of them and of its first link's: the side a part answers
/// (`ArenaPart::run`) is the side it lies on, each row read where the plan moved it to
/// (`ArenaPlan::place_on_pages`). A byte written zero again is not seen. Turned red by a
/// part that answers another side than its first writer's, as a table whose making writes a record
/// of its own among its rows, or by a run of rows that lies elsewhere than its room leaves it.
#[test]
fn an_open_writes_no_row_that_says_its_first_user_does() {
    use super::sim::SimIpLinks;
    use super::CatchAll;
    use crate::arena::{ArenaPart, ArenaRow, ArenaRun};

    /// The allocator, its blocks zero and said so.
    struct Zeroed(Counted);

    impl ArenaMemory for Zeroed {
        fn reserve(&self, layout: core::alloc::Layout) -> Option<core::ptr::NonNull<u8>> {
            let base = self.0.reserve(layout)?;
            // SAFETY: the allocator gave `layout.size()` bytes at `base` to this call alone.
            unsafe { base.as_ptr().write_bytes(0, layout.size()) };
            Some(base)
        }

        fn reserves_zeroed(&self) -> bool {
            true
        }

        unsafe fn release(&self, base: core::ptr::NonNull<u8>, layout: core::alloc::Layout) {
            // SAFETY: the caller's contract, handed on.
            unsafe { self.0.release(base, layout) }
        }
    }

    static BLOCK: Zeroed = Zeroed(Counted::new());
    let sim = Sim::new(0x5eed_9e64);
    let _router = sim.stand_in(CatchAll::None);
    let plan = super::arena::plan_over::<SimIpLinks, super::sim::SetClock>(&sim.config())
        .expect("the client's limits lay an arena out");
    let _engine = opened_in(&sim, AnyMemory::of(&BLOCK));
    let head = Arena::span(IpEngine::IMAGE_BYTES).expect("an image in the space");
    let mut at = BLOCK.0.at.load(Ordering::SeqCst).wrapping_add(head);
    let span = |row: ArenaRow| row.span().expect("a row of the arena");
    // The bytes of the body the plan laid out ahead of the row of `part`, before it moved a run.
    #[cfg(any(wz_links_lent, wz_rows_apart))]
    let laid = |part: ArenaPart| -> usize {
        let body = plan.rows().filter(|row| row.name.in_body());
        body.take_while(|row| row.name != part).map(span).sum()
    };
    // How far the run past the room `part` moved back into it.
    let moved = |part: ArenaPart| match part {
        #[cfg(wz_links_lent)]
        ArenaPart::LinkBufferRoom => {
            laid(ArenaPart::LinkReceiveBuffers) - plan.transport().link_rows().rx_at.offset()
        }
        #[cfg(wz_rows_apart)]
        ArenaPart::EngineRowRoom => {
            laid(ArenaPart::EngineRows) - plan.places().engine_rows_at().offset()
        }
        _ => 0,
    };
    let mut wrote = [0_usize; 2];
    let mut of_link = 0;
    let mut strays = Vec::new();
    let mut back = 0;
    for row in plan.rows() {
        let run = moved(row.name);
        back += run;
        let bytes = span(row) - run;
        // SAFETY: the row lies in the block the engine holds, written whole as it was reserved, and
        // this test's thread, the one that steps the engine, writes none of it meanwhile.
        let written = unsafe { core::slice::from_raw_parts(at, bytes) }
            .iter()
            .filter(|byte| **byte != 0)
            .count();
        let kept = row.name.run() == ArenaRun::Kept;
        wrote[usize::from(kept)] += written;
        if kept && written != 0 {
            strays.push((row.name, written));
        }
        let (part, side) = (row.name, row.name.run());
        std::println!("{part:?} {side:?} {bytes} {written}");
        at = at.wrapping_add(bytes);
        match part {
            ArenaPart::LinkReceiveBuffers | ArenaPart::LinkReceiveHeads => of_link += written,
            // The links' run ends here, and what it moved back by is left past it.
            ArenaPart::LinkTransmitSlots => {
                of_link += written;
                at = at.wrapping_add(core::mem::take(&mut back));
            }
            _ => {}
        }
    }
    if cfg!(wz_links_lent) {
        assert!(
            of_link > 0,
            "CONTROL: its first link's rows are where it reads"
        );
    }
    assert!(wrote[0] > 0, "CONTROL: the open writes the rows ahead");
    assert_eq!(strays, [], "rows the open wrote");
}

/// The rows a session reports of its memory are the parts of the block its open took: they add up to
/// the bytes the memory was asked for, and what no table, key or plan row states of them, the row of
/// the state, is the image's head (the keys' state lies in it, their blocks at the block's end)
/// and what aligning the parts leaves; the places no table's row takes are a row of their own; the links
/// of the tables of cells are a row of their own. Turned red by a block reported at anything but its
/// layout, by a table counted at another stride or another count than the open laid out, which
/// moves the state's row by the difference, by a plan row the report leaves out, by the tables'
/// links counted in the state's row, or by the application's rows reported ahead of the arena's or past the
/// keys.
#[cfg(feature = "memory-rows")]
#[test]
fn the_memory_rows_are_the_parts_of_the_block_the_open_took() {
    use super::CatchAll;
    use wz_session_core::bounded::ARENA_ALIGN;
    use wz_session_core::caps;
    use wz_session_core::session_memory::{MemoryRow, MemoryTotal};

    static BLOCK: Counted = Counted::new();
    let sim = Sim::new(0x5eed_9e62);
    let _router = sim.stand_in(CatchAll::None);
    let engine = opened_in(&sim, AnyMemory::of(&BLOCK));
    let mut total = MemoryTotal::NONE;
    let mut rows: Vec<MemoryRow> = Vec::new();
    engine.memory_rows(&mut |row| {
        total.add(&row);
        rows.push(row);
    });
    let bytes_of = |part: &core::ffi::CStr| {
        rows.iter()
            .find(|row| row.part == part)
            .and_then(MemoryRow::total)
            .unwrap_or_else(|| panic!("the report has a row of {part:?}"))
    };
    assert_eq!(BLOCK.counts(), (1, 0), "CONTROL: one block was taken");
    assert_eq!(total.bytes, Some(BLOCK.last.load(Ordering::SeqCst)));
    let keys = bytes_of(c"session keys");
    assert_eq!(keys, caps::KEY_ARENA_BYTES);
    let place = |part: &core::ffi::CStr| rows.iter().position(|row| row.part == part);
    // The links of the tables of cells are a row of their own, the transmit slots' among them
    // where the arena lends the links their buffers.
    #[cfg(wz_links_lent)]
    {
        let transmit = rows
            .iter()
            .find(|row| row.part == c"link transmit slots")
            .map_or(0, |row| row.count);
        assert!(
            transmit > 0,
            "CONTROL: the session's links have transmit slots"
        );
        let links = bytes_of(c"table links");
        assert!(
            links >= wz_session_core::byte_cells::LentByteCells::links_bytes(transmit),
            "{links} bytes of links, the transmit slots' {transmit} among them"
        );
    }
    assert_eq!(
        place(c"session keys"),
        rows.iter()
            .rposition(|row| row.part != c"program link queues"),
        "the keys are the block's last: {rows:?}"
    );
    assert!(
        place(c"session rows") < place(c"declared key expressions"),
        "and the application's rows lie past the arena: {rows:?}"
    );
    assert_eq!(
        place(c"places between tables").is_some(),
        crate::arena::TABLES_BESIDE
    );
    let head = bytes_of(c"session state");
    // A part is aligned where it starts, and a table over several columns at each of them.
    let aligned = ARENA_ALIGN * rows.len() * 8;
    assert!(
        (IpEngine::IMAGE_BYTES..IpEngine::IMAGE_BYTES + aligned).contains(&head),
        "{head} bytes of state beside an image of {}: {rows:?}",
        IpEngine::IMAGE_BYTES
    );
    // CONTROL: the slack told apart from a table counted wrongly is less than one of them.
    let tables = crate::engine::app_row_bytes::<wz_capi_port::PortCallbacks>();
    assert!(
        tables > aligned,
        "{tables} bytes of tables, {aligned} of slack"
    );
}

/// A session keeps none of the rows its open reserved by, so its report lays them out again: one
/// opened by the walk of its config reports what the region of the same config does, and one under a
/// limit of its own the rows a plan under that limit lays out, which are not the build's. Turned red
/// by a report laid out under the build's limits instead of the session's, or from another shape than
/// the open's.
#[cfg(feature = "memory-rows")]
#[test]
fn a_walked_sessions_report_is_of_the_rows_its_open_laid_out() {
    use super::CatchAll;
    use crate::arena::RegionSet;
    use wz_session_core::session_memory::MemoryRow;

    // Each session is of a world of its own, whose stand-in answers one.
    let reported = |open: &dyn Fn(&Sim) -> EngineHold<IpEngine>| {
        let sim = Sim::new(0x5eed_9e63);
        let _router = sim.stand_in(CatchAll::None);
        let mut rows: Vec<MemoryRow> = Vec::new();
        open(&sim).memory_rows(&mut |row| rows.push(row));
        rows
    };
    let walked = |sim: &Sim, config| {
        IpEngine::open_made_in(
            sim.ip_links(SESSION_HOST),
            sim.clock(),
            sim.entropy(),
            config,
            wz_session_core::policy::SessionPolicy::defaults(),
            crate::OpenKeyIds::none(),
            OpenStorage {
                memory: AnyMemory::of(&AllocatorMemory),
                plan: PlanFrom::config(),
            },
        )
        .expect("the session opens by its config")
    };
    let build = reported(&|sim| walked(sim, sim.config()));
    assert_eq!(
        build,
        reported(&|sim| opened_in(sim, AnyMemory::of(&AllocatorMemory)))
    );

    // The first moves a row where the arena lends the links their buffers, the second the aliases'
    // row in every build. Where the pools' slots lie beside one another the longest pool sizes them
    // all (`PeerPoolRows::beside_slots`), so lowering a pool beside the aliases' may move no row.
    let limits = super::entity_tables::lowered(|limits| {
        limits.select_rx_pool_buffers(1)?;
        limits.select_max_peer_keyexpr_aliases(wz_session_core::limit_binding::Quota::at_most(2))
    });
    let own = reported(&|sim| walked(sim, sim.config().under(limits)));
    assert_ne!(own, build, "CONTROL: the limit moves a row");
    let plan = region_of(&Sim::new(0x5eed_9e63).config().under(limits))
        .region_at(0)
        .expect("a region of the shape")
        .plan();
    // The queues that lie apart from the block are the report's last row and not the arena's.
    let in_arena = |part: &str| part != "program link queues";
    let laid: Vec<_> = plan
        .rows()
        .filter(|row| in_arena(row.part()))
        .map(|row| (row.part(), row.count, row.entry_bytes))
        .collect();
    let told: Vec<_> = own
        .iter()
        .map(|row| {
            let part = row.part.to_str().expect("a part's name");
            (part, row.count, row.entry_bytes)
        })
        .filter(|(part, ..)| in_arena(part))
        // The state's row is the report's own.
        .skip(1)
        .take(laid.len())
        .collect();
    assert_eq!(told, laid);
}

/// What the state owns and its tasks reach by handles that count nothing (the planes of its gets,
/// its queryables and its faces' watchers, the places it lends its Router and its registry in for a
/// step) lies in its region (`crate::engine::StatePlaces`), so the arena an open lays out holds no
/// place of them. Turned red by a plan that still reserves one, which the open would leave unused.
#[test]
fn the_states_own_values_lie_in_its_region_and_not_in_its_arena() {
    let plan = client_config()
        .plan(&wz_session_core::limits::SessionLimits::defaults())
        .expect("the client's limits lay an arena out");
    for part in [
        "registry lend",
        "router lend",
        "query plane",
        "get plane",
        "face plane",
    ] {
        assert!(plan.rows().all(|row| row.part() != part), "{part}");
    }
}
