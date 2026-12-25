// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// R2995 (open-debt 852) -- this file is gated on the FEATURE alone. R2973 had to
// add `unix` because every pair here was an `openpty` pair (`SerialStream::pair`,
// `#[cfg(unix)]` in tokio-serial), which Windows does not have, so a Windows runner
// compiled the serial link and executed none of it. The session tests below are now
// written once over any `SerialByteStream` and instantiated twice: over an in-memory
// duplex on EVERY host, and over an `openpty` pair where there is one. What still
// needs a real tty -- binding a listener to a device PATH, the retained-device
// second link, the accept-side buffer clear -- carries `#[cfg(unix)]` on the test
// itself, which is where that fact belongs.
//
// Item 856 -- what opens a pty by its DEVICE PATH is further gated off macOS:
// `#[cfg(all(unix, not(target_os = "macos")))]`. serialport 4.9.0's macOS
// `set_termios` issues the `IOSSIOSPEED` ioctl whenever the
// baud rate is above zero, and a pty answers it with `ENOTTY` ("Not a
// typewriter"); the crate's own documentation says a macOS pty has to be opened
// with baud 0. wz cannot hand it 0: the locator refuses `baudrate=0` because
// zenoh-pico's `_z_serial_parse_u32` does. Upstream opens with
// `z-serial-0.3.1` @ `tokio_serial::new(port.clone(), baud_rate).open_native_async()?`,
// the same call, so a macOS pty is refused there as well and the refusal is
// parity, not a defect; a real macOS tty takes the speed ioctl. The macOS leg
// still runs the memory arm, the pair-based pty arm (which opens no path) and the
// listener-bind test that opens no device. What it cannot run is `open_serial_device`
// on a macOS tty: no hosted runner has one, so that path is unwitnessed there.
#![cfg(feature = "transport-link-serial")]

//! R311nv — wz<->wz SERIAL link end-to-end, over an in-memory pair on every host
//! and over a PTY pair on a Unix.
//!
//! The proof that the R311nt 2-layer SERIAL split composes into a working
//! transport: the transport-agnostic framing/handshake/locator LOGIC
//! (`wz_session_core::serial_link`) driven by the host tty BACKEND
//! (`wz_runtime_tokio::serial_pipeline`) carries a full wz<->wz session
//! over a serial pair, with NO network socket involved. The PTY arm is a real
//! `openpty` serial pair; the memory arm (R2995) is the same machinery with no
//! device under it, which is what a host without a tty pair can run.
//!
//! Two phases, mirroring zenoh-pico's serial link:
//!
//! 1. **Serial-link handshake** — each end drives
//!    `drive_serial_handshake` to Connected (Initiator sends INIT, Responder
//!    replies INIT|ACK). This is the link-level handshake that runs BEFORE
//!    the zenoh transport (`_z_connect_serial`), absent on TCP/UDP.
//! 2. **Zenoh transport + data** — the handshaked ends wrap as
//!    `DialedLink::Serial` and run the SAME `initiate_and_open_session` /
//!    `accept_and_open_session` path as TCP to Established, then a Push from
//!    the initiator is delivered byte-exact to a subscriber on the acceptor.
//!    The only serial-specific machinery is the COBS framing inside the
//!    drivers; the session FSM is transport-uniform.
//!
//! Non-flaky by construction: a PTY pair is `cfmakeraw` (serialport
//! `TTYPort::pair`, so no line-discipline byte mangling) and a memory pair is
//! lossless, and both ends are immediately readable/writable, so the handshake
//! never hits the RESET throttle/retry path — there is no retry timing to race.
//! The handshake is bounded by a `timeout` and the transport open by an
//! iteration cap so any regression fails fast instead of hanging.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::DuplexStream;
#[cfg(all(unix, not(target_os = "macos")))]
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(unix)]
use tokio_serial::SerialStream;

use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
#[cfg(all(unix, not(target_os = "macos")))]
use wz_runtime_tokio::serial_pipeline::wire_serial_stream;
use wz_runtime_tokio::serial_pipeline::{drive_serial_handshake, SerialByteStream, SerialPort};
use wz_runtime_tokio::session::{PublishOptions, TokioSession};
use wz_runtime_tokio::session_glue::{drive_session_until_terminal, DriverOutcome, IterationEvent};
use wz_runtime_tokio::session_open::{
    accept_and_open_session, bind_locator, initiate_and_open_session, AcceptConfig, BoundListener,
    DialedLink, OpenedSession, DEFAULT_OPEN_TICK_MS,
};
#[cfg(all(unix, not(target_os = "macos")))]
use wz_runtime_tokio::session_open::{accept_endpoint, AcceptedLink, AcceptedPeer};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::locator::{
    parse_any_locator, AnyLocator, SerialEndpoint, SerialOptions, SerialTarget,
};
use wz_session_core::serial_link::SerialRole;
#[cfg(all(unix, not(target_os = "macos")))]
use wz_session_core::serial_link::{encode_frame, SERIAL_FLAG_ACK, SERIAL_FLAG_INIT};
use wz_session_core::session_timeouts::SessionTimeouts;

/// The endpoint a wired test link stands in for — neither a pty pair nor a memory
/// pair exposes a device name, so the address is supplied the way the real dial
/// path supplies the one it parsed out of the locator.
fn link_endpoint() -> SerialEndpoint {
    SerialEndpoint {
        target: SerialTarget::Device("/dev/wz-test-link".to_string()),
        baudrate: 115_200,
        options: SerialOptions::default(),
        qos: None,
    }
}

/// Two connected ends of an in-memory serial link — what a host with no tty pair
/// runs these witnesses over.
fn memory_pair() -> (DuplexStream, DuplexStream) {
    tokio::io::duplex(64 * 1024)
}

const ITER_CAP: usize = 4096;
/// The wall-clock bound on the transport open. `ITER_CAP` bounds the open's loop
/// by iterations, and an open that waits on bytes a device never delivers makes no
/// iterations, so it is not a bound on time. A hosted macOS run stood in a
/// pair-based test for over a minute with the 5 s handshake bound unreached; which
/// phase it stood in was not observed. This bound makes the next stall in the open
/// fail by name instead of waiting for the leg's deadline.
const OPEN_BOUND: Duration = Duration::from_secs(20);
/// How long a wait for an outcome may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(10);
const KEYEXPR: &str = "demo/serial";

/// Say, on stderr, which phase of a session test has just been reached.
///
/// The hosted macOS leg runs these with `--nocapture` and kills a test that has
/// not finished in 240 s, and a stalled pair-based test left only its name as
/// evidence: neither the 5 s handshake bound nor the 20 s open bound fired, so
/// the stall is a call that never returns to the runtime. The last line of this
/// kind in the log names the phase it stood in. It writes through `eprintln!`,
/// which is unbuffered, so a killed process has still said it.
fn phase(label: &str, what: &str) {
    eprintln!("serial_link_e2e[{label}]: {what}");
}

