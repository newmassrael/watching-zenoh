# A dropped message is answered as dropped, not as sent

Status: design, not implemented (2026-12-10). Follows the send-lock form's get fix on branch
`nr-tests-1209b` (a get's request written after the take, waiting for room as a put does). Stage
order decided with the coordinator: this comes after that fix, the compile fix of the send-lock
form's tests and the attribution of the whole-node silence (section 5).

## 1. The defect

A message the transmit side drops for congestion is answered to its sender as sent. In
`crates/wz-session-core/src/session_actions.rs`, the arm of the dispatch that meets
`Pushed::NotTaken` or `PushOutcome::Congested | PushOutcome::Held` counts the congestion drop
and, for a droppable message (or a blocking one whose expiry is not kept), ends in
`Ok(Dispatched::Sent)` with the comment "Answered as sent and on no wire". Every reader above it
sees a message that left.

What that costs, seen on the cooperative engine:

1. A get made with `QueryOptions::get()` carries `QosLevel::DEFAULT`
   (`crates/wz-session-core/src/sample.rs`, congestion `Drop`). When its link has no room the
   request is dropped, the get answers `Ok(1)` (one leg asked), the peer never receives it, and
   the get waits out its whole timeout for a Final that cannot come. Found while writing
   `tests::congestion::stalled_link::a_get_waits_for_its_links_room_with_the_session_free`,
   which therefore asks with `CongestionControl::Block`.
2. A reader's answers (replies, the query's Final) took the same arm before the reader kept them
   owed (`f3c9d6a6fd`); any other send that ends there is lost with nothing told.

## 2. What the originals do

- zenoh 1.10.2 treats a droppable message that found no room as delivered from the caller's
  side and closes the transport only for one that may not be dropped
  (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if !pushed && !msg.is_droppable() {`).
  Its request default is blocking, not droppable
  (`commons/zenoh-protocol/src/core/mod.rs` @ `pub const DEFAULT_REQUEST: Self = Self::Block;`).
- zenoh-pico returns the refusal to the sender: a send that may drop takes the transmit mutex
  without waiting and returns its error when it cannot
  (`src/transport/common/tx.c` @ `_Z_INFO("Dropping zenoh message because of congestion control");`).
  Its request default is blocking too
  (`include/zenoh-pico/api/constants.h` @ `return Z_CONGESTION_CONTROL_BLOCK;`).

So the two presets answer a drop differently, and neither drops a request by default. wz must
know that a drop happened to answer as either preset does; today the core erases it.

## 3. The change, in stages

Each stage lands with its red test first.

1. **`Dispatched::Dropped`.** The congestion arm returns `Dropped` where it now returns
   `Sent` (the counts it makes stay where they are). `Dispatched` is private to the core; at
   `07d7f49e1f` the file names it 62 times, 19 of them `Dispatched::Sent`
   (`grep -c`), the match arms that map it to `Probed`, `Unsent` and `UnsentShared` among
   them. Every reader gets an explicit `Dropped` arm; none folds it into `Sent` by a wildcard.
   Red test: a droppable put on a link with no room, read through the typed sender, answers a
   drop.
2. **The answers above the core.** The public senders carry the drop out (`Unsent::Dropped`,
   `Probed::Dropped`); the cooperative engine's leg bookkeeping (`SendTo::told`) counts a
   dropped leg as not asked, so a get whose every leg was dropped ends by its Final at once
   instead of waiting its timeout. Each preset maps the drop to its original's answer: the
   zenoh-c preset answers a put as done, the pico preset returns the error pico returns. Red
   tests: one per preset door (put, get) on a link with no room.
3. **The request default.** `QueryOptions::get()` takes the request default of both originals,
   blocking. Red test: a get made with the default options on a link with no room reaches its
   peer once room returns. This stage changes what an existing caller gets, so it is its own
   commit with its own ledger note.

## 4. What is not changed

- A probe (`RoomAsk::Tries`) still answers `NoRoom` and keeps the message the caller's; a
  drop is only what a send that gave up decides.
- The close of a link whose blocking message expired stays as it is.

## 5. Open beside this: a whole-node silence in `coop_sends_overlap`

`files::coop_sends_overlap::sends_that_overlap_on_a_sessions_faces_each_reach_their_peer`
(`crates/wz-capi-pico`) fails now and then at its listener-silence assertion
(`LINK_SILENCE`, 1 s): every node hears nothing from every sender for 1.3 to 3.2 s at once.
Counted runs: the build with `face-send-places` 1 of 20 (1.4 s), 1 of 8 (3.2 s) and a put
answering -100 in another 1 of 6; the nightly feature list (send-lock form) 1 in 40, in two
loops of 20 on the get fix above. The silence is not the `face-send-places` form's alone, and its
cause is not attributed.

The diagnosis prepared for it: a test-side line printed while a sender has been silent for
800 ms, and a watcher in the same run that, on that line, records each thread's state, run-queue
wait and wait channel twice 100 ms apart and stops the test under `gdb` to print every thread's
stack. Whether threads are parked (a lock or room wait in wz) or runnable and not run (the host)
decides the attribution. The watcher waits on the run in a loop, which this lane's guard refuses;
it runs when the owner allows it.
