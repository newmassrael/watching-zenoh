# The session open's engine half against zenoh-pico

Status: in progress, 2026-12-22.

Why wz's open costs more instructions than zenoh-pico's, stage by stage (sections 1 and 2), the steps
that take it out (sections 3 and 4: N1 to N3, N5, N7 and H1 landed; N4, N6 and H2 not taken, each with
its reason), the open's turns (sections 5 and 7) and the request to SCE for the link's machines
(section 6). It follows `query-heap.md` 6.7 and 6.8; `client-l2.md` and `doors-l4.md` own the
open's other halves. The figures are main's run of `scripts/pico-compare.sh opprofile open` on
`ba6ca3fc43` (`host-20261128T113536`, the wz arm the size gate's `pico-client-coop-nostd` with
`abi/peer` and `abi/multicast-transport`, a region-only build): an open is the 120-run less the
20-run over 100, every fat-LTO node of one name summed. The base `cd4e64b41a`
(`host-20261128T132214`) reads P 50,937 against W 54,654 (1.07): every stage below within 220 of
this run but the read task's turns, 10,074 (+1,501), which follow the wall clock.

## 1. The gap, by stage

P 50,432 against W 53,454 an open (1.06). W's open, exclusive, by what each function is:

| stage | an open | the largest bodies |
|---|---:|---|
| the tables lent at the open | 7,460 | `TableLender::lend_stride` 1,116, `Arena::cell_spans` 867, `Arena::lend_rows` 840, `lend_session` 769, `Registry::new` 752, `lend_seqs` 573, `RawRows::retain` 479, `TableLender::cell_spans` 357, `RowLender::next_raw` 186, `OwnSpans::carve_raw` 186, `lend_set` 165, `DirectFaces::lent_in` 147 |
| the link's life, interpreted by the SCE engine | 9,626 | `enter_states_from_rows` 1,347, `Turn::run` 1,173, `select_transition_from_rows` 1,053, `Turn::take_event` 997, `exit_active` 718, `EngineHost` 1,700 |
| the handshake's codec and the link's I/O | 9,373 | `UnicastRx::dispatch_datagram` 816, `StreamDriver::recv_with` 782, `read_declare` 519, the codec's readers and writers |
| the first declarations dispatched | 3,962 | `dispatch_event_but_samples` 500, the remote tables' `dispatch_iteration_event_with_local` 508 |
| the read task's turns within the open | 8,573 | `CoopEngine::link_wait` 1,332, `face_turn` 1,090, `open_links` 490, `next_due_ms` 465, `step_pump` 434, `drive_link` 427, `place_link_session` 388 |
| copies and fills | 3,829 | `memcpy` 3,226, `memset` 471, `memcmp` 107 |
| the configuration and the endpoint's text | 2,549 | `find_byte` 484, `from_utf8` 375 (251 of it the probe's `zp_config_insert`), `read_dial_host` 291 and its `Text::number` 110, `kept_text` 230 |
| the resolver and the dial | 1,653 | `getaddrinfo` 960 inclusive, `dial_step`, `begin_initiator` |
| the read task's thread | 2,048 | `pthread_create` 415, its stack and TLS, the cancellation points |
| the probe's close of each open | 1,418 | `close` 233, `end_links` 230, the tables' drops |
| the allocator | 903 | `malloc`, `free` and their bodies |
| the ABI's open | 1,109 | `assemble` 430, `z_open` 427 |
| the rest | 951 | the probe's and the thread's formatting |

zenoh-pico pays about 15,000 of its open in its allocator and about 4,000 formatting locators;
wz pays neither. Its lead is spent in the lends, the moves and the turns.

## 2. What the open does that the build already knows

**Every lend checked, and refused at length.** A region-only build opens every session in a region
laid out when it was compiled: its arena is reserved at the region's sum and every table is lent
the rows the region counted for it, so no lend of such an open is refused. Each lend still pays
the refusal's machinery. Per open, 36 tables are lent through `TableLender::lend_stride` (31 of
them by `lend_seqs`, the registry's and the dial face's set's lines) and 17 tables of buffers
through `TableLender::cell_spans`. `lend_stride` calls `Arena::lend_rows`, out of line, which
answers a `Result<(NonNull<u8>, u32), LendRefused>` through memory; `cell_spans` calls
`Arena::cell_spans`, which answers a `Result<CellSpans, LendRefused>` the same way. About 54 Ir
a table and 72 a table of buffers, for a bump of a cursor and one comparison with what is left.

