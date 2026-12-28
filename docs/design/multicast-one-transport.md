# Multicast as the session's one transport

Status: in progress, 2026-12-20 (built but for what section 8.3 names).

Design D2, written 2026-12-02 on `origin/main` `0e84586930` and re-read 2026-12-03 on
`origin/main` `ab0226c5d6` (merged into the lane). The readings of section 1 are main `7e1cd6bf3e`'s
(the size justification reading of 2026-12-03, its `nm -S` and the size ledger's explain of the
twin); between `7e1cd6bf3e` and `ab0226c5d6` the group's files changed by one line of a comment
(`a98ee73b82`) and `deploy/wz-config.toml` by rows of other capabilities, so the readings stand
for the tip. Scope: the multicast job of the twin
(`pico-api-coop-nostd`) and of `pico-client-coop-nostd`, and the multicast cells of the performance
matrix. Nothing here was built or measured by this note: every figure is a reading named beside it
or an estimate that states its basis. Acceptance criteria are fixed in section 7 before any code of
the steps is written, and are not moved by what the steps measure. Section 8.1 states what the lane
holds and what it measured; section 10 the boundaries with the lanes that touch the same bodies.

The owner's two standing rulings this design applies: a preset's contract is exactly the contract
of what it presets (a guarantee stronger than zenoh-pico's is a switch, off in the zenoh-pico
preset and on where a wz profile states it), and the structure is the long-term correct one
regardless of its cost to build.

## 1. The problem, in numbers

The size ledger's explain of the twin at main `7e1cd6bf3e` (function bytes, each byte by the
source its line table names, the job rules of `deploy/size_ledger.json`; the ruler before the
owner's 12-02 one, as every figure of this section):

| reading | twin | zenoh-pico | excess |
|---|---:|---:|---:|
| ledger job `multicast`, `7e1cd6bf3e` | 52,140 | 10,598 | +41,542 (4.92x) |
| the same at `int-1202w2`, this note's first reading | 52,154 | 10,598 | +41,556 |
| bodies of the group's work, whole symbols (below) | 58,422 | | |
| largest stack frame on the path (`int-1202w2`, not read again) | 4,096 (`Core::join_group`) | under 1 KiB | |

The job's wz owners: `engine::group` 16,065; `wz_runtime_posix::multicast` 7,637;
`multicast_dispatch` 7,636; `multicast_rx` 3,410; `multicast_tx` 3,266; `multicast_reply_sink`
2,182; `multicast_member_scope` 1,426; `group_drive::stage` 1,276; `host_group` 1,209;
`group_locator` 1,173; `group_step` 1,085; `group_drive::tx_state` 749; `wz_codecs::join` 526;
53 smaller owners 4,500. Its largest shares of bodies, by line: `GroupStep::step` 9,453,
`TransportState::open_group` 6,952, `GroupPlace::step` 4,194, `Core::join_group` 3,050,
`group_turn` 2,131, `answer_asks` 1,889, `GroupPlace::build` 1,590; and lines of the group's files
inlined into the session's bodies: `drain_declare_replies` 1,271, `drain_query_replies` 1,243, the
face sink's `send_response_final` 1,093 and `send_declare_final_reply` 1,089, `link_wait` 1,008.

The bodies, whole (`nm -S`; a body's bytes fall in several jobs by their lines, so this is not the
job): `GroupStep::step::{closure#3}` 12,300; `TransportState::open_group` 10,479;
`Core::join_group` 8,994; `CoopEngine::group_turn` 6,002 and its closure 992; `GroupPlace::step`
5,246; `answer_asks` 2,203; `GroupPlace::build` 1,889; `drop_row::<GroupSlot>` 1,561;
`next_group_member` 1,384; `upkeep_group` 1,103; `step_group` 990; `GroupTxCore::write_join` 974;
`GroupTable::lent_in` 965; `Plan::fill_unspecified` 815; `put_on_group_rows` 780; `leave_group`
718; `group_leg_held` 646; `try_group_leg` 381. The client builds no group (56 B at `int-1202w2`).
Instructions, the fourth reading of the multicast arm of `pico-compare`
(`docs/size/win-budget/ir-multicast.md` 7.9, not read again): a member's message received 4,808.0 Ir
against zenoh-pico's 3,531.9; a put 3,814.5 against 2,554.8.

### 1.1 zenoh-pico's job, by function

zenoh-pico's 10,598 B of the job (the rule `transport/multicast|link/multicast|udp_multicast`; its
session's handling of a member's messages, `src/session/rx.c`, and the common transmit,
`src/transport/common/tx.c`, are counted in other jobs, as wz's session is):

| file | bytes | functions (bytes) | the work |
|---|---:|---|---|
| `src/transport/multicast/rx.c` | 3,189 | `_z_multicast_handle_transport_message` 2,653, `_z_multicast_recv_zbuf` 205, `_z_multicast_update_rx_buffer` 177, `_z_multicast_recv_t_msg` 154 | one switch over a transport message of a member: its peer found or admitted on JOIN, SN gates, fragments, the network messages handed to the session |
| `src/link/transport/udp/udp_multicast_posix.c` | 3,188 | `_z_listen_udp_multicast` 1,454, `_z_open_udp_multicast` 575, `_z_read_udp_multicast` 353, `__get_ip_from_iface` 310, `_z_close_udp_multicast` 288, `_z_read_exact_udp_multicast` 127, eight of 19 B or less | the two sockets (the joined receive and the send), the interface's address, a read that drops its own datagram |
| `src/transport/multicast/lease.c` | 1,293 | `_zp_multicast_lease_task_fn` 356, `_zp_multicast_send_join` 276, `_zp_multicast_keep_alive_task_fn` 227, `_zp_multicast_failed_result` 183, `_zp_multicast_send_join_task_fn` 147, `_zp_multicast_send_keep_alive` 92 | the members' leases, the JOIN beacon and the keep-alive, each a future of the session's executor |
| `src/transport/multicast/transport.c` | 1,192 | `_z_multicast_transport_create` 593, `_z_multicast_open_peer` 438, `_z_multicast_send_close` 111 | the one transport value made at open |
| `src/link/multicast/udp.c` | 891 | `_z_new_link_udp_multicast` 337, `_z_f_link_listen_udp_multicast` 134, `_z_endpoint_udp_multicast_valid` 123, `_z_f_link_open_udp_multicast` 123 | the link value from the locator |
| `src/transport/multicast/read.c` | 618 | `_zp_multicast_process_messages` 280, `_zp_multicast_read` 207, `_zp_multicast_read_task_fn` 131 | one receive, then decode and hand each transport message of the datagram in turn |
| `src/transport/multicast.c` | 217 | `_zp_multicast_fetch_zid` 110, `_zp_multicast_info_session` 107 | the members' ids for the info doors |

