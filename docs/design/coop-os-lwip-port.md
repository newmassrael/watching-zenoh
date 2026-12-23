# The lwIP and FreeRTOS host as a port of the cooperative engine

Status: design, 2026-12-19.

Stage 2 of the one-engine ruling of 2026-12-19: the lwIP and FreeRTOS host
moves out of `wz-session-lwip` and becomes a port of the cooperative engine, the way `os-host`
and `os-zephyr` already are. This note writes no code and designs no trait and no type. It states
what `wz-session-lwip` does today, which of its bodies are already implementations of the engine's
port traits, which bodies belong to the second engine and are deleted with it, where the port the
engine has does not reach yet (file and line only), zenoh-pico's own lwIP port read line by line,
and the bytes each case is held to. The atomic store does not parse it. Lines are of the tree at
`05ecfa8170`; zenoh-pico is the submodule `vendor/zenoh-pico` at its pinned 1.10.2.

## 1. What `wz-session-lwip` does today

The crate is the MCU session shell over lwIP's raw API (`NO_SYS=1`, `wz-link-lwip`). It serves
two engines, neither of which is the cooperative engine the C libraries run on (`wz-capi-coop`):
the pump engine of `wz-runtime-coop` (`owned_session`, `session_drive::SessionPump`,
`OwnedPump`, `RouterSessionTask`) in its heap form, and the slot profile (`session-slot`:
`ip_stack::IpStack`, `session_drive::PumpSlots`, `DriverPump`, `udp_lanes`, and the
`slot_*` modules of `wz-session-mcu`). Each body is read below by what it is bound to and where
it goes: **port** (an implementation of a trait the cooperative engine already names, which moves
into the port and stays), **delete** (a body of the second engine, deleted with it), **test**.

| `crates/wz-session-lwip/src/` | what | bound to | goes |
|---|---|---|---|
| `lib.rs:68-86` | re-exports of `wz-session-mcu`'s `admin_fixed`, `admin_node`, `admin_status`, `app_layer`, `dial`, `admin_host`, `connect_manager`, `decision_log` | the second engine's session shell | delete |
| `datagram.rs:167-411` | `LwipDatagramError`, `LwipDatagram`, `impl DatagramSocket for LwipDatagram` (`:258`) | `wz-runtime-coop/src/udp_link.rs:153` `DatagramSocket`, the trait the host's and Zephyr's sockets implement | port |
| `datagram.rs:133-165` | `LWIP_LINK_TX_SLOTS`, `LwipSockets`, `LwipIpLinks`, `LwipIpLink`, `lwip_ip_links` | `wz-runtime-coop/src/ip_stack.rs:249` `IpLinks`, the links `wz-capi-pico/src/coop_host.rs:29` and `:233` name | port |
| `datagram.rs:75-131`, `:229-244` | `LwipSocket`, `AdmittedLane`, `LwipIpStack`, `LwipBody`, `LwipPump` (slot form), `NO_RX`, `lwip_ip_stack`, `LwipLinks::bind_listener` | slot: `ip_stack.rs:1738` `IpStack`, `session_drive.rs:5528` `DriverPump`, `udp_lanes.rs:190`, `:221` | delete |
| `links.rs:37-46` | `StackHandle`: `Rc<LwipLink>`, or `&'static LwipLink` on the slot profile | the handle a port holds the stack by | port keeps the `&'static` form (`wz-link-lwip/src/lib.rs:634` `init_static`); the `Rc` form is deleted |
| `links.rs:48-58` | `LwipPump` (heap form), `LwipLinkParts` | pump: `ip_link.rs:494` `OwnedLink`, `owned_session.rs:154` `OwnedLinkParts` | delete |
| `links.rs:60-124` | `LwipLinks`: the network a socket is bound in (`DatagramSocket::Net`) | `IpLinks::in_net` (`ip_stack.rs:556`) | port |
| `session_drive.rs:1-88` | `LwipSession`, `session_actions`, `spawn_session`, the re-export of `SessionDriveConfig` and `SessionRole` | pump: `owned_session.rs:383` `owned_actions`, `:527` `spawn_owned_session` | delete |
| `stream.rs:47-344` | `DIAL_TIMEOUT_MS`, `Service`, `pump`, `LwipTcpStream` (`impl StreamSocket`, `:75`), `LwipTcpDial` (`impl StreamDial`, `:303`) | `stream_link.rs:175` `StreamSocket`, `:622` `StreamDial` | port |
| `stream.rs:346-355` | `LwipTcpStack` | slot: `IpStack` | delete |
| `stream.rs:357-441` | `LwipTcpListen`, `impl StreamListen` (`:408`) | `stream_link.rs:780` `StreamListen` | port (gap G3) |
| `listener.rs:1-44` | `SessionListener`, `Admission` | slot: `wz-session-mcu/src/slot_listener.rs` | delete |
| `session_host.rs:1-184` | `DialTarget`, `SessionHost` | slot: `wz-session-mcu/src/slot_host.rs`, `PumpSlots` (`session_host.rs:23`) | delete |
| `slot_node.rs:1-261` | `SlotAdminNode` | slot: `wz-session-mcu/src/slot_admin.rs`, `connect_manager.rs` | delete |
| `multicast_drive.rs:56-118` | `LwipMulticastDriver`: the group socket, joined at bind | the group socket a joiner opens | port (gap G2) |
| `multicast_drive.rs:120-215` | `LwipGroupTransport`, `impl GroupTransport` (`:150`) | `group_transport.rs:84` `GroupTransport` | port (gap G2) |
| `multicast_drive.rs:37-54`, `:216-525` | re-exports of `wz_session_mcu::group_drive`; `run_multicast_session`, `run_multicast_session_with_shutdown`, `run_multicast_session_rejoining`, `MulticastSession`, `multicast_session_task`, `spawn_multicast_session`, `MulticastSeed`, `spawn_multicast_session_seeded` | pump: `wz-session-mcu/src/group_drive.rs` over `CoopLocalSet` | delete |
| `multicast_drive.rs:527-618` | `SlotGroupTransport`, `MulticastRef`, `MulticastSlots` | slot: `group_drive`'s table | delete |
| `two_session_tests.rs`, `tx_pool_session_tests.rs`, `tests/` (20 files) | the pump's and the slot profile's sessions over lwIP | the two engines | delete with them |
| `datagram.rs:413-`, `links.rs:148-`, `stream.rs:442-`, `multicast_drive.rs:619-` | the tests of the bodies above | as their bodies | the port rows' tests move with them; the rest are deleted |

