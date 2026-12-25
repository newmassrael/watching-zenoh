// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// One session test, written over any `SerialByteStream` and run over an in-memory pair on every
// host and over an `openpty` pair where there is one. Neither opens a device by its path: a macOS
// pty refuses the speed ioctl that open makes, there and upstream
// (`z-serial-0.3.1` @ `tokio_serial::new(port.clone(), baud_rate).open_native_async()?`). What a
// serial listener does with its line is held where the line is the test's
// (`wz-runtime-coop`'s `serial_link::links`).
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
#[cfg(unix)]
use tokio_serial::SerialStream;

use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::serial_pipeline::{drive_serial_handshake, SerialByteStream, SerialPort};
use wz_runtime_tokio::session::{PublishOptions, TokioSession};
use wz_runtime_tokio::session_glue::{drive_session_until_terminal, DriverOutcome, IterationEvent};
use wz_runtime_tokio::session_open::{
    accept_and_open_session, initiate_and_open_session, DialedLink, OpenedSession,
    DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::locator::{SerialEndpoint, SerialOptions, SerialTarget};
use wz_session_core::serial_link::SerialRole;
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
