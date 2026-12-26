# What a repeated Push pays between its bytes and its callback: B4 and B2

A receive of one repeated Push stood 156 instructions over zenoh-pico at 8 B, 178 at 64 B and 432 at 1,024 B
(M, on the marked turn, `rx-session.md` 2.14). `receive-walk.md` takes its share off the walk around
the hand. This note counts what lies on either side of it: the payload's buffer and the sample's write,
and the turn's own way from the lent bytes to the frame.

M is measured, D derived from machine code, E an estimate. Every figure of a form after is E.

## 1. The table

| step | what goes | instructions | state |
|---|---|---:|---|
| B4-1 | the buffer a payload lies in, asked for each message and read by a holder alone | 31, 31 and 33 at 8, 64 and 1,024 B (M); 65 to 75 were estimated | built |
| B4-2 | the sample's marshal and its cell written by two bodies | 10 to 15 (E) | not begun |
| B2 | the questions and the moves between a lent unit and its frame | 63 to 93 by the count of section 4 (E) | not begun |
| B4-3 | the two locked counts of a call begun and ended | - | not to be built (section 5) |
| R1 | a batch read in its stream's place, by the receive that reads a buffer | 64 in the lent form (`placed-reads`) alone (M) | built (section 6) |
| R2-1 | the copy of a program's stream bytes from its link's queue to the link's buffer, where nothing is lent | 58 (E, section 8) | built, not measured |
| R2-2 | the two places of the lent form, which read as the queue does, and the three bodies a batch handed in passed | 134, and 8 to 14 lines of L1 (E, section 8.4) | built, not measured |

B2 and B4-2 are what this table still owes. R1 and R2 change no body of a build without a program's
transport, so none of the cells below moves by them.

A receive of one batch by the threaded library whose build keeps repeated Pushes, which is this path's best case (M):

| payload | zenoh-pico | with the walk's step | with B4-1 | over |
|---|---:|---:|---:|---:|
| 8 B | 3,669 | 3,697 | 3,666 | -3 |
| 64 B | 3,669 | 3,719 | 3,688 | +19 |
| 1,024 B | 3,678 | 3,979 | 3,946 | +268 |

- **B4-1 gave half of its estimate**, so B2's 63 to 93, counted the same way, is as likely 31 to 46 as whole.
- **The 3 at 8 B are no win**: whatever is put on this path takes them back. The cells are finished with 60 to
  spare at 8 and 64 B, which B2 and B4-2 reach only together and only if the counts hold.
- From 64 to 1,024 B zenoh-pico pays 9 more and this path 258. That is the payload's two copies, from the
  socket's ring and into the lent buffer (`rx-session.md` 2.10), which no step here touches.
- **With the walk's step and B4-1 the receive reads fewer lines into the first level than zenoh-pico** where the
  hand of repeats takes the message (M, the mean of two linkers over twenty layouts):

  | payload | zenoh-pico | with B4-1 |
  |---|---:|---:|
  | 8 B | 242.6 | 221.5 |
  | 64 B | 244.4 | 222.9 |
  | 1,024 B | 269.6 | 237.5 |

  With one of the linkers the 8 B cell has 1.3 to spare. The two steps met it together; neither was measured
  alone. Where that hand does not take the message the receive loses, at 382.
- What evicts a line is the level's size and not where two lines fall, so a line of code the receive no longer
  reads for the first time is a miss less. By that count B4-1 is worth 2 to 3 lines and B2 3 to 4 (E). One
  layout strays by 10, more than either: a step is judged on its instructions, and its lines over twenty layouts.

## 2. B4-1: the buffer is found where a payload is kept

A callback that keeps nothing never reads which receive buffer its payload lies in. Each message asked it all
the same: a walk of the receive pools for the one that holds the payload, a division by its buffer's
size, and the answer written into the sample.

The sample names the pool instead, a word that stands for a whole stretch, and the holder asks:

- A cell of a payload is one word: a counted table, or the head of the table's buffer it was found in.
- `shared_head` finds that head from where the payload lies, out of line, when `z_bytes` are cloned or a
  sample is kept.
- Where the pool has no other buffer free to receive into, the holder is given a copy, as it was before.
- A payload of no byte names no buffer.

What is deleted: `payload_cell_in`, `FaceWires::payload_cell` with its body, and the cell written for each
sample of a stretch.

A holder pays for the question it asks, once a clone. No measured case keeps a sample.

## 3. B4-2: one body writes a sample's marshal and its cell

`marshal_sample`, `marshal_samples` and `marshal_liveliness` each make a marshal of the sample and then write
the cell the callback is lent, reading back what they wrote. One body out of line writes both, and the three
are its callers. The payload is not copied by any of them.

