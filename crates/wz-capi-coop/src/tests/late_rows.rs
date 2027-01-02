// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose open commits its tables' rows up to a guaranteed count and the rest as they are
//! first used (`commit-rows`): over a memory no byte of which can be read or written before its
//! door committed it, so a page the open or a table reaches and did not ask for ends the test, and
//! which refuses the commit a test names.

use core::alloc::Layout;
use core::ptr::NonNull;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::Refusal;
use wz_heap::late_commit::{CommitDoor, PAGE};
use wz_session_core::caps;
use wz_session_core::limit_binding::Quota;
use wz_session_core::limits::SessionLimits;
use wz_session_core::session_memory::MemoryTotal;

use super::entity_tables::{declare_subscriber, lowered};
use super::sim::{opened_on, IpEngine, Sim, SESSION_HOST};
use super::CatchAll;
use crate::arena::{
    AnyMemory, ArenaMemory, ArenaRefused, HeldPlaces, OpenStorage, PlanFrom, RegionSet, ROWS_BESIDE,
};
use crate::{CoopConfig, EngineHold, OpenError};

/// What the memory of this test's thread was asked, and the commit it refuses.
#[derive(Default)]
struct Asked {
    /// The blocks reserved whole, those reserved by their addresses, and those given back.
    whole: usize,
    late: usize,
    released: usize,
    /// The bytes of each commit, in the order they were asked.
    commits: Vec<usize>,
    /// The pages of the blocks that stand which a commit reached, and the bytes of those it was the
    /// first to since the last reading.
    pages: BTreeSet<usize>,
    fresh: usize,
    /// The commits asked for from no page; one may end inside the last of its block.
    off_page: usize,
    /// The commits answered before every later one is refused; `None`, none is refused.
    answers: Option<usize>,
    /// The commits it refused.
    refused: usize,
}

std::thread_local! {
    static ASKED: RefCell<Asked> = RefCell::default();
}

/// Answer `answers` more commits and refuse those after, or refuse none.
fn answer(answers: Option<usize>) {
    ASKED.with_borrow_mut(|asked| asked.answers = answers);
}

/// The bytes of the commits asked and answered since the last reading, in order.
fn committed() -> Vec<usize> {
    ASKED.with_borrow_mut(|asked| core::mem::take(&mut asked.commits))
}

/// The bytes of the pages committed since the last reading, a page asked for again counted once. Read
/// by the test of what a member keeps of its group alone, and compiled where that is.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "push",
    any(
        feature = "threads",
        all(feature = "liveliness", feature = "multicast-beside-unicast")
    )
))]
fn freshly_committed() -> usize {
    ASKED.with_borrow_mut(|asked| core::mem::take(&mut asked.fresh))
}

/// The host's pages, unreadable until they are committed.
struct Guarded;

impl Guarded {
    /// `bytes` of fresh pages under `protection`.
    fn mapped(bytes: usize, protection: libc::c_int) -> Option<NonNull<u8>> {
        // SAFETY: a fresh private mapping of no file, at an address the system chooses.
        let at = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                bytes,
                protection,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return None;
        }
        NonNull::new(at.cast())
    }

    /// The door: the pages made readable and writable, unless the test refuses this commit. Every page a
    /// byte asked for lies on, as Windows commits them, which refuses no address off a page: what such an
    /// ask makes of the block's count is then told by the count, and the ask as the block is given back.
    unsafe fn commit(at: NonNull<u8>, bytes: usize) -> bool {
        let answered = ASKED.with_borrow_mut(|asked| match asked.answers.as_mut() {
            Some(0) => {
                asked.refused += 1;
                false
            }
            Some(left) => {
                *left -= 1;
                true
            }
            None => true,
        });
        if !answered {
            return false;
        }
        let (from, to) = (at.addr().get(), at.addr().get() + bytes);
        let (first, last) = (from / PAGE * PAGE, to.next_multiple_of(PAGE));
        // SAFETY: the caller's: the bytes lie in a mapping of this memory's, which is whole pages.
        let made = unsafe {
            libc::mprotect(
                at.as_ptr().wrapping_sub(from - first).cast(),
                last - first,
                libc::PROT_READ | libc::PROT_WRITE,
            )
        };
        assert_eq!(made, 0, "the host makes {bytes} bytes usable");
        ASKED.with_borrow_mut(|asked| {
            asked.commits.push(bytes);
            asked.off_page += usize::from(first != from);
            for page in (first..last).step_by(PAGE) {
                asked.fresh += usize::from(asked.pages.insert(page)) * PAGE;
            }
        });
        true
    }
}

