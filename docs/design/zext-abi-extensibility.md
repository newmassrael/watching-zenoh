# zext: structs that can grow, the cause of a lost link, and the library's log

Three changes to `zext.h` (`crates/wz-capi-core/include/zext.h`) before the header is frozen. The first
is what makes the other two, and every later addition, possible without breaking a program built
against an earlier header. This note fixes the rule, the doors and the tests before the code.

## 1. Every zext struct carries its size

**The hazard.** `zext_transport_new` and `zext_time_base_new` copy a table of the program's calls
(`zext_transport_t`, `zext_time_base_t`). The table has no size, so a member added later is read
past the end of a table a program built against the earlier header allocated: the library reads
memory the program never wrote and calls whatever it finds there. The options structs the doors read,
and the structs the library hands the program's callbacks, have the same hazard in one direction or
the other.

**What `zext.h` already has.** The header's SIZED STRUCTS rule (top of `zext.h`, `crates/wz-capi-pico/src/sized.rs`)
covers the structs a door writes into the program's memory: `size_t struct_size` first, set by the
program; a door writes no byte past it, sets it to the bytes written, and refuses one short of the
struct's base with `Z_EINVAL`, writing nothing; the object pool's counts are read up to it, a count
past it read as 0. Every result struct of `zext.h` is under it already: `zext_event_t`,
`zext_resource_reading_t`, `zext_segment_result_t`, `zext_e2e_verdict_t`, `zext_instance_key_t`,
the replay publisher's and subscriber's counts, the object pool's counts and classes,
`zext_message_entry_t`, `zext_session_memory_t` and its rows, and the three interface structs
(`uint32_t struct_size`). This note's first version counted 22 result structs without a size: that
was wrong, read from the struct names and not from their members, and is corrected here.

**This item extends the same rule** to the structs it does not reach yet, under the same member name,
`struct_size`, and a reading side in `sized.rs` beside the writing one:

- **A struct the library reads** (`In`, the extensible-struct reading of the Linux kernel's
  `copy_struct_from_user`): `min(struct_size, its own sizeof)` bytes are read into a zeroed struct
  of the library's layout, so a member past the program's size reads as zero (a call as NULL, an
  option as its default where zero is the default, as each struct states); a `struct_size` under the
  struct's base is refused with `Z_EINVAL`; a larger one is taken only when every byte past the
  library's struct is zero, else refused with `ZEXT_ERR_UNSUPPORTED` (-10), since a program that sets a
  member expects it to act.
- **An options struct's `*_default`** writes the library's defaults up to `min(struct_size, sizeof)`,
  leaving `struct_size` and the program's bytes past the library's struct as they were: the program
  zeroes its struct and sets `struct_size` before it asks (`{.struct_size = sizeof o}`), so a door then
  reads a member this library does not have as unset, and refuses one the program set. Writing
  nothing past the library's own struct keeps a `struct_size` the program never set from becoming a
  write over the program's memory. A `struct_size` under the base is written nothing (the door the
  options go to refuses them).
- **A struct the library hands the program's callback** (library-allocated, valid during the call):
  the library sets `struct_size` to the bytes it filled, and a program built against a later header
  reads a member only when its `offsetof` lies under `struct_size`.

**The base** of each struct is the struct as it is when it takes its size, as the header's rule says,
except the two callback tables, whose base ends after their last required call, so a table without
the optional calls is a whole table.

| Struct | Side | Base ends after |
|---|---|---|
| `zext_transport_t` | read | `close` (`drained`, `drop` optional) |
| `zext_time_base_t` | read | `now_ns` (`drop` optional) |
| `zext_segment_put_options_t` | read, `*_default` | the whole struct |
| `zext_e2e_sender_options_t` | read, `*_default` | the whole struct |
| `zext_e2e_receiver_options_t` | read, `*_default` | the whole struct |
| `zext_instance_keyer_options_t` | read, `*_default` | the whole struct |
| `zext_replay_serve_options_t` | read, `*_default` | the whole struct |
| `zext_replay_subscriber_options_t` | read, `*_default` | the whole struct |
| `zext_message_payload_options_t` | read, `*_default` | the whole struct |
| `zext_replay_shape_t` | read | the whole struct |
| `zext_stream_loss_t` | handed to a callback | the whole struct |
| `zext_declaration_event_t` | handed to a callback (and its mirror in `wz-capi-pico-ext`) | the whole struct |
| `zext_session_step_report_t` | written by its door | the whole struct |
| `zext_replay_sample_t` | handed to a callback | the whole struct |
| `zext_object_pool_counts_t` | read (sized already) | unchanged; its reading moves onto `In`, which adds the refusal of a non-zero tail |

