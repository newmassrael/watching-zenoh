#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4811 (debt-land-merge-drops-store-entries) -- the atomic store merged key by key.

The landing queue puts an item on main with a merge commit (`strategy = "merge"` in bx.toml), and
the main file of the store, `docs/.atomic/workspace.atomic.json`, is where two items that each
mutate the store meet. Resolving that file by taking one side whole dropped the other side's
entries: item 368 landed without the four inventory entries it added, and nothing refused it,
because the smaller store is still a consistent one. bx runs this program as the merge driver of
that path (`[land.merge.atomic-store]`), the way git runs any merge driver:

    atomic_store_merge.py O A B [P]   O the ancestor's copy, A the base's (the target the item
                                      is put on), B the item's, P the path; the merge is written
                                      into A and the exit is 0, or each key both sides changed is
                                      printed on stderr, A is left as it was and the exit is 1
    atomic_store_merge.py --selftest  every rule below on stores made here, and the store of this
                                      tree read and written back byte for byte

## The rules, by the store's top-level field (mnemosyne `AtomicStore`)

- Every map of the store (`sections`, `changelog_entries`, `inventory_entries`,
  `confirmation_events` and the registries and side-tables after them): one three-way merge per
  key. A key one side changed (added, edited or deleted) against the ancestor takes that side;
  a key both sides changed alike takes it; a key both sides changed differently is refused by
  name, and so is a key one side deleted and the other edited. The whole entry is the unit: two
  edits of different fields of one section are one key changed differently, because the fields
  of an entry hold invariants together that no field-wise merge can judge.
- `mutation_reasons` is a sequence ordered by the acts it records, not a map. Where both sides
  only appended to the ancestor's rows, the merge is the ancestor's rows, the base's new rows,
  then the item's: the item's acts are put on the base, so they come after it. A row the
  ancestor holds that either side changed or removed, with both sides changed, is refused.
- `ledger_layout` says which entries are sealed into `ledger/segment-NNNN.json`, each segment
  pinned by the sha256 of its bytes. `segment_entries` is a scalar under the key rule; the
  segment rows merge by their `file`, so a segment sealed or rewritten on one side is taken
  from it, as git takes that side's segment file, and the main file pins the bytes that land.
  A segment both sides wrote differently is refused: its entries cannot be merged here, since
  the sha256 the main file records would then name bytes neither side wrote. An entry one side
  sealed leaves that side's main file, which reads here as a deletion the other side did not
  touch, so it stays sealed; one the other side edited is refused as deletion against edit.
- `schema_version` is refused when the base and the item differ. Taking the larger is not right:
  the side at the older generation wrote its entries in the older shape, and mnemosyne migrates
  a whole file by its one version. Where both sides moved off the ancestor's generation together,
  the merge proceeds; an entry the migration rewrote then reads as changed on both sides and is
  refused rather than merged wrongly.
- A field this program does not know is merged as one value under the key rule.

The output is the store's own serialization, serde_json's pretty form with one closing newline
and every map in key order, so a merge in which nothing changed writes the base's bytes again.
A base or item copy that this serialization does not reproduce byte for byte is refused rather
than rewritten into another form.

What this does not see: a changelog entry id one side sealed and the other side added afresh
lands twice (in a segment and in the main file); mnemosyne's load refuses that store by name,
which is the store validation the merged tree passes before it lands.
"""

from __future__ import annotations

import json
import pathlib
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import atomic_ledger  # noqa: E402

# The store's maps, in the order `AtomicStore` declares them; each is a `BTreeMap` written in key
# order, which for a string key is the order of its UTF-8 bytes, and so of its code points.
MAPS = (
    "sections",
    "changelog_entries",
    "inventory_entries",
    "confirmation_events",
    "frames",
    "branches",
    "entities",
    "entity_kinds",
    "units",
    "predicates",
    "narrative_facts",
    "disclosure_plans",
    "edge_costs",
    "edge_guards",
    "parameters",
    "parameter_deltas",
    "parameter_gates",
    "fact_counts",
)
SEQUENCE = "mutation_reasons"
LAYOUT = "ledger_layout"
SCHEMA = "schema_version"


class _Missing:
    def __repr__(self) -> str:
        return "<missing>"


MISSING = _Missing()


def encode(value) -> str:
    """The bytes mnemosyne writes for `value`, as text: serde_json's pretty form."""
    return json.dumps(value, indent=2, ensure_ascii=False)


