# The API twin's driver, read by body (AD-1), and the steps it gives

Status: a reading and a design, 2026-12-09. The reading is one run of
`size_ledger_gate.py --explain --bodies` on `pico-api-coop-nostd` at `f5d1102e86` (main of
2026-12-08), against zenoh-pico `6a881c21dad1` as the same build. Nothing here was built or measured
beyond that run. It is step AD-1 of `size-steps.md` 7.1, which names the driver area of this case as
the one with no design at its scale (`closure.md` 1.2).

## 1. The reading

The case's areas on that run: 600,873 B against 302,040 (1.99). The driver area is 70,775 against
26,084 (2.71), +44,691, the second excess after sessions. Of wz's 70,775:

- 19,996 B are language runtime code inlined into driver bodies and counted by their caller's file
  (zenoh-pico: 742);
- 5,041 B are code of no source line counted by the file of their frame, and 1,600 B by their
  body's symbol.

By job, each wz module placed with the zenoh-pico files that do the same work:

| job | wz modules | wz | zenoh-pico files | pico | over |
|---|---|---:|---|---:|---:|
| D1 faces and their link life, the tasks | `faces` 13,702, `link_region` 1,658, `once_rows` 1,612, `session_drive` 1,025, `pump_rows` 645, `link_body` 535 | 19,177 | `background_executor.c` 3,160, `executor.h` 2,537, `executor.c` 1,073 | 6,770 | +12,407 |
| D2 unicast sockets and links | `net` 4,187, `stream_link` 3,251, `ip_stack` 1,932, `erased_socket` 1,853, `udp_link` 1,802, `stream` 1,387, `dial` 688 | 15,100 | `tcp_posix.c` 1,562, `udp_posix.c` 1,497, `link.c` 1,468, `unicast/udp.c` 789, `unicast/tcp.c` 771, `network.c` 444 | 6,531 | +8,569 |
| D3 group and scout sockets | `runtime_posix::multicast` 6,494, `interfaces` 2,817, `transport::state` 2,543, `net::multicast` 981, `scouting` 843, `group_drive` 1,323, `group_transport` 526 | 15,527 | `udp_multicast_posix.c` 3,188, `multicast/udp.c` 891, `endpoints.c` 495 | 4,574 | +10,953 |
| D4 locks, time, the platform | `wz_host_sync` 4,978 (175 bodies), `in_place` 2,205 (136 bodies), `unix` 1,033, `sync` 934, `os::unix` 869 | 10,019 | `system.c` 2,655, `platform.c` 313 | 2,968 | +7,051 |
| D5 the receive walk placed in the driver | `driver_loop` 2,279 | 2,279 | none here | 0 | +2,279 |
| D6 the library's own runtime | `wz_cdylib_runtime` 2,983 (`reported_at` 1,055) | 2,983 | none | 0 | +2,983 |
| D7 locator text and link configuration | `locator_text` 673 (the grammar is in sessions) | 673 | `endpoint.c` 3,154, `config/udp.c` 499, `config/tcp.c` 363, `address.c` 509 | 4,525 | -3,852 |
| the rest | 113 smaller modules | 5,017 | 6 smaller files | 716 | +4,301 |

What the table says:

- **The bodies are copies of one type stack.** The largest bodies of D1 to D3 are methods of
  `TransportState<Face<PosixClock, IpLinks<PosixUdpSocket, PosixTcpDial, NoDial, HostGroups<..>,
  OnLent<OneFace>, NoLink, OneOf<..>>>>` and `Session<IpLinks<..>>`: the socket and face code is
  instantiated over the engine's whole link stack, and every `Option`, slice and `Result` step of
  core it calls is inlined into each copy. That is where the 19,996 B of inlined language runtime sit.
- **One body holds a tenth of the excess.** `TransportState::open_group` is 6,935 B in this area
  (7,482 whole): the group's open, the interface walk, the bind and the join of each interface, in
  one generic body. zenoh-pico's `_z_listen_udp_multicast` is 1,454 and `_z_open_udp_multicast` 575.
- **The lock is in line at every site.** `wz_host_sync` lines are in 175 bodies and `in_place`'s in
  136; the lock functions themselves are 584 B (`Mutex::lock` 295, `RawLock::lock_contended` 196).
  What costs is the acquire and the release inlined at each door, not the lock.
- **The tasks are not the excess.** zenoh-pico's executor (6,770) is the same job as wz's face
  supervision, and wz's is twice it because `LinkSupervisor` and `TablePlace` are generic over the
  link stack, not because they do more.

## 2. Steps

Each lands under its job's bound, the zenoh-pico column (`size-steps.md` 2), read on the ledger row
of the job. None is a step of `control-plane-one-body.md` (CP-1 to CP-8 move the control plane,
none of these bodies).

| step | change | job | expected |
|---|---|---|---:|
| AD-2 | one socket driver table: unicast udp, tcp, the group and the scout reach their sockets through one `&'static` entry set a link kind (open, read, write, close, wait), and `IpLinks` holds a kind and a socket, so no socket body is compiled per link stack (the S6 form of `base-driver.md`, applied to the four kinds) | D2, D3 | -8,000 to -12,000 |
| AD-3 | the group's open as rows: the interfaces a config names, read once into a fixed table by `interfaces`, then one non-generic `open_group(rows, &dyn GroupSocket)` binds and joins each; `ScoutMembers::open` is the same body over the scout's rows | D3 | -4,000 to -6,000 |
| AD-4 | one lock a session at the façade (`c-abi-architecture.md` 4): a door takes the session's lock through the out-of-line `lock_called` once a call, and the values beneath it hold no lock of their own where `face-send-places` (C26) is off | D4 | -4,000 to -6,000 |
| AD-5 | the face supervisor over rows: `LinkSupervisor` and `TablePlace` read a face's link through the AD-2 entry set and are compiled once, not once per link stack; the life of a face stays the transport's (SS-11, 6b-6) | D1 | -6,000 to -9,000 |
| AD-6 | `reported_at`: the panic report written through the library's one text writer, its location a static | D6 | -500 to -800 |

Sum: -22,500 to -33,800 against +44,691, the area at 37,000 to 48,300 (1.42 to 1.85). What is left
is D1's and D2's form beyond the estimates, D5 (the receive walk counted here, which the ledger's
rules may place in transport by the D9 principle), and the inlined language runtime that does not fall
with the copies, which only a reading by line tells.

## 3. Reading to make before AD-2 lands

- AD-1b: the language runtime inlined into the driver, by body and line:
  `size_ledger_gate.py --explain --lines 'TransportState.*open_group|LinkSupervisor|StreamFlow|IpLinks'
  pico-api-coop-nostd`. It says which of the 19,996 B are copies AD-2 and AD-5 remove and which are
  one body's own.
- The same reading of the group's sessions-area bodies (`GroupStep::read_one` 7,246,
  `Session::group_look` 5,372, `Session::step_group` 3,095): the multicast plane is +47,156 over
  zenoh-pico's 14,296 across the areas, the largest feature excess after the driver, and its own
  design (`feat-mcast.md`) is read again against it before a step is written.
