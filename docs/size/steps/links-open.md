# links OPEN: one connect, one claim

Structural replacement `links-open`. Cell: the links job's OPEN work, over by 4,283 / 3,636 /
4,101 B (api / client / peer) in `links-map.md` § 4.1. Line tables: main `40e52bfc6e`, zenoh-pico
pin `6a881c21dad1`, cases `pico-api-coop-nostd`, `pico-client-coop-nostd`, `pico-peer-coop`.
Every byte below is a line of those tables summed by the source function the line is in; a triple
is client / peer / api.

## 1. Scope

The open of a link: from the address a dial reaches (`dial::begin`, `dial::dial_step`) through the
stack's dial (`IpLinks::begin_initiator_for`, `made_now`) and the socket's making
(`PosixTcpSocket::connect_within`, `udp_link::dial_socket`, `PosixUdpSocket::bind_on_interface`,
`PosixUdpSocket::open`) to the link written in its row (`LinkPlace::link`). A port's accept writes
its link through the same last body. The engine's walk over its endpoints (`open_links`) and the
session's handshake are not in this cell.

None of the measured images built `dial-in-flight`, a switch retired since (every build begins a
stream's connect without waiting, `docs/design/coop-dial-paths.md`): `begin_initiator_for` is the form that calls
`IpLinks::dial` (`ip_stack.rs` lines 1098 and 1105 carry its bytes), so `connect_started_with`
has one caller there, `connect_within`.

## 2. The wz bodies

| body | client | peer | api |
|---|---:|---:|---:|
| `IpLinks::begin_initiator_for` | 1,712 | 2,501 | 2,538 |
| `LinkPlace::link` | 1,001 | 1,132 | 1,120 |
| `dial::begin` | 863 | 863 | 863 |
| `PosixTcpSocket::connect_within` | 766 | 766 | 771 |
| `PosixUdpSocket::bind_on_interface` (own body) | 659 | inlined | inlined |
| `PosixUdpSocket::open` | 356 | 356 | 447 |
| `dial::dial_step` | 310 | 310 | 310 |

`begin_initiator_for` by source function:

| source function | client | peer | api |
|---|---:|---:|---:|
| `ip_stack.rs` @ `made_now` | 358 | 392 | 389 |
| `net.rs` @ `bind_on_interface` + `interfaces.rs` @ `first_interface_in`, `interface_named` | call | 572 | 592 |
| `udp_link.rs` @ `dial_socket` | 218 | 287 | 280 |
| `ip_stack.rs` @ `dial` (the `?` of `dial_buffers`, line 789) | 22 | 196 | 199 |
| `link_storage.rs` @ `buffers_for` (the claim, inlined) | 194 | call | call |
| `stream.rs` @ `dial_within_for` | 124 | 161 | 161 |
| `udp_link.rs` @ `dial_bind` | 109 | 117 | 117 |
| no source line (`ip_stack.rs:-`) | 162 | 200 | 207 |

`made_now`'s lines: 815 (the buffers taken apart, 72 / 61), 821 (the datagram socket's result,
50 / 57), 830 (the stream's result, 74 / 89), 833 and 834 (the call to `LinkPlace::link` and the
buffers let go on a refusal: `core::ptr` 28 / 54, `alloc::raw_vec` 20 / 23, `alloc::alloc` 5 / 5).

`connect_within` (client) by source function: `connect_within` 268, `connect_started_with` 206,
no line 77, `learn_ends` 49, `connect_error` 48, `drop` 31, `open_socket` 29, `errno` 18,
`connected` 17, `family_of` 6.

`LinkPlace::link` (client / peer): `stream_link.rs` @ `kind_in` 298 / 351, `ip_stack.rs` @ `link`
211 / 238, `ip_link.rs` @ `open_link` 209 / 239, `datagram_peer.rs` @ `dialled` 48 / 43.

## 3. zenoh-pico's same work

