# End-to-end protection stated in a zenoh-pico config

Status: reference, 2026-12-07.

A pico C ABI program protects and judges its messages end to end with doors it calls itself today:
it makes a sender (`zext_e2e_sender_new` or `zext_e2e_sender_from_catalog`) and a receiver, protects
each payload before `z_put` and judges each frame its subscriber hands it. This note states the
member of the config document (and so of the config file, `pico-config-file.md`) that states the
same per key expression, and what the library then does on its own: the format, the behaviour,
the four rules, the decisions taken (section 6) and the forms this first one does not take yet
(section 7).

## 1. The member: the deployment's message catalog and the node this program is

```json5
{
  mode: "peer",
  zext: {
    e2e: {
      node: "node-a",
      catalog: {                       // deploy/message-catalog.schema.json, unchanged
        nodes: [{ name: "node-a", address: 1 }, { name: "node-b", address: 2 }],
        e2e_profiles: { "demo-a": { /* crates/wz-app-schema/src/e2e_profile.rs */ } },
        supervision: { start_delay_ms: 500 },
        messages: [{
          key_expr: "demo/a/speed", id: 1, publishers: ["node-a"], subscribers: ["node-b"],
          period_ms: 10, protection: { profile: "demo-a", values: { /* ... */ } },
          supervision: { factor: 3 },
        }],
      },
    },
  },
}
```

The catalog is the one statement of a deployment's messages the library already reads and judges
(`zext_message_catalog_new`, `deploy/message-catalog.schema.json`): per message its literal key
expression, its profile and header values, its publishers and subscribers, the senders a receiver
binds slots to, its period and its supervision. A second format stating the same per key would be
two statements of one deployment that can disagree, so the member embeds the catalog as it is and
names the node the program runs as. Every node of the deployment hands the same catalog and its own
`node`.

**Decision D1** (taken): this shape (`zext/e2e` with `node` and `catalog`), not a new per-key
format.

The repository carries the format and synthetic values only: the sample document beside the C
example uses the synthetic profile of `e2e_profile.rs`'s tests, and a deployment's own profiles
and values stay in its files, outside this tree.

## 2. What the library does with it

At the open, for the node named, the session makes from the catalog:

- for each protected message the node PUBLISHES, a sender (`Catalog::sender`) and a frame area of
  the profile's `frame.max_bytes`;
- for each protected message the node SUBSCRIBES to, a receiver (`Catalog::receiver`, one slot per
  listed sender);
- with `e2e-supervision`, one stream supervisor over the rows of every supervised message it
  subscribes to (`Catalog::supervision_rows`), started with the catalog's start delay.

**Sending.** `z_put`, `zext_put` and `z_publisher_put` on a key expression that is such a message's
key protect the payload under the message's sender, on its stream 0, and put the frame. The frame is
written into the message's area under the sender's lock, which is held until the frame is handed to
the engine, so the counters go out in the order they were taken. A payload the profile refuses (too
long for the length field or for `frame.max_bytes`) is refused with `Z_EINVAL` and consumes no
counter. Every put looks its key up in the table the open sorted, a publisher's too: the table is
the session's, reached through the engine (`SampleJudge::protect` of `wz-session-core`), and a
publisher holds no row of its own. `z_delete` carries no payload and is not protected. A session
delivers its own put to its own subscribers inside the put, so a closure that puts on the same
message again would wait on the lock its own put holds: the row notes the thread that holds it, and
that put is refused with `ZEXT_ERR_UNSUPPORTED`, nothing sent. A session's streams count on past
the counter's largest value (`Rollover::Wrap`), which a judge reads as a step of one, as a session
runs for as long as its program does.

**Receiving.** A sample of such a message's key the session hands out is judged by the message's
receiver ONCE, before the first of the program's closures runs, at the host's monotonic clock in
milliseconds from the open; every subscriber the sample reaches reads that one verdict, which rides
the session's record of the sample (`SampleRef::verdict`, `sample-verdict` of `wz-session-core`),
asked of the session's judge at the engine's one hand-out point (`call_pinned` of
`wz-capi-coop`). The judge is a field of the session's config, absent without the capability, so a
build without it pays nothing. The closure gets the sample as it arrived, the frame
whole, as a zenoh-pico peer would hand it, and reads the verdict with a new door:

```c
z_result_t zext_sample_get_e2e_verdict(const z_loaned_sample_t *sample, zext_e2e_verdict_t *out);
```

Z_OK with the verdict (whose `payload_offset` and `payload_len` name the body); `ZEXT_ERR_NOT_FOUND`
for a sample of a key no protected message of the node names. A frame that fails is handed on with
its verdict, as `zext_e2e_receiver_judge` hands it: whether it reaches the application is the
program's choice. This is the shape `zext_replay_subscriber` already hands (the frame, and a verdict
that names the body).

`ZEXT_ERR_NOT_FOUND` too for a delete, a frame of no stream of its message, and a sample the
program kept past its callback (`z_sample_clone`): the verdict lives in the record of the call.

**Decision D2** (taken): the closure gets the frame whole and the verdict door, not a sample whose
payload is the body alone.

