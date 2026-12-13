# One non-generic table core: the typed copies of the session's tables (lane U1, step 3)

Status: design, 2026-11-29, on `142c86b033` (int-1129b). Step 3 of `plan.md` section 5.2's U1 and K of
`docs/design/u1-one-session-core.md`, in the session core's storage files that entity-machine E4 does not
touch (`bounded.rs`, `slot_map.rs`, `row_pool.rs`, `id_map.rs`, `key_arena.rs`). Nothing here was built
or measured by this lane.

## 1. What the core already is, and what is left

The tables' code is already one untyped core where a lane put it: a slot map's free list, generations,
pins and bound (`slot_map::Core`, `RawSlots`, `find_row`, `next_row`, `take_lent_slot`), the peers'
pools on one chain table (`slot_map::ChainSlots`, rowstore RS3), a pooled table's walk and reserve
(`row_pool::RawRows::step`, `reserve`), a lent sequence grown by stride (`bounded::push_erased`) and
its rows dropped by one walk (`bounded::drop_rows`). What is left is the typed code around those calls,
inlined into every caller of every row type.

The size gate's reading of the twin (`deploy/inline_copies.json`, case `pico-api-coop-nostd`: copies,
bytes outside the family's own body) names it family by family. The families of these files over 600 B:

| family | copies | bytes | B a copy | what a copy is |
|---|---:|---:|---:|---|
| `bounded::rows` | 274 | 4,243 | 15 | `LentSeq::rows`: the first row or a dangling one |
| `slot_map::get` (hot) | 89 | 3,784 | 43 | the call of `find_lent_row` and the row's `None` |
| `bounded::deref` | 194 | 3,134 | 16 | a slice of the rows |
| `key_arena::as_str` (hot) | 174 | 2,853 | 16 | the key's text where it lies |
| `bounded::as_slice` | 197 | 2,735 | 14 | a slice of the rows |
| `bounded::push` | 75 | 2,498 | 33 | `LentSeq::push`: the room's check, the row's place, the length |
| `slot_map::find` | 69 | 2,486 | 36 | the policy's columns read and the call |
| `bounded::drop_from` | 71 | 2,371 | 33 | `LentSeq::drop_from`: the length cut, the tail's place, the call of `drop_rows` |
| `bounded::deref_mut` | 93 | 2,314 | 25 | a slice of the rows, to change |
| `row_pool::next` | 27 | 2,209 | 82 | the walk's step and the kind's read of its row |
| `bounded::drop` | 60 | 2,115 | 35 | `LentSeq`'s and `ZeroOption`'s drop, the first through `drop_from` |
| `bounded::as_mut_slice` | 94 | 2,049 | 22 | a slice of the rows, to change |
| `row_pool::lent_space` | 64 | 1,924 | 30 | the directory's read and the kind's space |
| `bounded::retain` | 20 | 1,791 | 90 | `LentSeq::retain`: the walk, `remove` inlined in it, the closure |
| `slot_map::next_in`, `next_from` (hot) | 24 | 3,161 | 132 | the fan's walk |
| `row_pool::iter` | 13 | 1,362 | 105 | a walk's start |
| `slot_map::iter` | 69 | 1,254 | 18 | a walk's start |
| `id_map::lend` | 31 | 1,244 | 40 | a peer's id table lent its pool |
| `id_map::into_entries` | 10 | 1,075 | 107 | the walk out of an id table |
| `slot_map::find_mut`, `insert`, `discard`, `remove`, `entry`, `get_mut` | 91 | 5,167 | 57 | the typed halves of a row's insert and removal |
| `row_pool::start`, `lay` | 36 | 1,830 | 51 | a walk's first place, a pool's layout |
| `bounded::remove` | 27 | 955 | 35 | `LentSeq::remove`, its panic's text among it |
| `id_map::lend_ref`, `release`, `find` | 58 | 2,445 | 42 | the typed halves of an id table's reads |
| `key_arena::text`, `peer_rows` | 140 | 1,677 | 12 | a key's text, the directory's read |

The hot families (`slot_map::get`, `next_in`, `next_from`, `key_arena::as_str`) stay in line: the
receive, the delivery and the put keep them for their instructions, each with its reason in the gate.

## 2. The rule each step applies

A family whose copy is more than a call's arguments becomes one out-of-line body of no type
parameter, its row type a value (the stride, the drop as a function of the row's type); the typed
wrapper keeps only what the type alone can do (the cast of the row's place, the move of a value in or
out). A family whose copy is a call already (`rows`, `deref`, `as_slice`) is not moved: a call costs
what its copy does. No hot family moves, and no step adds a lock, an allocation or a panic.

## 3. Steps

Each is one commit of the session core alone, keeps every test, adds the tests that turn red if it is
undone, and is read on main's explain (the language area's `wz_session_core::bounded` and the sessions
area's `slot_map`, `row_pool`, `id_map`, `key_arena`) and on the gate's rows of its families, which only
fall.

| step | change | families | twin (est.) |
|---|---|---|---:|
| T1 | a lent sequence's push, removal, retain and cut of its tail one body each over the rows' stride (`take_row_erased`, `remove_erased`, `retain_erased`, `drop_tail_erased`), the typed halves the write and the read of one value | `bounded::push`, `remove`, `retain`, `drop_from`, `drop` | -2,500 to -4,000 |
| T2 | an id table's lend, walk out, release and find over the pooled rows' untyped bodies | `id_map::lend`, `into_entries`, `lend_ref`, `release`, `find` | -1,500 to -2,500 |
| T3 | a slot map's typed insert and removal halves (`insert`, `discard`, `remove`, `entry`, `find_mut`) as thin wrappers of the raw bodies, the policy's columns read in them | `slot_map::find`, `find_mut`, `insert`, `discard`, `remove`, `entry` | -1,500 to -3,000 |
| T4 | a pooled table's walk start and step with the kind's read as a value | `row_pool::iter`, `next`, `start` | -1,000 to -2,000 |

What is not a step here: the per-policy forms of the peers' id tables (`FixedIdMap` in a region,
`CountedIdMap` on use) onto the chain table is rowstore's RS4 and RS5, which rowstore read as adding pool
code to the client that links none; and the entity tables' merge into one store with the kind as data
is entity-machine's E3. Both are named in `docs/design/u1-one-session-core.md` section 6.

