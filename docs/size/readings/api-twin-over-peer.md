# The API twin over the peer: what its planes add, and the excess each adds

Status: a reading, 2026-12-10. Nothing was built or measured for this note. It reads the API twin
(`pico-api-coop-nostd`) the way `docs/size/readings/session-job-closure.md` read the cooperative peer
(`pico-peer-coop`), and splits what the twin carries beyond the peer into what zenoh-pico also
pays for the same planes (the planes' cost) and what wz pays on top (the structural excess). Three
readings, each named where it is used:

- **R1**: the hosted C1cs job's size ledger tables of main `74b76f7324` (2026-12-09), both cases
  from one commit and one build: the twin 603,359 B against zenoh-pico 304,140 B, the peer 263,092 B
  against 181,719 B.
- **R2**: `size_ledger_gate.py --explain --bodies .` of the twin at `6926c04ffb` (126 commits on
  `74b76f7324`) and of the peer at `99eaca8f46` (main's line, 646 commits later): the twin
  597,604 B against 302,040 B, the peer 261,193 B against 180,663 B. R2 compares two commits; its
  totals agree with R1's within 1% on both sides, and R1, of one commit, is the reading every job
  figure below is checked against.
- **R3**: `--explain --lines .` of the twin at main `a65c97f3d8` (580,290 B against 302,040 B),
  read beside the peer's `--lines` reading of the same main (261,193 B); used for AX-1a and AX-4.

The coordinator's latest reading of the twin is 579,922 B against 302,040 B (1.92x). The split below
is of the readings named, and is not moved by that later total.

## 1. The gap in two parts

| | wz | zenoh-pico | wz over zenoh-pico |
|---|---:|---:|---:|
| the peer (R1) | 263,092 | 181,719 | +81,373 |
| the twin (R1) | 603,359 | 304,140 | +299,219 |
| what the twin adds over the peer | +340,267 | +122,421 | **+217,846** |

Of the twin's excess over zenoh-pico, 73% (217,846 B) is in what its planes add over the peer;
27% (81,373 B) is the peer's own excess, which `docs/size/readings/session-job-closure.md` and its steps (B1, S1 to
S3) read. This note is about the 217,846 B.

## 2. By job (R1)

The planes' cost is zenoh-pico's increment from its peer build to its API build; the structural
excess is wz's increment less that.

| job | twin wz | twin pico | peer wz | peer pico | wz added | pico added | excess added |
|---|---:|---:|---:|---:|---:|---:|---:|
| session | 212,485 | 55,165 | 76,756 | 27,917 | +135,729 | +27,248 | **+108,481** |
| multicast | 41,958 | 10,764 | 1,363 | 85 | +40,595 | +10,679 | +29,916 |
| codec | 57,854 | 36,613 | 32,493 | 35,532 | +25,361 | +1,081 | +24,280 |
| advanced | 48,059 | 29,762 | 56 | 2,368 | +48,003 | +27,394 | +20,609 |
| system | 19,322 | 4,222 | 6,749 | 2,952 | +12,573 | +1,270 | +11,303 |
| text | 22,054 | 10,433 | 15,241 | 9,735 | +6,813 | +698 | +6,115 |
| doors | 56,274 | 40,300 | 28,950 | 18,766 | +27,324 | +21,534 | +5,790 |
| unicast | 23,762 | 18,001 | 16,095 | 14,149 | +7,667 | +3,852 | +3,815 |
| links | 25,027 | 6,641 | 21,907 | 6,519 | +3,120 | +122 | +2,998 |
| other, heap, machines | 8,211 | 1,420 | 3,764 | 1,420 | +4,447 | 0 | +4,447 |
| tasks | 25,576 | 10,437 | 19,284 | 5,890 | +6,292 | +4,547 | +1,745 |
| collections | 35,450 | 51,778 | 21,811 | 39,172 | +13,639 | +12,606 | +1,033 |
| keyexpr | 10,060 | 14,877 | 9,294 | 13,929 | +766 | +948 | -182 |
| scouting | 9,296 | 3,093 | 9,329 | 3,093 | -33 | 0 | -33 |
| connectivity | 7,971 | 10,634 | 0 | 192 | +7,971 | +10,442 | -2,471 |

The session job is half of the excess the planes add. The codec row is read at the twin's level
and not by its increment: zenoh-pico's peer build already links its whole codec, so its increment
is near zero by construction, and the twin's codec excess is 21,241 B (57,854 against 36,613), of
which R2 places 15,570 B of wz's increment in the query messages' forms (section 4.2).

## 3. By plane (R2)

Each byte of each body is given to a plane by its owner module, then by its body's name and its
self type, in this order: advanced, admin space, connectivity, liveliness, query (get, queryable,
querier, reply), multicast, the threaded write (plans, held legs, the room's waits, the host
locks), and the rest (`common`). zenoh-pico's bytes are placed by their file, then their
function's name, with the same planes. The rules are names, not lines: a plane's arm inlined into
a shared body counts as `common` (section 4.1), and the split of a plane is good to a few KB. The
`ze_` serializer doors match the advanced rule on zenoh-pico's side in both builds (5,608 B in the
peer), so they cancel in the increment.

