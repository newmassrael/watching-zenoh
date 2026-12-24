# A program's transport receives into the session's own place

Status: steps 1 to 4 of section 8 built. A structural replacement: the queue a stream's bytes are
copied into and out of goes, and the bytes are parsed where the program's stack wrote them.

E = estimate, M = measured.

## 1. What stands today

A message over a program's transport is copied twice after the program's own receive:

| copy | where | M, a message |
|---|---|---:|
| the program's buffer to the row's queue | `RxRing::push` | 63 and the bytes |
| the row's queue to the link's buffer | `RxRing::take_into`, called by `AppStreamSocket::try_read` | 79 and the bytes |

1,024 B costs 206 more than 64 B by these two (M). One copy left would still lose the cell by about
130 (E), so the step is finished at none.

## 2. The two functions

```c
/* A place of the session's that the program's stack receives into. */
typedef struct zext_receive_place_t {
  size_t struct_size;  /* sizeof this struct, set by the program */
  uint8_t *data;       /* where to receive; NULL: no place is lent */
  size_t len;          /* the most bytes the stack may write there */
  void *_transport;    /* the library's */
  zext_link_t link;    /* the link the bytes are for: the one it was lent on */
  uint64_t _loan;      /* the library's */
} zext_receive_place_t;

/* Lend the place the next bytes of link are received into. */
z_result_t zext_transport_receive_lend(const zext_loaned_transport_t *transport,
                                       zext_link_t link,
                                       zext_receive_place_t *place);

/* The receive into place ended with its first len bytes: the loan ends,
 * and place is the next one of the link, or names none. */
z_result_t zext_transport_receive_commit(zext_receive_place_t *place,
                                         size_t len);
```

Both are declared under `ZEXT_FEATURE_APP_TRANSPORT_LEND`, the capability `app-transport-lend`,
which selects `app-transport` and is off unless a build names it. The fields leave no padding on
either pointer width.

**`link` is the program's to write before a commit, from the first version on.** `lend` and
`commit` write the link the place was lent on; `commit` finds the loan by `_loan` and reads
`link` as the link the bytes are for. In this version no place is lent for more than one link, so
any other value is refused with `Z_EINVAL`, nothing taken and the loan ended. A version that lends
for a listening socket admits the links accepted on it there, and changes no promise.

`commit` takes no transport: the place names it, so a loan can be ended after the program let go of
its own reference (section 4).

| case | `lend` answers | `commit` answers |
|---|---|---|
| a place, the bytes taken | `Z_OK` | `Z_OK`, and the next place |
| both places of the link hold unread bytes | `ZEXT_ERR_LINK_FULL`; `drained` follows | `Z_OK`, `data` NULL; `drained` follows |
| `len` 0, whatever became of the link | | `Z_OK`, the place given back, `data` NULL and no `drained` |
| `len` over the lent length | | `Z_EINVAL`, nothing taken, the loan ended and the link failed: the stack wrote past the place |
| `link` is not the one lent on | | `Z_EINVAL`, nothing taken, the loan ended |
| a loan of the link is out | `Z_EINVAL`, the loan stands | |
| a place that names no loan (never lent, ended before) | | `Z_EINVAL`; `ZEXT_ERR_NULL` where `data` is NULL |
| the link not up yet | `ZEXT_ERR_LINK_NOT_OPEN` | |
| the link closing or closed | `ZEXT_ERR_LINK_CLOSED` | bytes: `ZEXT_ERR_LINK_CLOSED`, none taken, the loan ended |
| the close of the link returned | `ZEXT_ERR_LINK_UNKNOWN` | bytes: `ZEXT_ERR_LINK_UNKNOWN`, none taken, the loan ended |
| a listener, a datagram link, a group (section 5) | `ZEXT_ERR_LINK_KIND` | |

Every answer of `commit` to a standing loan ends it. `zext_transport_received` on a link with a
loan out is refused with `Z_EINVAL` and takes nothing: its bytes would pass those the stack is
receiving.

