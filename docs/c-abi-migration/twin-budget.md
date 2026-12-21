# The API twin and the client under zenoh-pico: one budget, one structure, one order (twin-budget)

This is the top-down design of wz's size and speed against zenoh-pico for the zenoh-pico preset:
the client case (`pico-client-coop-nostd`) and the API twin (`pico-api-coop-nostd`). It
holds every feature step's increment, area by area, to zenoh-pico's increment of the same step,
names the duplicated engines the bodies show, gives the one structure that replaces each, and orders
the steps by bytes closed per unit of risk. The lane designs it builds on found real causes; this
document does not repeat their readings, it cites them and places them in one plan.

Nothing in this document was built or measured by it. Every number marked "measured" is a reading
named in section 1; every number marked "est." is an estimate with its basis beside it.

## 0. Summary

- The excess is **377,788 B** by area (twin 658,075 against 280,287): 12,170 in the client base and
  365,618 in the ten feature steps. The per-lane trims of 11-28 took about 17,300 B of it that main
  measured (twin-driver -14,216, twin-edge -1,911, twin-doors -1,150).
- The excess is not monomorphisation: bodies compiled more than once add 23,480 B beyond their
  first copy in the twin (section 3.9). It is **second engines**: a group is a second session
  (bodies named for it: 139, 86,647 B), advanced is a host of its own beside the session (185
  bodies, 71,712 B), each kind of entity has its own declare, undeclare and hand-off bodies (17
  bodies, 28,986 B), the reply and get writers are hand-written beside the generated codec, the
  threaded read is a second read, and every machine is its own table engine instance.
- The target structure is the one `docs/c-abi-architecture.md` already states (P1, P5, P7, P8):
  one session whose faces are rows (a group is a face, its members are peers), one receive walk
  and one sink, one transmit walk, advanced on the session's rows, one table set (L3), one codec,
  doors that only validate and map, and compiled machines.
- The budget (section 2) sets every step's increment in every area to at most zenoh-pico's. Four
  rows cannot be met by structure because they are not the same work: D3's member scope (wz-only,
  kept by the owner), link admission (wz-only switch), zenoh-pico's codecs held in its base and not
  in its step (an attribution), and zenoh-pico's C library `strtod` outside its count.
- The plan's target closes about 371,500 B (section 2.5); its steps are priced to about 130,700
  (est.), and the rest is named per structure and lane, not yet priced by line.
- The first five steps (section 4): land what is measured (B0); reopen SCE ADR 0159, measured at
  client -4,693 B and open 0.91 (B1); the group's one peer row and one walk (B2); one table set for
  the cooperative engine, a new lane (B6); advanced on the session's rows, AS5 to AS7 (B7).
- Needs the owner (section 7): ADR 0159's reopening; D3 and link admission as wz-only rows; two
  attribution rulings; the kept-sample form of advanced; three new lanes.

## 1. Readings