/// One end of an `openpty` pair, with the device's drain taken out.
///
/// A flush on a serial stream is `tcdrain` (`mio-serial`'s `Write::flush`, which
/// `tokio-serial`'s `poll_flush` calls from inside the poll). On a real device it
/// returns when the bytes have left the transmitter. A pty has no transmitter, and
/// on macOS the pair shares ONE tty queue: `tcdrain` on either end returns only
/// when the queue is empty, and the queue holds what the OTHER end wrote and has not
/// yet read. The link handshake has the two ends write and flush at the same time
/// (INIT, and the reply to it), so each end's drain waits on a read the other, also
/// draining, cannot make. The hosted macOS leg showed it twice, in the sample of the
/// stalled process: first one thread in `tcdrain` under a `join!` of both ends, then,
/// with each end on a task of its own, BOTH workers in `tcdrain`.
///
/// So the pty arm models what a pty is, a byte pipe with termios, and leaves the
/// drain to the devices that have something to drain. What the arm still proves is
/// the part that is wz's: the non-blocking fd, the raw termios `pair()` sets, the
/// buffer clear, and the link and session logic over them. Upstream's serial link
/// flushes from async code the same way (`z-serial-0.3.1` @ `self.serial.flush().await?;`),
/// so the product is at parity, and a real tty does not couple its ends.
#[cfg(unix)]
struct Undrained<S>(S);

#[cfg(unix)]
impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Undrained<S> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

#[cfg(unix)]
impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Undrained<S> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        std::pin::Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        // `tokio-serial`'s shutdown is a flush, so it drains too.
        std::task::Poll::Ready(Ok(()))
    }
}

#[cfg(unix)]
impl<S: SerialByteStream> SerialByteStream for Undrained<S> {
    fn take_received(&mut self) -> io::Result<Vec<u8>> {
        self.0.take_received()
    }

    fn clear_unsent(&self) -> io::Result<()> {
        self.0.clear_unsent()
    }
}

/// A connected `openpty` pair whose ends do not drain; see [`Undrained`].
#[cfg(unix)]
fn undrained_pty_pair() -> (Undrained<SerialStream>, Undrained<SerialStream>) {
    let (a, b) = SerialStream::pair().expect("openpty serial pair");
    (Undrained(a), Undrained(b))
}

/// Hand back a task's output, or end this test with the task's own panic.
fn finished<T>(joined: Result<T, tokio::task::JoinError>) -> T {
    match joined {
        Ok(output) => output,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(e) => panic!("an end's task did not run to completion: {e}"),
    }
}

/// Run two futures, each on a task of its own, and return both outputs.
///
/// The two ends of a serial pair must not share a polling thread. A flush on a
/// serial stream is `tcdrain`, which blocks its thread inside the poll (see
/// [`Undrained`] for why a pty's drain waits on the other end). Two futures under
/// one `join!` are polled by one thread, so the end that flushes first blocks the
/// thread its peer would be read on: the hosted macOS leg stood in exactly that
/// call (`tcdrain` -> `ioctl`, every one of a five-second sample's frames) with
/// the 5 s handshake bound unreached, because a timeout that shares the blocked
/// thread cannot fire. With each end on a task of its own that bound CAN fire, and
/// a stall in one end no longer hides which one it is.
///
/// Its two ends are two processes in real use, and each has a thread of its own;
/// the test gives each end the thread a process would have. Spawning did not by
/// itself clear the macOS stall (the drain deadlocks across threads too), which is
/// what [`Undrained`] is for; both are kept because they answer different faults.
async fn on_own_tasks<A, B>(a: A, b: B) -> (A::Output, B::Output)
where
    A: std::future::Future + Send + 'static,
    A::Output: Send + 'static,
    B: std::future::Future + Send + 'static,
    B::Output: Send + 'static,
{
    let (a, b) = tokio::join!(tokio::spawn(a), tokio::spawn(b));
    (finished(a), finished(b))
}

/// Phase 1: the serial-LINK handshake on both ends over the whole stream, BEFORE
/// the zenoh transport. Initiator sends INIT, Responder replies INIT|ACK; both
/// must reach Connected. Bounded so a handshake regression fails fast, and the
/// bound can fire because the ends run on tasks of their own
/// ([`on_own_tasks`]). Returns the streams, handshaked.
async fn link_handshake<I, A>(mut end_init: I, mut end_acc: A) -> (I, A)
where
    I: SerialByteStream,
    A: SerialByteStream,
{
    let ((hs_init, end_init), (hs_acc, end_acc)) = tokio::time::timeout(
        Duration::from_secs(5),
        on_own_tasks(
            async move {
                let r = drive_serial_handshake(&mut end_init, SerialRole::Initiator).await;
                (r, end_init)
            },
            async move {
                let r = drive_serial_handshake(&mut end_acc, SerialRole::Responder).await;
                (r, end_acc)
            },
        ),
    )
    .await
    .expect("serial link handshake completes within 5s");
    hs_init.expect("initiator link handshake reaches Connected");
    hs_acc.expect("responder link handshake reaches Connected");
    (end_init, end_acc)
}

