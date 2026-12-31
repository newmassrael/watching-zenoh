# The send of a link as one lane

Status: in progress, 2026-12-31. Step 1 is built and not measured; nothing after it is.

The replacement of the link's transmit ring (`link-tx-ring.md`) by one lane per link: a message is put
into the lane without a sequence number, one writer at a time takes the records in order, and what waits
there can be given up, told and counted. The three presets differ by values alone, and the zenoh-pico
preset keeps zenoh-pico's behaviour.

## 1. The rule of the numbers

**A frame takes its sequence number as its link answers that it took it, and nowhere sooner.**

- What was given up before it was sent, for want of room or as its link failed it, had no number: its
  peer is shown no gap for what its sender was told of (RFC 3758, section 4.1: a message abandoned
  before it is numbered never takes a number).
- One place takes a number (`PlaceState::left`, `crates/wz-session-core/src/send_place.rs`), so no way
  out of a push has one to give back, and the numbers of a link are the count of what it took
  (`SessionLinkActions::frames_numbered`).
- The same place says what the peer holds of a chain of fragments: a chain ended whole once its last
  fragment left, not once it was written.

zenoh-pico takes the number before it writes
(`vendor/zenoh-pico/src/transport/common/tx.c` @
`sn = _z_transport_tx_get_sn(ztc, reliability);`), so a write its socket refuses leaves a gap that its
peer passes over: the frames that follow are heard alike. wz's send leaves no gap there.

The protocol, with the aggregate of two links and the parts that hold it, is the model of
`docs/formal/frame-numbers/`.

## 2. What still leaves a gap

In a build whose link's ring holds more than one record (`wz_ring_of_batches` with
`LINK_TX_BATCHES` above 1, and a link of several slots), a hand-over is a publish and not the write. A
record published behind another and dropped while its link lives leaves its number out, as before. The
number moves to the writer with the lane's record (step 2), whose head has the bytes of the widest
number it can come to take: written on the ring of today, that head would be a body step 2 deletes.

## 3. Steps

| step | what | deletes |
|---|---|---|
| 1 | the number taken on the link's answer, in one place | the two takes of a push and the exception of a probe's, `PlaceSn::mint`, `PlaceSn::give_back`, `PlaceState::owe_stop`, `PlaceState::send_empty`, the count of a group's frames beside their numbers (`GroupTx::note_taken`) |
| 2 | the lane: records without a number, one writer | `TxRing`, the lend and the hold of a refused datagram, the kept chain (`BatchLend`, `KeptChain`), the transmit entries of the link's contract |
| 3 | one wait for the lane's room; the answers' share of it; every way to a link through the lane's one door | the waits and the plans that ask a link for room, the stores of answers |
| 4 | a message's time to live, what replaces it, and the wait until what was sent has gone | |
| 5 | the session's shared part, the order of priorities, the kernel's bound | |
| 6 | the ledger of what a peer's program took, with the credit it gives | the count of a peer's progress on the way of a put |
| 7 | the ledger of a group's members | |

The bytes of the bodies that step 2 deletes, beside zenoh-pico's one write, are section 6 of
`link-tx-ring.md`.

## 4. The step built

Step 1 by its proof, each line a test of `send_place::tests` unless it says otherwise:

| case | what holds | test |
|---|---|---|
| a frame a window holds open | its number is the lane's next until it left | `an_open_frame_takes_its_number_as_its_link_takes_it` |
| a frame its link has no room for, or fails | the next frame carries its number | `without_the_hold_a_full_socket_is_waited_on_or_given_up`, `a_failed_or_closed_send_keeps_nothing` |
| a probe's, and a window told at once | as any other | `a_probe_the_socket_has_no_room_for_leaves_whole_when_it_is_offered_again`, `a_told_window_gives_its_batch_back_where_there_is_no_room` |
| the last fragment of a chain, kept and then failed | the peer is told the chain ended short | `a_chain_whose_kept_last_fragment_fails_ends_short` |
| a chain cut behind a kept fragment that then fails | no stop is owed | `a_chain_cut_behind_a_kept_fragment_that_fails_owes_no_stop` |
| two channels' ends told to a link that keeps the first | one behind the other | `the_ends_of_two_chains_cut_short_wait_for_each_other` |
| a JOIN and a KeepAlive while a datagram is kept | each states the number before the datagram's | `a_refused_datagram_is_kept_and_leaves_first`, `a_lanes_last_number_told_ahead_of_a_kept_datagram_is_the_one_before_it` |
| a stream that took no byte for the whole wait | the next frame carries the number | `session_actions::bundle_tests::room_ask` |