The three other values of the port are already written and stay where they are:
`crates/wz-runtime-freertos/src/lib.rs:53` `FreertosClock` (`ClockSource`, `:55`), `:130`
`FreertosEntropy`, `:170` `FreertosEpoch`, and `:201` `FreertosAllocator`.

The port's bodies move into `wz-link-lwip`, lwIP's own crate, as Zephyr's sockets are
`wz-runtime-zephyr`'s (`net.rs`, `stream.rs`): lwIP is the stack of a FreeRTOS image and of a
bare-metal one alike (`deploy/mcu-qemu-demo` has no FreeRTOS), so the sockets do not go into the
FreeRTOS crate. No crate is added; once the port rows have moved and the delete rows are gone,
`wz-session-lwip` holds nothing and is deleted whole.

## 2. The port the cooperative engine already has

`crates/wz-capi-pico/src/coop_host.rs` is the engine's port: `Session::open` takes the links,
the clock, the random source and the wall clock as values, and each system is one module of the
same names (`os_host`, `:24-202`; `zephyr_host`, `:222-302`), chosen by a feature
(`crates/wz-capi-pico/Cargo.toml:153` `os-zephyr`, `:185` `os-host`) and refused by name when
none is named (`crates/wz-capi-pico/src/lib.rs:161-165`). The platform exports' host layer is the
same split (`crates/wz-capi-pico/src/os/mod.rs:15-29`: one backend file per host, providing the
names listed there).