/// Phase 2: the zenoh transport open over the handshaked serial links, the two
/// ends concurrent (the 4-way handshake needs both progressing) and each on a
/// task of its own. Uniform with TCP: the serial framing lives entirely inside
/// the wired drivers. Returns `(acceptor, initiator)`.
async fn open_sessions<I, A>(end_init: I, end_acc: A) -> (OpenedSession, OpenedSession)
where
    I: SerialByteStream,
    A: SerialByteStream,
{
    let acc_open = async move {
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into(); // distinct from the initiator
        accept_and_open_session(
            DialedLink::Serial {
                stream: SerialPort::dialled(end_acc),
                endpoint: link_endpoint(),
            },
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established over serial")
    };
    let init_open = async move {
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        initiate_and_open_session(
            DialedLink::Serial {
                stream: SerialPort::dialled(end_init),
                endpoint: link_endpoint(),
            },
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established over serial")
    };
    tokio::time::timeout(OPEN_BOUND, on_own_tasks(acc_open, init_open))
        .await
        .expect("both ends reach Established within the bound")
}

/// Drive one opened session on a task of its own until it ends.
///
/// The session moves in WHOLE. `let mut opened = opened;` is what makes the
/// capture whole: Rust 2021 closure capture is per field, so a body that only
/// named `opened.inbound`, `.actions`, `.engine` and `.clock` would take those
/// four and leave `opened.writer_handle` behind to be dropped when this function
/// returned. Dropping that token seals the writer's queue
/// ([`OpenedSession::writer_handle`], R2423), and the session would end before
/// its first byte.
fn drive_on_own_task<F>(
    opened: OpenedSession,
    on_event: F,
) -> tokio::task::JoinHandle<DriverOutcome>
where
    F: for<'e, 'f> FnMut(IterationEvent<'e, 'f>) + Send + 'static,
{
    let timeouts = SessionTimeouts::spec_defaults();
    tokio::spawn(async move {
        let mut opened = opened;
        drive_session_until_terminal(
            &mut opened.inbound,
            &opened.actions,
            &mut opened.engine,
            None,
            &opened.clock,
            &timeouts,
            on_event,
        )
        .await
    })
}

/// The last few poll outcomes one drive loop produced, so a delivery that never
/// comes says what each end last saw (a reassembly dropped, a link lost, or nothing
/// at all) rather than only that the wait ran out. Bounded: a healthy run makes
/// thousands, and the question is always what the last ones were.
#[derive(Clone, Default)]
struct PollTrace(Arc<std::sync::Mutex<std::collections::VecDeque<String>>>);

impl PollTrace {
    const DEPTH: usize = 8;

    fn note(&self, event: &IterationEvent<'_, '_>) {
        if let IterationEvent::Poll(outcome) = event {
            let mut tail = self.0.lock().expect("poll trace");
            if tail.len() == Self::DEPTH {
                tail.pop_front();
            }
            tail.push_back(format!("{outcome:?}"));
        }
    }

    fn render(&self) -> String {
        let tail = self.0.lock().expect("poll trace");
        if tail.is_empty() {
            String::from("(none: the loop never polled)")
        } else {
            tail.iter().cloned().collect::<Vec<_>>().join("\n  ")
        }
    }
}

/// Both ends' traces, as the tail of a failed wait's message.
fn render_traces(acceptor: &PollTrace, initiator: &PollTrace) -> String {
    format!(
        ".\nThe acceptor's last poll outcomes, oldest first:\n  {}\n\
         The initiator's last poll outcomes, oldest first:\n  {}",
        acceptor.render(),
        initiator.render()
    )
}

/// A Push published over a wz<->wz serial link reaches the peer's subscriber
/// byte-exact. The body is generic over the stream so it is instantiated over a
/// memory pair on every host and over a pty pair on a Unix.
async fn wz_to_wz_handshakes_and_delivers_push_over(
    label: &str,
    end_init: impl SerialByteStream,
    end_acc: impl SerialByteStream,
) {
    let payload: Vec<u8> = b"serial-push-byte-exact".to_vec();
    phase(label, "streams in hand, link handshake next");

    let (end_init, end_acc) = link_handshake(end_init, end_acc).await;
    phase(label, "link handshake done, transport open next");

    let (opened_acc, opened_init) = open_sessions(end_init, end_acc).await;
    phase(label, "transport open done, drives and publish next");

    // ── Subscriber on the acceptor's observer; asserts the delivered payload
    //    byte-for-byte.
    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expect = payload.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(
                    sample.payload,
                    &expect[..],
                    "the serial-delivered Push payload matches byte-for-byte"
                );
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    // ── Publisher on the initiator side (fresh observer — no local
    //    subscriber, so the proof is the remote serial delivery).
    let publisher = TokioSession::new(
        opened_init.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(opened_init.clock),
    );

    // Both sides driven continuously so steady state persists across the
    // publish + delivery, each on a task of its own ([`on_own_tasks`] says why);
    // they are ended once the scenario observes the delivery.
    let acc_trace = PollTrace::default();
    let init_trace = PollTrace::default();
    let mut drive_acc = drive_on_own_task(opened_acc, {
        let trace = acc_trace.clone();
        move |event| {
            trace.note(&event);
            observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
        }
    });
    let mut drive_init = drive_on_own_task(opened_init, {
        let trace = init_trace.clone();
        move |event| trace.note(&event)
    });

    let fired_probe = fired.clone();
    let scenario = async move {
        // Both sessions are established and their drives run beside this: what the
        // publish sends waits in the link until the acceptor's drive reads it, so
        // nothing is waited for first.
        phase(label, "publishing");
        let delivered = publisher
            .publish(KEYEXPR, &payload, PublishOptions::put())
            .expect("serial publish builds and routes through the send seam");
        assert_eq!(delivered, 0, "no local subscriber on the publisher side");
        phase(label, "published, waiting for the subscriber");
        let stall = tokio::time::Instant::now() + STALL;
        while fired_probe.load(Ordering::SeqCst) == 0 {
            assert!(
                tokio::time::Instant::now() < stall,
                "stalled waiting for the subscriber to fire{}",
                render_traces(&acc_trace, &init_trace)
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };

    tokio::select! {
        ended = &mut drive_acc => panic!("acceptor drive loop ended unexpectedly: {:?}", finished(ended)),
        ended = &mut drive_init => panic!("initiator drive loop ended unexpectedly: {:?}", finished(ended)),
        _ = scenario => {}
    }
    drive_acc.abort();
    drive_init.abort();
    phase(label, "delivered, test body done");

    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "exactly one Push delivered over the serial link"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wz_to_wz_over_serial_memory_handshakes_and_delivers_push() {
    let (end_init, end_acc) = memory_pair();
    wz_to_wz_handshakes_and_delivers_push_over("memory", end_init, end_acc).await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wz_to_wz_over_serial_pty_handshakes_and_delivers_push() {
    // ── A connected async serial pair (two ends of one openpty link).
    phase("pty", "opening the pair");
    let (end_init, end_acc) = undrained_pty_pair();
    phase("pty", "pair opened");
    wz_to_wz_handshakes_and_delivers_push_over("pty", end_init, end_acc).await;
    phase("pty", "the session test returned, the runtime drops next");
}

/// R311nw — an oversize Put (> `SERIAL_MTU`) published over the wz<->wz
/// serial link FRAGMENTS at the transport layer to chunks the serial frame
/// can carry, and the peer REASSEMBLES them into exactly one byte-exact
/// Sample, as the cooperative engine's `tests::namespace` holds over TCP.
///
/// The fragmentation precondition here is LINK-driven, not
/// batch-negotiated: both ends advertise the default (65535) batch, so
/// WITHOUT the `link_mtu` cap the negotiated TX budget would be 65535 and
/// the ~4 KB Put would emit as ONE frame that
/// `SerialWriteDriver::send_blocking` can only DROP (> SERIAL_MTU). The
/// test asserts `negotiated_batch_mtu() == SERIAL_MTU` up front — the cap
/// active, the false-positive guard — so a regression that dropped the
/// link bound fails the assert rather than silently losing the delivery.
///
/// Both sides are driven continuously (`None`) so the RX reassembly pool
/// persists across the fragment chain's arrivals; `select!` drops the
/// drives once the scenario observes the delivery. Requires
/// `transport-fragmentation` (the session-layer split + the reassembly
/// pool); the file's `transport-link-serial` gate provides the serial
/// backend.
#[cfg(feature = "transport-fragmentation")]
async fn wz_to_wz_fragments_and_reassembles_an_oversize_put_over(
    end_init: impl SerialByteStream,
    end_acc: impl SerialByteStream,
) {
    use wz_session_core::serial_link::SERIAL_MTU;

    // A payload several serial frames long (4 KB > the 1500 SERIAL_MTU),
    // deterministic so the byte-exact reassembly check is reproducible.
    let payload: Vec<u8> = (0..4096u32).map(|i| i.wrapping_mul(31) as u8).collect();
    assert!(
        payload.len() > SERIAL_MTU,
        "payload must exceed one serial frame to force fragmentation"
    );

    // ── Phase 1: serial-LINK handshake on both ends; Phase 2: the zenoh
    //    transport open over the handshaked serial links.
    let (end_init, end_acc) = link_handshake(end_init, end_acc).await;
    let (opened_acc, opened_init) = open_sessions(end_init, end_acc).await;

    // ── Fragmentation precondition, asserted BY CONSTRUCTION (R311nw): the
    //    serial link MTU caps the negotiated TX budget to SERIAL_MTU even
    //    though both peers advertised the 65535 default. The publisher side
    //    is the load-bearing one (it decides the split); the acceptor is
    //    asserted for negotiation symmetry. Without the link cap this would
    //    be 65535 and the ~4 KB Put would emit as one dropped frame — a
    //    false positive this assert forecloses.
    assert_eq!(
        opened_init.actions.negotiated_batch_mtu(),
        SERIAL_MTU,
        "publisher TX budget must cap to the serial link MTU so the oversize Put fragments"
    );
    assert_eq!(
        opened_acc.actions.negotiated_batch_mtu(),
        SERIAL_MTU,
        "acceptor TX budget caps to the same serial link MTU (symmetry)"
    );

    // ── Subscriber on the acceptor's observer; asserts the reassembled
    //    payload byte-for-byte.
    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expect = payload.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(
                    sample.payload,
                    &expect[..],
                    "the reassembled serial payload matches the oversize Put byte-for-byte"
                );
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    // ── Publisher on the initiator side (fresh observer — no local
    //    subscriber, so the proof is the remote fragment chain over serial).
    let publisher = TokioSession::new(
        opened_init.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(opened_init.clock),
    );

    let acc_trace = PollTrace::default();
    let init_trace = PollTrace::default();
    let mut drive_acc = drive_on_own_task(opened_acc, {
        let trace = acc_trace.clone();
        move |event| {
            trace.note(&event);
            observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
        }
    });
    let mut drive_init = drive_on_own_task(opened_init, {
        let trace = init_trace.clone();
        move |event| trace.note(&event)
    });

    let fired_probe = fired.clone();
    let scenario = async move {
        // Both sessions are established and their drives run beside this: what the
        // publish sends waits in the link until the acceptor's drive reads it, so
        // nothing is waited for first.
        let delivered = publisher
            .publish(KEYEXPR, &payload, PublishOptions::put())
            .expect("oversize serial publish builds and routes through the send seam");
        assert_eq!(delivered, 0, "no local subscriber on the publisher side");
        let stall = tokio::time::Instant::now() + STALL;
        while fired_probe.load(Ordering::SeqCst) == 0 {
            assert!(
                tokio::time::Instant::now() < stall,
                "stalled waiting for the subscriber to fire{}",
                render_traces(&acc_trace, &init_trace)
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };

    tokio::select! {
        ended = &mut drive_acc => panic!("acceptor drive loop ended unexpectedly: {:?}", finished(ended)),
        ended = &mut drive_init => panic!("initiator drive loop ended unexpectedly: {:?}", finished(ended)),
        _ = scenario => {}
    }
    drive_acc.abort();
    drive_init.abort();

    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "exactly one reassembled delivery from the oversize fragmented serial Put"
    );
}

#[cfg(feature = "transport-fragmentation")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wz_to_wz_over_serial_memory_fragments_and_reassembles_oversize_put() {
    let (end_init, end_acc) = memory_pair();
    wz_to_wz_fragments_and_reassembles_an_oversize_put_over(end_init, end_acc).await;
}

#[cfg(all(feature = "transport-fragmentation", unix))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wz_to_wz_over_serial_pty_fragments_and_reassembles_oversize_put() {
    let (end_init, end_acc) = undrained_pty_pair();
    wz_to_wz_fragments_and_reassembles_an_oversize_put_over(end_init, end_acc).await;
}

// ─────────────────────────────────────────────────────────────────────────────
// R311y805 — the ACCEPT SEAM slice. Everything above hand-composes
// `DialedLink::Serial` from a connected pair, which proves the serial
// TRANSPORT and says nothing about whether a `serial/...` LISTEN STRING reaches
// it. Until this round it did not: `bind_locator`'s `AnyLocator::Serial` arm was
// a typed `Unsupported`, so the serial accept had no production caller and the
// only way to a serial acceptor was to build the link by hand — which is exactly
// what the tests above, and the pico interop witness, did.
//
// These four bind through the PRODUCTION seam (`bind_locator` / `accept_endpoint`),
// so each one fails if the arm is removed.
//
// R2995 — all but the first need a REAL device: they bind a listener to a tty
// PATH and the accept opens it, so they run where an `openpty` pair exists. The
// first opens nothing, so it runs on every host.
// ─────────────────────────────────────────────────────────────────────────────

/// One PTY pair reduced to what an accept test needs: the master (the PEER's
/// end of the wire) and the slave's device PATH (what goes into the locator).
///
/// The slave handle is RETAINED and never read. Retained because a master read
/// fails `EIO` the moment the pty's last slave fd closes, and the seam opens its
/// own slave fd only later; never read because two fds on one pts share an input
/// queue, so a keepalive that read would steal the seam's bytes. Same shape as
/// `wz-integration-tests`' pico serial witness, which learned it first. That
/// shared queue is also what the tests ask how much the device holds
/// ([`queued`]): asking leaves the bytes where they are.
#[cfg(all(unix, not(target_os = "macos")))]
struct PtyEnd {
    master: SerialStream,
    path: String,
    slave: SerialStream,
}

#[cfg(all(unix, not(target_os = "macos")))]
fn pty_end() -> PtyEnd {
    let (master, slave) = SerialStream::pair().expect("openpty serial pair");
    let path = tokio_serial::SerialPort::name(&slave).expect("pty slave has a device path");
    PtyEnd {
        master,
        path,
        slave,
    }
}

/// How many bytes the device's input queue holds now, the queue every fd on the
/// pts reads from.
#[cfg(all(unix, not(target_os = "macos")))]
fn queued(end: &PtyEnd) -> usize {
    tokio_serial::SerialPort::bytes_to_read(&end.slave)
        .expect("the pts says how much its input queue holds") as usize
}

/// Wait until the device's input queue holds `len` bytes more than `before`: what
/// the peer wrote has passed the pty's line discipline, where an accept's flush
/// reads it. A pty moves what its master writes to the slave on a kernel worker,
/// so a write that has returned is not yet that event.
#[cfg(all(unix, not(target_os = "macos")))]
async fn reaches_the_device(end: &PtyEnd, before: usize, len: usize) {
    let stall = tokio::time::Instant::now() + STALL;
    while queued(end) < before + len {
        assert!(
            tokio::time::Instant::now() < stall,
            "stalled waiting for {len} written byte(s) to reach the device"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// The peer writes `MARKER` and the accepted stream's next bytes must be exactly
/// it: a stale byte anywhere between the wire and the stream would be read first.
#[cfg(all(unix, not(target_os = "macos")))]
async fn next_read_is_the_marker(master: &mut SerialStream, stream: &mut SerialPort) {
    const MARKER: &[u8] = b"after-the-accept";
    master
        .write_all(MARKER)
        .await
        .expect("the peer writes the marker");
    master.flush().await.expect("the marker reaches the wire");
    let mut got = [0u8; MARKER.len()];
    tokio::time::timeout(STALL, stream.stream_mut().read_exact(&mut got))
        .await
        .expect("stalled waiting for the marker")
        .expect("the accepted device reads the marker");
    assert_eq!(
        &got[..],
        MARKER,
        "the accepted stream must read the peer's next bytes first, not stale ones"
    );
}

/// A `serial/...` LISTEN binds without touching the device, and addresses by tty.
///
/// THE DISCRIMINATOR is the device that does not exist: binding it must still
/// succeed. That is what separates "the bind records an endpoint" (upstream's
/// shape — zenoh's `new_listener` creates no `ZSerial` either; its accept task
/// does, `io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `async fn new_listener(&self, endpoint: EndPoint) -> ZResult<Locator> {`)
/// from "the bind opens the
/// tty", which would `NotFound` here. It is also why the accept, not the bind, is
/// where a serial listen can fail.
///
/// The rest pins the accessors the new variant had to answer, each of which had a
/// wrong-but-plausible alternative: `local_addr` could have returned the `Ok` the
/// IP families do, `supports_mesh_multi_peer` the `true` every other variant now
/// returns, and `advertised_locator` the log word `"serial"` instead of a
/// dialable string. The last is checked by PARSING IT BACK, the R311y470 lesson:
/// an advertised locator is flooded to peers, so it has to survive wz's own
/// parser rather than merely look right.
#[tokio::test]
async fn serial_listen_binds_without_opening_the_device_and_addresses_by_tty() {
    let absent = "/dev/wz-no-such-tty-r311y805";
    let locator = format!("serial/{absent}#baudrate=115200");
    let parsed = parse_any_locator(&locator).expect("wz parses its own serial locator");
    let endpoint = match parsed {
        AnyLocator::Serial(ep) => ep,
        other => panic!("`serial/...` must classify as AnyLocator::Serial, got {other:?}"),
    };

    let listener = bind_locator(
        AnyLocator::Serial(endpoint.clone()),
        &AcceptConfig::default(),
    )
    .await
    .expect("a serial bind records the endpoint; it must not open the device");
    assert!(
        matches!(listener, BoundListener::Serial(_)),
        "a serial locator binds to the serial variant"
    );
    assert_eq!(listener.transport_name(), "serial");
    assert_eq!(
        listener
            .local_addr_display()
            .expect("serial address renders"),
        format!("{absent}#baudrate=115200"),
        "a serial listener addresses by DEVICE plus the `#baudrate=` tail that \
         makes the string parse back"
    );
    assert_eq!(
        listener
            .local_addr()
            .expect_err("a tty has no IP address")
            .kind(),
        io::ErrorKind::Unsupported,
        "the IP accessor is a typed Unsupported, as for the other non-IP families"
    );
    // R2723 — still `false`, and that is a STATEMENT now rather than a refusal.
    // One tty carries one peer AT A TIME, so a mesh caller holds a single face
    // off it and accepts the next once that peer has gone; the bind sites REPORT
    // the cadence instead of rejecting the listen, and the accept loop no longer
    // has an admission test at all. The value must stay `false` for exactly the
    // reason it always did — a widened predicate would answer `true` for every
    // variant and say nothing.
    assert!(
        !listener.supports_mesh_multi_peer(),
        "one tty carries one peer at a time: a serial listener is NOT mesh-capable, \
         and a mesh caller is told so rather than refused"
    );

    // The advertised string must survive wz's OWN parser and land back on the
    // SAME endpoint — an advertised locator is flooded to peers, so "looks like a
    // locator" is not the bar.
    let advertised = listener.advertised_locator(
        &listener
            .local_addr_display()
            .expect("serial address renders"),
    );
    assert_eq!(advertised, format!("serial/{absent}#baudrate=115200"));
    match parse_any_locator(&advertised).expect("the advertised serial locator re-parses") {
        AnyLocator::Serial(back) => assert_eq!(
            back, endpoint,
            "the advertised locator round-trips to the endpoint it was bound from"
        ),
        other => panic!("the advertised serial locator must classify back, got {other:?}"),
    }
}

/// The accept RETURNS before the peer has said anything — the deferral clause.
///
/// THE DISCRIMINATOR is the silent peer. An accept that does both (open + Responder
/// handshake in one call) is the obvious way to wire this arm, and it would HANG
/// here: the Responder half blocks until it reads `INIT`. So the assertion is not
/// "the accept works" but "the accept completes with a peer that has written
/// nothing", which only the split — tty open in `accept_raw`, handshake deferred
/// to `AcceptedLink::handshake` — can satisfy. That split is what keeps a serial
/// accept off the same cliff the tls/quic crypto is kept off.
///
/// It then pins the second half: the SAME accepted link, handed the handshake
/// once the peer does speak, completes into `DialedLink::Serial`. Without that
/// leg the test would pass on an accept that returned something unusable.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serial_accept_returns_before_the_peer_speaks_and_defers_the_link_handshake() {
    let mut end = pty_end();
    let locator = format!("serial/{}#baudrate=115200", end.path);
    let endpoint = match parse_any_locator(&locator).expect("locator parses") {
        AnyLocator::Serial(ep) => ep,
        other => panic!("expected AnyLocator::Serial, got {other:?}"),
    };
    let mut listener = bind_locator(AnyLocator::Serial(endpoint), &AcceptConfig::default())
        .await
        .expect("serial bind");

    // The peer is SILENT. A handshake-inline accept cannot return here.
    let (accepted, peer) = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the accept must not wait on the peer: the link handshake is deferred")
        .expect("opening the pty slave succeeds");
    assert_eq!(
        peer,
        AcceptedPeer::NonIp("serial"),
        "a tty open names no peer"
    );
    // R2723 — the accepted-side mesh predicate is GONE, and this assertion went
    // with it rather than being reworded: the loop no longer asks an accepted
    // link whether its acceptor is multi-peer, because a one-at-a-time acceptor
    // now feeds it like any other. The cadence is declared ONCE, at bind, and
    // `serial_listen_binds_without_opening_the_device_and_addresses_by_tty` is
    // where it is pinned.

    // Now let the peer speak, and run the DEFERRED half on that same link.
    let peer_side = async {
        drive_serial_handshake(&mut end.master, SerialRole::Initiator)
            .await
            .expect("peer initiator reaches Connected");
    };
    let wz_side = async {
        accepted
            .handshake()
            .await
            .expect("the deferred Responder handshake completes")
    };
    let (_, dialed) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(peer_side, wz_side)
    })
    .await
    .expect("the deferred handshake completes within 5s");
    assert!(
        matches!(dialed, DialedLink::Serial { .. }),
        "the accepted serial link completes into the same DialedLink the dial side produces"
    );
}

/// A bound tty yields one link AT A TIME: while that link is LIVE the accept
/// parks.
///
/// THE DISCRIMINATOR is the second accept's first poll. Three implementations are
/// distinguishable here and only one is right: re-opening the device returns
/// `Ok` (and would put a second reader on a live tty, splitting the byte
/// stream); returning `Err` re-arms the accept loop's `Step::Accepted(Err)`
/// throttle, which is the R311y382 F2 spin; parking does neither. The park is
/// the accept's first act, taken before anything it awaits, and the open and the
/// refusal are both made without an await, so one poll tells the three apart:
/// the second accept neither succeeds nor fails, it is pending.
///
/// This is the half of the old `..._yields_one_link_then_parks` that stays true.
/// The half that did NOT is its sibling below: parking while the link is live is
/// upstream's behaviour, parking after it has gone was wz having no way to tell
/// the two apart.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serial_listener_parks_while_its_link_is_live() {
    let end = pty_end();
    let locator = format!("serial/{}#baudrate=115200", end.path);
    let endpoint = match parse_any_locator(&locator).expect("locator parses") {
        AnyLocator::Serial(ep) => ep,
        other => panic!("expected AnyLocator::Serial, got {other:?}"),
    };
    let mut listener = bind_locator(AnyLocator::Serial(endpoint), &AcceptConfig::default())
        .await
        .expect("serial bind");

    // HELD, deliberately: the link stays alive across the second accept, which
    // is the whole condition under test.
    let _first = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the first accept completes")
        .expect("the first accept opens the device");

    let mut second = std::pin::pin!(listener.accept_raw());
    let parked = std::future::poll_fn(|cx| {
        std::task::Poll::Ready(std::future::Future::poll(second.as_mut(), cx).is_pending())
    })
    .await;
    assert!(
        parked,
        "the second accept must PARK while the first link is live: an Ok would mean \
         a second fd on the same tty, an Err would re-arm the accept loop's throttle"
    );
}

/// Bind a `serial/...` listen STRING through the production seam, asserting only
/// that it classified and bound.
#[cfg(all(unix, not(target_os = "macos")))]
async fn bind_serial_listen(locator: &str) -> BoundListener {
    let endpoint = match parse_any_locator(locator).expect("locator parses") {
        AnyLocator::Serial(ep) => ep,
        other => panic!("expected AnyLocator::Serial, got {other:?}"),
    };
    bind_locator(AnyLocator::Serial(endpoint), &AcceptConfig::default())
        .await
        .expect("a serial listen binds")
}

/// Whether the listener is holding an OPEN device past the link that used it.
///
/// Reached through the VARIANT rather than the concrete listener type: no other
/// `BoundListener` arm can answer this, because no other scheme's accept is a
/// local open.
#[cfg(all(unix, not(target_os = "macos")))]
fn retains_device(listener: &BoundListener) -> bool {
    match listener {
        BoundListener::Serial(l) => l.retains_device(),
        _ => panic!("a serial locator must bind to BoundListener::Serial"),
    }
}

/// Accept one link off `listener` and complete its DEFERRED handshake against
/// `peer` driven as the Initiator, yielding the parts a session would wire.
#[cfg(all(unix, not(target_os = "macos")))]
async fn accept_and_handshake(
    listener: &mut BoundListener,
    peer: &mut SerialStream,
) -> (SerialPort, SerialEndpoint) {
    let (accepted, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the accept completes")
        .expect("the accept yields a device");
    let (_, dialed) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            async {
                drive_serial_handshake(peer, SerialRole::Initiator)
                    .await
                    .expect("peer initiator reaches Connected");
            },
            async {
                accepted
                    .handshake()
                    .await
                    .expect("the deferred Responder handshake completes")
            },
        )
    })
    .await
    .expect("the deferred handshake completes within 5s");
    match dialed {
        DialedLink::Serial { stream, endpoint } => (stream, endpoint),
        _ => panic!("a serial accept completes into DialedLink::Serial"),
    }
}

/// Tear a serial link down the way a CLEAN session teardown does: wire it, drop
/// the read driver, release the last sender, and drain the writer task to
/// completion.
///
/// ⛔ THE WIRING IS NOT INCIDENTAL. An `AcceptedLink` that is merely dropped
/// never reaches [`wire_serial_stream`], so the stream is never split and neither
/// half has anywhere to come back FROM — a retain witness built on that path
/// would be green for a listener that retains nothing. The three retention arms
/// below therefore all tear down through here.
#[cfg(all(unix, not(target_os = "macos")))]
async fn wire_and_tear_down(port: SerialPort, endpoint: &SerialEndpoint) {
    let (inbound, outbound, handle) = wire_serial_stream(port, endpoint);
    drop(inbound); // the read half goes home; the guard frees the device
    drop(outbound); // the last sender goes, which seals the outbound queue
    handle.drain().await; // the writer task ends, and its half goes home
}

/// `release_on_close=false` is HONOURED — the listener keeps the OPEN device past
/// the link that used it — where R2722 refused the key at bind.
///
/// THE DISCRIMINATOR is `retains_device()` across the teardown, and it has to be
/// a property of the LISTENER rather than of the accept's return value: an accept
/// that quietly re-opened the tty would hand back an indistinguishable link, and
/// "accepted the string and re-opened anyway" is precisely what R2722 declined to
/// land as honouring the key. Upstream is the same read the other way round —
/// it re-creates the port only `if release_on_close`
/// (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `if release_on_close {`)
/// and drops it on close only `if self.release_on_close`
/// (@ `if self.release_on_close {`) — so the CONDITIONAL half is the re-open.
///
/// ANTI-VACUITY: a retained fd that no longer worked would satisfy the flag and
/// nothing else, so the second half carries a SECOND link over the retained
/// device and completes its handshake on it. Its sibling below is the control.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn serial_listen_honours_release_on_close_false_by_retaining_the_device() {
    let mut end = pty_end();
    let retained = format!("serial/{}#baudrate=115200;release_on_close=false", end.path);
    assert!(
        !match parse_any_locator(&retained).expect("locator parses") {
            AnyLocator::Serial(ep) => ep,
            other => panic!("expected AnyLocator::Serial, got {other:?}"),
        }
        .options
        .release_on_close,
        "the fixture locator must actually carry the non-default, or this arm is vacuous"
    );
    let mut listener = bind_serial_listen(&retained).await;
    assert!(
        !retains_device(&listener),
        "nothing is retained before a link has lived on the device"
    );

    let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
    wire_and_tear_down(port, &endpoint).await;
    assert!(
        retains_device(&listener),
        "release_on_close=false must keep the OPEN device past its link: that is \
         the key's entire observable effect"
    );

    // The retained device still carries a link, and the accept TAKES it rather
    // than leaving a copy behind for a second reader to appear on.
    let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
    assert!(
        !retains_device(&listener),
        "the accept must CONSUME the retained device"
    );
    wire_and_tear_down(port, &endpoint).await;
}

/// THE CONTROL for its sibling above: under the DEFAULT `release_on_close=true`
/// the same teardown retains NOTHING.
///
/// Without this arm a listener that retained UNCONDITIONALLY would pass the
/// sibling, and unconditional retention is the wrong behaviour rather than a
/// harmless surplus — upstream drops the port on close in exactly this case
/// (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `if self.release_on_close {`,
/// guarding `self.unset_port();`), and a device held by a listener nobody is
/// using is a tty no other process can open.
///
/// It then accepts AGAIN, because releasing the device must leave the listener
/// able to re-open it: that is the R2722 property this round must not have
/// broken, and a release that merely lost the port would fail here.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn serial_listen_releases_the_device_on_close_by_default() {
    let mut end = pty_end();
    let default = format!("serial/{}#baudrate=115200", end.path);
    assert!(
        match parse_any_locator(&default).expect("locator parses") {
            AnyLocator::Serial(ep) => ep,
            other => panic!("expected AnyLocator::Serial, got {other:?}"),
        }
        .options
        .release_on_close,
        "release_on_close defaults to true on both sides"
    );
    let mut listener = bind_serial_listen(&default).await;

    let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
    wire_and_tear_down(port, &endpoint).await;
    assert!(
        !retains_device(&listener),
        "the default key RELEASES the device on close; retaining it unconditionally \
         would hold a tty nothing is using"
    );

    let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
    wire_and_tear_down(port, &endpoint).await;
}