**Fixed, not sized**, because the program allocates arrays of them and a per-element size would make
the stride the library's guess: `zext_stream_slot_t` and `zext_replay_publisher_slot_t` (opaque storage
rows, whose size is frozen with the header as the size of a `pthread_mutex_t` is: a library that needs
more per row takes a new type and door) and `zext_proto_file_t` (a pair of strings; an extension is a
new type). A layout pin holds each size.

**Not touched:** the zenoh-pico-compatible `z_*`/`zp_*` structs, whose layout is upstream's.

**Sized first, as a `size_t`.** A struct is growable only when `struct_size` is its member 0 and a
`size_t`, which is what the C ABI baseline reads. Three structs did not have that and took it before
the freeze, their other members kept in their order (ABI revision 7,
`crates/wz-capi-pico/src/revision.rs`): `zext_session_step_report_t` had no size, and is a result
struct written through `sized.rs`'s `Out` (`Z_EINVAL` for a short one, the session not stepped);
`zext_declaration_event_t` and `zext_stream_loss_t` carried a `uint32_t struct_size` in a word they had
reserved, after their first members, so the library's own size now heads them. A struct also has no
tail padding: the step report names its last two bytes `reserved` (zero), since a member a later
header appended in a compiler's padding would lie under the `struct_size` an older library writes.

**The doors' answers.** `Z_ERR_NULL` for a NULL struct or a NULL required call, as today; `Z_EINVAL` for
a `struct_size` under the base; `ZEXT_ERR_UNSUPPORTED` for a larger one with a member set this library
does not have. A door that makes a handle leaves it in its null state on each.

**Tests**, per struct and in `sized.rs` for the reading: the current size (taken whole); a struct of the
base in a buffer exactly that long, so a read past it is a fault the sanitizer and Miri lanes see (for
the callback tables, the optional calls then absent and `drop` not called); one byte under the base
and 0 (`Z_EINVAL`); larger with a zero tail (taken) and with a non-zero tail (`ZEXT_ERR_UNSUPPORTED`);
a `*_default` that writes no byte past `struct_size`, zeroes the program's tail and keeps the size;
each struct handed to a callback carrying its size. Every C program and Rust test that builds one of
these structs moves to setting `struct_size` in the same commit.

**Order of the commits:** the callback tables, then the options structs and `zext_replay_shape_t`,
then the structs handed to callbacks with the fixed ones pinned. Each commit names the debt it repays
(`debt-zext-callback-tables-not-extensible`).

A program built against the header before this change passes a struct without `struct_size`, which no
rule can tell from a size; the change is made before the freeze for that reason, and the release notes
say a program rebuilds.

## 2. Why a link went

**Today** a program's transport can say only that a link is `CONNECTED`, `CLOSED` or `WRITABLE`, and
`open`/`send` only `OK`, `WOULD_BLOCK`, `CLOSED` or `FAILED`, so whether the peer refused, reset,
timed out or was unreachable, and the stack's own error number, never reach the session.

**The cause.**

```c
typedef uint8_t zext_link_cause_kind_t;
#define ZEXT_LINK_CAUSE_UNSTATED 0
#define ZEXT_LINK_CAUSE_REFUSED 1
#define ZEXT_LINK_CAUSE_RESET 2
#define ZEXT_LINK_CAUSE_TIMEOUT 3
#define ZEXT_LINK_CAUSE_UNREACHABLE 4
#define ZEXT_LINK_CAUSE_CLOSED_BY_PEER 5
#define ZEXT_LINK_CAUSE_OTHER 255

typedef struct zext_link_cause_t {
  size_t struct_size;          /* section 1 */
  zext_link_cause_kind_t kind;
  int32_t native_code;         /* the stack's own number (errno, a WSA code, ...); 0 if none */
} zext_link_cause_t;
```

