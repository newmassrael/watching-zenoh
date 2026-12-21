# The driver's links read by job: the endpoint, the dial, the open and the flow

Status: reading, 2026-12-18. Section 7 is the design of K3 (edge-PX1), the one step of
section 6 that stays open. It
covers the driver area's links (the stream receive, the dial, the IP stack's open) on main at
`40e52bfc6e`, using `size_ledger_gate.py --explain --lines '.'` on `pico-client-coop-nostd` (client),
`pico-peer-coop` (peer) and `pico-api-coop-nostd` (api). Bytes are the bytes the line table puts on
each line. A wz line goes to the function its source line lies in; a zenoh-pico line goes to its
symbol. The same line table was read for the language runtime in `core-inline.md`.

## 1. Scope

The driver area is 49,592 B in the api image against zenoh-pico's 22,125, and 21,714 B in the
client against 13,315. This note reads the links' share of it:

- the endpoint's text: `locator_text.rs`, `locator_grammar.rs`, `resolve.rs`;
- the dial: `dial.rs`;
- the open of a socket and of its link: `ip_stack.rs`, `ip_link.rs`, `link_storage.rs`,
  `udp_link.rs`, and in `wz-runtime-posix` the files `net.rs`, `stream.rs` and `interfaces.rs`;
- the link's flow: `stream_link.rs` with `stream_link/datagram.rs`, `erased_socket.rs`,
  `link_body.rs`, and the reads, writes, waits and closes of `net.rs` and `stream.rs`.

Left out:

- The group links (`wz_runtime_posix::multicast` 4,680 B, `net::multicast` 1,015,
  `group_drive`, `group_transport`, `host_group` in the api). The lease-one lane reads them.
- The link rows of the faces (`faces.rs`, `direct.rs`). The link-slots lane reads them.
- The area's other owners. Section 6 names the largest of them.

## 2. The table by job

| job | client wz | client pico | peer wz | peer pico | api wz | api pico |
|---|---:|---:|---:|---:|---:|---:|
| J1 the endpoint's text | 1,880 | 4,014 | 2,252 | 4,018 | 2,590 | 4,018 |
| J2 the dial | 732 | 462 | 760 | 462 | 758 | 462 |
| J3 the open | 5,549 | 4,048 | 7,745 | 4,048 | 8,926 | 4,226 |
| J4 the flow | 6,316 | 1,831 | 6,931 | 1,831 | 7,375 | 1,831 |
| total | 14,477 | 10,355 | 17,688 | 10,359 | 19,649 | 10,537 |
| excess | +4,122 | | +7,329 | | +9,112 | |

J1 is already under zenoh-pico's. J4, the flow, is the largest excess in every case:
+4,485, +5,100 and +5,544 B. J3, the open, is second, and it is larger in the peer and the api
because those images listen.

## 3. zenoh-pico's same work

These are the client's bodies. The peer's and the api's are the same, except that `_z_listen_link`
is 465 B in the api. Each body is named by its file and the line of its definition under
`vendor/zenoh-pico/`.

- **J2.** `_z_open_link` 287 (`src/link/link.c:45`): it reads the endpoint, makes the link
  value and opens it. The two endpoint inits are 71 and 71 B, and their clear is 33 B. They run
  the resolver (`getaddrinfo`), and the open walks its answers (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `static z_result_t _z_tcp_posix_open(`).
- **J3.**
  - `_z_udp_unicast_open` 590 (`src/link/transport/udp/udp_posix.c:56`). It includes
    `_z_udp_posix_configure_interface` (`:157`), which walks `getifaddrs`, binds the
    interface's address and selects it for multicast.
  - The unicast interface iterator: 328 B (`:220` and its init and clear).
  - `_z_tcp_open` 349 (`src/link/transport/tcp/tcp_posix.c:308`, body `:63`). It is a
    blocking connect with `SO_RCVTIMEO`.
  - `_z_tcp_listen` 447 (`:312`), `_z_tcp_accept` 284 (`:316`) and `_z_listen_link` 287
    (`src/link/link.c:106`). These are linked in the client too.
  - `_z_new_link_tcp` 291 (`src/link/unicast/tcp.c:105`) and `_z_new_link_udp_unicast` 301
    (`src/link/unicast/udp.c:101`). Each fills the link value and its function pointers.
  - `_z_open_socket` 103 (`src/link/link.c:24`).
  - `_z_socket_get_endpoints` 442 (`src/link/transport/common/endpoints.c:40`). It reads a link's
    two ends and its interfaces, which `z_link_interfaces` reports.
  - `_z_socket_set_blocking` 83.