/// A serial accept CLEARS whatever the previous peer left on the wire.
///
/// THE DISCRIMINATOR is a read that must TIME OUT. The stale bytes are asserted
/// absent BY VALUE rather than by "the next handshake still worked", because
/// `SerialReadDriver`'s framer logs and resyncs past noise — a
/// handshake-completes assertion would be green whether or not anything was
/// cleared, which is the vacuity this file keeps catching in its own arms.
///
/// It runs under `release_on_close=false` on purpose: retention is the case where
/// those bytes can survive at all, because the fd is the same one. Under the
/// default the device is re-opened and the question does not arise — which is why
/// wz needed no clear before this round and needs one now. Upstream clears at the
/// same seam and unconditionally (`z-serial-0.3.1` @ `pub async fn accept(&mut self)`,
/// whose first act past the status check is `// Clear all buffers` / `self.clear()?`).
///
/// Open-debt 795 -- the clear is no longer a `tcflush` and keeps one frame, an `INIT`
/// (see the two arms after this one). Nothing on the wire here is an `INIT`, so this
/// arm still asserts that the whole stale tail is gone.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_serial_re_accept_clears_what_the_previous_peer_left_on_the_wire() {
    let mut end = pty_end();
    let retained = format!("serial/{}#baudrate=115200;release_on_close=false", end.path);
    let mut listener = bind_serial_listen(&retained).await;

    let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
    wire_and_tear_down(port, &endpoint).await;
    assert!(
        retains_device(&listener),
        "the clear is only a question on a RETAINED fd, so this arm is vacuous \
         unless the device was kept"
    );

    // The previous peer's tail: bytes on the wire after its link died, which the
    // next handshake would otherwise read as its own first bytes.
    const STALE: &[u8] = b"\x11\x22\x33-left-behind";
    let before = queued(&end);
    end.master
        .write_all(STALE)
        .await
        .expect("the departed peer writes its tail");
    end.master.flush().await.expect("the tail reaches the wire");
    reaches_the_device(&end, before, STALE.len()).await;

    let (accepted, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the re-accept completes")
        .expect("the re-accept yields the retained device");
    let mut port = match accepted {
        AcceptedLink::Serial { stream, .. } => stream,
        _ => panic!("a serial accept yields AcceptedLink::Serial"),
    };
    assert_eq!(
        queued(&end),
        0,
        "the accept must clear the wire, but the device still holds stale bytes"
    );
    next_read_is_the_marker(&mut end.master, &mut port).await;
}

