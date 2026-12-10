# H5: the matching listener as one more kind of the one table of entities

Status: design, 2026-12-06, on `origin/main` `970eb8566a` with `12ea38b1b4` (h5-1206) on top.
Size lane, step H5 of `api-one-body-per-job.md` section 3.7. Nothing here was built by this note.
Every byte figure is the `nm -S` of the `pico-api-coop-nostd` image of `970eb8566a` (built by the
main session, 2026-12-06; "reading P"), or is named an estimate.

## 1. What stands now

A matching listener is a row of a table of its own, `MatchingListeners` (a slot map of
`MatchingRow`, bound `caps::MAX_MATCHING_LISTENERS`), beside the one table of entities, whose rows
(`SubscriberRow`, bound `SUBSCRIBER_ROWS`) are the subscribers, the liveliness subscribers, the
tokens and the queryables, told apart by their callback's variant (`Listener`, `ListenerKind`).

Because it is a table of its own, every job of an entity's row has a second body for the listener:

| job | the entities' body | the listener's own body (reading P, B) |
|---|---|---|
| undeclare in the tables | `SessionTables::undeclare_row` | `SessionTables::undeclare_matching_listener` 589, `SessionTables::unwatch` 466, `listener_on` 292 |
| undeclare in the engine | `CoopEngine::undeclare_row`, `remove_row` | `CoopEngine::unwatch` 1,026 (its listener half), `unwatch_joined` |
| a call that runs while the row goes | `RowCallback` latch, `entity_call_ended`, `join_entity` | the callback taken out of the row for the call and put back (`owed_matching`), `release_matching_listener`, `retire_matching_listener`, `join_listener` (120) |
| hand the owed calls out | the delivery of a sample | `tell_matching` 227 and its closure 1,264 (`owed_matching` inlined) |
| declare | the one declaration of every kind | `declare_filter_matching_listener` 840 (the table's insert inlined) |
| name the row to the ABI | `DeclaredRow` of its table | `EntityRow::of_matching`, retracted through `undeclare_entity` by a tag of its own |

Their sum is 4,824 B, of which the filter's half of `CoopEngine::unwatch` and of
`SessionTables::unwatch` stays (H5d below). `publish_verdicts` (1,111) is named in section 3.7's row but reads the write
filters alone; it does not move with this step and is left to the filters' own step.

## 2. The row

The listener becomes a row of the one table of entities of a fifth kind, as the token became one
(`OwnTokens` is the precedent: a view that reads the kind's rows of the one table as a table of its
own):

- `Listener` gains a fifth variant, the matching listener's, whose payload is what `MatchingRow`
  keeps besides its callback: the filter's handle, the status last told (a cell) and, under
  `key-matching-listener`, whether it owns its filter, with the sink. Where the tables keep no write
  filter its payload is a type of no value, as the token's is where no token is kept
  (`Uncalled`), so a build without filters keeps no arm of it and no room for it.
- `ListenerKind` and `DeclaredTable` gain the kind and its table code; `EntityRow::of_matching`
  keeps its tag and names that code, so the ABI is unchanged.
- The row's fields an entity keeps for its key (the key, its facts, the loan, the links, the
  origin) are left at their empty values: a listener on a filter has no key of its own. A
  listener on a key owns a write filter, as now, which keeps the key.
- `SUBSCRIBER_ROWS` adds `caps::MAX_MATCHING_LISTENERS` where the build keeps write filters, and
  `MatchingListeners` goes, with its lend and its slot code.

### 2.1 What the row costs

Two costs, both read before the cut-over lands:

1. **RAM, each listener.** A listener's row is an entity's row: `size_of` of the entity row less
   that of `MatchingRow` for each listener the preset holds. Read by
   `print_the_arena_a_listener_reserves_at_each_default` (`wz-capi-coop`, `--ignored`) at the pico
   preset: the line of `MAX_MATCHING_LISTENERS` ("B each") on `origin/main` against the cut-over's
   tip, and the line of `MAX_SUBSCRIPTIONS` as the bound of the new figure.
2. **RAM, every entity.** The fifth variant must not widen `Listener`: if its payload is wider
   than the widest of the four, every entity's row grows. The cut-over carries a test that pins
   the callback's size against the four kinds' (the row size of a build without filters, and of
   one with them, equal), and the arena line of `MAX_SUBSCRIPTIONS` must read the same before
   and after.

### 2.2 What the row saves

The listener's own bodies of section 1 (4,824 B) go; each job's shared body gains an arm for the
fifth kind. Estimate: -2,000 to -2,700 B of the twin's function bytes, the estimate of section 3.7.
Read by the main session's three images as every landing is (`nostd`, `pdef`, `api` each <= 0
against the merge base). `nostd` and `pdef` keep no matching listener's arm where they keep no
write filter; the step must read 0 there, not more.

### 2.3 The rule

The cut-over lands when all three images read <= 0 and cost 2 reads 0. Cost 1 is recorded in the
landing's message with the bytes it saved; a cut-over whose RAM per listener exceeds what its
text saved, at the pico preset's count of listeners, is held and put to the coordinator, not
landed by this note.

## 3. The order

Each step lands alone when its three readings are <= 0; a step that reads more is folded into the
next one and measured with it, never landed on its own.

| step | change | deletes | expected |
|---|---|---|---|
| H5a | one unwatch-and-join loop for a filter's and a listener's undeclaration (`unwatch_joined`, `12ea38b1b4`) | the second loop and its join | tens of B in `api`, 0 elsewhere |
| H5b | the listener's calls pinned by the entity's call latch (`RowCallback`) in `MatchingRow`, the callback left in its row for the call | the take and the put back of `owed_matching`, `retire_matching_listener`'s retired row, `join_listener` | -200 to -500 B; may read > 0 alone, then folded into H5c |
| H5c | the cut-over: the fifth variant, the table code, the bound, the declaration through the one declaration, the undeclaration through `undeclare_row` and `remove_row` (a listener that owns its filter ends the filter's Interest there), the hand-out over the one table's rows of the kind (a view, as `OwnTokens`); `MatchingListeners` and `SessionTables::undeclare_matching_listener` deleted | section 1's bodies | -1,500 to -2,200 B |
| H5d | `WatchedRow` loses the listener: `SessionTables::unwatch` and `CoopEngine::unwatch` are the filter's undeclaration alone, `unwatch_joined` folds back into `undeclare_write_filter` | the listener half of each | -200 to -400 B |

The tests that carry the step are the matching listener's tests as they stand
(`wz-capi-coop` `closure_drops` and `entity_tables` on listeners, the session tables' tests on
filters and listeners), rewritten where they reach the tables' own declaration of a listener, and,
with H5c, the test of cost 2.

## 4. What this note leaves open

- The walk of the matching status (`next_matching_change`, `take_owed_matching`) reads the one
  table's rows of the kind, a table of `SUBSCRIBER_ROWS` rather than the listeners' own: a walk
  over more slots for each change the faces make. Its time is read by the matching tests' runs,
  not by a bench of this note.
- Whether the key the row keeps empty can hold the filter's handle instead of the payload, which
  would keep the variant at the sink's width: decided by cost 2's reading, not before it.