What is to be deleted: `SampleMarshal::viewing` and `write_cell` as two bodies.

## 4. B2: from the lent unit to its frame

The unit's closure stays (it is what gives the buffer back), and so does `link.lend`: the 1,024 B step may be
designed on it. Four pieces of work inside it go.

| piece | why it is there | instructions (E) |
|---|---|---:|
| the link asked twice a message whether it holds input, 35 each (`StreamFlow::input_held`, 70 a message, M) | once by the walk after its unit (`FaceRx::takes_on`), once by what the read tells after it (`ReadFacts::of_link`); the receive that lent the unit knows the answer the first time, and the walk can hand it on to the second | 35 to 60 |
| the session's state read into a step before it is compared | the compare with the established state stands behind the general one | 9 |
| a frame's head written to memory and read back | the lean check and the full read answer by one value; a frame's own path needs no such value | 15 to 20 |
| values captured by the closure and read again | they are asked once | 4 |

The unit's closure is 224 instructions a message with the hand of repeats and without it (M), so this step serves
every receive and not the repeated Push alone: a receive of 8 B with that hand off stands at 5,037 against
zenoh-pico's 3,669 (M), 1,368 over. The pieces inside the closure are 28 to 33 of its 224.

A stream that takes bytes between the two asks wakes the session, which a later step reads. That the first
answer may be told in place of the second is to be proved by a test before the second ask goes.

It takes 3 to 4 lines of code off what a receive reads for the first time (E, section 1), and is judged on
instructions.

## 5. B4-3 is not to be built

A call on a repeated Push raises the row's latch and lowers it by locked instructions, after it asked whether
the row moved. Raising it first and asking after would save the pair where the row stands still. It is unsound: a row
written anew writes its latch whole, by no atomic store (`Latched::new`), so a raise or a lowering that
arrives late falls on the new row's latch, races with that write and takes from the new row's count. The latch
would have to live in a place that is atomic for as long as the table is, which a few instructions do not pay
for.

## 6. R1: a batch in its stream's place has a receive of its own

A program that lends its stack the place to receive into (`app-link-lend`) has its batches read there. The
receive that read them was the buffer's: it asked at eight places whether the input lies in a place, and
the rest of its body is what only a buffer has.

| what the buffer's receive does | why a place has none of it |
|---|---|
| takes a buffer of its pool and reads the count of its holders | no buffer is taken |
| moves the part of a batch to the front, or to another buffer where a payload is kept | nothing is moved |
| asks where the room of the next read ends, and whether the read filled it | the place is as long as it is |
| gives the buffer back | the place is let go of |
| answers a unit too long, a peer's end inside the framing, and one that cannot be read | such a unit goes to the buffer, which answers it |

`receive_placed` holds the place, lends each batch that lies whole in it and lets it go. A batch cut at the
place's end goes to the buffer's receive with what its front answered, so it is read there in one read, as
before. The end of a stream and its failure are answered in the place: a link of a pool that is dry would
otherwise wait for a buffer to learn that its peer is gone.

One thing is told later than before. A unit that cannot be read, behind a batch lent by the same receive,
ends the link at the next receive and not at that one.

What is deleted: the eight asks, and the place's hold, let-go and cut among the buffer's.

## 7. A message on a key the one before it was not on

Sixteen Frames of one receive, one thread, 8 B, a different key of thirteen bytes in each and one subscriber
on a wildcard (M, at d1ca3bd473b): 4,179 instructions a message, where a repeat of the key costs 1,050. Of it
rxs-K1 is built, the key read and proved once; the rest comes after the step that reads a link's bytes where
they lie.

| what a new key pays | instructions (M) | what the code asks | what may go |
|---|---:|---|---|
| the key and the pattern walked (`keyexpr_walk`, `relate`, `keyexpr_chunk_relate`) | 859 | a pattern with a wildcard always walks (`keyexpr_intersects_asked`) | see below |
| `from_utf8` | 246 | the key's bytes are proved text twice, 123 each | 123 |
| the key's record read (`WireexprView`) | 122 | twice, 61 each | 61 |
| the facts of the key (`KeyFacts::of`) | 143 | once | only where no pattern asks |
| the Push kept for its repeats (`RepeatedPush::keep`) | 139 | once for each new key, though the next is new again | not counted |

- **Two texts with no wildcard are not walked.** Equal, one compare of bytes answers; unequal, the facts of the
  key are read once a message to learn that it holds no wildcard, which is the 143. So a declaration on a plain
  key costs no walk today, and what the 859 buys is the pattern of the measured case alone.