/// Write one frame on the peer's end of the wire; its length in bytes.
#[cfg(all(unix, not(target_os = "macos")))]
async fn peer_writes_frame(master: &mut SerialStream, header: u8) -> usize {
    let frame = encode_frame(header, b"").expect("an empty-payload frame encodes");
    master
        .write_all(&frame)
        .await
        .expect("the peer writes a frame");
    master.flush().await.expect("the frame reaches the wire");
    frame.len()
}

/// Complete the responder handshake on an accepted link and check what the peer
/// hears back: exactly the INIT|ACK frame, which is also the proof that the INIT it
/// answered was the peer's and not something the accept made up.
#[cfg(all(unix, not(target_os = "macos")))]
async fn responder_answers_init_ack(
    accepted: AcceptedLink,
    master: &mut SerialStream,
) -> DialedLink {
    let dialed = tokio::time::timeout(Duration::from_secs(5), accepted.handshake())
        .await
        .expect(
            "the responder must answer an INIT that was on the wire before the accept: \
             the peer writes it once and never again, so a lost INIT is a dead link",
        )
        .expect("the deferred Responder handshake completes");
    assert!(
        matches!(dialed, DialedLink::Serial { .. }),
        "the accepted serial link completes into DialedLink::Serial"
    );
    let want = encode_frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, b"").expect("INIT|ACK encodes");
    let mut got = vec![0u8; want.len()];
    tokio::time::timeout(Duration::from_secs(5), master.read_exact(&mut got))
        .await
        .expect("the peer hears the reply within 5s")
        .expect("the peer reads the reply");
    assert_eq!(got, want, "the reply is the INIT|ACK frame");
    dialed
}