The read (`src/transport/multicast/read.c` @ `static z_result_t _zp_multicast_process_messages(`):
one `_z_multicast_recv_zbuf`, a view of the bytes it read, a loop of
`_z_transport_message_decode` and `_z_multicast_handle_transport_message` until the view is empty,
then `_z_multicast_update_rx_buffer`. The read task (`@ _zp_multicast_read_task_fn(`) is a future
of the session's executor that runs it once a turn and asks to be run again. The JOIN
(`src/transport/multicast/lease.c` @ `z_result_t _zp_multicast_send_join(`) is one
`_z_t_msg_make_join` written by the transport's `_send_f`. wz's job is 4.9 times this for the same
work; section 8 assigns the difference to the steps that remove it.

`docs/design/multicast-parity.md` section 1 sorted the same excess (55,697 B at `def2719abe`)
into seven classes. Two facts decide this design:

1. **The group is a second kind of thing beside the faces.** A session holds a table of groups
   (`GroupTable`, a `GroupSlot` per group of the config, `engine/group.rs`), joined by a loop
   over `CoopConfig::groups` (`engine.rs` @ `fn join_groups(`), each also a row of the face
   table of kind `Group`. Every walk of the faces, every leg of an operation, the read's wait and
   the open ask which kind a row is and reach the group's state through the second table (class A,
   12,196 B at `def2719abe`; `group_turn`, `publish_to_groups`, `send_join_on_groups`,
   `ask_groups_for_keyexprs`, `upkeep_group`, `lay_group_rows` on main `ab0226c5d6`).
2. **That generality is not reached by the preset.** The pico door already opens a group as the
   session's one transport and nothing beside it: a connect locator beside a listened group opens
   nothing, and a session that joins a group dials and listens on no unicast endpoint
   (`crates/wz-capi-pico/src/session.rs` @ `let joins_a_group = group.is_some();`, the
   `listen_list` and `dial_list` below it). The engine still carries the machinery for a group
   beside links and for several groups, in every image that builds `group`.