**When to ask again.** After `data` NULL with `Z_OK`, and after `ZEXT_ERR_LINK_FULL`, one
`drained` is owed, and it is the one signal needed. Whether a place is free and whether the
program is owed `drained` are read and written in one hold: the answer that finds no place marks
the link in the hold it was read in, and the release that frees one takes the mark in the hold it
frees in. So no place goes free between the two unseen. This is the model's first property.

## 3. Header text

`crates/wz-capi-core/include/zext/transport.h`, "RECEIVING INTO THE SESSION'S PLACE", which owns what
a program is promised. What it says beyond the table of section 2:

- a `len` of 0 is `Z_OK` with no next place and no `drained` in every state of the link and the
  session, since a stack that lets a socket go may never complete its receive, and the program then
  commits in its place;
- a program that tells a link's end gives the link's place back itself: no close of a link whose
  end was told need come;
- neither function calls `open`, `send`, `close` or `drained`, so a completion of the stack commits
  from inside any of them, and from any thread;
- a library built for one thread (`single-thread`) is the exception, for these two as for every call
  into the transport: a host's lock is a flag there (`wz-host-sync`'s `one-thread`), the transport's
  table lies behind it, and two threads in the library at once would race on it. The header says so.
  The table's lock that keeps the program's threads out in that build, and the counts a last commit
  gives back, are the LC steps'; the header's sentence widens with them.

## 4. The promises, and a program that breaks them

