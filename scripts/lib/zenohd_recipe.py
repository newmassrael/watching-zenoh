#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a reference router is made of, in one table that is run and keyed.

`zenohd_recipe.json` holds every command that builds a zenohd oracle and every file it leaves; its
`about` says what each field is. `build` runs a table's steps and nothing else, and `digest` is over the
same steps, so what decides an oracle is in the key of the store (`oracle_store.py`) and what does not is
not: `build-zenohd.sh` picks the source, takes the lock and says so, and no edit of it makes an oracle
again. `findings` holds that script to it: a command of its own that builds or installs would make a
product no key names.

    python3 scripts/lib/zenohd_recipe.py --check       the table against the script; no build
    python3 scripts/lib/zenohd_recipe.py --selftest    the key, the build and the check, on made tables
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import re
import shlex
import shutil
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import oracle_pin_gate  # noqa: E402

#: The table, and the fields of a step that are in the key.
TABLE = pathlib.Path(__file__).resolve().parent / "zenohd_recipe.json"
SCHEMA = "wz-zenohd-recipe/1"
STEP_KEYED = ("run", "stdout", "files")
#: The toolchain each pinned release declares (`upstream_release_distance.py`), read before there is a
#: source to ask; the build asks its source and refuses one that differs (`--agrees`).
RELEASES = pathlib.Path(__file__).resolve().parent / "upstream_releases.json"
UPSTREAM = "eclipse-zenoh/zenoh"
SCRIPT = oracle_pin_gate.BUILD_SCRIPT
#: What each arm reads of the tree (changed_gate_selftests.py), so a landing that moves one of them
#: runs it first.
ARM_READS = {
    "--selftest": ("scripts/build-zenohd.sh", "scripts/lib/zenohd_recipe.json"),
    "--check": ("scripts/build-zenohd.sh", "scripts/lib/zenohd_recipe.json", "scripts/lib/upstream_releases.json"),
}


class Unbuilt(Exception):
    """Why an oracle was not made."""


def parse(text: str) -> dict:
    """The recipe table `text` holds. A field it does not define is refused: it would act on a build, or
    be meant to, and be in no key."""
    table = json.loads(text)
    if table.get("schema") != SCHEMA:
        raise Unbuilt(f"the recipe's schema is {table.get('schema')!r}, not {SCHEMA!r}")
    odd = set(table) - {"schema", "about", "unset", "set", "steps"}
    for step in table["steps"]:
        odd |= set(step) - {"of", "why", *STEP_KEYED}
    if odd:
        raise Unbuilt(f"the recipe has fields nothing reads: {sorted(odd)}")
    return table


def load() -> dict:
    return parse(TABLE.read_text(encoding="utf-8"))


def steps_of(table: dict, oracle: str) -> list[dict]:
    """The steps that make `oracle`, in order."""
    name = pathlib.PurePosixPath(oracle).name
    return [step for step in table["steps"] if name in step["of"]]


def installed(table: dict, oracle: str, platform: str = sys.platform) -> list[str]:
    """The files `oracle`'s steps leave. A plugin is one the Linux router loads, by its name there."""
    names = [n for step in steps_of(table, oracle)
             for n in (*step["files"], *([step["stdout"]] if "stdout" in step else []))]
    return sorted(n for n in names if platform == "linux" or not n.endswith(".so"))


def toolchain_of(version: str, releases: dict) -> str:
    """The toolchain release `version` declares, as the record of the pinned releases has it. A release it
    does not have is named by its version alone, which the store's path holds."""
    return releases["body"]["toolchains"].get(f"{UPSTREAM}@{version}") or "the release's"


def recorded_toolchain(version: str) -> str:
    return toolchain_of(version, json.loads(RELEASES.read_text(encoding="utf-8")))


def digest(table: dict, oracle: str, toolchain: str) -> str:
    """The digest of what makes `oracle` besides its version and its name."""
    keyed = {
        "unset": table["unset"],
        "set": table["set"],
        "toolchain": toolchain,
        "steps": [{k: step[k] for k in STEP_KEYED if k in step} for step in steps_of(table, oracle)],
    }
    return hashlib.sha256(json.dumps(keyed, sort_keys=True).encode("utf-8")).hexdigest()[:16]


