# A batch kept open while its link is backed up

Status: design, 2026-12-14, before code. The direction the coordinator chose for stall kind B of the
two-thread blocking-put measurement (the peer's receive buffer overflows). It builds on the one-step
put of `put-rest-size-1214` (7ef31999d2, not on main yet), which changes the same place.

## 1. What was measured

The harness is `seg_measure` on the branches `seg-measure-old` (7561974d6e, on 10fe5b804e, before
282a4e313a) and `seg-measure-new` (56ea80bb2d, on d0ab647468, after it); it is a temporary test and
never lands. Two threads make blocking 900-byte puts over loopback TCP to a peer whose subscriber is
paused for 1.5 s and then let go; the link is sampled every 4 ms for 3 s. The listener asks for
segments of 1448 bytes (`TCP_MAXSEG`), the sessions take zenoh's limits
(`wz-session-core/limits-zenoh`), and the batch is 65535 (the C library's preset) or 1024 (the tests'
own parameters), one round each in turn, 30 rounds each, release build, both trees on one machine.

The criteria were written before the first run (the harness header): a span is 20 ms in which the
publisher's stack holds a megabyte or more, the peer's queue is empty and nothing is heard; kind A is
a window under one segment with nothing in flight; kind B is a drop at the peer or a resend in the
span or the 400 ms before it. Two trees differ in B when Fisher's exact test gives p < 0.05. "Each put
leaves in a segment of its own" holds when bytes per segment are under 1.2 puts (1109 bytes); "a
blocked link makes those segments" holds when half or more of the sampled small writes found bytes
unsent before them.

| | old, 65535 | new, 65535 | old, 1024 | new, 1024 |
|---|---|---|---|---|
| rounds with B | 1 of 30 | 12 of 30 | 6 of 30 | 10 of 30 |
| puts heard, thousand per s (mean) | 50 | 93 | 48 | 116 |
| bytes per segment, rounds without B | 953 | 949 | 1021 | 1094 |
| small writes with nothing unsent before them | 92 % | 92 % | 74 % | 57 % |
| bytes per read at the peer | 6,564 | 5,065 | 923 | 923 |
| rounds in which the peer dropped | 30 | 30 | 30 | 29 |

Readings:

1. The peer drops in 119 of 120 rounds; a span of kind B is the drop that collapses the sender's
   window to two segments (2,944 bytes, slow-start threshold 2,872) and leaves it waiting on the
   retransmit timer: stalls of 40 to 656 ms. No round showed kind A at 1448-byte segments.
2. Each put leaves in a segment of its own while the link is open (949 to 1,094 bytes per segment).
3. Most small writes find nothing unsent before them (57 to 92 %): by the criterion set before the
   run, a blocked link does not make those segments, and a batch held only while the link is blocked
   would not make the segments of an open link fewer.
4. In the 50 to 110 ms before each span the share of open writes falls to 2 to 33 %, segments grow to
   1,191 to 1,404 bytes (the stack joins what it holds unsent), the peer's unread bytes grow to 2.3 to
   4.2 MB and its drops begin. The publisher's stack then holds 2.5 to 4.2 MB, most often 4.13 MB.
5. The peer reads one batch unit a read once it holds part of one: a link of the accept pool reads no
   further than the end of that unit (`StreamFlow::room_end`,
   `crates/wz-runtime-coop/src/stream_link.rs` 2525-2560). With a batch of one put that is one read a
   put (923 bytes a read at 1024); at 65535 the reads that start empty take more (5 to 7 messages a
   read on average).
6. The trees: B at 65535 is 12 of 30 on the new tree against 1 of 30 on the old (p = 0.001), and at
   1024 10 against 6 (p = 0.38). The new tree also heard about twice the puts. Within the new tree B
   does not rise with the rate (8, 6 and 8 of 20 rounds in its thirds by rate), so the rate alone does
   not explain it. The two runs were one each, back to back, the old first; a repeat of either was
   refused as a run on content already judged. Whether the new tree makes B more frequent is not
   settled: it needs runs that alternate the trees.

## 2. Why one put a batch feeds the overflow

A batch is the unit of all three costs: one write to the stack, the segments the stack makes of what
it holds, and one read of the peer once it holds part of a unit. While the link is open every put is
a batch of its own, so the peer pays a read a put, and its queue holds segments of under 1.2 puts each.
When the peer falls behind, its queue grows to its buffer's size (6 MB here) faster than the window it
offers closes, and it drops (reading 4; the cost of a small segment in the peer's buffer is a reading,
not measured). A batch of many puts is one write, full segments, and one read for all of them.

The stack's own joining (reading 4) does not reach the peer's reads: the units the peer reads are
still one put each, whatever the segments that carry them.

## 3. The change

### 3.1 The fact: the link is backed up

The link is backed up while its ring owes the stream: a record published and not yet written, or the
rest of one (`TxRegion::owes`, `crates/wz-session-core/src/link/records.rs` 426-434). The writer
learns it where it writes (`StreamFlow::write_owed`, `crates/wz-runtime-coop/src/stream_link.rs`
3069-3110: done once nothing is left, not done when the stream took less) and records it in the link
as one flag. The place reads that flag with one load; no put asks the stack anything, and no system
call is made for it.

### 3.2 Early enough

Alone, the ring owes only once the stack's send buffer is full, 4.13 MB here (reading 4), long after
the peer overflowed. So the link bounds what the stack holds unsent, at one frame of its negotiated
batch. The bound has no setting of its own: it is derived from the batch size, the one source of it.
The link already tells its stream that frame once the session is established
(`StreamLink::shape_tx_queue`, `crates/wz-runtime-coop/src/stream_link.rs` 3844-3848, through
`StreamSocket::set_send_low_water`, 301-308). The TCP stream of the stacks that have it (Linux,
Darwin) answers by setting `TCP_NOTSENT_LOWAT` to that frame (`PosixTcpSocket`,
`crates/wz-runtime-posix/src/stream.rs` 486, which keeps nothing today), so that a write past it is
taken short and the rest stays in the ring, where the next puts join the open batch. It bounds bytes
not yet sent, not bytes in flight, so the throughput of a long path is not bounded by it; that is to
be measured. A stack without it (Windows, lwIP) is backed up once its own send buffer is full: lwIP's
is small, and Windows' is a residue measured on pc3-win once the change is in.

### 3.3 The decision

`PlaceState::written` (`crates/wz-session-core/src/send_place.rs` 2044-2057 on main, 2207-2220 on
`put-rest-size-1214`) sends the batch unless a window holds it. A message that is not express, on a
link that is backed up, leaves the batch open as a window would; the messages after it join it
(`PlaceState::joins`, `append`, `join_put`), and a full batch leaves as it does today when the next
message does not fit. The one-step put is not taken while the link is backed up: `PlaceState::at_rest`
(`send_place.rs` 1986-1995 on `put-rest-size-1214`) answers no, `SendPlace::rest_frame` gives no
frame, and the put goes the general way, where it joins.

### 3.4 Who closes it

No deadline and no timer: the moment the socket has room is the moment to send.

- The link's writer, when `write_owed` has written everything owed, clears the flag, marks a close
  owed on each conduit whose open batch it records (`LinkTx::batch_slots`, as `RingLend::lend`
  records it, `crates/wz-session-core/src/transport_tx/ring_lend.rs` 218-232) and tries that conduit.
  Where it takes the conduit it sends the batch (`PlaceState::send_batch`); the record is already the
  link's, so nothing is copied.
- The conduit's holder, as it lets go, sends a batch whose close is owed, and asks again after it let
  go, so that a writer whose try it refused is answered (as `StreamFlow::owes_write_if_free` leaves
  what is owed to the holder that lets go, `stream_link.rs` 4030-4036).

The invariant: a batch kept open for backlog exists only while its link owes, or while its close is
owed to a holder that will run. A put that joined it with no put after it leaves with the next write
the socket takes.

### 3.5 What does not change

Express messages leave at once. A droppable message that joins an open batch is accepted into memory
the batch already holds, as in a window. Order is kept: the open batch is the ring's last record, and
the ring writes its records in order. The batch window of the API (`batch_start`, `batch_stop`) is
untouched, and a window the caller opened decides as it does now.

### 3.6 Builds

Only a build with a link's ring and a writer apart from the sender has it (a read task beside the
program's calls). The form of one thread and one link, whose send waits in place, compiles none of it:
the nostd, pdef and api images stay at 0. The TCP stream sets its low-water mark only in a build that
has it; in the others its `set_send_low_water` keeps nothing, as today.

## 4. Tests, each red before the change

1. A put that joins a batch kept open on a backed-up link leaves with the next write the socket takes,
   with no put after it: a stream stand-in with its room withheld and then given, the peer hears it.
   Red where nothing closes the batch.
2. Puts made while the link is backed up leave as one batch: the peer reads one unit holding them all.
   CONTROL: on a link that is not backed up each is a unit of its own.
3. An express message on a backed-up link leaves at once.
4. A writer whose try of the conduit is refused has the batch closed by the holder as it lets go: the
   steps of the two threads in that one order, in one thread, as the line's model tests do.
5. A build without it sends as today (the existing tests of `written`).

After the change, `seg_measure` on its tip against its base, the trees alternated: B at 65535 and
1448-byte segments fewer (p < 0.05), and two puts or more a segment and a read in the 100 ms before
where a span was.

## 5. Decided by the coordinator

- The bound of 3.2 is one frame of the negotiated batch, derived from the batch size; no setting of
  its own.
- The runs that alternate the trees, for reading 6, are the coordinator's: old and new on pc2, in the
  order ABBA, 30 rounds each.
- Windows' residue (3.2) is measured on pc3-win once the change is in.
- The code starts once `put-rest-size-1214` has landed.