- **J4.**
  - Send: `_z_link_send_wbuf` 230 (`src/link/link.c:205`) with the two write forwarders, 79 B.
    The send loops over the socket's blocking `send` until the frame has left, and a stream
    that takes less fails the send.
  - Receive: `_z_link_recv_t_msg` 237, 157 and 33 (`src/transport/common/rx.c:73`, `:35`).
    The reads are `_z_tcp_posix_read_exact` 117 (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
    `static size_t _z_tcp_posix_read_exact(`) and `_z_udp_posix_read_exact`
    146 (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
    `static size_t _z_udp_posix_read_exact(`), with their reads and forwarders.
  - Wait: `_z_socket_wait_readable` 267 + 73 (`src/system/unix/network.c:58`).
  - Closes and frees: 202 B.

## 4. wz's bodies by job

### J4 the flow (client / peer / api; zenoh-pico's client in the last column)

| part | functions | client | peer | api | pico |
|---|---|---:|---:|---:|---:|
| receive | `StreamFlow::receive` (`stream_link.rs:3249`), the front and `Behind`, the datagram's admit, the socket's reads | 1,633 | 1,784 | 1,824 | 1,242 |
| send | `write_owed` (`:3831`), `room_now` (`:4043`), `room_for` (`:4104`), `hand_over` (`:4434`), `service` (`:5038`), the lend and seal of a slot, the socket's write and its wait for room | 1,893 | 2,030 | 2,257 | 309 |
| close | `close_turn` (`:4644`), `close`, `tx_last`, the shutdown | 489 | 453 | 427 | 202 |
| fault and state | `FirstError::held` (`:2779`; 254 B at 12 sites in the client), the send half's hold and its release (`:2700`; 79 B at 12 sites), the fault's cause, `errno()` at 14 sites | 941 | 1,028 | 1,140 | 0 |
| shape | `kind_in` (`:2906`, 298), the flow's tag tests `stream()` (`:3061`; 148 B at 14 sites) and `datagram()` (`datagram.rs:275`; 132 B at 12 sites) | 682 | 778 | 806 | in J3 |
| wait set | `poll_on`, `descriptor`, `wait_ready` | 229 | 356 | 357 | in receive |
| no line, and the rest | | 449 | 502 | 564 | |

`StreamFlow::receive` is a body of 3,676 B in the client. 1,599 B of it lie on this area's lines. The
rest are the transport's own lines, which this area does not count (`drive.rs`, `unit_walk.rs`).

### J3 the open

| part | functions | client | peer | api | pico |
|---|---|---:|---:|---:|---:|
| interface walk and bind | `PosixUdpSocket::bind_on_interface` (`net.rs:959`), `interfaces_in` (`interfaces.rs:273`) and the walk's visits, `bind_to_device` | 1,339 | 1,792 | 2,026 | 300 to 400 (estimated, inside its 590 B open) |
| placing | `IpLinks::made_now` (`ip_stack.rs:811`), `link` (`:433`), `open_link` (`ip_link.rs:84`), the claim (`link_storage.rs:210`) | 1,234 | 1,385 | 1,376 | 470 |
| udp socket | `dial_socket`, `dial_bind`, `PosixUdpSocket::open` and its options | 857 | 1,055 | 1,437 | in its open |
| tcp connect | `connect_within` (`stream.rs:239`), `connect_started_with`, `learn_ends`, the options | 851 | 1,001 | 1,006 | 756 |
| address in two forms | `RawAddr::of`, `name_of`, `socket_addr_at`, `call_at` | 556 | 572 | 622 | 0 |
| listen and accept | `accept_in`, `open_listener_for`, `bind_with` | 0 | 887 | 901 | 1,085 |
| socket drop | | 136 | 304 | 394 | in J4 |
| no line, and the rest | | 576 | 749 | 1,164 | |

