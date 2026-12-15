# zext: a key's routes by link, an entity's set read back, closed declarations, a token's state

Status: design, 2026-12-02. The five gaps of the C ABI's extension surface that the open-debt item
`debt-capi-ext-key-routes-and-closed-declarations` names, each with the door that closes it, the
struct it reads or writes, the capability it lies behind, what each engine does, the zenoh-pico
call it extends and why its shape is the one that does not change. The C ABI is frozen only after
this item is paid (`debt-capi-surface-not-frozen`), so every door below is frozen surface the day
it lands.

The links of a session are named as the doors of `switch-doors` name them already
(`crates/wz-capi-pico/src/link_sets.rs`, `zext/links.h` section "The links an entity may use"): a
`zext_link_set_t` of 64 slots, the dialled link slot 0, the port in row `n` of the listen list
slot `n + 1`, the group in row `k` of the list of groups slot `32 + k`
(`docs/design/entity-link-sets.md` section 3). Nothing here adds a second way to name a link:
every door below takes or answers that value. The 64 slots are fixed (the type is in the frozen
baseline of revision 7): a set of more links is a new type with doors of its own, as a stream's
slot rows are, and `zext_link_set_t` keeps its size and meaning. Every struct a door writes is sized under the
header's SIZED STRUCTS rule (`docs/design/zext-abi-extensibility.md` section 1,
`crates/wz-capi-pico/src/sized.rs`); the one array a program hands (item 2's rows) is fixed, as
`zext_proto_file_t` is, because the program allocates it.

| Item | Door | Capability |
|---|---|---|
| 1. A key expression declared on some links | `zext_declare_keyexpr`, `zext_keyexpr_get_link_set` | `keyexpr-on-links` |
| 2a. An entity's set read back | `zext_{publisher,subscriber,queryable,querier,liveliness_token}_link_set` | `link-set-reads` |
| 2b. A set an entity's row of the closed key set names | `zext_config_set_link_sets`, `zext_key_set_entity_t::link_set` | `entity-link-table` |
| 3. Whether a key is routed, per link | `zext_publisher_get_matching_links`, `zext_querier_get_matching_links` | `matching-links` |
| 4. Local declarations against a closed key set | every engine's declaration asks the session's key gate; `zext_config_set_key_set` | policy `key-set`, `key-set-closed` |
| 5. A token's state | `zext_liveliness_token_get_state` | `token-state` |

Items 1 to 3 are the questions and the statements of one policy, `entity-link-restriction`, and
were first laid under `switch-doors`, the capability of the doors they extend. Each is now a
capability of its own (2026-12-03), so each has a size budget of its own on the release DLL and
`switch-doors` keeps the doors that state a set alone; items 1, 2a and 2b imply `switch-doors`,
whose sets they declare, read or give, and item 3 names the links by the same slots without
stating a set, so it selects the cooperative engine's `link-sets` itself.
Item 5 is a capability of its own, `token-state`: one capability per door family, as wz's other
zext doors are, so a program that reads where a token stands states no set to have the door. Its
answer names the links that hold the token by slot, so on the cooperative engine it selects the
same numbering `switch-doors` does (`link-sets`); the value both families name links by,
`zext_link_set_t`, is in a build of either.

## 1. A key expression declared on some links

**The gap.** `z_declare_keyexpr` tells every link the declaration, and every link that comes up
later. zenoh-pico does the same: `_z_declare_resource` builds one declaration and
`_z_send_declare` hands it to `_z_send_n_msg` for the session's transport
(`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_declare_resource(_z_session_t *zn,`).
A program that limits its entities to some links still announces their keys on all of them.

**The door**, the twin of `z_declare_keyexpr` with the options struct every declaring door adds
(`docs/design/zext-conventions.md` N1), whose one member is the set:

```c
z_result_t zext_declare_keyexpr(const z_loaned_session_t *session,
                                z_owned_keyexpr_t *declared,
                                const z_loaned_keyexpr_t *keyexpr,
                                const zext_keyexpr_options_t *ext);
```

- The declaration is told to the nodes behind the links of the set only; a link that comes up
  later is told it only when its slot is in the set; a group is told it only when its slot is.
  Its retraction goes where it went. NULL options, or a set of no slot, is `z_declare_keyexpr`.
- A key that carries a declaration on this session with the same set shares it, as
  `z_declare_keyexpr` shares a whole-key declaration; a declaration under another set, or under
  none, is a declaration of its own, under an id of its own. So the session's table of key
  expressions finds a declaration by its key AND its set (`SessionTables::declare_keyexpr_on`),
  and `z_declare_keyexpr` never takes one made on a set.
- **Where the declaration names the key.** An entity or a send names its key by a declaration
  only when the declaration was told to every link the entity or the send may reach: its own set
  lies within the declaration's (no set lies within no set only). Otherwise the key is named as if
  it carried no declaration: a send names it whole (or by the shared dictionary, as the link's
  key-wire form says), and an entity declares its own key itself, as a session does for a key
  that carries none. This is the one rule (`LinkRestriction::covers`, `RowLinks::covers`), kept
  where the C ABI turns a key into what the wire names (`Covering::wire` and
  `DeclaredKeyexpr::held_on` in `crates/wz-capi-pico/src/keyexpr.rs`), so neither engine reads a
  declaration's set on a send. It lets a later library name the key by the declaration on the
  links of the set and whole on the others; the door's text says only that a link outside the
  set is never sent the id.
- **An entity's own key.** An entity on a set that declares its own key (no caller's declaration
  covers it) declares it on the entity's set (`SessionEngine::acquire_keyexpr_on`, from
  `OwnDeclaration::take` in `crates/wz-capi-port/src/declare_request.rs`), so a peer the entity
  is not told learns no id of its key either. A publisher's and a querier's own key is declared
  on every link whatever set their writes go by: their write filter's Interest names the key by
  it on every link. An engine lends no declaration on a set with an entity's key (`lent_key`,
  `lent_entry_key`), so a key the program makes of the entity's key names it whole.
