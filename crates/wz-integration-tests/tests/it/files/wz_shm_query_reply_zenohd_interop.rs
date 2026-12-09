// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `transport-shm` on the QUERY plane -- the value a query carries and the payload a
//! reply carries, against upstream's own SHM queryable and getter.
//!
//! ## What was unmeasured
//!
//! `wz_shm_payload_zenohd_interop` puts a PUSH through shared memory in both
//! directions. Upstream does not stop at a push: its receive path maps the shared
//! memory buffers of every network message that carries a payload, the Put of a
//! push, the value of a query and the payload of a reply and of an error reply
//! (`io/zenoh-transport/src/common/shm/interop.rs` @ `pub fn map_zmsg_to_shmbuf(`).
//! wz un-swapped a push and nothing else: its reply path held no resolver and said
//! so in a comment, so a reply whose slice names a segment was dropped. This file
//! asks what that costs against a real upstream peer, with the two programs
//! upstream ships for the purpose, `z_queryable_shm` and `z_get_shm`. It answered
//! twice. The reply was the one wz could close, and the reply leg below is the
//! witness that it is closed. The query's value is not: it ends the wz session on a
//! frame wz's generated codec cannot read, and the pin below records that and its
//! cause.
//!
//! ## The legs
//!
//! ```text
//!   [ wz getter ] <--reply, SHM-- zenoh z_queryable_shm --connect--> [ wz acceptor ]
//!   zenoh z_get_shm --connect--> [ zenohd, shared memory ] <--connect-- [ wz queryable ]
//! ```
//!
//! The wz end of each leg is a zenoh session of the cooperative engine, opened from a
//! configuration that enables shared memory as an application opens one.
//!
//! The getter leg is direct, because a getter needs no declaration to send a
//! query. The queryable leg has a ROUTER between the two, because a zenoh peer
//! routes a query only to queryables it has learned of, and a peer-to-peer
//! `z_get_shm` that has not learned wz's declaration sends to nobody and exits
//! (MEASURED: four attempts, each ending in a clean close with no query seen).
//! That is also how a queryable is reached in a deployment, and it puts the
//! router's own shared-memory relay on the path.
//!
//! Each leg asserts what a node that follows upstream does: the payload arrives, and
//! it arrives THROUGH shared memory, which the payload handed to the application shows
//! (`ZBytes::as_shm`). The getter
//! leg asks past the end of the queryable's pool, which holds ten chunks and hands
//! one to every reply, so it also shows that each chunk was given back: a getter
//! that reads a reply and never releases it gets the first eight or nine answered
//! and then finds the queryable parked in its allocator (MEASURED, before wz read a
//! reply at all).
//!
//! Requires `ZENOHD_SHM=1 scripts/build-zenohd.sh`, which builds the examples
//! beside the shared-memory `zenohd`. SKIPs where the oracle is absent: hosted CI
//! does not provision a source build for it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use wz_integration_tests::common::{
    read_captured, wait_for_substring, zenoh_shm_example_binary, zenohd_shm_binary, ChildGuard,
    PortReservation, ZENOHD_LISTENER_LINE,
};
use wz_session_core::extshm::ShmDescriptor;
use wz_shm_host::shm_buffer::{reference_state, ReferenceState};
use zenoh::bytes::ZBytes;
use zenoh::handlers::FifoChannelHandler;
use zenoh::query::{Querier, Reply};
use zenoh::shm::{
    PosixShmClient, PosixShmProviderBackend, ProtocolID, SegmentID, ShmClient, ShmClientStorage,
    ShmProvider, ShmProviderBuilder, ShmSegment, WithProtocolID,
};
use zenoh::{Config, Session, Wait};

/// What `z_queryable_shm` replies with by default, at the front of a 1024-byte
/// shared-memory buffer whose remainder is zeros.
const QUERYABLE_PAYLOAD: &str = "Queryable from Rust SHM!";

/// What `z_get_shm` sends as the value of its query by default, at the front of a
/// 1024-byte shared-memory buffer whose remainder is zeros.
const GET_PAYLOAD: &str = "Get from Rust SHM!";

/// How many replies past the first the getter leg asks for. The queryable's
/// provider holds ten chunks, so eleven more makes twelve in all, which a getter
/// that never gives a chunk back cannot reach.
const POOL_TURNOVER: usize = 11;