- **The key is read and proved twice by one receive**: by the read of the whole Push (`read_push`), and again by
  `front_of`, which reads past the key only to learn where the Push's body begins. The first read holds the
  key's own bytes, so where they end in the wire is a subtraction. That is 184 of the 4,179 (D), for every
  message a repeat does not answer, one alone in its receive too. rxs-K1 takes it away: the note keeps the low
  byte of the address its key ends at, and the keep takes the Push's own address from it. A key that is an id
  alone has no bytes there, so its end is counted from the id, and a Push whose id is written longer than it
  need be is not kept.
- The pattern's walk is 859 for thirteen bytes against twelve: three bodies for a pattern whose one wildcard is
  its last chunk. A pattern read once, at its declaration, into the plain bytes before its first wildcard would
  refuse or pass most keys by a compare; what it holds is to be laid beside the facts the table keeps already,
  and not in a second plan.

## 8. R2: a program's stream is read where its queue holds it

The bytes a program hands in by `zext_transport_received` are copied twice: into its link's queue, and from
there into the link's buffer, where the session reads them. The lent form has neither copy, by a second structure:
two places in the queue's storage, one the stack's and one the session's
(`link-reads-into-the-place.md`, section 5). R2 is one structure for both forms. The session reads the oldest run of
the queue where it lies, and the program's next bytes land behind it.

### 8.1 What zenoh-pico does

| line | what it does |
|---|---|
| `vendor/zenoh-pico/src/link/link.c` @ `size_t rb = link->_read_f(link, _z_zbuf_get_wptr(zbf), _z_zbuf_space_left(zbf), addr);` | the stack writes into the session's one buffer: one copy, from the stack's own |
| `vendor/zenoh-pico/src/link/link.c` @ `_z_zbuf_set_wpos(zbf, _z_zbuf_get_wpos(zbf) + rb);` | the bytes are the session's |

A program that hands its bytes in has them in a buffer of its own, so the one copy left here is the one that
line makes. The lent form has none of it.

### 8.2 The steps

| step | what it does | what it deletes |
|---|---|---|
| R2-1 | a build that lends nothing reads a bounded stream's queue in place: `HeldTable::hold_stream` answers the ring's oldest run, `let_go_stream` consumes what was read of it | the copy out of the queue for every batch but one the storage's end cuts |
| R2-2 | the lent form hands its stack the free run of the same ring, and reads by the same two functions | `app_link_table/places.rs` whole, `Link::push_placed`, `admit_placed`, `half_of`, the second answer of `has_room_again` |
| R2-3 | the let go of a run answers whether the link holds more, and the walk reads that answer | the asks of the link after a let go: `input_held` in `unit_after` and `receive_placed`, `holds_input` of the walk's two receives |

- **What is held is unread.** The bytes under the session's hand count against the bound until they are let go
  of, so a program told full is told by the let go that makes the room, and no push writes over them.
- **The window while a callback reads**, in the bytes the session keeps past the program's stack: 2,050 at the
  zenoh-pico preset (`APP_LINK_QUEUE_BYTES`), what the callback reads counted, so 2,050 less that is free to the
  program meanwhile. zenoh-pico keeps one buffer of a batch, 2,048
  (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `_z_zbuf_make(zbuf_size)`), and reads nothing more
  from its socket until the callback returns. Before R2-1 the batch lay in the link's own buffer and the whole
  bound was free. A program whose stack keeps nothing it is refused, and tells its peer at once, therefore holds a
  blocking put of two fragments until the callback returns; one that keeps a batch, as a socket does, does not
  (`puts_behind_a_peer_that_stopped_reading_all_arrive_before_a_close_ends`). The link's buffer is idle while a
  batch is read where it lies: giving the queue its storage would free the whole bound again at no RAM.
- **A batch the storage's end cuts** is copied into the link's buffer whole, as each batch was. Of batches of b
  bytes one in C / b is.
- **A stream with no bound** keeps the copy: its queue moves as it grows, under a reader's hand. Whether it is made
  whole at the open is the allocation's lane to say, and this case goes with it.
- **The row outlives its reader**: a callback that closes its session reads its payload to the end, as in the
  lent form.

### 8.3 Cases and targets

Instructions a message received by `zext_transport_received`, the program driving, no lent place. The copy that goes
is 79 and the bytes (M, `link-reads-into-the-place.md` section 1); the hold and the let go come in its place.

| case | what goes | target (E) |
|---|---|---:|
| 8 B | the copy, less the hold and the let go | -58 |
| 1,024 B | the same, and the bytes' own cost | -58 and the bytes |
| a declaration or its end, one frame of some tens of bytes | the same | -58 |
| a batch the storage's end cuts | nothing | 0 |
| a stream with no bound, a datagram | nothing | 0 |

The four images build no program's transport or hold its text at 0 growth; no session holds a byte more, and the
queue's storage is what it was. The first measurement checks the 58.

### 8.4 R2-2: one ring, one free run, two doors

