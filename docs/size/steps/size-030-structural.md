# Structural replacements that shrink the library (release growth, second note)

Extends [release-growth.md](release-growth.md) (below: "note 1"). What note 1 settled is not repeated; what this note corrects in it is in section 8. Replacements are numbered R1 to R7 here; note 1 numbers its parts R1 to R4 differently (its R4 is this note's R2, its R3 part of this note's R4).
Source read: core e5d8832c679. Measured: the delivered form of the library at e5d8832c679 against 0.2.0 (92d19565c3), Linux x86-64, .text. zenoh-pico: the pinned submodule, its control library (.text 279,449) built with both group and unicast peers, threads, liveliness, matching and the advanced planes; TLS and the admin space are off there, so a pico number is the size of the same job, never a total to compare with.

## 0. Conclusion

- To get back: **MT +181,888 (2,481,766 against 2,299,878), ST +147,104 (2,233,078 against 2,085,974)**.
- The seven replacements below give back **MT 56,600 to 125,100, ST 47,500 to 100,900**. **Even the high end does not reach 0.2.0: 56,800 MT and 46,200 ST are left.** Only the first of them (22,464 / 22,400) is measured; the rest are estimates of bodies read in the source, nothing was built.
- The reason is in the growth itself: 85,462 of the MT growth and 64,329 of the ST growth lie outside every second path named here. By source file it is spread over more than forty files, most of them with 1,000 to 4,000 each (section 4). Note 1 says that with the five new switches off nearly all growth is the bodies of defect repairs; I did not check that commit by commit.
- **No choice of switches closes the gap either.** With all seven at their high and the other four new switches off (39,632 / 37,440, section 6), at least 17,200 MT and 8,800 ST are left, and 22,200 / 13,800 once R7, which needs the table, is not counted. So 0.2.0 needs, beyond this note, the open rows ONE-query, ONE-interest, ONE-decl-body, ONE-link and ONE-put, whose estimates are for other images and may not be added to these numbers.
- R1 is ruled (section 2): it lands only with the host library that carries the tool, which is not this note's work. Without it the seven give MT 34,100 to 102,600, ST 25,100 to 78,500.
- Most per step: the group's second path. It is the only replacement that is worth more than 20 KB in ST, and ST is the tight one: the threads give it nothing.

How the numbers were made: every byte of .text was given to its inlined chain of functions; a set is every chain that passes through a body that the replacement deletes. The sets are disjoint, in the order of the table: a byte is counted for the first replacement that deletes it. "Gross" is that set. "Net" is gross less what must come back. The yield of earlier replacements is a warning, used once: of 28 landed register rows with an estimate of 300 or more and a measurement, the sum measured is 51 % of the sum of their high estimates, and 9 came in below their low. Every low below carries that factor or a stricter one.

## 1. The table

Bytes of library .text. Gross and growth are measured, net is estimated except for R1.

| | replacement | gross MT | of it grown | gross ST | of it grown | net MT | net ST | ABI |
|---|---|---:|---:|---:|---:|---:|---:|---|
| R1 | the open table's tool leaves the delivered form | 22,464 | all | 22,400 | all | 22,464 (measured) | 22,400 (measured) | yes |
| R2 | a group is a row of the link's step | 116,110 | +21,567 | 103,884 | +12,094 | 22,700 - 49,100 | 20,300 - 44,000 | no |
| R3 | a put's wait for room is the step's wait, with its own rows and end | 41,359 | +5,465 | 28,575 | +5,922 | 3,400 - 16,500 | 800 - 11,400 | no |
| R4 | one asking of a history, one body that asks | 29,619 | +5,336 | 29,633 | +5,350 | 3,000 - 12,000 | 3,000 - 12,000 | no |
| R5 | one leg of a put, one loop of its passes | 23,462 | +4,016 | 18,359 | +2,065 | 2,000 - 8,000 | 1,000 - 6,100 | no |
| R6 | one reader: owner, leader and path task are one kind | 82,531 | +1,768 | 4,370 | +374 | 3,000 - 12,000 | 0 | no |
| R7 | one statement of a setting, by table and by document | 11,700 and the document's reader | +11,700 | the same | | 0 - 5,000 | 0 - 5,000 | no |
| | **sum** | | | | | **56,564 - 125,064** | **47,500 - 100,900** | |
| | left above 0.2.0 | | | | | 125,324 - 56,824 | 99,604 - 46,204 | |

config_policy/table.rs (2,480, all new) is the open table's too and is counted outside the sets, so up to 14,200 of the table may stay after R1. Growth of what stays of the named families: the group's members, their rejoin judgment and the sockets +18,785 / +17,575; the rest of the advanced subscriber +5,312 / +5,338. With R1..R7 and "no second path" of section 4 this is the whole growth.

### Target per family

A family is given by the name and the source file of the innermost body. Target = its 0.2.0 value. "Can reach" = today less the high of the replacements that lie in it; where that is above the target, the difference has no replacement yet. The second target, below 0.2.0, is that same column where it is under the first: group 127,500 / 122,400 and the families that shrank already. For every other family a second target is **not established**: it would be a wish, as the first is not reached.

