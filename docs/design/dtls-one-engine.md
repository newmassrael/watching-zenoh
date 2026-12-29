# One DTLS implementation for every engine and target

Status: in progress, 2026-12-18.

Owner ruling 2026-12-17: one DTLS implementation for every target the
engine runs on (Linux, QNX, Windows, Zephyr), its handshake progress, retransmission
timers, cookies and close driven by the engine's own time with no thread and no OS timer, no
heap; only the cryptography (Mbed TLS) is a part per target. Off by default, as in the pico
preset; a named profile turns it on. The edition is DTLS 1.2 (RFC 6347) with
TLS_PSK_WITH_AES_128_GCM_SHA256, a datagram of 1024 bytes and no certificate, read against the
RFC 7925 profile, built so that DTLS 1.3 (RFC 9147) can be added beside it.

Kind of change: a required feature. Judged on correctness; its bytes are measured and kept
least; the four images that do not turn it on (nostd `pico-client-coop-nostd`, pdef
`pico-default`, api `pico-api-coop-nostd`, ship `host-peer-ext-admin`) change by 0 bytes.

What exists is `docs/design/link-tls-psk-and-dtls.md` section 2: the `dtls/` link of the
host engine. This note does not build a second, MCU implementation beside it: it moves that link
onto the engine's time and memory step by step until the same code runs on every target.

## 1. What the link depends on today

File:line at the base of this lane (`origin/main` 9fcfe9c145).

### 1.1 Time

| what | where | today | engine-driven? |
| --- | --- | --- | --- |
| Mbed TLS retransmission timer | `crates/wz-tls-mbedtls/csrc/wz_tls.c:857-883` (`timer_set`, `timer_get`), `:918` (`mbedtls_ssl_set_timer_cb`) | read against the caller's clock (`Datagrams::now_ms`, `crates/wz-tls-mbedtls/src/datagram.rs:158-162`, `channel.rs:676-685`) | yes: no OS timer exists |
| time left on that timer | `wz_tls.c:950-961` (`wz_tls_dtls_timer_ms`), `channel.rs:1026` (`Session::timer_ms`) | read only by the blocking handshake (1.2) | read by nobody the engine asks |
| blocking handshake | `datagram.rs:338-354` (`DtlsSocket::handshake`), used by `DtlsSocket::dial` `:252-261` and `DtlsSocket::accept` `:297-309` | waits in `wait_readable` of the OS socket (a thread blocked on the network) | no; used by tests only (`datagram.rs:1087`, `:1175`) |
| dial's progress | `datagram.rs:266-292` (`begin_dial`, `connected`), asked by `DtlsDial::poll` (`crates/wz-runtime-coop/src/dtls_link.rs:75-91`) | asked at the generic dial look, every `DIAL_LOOK_MS` = 1 ms (`crates/wz-runtime-coop/src/faces.rs:80`, `crates/wz-session-core/src/link_life.rs:1406-1412`); `DtlsDial` names no `answer_wait` (`session_drive.rs:2907-2909` default) | paced by the engine, but by a fixed 1 ms look, not by its timer or its socket's input |
| port's handshakes | `datagram.rs:695-757` (`DtlsPort::take`) | stepped only when a datagram of that peer arrives; the server's own retransmission timer and Mbed TLS's handshake bound never run | no: a half-open peer holds its place until another peer evicts it (`:741-749`) |
| handshake bound of a dial | `datagram.rs:288-291` (`deadline_ms` on the session clock) | engine clock | yes |
| Mbed TLS handshake timeouts | not set (`wz_tls.c:781-809`, `psk_open`): the library's 1 s first, 60 s last (`mbedtls_ssl_conf_handshake_timeout` defaults) | - | - |

### 1.2 Threads and locks

| what | where |
| --- | --- |
| a turn lock per socket and port (`host-lock`) | `datagram.rs:50-87` (`Turns`), `Sync` claims `:567-578`, `:763-772` |
| the library's process lock (`host-lock`) | `crates/wz-tls-mbedtls/src/lock.rs`, feature `crates/wz-tls-mbedtls/Cargo.toml:123` |
| a reader that blocks on the OS socket | `datagram.rs:506-527`, `:854-876` (`recv_waiting`); `:465-469`, `:823-827` (`wait_readable`) |
| the cookie key made once under a mutex | `crates/wz-capi-coop/src/tls/mbedtls.rs:308-315` (`dtls_cookies`) |