The placing's 1,234 B in the client are mostly bytes that move a link's parts between layers, drop
them, or convert their results. There are 1,112 such bytes in the client, 1,603 in the peer and
1,705 in the api. The parts are the socket, the flow's state, and the receive and send regions.
They move as `LinkBuffers`, then as an `Opening`, then as the closure `open_link` is handed,
and are finally written field by field in `kind_in`. Each layer that can refuse drops what it holds:

- `ip_link.rs:100` drops 96 B;
- `ip_stack.rs:834` drops 48 B;
- the claim's `ok_or(Exhausted)` on the pair of regions is 183 B;
- `dial_buffers(..)?` is 166 B in the peer.

### J2 and J1

- **J2.** `dial::begin` (`dial.rs:271`) and `dial_step` (`:208`) are 732 B. They walk every
  address a host name resolves to. zenoh-pico's open walks the same answers inside its one call
  (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `static z_result_t _z_tcp_posix_open(`); wz's walk is a plane of its own, which also passes on a dial left under
  way (`dial-in-flight`).
- **J1** is under zenoh-pico's.

## 5. The causes

1. **The send never waits on the stream: about 2,800 B of J4's +4,485 in the client.** A send
   writes what the stream takes now. The rest of the frame is owed in its slot, and the next step
   that finds room writes it: a send, a question of room, the loop's service, or the close's
   linger. A send happens under the session's holds of its link. If it waited there for its peer
   to read, it would keep the read from reading, and two peers held that way would wait on each
   other (`stream_link.rs:28-40`). zenoh-pico's send blocks in `send` under its transmit lock and
   has that wait. The contract costs bytes in three places:
   - the send part, +1,584;
   - the close's linger, +287;
   - most of the fault and state part, +941. The send half is held by whichever step writes the
     owed bytes. The first failure is kept for a send and a receive that meet it apart, and is
     tested at each of those steps.

   This is behaviour, not shape. `docs/design/edge-doors-scouting-links-advanced.md` 8.14 reads the posix half the same way.
2. **One body for both flows: shape, 682 B.** A stream's link and a datagram's link are one body
   with a tag. Their tag tests are inlined at 26 sites, and the link is written field by field
   once. This is the merge of step WW-L, which measured -488 in the client when it landed. Its
   cost is the tag, and the merge removed more than the tag costs.
3. **The placing: J3's largest shape excess.** It is about 760 B over zenoh-pico's in the client
   and about 900 B in the api. It comes from a link's parts passing through four layers before
   they reach their place, with a refusal and its drop glue at each layer (section 4, J3).
4. **The address in two forms: 556 to 622 B.** The stacks' contract speaks
   `core::net::SocketAddr`, and the posix stack converts at each call that names an address. This
   is step edge-PX1 (not started, -300 to -450), which changes `wz-runtime-coop`'s socket
   traits and every stack.
5. **The named interface: about 1,000 B over zenoh-pico's in the client.** In the client, the
   walk answers one question alone: the `#iface=` of a `udp/` dial. Its bodies are
   `each_interface` 583, `interfaces_in` 179 and `index_of_name_bytes` 68, plus
   `PosixUdpSocket::bind_on_interface` 659, which carries 126 B of the walk. zenoh-pico does the
   same in `_z_udp_posix_configure_interface` (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
   `if (getifaddrs(&ifaddrs) != 0) {`), inside its 590 B open:
   - one loop over `getifaddrs`;
   - a test of family, `IFF_UP` and name;
   - a bind of the entry's own `sockaddr`;
   - one `setsockopt` for the egress.

   wz does more on each entry:
   - it makes an `Entry`, which is the name's length, the three flags and the address
     converted to `IpAddr`;
   - it folds the answer through a buffer shared with the multicast questions;
   - it refuses an interface with no carrier as well as one that is down;
   - it builds a `SocketAddr` again to bind.

   Most of this excess is the address's two forms again, as in cause 4. The rule that an
   interface must be up and running is upstream's.

   The `z_link_interfaces` of zenoh-pico answers nothing (`vendor/zenoh-pico/src/api/api.c` @
   `void z_link_interfaces(`). wz reads a
   link's interfaces only in a build with `link-interfaces`, which the client does not name.

## 6. One target structure, and the proof: none opened

The flow's excess is the contract: cause 1, about 2,800 B in the client. It holds against a
deadlock and is not a body to delete. Cause 2 is a merge that has already landed and paid for
itself.

