# CONN: the faces' rows read by one body

Status: measured, 2026-12-18, lane rx-deliver-1218 (lane RXD, its CONN part). Read from the
explain report of main `40e52bfc6e` for `pico-api-coop-nostd` (measured commit `e54abad383`,
zenoh-pico pin `6a881c21dad1`), the same report `docs/size/steps/sessions-map.md` reads. The
experiment of section 5 is committed and not measured by this lane: its figures are the
coordinating session's. Every figure not read off the report is an estimate and says so.

The job is CONN of the sessions map: what a program is told of the session's faces (a listener of
transports or links, its history) and what it asks of them (`z_info_transports`, `z_info_links`).
Only the api image builds it (`connectivity`): the client and peer images link no body of it.

## 1. zenoh-pico: the same job

Read as whole bodies, because zenoh-pico does the job in the doors area and its containers in the
language area: 124 bodies, 12,580 B (doors 7,965, language 2,928, sessions 996, transport 595,
codec 96), the admin space's encoders left out. Its reads of the peers, by the source function of
each line:

| function (file @ function) | B | bodies | what it reads |
|---|---:|---|---|
| `src/api/api.c` @ `z_info_links` | 754 | 1 | every peer, its link made and handed, under one hold of the peer mutex |
| `src/api/connectivity.c` @ `_z_connectivity_replay_link_history` | 363 | 1 (in `z_declare_link_events_listener`) | the link history: every peer under one hold |
| `src/api/connectivity.c` @ `_z_connectivity_replay_transport_history` | 359 | 1 (in `z_declare_transport_events_listener`) | the transport history, the same |
| `src/api/api.c` @ `z_info_transports` | 274 | 1 | every peer's transport |
| `src/api/connectivity.c` @ `_z_connectivity_link_fill` | 402 | 3 | a link made of a peer |
| `src/api/connectivity.c` @ `_z_connectivity_dispatch_link_put_for_peer` | 178 | 1 | a peer's link handed to a listener |

Four walks of the peers, each written where it is used: 1,750 B. A history walks once under one
hold and calls the listener inside it
(`vendor/zenoh-pico/src/api/connectivity.c` @ `static void _z_connectivity_replay_link_history(`);
the listing does the same
(`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_info_links(const z_loaned_session_t *zs, z_moved_closure_link_t *callback,`).
An event is told off one clone of the listener map
(`vendor/zenoh-pico/src/api/connectivity.c` @ `snapshot = _z_connectivity_link_listener_intmap_clone(&session->_connectivity_link_event_listeners);`).

## 2. wz: every body of the job

64 bodies, 14,522 B (sessions 7,883, doors 4,688, transport 1,025, driver 549, language 255,
unclassified 60, codec 54, heap 8); over zenoh-pico by 1,942 B. The change's producers write the
face plane inside the bodies of the read and of the groups (`look` 424 B, `tell_member` 172,
`group_life` 59, `let_go_state` 51, `meet_join_seated` 10 by line), where zenoh-pico's
`_z_connectivity_peer_connected` and `_z_connectivity_peer_disconnected` are whole bodies of the
job: counted with them wz is over by about 2,650 B. The sessions map's 7,866 B (one area) and
6,900 B (two areas, by file) counted zenoh-pico's containers and doors short; this section's
reading replaces them.

| body | B | of it in the reader of the rows (section 3) |
|---|---:|---:|
| `Session::tell_faces` | 3,013 | 1,238 |
| `connectivity::declare_listener` | 3,011 | 1,236 |
| `<SessionState as Telling>::read_row` | 2,018 | 1,827 |
| `z_info_links` | 935 | 293 (`face_link_at`) |
| `connectivity::link_of_row`, its closure | 1,170 | - |
| `ListenerGate::tell`, `retire` | 1,041 | - |
| `z_info_transports` | 479 | 135 (`face_link_at`) |
| `StatePlaces::faces` | 392 | - |
| `connectivity::declare_link_listener_row`, `declare_transport_listener_row` | 583 | - |
| `connectivity::event_of_row` | 350 | - |
| `connectivity::value_clone`, `value_drop`, `value_take`, `value_check`, `value_null` | 536 | - |
| `FacePlane::close`, `Order::hold`, `release_listener` | 357 | - |
| the 43 doors of the transports, links and their events (`z_link_*`, `z_transport_*`, `z_declare_*_events_listener` ...) | 637 | - |
| total | 14,522 | 4,729 |

