# zext: structs that can grow, the cause of a lost link, and the library's log

Three changes to `zext.h` (`crates/wz-capi-core/include/zext.h`) before the header is frozen. The first
is what makes the other two, and every later addition, possible without breaking a program built
against an earlier header. This note fixes the rule, the doors and the tests before the code.

## 1. A struct the program allocates carries its size

**The hazard.** `zext_transport_new` and `zext_time_base_new` copy a table of the program's calls
(`zext_transport_t`, `zext_time_base_t`). The table has no size, so a member added later is read
past the end of a table a program built against the earlier header allocated: the library reads
memory the program never wrote and calls whatever it finds there.

**The rule** (the extensible-struct rule of the Linux kernel's `copy_struct_from_user`, used by
`openat2` and `clone3`):

- The first member is `size_t size`; the program sets it to `sizeof` of the struct as its header
  declares it. The header gives an initialiser per struct (`ZEXT_TRANSPORT_INIT`,
  `ZEXT_TIME_BASE_INIT`: `{ .size = sizeof(...) }`, every other member zero), computed in the
  program, never in the library.
- The library reads `min(size, its own sizeof)` bytes into a zeroed struct of its own layout, so a
  member past the program's size reads as zero: a call absent from an older table is NULL.
- `size` larger than the library's: the bytes past what it knows must all be zero (the program
  set none of the members this library does not have), else the call is refused with
  `ZEXT_ERR_UNSUPPORTED` (-3), since a program that sets a call expects it to be called.
- `size` smaller than the end of the last required member is refused with `Z_EINVAL` (-75), and
  so is `size` 0. The required members are fixed now and never grow: a member added later is
  optional, and its absence means what the struct meant before it existed.

**Which structs.** The callback tables of `zext.h`, which item 1 covers: exactly two.

| Struct | Required members (minimum size ends after) | Optional |
|---|---|---|
| `zext_transport_t` | `size`, `context`, `open`, `send`, `close` | `drained`, `drop` |
| `zext_time_base_t` | `size`, `context`, `now_ns` | `drop` |

Item 3 adds a third table (`zext_log_sink_t`), born with the rule.

**The same hazard elsewhere, for d9 to scope.** Every other struct a program allocates and passes by
pointer has it too, in two shapes:

- Options the program fills and the library reads, each with a `*_default` the library exports:
  `zext_segment_put_options_t`, `zext_e2e_sender_options_t`, `zext_e2e_receiver_options_t`,
  `zext_instance_keyer_options_t`, `zext_replay_serve_options_t`,
  `zext_replay_subscriber_options_t`, `zext_message_payload_options_t`, and one on a lane in flight
  (`zext_group_options_t`). Here the `*_default`
  the library exports is the worse half: it writes the library's layout into a struct the program
  sized by its own header.
- Results the library writes into the program's struct: 22 today (`zext_event_t`,
  `zext_resource_reading_t`, `zext_segment_result_t`, `zext_stream_slot_t`, `zext_stream_loss_t`,
  `zext_e2e_verdict_t`, `zext_instance_key_t`, `zext_decl_event_t`, the replay counts, slots and
  samples, the object pool's counts and classes, `zext_message_entry_t`, the session memory rows,
  `zext_interface_version_t`, `zext_session_facts_t`, `zext_runtime_facts_t`, ...), and
  `zext_session_step_report_t` on the application-driven lane.

Recommendation: the same first member and the same reading for both shapes, decided before the
freeze, landed after item 1 as its own steps: an options struct's `*_default` and every reader
honour the program's `size`; a result struct is written up to `min(size, sizeof)` and its `size`
left as the program set it, so a newer program reads which members an older library filled by its own
`offsetof` against what the library wrote (returned through a `size_t *written` where a door needs
to say it). Until d9 decides, item 1 changes the two callback tables only.

**The doors' answers** (`zext_transport_new`, `zext_time_base_new`, and item 3's door): `Z_ERR_NULL` for
a NULL struct or a NULL required call, as today; `Z_EINVAL` for a size below the minimum;
`ZEXT_ERR_UNSUPPORTED` for a larger size with a member set this library does not know. The handle
stays in its null state on each.

**Tests.** Each door is called with: the current size (taken whole); the size an older header would
give, the struct ending after its last required member (taken, the optional calls absent, and
`drop` not called); the struct in a buffer exactly that long, so a read past it is a fault the
sanitizer and Miri lanes see; a size one byte short of the minimum and size 0 (`Z_EINVAL`); a larger
size with a zero tail (taken) and with a non-zero tail (`ZEXT_ERR_UNSUPPORTED`). Every C program and
Rust test that builds a table today (`examples/c/periodic_step.c`, `own_transport.c`,
`tests/c/pico_app_transport*.c`, `sim_world.rs`, `tests/support/pipe_pair.rs`,
`tests/it/files/app_transport_doors.rs`, `tests/stability.rs`, the fuzz target `pico_transport`)
moves to the initialiser in the same commit.