The lwIP host (`os-lwip`, the ruling's name) is a third module of those names, its values all
existing types implementing existing traits:

| name | `os-zephyr` | `os-lwip` |
|---|---|---|
| `Links` | `IpLinks<ZephyrUdpSocket, ZephyrTcpDial, NoDial, NoGroups, LinkCount>` made by `IpLinks::new` (`Net = ()`, `ip_stack.rs:542`) | `IpLinks<LwipDatagram<&'static LwipLink>, LwipTcpDial<..>, NoDial, NoGroups, LinkCount>` made by `IpLinks::in_net` (`ip_stack.rs:556`) over `LwipLinks`, as `lwip_ip_links` does (`datagram.rs:160-165`) |
| `Clock` | `ZephyrClock<TICK_HZ>` | `FreertosClock<TICK_HZ>` |
| `Entropy` | `ZephyrEntropy` | `FreertosEntropy` (gap G5) |
| `Epoch` | `ZephyrEpoch` | `FreertosEpoch` |
| platform exports | `src/os/zephyr.rs` | a backend of the names `os/mod.rs:21-29` lists, as zenoh-pico's `system/freertos/system.c` is (section 4) |

## 3. Where the port does not reach yet

Each is stated by file and line; none is designed here.

- **G1, lwIP's threads.** `wz-link-lwip` runs lwIP's raw API under `NO_SYS=1` in one context
  (`crates/wz-link-lwip/src/lib.rs:52-60`). The C library's read task is a thread beside the
  program's (`crates/wz-capi-pico/Cargo.toml:131-133`). zenoh-pico's `freertos_lwip` runs lwIP's
  socket API, whose own thread serializes the stack (`#include "lwip/sockets.h"` in each of its
  four lwIP files, section 4). An `os-lwip` build of more than one thread calls lwIP from two:
  either the single-threaded arm only, or a lock around the stack's calls. A decision, not made
  here.
- **G2, groups.** The engine joins a group through `GroupJoiner`
  (`crates/wz-runtime-coop/src/group_transport.rs:1190`), whose transport is a `SplitGroup`
  (`:294`). lwIP's `LwipGroupTransport` implements `GroupTransport` alone
  (`multicast_drive.rs:150`), and the host's joiner is over the host's sockets
  (`crates/wz-capi-coop/src/host_group.rs:31-36`). Until it is met, `os-lwip`'s links name
  `NoGroups`, as `os-zephyr`'s do.
- **G3, the `tcp/` listener.** `LwipTcpDial`'s listener is `NoListen`
  (`stream.rs:309-313`): the listener is a `static` the image declares and starts
  (`stream.rs:361-363`), reached today only by the slot stack's acceptor. A listening `os-lwip`
  build has no `tcp/` port until the dial names `LwipTcpListen`.
- **G4, a socket held on two threads.** `LwipDatagram` holds `Cell` and `RefCell`
  (`datagram.rs:45`) and `LwipLinks` an `Rc` by default (`links.rs:41-42`). The single-threaded
  arm counts a link's handles in one task's form (`OneTask`), which they fit; the arm of many
  threads does not. It follows G1.
- **G5, the random source.** `FreertosEntropy` reads the board's `xApplicationGetRandomNumber`
  (`crates/wz-runtime-freertos/src/lib.rs:108-113`), the hook of FreeRTOS+TCP; zenoh-pico's
  `freertos_lwip` reads `LWIP_RAND()` (section 4). Both are a board's; which one the port names is
  stated with the port.
- **G6, the heap.** `IpLinks` is of the heap form (`ip_stack.rs:248`, `alloc` and not
  `session-slot`), so `os-lwip` takes `alloc` (`FreertosAllocator` over `pvPortMalloc`, as
  zenoh-pico's `z_malloc` is) until stage 1 takes `alloc` out of the core crates.
- **G7, the read's wait.** `LwipDatagram::wait_readable` polls lwIP's loopback and timers once and
  returns (`datagram.rs:357-360`): under `NO_SYS` nothing else moves the stack. zenoh-pico's read
  blocks in `lwip_select` for its timeout (section 4). A read task over `os-lwip` spins where
  zenoh-pico's sleeps until a datagram or the timeout.
- **G8, the tick rate: met.** `os-zephyr` reads the kernel's tick rate from the image's build
  (`coop_host.rs`, `tick_hz_from_build!`), and `os-lwip` the `configTICK_RATE_HZ` of the config the
  kernel is built with (`freertos_sys::tick_rate_hz!`, from `WZ_FREERTOS_CONFIG`). A build given no
  config is refused, and so is a `FreertosClock<TICK_HZ>` of another rate than its kernel's.

## 4. zenoh-pico's lwIP port, line by line

zenoh-pico's FreeRTOS and lwIP platform is `cmake/platforms/freertos_lwip.cmake` @
`set(ZP_PLATFORM_SYSTEM_LAYER freertos_lwip)`: `src/system/freertos/system.c`,
`src/system/socket/lwip.c`, `src/link/transport/tcp/tcp_lwip.c`,
`src/link/transport/udp/udp_lwip.c`, and with multicast `udp_multicast_lwip.c` and
`udp_multicast_lwip_common.c`. Every lwIP call is the socket API. Paths below are under
`vendor/zenoh-pico/`.

| zenoh-pico `path` @ needle | what | wz |
|---|---|---|
| `src/system/freertos/system.c` @ `z_clock_t z_clock_now(void) { return xTaskGetTickCount(); }` | the clock: the kernel tick, with its overflow count in wz | `FreertosClock`, `wz-runtime-freertos/src/lib.rs:55` |
| `src/system/freertos/system.c` @ `return LWIP_RAND();` | the random source on lwIP | `FreertosEntropy` reads another hook (G5) |
| `src/system/freertos/system.c` @ `return pvPortMalloc(size);` | the heap | `FreertosAllocator`, `:166` |
| `src/system/freertos/system.c` @ `gettimeofday(&now, NULL);` | the wall clock | `FreertosEpoch` over the board's `wzApplicationGetTimeSinceEpoch`, `:127-145` |
| `src/system/freertos/system.c` @ `vTaskDelay(pdMS_TO_TICKS(time));` | the sleep | a name of the platform exports' backend (`os/mod.rs:23`) |
| `src/system/socket/lwip.c` @ `int res = lwip_select(max_fd + 1, &read_fds, NULL, NULL, &timeout);` | the read's wait on every socket of the session | `DatagramSocket::wait_readable`, `datagram.rs:357`, and `StreamSocket::wait_readable`, `stream.rs:147` (G7) |
| `src/system/socket/lwip.c` @ `lwip_close(fd);` | a socket's close | the drop of the socket's `udp_pcb` (`wz-link-lwip`) |
| `src/link/transport/udp/udp_lwip.c` @ `return (size_t)sendto(_z_lwip_socket_get(sock), ptr, len, 0, endpoint._iptcp->ai_addr, endpoint._iptcp->ai_addrlen);` | a datagram sent, copied by lwIP into a pbuf | `LwipDatagram::send_to`, `datagram.rs:339` |
| `src/link/transport/udp/udp_lwip.c` @ `ssize_t rb = recvfrom(_z_lwip_socket_get(sock), ptr, len, 0, (struct sockaddr *)&raddr, &addrlen);` | a datagram read, copied into the session's buffer | `try_recv`, `datagram.rs:372`, and `lend_recv`, `:383`, which reads it where lwIP queued it, with no copy |
| `src/link/transport/udp/udp_lwip.c` @ `static z_result_t _z_udp_lwip_listen(` | no `udp/` listener on lwIP: it returns `_Z_ERR_GENERIC` | `LwipDatagram::bind`, `datagram.rs:280`, binds a port |
| `src/link/transport/udp/udp_lwip.c` @ `z_result_t _z_udp_unicast_interface_iterator_init(` | the interfaces of a `udp/` link | `interfaces_of`, `datagram.rs:313` |
| `src/link/transport/tcp/tcp_lwip.c` @ `static z_result_t _z_tcp_lwip_open(` | a `tcp/` dial: `SO_RCVTIMEO`, `SO_KEEPALIVE`, `TCP_NODELAY`, `SO_LINGER`, `connect` | `LwipTcpDial::dial`, `stream.rs:318`, its keep-alive `keeping_alive`, `:245`; no linger |
| `src/link/transport/tcp/tcp_lwip.c` @ `static z_result_t _z_tcp_lwip_listen(` and `static z_result_t _z_tcp_lwip_accept(` | a `tcp/` listener and its accept | `LwipTcpListen`, `stream.rs:364`, `accept`, `:422` (G3) |
| `src/link/transport/udp/udp_multicast_lwip_common.c` @ `z_result_t _z_lwip_udp_multicast_open(` and `z_result_t _z_lwip_udp_multicast_listen(` | a group's send and receive sockets | `LwipMulticastDriver`, `multicast_drive.rs:62` (G2) |
| `include/zenoh-pico/system/platform/freertos/lwip.h` @ `static inline int _z_lwip_socket_get(_z_sys_net_socket_t sock) { return sock._socket; }` | a socket is a descriptor of lwIP's socket layer | a socket is a `udp_pcb` in a cell (`wz-link-lwip`) |

The difference that is not a line: zenoh-pico's image links lwIP's socket layer and runs its
`tcpip` thread; wz's links the raw API and no thread of lwIP's. Neither side's bytes for it are
measured (section 6).

## 5. The steps, and what they delete

1. **The port.** The port rows of section 1 move into `wz-link-lwip`, with their tests; the
   `os-lwip` feature and its module of `coop_host.rs` and its platform exports' backend are
   written over them (section 2), its links naming `NoGroups` and the single-threaded arm (G1, G2,
   G4). Deletes nothing yet: the second engine's images still name the bodies through
   `wz-session-lwip`, which re-exports them from their new place.
2. **An lwIP image on the cooperative engine.** The C library built with `os-lwip`, as
   `deploy/zephyr-capi-pico` builds it with `os-zephyr`, and run where the FreeRTOS images run.
3. **The second engine's lwIP bodies deleted.** Every delete row of section 1, then
   `wz-session-lwip` whole. This is the step stage 4 waits on for lwIP: until it lands,
   `wz-session-lwip` is a caller of `wz-runtime-coop`'s `owned_session.rs` (1,104 lines),
   `session_drive.rs`'s pump (`SessionPump` `:3931`, `RouterSessionTask` `:5170`,
   `DriverPump` `:5528`, `PumpSlots` `:5635`), `ip_stack.rs`'s `IpStack` (`:1738`),
   `udp_lanes.rs` (514 lines) and `wz-session-mcu`'s `slot_*`, `group_drive` and
   `connect_manager`. Those bodies have other callers this replacement does not move (allocator-less
   builds, `deploy/host-slot-node`, `deploy/zephyr-admin-node`, `deploy/nodes/generated/slot-*.rs`,
   `wz-mcu-session-acceptor`, `wz-mcu-multicast-e2e`): stage 4 waits on those as well, which are
   stages 1 and 3.

The images that name `wz-session-lwip` or the second engine over lwIP today, each of which moves
onto `os-lwip` or goes with the second engine at step 3 (the coordinator's decision, per image):
`deploy/mcu-admin-node`, `deploy/mcu-freertos-demo` (through `wz-mcu-session-acceptor`),
`deploy/mcu-qemu-demo`, `deploy/mcu-session-acceptor`, `deploy/mcu-multicast-e2e`,
`deploy/mcu-link-noalloc-probe` (`wz-link-lwip` alone), `deploy/zephyr-admin-node`
(`net_lwip.rs`, `fixed_tcp.rs`).

## 6. Bytes and RAM, case by case

- **`nostd`, `pdef`, `api`, `ship` (the landing's verdict):** target 0 at every step, flash and
  RAM. None of the four links `wz-session-lwip`, `wz-link-lwip` or `wz-runtime-freertos`:
  `cargo tree -p wz-capi-pico -e normal -i <crate>` matches no package for any of the three at the
  base. Measured: none, as no step has a tip yet.
- **The `os-lwip` image:** no measurement. The size ledger has no such case (its five cases are
  the host's cooperative builds, `deploy/size_ledger.json`), no lane builds zenoh-pico's
  `freertos_lwip` platform, and the image does not exist before step 2. Its target is the owner's
  rule for every cell: flash and RAM at most zenoh-pico's `freertos_lwip` image of the same
  capabilities, measured on the same board and compiler; the zenoh-pico image is to be built for
  it, as stage 3 needs one for Zephyr.
- **The lwIP images of the second engine (section 5's list):** no measurement here. The size
  ledger holds none of them, and step 3 removes or moves them rather than shrinking them.