def build(table: dict, oracle: str, places: dict[str, str], staging: pathlib.Path, environ: dict[str, str],
          log, run, platform: str = sys.platform) -> None:
    """Make `oracle` in `staging` by its steps, each command and each file as the recipe has it with
    `places` (`toolchain`, `source`, `build`) filled in. `run` is `subprocess.run`. A step that fails,
    or leaves no file it is there to leave, is `Unbuilt`."""
    env = {k: v for k, v in environ.items() if k not in table["unset"]}
    env.update({k: v.format_map(places) for k, v in table["set"].items()})
    for step in steps_of(table, oracle):
        argv = [word.format_map(places) for word in step["run"]]
        log(f"build-zenohd: {shlex.join(argv)}")
        if "stdout" in step:
            with open(staging / step["stdout"], "wb") as out:
                status = run(argv, env=env, stdout=out).returncode
        else:
            status = run(argv, env=env).returncode
        if status != 0:
            raise Unbuilt(f"{shlex.join(argv)} ended with {status}")
        for name, place in step["files"].items():
            made = pathlib.Path(place.format_map(places))
            if name not in installed(table, oracle, platform):
                log(f"build-zenohd: {name} is not made on this host")
            elif not made.is_file():
                raise Unbuilt(f"{shlex.join(argv)} left no {made}")
            else:
                shutil.copy(made, staging / name)


def findings(table: dict, script: str) -> list[str]:
    """What is wrong between `table` and the text of the script that asks for its oracles."""
    found = []
    made = sorted({name for step in table["steps"] for name in step["of"]})
    asked = sorted(pathlib.PurePosixPath(d).name for d in oracle_pin_gate.population(script))
    if made != asked:
        found.append(f"the recipe makes {made} and {SCRIPT.name} asks for {asked}")
    code = [line for line in script.splitlines() if not line.lstrip().startswith("#")]
    for line in code:
        if re.search(r'(?:^|[\s;&|(])(?:cargo|rustc|install)\s+[-"+\w]', line):
            found.append(f"{SCRIPT.name} runs what no key names: {line.strip()}")
    if not any('"$ORACLE_STORE" build ' in line for line in code):
        found.append(f"{SCRIPT.name} does not build by the recipe")
    return found


class Ended:
    """What a command a selftest runs in the place of a program ended with."""

    def __init__(self, returncode: int) -> None:
        self.returncode = returncode