/// An INIT the peer wrote BEFORE the accept survives the accept's flush (item 795).
///
/// The peer is a serial-link Initiator, which writes its INIT once and then waits:
/// it re-sends only after a RESET, and a responder never sends one. So an INIT the
/// accept discards is not delayed, it is gone, and both ends then wait for ever.
/// That was measured on a hosted run, where the accept costs a millisecond against a
/// 20 s ceiling and the link still stood.
///
/// THE DISCRIMINATOR is the order: the INIT is on the device first (the test waits
/// until the device's queue holds it) and the accept second, so the test is the same
/// on every run.
/// Both device paths are covered because they reach the flush differently -- a fresh
/// open, and a device the listener kept past its previous link.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_serial_accept_keeps_an_init_that_was_on_the_wire_before_it() {
    for locator_tail in ["", ";release_on_close=false"] {
        let mut end = pty_end();
        let mut listener = bind_serial_listen(&format!(
            "serial/{}#baudrate=115200{locator_tail}",
            end.path
        ))
        .await;
        if !locator_tail.is_empty() {
            // The retained arm needs a device to retain: live a link, drop it.
            let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
            wire_and_tear_down(port, &endpoint).await;
            assert!(
                retains_device(&listener),
                "the retained arm is vacuous unless the device was kept"
            );
        }

        let before = queued(&end);
        let init = peer_writes_frame(&mut end.master, SERIAL_FLAG_INIT).await;
        reaches_the_device(&end, before, init).await;
        let (accepted, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
            .await
            .expect("the accept completes")
            .expect("the accept yields a device");
        responder_answers_init_ack(accepted, &mut end.master).await;
    }
}