impl ArenaMemory for Guarded {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        ASKED.with_borrow_mut(|asked| asked.whole += 1);
        Self::mapped(layout.size(), libc::PROT_READ | libc::PROT_WRITE)
    }

    fn reserve_late(&self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
        ASKED.with_borrow_mut(|asked| asked.late += 1);
        let block = Self::mapped(layout.size(), libc::PROT_NONE)?;
        Some((block, Some(Self::commit)))
    }

    fn reserves_zeroed(&self) -> bool {
        true
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        let (from, to) = (base.addr().get(), base.addr().get() + layout.size());
        let off_page = ASKED.with_borrow_mut(|asked| {
            asked.released += 1;
            asked.pages.retain(|page| !(from..to).contains(page));
            asked.off_page
        });
        // SAFETY: the caller's: a mapping of this memory's of the layout's bytes, given back once.
        let gone = unsafe { libc::munmap(base.as_ptr().cast(), layout.size()) };
        assert_eq!(gone, 0, "the block is this memory's");
        // A test that failed gives its blocks back as it unwinds, and says why itself.
        assert!(
            off_page == 0 || std::thread::panicking(),
            "{off_page} commits asked for off a page"
        );
    }
}

static GUARDED: Guarded = Guarded;

/// The config of a session of `sim` under `limits`, of as many faces as they admit.
fn config_under(sim: &Sim, limits: SessionLimits) -> super::Stated {
    sim.config().under(limits).with(|config| CoopConfig {
        max_faces: limits
            .max_faces()
            .most()
            .map_or(config.max_faces, |most| config.max_faces.min(most)),
        ..config
    })
}

/// A session of `sim` opened under `limits` in a block of [`GUARDED`]'s.
fn open(sim: &Sim, limits: SessionLimits) -> Result<EngineHold<IpEngine>, OpenError> {
    let policy = wz_session_core::policy::SessionPolicy::defaults();
    open_as(sim, limits, policy, || config_under(sim, limits))
}

/// [`open`] of a session `config` states, under `policy`.
fn open_as(
    sim: &Sim,
    limits: SessionLimits,
    policy: wz_session_core::policy::SessionPolicy,
    config: impl Fn() -> super::Stated,
) -> Result<EngineHold<IpEngine>, OpenError> {
    let regions = IpEngine::open_regions(limits, [Ok(config().shape())], HeldPlaces::NONE);
    assert_eq!(
        regions.refused(),
        None,
        "the client's limits lay a region out"
    );
    let engine = IpEngine::open_made_in(
        sim.ip_links(SESSION_HOST),
        sim.clock(),
        sim.entropy(),
        config(),
        policy,
        crate::OpenKeyIds::none(),
        OpenStorage {
            memory: AnyMemory::of(&GUARDED),
            plan: PlanFrom::Regions {
                regions: Box::leak(Box::new(regions)),
                at: 0,
            },
        },
    )?;
    opened_on(&engine, SESSION_HOST);
    Ok(engine)
}

/// The build's limits, each table's first row guaranteed and no more.
fn one_guaranteed() -> SessionLimits {
    lowered(|l| l.select_open_committed_rows(Quota::at_most(1)))
}

/// The subscribers a session under `limits` holds: their limit, under the build's rows.
fn admitted(limits: &SessionLimits) -> usize {
    limits
        .max_subscriptions()
        .most()
        .map_or(caps::MAX_SUBSCRIPTIONS, |most| {
            most.min(caps::MAX_SUBSCRIPTIONS)
        })
}

/// The bytes `engine` states it reserved.
fn reserved(engine: &IpEngine) -> usize {
    let mut total = MemoryTotal::NONE;
    engine.memory_rows(&mut |row| total.add(&row));
    total.bytes.expect("the session's rows are bounded")
}

/// The bytes of the rows a session under `limits` shares among its peers past those kept for each,
/// which its open leaves waiting: none where its faces keep their rows themselves, or where its
/// block is not the host's pages and the pools lie one after another, committed whole.
fn shared(sim: &Sim, limits: SessionLimits) -> usize {
    if !ROWS_BESIDE {
        return 0;
    }
    let config = config_under(sim, limits);
    let regions = IpEngine::open_regions(limits, [Ok(config.shape())], HeldPlaces::NONE);
    let region = regions.region_at(0).expect("the limits lay a region out");
    let pools = region.plan().peers().pools;
    [pools.beside_slots(), pools.apart_slots()]
        .into_iter()
        .map(|(stride, room, kept)| stride * (room - kept))
        .sum()
}