| plane | twin wz | peer wz | wz added | twin pico | peer pico | pico added (the plane's cost) | excess added |
|---|---:|---:|---:|---:|---:|---:|---:|
| common | 329,895 | 243,075 | +86,820 | 162,531 | 153,582 | +8,949 | **+77,871** |
| query | 72,497 | 1,587 | +70,910 | 26,405 | 6,615 | +19,790 | **+51,120** |
| multicast | 68,435 | 8,328 | +60,107 | 15,435 | 2,260 | +13,175 | **+46,932** |
| advanced | 60,370 | 1,466 | +58,904 | 35,558 | 5,608 | +29,950 | +28,954 |
| threaded write | 29,256 | 6,278 | +22,978 | 17,735 | 10,682 | +7,053 | +15,925 |
| connectivity | 23,440 | 439 | +23,001 | 12,740 | 0 | +12,740 | +10,261 |
| liveliness | 6,051 | 20 | +6,031 | 11,686 | 1,916 | +9,770 | -3,739 |
| admin space | 7,660 | 0 | +7,660 | 19,950 | 0 | +19,950 | -12,290 |
| total | 597,604 | 261,193 | +336,411 | 302,040 | 180,663 | +121,377 | +215,034 |

### 3.1 The bodies only the twin has

By body (self type and name, generics left out), what the twin links that the peer does not:

| | wz | zenoh-pico |
|---|---:|---:|
| bodies only the twin links | 303,202 B in 809 | 110,774 B in 649 |
| bodies both link: their growth | +45,113 (249,289 to 294,402) | +13,711 (177,555 to 191,266) |
| bodies only the peer links | 11,904 B in 53 | 3,108 B in 10 |

The twin's own bodies, by plane: query 68,140, advanced 58,842, multicast 58,657, connectivity
21,600, threaded write 20,719, admin space 7,648, liveliness 5,643, and 61,953 B of `common`
bodies (section 4.1). zenoh-pico's: advanced 29,950, admin space 19,950, query 19,371,
connectivity 12,740, liveliness 9,449, multicast 7,479, threaded 4,701, common 7,134.

The twin links no router (`reassembly-router` is off in it) and no storage plane: neither is a
cost of it. Its admin space (7,660 B against 19,950) and its liveliness (6,051 against 11,686) are
already under zenoh-pico's. The bodies only the twin links are 303 KB, of which the query plane is
the largest at 68 KB, against zenoh-pico's 19 KB for the same doors.

## 4. The three largest excesses, as steps

In order of size: the shared turn bodies (`common`, +77.9 KB), the query plane (+51.1 KB) and
the multicast plane (+46.9 KB). The multicast plane is read and owned (section 4.3); the first two
have no reading of their own yet. The threaded write (+15.9 KB, with the put's share of `common`)
is named after them as AX-4, as it is one of the turn's arms with a clear zenoh-pico counterpart.

### 4.1 AX-1: the session's turn bodies carry every plane's arm (common, +77.9 KB)

In the session job (R2), `common` adds 53,450 B: the shared bodies grow by 30,153 B, bodies
only the twin has add 33,732 B, and bodies only the peer has take 10,435 B back. The shared
bodies that grow most (the session job's bytes of each, twin against peer):

| body | twin | peer | added |
|---|---:|---:|---:|
| `Session::open_links` | 5,990 | 2,487 | +3,503 |
| `Session::pump` | 4,152 | 859 | +3,293 |
| `Session::declare_row` | 7,464 | 4,733 | +2,731 |
| `Session::session_turn` | 4,762 | 2,356 | +2,406 |
| `Session::close` | 2,546 | 517 | +2,029 |
| `Session::declare_entity` | 2,403 | 1,024 | +1,379 |
| `SessionState::look` | 3,255 | 1,908 | +1,347 |
| `Session::look` | 3,105 | 2,160 | +945 |

Each of these is one body with every plane's arm in it: the group's join, step and leave, the
threaded form's plan, the connectivity plane's telling, the get's expiry. zenoh-pico's session has
one dispatch, and a plane's work is a function its one case calls
(`vendor/zenoh-pico/src/session/rx.c` @ `z_result_t _z_handle_network_message(`); the
multicast transport hands its messages to that same dispatch
(`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `_Z_RETURN_IF_ERR(_z_handle_network_message(`).
Enabling a plane in zenoh-pico adds that plane's functions; enabling one in wz also grows each turn
body it has an arm in. The new `common` bodies are of the same kind: `Session::put_on_faces`
(7,097 B whole, section 4.4) and `DirectSink`'s `record`, `declare`, `request` and
`response` arms, out of line in the twin because the group and the link both call them.

- **AX-1a, read.** R3: `--explain --lines .` of the twin at main `a65c97f3d8` (580,290 B of
  function bytes), against the peer's `--lines` reading of the same main (261,193 B). Each line of
  the eight bodies is given to the function it lies in, at `a65c97f3d8`'s source, and each
  function's growth (twin less peer) to the plane it serves. The eight bodies grow by 24,420 B
  whole; their lines place 24,161 B of it:

  | plane | B | the functions whose lines grew most |
  |---|---:|---|
  | lines of no source line, collections, glue | 4,049 | the bodies' own frames, `heapless`'s and `bounded`'s inlined walks |
  | declaring and letting go of more kinds (A1) | 3,109 | `declare_row` +598, `try_make` +476, `into_anchor` +382, `let_go_of_rows` +644 |
  | multicast | 2,778 | `join_group_face` 288, `open_groups` 228, `first_group_steps` 213, `plan_group` 274, `leave_group_rows` 218, `let_go_when_joined` 237 |
  | lines under 40 B each, of many functions | 2,594 | |
  | connectivity (the face's facts told) | 2,349 | `names_into` 328, `bring_up_with` +307, `lose_face_link` +245, `of_actions` 233, `EndNames::keep` and `keep_end` 383, `Untold::went` 182 |
  | periodic jobs | 1,673 | `take_next_due` 792, `run_due_tickers` 251, `take_all` 224 |
  | the turn's own passes | 1,573 | `turn_rows` +520, `pump_wait` +361 |
  | the send lock's keep | 1,427 | `pass_on_kept` 505, `kept_turn` 465, `KeptWaits::steady` 254 |
  | the scouting look | 1,288 | `Lookup`'s steps, `link_life`'s look |
  | the host lock | 1,194 | `RawLock::unlock`, `Seated::drop`, `notify_all` |
  | liveliness | 827 | `tell_history` 245, `liveliness_subscriber_declared` 138 |
  | listen and dial | 680 | `listen_retrying` +409 |
  | get | 620 | `settle_get_due` 113 |

  What the lines say: no plane's arm is copied into several of the eight bodies. Each arm is one
  plane's own work, inlined where the turn calls it (the group's join in the open, its leave in the
  close, the jobs' due in the turn), and each would cost the same out of line, as the lesson of
  B1 measured (`docs/size/steps/b1-read-turn.md` 7: a body of one caller put out of line adds its call). The
  `common` excess of section 3 (+77,871 B) is therefore an upper bound: the lines move about
  20 KB of these eight bodies' 24 KB into the planes they serve, where each plane is judged
  against zenoh-pico's bytes for it (multicast in AX-3, the declare kinds in A1, the jobs in E2x,
  connectivity against zenoh-pico's 12,740 B).
- **AX-1b, the structure, re-estimated.** E2x's one read turn (`docs/design/api-one-body-per-job.md` 3.7),
  each plane a row of due work with its own body, removes no arm's bytes, since no arm is copied;
  what it can take is the glue that grows with the bodies' size (4,049 B) and the share of the
  small lines that are the bodies' own (part of 2,594 B). Estimate -1,500 to -3,000 B, down from
  the bound of 30 KB the R2 reading left open. It is E2x's, not a step of this note.

### 4.2 AX-2: the query plane (+51.1 KB)

The twin's query plane (R2, 72,497 B, of which the peer has 1,587) by what the bytes do:

| part | wz | largest bodies |
|---|---:|---|
| a reply's way to the wire, what the reader owes, and the asker's hold | 17,320 | `Session::send_answers_owed` 3,820, `OwedAnswers::next_place` 1,204, `send_owed` 1,163, `Replying::stage_reply` 1,132, `registry::admit_to` 1,069, `HeldReply::fill` 970, `GroupNotes::write_answer` 988, `send_owed_before` 833, `StageReplies::offer` 871 |
| the get, from its call to its end | 15,974 | `Session::get_on` 7,826, `hand_ended_gets` 2,243, `retire_gets_by` 1,965, `call_pinned` 1,728, `make_get_call` 753 |
| the query messages' forms | 15,714 | `RequestWriter::write_layout` 4,434, `network_message::read_response` 2,354, `network_message::read_request` 1,414, `ResponseWriter` 2,394, `QueryExtEntryView` 1,792, `reply::in_place` 1,108 |
| the doors | 14,139 | `get::get_family` 3,365, `z_owned_query_t::keep_copy` 1,394, `query::send_reply` 1,199, `QueryMarshal::reply` 1,110 |
| the rest | 9,350 | `DirectSink::request` and `response` 2,427, `selector_params` 564 |

zenoh-pico's whole query plane in the twin is 26,405 B: `_z_trigger_queryables` 2,508,
`_z_query` 1,186, `_z_query_encode` 777, `_z_trigger_query_reply_partial_inner` 741,
`_z_send_reply` 566. Three structures make the difference:

- **What the reader owes, in four holders.** The row above mixes three things, and only one of
  them is a holder of an answer not sent yet. `HeldReply` (with `registry::admit_to`) is the
  asking side's consolidation hold, which zenoh-pico keeps too
  (`vendor/zenoh-pico/src/session/query.c` @ `pen_qry->_pending_replies = _z_pending_reply_slist_push(`):
  a plane's cost. `StageReplies` is the group's one reply encoder; a group's read is not stopped
  and a reply its socket refuses is dropped and counted (`docs/design/reader-stops-for-room.md` 4), so it
  holds nothing. A group member's owed answer (`GroupNotes::answer_owed`, `write_answer`) is a
  mark the replay writes again from the tables: A6's, not a store of bytes. What holds an answer
  not sent yet is the link's side, 8,342 B of whole bodies in R2: `send_answers_owed` 3,820,
  `OwedAnswers` 2,031 (`next_place`, its hold, `Held::release`, `count_expired`),
  `send_owed` 1,163, `send_owed_before` 833, `keep_final` 495. zenoh-pico holds none: its reply
  is written under the transmit lock and waits (`vendor/zenoh-pico/src/net/primitives.c` @
  `z_result_t _z_send_reply(`, sent with `Z_CONGESTION_CONTROL_BLOCK`).

  The reader that never waits stays (the coordinator, 2026-12-10): it is the invariant
  `docs/design/reader-stops-for-room.md` 5 fixed (the read of a link goes on whatever its room, an owed answer
  lies in a fixed store), and the preset's blocking write would bring the cycle of waits back. So
  the step is not the contract but its holders. On the reader-stops lane's tip (`nrt-read-on`)
  the reader's debts lie in four places, each with its own writer: the replies in `OwedAnswers`'
  fixed bytes (a head each, moved down on release); the Requests kept undispatched in
  `KeptRequests`' fixed bytes (one batch, a head each, moved down on release, `engine/parked.rs`);
  the Finals of refused Requests in each face's send place (`RowSend::refused`, four a face); a
  Final its link had no room for in its query's row (stage `Unsent`). The two byte stores already
  have one layout, and the order rules between the four (a Final after its replies, no Request
  dispatched while its link owes an answer) are checks written in each writer.

  **AX-2a'**: the reader's debts one log, written by one writer.

  - *The log.* One fixed byte store a session, made at the open: the lane's fixed byte store, its
    bytes the sum of the two stores' today (a reply of `MAX_REPLY_PAYLOAD_BYTES` and its head, and
    one batch of `PICO_UNICAST_BATCH_BYTES`), so nothing held today is refused after and no byte
    of RAM is added. An entry is one head form (the link's generation, its kind: a reply, a Final,
    a kept Request; its query or request id; its length) and its bytes, in the order the reader
    made it, released and moved down as both stores do now. A Final is a head with no bytes, so
    the four places of `RowSend::refused` and the `Unsent` stage's Final leave. Room for a Final's
    head is reserved before a reply is held or a Request kept, as the send lock's keep reserves
    before it decides (`kept-room-and-owed-retractions.md` 1), so a refused Request is never left
    with no place for its Final.
  - *The order is the log's.* A Final leaves after its query's replies because it was written after
    them; a kept Request is handed when no answer of its link lies before it. No writer checks
    another holder.
  - *One writer, level-triggered.* A face whose mark (`OwesMark`) says the log holds entries of its
    link is due on its input or its room (`LinkWait::input_or_room`, as now). Each due turn writes
    the link's entries from its first until the link refuses one or none is left, handing a kept
    Request to its dispatch when it reaches one. No event arms it: the mark is the level, and this
    one body is the only one that writes, hands or releases a link's entries.
    `send_answers_owed`, `send_owed`, `send_owed_before`, `keep_final` and the kept Requests'
    order checks become it.
  - *What it keeps.* Every invariant of `docs/design/reader-stops-for-room.md` 3 and 5, and its tests as they
    stand: `two_sessions_that_fill_each_others_stream_with_answers_both_finish`,
    `queries_past_a_batch_kept_while_the_link_has_no_room_wait_in_the_stream_and_are_answered`,
    `a_frame_of_queries_read_while_the_link_has_no_room_is_answered_whole`,
    `a_link_owed_answers_is_waited_on_for_its_input_and_its_room`.
  - *Steps*, each measured against one base and reverted if it does not shrink: AX-2a'-1 the log in
    place of the two byte stores, the writers as they are; AX-2a'-2 the Finals as entries
    (`RowSend::refused` and the `Unsent` stage go); AX-2a'-3 the one writer. The send lock's keep
    (`KeptChanges`, sixteen changes and four keys) does not join the log (the coordinator,
    2026-12-10): nr-tests' S2-0 keeps a declaration's state in its row (told, owes), a face is due
    when it owes a read's debt or a row owes it, and one due turn writes the read's debts and then
    the rows' owed declarations. The log's head form has no kind for a change.
  - Estimate -3,000 to -5,000 B of the 8,342 (whole bodies at R2, before `KeptRequests` existed):
    one writer for four and one store layout for two. It is read again on the reader-stops lane's
    tip, whose bodies R2 does not hold, before any code. R2 read the plan form; R3, the send-lock
    form main builds for the twin, held none of `engine::owed` when it was read, its cfg then set
    only beside the plans, and the twin's Finals a link had no room for were the 860 B of section
    4.5 (b). Every build that answers queries now keeps them, in every form, with no cfg of its
    own, so the twin holds `engine::owed` and R3 is read again for it. Whether AX-2a'
    has bytes in the twin at all is that tip's reading.
- **Three forms of each query message.** A Request and a Response are written by a lent layout
  writer (`RequestWriter`, `ResponseWriter`), read by `network_message`'s readers, read again by
  the codec's views (`QueryView`, `ReplyView`, `QueryExtEntryView`) and projected in place
  (`query::in_place`, `reply::in_place`). zenoh-pico has one encoder and one decoder for each.
  **AX-2b**: one form a message, the codec's view the only reader and the layout the only writer;
  `network_message`'s query readers and the in-place projections go. Estimate -5,000 to -9,000 B
  (of 15,714). Most of the codec job's increment (24,280 B over zenoh-pico's in R1) is these forms.
- **The get as several holders.** `get_on`, the ended-gets walk and the retire walk are A4 and H3
  of `docs/design/api-one-body-per-job.md` (U6's get row): no new step, owned there.

**The two steps read again at main, 2026-12-10 (lane `sz-codec-1210`).** The API twin's explain
report written 2026-12-09, each body's lines summed over its owners:

- *AX-2a'.* The four holders are on main as the reader-stops lane left them
  (`engine/owed.rs`, `engine/parked.rs`, `direct::RowSend`, the `Unsent` stage). Their bodies:
  `Session::send_answers_owed` 2,784, `OwedAnswers` 3,740 (`next_place` 1,444, `first_at` 573,
  `owes_at` 484, `with` 471, `release` 360, `holds_for` 255, `count_expired` 153),
  `direct::send_owed` 1,249, `send_owed_before` 1,119, `direct::keep_final` 356: 9,248 B, of
  which the session job holds most and the codec job 34. `KeptRequests`' bodies are inlined into
  their callers. The plan above stands unchanged (AX-2a'-1 the log in place of the two byte stores,
  AX-2a'-2 the Finals as entries, AX-2a'-3 the one writer), each measured against one base and
  reverted if it does not shrink; the estimate stays -3,000 to -5,000 B. Its files are the get
  plane's engine (`engine/owed.rs`, `engine/parked.rs`, `engine/direct.rs`, `engine.rs`'s
  owed stage): the lanes that edit them (the get's perf lane and the sessions lane) are told before
  any code, and AX-2a' starts after the get steps of `docs/size/steps/get-one-life.md` land, so the
  two do not rewrite `direct.rs` at once.
- *AX-2b.* Most of the three forms is now codec work of `docs/size/steps/codec-parity.md` section
  11: the admission and the kept entries (C9, C6) take the hook's and the readers' second forms of
  the Request and the Response. What is AX-2b's alone is the last step: `network_message`'s query
  readers (`read_request` 1,403, `read_response` 2,326) and the in-place projections
  (`query::in_place`, `reply::in_place`) give way to the codec's views read where the frame lies,
  the consumer reading the view's kept entries and fields. It follows C6; its estimate is
  re-read at C6's tip and is -2,000 to -4,000 B of what is left (the -5,000 to -9,000 above counted
  what C9 and C6 now take).

**AX-2b's design, at C6's plan (lane `sz-codec-1210`, 2026-12-11).** After C6a the Request's and
the Response's readers (`network_message`'s `read_request`, `read_response` and their
`request_read`, `response_read`) are each a call of the generated `decode_with` with the
crate's hook, the verdict, and (for the Request) the bytes the record occupies, which
`lend_kept_request` reads again. What is left of the three forms is then:

- *The record walk's arms.* `read_request` and `read_response` are out of line so the record walk
  holds one body of each; their glue (the `RequestRead` and `ResponseRead` wrappers, the
  `admit_lent` map, the wire slice) is the whole of what they add over the view's read. AX-2b-1:
  the record walk's Request and Response arms read the view straight into the record
  (`InPlaceRecord`'s `RecordView`), the wrappers go, and the Request's bytes are the walk's
  record span, which the walk already knows. Folded into C8 where C8's generated record walk
  reaches these arms first.
- *The projections.* `query::in_place` and `reply::in_place` build a projection of the lent
  message (`fire_projection`, `LentReply`) from the view's fields and kept entries, so the
  sinks read one type whether the message was owned or lent. The owned projection is a heap
  build's alone (`rx-lent-only` links none). AX-2b-2: the projection is the view (a sink's record
  lends the view and answers its reads from it), and the owned path's projection reads the
  owned value through the same accessors; the per-field copy in each `in_place` goes.
- *Unchanged:* the two Requests and two replies the lent form does not represent (a value or a
  payload that is a list of slices, a key past `KeyexprBuf`) still take the owned path; no
  sink's contract changes; no byte on the wire.

Tests: `request_read::tests` and `response_read::tests` (the reader against the codec over every
shape) hold AX-2b-1; the in-place dispatch tests (`query::in_place`, `reply::in_place`: the
lent dispatch equals the owned one field for field) hold AX-2b-2, and the red test of AX-2b-2 is a
sink that reads a reply's attachment through the record a lent reply and an owned reply both hand
it, red while the two projections are two types. The estimate stays -2,000 to -4,000 B, re-read
at C6a's measured tip; AX-2b starts after C6a and after C8's record walk, whose arms it edits.

**AX-2a' as written, and the bound of the Finals (lane `sizeget2-1210`, 2026-12-11).**

- *AX-2a'-1* (`765b081c5b`): one `DebtLog` in `engine/owed.rs` in place of `OwedAnswers` and
  `KeptRequests` (`parked.rs` goes). Both kinds share one lock, one entry head (a place, a
  link's generation, the length of a first part and of a second, flags and a priority: 12 bytes,
  as a reply's message needs a length past 16 bits), one walk and one move down. Each kind keeps
  its own part of the bytes, the kept Requests' `KEPT_BYTES` and the replies' bytes of one
  reply with a head and an address for each of `MAX_PENDING_REPLIES`, so what is held and what
  is refused is what each store held and refused. A reply's first part is its address (the query
  it answers and what its writer said of it); a kept Request's, its resolved key. Measured against
  `a5c9ccfb4d` in the API twin it grew, 643,580 to 644,313 (+733 B), so it is reverted: the store
  in two parts. `send_first_at`, generic over its sender, put the byte-read walk and the move down
  in each of its two callers (`send_answers_owed` +632, `send_owed_before` +351), where
  `Held::release` had been one body of 338 B.
- *The bound of the Finals* (the coordinator, 2026-12-11). A Final its link had no room for keeps
  its query's place in `MAX_PENDING_FINALS`: rows and Finals owed together take at most that many,
  one static bound. Without it a link that stops would hand its rows on: a second link's queries
  would take them, then stop in turn, and the Finals owed would grow by the rows with each link
  that stops. Pinned by `a_link_takes_no_row_that_another_links_unsent_finals_hold`
  (`tests/queryable.rs`).
- *AX-2a'-2 and -3* (one change): with the log gone, the row itself is the Final's place and its
  16 bytes of reservation, so the Final stays there and no store counts it a second time. A row
  past its holds has one stage, `Owed` (`Leaving`, `Unsent` and `Again` go, with the walks
  `take_unsent`, `unsent_left`, `unsent_walked` and `QueryPlane::send_unsent`), and it goes as its
  Final leaves. One out-of-line writer, `Session::write_owed`, sends a place's replies and Finals
  under its send place; the walk, a query's end and a reply behind what is held call it, and
  `send_unsent_final`, `final_behind_owed` and `send_owed_before` go. The sends of the two callers
  that each held the byte-read walk of `send_first_at` are one. A refused Request's Final stays in
  `RowSend::refused`, one a link's place. Not measured yet against `0b871d5867`.
- *A group's refused Finals* stay in its send place, four a place, as now. `group-final-drop`, a
  group's Request that takes a place for its Final as it enters or is refused before any callback,
  is withdrawn: that is what the engine does. One past the four is lost, and its asker waits out its
  own time: a group's read never stops for room, so its congestion is loss, counted
  (`docs/design/reader-stops-for-room.md`, "A group's read is not stopped"), as upstream's multicast
  drops on congestion. The count is pinned by
  `a_refused_final_the_groups_row_has_no_place_for_is_counted_a_reply_drop` (`tests/group.rs`).

### 4.3 AX-3: the multicast plane (+46.9 KB): read and owned

`docs/c-abi-migration/arch-api-mcast.md` (2026-12-09) read this plane by body (wz 61,452 against
13,010) and gave MC-1 to MC-3; `docs/design/api-one-body-per-job.md` 3.4 gives S-D D1 to D5 and
`docs/design/d2-multicast-one-transport.md` the transport common. This reading adds two things to those:
11,048 B of the plane's increment lie in the session job (the group's look, step and join in the
engine), and the group's arms inside the turn bodies of section 4.1 are counted under AX-1, not
here; AX-1a's lines move 2,778 B of the turn bodies' growth into this plane. No new step.

### 4.4 AX-4: one write path for every form

R2 (`6926c04ffb`) read the twin's put in the plan form: 19,298 B against the peer's 5,139 B
(`put_on_faces` 7,097, `write_leg` 3,407, `write_plan` 3,041, ...). Main has since written the
twin's links and groups under the send lock alone (`fa9e3ec122`), and R3 (`a65c97f3d8`) reads
another put: `put_on_faces`, `write_leg` and `write_plan` are gone from the twin, and its put is
the peer's bodies grown. (`hold_leg`, 3,109 B in R3, holds a get's legs, `begin_get` and
`owe_leg` among its lines: it is the get's, not the put's.)

| | peer | twin (R3) | added |
|---|---:|---:|---:|
| wz | 7,866: `fan_out_unheld` 2,727, `put_on_links` 2,411, `decide_put` 1,324, `send_on_links` 1,020, `leg_of` 384 | 12,828: `fan_out_unheld` 8,519, `put_on_links` 2,113, `decide_put` 1,395, `look_for_room` 414, `leg_of` 387 | +4,962 |
| zenoh-pico | 3,469 | 3,732 | +263 |

`fan_out_unheld`'s growth (+5,792 B) by its lines: the send lock's legs after the take
(`legs_after_take` 418, `fan_out_after_take` 400, `waiting_on` 287, `went_on` 91, `until_room`
+563, `handed`'s slots 457, the lock 301): about 2,500 B; the group's put
(`multicast_tx_publication` 148, `put_on_group_rows_after_take` 109, `filter_scope`'s groups
156, `publish` 68): about 480 B; the local answers a put reaches (`answers_query`,
`has_matching`, `delivers`): about 225 B; no source line 595.

zenoh-pico's put is one path in both builds: `_z_write` to `_z_send_n_msg` to the transport's
transmit, the threaded build adding only the lock it takes
(`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_write(`;
`vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(`). wz's twin has two:
the legs written in the call, and the legs that wait for room written after the take
(`legs_after_take`, `fan_out_after_take`), beside the send lock's keep (`kept.rs`, whose
decision `nrt-size-head` made one body for every operation). **AX-4**: the put's legs that wait
written by that one kept writer, so the after-take path is the keep's and not the put's own; with
S3-1's one put record (`docs/size/steps/s3-1-one-put-record.md`) the decision is the keep's entry. Estimate
-1,500 to -2,500 B (of the ~2,500 B of after-take legs, less the entry they become), read again
once `nrt-size-head` and S3-1 land. It replaces A3 and SP1 to SP3 of `docs/design/api-one-body-per-job.md`,
which read the plan form main no longer builds for the twin.

A get's request leaves after its take as a put's legs do, and had a walk of the faces of its own
(`own_after_take`, about 1,900 B with its pass and the request's dynamic message). **AX-4g**: that
request is one of the messages the put's one walk sends (`legs_after_take`, `RequestLeg`), which
keeps no second copy of the walk. The request's wait is then told what its link made of it, as a
put's is: a chain of it that goes on gives it its no-progress window back.

### 4.5 The query plane by line (R3): the plane's cost, what zenoh-pico lacks, the forms

R3's query bodies are chosen by their lines, each row placed by its file and function at
`a65c97f3d8`: a body is the plane's when its query lines are a quarter of it or more. That gives
180 bodies of 67,835 B the peer's lines of the same commit do not name, and `Session::get_on`
(8,963 B, the walk of a get's legs, whose lines are `ask_legs` and so carry no query word). Two
sets leave: the group members' Interest answers (`DirectSink::answer_member`,
`GroupNotes::write_answer` and `answer_owed`, `MemberAsk::owed`, `Session::answer_owed`,
2,626 B), which replay declarations and are A6's and MC's; and 3,413 B of link bodies the peer
holds under other type parameters (`StreamFlow::write_owed`, `DirectFace::take_dial_answer`).
70,759 B remain. zenoh-pico's query plane in the same image is 29,681 B, of which 5,458 B declare
queryables, a job wz does in the turn bodies' declaration arms (AX-1a's A1 lines); the plane
against the plane is 70,759 against 24,223 B. zenoh-pico's peer image already holds 9,918 B of
it (every query message's encoder and decoder, `_z_handle_request`, the local paths' stubs), so
the gap of the increment (section 3.1) is larger than the gap of the plane.

| part | wz | zenoh-pico | added | wz, largest | zenoh-pico, largest |
|---|---:|---:|---:|---|---|
| the messages' forms | 16,094 | 6,878 (all in its peer image) | +9,216 | `RequestWriter::write_layout` 4,434, `ResponseWriter` 2,787, `read_response` 2,354, `QueryExtEntryView` 1,792, `read_request` 1,414 | `_z_query_encode` 777, `_z_response_encode` 770, `_z_request_encode` 626, `_z_n_msg_make_reply_ok_put` 512, `_z_n_msg_make_query` 469 |
| the asker: the call, the legs, the replies, the end | 33,563 | 10,495 | +23,068 | `get_on` 8,963, `get_family` 3,590, `hold_leg` 3,109, `DirectSink::response` 2,883, `hand_ended_gets` 2,273, `retire_gets_by` 1,940, `admit_to` 1,656, `HeldReply` 1,598 | `_z_query` 1,186, `_z_trigger_query_reply_partial_inner` 741, `z_querier_get_with_parameters_substr` 652, `_z_session_deliver_reply_locally` 640, `_z_pending_query_register_cancellation` 454 |
| the answerer: a query in | 10,468 | 4,569 | +5,899 | `call_pinned` 4,086 (163 in the peer), `DirectSink::request` 2,298, `z_owned_query_t::keep_copy` 1,394, `RowCall::keep` 825, the Final's holds 756 | `_z_trigger_queryables` 2,508, `_z_handle_request` 612, `z_query_take_from_loaned` 430, `_z_query_clear` 262 |
| the answerer: a reply out | 10,634 | 2,281 | +8,353 | `QueryMarshal::reply` 1,247, `query::send_reply` 1,199, `QueryResponder` 1,051, `Session::answer` 849, `reply_row` 791, `stage_reply` 736, `send_reply_parts` 701, the group's sinks 2,794 | `_z_send_reply` 566, `z_query_reply` 315, `z_query_reply_del` 291, `_z_query_reply_sample` 283, `z_query_reply_err` 251 |
| the plane | 70,759 | 24,223 | +46,536 | | |

**(a) The plane's cost, which zenoh-pico pays too: 24,223 B of wz's.** Each part has its
counterpart, and so do the rules wz keeps in them: the consolidation's hold
(`vendor/zenoh-pico/src/session/query.c` @ `pen_qry->_pending_replies = _z_pending_reply_slist_push(`),
the Final a query sends when its last handle goes (`vendor/zenoh-pico/src/net/query.c` @
`if (!_Z_RC_IS_NULL(&q->_zn) && _z_query_send_reply_final(q) != _Z_RES_OK) {`), the refusal of
an unknown mandatory extension (`vendor/zenoh-pico/src/protocol/codec/ext.c` @
`z_result_t _z_msg_ext_skip_non_mandatory(_z_msg_ext_t *extension, void *ctx) {`), a
querier's gets ended with it (`vendor/zenoh-pico/src/session/query.c` @
`void _z_unregister_pending_queries_from_querier(`), the cancellation, the timeout, `_anyke`
and the time selector's consolidation. wz's querier (its declare, release and getters, 958 B) is
under zenoh-pico's (1,298 B).

**(b) What zenoh-pico does not do: 3,359 B.** None is the preset's contract; each is a rule wz
keeps beyond it, and none is large.

- A get's legs by face (`get_legs.rs`'s lines 1,434 B; `forget_face_legs`, `answer_leg_of`,
  `unsent_leg` 910 B): a face that leaves ends its legs, and the get ends when no face owes it a
  Final. zenoh-pico counts the Finals it waits for
  (`vendor/zenoh-pico/src/net/primitives.c` @ `pq->_remaining_finals = (uint32_t)remaining_finals;`,
  `vendor/zenoh-pico/src/session/query.c` @ `if (pen_qry->_remaining_finals > 0) {`), and a
  get whose peer left waits for its timeout.
- The Finals a link had no room for (`owe_query_final`, `owe_final`, `owe_placing`,
  `join_owed`, `note_owed`, 860 B): the reader that never waits (`docs/design/reader-stops-for-room.md` 5),
  where zenoh-pico's reply blocks (`vendor/zenoh-pico/src/net/primitives.c` @
  `z_result_t _z_send_reply(`). AX-2a''s, see its estimate in section 4.2.
- A get limited to some links or addressed to one node (the reach of `ask_legs`), 155 B.

**(c) The forms: 43,177 B, the same work written more than once.**

1. *The messages*, +9,216 B. A Request and a Response are laid out twice where they are written
   (the codec's table and `lent_layout`'s pushes, 2,636 B of lines in these bodies, beside the
   generated envelope writers, 736 B), read by `network_message` beside the codec's views, their
   extension chain read once to view it and again to keep it (`QueryExtEntryView::read` and
   `keep_in`, 1,792 B), and projected in place (`query::in_place`, `reply::in_place`, 1,859 B
   of lines). zenoh-pico writes and reads each once
   (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `z_result_t _z_request_encode(`,
   `z_result_t _z_request_decode(`, `z_result_t _z_response_encode(`,
   `z_result_t _z_response_decode(`). AX-2b's (section 4.2), with codecone-k3a.
2. *A query as an object*, +5,899 B. A query is read in place, made the core's record, made the
   door's marshal again in the call of its queryable (`call_pinned`'s growth, 3,923 B), and copied
   once more when kept (`keep_copy`, `RowCall::keep`), where zenoh-pico's one `_z_query_t` is
   lent to the callback and moved by a take (`vendor/zenoh-pico/src/session/queryable.c` @
   `z_result_t _z_trigger_queryables(`). A2's record hand and `docs/design/d3-one-call-path.md` 2.6's door
   (the door's copies were 7,203 B in D3's reading).
3. *The get's life in several holders*, +20,388 B. The row made and its legs written (`get_on`,
   `hold_leg`, 12,072 B), its replies admitted, held and handed out after the lock (`admit_to`,
   `HeldReply`, `hand_ended_gets`, `make_get_call`, 6,280 B), its cancel walk
   (`retire_gets_by`, 1,940 B) and its reply as an object (`DirectSink::response`,
   `marshal_reply`, `keep_copy` and the getters, 4,723 B, against zenoh-pico's 4,061 B of
   `_z_trigger_*` and `_z_reply_*`), where zenoh-pico keeps one pending query that `_z_query`
   fills and its last Final ends (`vendor/zenoh-pico/src/session/query.c` @
   `z_result_t _z_trigger_query_reply_final(_z_session_t *zn, _z_zint_t id) {`). The largest
   excess of the plane, and A4 and H3's (U6's get row, -13,500 to -21,500 B there), with D3 2.5
   for the reply's door copy.
4. *A reply's way out*, +7,674 B. Eight calls from the door to the link (`z_query_reply`,
   `query::send_reply`, `QueryMarshal::reply`, `RowCall::answer`, `reply_row`,
   `stage_reply`, `QueryResponder::stage`, `send_reply_parts`), the Final a path of its own
   (`Session::answer`), and three sinks for one write, each with its copy of the bound check
   (`ReplyParts::with_err_key` inlined twice, 465 B): a link's
   (`SessionLinkActions::send_reply_parts`), a group's (`MulticastReplySink`) and the group's
   stage (`StageReplies::offer`). zenoh-pico's reply is `_z_send_reply` to `_z_send_n_msg`,
   whose transport is the link's or the group's (`vendor/zenoh-pico/src/transport/common/tx.c` @
   `z_result_t _z_send_n_msg(`). The door's half (`send_reply`, `QueryMarshal::reply`,
   `QueryResponder`, `RowCall::answer`, 3,869 B) is D3 2.6's, which removes the
   `&mut dyn ReplyOut` object and the door's copy. The core's half (`reply_row`, `stage_reply`,
   `Session::answer`, `send_reply_parts`, 3,292 B, and the group's sinks, 2,794 B) has no
   owner:

**AX-2c**: one reply writer in the session core. A reply is written by one body from its query's
row to the place its link or group names; the group's stage is a place of that writer, not a sink
of its own, so `MulticastReplySink`, `StageReplies::offer` and the reply arm of
`SessionLinkActions::send_reply_parts` are one writer with the bound check once, and the Final
leaves by the same writer after its query's replies. Steps, each measured against one base and
reverted if it does not shrink: AX-2c-1 the three sinks one writer over a place; AX-2c-2
`reply_row`, `stage_reply` and `Session::answer` one call from the row. Estimate -2,000 to
-3,500 B of the 6,086. It is begun after D3 2.6 lands, whose reply door becomes this writer's one
caller, and its Final is the one AX-2a''s log orders, so the two are read together.

### 4.6 The advanced plane by line (R3): the same three parts

The same rule as section 4.5 chooses 114 bodies (53,761 B); the `_time` range's bodies
(`age_seconds_text`, `parse`, `duration`, `resolve`, `bound`, 2,784 B) and the `@adv` keys'
(`parse_pico_adv_key`, `write_entity_adv_ke`, 1,282 B) join them, their lines being the
decimal writer's and the key splitter's. zenoh-pico's plane is the bodies whose lines are a quarter
or more in its `advanced_*` files (101 bodies, 29,957 B, none in its peer image); its time range is
base code its peer image already holds (2,078 B).

| part | wz | zenoh-pico | added | wz, largest | zenoh-pico, largest |
|---|---:|---:|---:|---|---|
| subscriber | 33,119 | 20,321 | +12,798 | `declare_subscriber_state` 6,225, `hand_machine` 4,834, `walk_machine` 3,642, `State::admit` 2,218, `Outlet::hold_back` 2,093 | `ze_declare_advanced_subscriber` 3,297, `__unsafe_ze_advanced_subscriber_handle_sample` 2,769, `_ze_advanced_subscriber_populate_query_params` 1,201, the liveliness callback 1,116 |
| publisher | 11,696 | 6,111 | +5,585 | `declare_advanced_in` 4,798, `Block::publish` 2,878, `declare_advanced_publisher` 828, `Block::retract` 673 | `ze_declare_advanced_publisher` 2,657, `_ze_advanced_publisher_heartbeat_handler` 519, `ze_advanced_publisher_put` 507 |
| cache | 8,946 | 2,837 | +6,109 | `RecordRing::keep_at` 1,592, `CacheRows::answer_in` 1,261, `ring::held_in` 819, `answer_from_ring` 849 | `_ze_advanced_cache_query_handler` 1,617, `_ze_advanced_cache_new` 878 |
| `_time` | 2,784 | 0 (2,078 in its base) | +2,784 | `age_seconds_text` 1,744 | `_z_time_range_to_str` 378, its parsers |
| `@adv` keys | 1,282 | 688 | +594 | `parse_pico_adv_key` 800 | `_ze_advanced_subscriber_parse_liveliness_keyexpr` 638 |
| the plane | 57,827 | 29,957 | +27,870 | | |

**(a) The plane's cost: 32,035 B**, zenoh-pico's plane and the time range its base pays. Every
job has its counterpart: the declarations (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
`z_result_t ze_declare_advanced_subscriber(`, `vendor/zenoh-pico/src/api/advanced_publisher.c` @
`z_result_t ze_declare_advanced_publisher(`), the sample's walk
(`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
`static z_result_t __unsafe_ze_advanced_subscriber_handle_sample(`), the late publishers and the
heartbeat (`_ze_advanced_subscriber_liveliness_callback(`,
`_ze_advanced_subscriber_heartbeat_callback(`), the cache's answer
(`vendor/zenoh-pico/src/collections/advanced_cache.c` @ `_ze_advanced_cache_query_handler(`),
and the `_time` text (`vendor/zenoh-pico/src/utils/time_range.c` @ `_z_time_range_to_str(`,
whose seconds the C library's `snprintf` writes, outside the plane).

**(b) What zenoh-pico does not do: 1,386 B.** The `zext_` doors: a history the program gives the
storage for (`zext_declare_advanced_subscriber`, `zext_declare_advanced_publisher`, the storage
sizes), and the session's history queryables (`zext_session_set_history_queryables`). They are
wz's extension for an image without a heap, not the preset's contract.

**(c) The forms: 24,406 B, every part of it owned already.**

- *The subscriber* (+11,808 after (b)): one state walked by two machines (`hand_machine` and
  `walk_machine`, 8,476 B, against the one walk and two callbacks of zenoh-pico's, 4,713 B), and
  a declaration twice zenoh-pico's (6,225 against 3,297): `advanced-as-kind.md` 10's S5 and U4
  (AV-2 of `arch-api-adv.md`).
- *The publisher* (+5,189 after (b)): a second door that declares the plain entities and lays
  the cache (`declare_advanced_in`, 4,798 B; P1 of `advanced-as-kind.md` 7) and the keep
  written in the put (`Block::publish`, 2,878 B, against `ze_advanced_publisher_put` 507 and
  `_ze_advanced_cache_add` 166): B8's writer.
- *The cache* (+6,109): one record form written twice and read twice (B8, `advanced-as-kind.md`
  10.2), its answer handed through `&mut dyn ReplyOut` closures, each compiled twice, as itself and
  as its vtable's shim (`answer_cache_with`'s three closures, 392 B of copies), which go with B8's
  one reader and D3 2.6's `ReplyOut`.
- *`_time`* (+706 over its base's): AV-3. *The `@adv` keys* (+594): the key splitter's and
  the decimal writer's lines, read with U4.

This plane gives no new step: its forms are B8, S5, U4, P1 and AV-3, behind AV-1 (`m2b-1209`'s
growth taken back), as `arch-api-adv.md` orders them. R3 confirms their order by size: the
subscriber's two machines first, then the publisher's second door, then the cache's form.

## 5. The overlap map

| step | bodies | lanes with unlanded work on them (2026-12-10) | waits on |
|---|---|---|---|
| AX-1a | the eight turn bodies | none: a reading | done (R3, section 4.1) |
| AX-1b | the same | E2 and E2x (one read turn), A1 (`declare_row`, L3P E1 and E2), A5 (`assemble`, U1 R1); branches hostcpu-1209, opcost-1209, nrt-size (engine and direct), demand-1209 (replay, group), this lane's B1 and S1-4 | AX-1a, E2 |
| AX-2a' | `engine::owed`, `engine::parked`, `RowSend::refused`, the `Unsent` Final | nr-tests-1209b, nrt-read-on, nrt-size-head (owed, parked, kept), redc1cc-1209 and opcost-1209 (engine) | those three nr lanes landed, then a reading of their tip |
| AX-2b | `lent_request`, `lent_response`, `network_message`, `query::in_place`, `reply::in_place` | codecone-k3a (one layout for every message), m2b2-1209 (lent_response, network_message, the reply's marshal), handlegen2-1209 (get and query doors) | codecone-k3a and m2b2-1209 landed |
| (A4, H3) | `get_on`, `hold_leg`, `hand_ended_gets`, `retire_gets_by`, `admit_to`, `HeldReply` (section 4.5 (c) 3) | U6 | as `docs/design/api-one-body-per-job.md` states |
| (A2, D3 2.5 and 2.6) | `DirectSink::request` and `response`, `call_pinned`, the doors' `keep_copy`, `QueryMarshal`, `QueryResponder` (section 4.5 (c) 2 and 4) | D3, handlegen2-1209 (get and query doors) | as `docs/design/d3-one-call-path.md` states |
| AX-2c | `reply_row`, `stage_reply`, `Session::answer`, `SessionLinkActions::send_reply_parts`, `MulticastReplySink`, `StageReplies` | D3 (its reply door), the AX-2a' lanes (the Final's order) | D3 2.6 landed |
| (MC, S-D, D2) | the group's open, walk, look and send | mcumem-s2-1209 (group), demand-1209 (group), nr-c1bzr2-1209 and winscout-1209 (the POSIX group socket) | as those notes state |
| AX-4 | `fan_out_unheld`'s after-take legs (`legs_after_take`, `fan_out_after_take`, `waiting_on`), the send lock's keep (`kept.rs`) | nrt-size-head (the keep's one body), opcost-1209 (send place, put), S3-1 of this lane | nrt-size-head and S3-1 landed |
| (AV) | the advanced plane | m2b2-1209 (AV-1) | `arch-api-adv.md` |
| (system, +11.3 KB) | the host locks | D6, AD-4, O1 | as those notes state |

AX-1a is read. Of the rest, AX-2a', AX-2b, AX-2c and AX-4 each wait on a lane named above; none is begun before it lands.

## 6. What this note does not claim

- No figure here was measured by this lane. R2 compares two commits 646 apart; a body renamed
  between them reads as one only the twin has and one only the peer has, which is why the tables
  are checked against R1's totals of one commit.
- The planes of section 3 are placed by names. A plane's arm inlined into a shared body is
  `common` there; AX-1a's lines placed those of the eight turn bodies (section 4.1), and the rest of
  `common` is still an upper bound.
- The estimates of AX-2a', AX-2b and AX-2c are from the bodies named, not from a build.
- Sections 4.5 and 4.6 choose wz's bodies by their lines (a quarter of a body or more on the query's) and
  zenoh-pico's by name; a body under a quarter stays outside although it holds query lines (the
  turn bodies', placed by AX-1a). Its (a) is zenoh-pico's bytes whole, so a job wz writes in fewer
  bytes (the querier) is netted inside (c), and (c)'s parts are upper bounds of what a step can
  take. Section 4.6 chooses zenoh-pico's by the same rule over its `advanced_*` files.
