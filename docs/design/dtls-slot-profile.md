# DTLS on the slot profile: one sealing phase and one port for both engines

Step 5c of `docs/design/dtls-one-engine.md` (section 8). That note made one DTLS socket for the
heap form of the host engine (`wz-runtime-coop` faces, `dtls_link`). This note puts the same link
on the slot profile, the no-heap MCU image the release ships (`wz-session-mcu` over
`wz-runtime-coop`'s `session-slot` form), with one body: one sealing phase and one port that both
engines run. Only the memory each one lends differs. Two DTLS dial paths side by side would not be
a finished replacement.

zenoh-pico has no DTLS. There is no pico body to read line by line, and no pico byte count to beat.

## 1. What each engine has today

| | heap engine | slot engine |
| --- | --- | --- |
| dial | the face's life stages it (`link_life::UnicastLink`, `Dialing` / `DialAwaiting`), and the engine holds a `PendingDial` (`dtls_link::DtlsLinksDial`) until the DTLS handshake is done; then the session starts | `SlotDialer` binds the link's driver into the session's slot (`session_drive::Bind::bind_in`) and opens the session over it at once (`slot_host.rs` @ `pub fn dial<F>(`) |
| listen | `UdpPort` sorts a socket's datagrams into rows per peer (`udp_link.rs`), here over a `DtlsPort` | `SharedPort` (`udp_lanes.rs`): one socket that lends each datagram where it queued it (`DatagramSocket::lend_recv`), one lane per admitted peer; `SessionListener::accept_pass` admits an InitSyn's source (`slot_listener.rs`) |
| a peer's place freed | `UdpPort::forget` -> `DatagramSocket::forget_peer` (step 3) | `LaneHold`'s drop clears the lane (`udp_lanes.rs` @ `impl<S: 'static> Drop for LaneHold<S>`) |
| the socket's own timer | `DatagramSocket::step_due_ms`, read by the face wait (steps 1 and 2) | none: the seam is built under `not(session-slot)` |

What both engines already share:

- the sealed sockets: `wz-tls-mbedtls::datagram`'s `DtlsSocket`, and `DtlsPort` over
  `PortMemory`, which ask no heap since step 4;
- the session's drive, `session_drive` (`SessionRole::activation` and the pump that steps the
  machine). The heap form raises the activation when the pump is placed; the slot form raises it
  at its first step (`pending_role`);
- the session machine `sources/session/session_fsm_unicast.scxml`, whose initiator enters
  `LinkOpening` on `outbound.start` and leaves it on `link.opened` (to `Opening`, whose entry
  sends the InitSyn), `link.open_timeout` or `link.lost`.

The heap engine's dial stage for DTLS is its own. The slot engine has none.

## 2. The one body: `LinkOpening` is the sealing phase

A DTLS handshake is the link's establishment, below the session's. The session machine already
has the state for it: `LinkOpening`, with its deadline (`session_timeouts`: `link_open_ms`, 5 s
by default) and its loss. Today `SessionRole::activation` raises `outbound.start` and
`link.opened` together, because a UDP link is open once its socket is bound (the comment at
`session_drive.rs` @ `fn activation(self)`). A DTLS link is not. So:

- **The socket says when it is sealed.** `DatagramSocket::sealed`, provided as `true`, and
  `DtlsSocket` answers `connected()`. `DtlsSocket` keeps stepping its handshake in its reads,
  as it does since step 4.
- **The drive raises `link.opened` when the link says so.** The initiator's activation raises
  `outbound.start`. Then, at the pump's step (one function, both forms), `link.opened` is raised
  once the link answers `sealed`: at once for every link but a DTLS one, so nothing else changes.
  While the machine is in `LinkOpening`, the pump's step reads the link (which steps the
  handshake), and its wait is the link's input bounded by the link's `step_due_ms`.