The locks are the host's multi-thread ABI's (a read task beside the program's thread). They stay
behind `host-lock`, which a single-thread image leaves off at no cost (`Turn` holds nothing,
`datagram.rs:64-66`). `recv_waiting` and `wait_readable` are the `DatagramSocket`
contract a host reader that waits uses; an engine that waits on its wait set
(`waited_by_owner`) never calls them. Neither is a timer.

### 1.3 Heap

| what | where |
| --- | --- |
| the feature asks `alloc` | `crates/wz-tls-mbedtls/Cargo.toml:160` (`dtls = ["psk", "alloc", ...]`) |
| a socket's datagram buffer, turn and peer | `datagram.rs:106-118` (`Below::boxed`), `:240-243` |
| a port's key and its peers' table | `datagram.rs:606-612`, `:617-625` |
| the host's keys per endpoint | `crates/wz-capi-coop/src/tls/dtls.rs:79-96` (`String`, `Vec`) |
| the cookie key | `crates/wz-capi-coop/src/tls/mbedtls.rs:315` (`Box::leak`) |
| Mbed TLS's own state | `mbedtls_calloc` (`wz_tls.c:773`, `:834`), served from the static arena the program hands `channel::start` (host) or from `CONFIG_MBEDTLS_HEAP_SIZE` (Zephyr): a fixed arena, not the heap |

### 1.4 Targets

- `crates/wz-tls-mbedtls/src/lib.rs:45-52`: `dtls` is refused by `compile_error!` on any
  target but Linux and QNX. Nothing in `datagram.rs` or the DTLS half of `wz_tls.c` is
  OS-specific: the refusal states where the link was tried, not a limit of the code.
- `crates/wz-runtime-coop/src/lib.rs:227-232`: `dtls_link` is built with `udp-listen` and
  not with `session-slot`, so the MCU's slot stack has no `dtls/` link.
- Zephyr already compiles `wz_tls.c` against its own Mbed TLS for `tls/`
  (`deploy/zephyr-admin-node/CMakeLists.txt:47-61`, `wz_secure_channel`), and its UDP socket is
  a `DatagramSocket` (`crates/wz-runtime-zephyr/src/net.rs:817`), which is the BIO a `dtls/`
  link needs.

## 2. The state machine on the engine's time

One machine per peer, in `wz-tls-mbedtls::datagram` for both roles; Mbed TLS holds the protocol
state, the machine holds when it is next to be stepped. The engine never waits inside it: every
call steps it without waiting and answers what it needs next (input, a time, or nothing).

### 2.1 Dial (client)

| state | entered by | stepped when | leaves to |
| --- | --- | --- | --- |
| Hello | `begin_dial`: first flight sent | input on its socket, or its timer due | Hello (cookie request: hello again with the cookie), Flight (server's flight read), Refused (timer past Mbed TLS's last delay, or the dial's bound) |
| Flight | its flight 5 sent | input, or timer due | Open (server's Finished read), Refused |
| Open | handshake over | link reads | Closing |
| Closing | link closed | once | gone: close_notify sent, session freed |

Today the engine asks the dial every 1 ms (1.1). On engine time the dial answers two things the
engine already reads for other stacks: its socket's input as its wait, and its timer as its next
look, so the read sleeps until the peer answers or the timer falls due (step 2).

### 2.2 Port (server)

| state | entered by | stepped when | leaves to |
| --- | --- | --- | --- |
| (none) | - | a ClientHello datagram (`holds_client_hello`, `datagram.rs:200-204`) | (none) if it carried no good cookie (HelloVerifyRequest sent, nothing held, RFC 6347 4.2.1), Handshake |
| Handshake | hello with the port's cookie, beside the peer's open session if it has one (RFC 6347 4.2.8) | input from that peer, or its timer due | Open, in the place of the peer's open session if it has one; gone (Mbed TLS's last delay passed, an alert, a hello of the same address with a newer cookie, or a newer handshake with no other place left) |
| Open | handshake over | input from that peer (a retransmitted client Finished is answered with the last flight again by Mbed TLS) | Closing, gone (the peer's next handshake done, or another peer's with every place open and this one heard from longest ago) |
| Closing | the link over the peer closed, or close_notify read | once | gone |

The port names one time to the engine: the earliest timer among its peers' handshakes. The
engine already has that seam for a listener whose stack keeps timers of its own
(`LinkListener::step_due_ms`, `crates/wz-runtime-coop/src/session_drive.rs:2697-2705`, read by
the wait at `faces/wait.rs:370-376` and folded into its bound at `:427-428`); today it is built
for `quic` alone. A `dtls/` port is the stack's `udp/` port over a sealed socket
(`DatagramPort`, `crates/wz-runtime-coop/src/ip_stack.rs:1518-1585`), whose accept reads the
socket (`UdpPort::take_fresh` -> `pump` -> `try_recv`, `udp_link.rs:2518-2578`). So the
socket states its due (`DatagramSocket::step_due_ms`, new, provided as `None`), the
`DatagramPort` forwards it as its listener's due and names no wait while it is due now (so the
next step asks it, as a port that names none is asked), and the sealed port's read steps every
peer whose timer came due before it reads. A handshake whose last delay passed fails in Mbed TLS
(`MBEDTLS_ERR_SSL_TIMEOUT`) and its peer's place is freed.

### 2.3 Cookies

Stateless until a cookie returns, as today (`wz_tls.c:886-896`, `:933-948`;
`datagram.rs:736-740`): a hello without a good cookie holds no place. The cookie key is one per
process, made once (`mbedtls_ssl_cookie_setup`); on engine time it is each port's own, made
with the port and destroyed when it goes, and a session copies the key's id rather than
borrowing it (step 4), instead of a leaked box under a mutex. Its lifetime is not time today: the
configuration has no `MBEDTLS_HAVE_TIME`, so Mbed TLS stamps each cookie with a serial and
takes one back while fewer than `MBEDTLS_SSL_COOKIE_TIMEOUT` (60) cookies were made after it
(`vendor/mbedtls/library/ssl_cookie.c:61-64`, `:134-137`, `:231-239`). On engine time the
port gives `mbedtls_ssl_conf_dtls_cookies` its own write and check pair (`cookie_write`,
`cookie_check` in `wz_tls.c`): HMAC-SHA256 of the PSA key store over the stamp and the client's
address, cut to 28 bytes as the library's own cookie is, the stamp being the engine clock's
milliseconds, so a cookie lives 60 s whatever the hello rate (step 3), and the port orders the
hellos of one address by it: a hello whose cookie is no newer than those the sessions of its
address began by, open or under way, is a copy, and is dropped.

Two cases that rule leaves. A copy of an address's old hello, less than 60 s old, that the port reads
once that address holds no session any more and before the hello a new dial of it answers its cookie
request with, begins a handshake whose flight the dial reads as the answer to its own hello, and that
one dial fails: nothing in a DTLS 1.2 ServerHello says which hello it answers, so neither end can tell.
The next dial has a newer cookie and is met. And a peer that restarts within the millisecond its last
cookie was made in is read as a copy of itself until it asks for another cookie.

### 2.4 Close

Today neither end sends close_notify when its link closes, and a port keeps an Open peer whose
link the session closed until the peer sends close_notify or another peer evicts it. On engine
time a link's close sends close_notify once (`Session::close_notify`, `channel.rs:989`) and
the port frees the peer's place (step 3).

## 3. The Mbed TLS boundary

The engine and the library meet at four points, all already in `wz_tls.c`, none of them a
thread or an OS call:

| boundary | call | wz side |
| --- | --- | --- |
| clock | `mbedtls_ssl_set_timer_cb(ssl, s, timer_set, timer_get)` (`wz_tls.c:918`) | `wz_tls_now_ms` callback = `Datagrams::now_ms` on the engine's `ClockSource` |
| datagrams | `mbedtls_ssl_set_bio(ssl, s, bio_send, bio_recv, NULL)` (`wz_tls.c:809`) | `Transport::send` / `recv` of `Below` (`datagram.rs:127-156`): send is the engine's `DatagramSocket::send_to`; recv hands the one datagram the engine read, never reads the socket itself; no `recv_timeout` callback, so Mbed TLS never waits |
| cookies | `mbedtls_ssl_conf_dtls_cookies(write, check, ctx)`, `mbedtls_ssl_set_client_transport_id` (`wz_tls.c:886-896`, `:923`) | the peer's address bytes (`transport_id`, `datagram.rs:400-416`) |
| MTU | `mbedtls_ssl_set_mtu(ssl, WZ_TLS_DTLS_DATAGRAM_MAX)` (`wz_tls.c:919`) | the link's MTU is `Session::payload_max` |

What is per target is only the library build: the host builds the pinned Mbed TLS with
`crates/wz-tls-mbedtls/config/` (`WZ_TLS_DTLS` -> `MBEDTLS_SSL_PROTO_DTLS`,
`MBEDTLS_SSL_DTLS_HELLO_VERIFY`, `MBEDTLS_SSL_COOKIE_C`, `MBEDTLS_SSL_DTLS_ANTI_REPLAY`,
`wz_tls_mbedtls_config.h:50-58`); Zephyr builds its own.

## 4. Zephyr and the target refusal

- Mbed TLS on Zephyr: `CONFIG_MBEDTLS_SSL_PROTO_TLS1_2`, `CONFIG_MBEDTLS_SSL_PROTO_DTLS`
  (Zephyr's `modules/mbedtls/configs/config-mbedtls.h:63-67` defines exactly the four macros
  the host configuration defines) and
  `CONFIG_MBEDTLS_CIPHERSUITE_TLS_PSK_WITH_AES_128_GCM_SHA256` (`Kconfig.ciphersuites:138`).
  An image switch (`CONFIG_WZ_DTLS`, beside `CONFIG_WZ_TLS`) selects them, and
  `wz_datagram_channel` (`deploy/zephyr-admin-node/CMakeLists.txt`, the channel library
  `wz_secure_channel` shares) compiles `wz_tls.c` with `WZ_TLS_PSK` and `WZ_TLS_DTLS` and names
  the DTLS entry points among the symbols the Rust side resolves at the image link.
- The refusal at `crates/wz-tls-mbedtls/src/lib.rs:45-52` goes. What it guarded is stated by
  the build that has the library instead: with `vendored`, the host configuration defines DTLS
  whenever `dtls` is on; without it, `wz_tls.c` refuses to compile a `WZ_TLS_DTLS` build
  against a library that lacks `MBEDTLS_SSL_PROTO_DTLS`, `MBEDTLS_SSL_DTLS_HELLO_VERIFY` or the
  HMAC-SHA256 the port's own cookies are made with (an `#error` naming each); the library's
  `MBEDTLS_SSL_COOKIE_C` is no longer read (step 3). The same goes for the comment in
  `crates/wz-capi-pico/Cargo.toml:1854`.
- Windows: the Windows UDP socket (`crates/wz-runtime-posix/src/windows/net.rs:417`) is a
  `DatagramSocket`; with the refusal gone the Windows build of `link-dtls` is the host one.

## 5. Where DTLS 1.3 goes

- Mbed TLS 4.1 carries no DTLS 1.3 (`docs/design/link-tls-psk-and-dtls.md` 2.1); the seat is a
  version the session is opened with: `Session::dial_dtls_psk` / `accept_dtls_psk` take a
  `DtlsVersion` the profile names (one variant today), and `wz_tls_session_open` sets min and
  max to it.
- Nothing above the session reads 1.2's record: the link's MTU is `Session::payload_max`
  (`DTLS_PAYLOAD_MAX`, `datagram.rs:229`, becomes the 1.2 value of a per-version bound).
- The port's first-flight test (`holds_client_hello`, `datagram.rs:200-204`) reads a
  DTLSPlaintext record of epoch 0, which RFC 9147 keeps for the ClientHello (4.1); 1.3's cookie
  rides in a HelloRetryRequest, which the library makes from the same cookie callbacks.
- 1.3's ACK and its own retransmission rules are the library's; the engine still sees one timer
  per session and one datagram per call. Connection IDs (RFC 9146) are a later option of the
  profile, not needed by either version.

## 6. RFC 7925 profile, read

Followed: PSK only, no certificate (4.2); no compression; one record per datagram and the MTU
held by the library (11); replay window on (`MBEDTLS_SSL_DTLS_ANTI_REPLAY`); cookie exchange
always on (`docs/design/link-tls-psk-and-dtls.md` 2.3); no renegotiation; no session
resumption. Differs by the owner's ruling: the suite is AES-128-GCM where 7925 (4.2) names
TLS_PSK_WITH_AES_128_CCM_8; the suite list is one table (`psk_suites` in `wz_tls.c`), so a
profile that names CCM_8 later is a configuration, not a structure. The handshake timer stays
the library's 1 s first and 60 s last until a profile states others (7925 section 11 allows a
longer first timer on constrained links).