| family | 0.2.0 MT | now MT | 0.2.0 ST | now ST | pays | can reach MT / ST | above the target |
|---|---:|---:|---:|---:|---|---:|---:|
| open, settings | 209,780 | 246,011 | 199,017 | 235,938 | R1, R7 | 218,100 / 208,900 | 8,300 / 9,900 |
| group | 128,968 | 155,772 | 125,037 | 148,926 | R2 | 127,500 / 122,400 | -1,500 / -2,600 |
| step, turn, reading | 246,424 | 273,028 | 151,606 | 166,832 | R2, R3, R6 | 254,600 / 160,800 | 8,200 / 9,200 |
| send | 192,145 | 216,252 | 168,253 | 180,640 | R2, R3, R5 | 199,400 / 168,500 | 7,300 / 300 |
| query | 198,900 | 215,459 | 181,929 | 196,707 | R2, R3, R4 | 203,900 / 186,800 | 5,000 / 4,900 |
| receive | 202,828 | 215,203 | 182,177 | 191,918 | R4, R6 | 205,300 / 183,700 | 2,500 / 1,600 |
| key ids | 60,595 | 67,921 | 60,552 | 67,656 | R2 | 66,700 / 66,400 | 6,100 / 5,900 |
| declarations | 217,806 | 224,635 | 210,770 | 217,556 | R2 | 222,000 / 215,000 | 4,100 / 4,200 |
| connect, close, liveliness, links, causes | 256,877 | 275,274 | 237,619 | 252,020 | R2, R3 | 270,200 / 247,500 | 13,300 / 9,900 |
| glue, padding, not classed | 251,004 | 264,851 | 237,827 | 250,741 | follows the rest | 262,000 / 247,900 | 11,000 / 10,100 |
| channel, events, value, key text, scouting, codec | 149,121 | 141,930 | 145,757 | 138,714 | - | 141,800 / 138,600 | -7,300 / -7,200 |
| TLS library | 185,430 | 185,430 | 185,430 | 185,430 | not wz's source | | 0 |

A replacement's high is split over the families as its gross is, so a single row is good to a few KB; the last column adds up to what section 0 leaves (56,800 / 46,200).

## 2. The replacements

### R1. The open table's tool leaves the delivered form

**Ruled:** this is not done by switching the feature off. It lands only together with a separate host library that carries the tool, and that library is the transfer lane's work. No step of this note does R1 alone.

The tool writes a table from a config and a text from a table. A program that opens from a table does not call it, and wz's own text says a device's library is built without it.

- zenoh-pico: has no such thing. protocol/config.c, 2,101 B, is all of its settings.
- wz that goes: zext_open_table_from_config 10,169 (wz-capi-pico/src/open_table/door.rs:344), zext_open_table_to_text 2,915 (door.rs:385), open_table/text.rs, open_table/write.rs, config_policy/table.rs:204 and 227, the frame's writing half (frame.rs:503, 658, 674, 687), the writing arms of config_e2e.rs:60-99, gossip.rs:181, protections.rs:394 and 440. Nothing of it is deleted from the tree: the host tool keeps it.
- 22,464 / 22,400: measured with and without the switch at 1a9209fc63bd; the inlined figure today is 17,012 for the one large closure and its like. 11,700 B of the open table stay (zext_open_from and what states a config from a table); R7 is about those.
- It is a change of the delivered form's feature list, which names open-table-tool; the core's tree loses nothing. The form switched it on, and it leaves only with the host library of the ruling above. In the core: a test that a form with open-table alone opens from a table.

### R2. A group is a row of the link's step (row ONE-group, extended)

docs/size/steps/group-by-the-links-bodies.md is the design and has the line-by-line table of zenoh-pico (its section 2; 7,423 B for the group's session, 13,213 with sockets, locator and the JOIN's codec). Read again at today's submodule: transport/multicast/rx.c 2,805 (receive 37-83, peer entry 148-164, frame 166-225, fragment 227-356, JOIN 366-467, switch 476-553), lease.c 1,754, read.c 684, transport.c 1,259. There the send is its common send with no peer named, the receive hands to the same _z_handle_network_message, the life is two timers.

What this note adds is the list for the delivered form, where wz has 116,110 B (ST 103,884) of bodies that do for a group what another body does for a link. All in wz-capi-coop/src/engine unless said:

| job | bodies that go (file:line, MT bytes) | what does it then |
|---|---|---|
| receive | in wz-session-core/src: StepReads::take group_step.rs:1471 (2,873), read_one :1243 (8,955, of which walk_group_kept multicast_rx.rs:1679 is 8,679), walk_kept :1742, sweep_group_kept :1937 (1,258), keep_unmet :912 (1,606), hand_unmet :998, judge_owed group_step.rs:1541 (1,815), RejoinPair/RejoinBuf face_rejoin.rs:150 and 203, ingest_multicast_fragment_in_place multicast_dispatch.rs:6405 (1,984), session_duties :4224 | StreamFlow::receive and dispatch_unit, with the peer found by the source address |
| turn | step_group direct.rs:21951 (8,878), group_step :21386, group_turn :21203, groups_again :32178 (3,754), GroupStep group_step.rs:619, GroupPump::walk group.rs:8386 (5,094) | row_turn direct.rs:22352 and row_step; the group's arm of row_turn (:22360-22376) goes |
| send | GroupTx::together group.rs:4397 (4,661), named :4780 (2,201), publish :5001 (1,872), send_finals :4562 (2,072), send_laid :4487 and direct.rs:26469 (2,268), laid_on_group direct.rs:26660, put_on_group_rows :31922 (3,425), pay_group :21670, own_sends group_step.rs:1103 and group.rs:5642 (4,003), join_or_owe :5521 (2,435), keep_beside :5759 (1,679), put_to_groups push/put.rs:4320, send_to_groups :6142, promise_groups :6079, put_prepared_group :4073, keep_group_put :4177, publish_kept_to_groups :8342, legs_beside_groups :5328 | the walk of a put's legs: a group is one leg |
| declarations, answers | tell_group group.rs:9526 (1,520), LendTx :9302 (1,195), StageReplies :6310, offer :6339 (1,252), GroupNotes :7243, note_answered (1,322), replay.rs note_on_groups :1343 and :2222, tell_groups_declared :1338 and :2278, tell_groups :1459 and :2516, tell_group_held :4399, MemberAnswer :4559, next_group_member engine.rs:35482 and :36992 | the link's writers and its replay |
| open | settle_groups direct.rs:16024 (3,459), place_group_link :13289, make_groups :22240, groups_open :16152, join_group group.rs:2505 and :2653 (4,445), GroupPlace :6481, GroupRows :793, open_join (1,420), make_group_face engine.rs:16353 and :16628, groups_reached :16369 and :16667 | open_links; the row is placed as a link's |
| locator | read_udp and parse_group_locator's own reading (1,462) | read_endpoint (the one reader) |