/// What the wz getter sends as the VALUE of its query, and through which call.
#[derive(Clone, Copy)]
enum GetterValue {
    /// No value: the query this file has always sent.
    None,
    /// This text, in a buffer of the wz getter's own shared-memory provider, through
    /// `Session::get`.
    Shm(&'static str),
    /// The same, through a declared querier's `get`.
    QuerierShm(&'static str),
    /// The same, through a querier declared on a key expression the session DECLARED:
    /// the Query carries the declaration's id and not the expression, which the queryable
    /// resolves through the declaration it was sent first.
    AliasedQuerierShm(&'static str),
}

/// The key `z_queryable_shm` declares its queryable on.
const QUERYABLE_KEY: &str = "demo/example/zenoh-rs-queryable";

/// What the wz getter sends through shared memory in the leg that asks for it.
const WZ_QUERY_VALUE: &str = "Query from wz through SHM";

/// The default client set's POSIX client, counting the data segments it attaches, so a leg reads
/// whether the session mapped a peer's segment at all.
#[derive(Debug)]
struct CountingPosix {
    attaches: Arc<AtomicUsize>,
}

impl WithProtocolID for CountingPosix {
    fn id(&self) -> ProtocolID {
        PosixShmClient.id()
    }
}

impl ShmClient for CountingPosix {
    fn attach(&self, segment: SegmentID) -> zenoh::Result<Arc<dyn ShmSegment>> {
        self.attaches.fetch_add(1, Ordering::SeqCst);
        PosixShmClient.attach(segment)
    }
}

/// A storage of the default client set whose POSIX client counts into `attaches`.
fn counting_clients(attaches: &Arc<AtomicUsize>) -> Arc<ShmClientStorage> {
    Arc::new(
        ShmClientStorage::builder()
            .with_client(Arc::new(CountingPosix {
                attaches: attaches.clone(),
            }))
            .build(),
    )
}

/// A wz peer that looks for nobody, listening on `listen` and dialling `connect` (each an
/// endpoint or nothing), whose links offer shared memory when `shm` says so.
fn peer(listen: Option<&str>, connect: Option<&str>, shm: bool) -> Config {
    let list = |endpoint: Option<&str>| endpoint.map(|e| format!("\"{e}\"")).unwrap_or_default();
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{}] }},
              connect: {{ endpoints: [{}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ shared_memory: {{ enabled: {shm} }} }} }}"#,
        list(listen),
        list(connect),
    ))
    .expect("a configuration zenoh reads")
}

/// Whether `session` holds a transport that negotiated shared memory.
fn negotiated(session: &Session) -> bool {
    session.info().transports().wait().any(|t| t.is_shm())
}

/// Where a wz getter sends its queries from.
enum Asker<'a> {
    /// `Session::get` on the key.
    Session(&'a Session),
    /// A declared querier's `get`.
    Querier(Querier<'a>),
}

impl Asker<'_> {
    /// Send one query, carrying `value` when there is one.
    fn ask(&self, value: Option<ZBytes>) -> FifoChannelHandler<Reply> {
        match self {
            Self::Session(session) => {
                let get = session.get(QUERYABLE_KEY);
                match value {
                    Some(value) => get.payload(value).wait(),
                    None => get.wait(),
                }
            }
            Self::Querier(querier) => {
                let get = querier.get();
                match value {
                    Some(value) => get.payload(value).wait(),
                    None => get.wait(),
                }
            }
        }
        .unwrap_or_else(|e| panic!("the wz getter could not send its query: {e:?}"))
    }
}

/// What one ask of the getter leg came back with.
struct Answer {
    /// The reply's payload.
    payload: Vec<u8>,
    /// Whether the reply was handed up as shared memory.
    in_shm: bool,
}

