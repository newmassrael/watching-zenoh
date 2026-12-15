# A basis for every value wz holds

wz holds general mechanisms; a value or a behaviour that only one deployment wants is made in a
package, on top of a wz mechanism (owner, 2026-12-16). A name being neutral is not enough: what is
judged is each value and each behaviour. So every value wz declares carries its basis beside its
definition, and a gate refuses a new one that has none.

## The rule

A basis is one of two things:

- **upstream**: the pinned zenoh, zenoh-c or zenoh-pico has the value or the behaviour, and the
  basis cites the place in the pinned source;
- **use**: no upstream has it, and the basis states, in one sentence, the general use the
  protocol permits that it serves.

A value whose only reason is one comparison target has no basis in wz. It is made in the package
that needs it, through a wz extension point (a trait, or a table the package hands in), and it
leaves wz.

## What carries a basis

Each item below is one row of the gate's population, named by the key the owed table uses.

| Item | Key | Where it is defined |
|---|---|---|
| each value of a policy | `policy <id> <value>` | a `[[policy]]` row of `deploy/wz-config.toml`; a `choice` policy's values are its `choices`, a `bool` policy's `on` and `off` |
| a capability | `capability <id>` | a `[[capability]]` row |
| a limit (its default value) | `limit <id>` | a `[[limit]]` row |
| an option of an axis | `axis_option <axis> <id>` | an `[[axis_option]]` row |
| a profile | `profile <id>` | a `[[profile]]` row |
| a protocol fact | `protocol_fact <id>` | a `[[protocol_fact]]` row |
| a Cargo feature | `feature <package> <feature>` | the `[features]` table of a manifest under `crates/`, `default` excepted |

The Kconfig symbols, the generated Rust modules and the JSON Schema are generated from
`deploy/wz-config.toml`, so their switches are the rows above and carry no basis of their own.

Not items: an `[[upstream_switch]]` row is a switch of an upstream original, the basis itself; an
`[[axis]]` is a question whose answers are its options; `[[role]]`, `[[platform]]`, `[[image]]`,
`[[artifact]]`, `[[cargo_rule]]`, `[[parity]]`, `[[policy_image]]`, `[[assessed_package]]`,
`[[package_feature]]`, `[os]` and `[base]` state how a build is made and assessed, not a value
a node runs with.

## Where the basis lives

On the definition, in one place, in one form a program reads:

- a row of `deploy/wz-config.toml` (capability, limit, axis option, profile, protocol fact): the
  key `basis` of the row;
- a policy: the table `[policy.basis]`, one key per value, beside `[policy.original_default]`;
- a Cargo feature: the table `[package.metadata.wz.basis]` of the manifest whose `[features]`
  defines it, one key per feature. Cargo reads nothing under `package.metadata`, so the table
  changes no build and no lock.

A basis is never written twice. Where a key another gate already holds to the pin states it, the
basis is read from that key, and a `basis` written there as well is refused as a copy:

| Item | The key that is its basis | Held to the pin by |
|---|---|---|
| capability | `upstream_on` names an original, or an `[[upstream_switch]]` row of class `maps` anchors a feature of the capability's name | `upstream_switch_map.py` |
| axis option | `upstream_on` names an original | `upstream_switch_map.py` |
| policy value | `[policy.original_default]` names an original that runs it | `wz_config.py --check` (the notes), the presets' parity tests (the behaviour) |
| limit | `[limit.upstream] zenoh` names a key of upstream's configuration, `[limit.upstream] cite` cites the code that reads it, or `[limit.pico] bound` names a zenoh-pico constant | `wz_config.py --check`, the citation gate |
| feature | an `[[upstream_switch]]` row of class `maps` anchors `<package>/<feature>`; or the manifest is one of `wz-capi-core`, `wz-capi-pico`, `wz-capi-c`, whose `[features]` `wz_config.py` holds to the capability graph, and the feature is a capability with a basis | `upstream_switch_map.py`, `wz_config.py --check` |

