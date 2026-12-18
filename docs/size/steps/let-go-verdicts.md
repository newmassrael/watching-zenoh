# The let-go's verdicts, against zenoh-pico's write filter callback

Status: design, 2026-12-18, lane `driver-links`. Structural replacement `LG`, steps LG-1 and LG-2
(`deploy/size-steps/register/LG-1.toml`, `LG-2.toml`). Nothing was built for this note. Figures are
marked **L** read from the size ledger's explain reports, **R** reasoned from the source, **M** a
measurement the main session is asked for. The **L** figures are the explain reports of main at
`03ed6315f0` (2026-12-18) for `pico-peer-coop`, `pico-client-coop-nostd` and `pico-api-coop-nostd`,
zenoh-pico pin `6a881c21dad1`; a body's bytes are its symbol's, summed over the areas its lines lie in,
and the columns read peer / client / api. The code cited is main's at `f5883045db`.

The cell: `CoreGuard::let_go_moved`, 1,403 / 1,290 / 285 B **L**, which the register's patterns give
to the `platform` family (`CoreGuard`), with the api image's out-of-line
`Declarations::publish_verdicts_at`, 1,459 B **L**, in `matching`. zenoh-pico's unlock writes
nothing; its filters' state is written where a declaration arrives.

## 1. zenoh-pico's unlock and its filters' state, by body

| body @ needle | what it does | peer | client | api |
|---|---|---:|---:|---:|
| `vendor/zenoh-pico/include/zenoh-pico/session/utils.h` @ `static inline void _z_session_mutex_unlock(_z_session_t *zn) { _ZP_UNUSED(zn); }` | the unlock of a build without threads: nothing | 0 | 0 | |
| `_z_mutex_unlock`, `z_mutex_unlock` | the unlock of a build with threads: the mutex alone | | | 26 |
| `vendor/zenoh-pico/src/net/filtering.c` @ `static void _z_write_filter_callback(` | one declaration, undeclaration or dropped peer told to one filter: its target list pushed or dropped, then its state read off the list (`ctx->state = (ctx->targets == NULL && ctx->local_targets == 0)`) and the matching callbacks called where it changed | 471 | 471 | 530 |
| `_z_interest_process_declares`, `vendor/zenoh-pico/src/session/interest.c` @ `// NOTE: it is possible that it is a redeclare of an existing entity` | a peer's declaration: its key resolved, kept on the session's list of remote declarations, the interests its key meets found and each one's callback called | 753 | 753 | 798 |
| `_z_interest_process_undeclares`, `vendor/zenoh-pico/src/session/interest.c` @ `// Retrieve declare data` | the same for an undeclaration | 503 | 503 | 568 |
| `__z_get_interest_by_key_and_flags` | the interests a key meets, by flags | 360 | 360 | 360 |
| `_z_interest_peer_disconnected`, `vendor/zenoh-pico/src/session/interest.c` @ `_z_interest_msg_t msg = {.id = 0, .type = _Z_INTEREST_MSG_TYPE_CONNECTION_DROPPED};` | a lost peer told to every interest | 178 | 178 | 218 |
| `vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)` | the put's read: one field of the publisher's filter, in line | in the put | | |

What the read shows **R**. The state is a byte of the filter's own context, written at the event
that moves it, by the callback of that filter alone; the put reads it through its publisher, so no
generation and no copy are kept. The walk over the interests at each declaration is zenoh-pico's
walk; the share of the two process bodies that is the filters' own (the walk and the call, not the
list of remote declarations, which wz's face tables keep) is **M**.

## 2. wz's bodies of the cell

| body | peer | client | api | what it does **R** |
|---|---:|---:|---:|---|
| `CoreGuard::let_go_moved` | 1,403 | 1,290 | 285 | the inputs read whole (`let_go_inputs`), the verdicts published at them, the due written (`threads` with `listen` or `group`), the memo stored; in peer and client `publish_verdicts_at` is in line |
| `Declarations::publish_verdicts_at` | in line | in line | 1,459 | the memo compared (`verdicts_at`), the prepared puts and the plans forgotten, the judging read off the policy and the links, then one walk of the kept filter rows judging each and writing its word (`FilterVerdicts::publish`, 548 / 532 / 555 of it **L**) |
| `CoreGuard::drop` | 101 | 101 | 268 | the let-go in line: the memo read and compared part by part (`let_go_unmoved`), the call, the key arena's mark, the unlock; the let-go's share **M** |
| `Session::read_matching` | 295 | 295 | 311 | a second walk of the same rows judging each again for its matching listeners (`SessionTables::next_matching_change`), at a service that finds the faces' tables written and at a declaration of the session's own |
| sum | 1,799 | 1,686 | 2,323 | |

Shared and kept: `FaceSets::any_declares` (138 / 131 / 187) and `RemoteDeclPeer::reaches` (162 / 193 / 312),
the one search of the faces' declarations both walks ask; they stay, as every judge of a filter
asks them.

RAM the cell keeps **R**: `EngineHalf::verdicts_at` (`Option<VerdictInputs>`), `plans_at`
(`Option<PlanInputs>`), `let_go_at`'s verdict half, `SessionTables::declared_epoch` (read by
the verdicts alone), and each filter row's answer cache (`WriteFilterRow::verdict`,
`Cell<Option<(u64, bool)>>`), which exists so the second walk does not search again what the first
searched under the same faces' write count.

## 3. Where the bytes are against zenoh-pico

Read against section 1 **R**:

- **The walk and the word are the work zenoh-pico does in its callback.** Each filter judged and its
  word written: about 1,000 B of the 1,403 in peer (the word's walk 548, the judge's halves and the
  policy reads). zenoh-pico pays it at each declaration, wz once a hold that moved its inputs; moving
  it to the declaration deletes nothing.
- **The word carries more than zenoh-pico's state.** A plain way's bits (the put through a filter
  writes no header), the reach's two halves and whether one of the session's own subscribers wants
  the key: work zenoh-pico does not do (W), which this replacement keeps.
- **The memo is wz's alone.** Four counts and two flags read, compared and copied at every hold
  (`let_go_unmoved` in the drop, `let_go_inputs`, `verdicts_at`, `plans_at`): zenoh-pico has
  no input to compare, because its state is written where it moves.
- **The second walk is wz's alone.** zenoh-pico's callback writes the state and calls the matching
  callbacks in one pass; wz judges each row twice, once for the put's word and once for the
  listeners, with a cache between them.

## 4. The replacement

The ultimate structure is zenoh-pico's placement made batchable: **a write of what a verdict reads
marks the verdicts owed, and one walk pays them, the put's word and the listeners' answer from one
judge of each row.** A hold that moved nothing reads one mark, as zenoh-pico's unlock reads
nothing; a hold that moved something walks once.

The writers of what a verdict reads, each of which marks (main at `f5883045db` **R**):

| input | its writers | the mark |
|---|---|---|
| the faces' peer tables | the eight `MatchingRead::wrote` sites (`engine/registry.rs`, `engine/faces_added.rs`, `engine/router_role.rs`, the key ids' read in `engine.rs`) | the count itself: it is the mark |
| the links | `LinkSupervisor::regenerated` (`wz-runtime-coop/src/faces.rs`) | the link table's count read beside the mark, or each change that regenerates marks too: LG-1 decides by the measurement |
| the session's own subscribers | the subscriptions' epoch (`LocalSubscribers::epoch`), kept for the subscribers' own answers | the declare and undeclare paths of the session's own entities mark |
| a filter declared or undeclared | `SessionTables::declared_epoch`'s writers | the same paths mark; the epoch goes |
| a row's plain way, node or reach | the seven `EngineHalf::republish` callers | they mark; `republish` goes |
| a group's ask, the router's speaking (`group`, `router`) | a join, a leave, the router made | they mark; neither is in the three images |

What it deletes: `VerdictInputs`, `PlanInputs` as verdict inputs, `LetGoInputs`'s verdict half,
`Declarations::verdict_inputs`, `Declarations::verdicts_unmoved`, `EngineHalf::verdicts_at`,
`EngineHalf::plans_at`, `EngineHalf::republish`, `SessionTables::declared_epoch` (LG-1);
`Session::read_matching` and its eight callers' walks, `SessionTables::next_matching_change`'s judge
and `WriteFilterRow::verdict` (LG-2). What stays: the walk, the judge, the word and its way bits, the
faces' search, and the due's own memo (`DueInputs`), which is not a verdict.

Correctness the steps hold **R**. A put that finds the session held reads the word the last walk
wrote, as now: the walk runs before the lock is let go of, and a put that takes the session walks
first where the mark is set (`holds_back_in`). The listeners are still told outside the lock, at the
places that tell them now (`Session::tell_matching`): LG-2 makes the walk owe them in their rows and
those places read whether any is owed. Every writer of a verdict's input marking is held by a test
that moves each input alone and reads the next let-go walk, as `LetGoInputs::PARTS` holds each part
of the memo now (`crates/wz-capi-coop/src/tests/let_go.rs`).

## 5. The completion table

| case | deleted, LG-1 | deleted, LG-2 | new | net | bound |
|---|---:|---:|---:|---:|---|
| peer | memo in `let_go_moved` and the drop: 150 to 250 **R**, **M** | `read_matching` 295 **L**, the cache's reads **M** | the marks: 0 to 60 **R**, **M** | -385 to -545 | the family's walk once, at `let_go_moved` 1,403 less the memo |
| client | 150 to 250 | 295 | 0 to 60 | -385 to -545 | the same, 1,290 |
| api | 150 to 250 (in `publish_verdicts_at` and the drop) | 311 | 0 to 60 | -400 to -560 | `publish_verdicts_at` 1,459 less the memo |

RAM, every case **R**: `verdicts_at`, `plans_at`, the verdict half of `let_go_at` and
`declared_epoch` go (about 80 B with the options' tags), and 16 B a filter row with the cache; the mark
is the faces' write count, kept. Nothing is added.

The target the finished replacement is judged at: every image at or below the base, the sessions
area's `platform` and `matching` cells by at least the low end of the net column, and the let-go of a
hold that moved nothing one load and one branch in `CoreGuard::drop` **M**. The bound below that
is zenoh-pico's own callback and walk (section 1); wz's walk is that work and the word's W, so the
cell stays above zenoh-pico's unlock by the walk and is not a loss of the let-go's.

The experiment before any step (feedback rule of 2026-12-18): LG-1's let-go with the memo
replaced by the faces' write count alone, every other input marking it, measured on the three
images and nostd, pdef and api by the main session; LG-1 starts only if its new minus its deleted is
at most zero in every image.

## 6. The steps

- **LG-1, one mark.** Every writer in section 4's table marks; the let-go reads the mark; the memo
  and its types go, with their tests rewritten to the mark (`tests/let_go.rs`,
  `Session::let_goes_written`). Estimate 150 to 250 B a case.
- **LG-2, one walk.** The listeners' answer is read in the same judge as the word and owed in its
  row; `read_matching`, the second judge and the row's cache go; the places that tell the listeners
  read whether one is owed. Estimate 295 to 400 B a case. After LG-1.