/// Send one query for the queryable's key and wait up to `within` for its first
/// reply. `None` is no reply in time.
///
/// A value in shared memory is held by the getter until the reply arrives, and then the
/// state of its chunk is read: the queryable has by then read the query and, when it let
/// go of it, given back the reference the descriptor carried, which leaves the owner's own
/// and no other. The read polls for that, because the queryable replies before it drops
/// the query. The state is pushed to `states`.
fn ask(
    asker: &Asker<'_>,
    provider: &ShmProvider<PosixShmProviderBackend>,
    value: GetterValue,
    states: &mut Vec<Option<ReferenceState>>,
    within: Duration,
) -> Option<Answer> {
    let held = match value {
        GetterValue::None => None,
        GetterValue::Shm(text)
        | GetterValue::QuerierShm(text)
        | GetterValue::AliasedQuerierShm(text) => {
            let mut buffer = provider
                .alloc(text.len())
                .wait()
                .expect("alloc a value buffer");
            buffer.copy_from_slice(text.as_bytes());
            let payload = ZBytes::from(buffer);
            let descriptor: ShmDescriptor =
                payload.shm_descriptor().expect("a buffer names its chunk");
            Some((payload, descriptor))
        }
    };
    let replies = asker.ask(held.as_ref().map(|(payload, _)| payload.clone()));
    let reply = replies.recv_timeout(within).ok().flatten()?;
    let Ok(sample) = reply.result() else {
        return None;
    };
    let answer = Answer {
        payload: sample.payload().to_bytes().into_owned(),
        in_shm: sample.payload().as_shm().is_some(),
    };
    if let Some((_owner, descriptor)) = &held {
        let mut state = reference_state(descriptor);
        let stall = Instant::now() + Duration::from_secs(2);
        while state != Some(ReferenceState::Held(1)) && Instant::now() < stall {
            std::thread::sleep(Duration::from_millis(50));
            state = reference_state(descriptor);
        }
        states.push(state);
    }
    Some(answer)
}

fn spawn_zenoh(
    binary: &std::path::Path,
    name: &str,
    args: &[String],
) -> (ChildGuard, std::fs::File) {
    let log = tempfile::tempfile().expect("capture");
    let child = Command::new(binary)
        .args(args)
        .args(["--no-multicast-scouting", "--enable-shm"])
        .env(
            "RUST_LOG",
            "zenoh=info,zenoh_shm=debug,zenoh_transport=debug",
        )
        .stdout(Stdio::from(log.try_clone().expect("dup")))
        .stderr(Stdio::from(log.try_clone().expect("dup")))
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {name}: {e}"));
    (ChildGuard::wrap(name.to_string(), child), log)
}

/// What one run of a wz getter against `z_queryable_shm` saw.
struct GetterRun {
    /// Whether the wz session negotiated SHM with the queryable.
    negotiated: bool,
    /// The payload of every reply the wz getter was handed.
    replies: Vec<Vec<u8>>,
    /// How many of them were handed up as shared memory.
    in_shm: usize,
    /// How many data segments the wz session mapped.
    data_segment_maps: usize,
    /// The chunk state behind each value sent through shared memory, once its reply
    /// arrived: see [`ask`]. Empty when the getter sent no value.
    value_states: Vec<Option<ReferenceState>>,
    /// Everything the queryable printed.
    zenoh_log: String,
}