**Each part built and then moved.** `memcpy` is W's largest body. By caller and call count, an
open: `assemble` 4 calls (416) and the move out of `lend_session`'s `Result` (257),
`engine_of` 1 (377), `Registry::new` 2 (262), `lend_session` 2 (250), its own `Result` (173)
and the copy of the region's plan into its frame (`lay_region_plan`'s `clone_from`, 87),
`place_link_session` 3 (208), `read_declare` 3 (195). The registry is built on the stack, lent
its rows there, and moved into `SessionLent`, into `Core`, and into the engine's place.

**The endpoint read three times.** The door's check and the engine's row each read the text with
`kept_text` (345 inclusive each, `find_byte` 460 of the two: two full scans of the text for
`#` and `?` a reading); the dial reads the row's text again with `read_dial_host` (401).
`2a18cdf0bb` holds why the door's check stays apart from the engine's reading (the door's codes
come before the open's own refusals); the scans and the dial's reading do not have that reason.

**The admission compares what no config can change.** `OpenRegions::admitted` compares the
config's `SessionLimits` with the set's (`memcmp` 107) where no config of the build states a
limit. Small; left for a later step.

## 3. Steps

| step | change | expected an open | bytes |
|---|---|---:|---|
| N1 | a lend is a bump: `Arena::take_rows` and `Arena::take_cells` lend the span with one comparison and answer `None` where they lend nothing, inlined where `TableLender` and `Arena` lend; why a lend was refused is worked out out of line, only when it was (`Arena::refusal`, `Arena::cells_refusal`), with the refusals of today's order and values | -1,000 to -1,400 (`lend_rows` gone from 36 lends, the two `Result`s through memory gone from 17 tables of buffers) | about neutral: the checks move, the refusal's making leaves the two hot bodies |
| N2 | the region's plan read where it lies: `lend_session` reads the admitted region's plan by reference, and copies no plan into its frame where the open is by a region | -100 to -150 (the 87 of the copy and the plan's making) | -20 to -60 |
| N3 | an endpoint's text scanned once for its cuts: `PicoEndpoint::read` finds the first `#` and the first `?` before it in one scan | -150 to -200 (one scan of the text less in each of the two readings) | about neutral |
| N4 | O3, the dial's reading made once: the engine reads each dial row's text into the dial's typed target as it writes the row, and the dial takes it | -150 to -250, and one reading less at each redial | a few bytes of each dial row |
| N5 | O6, each part built where it lies: the engine's place lent first, the registry and the core's parts written there, none built on the stack and moved | -1,500 to -1,900 | negative (no stack copies), the frames smaller |
| N6 | O1c whole: the region's lines placed at their offsets over the arena (`place_seqs`), as a client's region places them | -1,000 to -1,500 after N1 | about +250 B of offsets a shape, so only once the checked walk leaves the image |
| N7 | the session's last time given in its own state: a build without the advanced plane, its one other holder, keeps it in the handle's place the open lends, and takes no heap block for it at the open | -120 to -200 (one `malloc` at the open and one `free` at the probe's close, their wrappers and the count's atomics) | -80 to -200 on the preset cases (the block's making and refusal, its counted drop), the twin level (it has `advanced`) |

The read task's turns within the open (8,573) shrink with `query-heap.md` 6.3's T2 and T3, and the
SCE engine's 9,626 with O4 (`sce-seam.md`). From the base's 54,654, N1 to N3 take W to about
53,000 (1.04), N5 to about 51,300 (1.01), N6 with T2 and T3 (the turns' 10,074) to about 48,300
(0.95). Every step is judged by `opprofile open`
against `cd4e64b41a`, by `subprofile`'s receive (no step of a receive moves) and by the size
gate's preset cases.

## 4. Where the steps stand

| step | state |
|---|---|
| N1 | landed: a lend is a bump through the lender's one body (`Arena::take_rows`, `TableLender::lend_stride`), the refusal made out of line (`Arena::refusal`, `Arena::cells_refusal`) |
| N2 | landed: `lend_session` reads an admitted region's plan where the region keeps it (`ShapeRegion::plan`) |
| N3 | landed: an endpoint's text is cut into its locator and config in one scan (`locator_grammar`) |
| N4 | not taken (below) |
| N5 | landed in three parts: the lend written whole in the open's frame; the lock made in two phases and the engine's state written where it stays (`init_lock_at`, `SharedClaim`); the registry written at the lend's place and the lend read where it lies. What stays: the registry is copied once more, from the lend into `Core` |
| N6 | not taken in its form (below) |
| N7 | landed: `SessionTime` holds `LastTimestamp` itself where the build has no advanced plane |
| H1 | landed: `CoopEngine::open_turn` (section 7) |
| H2 | not taken (section 7) |

**N4 read against the code: the open's premise does not hold.** The open dials once, so writing the
dial's typed target with the row moves the open's one reading of the text and removes none: the
-150 to -250 section 3 counted for N4 were N3's scans, now taken. What N4 still gives is a reading
less at each redial (a dial after a lost link, a turn out of Backoff), which no measured open
makes, and it costs: `DialTarget::Named` borrows its host from the text, so a row would keep an
owned form (offsets into its text); the reader is the stack's (`LinkPlan::new` picks
`read_dial_host` or `read_dial_address` by `SessionLinks::resolves`), which the body that writes
the rows (`open_source::write_text`, generic over nothing) does not know; and a text the reader
refuses must keep its refusal in the row until the dial, since the open binds its ports before it
dials (`open_links`) and a listen's refusal comes first. Not taken: it grows the preset cases for no
open. It goes with a measure of redials if one is made.

**N6 read against the code: its premise holds, its size does not.** The zenoh-pico preset opens
by regions and links no walk: `config-policy` is the one feature of `wz-capi-pico` that names
`wz-capi-coop?/runtime-plan` (off in the preset), and `wz-capi-coop`'s `listen` and `group` no
longer name it. The trade, by section 3's figure: the lines' offsets a shape, about +250 B, over
the preset's four shapes (the dial role, a `tcp/` listener with and without a dial, a group;
`udp-listen` is off in the preset), about +1 KB of data, against what N1 left of the 31 lends by
`lend_seqs`: a bump, a comparison and a call each, about 20 to 28 Ir, so -650 to -870 an open.
Under the size target (the preset cases shrink) N6 in that form is not taken. It pays only where
the offsets are not stored a shape; the first read is whether the four shapes' registry lines
differ by more than the counts of the faces' sets (`Registry::new`, `lend_set`), so that one
table of strides with the shape's counts multiplied in at the open places them.

## 5. The read task's turns within the open

10,074 an open in the base's run, 8,573 in the run section 1 reads (+1,501 with W late 99 of 120:
the opens ran back to back, and how much one wait of the read task gathers follows the clock).
`open_links` (490) is the opening thread's own wait for the handshake; the read task starts once
`open_links` returns, and each of its turns is a whole read (`read_faces::<true>`: the read slot
tried, `wait_on_faces`, `face_turn`'s look and its pump's step, the session's bookkeeping): one with
nothing come yet, one or more for the declarations the router sends after the open, and one at the
close that stops it. zenoh-pico's read task in the same window blocks in its link's receive and
decodes what came; it gathers no wait set and runs no look.

Two ways the stage comes down, in this order:

1. **The read first** (main's, before any change): the stage split by thread (`callgrind`'s
   `--separate-threads=yes` on the open's pair) and the read task's
   turns counted an open, so the turns are named and not inferred from the clock. A turn whose wait
   found nothing and whose look found nothing due is the turn pico's task does not make.
2. **T2 and T3** (`query-heap.md` 6.3), which make every such turn cheaper: T2, the pass's owed
   question (the ledger's due and counts, the jobs' next due, the ports to ask, a retraction owed)
   held as atomics by their writers under `&mut Core` and read with no lock; T3, the pump's due kept
   between its services and read again only where its step armed or moved a timer, where
   `TransportTimers::next_due_ms` (465 an open) polls the handshake's tracker and reads
   `ReadUnder::of`'s three words at every turn, `wz-session-core`'s `transport_timers.rs`.
   Expected: 150 to 250 and about 150 a turn; over the open's turns, -800 to -1,500.

Neither is taken by this lane this round: both are the turn-structure lane's steps (T2 and T3 not
begun there), and T3 changes `wz-session-core`'s drive, which every engine steps.

The read of step 1 is `PICO_CMP_SEPARATE_THREADS=1 scripts/pico-compare.sh opprofile open`
(`4a96700d03`): the open's line by thread slot, and the read task's turns an open as the calls of
its turn function in its own thread. T2 and T3 are designed against that reading.

**The per-thread reading, and what it changes.** Main's run of `PICO_CMP_SEPARATE_THREADS=1
scripts/pico-compare.sh opprofile open` at `4a96700d03` over the base with N1's bytes: P's
opening thread 48,770 an open, its read task's thread 1,189 and no turn of it within the open; W's
opening thread 50,854 an open with 3.13 calls of `face_turn` an open, its read task's thread 2,066
with 0.32. The turns this section counted are the opening thread's own: `open_links` waits for the
handshake by turning the faces itself (`face_turn`, the pump's step, the look), and the read task
starts too late to make more than one in three opens. W's opening thread, by its largest bodies:
`memcpy` 3,104, `Turn::run` 1,042, `TableLender::lend_stride` 1,008, `cell_spans` 578,
`enter_states_from_rows` 565, `strtoul` 485, `RawRows::retain` 475, `Turn::take_event` 474,
`memset` 454. So T2 and T3 are designed against the opener's turns in `open_links`, about three an
open: by the per-turn figures above, -900 to -1,250 an open; the read task's 0.32 a turn gives them
little. That is the lane's next step.

## 6. The request to SCE (O4): the link's machines turned without rows

For an SCE session; it restates `sce-seam.md` section 10 against this run, and names the machines,
the transitions and the Ir.

**Which machines.** Two documents of wz run on every open, each `sce:kind="statechart"`, neither with
a `<parallel>` or a `<history>`:

- `sources/session/session_fsm_unicast.scxml` (`wz_session_core::drive::SessionEngine`), the
  transport's handshake: `Init` to `LinkOpening` (`outbound.start`), to `Opening`, entered at
  `SentInitSyn` (`link.opened`, `send_init_syn` on entry), to `GotInitAck` (`init_ack.received`,
  `send_open_syn` on entry), to `Established` (`open_ack.received`); at the probe's close,
  `Established` to `Closing` (`session.close`) and `Closing` to `Closed` (`link.lost` or
  `closing.timeout`).
- `sources/session/unicast_link.scxml` (`wz_session_core::link_life::UnicastLink`), the link's life:
  `Idle` to `Dialing` (`link.open`), a dial made (`dial.made`) and `Dialing` to `Handshaking`
  (`handshake.begun`), `Handshaking` to `Up` (`handshake.done`), and at the close `Up` to
  `Closed` (`link.close`).

About a dozen transitions an open, each a turn of SCE's Rust runtime that reads the document's rows:
`select_transition_from_rows`, `exit_states_from_rows`, `enter_states_from_rows` and `exit_active`
(`backends/rust/runtime/src/helpers/microstep.rs`), `entry_path` (`helpers/tables.rs`), the event
queued and taken again (`Turn::take_event`, `engine.rs`, and the host's queue and store).

**What SCE must change.** For a document of this class (SCE ADR 0148, "a machine whose document
leaves Appendix D's main loop one step per event takes a reactive turn"), the generator prints the
turn as code: a `match` over the active leaf and the event whose arm runs the source chain's exit
actions, the transition's content and the target chain's entry actions, all fixed when generated
(no parallel or history makes them depend on the configuration), and stores the target leaf; an
event an action raises in the turn is taken in the same call, not queued through the host. No row,
exit set or entry path is read at a turn. Chosen per document where it is the smaller form, with
an exhaustive differential test against the table form (every state and event of both documents,
the actions' order and the stored leaf compared).

**Expected.** Of the stage's 9,626 an open, the bodies that walk rows and queue events
(`enter_states_from_rows` 1,347, `Turn::run` 1,173, `select_transition_from_rows` 1,053,
`Turn::take_event` 997, `exit_active` 718, `EngineHost` 1,700: 6,988, with `exit_states_from_rows`
and `entry_path` about 880 more) leave; the arms' own work, the host's duties and a `match` a
turn stay: about 1,800 to 2,800 an open, so -6,800 to -7,800, W from the landed steps' 52,450 to
53,150 to about 44,700 to 46,350 (P 50,937). Measured by `scripts/pico-compare.sh opprofile open`
(those rows gone from the open), the size gate's sessions area not above its reading before, and
the `link_life` and `dial_in_flight` tests unchanged. Nothing in wz changes until SCE lands the
form and a pin move brings it (`sce-seam.md` section 5).

## 7. The opener's turns: the handshake as the open's own turn

Section 5's per-thread read puts the open's turns on the opener's thread: 3.13 calls of
`face_turn` an open, where P's opener makes none. Read against the code (`engine/direct.rs`),
each is the read's whole turn of a face, which `open_links` makes until `link_is_up`:

| turn | the wait (`wait_on_faces`: `link_wait`, `Core::idle_wait`) | the look (`life_turn`) | the step (`pump_turn`) |
|---|---|---|---|
| 1 | none: the pump the first drive placed is due at once (`pump_due_us` 0, noted by `place_link_session`), a look of no time | nothing moved: the clock, `next_input`, `Ledger::owes`, the jobs' due, the quiet judgement, `LinkTurn` filled | the pump's first service, and the InitAck where it has come: the OpenSyn sent |
| 2 | for the OpenAck | nothing moved, as above | the OpenAck read: the link's session established |
| 3 | for whatever the peer sends next | `Established` read, `HandshakeDone`, the face brought up, the bookkeeping the moved face table owes, the replay's first turn | what followed the handshake (the router's first declarations) read and dispatched |

The first turn waits for nothing in any build: the InitSyn left as the pump was made (the role's
activation in `LinkSession::init_in`, where the build defers none to the first step), and at
callgrind's pace the InitAck has come by the first step, so the turns are three; 0.13 an open it
has not, and a turn for the InitAck comes between. Each pass of the loop takes the session's
lock once more for `link_is_up`.

Three faults of structure, each the read's turn run where the open owes none of it:

1. **The look comes before the step.** The OpenAck is read by turn 2's step, after its look, so
   the link is brought up by the next look, after a wait for whatever the peer sends next
   (`step_pump`: "a link the step establishes is brought up by the next look"). Against a peer
   that sends nothing after its OpenAck the open waits the session's idle bound (`idle_wait_ms`)
   before it returns. The textbook order is the step, then the look its event owes.
2. **The look asks what nothing owes.** The open is the session's one reader and holder until it
   returns: no handle of the session is out (the read task is started on the engine the open
   returns, `SessionDrive::start_read_task`), so no get, job, declaration, publish or close can
   be owed; a port's connection and a group's input wait for the first read, as no turn of the
   open serves them today either. The ledger's question, the gets' sweep, the jobs' due, the
   quiet judgement and the `LinkTurn` they fill are a read's.
3. **The wait gathers what the open does not serve.** `Core::idle_wait` gathers every face,
   port and group and the session's wake under the session's lock into the session's buffer,
   which the look hands back under the lock again.

**H1, the open's own turn** (`CoopEngine::open_turn`). A step of the dial role's pump
(`pump_turn`), then a look at the life only where the step moved the link (its session
established, its pump ended) or the life's own time came (`DirectSlot::life_due_us`), each read
off the slot and the face's end with nothing of the session held. The look is `next_input` and
`drive_link` under one take of the lock, as a read's look carries the life; a look that brought
the link up tells the replay's first turn (`turn_replay` through `live_on_link`) and the open
returns. The turn steps first: a pump just placed is due at once (`pump_due_us` 0), so its first
service is made before any wait, as a build whose activation waits for that service
(`session-slot`) needs. The wait after a turn that left the link down is still the read's
(`wait_on_faces`), handed back with the clock read under one take (`open_wait`). The open makes
no `face_turn` and no `link_is_up`; `LinkTurn::ended` becomes whether the look ended the
session, the why being the open's alone (`drive_link`'s `Err`, which only the open reads).
What leaves the open: turn 3's wait and its look, the general part of every look, the takes of
the lock for `link_is_up`. What followed the handshake is read by the first read, as zenoh-pico's
read task reads it, and the bookkeeping the bring-up owes is run by that read's look
(`Ledger::owes` finds the face table moved), as the tests that count the bookkeeping already
allow ("whatever the open left owed is served by the reads right after it").

After H1 the open waits once, for the OpenAck, where the InitAck came by the first step, and
twice where it did not.

**H2, the open's own wait.** The link's input, or its room where it owes a write, until the
slot's due (`DirectSlot::due_us`: the life's wake and the pump's due), with no take of the
session's lock and no buffer of the session's: the link's facts are its site's (`SiteFacts`:
input held, write owed), its wait is the one its record holds, read once at its making
(`place_link_session`), and the wait is one entry on the stack handed to the stack's waits
(`LinkWaits::wait`), as the quiet read waits on its kept set. To settle before it is written: the
clock and the epoch a step reads lie in the session's state (`Core::clock`,
`Core::session_time`), and a clock the program moves ends a wait by the session's wake
(`wake_beside`), so the wait needs the clock's reading outside the lock, or one take for the
clock alone. **Not taken**: after H1 the open waits once (twice 0.13 an open), so H2 would take
about 450 an open (the gathering and the hand-back's take) for a wait body of its own beside the
read's, which every read keeps: bytes up on every preset case, which the size target refuses. It
pays where the open waits more (a dial answered later, a peer slow to answer), which the preset's
measured open does not.

**T2 and T3 for the open.** Neither serves the open after H1. The open asks no owed question
(T2). Every step of a handshake moves its state, whose deadline the tracker arms anew
(`TransportTimers::next_due_ms`), so the pump's due is read after each such step whatever T3
keeps; T3 serves an established link's steps, which a read makes.