/// The bytes of the receive buffers a session under `limits` shares among its links past the two its open
/// commits: none where its links hold theirs themselves, or its rows lie among them.
#[cfg(not(wz_links_lent))]
fn received(_: &Sim, _: SessionLimits) -> usize {
    0
}

/// As above, where the arena lends the links their buffers.
#[cfg(wz_links_lent)]
fn received(sim: &Sim, limits: SessionLimits) -> usize {
    if !(ROWS_BESIDE && crate::arena::LINKS_SHARE_POOLS) {
        return 0;
    }
    let config = config_under(sim, limits);
    let regions = IpEngine::open_regions(limits, [Ok(config.shape())], HeldPlaces::NONE);
    let region = regions.region_at(0).expect("the limits lay a region out");
    let rows = region.plan().transport().link_rows();
    let stride =
        wz_session_core::byte_cells::CountedByteCells::<core::cell::Cell<bool>>::stride_for(
            rows.rx_len,
        )
        .expect("the buffers are laid out");
    stride * rows.rx_buffers.saturating_sub(2)
}

/// The bytes of the stores of unsent replies of the links a session under `limits` may hold, which its
/// open leaves waiting: none where its links share one, which lies in the engine.
#[cfg(not(wz_replies_by_link))]
fn unsent(_: &Sim, _: SessionLimits) -> usize {
    0
}

/// As above, where each link has its own: none where they take no page between them.
#[cfg(wz_replies_by_link)]
fn unsent(sim: &Sim, limits: SessionLimits) -> usize {
    let config = config_under(sim, limits);
    let regions = IpEngine::open_regions(limits, [Ok(config.shape())], HeldPlaces::NONE);
    let region = regions.region_at(0).expect("the limits lay a region out");
    let bytes = region.plan().reply_stores() * crate::engine::REPLY_STORE_BYTES;
    if bytes < 2 * PAGE {
        0
    } else {
        bytes
    }
}

/// The build guarantees every row of the application's tables, so its open leaves nothing waiting
/// but the keys past those an arena walks, the rows the peers share, the receive buffers past two its
/// links share and the stores of its links' unsent replies, and commits no more than the rest; and one
/// that lacks all but the stores leaves them alone waiting, and where they take no page asks its
/// memory for one block whole and for no commit. Turned red by rows left waiting under that default,
/// by an open that commits the keys', the shared rows' or the stores' addresses, or by one that asks a
/// door with nothing to leave.
#[test]
fn the_builds_default_leaves_no_row_waiting() {
    use wz_session_core::key_arena::KeySpace;
    let sim = Sim::new(0x5eed_c0e1);
    let _router = sim.stand_in(CatchAll::None);
    let keys = SessionLimits::defaults().key_arena_bytes();
    let near = KeySpace::near_bytes(keys);
    let engine = open(&sim, SessionLimits::defaults()).expect("the session opens");
    // The pages each part shares with what lies beside it are committed.
    let waiting = engine.waiting_bytes();
    let limits = SessionLimits::defaults();
    let late = keys - near + shared(&sim, limits) + received(&sim, limits) + unsent(&sim, limits);
    assert!(
        waiting <= late && waiting + 8 * PAGE > late,
        "{waiting} waiting of {late}"
    );
    // A page two commits share is asked for by both.
    let opened: usize = committed().iter().sum();
    let whole = reserved(&engine);
    assert!(
        opened + late <= whole + 16 * PAGE,
        "{opened} bytes committed of {whole}, {late} of them left"
    );
    ASKED.with_borrow(|asked| assert_eq!((asked.whole, asked.late), (0, 1)));
    drop(engine);

    ASKED.set(Asked::default());
    let sim = Sim::new(0x5eed_c0e5);
    let _router = sim.stand_in(CatchAll::None);
    let limits = lowered(|l| {
        l.select_key_arena_bytes(near)?;
        l.select_max_faces(Quota::at_most(1))?;
        l.select_max_peer_keyexpr_aliases(Quota::at_most(1))?;
        l.select_max_remote_decls(Quota::at_most(1))?;
        l.select_max_inbound_sub_interests(Quota::at_most(1))?;
        l.select_rx_pool_buffers(2)
    });
    assert_eq!(shared(&sim, limits), 0, "CONTROL: every row is kept");
    let stores = unsent(&sim, limits);
    let engine = open(&sim, limits).expect("the session opens");
    let waiting = engine.waiting_bytes();
    assert!(
        waiting <= stores && waiting + 2 * PAGE > stores,
        "{waiting} waiting of {stores}"
    );
    ASKED.with_borrow(|asked| {
        let commits = !asked.commits.is_empty();
        let late = usize::from(stores > 0);
        assert_eq!(
            (asked.whole, asked.late, commits),
            (1 - late, late, late > 0)
        );
    });
}

