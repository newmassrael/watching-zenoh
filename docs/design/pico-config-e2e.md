# End-to-end protection stated in a pico config

A pico C ABI program protects and judges its messages end to end with doors it calls itself today:
it makes a sender (`zext_e2e_sender_new` or `zext_e2e_sender_from_catalog`) and a receiver, protects
each payload before `z_put` and judges each frame its subscriber hands it. This note states the
member of the config document (and so of the config file, `pico-config-file.md`) that states the
same per key expression, and what the library then does on its own. It fixes the format, the
behaviour and the four rules before the code; the points marked **Decision** are open.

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

**Decision D1**: this shape (`zext/e2e` with `node` and `catalog`) against a new per-key format.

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
counter. A publisher resolves its message once, when it is declared; `z_put` looks the key up in a
table sorted at the open. `z_delete` carries no payload and is not protected. A message of the
catalog with an instance key is refused in this first form (the stream of an instance is a
statement `z_put` has no place for).

**Receiving.** A sample a subscriber of the session receives on such a message's key is judged by
the message's receiver before the program's closure runs, at the session's clock in milliseconds
(its time base where the config states one). The closure gets the sample as it arrived, the frame
whole, as a zenoh-pico peer would hand it, and reads the verdict with a new door:

```c
z_result_t zext_sample_get_e2e_verdict(const z_loaned_sample_t *sample, zext_e2e_verdict_t *out);
```

Z_OK with the verdict (whose `payload_offset` and `payload_len` name the body); `ZEXT_ERR_NOT_FOUND`
for a sample of a key no protected message of the node names. A frame that fails is handed on with
its verdict, as `zext_e2e_receiver_judge` hands it: whether it reaches the application is the
program's choice. This is the shape `zext_replay_subscriber` already hands (the frame, and a verdict
that names the body).

**Decision D2**: the closure gets the frame whole and the verdict door, against a sample whose payload
is the body alone.

**Supervision.** Each frame judged intact marks its stream received. The program reaches the
session's supervisor with

```c
const zext_loaned_stream_supervisor_t *zext_session_get_stream_supervisor(const z_loaned_session_t *session);
```

(NULL when the node supervises no message) and sets its loss callback, condition and senders present
with the supervisor's own doors, and polls it as it polls one it made.

**Decision D3**: the supervisor reached through the session, against a callback and condition stated
on the config.

## 3. The four rules

**Rule 1, call order.** `zext/e2e` is part of the `zext` layer: a second document replaces the
first's member; a document without it keeps no protection the first stated. No other door states it
on a config in this form. A sender or receiver the program makes itself with the existing doors is
its own: the session's sender on a message and one the program made keep two counters, and the
program that does both protects twice.

**Rule 2, unknown names refused.** `node` and `catalog` are the member's only names; the catalog
reader refuses every name its schema does not have (`additionalProperties: false` at each level),
with the refusal word and the JSON pointer it gives `zext_message_catalog_new`. A `node` the catalog
does not name, a protected message of the node whose profile states no `frame.max_bytes` (the area
it is written into is made at the open), and a message with an instance key are refused.

**Rule 3, the file.** As for every member: `zext_config_apply_file` reads the file and hands its
text to the same reader.

**Rule 4, all or nothing.** The member is read whole, the catalog judged against the process's
`MESSAGE_CATALOG_ENTRIES` and the build's limits, and the node's senders and receivers made and
dropped once, before the layer is written: a refused document leaves the config as it was. The
config keeps the judged catalog (shared by `z_config_clone`), and the open makes the session's own.

## 4. Build and memory

A capability, `config-e2e`, implies `config-document`, `message-catalog`, `e2e-sender` and
`e2e-receiver`; the supervisor and its door need `e2e-supervision` as well, and a supervised message
in a build without it is protected and judged but not supervised. A build without `config-e2e`
refuses `zext/e2e` by key path. The release build compiles it; nothing runs unless a document
states the member.

The catalog is read, and allocates, when the document is applied, before the open. The open makes
the senders, receivers, frame areas and supervisor slots, sized by the catalog. After the open a
put and a reception allocate nothing: the frame is written into its area and judged in the
receiver's state.

**Decision D4**: one capability `config-e2e`, compiled by the release build.

## 5. Where the code goes

- `src/config_e2e.rs`: the member's reader (rule 2 and 4) and the session's table of messages.
- `src/config_policy.rs`: the walker hands `zext/e2e` to it; `src/config.rs`: the field of
  `ConfigState` that keeps the judged catalog.
- `src/session_ext.rs`: the table the open makes; `src/pubsub.rs`: the put and the sample's verdict.
- `zext/config.h` (the member), `zext/e2e.h` (the two doors), a sample document and C example.
