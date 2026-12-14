# zext: what a write states, a live entity's settings, an encoding's parts, a locality's reach

The C ABI is frozen once the extension surface covers what a program compares against
(`debt-capi-surface-not-frozen`); this note fixes the doors that pay `debt-capi-ext-publication-options`
before any of them is written. Every door here is new frozen surface, so each section says why its
shape is the one that does not change later. They follow the sized-struct rule of
`docs/design/zext-abi-extensibility.md` section 1 (`struct_size` first, `crates/wz-capi-pico/src/sized.rs`
and `sized_in.rs`).

The items of the debt and the section that pays each:

| Item | Section | Capability |
|---|---|---|
| per-call QoS on a put and a delete | 1 | `publication-options` |
| an attachment on a delete | 1 | `publication-options` |
| a per-call destination by zid | 1 | `publication-options` |
| a publisher declared for one node | 1 | `publication-options` |
| a send report | 1 | `publication-options` |
| one write to a set of nodes, all or none | 8 | `publication-targets` |
| one write to the nodes of a list that are reached | 8.1 | `publication-reached-targets` |
| change and read back a live publisher's settings | 2 | `publisher-settings` |
| change a subscriber's or a queryable's options without undeclaring | 3 | `entity-settings` |
| an exported locality check | 4 | `locality-check` |
| an encoding read as MIME and schema with no heap string | 5 | `encoding-parts` |

Each capability is wz's own and off by default (`default = "off"` in `deploy/wz-config.toml`): a
build that names nothing, the zenoh-pico preset among them, has none of these doors, and a build or a
profile that wants one names it. Each implies `unstable-api`, as the other zext doors do. A build
without one exports none of its doors and links none of its code; `zext.h` declares each door under
its `ZEXT_FEATURE_*` macro.

## 1. What one write states beside upstream's options

**Upstream.** zenoh-pico's `z_put_options_t` and `z_delete_options_t` carry a congestion control, a
priority, an express flag and a reliability; its `z_publisher_put_options_t` and
`z_publisher_delete_options_t` carry none of them, a publisher sending every write with what it was
declared with (`vendor/zenoh-pico/src/api/api.c` @ `ret = _z_write(session, &pub->_key, payload_bytes, &encoding, Z_SAMPLE_KIND_PUT, pub->_congestion_control,`).
No delete takes an attachment (`z_delete_options_t` has no such member), though the wire's Del
carries one (`vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/message.h` @
`_z_bytes_t _attachment;`). zenoh 1.10.2 takes an attachment on every write, a delete's included
(`zenoh/src/api/builders/publisher.rs` @ `impl<P, T> SampleBuilderTrait for PublicationBuilder<P, T> {`),
and QoS on a session's write only (`impl<T> QoSBuilderTrait for PublicationBuilder<PublisherBuilder<'_, '_>, T> {`),
not on a publisher's. Neither addresses a write to one node, and neither reports what became of a
write beyond its result code: zenoh-pico answers `Z_OK` for a publisher's write its write filter held
back because nothing matches (`!_z_write_filter_active(&pub->_filter)`), which a program cannot tell
from a write that was sent.

**The doors.**

```c
#define ZEXT_QOS_CONGESTION_CONTROL ((uint32_t)1u << 0)
#define ZEXT_QOS_PRIORITY ((uint32_t)1u << 1)
#define ZEXT_QOS_EXPRESS ((uint32_t)1u << 2)
#define ZEXT_QOS_RELIABILITY ((uint32_t)1u << 3)

typedef uint8_t zext_send_outcome_t;
#define ZEXT_SEND_SENT 0       /* handed to the links (and the session's own subscribers) it may reach */
#define ZEXT_SEND_HELD_BACK 1  /* its publisher's write filter held it back: nothing matches; Z_OK */
#define ZEXT_SEND_NO_ROUTE 2   /* addressed to a node no established link reaches; Z_OK, nothing sent */
#define ZEXT_SEND_DROPPED 3    /* dropped for congestion, as the code says */
#define ZEXT_SEND_REFUSED 4    /* refused, as the code says; nothing sent */

typedef struct zext_send_report_t {
  size_t struct_size;          /* set by the program; written as the SIZED STRUCTS rule says */
  zext_send_outcome_t outcome;
  uint8_t reserved[7];         /* written zero */
} zext_send_report_t;

typedef struct zext_qos_t {     /* a bundle: no struct_size of its own */
  uint32_t stated;              /* ZEXT_QOS_* of the members below the call states */
  uint8_t congestion_control;   /* a z_congestion_control_t value */
  uint8_t priority;             /* a z_priority_t value, 1 to 7 */
  uint8_t reliability;          /* a z_reliability_t value */
  bool is_express;
} zext_qos_t;

typedef struct zext_retry_t {   /* a bundle (docs/design/publish-retry-and-group-gap.md) */
  uint32_t attempts;
  uint32_t delay_us;
} zext_retry_t;

typedef struct zext_put_options_t {
  size_t struct_size;           /* set by the program */
  /* uint32_t reserved_size on a 32-bit target */
  zext_qos_t qos;
  zext_link_set_t links;        /* switch-doors; no slot for every link */
  zext_retry_t retry;           /* publish-retry; all zero for none */
  const z_id_t *destination;    /* the one node it is sent to; NULL every node */
  z_moved_bytes_t *attachment;  /* spent whenever the struct is read */
  zext_send_report_t *report;   /* written before the door returns; NULL none */
  /* uint32_t reserved_tail on a 32-bit target */
} zext_put_options_t;

/* zext_delete_options_t, zext_publisher_put_options_t and
 * zext_publisher_delete_options_t: struct_size, qos, retry, destination,
 * attachment and report, in that order. */

void zext_put_options_default(zext_put_options_t *options);
void zext_delete_options_default(zext_delete_options_t *options);
void zext_publisher_put_options_default(zext_publisher_put_options_t *options);
void zext_publisher_delete_options_default(zext_publisher_delete_options_t *options);
z_result_t zext_put(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
                    z_moved_bytes_t *payload, const z_put_options_t *options,
                    const zext_put_options_t *ext);
z_result_t zext_delete(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
                       const z_delete_options_t *options, const zext_delete_options_t *ext);
z_result_t zext_publisher_put(const z_loaned_publisher_t *publisher, z_moved_bytes_t *payload,
                              const z_publisher_put_options_t *options,
                              const zext_publisher_put_options_t *ext);
z_result_t zext_publisher_delete(const z_loaned_publisher_t *publisher,
                                 const z_publisher_delete_options_t *options,
                                 const zext_publisher_delete_options_t *ext);
```