## 3. The structural cause

The faces' rows are read by one function written once,
`crates/wz-capi-coop/src/engine/told.rs` @ `fn read_row`, asked for one of three rows
(`AskedRow`): the next change untold (the hand-out of the changes, `tell_faces`), a row as the
changes announced it (a listener's history, `declare_listener`), a row as it stands (`z_info_*`,
the admin space, a link's facts). The compiler made a body of it for each ask: two inlined in their
only callers and one out of line, each pruned to its ask. The line table says so: the copy in
`tell_faces` holds the seat's decode and the untold change's take (`of_seat` 33 B, `take_first`
205) and no walk; the one in `declare_listener` holds the walk (`Pick::offer` 64) and the
announced read (`Untold::announced` 89); the body out of line holds the walk (`Pick::offer` 120)
and the standing member's read (`group::member` 218, `from_wire` 176, `member_zid` 101).
Each copy carries the row's read and its texts' copy out (`told.rs` @ `read_row`: 839, 760 and 743
B by line). The one walk is written once and compiled three times: 4,301 B.

The doors that list the faces each inlined `Session::face_link_at` and its copy of the row out
(`z_info_links` 293 B, `z_info_transports` 135).

Not a cause: the history reads a row a hold (`announced_face_link_at` takes the session's lock for
each row and walks from the first), which costs time, n holds and n walks for n rows, and no byte:
its body is the inlined copy above. zenoh-pico calls the listener inside the walk under the peer
mutex; wz calls it with no lock held so a callback may call the session, so a row is copied out
before each call.

## 4. Target structure and what it deletes

One reader of the faces' rows, one body: `read_row` out of line with the ask read at run time, so
the change's hand-out, the history and every read of the standing rows call one body; and one
`face_link_at` out of line, which the doors that list the faces call. It is the shape the
engine's hand-out already has (`crates/wz-capi-coop/src/engine/pinned.rs` @ `fn call_pinned`,
one out-of-line body every producer calls).

The ask is a value already (`AskedRow`, a plain enum argument, no type parameter): the three
copies were not made by a generic, they were the one function inlined into its callers, each copy
folded on the constant ask its caller passes. A body kept out of line reads the ask at run time,
so the value form of the ask needs no change of its type; the out-of-line body is that form.

| what goes | B (by line, report of section 2) |
|---|---:|
| the copy of `read_row` in `Session::tell_faces` | 1,238 |
| the copy of `read_row` in `connectivity::declare_listener` | 1,236 |
| the copy of `face_link_at` in `z_info_links` | 293 |
| the copy of `face_link_at` in `z_info_transports` | 135 |
| total | 2,902 |

The estimate made before the measurement (the api image 1,000 to 1,500 B smaller) took the three
copies for one walk written three times. Section 5 measured otherwise.

## 5. Completion proof

Experiment `7618019c48` on `rx-deliver-1218` (parent `8203e02153`, origin/main merged): the
structure of section 4 whole, as two lines, `#[inline(never)]` on `read_row` and on
`Session::face_link_at` (the build of `connectivity`). The size verdict the coordinating session
ran against the parent:

| image | flash | RAM | symbols |
|---|---:|---:|---:|
| api | -288 (text -288) | +0 | -306 |
| nostd | +0 | +0 | +0 |

By symbol on api: `read_row` +2,770 (a body of its own; on the parent the reader had none, every
caller held its copy), `Session::face_link_at` +297, `Session::tell_faces` -1,512,
`connectivity::declare_listener` -1,441, `z_info_links` -252, `z_info_transports` -89,
`EngineRows::row_at` (the admin space) -79.