A program built against the header before this change passes a struct whose first member is
`context`, which no rule can tell from a size; the change is made before the freeze for that
reason, and the release notes say a program rebuilds.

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
  size_t size;                 /* the rule of section 1 */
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
no room for it, so the cause travels beside the event: `zext_link_event_cause(const
z_loaned_link_event_t *event, zext_link_cause_t *out)` answers the cause of the `DELETE` event the
link events listener is being handed, read inside the callback (a `PUT` event and a copy kept past
the callback answer `UNSTATED`). A dial that never opened produces no link event in zenoh-pico; its
cause goes to the log (item 3) and to the open's result where the open waits for it. With item 3
every recorded cause is also a record of the log (`WARN`, the link's locator, the kind, the
number).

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
  size_t size;            /* written by the library: the members it filled */
  zext_log_level_t level;
  const char *module;     /* the module that wrote it, NUL-terminated, static */
  const char *message;    /* NUL-terminated, valid during the call only */
  uint32_t dropped;       /* records lost before this one since the last delivered */
  bool truncated;         /* the message was cut at ZEXT_LOG_MESSAGE_BYTES */
} zext_log_record_t;

typedef struct zext_log_sink_t {
  size_t size;            /* section 1 */
  void *context;
  void (*write)(void *context, const zext_log_record_t *record);   /* required */
  void (*drop)(void *context);                                      /* optional */
} zext_log_sink_t;

z_result_t zext_log_set_callback(const zext_log_sink_t *sink);   /* NULL: no sink */
z_result_t zext_log_set_level(zext_log_level_t level);
```

The sink and the level are the process's, as the library's log is. A second sink replaces the first
(the first's `drop` runs once its last record is delivered). The level is checked before a record is
formatted, so a record below it costs one comparison; the level starts at `WARN`.

**The thread a record is delivered on.** A record is formatted where it is written, into a ring of
the process (`LOG_RECORDS_HELD` records of `ZEXT_LOG_MESSAGE_BYTES`, both Kconfig limits), and
delivered later, by a thread that holds no lock of the library: at the end of each step of a
session (in a session the application drives, on its drive thread, as the application-driven lane
defines it: `zext_session_step`, `zp_read`, `zp_spin_once`; in a session the library drives, on its
read task's thread at each pass) and at the return of `z_open` and `z_close` on the calling thread.
So in application-driven mode no record is delivered on any thread but a drive thread, and never
inside a transport call. `write` may call any door but the two above; it must not block for long. A
full ring drops the newest record and counts it in the next delivered one's `dropped`.

**No heap, no `std`.** The ring and its messages are static, sized by the two limits; formatting is
`core::fmt` into a record's bytes, cut and marked `truncated` at the bound. A build without
`log-sink` has no door, no ring and no formatting: the diagnostics compile to nothing as they do
today (`wz_session_core::diag`), which the size lanes hold to zero bytes.

**Tests.** A record reaches the sink with its level, module and message; one below the level is not
formatted (a counting `Display`, as `diag`'s tests do); a message past the bound is cut and marked;
a full ring counts what it dropped; a sink replaced mid-run drops its context once; in an
application-driven session no record is delivered off the drive thread (the sink records its
thread); a build without the capability exports neither door.

## 4. Order with the lanes that touch `zext.h`

- **cfg-file-1201** (the config file door) edits the config section of `zext.h` and adds no struct of
  this kind; it lands first, this lane rebases over it.
- **app-step-1130** (the application-driven session) adds the drive section, `ZEXT_DRIVE_*` and
  `zext_session_step_report_t`. Item 3's thread rule names its drive thread, so item 3 lands after
  it. Its report struct is a result struct of section 1: if d9 extends the rule, the report gains
  `size` before the freeze, by that lane or by this one once it has landed.
- **mgroup-1201** (several groups a session) adds `zext_group_options_t` and text in the transport
  section about `ZEXT_LINK_GROUP`. Item 1 changes `zext_transport_t` in the same section: item 1
  lands first (it is the one the freeze needs), and mgroup's options struct is born with `size`
  if d9 extends the rule.
- Within this lane: item 1 (the two tables, their initialisers, every program that builds one),
  then item 2, then item 3, each in its own commits.