- **The set is the key's.** A copy of the key (`z_keyexpr_clone`, a key made of its loan) holds
  the same declaration and keeps the same set; `zext_keyexpr_get_link_set` reads it off the key, so a
  key of a closed session still reads it, and a key that holds no declaration (a view, a key made
  with no session, an entity's key) is `Z_EINVAL`, as `z_undeclare_keyexpr` refuses one.
- Refusals, in order: those of the declaring doors' options (the size rule's code for options it
  refuses, `ZEXT_ERR_UNSUPPORTED` for a reserved member set, a NULL session `Z_ERR_NULL`, `ZEXT_ERR_POLICY_OFF` while `entity-link-restriction` is off,
  `ZEXT_ERR_UNSUPPORTED` for an engine that cannot limit a declaration), then
  `z_declare_keyexpr`'s. `z_undeclare_keyexpr` retracts either.

**Both engines.** The row of the declaration in the session's tables keeps the set
(`RowLinks`, the field the entity rows have; with `link-sets` only, so a build without it keeps
no byte). The cooperative engine tells, replays and retracts every row by `links_of` already
(`engine/replay.rs`: `announce_row`, `emit`, `retract_at`), so a key expression row that keeps
its set is told by the same test, the groups by slot (`reaches_group`); its retraction reads the
row's set while the row stands (`prefix_retraction`). The tokio engine tells a key expression in
`announce_keyexpr_locked`, replays it in `face_up_replayed` and retracts it in
`retract_keyexpr_locked`, each to the faces whose slot the set names
(`link_slot_of_face`), and to the groups only for a declaration on no set, as it tells no entity
on a set to a group.

**No heap.** The set is one `LinkRestriction` of the table row and one of the declared key's
object, each kept only with `link-sets` (which `switch-doors` selects); nothing else is kept.

**Why this shape.** It is `z_declare_keyexpr` with the argument every other twin has, so a later
kind of statement (a set made from configured ids, `zext_link_set_from_ids`) makes the same value
and needs no new door. What the wire names is behaviour, not surface: the door states only that
no link outside the set learns the id.

## 2. An entity's set: read back, and given by a table

### 2a. Read back