The open's excess is shape, and it has one root: **the open converts and moves what the kernel
hands it**. Causes 3, 4 and 5 come to about 760 + 556 + 1,000 = 2,300 B in the client, of
J3's +1,501 and of the total +4,122. (J3 is below this sum because wz's client has no listener,
where zenoh-pico's links one.) The target is **the open in the kernel's form, written where the
link lives**:

- The posix stack holds an address as the `sockaddr` the kernel gave it.
- A named interface is bound from the entry it was found in, with no `IpAddr` or
  `SocketAddr` between.
- The open takes the link's place first, claims the regions into the flow's fields, and opens the
  socket into its place. A refusal before the socket lets the regions go; a refusal after it
  closes the socket.

It deletes:

- `Opening`, the `open_link` closure and `LinkBuffers` as a value;
- `RawAddr::of` and `socket_addr_at` on the datagram path;
- the `IpAddr` of an interface entry on the named path.

It was proposed as three steps. Reading the code again before any spike closed two of them
(section 7):

| step | crate | estimate (client) | verdict |
|---|---|---:|---|
| K1: the named interface bound from its entry | `wz-runtime-posix` | -500 to -800 | closed by reading (section 7.4) |
| K2: a link built where it lives | `wz-runtime-coop` | -300 to -600 | closed by reading at about 100 to 200 B, then measured at 208 in api and built (section 7.5) |
| K3: edge-PX1 | `wz-runtime-coop`, `wz-runtime-posix` | -300 to -450 | the replacement of this lane (section 7) |

The excess also lies outside this scope:

- the api's `wz_host_sync` is 5,247 B. Its call sites are already one call each:
  `RawLock::lock` and `unlock` are out of line (`crates/wz-host-sync/src/lib.rs` @
  `pub fn lock(&self) {`), the median site is 8 B for a lock and 16 B for an unlock, and the
  115 lock and 116 unlock lines come to 3,904 B against zenoh-pico's 3,607 on its own. The rest,
  about 1,300 B, is the lock itself, which zenoh-pico leaves to the C library
  (`vendor/zenoh-pico/src/system/unix/system.c` @ `_Z_CHECK_SYS_ERR(pthread_mutex_lock(m));`);
- `driver_loop` is 1,380 B;
- `cdylib_runtime` is 1,379 B;
- `session_drive` is 1,304 B;
- `once_rows` is 1,214 B.

## 7. K3: a dialled datagram link connected, its sources judged by the kernel

Read on main at `40e52bfc6e` with the line tables of section 2, and the code at `8932f1398d`.

### 7.1 What zenoh-pico and zenoh do

- zenoh-pico reads a datagram's source into a room on its stack and never looks at it
  (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
  `ssize_t rb = recvfrom(sock._fd, ptr, len, 0, (struct sockaddr *)&raddr, &addrlen);`). It
  sends to the resolver's `sockaddr` as the resolver gave it (same file @
  `return (size_t)sendto(sock._fd, ptr, len, 0, endpoint._iptcp->ai_addr, endpoint._iptcp->ai_addrlen);`).
  In the client image `_z_udp_unicast_read` is 54 B and `_z_udp_unicast_write` 15 B. It judges
  no source: a datagram from anyone is read.
- zenoh connects the socket of a link it dials
  (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `socket.connect(dst_addr).await.map_err(|e| {`),
  and its connected link reads and writes with no address. The kernel drops a datagram from any
  other source. Only its listener's links, which share one unconnected socket, are told apart
  by their source.

### 7.2 What wz does

wz dials an unconnected socket and judges each datagram's source itself:
`PeerBinding::admit` compares the source with the peer, binds an accepting link to the source of
its first `InitSyn`, and counts strays and refused `InitSyn`s.

None of the three images links `udp-listen`: none carries a byte of `udp_lanes.rs`. So every
unicast datagram link in them is dialled, yet each still carries the accepting arm and the
comparison, because the binding's peer is read at run time.

| part | lines | client | peer | api |
|---|---|---:|---:|---:|
| the binding: `PeerBinding` new, peer, admit, counts | `wz-session-core/src/datagram_peer.rs` 59-179 | 321 | 316 | 320 |
| the link's admit and its call | `stream_link/datagram.rs` 342-356 | 47 | 52 | 47 |
| the source read back from the kernel | `wz-runtime-posix/src/net.rs` 1043, 1050-1051, 1063-1066 | 101 | 101 | 101 |
| the named bind's address made again | `net.rs` 964-976 | 260 | 335 | 349 |