Not a step either: erasing the cooperative engine's link type at the link boundary, so that its job
bodies are made once. A build of the C API links one engine type: read on 2026-12-06, every engine
symbol of the cooperative client build carries the same link type, and the bodies of functions made
more than once come to some 3 KB over one copy each, none of them the engine's. Erasing the type
saves no body and adds an indirect call to every call on a link. What is left of the tables' typed
copies is a lent table's columns read where it is lent (`SpanCols::place`). Taken out of line alone
it hands back three words, which a call costs as much as the inline reading (it was read larger), so
it falls only where the lend and the operation become one call, as `SlotMap::get_in` and
`get_mut_in` are; the walks keep theirs, being hot.

### 3.1 State of the steps

Read on main at `9d23f37f95` (2026-12-07), by the bodies each row names. A step is done when the bodies
its row names are on main, partly when some are, open when none are.

| step | state | commit | what is on main | left, and whose it is |
|---|---|---|---|---|
| T1 | done | `ff749cdd76` | the row's four bodies, each out of line over the rows' stride (`bounded.rs` @ `unsafe fn take_row_erased`, `remove_erased`, `retain_erased`, `drop_tail_erased`) | nothing |
| T2 | partly | `3225fee07c` (the walk out), `a325f5c7ca` (the find through a lend), `343d379cf3` (the bind and the unbind through one) | the walk out of a pooled id table is T4's raw walk (`id_map.rs` @ `fn into_entries` of `LentIdsRef` is `self.rows.iter()`). A find of one id through a lend to read is one call, the read of the space and the scan one untyped body (`row_pool.rs` @ `unsafe fn find_lent_id`, reached by `PeerIds::find_lent`, which the paired aliases, the declared keyexprs and the key of a declaration just bound use). A bind and an unbind through a lend to write are one call each, the read of the space, the walk and, for an unbind, the move of the row's bytes out and its detach one untyped body (`row_pool.rs` @ `unsafe fn bind_lent_place`, `unsafe fn take_lent_id`, reached by `PeerIds::bind_lent` and `unbind_lent`), which the peer's aliases, its declarations of every kind and its repeats use; a refusal counted reads no space (`count_refused_lent`). The release is one out-of-line body for each value type (`id_map.rs` @ `unsafe fn release` of `PooledIdMap`, from `50e3c768a9`), and a reset is that body (`reset_lent`) | the read lends that walk or count (`declared_ref`, `aliases_ref` before `into_entries`, `count`, `refusals`); and the lends to write that stay whole: the repeats' `clear` and `take_rows` (`declare/remote.rs` @ `fn aliases_mut`), and the `record` and `forget` of the key expressions the session declared (`declared_keyexprs.rs` @ `macro_rules! lent_ids`), whose rows lie in the table and in no space. T2's own; it waits on nothing |
| T3 | partly | `2e10da956f`, `f4739414de`, `73157a09aa`, `8fa81e2867`, `0e2ced74c0`, and this lane's keyexpr change | a lent table's find, its find to change and its walk are one call each, the columns read inside it (`slot_map.rs` @ `fn find` of `SpanCols`, `pub fn get_in`, `get_mut_in`, `iter_in`, `next_from_in`); a slot is added to every span table by one body. The typed removal and discard were wrappers of the raw body in the base (`slot_map.rs` @ `pub fn remove(&mut self, handle: RawHandle)`). The key expression rows a declaration tells, untells or holds again are changed through `get_mut_in` (`session_tables.rs` @ `fn keyexpr_mut`), not a whole lend | the columns read where an insert, a removal or an entry is lent (`slot_map.rs` @ `fn place(&self, lend: SetHandle)`), which falls only where the lend and the operation become one call (the last paragraph of this section). Read on this lane's base: a lend made for one operation alone is left at four places, each one table's (`retract_keyexpr` and the retired keyexpr's removal through `into_entry`, a write filter's `discard`, a pending get's `release` and `into_entry`), where one out-of-line body of the operation is a body more than the copy it saves. T3's own; it waits on nothing |
| T4 | done | `3225fee07c` | the walk's start and step are one body each with the kind's shape a value (`row_pool.rs` @ `struct RawWalk`, `fn over`, `fn next(&mut self, shape: &RowShape)`); the typed `Rows` and `RowsMut` keep the kind's read of the row | nothing |

Totals: 2 done, 2 partly, 0 open, 0 withdrawn. What can start now: the rest of T2 and of T3.

What no step has yet is its reading. Section 3 reads a step on the gate's rows of its families, and
the twin's rows in `deploy/inline_copies.json` (case `pico-api-coop-nostd`) still hold the figures of
section 1 to the byte (`bounded::push` 75 copies and 2,498 B, `row_pool::next` 27 and 2,209): the
case was not read again after T1 or T4 landed, so neither step's fall is recorded there. The reading
is the main session's, on a twin image built at a SHA that holds both.

## 4. What this note does not claim

The per-copy figures are the gate's reading divided by its copies; a step's estimate is that figure less
a call's arguments, times the copies. Each is read on main's build at the step's SHA and taken back if
its families do not fall.