**From the program's transport:** `zext_transport_failed(transport, link, const zext_link_cause_t *)`
states the cause of the link's failure. Called from inside `open` or `send` before it answers
`FAILED` or `CLOSED`, or before `zext_transport_event(..., CLOSED)`, it is the cause the session
records for that close; a second call before the close replaces the first; on a link that is not
closing it is kept for its close. Answers as `zext_transport_event`'s, plus section 1's for the struct.
A close with no cause stated is `UNSTATED`.

**From the system's sockets:** the host links map their error number the same way
(`ECONNREFUSED`/`WSAECONNREFUSED` → `REFUSED`, `ECONNRESET` → `RESET`, `ETIMEDOUT` → `TIMEOUT`,
`ENETUNREACH`/`EHOSTUNREACH` → `UNREACHABLE`, an orderly end of stream → `CLOSED_BY_PEER`, any
other → `OTHER`), the number kept as `native_code`; one table in the host runtime, so both paths
reach the session alike.

**To the application.** zenoh-pico's link event (`z_loaned_link_event_t`) has a fixed layout with
no room for it, so the cause travels beside the event: `zext_link_event_get_cause(const
z_loaned_link_event_t *event, zext_link_cause_t *out)` answers the cause of the `DELETE` event the
link events listener is being handed, read inside the callback (a `PUT` event and a copy kept past
the callback answer `UNSTATED`). A dial that never opened produces no link event in zenoh-pico; its
cause goes to the log (item 3) and to the open's result where the open waits for it. With item 3
every link that came up and ended is a record of the log (`WARN`, module `link`: the peer's
locator where the build keeps the link's row, the kind in words and the stack's number), and an
endpoint that came to no link is one too, named by its row of the config (`endpoint 0 to dial`)
with its refusal; a dial's refusal carries no stack number yet, as the open's refusal holds none.

**Tests.** Over the program's transport (the pipe pair of the existing transport tests): each kind
stated from inside `send`, from inside `open`, and before a `CLOSED` event reaches the listener with
its kind and number; no statement reaches it as `UNSTATED`; a second statement replaces the first;
the refusals of the door. Over the system's sockets: a dial to a port nobody listens on is
`REFUSED` with the host's number; a peer that closes is `CLOSED_BY_PEER`.

## 3. The library's log, delivered to the program

**Today** the library's diagnostics (`wz_session_core::diag_warn!`, `diag_debug!`) are the `log`
facade's when the build names `wz-session-core/log`, and compiled out otherwise; zenoh-pico chooses
its log level when it is built and prints to stdout. A program has no way to receive them.