def same(x, y) -> bool:
    """Equal as written, so `1`, `1.0` and `true` are three values and key order counts."""
    if x is MISSING or y is MISSING:
        return x is y
    return x is y or encode(x) == encode(y)


def why(o, a, b) -> str:
    if o is MISSING:
        return "the base and the item both added it, with different values"
    if a is MISSING:
        return "the base deleted it and the item changed it"
    if b is MISSING:
        return "the item deleted it and the base changed it"
    return "the base and the item changed it differently"


def pick(o, a, b, what: str, refused: list[str]):
    """One value merged three ways; a refusal is recorded and the base's value kept."""
    if same(a, b):
        return a
    if same(a, o):
        return b
    if same(b, o):
        return a
    refused.append(f"{what}: {why(o, a, b)}")
    return a


def merge_map(name: str, o, a, b, refused: list[str]):
    if not all(x is MISSING or isinstance(x, dict) for x in (o, a, b)):
        return pick(o, a, b, name, refused)
    o, a, b = (x if isinstance(x, dict) else {} for x in (o, a, b))
    out = {}
    for key in sorted(set(o) | set(a) | set(b)):
        got = pick(o.get(key, MISSING), a.get(key, MISSING), b.get(key, MISSING), f"{name} `{key}`", refused)
        if got is not MISSING:
            out[key] = got
    return out


def merge_sequence(name: str, o, a, b, refused: list[str]):
    if same(a, b) or same(a, o) or same(b, o) or not all(isinstance(x, list) for x in (o, a, b)):
        return pick(o, a, b, name, refused)
    n = len(o)
    if same(a[:n], o) and same(b[:n], o):
        return o + a[n:] + b[n:]
    refused.append(f"{name}: a row the ancestor holds was changed or removed, and both sides changed the sequence")
    return a


def merge_layout(o, a, b, refused: list[str]):
    if same(a, b) or same(a, o) or same(b, o) or not all(isinstance(x, dict) for x in (o, a, b)):
        return pick(o, a, b, LAYOUT, refused)
    out = {}
    for field in _ordered_union([a, b]):
        if field == "segments":
            continue
        got = pick(o.get(field, MISSING), a.get(field, MISSING), b.get(field, MISSING), f"{LAYOUT} `{field}`", refused)
        if got is not MISSING:
            out[field] = got
    rows = [_segment_rows(x.get("segments", []), refused) for x in (o, a, b)]
    if any(r is None for r in rows):
        return a
    ro, ra, rb = rows
    segments = []
    for file in _ordered_union([ra, rb]):
        got = pick(ro.get(file, MISSING), ra.get(file, MISSING), rb.get(file, MISSING), f"{LAYOUT} segment `{file}`", refused)
        if got is not MISSING:
            segments.append(got)
    if segments:
        out["segments"] = segments
    return out


def _segment_rows(segments, refused: list[str]):
    rows = {}
    for row in segments if isinstance(segments, list) else [None]:
        file = row.get("file") if isinstance(row, dict) else None
        if not isinstance(file, str) or file in rows:
            refused.append(f"{LAYOUT}: a segment row that names no file, or a file twice")
            return None
        rows[file] = row
    return rows


def _ordered_union(sides) -> list:
    """The keys of every side: the first side's in its order, each later key after the key it
    follows on its own side."""
    order = list(sides[0])
    for side in sides[1:]:
        before = None
        for key in side:
            if key not in order:
                order.insert(order.index(before) + 1 if before is not None else 0, key)
            before = key
    return order


def canonical(store: dict) -> dict:
    """`store` as mnemosyne writes it: every map in key order, the rest as it stands."""
    return {
        field: dict(sorted(value.items())) if field in MAPS and isinstance(value, dict) else value
        for field, value in store.items()
    }


def serialize(store: dict) -> bytes:
    return (encode(store) + "\n").encode("utf-8")


