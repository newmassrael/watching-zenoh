# REMOTE: what a peer declares, held and read

Status: read, 2026-12-18, lane rx-deliver-1218 (lane RXD, its REMOTE part). Read from the explain
report of main `40e52bfc6e` for `pico-api-coop-nostd` (measured commit `e54abad383`, zenoh-pico
pin `6a881c21dad1`), the report `docs/size/steps/sessions-map.md` and
`docs/size/steps/conn-one-reader.md` read. Nothing of this note was measured by an experiment;
every figure not read off the report is an estimate and says so.

The job is REMOTE of the sessions map: a peer's declarations of subscribers, queryables and
liveliness tokens, and their retractions, read off the wire, held, and told to what watches them.
Section 3 finds no structural replacement in it: what a peer declares is already one row of every
kind, held by one peer side over a kind given as a value. The steps that stand are one diet
(section 4) and a list of behaviours of zenoh's that the zenoh-pico preset carries (section 3.4).

## 1. zenoh-pico: the same job

Seven bodies, 2,942 B on the api case (the interest's own bodies left to INTEREST):

| function (file @ function) | B | what it does |
|---|---:|---|
| `src/session/interest.c` @ `_z_interest_process_declares` | 798 | one switch over the kind, the key resolved once, the row kept or its completeness changed, the interests collected under one hold |
| `src/session/liveliness.c` @ `_z_liveliness_process_remote_token_declare` | 621 | a token kept by its id, the first declaration of an id winning |
| `src/session/interest.c` @ `_z_interest_process_undeclares` | 568 | the row found by (id, kind), the interests collected, the row dropped |
| `src/session/resource.c` @ `_z_get_keyexpr_from_wireexpr` | 359 | the one resolve of a wire key |
| `src/session/liveliness.c` @ `_z_liveliness_process_remote_token_undeclare` | 345 | a token's id taken out, its key told |
| `src/session/interest.c` @ `_z_interest_process_declare_final` | 216 | a final handed to the interests |
| `src/session/liveliness.c` @ `_z_liveliness_process_declare_final` | 35 | |

Its relation is one list of rows (key, id, kind, completeness, peer) for every kind
(`vendor/zenoh-pico/src/session/interest.c` @ `static z_result_t _unsafe_z_register_declare(`),
found by a walk on (id, kind) (`static _z_declare_data_t *_unsafe_z_get_declare(`). A declaration of
an id it holds changes the completeness alone
(`prev_decl->_complete = msg.is_complete;`); a second id on the same key is a second entity, told
again. Tokens are kept a second time, by id, in an int map of their own
(`vendor/zenoh-pico/src/session/liveliness.c` @ `const _z_keyexpr_t *pkeyexpr = _z_keyexpr_intmap_get(&zn->_remote_tokens, id);`).
A publisher's write filter keeps its own list of the (peer, id) it reaches
(`vendor/zenoh-pico/src/net/filtering.c` @ `static void _z_write_filter_callback(`). The relation is
on the heap: a row it cannot allocate is not checked
(`zn->_remote_declares = _z_declare_data_slist_push_empty(zn->_remote_declares);`).

## 2. wz: every body of the job

16 bodies, 8,367 B (sessions 5,453, language 1,957, codec 546, transport 325, keyexpr 67, driver
19); over zenoh-pico by 5,425 B read as whole bodies. The sessions map read one area of them
(5,374 against 2,044). `dispatch_declare_record` holds more than this job: the key declarations
(`pubsub/alias_absorb.rs` @ `absorb_declare_view`), the finals and the matching re-reads are dispatched by it.

| body | B |
|---|---:|
| `SlotObserverOf::dispatch_declare_record` (the engine's instance) | 3,244 |
| `engine::direct::DirectSink::declare` | 1,831 |
| `KindDecls::read_token_view` | 1,493 |
| `RemoteDeclTable::apply_undeclared` | 425 |
| `RemoteDeclPeer::reaches` | 312 |
| `RemoteDeclPeer::bind` | 264 |
| `KeyMeets::new::call` (of `declarations_of_record`) | 225 |
| `RemoteDeclPeer::held_among` | 182 |
| `RemoteDeclPeer::forget` | 132 |
| `PooledIdMap::release`, three instances | 128 |
| `read_token_view`'s closure, `same_key` and two shims | 131 |

By the source function of each line, the largest:

| source function (file @ function) | B | bodies |
|---|---:|---:|
| `slot_observer.rs` @ `declarations_of_record` | 362 | 3 |
| `row_pool.rs` @ `next`, `iter_lent` (walks of a peer's rows) | 423 | 4 |
| `row_pool.rs` @ `get_lent_id` (a find of one id) | 244 | 2 |
| `row_pool.rs` @ `remove_lent_id` | 238 | 3 |
| `wireexpr_resolve.rs` @ `resolve_parts`, `MappingSpaces::of_aliases` | 364 | 3 |
| `declare/remote.rs` @ `apply_undeclared`, `apply_declared`, `dispatch_declare_view_with_local`, `reach_of`, `dispatch_record_of_kind` | 587 | - |
| `id_map.rs` @ `count_refused`, `tallied` | 209 | 3 |
| `engine/pinned.rs` @ `hand_peer_token`, `engine/registry.rs` @ `split_with`, `engine/replies.rs` @ `hand_token`, `reply_sink.rs` @ `new` | 439 | 1 |
| `liveliness_subscriber.rs` @ `take_token_view`, `told_declared`, `sourced_id`, `next_sourced_id`, `write` | 364 | 2 |

The rows' own bodies are out of line and one each, shared by every kind and every keyed table:
`RawRows::bind_place` 223, `detach` 222, `retain` 195, `take_lent_id` 180, `find_id` 113, `step` 100,
`find_lent_id` 86, `bind_lent_place` 49 and the walk's `RawWalk` 177.

## 3. The structural cause

### 3.1 The relation is already one

`crates/wz-session-core/src/declare/remote.rs` holds a peer's declarations as one row type
(`PeerDeclaration`), one peer side for every kind (`RemoteDeclPeer`) and each step as one body over a
kind given as a value (`DeclKind`); a token is bound by the same body
(`liveliness_subscriber.rs` @ `if !self.0.bind(keys, TOKEN, id, resolved, false, met) {`). The
kinds' rows lie in three tables (`ByKind<PeerDeclarations<P>>`), each lent its own slot, and every
table is read by the shared raw bodies above. One table with the kind as a column, zenoh-pico's
shape, changes where rows lie, not the code that reads them: the per-call wrappers (`get_lent_id`,
`remove_lent_id`, the walks) stay as many as their callers, and a walk of one table of every kind
reads the rows of the other kinds too. It deletes no body, so it is no step.

### 3.2 The key is resolved by one body

`wireexpr_resolve.rs` @ `fn resolve_rows` is out of line and the one body every form of a wireexpr
is resolved by. `resolve_parts` and `of_aliases` (364 B over three bodies) are the calls to it and the
building of the spaces it reads, one per path. The three paths do not repeat each other at run
time: a token is taken ahead by the engine (`engine/registry.rs` @ `const READ_TAKES: TakenAhead`,
`tokens: cfg!(feature = "liveliness")`), claimed by a get or taken for the subscribers, and the core's
dispatch then skips the tokens' plane. The sessions map's reading of a second and third resolve
(section 4.3 there) is replaced by this one.

### 3.3 The same id looked up again (the cause that stands)

A declaration finds its row twice: the bind's walk (`RemoteDeclPeer::bind`, `bind_lent_place`), then
`declared_find` for the key its observers hold (`remote.rs` @ `fn apply_declared`,
`held: RemoteDeclPeer::<Q>::declared_find(&peer.declared, keys, kind, id)`). A token finds it three
times: `bound_as`'s find for the first-wins rule (`liveliness_subscriber.rs` @
`if self.tokens(keys).find(id).is_some() {`), the bind's walk, and `told_declared`'s find for the held
key (`.tokens(keys).find(id)`). zenoh-pico finds the row once in each
(`_unsafe_z_get_declare` before it keeps or changes the row). The finds are the `get_lent_id` lines:
103 B in `dispatch_declare_record`, 141 B in `read_token_view`, and a walk of the rows per call.

### 3.4 What the job does that zenoh-pico's does not

For each behaviour of the peer side, whether the api image (the zenoh-pico preset,
`configs/profiles/host-peer-admin.conf`) links it, by the lines of its source in that image;
whether zenoh-pico keeps the same contract; the switch that leaves it out; and what leaving it out
breaks.

| behaviour | api B | in api | zenoh-pico's contract | switch | left out |
|---|---:|---|---|---|---|
| a repeat under another id told once (`told_as`, `held_as`, `held_among`, the aliases) | 237 | yes | no: another id is another entity, told again (section 1) | none (`alloc`) | the observers hear each id, declared and retracted in pairs, as zenoh-pico's do; matching reads the rows either way |
| a token declared by its key, id 0 (`sourced_id`, `next_sourced_id`, the retraction's `resolve_ext_keyexpr_in`) | 207 | yes | no: tokens are kept by id (`_z_keyexpr_intmap_get(&zn->_remote_tokens, id)`) | none (`alloc`) | tokens a router relays by key fall on one id, as in zenoh-pico |
| retractions of an unknown id counted (`unknown_undeclares`) | 22 | yes | no: an error is returned, nothing is counted | none | a counter no door of the preset reads |
| the bounds of each kind (`quota`, `key_quota`) | 0 | the values only | no: the heap bounds it, and a row not allocated is not checked | the limits' values | the tables of a build without a heap are unbounded: kept |
| a refused declaration missed (`missing`, `miss`, `found_all`) | 64 | yes | no refusal to miss | none | a matching listener reads a peer whose declaration was refused as reaching nothing: kept |
| a row's verdict for the write filters (`Met`, `FilterMoves`, `KeyMeets`) | 307 | yes | yes: the write filter's list of (peer, id), kept in the row here | none | the filter's verdict: kept |
| the initial final and a peer that answers interests (`initial_final`, `answers_interests`) | 79 | yes | the final yes (`_z_interest_process_declare_final`); the peer's answering is zenoh's aggregate rule read off the peer | none | a write filter misreads the pushes of a peer that answers no interest: kept |
| the epoch of each tabled kind | 0 | no (`type Epoch = ();` on the lent policy) | | | |
| the matching voter of a shared half | 0 | no (no line of it is linked) | | | |
| the token's news, handed out with the tables let go of (`TokenNews::write`, `take_token_view`) | 179 | yes | yes: the callbacks run after the mutex is let go | none | the hand-out: DELIVER's |

The first three rows are behaviours outside zenoh-pico's contract that the zenoh-pico preset carries
with no switch to leave them out: 466 B on the api image, and a walk of a kind's rows on every
declaration and retraction for the first. They are linked on the client and peer images too
(`held_among` is in both). Which of them are zenoh's contract to keep in a named profile, and which
default off in the core, is a decision of the coordinating session, not this lane's.

## 4. The target

No replacement of the relation (section 3.1). One diet, RXD-R1: the bind answers the row it bound,
or held, so no caller finds it again. `PeerIds::bind_lent` (`crates/wz-session-core/src/id_map.rs`)
hands back where the row lies with what it does now, `RemoteDeclPeer::bind` hands the held key to its
caller, and a token's first-wins rule is asked of the bind (an id held is kept, not replaced), so
`bound_as`'s find goes too. It deletes:

| body or lines | B (api) |
|---|---:|
| `apply_declared`'s `declared_find` for the observers' held key | part of 103 (`get_lent_id` lines in `dispatch_declare_record`) |
| `bound_as`'s find and `told_declared`'s find | part of 141 (`get_lent_id` lines in `read_token_view`) |

Estimate (not measured): 100 to 250 B on the api image, less what the bind's answer adds, and one
or two walks of a peer's rows per declaration. The change reaches the id map's bind, which DECL's
lane (`decl-table-1218`) calls and does not change (its DT-R keeps `row_pool`'s and `slot_map`'s
signatures); the step is told to it before it starts.

## 5. Completion proof

Not measured. Rule (c) of the lane holds RXD-R1 until a single-form experiment of it is measured on
nostd and api; the experiment is this lane's next commit when the coordinating session asks for it.
For the relation (section 3.1) the proof is the reading itself: the bodies a merge of the kinds'
tables would share are shared already, one each.

## 6. Steps

- RXD-R1: the bind answers its row (section 4); not started, an experiment first.
- WP-3 and OL-2b: withdrawn. The relation they would make is the one there is (section 3.1); the one
  dispatcher OL-2b names is `dispatch_record_of_kind` over `DeclKind`, and its one hand-out is the
  token's, read with DELIVER (`OL-2d`), whose note follows this one.
- The three behaviours of section 3.4 outside zenoh-pico's contract: handed to the coordinating
  session.
