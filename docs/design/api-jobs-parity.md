# The twin by job: wz's bytes for each of zenoh-pico's jobs, and the one cause

Status: reading and choice, 2026-11-30, on the integration base `08a844299f` (int-1130b). The API
twin (`pico-api-coop-nostd`) is 2.01x zenoh-pico on the size ledger's areas (565,890 B against
281,808 B, sessions 219,919 against 55,128). This note splits both images by the JOB each body
does, names the structure that makes each job's excess, and chooses the one cause the largest share
of the excess comes from. Nothing was built or run by this note: the readings are the twin's shipped
library and its zenoh-pico reference as the size ledger's run of that base left them.

## 0. How the bytes were read

- **Bodies, whole.** Every function symbol of each library with its size (`nm -S`): the twin's
  `libwz_capi_pico.so` of the case, 2,164 bodies, 569,094 B; the zenoh-pico reference built by
  the same run, 2,224 bodies, 280,287 B (the vendored allocator, 1,521 B, is the ledger's heap
  area and left out). A body's inlined callees are counted in it, so a body's bytes go to the job
  of its entry. The ledger reads owners by line table instead; its area and job sums differ from
  these, and this table is a reading for choosing a structure, not a gate.
- **Jobs.** Each body is placed by its name (wz: the path and method, generics left out; zenoh-pico:
  its file, then its name where a file serves several jobs, as `api.c` and `primitives.c` do).
  The rules are ordered: advanced, connectivity, scouting, matching, multicast, declare,
  liveliness, query and reply, keyexpr, publish, subscribe and deliver, codec, the tasks and the
  pump, open and close, the unicast transport, links and text, payload values, system, the rest
  collections and language. `declare` is the entities' declare and undeclare of every kind and
  their telling to the peers (the interest included), on both sides. Neither library links an
  admin space in this case: the admin job has no body on either side.
- **The cooperative engine** column is the bytes of the job held by bodies whose path is
  `wz_capi_coop::engine` (its group included): the layer between the doors and the session core.

## 1. The table

| job | wz bodies | wz B | pico bodies | pico B | excess B | x | in the cooperative engine B |
|---|---:|---:|---:|---:|---:|---:|---:|
| tasks-pump | 87 | 76,418 | 82 | 16,838 | +59,580 | 4.54 | 61,663 |
| multicast | 79 | 64,582 | 88 | 15,987 | +48,595 | 4.04 | 46,053 |
| query-reply | 309 | 61,863 | 212 | 23,635 | +38,228 | 2.62 | 18,148 |
| subscribe-deliver | 123 | 35,738 | 76 | 8,058 | +27,680 | 4.44 | 25,028 |
| declare | 69 | 47,401 | 75 | 20,003 | +27,398 | 2.37 | 26,963 |
| open-close-session | 86 | 30,354 | 135 | 10,804 | +19,550 | 2.81 | 17,357 |
| collections+language | 282 | 32,014 | 186 | 12,540 | +19,474 | 2.55 | 4,911 |
| codec | 114 | 47,204 | 256 | 30,574 | +16,630 | 1.54 | 0 |
| advanced | 198 | 54,047 | 173 | 39,551 | +14,496 | 1.37 | 2,066 |
| publish | 31 | 10,617 | 25 | 3,500 | +7,117 | 3.03 | 6,362 |
| scouting | 39 | 11,952 | 52 | 6,271 | +5,681 | 1.91 | 0 |
| links+text | 103 | 14,035 | 80 | 9,986 | +4,049 | 1.41 | 678 |
| keyexpr | 100 | 23,271 | 118 | 19,492 | +3,779 | 1.19 | 1,461 |
| machines(SCE) | 19 | 3,221 | 0 | 0 | +3,221 | - | 0 |
| connectivity | 124 | 15,857 | 135 | 13,944 | +1,913 | 1.14 | 0 |
| matching | 37 | 4,841 | 42 | 4,564 | +277 | 1.06 | 1,415 |
| system | 59 | 2,828 | 63 | 2,700 | +128 | 1.05 | 78 |
| transport-unicast | 104 | 18,740 | 99 | 19,127 | -387 | 0.98 | 59 |
| liveliness | 27 | 4,664 | 40 | 5,869 | -1,205 | 0.79 | 854 |
| payload-values | 174 | 9,447 | 287 | 16,844 | -7,397 | 0.56 | 0 |

The ten rows of most excess, with the structure each comes from and the note that owns its steps:

| job | the largest wz bodies (B) | zenoh-pico's (B) | the structure | owning steps |
|---|---|---|---|---|
| tasks and pump | `CoopEngine::read_faces` 11,281, `drive_link` 6,757, `open_links` 6,247, `link_wait` 4,682, `face_turn` 4,299, `SessionDrive::close` 4,193, `walk_pump` 4,089, `place_link_session` 3,330 | `_zp_unicast_read_task_fn` 1,712, `_z_executor_spin` 1,329, `_z_client_reopen_task_fn` 975 | the engine keeps its own record of each face (`DirectFaces`, `DirectSlot`, the supervisor's `Face`) and steps it by a body per phase, each inlining the session's lock and the walk of those records | U1 S1e to S1h (`u1-one-session-core.md` 5.7) |
| multicast | `GroupStep::step` 11,644, `TransportState::open_group` 10,587, `Core::join_group` 7,338, `GroupPlace::step` 4,412, `group_turn` 3,605 | `_z_multicast_handle_transport_message` 3,043, `_z_listen_udp_multicast` 1,454 | a second table of groups beside the faces, with its own seat, pump, stage and turn | `multicast-parity.md` MP2 to MP11, group-face G1 to G5, U1 S2 |
| query and reply | `get_door` 7,944, `CoopEngine::get_on_wire` 5,947, `ChainAdmission::show_query` 2,195, `keep_copy` 1,770 | `_z_trigger_queryables` 2,508, `_z_query` 1,186 | a get held in four places (the legs, the table's row, the face sink, the cancellation fan); the door marshals the port's vocabulary | `core-parity-2.md` CP-E1 to CP-E5; the doors' one get entry (U2) |
| subscribe and deliver | `CoopEngine::deliver`'s closure 11,058, `DirectSink::hand_push` 4,215, `hand_request` 2,528, `hand_response` 2,363 | `_z_trigger_subscriptions_impl` 1,908, `_z_handle_network_message` 776 | the hand-out a pass per owed thing, each with its own word and its own take of the lock; a hand entry per kind | `l3-parity.md` D1, D2, D3a, D3b (H1 and H2 built) |
| declare | `CoopEngine::declare_row` 10,148, `undeclare_row` 3,669, `SessionEngine::declare_entity` 3,253, `replay::told` 1,762 | `_z_interest_process_declares` 851, `_z_interest_send_decl_queryable` 767 | the kind turned into code twice (the engine's order to the tables' ask, then a `declare_*` per kind), the groups' asks and retractions as loops of their own | `l3-parity.md` E1, E2; `core-parity-2.md` CP-B1 |
| open and close | `CoopEngine::assemble` 4,808, `lend_session` 4,708, `z_open` 4,220, `Registry::init_at` 2,792 | `_z_open_connect_locator` 1,418, `_z_session_init` 781, `_z_open` 744 | every table lent at run time from an arena where the region plan is known at build time | U1 R1, U1 P1 |
| collections and language | `let_go_of_drained` 1,486, `drop_in_place` 1,374, `lay_push` 1,367, `EntityPlace::put` 1,049 | `_z_sortedmap_insert` 292, `_z_list_extract_filter` 278 | the lenders and the drop glue of the rows the engine and the core each keep | none of the session notes; `heap-parity.md` for the lenders |
| codec | `RequestWriter::write_layout` 4,183, `LentDeclaration::write_wire` 3,617, `read_declare` 3,296 | `_z_n_msg_copy` 1,296, `_z_response_encode` 770 | the codec job's own | `docs/size/steps/codec-parity.md` (its lane is live) |
| advanced | `declare_subscriber_state` 5,063, `ze_declare_advanced_publisher` 4,656, `Block::publish` 2,535 | `ze_declare_advanced_subscriber` 3,297, its sample handler 2,769 | the advanced host bound to the engine through the port's trait | `edge-parity.md`, advanced-as-kind |
| publish | `CoopEngine::put_on_faces` 3,709, `decide_put` 1,243, `MsgPutWire::write_source` 1,229 | `_z_publisher_put_impl` 1,006, `_z_write` 361 | the put's legs written per face and per group by the engine | `l3-parity.md` P2 (P1 built); MP6 |

## 2. The one cause

Seven jobs (the pump, multicast, query and reply, subscribe and deliver, declare, open and close,
publish) hold 228,148 B of the twin's excess. Of their 326,973 B, 201,574 B are bodies of the
cooperative engine; over the whole image the engine holds 213,096 B in 183 bodies (168,776 B in
166 bodies, its group 44,320 B in 17), 37 % of the twin. zenoh-pico does the same seven jobs in
98,825 B.

**The cause: the cooperative engine is a second session between the doors and the session core.**
The door's session is the engine (`crates/wz-capi-pico/src/session.rs:1310`,
`type Engine = wz_capi_coop::CoopEngine<PicoLinks, SessionClockOf>`), and each job is one of its
methods, an entry kept out of line whose body inlines everything the job reaches:

- the session taken with the faces' send places (`live_on_link`), the session core's tables
  worked, then the engine's own records of every face and every group walked to tell them: in
  `declare_row` (`crates/wz-capi-coop/src/engine.rs:12495`) the tables' declare, the
  announce to each face, the ask of each group, the liveliness ask, the faces settled and the
  matching listeners read, all in one body of 10,148 B; the same shape in `undeclare_row`
  (`engine.rs:12712`), `put_on_faces` (`engine.rs:11434`), `get_on_wire` (`engine.rs:15113`);
- the faces' life stepped by bodies of the engine over its own face records: `read_faces`
  (`crates/wz-capi-coop/src/engine/direct.rs:3622`), `open_links` (`direct.rs:3433`),
  `face_turn` (`direct.rs:4550`), `link_wait` (`direct.rs:4625`), `drive_link`
  (`direct.rs:5053`);
- the groups a second table beside the faces with their own step and open:
  `GroupStep::step` (`crates/wz-session-core/src/group_step.rs:379`),
  `TransportState::open_group` (`crates/wz-runtime-coop/src/transport/state.rs:670`),
  `Core::join_group` (`engine.rs:7545`);
- what the jobs owe the program handed out by one closure of passes, each pass its own word and
  its own take of the session (`hand_out_entered`, `engine.rs:10605`).

So each job carries its own copy of the take, the face walk and the record reads, and a face, a
group and an entity each have a holder in the engine beside the one in the session core.
zenoh-pico has one `_z_session_t`: each job is one function over its lists, the transport's peers
are its one face table, and a send is `_z_send_declare` or `_z_write` on that table.

No other cause comes near: the next, the group's second table, is 44,320 B and is the same cause in
the multicast job.

## 3. The replacement, by job

The textbook form is one implementation of each job in the session core over face rows, the face's
I/O outside it (P2 of `c-abi-architecture.md`), and the kind of an entity a row of data where the
code repeats a flow per kind (`l3-parity.md` 4.3, `KindFacts`). It is designed: the core and its
face rows in `u1-one-session-core.md` (sections 3 and 5), the per-job bodies in `l3-parity.md`,
`core-parity-2.md` and `multicast-parity.md`. What this note adds is the bar each job's steps are
read against: zenoh-pico's bytes for the same job, not the area the bodies happen to be counted in.

| job | the one body after | steps | ceiling: zenoh-pico's B for the job |
|---|---|---|---:|
| tasks and pump | the pump: one wait over the face rows, `FaceRead::walk`, `SessionState::look` where due | U1 S1e to S1h | 16,838 |
| multicast | the group a face row of kind `Group`, stepped by the same look and walk; members its peer rows | G1 to G5, U1 S2, MP2 to MP11 | 15,987 |
| query and reply | one get row with its legs a relation by face; one reply admit; one reply writer | CP-E1 to CP-E5, the doors' one get entry | 23,635 |
| subscribe and deliver | one record hand (built) and one owed list handed out once | D1, D2, D3a, D3b | 8,058 |
| declare | one declare and one undeclare in the tables, `KindFacts` by kind; one tell over the face rows | E1, E2, CP-B1 | 20,003 |
| open and close | the open over one region plan, face row 0 written; `close` a Close per face | U1 R1, S3 | 10,804 |
| publish | one put decided once; its legs one per face row through the row's send place | P2, MP6 | 3,500 |

## 4. The first step, and who writes it

The replacement's first unwritten step is U1 S1e: the face row's transport column, the link
session and its router moved out of `DirectSlot` into `FaceRead` (`u1-one-session-core.md`
5.7). It is written by U1's lane (`u1-core-1130b`, live, eight commits past this base in
`engine/direct.rs`, `engine.rs` and their tests), so it is not written here: a second writer of
the same bodies would be merged against the first.

