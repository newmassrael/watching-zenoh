# zext: channels in the program's memory, and a receive with a deadline

A program that runs with no heap after it starts (the first release's cooperative engine without
`std`) cannot use the channels zenoh-pico gives it for samples, queries and replies: every part of
one comes from the heap, and its receive either waits with no bound or does not wait at all. This
note fixes the doors that answer both before `zext.h` is frozen, and why their shape is the one
that does not change later. It pays `debt-capi-ext-channels-in-caller-memory`.

## 1. What zenoh-pico's channels take, and what they cannot do

The channel family is `static inline` code of zenoh-pico's own header, compiled into the program
(`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @ `#define _Z_CHANNEL_DEFINE_IMPL(`), over
the collections this ABI exports (`crates/wz-capi-pico/src/handlers.rs`). A channel made with
`z_fifo_channel_reply_new` or `z_ring_channel_reply_new` takes from the heap:

- its handler cell and the counter block of its reference count
  (`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @
  `handler->_rc = _z_##handler_name##_rc_new_from_val(&h);`, over
  `vendor/zenoh-pico/include/zenoh-pico/collections/refcount.h` @
  `type##_t *v = (type##_t *)z_malloc(sizeof(type##_t));` and
  `vendor/zenoh-pico/src/collections/refcount.c` @ `*cnt = z_malloc(sizeof(_z_inner_rc_t));`),
  and a second reference for the callback
  (`vendor/zenoh-pico/include/zenoh-pico/collections/refcount.h` @
  `name##_rc_t *c = (name##_rc_t *)z_malloc(sizeof(name##_rc_t));`);
- the places of its queue (`vendor/zenoh-pico/src/collections/ring.c` @
  `r->_val = (void **)z_malloc(sizeof(void *) * capacity);`; here `Ring::with_capacity`);
- one cell per element the callback hands it
  (`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @
  `elem_owned_type *internal_elem = (elem_owned_type *)z_malloc(sizeof(elem_owned_type));`): an
  element the heap refuses is lost with a log line, and nothing tells the program.

When it is full, the fifo's push waits for the program in the multi-threaded arm, which holds the
thread that delivers (the read task, or the program's own drive thread, which then never returns)
(`vendor/zenoh-pico/src/collections/fifo_mt.c` @
`_Z_RETURN_IF_ERR(_z_condvar_wait(&f->_cv_not_full, &f->_mutex))`), and drops the new element in
the single-threaded one (`vendor/zenoh-pico/src/collections/fifo_mt.c` @
`_z_fifo_push_drop(&f->_fifo, (void *)elem, element_free);`); the ring drops its oldest. Neither
counts what it lost. Its receive (`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @
`static inline z_result_t z_##handler_name##_recv(`, and its try,
`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @
`static inline z_result_t z_##handler_name##_try_recv(`) waits with no bound or not at all;
zenoh's handlers have a receive that waits until a deadline (`FifoChannelHandler::recv_deadline`,
`zenoh/src/api/handlers/fifo.rs` @ `pub fn recv_deadline(&self, deadline: Instant)`, and
`RingChannelHandler::recv_deadline`, `zenoh/src/api/handlers/ring.rs` @
`pub fn recv_deadline(&self, deadline: Instant)`, at the pinned 1.10.2), zenoh-pico has none.

## 2. The doors

Behind a new capability `placed-channels` (Kconfig `WZ_CAP_PLACED_CHANNELS`, header macro
`ZEXT_FEATURE_PLACED_CHANNELS`): wz's own, off by default and in the zenoh-pico preset, as upstream
has no such doors. One family per element kind, `K` one of `sample`, `query` (with
`Z_FEATURE_QUERYABLE`) and `reply` (with `Z_FEATURE_QUERY`):

```c
typedef uint8_t zext_channel_full_t;
#define ZEXT_CHANNEL_FULL_REFUSE 0      /* the newest is refused, the held ones kept (a fifo) */
#define ZEXT_CHANNEL_FULL_DROP_OLDEST 1 /* the oldest is dropped for the newest (a ring) */

typedef struct zext_channel_options_t {
  size_t struct_size;        /* SIZED STRUCTS: read, and written by *_default */
  size_t capacity;           /* elements held at once, at least 1; default 256 */
  zext_channel_full_t full;  /* default ZEXT_CHANNEL_FULL_REFUSE */
} zext_channel_options_t;

typedef struct zext_channel_counts_t {
  size_t struct_size;        /* SIZED STRUCTS: written */
  size_t capacity;
  size_t held;               /* elements held now */
  size_t most_held;          /* the most held at once */
  uint64_t taken;            /* elements the callback put in */
  uint64_t refused;          /* refused for want of a free place (REFUSE) */
  uint64_t dropped;          /* held ones dropped for a newer (DROP_OLDEST) */
  uint64_t not_kept;         /* lost because their copy found no room (THE ELEMENTS) */
  bool closed;               /* the callback has been dropped */
} zext_channel_counts_t;

typedef struct zext_owned_channel_K_t { void *_channel; } zext_owned_channel_K_t;
typedef struct zext_loaned_channel_K_t { void *_channel; } zext_loaned_channel_K_t;
typedef struct zext_moved_channel_K_t { zext_owned_channel_K_t _this; } zext_moved_channel_K_t;

void zext_channel_options_default(zext_channel_options_t *options);
bool zext_channel_storage_held(const void *storage);

z_result_t zext_channel_K_storage_size(const zext_channel_options_t *options, size_t *out_bytes);
z_result_t zext_channel_K_new_in(z_owned_closure_K_t *callback, zext_owned_channel_K_t *channel,
                                 void *storage, size_t len, const zext_channel_options_t *options);
z_result_t zext_channel_K_try_recv(const zext_loaned_channel_K_t *channel, z_owned_K_t *out);
#if Z_FEATURE_MULTI_THREAD == 1
z_result_t zext_channel_K_recv(const zext_loaned_channel_K_t *channel, z_owned_K_t *out,
                               const z_clock_t *deadline);
#endif
z_result_t zext_channel_K_get_counts(const zext_loaned_channel_K_t *channel,
                                     zext_channel_counts_t *out);
const zext_loaned_channel_K_t *zext_channel_K_loan(const zext_owned_channel_K_t *channel);
zext_moved_channel_K_t *zext_channel_K_move(zext_owned_channel_K_t *channel);
void zext_channel_K_drop(zext_moved_channel_K_t *channel);
void zext_internal_channel_K_null(zext_owned_channel_K_t *channel);
bool zext_internal_channel_K_check(const zext_owned_channel_K_t *channel);
```

**The storage.** `zext_channel_K_storage_size` answers the bytes a channel of these options takes: the
channel's state (its lock, its condition variable, its counts) and `capacity` places of one
word each: a place holds the handle of the element kept, and a receive lays the owned element out
again in the program's `z_owned_K_t`, so a place takes the same word on every target. `zext_channel_K_new_in` lays the channel out over the program's
`storage` of `len` bytes, aligned to 16, and writes the callback, a closure of the kind, and the
handle. From then on the storage is the library's until both the handle and the callback have been
dropped; `zext_channel_storage_held` answers whether it still is. Answers of `new_in`: `Z_OK`;
`Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for storage not aligned to 16, a capacity of 0, a
`full` this library does not have, or a `struct_size` short of the base;
`ZEXT_ERR_UNSUPPORTED` for a longer struct with a member set this library does not have;
`_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a `len` under what `bytes` answers. A refused place writes
nothing at `storage` and leaves the callback and the handle null. `bytes` answers the same
codes, `out_bytes` 0 on each, and `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a size past `size_t`.

**The callback** goes to any door that takes a closure of its kind (`z_declare_subscriber`,
`z_declare_queryable`, `z_get`, `z_querier_get`, `z_liveliness_get`, the advanced and the
liveliness subscribers) or is dropped (`z_closure_K_drop`). Each call keeps a copy of the element
it is lent, as `z_K_take_from_loaned` does, and puts it in the next free place. It never waits and
calls no code of the program. With every place held, `REFUSE` refuses the newest without copying
it and `DROP_OLDEST` drops the oldest held for it; either is counted. Its drop closes the channel:
a receive takes what is still held and then answers `Z_CHANNEL_DISCONNECTED`. Once the handle has
been dropped the callback keeps nothing.

**The receives.** `try_recv` and `recv` null `out` and then move the oldest element into it:
`Z_OK`. With nothing held, `try_recv` answers `Z_CHANNEL_NODATA` at once; `recv` waits for an
element or the close until `deadline`, an absolute reading of the clock `z_clock_now` reads (the
type `z_condvar_wait_until` takes), and answers `Z_CHANNEL_NODATA` once it has passed; a NULL
`deadline` waits with no bound, as `select` reads a NULL timeout. An element held when the call
begins is taken even when the deadline has passed. A closed channel with nothing held answers
`Z_CHANNEL_DISCONNECTED`. `Z_ERR_NULL` for a NULL channel or `out`, or a channel in its null
state. `recv` is declared and exported in the multi-threaded arm only: in the single-threaded arm
nothing can put an element in while the program waits, as zenoh-pico's own receive there is a try
(`vendor/zenoh-pico/src/collections/fifo_mt.c` @ `void *src = _z_fifo_pull(&f->_fifo);`).

**The handle.** `counts` writes what the channel has done (`zext_channel_counts_t`, SIZED
STRUCTS); `loan` and `move` are casts; `drop` nulls the handle and drops the elements still
held, after which the callback keeps nothing; `null` and `check` as every owned type's.

## 3. Behaviour on the two engines

The channel is the library's code over the program's storage, on no engine: it is the same on
both. What differs is what is outside it, as for every callback:

- **The thread that puts.** A callback runs on the thread that delivers (`zext.h`, CALLBACKS): on
  the cooperative engine the read task, or in the single-threaded arm and in a session the
  application drives the thread inside `zp_read`, `zp_spin_once` or `zext_session_step`, or a
  thread whose put reached a local subscriber; on the tokio engine the engine's own thread. A
  receive that waits on the thread that would deliver (a drive thread, a callback) waits until its
  deadline: it is answered by another thread's put or by the deadline.
- **The element's copy.** It is `z_K_take_from_loaned`'s: on the cooperative engine from the
  object pools (`zext.h`, FIXED POOLS), so a put and a receive allocate nothing; on the tokio
  engine from the heap, as every owned element there is. A copy refused for want of room (a pool
  with no free slot, a payload block refused) leaves the channel as it was and is counted in
  `not_kept`.
- **No heap.** `place`, the callback's put but for the copy, the receives, `counts` and `drop`
  allocate nothing on either engine: the lock and the condition variable are made in the storage
  (`wz_capi_port::os::mutex_in`, `condvar_in`), as a kernel's are made where they stay. So the
  capability builds in the `capi-nostd` library and in a Zephyr image as it does on a host.

## 4. Why this shape is the one that does not change

- **The bytes are asked, not computed by the program.** The channel's state is the library's: a
  later library may lay it out otherwise, need another word for its lock on another kernel, or
  grow its counts, and a program that asks `zext_channel_K_storage_size` at its start is right for each.
  No macro computes the size at compile time, because a macro would freeze the layout into every
  program built with it; a program with static storage reserves a buffer and checks it against
  `bytes` once, as it checks `zext_object_pool_storage_size` before `zext_object_pool_place`, whose
  alignment of 16 it shares.
- **The options and the counts are sized structs.** A behaviour of a full channel that is not
  here (a put that waits, for a producer that may) is a new value of `full`; a new count is a
  member at the end of `zext_channel_counts_t`. Neither changes a door.
- **The fifo and the ring are one type.** They differ only in what a full channel does
  (`FullPolicy` in `handlers.rs` says it of zenoh-pico's own), so that is an option and not a
  type: a third behaviour adds no type and no door. The element kind stays in the type, as
  zenoh-pico's handler types carry it, so a receive into the wrong owned type does not compile.
- **The deadline is absolute and on zenoh-pico's own clock type.** A loop that receives until a
  cycle's end passes one deadline to every call and never computes what is left; `z_clock_t` is
  what `z_condvar_wait_until` takes and what the periodic run API's cycle is read with (`zext.h`,
  the periodic run API, step 4). A NULL deadline for no bound is the reading C programs know.
- **A full channel refuses by default and says so.** A put that waits holds the thread that
  delivers, which in a session the application drives is the thread that would receive, so it can
  never be the default of a channel made for a program without a heap; a put that drops silently
  is what the debt names. `refused`, `dropped` and `not_kept` make every lost element a count.
- **The handle and the callback hold the storage together, with no counter block.** Each holds
  it until it is dropped, under the channel's own lock, so no reference count needs memory of its
  own, and the program can ask whether its storage is free again.

## 5. Left out, and why

- **A deadline on zenoh-pico's own channel types** (`z_owned_fifo_handler_reply_t` and its
  siblings) is not added. Those types are made by zenoh-pico's inline header code around a cell
  and a counter block of the heap; a door that reached into them would make zenoh-pico's inline
  layout (`_z_fifo_handler_reply_rc_t` and the handler struct) a contract of wz's, and a program
  that wants a deadline has the channel of this note. It is an addition the frozen surface allows
  later, if the owner wants zenoh's `recv_deadline` on zenoh-pico's own types.
- **The release library** (`configs/profiles/host-peer-ext.conf`, `RELEASE_DOORS` in
  `scripts/lib/pico_windows_package.py`) does not carry the capability yet: a door carried there
  is held to bytes measured on the release's Windows host, which this lane cannot measure. Turning
  it on there is the main session's step.
- **A reading of the allocations of a put and a receive** (a family of
  `crates/wz-capi-pico/tests/no_heap_after_open.rs`, Layer C1nh) is not added: a family enters
  that reading with its row of `deploy/no_heap_ratchet.json`, which the lane's own run writes, and
  this item ran neither. The claim of section 3 stands on the code: nothing in `placed_channel.rs`
  allocates, and the copy is the object pools' on the cooperative engine, whose refusal the tests
  read as `not_kept`.

## 6. Tests

Through the exported doors, each failing without the door: `bytes` and `place` under the sized
rule and each refusal (misaligned storage, too short, capacity 0, an unknown `full`), the storage
untouched on each; a put kept and received in order; a full `REFUSE` channel refusing the newest
and a full `DROP_OLDEST` one dropping the oldest, each counted; `try_recv` on an empty channel;
`recv` answering `Z_CHANNEL_NODATA` at its deadline and not before, taking an element another
thread puts while it waits, and waking at the close; a receive after the callback's drop taking
what is held and then answering `Z_CHANNEL_DISCONNECTED`; a handle dropped first dropping what is
held and the callback keeping nothing after; the storage held until both are dropped and free
after, in either order; and over two sessions on loopback TCP, on each engine, a queryable whose
queries arrive in a query channel and a get whose replies arrive in a reply channel, received with
a deadline on the program's thread, a reply channel of one place refusing the replies after the
first, and a subscriber whose samples arrive in a ring of two places that keeps the newest.
