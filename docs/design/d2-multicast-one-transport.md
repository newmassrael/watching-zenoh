# Multicast as the session's one transport (design D2)

Status: design, 2026-12-02, written on `origin/main` `0e84586930`. Scope: the multicast job of
the twin (`pico-api-coop-nostd`) and of `pico-client-coop-nostd`, and the multicast cells of the
performance matrix. Nothing here was built or measured by this note: every figure is a reading
named beside it or an estimate that states its basis. Acceptance criteria are fixed in section 7
before any code of the steps is written, and are not moved by what the steps measure.

The owner's two standing rulings this design applies: a preset's contract is exactly the contract
of what it presets (a guarantee stronger than zenoh-pico's is a switch, off in the zenoh-pico
preset and on where a wz profile states it), and the structure is the long-term correct one
regardless of its cost to build.

## 1. The problem, in numbers

The whole-image breakdown of 2026-12-02 (integration `int-1202w2`, the size ledger's function
bytes, the ruler before the owner's 12-02 one) reads:

| reading | twin | zenoh-pico | excess |
|---|---:|---:|---:|
| ledger job `multicast` | 52,154 | 10,598 | +41,556 (4.9x) |
| the same job, api less client | 51,574 | 10,513 | +41,061 |
| bodies of the group's work (below) | 70,560 | about 10,600 | 6.7x |
| largest stack frame on the path | 4,096 (`Core::join_group`) | under 1 KiB | |

The bodies: `GroupStep::step::{closure#3}` 12,027; `TransportState::open_group` 10,587;
`Core::join_group` 8,433; `CoopEngine::group_turn` 6,002; `GroupPlace::step` 5,223;
`answer_asks` 2,203; `GroupPlace::build` 1,889; `drop_row::<GroupSlot>` 1,561. The client builds
no group (56 B). Instructions, the fourth reading of the multicast arm of `pico-compare`
(`docs/win-budget/ir-multicast.md` 7.9): a member's message received 4,808.0 Ir against
zenoh-pico's 3,531.9; a put 3,814.5 against 2,554.8.

`docs/design/multicast-parity.md` section 1 sorted the same excess (55,697 B at `def2719abe`)
into seven classes. Two facts decide this design:

1. **The group is a second kind of thing beside the faces.** A session holds a table of groups
   (`GroupTable`, a `GroupSlot` per group of the config, `engine/group.rs`), joined by a loop
   over `CoopConfig::groups` (`engine.rs` @ `fn join_groups(`), each also a row of the face
   table of kind `Group`. Every walk of the faces, every leg of an operation, the read's wait and
   the open ask which kind a row is and reach the group's state through the second table (class A,
   12,196 B at `def2719abe`; `group_turn`, `publish_to_groups`, `send_join_on_groups`,
   `ask_groups_for_keyexprs`, `upkeep_group`, `lay_group_rows` today).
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

The breakdown could not separate the share of the 70.6 KB that is the beside-and-several form from
the share that is the same work built another way (its section 7). This design makes the two
separable: step D2-2 measures it.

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

### 2.2 One session layer above both kinds