/// An open whose config guarantees one row of each table leaves the rest of them waiting, and what
/// it reports committed is what its memory was asked for. Every declaration the limit admits is
/// then made, the rows committed by it in chunks, each counted off the bytes that wait; a session at
/// rest and an undeclaration with the declaration that takes its row again commit nothing. Turned red by rows
/// committed at the open past the guarantee, a row used before its pages are committed (the test
/// ends), or a claim of a row that was made before which asks the memory again.
#[test]
fn the_rows_past_the_guarantee_are_committed_as_a_table_first_reaches_them() {
    let sim = Sim::new(0x5eed_c0e2);
    let _router = sim.stand_in(CatchAll::None);
    let limits = one_guaranteed();
    let engine = open(&sim, limits).expect("the session opens");
    let opened: usize = committed().iter().sum();
    let waiting = engine.waiting_bytes();
    assert!(waiting > 0, "CONTROL: a table has rows past its first page");
    let whole = reserved(&engine);
    // The last page is committed whole, and the block may end inside it; a page two commits share
    // is asked for by both.
    assert!(
        opened + waiting >= whole,
        "{opened} bytes committed and {waiting} waiting of {whole}"
    );

    let dropped = Arc::new(AtomicUsize::new(0));
    let most = admitted(&limits);
    let mut rows = Vec::new();
    for at in 0..most {
        rows.push(
            declare_subscriber(&engine, &format!("demo/l/{at}"), &dropped)
                .unwrap_or_else(|refused| panic!("subscriber {at} of {most}: {refused:?}")),
        );
    }
    let grown = committed();
    assert!(
        !grown.is_empty() && grown.len() < most,
        "the rows come in chunks: {grown:?}"
    );
    assert_eq!(
        engine.waiting_bytes(),
        waiting - grown.iter().sum::<usize>()
    );
    assert_eq!(reserved(&engine), whole, "what is reserved does not change");

    engine.undeclare_entity(rows.pop().expect("a row"));
    sim.rest(&engine);
    declare_subscriber(&engine, "demo/l/again", &dropped).expect("the row given back");
    sim.rest(&engine);
    assert_eq!(
        committed(),
        [] as [usize; 0],
        "a row made once is committed once"
    );
    drop(engine);
    ASKED.with_borrow(|asked| assert_eq!((asked.late, asked.released), (1, 1)));
}

/// The keys a peer names by id past the rows kept for it take rows whose pages are committed as it
/// first reaches them, in chunks, each counted off the bytes that wait. Where the memory has no page
/// for the next, that key alone is dropped, and one declared once the memory answers is kept.
/// Turned red by a shared row used before its pages are committed (the test ends), by pages asked
/// for a row at a time, or by a row counted as made whose page was refused.
#[cfg(feature = "push")]
#[test]
fn the_rows_the_peers_share_are_committed_as_a_peer_first_reaches_them() {
    use super::Command;
    // Past every shared row's first chunk.
    const KEYS: usize = 3000;
    let sim = Sim::new(0x5eed_c0e6);
    let router = sim.stand_in(CatchAll::None);
    // A session of many faces commits the rows kept for each of them at its open, more than the
    // peer declares here.
    let limits = lowered(|l| l.select_max_faces(Quota::at_most(2)));
    if shared(&sim, limits) < KEYS * 128 {
        // A build whose peers share no such rows.
        return;
    }
    let engine = open(&sim, limits).expect("the session opens");
    let _ = committed();
    let waiting = engine.waiting_bytes();
    let declare = |ids: core::ops::Range<usize>| {
        for id in ids {
            let id = id.try_into().expect("an id of the wire");
            router.send(Command::DeclareKeyexpr(id, "demo/one"));
        }
        sim.rest(&engine);
    };
    let held = || {
        let pools = engine.peer_pools_held().expect("the peers' pools");
        pools.aliases.used
    };
    declare(1..KEYS + 1);
    assert_eq!(held(), KEYS);
    let grown = committed();
    assert!(
        !grown.is_empty() && grown.len() * 100 < KEYS,
        "the rows come in chunks: {grown:?}"
    );
    assert_eq!(
        engine.waiting_bytes(),
        waiting - grown.iter().sum::<usize>()
    );

    answer(Some(0));
    declare(KEYS + 1..2 * KEYS + 1);
    let kept = held();
    assert!((KEYS..2 * KEYS).contains(&kept), "{kept} rows");
    assert_eq!(committed(), [] as [usize; 0]);

    answer(None);
    declare(2 * KEYS + 1..2 * KEYS + 2);
    assert_eq!(held(), kept + 1);
}

