# The API twin's multicast plane, read by body, and the steps it gives

Status: a reading and the steps it gives, 2026-12-09. The reading is one run of
`size_ledger_gate.py --explain --bodies 'multicast|[Gg]roup|...'` on `pico-api-coop-nostd` at
`f5d1102e86` (main of 2026-12-08), zenoh-pico `6a881c21dad1` as the same build, and one run of
`--lines` on the seven largest group bodies at `656ffb75fd` (the same code of the plane). Nothing
here was built or measured beyond those runs. It follows `feat-mcast.md`, whose steps F1, F2a, F3,
F4, F6, F8a, F9 and F5's Router landed, and reads what is left of its rows today.

## 1. The reading

A body counts here whole where its name says multicast or group, and by its owners' bytes where
one of its owners does (the M2 rule of the size lane's reading of 2026-12-08). wz 61,452 against
zenoh-pico 14,296, +47,156. Of zenoh-pico's, 1,286 are its condition-variable collection
(`sync_group.c`, `sync_group.h`), which the rule matches by its name and which is not the plane:
the plane is 13,010, and the excess +48,442.

By `feat-mcast.md`'s rows, wz's bodies placed by what they do:

| row | the work | wz | zenoh-pico | over | the largest wz bodies |
|---|---|---:|---:|---:|---|
| A | the group's link: sockets, membership, the locator's keys | 11,264 | 4,079 (`udp_multicast_posix.c` 3,188, `link/multicast/udp.c` 891) | +7,185 | `TransportState::open_group` 7,482, `parse_group_locator` 1,769, `opened_group` 770, `drop_sent_by` 615, `read_ipv6_addr` 473 |
| A2 | the scout's group socket and its locator | 1,421 | (in its scouting) | +1,421 | `parse_multicast_locator` 689, `ScoutMembers::open` 460 |
| B | the receive: a datagram walked, members found, chains rejoined, departures retracted | 12,272 | 3,807 (`rx.c` 3,189, `read.c` 618) | +8,465 | `GroupStep::read_one` 7,246, `GroupStep::settle` 1,909, `retract_departed` 1,294, `take_record` 924 |
| C | the JOIN, the lease, the sweep | 4,036 | 1,296 (`lease.c`) | +2,740 | `build_answered_join` 1,609, `join_at_once` 960 |
| D | the group's session in the engine: joined, looked at, stepped, left | 18,020 | 1,409 (`multicast/transport.c` 1,192, `multicast.c` 217) | +16,611 | `Session::group_look` 5,372, `step_group` 3,095, `SessionState::join_group` 2,359, `GroupStep::begin` 1,357, `GroupRow::place` 1,304, `group_step` 1,243, `leave_group` 1,165 |
| E | the send | 7,399 | 0 (the common `tx.c`) | +7,399 | `GroupFace::tell` 1,492, `write_leg` 1,266, `put_on_group_rows` 750, `StageReplies::offer` 1,041 |
| F | declarations and interests on the group | 3,703 | 575 (`admin_space.c`'s peers) | +3,128 | `GroupNotes::write_answer` 988, `GapLost::row_of` 642, `next_group_member` 612, `tell_groups` 582 |
| rest | headers and small bodies | 3,337 | 1,844 (`transport.h` 758, `executor.h` 380, the rest) | +1,493 | |

Row D's three bodies of the row's turn (`group_look`, `group_step`, `step_group`) count whole
by their names; their lines are the read slot's and the face table's as much as the group's
(`group_look`: `engine.rs` 445 at the face table's kind of a place, `face_table.rs` 156,
`bounded.rs` 103, the group's own lines under 70 each).

## 2. What the lines say

- **The group's halves are moved, not built where they lie.** `TransportState::open_group`
  returns the transport and its receive half by value (`GroupHalves`), and its return is
  1,299 B on one line (`transport/state.rs`, the `Ok(GroupHalves { .. })`); the join takes them
  from the call (`engine/group.rs` 421 at the `open_group` call, 245 at the halves' parts),
  and the row writes the core where it lies only after it is made (`GroupRow::place`, 472 at
  `core_at.write(make(held))`). This is `feat-mcast.md` 8.2's "rest of F5", now read by line:
  about 2,400 B on the lines that move the join's values.
- **The open's own code is the locator's keys.** `open_group`'s parts, each read out of line
  (`arch-api-driver.md` section 3): the plan of the keys 3,129, the joined socket 1,252, the join
  with its port and buffer 1,832, the transport with the kernel's filter of its own datagrams 876.
  That is AD-3.
- **The walk of a datagram has no line above 362 B.** `GroupStep::read_one` (7,246) spreads over
  the dispatcher (`multicast_dispatch.rs`, its largest line 284), the walk (`multicast_rx.rs`
  362), the member rows, the rejoin and the chain staging, each line a part of a job zenoh-pico's
  `_z_multicast_handle_transport_message` (3,043) also does; it is not a copy and not a move, and
  no step is written for it before a design of the walk's jobs against zenoh-pico's.
- **Rows D's turn and E's send are the lanes that own them.** The look, the step and the row's
  places are the form a row of the face table replaces (`feat-mcast.md` 8.5, R5 of
  `docs/size/steps/peer-rows.md`); the send is F7 and D2 (`mcast-tx1.md` section 9).

## 3. Steps

| step | change | row | expected |
|---|---|---|---:|
| MC-1 | the group's halves built where the session keeps them: the joiner writes the transport into the row's link cell and the receive half into the read slot's place, so neither crosses `open_group`'s return, the join's frame or `GroupRow::place`'s by value (F5's rest) | D, A | -1,000 to -2,000 (est.: the 2,400 B of the moving lines, less what the writes in place keep) |
| MC-2 | AD-3, the group's open (`arch-api-driver.md` 2) | A | none before its design |
| MC-3 | the walk of a datagram against zenoh-pico's, job by job (a reading of `GroupStep::read_one` and `settle` by line first) | B | none before that reading |
| (R5) | the look, the step and the row's places as a row of the face table | D | `docs/size/steps/peer-rows.md`'s |
| (F7, D2) | the group's send through the links' writer | E | `mcast-tx1.md` 9's |

MC-1 is first: it is the only part of the excess the lines name as a move rather than as work.