**The doors**, behind a new capability `log-sink` (wz's own, off in the zenoh-pico preset):

```c
typedef uint8_t zext_log_level_t;   /* 0 OFF, 1 ERROR, 2 WARN, 3 INFO, 4 DEBUG, 5 TRACE */

typedef struct zext_log_record_t {
  size_t struct_size;     /* written by the library: the members it filled */
  zext_log_level_t level;
  bool truncated;         /* the message was cut at LOG_MESSAGE_BYTES */
  uint16_t reserved;      /* zero */
  uint32_t dropped;       /* on the record that tells a full ring's drops: how many */
  const char *module;     /* the module that wrote it, NUL-terminated, valid during the call */
  const char *message;    /* NUL-terminated, valid during the call */
} zext_log_record_t;      /* 32 bytes on a 64-bit target, 20 on a 32-bit one */

typedef struct zext_log_sink_t {
  size_t struct_size;     /* section 1 */
  void *context;
  void (*write)(void *context, const zext_log_record_t *record);   /* required */
  void (*drop)(void *context);                                      /* optional */
} zext_log_sink_t;

z_result_t zext_log_set_callback(const zext_log_sink_t *sink);   /* NULL: no sink */
z_result_t zext_log_set_level(zext_log_level_t level);
```

The sink and the level are the process's, as the library's log is. A second sink replaces the first:
a set waits for a `write` under way on another thread, the first sink is handed nothing after it,
its `drop` runs once before the set returns, and the records the ring holds go to the second. The
level is checked before a record is formatted, so a record below it costs one comparison, and with
no sink set no record is formatted at all; the level starts at `WARN`. The two doors answer
`ZEXT_ERR_LOG_REENTERED` from inside the sink's `write` or `drop`.

**The thread a record is delivered on.** A record is formatted where it is written, into a ring of
the process (`LOG_RECORDS_HELD` records of `LOG_MESSAGE_BYTES`, both Kconfig limits), and
delivered later, by a thread that holds no lock of the library, one thread at a time: at the end of
each step of a session (in a session the application drives, on its drive thread, as the
application-driven lane defines it: `zext_session_step`, `zp_read`, `zp_spin_once`; in a session the
library drives, on its read task's thread at each pass, so a `write` that blocks stops that
session's reading) and at the return of `z_open`, `z_close` and `z_scout` on the calling thread.
So in application-driven mode no record is delivered on any thread but a drive thread, and never
inside a transport call. A delivery hands on the records the ring held when it began; one written
from inside `write` waits for the next. `write` may call any door but the two above; a step of the
session it is delivering for answers `ZEXT_ERR_STEP_REENTERED`. A full ring drops the newest record
and counts it: the next delivery hands on first one record of module `log`, `N record(s)
dropped`, its `dropped` the count. A record's module is one of a closed set of words, `session`
(what a diagnostic that names no target writes), `link`, `log` and `sce` (the statecharts'
runtime), never the path of the library's module that wrote it: a record carries no module path,
source file or line, and neither does the image that writes it.

**No heap, no `std`.** The ring and its messages are static, sized by the two limits; formatting is
`core::fmt` into a record's bytes, cut and marked `truncated` at the bound. A build without
`log-sink` has no door, no ring and no formatting: the diagnostics compile to nothing as they do
today (`wz_session_core::diag`), which the size lanes hold to zero bytes.

**Tests.** A record reaches the sink with its level, module and message; one below the level is not
formatted (a counting `Display`, as `diag`'s tests do); a message past the bound is cut and marked;
a full ring counts what it dropped; a sink replaced mid-run drops its context once; in an
application-driven session no record is delivered off the drive thread (the sink records its
thread); a build without the capability exports neither door. Unit tests of `log_sink.rs`, and
`tests/log_sink.rs` through the doors. The zero allocation of a delivery is read by the no-heap
program's subscriber with a sink set (`pico_no_heap_after_open.c`), once a release form carries the
capability. The tokio engine carries no `log-sink`: the capability's ABIs are the core's and the
pico ABI's, which `the_tokio_engine_build_advertises_no_log_sink` of `wz-capi-c` holds.

## 4. Order with the lanes that touch `zext.h`

- **cfg-file-1201** (the config file door) edits the config section of `zext.h` and adds no struct of
  this kind; it lands first, this lane rebases over it.
- **app-step-1130** (the application-driven session) adds the drive section, `ZEXT_DRIVE_*` and
  `zext_session_step_report_t`. Item 3's thread rule names its drive thread, so item 3 lands after
  it. Its report struct is a result struct of section 1, and has `struct_size` first (section 1,
  Sized first).
- **mgroup-1201** (several groups a session) adds `zext_group_options_t` and text in the transport
  section about `ZEXT_LINK_GROUP`. Item 1 changes `zext_transport_t` in the same section: item 1
  lands first (it is the one the freeze needs), and mgroup's options struct is born with `struct_size`.
- Within this lane: item 1 (section 1's order), then item 2, then item 3 once app-step-1130 has
  landed, each in its own commits, each naming the debt it repays: item 1
  `debt-zext-callback-tables-not-extensible`, item 2 `debt-app-transport-error-cause-not-carried`,
  item 3 `debt-zext-no-log-delivery`.