/// A receive buffer the links share past the first two has its pages committed as a link first holds it:
/// each link that took part of a batch holds one. Where the memory has no page for the third, that link's
/// input waits in its stream and the two that hold the open's go on, and it is read once one of theirs is
/// free; once the memory answers, each of the others takes one, in as many chunks as they reach. Run with
/// the longest batch the build holds, whose buffers the fewest share a chunk of pages, and with links
/// past a first chunk where the build's faces reach that many. Turned red by a buffer lent before its
/// pages are committed (the test ends), by an open that commits them all, or by a link the refusal ends.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    wz_links_lent
))]
#[test]
fn a_links_receive_buffer_is_committed_as_a_link_first_holds_it() {
    use super::listen::{answer_init_ack, closed_by_peer, init_acked, raw_dial};
    use wz_heap::late_commit::CHUNK;
    use wz_runtime_coop::stream_link::StreamSocket;
    /// The Close of a session, behind the stream's two bytes of length: its header and its reason.
    const CLOSE: [u8; 4] = [2, 0, 0x23, 0];
    /// Its bytes a link sends first.
    const PART: usize = 3;
    /// The longest batch the build holds buffers for.
    const BATCH: usize = caps::PICO_UNICAST_BATCH_BYTES;
    /// The links whose buffers the open commits.
    const HELD: usize = 2;
    // One that finds no page, and past it more than a chunk holds buffers and the pages at the ends
    // of theirs, which are committed with what lies beside them.
    let past_a_chunk = HELD + 1 + (CHUNK + 2 * PAGE).div_ceil(BATCH) + 1;
    let links = past_a_chunk.min(caps::MAX_FACES);
    assert!(links > HELD, "CONTROL: a link asks past the open's buffers");
    let sim = Sim::new(0x5eed_c0e7);
    let limits = lowered(|l| {
        l.select_pico_unicast_batch_bytes(BATCH)?;
        l.select_max_faces(Quota::at_most(links))?;
        l.select_rx_pool_buffers(links)
    });
    let config = || {
        super::client_config()
            .under(limits)
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                max_faces: links,
                accept_pending: 1,
                batch_size: u16::try_from(BATCH).expect("a batch's length is two bytes"),
                ..config
            })
            .listen(vec![format!("tcp/{SESSION_HOST}:0")])
    };
    let policy = wz_session_core::policy::SessionPolicy::defaults();
    let engine = open_as(&sim, limits, policy, config).expect("the session opens");
    let endpoint = super::listened(&engine).pop().expect("one port is bound");
    let engine = sim.hand(engine);
    // One handshake after the other, each batch read whole, so they hold no buffer between them.
    let streams: Vec<_> = (3..)
        .take(links)
        .map(|last| {
            let mut stream = raw_dial(&endpoint, last);
            let ack = init_acked(&sim, &mut stream, last);
            answer_init_ack(&mut stream, &ack);
            sim.turns_to_rest();
            stream
        })
        .collect();
    assert_eq!(engine.faces_up(), links);
    let _ = committed();
    let opened = engine.waiting_bytes();
    let (held, past) = streams.split_at(HELD);
    let (refused, others) = past.split_at(1);
    let speak = |streams: &[super::sim::SimStream], bytes: &[u8]| {
        for stream in streams {
            assert!(matches!(StreamSocket::write(stream, bytes), Ok(n) if n == bytes.len()));
        }
    };
    speak(held, &CLOSE[..PART]);
    sim.turns_to_rest();
    assert_eq!(committed(), [] as [usize; 0], "the open committed the two");
    if !ROWS_BESIDE {
        speak(past, &CLOSE[..PART]);
        sim.turns_to_rest();
        assert_eq!(
            committed(),
            [] as [usize; 0],
            "a build that lays them among the rows commits them whole"
        );
        return;
    }

    answer(Some(0));
    speak(refused, &CLOSE[..PART]);
    // The world does not rest while a stream has input no one can read.
    sim.turns_until("a link that asks for a page", || {
        ASKED.with_borrow(|asked| asked.refused > 0)
    });
    speak(&held[..1], &CLOSE[PART..]);
    sim.turns_until("a link that held a buffer to go on", || {
        closed_by_peer(&held[0])
    });
    assert_eq!(committed(), [] as [usize; 0]);
    for stream in &streams[1..] {
        assert!(!closed_by_peer(stream), "a link that found none stands");
    }

    answer(None);
    speak(others, &CLOSE[..PART]);
    sim.turns_to_rest();
    let grown = committed();
    // The buffer the first gave back is the refused one's.
    if !others.is_empty() {
        assert!(
            !grown.is_empty(),
            "a buffer past the first two is committed as it is held"
        );
    }
    if links == past_a_chunk {
        assert!(grown.len() > 1, "they reach a second chunk: {grown:?}");
    }
    assert_eq!(engine.waiting_bytes(), opened - grown.iter().sum::<usize>());
    speak(&streams[1..], &CLOSE[PART..]);
    sim.turns_until("what each sent to be read", || {
        streams.iter().all(closed_by_peer)
    });
    assert_eq!(engine.faces_up(), 0);
}