## 7. The cfg boundary that keeps the off images at 0

- Every new item is under `dtls` (`wz-tls-mbedtls`, `wz-runtime-coop`) or `link-dtls`
  (`wz-capi-coop`, `wz-capi-pico`); none of the four off images turns either on.
- The engine seam the port needs (`DatagramSocket::step_due_ms`, the listener due of
  `DatagramPort`, and the existing `LinkListener::step_due_ms` chain) is built where a stack
  keeps timers of its own: `any(feature = "quic", feature = "dtls")` with the heap form, the gate
  the `quic` seam has today widened by one name. An image without either compiles none of it.
- The C side: `WZ_TLS_DTLS` gates every DTLS line of `wz_tls.c` and of the configuration, as
  today.
- Each step that can move an image reports `scripts/size-verdict.sh` for nostd, api and pdef
  (ship is the host image of the lane), and the on image's growth for the profile that turns DTLS
  on.

## 8. Steps

Each step lands on its own, its tests green; the off images stay at 0 at every step.

| step | change | tests |
| --- | --- | --- |
| 1 | Host, engine time for the handshakes: the blocking handshake goes (`DtlsSocket::dial`, `accept`, `handshake`), leaving the one stepped path; the port steps every peer whose timer fell due and frees one whose handshake Mbed TLS gave up; the socket and `DatagramPort` name that due to the engine through the stack-timer seam. | `datagram.rs` tests stepped on the test clock with no wait hook; new: a port resends its flight when its timer falls due with no input; a port frees a handshake past its last delay; the due a port names; a `DatagramPort` forwards its socket's due and names no wait when due now. `tests::host_dtls`, `tests::dtls_keys`, `files::dtls_coop_roundtrip` unchanged and green. |
| 2 | The dial on engine time: `DtlsDial` names its socket's input as its answer wait and its timer as its next look, so a read sleeps until the peer answers or the timer falls due, in place of the 1 ms dial look. | a dial whose peer is silent is looked at at its timer, not every look; a dial is answered at the server's flight. |
| 3 | Close: close_notify on a link's close, the port frees the peer whose link closed, the cookie lifetime on the engine's clock. | the peer reads the link's close as its peer closing; a port holds no place after its peer's link closed. |
| 4 | No heap: a dial holds no datagram, its session reading its socket straight into the library's record buffer; a port serves its peers (its one datagram, its key, its peers' table) out of `PortMemory`, which whoever opens it lends it (a `&'static` an image keeps, a box of a host's heap), so a link's place holds the port as two words; `dtls` stops asking `alloc`; the cookie key is the port's own. The host's keys stay in its session's config, which is the host's heap already. | the slot form of `wz-tls-mbedtls` with `dtls` builds; the measured RAM of a `dtls/` link against a `udp/` one. |
| 5 | One engine everywhere: the target refusal replaced by the library check (4) (5a); one sealing phase and one port for both engines, the slot profile's DTLS among them (5c, `docs/design/dtls-slot-profile.md`); Zephyr's `CONFIG_WZ_DTLS` and `wz_secure_channel` (5b); Windows built as the host. | a Zephyr qemu image dials a host `dtls/` listener; the Windows lane runs `tests::host_dtls`; the slot tests of the slot note. |
| 6 | The named profile that turns it on: `configs/profiles/host-dtls.conf`, host-peer with `link-dtls`, the pico arm the lanes hold the `dtls/` link with and measure it by, off in every preset and in every other profile (a build that wants it names this profile or one of its own); an arm of the pico ABI, declared by `docs/abi/pending/host-dtls-arm.toml`. The on image's measured growth told. | profile census (the profile resolves strictly; the arm's capability macros are declared, its baselines written at the landing); size of the on image: the host-dtls library against host-peer's. |

## 9. What this deletes

- `DtlsSocket::dial`, `DtlsSocket::accept`, `DtlsSocket::handshake` and their test wait hook
  (`beside`, `BESIDE`) (step 1).
- The 1 ms dial look for a `dtls/` dial (step 2).
- `Box` in `datagram.rs`, the dial's datagram buffer, the process's leaked cookie key and its
  mutex (`dtls_cookies`) (step 4).
- The Linux/QNX `compile_error!` and the Linux/QNX lines of the feature docs (step 5a).
- The heap engine's own DTLS dial stage, which steps 1 and 2 built: the pending DTLS dial, the
  dial's input and timer forwards, `DialAwaiting` (step 5c; the slot note, section 2).