| reading | what it gives |
|---|---|
| main's `size_ledger_gate.py --per-feature pico-api-coop-nostd` on int-1128m `cd4e64b41a` (zenoh-pico `6a881c21dad1`, GNU ld 2.42, cc 13.3.0) | each feature step's bytes by area, wz and zenoh-pico (section 2) |
| main's `size_ledger_gate.py --explain pico-api-coop-nostd pico-client-coop-nostd` on the same tree (report schema 6) | every body of the twin and the client by symbol, bytes, area, owner and source origin; zenoh-pico's bodies the same (section 3) |
| main's totals on main `93f372edb8` | the client 182,670 against 170,500, the twin 658,075 against 280,287, by area (section 2) |
| main's `pico-compare.sh opprofile` and `subprofile` readings (callgrind Ir, W/P) | open 1.04 to 1.06, get 0.94, put 0.79 to 0.83, declare 0.59 to 0.72, receive tcp 0.79, the zenoh-c family's receive 1.36 to 1.45 (section 5) |
| the measure branch `sce-0159-1128` (SCE ADR 0159's prototype) as main read it | client -4,693 B, transport -4,860 B, open 46,083 Ir against P 50,684 (section 6) |
| Layer Q's `qemu-demo` on thumbv7m at `cd4e64b41a` | 26,520 B against the 11-23 row's 24,876 (`scripts/check-footprint.sh`, the `qemu-demo` rows) |
| the lane designs: `twin-sessions.md`, `twin-doors.md`, `twin-driver.md`, `twin-query.md`, `twin-edge.md`, `client-transport.md`, `open-next.md`, `capi-c-engine.md` (each on its lane branch), `docs/c-abi-architecture.md`, `docs/c-abi-l3-tables.md` | the causes and the priced steps cited below |

The explain run reads the client's transport 27,063 and codec 30,114 where main's totals read
27,069 and 30,108 (the write buffer's halves, ruled R-1, moved 6 B between the two); the tables
below use main's totals.

Owner rulings that bound the design: the ship form is no_std and no heap; D-API-1 (the twin is
zenoh-pico's preset plus peer, advanced, unstable-api and connectivity; a behaviour only wz has is a
row of its own); SCE generates the machines through a thin seam; the upstream presets are wz's
presets, not its boundary.

## 2. The budget

### 2.1 The rule

For every feature step and every area: **wz's increment is at most zenoh-pico's increment**, so the
step's excess is at most 0. A cell where wz already adds less than zenoh-pico keeps its lead (its
target is "no higher than today"). For the client base, every area is at most zenoh-pico's area.
The rows a structure cannot meet are taken out of the parity budget only as the separate rows of
section 2.4, each with its cost.

### 2.2 Today's excess, by step and area

wz's increment less zenoh-pico's, bytes, measured (`cd4e64b41a`):

| step | sessions | doors | transport | driver | keyexpr | codec | language | total |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| scout | +2,180 | +6,874 | +1,818 | +3,460 | 0 | +1,025 | +1,464 | +16,821 |
| peer | +21,154 | +331 | -743 | +14,973 | -39 | +1,088 | +2,296 | +39,060 |
| multicast-transport | +44,421 | +950 | +7,726 | +19,179 | +91 | +14,426 | +10,889 | +97,682 |
| query | +19,678 | +10,917 | +1,169 | +3,096 | -34 | +17,566 | +2,017 | +54,409 |
| queryable | +12,851 | +8,112 | +607 | +668 | +1,439 | +6,104 | +244 | +30,025 |
| liveliness | +10,368 | +1,852 | -91 | +242 | -511 | -4,222 | +191 | +7,829 |
| liveliness-get | +3,214 | +932 | +282 | +195 | -9 | +23 | +727 | +5,364 |
| advanced | +17,362 | +35,794 | +849 | +4,433 | +339 | +139 | +2,242 | +61,158 |
| connectivity | +14,715 | +2,385 | -2,358 | +4,435 | 0 | +6 | +6,729 | +25,912 |
| multi-thread | +16,612 | +517 | +1,665 | +7,818 | -11 | -43 | +800 | +27,358 |
| **steps, sum** | **+162,555** | **+68,664** | **+10,924** | **+58,499** | **+1,265** | **+36,112** | **+27,599** | **+365,618** |
| client base | +21,755 | +16,398 | +13,118 | +6,149 | -3,829 | -5,332 | -36,089 | +12,170 |
| **twin, total** | **+184,310** | **+85,062** | **+24,042** | **+64,648** | **-2,564** | **+30,780** | **-8,490** | **+377,788** |

zenoh-pico builds its liveliness get under `Z_FEATURE_LIVELINESS`, so its `liveliness-get` step
adds nothing; the two steps are one budget: sessions +13,582, doors +2,784, transport +191,
driver +437, keyexpr -520, codec -4,199, language +918.

### 2.3 Targets and the structure that closes each cell

Every positive cell's target is 0 unless section 2.4 names a row. The structures (A to K) are
section 3's; the steps (B0 to B19) section 4's.

| step | area | excess | target | closed by |
|---|---|---:|---:|---|
| scout | doors | +6,874 | 0 | G: the hello a view of the process pool (`z_hello_clone` 1,727 against zenoh-pico's 9), the scout window's session work out of the door (`wz_capi_pico::scout` 4,916 against zenoh-pico's 582) (B12) |
| scout | driver, language | +3,460, +1,464 | 0 | I: one reader of address text (TE3, TE4, TE4b, committed; main measured the scout's excess 16,821 to 15,259 after round one) (B0) |
| scout | sessions, transport | +2,180, +1,818 | 0 | H: the scouting machine (`ScoutingPolicy`, its own table engine instance; transport +1,818 with `event_queue` 1,045) compiled or written as zenoh-pico's `_z_scout_inner` is (B1 follow-up) |
| scout | codec | +1,025 | 0 | F (B10) |
| peer | sessions | +21,154 | 0 | A: a peer's face a row of the one session, not a session lent per face (`lend_session` 4,574, `PeerPools::lent` 1,427, `lend_set` 1,082, `row_pool` 9,947 against the client's 107) (B11) |
| peer | driver | +14,973 | 0, less 2.4's link admission | J and the accept: one wait for an outbound slot (W3, committed), the accept's count (W4), the read over accepted faces one walk (W1, committed) (B0, B11) |
| peer | language, codec | +2,296, +1,088 | 0; codec is 2.4's attribution | A; the accepting handshake's encoders (zenoh-pico's step adds 0 B of codec, so its are in its base) |
| multicast-transport | sessions | +44,421 | 0, less 2.4's D3 | A, B, C: the group a face, its members peers, read by the links' walk into the links' sink, sent by the links' walk (MC4 to MC8) (B0, B2 to B5) |
| multicast-transport | driver | +19,179 | 0 | A: the join in place and the link at the link lane's form (`Core::join_group` 17,984 whole, 9,085 of it driver; `wz_runtime_posix::multicast` 8,279; `group_drive::stage` 3,865) (B5) |
| multicast-transport | codec | +14,426 | 0 | B: a member's Frame and Fragment read by the links' walk (`MemberRecords::record` 1,882 of codec, `GroupRun::step`'s walk 1,647) (B2); the rest is MC2's owned writers, which move to `liveliness` (+about 4,000 there) |
| multicast-transport | language, transport, doors | +10,889, +7,726, +950 | 0 | A, B, C, H: `multicast_rx` 2,616, `multicast_tx` 2,144, the two group machines (B1, B2) |
| query | sessions | +19,678 | 0 | E: the get one row of the table set (`get_on_wire` 5,258, `hand_lent_reply` 4,780, `Registry::admit_reply` 2,774, `RemoteQueryableTable`'s walk 3,080) (B6) |
| query | codec | +17,566 | +5,065 (2.4) | F: one layout (T2, committed) and the lent writers generated (B10); zenoh-pico's Request and Response codecs, 5,065 B, are in its base |
| query | doors | +10,917 | 0 | G: one fan (committed), the querier's doors through the get's (`get_inner` 1,720, `z_querier_get_with_parameters_substr` 1,640) (B12) |
| query | driver, language, transport | +3,096, +2,017, +1,169 | 0 | E (B6) |
| queryable | sessions | +12,851 | 0 | E: the queryable a row kind (`Registry::new`'s growth 4,411, `hand_lent_query` 2,342) (B6) |
| queryable | doors | +8,112 | 0 | G: the three reply doors one body (committed), the query object a row handle (`clone_query_marshal` 1,726) (B0, B12) |
| queryable | codec | +6,104 | 0 within the query budget | F: the reply laid out once (T1, committed, -2,800 to -3,800 est.) (B0, B10) |
| queryable | keyexpr | +1,439 | 0 | G: the three reply doors one body, which judges a reply's key once (committed `3d00d9ffe1`; the doors judged it in canon form twice) (B0) |
| liveliness (+get) | sessions | +13,582 | 0 | E: tokens and liveliness subscribers row kinds (`declare_liveliness_subscriber_on_wire` 2,672, `hand_lent_token` 1,134, the snapshot's fan 3,207 now one fan) (B0, B6) |
| liveliness (+get) | doors | +2,784 | 0 | G (B12) |
| advanced | doors | +35,794 | 0, less 2.4's `strtod` | D: the advanced subscriber and publisher rows of the session (AS1 to AS7, `twin-doors.md` 7.3) and one kept-sample form (7.6) (B7, B8) |
| advanced | sessions | +17,362 | 0 | D: jobs as deadlines with a row (AS4, committed), `hand_history` 2,204 on the get's row; `time_range` 5,769 (2.4) |
| advanced | driver, language | +4,433, +2,242 | 0 | D: the host's closures (`wz_host_sync::in_place` 3,570, 369 in the client) leave with the counts (B7) |
| connectivity | sessions | +14,715 | 0 | A, I: a face's row of plain values read where the face table keeps it (`FaceLinkRow::clone` 3,701, `link_of_row` 3,581, `face_plane` 1,776, `told` 1,408) (B0, B14) |
| connectivity | language | +6,729 | 0 | I: one composer of address text (TE1, committed; `text_out` 6,525) (B0) |
| connectivity | driver, doors | +4,435, +2,385 | 0 | A, G (B12, B14) |
| multi-thread | sessions | +16,612 | 0 | J: the read task's body the read itself (`run_body` 6,405 beside `zext_session_step` 2,288 and `face_turn` 4,825), one decision of a put (W5, S1, committed) (B0, B13) |
| multi-thread | driver | +7,818 | 0 | J: zenoh-pico's own threaded form adds 4,404 B of driver; wz's M6 (its tasks, condition variables, waits) is about 1,260 (B13) |
| multi-thread | transport, language, doors | +1,665, +800, +517 | 0 | J (B13) |
| client base | sessions | +21,755 | 0 | E, H: the engine's per-kind bodies on one table set (`CoopEngine` 13,155, `slot_map` 6,129, `session_tables` 5,933, six declare and undeclare bodies 5,486) (B6) |
| client base | doors | +16,398 | 0, less 2.4's `bytes` | G: `z_open` 2,943 whole against zenoh-pico's 1,323 (`z_open` and `_z_open`), `keyexpr` 5,027, `pubsub` 5,001 (B12) |
| client base | transport | +13,118 | 0 | H: compiled machines, measured -4,860 (B1); K: the link's life as the compiled machine's actions (B16, new, unpriced) |
| client base | driver | +6,149 | 0 | A, J: `faces` 2,411, `kept` 1,375, `session_drive` 1,162 (B6, B13) |
| any step | keyexpr, language, codec where negative | below 0 | no higher than today | each step's guard |

### 2.4 What structure cannot meet, and what it costs

| row | kind | cost | basis |
|---|---|---:|---|
| D3's member scope (multicast) | wz-only behaviour, kept by the owner | 3,000 to 5,000 est. | `twin-sessions.md` section 5; the module `multicast_member_scope` alone is 1,333 measured |
| link admission (peer) | wz-only switch (`link-admission`, C23, C24) | 1,842 measured | `twin-driver.md` P5: `node_is_held` 1,004, `read_node` 611, `owing_waits` 227 |
| zenoh-pico's codecs in its base (query, queryable, peer) | attribution | 5,065 (query) and up to 1,088 (peer) | `twin-query.md` section 1: zenoh-pico compiles its Request, Response, Reply, Err and ResponseFinal codecs whatever its switches say; the client's codec wins (0.85) partly because wz's client carries none |
| zenoh-pico's `strtod` (advanced's time range) | attribution | not measured | `twin-doors.md` section 2: zenoh-pico's `_z_time_range_*` (2,369) calls the C library's `strtod`, which the gate does not count; wz's reader is `decimal_digits` 1,981, `parse_edge` 1,655, `add_secs` 877 |
| `wz_capi_pico::bytes` in doors (client base) | attribution | up to 5,343 | zenoh-pico's payload bodies (`src/collections/bytes.c` 3,125, `bytes.h` 1,242, `arc_slice.h` 1,228) are counted in its language area; the same question R-1 answered for the write buffer |

D-API-1 makes the first two separate rows; the last three are ledger rules (section 7).

### 2.5 What the plan closes, by area

"Target" is today's positive excess less section 2.4's rows (D3 at its midpoint, 4,000; link
admission 1,000 sessions and 842 driver). "Priced" is the midpoints of section 4's steps B0 to B14,
with the measured 17,277 inside B0; its split by area follows where each step's bodies lie in the
explain run (for example `Core::join_group`: sessions 7,789, driver 9,085, language 776), so the
split is an estimate. "Left" is the structures' to price by line when their lanes read them.

| area | excess today | target closes | priced (est., midpoints) | left to price by line |
|---|---:|---:|---:|---:|
| sessions | 184,310 | about 179,300 | about 59,500 | about 119,800 |
| doors | 85,062 | about 79,700 | about 21,000 | about 58,700 |
| transport | 24,042 | 24,042 | about 9,000 | about 15,000 |
| driver | 64,648 | about 63,800 | about 17,000 | about 46,800 |
| codec | 30,780 | about 24,600 | about 17,000 | about 7,600 |
| keyexpr, language | -11,054 | none at area level (each step's language excess, 27,599, falls with its bodies) | about 7,200 | |
| **total** | **377,788** | **about 371,500** | **about 130,700** | **about 247,900** |

The language row's 7,200 lies outside the target column, so the left column sums to more than the
target less the priced. So the plan is priced to about a third of its target. The largest unpriced parts are A's end state
beyond the group's steps (the lane's structure estimate puts the multicast step at 15,000 to 21,000
against 108,926, about 53,000 to 59,000 beyond what MC4 to MC8 price), E beyond section 3.5's
estimate, the advanced protocol's own code, the peer's per-face tables (P3, P4), the threaded read,
and connectivity's sessions area; each is named with its lane in section 4.

## 3. The target architecture, read from the bodies

## 3.0 The ruling: the ultimate structure (owner, 2026-11-29)

The owner chose, cost aside, the structure that is longest right and textbook. Every row of section 3 is a
consequence of it, and the order of section 4 follows it: structure before trims.

| layer | the structure | what it replaces |
|---|---|---|
| L0 driver | one closed set of concrete link types; stream and datagram differ here alone | dyn link drivers, the group's own send path |
| L1 codec | one codec generated from the schema (SCE forge), read and write; a feature adds its fields | hand-written lent writers, per-feature encoders |
| L2 transport | one transport state per link (sequence numbers, batches, fragments); its machines compiled | the link and session table engines |
| L3 session | one session, every face a row (client link, peer, group member); entities and gets are rows, the kind is data; one receive walk, one sink, one transmit walk | the group's second session, a session per face, per-kind declare bodies |
| L3 extension | advanced as an extension on the session's rows: its cache and recovery are the session's get and subscriber rows | advanced's own host |
| L4 doors | a thin boundary: validate, translate to a session command; one body per door family, the type as data | doors that do the session's work |

Across the layers:
- Concurrency: shared state holds data (tables and rows) only; what changes per call is passed down as the
  call's context, so receive stays parallel across faces (the E6b ruling of section 5.2).
- Memory: no_std and no heap in the shipped form; table sizes fixed at compile time by region.
- Machines: every machine wz ships is compiled (one function per transition's exit chain and entry path,
  a match on state and event, no tables); the table engine stays only where a machine is read at run time
  (the simulator, the analyser, dynamic injection) and is not linked into a shipped image.

Judgement:
1. Acceptance criteria are fixed before the measure and never changed after it. ADR 0159 stays rejected;
   its follow-up meets the criteria by structure (section 6, option (b), widened to every shipped machine).
2. Per feature step and per area, wz's increment is held at or under zenoh-pico's by a ratchet that only
   moves down.
3. Structure first; trims only on bodies whose structure is final.
4. What structure cannot meet is a behaviour zenoh-pico lacks (section 2.4); each is a separate row under
   D-API-1 with its cost stated.

The order this sets (section 4 keeps its rows; this is their precedence): B2 the group as face rows,
B6 one table set, B7 advanced on the rows, the codec, compiled machines (the 0159 follow-up), the doors;
then the client base and the trims.


Each subsection names a duplicated engine, the bodies that show it (whole-body bytes summed over
the areas the line tables split them into, from the twin's explain run unless the client is said),
and the one structure that replaces it.

### 3.1 A. The group is a second session; the target is one session with face rows

The twin carries a second open, a second walk, a second set of sinks, a second wait and a second
place for a group:

| body | bytes | its twin in the link's path |
|---|---:|---|
| `Core::join_group` (sessions 7,789, driver 9,085) | 17,984 | `place_link_session` 3,193 |
| `GroupRun::step`'s `{closure#2}` (sessions 4,895, transport 5,215, codec 1,647) | 12,255 | `UnicastRx::dispatch_datagram` 1,838 and `walk_records_in_place` |
| `MemberRecords::record`, `GroupEvents::event` | 4,987, 4,531 | `DirectSink` (one sink type since MC5d) |
| `CoopEngine::poll_groups`, `step_group_row` | 4,552, 1,618 | `wait_on_faces`, `face_turn` |
| `GroupPlace::build` | 3,934 | the link's session placed where it lies |
| `multicast_dispatch` (owner), `multicast_rx`, `multicast_tx`, `multicast_reply_sink` | 9,737, 2,616, 2,144, 1,495 | the link's session, walk, send and drain |
| `SlotObserverOf::drain_declare_replies` over the group's sink | 2,375 | the face's drain |

zenoh-pico has one session over two kinds of transport; its multicast member is a peer whose common
part is a unicast peer's, and its session area grows 264 B for the feature. The structure is
`twin-sessions.md` section 5: one peer row, one walk, one departure, one send, one telling and drain,
one wait and read, the open in place. Its end state is 15,000 to 21,000 B against zenoh-pico's 11,244
for the step, from 108,926 (est., the lane's by part).

The same structure answers `peer`: a face the listener accepts is today a session lent from the
peer pools (`lend_session` 4,574 in the twin against 3,952 in the client; `row_pool` 9,947 against
107), where it is a row of the one session's face table holding what its peer writes
(`peer-rows.md`, `twin-driver.md` P3, P4).

### 3.2 B. Two receive walks and four sinks; the target is one walk and one sink

The group's walk (`GroupRun::step`, 12,255) reads a member's Frame and Fragment itself and hands
records to `MemberRecords` and `GroupEvents`; the link's walk hands them to `DirectSink`. MC5d
(committed) made one sink type for every face's records; MC5's rest hands a member's Frame and
Fragment to the links' walk at the member's peer row, the group's walk keeping only what a link has
no message for (the JOIN, admission, Close, lease).

The zenoh-c family has the same shape in another engine: each face is a `TokioSession` with an
observer of its own, and a frame's delivery is staged through `DeferredSampleSink` and
`DeferredFireQueue` (about 2,500 Ir of 11,020 a message, `capi-c-engine.md` section 1). The target
is the same: one application half, the frame's state in the dispatching face's context (section
5.2 gives main's order).

### 3.3 C. Two transmit walks; the target is one transmit walk

The twin held `TxRoute` twice, over the links' typed sink and over `dyn BoxedLinkDriver` for the
group: the explain run lists `write_n_msg` as two bodies (1,271 and 1,096 in transport) and
`emit_fragment_chain` 476 B beyond its first copy; the lane read the group's instance at 2,921 B,
with `GroupTx::send_within` 1,069 of its own. MC4a to MC4c
(committed) close the stack's link set over one added kind, so the group's driver is a link of the
typed set and the walk is compiled once (-2,900 to -4,000 est.). A put's decision was written four
times (each face's leg, the take of its own, the groups' two legs: 3,493 B); W5 and S1 (committed,
measured within -14,216) decide it once. What is left of C is the groups' legs
(`put_plain_groups_leg` 1,446, `publish_to_groups_on` 1,400), which go with A.

### 3.4 D. Advanced is a host of its own; the target is advanced on the session's rows

Bodies whose name is advanced's: 185, 71,712 B (`declare_subscriber_state` 8,342 against zenoh-pico's
`ze_declare_advanced_subscriber` 3,297; `ze_declare_advanced_publisher` 5,578 against 2,657;
`State::admit` 2,538; `put_sample` 2,207; `on_late_publisher` 2,768). `twin-doors.md` 7.2 reads the
one cause: each part keeps its own form of something the session has (a get table beside the
session's get row, counted contexts beside the entity rows, a second lock and counted ring beside the
session's region, `Arc<dyn Fn>` jobs beside the engine's deadlines, a listener book beside the
session's listener rows), reached through counts because the port treats the host as a party
outside the session. The structure is its R1 to R7: the advanced subscriber and publisher are rows
of the session, a callback's context the row's handle, a get the session's one get row, a job a
deadline with a row, the ring under the session's lock keyed by the row, a miss listener a row, the
declarations zenoh-pico's sequence over the rows. 7.7 read R2 false (a callback may undeclare, so a
context keeps its count); AS2a, AS2b and AS3 are written on what stands.

### 3.5 E. A registry per kind; the target is one table set

The cooperative engine writes each kind of entity's declare, undeclare and hand-off as its own body:

| family | twin | client |
|---|---|---|
| `SessionEngine::declare_*` and `undeclare_*` | 10 bodies, 13,917 B (`declare_write_filter` 2,720, `declare_liveliness_subscriber_on_wire` 2,672, `declare_subscriber_on_wire` 2,318, `undeclare_subscriber` 2,104) | 6 bodies, 5,486 B |
| `CoopEngine::hand_lent_*`, `hand_history` | 7 bodies, 15,069 B (`hand_lent_reply` 4,780, `hand_lent_push` 4,239, `hand_lent_query` 2,342) | (the client's push is in `pubsub::in_place`) |
| `Registry::new` (the tables made at open, per kind) | 5,028 | |
| the remote tables' `dispatch_iteration_event_with_local` | 4,876 in two bodies | 1,182 |

zenoh-pico's session area for the whole client is 27,508 (`session.c` 4,124, `interest.c` 4,077,
`primitives.c` 3,111): one resource table, one declare path. The structure is
`docs/c-abi-l3-tables.md` section 3 and section 6: the session's one table set, rows of
`SessionTables`, one declare and one undeclare over a row kind, the receive's records handed to the
rows by one body, the tables' plan one row set (`TableRows`); the tables' code one non-generic slot
core and, per row type, a column's move in and out. Estimate from the bodies: the declare family to
one body and per-kind columns (about 4,000 to 5,000), the hand-offs to one (about 5,000 to 6,000),
the per-kind plan to one row set: -18,000 to -25,000 in the twin, -3,000 to -6,000 in the client
(est.). The tokio engine's half (section 7 of the same document) is section 5.2's E6b.

### 3.6 F. Hand-written writers beside the generated codec; the target is one codec

The codec area carries generated codec (13,290 B by origin) and SCE's codec runtime (17,291 B) and,
beside them, hand-written lent writers for the same messages: `lent_response` 6,438,
`lent_control` 3,476 (`LentDeclaration::write_wire` 4,252 whole), `lent_request` 2,842,
`lent_push` 1,422: 14,178 B of the twin. twin-query's T1 and T2 (committed) lay a reply and a get
out once over one `Layout` (window, sink in turn, count), so the count is the layout run into nothing
rather than a second walk. The structure carries that to its end: (1) the declaration and push
writers on the same `Layout`; (2) the generator prints the lent writer of each message over
`Layout` (P8: the codec is SCE's), so no hand-written writer remains beside the generated reader.

### 3.7 G. Doors that do the session's work; the target is doors as data

The ownership families are not the excess: wz's `z_*_drop`, `take`, `null`, `check` and
`loan` doors are 88 bodies and 2,805 B in the twin against zenoh-pico's 289 bodies and 6,876 B (its `move`, `loan` and `loan_mut` among them). The
excess is in doors that hold session work, which P7 forbids:

| door | wz | zenoh-pico |
|---|---:|---:|
| `z_open` (with `open_request` 3,028) | 7,201 | 1,323 (`z_open`, `_z_open`) |
| `declare_subscriber_state`, `PicoSubscriberForms::form` | 8,342, 2,710 | 3,297 |
| `ze_declare_advanced_publisher` | 5,578 | 2,657 |
| `z_scout` with the window (`window_hellos` 2,845) | 6,049 | 3,510 (`z_scout`, `_z_scout_inner`) |
| `z_hello_clone` | 1,727 | 9 |
| `connectivity::link_of_row`, `Connectivity::declare` | 3,581, 2,490 | (zenoh-pico writes the peer's text once as the peer is made) |

The structure: a door validates its arguments once, maps the handle to a row, calls one body of the
session core and maps the result through its preset's one table of codes. What a door builds today
(forms, plans, a scout window, a link's text) is the session's row or the open's region plan.

### 3.8 H. A table engine per machine; the target is compiled machines

The twin builds six machines on SCE's Rust runtime (`SessionFsmUnicast`, `UnicastLink`,
`ReassemblySlot`, `MulticastPeer`, `SessionFsmMulticast`, `Scouting`), the client three. SCE runtime
bodies by name: 8,337 B in the twin, 4,942 in the client; transport by origin 7,676 and 4,608. The
copies beyond the first: `run_turn` 780, `process_event` 670, `new_in_place` 496, `initialize`
330, `queue` 207, `store` 171 (2,654 B in the twin; 1,100 in the client, `client-transport.md`
section 7). On the open, the interpretation is 9,626 Ir of W's 53,454 (`open-next.md` section 1).
zenoh-pico writes its transport's states as plain C. The structure is SCE ADR 0159: a document of the
compiled class is printed as its own transition body; twelve of wz-session-core's documents are of
the class (the measure branch's C0), `scouting` is not. Section 6 asks for it.

### 3.9 What is not the cause: monomorphisation

Bodies the explain run lists as one function compiled more than once add, beyond their first copy:
sessions 2,716, doors 2,084, transport 5,998, driver 2,014, codec 2,776, language 7,892 (23,480 B in
the twin; 2,791 in the client). The largest are `drop_glue` (2,813 in language), `RawVec::grow_one`
(1,184), `TxRoute::write_n_msg` (1,096, gone with MC4) and SCE's per-machine bodies (H). A step that
only folds copies reaches at most this; the plan's bytes are in A to H.

### 3.10 I, J, K: text, the threaded read, the open

- **I. Text.** One composer of address text, one reader, a row's text bytes and a length
  (`twin-edge.md` section 4; TE1 to TE4, TE4b, TE6, TE7 committed, round two measured -1,911).
- **J. The threaded read.** The read task's body (`run_body` 6,405) is the read made a second
  time beside a program's step (`zext_session_step` 2,288); W1 (committed) makes the faces' walk one
  body for both. The target is the read task running the one read body (`twin-driver.md` M1, M3).
- **K. The open.** The open as its region's plan, built where it lies, the handshake its own turn
  (`open-next.md` N1 to N6, H1); for the client transport, the link's life as the compiled machine's
  actions (`link_life` 2,133, `session_actions` 4,529, `drive` 4,081 in the client).

## 4. The order

Risk: 1 = one seam of one layer, read to the line, or code that exists and is measured; 2 = a row's
shape within one crate's ownership; 3 = a row's ownership across crates or engines, or an SCE pin.
Ranked by expected bytes (midpoint) per unit of risk, then by prerequisite. "Committed" names the
lane commits (not on main `93f372edb8`); "int-1128n" marks those the next integration holds.

| rank | step | structure | owner lane | needs | expected bytes (twin unless said) | holds the behaviour | state |
|---:|---|---|---|---|---|---|---|
| 1 | **B0** land what is measured and committed | C, I, J, D, F | main (integration) | none | measured -17,277 (driver lane -14,216, edge round two -1,911, doors AD1 and AD2 -1,150); MC4a to MC4c -2,900 to -4,000, T1 -2,800 to -3,800, T2 -500 to -1,100 (est.) | each lane's tests as its record lists | committed: twin-driver `e4c75fa416` to `fbd1ce38da`, twin-query `bc44d13736`, `a99b7a915f`, `3d00d9ffe1`, `f610b98ec3`, `21aa3c03eb`, client-transport to `30f7dc48fc` (int-1128n); twin-doors `1871d53648` to `a71661a4b8` (AS1 in int-1128n), twin-edge `8550e115aa` to `2dabbe7289`, twin-sessions `e815cca593` to `a65231062f`, open-next to `dd160c5a76` |
| 2 | **B1** compiled machines | H | `sce-0159-1128` with the SCE session | the owner's ruling (section 6), an SCE pin | client -4,693 measured (transport -4,860); twin transport -3,000 to -4,500 est. while `scouting` keeps the table engine, -6,000 to -7,500 once it does not; open 0.91 | `machine_class_tests::the_transport_machines_are_printed_as_their_own_transition_bodies`, `link_life`, `dial_in_flight`, `reassembly_dispatch`'s `duty_tests`, SCE's differential proof over every pair | committed on the measure branch: `33a1158d38`, `a1860122a0`, `68b56478f4`, `0854ba3a23`, `f98bd898f3` |
| 3 | **B2** one peer row and one walk for a group (MC5b, MC5c) | A, B | twin-sessions | B0 (MC4) | -8,000 to -14,000: sessions, transport, codec (lane est.) | `multicast_dispatch::tests`, `sn::tests` member gates, the group drive's leg, Layer M | designed (`twin-sessions.md` 6.2, 6.3) |
| 4 | **B6** one table set for the cooperative engine | E | new lane twin-tables | B0 | -18,000 to -25,000, mostly sessions; client -3,000 to -6,000 (est., section 3.5) | `session_tables` tests, zenoh-pico's own API tests on wz (16 of 18), the zenoh-c tests on wz-capi-c (24), `subprofile` receive Ir not higher | new; design in `docs/c-abi-l3-tables.md` sections 3 and 6 |
| 5 | **B7** advanced on the session's rows: AS5, AS6's rest, AS7 | D | twin-doors | B0 (AS2a, AS2b, AS3, AS4) | AS5 -1,200 to -2,000, AS7 about -5,000 to -7,700 (what `declare_subscriber_state` and the publisher's declare hold over zenoh-pico's), doors mostly | `wz-ext-pubsub`'s host and state tests, zenoh-pico's advanced examples against wz | designed (`twin-doors.md` 7.5, 7.7) |
| 6 | **B5** the open in place and the group's link at the link lane's form (MC8) | A | twin-sessions with the link lane (T-LINK) | B2, T-LINK | -8,000 to -14,000: driver, sessions (lane est.) | the join's tests, Layer M, regions | designed |
| 7 | **B12** doors as data: the hello a view (SC7), the scout window in the session core, the querier through the get, `link_of_row` from the face row | G | twin-edge (hello, scout, connectivity), twin-query (querier) | B2 for `link_of_row` | -5,000 to -7,500 est.: doors, sessions | `scouting_host` tests, connectivity's told tests, zenoh-pico's `z_scout` example | new as one step; SC7 named in `feat-conn-scout.md` |
| 8 | **B11** a peer's face a row (R3b-1z, W4, P3, P4) | A | twin-driver with peer-rows | B0 | R3b-1z -700 to -1,100, W4 -500 to -800 (lane est.); P3 and P4 -6,000 to -10,000 est. | `registry::tests`, `row_pool` tests, the peer preset's library leg | R3b-1z and W4 designed; P3, P4 in `peer-rows.md` |
| 9 | **B8** one kept-sample form for advanced's ring and held-back samples | D | twin-doors | B7, the owner's answer (section 7) | -6,000 to -12,700 est. (`twin-doors.md` 7.5's remainder) | `advanced_cache` and `State` tests | asked (7.6) |
| 10 | **B3** one wait and one read for a group (MC7) | A | twin-sessions | B2 | -4,000 to -7,000: sessions, driver (lane est.) | the group drive's tests | designed |
| 11 | **B9** the declaration and push writers on `Layout` | F | twin-query | B0 (T1, T2) | -1,500 to -2,500 codec est. | `lent_control` and `lent_push` tests against the codec's encoder, `lent_layout::tests::each_way` | new |
| 12 | **B10** the lent writers printed by SCE | F, H | new lane codec-forge with the SCE session | B9, an SCE pin | -6,000 to -10,000 codec est. (14,178 B of hand-written writers to one generated form) | the codec's differential tests, every writer against its reader | new (request to SCE) |
| 13 | **B4** one telling and one drain (MC6) | A | twin-sessions | the group row's send place (R5's rest) | -3,000 to -6,000 sessions (lane est.) | the group's declaration and reply tests | designed |
| 14 | **B13** the read task runs the one read body (M1, M3) | J | twin-driver | B0 (W1) | -3,000 to -5,000 sessions est. | the threaded form's tests, `subprofile` receive, the multi-thread preset leg | new |
| 15 | **B14** one row a face, again, on the face rows (TE5) | A, I | twin-edge | B2 | -1,000 to -2,000 est. (TE5's reading; reverted as measured larger on today's places) | `told::face_told_tests` | reverted (`742158cf5d`), to redo |
| 16 | **B16** the client's link life as the compiled machine's actions | K, H | new lane client-l2 | B1 | unpriced; the client transport's target 13,951 | `link_life`, `dial_in_flight`, the handshake's Ir | new |

The speed steps (B17 to B19) are section 5's.

## 5. Speed

### 5.1 The open

P 50,432 (open-next's reading) to 50,684 (the ADR 0159 measure's), W 53,454 (1.06) at `cd4e64b41a`; the opener thread runs 3.13 face turns an open,
P none. N5b measured W 52,139. Steps:

| step | what | expected | state |
|---|---|---|---|
| H1 | the handshake as the open's own turn (`CoopEngine::open_turn`) | -2,300 to -2,900 an open, W about 49,300 to 49,800 (0.98) (lane est.) | committed `dd160c5a76`, not measured |
| B1 | compiled machines | measured 46,083 against P 50,684 (0.91) | measure branch |
| N4, N6 | the dial's reading once; the region's lines at their offsets | -150 to -250; -1,000 to -1,500 | designed |

H1 takes the turns' stage (8,573) and B1 the interpretation's (9,626); they are different stages, so
together about 43,000 to 44,500 (0.85 to 0.88) is the estimate. Each is judged by `opprofile open`
(by thread), `subprofile`'s receive (no step moves it) and the size gate's preset cases.

### 5.2 The zenoh-c family's receive

W 11,020 against P 7,615 (1.45); readings 1.36 to 1.45. E1 to E5d and E6a are committed on
capi-c-engine (`5c9503e3f8` to `af06fa68ed`), expected about -2,500 Ir (E1 -450, E2 -110, E3 -110, E4
-300, E5 about -1,500), so W about 8,500 (1.12) before E6b, not measured.

E6b is taken in main's order, which keeps parallel receive across faces: the shared half holds only
the tables and rows; everything of one frame lives in the dispatching face's own context (a value
passed down the dispatch, not a field of a row); the deferred queue and its serializer stay per face
(so a queryable's replies stay before its `Final`); matching is the half's union over the faces
(`MatchAggregate` moved into the half); a lost link's liveliness flush is per face.

| step | what | the test that holds it (to write) |
|---|---|---|
| E6b-1 | a frame's state out of the row into the dispatch context (`SharedSampleSink::frame`, `DeferredSampleSink::batch`) | a two-face interleaving test: two faces' frames dispatched on two threads into one row deliver each frame whole |
| E6b-2 | the half's matching union | a matching verdict that a subscriber on face 2 keeps after face 1's peer retracts |
| E6b-3 | the liveliness flush per face | face 1's loss leaves face 2's tokens told |
| E6b-4 | share the half (`c-abi-l3-tables.md` section 7 steps 1 to 3) | the zenoh-c tests (24), receive Ir not higher (no new lock on the one-face path) |
| E7 | a face over a blocking link stepped by the cooperative pump | the drive loop's 1,798 Ir leaves; W under P (lane est. after E1 to E6: 7,940, 1.04) |

Expected: bytes and per-face C entity copies fall; receive Ir must not rise.

### 5.3 The MCU image

`qemu-demo` on thumbv7m reads 26,520 B against the 11-23 row's 24,876 (+1,644). Step 3 of
`mcu-executor-diet.md`: the image makes its runtime reserved for its one task
(`CoopRuntime::try_reserved_for_one`, one cell, one timer entry), so the growing table, its walks of
many cells and the vector growth leave: -1,200 to -1,900 (est.), thumbv7m near 24,600 to 25,300. Held
by `a_runtime_made_for_one_task_hosts_it_and_its_sleeps_in_one_timer_row` and Layer Q's echo. If
the row stays above 24,876, the next reading is Layer Q's listing of that commit. The no-heap form
of the image (the runtime in a `RuntimeCell`, the socket in its own storage) is the ship form the
owner ruled and another row of the no-allocator gate (section 7).

### 5.4 What no step may cost

get 0.94, put 0.79 to 0.83, declare 0.59 to 0.72, receive tcp 0.79: every step in section 4 is held
by `subprofile`'s receive and by the `opprofile` rows of the operations it touches, and is taken
back if a row rises, as TE5 and AD3 were.

## 6. A request to the owner: reopen SCE ADR 0159

SCE ADR 0159 (Proposed 2026-11-28) prints a document of the compiled class as its own transition
body beside its tables and was to be accepted or rejected on five criteria read on wz's transport
image. Main measured on the measure branch (C0 to C4 above):

| reading | measured | the criterion |
|---|---:|---|
| the client case, all areas | -4,693 B | |
| the transport row | -4,860 B | criterion 3: lower by at least 5,000 |
| the open, W against P | 46,083 against 50,684 Ir (0.91), from 1.04 to 1.06 | criterion 4: the handshake's callgrind lower |

It was rejected on criterion 3, short by 140 B (2.8 %). The case for reopening:

1. Criterion 3 stood for the table runtime leaving the image; it did leave (the transport row fell
   4,860 B and the whole client 4,693 B). The open's 0.91 is the largest single
   speed gain any step of this plan has: H1's estimate is 0.98.
2. The direction is the owner's own ruling: SCE generates the machines through a thin seam. The
   alternative that keeps the table form keeps 1,100 B of per-machine copies in the client and
   2,654 in the twin (section 3.8), which only the generator can remove.
3. The twin gains more than the client: it builds five machines of the class (`scouting`, the sixth,
   is not), so its copies and tables leave with two more policies than the client's.

The request, either of:

- **(a)** accept ADR 0159 on the measured whole image (client -4,693, open 0.91), with criterion 3
  read as met within 3 %; or
- **(b)** a follow-up ADR measured on the same image and on the twin: ADR 0159 plus the printed form's
  own remedy it names (one function per distinct exit chain and per distinct entry path), and the
  `scouting` document brought into the class, so the twin links no table engine (criterion 2 there).

The readings of criteria 1, 2, 4 (fragmented message) and 5 are the measure's and are to be attached
by main to the request; this document has only the three above.

## 7. What needs the owner

1. Section 6: reopen SCE ADR 0159, (a) or (b).
2. D-API-1's separate rows: D3's member scope (3,000 to 5,000 est.) and link admission (1,842
   measured) are wz-only behaviours priced outside the parity budget.
3. Two ledger rules: count zenoh-pico's base-held codecs (Request, Response, Reply, Err, ResponseFinal
   5,065 B; the accepting handshake) against wz's step that compiles them, or move wz's into its base;
   and place `wz_capi_pico::bytes` in language where zenoh-pico's payload bodies are (as R-1 placed
   the write buffer).
4. Advanced's kept-sample form (`twin-doors.md` 7.6): one form of a kept sample for the cache's ring,
   a subscriber's held-back samples and `z_sample_clone`.
5. Three new lanes: twin-tables (B6), codec-forge (B10, with the SCE session), client-l2 (B16).
6. The MCU image's row: whether `qemu-demo` is measured in the no-heap ship form (another build of
   the facade, without `alloc`) once step 3 lands.

## 8. What this document does not claim

No step here was built, tested or measured by this lane. The measured numbers are main's readings
named in section 1; the estimates are marked and their basis given. The lanes' expected figures are
quoted as the lanes wrote them; where main measured a lane step otherwise (MC5a's +1,521, AD3's
+633, TE5's growth), the measure stands and the step was repaired or reverted by its lane.