**The gap.** A program cannot ask which links an entity was limited to. With 2b a set can come
from the config rather than the call, so a program has to be able to read what applied.

```c
typedef struct zext_entity_links_t {
  size_t struct_size;     /* sized: the library writes no byte past it */
  bool restricted;        /* false: the entity states no set and reaches every link */
  zext_link_set_t links;  /* its set when restricted; no slot otherwise */
} zext_entity_links_t;

z_result_t zext_publisher_get_link_set(const z_loaned_publisher_t *publisher, zext_entity_links_t *out);
z_result_t zext_subscriber_get_link_set(const z_loaned_subscriber_t *subscriber, zext_entity_links_t *out);
z_result_t zext_queryable_get_link_set(const z_loaned_queryable_t *queryable, zext_entity_links_t *out);
z_result_t zext_querier_get_link_set(const z_loaned_querier_t *querier, zext_entity_links_t *out);
z_result_t zext_liveliness_token_get_link_set(const z_loaned_liveliness_token_t *token, zext_entity_links_t *out);
z_result_t zext_keyexpr_get_link_set(const z_loaned_keyexpr_t *keyexpr, zext_entity_links_t *out);
```

- One door per kind, as zenoh-pico reads an entity's key (`z_publisher_keyexpr`,
  `z_subscriber_keyexpr`, `z_queryable_keyexpr`): each handle is its own type, and a door of one
  type cannot be handed another. A liveliness subscriber is a `z_owned_subscriber_t` in
  zenoh-pico, so `zext_subscriber_get_link_set` reads it.
- `Z_OK` and the set; `Z_ERR_NULL` for a NULL entity or struct; `Z_EINVAL` for a `struct_size`
  under the base (the whole struct), writing nothing; `Z_ERR_SESSION_CLOSED` for an entity whose
  session is closed; `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no set. A key that holds no
  declaration (a view, a key made with no session, an entity's key) answers `Z_EINVAL`; a
  key declared with no set answers `restricted = false`.
- Where it is read: a subscriber's, a queryable's and a token's set from its row
  (`SessionEngine::entity_link_set`), a publisher's and a querier's from its write filter's record
  (`SessionEngine::write_filter_link_set`), which keeps it (`limit_write_filter_links`): the
  querier's door limits its filter to the set its gets are asked on, so item 3's `routed` of a
  querier names its set too. A key's is read from its declaration's object, which keeps the set
  item 1 gives it, so a copy of the key and a key of a closed session read the same.

**Both engines.** The cooperative engine reads the row's `RowLinks`; the tokio engine reads the
set its entry keeps (`TokenEntry::links` and the subscriber's and queryable's entries). Both
answer `Z_ERR_SESSION_CLOSED` for a closed session before they read a record, so an engine that
keeps its records past the close answers as one that does not.

### 2b. Named by the entity's row of the closed key set

**The gap.** A deployment that fixes at design time which links carry each entity wants a program
written against the upstream calls to split its traffic with no code change
(`docs/design/entity-link-sets.md` 4.4, "Configuration document").

```c
z_result_t zext_config_set_link_sets(z_loaned_config_t *config,
                                     const zext_link_set_t *sets, size_t count);

