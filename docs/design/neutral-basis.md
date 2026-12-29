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
| limit | `[limit.upstream] zenoh` names a key of upstream's configuration, or `[limit.pico] bound` names a zenoh-pico constant; a `[limit.upstream] cite` alone is none, since it may cite what upstream lacks | `wz_config.py --check`, the citation gate |
| feature | an `[[upstream_switch]]` row of class `maps` anchors `<package>/<feature>`; or the manifest is one of `wz-capi-pico`, `wz-capi-c`, whose `[features]` `wz_config.py` holds to the capability graph, and the feature is a capability with a basis | `upstream_switch_map.py`, `wz_config.py --check` |

The owed table (below) names the items that have no basis; it never states one.

## The form

A basis is a string that starts with its class:

- `upstream: <text>`, where the text holds at least one anchored citation: a pinned zenoh path
  and a needle (`` `zenoh/src/api/session.rs` @ `pub(crate) queryables` ``), a zenoh-pico one
  (`` `vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock` ``), or a
  zenoh-c one (`` `zenoh-c/src/get.rs` @ `pub unsafe extern "C" fn z_get(` ``). These are the forms of
  `scripts/lib/upstream_citation_anchor_gate.py` (`ANCHOR_CITE`, `PICO_ANCHOR_CITE`,
  `ZENOH_C_ANCHOR_CITE`), and the
  citation gate (`bash scripts/wz-verify.sh upstream_citation_anchor_gate`) resolves every one at
  the pin: it reads every tracked file, TOML unescaped, so a basis in `deploy/wz-config.toml` or a
  manifest is resolved with no reader of its own. A line form (`<path>:<line>`) is refused here:
  the citation gate counts that form and no landing may add one, and its line names something else
  once upstream moves.
- `use: <sentence>`: one sentence, ending in a full stop, saying what general use the protocol
  permits the value serves.

A zenoh-c anchor claims the file of that path in zenoh-c's checkout at the version
`scripts/zenoh-c-oracle.pin` states (the `zenoh-c` test fixture, `scripts/install-zenoh-c.sh`).
The citation gate counts them on every run and resolves them with `--resolve`, in the oracle lane
(Layer Z), whose job provisions the checkout; `--resolve` with an anchor and no checkout is a
refusal, not a skip.

## The owed table

`deploy/neutral-basis-owed.toml` is a row table (`scripts/lib/row_table.py`), one row an item
with no basis, `"<item key>" = "<class>"`. The class is the package's classification of the item:

- `unclassified`: not classified yet;
- `upstream`: an upstream basis exists and is owed here;
- `use`: a general use exists and is owed here;
- `target`: the item serves one comparison target only and is owed a move to a package;
- `target-candidate`: the package reads a general use in it and holds it while that is decided
  (below).

A policy's default is zenoh-pico's own value (`wz_config.py --check` holds it beside
`[policy.original_default]`), so the default value of a policy is always derived, and the rows
of a policy are its other values. Where zenoh-pico's value is a judged defect the policy names it in
`defect` and defaults to the value that keeps the promise (`docs/capi-pico-differential.md`, 4.5), and where the
owner ruled another default the policy states the ruling in `owner_default`: there zenoh-pico's
value is the derived one, and the default is a row like any other.

The table only shrinks. A row goes when its item gets a basis or leaves wz, in the commit that
does it; no row is added, so a new item without a basis is refused where it is made. The first
fill wrote every item that has none as `unclassified`, and the package's classification set the
classes: its `B` items are `target`, the list of what leaves wz, and the items it reads as a use
but holds are `target-candidate`. A row may carry notes above it (what is owed, an anchor that
already holds part of it), which a merge and `--fill` keep.

### A candidate

A `target-candidate` row is held to two things while it is decided, by the gate on every run:

- it is not on by default where zenoh-pico does not run it: a capability with no `default = "off"`
  names zenoh-pico in `upstream_on`, an axis option that is its axis's default names zenoh-pico,
  and a policy value that is the default is zenoh-pico's;
- its name and words describe a use, not one deployment, by a public rule
  (`DEPLOYMENT_SHAPES`): no word that names a deployment or its owner (a vehicle, a customer, a
  plant, `we`, `the deployment`), no ticket's id, no address, no endpoint, no node's id. The
  protected vocabulary of a package is no part of the rule; it stays out of the repository, and
  the push hook's gate 0 holds every added line to it.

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

A constant of a C ABI is reached the same way: `ZEXT_SESSION_REGION_HEAD_BYTES` is a value of
the door the `object-pool-region` capability builds and no item of its own. Its basis is a size derived from what the head
holds, written as the build's own expression, or its door moves to a package.

## The gate

`scripts/lib/neutral_basis_gate.py`:

- `--check`: the items of the checkout. Each basis in the form; no `basis` where a key already
  states it; each item without a basis has its row in the owed table, and each row names an item
  without a basis. Exit 1 with a line per finding.
- `--range BASE..TIP`: the same on the commit TIP, read from git and not the checkout, and the
  owed table of TIP holds no row the table of BASE lacks. Pre-push gate 1m runs it on what a push
  moves main by, and the landing preflight runs it on an item.
- `--fill`: prints the owed table the checkout's items make, each row's class and notes kept; an
  item with no row gets one as `unclassified`, which `--range` refuses as an added row.
- `--list`: every item, a tab, and where its basis is (`basis`, the key it is derived from, or
  `owed <class>`): the input of the package's classification.
- `--selftest`: the cases, red first: a row added without a basis is refused, and so is a row
  added to the owed table, a copy of a derived basis, and a candidate on by default or describing
  a deployment.

Hosted CI runs `--selftest` and `--check` as legs of Layer C0 (`scripts/run-ci.sh`); the
check reads `deploy/wz-config.toml`, the owed table and the manifests (`ARM_READS`).