What stays, 70,752 / 68,374, and why zenoh-pico's size is not its target: meet_join_seated multicast_dispatch.rs:4327-4749 (8,664), hear_shown :3505 (5,253), depart :6054 (1,248), sweep_one :6173 (1,047) judge a node that came back with other numbers, a member known by two addresses, debts to a member, and what a frame missed is counted as. zenoh-pico's JOIN (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `static z_result_t _z_multicast_handle_join_inner(`) drops or admits and does none of it. They are repairs of known defects; deleting them brings the defects back. The sockets (posix multicast.rs, 19,299, +7,582) do interface loss and re-joining, which zenoh-pico does not.

Estimate. Low: note 1's list of whole types (55,428) less the 11,000 that replace it, times 51 %: 22,700 MT; ST in the proportion of its gross, 20,300. High: the design's ratio (17 % comes back) times 51 %: 49,100 / 44,000. Could not be established: how much of read_one's 8,955 is the order and debt judgment that must come back into the link's receive. Measure it first, in step R2.1.

Kept apart: the other engines (wz-runtime-tokio, wz-session-mcu, wz-session-lwip) still use MulticastDispatcher, multicast_rx.rs and GroupTxCore. R2 takes the bodies out of this library; they leave the tree with row ONE-group-engines. Until then "no old path" is true for this engine only, and the row must say so.

Replay and "told" as one walk: **tried and refuted**. docs/size/steps/replay-one-walk.md built one shared walk: +300 B on the api image, +316 pdef, +32 nostd; withdrawn. What is left of that candidate is exactly the group's second writer, and it is in the fourth line above.

### R3. A put that waits for room waits as the step does

Now a put that finds no room has its own loop, its own list of what to sleep on and its own reading of other links, and the close has a second set.

- zenoh-pico: no such state. `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg(` (_z_transport_tx_send_n_msg, 1,365 with everything inlined) takes the lock or gives up, then writes. The write is `vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(` (_z_link_send_wbuf, 276): each piece goes to the link's write, which for a stream is the socket's "write all" and blocks there; a short or failed write fails the send. No room is waited for anywhere. All of tx.c is 4,025.
- wz, engine/room_wait.rs: until_room :1736 (2,514 with its copies), passes_until_room :1783 (4,633), spend_at_links :2473 (4,489), sleep_for_room :3080, sleep_reading_on :3116 (543), sleep_on_what_is_named :3140 (3,565), read_on_by :3265, rest_for_group :2887 (1,013), tell_first :2240, tells_on :2287 (802), passes_over :3345 (1,785), passes_over_owing :3360 (1,139), chain_sender :3583 (1,848), waits_for_no_room :3662 (2,067); engine/direct/last_writes.rs: rest_for_room :384 (1,758), write_each_left (2,462), look_at_owed :226 (1,584), count_answers (1,983); reply_lacks_room.rs (2,646).
- Read side by side, two bodies build the same list "for every row of this set: its room as an entry to wait on, or a short look if it has none": sleep_on_what_is_named :3187-3222 and rest_for_room last_writes.rs:398-439. Each has the group's arm, the link's arm and the "not every row could be named, so look again soon" fallback. Three loops go round such a sleep with a deadline of their own: passes_until_room :1875-2030, rest_for_group :2902-2927, and the close's last writes (last_writes.rs up to :188). And sleep_on_what_is_named with read_on_by does what pump_wait (direct.rs, 8,092 of new symbol) does for a step: look which rows are due, put their inputs beside, sleep to the earliest.
- New form: **the put shares the wait and never the step.** pump_wait has two halves: what to sleep on (the rows' inputs, rooms and due times) and the sleep. That half becomes one body that is given a set of rows, what of them counts (input, room or both) and a latest time; the step's wait, a put's wait for room and the close's last writes call it. A put must not run row_step: below it lie control_unit, the sink's event and tell_faces, 784 + 208 + 240 + 2,536 bytes of stack measured in today's ST open, and the program's callbacks would run inside its put. The caller keeps the deadline of its put (spend_at_links' first half) and the verdict.
- The one place that reads inside such a wait today is read_on_by (a build where a wait reads on, wz_reads_on). If its reading cannot be said as "these inputs woke me, the caller's own reader takes them", sleep_on_what_is_named and read_on_by stay: R3.2 is conditional on that, and the low counts nothing of it.
- Deletes: sleep_for_room, sleep_reading_on, sleep_on_what_is_named, read_on_by, rest_for_group, rest_for_room, the loop of passes_until_room, LaterPass/EachPass.
- Estimate. Low: rest_for_room, rest_for_group, sleep_reading_on, and the copies of waits_for_no_room, passes_over, passes_over_owing and chain_sender made one (6,600 MT, 1,600 ST) times 51 %: all of it step R3.1. High: 40 % of gross.
- Could not be established: whether the drop wait (10 ms) and the block wait can share the row's word; they have different clocks (DropWait :320, AskWait :1531).

**Files held elsewhere:** R2.1 to R2.5 edit files the group-step lane holds (group_step.rs, multicast_rx.rs, multicast_dispatch.rs, engine/direct.rs, engine/group.rs), so R2 starts once that lane's step has landed.

### R4. One asking of a history, one body that asks

zenoh-pico, api/advanced_subscriber.c (19,935 in all), the same job by lines:

| lines | body | B |
|---|---|---:|
| 307-406 | the parameters of a query | 1,201 |
| 895-933 (with 935-970) | **one** body issues every query: the first one, one of a numbered source, one of a timestamped source | 737 |
| 749-788 | a reply of any of them | 301 |
| 796-853, 855-883 | the end of a query: three short arms by kind | 2,114 |
| 1000-1132 | the periodic query | 1,301 |
| | asks and their ends | 5,654 |

wz, crates/wz-ext-pubsub/src/advanced_subscriber: host.rs 24,696 and state.rs 4,923 after what is inlined into other bodies was given to those (12,386 with it). wz asks more than zenoh-pico does (again after a loss, a node by name, a silent node, an owed get, counts of what never came), and that stays. What stands twice:

- **In the state**: the asking "of every source" and the asking "of one source" are the same record kept twice under other names: every_attempt / every_by / global_pending_queries / unheard.BRINGS / WATCHED in State, and attempt / owed_by + silent_by / pending_queries / went.BRINGS / owed in SourceState. So every step has two bodies or two halves: note_asking state.rs:6431 and note_asking_every :6468; takes_end :6521, first half :6542-6565 and second half :6573-6603; asks_silent :6661 with next_owed's Answer arm :7321-7340, and silent_every :6625; asks_holed :6978 (three arms that do attempt.over(), pending = 1, attempt.left()). The link's asking (host/links.rs, Finish::Link) is a third one.
- **In the host**: "decide what, note it, issue it, if refused owe it, end the asking" is written out in ask_recovery host.rs:2796 (2,333), ask_history :2128 (2,614), ask_again :2353 with asks_begun :2374 (1,902), ask_opening :2498 (877), ask_node :2902, ask_silent :3036, ask_unasked :3069 (779), ask_node_unasked :3095, ask_holed :3298 (917), ask_detected :2691, ask_rests :3659 (1,075), pay_recoveries :2939 (3,600), pay_history :2311, and inside walk_late_publisher :2611 and admit_first :2740.
- New form: one record Asking {attempt, out, until, silent, owes, brought} that State holds for "every" and each SourceState for itself (and the link's gate for its own); the state answers one question, next_ask(now, room) -> Ask {on, from, within} | Over(tag) | none; the host has one body that issues an Ask and tells the state how it went, and one loop over next_ask at the end of walk_machine :3493. Deletes the bodies named in both lists except ask_history, which becomes the one issuer.
- RAM: the fields are the same, held by the same two owners; the record must not grow SourceState (a size test on SourceState before and after).
- Estimate. High 12,000: the host bodies that only wrap (15,000) become about 5,000, the twice kept state about 2,000. Low 3,000: note 1's figure for the host half alone, which is also 25 % of the high.
- ADV-1, ADV-2, ADV-3 and ADV-K1 are landed: this is a new row, not theirs. left-advanced has no estimate and no list of bodies; this row can take its place for the asking.

**Closed.** The record was built (adv-one-asking-1 and -2) and measured ship -64, api +16 B against the
estimate above of 3,000 to 12,000; RAM +0. The host's one issuer is not built: read side by side, the
history's get and the recovery's share their start alone, so one body would keep both arms. The sums
of section 0 that count this replacement are to be read less its estimate.

### R5. One leg of a put, one loop of its passes

- zenoh-pico: _z_write (523), makes the message and hands it to that send once. A put has no legs, no promise and no retry there.
- wz, engine/push/put.rs. Four bodies send one leg and differ in what they ask of it (try, spend, offer, promise, use a promise): PassLeg::send :759 (1,666, through leg_settled :5558), OfferedLeg::send :830 (759), the closure of promise_faces :6204 (2,344), the closure of send_under_promises :6254 (1,602). Each again reads the link, asks passes_over, settles the report and marks "no room". Four loops run the passes: until_room, retry_on_faces :5864 (1,521), atomic::passes under atomic_on_faces :5989 with chains_to_their_end :6294, nodes_on_faces :6358 (3,046). put_asking_more :4700 (2,656) chooses among them.
- New form: one leg with the question as a value (FaceSend, wz-session-core/src/face_send.rs:213, has the first two already), one loop (R3's), the retry's pause and the "all or none" as ends of that loop.
- Deletes: OfferedLeg, the two closures, retry_on_faces' loop, atomic_on_faces' loop, chains_to_their_end, legs_until_room :5445 (1,329). (legs_beside_groups :5328 goes with R2.)
- Estimate: high, one third of gross; low, the duplicated leg sends only (4,000 MT, 2,000 ST less what comes back) at 51 %.
- Not in it: take_put :4380 (2,541) and the prepared put stay as they are; they are the fast path.

### R6. One reader (MT only; row one-read, extended)

- zenoh-pico: transport/unicast/read.c (2,543): one task; :153-196 waits once for all peers, :39-80 (334) decodes what came message by message, a failed peer is dropped; lease.c (1,446) is a second timer. The executor under it is runtime/executor.c 3,384 (next future 63-104, spin 106-151) and background_executor.c 3,894.
- wz, read line by line: row_turn is called by three walks in the delivered form, step_lent direct.rs:17206, the seat's pump (row walk at :18550-18600) and turn_sorted :19608 (one_face_turn :19155 is only in a build that neither listens nor joins groups), and two more walks choose the rows that step_lent is given: lead :16926 under lead_read :16822, and an owner's own_pass :18022. These five repeat around the one call: which rows are due, the group's branch (:16990-17015, :18070-18137, and in row_turn :22360), take the row's slot, re-read the clock if something ran, hand what waited, tell who goes on.
- What can go without changing a promise: the three group branches (with R2), turn_sorted (its rows are due rows), own_pass's own judging of a face (:18138-18185 repeats claim_owed :17188 and row_due_us), and the two further kinds of path task, lease and dispatch (path_tasks.rs:1152, path_tasks/dispatch.rs:264), as two values of one task kind beside run_path (path_tasks/reads.rs:197). 
- Goes: turn_sorted direct.rs:19608, own_pass :18022 (5,463) down to the choice of its rows, the loops of run_lease path_tasks.rs:1152 and run_dispatch path_tasks/dispatch.rs:264 inside run_task :1135 (10,223 with all three inlined), and the parts of PathTaskTable::made :448 (4,370) that make each kind apart.
- Stays, because it is the promise of concurrent-reads: run_owner owners.rs:2313 (12,238 with what is inlined), give :2150 (2,516), reclaim :2781 (2,330), shed :2663 (2,035), open_owners :2180 (1,974), give_owner direct.rs:17494, lead :16926, LentSet and ReturnedRows leader_seat.rs:39 and 126.
- "One loop over row_step instead of the five" is therefore right as a direction and is the row one-read, but it is not worth what the 61,773 B of readers suggest: most of them is who may read which link (owners, leaders, handing back), because concurrent-reads promises that reads of several threads come to different links. one-drive-3b is landed; one-read's own figures (6,500 - 16,100) are for the smaller images, which have no owners.
- Estimate for the delivered form: 3,000 - 12,000 MT. ST: **0**: it has the one loop already.

### R7. One statement of a setting

- zenoh-pico: protocol/config.c, one table of key and text, 2,101.
- wz states a config by three ways that end at the same members: the C calls, the JSON document (read_document_text 4,284, read_document 4,023, DocumentKeys::written config_members.rs:1470 4,248, Walk::read_one 2,407, read_value 1,929, whole_part 1,700) and since 0.3.0 the open table (open_table/state.rs: state_config :82 2,342, state_row :151 1,937, state_path 1,285, state_group 675, state_link 397, settings_of 562; values.rs Values::of 1,031; door.rs:177 state_device 989).
- New form: the document's reader turns a member into the table's (part, member, value) and calls the same state_row; the document's own statements go: write_document config_policy.rs:2050-2095 (6,727, with listen_set config_members.rs:1380, 2,400) and the per-member half of DocumentKeys::written config_members.rs:1470. The document's reader stays: read_document_text config_policy.rs:1509, read_document config_members.rs:1905, Walk::read_one :1789, read_value :1972, whole_part :1852.
- The document's family shrank since 0.2.0 (-5,718 to -5,770 outside the table), so this pays only for the table's 11,700. Estimate 0 - 5,000. Could not be established: whether the document's error texts (which name the member's place in the text) survive one shared writer, and which of write_document's members have no row in the table; if either fails, this replacement is void.

**Closed, unbuilt.** The condition of the line above holds: `write_document` has no row in the table.
Both ways end in one insert (`ConfigState::insert_each`) and `state_row` writes no key but the limits'.
What `write_document` and `listen_set` do is resolve the document's own form: a list chosen by mode, a
listen entry's binds made shares, groups listed beside. A table carries that resolved already.

### R8. The data cells: closures lent as address and call

- A borrowed closure passed as `&mut dyn FnMut` links a method table for each closure made one. zenoh-pico passes a function pointer and a context, two words and no table.
- New form: the engine's borrowed closures are `thin_fn_mut!` callbacks (wz-session-core/src/thin_call.rs): what a refused declaration takes back, the long-key hand, the place of a query's answer, the input store's read. A face bit is written by one body that takes its new value, where two bodies were picked between through a table.
- Deletes: the method tables of those closures and `get_legs::set_bit` / `clear_bit`. Bytes: data and relocated constants only; no RAM.

### Candidates looked at that give nothing for this target

| candidate | fact |
|---|---|
| one locator reader | no growth (26,585 against 26,557). docs/size/steps/conn-one-reader.md estimated 1,000 - 2,902 and measured 288. The group's own reading is in R2. |
| DTLS on the plain datagram port | already so: DtlsPort implements DatagramSocket over the udp port (stream_link/datagram.rs:924-1508, docs/design/dtls-one-engine.md). 27,544 today against 31,491: it shrank. |
| listen code only where a session may listen | the listener is a type of the stack (NoListener exists, wrapped by either_links.rs:1012-1017), and one shared library is linked once for every session it may open. It saves only as a build switch. Gross 49,653 / 44,027, **0 for the delivered form**, which listens. |
| the same function twice under one name | at most 2,678 (note 1). |
| unwind tables, "s" for the ABI crate, #[cold] | note 1: not .text, refused for speed, 0. |

## 3. Steps in landing order

Each is one landing with its tests green and deletes what it replaces in the same landing. Before R2.1 and R4.1: write down SourceState's and the group row's size, the stack of put, get and open, and the instruction counts of the steady and the first put and get, ST and MT.

| step | does | deletes in that landing | risk, and what must not move |
|---|---|---|---|
| R1 | the delivered form without the tool, with the host library (ruling in R1 above) | nothing in the tree; two exports of the form | none at run time |
| R2.1 | the receive: a group's row has the link's record; the peer by the source address | StepReads, read_one, walk_group_kept, keep_unmet, sweep_group_kept, RejoinPair, session_duties | the unicast receive must not pay: the peer's choice stands behind the row's kind, which row_turn has read already. Largest step; build it once for its bytes before the rest is planned. RAM: the group's row 11,424 -> at most 10,968 |
| R2.2 | the turn and the life | step_group, group_step, group_turn, groups_again, GroupStep, GroupPump, the group's branches at direct.rs:16990, 18070, 22360 | the wait inside the group's receive goes to the session's wait; a quiet group session must not wake more often |
| R2.3 | the send: a group is a leg | GroupTx, put_on_group_rows, laid_on_group, pay_group, own_sends, legs_beside_groups, publish_kept_to_groups | cost of repeated pushes: a put to links alone must keep its fast path (take_put returns before the legs); one more row kind in the legs' walk |
| R2.4 | declarations and answers | tell_group and its kin, LendTx, StageReplies, GroupNotes, MemberAnswer | a member's Interest answered in parts must become the link's owed answer, or a large table no longer fits a frame |
| R2.5 | open and locator | settle_groups, make_groups, join_group, GroupPlace, GroupRows, parse_group_locator's reading | the stack of z_open: the locator's reading is its deepest point today (688 B in one frame); do not add a frame above it. The stack pointer goes lower elsewhere (4,416): open_links, pump 304, row_step 784, control_unit 208, the sink's event 240, tell_faces 2,536. R2.4 and R2.5 send a group through that chain too: measure both |
| R3.1 | one builder of what a wait sleeps on, one loop with the deadline as a value | rest_for_room, rest_for_group, sleep_reading_on | none expected on the fast path |
| R3.2 (conditional) | a put's wait is the step's wait with its own rows and end; it never steps | sleep_on_what_is_named, read_on_by, the sleep in passes_until_room's loop | **the largest speed risk**: a repeated push under load passes here; passes_over's first test must stay inline, its rest out of line costs a few instructions per leg and only where a line stands. Stack of a blocking put: it gains the shared wait's frame; measure pump_wait's frame first and do not start if a put's deepest point grows |
| R4.1 | one Asking record in the state | note_asking_every, silent_every, takes_end's two halves | no speed path. The simulated-peer tests of lost answers and of silent nodes are the judge; RAM: SourceState not larger |
| R4.2 | one issuer in the host | the bodies of R4's second list | order of ask, note and end must be kept per case: each of the bodies was a repair |
| R5 | one leg, one loop | OfferedLeg, two closures, the loops of retry, all-or-none and by-nodes | promise and retry are options; the plain put must not get the question as a run-time test before its first write |
| R6.1 | lease and dispatch as kinds of one path task | their loops and the table's parts for them | MT only. The number of threads and their names are promises of the document: unchanged |
| R6.2 | an owner steps through the same claim | own_pass's judging, turn_sorted | wake-ups per message with several readers |
| R7 | one statement of a setting | the document's per-member writes | the texts of refusals |

Order: R1 waits for the host library. Then what shrinks ST as well (R2, R3, R4). R3.2 after R2.3, so that the wait is written once without the group's arm. R5 after R3.2, because its loop is R3's. R6 last of the large ones: it gives ST nothing and is smaller once the group's branches are gone. R4 and R7 touch no file of the others and can run beside them.

A step that grows an image for a time may land; no old path may stay beside the new one at the end of a replacement; it is judged when the replacement is complete.

## 4. The growth no replacement covers (85,462 MT, 64,329 ST)

Net by source file, MT / ST, innermost body, outside all sets (by file they grew 139,179 / 114,902 and shrank 53,717 / 50,573): engine/direct.rs +20,545 / +3,546 · engine.rs +3,816 / +6,187 · session_tables.rs +4,365 / +3,761 · padding +3,976 / +3,531 · query_rows.rs +3,748 / +3,722 · session_actions.rs +3,702 / +3,502 · registry.rs +3,623 / +2,912 · direct/beats.rs +3,259 / +3,069 · replies.rs +3,121 / +1,270 · replay.rs +2,969 / +4,211 · shared_key_ids.rs +2,943 / +2,944 · key_catalogue.rs +2,867 both · liveliness_subscriber.rs +2,772 / +2,764 · direct/left.rs +2,676 / 0 · config_policy/table.rs +2,480 both · link_settings.rs +2,345 / +2,337 · thin_call.rs +2,174 / +2,220 · send_wait.rs of the C layer +2,076 / +1,553 · the rest under 2,100 each.

A list by function misleads, because many bodies were only renamed or split. Checked pairs, with closures and type arguments folded into their function:

| looks new | was | net MT / ST |
|---|---|---:|
| pump_wait +9,376 / +8,783 | seat_wait -6,970 / -6,266, pump -1,527 / -1,282 | +879 / +1,235 |
| issue_order's closures +6,017 / +5,748 | other closures of it -4,629 / -4,455, itself -2,022 / -2,186 | -634 / -893 |
| name_entity +3,715 | name_token -3,371 | +344 |
| hand_tokens, hand_token, hand_gone_tokens +4,622 / +3,409 | hand_lost_, hand_own_, hand_known_tokens -3,210 / -3,616 | +1,412 / -207 |
| admit_reply_placed +1,682 / +1,103 | admit_reply_of -1,446 / -949 | +236 / +154 |
| KeyIds::new, refusal_of +3,132 / +3,130 | of_given, zext_config_set_key_ids -2,803 / -2,796 | +329 / +334 |
| take_gone +1,335 | mark_member_unheard -1,317 | +18 |
| DeclareView read by lend_view +2,768 / +2,806 | DeclareView::read_into_with -2,058 | +710 / +748 |
| take_put, put_of_a_run, publish_kept_to_faces +4,883 / +4,831 | put_on_faces, put_to_come_again, publish_kept, put_to_link -7,218 / -7,313 | not grown |
| plan_decided, declare_row_ruled (MT +11,668) | decided_apart, declare_row, DirectSink::declare -9,713 | about +1,950 MT; in ST not grown |

Bodies for which I found no partner, so new by this check: tell_planes 2,773, the legs told at a get's end (tell_legs 1,781), FinalHolds::join_ends +1,732, the closed key set (is_met_by 1,476, try_new 816, key_of_message 573, less 815 in its C call), beats.rs 3,259, left.rs (MT), told_declared 955, EndpointOwn::keep 1,474, zext_session_send_wait 1,114, StatementsOf::state_path 1,552.

Searched for a second body beside them: the closed key set and a link's key ids (two things: a build-time set, and a link's numbers), and by name for copies of one function (note 1's 2,678). Not compared body by body: everything else in this section. Rows that own these places: ONE-query (query_rows.rs, replies.rs, thin_call.rs), ONE-interest and ONE-decl-body (registry.rs, replay.rs, liveliness_subscriber.rs), ONE-put, ONE-link.

### 4.1 Which commits the growth came with

An estimate, not a measurement: nothing was built commit by commit. Each file's growth (MT) was
shared among the commits between 92d19565c3 and e5d8832c679 in proportion to the code lines each one
is blamed for (comments, blanks and inline test modules left out). Blame credits the last commit to
touch a line, so a refactor that moved a repair's code takes its share. A subject that begins `fix`
is counted as a repair; that is a proxy, and the shares of single commits are rough. ST was not
attributed.

The 85,462 B above is net: files grew by 139,179 and others shrank by 53,717. The files below are
growing ones and hold 67,307 of the 139,179, 48 %. The other 71,872 were not read: thin_call.rs 2,174
(3 added lines, so its growth is copies of code written elsewhere), padding 3,976, and 65,722 in
files under 2,100 B each. The shares below are of what was read; against all the growth the `fix`
commits' 43,143 is 31 %, and neither figure is a share of the net.

| file (MT B) | growth | `fix` commits | other |
|---|---:|---:|---:|
| engine/direct.rs | 20,545 | 15,606 | 4,939 |
| session_tables.rs | 4,365 | 3,366 | 999 |
| engine.rs | 3,816 | 2,558 | 1,258 |
| query_rows.rs | 3,748 | 3,748 | 0 |
| session_actions.rs | 3,702 | 2,779 | 923 |
| registry.rs | 3,623 | 1,618 | 2,005 |
| direct/beats.rs | 3,259 | 3,242 | 17 |
| replies.rs | 3,121 | 1,743 | 1,378 |
| replay.rs | 2,969 | 1,266 | 1,703 |
| shared_key_ids.rs | 2,943 | 1,223 | 1,720 |
| key_catalogue.rs | 2,867 | 462 | 2,405 |
| liveliness_subscriber.rs | 2,772 | 2,083 | 689 |
| direct/left.rs | 2,676 | 2,615 | 61 |
| config_policy/table.rs | 2,480 | 26 | 2,454 |
| link_settings.rs (both crates) | 2,345 | 672 | 1,673 |
| send_wait.rs (C layer) | 2,076 | 136 | 1,940 |
| **sum** | **67,307** | **43,143 (64 %)** | **24,164** |

Other than `fix`: features 11,644, refactorings 11,532, tests, merges and chores 986. The largest
shares of `fix` commits that repair behaviour, with the defect as each commit's message states it:

| B | commit | defect |
|---:|---|---|
| 3,042 | a04b56c313 | two sessions that asked each other for mixed answers both stopped |
| 2,912 | 56c8bd1412 | a link told of room lost its turn where another took the room first |
| 2,527 | a92d0f1974 | a heartbeat a full link had no room for is owed, not dropped |
| 2,227 | 6a10ff8ae5 | a peer's key longer than a row was not handed whole |
| 955 | 3221b51f56 | a link's messages were handed out of the order they were sent in |
| 823 | 8da0a2b8ef | a droppable put whose place another holds |
| 694 | 3856fb2418 | known tokens left beside a get's running call |
| 682 | 8cf0e07157 | a list's numbers read under whatever form names the keys |
| 601 | 3d24d91b09 | what became of a put that waited for a window's room |
| 583 | 628bba7613 | a wait for room holds the links it names |
| 576 | d5ffd3d2a1 | the closed key set asked of what a peer declares |
| 533 | 7ee1dc5951 | a get ends naming the legs it was never asked |
| 455 | 9a56d152fa | a new link is told the tokens before any put |

Large `fix` shares that are not defects of behaviour, and would not be covered by a ruling about
defects: 706 (b9aa071082) keeps refused replies in one table and takes 312 B from another, a change of
memory; 668 (2c82136416) stops a search of every key for each token of a get, a change of speed; 545
(bb933e95f4) changes the widths of a link's settings in the ABI.

The largest shares that are not `fix`: the table of constant bytes a session opens from (2,585), how
far what was sent got (1,845), the closed key set in thirty-two bits (1,654), a link peer's word read
once (1,124), each member of a link's statement numbered (1,039).

## 5. ABI (major 2 is open)

- **Changes it: R1 only** (when it lands with the host library). zext_open_table_from_config and zext_open_table_to_text leave the exports, capability 202 "open-table-tool" reads off, the header loses two declarations. 0.2.0 never had them, so no released program breaks; it must happen before 0.3.0 is released, or they are a promise.
- R2 to R7 change no export, no struct and no value of the document, as designed. Three places where a step could do so by accident: R3.2 (what a put answers when its wait ends), R4 (the counts a program reads of what never came), R7 (texts of refusals).

## 6. Decisions that are the owner's, with their size (R1 is ruled and stays in the sums)

| decision | bytes |
|---|---|
| R1: the open table's tool out of the delivered form, which switched it on | 22,464 MT, 22,400 ST (in the sums; section 0 gives them without it too) |
| the delivered form without the open table itself, not only its tool | about 11,700 to 14,200 more, both builds |
| all of the other four switches 0.2.0 did not have (send-wait, group-interface-auto, lost-declarations-asked, and the open table of the line above): off | 39,632 MT, 37,440 ST together, measured at 1a9209fc63bd as all five off (62,096 / 59,840) less the tool; overlaps R2, R3 and all of R7 |
| concurrent-reads no longer promises that threads read different links | gross 61,773 MT; one loop must stay; net not estimated. ST 0 |
| a delivered form that does not listen | gross 49,653 MT, 44,027 ST |

## 7. Register rows

deploy/size-steps/register/<id>.toml. The design path in them is this note's place in the core's docs, if the core takes it. New rows have status not-started. `estimate` is left out of every new row: in these files it is image bytes, and a tool would add library .text to them. The library figures stand in the comments, and the estimate is filled when the first step is measured on the images. The register's gate must be run by the coordinator after the edit.

R1 gets no core row: it is a line of the delivered form's feature list and deletes no body of the tree.

ONE-group.toml: the row exists. Keep title, families, cases and estimate (image bytes); add the comment, and **replace** its `deletes` line by this one:
~~~toml
# Library .text of the delivered form (size-030-structural.md R2): gross MT 116,110, ST 103,884;
# net MT 22,700 to 49,100, ST 20,300 to 44,000, estimated, not built.
# The member's life stays: meet_join_seated, hear_shown, depart and sweep_one judge what zenoh-pico's
# JOIN does not, so meet_join_seated leaves the deletes below.
deletes = ["GroupStep", "GroupPump", "GroupRows", "GroupPlace", "GroupTx", "GroupNotes", "StepReads::take", "read_one", "walk_group_kept", "keep_unmet", "RejoinPair", "Session::step_group", "Session::groups_again", "Session::settle_groups", "Session::put_on_group_rows", "Session::laid_on_group", "Session::publish_kept_to_groups", "Session::legs_beside_groups", "LendTx", "StageReplies", "MemberAnswer", "Replays::note_on_groups", "Replays::tell_groups", "DirectSink::retract_member", "Session::next_group_member"]
~~~

room-wait-row.toml
~~~toml
title = "a put's wait for room is the step's wait: one list of what it sleeps on; it never steps"
design = "docs/size/steps/size-030-structural.md"
section = "R3"
status = "not-started"
families = ["publish-tx", "read-turn"]
cases = ["pico-api-coop-nostd", "pico-peer-coop"]
owner = ""
# Library .text of the delivered form: gross MT 41,359, ST 28,575; net MT 3,400 to 16,500, ST 800
# to 11,400, estimated, not built. A put shares the wait and never the step. Conditional (R3.2):
# sleep_for_room, sleep_on_what_is_named, read_on_by.
deletes = ["Session::sleep_for_room", "Session::sleep_reading_on", "Session::sleep_on_what_is_named", "Session::read_on_by", "Session::rest_for_group", "Session::rest_for_room", "LaterPass", "EachPass"]
after = ["ONE-group"]
~~~

adv-one-asking.toml
~~~toml
title = "one asking of a history: one record for every source and for one, one body that issues it"
design = "docs/size/steps/size-030-structural.md"
section = "R4"
status = "not-started"
families = ["advanced"]
cases = ["*"]
owner = ""
# Library .text of the delivered form: gross MT 29,619, ST 29,633; net 3,000 to 12,000 in both,
# estimated, not built. ADV-1, ADV-2, ADV-3 and ADV-K1 are landed
# and are not this. SourceState must not grow.
deletes = ["State::note_asking_every", "State::silent_every", "State::asks_silent", "ask_again", "asks_begun", "ask_opening", "ask_node", "ask_silent", "ask_unasked", "ask_node_unasked", "ask_holed", "ask_detected", "ask_rests", "ask_recovery", "pay_history"]
~~~

put-one-leg.toml
~~~toml
title = "one leg of a put: what it asks of the link is a value, and one loop runs the passes"
design = "docs/size/steps/size-030-structural.md"
section = "R5"
status = "not-started"
families = ["publish-tx"]
cases = ["pico-api-coop-nostd"]
owner = ""
# Library .text of the delivered form: gross MT 23,462, ST 18,359; net MT 2,000 to 8,000, ST 1,000
# to 6,100, estimated, not built. take_put and the prepared put stay.
deletes = ["OfferedLeg", "Session::retry_on_faces", "Session::atomic_on_faces", "Session::chains_to_their_end", "Session::send_under_promises", "Session::legs_until_room"]
after = ["room-wait-row"]
~~~

one-read.toml: the row exists. Add:
~~~toml
# The delivered form with threads (size-030-structural.md R6): the readers are 61,773 B of library
# .text and the path tasks 20,758; net 3,000 to 12,000, MT only. Most of the readers is who may read
# which link, which concurrent-reads promises; it stays unless the owner takes the promise back.
# Its deletes there, beside the ones above: Session::turn_sorted, the group's branch and the face's
# judging in Session::own_pass, the loops of a path's lease and dispatch tasks.
~~~

one-setting.toml
~~~toml
title = "one statement of a setting: the document's member is the table's row"
design = "docs/size/steps/size-030-structural.md"
section = "R7"
status = "not-started"
families = ["open-close"]
cases = ["*"]
owner = ""
# Library .text of the delivered form: net 0 to 5,000 in both builds, estimated. Void if the
# document's refusal texts do not survive one writer.
deletes = ["write_document", "DocumentKeys::listen_set"]
~~~

## 8. What this corrects in note 1, and what is not known

- Note 1 names R3 (history) "at most 3,000". That is the host's half; the state keeps the same asking twice as well.
- Note 1 counts the room wait by moved bodies (+2,269). The wait, the last writes and the answer's wait together are 41,359 / 28,575 and grew by 5,465 / 5,922.
- Note 1 leaves the group's send, sockets and "not separated" (18,763) without a body to delete. The send's bodies are in R2's third line; the sockets stay.
- Note 1's "at most about 29,000" is the image's view without the send, the threads and the put's legs. The numbers here are another measure (library .text) and replace it for the library only.
- The register's image estimates (82 open rows of 400 or more: 120,829 to 258,312 in sum) were not added, not converted and not checked against the library.
- Not established: every item marked so above; Windows (the DLL's sizes of these sets were not taken); whether defects are repaired twice by two bodies of section 4; and no replacement was built, so every "net" but R1's is a judgment from the source.
