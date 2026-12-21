# The last link rows and the callback offload on the cooperative engine

Status: design, 2026-12-08.

Four rows of `wz-capi-c` still select the tokio engine (`deploy/tokio_exit_ratchet.json`,
`activate`): `transport_serial`, `transport_vsock`, `transport_unixpipe` and
`rx-callback-offload` (`docs/design/tokio-engine-exit.md`, T4: "the Unix-socket and vsock links,
and zenoh-c's forwards to the existing WebSocket, serial and unixpipe drivers ... the callback
offload as a driver form"). This note is one page per row: what upstream 1.10.2 does, what wz has
on each engine today, the design, the hosts, the tests, and what is asked of the coordinator.
Upstream paths are relative to the zenoh checkout at the pinned version; `a @ b` cites the line of
`a` that holds `b`.

## 0. The shape every link row takes

`wz-capi-c`'s cooperative open (`src/session/coop_engine.rs`, `open_config`) builds the host's
links, lays the `tls/` channel over them, closes the set, and since the `ws/` row wraps it with
the WebSocket stack. A `ws/` link holds the host's own TCP stream, which the closed set's place
already holds, so that row needed no place of its own. A serial line, a FIFO pair and an AF_VSOCK
socket are other streams: the set is closed **placed in** a place that holds each of them beside
the host's sockets, as pico's open does (`crates/wz-capi-pico/src/session.rs`: `TtyPlace`,
`PipePlace`, `WrappedPlace` and `links.closed().placed_in::<BuildPlace>()`). So:

- the first of the three rows to land brings the place chain to `coop_engine.rs`
  (`type BuildPlace`, each link's stream a `wz_capi_coop::OneOf` variant under its feature);
- each row adds `host::With<Kind>` / `host::with_<kind>` beside `with_ws` (posix and Windows
  host modules), one `Links` layer under its feature, and its kind to `link_schemes`;
- each feature forwards weakly to the opener (`wz-runtime-posix?/<kind>`) and to the tokio
  engine's model (`wz-capi-core?/<feature>`), and leaves `tokio_only!` and the ratchet's
  `activate` for `forward` in the same commit.

All four are off by default, as zenoh-c's are: no default image moves (size criterion: every
image <= 0, the api image included).

## 1. `transport_serial`

**Upstream.** `io/zenoh-links/zenoh-link-serial`: a link that is not reliable by default
(`io/zenoh-links/zenoh-link-serial/src/lib.rs` @ `const IS_RELIABLE: bool = false;`), its batch bounded by z-serial's MTU
(`io/zenoh-links/zenoh-link-serial/src/lib.rs` @ `const SERIAL_MAX_MTU: BatchSize = z_serial::MAX_MTU as BatchSize;`), the keys
`baudrate`, `exclusive`, `tout` and `release_on_close`. A dial clears the line and runs z-serial's
connect (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `port.connect(Some(Duration::from_micros(tout))).await?;`); a listener
loops on z-serial's accept (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `while link.get_port_mut()?.accept().await.is_err() {`).
Its `unicast` module carries no platform gate: it is served on Windows too, over serialport's COM
port.

**wz today.** The tokio engine: `serial_pipeline` over `tokio-serial`, every host. The cooperative
engine: the framing (COBS, CRC32, header) is `wz_session_core::serial_link`, the link and its
handshake `wz_runtime_coop::serial_link`, the line `wz_runtime_posix::serial` (a tty set as
zenoh-pico sets one, `exclusive` as `TIOCEXCL` and an exclusive `flock`), gated to Linux and
Android (`crates/wz-runtime-posix/src/serial.rs`, its `#![cfg]`). Pico composes it
(`crates/wz-capi-pico/src/coop_host.rs`, `with_serial`).

**Design.** `transport_serial = ["wz-capi-core?/transport-link-serial", "wz-runtime-posix?/serial"]`;
the place chain of section 0 with `SerialStream`; `host::with_serial`. Hosts:
- Linux and Android: the posix line as it is.
- macOS and the BSDs: the termios calls are POSIX; what the module lacks there is its speed table
  and its gate. Extended in the same row, measured on the host that has one.
- Windows: no line exists. `wz_runtime_posix::windows::serial` is new: `CreateFileW` on the COM
  device with `FILE_FLAG_OVERLAPPED`, `SetCommState` for the rate and 8N1, `SetCommTimeouts` for
  reads that return what is queued, the handle joined to the host's completion port
  (`crates/wz-runtime-posix/src/windows/completion.rs`) so the session's wait sees it.

**Tests.** On a pty pair (`posix_openpt`, as `serial.rs`'s own tests open one): a client reaches a
peer over the line and its put arrives whole; a second opener of a line held `exclusive` is
refused; the scheme door lists `serial` exactly with the feature.

**Asked.** Whether the row moves to `forward` with Windows refused by name (a `compile_error!` as
pico's `lib.rs` has for its hosts without a line) and the Windows line as its own commit after, or
waits for the Windows line. The tokio engine serves Windows today, so the first is a cell lost
for the time between the two.

## 2. `transport_unixpipe`

**Upstream.** `io/zenoh-links/zenoh-link-unixpipe`: Unix only (`io/zenoh-links/zenoh-link-unixpipe/src/lib.rs` @ `#[cfg(unix)]`),
reliable and streamed, unbounded MTU (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `const LINUX_PIPE_MAX_MTU: BatchSize = BatchSize::MAX;`).
A listener reads invitations on `<path>_uplink` (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `let suffix = Invitation::receive(request_channel).await?;`),
each dial gets a dedicated pair named by its suffix, every read end holds an exclusive advisory
lock (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `AdvisoryFileLock::try_lock(&read, FileLockMode::Exclusive)?;`), and
the FIFOs are made world-writable unless the locator says otherwise
(`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs` @ `pub const FILE_ACCESS_MASK_DEFAULT: u32 = 0o777;`).

**wz today.** The tokio engine: `unixpipe_pipeline` on every Unix host. The cooperative engine: the
handshake and the pair, written once (`wz_runtime_coop::unixpipe_link`, owner-only by default,
`UNIXPIPE_DEFAULT_FILE_MASK`), the FIFOs `wz_runtime_posix::unixpipe`, gated to Linux and Android.
Pico composes it, and refuses another Unix host by name.

**Design.** `transport_unixpipe = ["wz-capi-core?/transport-link-unixpipe", "wz-runtime-posix?/unixpipe"]`;
`PipeStream` in the place chain; `host::with_unixpipe` under `any(target_os = "linux",
target_os = "android")` beside the feature, as pico gates it. Windows: inert, as upstream's and the
tokio engine's are (no named FIFO). macOS and the BSDs: `mkfifo`, the `O_RDWR` opens and `flock`
are POSIX; the module's gate is widened in the same row and measured there. Until then such a
host is refused by name, as pico refuses it.

**Tests.** In a temp dir: a client reaches a peer over `unixpipe/` and its put arrives whole; two
clients of one listener get two pairs and both reach it; the FIFOs are `0o600` by default and
`0o777` with `file_mask=511`; the scheme door lists `unixpipe` exactly with the feature.

## 3. `transport_vsock`

**Upstream.** `io/zenoh-links/zenoh-link-vsock`: Linux only (its `unicast` module is under
`#[cfg(target_os = "linux")]`), reliable (`io/zenoh-links/zenoh-link-vsock/src/lib.rs` @ `const IS_RELIABLE: bool = true;`) and
streamed, unbounded MTU (`io/zenoh-links/zenoh-link-vsock/src/lib.rs` @ `static ref VSOCK_DEFAULT_MTU: BatchSize = BatchSize::MAX;`).
The address is a CID and a port, with the kernel's names for the well-known CIDs and `-1` for any
(`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @ `"-1" => VMADDR_CID_ANY,`); a dial connects
(`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @ `if let Ok(stream) = VsockStream::connect(addr).await {`) and a listener binds
(`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @ `if let Ok(listener) = VsockListener::bind(addr) {`) and accepts in a loop.

**wz today.** The locator is parsed everywhere (`wz_session_core::locator`, `parse_vsock_locator`);
the tokio engine's `vsock_pipeline` frames it as TCP (`tokio-vsock`). The cooperative engine has
no vsock link: no `Locator` variant in `wz_runtime_coop::session_drive`, no stack, no opener.

**Design.** A vsock link is a byte stream framed as `tcp/` is, so the cooperative stream link
(`StreamFlow`) carries it unchanged. New: `Locator::Vsock` under a `vsock` feature of
`wz-runtime-coop`; a stack `VsockLinks<S, O>` shaped as `UnixpipeLinks` (a `vsock/` locator is
dialled and listened on here, any other is `S`'s, its links placed by `S`); an opener seam
`VsockOpen` (a non-blocking connect polled writable as the `tcp/` dial is, bind, accept); and
`wz_runtime_posix::vsock` on Linux: `socket(AF_VSOCK, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC)`
over `sockaddr_vm`, a stream whose ends read `vsock/<cid>:<port>`. Every other host: inert, as
upstream's and the tokio engine's are.

**Tests.** On `VMADDR_CID_LOCAL` (the kernel's loopback transport): a client reaches a peer and its
put arrives whole; a dial to a port nobody listens on opens nothing; the scheme door lists
`vsock` on Linux with the feature. Interop with upstream is the existing acceptor lane
(`.github/workflows/ci.yml`, its `zenoh/transport_vsock` source build).

**Asked.** A host without the loopback transport fails `socket` or `bind` with
`EAFNOSUPPORT`/`ENODEV`. Whether such a test reports itself skipped (by name, counted by the
lane) or the lane runs only where the module is loaded.

## 4. `rx-callback-offload`

**Upstream.** A callback runs on the thread that delivers the sample
(`zenoh/src/api/handlers/callback.rs` @
`pub struct Callback<T> {`); taking work off that thread is a channel the application
drains: `FifoChannel`, which blocks the delivering thread when full
(`zenoh/src/api/handlers/fifo.rs` @ `pub struct FifoChannel {`), or `RingChannel`, which drops the
oldest (`zenoh/src/api/handlers/ring.rs` @ `/// The oldest elements will be dropped when newer ones arrive.`).
wz's door is a step past both: the callback itself runs off the receive path, behind a bounded
lane with `reject` or `keep-latest` (`crates/wz-capi-c/src/offload.rs`).

**wz today.** `crates/wz-capi-c/src/sub.rs` spawns
`wz_runtime_tokio::session::DetachedOffload` on the tokio application runtime. The lane's
bookkeeping is engine-neutral already (`wz_session_core::delivery_lane::DeliveryLane`); the copy
of a sample into the lane's bytes (`Meta`, `Captured`, `LaneSample`), the take-out and the
consumer (a tokio task woken by `Notify`) are in `crates/wz-runtime-tokio/src/session/offload.rs`.

**Design.** The copy-in lane moves to an engine-neutral home beside `DeliveryLane` (the same
module, behind `alloc`), its waking a seam the host gives. `wz-capi-c`'s door runs one consumer
thread per offloaded subscriber, parked on a condition variable, started at the declaration and
joined after the row is retracted, on either engine: the door's contract is that a slow callback
holds up its own lane and nothing else, so one thread for all of them would break it. The tokio
crate's own `declare_subscriber_offloaded` keeps its task over the moved lane. `block` stays
refused (`Z_EUNAVAILABLE`), for the reason `offload.rs` states. The feature becomes
`rx-callback-offload = ["wz-capi-core?/rx-callback-offload"]`.

**Tests.** The door's existing tests on `os-host`; and on the cooperative engine a callback that
blocks does not hold the read task: a second subscription's sample and the session's keep-alives
go on while it blocks (the shape of `coop_engine.rs`'s `blocked_callback` tests); `keep-latest`
takes out the queued samples behind the head; undeclaring stops the lane and joins its thread.

**Asked.** Whether the lane's move out of `wz-runtime-tokio` is this row's or waits for that
crate's exit (T9); moving it now is what lets the door stop naming the tokio crate.

## Order

`transport_serial` (it brings the place chain), `transport_unixpipe`, `transport_vsock` (a new
stack and opener), `rx-callback-offload`. One branch each, each on the one before when they share
`coop_engine.rs`'s host module.