/// An INIT written right behind stale bytes that no EOP closed is kept too (item 795).
///
/// A frame on the wire is `COBS(body) 0x00`: only its end is marked, so a fragment of
/// a frame the departed peer was sending and the INIT after it are ONE span, which
/// pico and upstream read to the EOP and drop on its CRC. The initiator writes its
/// INIT once and a responder never sends a RESET, so that INIT would be gone. The
/// accept's flush finds it inside the span; the steady-state reader is not involved.
///
/// THE DISCRIMINATOR is the fragment: with it removed the test is the sibling above,
/// and with the search removed the handshake times out waiting for an INIT that was
/// read and thrown away. Both device paths, as in the sibling.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_serial_accept_keeps_an_init_glued_to_an_unterminated_stale_fragment() {
    for locator_tail in ["", ";release_on_close=false"] {
        let mut end = pty_end();
        let mut listener = bind_serial_listen(&format!(
            "serial/{}#baudrate=115200{locator_tail}",
            end.path
        ))
        .await;
        if !locator_tail.is_empty() {
            let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
            wire_and_tear_down(port, &endpoint).await;
            assert!(
                retains_device(&listener),
                "the retained arm is vacuous unless the device was kept"
            );
        }

        const FRAGMENT: &[u8] = b"\x09\x22\x33\x44";
        let before = queued(&end);
        end.master
            .write_all(FRAGMENT)
            .await
            .expect("the line delivers a fragment no EOP closed");
        let init = peer_writes_frame(&mut end.master, SERIAL_FLAG_INIT).await;
        // The fragment and the INIT are one span on the device when the accept reads.
        reaches_the_device(&end, before, FRAGMENT.len() + init).await;
        let (accepted, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
            .await
            .expect("the accept completes")
            .expect("the accept yields a device");
        responder_answers_init_ack(accepted, &mut end.master).await;
    }
}