zenoh-pico holds exactly one transport per session, a tagged union of the kinds
(`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `} _z_transport_t;`), opened once
(`src/net/session.c` @ `_z_new_transport(&zn->_tp`), read by one switch
(`src/transport/common/read.c` @ `z_result_t _z_read(`) and written by one switch
(`src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(`), both kinds' messages handed to one
handler with the peer they came from (`src/session/rx.c` @ `z_result_t _z_handle_network_message(`).

The breakdown could not separate the share of the bodies that is the beside-and-several form from
the share that is the same work built another way (its section 7). This design makes the two
separable: step D2-2 measures it (section 8.1 states what its first half read).

## 2. The structure

### 2.1 The session's transport is a sum type fixed at open

The session's transport layer is one **carrier**, a tagged union chosen at open and never changed:

```
Carrier = Links(the face table's link rows)      -- dial, listen, accepted faces
        | Group(one group transport value)       -- a UDP or raw Ethernet group
```

This is zenoh-pico's `_z_transport_t` (its `_raweth` arm is the group arm over the other link of
the closed set, U3) and the textbook algebraic data type: a closed set of variants is a sum type
matched exhaustively, not an open hierarchy behind a vtable; a session that holds a group and links
at once is a state the type cannot represent where the preset forbids it ("make illegal states
unrepresentable", Minsky). The product form (links and any number of groups together) is wz's
extension and stays, behind the switch of section 4.

Where the sum type lives (decided at D2-2b, `0d70e4eb7e`): in the carrier form the carrier is not a
second enum in `wz-runtime-coop`'s `TransportState`. It is the session's table of groups in
`wz-capi-coop` specialised by `cfg` to one value: `GroupKey` is a unit, the table has one row,
the group's face lies at `GROUP_PLACE`, and whether the session's transport is its links or its
group is fixed at open by the config's group row (`joins_groups`). That is the `Links | Group`
value above, reached by partial evaluation (2.5) rather than by a tag matched at run time. The
reason is the type's owner: the group's row, its join (2.7) and its face are the engine's, so a
tag in the runtime's state would split one group's state across two crates and add a second
dispatch on the same fact. Read by main on the same host against `2eb9be5d0f`: api 584,620 to
580,798 B (-3,822), client 186,272 to 186,235 B (-37); session job -3,182, multicast job -66.

### 2.2 One session layer above both kinds

The session layer (L3, `one-session-core.md` section 2) is the same for both carriers: a face
row holds the session's view of one face (its set, its told column, its replay), and each network
message is handed to the one record hand with the face and the peer it came from, as zenoh-pico
hands `_z_handle_network_message` the peer. In a group session the face table has one row, the
group's, at the first place past the dial role's, which a session that dials nothing lends no rows
(so no face 0 is moved); its peers are the members (`multicast-parity.md` 3.1: a member is a peer
row with a
common head, zenoh-pico's `_z_transport_peer_common_t` embedded in both of its peer kinds). This is
layered architecture as the OSI reference model states it for a transport service: the session
entity uses one service interface whatever carries it. The carrier changes where the L2 value
lies (section 3), never how a record is delivered, so there is one delivery path, with one order and
one reentrancy rule, in either carrier.

### 2.3 One read: the reactor with one handle

The read is the reactor of Schmidt (POSA2, 2000): a synchronous event demultiplexer over the
session's handles, a handler per handle. A links carrier demultiplexes over its link sockets (the
read of `c-abi-architecture.md` section 8 and its successor, design D1). A group carrier has one
handle, and a demultiplexer over one handle is the receive on it: the read takes one datagram from
the group's receive half and walks it, as zenoh-pico's multicast read does
(`src/transport/multicast/read.c` @ `static z_result_t _zp_multicast_process_messages(`: one
receive, then decode and hand each transport message until the datagram is spent; its read task,
`@ _zp_multicast_read_task_fn(`, is a future of the session's executor that runs that once a turn);
`zp_read` reads one datagram; and the group's bookkeeping (JOIN beacon, members' leases, rejoin)
runs at the carrier's due word, not per datagram (`multicast-parity.md` MP5, D10's intent), as
zenoh-pico's lease and JOIN are futures of their own (`src/transport/multicast/lease.c` @
`_z_fut_fn_result_t _zp_multicast_lease_task_fn(`). No poll set is gathered where the group's receive
waits (`Core::group_receive_ms`). The read is the pump's one pass (E2, `read-turn-over-due-rows.md`):
its walk meets two places at most, the dial role's, which holds no face, and the group's.

### 2.4 One write: a monitor over the carrier's send place

A put, a declaration, a reply and a JOIN on a group carrier are one write into the group's send
place, under that place's lock and not the session's: the monitor object (POSA2) whose state is
zenoh-pico's `_wbuf` with its `_mutex_tx` (`transport.h` @ `_z_mutex_t _mutex_tx;`). The
decision is taken under the session's lock as today (plans and legs); the carrier's write is one
leg, not a face leg plus a groups leg (`multicast-parity.md` 3.4 and MP7, `group-face.md` G2).

### 2.5 The preset's form by partial evaluation

The pico preset's configuration is static input: one carrier, at most one group, no group beside a
link. Specialising the engine on it (partial evaluation, Jones, Gomard and Sestoft, 1993; the first
Futamura projection, as SCE ADR 0168 compiles a statechart) removes the loop over groups, the
per-row kind test and the second table at build time, by `cfg`, not by a branch that is never
taken at run time. This is the zero-overhead principle (Stroustrup, *The Design and Evolution of
C++*, 1994): what the preset does not use, the preset's image does not contain (section 6).

### 2.6 Data-oriented member rows

Members are rows of plain columns (source address first, `PeerRx` gates, admission order, a state
byte of the transport chart), walked by one out-of-line cursor (data-oriented design, Acton 2014,
Fabian 2018). This is `multicast-parity.md` 3.1 and steps MP2, MP3 and MP11 unchanged; D2 adopts
them as its D2-6 (section 8) because they are the group carrier's L2 value in either form.

### 2.7 Open and rejoin in two phases

A join prepares what can fail (the link and its driver held) before it commits what cannot (the
group's state made where it lies), as the prepare and commit phases of two-phase commit (Gray,
1978) order a fallible step before an irreversible one: a refused join leaves the carrier as it
was. The form is written for the table of groups on lane `u5e-1201` (`8487fd2692`,
`GroupRow::place` with `hold` then `make`; twin text -336 B, no added RAM). It is on no branch
that lands before this lane: not on main `ab0226c5d6` and not in U1 (`orw-s3-1130`). D2-2's second
half takes it by `git cherry-pick` (its Change-Id kept) onto the carrier, unless `u5e-1201` lands
first.

## 3. What each form holds

| fact | carrier form (switch off, pico preset) | beside form (switch on, wz profiles) |
|---|---|---|
| the session's transport | `Carrier::Links` or `Carrier::Group`, fixed at open | the face table, rows of kind link or group |
| a group's L2 value (link, driver, send place parts, pump, member rows) | the carrier's one value, laid in the session's region at open | a row's column (`group-face.md` section 3; today the table of groups) |
| the face table in a group session | one L3 row (the group's), no link L2 slot laid | link rows and group rows |
| the read | the group's blocking receive, or the links' demultiplexer | one demultiplexer over link and group handles |
| a put | one leg: the carrier's write | a face leg per link, the group's as a face leg |
| the open | links opened, or one group joined | links, then each group of the config |
| several groups | refused by name at open | a row each |
| the per-row kind column | absent | `RowKind::Group` (`face_read.rs`) and the read slot's group column (lane `u5e-1201`'s G5 union) |

The group's L2 type and every function of it (read a datagram, walk it, admit a member, write a
batch, send a JOIN, sweep the leases, rejoin) are one in both forms; the forms differ in the holder
and in where the dispatch happens (once per operation on the carrier, or per row on the kind).

## 4. Contracts the carrier changes, and the switch that keeps the stronger one

The switch is a new capability, `multicast-beside-unicast` (`WZ_CAP_MULTICAST_BESIDE_UNICAST`),
`upstream_off = ["zenoh-pico"]`, implying `multicast-transport`: on in a build that names nothing,
off in the zenoh-pico preset, forwarded to `wz-capi-coop`'s feature of the same name. The tokio
engine's group face joins beside its links whatever is named, as its other capabilities read.

| contract | zenoh-pico | pico preset (off) | with the switch |
|---|---|---|---|
| a group and unicast links in one session | never: one transport (`_z_transport_t`) | refused by name at open (`OpenError`, before anything is built); the pico door never asks | a group face beside the links |
| more than one group | never | refused by name at open | a face per group |
| a member's declarations kept apart by member | kept: a peer's `_remote_resources` (`include/zenoh-pico/transport/transport.h`), a declaration's `_peer` (`include/zenoh-pico/session/session.h`) | kept, as the same fact in the member row (MP11) | kept |
| the member table's bound | unbounded list | `MAX_GROUP_MEMBERS`, a member past it turned away (the no-heap preset's ruling) | same |
| a send with no room in the socket | blocks | blocks (`multicast-send-hold` off, unchanged) | as named |
| a group read from another thread than the read task | the read task only | unchanged by D2; design D1 rules the read's threads | unchanged |

A per-member declaration scope is not cut: zenoh-pico keeps the same fact, so the like-for-like
contract includes it; what D2 changes is its form (MP11), not its behaviour.

The round form (`wz_round`: `threads` with no host lock, `build.rs`) holds each group as a task of
the set and is in neither pico preset image. It keeps its holder in both switch states; the open's
refusals of section 4 apply to it too, and one group alone is a set of one task.

## 5. Alternatives rejected

- **Keep the beside form everywhere and diet it** (`multicast-parity.md` and `group-face.md` alone).
  Their steps make the group one face row, but every image still carries the kind column, the group
  arms of the walks and legs, and the several-groups loop: the preset pays for a generality it
  never reaches, against the zero-overhead principle and the contract ruling.
- **A transport trait object** (`dyn Transport` per session). The set of kinds is closed and small;
  a vtable adds an indirect call per message and stops inlining, and both kinds' code is in the
  image either way. A sum type is no larger and is matched once per operation.
- **An engine generic over its carrier** (`Core<T: Carrier>`, one instance per kind). An image
  that must open either kind (the api case, as zenoh-pico's) would hold two copies of the session
  layer. The carrier varies the L2 holder only; the session layer stays one instance.
- **A fast path chosen by size at run time** (`c-abi-architecture.md` 8.12's rejected one-face
  path). Rejected there because it gave two delivery paths; the carrier gives one delivery path and
  varies only the transport under it, the kind fixed by the config as zenoh-pico's is.
- **A separate session per group** (the tokio engine's and the round form's group task). Two session
  layers, two sets of tables, a second take of the session per datagram.
- **A/B halves for a rejoin** (the double-buffered join). The two-phase hold and make of 2.7 keeps
  the old state on a refusal with no second copy; measured on `8487fd2692` at -336 B of text and no
  RAM, where the halves cost a second group value of RAM.

## 6. Zero overhead: what the preset keeps and where the rest is cut

Kept in the pico preset image, because zenoh-pico's api build has it: both carriers (a session
opens either, chosen by its config), the UDP and raw Ethernet group links, a member's declarations
kept apart, the member table, fragments per member, the JOIN beacon and the leases.

Cut from the pico preset image:

| generality | cut by | where it lives with the switch |
|---|---|---|
| a group beside links; several groups; the table of groups and its loop | `cfg(feature = "multicast-beside-unicast")` | `crates/wz-capi-coop/src/engine/group_faces.rs` (new; the walks of a row for each group, `GroupCarrier`'s `GroupRows` and `hold` by row), and `join_groups`' loop beside the carrier's one join; the counts at `GROUP_FACES` (`MAX_TASKS` with the switch, one without) |
| the per-row kind column for groups and the read slot's group column | the same cfg | `RowKind::Group` and the group column, behind it |
| the groups' legs beside the face legs, the groups' arms of declare, retract, filter and ask | the same cfg | `group_faces.rs` |
| the links' wait's group arm, `group_turn`'s demultiplex against face rows | the same cfg | `group_faces.rs` |

The check that the image does not contain them (section 7, A6) is three readings, not a promise:
the build without the feature compiles with the module absent (so nothing names it); the size
ledger's explain of each pico preset case attributes 0 B to `engine/group_faces.rs`, inlined lines
included (the ledger reads DWARF's inline chains); and `nm -C` of each image lists no symbol under
`engine::group_faces::` nor `group_turn` once D2-3 lands. `GroupSlot` (the group's L2 value),
`SlotRef` (its handle), `join_groups` and `lay_group_rows` stay in both forms, as section 3 says
the group's L2 type is one; without the switch they hold and lay one group. The
analysis lane's figure of the area's unreached bytes is added to this note when it arrives.

## 7. Acceptance criteria (fixed before code)

Ruler: the owner's 12-02 one: loaded bytes (the stripped image's allocated, non-NOBITS sections),
zenoh-pico built at its best (public API exported only, LTO, gc-sections); per area and per job by
the size ledger's explain of the same builds. Cases: `pico-api-coop-nostd` (twin) and
`pico-client-coop-nostd` (client). "Base" is main's reading at the tip a step lands on.

| id | axis | at every step | at the end (D2-8) |
|---|---|---|---|
| A1 | loaded bytes, twin | total below base; no area above base by more than the bytes the step's commit names as moved into it | the ledger's `multicast` job at or below zenoh-pico's on the same ruler |
| A2 | loaded bytes, client | equal to base, to the byte (the client builds no group) | the same |
| A3 | Ir, callgrind with `--toggle-collect` on the multicast arm: a member's Push received (M1), a put (M2), `z_open` of a group session (O), a member's sample received in fragments (F) | each cell at or below base, within the spread of three base runs | each cell at or below zenoh-pico's |
| A4 | stack | the stack bound (`stack_bound_gate.py`) of the twin's read and open paths at or below base; no new frame of 1 KiB or more | no frame of 1 KiB or more on the group's open, read or write path |
| A5 | RAM: static, the session's region, peak stack, for a group session and for a link session | each at or below base | a group session's below base by the table of groups' row; a link session's link rows hold no group column |
| A6 | zero overhead | from D2-2: the three readings of section 6 on both cases | the same |
| A7 | MCU footprint | the kit images' rows (`deploy/text_budget.json`, `deploy/resource_budget.json`) unchanged; they build no `wz-capi-coop` group, so any change is a red to attribute | the same |
| A8 | behaviour | `multicast-parity.md` 4.1's suites and the step's tests pass in both switch states that build them; the regions suite 126 of 126 | the same |

A miss at the end is recorded with the bodies that hold it; the criterion is not moved.

### 7.1 The round form's write (D2-4)

The round form (`threads` without the value locks: each face's session a task, no send place of
a row) keeps the one structure of the other forms. In the carrier form a put on a group session is
one write on the group whose face lies at `GROUP_PLACE`, under the session's lock as the round
reaches every link, with no walk of the table of groups and no face's leg; `publish_to_groups`
and the round's `NotPlain` answer for a session that holds a group go. With the switch on, each
group the session joined is written by the same per-group body, and the loop over them is the
beside form's alone. Fixed before the code:

| id | criterion | test |
|---|---|---|
| R1 | a publisher's plain put on a group session is answered `Sent`, decided and written under one take of the session's lock, no `NotPlain` answered and no general publish behind it, and carried by one datagram; in every form that builds groups | `group::a_plain_put_on_a_group_session_is_one_write` (new) |
| R2 | a put with options on a group session takes the session once, builds no face's leg and is carried by one datagram; in every form, the round's included | `group::a_put_on_a_group_session_is_one_write`, built in the round form too, its count of the row's send place kept to the forms that hold one |
| R3 | a datagram the group's socket refused leaves first at the next write, ahead of the message that write carries; a put behind a held group session keeps its profile's drop or wait | `tests/group_congested.rs` unchanged, in the round form as in the others |
| R4 | a publish dropped behind a held session and handed to the next holder reaches the group by the same one write, the group's place read for the drop it skips | the round's hand-off path (`Self::fan_out_in`), through R1 and R2's write |
| R5 | with the switch on, each joined group is sent a put once, by the per-group body | the beside form's existing group suite |

## 8. Steps

Each step compiles alone, deletes its old path in the same commit, keeps every test, and is
measured by main at its tip against section 7. Estimates are of the twin's loaded bytes from the
bodies of section 1 (all of them, not the job's share alone); Ir estimates are
`multicast-parity.md`'s where a step is its MP.

### 8.1 What the lane holds (2026-12-04)

D2-1 and D2-2 are on main, and D2-7's posix half's first commit. D2-3, D2-4a, D2-4b and D2-7's coop
half are on the lane, D2-4a in the commit that writes its row:

| step | commits | state |
|---|---|---|
| D2-1 | `1cd31bf2a1` the refusals, `0c8e97d5f1` the capability, `babdbae166` its generated outputs | done; the generated statement vectors are written again on the merge with main (`wz_config.py --write`) |
| D2-2, first half | `fdf6fad0e6` | `GroupTable` is `GroupCarrier`; without the switch it holds one row and its walks read that row alone, the walks of a row for each group are `engine/group_faces.rs` behind the switch, `GROUP_FACES` is one, and a group session counts no face, link slot, wait or buffer for `max_faces` (`arena::faces_beside`) |
| D2-2, second half | `2140746971` the group's send state built in its row, `0d70e4eb7e` the join before the face | done; the carrier is the table of groups specialised to one row at `GROUP_PLACE`, `joins_groups` fixed at open (2.1), the join prepared before it is made (2.7) |
| D2-3 | `67576ffa37` | the carrier's read (2.3): a group session's read turns the row at `GROUP_PLACE` alone (`CoopEngine::group_read`), waiting in the group's receive where its half waits there and otherwise on the group's input; no pass over the rows, no walk of them and no row's kind read. Without the switch the links' wait has no group arm (`awaited_alone`), a pass's walk turns no group's row, and a row's turn reads no group arm; the group's row is turned by one body (`group_row_turn`) in both switch states; E2a folds the read into the pump |
| D2-4a | `60e2554979` | one holder of the group's transmit state: the row keeps `GroupTxCore` in place and every send, JOIN, reply and batch window reaches it there (`InRow`, the engine's handle on what the row keeps); the session shell's second handle on it (`GroupTxStage`), its pump's object over it (`GroupTxAnswers`, `PumpTx::Shared`), the cells it shared with its holder (`JoinCells`, `GroupShared`, the seed's `with_shared` and `with_tx_stage`) and the shell's `resource-snapshot` meter are gone; the join's JOIN ask and meter are the face's own cells (`FaceCells`) |
| D2-4b | `2800f6cd6f` the hold out of the preset, this row's commit the one send call | a group's put is sent by one call for each hold of the group row's place, which leaves the row due itself where the send left a frame held (`group_leg_held`), and the carrier's one caller takes the leg in; a build without `multicast-send-hold`, as the zenoh-pico preset is (`configs/zenoh-pico_defconfig`), asks nothing of a hold: the driver's trait has no held answers, its deque is not built, and the transmit state answers none held as a constant, so a full socket is waited on inside the send as zenoh-pico's group send blocks on its socket |
| D2-7, posix half | `e86691f349` the link's two sockets laid from one plan, this row's commit the fixed-memory node's | a group link's interface, sender address and egress are read of the host once (`LinkPlan`) and both sockets stand on that interface, as zenoh-pico's POSIX link stands on the one it names (`udp_multicast_posix.c` @ `__get_ip_from_iface`); `Plan::fill_unspecified` is gone from `wz-runtime-posix`. The plan holds no heap (its `#join=` groups are the locator's row, read where it lies), so the fixed-memory node lays its group by it too (`lay_link`, `GroupSockets::laid`) and its routing-first join with a second walk of the host's interfaces is gone (`join_by_routing_or_first_interface`, `net::multicast_interface`, `PosixGroupTransport`); Winsock's `GroupSockets::join` is the Windows lane's |
| D2-8 | this row's commit | the JOIN is written by one body of the transmit state for a holder whose socket the state's driver owns: the coop group's beacon is `GroupTxCore::join_at_once`, the JOIN it sends ahead of an answer, and `GroupTxCore::write_join` is the fixed-memory step's alone, whose send waits on the stack's; it is read by one body (`join_decode::join_at`), the observer's owned decode included, which showed no hook its chain before. Test: `a_join_with_a_patch_is_read_to_the_same_member_by_every_reader` |
| D2-7, coop half | `14489172d7` the group endpoint held once with its names as views of it, this row's commit the plan in the group's row | a group locator holds the endpoint as written, its one copy of the text, and its interface (and a raw link's routes and interface) as spans into it (`GroupLocator::endpoint`, `span_in`); the session reads each group's endpoint once at its open into a plan (`TransportState::plan_group`: the locator and the endpoint's link statement) kept in the group's row (`GroupTable::plan`), lets the config's copy of the text go, and every join and rejoin opens from the plan (`TransportState::open_group`); a member's row is reported by the plan's text (`GroupEndpoints`), and the stack of a program is still handed the endpoint as written |

Main read the lane's tip of 12-02 (`fdf6fad0e6`) against its base `0e84586930`: twin -2,907 B
(session -1,334, multicast -784, tasks -589, collections -404, codec +131, the rest within +-80);
client -8 B. Against the table's estimate for D2-1 and D2-2 together (-6,100 to -10,400) this is
the half that moved the counts; the bodies of the join and the carrier are the second half's. The
client's -8 B misses A2's letter (equal to the byte) and is attributed when main reads D2-2 whole;
A2 is not moved.

### 8.1a What the lane leaves owed

| debt | against | what differs | where it is paid |
|---|---|---|---|
| a member's link's source names no config | zenoh-pico's member entry, whose `_link_src` is the whole endpoint with its config written again from the link's map (`src/transport/multicast/rx.c` @ `_z_endpoint_to_string`, `src/link/endpoint.c` @ `_z_endpoint_config_to_string`) | wz labels a member's link by the group's locator cut at its metadata and config (`wz_session_core::face::group_locator`), where zenoh-pico writes the locator followed by its config; the locator itself is the written one in both, and the group's endpoint the row names (`GroupEndpoints`) is the whole text as written | the report's step: the label written from the plan's text, its config in zenoh-pico's order |

### 8.2 The steps

| step | change | deletes (off form) | bodies at `7e1cd6bf3e` it acts on | twin (est.) | Ir (est.) | test, red when |
|---|---|---|---|---:|---|---|
| **D2-0** | main reads the base: A1 to A7 on the twin, the client and zenoh-pico's best build | | | 0 | | |
| **D2-1** | the capability and the contract (done, 8.1) | `CoopConfig::groups` read as a list (off: one group) | | measured with D2-2a | 0 | `a_group_beside_a_link_is_refused_without_the_switch`, `a_second_group_is_refused_without_the_switch`, `a_group_alone_opens_as_the_sessions_transport` |
| **D2-2a** | the carrier's counts (done, 8.1) | the row walks of the table of groups, `join_groups`' loop and its `MAX_TASKS` bound, the faces, link slots and waits a group session counted for `max_faces` | | -2,907 (read) | | `the_carrier_holds_the_sessions_one_group_and_no_row_past_it`; the arena tests of a group session's plan |
| **D2-2b** | the carrier as one value fixed at open: `TransportState` holds `Links` or `Group` (2.1), the group's L2 value laid in the region at open, joined in two phases (2.7, `8487fd2692` cherry-picked) | the group's take of a face-table place by `free_place`, the links' table laid beside a group, the join that builds before it can be refused | `Core::join_group` 8,994; `GroupPlace::build` 1,889; `drop_row::<GroupSlot>` 1,561; `GroupTable::lent_in` (on the lane `GroupCarrier::lent_in`) 965 | -1,000 to -3,000 | O: -5 to -15 % | `a_group_session_lays_one_group_and_the_ring_it_sends_through` (red if the plan lays a link's receive buffer); `a_refused_join_leaves_no_carrier`; the rejoin-in-place tests moved onto the carrier |
| **D2-3** | one read (2.3): the group carrier's receive; the walk hands each message by a direct call to the record hand (MP4, MP5) | `group_turn`'s demultiplex, the links' wait's group arm, the pump's move, the group arms of the event glue | `group_turn` 6,002 and 992; `step_group` 990; `leave_group` 718; `link_wait`'s group lines 1,008; `GroupPlace::step` 5,246 in part | -3,000 to -6,500 | M1: -1,950 to -2,400 | k datagrams cost k receives and one bookkeeping turn (red if a receive finds none after a datagram, or the bookkeeping runs per datagram); a group session's read never walks a face row |
| **D2-4** | one write (2.4): the carrier's write is one leg; the send place holds the batch buffer, the SNs and one held datagram (MP6, MP7) | `publish_to_groups`, the groups' leg beside the face legs, `GroupTxStage`'s lanes and records outside `transport-qos` | `put_on_group_rows` 780; `group_leg_held` 646; `try_group_leg` 381; `GroupLinkDriver::tx_slot_send` 685; `group_drive::stage` 1,276 (job); `GroupTx::send_within` 374; `publish_to_groups` inlined into `put_on_faces` (5,116 whole) | -2,500 to -5,000 | M2: -150 to -400 | a put on a group session writes once with the session taken once and no face leg built; a refused datagram leaves first at the next write |
| **D2-5** | one telling (MP9, U5-2, U5-3): a declaration, retraction, filter and ask reach the carrier's group by the one telling; a member's ask is the session's one Interest answer | `send_join_on_groups`' walk, `ask_groups_for_keyexprs`, the groups' arms of declare and retract, `GroupKeyexprAnswers`, `answer_asks` | `answer_asks` 2,203; `enqueue_reply` 790; `send_reply_parts` 776; `ask_liveliness` 514; `GroupKeyexprAnswers` 643; `drain_group_replies` 460 | -2,000 to -4,000 | 0 | a declaration reaches the group once (red if told twice or by a second walk) |
| **D2-6** | the member rows (MP2, MP3, MP11), both forms | as `multicast-parity.md` names them | `multicast_dispatch` 7,636 (job); `multicast_member_scope` 1,426; `next_group_member` 1,384 | -6,100 to -8,500 | M1: -10 to -40 | MP2's, MP3's and MP11's tests |
| **D2-7** | the group link opened from one plan (MP8, U3 TL3); its `wz-runtime-coop` half after group-face G5 (below) | `open_group`'s locator and interface lines, `Plan::fill_unspecified` | `TransportState::open_group` 10,479; `wz_runtime_posix::multicast` 7,637 (job); `Plan::fill_unspecified` 815; against zenoh-pico's link, socket and transport files 5,271 | -5,500 to -6,300 | O: down | MP8's test |
| **D2-8** | one JOIN reader and writer (MP10) | the reader and writers past the codec's | `GroupTxCore::write_join` 974; `wz_codecs::join` 526; `read_join` 315; `join_decode` 213; against `_zp_multicast_send_join` 276 | -500 to -1,000 | 0 | MP10's test |
| | **sum** | | | **-23,500 to -37,200** (-2,907 read, the rest estimated) | | |

The sum is of the twin's bytes; not all fall in the job (D2-2a moved 784 of its 2,907 there).
Against the 41,542 B excess, if every byte fell in the job, the lower end leaves the job about
18 KB above zenoh-pico's and the upper end about 4 KB above: D2 alone does not meet A1's end
criterion. The lanes that rewrite the same owners read lower on the job at their tips (section
10: D7 -10,863, PO -6,020, U1 -3,792, D8 -1,055 against `7e1cd6bf3e`), and overlap D2's bodies;
main reads A1 at D2-8 on the tip that holds them, and the criterion is not moved. D2-2's reading of
the twin with the switch on and off is the beside form's share that the breakdown could not
separate.

Order: U1 (`orw-s3-1130`) lands first and the lane merges it (section 10). Before it, the steps
whose bodies U1 does not rewrite: D2-8, and D2-7's half in `wz-runtime-posix`. After it: D2-2b,
D2-3 (with design D1's read: whichever lands first writes the read's carrier match), D2-4, D2-5
(after D4's replay), D2-6, D2-7's half in `wz-runtime-coop` (after group-face G5). With the switch
on, the holder's move from the table of groups into the face rows is `group-face.md` G1, G4 and G5,
unchanged by this note and not on the preset's path.

D2-7's half in `wz-runtime-coop` waits on group-face G5, which stands on G1 (decided 2026-12-03).
The open reads a group's endpoint once already: `TransportState::open_group` reads it once for each
join and hands the stack the read value, and no body of the open reads the text again. What MP8
moves is where the read value and the link's parts lie: G5 makes a join the group row's open, with
the stack's typed group and its parts placed in the row's send place, and MP8 writes that open from
one plan. Done before G5, the step would move the reading from the join into the session's open and
keep the value beside the table of groups, lines G5 writes again, for a few bytes; the posix half
(`Plan::fill_unspecified`, the sockets laid per interface) carries most of the step's bytes and does
not wait. Carrying the read value in the ABI's group join (`wz_capi_port::group::GroupJoin`), so
that each ABI reads it where it reads its config, changes the contract of three ABIs and is not
taken here.

### 8.3 What is left, read on main `de42310a00` (lane sized-1210, 2026-12-11)

Read by the source at that commit, not by a build. D2-1, D2-2a, D2-2b (`2140746971`,
`0d70e4eb7e`), D2-3, D2-4a, D2-4b, D2-7 and D2-8 are on main (8.1). D2-5 is on main too, as U5-2
and U5-3 of `advanced-group-kinds.md`: a declaration is told to the group by the one telling.
MP2 and MP3 of D2-6 are on main: a member's receive row is a link's (`peer_rx::PeerRx`) and a member
is a peer row of the face table (`registry.rs` @ `fn note_member`). Left:

| step | what stands on main | change | test, red when | estimate (twin) |
|---|---|---|---|---|
| D2-6, MP11 (done on this branch) | a member's ids written again in its row of the group's table (`MemberDeclarations::held`, `MemberKeyexprs`), the rows of the departed (`MulticastDispatcher::departed`) and two marks on each record for a member past its rows | the session's rows of remote declarations are the one record of what a member declared: the walk puts the member's tag in an id and keeps nothing, and a member's departure, which names its tag, is what the observer walks its rows by (`MemberRows`) | `two_members_one_id_stay_two_declarations`, `a_departed_member_retracts_kind_by_kind_in_id_order`: red when the rows are keyed by the id alone, or a departure leaves a row or takes another member's | 1,100 to 2,500 |
| U5-7 | the group's machines beside the table engine's | the machines on the table engine | u456's | u456's, after SCE ADR 0168 stage 1 |
| report | 8.1a's label of a member's link | the label written from the plan's text | the member report's test names the config in zenoh-pico's order | 0 |

**Why the cells stand.** The sessions cell of the api twin is W, as zenoh-pico counts its group's
work in its transport; what is left of the group as a second transport is the member's second record
of its declarations, which MP11 removed.

**MP11's bounds.** What a member may hold of one kind is what one peer may (`MAX_REMOTE_DECLS`),
which the table its rows are in holds and counts as it does a link's peer's; a build whose table has
no room bound has none for a member either, as zenoh-pico's list of a session's declarations has
none. A member's keyexprs stay `MAX_MEMBER_KEYEXPRS`, counted over the rows its tag is in; a host
puts it at every id there is and counts none, and its members share the rows of the group's face.

## 9. Documents this design amends, with the step that amends them

| document | section | amendment | step |
|---|---|---|---|
| `deploy/wz-config.toml` | `Z_FEATURE_MULTICAST_TRANSPORT` note; a new `[[capability]]` | the note says "held as a group face beside the unicast ones", which is the beside form; the preset holds the group as the session's one transport | D2-1 |
| `docs/c-abi-architecture.md` | 8.12 | the rejected one-face fast path stays rejected; the carrier is not it (one delivery path, kind fixed by the config) | D2-1 |
| `docs/c-abi-architecture.md` | 8.3, 8.4, 8.8 | a group's read slot and send place are the carrier's in a group session; the lock order is unchanged with the carrier's send place in a face's | D2-2, D2-4 |
| `docs/design/multicast-parity.md` | 3.2, section 4 | "the group is one face" is the beside form; MP4 to MP10 are D2's steps as section 8 maps them | D2-2 |
| `docs/c-abi-migration/group-face.md` | section 5 | G1, G4, G5 are the beside form's holder, off the preset's path | D2-2 |
| `docs/design/advanced-group-kinds.md` | U5 rows | U5-1 to U5-5 land through D2-5 and D2-6 | D2-5 |
| `crates/wz-capi-coop/Cargo.toml`, `crates/wz-capi-pico/Cargo.toml` | `group`, `multicast-transport` comments | "each a face of the session beside its links" holds with the switch only | D2-1 |

## 10. Interlocks

The lanes that write the same bodies, with what each changes in the group's files against its merge
base (`git diff --stat`, 2026-12-03) and the boundary this design keeps with it:

| lane | what it changes in the group's files | seam | boundary |
|---|---|---|---|
| U1, one session core (`orw-s3-1130`, landing next) | `engine/group.rs` 798 lines, `engine/direct.rs` 2,347, `engine.rs` 5,122, `arena.rs` 336, `transport/state.rs` 222, `multicast_dispatch.rs` 205: a group's read slot split into row and join parts, each session read from one reader's seat, the group's pace held in place, a group's replies encoded and drained through one body, a member's keyexpr ask answered from the session table as it is read, departed members held in rows, a group's sender marking its row due; it keeps `GroupTable`, `group_turn`, `publish_to_groups` and `RowKind::Group` | the read slot, the seat, the replies, the members' rows | U1 lands first and is the base of every step after D2-2a; the lane merges it and carries D2-2a's carrier and counts onto U1's table in that merge. D2-3 removes `group_turn`'s demultiplex over U1's seat; D2-5 removes what U1 leaves of `answer_asks` and `GroupKeyexprAnswers`; D2-6's member rows build on U1's departed rows. D2 does not write the seat or the round form |
| D1, one reader (`d1-receive-1202`) | `engine.rs` 631, `engine/direct.rs` 1,356, `engine/group.rs` 7 | the read's demultiplexer | D2-3 is D1's group arm; whichever lands first writes the read's carrier match, the other merges it |
| D4, declarations once (`d4-decl-1202`) | `engine/group.rs` 453, `engine.rs` 390, `engine/direct.rs` 64 | the telling and its replay on interest | D2-5 lands after D4 and removes the groups' arms of declare and retract that D4 leaves; D2 does not write the replay |
| D7, one body (`codec-size-1201`) | `multicast_dispatch.rs` 48, `wz-runtime-posix` `multicast.rs` 33, `engine.rs` 24, `engine/group.rs` 20; the job -10,863 at its tip | the codec's bodies inlined into the group's walk | D2 writes no codec body; D2-8 uses the codec's JOIN reader and writer as D7 leaves them; D2-6 and D2-7 read their bodies again on the main that holds D7 |
| D8, panic and heap (`d8-*`) | the panic sites of `multicast_dispatch.rs`; the node clock's and the wake's `Arc` design | panics, heap, shared ownership | D2 adds no `Arc`, no allocation and no panic site; the carrier's `unsafe` (the row's `UnsafeCell` join) stays in `engine/group.rs` and `engine/group_faces.rs`, proved under Miri by their place tests |
| D9, entity relation (`d9-entity-1202`) | `engine.rs` 370 | a declaration's rows | D2-5 tells through the declaration rows D9 leaves; no other shared body |
| PO, value keeping (`po-d5-1202`) | `arena.rs` 904, `engine/group.rs` 675, `engine.rs` 5,712, `transport/state.rs` 220; the job -6,020 at its tip | the arena plan's group rows (`lay_group_rows`, `group_rx`, the counts of faces and links) | PO owns the plan's form; D2 owns the counts (`GROUP_FACES`, `group_rows`, `faces_beside`); whichever lands second carries the other's into its form |
| memory provider (`mem-provider-1203`, after U1) | `engine/group.rs` 231, `transport/state.rs` 111, `arena.rs` 62 | where the carrier's rows are lent (`GroupCarrier::lent_in`, `counted`) | D2-2b lays the carrier through the session arena's interface as that lane leaves it; D2 does not write the provider |
| lane `u5e-1201` (`group-face.md` G5, G6) | `engine/group.rs` 1,578 and the rest of the group's files | the two-phase join, one head admission | D2-2b cherry-picks `8487fd2692` (2.7); G6 is the group carrier's admission |
| S4 (declarations once, replayed on interest) | | the telling | with D4, above |
| S5 (placement at build time) | | the region | D2-2b's carrier is laid as S5 lays the rest |
| U3 TL3 | | the link from one plan | D2-7 |
| Windows multicast (W1, W3, W5) | | the own datagram, the send off the session's lock | D2-3's and D2-4's Windows halves |

## 11. What this note does not claim

- No figure here was built or measured by this note; the bytes are function bytes of the ruler
  before 12-02, read by main, and D2-0 re-bases every target.
- That D2-2b's range holds: it depends on how much of the join's body the round form shares with
  the direct form, which the cut must leave compiling.
- That D2 alone reaches zenoh-pico's job: section 8.2's sum does not; the end reading counts the
  lanes of section 10 that land before it.
- That the 4,096 B frame and the Ir figures of section 1 still hold: neither was read again on
  `7e1cd6bf3e`.