Why it was smaller than the estimate: the one body chooses among three reads at run time, and the
three share little. The untold change's take, the announced row and the standing row (with the
group member's read off its group's table) meet only in the copy of a row's texts out, so the body
of all three (2,770 B) is about the sum of the three copies it replaces (3,373 B) less that shared
tail; the calls and `face_link_at`'s own body pay part of the rest back. "One walk compiled three
times" holds of the shared tail only, about 300 B. RXD-C1 is a diet (kind 1), not a structural
replacement: no image grows (api -288, nostd 0, RAM 0), and it is applied as a measured gain.

## 6. Steps

| step | what | kind | measured |
|---|---|---|---|
| RXD-C1 | the faces' rows read by one body (section 4), the experiment of section 5 | diet | api -288, nostd 0 |

After RXD-C1 CONN is over zenoh-pico by about 1,650 B by whole bodies, and no further cause of
this lane's kind (a key looked up again, a row walked again, a lock taken again) is left in it.
What is left reads apart: the group member's row read off its group's peer table (`group::member`,
`from_wire`, `member_zid`, about 600 B in the reader), which WW-ROW
(`docs/size/steps/ww-u-row.md`) reads as one row with the face's; and the doors' shapes
(`link_of_row` 1,170 B and the 43 doors against zenoh-pico's `_z_info_link_*` and its doors).
Neither is registered by this lane. The history's hold per row is a time residue, not a size step.

### 6.1 OL-8f, and the listener's let-go one body (RXD-C2)

OL-8f (CONN to its bound, `sessions-one-layer.md` section 4) is this lane's since 2026-12-18, by the
coordinating session's decision: its lane has no branch and no worktree. Its budget, 577 to 772 B,
was read off the sessions area alone (wz 5,535 against zenoh-pico 848), the reading section 2
replaces. By whole bodies the bound of the job at 1.13 times zenoh-pico's is 14,215 B (12,580 x
1.13), and wz after RXD-C1 is about 14,234 (14,522 less its measured 288): the budget is met to
within about 20 B, an estimate until the next reading. What CONN keeps over zenoh-pico past it is
the group member's row (WW-ROW's) and the doors' shapes (section 6).

One cause of this lane's kind is left in the listeners' rows: the let-go of a listener is written
twice, in `ListenerGate::tell` (a listener undeclared from inside its own call) and in
`ListenerGate::retire` (an undeclaration), each with the take of the listener out of its row, the
release of the gate and the listener's end inlined
(`crates/wz-session-core/src/face_listener_rows.rs` @ `fn tell(` and `fn retire(`; by line, api of
section 2: the take 85 and 67 B, the end 92 and 95, the closure's release 20 and 23). zenoh-pico's
same job is one body a listener kind, the drop of a listener
(`vendor/zenoh-pico/src/api/connectivity.c` @ `_z_link_events_listener_drop`, 101 B, and
`_z_transport_events_listener_drop`, 101), which both its undeclaration and its session's end call.

| | zenoh-pico | wz now | wz after RXD-C2 |
|---|---:|---:|---:|
| a listener's let-go | 202 (two kinds, one body each) | about 382, in two bodies | about 200, one body (`ListenerGate::free`) |

RXD-C2: one body `ListenerGate::free`, out of line, takes the gate's guard, frees the row, takes the
listener out, lets the gate go and ends the listener past it; `tell` and `retire` call it.
Estimate api -100 to -200 B, client and peer 0 (they build no listener of the faces). Experiment
`e1a2812b2d` on `rx-conn2-1218`, not measured by this lane. Checked: the five tests of
`face_listener_rows` (`--features face-listener-rows`), among them the new
`a_listener_ends_past_its_rows_gate`, passed; clippy `-D warnings` of `wz-session-core` with that
feature passed.

| step | what | kind | estimate |
|---|---|---|---|
| RXD-C2 | a listener's let-go one body | diet | api -100 to -200, client and peer 0 |

The other two jobs of this lane, REMOTE and DELIVER, have notes of their own, each before its first
step, in that order. `OL-2b` (one dispatcher and one hand-out of what a peer declared) and
`OL-2d` (the engine's row view out) name no body and are this lane's from today: each is replaced
by the rows of its note, or withdrawn by it.