## 5. Step 2, its first part: the lane's memory

`crates/wz-session-core/src/send_lane.rs` (`storage-profile`) is the lane as it stands on its own. No link
lays in it yet; the bodies of the table in section 3 go in the commit that turns the links to it.

### 5.1 The shape

- A **store** is one run of bytes taken as the session opens and cut into chunks. A lane is a list of
  them. A **record** lies whole in one chunk: a word, the head its layer and its writer keep, and its
  bytes, with the room for its frame's head in front of them. A message longer than a chunk is several
  records.
- **Laying** goes under the session's one hold, so the messages of two threads lie in one order in every
  lane. The hold gives the record its place; its bytes are written outside it, and its word last.
- **Writing** is one thread's turn. The word that gives it counts who asks: the first has it, the others
  leave their count and go. A turn is given back by one exchange of the count last looked at, which fails
  where another asked since. It is the combining of a lock whose holder does the work of those that find
  it taken (Hendler, Incze, Shavit and Tzafrir, SPAA 2010), with the records themselves as the list.
- A chunk the writer passed goes on a stack by one exchange, and who lays takes the whole stack by one
  (Treiber, 1986). Nothing is taken off it one at a time, so a chunk that comes back between a read and
  its exchange changes nothing.
- A lane written out goes back to the front of its chunk. It moves both ends at once, so who does it has
  the hold and the turn together; a put that finds its lane empty takes the turn anyway.
- Each lane has a floor of chunks of its own, and borrows of the rest by the Dynamic Threshold of Choudhury
  and Hahne (`crates/wz-session-core/src/lent_share.rs`), the one body the receivers' account shares.

A put that finds its lane empty makes four exchanges: the hold's two, the turn taken and given back.

### 5.2 What holds, and what shows it

Each a test of `send_lane::tests`. `schedules` runs two threads under the model checker, in every
schedule and with every store a load may read; `interpreted` is read by the interpreter of the `miri`
lane, which sees the bytes.

| promise | test |
|---|---|
| each record written once, whole, in the order of the hold, whoever writes it, and none left | `schedules::two_threads_leave_no_record_and_change_no_order` |
| no byte of a record reached by both ends at once | `interpreted::two_threads_race_on_no_byte` |
| a writer that goes leaves no record | `who_finds_the_turn_taken_leaves_its_record_to_the_writer`, `schedules::who_asks_as_a_lane_opens_leaves_no_record` |
| the writer comes to no record before it stands | `a_record_not_filled_holds_what_lies_behind_it` |
| a chunk is used from its front while the link takes all it is handed | `a_lane_written_out_goes_back_to_the_front_of_its_chunk` |
| the place of a record is given again once it is passed and not sooner | `what_waits_is_written_in_the_order_it_was_laid`, `a_lane_of_one_chunk_goes_around_it` |
| a refusal says what it waits for | `what_a_lane_never_takes_is_refused_by_name`, `a_lane_whose_writer_is_leaving_is_not_full` |
| no lane takes another's floor | `a_lane_borrows_and_leaves_each_other_its_floor` |
| a lane closed hands over what it held, and its chunks | `a_closed_lane_hands_over_what_it_held` |
| what a writer wrote in a record stays there to its next look | `a_record_keeps_what_its_writer_wrote_in_it` |
