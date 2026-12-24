# A program's transport receives into the session's own place

Status: design, nothing built. A structural replacement: the queue a stream's bytes are copied into
and out of goes, and the bytes are parsed where the program's stack wrote them.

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
  zext_link_t link;    /* the link it was lent on */
  void *_transport;    /* the library's */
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
which selects `app-transport` and is off unless a build names it.

`commit` takes no transport: the place names it, so a loan can be ended after the program let go of
its own reference (section 4).

| case | `lend` answers | `commit` answers |
|---|---|---|
| a place, the bytes taken | `Z_OK` | `Z_OK`, and the next place |
| both places of the link hold unread bytes | `ZEXT_ERR_LINK_FULL`; `drained` follows | `Z_OK`, `data` NULL; `drained` follows |
| `len` 0 | | `Z_OK`, the place given back, `data` NULL and no `drained` |
| `len` over the lent length | | `Z_EINVAL`, nothing taken, the loan ended |
| a loan of the link is out | `Z_EINVAL`, the loan stands | |
| a place that names no loan (never lent, ended before) | | `Z_EINVAL`; `ZEXT_ERR_NULL` where `data` is NULL |
| the link not up yet | `ZEXT_ERR_LINK_NOT_OPEN` | |
| the link closing or closed | `ZEXT_ERR_LINK_CLOSED` | `ZEXT_ERR_LINK_CLOSED`, nothing taken, the loan ended |
| the close of the link returned | `ZEXT_ERR_LINK_UNKNOWN` | `ZEXT_ERR_LINK_UNKNOWN`, the loan ended |
| a listener, a datagram link, a group (section 5) | `ZEXT_ERR_LINK_KIND` | |

Every answer of `commit` to a standing loan ends it. `zext_transport_received` on a link with a
loan out is refused with `Z_EINVAL`: its bytes would pass those the stack is receiving.

## 3. Header text

    RECEIVING INTO THE SESSION'S PLACE. A program whose stack receives into a
    buffer it is given (an overlapped receive, a receive posted ahead) may
    receive a stream's bytes where the session reads them, with no copy:
    zext_transport_receive_lend lends the place, and
    zext_transport_receive_commit says how many bytes came. commit hands the
    next place back in the same call, so a receive costs one call; lend is for
    the first receive and for the one after drained.
      A loan lasts until its commit and ends by nothing else: not by the
    link's close, a CLOSED event, zext_transport_failed or the session's
    close, none of which waits for it. The stack may write the whole place
    until then, whichever thread commits. commit with len 0 gives the place
    back: a receive that was cancelled, or found the stream's end, is ended so,
    and the end itself is told by zext_transport_event as before.
      One place of a link is lent at a time. The lent length is never shorter
    than the longest batch the session takes and its two length bytes; the
    place has no alignment. What the stack wrote past len is not read.
      A program holds the transport by each loan out: drop(context) runs after
    the last commit, within it where it was the last hold, though the program
    let its own reference go before.

## 4. The promises, and a program that breaks them