def cases(expect, base: pathlib.Path) -> None:
    """What is in the key, and that a build runs nothing else."""
    table = load()
    names = sorted({n for step in table["steps"] for n in step["of"]})
    keys = {n: digest(table, n, "1.2.3") for n in names}
    expect(findings(table, SCRIPT.read_text(encoding="utf-8")) == [], "the tree's recipe has findings")

    # Red when the script may build by itself what no key names, or the two may name other oracles.
    told = 'INSTALL_DIR="$WZ_ARTIFACTS/target/a"\npython3 "$ORACLE_STORE" build a\n'
    one = {"steps": [{"of": ["a"]}]}
    expect(findings(one, told) == [], f"a script that only asks was refused: {findings(one, told)}")
    for own in ('CARGO_TARGET_DIR=x cargo "+$T" build -p zenohd', "    cargo install zenohd", "rustc main.rs",
                'install -m 0755 "$BIN" "$DEST/zenohd"', 'x=$(cargo metadata)'):
        expect(len(findings(one, told + own + "\n")) == 1, f"a command of the script's own passed: {own}")
    expect(findings(one, told + "# cargo install zenohd\n: \"${CARGO_HOME:-$HOME/.cargo}/bin\"\n") == [],
           "a comment or a path was read as a command")
    expect(len(findings(one, told.replace("target/a", "target/b"))) == 1, "a script of another oracle passed")
    expect(len(findings(one, told.replace(" build a", " stage a"))) == 1, "a script that never builds passed")

    # Red when a build runs a word, sets a variable or installs a file the recipe does not have: every
    # command is the recipe's own, whole and in its order.
    places = {"toolchain": "1.2.3", "source": str(base / "zenoh"), "build": str(base / "cargo")}
    (base / "zenoh").mkdir()
    (base / "zenoh" / "DEFAULT_CONFIG.json5").write_text("{}")
    caller = {"PATH": "/bin", "RUSTFLAGS": "-Zsanitizer=thread", "CARGO_BUILD_TARGET": "none"}
    for oracle in names:
        ran: list[list[str]] = []
        seen: list[dict[str, str]] = []

        def run(argv: list[str], env: dict[str, str], stdout=None):
            step = steps_of(table, oracle)[len(ran)]
            ran.append(argv)
            seen.append(env)
            if stdout is not None:
                stdout.write(b"{}")
            for place in step["files"].values():
                made = pathlib.Path(place.format_map(places))
                made.parent.mkdir(parents=True, exist_ok=True)
                made.write_text("made")
            return Ended(0)

        staging = pathlib.Path(tempfile.mkdtemp(dir=base))
        build(table, oracle, places, staging, caller, lambda line: None, run, "linux")
        expect(ran == [[w.format_map(places) for w in step["run"]] for step in steps_of(table, oracle)],
               f"{oracle}: a build ran what the recipe does not have: {ran}")
        expect(all(env == {"PATH": "/bin", "CARGO_TARGET_DIR": places["build"]} for env in seen),
               f"{oracle}: a step saw a variable of the caller's that decides what it makes: {seen}")
        expect(sorted(p.name for p in staging.iterdir()) == installed(table, oracle, "linux"),
               f"{oracle}: a build left another set of files")

    def failing(status: int):
        return lambda argv, env, stdout=None: Ended(status)

    # A step that fails, and one that leaves less than it is there for, make no oracle.
    shutil.rmtree(base / "cargo")
    for status, why in ((1, "ended with 1"), (0, "left no")):
        try:
            build(table, "zenohd", places, pathlib.Path(tempfile.mkdtemp(dir=base)), caller,
                  lambda line: None, failing(status), "linux")
            expect(False, f"a step that {why} it was there to make passed")
        except Unbuilt as refused:
            expect(why in str(refused), f"a step was refused for another reason: {refused}")

    # The key moves with what makes the oracle, for the oracles it makes and no other, and not with a word
    # nobody runs.
    def edited(change) -> dict[str, str]:
        copy = json.loads(json.dumps(table))
        change(copy)
        return {n: digest(copy, n, "1.2.3") for n in names}

    def moved(change) -> list[str]:
        after = edited(change)
        return [n for n in names if after[n] != keys[n]]

    for number, step in enumerate(table["steps"]):
        def word(t: dict, number: int = number) -> None:
            t["steps"][number]["run"].append("--features=x")

        def file(t: dict, number: int = number) -> None:
            t["steps"][number]["files"]["extra"] = "{build}/extra"

        expect(sorted(moved(word)) == sorted(step["of"]) == sorted(moved(file)),
               f"an edit of step {number} moved the keys of {moved(word)} and {moved(file)}")
    expect(moved(lambda t: t["unset"].pop()) == names and moved(lambda t: t["set"].update(A="b")) == names,
           "the variables a build sees are in no key")
    expect(moved(lambda t: (t.update(about=[]), [s.update(why=[]) for s in t["steps"]])) == [],
           "a word for the reader moved a key")
    expect(all(digest(table, n, "1.2.4") != keys[n] for n in names), "the toolchain is not in the key")
    releases = {"body": {"toolchains": {f"{UPSTREAM}@1.0.0": "1.90.0"}}}
    expect((toolchain_of("1.0.0", releases), toolchain_of("2.0.0", releases)) == ("1.90.0", "the release's"),
           "a release's toolchain is not the record's")
    for odd in ('{"schema": "x", "steps": []}',
                json.dumps({**table, "env": {}}),
                json.dumps({**table, "steps": [{**table["steps"][0], "cwd": "/"}]})):
        try:
            parse(odd)
            expect(False, f"a recipe nothing reads whole was taken: {odd[:60]}")
        except Unbuilt:
            pass


def selftest() -> int:
    failures: list[str] = []
    checks = 0

    def expect(ok: bool, what: str) -> None:
        nonlocal checks
        checks += 1
        if not ok:
            failures.append(what)

    with tempfile.TemporaryDirectory() as scratch:
        cases(expect, pathlib.Path(scratch))
    for failure in failures:
        print(f"zenohd-recipe: selftest FAIL: {failure}")
    if failures:
        return 1
    print(f"zenohd-recipe: selftest OK ({checks} properties driven)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(prog="zenohd_recipe.py", description=(__doc__ or "").splitlines()[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="hold the build script to the table")
    mode.add_argument("--selftest", action="store_true", help="the key, the build and the check, on made tables")
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    table = load()
    found = findings(table, SCRIPT.read_text(encoding="utf-8"))
    for line in found:
        print(f"zenohd-recipe: FAIL -- {line}")
    if found:
        return 1
    version = oracle_pin_gate.pin(SCRIPT.read_text(encoding="utf-8"))
    toolchain = recorded_toolchain(version)
    for name in sorted({name for step in table["steps"] for name in step["of"]}):
        print(f"  zenohd-recipe: {name:<16} {version} by {toolchain}: {digest(table, name, toolchain)}")
    print("zenohd-recipe: OK -- the script builds what the table has and nothing else")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