def merge(o: dict, a: dict, b: dict) -> tuple[dict, list[str]]:
    """The three copies of the main file merged, and every refusal; with any refusal the merge
    is not to be written."""
    refused: list[str] = []
    if not same(a.get(SCHEMA, MISSING), b.get(SCHEMA, MISSING)):
        refused.append(
            f"{SCHEMA}: the base is at {a.get(SCHEMA, MISSING)!r} and the item at "
            f"{b.get(SCHEMA, MISSING)!r}; entries written at two generations are not merged by "
            "key, so the item is made again on the base's generation"
        )
        return a, refused
    out = {}
    for field in _ordered_union([a, b]):
        o_, a_, b_ = (x.get(field, MISSING) for x in (o, a, b))
        if field in MAPS:
            got = merge_map(field, o_, a_, b_, refused)
        elif field == SEQUENCE:
            got = merge_sequence(field, o_, a_, b_, refused)
        elif field == LAYOUT:
            got = merge_layout(o_, a_, b_, refused)
        else:
            got = pick(o_, a_, b_, field, refused)
        if got is not MISSING:
            out[field] = got
    return out, refused


def read_store(raw: bytes, who: str) -> tuple[dict | None, str | None]:
    """A copy parsed, or why it is not a store: not JSON, or not an object."""
    try:
        store = json.loads(raw.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as err:
        return None, f"the {who}'s copy is not a JSON document: {err}"
    if not isinstance(store, dict):
        return None, f"the {who}'s copy is not a JSON object"
    return store, None


def merge_files(o_path: str, a_path: str, b_path: str, label: str) -> tuple[int, list[str]]:
    """The driver: the merge written into `a_path` (0), or the reasons it was not (1)."""
    raws = [pathlib.Path(p).read_bytes() for p in (o_path, a_path, b_path)]
    stores = []
    reasons = []
    for raw, who in zip(raws, ("ancestor", "base", "item")):
        # git hands an empty ancestor when the path was added on both sides: nothing to compare.
        store, err = ({}, None) if who == "ancestor" and not raw else read_store(raw, who)
        if err:
            reasons.append(err)
        stores.append(store)
    for raw, store, who in zip(raws[1:], stores[1:], ("base", "item")):
        if store is not None and serialize(canonical(store)) != raw:
            reasons.append(
                f"the {who}'s copy is not in the store's serialization (serde_json's pretty form, "
                "each map in key order, one closing newline), so a merge would rewrite it into "
                "another form"
            )
    if reasons:
        return 1, [f"{label}: {r}" for r in reasons]
    merged, refused = merge(*stores)
    if refused:
        return 1, [f"{label}: {r}" for r in refused]
    pathlib.Path(a_path).write_bytes(serialize(merged))
    return 0, []


def selftest() -> int:
    failed = 0

    def expect(name: str, ok: bool) -> None:
        nonlocal failed
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
        failed += 0 if ok else 1

    def store(inventory=None, changelog=None, reasons=None, layout=None, schema=49) -> dict:
        doc = {
            "sections": {"1": {"intent": "one"}},
            "changelog_entries": dict(changelog or {}),
            "inventory_entries": dict(inventory or {}),
            "confirmation_events": {},
            "mutation_reasons": list(reasons or []),
            "frames": {},
        }
        if layout is not None:
            doc["ledger_layout"] = layout
        doc["schema_version"] = schema
        return canonical(doc)

    def entry(text: str) -> dict:
        return {"status": "active", "source": "selftest", "reason": text}

    base_inv = {"atom-a": entry("a"), "atom-b": entry("b")}
    o = store(base_inv)

    # Item 368: the tip gained entries of its own, the item four others; both sides' are kept.
    a = store({**base_inv, "debt-tip-1": entry("t1"), "debt-tip-2": entry("t2")},
              {"Round 2": {"decision_summary": "the tip's round"}})
    b = store({**base_inv, **{f"debt-item-{n}": entry(f"i{n}") for n in range(4)}})
    got, refused = merge(o, a, b)
    expect("disjoint additions on both sides are all kept",
           not refused and sorted(got["inventory_entries"]) == sorted(
               ["atom-a", "atom-b", "debt-tip-1", "debt-tip-2"] + [f"debt-item-{n}" for n in range(4)]))
    expect("a field only the base changed is the base's", list(got["changelog_entries"]) == ["Round 2"])
    expect("the merged map is written in key order",
           list(got["inventory_entries"]) == sorted(got["inventory_entries"]))

    same_edit = {**base_inv, "atom-a": entry("a, closed")}
    got, refused = merge(o, store(same_edit), store(same_edit))
    expect("one key changed alike on both sides is taken", not refused and got["inventory_entries"]["atom-a"]["reason"] == "a, closed")

    got, refused = merge(o, store({**base_inv, "atom-a": entry("a1")}), store({**base_inv, "atom-a": entry("a2")}))
    expect("one key changed differently on both sides is refused by name",
           refused == ["inventory_entries `atom-a`: the base and the item changed it differently"])

    got, refused = merge(o, store({**base_inv, "new": entry("x")}), store({**base_inv, "new": entry("y")}))
    expect("one key added differently on both sides is refused",
           refused == ["inventory_entries `new`: the base and the item both added it, with different values"])

    gone = {"atom-b": base_inv["atom-b"]}
    got, refused = merge(o, store(gone), store({**base_inv, "atom-a": entry("a edited")}))
    expect("a deletion against an edit is refused",
           refused == ["inventory_entries `atom-a`: the base deleted it and the item changed it"])
    got, refused = merge(o, store({**base_inv, "atom-a": entry("a edited")}), store(gone))
    expect("an edit against a deletion is refused",
           refused == ["inventory_entries `atom-a`: the item deleted it and the base changed it"])
    got, refused = merge(o, store(gone), store(gone))
    expect("a key both sides deleted is gone", not refused and list(got["inventory_entries"]) == ["atom-b"])
    got, refused = merge(o, store(gone), store({**base_inv, "debt-new": entry("n")}))
    expect("a deletion on one side and an addition on the other are both kept",
           not refused and list(got["inventory_entries"]) == ["atom-b", "debt-new"])

    got, refused = merge(o, store(base_inv, schema=50), store(base_inv, schema=49))
    expect("a schema generation the two sides differ on is refused",
           len(refused) == 1 and refused[0].startswith("schema_version: the base is at 50 and the item at 49"))
    got, refused = merge(store(base_inv, schema=48), store(base_inv, schema=49), store({**base_inv, "x": entry("x")}, schema=49))
    expect("both sides on one newer generation merge", not refused and got["schema_version"] == 49 and "x" in got["inventory_entries"])

    o_sc, a_sc, b_sc = ({**o, "future_counter": n} for n in (1, 2, 3))
    got, refused = merge(o_sc, a_sc, b_sc)
    expect("a scalar both sides changed differently is refused",
           refused == ["future_counter: the base and the item changed it differently"])
    got, refused = merge(o_sc, a_sc, {**o, "future_counter": 1})
    expect("a scalar one side changed is that side's", not refused and got["future_counter"] == 2)

    r0 = [{"primitive": "p", "reason": "r0"}]
    ra, rb = r0 + [{"primitive": "p", "reason": "base"}], r0 + [{"primitive": "p", "reason": "item"}]
    got, refused = merge(store(reasons=r0), store(reasons=ra), store(reasons=rb))
    expect("rows both sides appended follow the ancestor's, the base's first",
           not refused and [r["reason"] for r in got["mutation_reasons"]] == ["r0", "base", "item"])
    got, refused = merge(store(reasons=r0), store(reasons=[{"primitive": "p", "reason": "rewritten"}]), store(reasons=rb))
    expect("a sequence whose ancestor row one side rewrote is refused when both changed it",
           len(refused) == 1 and refused[0].startswith("mutation_reasons:"))

    def seg(n: int, sha: str) -> dict:
        return {"file": f"ledger/segment-{n:04}.json", "entries": 2, "sha256": sha}

    lay_o = {"segment_entries": 2, "segments": [seg(1, "aa")]}
    lay_sealed = {"segment_entries": 2, "segments": [seg(1, "aa"), seg(2, "bb")]}
    open_o = {"Round 3": {"decision_summary": "3"}, "Round 4": {"decision_summary": "4"}}
    got, refused = merge(
        store(base_inv, open_o, layout=lay_o),
        store(base_inv, {"Round 5": {"decision_summary": "5"}}, layout=lay_sealed),
        store({**base_inv, "debt-item": entry("i")}, open_o, layout=lay_o),
    )
    expect("a seal on one side stays sealed and the other side's entry is kept",
           not refused and got[LAYOUT] == lay_sealed and list(got["changelog_entries"]) == ["Round 5"]
           and "debt-item" in got["inventory_entries"])
    got, refused = merge(
        store(base_inv, open_o, layout=lay_o),
        store(base_inv, {}, layout=lay_sealed),
        store(base_inv, {**open_o, "Round 3": {"decision_summary": "3, redacted"}}, layout=lay_o),
    )
    expect("an entry one side sealed and the other edited is refused",
           refused == ["changelog_entries `Round 3`: the base deleted it and the item changed it"])
    got, refused = merge(
        store(layout=lay_o),
        store(layout={"segment_entries": 2, "segments": [seg(1, "aa"), seg(2, "bb")]}),
        store(layout={"segment_entries": 2, "segments": [seg(1, "aa"), seg(2, "cc")]}),
    )
    expect("a segment both sides sealed differently is refused",
           refused == ["ledger_layout segment `ledger/segment-0002.json`: the base and the item both added it, with different values"])
    got, refused = merge(
        store(layout=lay_o),
        store(layout={"segment_entries": 2, "segments": [seg(1, "a2")]}),
        store(layout=lay_sealed),
    )
    expect("a segment rewritten on one side and one sealed on the other are both kept",
           not refused and got[LAYOUT]["segments"] == [seg(1, "a2"), seg(2, "bb")])

    with tempfile.TemporaryDirectory() as tmp:
        d = pathlib.Path(tmp)
        paths = [d / n for n in ("O", "A", "B")]
        for p, s in zip(paths, (o, a, b)):
            p.write_bytes(serialize(s))
        status, said = merge_files(*map(str, paths), "store")
        merged = json.loads(paths[1].read_text(encoding="utf-8"))
        expect("the driver writes the merge into A and exits 0",
               status == 0 and not said and "debt-item-3" in merged["inventory_entries"]
               and "debt-tip-1" in merged["inventory_entries"])
        paths[1].write_bytes(serialize(store({**base_inv, "atom-a": entry("a1")})))
        paths[2].write_bytes(serialize(store({**base_inv, "atom-a": entry("a2")})))
        before = paths[1].read_bytes()
        status, said = merge_files(*map(str, paths), "store")
        expect("a refusal exits 1, names the key and leaves A as it was",
               status == 1 and said == ["store: inventory_entries `atom-a`: the base and the item changed it differently"]
               and paths[1].read_bytes() == before)
        paths[2].write_bytes(json.dumps(store(base_inv)).encode())
        status, said = merge_files(*map(str, paths), "store")
        expect("a copy not in the store's serialization is refused, not rewritten",
               status == 1 and len(said) == 1 and "item's copy is not in the store's serialization" in said[0])
        paths[0].write_bytes(b"")
        paths[1].write_bytes(serialize(store({"x": entry("x")})))
        paths[2].write_bytes(serialize(store({"y": entry("y")})))
        status, said = merge_files(*map(str, paths), "store")
        expect("an empty ancestor (added on both sides) merges as an empty store",
               status == 0 and list(json.loads(paths[1].read_text(encoding="utf-8"))["inventory_entries"]) == ["x", "y"])

    # The store of this tree: each file read and written back is the same bytes, and a merge of
    # the main file with itself writes it again unchanged.
    files = atomic_ledger.store_files()
    main_raw = files[0].read_bytes()
    real = json.loads(main_raw)
    expect("the main file of this tree is written back byte for byte", serialize(canonical(real)) == main_raw)
    got, refused = merge(real, real, real)
    expect("a merge of this tree's main file with itself is its own bytes", not refused and serialize(got) == main_raw)
    segments_same = all(
        serialize(canonical(json.loads(raw))) == raw for raw in (p.read_bytes() for p in files[1:])
    )
    expect(f"each of the {len(files) - 1} ledger segment(s) is written back byte for byte", segments_same)

    print(f"atomic_store_merge selftest: {'FAILED' if failed else 'ok'}")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) in (3, 4) and not any(a.startswith("--") for a in argv):
        label = argv[3] if len(argv) == 4 else argv[1]
        status, said = merge_files(argv[0], argv[1], argv[2], label)
        for line in said:
            print(line, file=sys.stderr)
        return status
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