The comparison alone, `Some(peer) if peer == source` on a `SocketAddr`, is 95 B.

### 7.3 The structure

- **A dialled datagram link connects its socket, as zenoh's does.** `DatagramSocket` gains
  `connect(peer)` and a constant, `CONNECTS`, that says whether the stack connects; the dial
  (`dial_socket`) connects a socket of such a stack. The posix stack does on Linux and Android,
  whose send names its destination on a connected socket as on any other, so the send is
  unchanged; a system that refuses an address on a connected socket (`EISCONN`) does not
  connect. Every other stack keeps the provided answer and is judged as it is today.
- **A link over a socket the dial connected judges no source.** A place that holds one datagram
  type reads whether it connects as a constant (`OneSocket::connects`), so a link over it admits
  what the socket hands it: no accepting arm, no comparison and no counts of strays or refused
  `InitSyn`s, all of which the kernel now does. A listener's links share a socket of a type that
  does not connect (`LaneSocket`), so a build with `udp-listen` judges its sources as it did.
  The count of datagrams cut to the buffer stays: it is a fact of the read, not of the source.
- **A refusal the kernel reports on a connected socket is a lost datagram.** Linux reports an
  ICMP port unreachable as `ECONNREFUSED` on the next receive or send of a connected socket. An
  unconnected socket never saw it, and zenoh-pico's never does. So the link reads it as a lost
  datagram and is not ended by it: the link keeps today's behaviour, and the lease decides. On
  a send the report takes the datagram and clears itself, so that datagram is lost. Every
  profile keeps this (coordinator, 2026-12-18); zenoh ends its link there, and
  `docs/upstream-parity.md` section 7 holds the difference.