The steps of the replacement that wait on nothing unbuilt and that no live lane writes, by the
bytes they take (each note's own estimate):

| step | job | takes (est. B) | waits on |
|---|---|---:|---|
| `l3-parity.md` E1, one declare and one undeclare | declare | -12,068 to -13,718 | U1 K4 (built) |
| `l3-parity.md` D3a, face changes owed by the look | subscribe and deliver | -2,451 to -2,751 | none |
| `l3-parity.md` L1, `FaceLinkRow` a plain value | connectivity | -1,732 to -1,832 | none |

U1 R1 waits on nothing unbuilt either, but its design (`u1-r1-region-open.md`, part 1) builds a
place's set by `FaceTables::rowless_over_zero`, which K3a removed with `FaceTables`
(`u1-one-session-core.md` 5.5): it is read again against `FaceRow` before its first part is
written. D1 and D2 follow S1g (`l3-parity.md` 11, "Order after H2b").

## 5. What this note does not claim

- No figure was built or measured by this note. The body sizes are the symbols of the libraries
  the ledger's run of `08a844299f` built; the job of a body is a rule over its name, and a body
  that serves two jobs is counted in the first rule that names it.
- That the steps reach the ceilings: each step is read on main's explain at its SHA against the
  ceiling of its job in section 3, as the parity notes read their clusters.