/// The Interests a client asks past the rows kept for each peer take rows whose pages are committed
/// as it first reaches them, in chunks, each counted off the bytes that wait, and where the memory
/// has no page for the next, that one is kept by none, and one asked once the memory answers is.
/// Turned red by a shared row used before its pages are committed (the test ends), by a pool of
/// Interests committed whole at the open, or by pages asked for a row at a time.
#[cfg(all(feature = "push", feature = "interest-answer"))]
#[test]
fn the_interests_a_client_asks_are_committed_as_it_first_reaches_them() {
    use super::Command;
    use wz_session_core::interest_build::InterestKinds;
    use wz_session_core::session_actions::InterestAsk;
    const ASKED: usize = 2000;
    let limits = lowered(|l| l.select_max_faces(Quota::at_most(2)));
    let sim = Sim::new(0x5eed_c0e8);
    if shared(&sim, limits) == 0 || caps::MAX_INBOUND_SUB_INTERESTS < 2 * ASKED {
        // A build whose peers share no such rows.
        return;
    }
    let client = sim.stand_in_announcing(
        super::sim::STAND_IN_AT,
        super::ROUTER_ZID,
        wz_session_core::WhatAmI::Client,
        CatchAll::None,
    );
    let (_, policy) = super::peer_interests::answering(&sim);
    let engine = open_as(&sim, limits, policy, || {
        config_under(&sim, limits).with(|config| CoopConfig {
            whatami: wz_session_core::WhatAmI::Peer,
            ..config
        })
    })
    .expect("the session opens");
    let _ = committed();
    let waiting = engine.waiting_bytes();
    let ask = |ids: core::ops::Range<usize>| {
        for id in ids {
            let every = InterestAsk {
                kinds: InterestKinds::SUBSCRIBERS,
                current: true,
                future: true,
                aggregate: true,
            };
            client.send(Command::Ask(id as u64, every, "demo/one"));
        }
        sim.rest(&engine);
    };
    let held = || {
        let pools = engine.peer_pools_held().expect("the peers' pools");
        pools.interests.used
    };
    ask(1..ASKED + 1);
    assert_eq!(held(), ASKED);
    let grown = committed();
    assert!(
        !grown.is_empty() && grown.len() * 100 < ASKED,
        "the rows come in chunks: {grown:?}"
    );
    assert_eq!(
        engine.waiting_bytes(),
        waiting - grown.iter().sum::<usize>()
    );

    answer(Some(0));
    ask(ASKED + 1..2 * ASKED);
    let kept = held();
    assert!((ASKED..2 * ASKED - 1).contains(&kept), "{kept} rows");
    assert_eq!(committed(), [] as [usize; 0]);

    answer(None);
    ask(2 * ASKED..2 * ASKED + 1);
    assert_eq!(held(), kept + 1);
}

