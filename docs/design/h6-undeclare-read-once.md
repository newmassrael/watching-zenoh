# H6: an entity's undeclaration read once, and a column's walk by the one begin

Status: design, 2026-12-06, on `origin/main` `898535aa4` (H5 landed). Size lane, step H6 of
`api-one-body-per-job.md` section 3.7. Nothing here was built by this note. Byte figures are the
`nm -S` of the `pico-api-coop-nostd` image of `898535aa4` (the main session's reading,
2026-12-06; "reading Q"), or are named estimates.

## 1. What stands now

| body | reading Q, B | what it does that another body does too |
|---|---:|---|
| `Core::remove_row` | 833 | finds the row three times before the tables take it out: `entity_of` (its id and the declarations it holds), `links_of` (the match over every table, its key expressions' and write filters' arms dead here) and `SessionTables::undeclare_row`, which reads the row once more (`read_row`); then `place_of` ranks it and `prefix_retraction` finds each declaration it holds again |
| `Core::prefix_retraction` | 89 | a key expression's row found by its handle for its place and links; also the release of a key's hold (`let_go_of_keyexpr`) |
| `SessionApi::walk_column` | 370 | a subscriber's row found by a lookup of its own, its call begun on its `samples()` arm, where the begin of every kind (`SessionTables::begin_entity`) finds a row of any table by its `DeclaredRow` |
| `walk_kept` | 421 | the walk itself; not changed by this step |
| `SessionTables::undeclare_row` | 2,169 | the one undeclaration of every kind (`undeclare_listener` and `undeclare_retracted` inlined); grows by what 2.1 hands back |

`entity_of` and `links_of` are inlined into `remove_row`, so their share is that body's.

### 1.1 A place read too early

`remove_row` reads the places of the two declarations an entity may hold last (the one its key
is named by and the one of its own key) before either goes, then retracts them one after the other
(`retract_keyexpr`). Where both go and the second lies after the first in the declarations'
order, the second's place is one past where it stands once the first went. A face whose replay
told the second and stops right after it (`next` equal to the second's place, a paced replay mid
transfer) reads it as untold (`ReplayCursor::removed`), so the peer is not told the declaration
went and the cursor counts one row too many. The clamp to the last place hides it when nothing
lies after the second. Reached only where pacing is (`ReplayPacing::REACHABLE`).

## 2. The steps

### 2.1 H6a: the undeclaration hands back what its retraction is told by

The tables' undeclaration reads the row once (`read_row`), while it stands. It reads there, too:

- the row's links (a new `RetractedEntity::entity_links`), which `links_of` read;
- for each declaration the row held last, its rank among the declarations and its links, read as
  it goes (`KeyexprGone`): the second's rank one less where the first went before it (1.1). The
  rank is a `ReplayRank`, a `u16` kept only where a pace is reachable and of no byte elsewhere,
  as `ProgressStamp` is: a `usize` rank in every build widened `undeclare_slot` and
  `undeclare_row` by about 90 B each (`2fc55343da`: nostd +110, pdef -4, api -72).

`Undeclared` carries them (`links`, and `keyexpr` and `named` as `KeyexprGone`). Since the tables
keep what each face was told, no replay counts a place: `KeyexprGone` carries no rank and
`remove_row` reads no place. The entity's
own place stays read by `place_of` before the call: it counts the declarations the row still
holds, as every face's cursor does until their retractions are told, and a build that reaches no
pace reads none. The kind check `entity_of` made (a row named as another kind than its table's
name says is retracted by nothing) moves into the tables as `undeclare_entity`, as
`undeclare_row` stays of any kind for the close's walk of the one table. `remove_row` becomes
`place_of`, one call of the tables and the three retractions; a key's release
(`let_go_of_keyexpr`) reads its place and links the same way, so `prefix_retraction` goes.
Fixes 1.1.

Estimate: -150 to -350 B on `api`, 0 to -150 on `nostd` and `pdef` (where pacing is not
reachable, the ranks are not read).

### 2.2 H6b: a column's walk begins its call by the one begin

Read against `364679925` (H6a landed), the step as first laid out does not pay.
`walk_column`'s lookup is `SessionTables::subscriber`, the one `get_in` every reader of the
table calls, not a lookup of its own. `begin_entity` decodes the table from the word at run time,
so its `begin_of` keeps every kind's begin, and the caller would carry an arm for each kind's call
to end it unmade. The duplicate that does stand is between `walk_column` and `attach_column`:
each decodes the port's word to a subscriber's handle, looks the row up and reads its
`samples()`. H6b gives both the one body `column_row` (`advanced` only). `attach_column`
now asks whether the session stands before it reads the row, so a closed session answers
`Closed` for any word. Estimate: -20 to -80 B on the images that hold `advanced`.

### 2.3 The rule

Each step lands alone when `nostd`, `pdef` and `api` read <= 0 against its merge base; a step
that reads more is folded into the next and measured with it. Together the two are about half of
section 3.7's -1,000: the rest of that row's 2,601 B is `walk_kept`, the walk, which no duplicate
of another job's body names, and is left to the column's own step.

## 3. Tests

- H6a: a session-core test that an entity holding both declarations last hands back the second's
  rank one less where the first lies before it, and its own rank and links as `rank_of` and
  `links_of` read them before it went; the coop tests of entities' retraction
  (`entity_tables`, `link_sets`, `closure_drops`) as they stand.
- H6b: `tests::column` as it stands (`walk_column` on a subscriber's row, and on a row that
  went).