| body | B | what it does |
|---|---:|---|
| `_z_open_connect_locator` | 1,353 / 1,353 / 1,385 | the session job's walk over its locators (`dial::begin`, `dial_step`) |
| `_z_open_link` | 287 | the endpoint read, the protocol chosen, `_open_f` called |
| `_z_new_link_tcp` | 291 | the link's fields and its table of functions |
| `_z_f_link_open_tcp` | 82 | the timeout read from the endpoint's config |
| `_z_tcp_open` | 349 | one socket, four options, one blocking `connect` per address |
| `_z_tcp_endpoint_init_from_address`, `_z_tcp_endpoint_init` | 96, 71 | `getaddrinfo` |
| `_z_new_link_udp_unicast` | 301 | the link's fields |
| `_z_f_link_open_udp_unicast` | 123 | the timeout and the `iface` read |
| `_z_udp_unicast_open` | 590 | socket, `SO_RCVTIMEO`, the `getifaddrs` walk, `bind`, `IP_MULTICAST_IF` |
| `_z_udp_unicast_interface_iterator_*` | 216 + 86 + 26 + 14 | the interface walk of a scouted peer |
| `_z_open_socket`, `_z_socket_set_blocking` | 103, 83 | |
| `_z_endpoint_tcp_valid`, `_z_endpoint_udp_unicast_valid` | 87, 87 | |
| `_z_locator_from_string`, `_z_endpoint_from_string` | 453, 89 | the locator's text read |

`_z_tcp_open` by line (`tcp_posix.c`): 93 (the `connect` in its loop) 41, 78 (`SO_LINGER`) 32, 71
(`SO_RCVTIMEO`) 30, 310 (the wrapper) 30, 84 (`SO_KEEPALIVE` / `TCP_NODELAY`) 27, 90 24, 69 23,
70 21, 103 19, the rest 132. Its connect blocks; the bound is the socket's receive timeout, which
Linux does not apply to a connect.

`_z_udp_unicast_open` by line (`udp_posix.c`): 194 (`freeifaddrs`) 59, 151 35, 65 30, 256 29,
184 28, 254 28, 168 27, 169 25, the rest 329: the open, the receive timeout and the interface
configured in one body.

zenoh-pico's client opens its link before it creates the transport that holds its buffers
(`vendor/zenoh-pico/src/transport/manager.c` @ `static z_result_t _z_new_transport_client(`): a
`z_malloc` of the link's struct, `_z_open_link`, then `_z_unicast_transport_create`.

## 4. Causes

- **The connect is written twice.** `connect_within` begins a non-blocking connect
  (`connect_started_with`, 206 B inlined), then waits on the clock: two clock reads a turn, the
  remaining wait, `poll_writable`, and `SO_ERROR` read through `connected` and `connect_error`.
  zenoh-pico's is one blocking `connect`. The wait blocks the caller either way: the old body
  loops until its bound before it returns, as the blocking call does, so moving the wait into the
  kernel changes neither how long the engine's turn is held nor what it can drive meanwhile. A
  build that must drive other links during a dial leaves the dial under way (`dial-in-flight`,
  `PendingStream`), which neither form of `connect_within` serves.
- **The bound in the kernel.** Linux and Android bound a blocking connect by the socket's send
  timeout (`SO_SNDTIMEO`) and answer `EINPROGRESS` once it is spent, which the dial reads as
  `ETIMEDOUT`. The socket is set non-blocking right after the connect, so the send timeout bounds
  nothing afterwards: a non-blocking send never waits. A signal that ends the call does not end the
  connect; the answer is waited for once more (`poll_writable`, then `SO_ERROR`), as the old body
  read `EINTR` as a connect under way. Other systems keep the begun connect and the clock.
- **The buffers travel.** A dial claims its link's buffers first (`dial_buffers`), carries the
  claimed pair through `made_now` by value, and lets it go on every refusal of the socket: the
  `?` at line 789, the pair taken apart at 815 and dropped at 834, about 340 B in peer and api.
  A port's own link and each accept claim theirs too, before or after the socket, each with its
  own refusal path.