- **The machine bounds and ends it.** No new state or event. A handshake that does not finish
  within `link_open_ms` is `link.open_timeout` -> `Closing`. A refused one (another key, an
  alert) is the link's loss, `link.lost` -> `Closed`. Each engine already reads both as a failed
  dial (heap: the face's life, `Handshaking` + `Ended`; slot: `ConnectManager`'s retry).
- **Off builds.** `sealed` and its read in the step are under `dtls`. An image without it raises
  both events as today and carries no byte of this.

This is the session core's one dial stage that both engines run. Only the place the link lives in
differs: the heap's `Box`, or the slot's session slot.

What it deletes in the heap engine (steps 1 and 2 built these for the heap engine alone; they are
replaced, not kept as the heap's form):

- `dtls_link::DtlsLinksDial`'s pending arm: a DTLS dial makes its link at once;
- `PendingDial::input_wait` and `PendingDial::step_due_ms` (`session_drive.rs`), and their
  forwards in `quic_link.rs`, `unixpipe_link.rs`, `serial_link/links.rs`, `ws_link/links.rs`,
  `either_links.rs` and `dtls_link.rs`;
- `link_life::LinkInput::DialAwaiting`, `DialStage::Awaiting` and its arm in
  `DialStage::under_way`;
- `faces::Links::under_way`, the `dtls` block of `faces/wait.rs` that waits on a dial's input
  and timer, and the `link-dtls` arm in `wz-capi-coop/src/engine/faces_added.rs`.

## 3. The port on the slot profile

`SharedPort` takes a socket that lends (`udp_lanes.rs` module doc). So `DtlsPort` lends the
record it opened, not the datagram it read:

- `PortMemory` holds room for one opened record (`DTLS_PAYLOAD_MAX`). `lend_recv` opens the next
  record of application data into it (`DtlsPort::next_record`, the one read a copying
  `try_recv` makes too) and lends it with its peer's address. It keeps it at the head until its
  reader takes it, which is the contract of `lend_recv`. The reader reads holding no session's
  turn, so it may answer through the port; a lend's own turn keeps the record to one reader.
- Handshake records never reach the listener. `accept_pass` sees a peer's first record of
  application data, its InitSyn, only once the peer's session is sealed, and its look at the head
  steps the port's handshakes, their due timers first.
- `LaneHold`'s drop tells the socket that the peer's link is gone (`DatagramSocket::forget_peer`).
  The port sends close_notify and frees the place, as `UdpPort::forget` does on the heap engine.
- An admitted peer's link is a `dtls/` link of the type a dial makes: the slot holds
  `DtlsSocketOf<O>`, a `LaneSocket` whose socket of its own is the dial's sealed one and whose
  lane is of the sealed port (`Admission::into_link_beside`, `DtlsStack::dtls_link_in`). A lane
  is sealed from the start and names no timer: the port's timers are its listener's. A lane copies
  its records into a receive buffer of the table's, as the dial's sealed socket is read.
- The image lends the port's memory as a `static` (`&'static PortMemory<S, C, PEERS>`, step 4).
  `PEERS` is the listener's `LANES` plus the handshakes it holds under way. An image that listens
  reads the port's `step_due_ms` through its listener (`SessionListener::socket`); the Zephyr
  image of 5b dials only, and its dial's timer is read through the slot's place
  (`erased_socket`, `datagram_step_due_ms`).

The heap engine's `UdpPort` reads a socket that lends by lending as well, copying each record
into its rows (`UdpPort::pump`), so the two engines read one `DtlsPort` through one
`lend_recv`, not two ports.

## 4. Time

`DatagramSocket::step_due_ms` and `forget_peer` are built under `dtls` in both forms (today
`all(dtls, not(session-slot))`). Each engine's wait reads them once.

## 5. Bytes

zenoh-pico has no DTLS. The four off images (nostd, pdef, api, ship) stay at 0 at every step.

Targets for the slot image with DTLS on, counting wz's Rust side only (Mbed TLS's code and its
arena are the library's, measured apart):

| case | text | RAM |
| --- | --- | --- |
| dial: `sealed`, its read in the pump's step, `DtlsSocket` | <= 3 KiB | the session slot grows by `size_of::<DtlsSocket>` minus a `udp/` socket's, no datagram buffer of its own |
| port: `DtlsPort` with `lend_recv` and `forget_peer` | <= 3 KiB | `PortMemory`: `DTLS_DATAGRAM_MAX` + `DTLS_PAYLOAD_MAX` + the key + `PEERS` sessions, as measured |
| heap engine after the deletions of section 2 | below its size at step 4 | not above step 4 |
| heap engine's port (5c-5) | the lend (`DtlsPort::lend_recv`) | `PortMemory` + `DTLS_PAYLOAD_MAX` (987 bytes), once per port, in a build with `dtls` alone |

zenoh-pico has no DTLS, so the receive buffer a sealed port adds has no pico body beside it. Its
nearest pico counterpart, written down beside it at the finished replacement, is the receive
buffer pico allocates for each unicast transport, of the negotiated batch
(`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `_z_zbuf_make(zbuf_size)`, at most
`Z_BATCH_UNICAST_SIZE`, 2,048 bytes by default, `cmake/feature_config.cmake`): one per peer, where
the port's record room is one per port, shared by all its peers.