1. **A loan ends by its commit alone.** The row of a link with a loan out is not done
   (`Link::is_done`), so the row, its places, the block they lie in (which the table keeps by the
   run's `KeepsStorage` until its last row is done) and the row's handle all stay. The program's
   close is called and the session's close returns without it.
2. **A loan is a hold of the transport.** A program that lets its own reference go with loans out is
   answered nothing at that call, which has no answer to give; the transport lives on by the loans.
   Each late commit answers `ZEXT_ERR_LINK_UNKNOWN` and ends its loan, and the last runs
   `drop(context)`. A program that never commits is never called back: `drop(context)` does not
   run, and the storage and the session's block stay taken. Nothing waits, and no freed byte is
   written; the cost is that memory, for good, one block for each session with such a loan.
   What this cannot answer is a program that frees its `zext_transport_storage_t` before
   `drop(context)` ran, which WHERE IT LIES forbids already.
3. **Threads.** Loan, commit and the session's take each run under the table's lock. The bytes the
   stack wrote are seen by the reader through commit's release of it and the reader's take; the
   reader's last read of a place is seen by the stack through the reader's release and the next
   loan. The stack writes and the session reads with no lock held, always in different places.
   A build of one thread runs the same body.
4. **Nothing is allocated after the open**, and nothing is called back from either function but
   `drop(context)`.

## 5. Where the place lies

A stream link holds two receive buffers today: its row's queue (`APP_LINK_QUEUE_BYTES`) and the
link's own (`STREAM_RX_CAPACITY`). They become the row's **two places**, each the lesser of the two
sizes, which holds a whole batch. The program's stack fills one while the session reads the other.
No page is made for a loan, and a link reserves no more than today.

- A place read to its end goes free at the link's next receive, as a batch is read where it lies
  until then today.
- A batch cut at a place's end: the part is moved to that place's front, and the rest is copied
  behind it from the other place's front. Only a cut batch is copied, and once. The part cannot be
  moved ahead into the next place, as that one is lent, and being written, before the session has
  found the cut.
- The program that hands bytes in by `zext_transport_received` keeps its function and its answers.
  In a build with this capability its bytes are copied into a place, one copy where there were two.

**Datagrams are not in this step.** A listener's place would have to hold the longest datagram, and
a listener's row holds no buffer today, so each would be a new 65,535 B. The bound of a datagram
link also counts bytes, and two places would hold two datagrams where the queue holds as many as
fit. The names do not shut them out: `link` is in the struct, and a datagram's link and its
`zext_datagram_meta_t` would be read from fields added at its end.

## 6. What is deleted

In the build with the capability, in the step that adds it, with no old form beside the new:

- a stream's use of `RxRing` (`push`, `take_into`, `grow_for`) and `HeldTable::read_stream`'s copy;
- the receive buffer an app stream link claims of its own (`AppLinks::begin`, the accept's twin);
- the copy in `AppStreamSocket::try_read`.

The ring stays for datagrams. A build without the capability is unchanged.

## 7. Targets

| cell | now (M) | target (E) |
|---|---:|---:|
| receive 1,024 B, Ir | 3,946 | at most 3,600, with the wait's step (T) |
| receive 1,024 B less 64 B, Ir | 258 | at most 20 |
| receive 8 B, Ir, by this step alone | 3,666 | 3,450 |
| undeclare against a publisher, session 2, Ir | 3,955 | 3,480, with T |
| warm, session 2, last level | 615 | 582 by this step alone |

| image | flash | static RAM |
|---|---|---|
| nostd, pdef, api, ship, capability off | 0 | 0 |
| the DLL with the capability | to be measured; the replacement is judged with its deletions | 0 |
| an MCU image, capability off | 0 | 0 |
| an MCU image, capability on | to be measured | at most today's: two places for two buffers |

## 8. Order

1. The table: places, loan, commit, the part a cut batch leaves; unit tests.
2. The link reads its row's place; the deletions of section 6.
3. The two functions, the header, the capability and its basis line.
4. The model: a loan as a call of the program's own in `docs/formal/app-transport`, with a part taken
   out for each promise (a row freed with a loan out; a second loan; a loan ended by a close).
5. The ABI record.

Tests: commit after the link's close; the session's close and `drop` with a loan out, in both
orders; a write into the place after the close, under the address checker; both places full, then
`drained` and a loan; the two length bytes cut between places, and a batch over three receives;
`len` 0 and past the lent length; a second loan; `zext_transport_received` with a loan out; and the
table's lock schedules with the reader, the stack and the close on three threads.

## 9. To be read before the first line

- Whether every stream link's bytes are read by `stream_link`'s receive alone, so the place can be
  its buffer; that body and what follows `turn_marked` are another lane's.
- A session with no bound (`Quota::UNBOUNDED`) grows its queue today. Two places do not grow: such a
  link would answer full. Which programs state no bound is to be read.
- The block of a session whose memory the program provides: that its give-back waits for the count.
