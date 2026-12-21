# Feature inventory

Status: reference, 2026-12-22.

The naming convention, the three tests and the conflict policy for wz's atomic features and
presets: what an atom or a preset must be, not which ones exist. The atom set, each atom's status
and source, and the preset memberships are the atomic store's inventory, and this note lists none
of them:

```
mnemosyne-cli query --list-inventory        # the atom set + statuses
mnemosyne-cli query --inventory <atom-id>   # one atom
./scripts/audit-catalog-status.sh --layer A3
```

## 1. Purpose

The composable-framework north star defines wz's
unique value over zenoh / zenoh-pico / zenoh-cpp as the ability to
emit an *arbitrary user-selected composition* of wz's feature
catalog. That catalog holds zenoh's full catalog and is not bounded
by it: upstream zenoh, zenoh-c and zenoh-pico are presets of wz, and
features beyond them are wz features like any other (owner,
2026-10-30). zenoh ships one fixed binary; wz authors SCXML once and
emits per-cargo-feature combinations à la Linux kconfig / Zephyr
project config / Buildroot / NixOS USE flag.

That ambition rests on a contract every future SCXML and Rust crate
must conform to: each feature is named under a convention, each
feature stands on its own (Coherence), and the catalog is fixed at
spec time so feature edges can be reasoned about ahead of build
time. This document establishes that contract.

Two layers of abstraction:

1. **Atomic features** — the smallest unit that can be turned on or
   off. Naming `<domain>-<capability>`. Each must pass the
   Footprint + Plausibility + Coherence three-test.
2. **Presets** — semver-versioned named contracts that bundle atomic
   features. Naming `preset-<target>-<level>`, covering the common
   deploy shapes.

Atomic features are the units that build correctness reasons about;
presets are the named bundles a build selects.

## 2. Naming convention

### 2.1 Atomic features

Atomic feature names follow `<domain>-<capability>` strict kebab-
case, ASCII-only, no version suffix in the name. Maximum three
segments (a `<domain>-<capability>` may extend to
`<domain>-<capability>-<modifier>` where the modifier disambiguates
a closely related sibling, e.g. `transport-link-udp` vs
`transport-link-tcp` where `link` is the modifier subdivision of
the `transport` domain).

The domain set is the store's, not listed here. Derive it:

```
mnemosyne-cli query --list-inventory --json \
  | python3 -c "import json,sys; print(sorted({r['id'].split('-')[0] \
      for r in json.load(sys.stdin) if not r['id'].startswith('preset-')}))"
```

Adding a domain requires an explicit round's ratification.

Capability segments are nouns (the thing being offered) or
qualified nouns (e.g. `wildcard-double` distinguishing `**` from
`*`); not verbs.

### 2.2 Presets

Preset names follow `preset-<target>-<level>` strict kebab-case.
Target is the deploy shape (`mcu`, `ap`, `zenoh-cpp` for the
upstream-parity bundle). Level is the maturity tier
(`minimal`, `extended`, `client`, `router`, `full`).

Presets carry a separate semver string in their definition
(`preset-mcu-minimal v0.1.0`); a *contract* is the (name × semver)
pair. Adding an atomic feature to an existing preset version
without changing semver is a breaking-change anti-pattern; the
contract is what a build that names the preset relies on.

## 3. Three-test definitions

Every atomic feature must pass all three tests before landing. The tests are independent — failing any one rejects the
candidate as an atomic feature (it must be split, merged, renamed,
or accepted as a non-atomic preset-only concept).

### 3.1 Footprint

**Test.** The feature contributes a *measurable*, *bounded*, and
*isolatable* footprint when enabled — measurable in at least one
of: lines of code (LOC) added to the codegen output, binary size
delta (bytes) under `--release`, RAM delta under a representative
workload.

**Active features** (implemented in wz) get an
empirical measurement from the current code. **Reserved features**
get an estimated upper bound from the corresponding zenoh /
zenoh-pico module size; the estimate becomes empirical once the
feature lands.

A feature whose footprint cannot be bounded (e.g. a
configuration-only knob that pulls in no extra code) is not atomic
— it belongs in a preset's parameterization, not in the catalog.

### 3.2 Plausibility

**Test.** The feature is *named* and *implemented* somewhere in
the upstream surface — zenoh (Rust), zenoh-pico (C), or zenoh-cpp
(C++ public API). The citation is a file-path + symbol/section
reference, not a vague "this exists somewhere".

The plausibility test prevents the catalog from drifting into
hypothetical-future-state names. Every reserved feature carries a
citation — it lives in the store's inventory `source` field. If
upstream removes the feature, the citation is invalidated and the entry
moves to deprecated.

### 3.3 Coherence

**Test.** Turning the feature off cleanly removes its footprint
without breaking unrelated features. The dependency edge from
this feature to others is *named* (in inventory) or *empty* (no
edge needed).

Coherence is the hard test for atomicity. A feature that
silently requires another feature to be on (without naming the
edge) is *not* atomic — it's a fragment of a larger atomic unit
that must be merged or renamed. Conversely, a feature whose
turning-off breaks a sibling without a named edge violates
Coherence and rejects.

## 4. Conflict policy

**Conflicts between atomic features are silently ALLOWED.** This
respects cargo's monotone-additive feature-flag semantics:
enabling more features must never break a build that succeeds
with fewer features.

Conflict *detection* is not a build-time error. It is surfaced by
a planned `cargo wz-config inspect` tool, informationally — "you enabled feature A and feature B, which the
catalog says are mutually-exclusive in practice; pick one". The
tool emits a warning but the build proceeds; the user's choice
wins.

Rationale: cargo features are not designed for mutual exclusion.
Forcing one would make wz incompatible with build graphs
that pull in multiple wz consumers with different feature sets.

## 5. Atomic feature catalog

The catalog is the store's inventory (the commands above). Per-domain design notes are the store's
§5.x sections, for example:

```
mnemosyne-cli query "§feature-inventory--composable-framework-atomic--preset-catalog/5-atomic-feature-catalog/5-9-query"
```

## 6. Presets

The presets and the rule each membership follows are the store's inventory and its §6.x section
intents (`mnemosyne-cli query --list-inventory | grep preset-`); §2.2 above keeps the naming
contract.

## 7. Cargo feature emission mechanism

`deploy/wz-config.toml` declares every switch once, and `scripts/lib/wz_config.py` generates
from it the Kconfig a build is configured with (`deploy/Kconfig`, `Kconfig.capabilities`,
`Kconfig.policies`, `Kconfig.limits`, `Kconfig.axes`) and the cargo features each symbol selects.

## 8. SCE feature gate mechanism

The SCXML attribute `sce:requires` gates states, transitions and executable content on a feature,
and SCE emits each gated item under the matching `#[cfg(feature = ...)]`; where it is used and
what is left is step K2 of `docs/upstream-parity.md`.

## 9. Change log

The store's ChangelogEntry ledger records every catalog change.