Each step records its measured deltas in the register row. The finished replacement is judged on
these targets.

## 6. Steps

| step | change | tests |
| --- | --- | --- |
| 5c-1 | `DatagramSocket::sealed`; `step_due_ms` and `forget_peer` built for both forms | a `DtlsSocket` is unsealed until its handshake is done, and sealed after it |
| 5c-2 | the drive raises `link.opened` on `sealed`, in both forms | an initiator over an unsealed link stays in `LinkOpening` and sends no InitSyn; it opens when the link seals; `link_open_ms` ends it; a `udp/` link opens at once as before |
| 5c-3 | the heap engine moves onto it: the deletions of section 2 | `tests::host_dtls`, `tests::dtls_keys`, `files::dtls_coop_roundtrip` green as they are |
| 5c-4 | the slot dial: `Bind` of a `dtls/` locator to a `DtlsSocket` in the slot (`dtls_slot::DtlsStack`, the slot's place holding the sealed socket beside the stack's own, `StackSockets`' fourth type); the host's seam `DtlsOpen` shared by both forms (`dtls_open`) | the slot form's `dtls_slot` tests: a `dtls/` dial made at once and sealed by its handshake, a `udp/` dial of the same stack, the refusals; a put each way over a `DtlsPort` once the slot port lands (5c-5) |
| 5c-5 | the slot port: `DtlsPort::lend_recv`, `LaneHold` -> `forget_peer`, an admitted peer's `dtls/` link (`DtlsSocketOf`, `LaneSocket`'s own socket of another type) | a port lends each opened record until its reader takes it (`wz-tls-mbedtls`); a lane beside a sealed dial's socket type reads the port into a buffer and is sealed (`udp_lanes`, `slot_listener`); an admitted peer is a sealed `dtls/` link whose place goes with its hold (`dtls_slot`) |
| 5b | Zephyr `CONFIG_WZ_DTLS`: the fixed client's stack is `DtlsStack` over Zephyr's UDP sockets with `PskDial` (`wz-tls-mbedtls`: one key lent from a `static` the build states with `Psk::stated`, a socket bound per dial, `NoDtlsPort` for the port it never opens); `wz_channel_library` shared by `wz_secure_channel` and `wz_datagram_channel`, which compiles `wz_tls.c` with `WZ_TLS_PSK` and `WZ_TLS_DTLS` and names the DTLS calls; `overlays/qemu_client_dtls.conf` | a one-key dial binds its own socket and is sealed by a port of its key, and listens on no port (`datagram`); a stated key is the key made at run time, and one `Psk::new` refuses is refused (`psk`); the image's Rust compiles in the `dtls` form (`no_allocator_link_gate` row `cyt4bf-sockets-client-fixed-dtls`); the qemu image's dial of a host `dtls/` listener is a lane of the main session |
| 5b-2 | `wz_tls.c`'s certificate half (identities, trust, the sessions a certificate proves, the ES256 of an identity, the peer's certificate in the handshake) compiled only where the library has X.509 (`WZ_TLS_CERTIFICATES` from `MBEDTLS_X509_CRT_PARSE_C`); the qemu `dtls/` image's Mbed TLS with no X.509, no elliptic curve and no TLS 1.3 | `wz_tls.c` compiles against a library of pre-shared keys and DTLS alone and against the host's (`gcc -fsyntax-only -Wall -Wextra`, both); the host library is configured as before, so every image that leaves DTLS off is byte for byte the same; the `dtls/` image's bytes are the qemu lane's |