Each door is its upstream twin when `ext` is NULL or states nothing (every member's zero is its
absent value), and otherwise:

- **QoS.** The members `qos.stated` names are laid over what the write is sent with: over the
  options' own on a session's write, over the publisher's declared ones on a publisher's, for this
  write only; the publisher keeps its own. A bit of `qos.stated` this library does not name is a
  member it does not have: `ZEXT_ERR_UNSUPPORTED`, nothing sent. A stated value the member's
  zenoh-pico enum does not name is `Z_EINVAL`, nothing sent; a member not stated is not read.
- **Attachment.** A delete's attachment, on either kind of delete; on a put, the put's when its
  options carry none, and `Z_EINVAL` when both carry one (two attachments for one write), both spent,
  nothing sent.
- **Destination.** The write goes to the node `destination` names and to no other: on the one link
  that reaches it, not to a multicast group, not to the session's own subscribers. A node no
  established link reaches is sent nothing and the door answers `Z_OK` with outcome
  `ZEXT_SEND_NO_ROUTE`, read when the write is made; the write is never widened to the others, as
  a get's destination never widens a get (`zext_get`). An all-zero id is `Z_EINVAL`. The session's
  `targeted-publication` policy admits it (`ZEXT_ERR_POLICY_OFF` while it is off; section 6). A
  publisher's write is refused a destination with `ZEXT_ERR_UNSUPPORTED`: the node a publisher
  writes to is what its write filter counts and its matching listeners report, fixed when it is
  declared (below; section 2 has no member that moves it); a program that addresses one write to
  one node makes it through `zext_put`.
- **Report.** Written last, before the door returns, on every path that reads the options: the code
  says whether the call succeeded, the outcome what became of the write. A `struct_size` of the
  report under its base refuses the call with `Z_EINVAL` before anything is sent.
- **Links and retry.** `links` (switch-doors) limits a put to those links and `retry`
  (publish-retry) bounds a retry for links with no room, as `docs/design/entity-link-sets.md` and
  `docs/design/publish-retry-and-group-gap.md` say.
- **Capabilities.** A door is in a build with any capability one of its members needs
  (`docs/design/zext-conventions.md` N1): `zext_put` with publication-options, publish-retry or
  switch-doors, the other three with publication-options or publish-retry. A member whose
  capability the build lacks, set, is `ZEXT_ERR_UNSUPPORTED`, nothing sent, and so is a reserved
  member set.