A run of free bytes lies behind what the ring holds (`RxRing::behind`). The copying door writes the program's bytes
there and the lending door hands the program's stack the run; both count the bound and the free storage by
`Link::room`, and the reader takes the oldest run by `HeldTable::hold_stream` whichever door brought it.

| rule | what holds it |
|---|---|
| a run lent is a quarter of the bound or more, as the header promises | `Link::lend_next`; the state walk of `a_run_lent_lies_behind_what_is_held_after_any_calls` |
| where less is left behind, the storage's front is lent and the rest passed over until the reader comes by it | `RxRing::end`, the one word the ring gained |
| a stream read down to half has such a run, so the drained of a refused program is told there and nowhere else is room asked for | `Link::note_read`; the model's `ReadDownHasRun` |
| a call that copies is refused as it was: too long for the bound, beside a loan, or with no room now | `Link::take_in` |

**What a batch handed in passes** (instructions and lines of L1, one thread, the deployment profile, at 7164e81da2b
for the keys and fa15374d30a for the segments, M; the form after, E):

| body | instructions | gathered-keys-4 | gathered-segments-ts |
|---|---:|---:|---:|
| `zext_transport_received` | 60 | 4.0 | 5.4 |
| `HeldTable::received_meta` | 99 | 5.7 | 7.5 |
| `Link::admit` | 34 | 3.6 | 4.0 |
| `Link::push` | 51 | 4.9 | 6.0 |
| `RxRing::push` | 65 | 4.5 | 5.1 |
| sum | 309 | 22.7 | 28.0 |
| after: the door and `received_meta`, the room and the copy in its own body | 175 | 14 | 14 to 16 |

**What the ring costs where a stack is lent its receive.** With two places a reader that keeps up was lent the same
two fronts. The ring lends behind the last byte, and a loan is out whenever the reader is done, so the ring does not
start over: the receives of such a stack go through the whole storage, `C` / 64 lines a lap, one line and the bytes'
own of L1 a batch where the two fronts were warm. A stack that hands its bytes in by the copying door starts over at
each batch read to its end and stays at the front. The cells of the lent form read this in their L1 data misses; no
official cell lends. Preferring the front once the head is past a quarter would bound the walk, and is not built.

**State.** A link of a build that lends holds the ring's `end` and the loan's name and length where it held two
places of two words each, their order and their loan; one that does not lend holds what it held.

### 8.5 R2-3: the let go says what the link holds

A batch that ends its place asked its link three times whether more is to be read: the link itself as it read on, the
walk after the take, and each of them the table's word through the socket and the link's own buffer. The table knows it
as it takes the bytes back, under the lock it holds: `HeldTable::let_go_stream` answers it beside what is due, the socket
hands it on (`StreamSocket::let_go_input`), and `unit_after` and `LinkSession::take_input_now` carry it to the walk in what a take leaves (`TakeRest`).

| what it answers | who says it |
|---|---|
| more is unread, or the link's end is | the mark the let go left standing (`Link::lower_if_read`) |
| a link whose pool is dry reads none of it | `StreamFlow::reads_unread` |
| a unit kept, a record left, a buffer read part-way | `unit_over`, whose answer the take dropped before |
| a take that found nothing, a walk that serves the session's time and takes nothing | the link, asked once, as before |

**What comes in behind the let go** is the next walk's. The mark is raised by whoever hands it in, so the step's report
and the reader's wait find it as they find what comes in behind a walk. What the program hands in while a record of the take
is with it lies before the let go, and the same walk reads it.

| body, a batch in one thread at bf85ecadf2c (M) | instructions | lines of L1 run | after (E) |
|---|---:|---:|---|
| `StreamFlow::input_held` | 50, two asks | 4 | not run for a batch that ends its place |
| `LinkBody::holds_input` | 2 | 1 | not run |
| `AppStreamSocket::let_go_input` | 84 | 8 | stays, with one word more in its answer |

The sum is 50 instructions and 5 lines a batch (E). The link's framing, the plain sockets and the datagram links ask as they did.

## 9. Two bodies a receive and a step read for their rare arms

A body whose rare arms lie between the ones that run is read in more lines than what ran fills. Two
sessions' links opened at once, one thread, main `a1ee7790487`, in lines read for the first time:

| step | body | lines | filled |
|---|---|---:|---:|
| `rxs-lend-1` | `network_message::pull::lend_view` | 23 | 15 |
| `rxs-due-1` | `TransportTimers::read_due` | 17 | 11 |

`rxs-lend-1` takes the rare heads' reads out of line, writes the lent view once (a Declare is read into a
default one, an Interest read and then moved) and reads no head the walk has read. `rxs-due-1` takes out
of line what a due that came is judged by.