typedef struct zext_key_set_entity_t {
  zext_entity_kind_t kind;
  uint8_t link_set;   /* the number of the entity's set, from 1; 0 for none */
  uint16_t key;
} zext_key_set_entity_t;
```

- **The set is the entity's, not its key's.** The config numbers its sets from 1 (set `n` is
  `sets[n - 1]`, at most 255), and each entity row of the closed key set (item 4) names its set
  by that number. An entity declared on a session opened from the config by a call that states
  no set (the upstream twin, or a declaring door whose options state none) takes the set its own
  row names, the row of its kind on exactly its key, found as the key gate finds the entity a
  declaration is of: no search by key expression. A publisher on `a/b/*` and a publisher on
  `a/b/x` are two rows and keep sets of their own, which a table chosen by the first row whose
  key includes the entity's could not tell apart. A row that names none, and an entity the key
  set does not declare, leave it with no set, every link, as zenoh-pico declares it. Entities
  only: a publisher, a subscriber, a queryable, a querier and a token; a liveliness subscriber,
  which no row of a key set declares, a session put and get, and a key expression declaration
  state their own sets. The parts of an advanced publisher take its own row's set.
- **The sets stay the program's.** The config keeps the pointer and the count, and the session
  keeps them from its open: the sets lie, unchanged, in the program's memory for as long as a
  session opened from the config stands (a `static const` array), as the key set's arrays do.
  No copy and no heap, which is what the first release (no `std`, no heap) needs.
- A count of 0 takes the table back; a second call replaces the first. Each set is judged at the
  call: `Z_ERR_NULL` for a NULL config or a NULL array with sets; `Z_EINVAL` for a set of no
  slot and for more than 255 sets; a refused call leaves the config as it was. `z_open` refuses
  with `_Z_ERR_CONFIG_INVALID_VALUE`, before anything is dialled, a config that states sets or
  an entity naming one whose session resolves `entity-link-restriction` off, an entity naming a
  set past the table, and sets with no closed key set. `zext_config_set_key_set` of a build
  without `entity-link-table` refuses a row that names a set with `ZEXT_ERR_UNSUPPORTED`.
- The configuration document's form of the same sets (`zext/link-sets`) is read by
  `zext_config_apply_document` (`config-document`, which needs a heap): a list of `{ links }`
  numbered in its order, `links` the slots as whole numbers, each set judged as this door judges
  it, and a slot past 63 or named twice refused. The config owns the sets it reads; sets the door
  lends replace them, as a door's statement replaces the document's, and `z_open` judges the
  document's sets as it judges lent ones. A build without `entity-link-table` refuses the member
  by name.
  This door is the form every build has; a build composed from a fixed program names the same
  numbers in the same rows.

**Both engines.** The table is read by the C ABI, before the declaration reaches an engine: the
engine is handed a set as if the door had stated it (`DeclareRequest::links`), so neither engine
reads the table. A querier's set from the table is limited onto its write filter as it is
declared, which the set a declaring door's options state then replaces.

**Why this shape.** A row is the pair the configuration names (`{ key, links }`) and the set is
the value every door takes; a program that later states sets by configured ids builds the same
value. The rows are borrowed so that a table of any size costs nothing per session.

## 3. Whether a key is routed, per link

**The gap.** `z_publisher_get_matching_status` and `z_querier_get_matching_status` answer one
`bool` for the session: zenoh-pico reads it off the entity's write filter
(`vendor/zenoh-pico/src/api/api.c` @
`matching_status->matching = !_z_write_filter_active(&publisher->_filter);`). With several links a
program cannot ask on which of them a peer declared what the entity writes, nor where a write of
it goes.

```c
typedef struct zext_matching_links_t {
  size_t struct_size;        /* sized */
  zext_link_set_t matching;  /* links whose peer declared what the entity's filter counts */
  zext_link_set_t routed;    /* links a write (a get, for a querier) of the entity goes to now */
  bool matching_unnamed;     /* a link no slot names has such a peer */
  bool routed_unnamed;       /* a write goes to a link no slot names */
} zext_matching_links_t;

z_result_t zext_publisher_get_matching_links(const z_loaned_publisher_t *publisher,
                                               zext_matching_links_t *out);
z_result_t zext_querier_get_matching_links(const z_loaned_querier_t *querier,
                                             zext_matching_links_t *out);
```

- `matching`: the links that are up and whose peer declared a subscriber (a queryable, for a
  querier; a complete one where the querier asks for it) on the entity's key: for a group, a member
  of the group did. The per-link form of the poll's `matching`, read from the same declarations.
- `routed`: where the next write goes, the entity's set and the session's `write-filter-scope`
  applied: under `session`, every link of the set that is up when the filter's one answer opens,
  and none otherwise; under `link`, the links of `matching` within the set, and each group of the
  set that the filters do not ask; under `off`, every link of the set that is up.
- The session's own entities are on no link: whether they count is the poll's `matching`, which
  stays the one answer for them.
- `Z_OK`; `Z_EINVAL` for a `struct_size` under the base and `Z_ERR_NULL` for a NULL struct, judged
  first and writing nothing; `Z_ERR_NULL` for a NULL entity; `Z_ERR_SESSION_CLOSED` once the
  entity's session is closed; `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no per-link answer.

