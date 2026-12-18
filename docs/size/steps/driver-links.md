# The driver's links read by job: the endpoint, the dial, the open and the flow

Status: reading, 2026-12-18. No step is opened: section 6 proposes one structure and three
steps, which wait for the coordinator. It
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

   This is behaviour, not shape. `docs/design/edge-parity-2.md` 8.14 reads the posix half the same way.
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

It is three steps, of which one is registered already:

| step | crate | estimate (client) | note |
|---|---|---:|---|
| K1: the named interface bound from its entry | `wz-runtime-posix` | -500 to -800 | peer and api: only the named path, about -200 to -400, since their multicast questions keep the walk |
| K2: a link built where it lives | `wz-runtime-coop` | -300 to -600 | peer and api -400 to -800 |
| K3: the address in the kernel's form (edge-PX1, not started) | `wz-runtime-coop` traits, every stack | -300 to -450 | registered to peers-job |

The sum is -1,100 to -1,850 in the client. That is under half of the area's excess against
zenoh-pico; the rest is the flow's contract. None of the three has been spiked.

Before any spike, the coordinator decides two things:

- whether a replacement of this size is worth its lane against the cells left elsewhere;
- whether K3, a change of the socket traits that peers-job registered, moves to this lane.

If the answer is yes, K1 is the smallest monomorphic spike: one crate, the client's path alone.
It is measured by `size-verdict.sh` on api, client, peer and pdef.

The excess also lies outside this scope:

- the api's `wz_host_sync` is 5,247 B, almost all of it call sites of the lock: `lib.rs:534` is
  1,675 B in 63 bodies and `lib.rs:550` is 2,229 B in 67 bodies;
- `driver_loop` is 1,380 B;
- `cdylib_runtime` is 1,379 B;
- `session_drive` is 1,304 B;
- `once_rows` is 1,214 B.

The lock's sites are the sessions' locking, read in `core-inline.md`.

## 7. Steps

None opened. K1 to K3 (section 6) are written into the register, with their design, when the
coordinator rules.