The session layer (L3, `u1-one-session-core.md` section 2) is the same for both carriers: a face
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
handle, and a demultiplexer over one handle is the blocking receive on it: the read task blocks in
the group's receive half (zenoh-pico's multicast read task, `src/transport/multicast/read.c` @
`z_result_t _zp_multicast_read(`), `zp_read` reads one datagram, and the group's bookkeeping (JOIN
beacon, members' leases, rejoin) runs at the carrier's due word, not per datagram
(`multicast-parity.md` MP5, D10's intent). No poll set, no walk of face rows, no group arm in the
links' wait exists in a group session's read.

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
was. The form is landed for the table of groups on lane `u5e-1201` (`8487fd2692`, `GroupRow::place`
with `hold` then `make`; twin text -336 B, no added RAM); D2-2 gives it to the carrier.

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
the set and ships in neither pico preset image. It keeps its holder in both switch states; the open's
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

## 8. Steps

Each step compiles alone, deletes its old path in the same commit, keeps every test, and is
measured by main at its tip against section 7. Estimates are of the twin's loaded bytes from the
bodies and classes of section 1; Ir estimates are `multicast-parity.md`'s where a step is its MP.

| step | change | deletes (off form) | twin (est.) | Ir (est.) | test, red when |
|---|---|---|---:|---|---|
| **D2-0** | main reads the base: A1 to A7 on the twin, the client and zenoh-pico's best build | | 0 | | |
| **D2-1** | the capability and the contract: `multicast-beside-unicast` in `deploy/wz-config.toml`, `wz-capi-pico`, `wz-capi-coop`; the config states the carrier; off, an open with a group beside a link or listen, or two groups, is refused by name before anything is built | `CoopConfig::groups` as a list (off: one optional group) | -100 to -400 | 0 | `a_group_beside_a_link_is_refused_without_the_switch`, `a_second_group_is_refused_without_the_switch` (red if the open answers `Ok` or lays a region); `a_group_alone_opens_as_the_sessions_transport` |
| **D2-2** | the carrier: a group session's L2 value is the one row of `GroupCarrier`, laid in the region at open (the two-phase join of 2.7 joins it with `8487fd2692`); the group's L3 row the one face; the beside form's walks move under the switch into `group_faces.rs` | the row walks of `GroupTable`, `join_groups`' loop and its `MAX_TASKS` bound, the faces, link slots and waits a group session counted for `max_faces` | -6,000 to -10,000 | O: -5 to -15 % | `a_group_session_lays_one_group_and_no_link_rows` (red if the plan lays a link L2 slot or a table of groups); `a_refused_join_leaves_no_carrier`; the rejoin-in-place tests moved onto the carrier |
| **D2-3** | one read (2.3): the group carrier's blocking receive; the walk hands each message by a direct call to the record hand (MP4, MP5) | `group_turn`'s demultiplex, the links' wait's group arm, the pump's move, the group arms of the event glue | -3,000 to -6,500 | M1: -1,950 to -2,400 | k datagrams cost k receives and one bookkeeping turn (red if a receive finds none after a datagram, or the bookkeeping runs per datagram); a group session's read never walks a face row |
| **D2-4** | one write (2.4): the carrier's write is one leg; the send place holds the batch buffer, the SNs and one held datagram (MP6, MP7) | `publish_to_groups`, the groups' leg beside the face legs, `GroupTxStage`'s lanes and records outside `transport-qos` | -4,000 to -7,500 | M2: -150 to -400 | a put on a group session writes once with the session taken once and no face leg built; a refused datagram leaves first at the next write |
| **D2-5** | one telling (MP9, U5-2, U5-3): a declaration, retraction, filter and ask reach the carrier's group by the one telling; a member's ask is the session's one Interest answer | `send_join_on_groups`' walk, `ask_groups_for_keyexprs`, the groups' arms of declare and retract, `GroupKeyexprAnswers`, `answer_asks` | -2,000 to -4,000 | 0 | a declaration reaches the group once (red if told twice or by a second walk) |
| **D2-6** | the member rows (MP2, MP3, MP11), both forms | as `multicast-parity.md` names them | -6,100 to -8,500 | M1: -10 to -40 | MP2's, MP3's and MP11's tests |
| **D2-7** | the group link opened from one plan (MP8, U3 TL3) | `open_group`'s locator and interface lines, `Plan::fill_unspecified` | -5,500 to -6,300 | O: down | MP8's test |
| **D2-8** | one JOIN reader and writer (MP10) | the reader and writers past the codec's | -300 to -500 | 0 | MP10's test |
| | **sum** | | **-27,000 to -43,700** | | |

Against the 41,556 B excess of section 1, the lower end leaves the job about 14.5 KB above
zenoh-pico's and the upper end at it; on the 12-02 ruler both sides move and D2-0 re-bases the
target. D2-2's reading of the twin with the switch on and off is the beside form's share that the
breakdown could not separate.

Order: D2-1, D2-2 first (the preset's gain needs no other lane). D2-3 with design D1's read; D2-4
after `group-face.md` G2 (landed in part) and U1 K4; D2-5 with the S4 declaration design; D2-6 and
D2-8 as `multicast-parity.md` orders them; D2-7 after U3 TL3. With the switch on, the holder's move
from the table of groups into the face rows is `group-face.md` G1, G4 and G5, unchanged by this note
and not on the preset's path.

## 9. Documents this design amends, with the step that amends them

| document | section | amendment | step |
|---|---|---|---|
| `deploy/wz-config.toml` | `Z_FEATURE_MULTICAST_TRANSPORT` note; a new `[[capability]]` | the note says "held as a group face beside the unicast ones", which is the beside form; the preset holds the group as the session's one transport | D2-1 |
| `docs/c-abi-architecture.md` | 8.12 | the rejected one-face fast path stays rejected; the carrier is not it (one delivery path, kind fixed by the config) | D2-1 |
| `docs/c-abi-architecture.md` | 8.3, 8.4, 8.8 | a group's read slot and send place are the carrier's in a group session; the lock order is unchanged with the carrier's send place in a face's | D2-2, D2-4 |
| `docs/design/multicast-parity.md` | 3.2, section 4 | "the group is one face" is the beside form; MP4 to MP10 are D2's steps as section 8 maps them | D2-2 |
| `docs/c-abi-migration/group-face.md` | section 5 | G1, G4, G5 are the beside form's holder, off the preset's path | D2-2 |
| `docs/design/u456-advanced-group-kinds.md` | U5 rows | U5-1 to U5-5 land through D2-5 and D2-6 | D2-5 |
| `crates/wz-capi-coop/Cargo.toml`, `crates/wz-capi-pico/Cargo.toml` | `group`, `multicast-transport` comments | "each a face of the session beside its links" holds with the switch only | D2-1 |

## 10. Interlocks

| lane | seam | how D2 takes it |
|---|---|---|
| design D1 (the receive path, one reader per session) | the read's demultiplexer | D2-3 is D1's group arm; whichever lands first writes the read's carrier match |
| S4 (declarations once, replayed on interest) | the telling | D2-5 lands with it |
| S5 (placement at build time) | the region | D2-2's carrier region is laid as S5 lays the rest |
| lane `u5e-1201` (`group-face.md` G5, G6) | the two-phase join, one head admission | D2-2 builds on `8487fd2692`; G6 is the group carrier's admission |
| U3 TL3 | the link from one plan | D2-7 |
| Windows multicast (W1, W3, W5) | the own datagram, the send off the session's lock | D2-3's and D2-4's Windows halves |

## 11. What this note does not claim

- No figure here was built or measured; the bytes are function bytes of the ruler before 12-02, and
  D2-0 re-bases every target.
- That D2-2's range holds: it depends on how much of the second table's lines the round form shares
  with the direct form, which the cut must leave compiling.
- That the end reaches zenoh-pico's job: the sum's lower end does not.