**Both engines.** Each computes the per-link answer already, for `write-filter-scope = link`: the
cooperative engine's `FilterMatch::declared_on` and `Reach` (`engine/filter_scope.rs`), the tokio
engine's `FilterMatch::face` and `group` (`faces.rs`). The door reads them for every face and
group instead of for one send (`SessionEngine::write_filter_links`).

**Why this shape.** Two sets of one struct answer the two questions a program asks (who declared,
where it goes) without a second call; the struct is sized, so a later answer (a link's own count of
matches, a listener's per-link form) is a member added, not a door changed. A matching listener per
link, if wanted, is a door of its own that reads the same struct.

## 4. Local declarations against a closed key set

**The gap.** Under `key-set = closed` a message on a key outside the image's set is dropped before
a subscriber is looked up, but a local declaration on such a key, or in a role the image does not
declare on it, is made, told to the peers and served: `KeyGate::admit_declared`
(`crates/wz-session-core/src/key_gate.rs`) has no caller.

**What changes.** Every engine's declaration of an entity asks the session's key gate before it
records or tells anything: a subscriber as `EntityKind::Subscriber`, a queryable as `Queryable`, a
token as `LivelinessToken`, a publisher's write filter as `Publisher`, a querier's as `Querier`.
A liveliness subscriber is an Interest, a pattern and no data key, and is not asked, as the gate's
note says of a query's and an Interest's selectors. The one place is the port's two declaration
bodies (`declare`, `declare_filtered`), which ask `SessionEngine::admit_declared` before the
entity's key is declared; each engine answers it from its tables' gate
(`SessionTables::admit_declared`), and a closed session admits, so the step that follows refuses
it as before. The gate is asked only where `wz_session_core::key_gate::CLOSED_BUILT` (the code of
the closed mode is compiled only with `wz-session-core/key-set-closed`): every build of the C ABIs
today takes no lock and makes no call for it.

The refusal is the port's `Refusal::KeyOutsideSet` or `Refusal::KeyRoleUndeclared`, answered by the C ABI as
`ZEXT_ERR_KEY_OUTSIDE_SET` (-31, the key is not one of the set) or `ZEXT_ERR_KEY_ROLE_UNDECLARED`
(-32, the key is one, and the image declares no entity of this kind on it), and counted by the
gate by reason, as a refused message is.

**A closed key set from C** (capability `key-set-closed`, owner ruling 2026-12-02). The library is
built once for every program, so a C program's table comes from the program at run time:
`zext_config_set_key_set(config, const zext_key_set_t *set)`, a sized struct (`struct_size` first)
pointing to the arrays `KeyCatalogue::try_new` checks (the key text, the key ends, the selection
offsets and members, the entity rows), in the program's memory as 2b's rows are. The door judges
the whole table at the call: the kind byte of each entity row against `EntityKind::of_index`, then
the table, and keeps the catalogue it built over the borrowed arrays in the config. The rows are
read in place: `EntityRow` is `#[repr(C)]` over a one-byte `EntityKind` and a `u16` key, laid
out as `zext_key_set_entity_t`, and `EntityId` and `KeyId` are `u16`s.

The `key-set` policy is honoured as the open resolved it, not as the build's default: the
cooperative engine holds the catalogue (`CoopEngine::hold_key_set`, before its open) and the open
installs the gate the session's policy states on its tables, its own queryables' replies and each
face's replies as the face comes up: open, or closed over the catalogue, or over no key where the
program handed none. `z_open` refuses a set on a session whose `key-set` resolves open
(`Z_ERR_CONFIG_INVALID_VALUE`: no gate would ask it), `closed` in a build without the capability
(`ZEXT_ERR_UNSUPPORTED`: nothing would install it), and on the tokio engine, whose tables keep the
build's gate, a stated set or a `key-set` other than the build's (`ZEXT_ERR_UNSUPPORTED`). A C
emission of `scripts/lib/wz_key_set.py` that writes the arrays is not part of this item.

The configuration document states no closed key set. The catalogue is a table the build derives
once (each key's id and, for each key and kind, the selection of entities its pattern
intersects), borrowed in place by the engine for the session's life; a document's form would need
the derivation at run time and a catalogue the engine owns, which neither the catalogue nor the
engine has. Whether a document may state one is an owner decision, not part of this item.

## 5. A token's state

**The gap.** A program cannot read whether the peers hold a token it declared. zenoh-pico's
`z_liveliness_declare_token` sends the declaration once and keeps no state of it
(`vendor/zenoh-pico/src/net/liveliness.c` @ `z_result_t _z_declare_liveliness_token(`).

```c
typedef uint8_t zext_token_phase_t;
#define ZEXT_TOKEN_PENDING 0  /* no link the token may use is up: no peer holds it */
#define ZEXT_TOKEN_OPENING 1  /* a link it may use is up whose peer is still owed it */
#define ZEXT_TOKEN_ACTIVE 2   /* every link it may use that is up has told its peer, one at least */
#define ZEXT_TOKEN_CLOSED 3   /* its session is closed */

typedef struct zext_liveliness_token_state_t {
  size_t struct_size;        /* sized */
  zext_token_phase_t phase;
  zext_link_set_t told;      /* the links whose peer holds it */
  bool told_unnamed;         /* a link no slot names holds it */
  z_result_t last_error;     /* why a link it is owed on has not taken it, 0 for nothing */
} zext_liveliness_token_state_t;

z_result_t zext_liveliness_token_get_state(const z_loaned_liveliness_token_t *token,
                                         zext_liveliness_token_state_t *out);
```

- "May use" is the token's set (item 2), every link for a token with none. A group holds it once
  the group was told it.
- `last_error` is the refusal that holds the token back on a link now: a link whose paced replay
  refused the turn that owes it (`Z_ERR_TRANSPORT_TX_FAILED`, retried at the pace); the tokio
  engine keeps no such record and answers 0 (see below). It is read from the links as they stand,
  so it costs the token row no byte; a refusal the session has got past is not kept.
- There is no closing phase. A token's retraction is made by its undeclaration, which consumes the
  handle the state is read through, and a session's close holds the session's lock until its
  links are gone, so no call can see a token in between. A phase no call can observe is not
  offered; `CLOSED` is what a handle that outlived its session reads.
- `Z_OK` and the state; `Z_ERR_NULL` for a NULL token or struct; `Z_EINVAL` for a `struct_size`
  under the base; `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no such record.

**Both engines.** The cooperative engine tells a peer the session's declarations in its link's
replay order (`engine/replay.rs`), so a token is held by a face whose replay is finished or past
the token's place, and owed on a face whose cursor has not reached it; a refused turn is the
replay's `held_back`, kept until a turn is taken or the link goes. The tokio engine keeps, per
face, the tokens its peer was told (`face.tokens`): a face the set admits that lacks the token
owes it. It keeps no record of why: a face still being replayed and one whose announcement was
lost look alike there, so it answers `last_error` 0 and the phase `OPENING` for both. The
tokio engine leaves the C library in phase P5, so the record is not added to it.

**No heap.** Read from what the faces keep; nothing is added to a row. The cooperative engine's
replay keeps one more flag per face.

**Why this shape.** The phase is the one fact a program branches on, the set says where, and the
error says why; a later fact (a time of the last change, a count of peers) is a member added under
`struct_size`, and a later phase is a value added: a program reads a phase it does not know as
not `ACTIVE`.

## 6. Order of the commits

1. This note.
2. Item 3 (the per-link answer of a filter), then 2a (an entity's set read back), on both engines.
3. Item 5 (a token's state), first under `switch-doors`, then moved to its own `token-state`.
4. Item 1 (a key expression on some links), then 2b (the table), since the table's entities take
   a declared key's set into account through item 1's rule.
5. Item 4 (the check of local declarations).

Each commit carries its tests through the C ABI: a door's answer on a session of each engine the
test build has, its refusals, and the case that fails without the door.
