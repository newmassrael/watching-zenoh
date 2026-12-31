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