The source read back from the kernel (101 B) stays. The posix receive is shared with the
scouting socket, whose sources are read, so a second receive with no source would add a body
for one link. PX1 as registered (a peer kept as the kernel's `sockaddr` through the traits)
is not pursued. It changes the address type of `DatagramSocket` and `StreamSocket` for every
stack and every test double, about seventy implementations, and the conversions it would delete
are shared with the bind, the connect and `getsockname`, which a locator needs anyway.

### 7.4 K1 closed by reading: the named bind from its entry

`PosixUdpSocket::bind_on_interface` asks the walk for the entry's `IpAddr` and index, builds a
`SocketAddr` from them, binds it and sets the multicast egress (260 B in the client, 335 in the
peer, 349 in api). Most of those bytes are the bind inlined there (the socket opened, its
receive bound, the address bound) and the egress, which zenoh-pico's POSIX open selects too
(`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
`static z_result_t _z_udp_posix_configure_interface(`); both stay. The `SocketAddr` stays as
well: it is the socket's own address, which its locator reads. What a bind from the entry would
delete is the one `match` that builds the address and the egress from the entry, a few tens of
bytes, within the noise of one image, so it is not opened. The walk's one body
(`interfaces_in`) stays: it was made one body on purpose for the scout's, the unpinned link's
and the named question.

### 7.5 K2 closed by reading, then measured

The link is already written field by field in its place (`StreamFlow::kind_in`,
`link_body::write_tagged`), and `ip_link::open_link` asks for the place before the socket is
made. What was left, the flow's state, was read as a closure's captures moved, about 100 to 200 B in
the client and within the noise of one image, and was not opened. A build of it alone reads api 208 B
smaller with its RAM the same: the state was made as a value in the open's frame and copied into the
link. `kind_in` now hands its maker the field's place, and each opener writes the state there.

### 7.6 Targets and what it deletes

| case | today, the parts of 7.2 | target | estimate |
|---|---:|---:|---:|
| client | 729 | 300 to 430 | -300 to -430 |
| peer | 804 | 350 to 500 | -300 to -450 |
| api | 817 | 370 to 520 | -300 to -450 |

The connect adds one call to the dial, about 40 to 60 B, counted in the estimate.

It deletes, in a build without `udp-listen` over a stack that connects:

- `PeerBinding::accepting` and the accepting arm of `PeerBinding::admit`;
- the source comparison and the stray and refused counts of `PeerBinding::admit`;
- `ends_fit` in `StreamFlow::admit`, which only an accepting link reads.

Steps, each with its tests:

1. K3a and K3b, one step (`edge-PX1`): `DatagramSocket::connect` and `CONNECTS`; the posix
   stack connects a dialled socket and reads `ECONNREFUSED` as a lost datagram; a link over a
   connecting socket type admits every datagram. K3a alone grows each image by the call, so
   the two were measured as one spike first (`size-verdict.sh` against its merge base):
   nostd -304, pdef -112, api -192, RAM 0. Ship was not read: its action fails at the base
   (the capi-pico ABI register is absent from its measured tree). The peer case is no image of
   the verdict. In that spike a refused send was sent once more, and the loop was inlined into
   every posix sender, the scout's and the group's too (+47, +59, +85); the step loses that
   datagram instead. As landed: nostd -352, pdef -304, api -384, RAM 0; ship and the peer case
   not read, as in the spike. This completes the replacement.
2. K3c (`drv-K1`), the named bind from its entry, is closed by reading (section 7.4).

## 8. One body for the dial, one reading for the receive

Read from main at `31acbd12b3`. Neither step makes a type: each leaves one existing body and deletes
the others beside it.

### 8.1 The dial (`drv-dial`)

A stream dial was three calls of its stack (wait for it, wait at most so long, leave it under way),
a host's addresses were walked by a step machine beside the loop that does the same, and every open
claimed its buffers before it had a socket. One call now takes the wait, one loop walks, and one
place claims the buffers, after the socket is opened as zenoh-pico's open does. A host socket's own
address is read from the kernel where a report or a bound asks for it, not kept. A dial refused for
want of buffers has a connection to let go, which
`every_dial_claims_its_buffers_at_one_site_after_its_protocol_is_checked` holds.

### 8.2 The receive (`drv-rx`)

A link kept, between two receives, how many bytes the part of a batch it held still needed, and
asked three times whether its buffer was a pool's. The bytes held say the need again, so the
receive reads their front once more and keeps only whether what lies ahead is unread, a part or
whole. A wait for room stays in the link's service: in a one-context lwIP image it is the poll of
the stack (`a_stack_polled_for_its_room_is_polled_by_a_service_that_reads_nothing`).

### 8.3 Instructions

Instructions an operation, of one operation each:

| build | declare-recv | put | get, asking | get, answering |
|---|---:|---:|---:|---:|
| `d28ff669c8`, the sockets and the dial's one call | 3,522.9 | 2,393.9 | 13,648.3 | 11,490.4 |
| `38dfc42af7`, with the receive and the dial's claim | 3,496.7 | 2,393.1 | 13,640.6 | 11,497.4 |

Reading the front again costs a received declaration nothing that shows: the second build reads
26.2 fewer. The answering side reads 7.0 more.

### 8.4 What a link holds beside its flow

Read by `size_of` on a 64-bit host, and held by every link of a build that names the feature. Neither
is in an image of the zenoh-pico preset, and neither is taken up here.

| feature | held by | bytes a link | what |
|---|---|---:|---|
| `ws` | every link over streams, a `tcp/` one too | 368 | `WsFraming` in `StreamFraming`: mask keys, control frame, opening key |
| `link-interfaces` | every link | 504 | `LinkSubject`: the names of its interfaces, as many as the build's limit says |
| `transport-qos` | every link | 168 | ten records of 24 B in its ring's book for three |

A link given a spare word and a second framing turns the three tests of these sizes red: 376 B
against its parts' 368, a stream's state of 808 against 440, and 1,136 against a bound of 816.

### 8.5 The one interface of a link (`drv-ask`)

The interface an endpoint names and the one an unpinned group link takes were each asked by a copy
of `first_interface_in`: a buffer of one place, the walk, and the answer copied out of it. One body
asks for both, as a link opens: api 128 B smaller, its RAM the same. A build that joins no group
has the first question alone and keeps the body in its caller, where a call of it cost 160 B.

Not this: one body to read an `int` socket option, as `set_option_bytes` sets one. With it the
connect's error and the MSS read by one call, api is 16 B larger.

Nor, for now, the address a stack binds its sockets at (`IpLinks::local`). Every product gives the
unspecified one, and without it api was 192 B smaller in a build of its own; but `IpLinks::new`
takes it, so some hundred calls in the tests of other lanes' files change with it.