1. **A loan ends by its commit alone.** The row of a link with a loan out is not done
   (`Link::is_done`), so the row, its places, the block they lie in (which the table keeps by the
   run's `KeepsStorage` until its last row is done) and the row's handle all stay. The program's
   close is called and the session's close returns without it.
2. **A loan is a hold of the transport.** A program that lets its own reference go with loans out is
   answered nothing at that call, which has no answer to give; the transport lives on by the loans.
   Each late commit ends its loan: `Z_OK` for a `len` of 0, `ZEXT_ERR_LINK_UNKNOWN` for bytes. The
   last one gives back the memory of a session dropped before it, through the program's `release`
   where the program provided it, and runs `drop(context)` after that, as its last act: a thread
   to hand either to would be a worker or memory of the library's. A program that never commits is never called back: `drop(context)` does not
   run, and the storage and the session's block stay taken. Nothing waits, and no freed byte is
   written; the cost is that memory, for good, one block for each session with such a loan.
   What this cannot answer is a program that frees its `zext_transport_storage_t` before
   `drop(context)` ran, which WHERE IT LIES forbids already.
3. **Threads.** Loan, commit and the session's take each run under the table's lock. The bytes the
   stack wrote are seen by the reader through commit's release of it and the reader's take; the
   reader's last read of a place is seen by the stack through the reader's release and the next
   loan. The stack writes and the session reads with no lock held, always in different places.
   A build of one thread runs the same body.
4. **The mark.** A commit raises the link's mark in the transport's word (`ReadyWord`) where a
   received call raises it, after the bytes and under the same lock, and a read lowers it only when
   neither place holds anything unread. A step that looks at the mark alone
   (`Session::stands_quiet`) would else leave a committed message until its next deadline.
5. **Nothing is allocated after the open**, and nothing is called back from either function but
   `drop(context)`.

## 5. Where the place lies

Each stream link's row has a queue of `APP_LINK_QUEUE_BYTES` (C), and the link reads it into a buffer
of its own or, in a build that listens, of the pool its session's links share
(`RxRegion::pooled`, `RX_POOL_BUFFERS`). The queue becomes **two places**, each half of it. The
program's stack fills one while the session parses the other where it lies. The buffer stays what
it is, and takes only a batch that does not lie whole in a place. No page is made for a loan, and
nothing more is reserved than today: the row's block is the same C bytes.

- The bytes of a place are parsed where they are, every batch that lies whole in it.
- A batch cut at a place's end, or longer than a place, is collected in the link's buffer, as a
  part of a batch is today: copied once, where every byte is copied twice today. The place it was
  cut from is free from then on, so a part never holds one.
- A place read to its end goes free **at the end of the receive that read it**, once its callback
  returned, as a pool's buffer goes back there today (`RxRegion::idle`), not at the next receive: a
  link whose session keeps up would else find its second place still taken at every other commit,
  and pay a commit, a `drained` and a lend for each message. A batch kept for the next receive
  (`Asked::Keep`) keeps its place taken. No payload shares a place's bytes: one kept past its
  callback is copied, as one in a link's own buffer is, and the link says that what a receive lent
  does not stay until the next one (`StreamFlow::lends_until_next_receive`).
- The row is not let go while the session parses a place of it, as it is not with a loan out: a
  callback that closes its session reads its payload to the end.

**Where the next bytes go.** The front of a place that is free; else behind what the last place
written holds, where half a place or more is left; else nowhere, and `drained` is owed.

**The old function's bound holds.** A call of up to C on an empty queue is taken, over both places
where it is longer than one, as nothing but unread bytes ever holds a place. A call refused as full
is owed `drained`, and at the latest the read that empties the queue pays it.

**How often a batch is cut.** A stack whose peer sends without a pause fills each place to its end,
which cuts at most one batch: of batches of b bytes with their length, b / P are cut, and a cut
batch is copied once, whole. Today every batch is copied twice, 2b.

| build | C | b | C in batches | P | batches a place | cut | bytes copied a batch, the mean | today |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| the comparison build, one message of 1,024 B a batch | 65,537 | about 1,060 | 61.8 | 32,768 | 30.9 | 3.2 % | 34 | 2,120 |
| the same, the longest batch | 65,537 | 65,537 | 1 | 32,768 | 0.5 | 100 % | 65,537 | 131,074 |
| the default | 262,144 | 1,060 | 247 | 131,072 | 124 | 0.8 % | 9 | 2,120 |
| the same, the longest batch | 262,144 | 65,537 | 4 | 131,072 | 2 | 50 % | 32,769 | 131,074 |
| the zenoh-pico preset | 2,050 | 1,060 | 1.9 | 1,025 | 0.97 | 100 % | 1,060 | 2,120 |

The numbers are E but for the rule itself, which a test counts (M): 500 batches of 100 B through
places of 512 B, each filled to its end, copy the 94 that lie over an end, 9,400 B of 50,000
(`receives_that_fill_each_place_copy_only_the_batch_cut_at_its_end`). A receive that holds whole
batches cuts none. Places of a whole batch each would cut fewer, and
reserve 32,768 B more a place for every link of the comparison build, whose links share two buffers
in all, so they are not taken.

**A place shorter than a batch is lent all the same** (C / 4 under a batch, as the zenoh-pico
preset's). `lend` refuses no build for it: such a batch is copied once into the link's buffer, which
holds the longest batch in every build and is there with the capability off too, so the worst case
is one copy where today has two. To refuse would take the functions from the smallest builds, whose
program would then keep both copies and a second path for it.

**Why not one ring.** A batch that crosses a ring's end is not in one piece either and is copied to
be parsed, so the ring saves no copy; and its next place is always behind the last bytes, so a link
whose session keeps up would walk new cache lines through the whole block where two fronts stay in
the same few.

**A session with no bound** (`Quota::UNBOUNDED`). Its queue grows today, and no body that grows
is kept beside the places. Its places are 65,537 B each, and a call past what is free answers full,
which the header allows on any link and says what the program does then. What changes is one call
longer than both places: it was taken, and is refused with `Z_EINVAL` as a call past the bound is,
so such a session has a bound of 131,074 bytes a call in a build with this capability.

**Datagrams are not in this step.** A listener's place would have to hold the longest datagram, and
a listener's row holds no buffer today, so each would be a new 65,535 B. The bound of a datagram
link also counts bytes, and two places would hold two datagrams where the queue holds as many as
fit. The names do not shut them out: `link` is written before the commit (section 2), and a
datagram's source and destination would be read from fields added at the struct's end.

## 6. What is deleted

In the build with the capability, in the step that adds it, with no old form beside the new:

- a stream's use of `RxRing` (`push`, `take_into`, `grow_for`): its bytes lie in the places, and
  `HeldTable::read_stream` copies out of them only for a batch the link collects;
- the copy of every message in `AppStreamSocket::try_read`.

The ring stays for datagrams. A build without the capability is unchanged.

## 7. Targets

Receive, Ir a message, at 377c806f10f. What this step takes is the two copies of section 1 and the
part of `AppStreamSocket::try_read` around them: 142 a message and the bytes are M there, on an older
main, and 216 in all is E. Read body by body later, the bodies its four steps delete from a message's way
came to 488 at 8 B and 704 at 1,024 B (sums of M, on an older main), and the three that run instead,
`hold_stream`, `commit_place` and `let_go_stream`, to 322, read off their code (E). The targets are by
this step alone, less the first and with the second. The ones written here before took the 216 alone, and
were 40 to 75 lower.

| build | payload | now (M) | target (E) |
|---|---:|---:|---:|
| threads | 8 B | 3,465 | 3,300 |
| threads | 64 B | 3,487 | 3,311 |
| threads | 1,024 B | 3,747 | 3,365 |
| threads | 1,024 B less 64 B | 260 | about 54 |
| one thread | 8 B | 4,851 | 4,685 |
| one thread | 64 B | 4,873 | 4,697 |
| one thread | 1,024 B | 5,089 | 4,707 |

The 54 left of the payload's length is the length read in two bytes on the path of a repeated Push, which
is not the place's.

**The let go, cheaper.** As the four steps built it, it settled both places after
every read and looked for the link's row a second time to ask whether the row goes. Only the place just
read can have gone free, and the link already found says whether it is done; the row is looked for again
only where it goes. About 40 less a message on each row above (E).

**The replacement, measured** with the let go in it, the three arms as below, Ir a message (M,
e5968c0080f):

| build | payload | A, off | B1, on and not lent | B2, on and lent | B2 less A |
|---|---:|---:|---:|---:|---:|
| threads | 8 B | 3,459 | 3,387 | 3,326.5 | -132.5 |
| threads | 64 B | 3,481 | 3,398 | 3,326.5 | -154.5 |
| threads | 1,024 B | 3,740 | 3,554 | 3,379.5 | -360.5 |
| one thread | 8 B | 3,035 | 2,956 | 2,895.5 | -139.5 |
| one thread | 64 B | 3,057 | 2,967 | 2,895.5 | -161.5 |
| one thread | 1,024 B | 3,314 | 3,121 | 2,946.5 | -367.5 |

The one thread's A is of the build that hands a repeated Push as one, not the 4,851 above. The
targets at 8 B are missed by 26.5 with threads and 15.5 with one, those at 1,024 B by 14.5 and 1.5.
Of what is left in the new bodies, a commit is 217 and the let go 115.

**An answered send, cheaper (built, not measured).** `send_answered` had found the link's row and
looked for it again, to ask whether it goes: 45 a send (M, the same commit). It now asks the link it
found, as the let go does, so a send pays the test of six fields in place of the search.

The comparison build, whose figures are kept with its runs, wins one of the three with threads, 1,024 B,
which this step is to turn. It wins all three with one thread there; what became of those since is below.

Two more, read on an older main and not again since:

| cell | then (M) | target (E) |
|---|---:|---:|
| undeclare against a publisher, session 2, Ir | 3,955 | 3,480, with T |
| warm, session 2, last level | 615 | 582 by this step alone |

| image | flash | static RAM |
|---|---|---|
| nostd, pdef, api, ship, capability off | 0 | 0 |
| the DLL with the capability | to be measured; the replacement is judged with its deletions | 0 |
| an MCU image, capability off | 0 | 0 |
| an MCU image, capability on | to be measured | today's: the queue is the places |

### The receive with one thread, place by place

The three cells above are of a commit that holds the wait's steps and not the front's. The front's landed
after it (rxs-F1s: a build of one thread hands a repeated Push as one, with `push-runs`), so the table is of
what each place was, what took it and what is left. 8 B, Ir a message. A row's figures are of its own commit
and are not to be summed over rows.

| place | Ir | read at | what takes it | state | left |
|---|---:|---|---|---|---|
| **the wait (T)**: `seat_wait` 672, `wait_ready` 168, `to_front` 124, `pending` 106, `wait_rows` 66 | 1,136 (M) | 23e56125455 | one door for a read that waits for nothing (ST-RX1, ST-RX2, after rxs-M) | landed, within 377c806f10f | none of the five runs in a message's steps (read off `read_for_program` and `turn_marked`). The steps together took 1,115 (M, cbb475cae40 to 9e1b333940e) |
| the turn of the row: what it asks when nothing is owed | 130 to 180 (E) | 22299b8a538, with threads | one word a row (ST-RX3-1 to ST-RX3-3) | on a branch, not measured | the same, until it lands |
| **the front (F)**: the walk of the extensions 309, `pin_walk` 177, `MsgPutView` 146, `read_push` 136, `KeyFacts::of` 112 | 880 (M) | 904b84d5d7c | the kept Push of one thread (rxs-F1s) | landed, after 377c806f10f | none for a message that repeats the front of the last; all of it for one that does not, or without `push-runs` |
| the rest of the whole read that a repeat does not run | 925 (M, the difference) | 43226dc9b13 | the same step | the same | the same; its bodies are not named by any count |
| the hand-in and the link's read: the two copies of section 1 and around them, less the bodies that run instead | 166 (E) | 377c806f10f | this step | built, not measured | the lent place in the program |

The front's step is measured: 4,850 with `push-runs` off and 3,045 with it on (M, 43226dc9b13). The first is
the 4,851 of the table above, so the two readings are of one path. So, for a build of one thread:

| payload | `push-runs` off (M) | on | on, with this step (E) |
|---|---:|---:|---:|
| 8 B | 4,851 | 3,045 (M) | 2,880 |
| 64 B | 4,873 | 3,070 (E) | 2,894 |
| 1,024 B | 5,089 | 3,327 (E) | 2,945 |

The two E of the middle column add to 3,045 what the payload costs with it off, 22 and 238: the copies, which
a repeat pays as any message does; and at 1,024 B 44 more, a repeat's read of the longer length. With it on the three cells are won by the front's step alone (E for two of
them), and this step widens it. With it off they are lost, and neither this step nor ST-RX3 turns them: what
is left there is the whole read's, about 430 of it in the generated walk of a chain of one entry.

Whether a build of one thread has the capability is its profile's to say. It is off unless named, and two of
the profiles of one thread name it (`configs/profiles/host-peer-all-st.conf`, `host-peer-ext-admin-st.conf`).

**Whose the lines are.** The hand-in, the table and the link's read (`app_link_table.rs`, `app_link.rs`,
`StreamFlow::receive`) are this note's. The step's door, the seat, the turn of a row and what a row owes are
the replacement ST-RX3's, with the way a wait is made left to rxs-W. The frame, the record, the key and the
hand-out are `rx-session.md`'s (rxs-V next, and the generated read it waits for).

### How the finished step is measured

Both figures are of one commit, with the capability alone between the builds, over the two profiles of
the package as they are, one with threads and one of one thread. Each bounds a link's queue at 65,537 B.

**Ir, x64.** Two sessions in one process and one link between them. The program drives the session
itself (`ZEXT_DRIVE_APPLICATION`, `zext_session_step`), so the library has no thread. One message a
receive of the stack. Counted, of the session that receives alone, is what runs from each entry into the
library until it is left: the call that hands the bytes in, the steps after it and the delivery. The
stack's own receive, its clock and the body of the program's callback are left out, so the write into a
lent place is the stack's, as the write into its own buffer is.

| arm | capability | the stack calls | read for |
|---|---|---|---|
| A | off | `zext_transport_received` | what stands |
| B1 | on | `zext_transport_received` | a stack that does not move pays no more than A |
| B2 | on | `lend` once outside the count, one `commit` a message | the step: B2 less A |

**B1 is held on a datagram link as on a stream.** A stack that receives for several links on one socket
learns whose a datagram is once it has received it, so it can ask for no place ahead and calls
`zext_transport_received` for good. A stream's B1 loses a copy and says nothing of it. So the table
keeps the two apart: a stream's bytes leave for `Link::push_placed` at the test of the kind that
`received_meta` makes in every build, and a datagram is taken, stored, read and its mark lowered by the
bodies of a build without the capability. Left on a datagram's way are one test where a wait finds its
link empty, and the tests of `in_place` in `StreamFlow::receive`, a flag of that body which the
compiler may fold or not: the arm says how much they are.

**Flash, x64 and x86.** The library of each profile built with the capability and without it
(`scripts/lib/ship_image.py build --profile-file` builds the x64 one): the difference of the sums of
their sections.

A stream whose link ends before its receive does, where the stack gives the place back, is run beside
the arms and counted in none.

## 8. Order

1. The table: places, loan, commit, the part a cut batch leaves; unit tests.
2. The link reads its row's place; the deletions of section 6.
3. The two functions, the header, the capability and its basis line.
4. The model: `LentPlaces` in `docs/formal/app-transport`, a module beside the table's, with a part
   taken out for each promise.
5. A datagram handed in as in a build without the places (section 7, arm B1), and the ABI record.
6. The let go settles the one place it read (section 7).
7. An answered send looks for its row once (section 7).

Tests, the first in the model too: no place goes free with the program told full and owed nothing;
messages one at a time cost one commit each and no `drained`; receives that fill each place to its
end, with the bytes copied counted against the table of section 5; commit after the link's close; the session's close and `drop` with a loan out, in both
orders; a write into the place after the close, under the address checker; both places full, then
`drained` and a loan; the two length bytes cut between places, and a batch over three receives;
`len` 0 and past the lent length; a second loan; `zext_transport_received` with a loan out; and the
table's lock schedules with the reader, the stack and the close on three threads.

## 9. What the receive's body holds to

A stream's bytes are read by `StreamFlow::receive` alone. Four paths of it use the buffer: the
opening of a WebSocket, a handshake read through a buffer shorter than it (`handshake-sieve`), the
move of the unread bytes to a pool's buffer (`keep_pool`), and `input_held`, which must tell of
bytes in the second place. A program's transport opens no WebSocket; a unit too long for the link's
buffer is taken there first and read through as it is today; the buffer holds nothing unread but a
cut batch; and what lies in a place is told by the row's mark (`StreamSocket::holds_unread`).

The receive stays one body: a stream says whether it holds its input in places of its own
(`StreamSocket::HOLDS_INPUT`, the feature `placed-reads`), and the loop asks it for the oldest
(`hold_input`) where it would read into the buffer. A build with no such stream compiles none of it.

## 10. What the last commit gives back

The rows of a session's links lie in the session's block, of which each run of rows holds a count
(`KeptHold`, section 4). A session dropped with a loan out lets its own count go; the run's goes as
the commit ends the row's loan, out of the table's lock, and the block with it. Then the place's
reference of the transport goes, after `place` is written. So the order is the block, the answer's
place, `drop(context)`, and nothing of either is touched after the program has it back
(`the_last_commit_gives_back_the_sessions_memory_and_then_the_transport`, whose program writes over
both as it takes them).