/// A member of a group takes each row it keeps of another member, and each place it sends and reads by,
/// only once its pages are committed: it hears a node, that node's put, its subscribers past the rows
/// kept for it and its write filter, and declares and puts itself, wherever in a page the rows start: the
/// batch the group states moves them. The pages its open left are counted off as they are asked for.
/// Turned red by a row used before its pages are committed (the test ends), or by a chunk of the pools'
/// pages asked for once for each pool, which counts it down for each.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "push",
    any(
        feature = "threads",
        all(feature = "liveliness", feature = "multicast-beside-unicast")
    )
))]
#[test]
fn what_a_member_keeps_of_its_group_is_committed_as_it_first_reaches_it() {
    use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{FilterPlane, PeerLists, SessionApi, SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    let subscribe = |member: &WorldMember, key: &str| {
        let heard = Arc::new(AtomicUsize::new(0));
        let into = Arc::clone(&heard);
        let sink = SubscriberSink::shared(move |_: &SampleRef<'_>| {
            into.fetch_add(1, Ordering::Relaxed);
        });
        member
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
            )
            .expect("a session with ids left declares");
        heard
    };
    let put = |member: &WorldMember, key: &str| {
        member
            .publish_on_wire_all(key, &WireKey::literal(), b"value", &PublishOptions::put())
            .expect("a put the group carries");
    };
    // A member of the group alone, and one that may hold links beside it.
    let config = |member, max_faces, batch| {
        let mut config = member_config(member, GROUP).with(|config| CoopConfig {
            max_faces,
            ..config
        });
        config.groups[0].profile.batch_size = batch;
        config.groups[0].declarations = GroupDeclarations::Mapped;
        config
    };
    let limits = SessionLimits::defaults();
    for at in 0..64_u16 {
        let batch = 1_024 + 16 * at;
        let max_faces = usize::from(at % 4 == 3) * 2;
        let by_region = at % 2 == 0;
        let shape = config(1, max_faces, batch).shape();
        let regions = WorldMember::open_regions(limits, [Ok(shape)], HeldPlaces::NONE);
        assert_eq!(regions.refused(), None, "the limits lay a region out");
        let regions: &'static _ = Box::leak(Box::new(regions));
        let plan = if by_region {
            PlanFrom::Regions { regions, at: 0 }
        } else {
            PlanFrom::Config
        };
        let turns = Turns::new(0x5eed_c0e9);
        let network = Arc::new(Network::default());
        // The second writes more between two turns than the first's link queues: a stack that dropped
        // what it has no room for would leave keys declared to nobody.
        network.keeps.store(true, Ordering::SeqCst);
        let memory = AnyMemory::of(&GUARDED);
        let first = turns
            .open_over(
                &network,
                1,
                config(1, max_faces, batch),
                OpenStorage { memory, plan },
            )
            .expect("the first joins");
        assert!(first.waiting_bytes() > 0, "CONTROL: its open leaves pages");
        let second = turns
            .open(&network, 2, config(2, max_faces, batch))
            .expect("the second joins");
        turns.until("each member to list the other", || {
            first.group_member_zids().len() == 1 && second.group_member_zids().len() == 1
        });
        let heard = subscribe(&first, "demo/late/first");
        let answered = subscribe(&second, "demo/late/second");
        turns.for_ms(100);
        put(&second, "demo/late/first");
        put(&first, "demo/late/second");
        turns.until("each put to be heard", || {
            heard.load(Ordering::Relaxed) > 0 && answered.load(Ordering::Relaxed) > 0
        });
        let _filter = second
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/late/**",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares");
        // More keys than the rows kept for one peer.
        let mut keys: Vec<_> = (0..40)
            .map(|at| {
                second
                    .acquire_keyexpr(&format!("demo/key/{at}"))
                    .expect("a row is free")
            })
            .collect();
        #[cfg(feature = "liveliness")]
        second
            .declare_entity_on_wire(
                "demo/late/token",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the engine has liveliness");
        #[cfg(feature = "queryable")]
        second
            .declare_entity_on_wire(
                "demo/late/queryable",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    super::answering(&second, |_, _| {}),
                ),
            )
            .expect("the engine has queryables");
        turns.for_ms(100);
        let slots = regions
            .region_at(0)
            .expect("laid out above")
            .plan()
            .peers()
            .pools
            .beside_slots();
        let held = || first.peer_pools_held().expect("the peers' pools");
        let _ = (committed(), freshly_committed());
        let waiting = first.waiting_bytes();
        let most = admitted(&limits).min(1_000);
        for at in 1..most {
            let _ = subscribe(&second, &format!("demo/late/{at}"));
            if at % 50 == 0 {
                turns.for_ms(10);
            }
        }
        // A second of the pools past the slots kept for it: it asks for what the first committed.
        for at in keys.len()..most {
            keys.push(
                second
                    .acquire_keyexpr(&format!("demo/key/{at}"))
                    .expect("a row is free"),
            );
            if at % 50 == 0 {
                turns.for_ms(10);
            }
        }
        turns.for_ms(500);
        let (grown, fresh) = (committed(), freshly_committed());
        let (stride, _, kept) = slots;
        assert_eq!(
            !grown.is_empty(),
            most * stride > kept * stride + PAGE,
            "{most} subscribers, {slots:?} slots, {:?} held, {grown:?} committed",
            held()
        );
        assert!(max_faces > 0 || !grown.is_empty(), "CONTROL: rows shared");
        assert!(
            max_faces > 0 || (most > kept && keys.len() > kept),
            "CONTROL: two pools past the {kept} slots kept: {most}, {}",
            keys.len()
        );
        assert_eq!(
            waiting - first.waiting_bytes(),
            fresh,
            "the bytes counted down are those committed: {grown:?} asked"
        );
        assert!(held().interests.peak > 0, "CONTROL: a filter's Interest");
        assert_eq!(held().aliases.used, keys.len(), "CONTROL: every key named");
        let others =
            usize::from(cfg!(feature = "liveliness")) + usize::from(cfg!(feature = "queryable"));
        assert_eq!(
            held().declarations.used,
            most + others,
            "CONTROL: every declaration kept"
        );
        for key in keys {
            key.release(&*second);
        }
        SessionDrive::close(&*second);
        SessionDrive::close(&*first);
    }
}

/// A declaration whose row the system has no page for is refused as one past a full table is, its
/// callback let go of, with the session as it was: nothing more committed, the declarations before it
/// held, and the same declaration made once the memory answers. Turned red by a row counted before its
/// page is committed, or by a refusal that closes the table.
#[test]
fn a_declaration_whose_page_is_refused_fails_alone() {
    let sim = Sim::new(0x5eed_c0e3);
    let _router = sim.stand_in(CatchAll::None);
    let limits = one_guaranteed();
    let engine = open(&sim, limits).expect("the session opens");
    let _ = committed();
    let waiting = engine.waiting_bytes();
    let dropped = Arc::new(AtomicUsize::new(0));
    let most = admitted(&limits);
    answer(Some(0));
    let (made, refused) = (0..most)
        .find_map(|at| {
            declare_subscriber(&engine, &format!("demo/l/{at}"), &dropped)
                .err()
                .map(|refused| (at, refused))
        })
        .expect("a row lies past the pages committed");
    assert!(made > 0, "CONTROL: the guaranteed row was there");
    assert_eq!(refused, Refusal::TableFull);
    assert_eq!(dropped.load(Ordering::SeqCst), 1, "its callback alone");
    assert_eq!(engine.waiting_bytes(), waiting);
    assert_eq!(committed(), [] as [usize; 0]);
    sim.rest(&engine);

    answer(None);
    for at in made..most {
        declare_subscriber(&engine, &format!("demo/l/{at}"), &dropped)
            .unwrap_or_else(|refused| panic!("subscriber {at} of {most}: {refused:?}"));
    }
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    assert_eq!(
        engine.waiting_bytes(),
        waiting - committed().iter().sum::<usize>()
    );
}

/// An open refused any one of its commits, in their order, is refused for want of memory and gives its
/// one block back; with every commit it asks answered it opens. Turned red by a refusal dropped on
/// the way, a block kept by a refused open, or one given back twice.
#[test]
fn an_open_refused_any_of_its_commits_gives_its_block_back() {
    let mut answered = 0;
    loop {
        let sim = Sim::new(0x5eed_c0e4);
        let _router = sim.stand_in(CatchAll::None);
        ASKED.set(Asked::default());
        answer(Some(answered));
        let opened = open(&sim, one_guaranteed());
        let asked = committed().len();
        assert_eq!(asked, answered, "the open asks on after {asked} commits");
        match opened {
            Ok(engine) => {
                drop(engine);
                ASKED.with_borrow(|asked| assert_eq!((asked.late, asked.released), (1, 1)));
                break;
            }
            Err(OpenError::Arena(ArenaRefused::NoMemory { .. })) => {
                ASKED.with_borrow(|asked| assert_eq!((asked.late, asked.released), (1, 1)));
            }
            Err(refused) => panic!("after {answered} commits: {refused:?}"),
        }
        answered += 1;
    }
    assert!(
        answered > 2,
        "CONTROL: the arena, the rows' start and their end are commits apart, {answered} of them"
    );
}