The owed table (below) names the items that have no basis; it never states one.

## The form

A basis is a string that starts with its class:

- `upstream: <text>`, where the text holds at least one anchored citation: a pinned zenoh path
  and a needle (`` `zenoh/src/api/session.rs` @ `pub(crate) queryables` ``), or a zenoh-pico one
  (`` `vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock` ``). These are the forms of
  `scripts/lib/upstream_citation_anchor_gate.py` (`ANCHOR_CITE`, `PICO_ANCHOR_CITE`), and the
  citation gate (`bash scripts/wz-verify.sh upstream_citation_anchor_gate`) resolves every one at
  the pin: it reads every tracked file, TOML unescaped, so a basis in `deploy/wz-config.toml` or a
  manifest is resolved with no reader of its own. A line form (`<path>:<line>`) is refused here:
  the citation gate holds that form by a budget that only falls, and its line names something else
  once upstream moves.
- `use: <sentence>`: one sentence, ending in a full stop, saying what general use the protocol
  permits the value serves.

zenoh-c has no citation form of its own in the citation gate. Its behaviour is zenoh's, which it
runs, and is cited at zenoh's source; its own switches are `[[upstream_switch]]` rows. A form for
zenoh-c's own sources is a change of the citation gate.

## The owed table

`deploy/neutral-basis-owed.toml` is a row table (`scripts/lib/row_table.py`), one row an item
with no basis, `"<item key>" = "<class>"`. The class is the package's classification of the item:

- `unclassified`: not classified yet;
- `upstream`: an upstream basis exists and is owed here;
- `use`: a general use exists and is owed here;
- `target`: the item serves one comparison target only and is owed a move to a package.

The table only shrinks. A row goes when its item gets a basis or leaves wz, in the commit that
does it; no row is added, so a new item without a basis is refused where it is made. The first
fill writes every item that has none as `unclassified`; the classification the package sends
sets the classes, and the `target` rows are the list of what leaves wz.

## Tables in code

A table of values in Rust (a number per result kind, a key per id) is reached through what selects
it. Either the build always has it, and then its entries are the protocol's or the preset's,
which the presets' parity tests hold (the pico result table is zenoh-pico's numbers); or a switch
selects it (an axis option, a policy value, a feature), and that switch is an item above, which
needs a basis. A table that serves one comparison target can therefore enter neither way: behind a
switch the switch has no basis, and in place of the preset's table the parity tests refuse it.

What this leaves: a table of a wz-own door, always built, whose entries are values wz chose. Its
basis is its door's capability, not each entry. A basis per entry would need the gate to know
which constants are tables of chosen values, and the code marks none: of the 1,156 top-level
`const` and `static` arrays under `crates/` (measured 2026-12-16), 750 are the dissector's
tables in `wz-capture`. A table of chosen values is moved into `deploy/wz-config.toml` as rows,
generated into the code as the limits are, before it carries a basis per entry.

## The gate

`scripts/lib/neutral_basis_gate.py`:

- `--check`: the items of the checkout. Each basis in the form; no `basis` where a key already
  states it; each item without a basis has its row in the owed table, and each row names an item
  without a basis. Exit 1 with a line per finding.
- `--range BASE..TIP`: the same on the commit TIP, read from git and not the checkout, and the
  owed table of TIP holds no row the table of BASE lacks. Pre-push gate 1k runs it on what a push
  moves main by, and the landing preflight runs it on an item.
- `--fill`: writes the owed table from the checkout's items, keeping each row's class; a table
  that exists keeps only the rows still owed and gains none.
- `--list`: every item, a tab, and where its basis is (`basis`, the key it is derived from, or
  `owed <class>`): the input of the package's classification.
- `--selftest`: the cases, red first: a row added without a basis is refused, and so is a row
  added to the owed table.

Hosted CI runs `--selftest` and `--check` as legs of Layer C0 (`scripts/run-ci.sh`).