- **What the peer sees once the buffers follow the socket.** A dial whose session's tables are
  full now makes its socket, a `tcp/` connection, before it is refused `Exhausted`, and the
  connection is closed with the refusal: the other end sees a connection accepted and closed at
  once, with no `InitSyn` on it. Before, such a dial was refused before any socket and the other
  end saw nothing. A port's accept already worked so (a connection off the port, then the claim),
  and zenoh-pico's open does too (the link opened, then the transport created). A `udp/` dial binds
  a socket and closes it, which the other end does not see.

## 5. Target structure

1. **One connect** (`lopen-1`): on Linux and Android `connect_within` is the blocking connect under
   `SO_SNDTIMEO`, then non-blocking. Deletes: the inlined copy of `connect_started_with`, the
   clock loop and `connected` in it. Target: `connect_within` about 450 B (from 766 / 766 / 771).
2. **One claim, after the socket** (`lopen-2`): `LinkShape::link_over(over, rx, place)` claims the
   buffers an `RxAsk` names and writes the link through `LinkPlace::link`, out of line, the one
   body a dial made in its call, a port's own link and each accept open through. Deletes:
   `LinkShape::buffers`, `LinkShape::datagram_buffers`, the buffers carried by `made_now` and
   let go on its refusals, `IpLinks::dial_buffers` outside `dial-in-flight`. Target:
   `begin_initiator_for` 1,500 / 2,200 / 2,250.
3. **One datagram open** (`lopen-3`, withdrawn by reading): `PosixUdpSocket::open` and
   `bind_on_interface` as one body, as `_z_udp_unicast_open` is. In the client `bind_on_interface`
   is 659 B, of which its own lines (`net.rs` 960 to 977) and the interface's lookup
   (`first_interface_in`, `interface_named`) are about 450, and `set_multicast_interface` 55: the
   work zenoh-pico's open spends about 470 B of its 590 on (the `getifaddrs` walk, the bind,
   `IP_MULTICAST_IF`). `open`'s 356 B carry what pico's does not: the port read back
   (`getsockname`, lines 1016 to 1022, about 85 B), which the link's locator reads. One body
   saves a call's frame, tens of bytes, as `drv-K1` (`driver-links.md` § 7.4) found for the bind.

Target per case after 1 and 2: OPEN over by about 3,700 / 3,300 / 3,500 (api / client / peer), estimates until `lopen-1` and `lopen-2` are measured.
### 5.1 Work the zenoh-pico preset's images carry that zenoh-pico does not do

What is left after 1 and 2, read work by work. The client and the peer images are built without
`policy-selection` (`cargo tree -e normal,build,features -i wz-session-core` of their features:
only a dev-dependency names it), so every policy's domain there is its default alone, zenoh-pico's
value; the api image names `config-policy`, whose doors select a policy after the build, so its
domains hold every value.