/// The flush asks the kernel what the device holds; it does not wait for the reactor
/// to say so (item 795).
///
/// THE DISCRIMINATOR is the runtime: one thread, and an accept with no await point
/// between opening the tty and flushing it. The reactor is only turned when the thread
/// yields, so at the flush the freshly opened fd has had no readiness recorded for it,
/// and a flush that went through the async read would take that for "the line is
/// quiet": it would discard nothing, and the stale frame below would reach the
/// handshake, which fails on it. (It cannot lose the INIT, which stays in the queue
/// now that nothing is `tcflush`ed; what a missed read costs is the stale bytes.) The
/// multi-thread arms above cannot tell: another worker may turn the reactor in time.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "current_thread")]
async fn a_serial_accept_flushes_a_fresh_device_without_the_reactor_having_turned() {
    let mut end = pty_end();
    let mut listener = bind_serial_listen(&format!("serial/{}#baudrate=115200", end.path)).await;
    let before = queued(&end);
    let stale = peer_writes_frame(&mut end.master, 0x00).await;
    let init = peer_writes_frame(&mut end.master, SERIAL_FLAG_INIT).await;
    // The listener has opened nothing yet, so this wait records no readiness for
    // the fd the accept opens.
    reaches_the_device(&end, before, stale + init).await;
    let (accepted, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the accept completes")
        .expect("the accept yields a device");
    responder_answers_init_ack(accepted, &mut end.master).await;
}

/// The flush still discards the stale bytes it exists to discard, in the same breath
/// as it keeps the INIT (item 795).
///
/// The wire carries, in this order: a data frame the departed peer sent after its
/// link died, a corrupt frame (bytes the line mangled, ended by an EOP), the new
/// peer's INIT, and one more data frame. A responder handed either data frame fails
/// its handshake, because `on_header` accepts only an INIT, so the handshake below
/// completes only if the stale frames were discarded and the INIT was not -- the
/// frame AFTER the INIT is what separates "keeps the INIT" from "keeps the last
/// frame". After it, nothing may be left to read: that the stale bytes are gone is
/// asserted by value, not by "the handshake worked".
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_serial_accept_discards_stale_frames_around_the_init_it_keeps() {
    let mut end = pty_end();
    let retained = format!("serial/{}#baudrate=115200;release_on_close=false", end.path);
    let mut listener = bind_serial_listen(&retained).await;
    let (port, endpoint) = accept_and_handshake(&mut listener, &mut end.master).await;
    wire_and_tear_down(port, &endpoint).await;
    assert!(retains_device(&listener), "stale bytes need a kept device");

    const MANGLED: &[u8] = b"\x11\x22\x33-mangled\x00";
    let before = queued(&end);
    let stale = peer_writes_frame(&mut end.master, 0x00).await;
    end.master
        .write_all(MANGLED)
        .await
        .expect("the line delivers a corrupt frame");
    let init = peer_writes_frame(&mut end.master, SERIAL_FLAG_INIT).await;
    let after = peer_writes_frame(&mut end.master, 0x00).await;
    reaches_the_device(&end, before, stale + MANGLED.len() + init + after).await;

    let (accepted, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the re-accept completes")
        .expect("the re-accept yields the retained device");
    let DialedLink::Serial { mut stream, .. } =
        responder_answers_init_ack(accepted, &mut end.master).await
    else {
        panic!("a serial accept completes into DialedLink::Serial");
    };
    assert_eq!(
        queued(&end),
        0,
        "the flush must discard the stale frames, but the device still holds bytes"
    );
    next_read_is_the_marker(&mut end.master, &mut stream).await;
}

/// ⛔ THE LISTENER SURVIVES ITS PEER. Once the accepted link is DROPPED, the same
/// listener accepts again.
///
/// This is the structure wz did not have: upstream's serial listener spins on an
/// `is_connected` flag its LINK clears on close
/// (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `while is_connected.load(Ordering::Acquire) {`,
/// cleared at `self.is_connected.store(false, Ordering::Release);` in the link's
/// `close`), so a tty listener serves peer after peer, one at a time. wz's
/// listener had a one-shot `armed` flag and NO feedback from the link at all, so
/// it could not distinguish "my peer is still here" from "my peer is gone" and
/// parked on both — which is also why `release_on_close` had nothing to express:
/// the key's entire observable effect is on the re-accept this test performs.
///
/// RED-FIRST: this arm fails before the liveness seam exists (the second accept
/// times out exactly as its sibling above asserts), and that failure is what says
/// the sibling was pinning a defect rather than a decision.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serial_listener_accepts_again_once_its_link_is_dropped() {
    let end = pty_end();
    let locator = format!("serial/{}#baudrate=115200", end.path);
    let endpoint = match parse_any_locator(&locator).expect("locator parses") {
        AnyLocator::Serial(ep) => ep,
        other => panic!("expected AnyLocator::Serial, got {other:?}"),
    };
    let mut listener = bind_locator(AnyLocator::Serial(endpoint), &AcceptConfig::default())
        .await
        .expect("serial bind");

    let first = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the first accept completes")
        .expect("the first accept opens the device");
    drop(first);

    let second = tokio::time::timeout(Duration::from_secs(5), listener.accept_raw())
        .await
        .expect("the second accept completes once the first link has dropped")
        .expect("the second accept yields a link");
    drop(second);
}

/// The whole capability, through the production `--listen` seam: a wz Acceptor
/// named by a `serial/...` STRING carries a session to Established and delivers a
/// Push byte-exact.
///
/// This is the round's headline claim and it is deliberately end-to-end rather
/// than seam-shaped: `accept_endpoint` is the entry point the demo's Acceptor
/// role and pico's `z_open(listen=..)` both use, so passing it a serial locator
/// is the thing a deployment does. Every hand-composed `DialedLink::Serial` in
/// this file passes with the seam arm removed; this one cannot.
///
/// The peer half is the pty MASTER driven as the serial-link Initiator, which is
/// the role pico is forced into (it implements only `_z_connect_serial` and never
/// emits `ACK`), so the direction under test is the one a foreign client
/// produces.
#[cfg(all(unix, not(target_os = "macos")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wz_acceptor_binds_a_serial_listen_string_and_delivers_a_push() {
    let payload: Vec<u8> = b"serial-listen-seam-byte-exact".to_vec();
    let mut end = pty_end();
    let listen = format!("serial/{}#baudrate=115200", end.path);

    // ── The wz Acceptor comes up from the LISTEN STRING alone, concurrently
    //    with the peer's Initiator handshake on the other end of the wire.
    let accept_cfg = AcceptConfig::default();
    let accept_side = accept_endpoint(&listen, &accept_cfg);
    let peer_side = async {
        drive_serial_handshake(&mut end.master, SerialRole::Initiator)
            .await
            .expect("peer initiator reaches Connected");
    };
    let (accepted, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(accept_side, peer_side)
    })
    .await
    .expect("listen + peer handshake complete within 10s");
    let accepted = accepted.expect("a serial listen string binds, accepts and handshakes");
    assert!(matches!(accepted, DialedLink::Serial { .. }));

    // ── Phase 2: the zenoh transport over the accepted link, the peer end
    //    wrapped the way the dial side would wrap it.
    let acc_open = async {
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into();
        accept_and_open_session(
            accepted,
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established over the serial listen")
    };
    let init_open = async {
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        initiate_and_open_session(
            DialedLink::Serial {
                stream: SerialPort::dialled(end.master),
                endpoint: link_endpoint(),
            },
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established over serial")
    };
    let (mut opened_acc, mut opened_init) =
        tokio::time::timeout(OPEN_BOUND, async { tokio::join!(acc_open, init_open) })
            .await
            .expect("both ends reach Established within the bound");

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expect = payload.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(
                    sample.payload,
                    &expect[..],
                    "the Push delivered over the LISTENED serial link matches byte-for-byte"
                );
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let publisher = TokioSession::new(
        opened_init.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(opened_init.clock),
    );

    let timeouts = SessionTimeouts::spec_defaults();
    let acc_trace = PollTrace::default();
    let init_trace = PollTrace::default();
    let drive_acc = drive_session_until_terminal(
        &mut opened_acc.inbound,
        &opened_acc.actions,
        &mut opened_acc.engine,
        None,
        &opened_acc.clock,
        &timeouts,
        {
            let (trace, observer) = (acc_trace.clone(), &mut observer);
            move |event| {
                trace.note(&event);
                observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
            }
        },
    );
    let drive_init = drive_session_until_terminal(
        &mut opened_init.inbound,
        &opened_init.actions,
        &mut opened_init.engine,
        None,
        &opened_init.clock,
        &timeouts,
        {
            let trace = init_trace.clone();
            move |event| trace.note(&event)
        },
    );

    let fired_probe = fired.clone();
    let scenario = async move {
        // Both sessions are established and their drives run beside this: what the
        // publish sends waits in the link until the acceptor's drive reads it, so
        // nothing is waited for first.
        let delivered = publisher
            .publish(KEYEXPR, &payload, PublishOptions::put())
            .expect("publish builds and routes through the send seam");
        assert_eq!(delivered, 0, "no local subscriber on the publisher side");
        let stall = tokio::time::Instant::now() + STALL;
        while fired_probe.load(Ordering::SeqCst) == 0 {
            assert!(
                tokio::time::Instant::now() < stall,
                "stalled waiting for the subscriber to fire{}",
                render_traces(&acc_trace, &init_trace)
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };

    tokio::select! {
        _ = drive_acc => panic!("acceptor drive loop ended unexpectedly"),
        _ = drive_init => panic!("initiator drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "exactly one Push delivered over the serial link the LISTEN STRING opened"
    );
}
