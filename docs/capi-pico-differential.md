# A cell-by-cell differential of the zenoh-pico C ABI, with a completeness gate

Status: in progress, 2026-12-19.

Sections 2 and 5 describe the first step as built (`scripts/lib/capi_pico_differential.py`) and
9.4 the cell runner; the rest is the plan. The owner decided the points of section 11 on
2026-12-18. Every figure is read from the tree at origin/main `cc769bff7e` and named as such. Line numbers of `vendor/zenoh-pico` are of the submodule at its pin (`6a881c21dad1`,
zenoh-pico 1.10.2).

## 0. The problem, and why the gates did not see it

wz's pico C ABI (`crates/wz-capi-pico`) is the core's preset of zenoh-pico. A program written
against zenoh-pico's headers must see the same answers from wz, or a stronger one where zenoh-pico
has none. Several edges were found to differ, each by a person reading source or writing a
scenario, none by a gate:

- `z_keyexpr_is_canon` on a key that is not canon answered a status other than the one zenoh-pico's
  walk stops at (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_keyexpr_is_canon(`, `vendor/zenoh-pico/src/session/keyexpr.c` @ `zp_keyexpr_canon_status_t __zp_canon_prefix(`, `vendor/zenoh-pico/src/session/keyexpr.c` @ `zp_keyexpr_canon_status_t _z_keyexpr_is_canon(`).
- An owned error reply in its null state: zenoh-pico lends the empty value
  (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @ `attribute const prefix##_loaned_##name##_t *prefix##_##name##_loan(`) and copies it with `Z_OK`
  (`vendor/zenoh-pico/src/protocol/core.c` @ `z_result_t _z_value_copy(_z_value_t *dst, const _z_value_t *src) {`); wz lent nothing and refused the clone.
- The contiguous view of a payload in its null state: zenoh-pico answers an empty view with `Z_OK`
  (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_bytes_get_contiguous_view(`).
- Zero-length copies, where zenoh-pico is the defective side: `z_string_copy_from_str(s, "")` and
  `z_slice_copy_from_buf(s, p, 0)` answer out of memory (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_string_copy_from_str(`,
  `vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_slice_copy_from_buf(`, through
  `vendor/zenoh-pico/src/collections/slice.c` @ `_z_slice_t _z_slice_copy_from_buf(`), and `z_string_copy_from_substr(s, p, 0)` answers `Z_OK`
  and leaves a value its own check calls empty (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_string_copy_from_substr(`,
  `vendor/zenoh-pico/include/zenoh-pico/collections/slice.h` @ `static inline bool _z_slice_check(`).
- `z_entity_global_id_new` with a NULL id: zenoh-pico reads it unchecked
  (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_entity_global_id_new(`); wz answered `Z_OK`.

Four more were found by running one program on both libraries, and section 10 reads them too:
`z_info_routers_zid` and `z_info_peers_zid` of a client (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_info_peers_zid(`,
`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_info_routers_zid(`), the fragment reassembly limit
(`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `> Z_FRAG_MAX_SIZE) {`), and the wire answer to a unicast interest and to a
group close (`vendor/zenoh-pico/src/session/interest.c` @ `return _Z_RES_OK;  // Nothing to do on unicast`).

What exists, and why each missed them:

| Device | What it holds | Why it did not see these |
|---|---|---|
| `pico_abi_symbol_census.rs` (`crates/wz-integration-tests/tests/it/files/pico_abi_symbol_census.rs:186-235`) | every public symbol the oracle `libzenohpico.so` defines is defined by wz | the surface, by its own words (`:7-21`): no behaviour |
| `capi_abi_baseline_gate.py` (`docs/design/capi-abi-baseline.md:22`) | prototypes, layouts, values of the public headers | "the library's behaviour is not part of it" |
| twice-and-diff legs (`pico_return_codes_twice_and_diff.rs:4-41`, `pico_bytes_alias_twice_and_diff.rs:4-45`, about twenty more) | one C driver compiled once, linked to both libraries, stdouts compared | each is hand-chosen; nothing lists the cells no leg asks |
| `pico_owned_gravestone_twice_and_diff.rs:4-18` over `crates/wz-integration-tests/src/owned_probe.rs:1-19` | every owned type the header declares: null, check, move, drop | generated from the header, the right shape, but it never loans, clones or reads a value: the error reply and the payload view are exactly that |
| `crates/wz-capi-pico/src/owned_rows.rs:1-17` (crate test) | the same rule, stated from `olv_macros.h`, on wz alone | no oracle runs |
| `crates/wz-integration-tests/tests/it_wz_capi_pico/files/pico_pure_function_oracle.rs:1-50` | pure functions of both libraries, `dlopen`ed side by side | a handful of functions, at chosen inputs |
| `scripts/lib/pico_upstream_programs.py` (control, `:163-191`) and Layer Z | zenoh-pico's own tests and examples on wz | upstream's example inputs only |
| `scripts/lib/pico_windows_fuzz.py:4-35` | a peer's bytes fuzzed into wz's Windows DLL | crash only, no oracle, the wire and not the API |
| `conformance/differential` (`Cargo.toml:4-12`) | the Rust family crates against upstream's | Rust, not the C ABI |
| Layer Cmut (`.github/workflows/mutation.yml:4-14`) | kill rate of a crate's own suite (`docs/mutation-testing.md:111-114`) | measures the crate's tests, not a differential; the pico scope is three files (`deploy/mutation_ratchet.json:72`) |

The pieces are there: a compile-once, link-twice runner (`compile_pico_source`,
`crates/wz-integration-tests/src/lib.rs:2081`), a probe generated from the preprocessed header
(`owned_probe.rs:30`, `:75`, `:218`), the oracle build (`scripts/lib/fixtures.toml:38-67`), and a
deterministic world for wz (`crates/wz-capi-pico/src/sim_world.rs:1-40`). What is missing is the
table: a list of every exported function, every input class of every parameter, and a verdict for
each cell, so that a cell nobody asked is a red and not a silence.

## 1. Where this note lives

`docs/` holds the operating notes of a lane at the top (`mutation-testing.md`,
`capi-pico-stability.md`, `capi-pico-on-coop-engine.md`) and the design of one change under
`docs/design/`. This is the note of a lane that will run for as long as the pico ABI exists, so it
is `docs/capi-pico-differential.md`, and becomes that lane's manual as the steps land. No existing
note should hold it: `docs/design/capi-abi-baseline.md` excludes behaviour by its first section,
`docs/design/pico-api-completeness.md` is about two upstream programs, `docs/completeness-scoreboard.md`
is the board this lane adds a figure to (section 5), and `docs/upstream-parity.md` is measurement.

## 2. The inventory: every function zenoh-pico exports, with its parameter types

### 2.1 Drawn from the reference itself (owner 2026-12-18)

The inventory is drawn from zenoh-pico itself, built as the `host-peer-ext-admin` profile builds wz's library, and from nothing wz writes:
`deploy/capi-pico-differential/reference.json`, which `capi_pico_differential.py --draw TREE`
writes from a tree `pico_upstream_programs.py --host-library host-peer-ext-admin --build-into
TREE` built (the `build` leg of Layer Zpu). In that tree zenoh-pico is built at the pin with every
switch that profile's features answer for the host (`reference_library`,
`wz_config.pico_reference`) and its values (`library_values`), as a shared library, beside wz's
library of the same profile. A switch a session's policy holds is off in that control, as
a size reading needs it; the drawing refuses the tree where such a switch's capability is in wz's
library, so the reference never leaves out a function that library carries (`held_refusals`).
Today the one held switch, `Z_FEATURE_MULTICAST_DECLARATIONS`, has a capability the profile
leaves off, and the two readings agree.

The two candidate readings answer different questions. The library's exported symbols (`nm`,
`.dynsym`) are what a linker resolves against: a program that names a function the library does
not define does not link, whatever a header says. The public headers' declarations are what a
program can write: a body a header defines `static inline` is compiled into the program and is
not the library's at all, while a call it makes is. Neither alone is the drop-in's obligation:
`.dynsym` holds Mbed TLS, linked into the library, and zenoh-pico's internal plane, which no
program writes; the headers hold inline bodies and declarations of functions the build does not
define. The textbook answer is the one a linker gives for a program: the link closure of the
headers. A probe includes `zenoh-pico.h` through the build's `config.h` and takes the address of
every function the headers declare under a name a program may write (ISO C 7.1.3 reserves the
names an underscore begins for the implementation, which is how zenoh-pico marks its internal
plane); compiled by the pinned compiler, the object it leaves is exactly what such a program asks
the dynamic linker for, a call an inlined body makes included. The inventory is every name the
object leaves undefined that zenoh-pico's library exports as a function (`elf_facts.undefined_symbols`,
`elf_facts.exported_functions`). Linkability decides membership; the headers decide the roots,
and give each function its prototype, read as the ABI baselines read theirs
(`capi_abi_baseline_gate.py`'s `extract`, `docs/design/capi-abi-baseline.md` section 11).

The drawing tells apart, for a reader of a pin move's diff, what it leaves out and why:
`header_bodies` (declared and defined by the headers themselves), `unlinkable` (declared and not
defined by this build: a program naming one does not link against zenoh-pico either) and
`unreached` (exported and reached by no program: Mbed TLS and the internal plane). `wz_lacks`
names each inventory function wz's library of the same profile does not export: its one cell is
`missing` (5.1).

Measured on the oracle build of the `zenoh-pico` fixture (`target/zenoh-pico-build`, the unstable,
connectivity and advanced planes on), not the profile's reference: 792 functions (649 `z_`, 107
`ze_`, 17 `zp_`, and 19 of the internal plane that bodies of the headers call:
`_z_fifo_mt_*`, `_z_ring_mt_*`, `_z_rc_*`, `_z_cancellation_token_*`,
`_z_sync_group_notifier_drop`), 91 header bodies, 4 unlinkable, 2,406 unreached. The profile's
reference, drawn at pin `6a881c21dad1` on Layer Zpu's tree: 794 functions (649 `z_`, 107 `ze_`,
19 `zp_`, the same 19 of the internal plane), none wz does not export, 91 header bodies, 4
unlinkable (`z_cancellation_token_take_from_loaned`, `z_liveliness_token_clone`,
`z_liveliness_token_take_from_loaned`, `z_scout_options_default`: declared by zenoh-pico's headers
and defined by no build of it there), 2,391 unreached. Its control states `Z_FRAG_MAX_SIZE` 300000,
the profile's `CONFIG_WZ_LIMIT_PICO_FRAG_MAX_BYTES`; a value switch gates no declaration
or definition of zenoh-pico (no `#if` reads it), so it moves no function of the drawing.

### 2.2 What it does not hold

The well-known encodings (`ZP_ENCODING_*`) are data a program links as it links a function, and no
function: a cell needs a call. One program that names every one zenoh-pico's header declares holds
wz's library to the real one's (`pico_encoding_values_twice_and_diff.rs`). `ENCODING_VALUES_ID_TO_STR`,
which zenoh-pico's library exports beside them, is in none of its headers. The single-threaded profile
(`host-peer-ext-admin-st`) is not drawn: a function only its build exports is outside the
inventory until it is. A macro of the headers that expands to a call is not a root of the probe;
the functions it calls are, where the headers declare them under a name a program may write.

## 3. Input classes, defined once per type

### 3.1 The families

`deploy/capi-pico-differential/families.toml` assigns every parameter type spelling of the
inventory to a family by a regular expression the whole spelling matches, and lists the family's
classes. A class is a partition of the inputs on which a correct implementation behaves alike
(equivalence partitioning), plus the boundary values of each partition. A spelling that no family
or two families match is a finding (section 5). The spellings of the inventory number 237 today
(72 owned, 49 loaned, 36 moved, 36 options, 6 view, 2 function pointers, 36 plain C types).

| Family | Spellings | Classes |
|---|---|---|
| `owned-target` | `z_owned_X_t *`: the target of a constructor, a clone, a take, a declaration | null; junk (uninitialised bytes); gravestone; live (overwritten) |
| `owned-read` | `const z_owned_X_t *`: check and loan | null; gravestone; moved-from; dropped; live-empty; live |
| `moved` | `z_moved_X_t *` | null; gravestone; moved-from; live |
| `loaned-read` | `const z_loaned_X_t *` | null; loan-of-gravestone; live-empty; boundary; typical |
| `loaned-write` | `z_loaned_X_t *` | the same, and aliased (the same object as another argument) |
| `view-target`, `view-read` | `z_view_X_t *`, `const z_view_X_t *` | null, junk; null, empty, typical |
| `options` | `[const] z_X_options_t *`, `zp_X_options_t *` | null; zeroed without the default; defaulted; a member out of its range |
| `text` | `[const] char *` | null; empty; one byte; typical; invalid UTF-8; longer than the arm's limit that bounds it |
| `bytes-read`, `bytes-target` | `const uint8_t *`, `uint8_t *` | null, one byte, typical; null, valid |
| `unsigned`, `signed` | `size_t`, `unsigned long`, `uint32_t`, `uint8_t`; `int`, `int64_t` | zero, one, typical, max-1, max; min, -1, zero, one, max |
| `enum` | `z_whatami_t` and the other enums by name | each enumerator; below the least; above the greatest |
| `out-value` | plain out pointers (`size_t *`, `z_entity_global_id_t *`, `z_clock_t *`, ...) | null; valid |
| `value-read` | `const z_id_t *`, `const z_timestamp_t *`, ... | null; zero; all-ones; typical |
| `cursor` | `[const] z_bytes_reader_t *`, `z_bytes_slice_iterator_t *` | null; fresh; partly read; exhausted |
| `callback`, `context` | closure call and drop pointers, deleters, task bodies; `void *` | null, counting; null, sentinel |

A function of no parameter has one cell, `call`. With these families the 748 functions of the first
inventory, read from wz's baselines, had 4,661 cells; the drawn inventory's figures are the
check's (5.2).

### 3.2 Roles: classes of meaning on top of the type

A `const char *` that is a key expression has classes a locator does not. A **role** is a class
list that overlays the type's for a parameter a row names: key expression, locator, config key,
config value, encoding text, selector parameters, payload size. A role's classes are derived from
what zenoh-pico already enumerates where it can: the key role has one class per enumerator of
`zp_keyexpr_canon_status_t` (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `} zp_keyexpr_canon_status_t;`, nine values), each with a
key that produces it, plus the canon and wildcard forms; the payload size role has the classes of
the arm's limits, below, at and above each (`FRAG_MAX_SIZE` of the arm, the batch sizes), read from
the arm's `config.h` and never written by hand. A role is assigned by the row, because the
prototype carries no parameter names.

### 3.3 The state machine of an owned value

zenoh-pico states one rule for every owned type (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @ `*obj = src->_this;`): null writes
the gravestone, a move leaves the source a gravestone, a drop of NULL or of a gravestone does
nothing, a loan of any owned value lends its value (a gravestone lends the empty value). The states
are therefore: junk, gravestone, live-empty, live, moved-from (equal to gravestone), dropped (equal
to gravestone). A mutex, a condition variable and a task are values of the system's own: no byte of
one says it holds nothing, so the states of each are read by what it still does (a mutex by a try
lock, a task by whether it ran), and three calls have no class to make, each exempt by its reason: a
second lock of a mutex its thread holds, and an unlock of or a wait on one it does not hold.
Reference-counted handles (session, publisher, subscriber, queryable, querier,
token) add: open or declared; closed or undeclared with the owner alive; owner's session closed
under it. These are the classes of the owned, moved and loaned families; sections 4 and 7 use the
same states, so the state machine is written once.

### 3.4 Scenes: behaviour no class of a parameter shows

A class varies what a call is given, and some behaviour is seen only after it returned: what a get
hands its closure reply after reply, which node a session lists once it dialled one, what a time
reads across a borrow. Such a cell is a **scene**, at parameter 0, played by its test on both
libraries.

- Every value a program states for an enum of an options struct has one scene, `"<value> 0 scene"`: the
  test plays what the header promises of the value. The values are read from the headers at the pin
  (`option_values` of `reference.json`): each enumerator of an enum that is a member of a
  `..._options_t`, itself or through a struct it holds, but one that names another of its enum and one
  the library reserves. A value with no row is a line of `not-compared/`, under the same ratchet as
  a function (5.2). The first is `Z_CONSOLIDATION_MODE_MONOTONIC`, four replies of mixed times.
- A function has as many as its tests hold differences no class reaches, `"<function> 0 scene-<name>"`,
  beside the cells of its parameters; the test names the row (5.2). They compare no function whole: one with scenes alone stays in
  `not-compared/`.

## 4. Oracle and verdict

### 4.1 One cell, two arms

A **cell** is (function, parameter, class) with every other parameter at its family's typical
class. A generator writes one C program per family from the inventory, the families and the rows,
as `owned_probe::probe` writes the gravestone walk; it is compiled once and linked twice, against
the oracle `libzenohpico.so` of the arm and wz's library of the same arm (`compile_pico_source`),
as every twice-and-diff leg is. Each cell runs in a child the program forks for it, so a cell
zenoh-pico crashes in is an outcome (the signal), not a lost run, and no cell's state reaches the
next.

### 4.2 What is compared

The outcome of a cell is a record: the return value; for each out and in-out parameter, its
**observation**; the calls and drops each counting closure saw, in order; and the signal if the
child died. The observation of a value is defined once per family from the readers the inventory
holds: for an owned value, its check and, when live, the readers of its loan (lengths, bytes,
strings, the encoding's text, the key's view); a pointer is observed as a relation only (NULL, the
caller's buffer, inside an argument, other), never as an address; a returned loan only as NULL or
not, and through its readers, as where a loan points is a library's representation, of which
zenoh-pico's header promises nothing. A reader observes only after
its own cells are green, and an input of a class is made only by calls whose cells are green: the
harness checks its own fixtures first, constructors and readers before verbs.

### 4.3 The verdict, by class and never by case

| zenoh-pico's behaviour in the class | Verdict |
|---|---|
| defined (it checks the input, or the input is valid) | the two records are equal, a return code to its exact value |
| undefined: a NULL it dereferences, an enum it indexes past, junk it reads | the **stronger guarantee** (owner 2026-12-18), the same for every function: wz answers `_Z_ERR_NULL` for a NULL a parameter requires (`crates/wz-capi-pico/src/result.rs:127-129`) and `Z_EINVAL` (-75) for any other input it cannot use (`result.rs:172-175`, rule E2 of `docs/design/zext-conventions.md:331`); an owned out parameter holds the gravestone, so the program's drop is safe; a view is left empty, for the header names it an uninitialized place (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `view: An uninitialized memory location where a contiguous view on data will be constructed.`), so what it held before the call says nothing; a plain out parameter is untouched; a function returning a pointer returns NULL, a `bool` false, a size 0; nothing crashes, nothing leaks |
| a refusal of its own that has written part of a plain out parameter (a fixed-width read of a payload that ends early, `vendor/zenoh-pico/include/zenoh-pico/api/serialization.h` @ `if (z_bytes_reader_read(&deserializer->_reader, (uint8_t *)val, sizeof(uint16_t)) != sizeof(uint16_t)) {`) | the **stronger guarantee** too: wz answers zenoh-pico's code to its exact value and leaves the parameter untouched, for no program can use what the refused call left there |
| defective, named by a row (4.5) | wz equals the row's expected record |

Which classes are undefined in zenoh-pico is a property of the class and the function's body, so
each class has a default (null, junk and out-of-range: undefined; every other class: defined) and
a row overrides it only by citing zenoh-pico's own check, file and line (the drop of NULL is
defined, `vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @ `if (obj != NULL) f_drop(`). The nightly sanitizer arm (section 9) tests the declarations: a
cell declared defined in which zenoh-pico under AddressSanitizer reports is red, the declaration
being wrong.

### 4.4 Cells that cannot be equal

zenoh-pico's platform API (clocks, sleeps, random numbers, tasks, mutexes) answers what the machine
answers. What a cell of it records is a property a program leans on instead of the answer (a clock
stands between two readings of the system's own, a sleep lasts at least what it was asked, a random
number varies, a fill reaches the bytes it was given and none past them, a block that grew keeps what
it held, a mutex locked twice by a non-recursive lock is a refusal on both), so two such records are
held equal like any others. The number of an entity's id is such an answer too: wz counts the entities
of a session whose id a config states from a place its opening draws, and zenoh-pico from one, so a cell
reads that the entity has a number, and the session it is of whole. A sleep of the greatest durations ends in no run and is an exemption.

The code a refusal of the system is answered with is no property of the machine's: wz answers one on
every host (`crates/wz-capi-pico/src/os/answers.rs`), where zenoh-pico's backends each have their
own, a defect that is not followed. No cell of the inventory is such a refusal but the mutex locked
twice, whose code the two libraries share on a POSIX host, so none has a `pico-defect` row today. The
cells run on Windows (step 9) will meet these, and take that row there:

| Refusal | wz, every host | zenoh-pico, POSIX | zenoh-pico, Windows |
|---|---|---|---|
| `z_mutex_try_lock` of a mutex already held | -80 | -80 | -128 |
| `z_condvar_wait_until` failed for no deadline | -80 | -80 | -128 |
| `z_condvar_wait` failed | -80 | -80 | 0, the failure untold |
| `z_task_join`, `z_task_detach` | -80 | -80 | 0, the failure untold |
| `z_task_init`, `zp_start_read_task`, or a `z_open` that starts the read task, given no thread | -79 | -80 | -79 |

### 4.5 When zenoh-pico is the defective side

A row of verdict `pico-defect` holds the cell, zenoh-pico's place as a path and a text of it (the
anchor form, which survives a pin move that shifts lines), the promise that place breaks in the same
form, and the test that shows both answers. The promise is the arbiter's, asked in this order (owner
2026-12-18): zenoh-pico's public headers and documents, then zenoh-c at its pinned version, then
zenoh at `UPSTREAM_VERSION`. The first that speaks to the cell decides what wz answers, and one of
these verdicts follows (the first three, owner 2026-12-24):

- zenoh-pico keeps its promise: `compared`, wz answers the same;
- zenoh-pico breaks its promise: `pico-defect`, wz keeps the promise and never the defect;
- nothing is promised and the input is one nobody can use: `stronger`, wz refuses it (4.3);
- zenoh-pico keeps its promise, and the owner gave the policy that decides the behaviour a default apart
  from zenoh-pico's own (`owner_default`, below): `policy`;
- wz breaks the promise: `wz-defect`, held by a test of the wrong answer until it is repaired.

A cell none of these takes gets no row until the owner is asked. A judgement stands nowhere else:
a comment of a crate that says the two differ names the cell (5.1). The lane counts such cells apart, as `pico-defects`,
never as wz PARTIAL. The row is held both ways, as the decode differential holds its pinned
disagreements (`scripts/run-ci.sh:20250-20256`): a pico-defect row whose cell stops diverging is
red (zenoh-pico fixed it at a pin move, and wz is now the one that differs or the row is stale).

Where a session's policy decides the behaviour, the row ends with `switched by`, the policy and the
value that keeps the promise. The policy then defaults to that value, keeps zenoh-pico's own in
`[policy.original_default]` and names the row in `defect` (`deploy/wz-config.toml`), so a program
that wants zenoh-pico's behaviour states it and one that states nothing never runs the defect. A
policy with no such row defaults to zenoh-pico's own value, or to the one a ruling of the owner's gives it
(`owner_default`: its date and one line of why), and each other departure is refused:
the default without a `defect` or a ruling by `wz_config.py`, the row and the policy that do not name each other
by this gate's `--check`. A ruled default has a `policy` row the same way, so no default apart from
zenoh-pico's own stands without a class.
A build of the zenoh-pico preset keeps zenoh-pico's own value of each (`WZ_POLICIES_ZENOH_PICO`).

Which promise a cell is a case of is said by the contract, `docs/pico-contract`: zenoh-pico's promises
to a program as clauses, a document a group of functions, each clause with its evidence and its cells.
A clause's class is its cells' verdicts, so the five classes are judged here alone. The evidence of a
clause is in the order of what was promised (zenoh's protocol, zenoh-pico's documents and tests, its
source), and the order above stays the one that decides which promise wz keeps.

A behaviour wz has on purpose is a policy that is off by default
(`docs/design/behaviour-capabilities-as-policies.md`, section 1: upstream's behaviour by default,
wz's own when the session's policy asks). Its cells are run with the policy at its default (records
equal) and turned on (the expected record its test states).

## 5. The completeness gate

### 5.1 What it reads and what it refuses

`scripts/lib/capi_pico_differential.py --check` reads the drawn reference (2.1), the families (3.1) and
two row tables in the form of `scripts/lib/row_table.py`, one fact a line. Several lanes write them at
once, so the cells merge by their rows (`[land.merge.row-table]` of `bx.toml`) and the list is a file a
group:

- `deploy/capi-pico-differential/cells.toml`: one row a cell, `"<function> <parameter> <class>" =
  "<verdict> ..."`, the parameter counted from 1 (0 for `call` and for a scene, 3.4). The verdicts:
  `compared <path>::<test>` (the cell is run against zenoh-pico and the records are equal);
  `stronger <path>::<test>` (zenoh-pico's behaviour is undefined there, and the test holds wz to
  4.3); `pico-defect` followed by zenoh-pico's place in the anchor form the tree cites it by (the
  path under `vendor/zenoh-pico` in backticks, `@`, a text of that file in backticks), `against` and
  the promise it breaks in the same form (under `vendor/zenoh-pico/include` or `vendor/zenoh-pico/docs`,
  or a path of zenoh-c or of zenoh), and `by <path>::<test>`, with ``switched by `<policy>` =
  `<value>` `` after it where a policy decides the behaviour (4.5);
  `policy` with the policy and its value in that form, `beside` and zenoh-pico's place, and `by
  <path>::<test>`; `wz-defect` with wz's place under `crates`, `against` the promise or the place of
  zenoh-pico it parts from, and `by <path>::<test>`; `exempt <reason>`. The test's file must exist and
  name both the test and the function, or for a `policy` row the policy.
- `deploy/capi-pico-differential/not-compared/`: one row a function or a value of an option (3.4)
  not yet compared, `"<name>" = "not compared"`, in a file a group: the functions one change compares.
  Two changes that compare two groups meet in no file; a name is in one file, a file goes with
  its last row and the directory with its last file. It is absent now: every function has its rows.

It builds nothing and runs in seconds, in Layer C0. It is red when:

- the reference is not drawn, not in the form `--draw` writes, or drawn at another pin than the
  tree's gitlink of `vendor/zenoh-pico`;
- an inventory function wz does not export has no row `"<function> 0 missing"` exempting it with a
  reason, or has another row or a line in `not-compared/`: a missing function is red until wz
  exports it or a reason exempts it (owner 2026-12-18);
- an inventory function wz exports has no row in either table: a new function is red until its
  cells have rows or it is listed in `not-compared/`, which is allowed for a function the
  commit's drawing gained and for no other cause (owner 2026-12-18; 5.2 says how that is held);
- a function has a row in `cells.toml` and a cell of it has none: a function is compared whole or
  listed whole, and an exemption is a row with its reason;
- a parameter spelling matches no family, or two;
- a row names a function, parameter or class the inventory does not have, a verdict the gate does
  not know, evidence whose file is absent or does not name the test and the function, an exemption
  with no reason, or a zenoh-pico place whose text is not in its file at the pin;
- a function is listed as not compared and has rows (the list must shrink in the same commit), or
  is listed and no longer exported;
- a `pico-defect` row states no promise, a promise that is a body of zenoh-pico, or one whose text is
  not in the header or document it names. The text of a promise of zenoh-c or of zenoh is looked up in
  the pinned checkout by the gate that resolves every such citation of the tree
  (`scripts/wz-verify.sh upstream_citation_anchor_gate`, Layer Z), and this one holds its form;
- a `pico-defect` row is switched by a policy that is not declared, that defaults to another value than
  the row's or that does not name the row, or a policy's `defect` names no such row (4.5);
- a policy whose default the owner ruled has no `policy` row, or such a row names a policy with no
  ruling or another value than its default (4.5);
- a cell of a function or value the contract states is of no clause or of two, or a clause is not in
  the form `docs/pico-contract/README.md` gives;
- a value of an option has a row in neither table, as for a function (3.4);
- a comment of a source under `crates` names a cell (`cell` and the row's key in backticks) no row has.

### 5.2 The number, as a ratchet

The number it prints is how many of the inventory's functions wz exports are not yet compared with
zenoh-pico; beside it, how many wz does not export and how many of those a reason exempts.
`not-compared/` is the first number written out function by function, and the gate keeps the two
equal: a function in neither table is red whatever else changed in the same commit, so a classified
function cannot pay for a new one, and when a function's cells get rows its line goes in the same
commit. The list grows only by a line a commit adds for a function the commit's drawing gained:
absent from the base's drawn list and present in the head's (owner 2026-12-18). One rule covers
both causes a drawing gains a function by, a pin move of zenoh-pico and a better reading of it, and
a function the base already drew, compared or listed, cannot return to the list. It is held
mechanically by the gate's `--added BASE..HEAD` (step 2 of 9.3), which reads the two commits: a line
the base's list lacks is refused when the base's `reference.json` holds the function, when the
head's does not, or when the base's `cells.toml` has rows for it; a base that draws no reference
draws nothing. The landing's preflight asks it of every item that changes the list (gate `pico-diff`
of `scripts/lib/land_preflight.py`), as it asks `abi_register.py --added`; no lane after the landing
can, since a lane reads one tree.

It started at every function of the inventory as wz's baselines read it, 748 of 748, 4,661 cells,
none compared through this table. Drawn from the reference (2.1) it is 791 of 794, 5,005 cells: 80
functions left the list (bodies zenoh-pico's headers define, which its library does not export)
and 126 entered it (the `ze_` API and the internal functions the header bodies call). The twice-and-diff
legs of section 0 compare some cells already; they enter the table when a row names the test that
shows each cell, never by a count.

The comments are held by the same arm. A paragraph of line comments under `crates` that says zenoh-pico
and wz differ and names no cell is counted, and `--added` refuses a range that ends with more of them,
over the sources it changes, than it began with; what it adds is then named line by line. The number
is stored nowhere: `--check` prints it, and it only falls. A comment that judged for itself is how two
sources came to say the opposite of one MONOTONIC get, and the wrong one was read.

A test decides no more than a comment does. One that holds the two libraries to answers of their own
does it through a door that asks for the cell (`each_its_own` of
`crates/wz-integration-tests/src/two_libraries.rs`, whose `JudgedCell` is spelled as a literal), and
`--check` reads the names: one no row has is red, so is one whose row does not judge two answers, and
so is a scene whose row judges two that its evidence holds under no such name. The door itself fails
where either library moves to the other's answer, so a row is read again when either does. What the
gate cannot read is a test that compares by hand and holds two answers without the door. A source
whose test runs both libraries through neither the doors nor `--compare` is therefore counted,
`--check` prints the number, and `--added` refuses a range that raises it.

An answer that parts from zenoh-pico's is a change of the public interface, so the same arm asks for
its record. A cell `compared` at one end of the range and of two answers at the other
is refused where the range writes no pending record of the pico family (`docs/abi/pending`) and does
not move the register a landing files one into. Where only the judgement was wrong, the record is a
`correction` of the revision whose words said it, or the `meaning` no revision said. The rule reads
verdicts, so it sees no answer of wz's own doors (`zext_*`), none of a policy past the cell its
`defect` names, and none that changes under a verdict that stands; their records are their author's
to write.

The figure joins `docs/completeness-scoreboard.md` as a fifth criterion when the cell runner
lands (step 4 of 9.3): `e.pico-functions.not-compared` read from the gate, locked at 0 when it
reaches it.

## 6. Sessions, state and the wire: one deterministic world

### 6.1 Scope decision

Comparing session state (`z_info_*`) and wire frames is in this design, as two observation channels
of the same world the sequences run in, and no second device is built for it. A separate wire
differential would need its own world, its own determinism, its own generator and its own
minimizer: two of everything, drifting apart. The existing wire devices stay and answer other
questions: `pico_wire_dissection.rs` (Layer Ewire, the dissector on bytes wz did not author),
`pico_transport_decode_differential` (the decoder), and the interop legs (wz against a pico peer).

### 6.2 The world

The textbook form is a discrete-event simulation in which nothing but the harness moves time,
draws randomness or carries bytes:

- **No threads.** Both arms run their single-threaded build (`scripts/lib/pico_header_arms.toml:102`,
  `Z_FEATURE_MULTI_THREAD = 0`; wz's `-st` profiles), and the harness steps every session itself
  with `zp_read`, `zp_send_keep_alive` and `zp_send_join`.
- **Time** is the world's: a turn moves it by a fixed step, as
  `crates/wz-capi-pico/tests/support/program_world.rs:33-35` does (5 ms a turn, a wait bounded by a
  count of turns), never the wall clock.
- **Randomness** is the world's, seeded; each session's id is fixed by the config
  (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_SESSION_ZID_KEY`), so ids in payloads and
  documents are equal across arms.
- **Bytes** move through in-memory streams and datagram groups the world holds; it records every
  frame each session writes.
- **Scheduling** is a fixed round robin: a turn steps each session once in a fixed order, and the
  world turns until it rests (no unread byte, no input a step takes at once), as
  `sim_world.rs:15-25` defines rest.

The world is one C source for both arms. It reaches each library through that library's own seam
and through nothing else: zenoh-pico through its porting layer, a build of the same submodule with
`ZENOH_GENERIC` (`vendor/zenoh-pico/include/zenoh-pico/system/common/platform.h` @ `#elif defined(ZENOH_GENERIC)`) whose platform
functions (`z_random_u32`, `z_malloc`, `z_clock_now`, `z_time_now`, the link functions) are the
world's; wz through its program doors, the transport
(`zext_config_set_transport`), the time base (`zext_config_set_time_base`), the entropy source
(`crates/wz-capi-pico/src/entropy.rs:1-15`) and application drive
(`crates/wz-capi-pico/src/drive_mode.rs:43`). That attach before `z_open` is the one place the two
arms' programs differ; every call under test is the same text. The zenoh-pico arm is a new oracle
arm of the `zenoh-pico` fixture, built from the pinned source with no line of it changed, and it
is the oracle of the session cells (owner 2026-12-18).

Topologies are classes of the world: a client dialing a peer of the same library, a client and a
peer under a scripted router stand-in, two peers, a group of three on one datagram group. The
stand-in is part of the world, not under test: a responder written once that answers the opening
and declarations as a router does, the same bytes on both arms, so a client's view of a router is
reachable in a library that cannot be one.

### 6.3 The three observation channels

1. **Calls**: each call's record, as in a cell (4.2), and each closure's calls.
2. **State**: after every turn that rests, the world reads each session through every reader the
   inventory gives a session (`z_info_zid`, `z_info_peers_zid`, `z_info_routers_zid`, the
   connectivity readers) and each entity through its own, and records them.
3. **Wire**: each frame a session wrote, cut into its messages and decoded by zenoh-pico's own
   compiled decoder (`crates/zenoh-pico-sys` binds it, `build.rs:207-218`), not wz's, with the raw
   bytes of each message kept; a message the oracle decoder cannot read is compared as bytes.
   Normalisation is a table of named fields, each with its reason: the batch boundaries, a link's
   first sequence number (compared as offsets from it), and nothing else unless a row adds it. Two
   messages are equal when their normalised decodings are equal and their bytes are equal outside
   the normalised spans.

Order is a contract within one link and within one entity, and not across them (owner 2026-12-18):
the messages of a link and the calls of one entity's closures are compared in order, and the
records are grouped by link and by entity before they are compared, so an order across links or
across entities is never a finding.

## 7. Stateful sequence differential fuzzing

### 7.1 Generation

A sequence is a straight-line program over handle variables
(`s0 = open(config:client); k1 = keyexpr(view, key:canon); p2 = declare_publisher(s0, k1); put(p2,
payload:size=FRAG_MAX+1); turn*; close(s0); drop(p2)`). The generator draws from the inventory with
the typestate of section 3.3: a call is enabled when its handles are in the states its row requires,
and with a fixed probability the generator calls it out of state (a put on a closed session, an
undeclare after the close, a second drop), because the refused paths are where the defects of
section 0 are. Arguments are drawn from the classes and roles of section 3, with a weight on
boundary classes. The same program text runs in both arms' worlds.

### 7.2 Divergence and minimisation

Any difference in the three channels, not covered by a row, is a finding. A finding is replayed
three times on each arm first; records that differ between replays of one arm are a defect of the
harness (red on the harness, never a finding, per the flake-zero rule), not a divergence. Then it is
minimised: delta debugging over the statements, where removing a statement removes every statement
that uses a handle it made; then each argument is lowered to the simplest class that still
diverges (typical before boundary before empty before gravestone before null); then turns are cut.
The result is written as a standalone C program with its seed and both arms' records, committed to
`deploy/capi-pico-differential/corpus/`, and replayed at every landing from then on.

### 7.3 Determinism

A run is a function of the commit, the seed and the execution budget, which is a count of
sequences, never seconds; each night's seeds are derived from the commit and the night's number
and printed. Nothing reads the wall clock, the scheduler or the host's randomness (6.2), so a
finding reproduces on any machine from its seed.

## 8. Gate strength as a number

The differential is only as strong as the defects it can see, so its strength is measured the way
Layer Cmut measures a suite (`docs/mutation-testing.md`): mutate wz and count how many mutants the
differential kills.

- **Mutants**: cargo-mutants at the pin of `deploy/mutation_ratchet.json`, on the files of
  `crates/wz-capi-pico` that define a function of the inventory or a body such a function calls
  inside the crate; the `zext_*` doors are outside, having no zenoh-pico counterpart.
- **Oracle**: the landing cell set and the corpus of 7.2, run against the mutated library, which
  the runner builds from the tree it runs in (never a fixture of another tree). This differs from a
  Cmut scope, whose oracle is the crate's own suite (`mutation-testing.md:111-114`), so the scope
  carries `"oracle": "capi-pico-differential"` and the gate reads the kind.
- **What must die**: every mutant that replaces the body of an inventory function with a value of
  its type, all of them, at once: one that lives means the rows exercise nothing that function
  returns. The kill rate of the rest is held by the ratchet's existing rule (red when the rate falls
  or the missed count rises, or when the row is null). Its floor is the first measured kill rate,
  held as the ratchet's row (owner 2026-12-18), and a run that measures more prints the tighter row
  to commit.
- **Controls**: each run first applies two known mutants (`z_bytes_len` answering 0, the NULL check
  of `z_entity_global_id_new` removed) and refuses the run unless both die, so a runner that linked
  the wrong library cannot report a rate.

The completeness gate of section 5 is proved the same way on itself: its selftest deletes one line
of the real `not-compared/` and adds one export to the real inventory, and each must turn it red.

## 9. Where it runs, what a finding becomes, and the order of the steps

### 9.1 Lanes

| What | Where | Cost class | When |
|---|---|---|---|
| completeness check (5) | Layer C0 and the static gates a lane runs before it reports | seconds, no build | every landing |
| cells: one class at a time, every cell; the corpus | new lane, class E (it reads the `zenoh-pico` fixture; `docs/design/two-tier-verification.md:85-120`), its id given where step 4 declares it in `scripts/lib/lanes.toml` | two links and a fork per cell | postsubmit from its first day (owner 2026-12-18); presubmit once a measurement shows it within 300 s |
| cells: all pairs of classes (a covering array), full product for three parameters or fewer | the same lane | larger | nightly |
| sequences (7) for a budget of sequences | the same lane | the world on both arms | nightly; findings minimised into the corpus |
| sanitizer arm: wz under AddressSanitizer and UndefinedBehaviorSanitizer, zenoh-pico under AddressSanitizer (4.3) | the same lane | sanitizer builds | nightly |
| mutation scope (8) | `mutation.yml`, cadence change | hours | the change run mutates what a commit moved |
| Windows: the cells against wz's Windows DLL and a zenoh-pico built on Windows by the control route of `pico_upstream_programs.py` | Windows host | MSVC builds | nightly, last step |

The lane is not a leg of Layer Epico (`scripts/lib/lanes.toml:1302-1311`), which is nightly for 114
to 193 minutes; its landing half must be able to earn presubmit on its own measurement.

### 9.2 Findings

A divergence is triaged into exactly one of: a defect of wz (fixed with a test in the crate, so
Layer Cmut's own-suite rule holds too, and the cell gets its `compared` row); a defect of
zenoh-pico (a `pico-defect` row, 4.5); a behaviour wz has on purpose (a policy off by default, 4.5);
or a defect of the harness. A finding not triaged is a red of the lane, with one owner, like any
red.

### 9.3 Steps, each landable alone

1. The completeness gate over the inventory, the families, the two row tables, the number as a
   ratchet (section 5). Built with this note.
2. The base-aware arm of the gate (5.2): a line `not-compared/` gains against the base is
   refused unless the commit's drawing gained the function, read from the two commits as
   `abi_register.py --added BASE..HEAD` reads them, and asked by the landing's preflight (gate
   `pico-diff`). Built, with the record it asks of a verdict that parts from zenoh-pico's or comes
   back to it.
3. The inventory drawn from the reference (2.1), its `missing` cells, and Layer Zpu's leg
   `pico-reference` that holds the committed drawing to the tree it builds. Built; the census
   reading its names from the same drawing is not.
4. Cell generator and runner, constructors and readers first, then the owned families; the
   owned-type walk of `pico_owned_gravestone_twice_and_diff.rs` is then a subset of the cells and is
   deleted in the same step, so the old path does not stay beside the new; the scoreboard's fifth
   criterion. Built so far: the program writer and the judgement of the gate's module
   (`--program`, `--compare`, 9.4) and the test that runs them,
   `crates/wz-integration-tests/tests/it/files/pico_cells_twice_and_diff.rs`, for its first ten
   functions; not yet: the lane's own declaration (the test is an ignored one Layer E selects
   meanwhile), the walk's deletion, the scoreboard criterion.
5. Classification of the families without a session: bytes, slice, string, key expression,
   encoding, ids, closures, options. Each step lowers the number.
6. The world: the `ZENOH_GENERIC` oracle arm, the world's C source, wz's attach; session cells,
   state and wire channels. The hand-written legs whose cells it covers
   (`pico_return_codes_twice_and_diff.rs` first) are retired one by one, each retirement naming the
   cells that replace it.
7. Sequence generator, minimiser, corpus replay at landing.
8. Mutation scope with the differential oracle.
9. Windows.

### 9.4 The cell runner as built

`capi_pico_differential.py --program OUT FUNCTION...` writes one C program of every cell of the
functions named, from the same reading of the inventory, families and rows the check makes, so the
cells run are the cells counted. A cell's varied parameter takes its class, every other parameter
the first class of its family the runner can make (`TYPICAL`), and the record says which (`with`).
A cell runs in a child the program forks, under an alarm, several children at once because a cell
waits more than it computes, and its record, printed in the order of the cells, is one line a field: the
return code or value, a returned pointer placed against the arguments (`null`, `argN`,
`inside-argN`, `other`), a returned loan as `null` or `non-null` and its readers, an owned target's
check and readers, whether a moved source was left with the program, how often a closure was called
and dropped once the call returned and once the session it was handed to ended, whether an out value
or view was left untouched, whether a view is empty after a refusal, and the signal or exit of a
child that did not end by itself. A cell whose row exempts it is not run.

The makers are the families' and grow by family: text, bytes, unsigned and signed values, ids and
out values, every owned type's gravestone, moved-from and dropped states, and the live, empty and
one-byte values of strings, slices and payloads. What only a session hands a program (a sample, a
reply and its error, a link, a transport, their events) the session of the cell's world makes, a
scouted hello a responder on the loopback. A length past its buffer is unmade and says so
(`LENGTH_OF`, the first of the roles of 3.2): neither library owns that memory, so such a cell is an
exemption row, never a comparison. The class of options with a member out of its range puts every member of an enum's type past its enum, read from the headers with
the preprocessor condition each stands under; a struct with none has that class unmade.

A session, and what one declares, are made in the cell's own world until step 6 brings the
deterministic one: the child forks a peer that plays one script on both arms over a loopback link,
the handshake and, at each put or get that asks it, the query, the sample or the reply the cell gave
it over a socket of the two just before: as many values come as a cell asks for, each in a frame
with a number of its own, and an answer names the request by the id the library gave it. A value
that never comes ends the cell as soon as its callback is dropped, and the record says which. A session with its tasks sends one put
before they start, because zenoh-pico's first keep-alive goes out as they start unless something was
sent, and a put that may be dropped is refused when it meets one. The peer asks at a put the session
sends once its queryable is declared: a key may be declared in a frame before the queryable's, so a
count of frames would ask one that does not stand yet.
A loaned-write argument of the class aliased is the mutable loan of the object another argument
of its type holds, so the call reads and writes one object through both; a function with no such
other argument has that class unmade. An unmade cell must read alike on the two arms.

`--compare REFERENCE WZ` judges the two records by each cell's row, and fails a cell whose wz record
is the alarm, or whose world one arm could not make, whatever its row says: two such records read
alike and compare nothing. `compared` holds them equal,
`stronger` holds wz's to the guarantee of 4.3 (no signal, the code of the class from the oracle's
own header constants, an owned target left the gravestone), `pico-defect` holds them different,
and a cell with no row is told with both records and judges nothing: that told output is what a
function's rows are written from, after which its line leaves `not-compared/`. A reference
that did not run whole, and a cell one arm recorded and the other did not, are failures of the run.
`stronger` also holds a plain out parameter untouched and a refused view empty, as 4.3 states, and
every value a refusing call was moved consumed: its source left the gravestone, a closure dropped once.

The test runs by name in the `wz_integration_tests_it` target of `wz-integration-tests`
(`--test wz_integration_tests_it cells_of_the_named_functions -- --ignored`). Its first run, 88
cells of ten functions, gave every cell of `z_keyexpr_is_canon`, `z_entity_global_id_new` and
`z_slice_copy_from_buf` a row (equal cells `compared`, the NULLs zenoh-pico crashes on
`stronger`, the lengths past their buffer `exempt`, the empty copy `pico-defect`), and those
three left the list. Triaged next (9.2), `z_bytes_get_contiguous_view` and
`z_string_copy_from_str` left it too: the empty text's copy is a `pico-defect` (zenoh-c at its
pin answers 0 for any text but NULL), and a copy past the largest payload block of wz's memory
plan, which zenoh-pico's heap does not bound, is an exemption, as an allocation's size is not a
contract (section 10). The five reply-error functions stay listed: their live states need a
reply.

The options structs and the configs came next: the 31 defaults doors and twelve doors of a config.
An options struct is read as its bytes with the padding cleared, which a store of each member and a
copy of a whole struct leave differently and no program reads; its class of members out of range is
a struct of ones. A config is read through `zp_config_get` at every key, and a value a call may write
is read after it. Their cells found one defect of wz: a null config, which zenoh-pico's is the
config of no property, was refused by a clone and by an insert. What stays out of the list and in
the old leg is `z_close_options_default`, which no header declares;
`pico_option_defaults_twice_and_diff.rs` goes when the atom that cites it does not.

The 38 functions that take options came next, the first whose cells hold a session. What they moved
in wz: a null pointer is `_Z_ERR_NULL` and a value that holds nothing `Z_EINVAL` at every door, where
the two had been answered by one code; a put or a reply of no payload is one of no bytes, and a
declaration handed no place for its handle is the background one, as zenoh-pico reads both; and every
moved value is consumed on every refusal. What stays apart is zenoh-pico's: it declares and sends
under a key of no text; it answers the declarations of an events listener on a closed session its
internal `Z_SYNC_GROUP_CLOSED`, 6, which a program that tests for a negative code reads as success; a
session's own put and delete, and its list of links, work on after `z_close`; and several refusals
leave a moved value with a program told not to use it again.

The 103 functions that answer by a callback came next: the closures of eleven kinds, the lists of
links, transports and nodes, the matching and miss listeners, and the constructors that keep a
deleter. What they moved in wz: a string made of the caller's buffer runs its deleter when the call
is refused, as a payload and a slice did (4.3, a moved value is consumed on every path); the lists of
a value that holds no session answer `Z_EINVAL`, where a null loan and it had been answered by one
code; and a miss listener of a subscriber whose session closed is refused with zenoh-pico's own
`Z_ERR_CANCELLED`. The context of a closure is not a moved value until the closure is made, so a
constructor refused for want of a place leaves it with the program. What stays apart is zenoh-pico's:
its two lists of nodes go by the session's own role, not the node's; the lists go on after
`z_close`; it calls a closure that holds no function; a miss listener of no subscriber leaves the
closure moved to it; and its check of a payload or a string of no bytes it made says there is none,
after it answered that the making succeeded. zenoh-c's check answers the same, against its own text of
a check and of a creation, so there wz keeps to the text and is apart from both libraries.

The 77 functions that answer a state came next, with the five of an error reply: what a sample, a
query, a reply, a Hello, a link, a transport and an entity say of themselves. What they moved in wz:
a publisher and a querier keep their key past `z_close` and match nothing there, and every entity of
a closed session has the null id; a query of no parameters answers the null view; a string array of
no strings is the null array, which its check answers false of, as zenoh-pico's and zenoh-c's are,
where wz had made it a handle; a matching status or a cancel asked of a value that holds nothing is
`Z_EINVAL`, where a null loan and it had been answered by one code; and a payload or a slice of a
length no object has is refused, where a payload had answered another length. What stays apart is
zenoh-pico's: it lends a reply's sample or error whichever the reply holds, calls a reply no
queryable made one answered with an OK, sends a reply on the key of no text to a query that takes
any, and says an error reply of no byte it copied is not valid.

The 26 functions of the platform came next, each cell a property (4.4), and moved nothing in wz. What
stays apart is zenoh-pico's: a null clock or time crashes it, a fill of no bytes or of no buffer never
returns, a clock offset by the greatest numbers of seconds goes back, and a time that does not fit its
buffer is answered as a text with no end. The values of the options' enums that no scene had played
followed (`pico_option_values_twice_and_diff.rs`): what is held equal is the Push of a put and its
Frame, the bytes of a scout, and what a program's own callbacks hear; all of them are.

## 10. What each part would have caught, and what it still would not

| Example | Caught by | How |
|---|---|---|
| `z_keyexpr_is_canon` on a non-canon key | cells (4), key role (3.2) | one class per canon status; the record's return value differs |
| null error reply: loan and clone | cells, owned state machine (3.3) | class loan-of-gravestone of the loaned family, observed through the reply error's readers |
| contiguous view of a nulled payload | cells | the same class on `z_bytes_get_contiguous_view` |
| zero-length copies | cells, `text` and `unsigned` classes (empty, zero) | the divergence is found by the cell; the judgement that zenoh-pico is wrong is a person's, written as a `pico-defect` row |
| global id with a NULL id | cells, stronger guarantee (4.3) | null on `const z_id_t *` is undefined in zenoh-pico; `Z_OK` from wz breaks the class rule |
| (a) `z_info_routers_zid` of a client | world, state channel (6.3) | topology "client dialing a peer": zenoh-pico counts the dialed peer as its router (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_info_routers_zid(`) |
| (b) `z_info_peers_zid` of a client | world, state channel | zenoh-pico answers none for a client (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_info_peers_zid(`) |
| (c) fragment reassembly limit | world, calls channel, size role | the classes at and above the arm's `FRAG_MAX_SIZE`: zenoh-pico drops the message (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `> Z_FRAG_MAX_SIZE) {`), so the subscriber's closure count differs, and the wire channel shows both arms sent the same fragments |
| (d) unicast interest answered, group close | world, wire channel | zenoh-pico returns at once on unicast (`vendor/zenoh-pico/src/session/interest.c` @ `return _Z_RES_OK;  // Nothing to do on unicast`); the declarations wz sends and the CLOSE on a group close are messages one arm wrote and the other did not; where wz means to, it is a policy whose default must be zenoh-pico's |

The completeness gate alone (step 1) catches none of them: it says how many functions are not
compared. It is what makes each of the rows above owed rather than optional.

What it still would not catch:

- **A wz defect that is symmetric within wz**: two wz sessions agree with each other and differ
  from zenoh-pico only in a way neither the API nor the wire channel shows. A mixed world (a wz
  session and a zenoh-pico session in one process, the two libraries in separate link-map
  namespaces with `dlmopen`) is not in these steps; the interop legs remain the check there.
- **Concurrency**: the world is single-threaded. Races of the multi-threaded build stay with Layer
  Vtsan and Layer S.
- **Time below a turn**: a lease or keep-alive is compared at the turn's granularity, not the
  millisecond.
- **Classes nobody wrote**: a role's class list is only as complete as it is; the nightly sequences
  draw random text inside a role too, which finds more but proves nothing.
- **Undefined behaviour no API can refuse**: a loan used after its owner's drop, a pointer to freed
  memory. No class can make wz refuse it; it is exempt by class, with that reason.
- **Allocation failure**: the k-th allocation is a different allocation in each library, so cells
  cannot align on it; only the property (a clean error, no leak) is compared, in the sanitizer arm.
- **The `zext_*` doors**: no zenoh-pico counterpart, no oracle; their own suites and Layer Cmut hold
  them.
- **Functions of other builds**: the inventory is zenoh-pico built as the profile (2.1); a
  function only another arm's build exports is outside it (2.2).
- **Which side is right**: the differential says two answers differ; a `pico-defect` row or a
  policy is a person's judgement, held afterwards in both directions but not made by the gate.
- **MCU builds and Windows** until step 9: the cells run on the host arms.

## 11. Decided (owner 2026-12-18)

1. An error code is contract to its exact value: a cell's records are equal only when the return
   values are (4.3).
2. Where zenoh-pico's behaviour is undefined, wz answers `_Z_ERR_NULL` for a NULL a parameter
   requires and `Z_EINVAL` for any other input it cannot use, and an owned out parameter holds the
   gravestone after a refusal (4.3).
3. Where zenoh-pico is defective, what wz answers is decided by the header's documentation of the
   function, then zenoh-c at its pin, then zenoh at `UPSTREAM_VERSION`, the first that speaks to the
   cell (4.5).
4. Order is a contract within one link and within one entity, and not across links or entities
   (6.3).
5. The oracle of the session cells is the pinned zenoh-pico, no line of it changed, built through
   its own porting layer `ZENOH_GENERIC` (6.2).
6. The kill-rate floor of the mutants other than body replacements is the first measured rate,
   held as the ratchet's row (8).
7. A function may enter `not-compared/` only in a commit whose drawing of zenoh-pico gained it:
   absent from the base's drawn list and present in the head's. This generalises the first form of
   the decision, an export a pin move brought: a pin move and a better reading of the reference are
   both a drawing that gains, and a function the base drew, compared or listed, cannot return
   (5.1, 5.2, step 2 of 9.3).
8. The cell lane starts postsubmit and earns presubmit by a measurement within 300 s (9.1).
9. The inventory is drawn from the reference itself: every function zenoh-pico built with the
   profile's configuration lets a program bind, read from the built library and its headers, never
   by a prefix of names (2.1). A function zenoh-pico exports there and wz does not is a red
   `missing` cell until wz exports it or a reason exempts it (5.1).
10. zenoh-pico's defects are not followed (owner 2026-12-24): where it breaks a promise of its headers
    and documents, of zenoh-c or of zenoh, wz keeps the promise; where nothing is promised and a
    program can lean on what it does, wz does the same; what neither settles is asked (4.5).
11. The verdict stands in one place (owner 2026-12-24): the row of the cell. A comment names the cell
    and a test holds its row; neither decides (5.1, 5.2).