/// Run `z_queryable_shm` against a wz listener, and have wz ask it until a reply
/// arrived and then twelve in all. The queryable answers with a shared-memory
/// buffer, so a wz that cannot read one hands the getter nothing.
fn wz_getter_against_shm_queryable(value: GetterValue) -> Option<GetterRun> {
    let Some(z_queryable) = zenoh_shm_example_binary("z_queryable_shm") else {
        eprintln!(
            "SKIP: no z_queryable_shm at target/zenohd-shm (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return None;
    };
    let maps = Arc::new(AtomicUsize::new(0));
    let port = PortReservation::pick();
    let endpoint = format!("tcp/127.0.0.1:{}", port.port());
    drop(port);
    let session = zenoh::open(peer(Some(&endpoint), None, true))
        .with_shm_clients(counting_clients(&maps))
        .wait()
        .expect("the wz listener opens");
    let (_guard, mut zenoh_log) = spawn_zenoh(
        &z_queryable,
        "z_queryable_shm",
        &["-m".into(), "peer".into(), "-e".into(), endpoint],
    );
    // A queryable that never dials (it died, or was built without the feature) fails
    // the leg here rather than leaving it to ask nobody.
    let stall = Instant::now() + Duration::from_secs(20);
    while session.info().peers_zid().wait().next().is_none() {
        assert!(
            Instant::now() < stall,
            "z_queryable_shm never dialled the wz listener:\n{}",
            read_captured(&mut zenoh_log)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let negotiated = negotiated(&session);
    let provider = ShmProviderBuilder::default_backend(1usize << 16)
        .wait()
        .expect("a provider");

    let asker = match value {
        GetterValue::None | GetterValue::Shm(_) => Asker::Session(&session),
        GetterValue::QuerierShm(_) => Asker::Querier(
            session
                .declare_querier(QUERYABLE_KEY)
                .wait()
                .expect("declares the querier"),
        ),
        // The declaration goes to the queryable first, on the same reliable stream and
        // before any query that names its id.
        GetterValue::AliasedQuerierShm(_) => {
            let declared = session
                .declare_keyexpr(QUERYABLE_KEY)
                .wait()
                .expect("declares the key expression the querier names by id");
            Asker::Querier(
                session
                    .declare_querier(declared)
                    .wait()
                    .expect("declares the querier"),
            )
        }
    };

    let mut replies = Vec::new();
    let mut in_shm = 0;
    let mut value_states = Vec::new();
    // The queryable is declared a moment after the session opens, and a get sent before
    // the declaration is routed answers nothing, so ask again until the first reply
    // arrives. A query the peer ends with no reply closes its channel at once, so the
    // pause is what spaces the asks out.
    let mut first = None;
    for _ in 0..80 {
        first = ask(
            &asker,
            &provider,
            value,
            &mut value_states,
            Duration::from_millis(500),
        );
        if first.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if let Some(first) = first {
        in_shm += usize::from(first.in_shm);
        replies.push(first.payload);
        // Then ask past the end of the queryable's pool. Its provider holds ten
        // 1 KiB chunks and every reply takes one, which stays taken until the
        // RECEIVER gives it back, so a getter that reads a reply and never
        // releases or acknowledges it gets the first eight or nine answered and
        // then finds the queryable parked in its allocator (MEASURED: eight
        // "Responding" lines and then silence, with zenoh warning that no final
        // reply came). Twelve in a row is the witness that wz gives each back.
        for _ in 0..POOL_TURNOVER {
            match ask(
                &asker,
                &provider,
                value,
                &mut value_states,
                Duration::from_secs(5),
            ) {
                Some(answer) => {
                    in_shm += usize::from(answer.in_shm);
                    replies.push(answer.payload);
                }
                None => break,
            }
        }
    }
    drop(asker);
    let _ = session.close().wait();
    Some(GetterRun {
        negotiated,
        replies,
        in_shm,
        data_segment_maps: maps.load(Ordering::SeqCst),
        value_states,
        zenoh_log: read_captured(&mut zenoh_log),
    })
}

/// A wz GETTER sends the value of its query through shared memory, to upstream's own
/// shared-memory queryable: the other direction of the query leg below, and the half
/// of the query's value that wz writes where the leg below is the half it reads.
///
/// What a node that follows upstream does is asserted from upstream's side. The
/// queryable prints each query it receives with the type of the buffer its value
/// arrived in (`z_queryable_shm`'s `handle_bytes`: `SHM` when the value is a mapped
/// shared-memory buffer, `RAW` when the bytes were copied), so a line that reads the
/// getter's text and `[SHM]` is the queryable having mapped wz's segment and read it
/// there. A wz that sent the bytes instead is `RAW`, and one that sent a frame
/// upstream cannot read gets no query printed at all. Twelve in a row, because the
/// reference each descriptor carries must be given back for the owner's chunk to be
/// collectable, and the state of each chunk is read from its own metadata slot.
// wz-proves: transport-shm wz->zenoh
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_queryable_shm); Layer Z runs via --ignored"]
fn zenohd_shm_queryable_reads_a_wz_getters_query_value_through_shared_memory() {
    let Some(run) = wz_getter_against_shm_queryable(GetterValue::Shm(WZ_QUERY_VALUE)) else {
        return;
    };
    assert_value_reached_the_queryable_through_shared_memory(&run);
}

/// The same leg through a declared querier's `get`: a getter that holds its key
/// and options and asks again is the shape upstream's `Querier` has, and it reaches
/// the wire through a call of its own.
// wz-proves: transport-shm wz->zenoh
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_queryable_shm); Layer Z runs via --ignored"]
fn zenohd_shm_queryable_reads_a_wz_queriers_query_value_through_shared_memory() {
    let Some(run) = wz_getter_against_shm_queryable(GetterValue::QuerierShm(WZ_QUERY_VALUE)) else {
        return;
    };
    assert_value_reached_the_queryable_through_shared_memory(&run);
}

/// The same leg through a querier declared on a key expression the session
/// DECLARED, whose Query names the
/// key by id and not by expression. The value's marker and slice sit in the same chain
/// as the id, and the queryable must resolve the id to answer a query it read.
// wz-proves: transport-shm wz->zenoh
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_queryable_shm); Layer Z runs via --ignored"]
fn zenohd_shm_queryable_reads_an_aliased_wz_queriers_query_value_through_shared_memory() {
    let Some(run) = wz_getter_against_shm_queryable(GetterValue::AliasedQuerierShm(WZ_QUERY_VALUE))
    else {
        return;
    };
    assert_value_reached_the_queryable_through_shared_memory(&run);
}

/// What every leg above asserts of its run: the queryable answered every query, it
/// printed the value from a mapped buffer each time and from copied bytes never, and
/// every chunk wz handed over came back to the owner's single reference.
fn assert_value_reached_the_queryable_through_shared_memory(run: &GetterRun) {
    assert!(
        run.negotiated,
        "wz and the queryable must have negotiated SHM, or this leg proves nothing:\n{}",
        run.zenoh_log
    );
    let wanted = 1 + POOL_TURNOVER;
    assert_eq!(
        run.replies.len(),
        wanted,
        "the queryable answered {} of {wanted} queries:\n{}",
        run.replies.len(),
        run.zenoh_log
    );
    let through_shm = format!("'{WZ_QUERY_VALUE}') [SHM]");
    let received = run.zenoh_log.matches(&through_shm).count();
    assert!(
        received >= wanted,
        "the queryable printed the getter's value through shared memory {received} times, \
         where {wanted} queries were answered:\n{}",
        run.zenoh_log
    );
    assert!(
        !run.zenoh_log
            .contains(&format!("'{WZ_QUERY_VALUE}') [RAW]")),
        "a query's value reached the queryable as copied bytes, which is not what this leg \
         proves:\n{}",
        run.zenoh_log
    );
    assert_eq!(
        run.value_states.len(),
        wanted,
        "the state of each value's chunk was read once per answered query"
    );
    assert!(
        run.value_states
            .iter()
            .all(|state| *state == Some(ReferenceState::Held(1))),
        "a reference a descriptor carried was not given back: expected only the owner's \
         (Held(1)) for every chunk, got {:?}",
        run.value_states
    );
}

/// A TCP relay between wz and the router that keeps every byte the router sends
/// toward wz. A session that ends on a frame it cannot parse says only that its link
/// ended, and the shape this file's query-value leg is for is in the bytes: see
/// [`shm_value_extension_overruns_its_frame`].
///
/// The relay runs on threads of its own: one that waits for wz to dial and then carries
/// what the router sends, and one that carries what wz sends. Its wait for wz ends at a
/// deadline, as wz dials the moment its session opens toward the router.
fn tap(router_port: u16) -> (u16, Arc<StdMutex<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("tap bind");
    let port = listener.local_addr().expect("tap addr").port();
    let seen: Arc<StdMutex<Vec<u8>>> = Arc::default();
    let keep = seen.clone();
    std::thread::spawn(move || {
        listener
            .set_nonblocking(true)
            .expect("tap non-blocking accept");
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut wz = loop {
            match listener.accept() {
                Ok((wz, _)) => break wz,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "wz never dialled the tap: its session did not open toward the router \
                         (refused, or failed before its link), and the test that made the tap \
                         reports why"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return,
            }
        };
        // An accepted stream may take the listener's non-blocking flag on some systems.
        wz.set_nonblocking(false).expect("tap blocking stream");
        let mut router = TcpStream::connect(("127.0.0.1", router_port)).expect("tap connect");
        let (mut wz_up, mut router_up) = (
            wz.try_clone().expect("dup the wz end"),
            router.try_clone().expect("dup the router end"),
        );
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut wz_up, &mut router_up);
            let _ = router_up.shutdown(std::net::Shutdown::Write);
        });
        let mut buf = [0u8; 8192];
        while let Ok(n) = router.read(&mut buf) {
            if n == 0 {
                break;
            }
            keep.lock().expect("tap").extend_from_slice(&buf[..n]);
            if wz.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = wz.shutdown(std::net::Shutdown::Write);
    });
    (port, seen)
}