5b holds on either engine, so it may come before 5c-4. The register row is
`deploy/size-steps/register/dtls-slot.toml`.

## 7. What each engine keeps of its own

The finished replacement leaves no DTLS path beside another: every DTLS rule (the handshake, its
timer, the sealing phase, the bound on it, a refused one's loss, the record each datagram is, the
peer's place freed) is one body that both engines run:

- the host's seam `DtlsOpen` (`dtls_open.rs`), which both engines call alone to begin a dial's
  session (`DtlsOpen::dial`) and to bind a port (`DtlsOpen::listen`);
- the sealed sockets `DtlsSocket` and `DtlsPort` (`wz-tls-mbedtls::datagram`);
- the sealing phase, `LinkOpening` left on `DatagramSocket::sealed` (`session_drive`'s
  `leave_link_opening`, one function per drive form, read from the one step both run);
- the link, the stack's own datagram `StreamFlow`, which forwards `sealed`, `step_due_ms`
  and the kind and MTU its socket states (`DatagramSocket::LINK`).

What remains apart is where each engine places a link and a port, which differs for every
protocol, `udp/` included (`IpLinks` on the heap, `IpStack` in the slot); none of it reads a
DTLS rule:

| engine | body | what it does | its `udp/` counterpart |
| --- | --- | --- | --- |
| heap | `DtlsLinks` and its `SessionLinks` / `PlacesStream` impls (`dtls_link.rs`) | sends a `dtls/` locator to `DtlsOpen`, any other to the stack it wraps; forwards the rest | the wrapped stack's own `SessionLinks` |
| heap | `DtlsLinks::dial_dtls` | `DtlsOpen::dial`, then the stack places the socket as its datagram link (`WrappedShape::datagram_link`) | the stack's `udp/` dial |
| heap | `DtlsLinks::open_listener`'s `dtls/` arm | `DtlsOpen::listen`, read into rows per peer by the stack's port (`ListensOver::port_over`, `UdpPort`) | the same `UdpPort` over a UDP socket |
| slot | `DtlsStack` and its `Bind` / `SlotStack` impls (`dtls_slot.rs`) | sends a `dtls/` locator to `DtlsOpen`, any other to the `IpStack` it wraps; forwards the rest | `IpStack`'s own `Bind` |
| slot | `DtlsStack::dial_dtls_in` | `DtlsOpen::dial`, then the stack writes the socket into the slot as its datagram link (`IpStack::datagram_link_in_place`) | `IpStack::bind_in_place`'s `udp/` arm |
| slot | `DtlsStack::dtls_link_in` | an admitted lane of the port `DtlsOpen::listen` made, written into the slot as the stack's datagram link (`IpStack::datagram_link_in_place`) | `IpStack::datagram_link_in` |

So the heap's `dial_dtls` and the slot's `dial_dtls_in` are two calls of one seam that differ
only in the placing call each engine makes for a `udp/` link as well, and the two engines' ports are two
readers of one `DtlsPort` through one `lend_recv`, as section 3 says. A DTLS rule found in one of these rows, and not in
the shared bodies above, is a path beside another, and the replacement is not finished.