- **Order of the answers.** `ext` is read first under the sized-struct rule (`Z_EINVAL`
  short of its base, `ZEXT_ERR_UNSUPPORTED` for a longer struct that sets a byte past this
  library's), and its attachment is spent whenever it is read, a refused struct included; a struct
  short of its base is not read, and its attachment stays the program's. What the upstream twin
  moves in (the payload, the options' moved encoding and attachment) is spent on every path, as the
  twin spends it. The call is then answered in the twin's order up to the session (a null session is
  `Z_ERR_NULL`), then by what `ext` states (its reading, the report's size, the QoS bits
  and values, the destination's id), the two attachments, the destination's policy, then by the
  twin's own checks of the key and the session, then the route and the write. Each refusal sends
  nothing and writes `ZEXT_SEND_REFUSED` where the report could be read.

Each verb's `*_options_default` writes zero to every member past `struct_size` up to this
library's struct (nothing stated, no attachment, no destination, no report), keeping `struct_size`,
as every zext `*_default` does.

**Engines.** The QoS, the attachment and the report are the door's and its publish options'; every
engine sends what `PublishOptions` carries, so both engines take them alike. The destination is a
statement of the publish (`PublishOptions::target_peer`, beside its set of links), which an engine
honours or refuses by name (`StatementNotHonoured::TargetPeer`, `ZEXT_ERR_UNSUPPORTED`, nothing
sent): the tokio engine leaves out of its fan-out every face whose peer is another node, every group
and its local leg; the cooperative engine does the same in the one test of a face every send makes
(`Reach`, `crates/wz-capi-coop/src/engine/filter_scope.rs`) behind its `publish-target` feature,
which the capability selects, and refuses it by name without it. The node's identity is held by
value in the options (`SessionZid`, at most sixteen bytes), so the statement holds no heap, and a
face is judged by the identity its link's handshake gave it, both padded to sixteen bytes
(`wz_session_core::peer_target::names_node`). The router node refuses it by name, as it refuses
every statement of a publish. Whether an established link reaches the node is read at the door
(`each_peer` of the session's engine) as the write is made: a node none reaches is reported
`ZEXT_SEND_NO_ROUTE` and the engine is not asked.

**A publisher declared for one node.**

```c
typedef struct zext_publisher_options_t {
  size_t struct_size;              /* set by the program */
  /* uint32_t reserved_size on a 32-bit target */
  zext_link_set_t links;           /* switch-doors; no slot for every link */
  const z_id_t *destination;       /* borrowed; NULL for every node */
  /* uint32_t reserved_tail on a 32-bit target */
  uint32_t schema_capacity;        /* publisher-settings; past the base */
  uint32_t attachment_capacity;    /* publisher-settings */
  uint32_t matching_listeners;     /* publisher-settings */
  uint32_t reserved_end;
} zext_publisher_options_t;

void zext_publisher_options_default(zext_publisher_options_t *options);
z_result_t zext_declare_publisher(const z_loaned_session_t *session, z_owned_publisher_t *publisher,
                                  const z_loaned_keyexpr_t *keyexpr,
                                  const z_publisher_options_t *options,
                                  const zext_publisher_options_t *ext);
```

`zext_declare_publisher` is `z_declare_publisher` when `ext` is NULL or states nothing; it is in a
build with publication-options, publisher-settings or switch-doors, and a member of one the build
lacks, set, is `ZEXT_ERR_UNSUPPORTED`. The capacities are the bytes the publisher's metadata may
hold (section 2). `matching_listeners` of the session's `MAX_MATCHING_LISTENERS` are the
publisher's own from its declaration until it goes: a listener declared on another entity is
refused, as a full table refuses one, where only reserved ones are left, and a declaration that
asks for more than are left is refused with `ZEXT_ERR_SYSTEM_OUT_OF_MEMORY`. The write filter's
row keeps the count and the session's tables read it as a listener is declared, so nothing is taken
but a place under the bound, which already states how many listeners a session holds; no bound of
its own is added. `zext_publisher_get_capacity` reads it back. `links` limits every write of the publisher to those links, as
`docs/design/entity-link-sets.md` says. A destination is a property of the publisher, fixed when it is declared, as upstream's
`allowed_destination` locality is: every put and delete of it goes to that node as a session's write
addressed to it goes, and its write filter and its matching listeners count that node's subscribers
alone, so its matching status says whether the node it writes to wants the key. Its locality is
remote (`allowed_destination` reads back `Z_LOCALITY_REMOTE`), since no node is the session's own;
options declaring it `Z_LOCALITY_SESSION_LOCAL` are `Z_EINVAL`. It is admitted by the session's
`targeted-publication` policy (`ZEXT_ERR_POLICY_OFF` while it is off), an all-zero id is
`Z_EINVAL`, and a refused declaration leaves `publisher` null with the options' moved
encoding spent, as `z_declare_publisher` spends it. The node is held in the publisher's write
filter row (`WriteFilterRow::node`, set by `SessionEngine::address_write_filter` as the
declaration's `FilteredRequest::node` asks), which every write and every matching read consults:
the cooperative engine sends each write to the face whose peer is that node (`Reach::of_row`) and
counts a face's declarations only where its peer is that node (`PeerDeclarations::declares_at`);
an addressed row keeps no plain form, so every write of it goes the general way that reads the row.
The tokio engine refuses the declaration by name (`StatementNotHonoured::TargetPeer`,
`ZEXT_ERR_UNSUPPORTED`): its matching listeners watch the session's declarations across every
face, and one that counts a single face is a change to that engine's half of the session, not to
the door.

**No heap.** Nothing in this section allocates: the options are read in place, the report written
in place, the zid held by value in the options and in the filter's row.

**Why this shape.** zenoh-pico's options structs are upstream's layout, which cannot grow; what wz
adds to a write rides beside them in one sized struct per verb (`docs/design/zext-conventions.md`
N1), so a statement added later (a deadline) is a member past the base and the doors keep their
signatures. `qos.stated` is a
mask because zenoh-pico's enums give meaning to their zeros (`Z_CONGESTION_CONTROL_DROP`,
`Z_RELIABILITY_RELIABLE`), so a zeroed member cannot mean "unstated", while a zeroed mask can. The
QoS members are one byte each, not zenoh-pico's enum types, whose width is the target's C ABI's
(an `int` on a host, one byte on a bare Arm core, `crate::c_enum`), so the struct is one layout on
every target; neither struct has padding, so a member a later library adds lies past the bytes of
this one on every target. The report is a struct the program sizes, so the counts a later engine
can state (the links written, the session's subscribers handed it) are members a later library
fills; an outcome is the one fact every engine states today.

## 2. A live publisher's settings, read and changed

**Upstream.** zenoh 1.10.2 reads a publisher's encoding, congestion control, priority and
reliability back (`zenoh/src/api/publisher.rs` @ `pub fn congestion_control(&self) -> CongestionControl {`)
and changes none of them; zenoh-pico does neither: its publisher keeps what
`z_declare_publisher` stored (`vendor/zenoh-pico/src/net/primitives.c` @
`publisher->_congestion_control = congestion_control;`).

**The doors.**

```c
#define ZEXT_QOS_DESTINATION ((uint32_t)1u << 4)
#define ZEXT_QOS_TIMESTAMP ((uint32_t)1u << 5)
#define ZEXT_QOS_RETRY ((uint32_t)1u << 6)
#define ZEXT_QOS_MATCHING ((uint32_t)1u << 7)

typedef struct zext_publisher_settings_t {
  size_t struct_size;
  uint32_t stated;                 /* ZEXT_QOS_* of the members it holds */
  uint8_t congestion_control;      /* a z_congestion_control_t value */
  uint8_t priority;                /* a z_priority_t value, 1 to 7 */
  uint8_t reliability;             /* a z_reliability_t value */
  bool is_express;
  uint8_t allowed_destination;     /* a z_locality_t value */
  uint8_t reserved[7];
  bool is_timestamped;             /* past the base */
  bool is_matching;                /* where a reserved byte was */
  uint8_t reserved_end[6];
  zext_retry_t retry;              /* publish-retry; no attempts for none */
} zext_publisher_settings_t;

z_result_t zext_publisher_get_settings(const z_loaned_publisher_t *publisher,
                                   zext_publisher_settings_t *out);
z_result_t zext_publisher_set_settings(const z_loaned_publisher_t *publisher,
                                       const zext_publisher_settings_t *settings);
z_result_t zext_publisher_get_encoding(const z_loaned_publisher_t *publisher,
                                   zext_encoding_parts_t *out);
```

`zext_publisher_get_settings` writes every member it has, `stated` naming them all. `zext_publisher_set_settings`
changes the members `stated` names, from the next write on; a write in flight on another thread is
sent wholly with the settings before the change or wholly with those after it. The members are bytes
of zenoh-pico's values, as in section 1, and `reserved` keeps the struct free of padding on every
target; a value an enum does not name is `Z_EINVAL`, and a `stated` bit or a reserved byte this
library does not have is `ZEXT_ERR_UNSUPPORTED`. The destination (`allowed_destination`) is changed
as the other members are, and with it what the publisher's write filter counts: from the change on,
its matching status counts the session's own subscribers where the new destination admits them and
the peers' where it admits them, and its matching listeners are told a change of it. No member names
the node a publisher was declared for (section 1), which no change moves; a destination that admits
the session's own subscribers is refused such a publisher with `Z_EINVAL`, as its declaration
refuses one, since its writes reach no subscriber of the session. A build without
`local-subscriber`, which hands a write to no subscriber of the session, refuses every publisher
`Z_LOCALITY_SESSION_LOCAL` with `ZEXT_ERR_UNSUPPORTED`, since a filter counting the peers for it
would report a match for writes that reach no one, and takes `Z_LOCALITY_ANY` as the peers alone,
read back as `Z_LOCALITY_REMOTE`: zenoh-pico's write of that destination, its default, sends to
the network alone in such a build (`vendor/zenoh-pico/src/net/primitives.c` @
`#if Z_FEATURE_LOCAL_SUBSCRIBER == 1`). The settings read back are taken whole.

A publisher whose `is_timestamped` is set gives each put and delete that states no time of its own
the session's next time, as `z_timestamp_new` gives it to a program: pico's time, strictly later
than any the session gave, with the session's id, from the registered clock where one is registered
(`clock-source`). A write the session has no time for is refused with that function's code, as
zenoh-pico's advanced publisher refuses one. A publisher is declared without it, as upstream's is.
The flag is a bit of the publisher's word, and the change withdraws the plain form, so every write
from then on goes the general way, which is where the time is laid; the times the session gives are
kept in the value the session's engine holds for the ABI (`crates/wz-capi-pico/src/session_value.rs`),
since a publisher reaches its session's engine and not its handle. The member lies past the struct's
base: a program whose struct ends before it reads settings whose `stated` does not name it, so
handing them back leaves it as it is, and one that states it all the same is refused with
`Z_EINVAL`.

A publisher whose `is_matching` is cleared takes no matching listener:
`z_publisher_declare_matching_listener` and its background form refuse it with
`ZEXT_ERR_POLICY_OFF`, the closure let go of and no listener declared, until a change sets it again;
the listeners it has stay and are told, since the program holds their handles. A publisher is
declared with it set, as upstream's takes listeners. The flag is a bit of the publisher's word,
which the encoding's id gives up (17 bits, an encoding and its schema's mark), and it lies in a byte
that was reserved: a program that knows no such member reads a byte it was told to ignore, and
`stated` as it read it hands the flag back as it is.

A publisher given a `retry` offers each put and delete that states none of its own again to the
links that had no room, as a write's own retry is offered (`docs/design/publish-retry-and-group-gap.md`),
and no attempts take it away; a put or a delete no link had room for on any pass is then
`ZEXT_ERR_BUSY`. The change is refused as a write's retry is: `ZEXT_ERR_POLICY_OFF` while the session's `publisher-admission-retry` is off,
`ZEXT_ERR_UNSUPPORTED` from an engine that carries none out; a build without `publish-retry` has no
such member, so its settings read back state none and stating one is `ZEXT_ERR_UNSUPPORTED`. The
word has no bits left for a retry, and a 32-bit publisher's block has no room beside it
(`PublisherHandle`, sixteen bytes), so it lies, as the metadata does, in a record of the
publisher's kept in its write filter's row (`crates/wz-capi-pico/src/publisher_record.rs`,
`SessionTables::keep_filter_room`), which is made, in the memory the session keeps its keys in, at
the first change that states one, or as a publisher with room for a schema or an attachment is
declared: any other takes nothing until a change reaches it, and a change or a declaration the
session has no room for is refused, nothing changed. A bit of the word says the record says
something. A write that reads it set reads the word and the record together under a lock of the
session's, and a change that moves either stores both under it, so a write still goes wholly with
the settings before or wholly with those after; a write of a publisher whose record says nothing
takes no lock, as before.

A write in flight while the destination changes is judged wholly by the destination it read. The
write reads the publisher's word once, its destination among its bits, and the engine judges it by
its filter's published word with nothing taken; that word keeps, beside the verdict by the reach the
row keeps, whether the filter holds a write back by each half of a reach, the session's own
subscribers and the peers' declarations, whatever reach the row keeps
(`wz_session_core::filter_verdicts`). A write that states its reach (one by options, a plain one
with its facts) is held back where neither half its destination admits is open, so a write made
before the change goes as the old destination would and one made after as the new would, never by
the halves of each. A bare write goes by its filter's plain way, which was worked out from the
reach the row keeps and is withdrawn by the change, so it is judged by the row's verdict. The change
stores the word first and then tells the filter's row under the engine's hold, reading the word
again until the destination told is the one the word holds, so of two changes on two threads the
row ends at the one the word ends at.

A publisher holds **metadata**: an encoding, an attachment and a source, each carried by every write
that states none of its own, the encoding by puts alone.

```c
typedef struct zext_publisher_metadata_t {
  size_t struct_size;
  uint32_t stated;                 /* ZEXT_METADATA_* of the members it holds */
  uint32_t reserved;
  const z_loaned_encoding_t *encoding;
  const uint8_t *attachment;
  size_t attachment_len;
  const z_source_info_t *source_info;
} zext_publisher_metadata_t;

z_result_t zext_publisher_set_metadata(const z_loaned_publisher_t *publisher,
                                       const zext_publisher_metadata_t *metadata);
z_result_t zext_publisher_get_metadata(const z_loaned_publisher_t *publisher,
                                       zext_publisher_metadata_t *out);
z_result_t zext_publisher_get_capacity(const z_loaned_publisher_t *publisher,
                                       zext_publisher_capacity_t *out);
```

What it holds is copied into bytes of its own, and how many is fixed as it is declared: two numbers
of `zext_publisher_options_t` (section 1), the most bytes of an encoding's schema
(`schema_capacity`) and of an attachment (`attachment_capacity`), reserved in the session then, so
no change fails for want of memory a session may or may not have by then. A change that states more
than either is refused with `ZEXT_ERR_SYSTEM_OUT_OF_MEMORY`, never cut, and every refusal is met
before a byte is copied, so a refused change changes nothing. A publisher declared with neither
holds an encoding of no schema and a source, and no attachment; `zext_publisher_get_capacity` says
which members a publisher takes, and how much of each. A member stated and null is held no more; an
encoding held no more leaves the one the publisher was declared with, and
`zext_publisher_get_encoding` writes whichever a put goes with as section 5's parts
(`ZEXT_ERR_NOT_FOUND` for neither, `out` left as it was). What `zext_publisher_get_metadata` writes
is taken back whole.

The bytes lie in the publisher's record (below) twice over. A write is sent from them with no lock
held and nothing copied but into its frame, for as long as it is sent, which a link with no room may
draw out; so a write is lent the copy that stands, a change writes the other and then has it stand,
and a change that would write over a copy a write is still sent with is refused with
`ZEXT_ERR_BUSY` rather than wait for it, as is one made while another runs. A change made from a
callback a write of the same publisher runs is one such change, and neither it nor the write waits.

**Engines.** The settings are the publisher's own word beside its write filter's id
(`PublisherBits`), read with no lock by each write; the word is an atomic, read once by each write and
stored whole by the change over the word the change read, so a write reads one or the other and two
changes on two threads each keep the other's members. The plain form of a write that brings nothing of
its own, which the filter's row keeps (`SessionEngine::keep_write_filter_plain`), is withdrawn before
the word is stored, and a bare write of a publisher whose settings changed goes the general way, which
reads the word. It is withdrawn rather than stated again from the new settings: the plain form names
the key the declaration wired, which the publisher does not keep, and stating it again would need a
port call that replaces the form's QoS alone in both engines. A change of settings is rare beside a
write, and the general way is what every write with options of its own takes; the restatement is
left for a measurement that shows the plain form's gain on a changed publisher. A change that
leaves every member as it was withdraws nothing. No heap.

**Why this shape.** One sized struct for the read and the change: a setting added later (a
publisher's own deadline, say) is a member past the base, read back and changed by the same two
doors, `stated` saying which. The read writes the destination so a program sees all a publisher sends
with; its change recounts the write filter under the engine's hold, and the verdict's two halves let
a write judge itself by the reach it was made with, so no lock is added to a write.

## 3. A subscriber's and a queryable's options, changed without undeclaring

**Upstream.** zenoh-pico's `z_subscriber_options_t` carries the allowed origin and its
`z_queryable_options_t` the completeness and the allowed origin (`vendor/zenoh-pico/include/zenoh-pico/api/types.h`
@ `bool complete;`), both read at the declaration and kept. zenoh 1.10.2 changes neither of a live
entity (`zenoh/src/api/queryable.rs` @ `pub fn set_background(&mut self, background: bool) {` is the
only setter). A receiver takes a declaration of an id it holds as the same entity with new
information: zenoh's peer keeps the id and replaces the queryable's info
(`zenoh/src/net/routing/hat/peer/queries.rs` @ `.and_modify(|(_, old_info)| *old_info = *info)`).

**The doors.** Declared in `zext/routing.h` beside the doors that tell an entity's declaration
again, in a build with the `entity-settings` capability (off by default):

```c
#define ZEXT_ENTITY_SETTINGS_COMPLETE ((uint32_t)1u << 0)
#define ZEXT_ENTITY_SETTINGS_ORIGIN ((uint32_t)1u << 1)

typedef struct zext_entity_settings_t {
  size_t struct_size;
  uint32_t stated;        /* ZEXT_ENTITY_SETTINGS_* of the members it holds */
  uint8_t complete;       /* a queryable's */
  uint8_t allowed_origin; /* a z_locality_t value */
  uint8_t reserved[2];
} zext_entity_settings_t;

z_result_t zext_subscriber_get_settings(const z_loaned_subscriber_t *subscriber,
                                        zext_entity_settings_t *out);
z_result_t zext_subscriber_set_settings(const z_loaned_subscriber_t *subscriber,
                                        const zext_entity_settings_t *settings);
z_result_t zext_queryable_get_settings(const z_loaned_queryable_t *queryable,
                                       zext_entity_settings_t *out);
z_result_t zext_queryable_set_settings(const z_loaned_queryable_t *queryable,
                                       const zext_entity_settings_t *settings);
```

The bits take the `ZEXT_ENTITY_SETTINGS_` prefix because `ZEXT_ENTITY_*` already names the kinds
of entity (`zext_entity_kind_t`). The members are bytes, as `zext_publisher_settings_t`'s are, so
the struct has the same layout on every target and no padding. A read states every member the
kind has: a subscriber's origin alone, a queryable's completeness and origin. A subscriber has no
completeness: `ZEXT_ENTITY_SETTINGS_COMPLETE` stated on one is `Z_EINVAL`, and so is any change
of a liveliness subscriber. A change keeps the entity's id, its callback and its row; a
completeness that changes is told to every peer the queryable was declared to by its declaration
again, under the same id; an origin that stops admitting remote traffic retracts the declaration
from the peers, under its id, the entity then hearing its session alone (zenoh-pico declares such
an entity to no peer: `vendor/zenoh-pico/src/net/primitives.c` @
`if (_z_locality_allows_remote(allowed_origin)) {`), and one that admits them again declares it
under the same id. In a build without `local-subscriber` (subscriber) or `local-queryable`
(queryable) `Z_LOCALITY_SESSION_LOCAL` is `ZEXT_ERR_UNSUPPORTED`, since nothing would reach the
entity, and `Z_LOCALITY_ANY` is the peers' traffic alone, read back as `Z_LOCALITY_REMOTE`:
zenoh-pico gives every entity of such a build that origin
(`vendor/zenoh-pico/src/api/api.c` @ `z_locality_t allowed_origin = z_locality_default();`), and
only the peers' traffic reaches it.

**The engine.** The cooperative engine carries the change out
(`wz_capi_port::SessionApi::change_entity`, `wz-capi-coop`'s `entity-change`); an engine
without it answers `ChangeRefusal::Unsupported`, which the doors return as
`ZEXT_ERR_UNSUPPORTED`. Under the lock its declarations take:

- The row's origin and completeness (and, with an aggregation plan, whether the subscriber stands
  on an aggregate) are bytes the row's readers read with no lock
  (`wz_session_core::session_tables::row_fact`), since the published rows a delivery reads are
  read outside the lock; a change writes them, and moves the subscribers' and the declarations'
  epochs.
- `SessionTables::change_entity` judges, against what the faces were told, whether the change
  owes nothing, the declaration again under the same id, or the retraction, named by the origin
  the entity was told by. A face owed a withdrawn entity is handed its retraction before any
  declaration while the row stands (`first_withdrawn`); a face whose replay has not reached the
  row reads the new facts in its turn. Each group the session's links reach is told the same, and
  in a router build the router hosts the entity by its new facts.
- A subscriber moved off every origin a peer's traffic comes from leaves the aggregate it stood on,
  and one moved back stands on the aggregate its key falls under, made where none stands, as its
  undeclaration and its declaration would.
- The matching listeners that count the session's own entities are told a verdict the change
  moved, after the lock.

No heap: the row is changed in place and the declaration re-sent from it.

**Why this shape.** One struct for both kinds, since the members a later kind of entity adds (a
liveliness subscriber's history, a querier's target) are members past the base that the kinds without
them refuse, and the doors stay one pair per kind. A change re-sent under the entity's own id is what
every receiver already takes as an update, so the doors need no new message: a change costs one
declaration or one retraction, where an undeclaration and a declaration cost two and give the
entity a new id.

## 4. A locality's reach, exported

**Upstream.** zenoh-pico decides with two static inline functions of an internal header whether a
locality admits the session's own traffic and the remote one
(`vendor/zenoh-pico/include/zenoh-pico/utils/locality.h` @ `static inline bool _z_locality_allows_local(z_locality_t locality) {`),
a value it does not name admitting both (their `default` arms). A program cannot call them.

**The doors.**

```c
bool zext_locality_allows_local(z_locality_t locality);
bool zext_locality_allows_remote(z_locality_t locality);
```

Exactly zenoh-pico's two predicates, the same `default` arm included, in every engine (they read no
session). No heap.

A third door answers the question the two cannot: whether a value is a locality at all.

```c
bool zext_locality_is_valid(z_locality_t locality);
```

True for the three values zenoh-pico names (`Z_LOCALITY_ANY`, `Z_LOCALITY_SESSION_LOCAL`,
`Z_LOCALITY_REMOTE`), false for every other. The two predicates read an unnamed value as admitting
both, as zenoh-pico's `default` arms do, so a program that takes a locality from outside (a
configuration file, a message) cannot tell from them a value it mistyped; this door tells it before
the value reaches an option. It is in the same capability, `locality-check`, since it reads the
same table. No heap, no session.

**Why this shape.** The two answers are the two questions every reader of a locality asks; a
locality added later is a value of `z_locality_t` the two answer, with no new door, and that
`zext_locality_is_valid` names from then on.

## 5. An encoding's parts, with no heap

**Upstream.** zenoh-pico renders an encoding only as an owned string `id;schema` (`z_encoding_to_string`,
a heap allocation, `vendor/zenoh-pico/src/api/encoding.c` @ `z_result_t z_encoding_to_string(const z_loaned_encoding_t *encoding, z_owned_string_t *s) {`);
zenoh 1.10.2 reads the id and the schema apart (`zenoh/src/api/encoding.rs` @ `pub fn schema(&self) -> Option<&ZSlice> {`).

**The door.**

```c
typedef struct zext_encoding_parts_t {
  size_t struct_size;
  uint16_t id;              /* the encoding's id */
  const char *mime;         /* its text in the library's table, static; NULL for an id the table has not */
  size_t mime_len;          /* not NUL-terminated */
  const uint8_t *schema;    /* where its schema lies, valid while the encoding is; NULL for none */
  size_t schema_len;
} zext_encoding_parts_t;

z_result_t zext_encoding_get_parts(const z_loaned_encoding_t *encoding, zext_encoding_parts_t *out);
```

A NULL encoding reads as the default it is taken for (`zenoh/bytes`, no schema), as
`z_encoding_to_string` renders it. Z_OK; `Z_ERR_NULL` for a NULL `out`; `Z_EINVAL` for a short
`struct_size`, nothing written. Nothing is allocated or copied: the MIME text is the static table the
library renders encodings from, the schema the bytes the encoding holds.

**Why this shape.** A view, not a copy: the reader decides whether to keep the bytes. The id is
written beside the text so an id the table does not name is still read, and a library whose table
grows names more ids through the same member.

**The encoding as the text it was made from.** zenoh-pico makes an encoding from a text whose MIME
its table does not name as the default id with the whole text for its schema
(`vendor/zenoh-pico/src/api/encoding.c` @ `// By default store the string as schema`), so
`custom/x;v1` is id 0 with the schema `custom/x;v1`, and the parts above read it as `zenoh/bytes`
with that schema. A program that names its own MIME types wants them back as MIME and schema. Four
members are appended past the base (the SIZED STRUCTS rule: a program built before them hands a
struct that ends at `schema_len` and is written no further):

```c
  const char *text_mime;      /* the MIME of the text the encoding was made from */
  size_t text_mime_len;
  const uint8_t *text_schema; /* its schema; NULL for none */
  size_t text_schema_len;
```

For an id the table names they are `mime` and `schema` again. For the default id with a schema,
the schema is the text: `text_mime` is its bytes before its first `;` and `text_schema` those
after it, each NULL when it is empty (no `;`, or nothing after it, leaves no schema). For the default id with no schema they are
the table's `zenoh/bytes` and NULL. Both point into what `mime` and `schema` point into, so
nothing is copied. The reading is zenoh-pico's own split (`_z_encoding_convert_from_substr`, the
first separator), applied to the one place zenoh-pico leaves the text whole; an encoding of the
default id whose schema was set apart (`z_encoding_set_schema_from_str` on `zenoh/bytes`) holds
the same bytes and reads the same way, as zenoh-pico itself cannot tell the two apart.

## 6. Rulings

- **A write addressed to one node is admitted by `targeted-publication`.** A policy of its own,
  off by default, as upstream sends a put or a delete to every link that wants it; not
  `targeted-query`, which admits a query. Its row is in `deploy/wz-config.toml` beside
  `targeted-query`, and every door that addresses a write reads it
  (`wz_session_core::peer_target::admit_publication_by`): `zext_put`, `zext_delete` and
  `zext_declare_publisher` answer `ZEXT_ERR_POLICY_OFF` while it is off.
- **A publisher's destination is a property of the declared publisher.** Fixed when it is
  declared, as upstream's `allowed_destination` locality is, and stated in the publisher's own
  sized declaration struct (`zext_publisher_options_t`, section 1), since zenoh-pico's
  `z_publisher_options_t` is upstream's layout and cannot grow. It is admitted by
  `targeted-publication`; the publisher's write filter and its matching listeners then count only
  that node, so its matching status stays truthful.
- **A write of a publisher names no node of its own.** `zext_publisher_put` and
  `zext_publisher_delete` refuse a destination with `ZEXT_ERR_UNSUPPORTED`: a write that went
  elsewhere than the publisher's node would not be what its filter and its listeners counted. A
  one-off addressed write is made through `zext_put`.
- **A live publisher's locality is changed; its node is not.** `zext_publisher_set_settings`
  changes `allowed_destination` (section 2): the write filter's row is told the new reach under the
  engine's hold, its listeners are told what that moved, and a write in flight is judged by the
  reach it read, through the two halves of the filter's published word. The node a publisher was
  declared for has no member and moves with no change; a locality admitting the session's own
  subscribers is refused such a publisher with `Z_EINVAL`.
- **A subscriber's and a queryable's settings (section 3).** Built on the cooperative engine: the
  row's origin and completeness read and written as bytes the row's lock-free readers read, a
  re-telling under the same id to faces, groups and the router, and the matching listeners
  re-read. The C surface is the one section 3 designed, its bits named
  `ZEXT_ENTITY_SETTINGS_*` and its reading doors `_get_settings`, as the publisher's are.
- **The plain form of a publisher whose settings changed (section 2).** Withdrawn, not stated again;
  a port call that replaces the plain form's QoS alone is left for a measurement that shows its
  gain.
- **The generated configuration.** The capabilities `publication-options` and `publisher-settings`
  and the policy `targeted-publication` are in `deploy/wz-config.toml`; the files its generator
  writes from it (the Kconfig, the schema, the `ZEXT_FEATURE_*` header defines, the statement
  vectors) are written once by the integration. `wz-session-core`'s `policy_generated.rs` carries
  the policy as the generator writes a boolean policy, so the integration's run rewrites it to the
  same text.

## 7. Tests

Each door is tested through the C ABI and turned red by its absence: a publisher's write held back
by its filter reports `ZEXT_SEND_HELD_BACK` where `z_publisher_put` answers `Z_OK` alike; a delete's
attachment reaches a subscriber's `z_sample_attachment`; a publisher's put with a stated priority is
sampled with it while the publisher's next plain put is sampled with its own; a write addressed to a
node no link reaches reports `ZEXT_SEND_NO_ROUTE` and reaches no subscriber; a short options struct
and a short report are refused before anything is sent; a publisher's settings read back what it was
declared with and, once changed, what the next put is sampled with; the locality predicates answer
zenoh-pico's table, an unnamed value included, and `zext_locality_is_valid` names the three values
alone; an encoding's parts are its id, its table text and its
schema, read where they lie, and an id past the table reads with a NULL text; a text whose MIME the
table does not name reads back as its MIME and schema split at the first `;`, a struct that ends
at `schema_len` is written no further, and a table id reads its text members as its parts. A publisher declared
for one of two nodes that dialled its session writes to that node and not to the other, which hears
a plain put made after it; its matching status reads nothing on a key only the other node
subscribes to, and its put there reports `ZEXT_SEND_HELD_BACK`, while a plain publisher on that key
matches; a session whose `targeted-publication` is off declares none, and leaves the block null.
A subscriber's origin changed while it stands is retracted from the router under its id and
declared again under the same id when it admits a peer's traffic again; a queryable's completeness
changed is declared again under its id and read back changed; a completeness stated of a subscriber,
an origin the build cannot give, a short struct and a closed session are each refused with their
code (`wz-capi-pico`'s `entity_settings::tests`, `wz-capi-coop`'s `tests::entity_change`,
`wz-session-core`'s `session_tables::told::tests::entity_change`).

## 8. One write to a set of nodes

```c
/* appended to zext_put_options_t, zext_delete_options_t, zext_publisher_put_options_t and
 * zext_publisher_delete_options_t, past their base */
  const z_id_t *targets; /* borrowed; target_count ids; NULL for none */
  size_t target_count;   /* zero with a NULL targets */
```

A write that states `targets` goes to every node of the set or to none. Upstream addresses a write
to localities, never to nodes, so the parity is its locality rules where they apply and the set is
wz's own (`publication-targets`, off by default, implying `publication-options`). The members lie
past each struct's base (`SizedIn::BASE` ends at `targets`), so a program built before them is read
whole with no set, and a build without the capability refuses a set past its struct with
`ZEXT_ERR_UNSUPPORTED` by the sized-struct rule and holds no code of it.

**What the door checks.** `ZEXT_ERR_NULL` for a `target_count` with a NULL `targets`; `Z_EINVAL`
for a set of no id, an all-zero id, an id the set repeats (a repeat is the program's mistake, not
folded), a set beside a `destination`, and a set on a publisher declared for one node, whose writes
go to it alone. A session's write is admitted by its `targeted-publication` policy; a publisher's by
what it kept of its session's policy as it was declared (a bit of its `PublisherBits`, as the retry
policy is kept), since a publisher's door reaches the publisher and not its session. The set is
borrowed for the call: `PublishOptions::target_nodes` holds the program's ids, and no copy of a
publish kept past its call (`PublishOptions::lend_apart`) holds a set.

**What the engine does.** The cooperative engine judges the set once, under the take that decides
the publish (`Session::decide_put`), before anything is sent: each node of the set but the
session's own must be the peer of an up face whose link the publish's links admit
(`Session::reaches_every_node`), or the publish is sent to none and answered
`StatementNotHonoured::NodesUnreached`, which the door reports `ZEXT_SEND_NO_ROUTE` with `Z_OK`, as
a write to one node no link reaches. What its locality excludes is judged first, with no take: a
set naming another node under `SessionLocal`, or the session's own node under `Remote` or in a
session that hands nothing to its own subscribers, is the same answer. The faces are then sent it
as a write to one node is (`Reach::reaches_peer` naming each node of the set), to no multicast
group, and the session's own leg is taken once where the set names its own node, through the
local delivery every put takes. A publisher's write goes through its write filter and its key id as
any write of it does. The router node refuses a set by name (`StatementNotHonoured::TargetNodes`),
as it refuses every statement of a publish, and so does an engine built without the feature.

**Congestion.** The write is atomic against congestion too: no face is sent it before every face
of the set has promised room for the whole of it. Each pass asks every face of the set, under that
face's send place (or the session's lock where the faces share it), for room for the whole frame
chain of its own Push, without waiting, as the all-or-none form asks (`LinkLeg::promise_on`), and
sends each its Push under its promise only once every one of them promised
(`atomic::nodes_decide`). A face short of room gives every promise back, and the write waits for
that room with nothing held, within its own wait (`wait_before_drop` for a dropping write,
`wait_before_close` for a blocking one), then asks every face again. A wait that is spent sends the
write to no face: a dropping write is answered as any write a congested link drops, a blocking one
is refused as expired (`FanoutError::Expired`, `Z_ERR_TRANSPORT_TX_FAILED`) whatever the session's
expiry policy, the session kept. A dropping write that finds another sender holding a face's place
on its first pass is dropped on every face and told as its queue profile tells a drop on that one
(`ZEXT_SEND_DROPPED` under pico's). A face of the set lost during the wait, or whose link's egress
gate refuses the Push, sends it to no face, `ZEXT_SEND_NO_ROUTE` as an unreached node. A link lost
after every promise was made is lost after the send, as for any write. A set does not compose with
the all-or-none form of a publish at the door (`atomic-tx`); the engine reads both, and a set is
sent by its own passes, which the all-or-none form's would add nothing to.

**Tests.** A hub's put to the two nodes that dialled it reaches each once; to one of them, that one
and not the other, which hears a plain put made after it; to a set one node of which no link
reaches, neither, reported `ZEXT_SEND_NO_ROUTE`, while the plain put after it reaches both; a
repeated id is `Z_EINVAL`; a publisher's write to a set reaches only the set; a publisher declared
for one node, or of a session whose policy is off, is refused a set. In the engine, a set naming the
session's own node beside a client is heard once by its own subscriber and once by that client, and
not by the other; a set of its own node alone is heard by its own subscriber alone and sends nothing
on a link. Against congestion: a dropping write to both clients while another sender holds one
client's send place is dropped on every face and told, the other client hearing nothing; blocking
writes while one client reads nothing are heard by both up to the one that found no room, which is
refused as expired and heard by neither; and a blocking write whose wait sees the other client's
connection lost and the stalled client read again is unreached and heard by neither.

### 8.1 One write to the nodes of a list that are reached

```c
/* appended to the four options structs, past their link report */
  uint8_t targets_mode;             /* ZEXT_TARGETS_ALL_OR_NONE or ZEXT_TARGETS_REACHED */
  uint8_t reserved_targets_mode[7]; /* zero */
```

`targets_mode` says how the write goes to the nodes `targets` names
(`publication-reached-targets`, off by default, implying `publication-fallback`, whose link report
its answer reads). Zero, what a program built before it hands, is the set of section 8, whose
meaning does not change. `ZEXT_TARGETS_REACHED` makes `targets` a list: the write goes to each node
of it an established link reaches, once, and passes over the others.

**What the door checks.** As for a set, but that a list may name no node, with a NULL `targets` or
without, and may name a node more than once. A mode this library has no meaning for, or a reserved
byte, is `ZEXT_ERR_UNSUPPORTED`. An empty list is the write's reach and never no statement: it is
admitted by the policy as any list is, and sent to nobody.

**What the engine does.** `TargetNodes::reached` holds the list (the engine's
`publish-reached-targets`, without which `TargetNodes::all_or_none` is true of every publish) and
`TargetNodes::all_or_none` says which of the two a publish states. A list takes none of the set's passes: it is an ordinary put whose
reach names the list's nodes, so each link waits for its own room or drops for its own want of it,
and no link's failure keeps the put from another. It is judged with the same take the set is, and
answered `NodesUnreached` only where none of its nodes is reached, before a retry begins:
`ZEXT_SEND_NO_ROUTE` and `Z_OK`. No multicast group takes it. A retry offers the put again to the
links that had no room alone, and goes on past a link that failed, whose failure is the code once the
retry ends; a list is the one publish whose retry and report compose, as each pass settles the entry
its link was noted under.

**What the write reads.** The code is what any write answers: the first failure's, or `Z_OK` where
links only had no room. The report tells the rest apart: `ZEXT_SEND_SENT` where every link it was
made for took it, `ZEXT_SEND_PARTIAL` where some did, or where the session's own subscribers alone
did, `ZEXT_SEND_DROPPED` or `ZEXT_SEND_REFUSED` where none did, and `link_report` names each link's.
The door lends the write a report of its own where the program hands none, with no entries and its
counts alone, so an engine form that cannot tell its links apart refuses a list by name.

**Tests.** The refusals and what the list lays on the write, the outcome over every mix of links
taken and not, and a hub's writes to lists of the nodes that dialled it (`publication::`); in the
engine, a list beside a set of the same nodes, a stalled link beside one with room for a blocking
put, the report of each, and a retry that offers the stalled link alone again
(`tests::put_targets::`).