/// Whether the LAST frame in `stream`, a record of what a streamed link carried (a
/// two-byte little-endian length before each frame), holds the shared-memory marker
/// extension (`0x84`: a unit extension with id 4 and more to follow) and then a ZBuf
/// extension (`0x43`: id 3) whose DECLARED length is longer than the bytes the frame
/// has left. That is how upstream writes the value of a query it sends through shared
/// memory: the length it declares is `w_len(encoding) + w_len(sliced payload)` and
/// `Zenoh080Sliced::w_len` adds `1 + x.len()` per slice where `x.len()` is the
/// LOGICAL length of the buffer, 1024, and not the seven bytes of descriptor it
/// writes (`commons/zenoh-codec/src/core/zbuf.rs` @ `message.zslices().fold(0, |acc, x| acc + 1 + x.len())`).
/// Upstream's own reader treats the declared length as a lower bound when the
/// marker is there: it requires the length to cover the encoding and then reads
/// the slices by their own structure (`commons/zenoh-codec/src/zenoh/mod.rs` @
/// `if ext_shm.is_some() {`).
fn shm_value_extension_overruns_its_frame(stream: &[u8]) -> bool {
    let mut at = 0;
    let mut last: Option<&[u8]> = None;
    while at + 2 <= stream.len() {
        let n = usize::from(u16::from_le_bytes([stream[at], stream[at + 1]]));
        if at + 2 + n > stream.len() {
            break;
        }
        last = Some(&stream[at + 2..at + 2 + n]);
        at += 2 + n;
    }
    let Some(frame) = last else {
        return false;
    };
    let Some(marker) = frame.windows(2).position(|w| w == [0x84, 0x43]) else {
        return false;
    };
    let mut declared: usize = 0;
    let mut shift = 0;
    let mut i = marker + 2;
    loop {
        let Some(&byte) = frame.get(i) else {
            return false;
        };
        declared |= usize::from(byte & 0x7f) << shift;
        i += 1;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    declared > frame.len() - i
}

/// What one run of `z_get_shm` through a router to a wz queryable saw.
struct QueryableRun {
    /// Whether the wz session negotiated SHM with the router.
    negotiated: bool,
    /// Whether the wz session had lost its link to the router by the end of the scenario.
    link_lost: bool,
    /// Whether the last frame the router sent wz carried a shared-memory value
    /// extension whose declared length overruns the frame: see
    /// [`shm_value_extension_overruns_its_frame`].
    value_extension_overruns: bool,
    /// How many queries reached the wz queryable's callback, whatever they carried.
    queries_seen: usize,
    /// The value of every query that carried one.
    values: Vec<Vec<u8>>,
    /// How many of those values were handed up as shared memory.
    values_in_shm: usize,
    /// How many data segments the wz session mapped.
    data_segment_maps: usize,
    /// Everything the last getter printed.
    getter_log: String,
    /// Everything the router printed.
    router_log: String,
}

/// Run a shared-memory `zenohd`, connect a wz queryable to it, and run `z_get_shm`
/// as a client of it. The getter sends its query once, right after its session
/// opens, so the wz queryable is declared and given a moment to reach the router
/// BEFORE the getter starts, and a getter that still saw no queryable is run again,
/// up to four times, against the same router and the same wz session.
fn shm_get_to_wz_queryable(offer_shm: bool) -> Option<QueryableRun> {
    let (Some(zenohd), Some(z_get)) = (zenohd_shm_binary(), zenoh_shm_example_binary("z_get_shm"))
    else {
        eprintln!(
            "SKIP: no shared-memory zenohd or z_get_shm at target/zenohd-shm \
             (run `ZENOHD_SHM=1 scripts/build-zenohd.sh`)"
        );
        return None;
    };
    let port = PortReservation::pick();
    let listen_port = port.port();
    let router_log = tempfile::tempfile().expect("capture");
    let mut router_log_read = router_log.try_clone().expect("dup");
    let _router = ChildGuard::wrap(
        "zenohd (shared-memory oracle)".to_string(),
        Command::new(&zenohd)
            .args(["-l", &format!("tcp/127.0.0.1:{listen_port}")])
            .args(["--no-multicast-scouting", "--rest-http-port", "none"])
            // The readiness needle below is a `debug!`; see `ZENOHD_LISTENER_LINE`.
            .env("RUST_LOG", "z=debug")
            .stdout(Stdio::from(router_log.try_clone().expect("dup")))
            .stderr(Stdio::from(router_log))
            .spawn()
            .expect("spawn shm zenohd"),
    );
    if let Err(c) = wait_for_substring(
        &mut router_log_read,
        ZENOHD_LISTENER_LINE,
        Duration::from_secs(20),
    ) {
        panic!("the shm zenohd never announced its listener within 20s\n--- zenohd ---\n{c}");
    }
    drop(port);

    let (tap_port, tapped) = tap(listen_port);
    let maps = Arc::new(AtomicUsize::new(0));
    let session = zenoh::open(peer(
        None,
        Some(&format!("tcp/127.0.0.1:{tap_port}")),
        offer_shm,
    ))
    .with_shm_clients(counting_clients(&maps))
    .wait()
    .unwrap_or_else(|e| {
        panic!(
            "the wz dialer did not open (offering SHM: {offer_shm}): {e:?}\n{}",
            read_captured(&mut router_log_read)
        )
    });
    let negotiated = negotiated(&session);

    let queries_seen = Arc::new(AtomicUsize::new(0));
    let values_in_shm = Arc::new(AtomicUsize::new(0));
    let values: Arc<StdMutex<Vec<Vec<u8>>>> = Arc::default();
    let (seen, in_shm, sink) = (queries_seen.clone(), values_in_shm.clone(), values.clone());
    let queryable = session
        .declare_queryable("demo/example/**")
        .callback(move |query| {
            seen.fetch_add(1, Ordering::SeqCst);
            if let Some(value) = query.payload() {
                if value.as_shm().is_some() {
                    in_shm.fetch_add(1, Ordering::SeqCst);
                }
                sink.lock()
                    .expect("values")
                    .push(value.to_bytes().into_owned());
            }
        })
        .wait()
        .expect("declare the queryable");

    let mut getter_log = String::new();
    for _attempt in 0..4 {
        // Let the declaration reach the router before the getter asks.
        std::thread::sleep(Duration::from_millis(500));
        let (_getter, mut log) = spawn_zenoh(
            &z_get,
            "z_get_shm",
            &[
                "-m".into(),
                "client".into(),
                "-e".into(),
                format!("tcp/127.0.0.1:{listen_port}"),
            ],
        );
        for _ in 0..60 {
            if queries_seen.load(Ordering::SeqCst) > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Let the rest of the exchange settle: the value is read and acknowledged as
        // the callback is reached, not after.
        std::thread::sleep(Duration::from_millis(300));
        getter_log = read_captured(&mut log);
        if queries_seen.load(Ordering::SeqCst) > 0 {
            break;
        }
    }
    // A session that lost its link under the scenario is a RESULT, not a harness fault:
    // it is what the query-value leg below exists to rule out, and the run says so.
    let link_lost = session.info().transports().wait().next().is_none();
    drop(queryable);
    let _ = session.close().wait();
    let values = values.lock().expect("values").clone();
    let value_extension_overruns =
        shm_value_extension_overruns_its_frame(&tapped.lock().expect("tap"));
    Some(QueryableRun {
        negotiated,
        link_lost,
        value_extension_overruns,
        queries_seen: queries_seen.load(Ordering::SeqCst),
        values,
        values_in_shm: values_in_shm.load(Ordering::SeqCst),
        data_segment_maps: maps.load(Ordering::SeqCst),
        getter_log,
        router_log: read_captured(&mut router_log_read),
    })
}

/// A node that follows upstream reads the shared-memory payload of a REPLY: the
/// queryable answers with a buffer in its own provider, and the getter is handed
/// the bytes as that shared memory. It is handed twelve of them in a row, which
/// the queryable's ten-chunk pool can only supply if each was given back.
// wz-proves: transport-shm zenoh->wz
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_queryable_shm); Layer Z runs via --ignored"]
fn zenohd_shm_queryable_reply_reaches_a_wz_getter_through_shared_memory() {
    let Some(run) = wz_getter_against_shm_queryable(GetterValue::None) else {
        return;
    };
    assert!(
        run.negotiated,
        "wz and the queryable must have negotiated SHM, or this leg proves nothing:\n{}",
        run.zenoh_log
    );
    let wanted = 1 + POOL_TURNOVER;
    assert!(
        run.replies
            .iter()
            .all(|p| p.starts_with(QUERYABLE_PAYLOAD.as_bytes())),
        "a reply handed to the wz getter did not carry the queryable's payload {QUERYABLE_PAYLOAD:?}; \
         first bytes {:?}",
        run.replies
            .iter()
            .find(|p| !p.starts_with(QUERYABLE_PAYLOAD.as_bytes()))
            .map(|p| p.iter().take(32).copied().collect::<Vec<u8>>()),
    );
    assert_eq!(
        run.replies.len(),
        wanted,
        "the wz getter was handed {} replies where the queryable's ten-chunk pool needs {wanted} \
         in a row to prove each chunk was given back; {} came as shared memory and {} segment(s) \
         were mapped:\n{}",
        run.replies.len(),
        run.in_shm,
        run.data_segment_maps,
        run.zenoh_log
    );
    assert!(
        run.in_shm >= wanted && run.data_segment_maps >= 1,
        "the replies arrived but only {} of them as shared memory, with {} segment(s) mapped, so \
         they did not all cross as shared memory:\n{}",
        run.in_shm,
        run.data_segment_maps,
        run.zenoh_log
    );
}

/// Control for the query-value leg -- the same getter, the same router and the same
/// wz queryable, against a wz session that does NOT offer shared memory. The router
/// then relays the value as plain bytes, so the query must arrive and carry the text
/// as bytes, with no segment mapped. If this arm fails, the next leg's
/// failure is the topology or the harness and says nothing about shared memory.
// wz-proves: none -- the raw control for the query-value leg: wz offers no shared memory, so a delivery proves the topology and not the layout
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_get_shm); Layer Z runs via --ignored"]
fn zenohd_get_value_reaches_a_wz_queryable_raw_when_shm_is_not_offered() {
    let Some(run) = shm_get_to_wz_queryable(false) else {
        return;
    };
    assert!(
        !run.negotiated,
        "this control must run WITHOUT shared memory negotiated:\n{}",
        run.router_log
    );
    assert!(
        run.queries_seen > 0,
        "no query reached the wz queryable even raw, so the topology is wrong and the SHM \
         leg means nothing; link lost: {}\n--- getter ---\n{}\n--- router ---\n{}",
        run.link_lost,
        run.getter_log,
        run.router_log
    );
    assert!(
        run.values
            .iter()
            .any(|v| v.starts_with(GET_PAYLOAD.as_bytes())),
        "a raw query reached the wz queryable but its value was not the getter's \
         {GET_PAYLOAD:?}; values: {:?}",
        run.values
            .iter()
            .map(|v| v.iter().take(32).copied().collect::<Vec<u8>>())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        (run.values_in_shm, run.data_segment_maps),
        (0, 0),
        "a value of the raw control was handed up as shared memory, or a segment was mapped for it"
    );
}