**Supervision.** Each frame judged intact and new (`Ok`, `First`, and `OutOfRange` with no
failed check) marks its stream received; a repeated frame and a counter error do not. The program reaches the
session's supervisor with

```c
zext_loaned_stream_supervisor_t *zext_session_get_stream_supervisor(const z_loaned_session_t *session);
```

(NULL when the node supervises no message) and sets its loss callback, condition and senders present
with the supervisor's own doors, and polls it as it polls one it made.

The session holds the supervisor until `z_close`; the program never drops it.

**Decision D3** (taken): the supervisor reached through the session, not a callback and condition
stated on the config.

## 3. The four rules

**Rule 1, call order.** `zext/e2e` is part of the `zext` layer: a second document replaces the
first's member; a document without it keeps no protection the first stated. No other door states it
on a config in this form. A sender or receiver the program makes itself with the existing doors is
its own: the session's sender on a message and one the program made keep two counters, and the
program that does both protects twice.

**Rule 2, unknown names refused.** `node` and `catalog` are the member's only names; the catalog
reader refuses every name its schema does not have (`additionalProperties: false` at each level),
with the refusal word and the JSON pointer it gives `zext_message_catalog_new`, logged with the
member's path (`zext/e2e/catalog/...`). A form the catalog door refuses and a `node` the catalog
does not name answer `ZEXT_ERR_CONFIG_INVALID_VALUE`; a catalog of a shape this form does not take
yet (section 7) answers `ZEXT_ERR_UNSUPPORTED`, the key path of the shape logged, so a program
tells a document that is wrong from one that is ahead of the library. A runtime document
(`zext_runtime_limits_apply_document`) refuses the member.

**Rule 3, the file.** As for every member: `zext_config_apply_file` reads the file and hands its
text to the same reader.

**Rule 4, all or nothing.** The member is read whole, the catalog judged against the process's
`MESSAGE_CATALOG_ENTRIES` and the build's limits, and the node's table made and dropped once,
before the layer is written: a refused document leaves the config as it was. The config keeps the
judged catalog (shared by `z_config_clone`), and each open makes the session's own table.

## 4. Build and memory

A capability, `config-e2e`, implies `config-document`, `message-catalog`, `e2e-sender` and
`e2e-receiver`; the supervisor and its door need `e2e-supervision` as well, and a supervised message
in a build without it is protected and judged but not supervised. A build without `config-e2e`
refuses `zext/e2e` by key path. Nothing runs unless a document states the member.

The catalog is read, and allocates, when the document is applied, before the open. The open makes
the senders, receivers, frame areas and supervisor slots, sized by the catalog. After the open a
put and a reception allocate nothing: the frame is written into its area and judged in the
receiver's state.

The `config-e2e` family of `deploy/no_heap_ratchet.json` reads what a put and a judged reception
of a pair opened from such a document allocate after the open.

**Decision D4** (taken): one capability `config-e2e`. The size-held host profiles
(`host-peer-ext-admin`, its single-threaded arm and `host-peer-ext`) leave it off: a landing may
not grow their library (owner, 2026-12-07), so the capability joins them in the step that pays its
bytes back, with its row of `RELEASE_DOORS`, its rows of `deploy/pico_host_ceiling.json`, the
reading of its no-heap family and a C example run by the profile's test. Until then the
`host-peer-all` profiles carry it.

## 5. Where the code is

- `wz-session-core`: `frame_verdict.rs` (the verdict as a value, and `ProtectRefused`), the
  `SampleJudge` trait of `sink.rs` (`judge` and `protect`) and the record's `verdict`.
- `wz-capi-coop`: the judge of the session's config (`SessionSampleJudge`), asked once in
  `call_pinned`, and `CoopEngine::sample_judge` for the put paths.
- `wz-capi-pico`: `src/config_e2e.rs` (the member's statement, the session's table, the put and
  the two doors), the walker's `e2e` arm of `src/config_policy.rs`, the table the open makes
  (`src/session.rs`, `src/session_ext.rs`) and the put paths of `src/pubsub.rs`.
- `zext/config.h` (the member), `zext/e2e.h` (the two doors).

## 6. Decisions taken

- R1: the record carries the verdict as a concrete `Option<&Verdict>` field, not a type
  parameter.
- R2 (a): the judge is an optional field of the session's config, asked once per sample in
  `call_pinned`; a build without the capability has no field and pays nothing.
- R3 (a): the test of the hand-out reaches a sample by a wildcard subscriber and a literal one
  and reads one verdict in both.

## 7. Forms this one does not take yet

Each answers `ZEXT_ERR_UNSUPPORTED` with its key path logged, and is a later form of the member:

- a message with an instance key (`/instance_key`): the stream of an instance is a statement
  `z_put` has no place for;
- a message with a segment profile (`/segment_profile`);
- senders named for a message the node receives, in a build without `e2e-sender-demux`
  (`/senders`);
- a protection whose profile states no frame bound (`/protection/profile`): the area the frame is
  written into is made at the open;
- the session's time base for the judges and the supervisor, where the config states one: this form
  reads the host's monotonic clock;
- the verdict of a sample the program kept (`z_sample_clone`), which answers `ZEXT_ERR_NOT_FOUND`.
