# The API twin's driver, read by body (AD-1), and the steps it gives

Status: a reading and a design, 2026-12-09, corrected the same day by the reading by line
(AD-1b, section 3), which withdrew AD-2 and AD-5. The first reading is one run of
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

- **The bodies are not copies.** The largest bodies of D1 to D3 are methods of
  `TransportState<Face<PosixClock, IpLinks<PosixUdpSocket, PosixTcpDial, NoDial, HostGroups<..>,
  OnLent<OneFace>, NoLink, OneOf<..>>>>` and `Session<IpLinks<..>>`, and the image holds that link
  stack once: every one of the 922 names of `IpLinks` in the run is the same instance (AD-1b). The
  driver bytes of the bodies grouped by the function they are, with their type arguments taken off,
  hold under 1,000 B in more than one body. The 19,996 B of inlined language runtime are each body's
  own, not a copy's.
- **One body holds a tenth of the excess.** `TransportState::open_group` is 6,935 B in this area
  (7,482 whole): the group's open, the interface walk, the bind and the join of each interface, in
  one generic body. zenoh-pico's `_z_listen_udp_multicast` is 1,454 and `_z_open_udp_multicast` 575.
- **The lock is in line at every site.** `wz_host_sync` lines are in 175 bodies and `in_place`'s in
  136; the lock functions themselves are 584 B (`Mutex::lock` 295, `RawLock::lock_contended` 196).
  What costs is the acquire and the release inlined at each door, not the lock.
- **The tasks are what the faces do.** zenoh-pico's executor (6,770) is the same job as wz's face
  supervision. `LinkSupervisor` and `TablePlace` are compiled once, so wz's is nearly three times
  it for what the supervision does (the dial and its retry, the admission, the idle wait, the link's
  end), which no step here moves.

## 2. Steps

Each lands under its job's bound, the zenoh-pico column (`size-steps.md` 2), read on the ledger row
of the job. None is a step of `control-plane-one-body.md` (CP-1 to CP-8 move the control plane,
none of these bodies).

| step | change | job | expected |
|---|---|---|---:|
| AD-2 | withdrawn by AD-1b: one socket driver table removes the bodies compiled for a second link stack, and this image compiles one | D2, D3 | 0 |
| AD-3 | the group's open: its parts, each read out of line once (section 3), are the plan of its keys (`LinkPlan::resolve` 3,129), the joined socket (`joined_on` 1,252), the join with its port and buffer (`host_group::join` 1,832), the transport with the kernel's filter of its own datagrams (`with_rx` 876, the filter 626) and `open_group`'s own 1,111, against zenoh-pico's 2,029 (`_z_listen_udp_multicast` 1,454, `_z_open_udp_multicast` 575). Each part is the code of a locator key zenoh-pico has not (`#iface=` of either family, `#join=`, `#ttl=`, `#bind=`, `#dscp=`), so the step is a design of the plan's code, not of its form | D3 | none before that design |
| AD-4 | one lock a session at the façade (`c-abi-architecture.md` 4): a door takes the session's lock through the out-of-line `lock_called` once a call, and the values beneath it hold no lock of their own where `face-send-places` (C26) is off | D4 | -4,000 to -6,000 |
| AD-5 | withdrawn by AD-1b: `LinkSupervisor` and `TablePlace` are compiled once already | D1 | 0 |
| AD-6 | `reported_at`: the report's writers (`text`, `number`, `put`) one body each, out of line (landed 2026-12-09: the area 70,775 to 70,491, `reported_at` 1,055 to 771 with its writers) | D6 | -284, read |

Sum: AD-4 and AD-6 against +44,691, read where landed. The driver's excess is not copies: it is
what each body does (D1, D3) and the lock in line at each site (D4), which only a design of each
job's code moves.

## 3. The reading by line (AD-1b)

- Read 2026-12-09 at `8d88e20ffd`, the area unchanged (70,775):
  `size_ledger_gate.py --explain --lines 'TransportState.*open_group|LinkSupervisor|StreamFlow|IpLinks'
  pico-api-coop-nostd`. One instance of the link stack in the image, so none of the 19,996 B is a
  copy AD-2 or AD-5 would remove. The largest lines: `RawLock`'s release in line at the sites the
  run read (1,470 B, `wz-host-sync/src/lib.rs` at the `RawMutex::unlock` forward), and
  `open_group`'s return of the two halves (1,299 B on one line, `transport/state.rs`).
- The group's open read out of line: the run of the same case with `LinkPlan::resolve`,
  `joined_on`, `sent_from`, `host_group::join`, `with_rx`, `split_receive`, `destinations_of`,
  `GroupRx::of_heap` and `JoinedPorts::port_of` each kept out of line (not landed: +447 B for the
  calls), which gives AD-3's parts above.
- The same reading of the group's sessions-area bodies (`GroupStep::read_one` 7,246,
  `Session::group_look` 5,372, `Session::step_group` 3,095): the multicast plane is +47,156 over
  zenoh-pico's 14,296 across the areas, the largest feature excess after the driver, and its own
  design (`feat-mcast.md`) is read again against it before a step is written.