/// A node that follows upstream reads the shared-memory VALUE of a QUERY: the
/// getter puts its value in a buffer of its own provider, the router relays the
/// query to wz with the value as a list of slices after the shared-memory marker,
/// and the wz queryable is handed the value as that shared memory.
///
/// The extension that carries the value declares a length that is not the length
/// it has (see [`shm_value_extension_overruns_its_frame`]), and this leg asserts
/// that it still does, because that is the premise: a fixture that stopped sending
/// it would pass without reading anything. R3045 made the query's chain read the
/// value as upstream does, by its structure and not by the length in front of it.
/// Until then the generated chain trusted the length, read past the frame and
/// reported `NeedMoreBytes`, and the session ended: its last frames were the
/// router's OAM frame, then `ParseError(Codec(NeedMoreBytes))`, then the link lost. The raw control above, the same getter and router and
/// queryable with wz not offering shared memory, delivered the value throughout.
// wz-proves: transport-shm zenoh->wz
#[test]
#[ignore = "binary-dep e2e (ZENOHD_SHM=1 build-zenohd.sh: z_get_shm); Layer Z runs via --ignored"]
fn zenohd_shm_get_value_reaches_a_wz_queryable_through_shared_memory() {
    let Some(run) = shm_get_to_wz_queryable(true) else {
        return;
    };
    assert!(
        run.negotiated,
        "wz and the router must have negotiated SHM, or this leg proves nothing:\n{}",
        run.router_log
    );
    assert!(
        run.value_extension_overruns,
        "the last frame the router sent wz no longer carries a shared-memory value extension \
         whose declared length overruns the frame, so this leg no longer exercises the shape \
         it is for; link lost: {}\n--- getter ---\n{}\n--- router ---\n{}",
        run.link_lost, run.getter_log, run.router_log
    );
    assert!(
        !run.link_lost,
        "the wz session lost its link under the scenario:\n--- getter ---\n{}\n--- router ---\n{}",
        run.getter_log, run.router_log
    );
    assert!(
        run.queries_seen > 0,
        "no query reached the wz queryable:\n--- getter ---\n{}\n--- router ---\n{}",
        run.getter_log,
        run.router_log
    );
    assert!(
        run.values
            .iter()
            .any(|v| v.starts_with(GET_PAYLOAD.as_bytes())),
        "a query reached the wz queryable but its value was not the getter's {GET_PAYLOAD:?}; \
         values: {:?}",
        run.values
            .iter()
            .map(|v| v.iter().take(32).copied().collect::<Vec<u8>>())
            .collect::<Vec<_>>()
    );
    assert!(
        run.values_in_shm >= 1 && run.data_segment_maps >= 1,
        "the value arrived but {} value(s) came as shared memory, with {} segment(s) mapped, so it \
         did not cross as shared memory:\n{}",
        run.values_in_shm,
        run.data_segment_maps,
        run.router_log
    );
}