| work | wz B (client / peer / api) | zenoh-pico | what turns it on | off in the zenoh-pico preset | what changes when off | test |
|---|---:|---|---|---|---|---|
| a `udp/` dial's socket bound to the device the endpoint's `iface` names | 129 / 137 / 135: `dial_socket`'s `Device` arm (`udp_link.rs` line 684) 68 / 76 / 74, `bind_to_device` 61 | binds to the interface's address | policy `udp-interface-bind` = `device`, zenoh's and zenoh-c's own value | already off in the client's and the peer's domain; linked because the value rides in a field of the stack (`LinkShape::interface_bind`), which no build folds. `lopen-4` reads it by the domain. Stays in api, whose documents may select it | nothing a program sees: a document stating `device` is refused by name in a build whose domain leaves it out, as before | `a_value_carried_outside_a_bound_is_the_builds_where_the_domain_is_one`; `udp_link::` 63 tests under a full domain |
| a TCP socket left at the kernel's keep-alive | the `OsDefault` arm of `keep_alive`, a few bytes | sets `SO_KEEPALIVE` | policy `tcp-keepalive` = `os-default`, zenoh's | as above: `lopen-4` | as above | `a_dial_and_a_listener_keep_alive_as_the_value_they_were_given`, its domain held full by the tests' `policy-selection` |
| a host name resolved, its addresses walked | `dial::begin` 863, `dial::dial_step` 310 | does it: `getaddrinfo` in `_z_tcp_endpoint_init` (71 + 96 B) and `connect` over each `ai_next` in `_z_tcp_posix_open` | none: an endpoint that names a host is zenoh-pico's contract | no | | |
| a dial's socket bound to the node's address, its port read back | 217 / 219 / 219: `dial_bind` 109 / 117 / 117, `unspecified_like` 25 / 19 / 19, `getsockname` in `open` (`net.rs` lines 1016 to 1022) 83 | binds nothing without `iface`; reads the ends only when a program asks (`_z_socket_get_endpoints`, 442 B, api) | none | no: the link's local end is read by the row's fit (`udp_link::datagram_fits`) and the link's facts | a design of its own: the local end read where it is asked for | |
| a dial's connect bounded | `dial_within_for` 124 / 161 / 161, one `setsockopt` after `lopen-1` | no bound (`SO_RCVTIMEO` does not bound a Linux connect) | the open's timeout, not a policy | no: a host that drops the SYN would hold the open for the kernel's minutes | | |
| a stream dial left under way | 0 | | `dial-in-flight` | not built in the three images | | |

`lopen-4` (`links-open-e3-1218`) adds `PolicyValue::in_build`, the build's default where the domain is
one value (a `const` block, as `Bound::get`'s), and reads `udp-interface-bind` and
`tcp-keepalive` through it where the stack carries them. Target: 130 to 150 B in the client and
the peer, 0 in api.

The same leak is wider than this cell: a policy's value kept in a field of a runtime and not in a
`Bound` links the code of every value in a build whose domain is one. Fields of a policy's type
outside tests at `origin/main`: `MulticastLoopback` (`wz-capi-coop` `scout_port.rs`,
`look_up.rs`, `scout/autoconnect.rs`), `SnResolution` and `Reconnect` (`engine.rs`),
`SubscriberOverload` (`engine/path_tasks/dispatch.rs`), `HandshakeSieve` (`stream_link.rs`), and
`bool`s a policy sets (`reads_dial_addresses`, `reads_through`). Each is a step of its cell read
through `in_build`; none is measured here.

### 5.2 The session job's walk

zenoh-pico's walk over a session's locators is `_z_open_connect_locator` (1,353 / 1,353 / 1,385),
`_z_open_locators` (407 / 407 / 410) and `_z_open_locators_peer` (330 / 427 / 427), in its session job; wz's is in the
links job (`dial::begin`, `dial::dial_step`, `dial::held`) and in the engine
(`Session::open_links`, `Session::dial_besides`). A family that reads the two as one work, for
the register's coordinator to place: wz `wz_runtime_coop::dial::(begin|begin_in|begin_held|held|dial_step)`,
`::open_links$`, `::dial_besides$`; zenoh-pico `^_z_open_connect_locator$`, `^_z_open_locators(_peer)?$`.
Moved there, OPEN loses 1,245 B of wz (`dial::begin` 863, `dial_step` 310, `held` 72) in each image.

## 6. Steps

| step | branch | change | estimate | measured |
|---|---|---|---|---|
| `lopen-1` | `links-open-e2-1218` (`749b6d5d58`) | `I33ac245a45ed5092bb400a8ae44afbe20a11674c` | 150 to 300 | pending |
| `lopen-2` | `links-open-e1-1218` (`9ec6618452`) | `I0445286c04748a1bdb491ae6bcf626a490318ea9` | 250 to 450 | pending |
| `lopen-3` | none | none | withdrawn | tens of bytes, by reading |
| `lopen-4` | `links-open-e3-1218` (`b21952f25d`) | `I9c3673e1bbaced2b426c61752091aceaeee085c4` | 130 to 150 (client, peer), 0 (api) | pending |
