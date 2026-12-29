#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the repository's merge drivers, declared once and held in
every clone that merges.

## The defect

A merge driver is two things git keeps apart: `.gitattributes` names it for a path, and a
clone's git config holds the command under that name. A name the clone does not register is not
an error to git: it merges the path as text, silently. The repository's drivers (the row tables,
the tokio exit ratchet, the red lanes, the size ledger, the derived files, the notes' row tables,
the build profiles) were registered in each clone by hand, from a command copied out of each
driver's docstring, and nothing said when a clone lacked one or kept an old command; the landing
queue's integrator installs its own from bx.toml, and nothing read whether it had.

## The declaration

`[land.merge.<name>]` of bx.toml is the one declaration of a merge: its paths and its command.
bx's integrator installs it in its clone as `merge.bx-land-<name>` with a line of the clone's
`info/attributes` for each path, which outranks `.gitattributes`. A session's clone merges by
`.gitattributes`, which names the same merge `wz-<name>`, registered under that name with the
declared command and a second half,

    <command> || { [ $? -eq 2 ] && { git merge-file --marker-size=%L %A %O %B; <a word on stderr>; }; false; }

because git runs the program of our side's tree, and one from before the program took these
arguments refuses them with status 2 and writes nothing: the second half writes git's text merge
there for a person to read, and ends 1 whether it had conflicts or not. A text merge can be clean
and still wrong for a file that has a driver, so a merge whose driver did not run stops with the
path unmerged. %L keeps the conflicts of git's inner merge of two merge bases inside the outer one.
Each driver's --merge itself ends 0 or 1. A merge `.gitattributes` names nowhere
(the atomic store's) is the integrator's alone: a session's clone merges that path as text.

## Modes

    --install            registers each merge the checkout's bx.toml declares in this clone, as
                         `merge.wz-<name>`; a registration no declaration names is left, since
                         another worktree of the clone may stand on a tree that declares it
    --check              the tree's declarations agree: every `merge=` name of its
                         `.gitattributes` is `wz-<name>` of a declared merge or git's own, and
                         every path `.gitattributes` gives a merge is one bx.toml gives the same
                         merge, so the integrator merges no path as text that a session's clone
                         merges by its driver
      --tree REV         the tree read, HEAD by default
      --clone            and this clone merges each declared path by the declared command: in a
                         session's clone, by `wz-<name>` registered as above; in the integrator's
                         (`git config wz.land-integrator true`), by bx's `bx-land-<name>`,
                         whose command holds the declared one
      --registered-for REV
                         the tree whose declarations the clone is held to, --tree by default.
                         The integrator installs the target's declarations before it puts an
                         item on it, so its push to main is held to main's tip on origin, not to
                         the candidate, which may declare a merge no landing installed yet
    --selftest           the rules above on repositories made here

The exit is 0 where nothing is found, 1 with each finding on a line, and 2 where git could not be
read, which judges nothing. Land preflight and pre-push gate 0d run `--check --clone`.
"""

from __future__ import annotations

import argparse
import contextlib
import subprocess
import sys
import tempfile
from collections.abc import Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from git_tree import Fixture, GitError, clean_env  # noqa: E402
from merge_keeps_parents_gate import BUILTIN_MERGES, LandMerges, land_merges  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
BX_TOML = "bx.toml"
#: A session's clone names the merge `[land.merge.<name>]` as `<SESSION_PREFIX><name>`.
SESSION_PREFIX = "wz-"
#: The integrator's name for it (bx: `land::early::merge_driver_name`).
INTEGRATOR_PREFIX = "bx-land-"
#: The second half of a session's registration (module docstring, "The declaration").
FALLBACK = (" || { [ $? -eq 2 ] && { git merge-file --marker-size=%L %A %O %B; "
            'echo "merge_drivers: the driver of "%P" refused its arguments; the text merge is left to read" >&2; }; '
            "false; }")
#: The second half before that one, which made a clean text merge pass. A clone that holds it is let by, since
#: the clone is registered from a tree on main and a landing is judged before its tree is there; it goes, with
#: the case of the selftest that names it, once the clones that land are registered again.
FALLBACK_BEFORE = " || { [ $? -eq 2 ] && git merge-file --marker-size=%L %A %O %B; }"
#: The git config key that marks the landing queue integrator's clone (pre-push gate 0p).
INTEGRATOR_MARK = "wz.land-integrator"
INSTALL = "python3 scripts/lib/merge_drivers.py --install"
#: How many paths a finding names before it counts the rest.
SHOWN = 3


class Unjudged(RuntimeError):
    """git could not be read: nothing is judged."""


def session_name(merge: str) -> str:
    return f"{SESSION_PREFIX}{merge}"


def integrator_name(merge: str) -> str:
    return f"{INTEGRATOR_PREFIX}{merge}"


def session_driver(command: str) -> str:
    """What a session's clone registers for a merge whose declared command is `command`."""
    return command + FALLBACK


def _run(root: Path, *args: str, stdin: bytes | None = None, ok: tuple[int, ...] = (0,),
         env: dict[str, str] | None = None) -> bytes:
    done = subprocess.run(["git", "-C", str(root), *args], input=stdin, capture_output=True,
                          env={**clean_env(), **(env or {})}, check=False)
    if done.returncode not in ok:
        said = done.stderr.decode("utf-8", "replace").strip()
        raise Unjudged(f"git {' '.join(args[:3])} in {root} failed (rc={done.returncode}): {said}")
    return done.stdout


def declared_at(root: Path, rev: str) -> LandMerges:
    """The merges bx.toml of `rev` declares; none where it has no bx.toml. ValueError where a
    declaration does not read."""
    text = _run(root, "show", f"{rev}:{BX_TOML}", ok=(0, 128))
    return land_merges(text.decode("utf-8")) if text else {}


def declared_here(root: Path) -> LandMerges:
    """The merges bx.toml of `root`'s checkout declares."""
    top = Path(_run(root, "rev-parse", "--show-toplevel").decode().strip())
    path = top / BX_TOML
    return land_merges(path.read_text(encoding="utf-8")) if path.is_file() else {}


def tree_of(root: Path, rev: str) -> str:
    """The tree `rev` names, by its id: a reader made here holds no ref of `root`."""
    return _run(root, "rev-parse", "--verify", "--quiet", f"{rev}^{{tree}}").decode().strip()


def tracked(root: Path, rev: str) -> list[str]:
    out = _run(root, "ls-tree", "-r", "-z", "--name-only", rev).decode("utf-8", "surrogateescape")
    return [p for p in out.split("\0") if p]


def _attrs(root: Path, paths: list[str], *source: str, alone: bool = False) -> dict[str, str]:
    """The `merge` attribute git gives each of `paths` in `root`, where it gives one; `alone`
    leaves out the machine's and the user's attributes files, which a reader made here must not read."""
    if not paths:
        return {}
    stdin = "\0".join(paths).encode("utf-8", "surrogateescape") + b"\0"
    apart = ("-c", "core.attributesFile=/dev/null") if alone else ()
    out = _run(root, *apart, "check-attr", *source, "-z", "--stdin", "merge", stdin=stdin,
               env={"GIT_ATTR_NOSYSTEM": "1"} if alone else None).decode("utf-8", "surrogateescape")
    words = out.split("\0")
    return {words[i]: words[i + 2] for i in range(0, len(words) - 2, 3)
            if words[i + 2] != "unspecified"}


@contextlib.contextmanager
def _bare_reader(root: Path, info: str) -> Iterator[Path]:
    """An empty repository whose objects are `root`'s and whose only attributes are `info`: what
    a tree's own `.gitattributes` say, or what lines of `info/attributes` alone say, read apart
    from the clone's own `info/attributes`."""
    objects = _run(root, "rev-parse", "--path-format=absolute", "--git-path", "objects").decode().strip()
    with tempfile.TemporaryDirectory(prefix="wz-merge-drivers-") as held:
        reader = Path(held)
        _run(reader, "init", "-q")
        (reader / ".git/objects/info/alternates").write_text(objects + "\n", encoding="utf-8")
        (reader / ".git/info").mkdir(exist_ok=True)
        (reader / ".git/info/attributes").write_text(info, encoding="utf-8")
        yield reader


def tree_attrs(root: Path, rev: str, paths: list[str]) -> dict[str, str]:
    """The `merge` attribute the `.gitattributes` of `rev` give each of `paths`."""
    with _bare_reader(root, "") as reader:
        return _attrs(reader, paths, f"--source={rev}", alone=True)


def declared_lines(land: LandMerges, prefix: str) -> str:
    """The lines bx writes in its clone's `info/attributes` for `land`, its merges named
    `<prefix><name>`: a path pattern covers the path it matches and every path under it."""
    return "".join(f"/{p} merge={prefix}{name}\n/{p}/** merge={prefix}{name}\n"
                   for name, (paths, _) in sorted(land.items()) for p in paths)


def declared_attrs(root: Path, land: LandMerges, paths: list[str]) -> dict[str, str]:
    """The merge `land` gives each of `paths`, by its name in bx.toml."""
    with _bare_reader(root, declared_lines(land, "")) as reader:
        return _attrs(reader, paths, alone=True)


def _some(paths: list[str]) -> str:
    shown = ", ".join(paths[:SHOWN])
    return shown + (f" and {len(paths) - SHOWN} more" if len(paths) > SHOWN else "")


def _driven(name: str | None) -> bool:
    return bool(name) and name not in BUILTIN_MERGES


def attribute_names(text: str) -> list[tuple[int, str]]:
    """Each `merge=<name>` of an attributes text, with its line number."""
    out: list[tuple[int, str]] = []
    for no, line in enumerate(text.splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("#") or line.startswith("[attr]"):
            continue
        if line.startswith('"'):
            end = line.find('"', 1)
            rest = line[end + 1:] if end > 0 else ""
        else:
            rest = line.partition(" ")[2] if " " in line else line.partition("\t")[2]
        out.extend((no, word[len("merge="):]) for word in rest.split() if word.startswith("merge="))
    return out


def tree_findings(root: Path, rev: str) -> list[str]:
    """Where the `.gitattributes` of `rev` and its bx.toml disagree (module docstring, --check)."""
    try:
        land = declared_at(root, rev)
    except ValueError as err:
        return [f"{BX_TOML}: {err}"]
    names = {session_name(name) for name in land}
    rev = tree_of(root, rev)
    paths = tracked(root, rev)
    out: list[str] = []
    for attributes in sorted(p for p in paths if p.rsplit("/", 1)[-1] == ".gitattributes"):
        text = _run(root, "show", f"{rev}:{attributes}").decode("utf-8", "replace")
        unnamed: dict[str, list[str]] = {}
        for no, name in attribute_names(text):
            if _driven(name) and name not in names:
                unnamed.setdefault(name, []).append(str(no))
        out.extend(f"{attributes} (line {_some(lines)}): merge={name} names no merge {BX_TOML} declares "
                   f"(the merge [land.merge.<name>] is named {SESSION_PREFIX}<name>)"
                   for name, lines in sorted(unnamed.items()))
    session = tree_attrs(root, rev, paths)
    queue = declared_attrs(root, land, paths)
    met: dict[tuple[str, str], list[str]] = {}
    for path in paths:
        here = session.get(path)
        if not _driven(here):
            continue
        there = queue.get(path)
        if there is None or session_name(there) != here:
            met.setdefault((here, there or ""), []).append(path)
    for (here, there), which in sorted(met.items()):
        by = (f"[land.merge.{there}] of {BX_TOML}" if there
              else f"git's text merge, since no [land.merge] of {BX_TOML} covers it")
        out.append(f"{_some(which)}: .gitattributes merges it by {here}, the landing queue by {by}")
    return out


def registered(root: Path) -> dict[str, str]:
    """Each `merge.<name>.driver` this clone's git config holds, by name."""
    out = _run(root, "config", "-z", "--get-regexp", r"^merge\..*\.driver$", ok=(0, 1)).decode("utf-8", "replace")
    pairs = (e.split("\n", 1) for e in out.split("\0") if e)
    return {key[len("merge."):-len(".driver")]: (value[0] if value else "") for key, *value in pairs}


def is_integrator(root: Path) -> bool:
    said = _run(root, "config", "--type=bool", "--get", INTEGRATOR_MARK, ok=(0, 1)).decode().strip()
    return said == "true"


def clone_findings(root: Path, rev: str, integrator: bool | None = None) -> list[str]:
    """Where this clone does not merge a path `rev` declares a merge for by the declared command."""
    try:
        land = declared_at(root, rev)
    except ValueError as err:
        return [f"{BX_TOML} of {rev}: {err}"]
    if integrator is None:
        integrator = is_integrator(root)
    tree = tree_of(root, rev)
    paths = tracked(root, tree)
    queue = declared_attrs(root, land, paths)
    session = {} if integrator else tree_attrs(root, tree, paths)
    clone = _attrs(root, sorted(queue), f"--source={tree}")
    drivers = registered(root)
    unmet: dict[tuple[str, str, str], list[str]] = {}
    for path, merge in sorted(queue.items()):
        want = integrator_name(merge) if integrator else session.get(path)
        if not _driven(want):
            continue
        unmet.setdefault((merge, want, clone.get(path, "")), []).append(path)
    out: list[str] = []
    for (merge, want, got), which in sorted(unmet.items()):
        command = land[merge][1]
        if got != want:
            if integrator:
                out.append(f"{_some(which)}: the integrator's clone merges it by {got or 'no driver'}, not "
                           f"{want}: bx has not installed [land.merge.{merge}] of {rev} in its info/attributes")
            else:
                out.append(f"{_some(which)}: this clone merges it by {got or 'no driver'}, not {want} as "
                           f".gitattributes of {rev} says: a line of the clone's info/attributes outranks it")
            continue
        value = drivers.get(want)
        if value is None:
            how = "bx installs it before it puts an item on main" if integrator else INSTALL
            out.append(f"merge.{want}.driver is not registered in this clone, so git merges "
                       f"{_some(which)} as text here ({how})")
        elif integrator and command not in value:
            out.append(f"merge.{want}.driver does not run {command!r}, the command [land.merge.{merge}] "
                       f"of {rev} declares")
        elif not integrator and value not in (session_driver(command), command + FALLBACK_BEFORE):
            out.append(f"merge.{want}.driver is {value!r}, not what [land.merge.{merge}] of {rev} "
                       f"declares, {session_driver(command)!r} ({INSTALL})")
    return out


def install(root: Path) -> list[str]:
    """Registers each merge of the checkout's bx.toml as `merge.wz-<name>`; what it changed."""
    land = declared_here(root)
    drivers = registered(root)
    changed: list[str] = []
    for merge, (_, command) in sorted(land.items()):
        name, value = session_name(merge), session_driver(command)
        if drivers.get(name) == value:
            continue
        _run(root, "config", f"merge.{name}.name",
             f"the repository's merge {merge} ([land.merge.{merge}] of {BX_TOML}, scripts/lib/merge_drivers.py)")
        _run(root, "config", f"merge.{name}.driver", value)
        changed.append(name)
    return changed


def judge(root: Path, tree: str, clone: bool, registered_for: str | None) -> tuple[int, list[str]]:
    """The exit status of --check and its findings."""
    try:
        for rev in (tree, registered_for or tree):
            tree_of(root, rev)
        found = tree_findings(root, tree)
        if clone:
            found += clone_findings(root, registered_for or tree)
    except (Unjudged, GitError) as err:
        return 2, [str(err)]
    return (1 if found else 0), found


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"merge_drivers selftest: {name} FAILED {detail}")
        cases += 1

    expect("every merge= of an attributes text is read, a quoted pattern too",
           attribute_names('# merge=wz-no\na merge=wz-a\n"b c" text merge=wz-b\n[attr]m merge=wz-m\nd -merge\n')
           == [(2, "wz-a"), (3, "wz-b")], attribute_names('a merge=wz-a\n"b c" text merge=wz-b\n'))

    bx = ('[land]\nref = "main"\n\n[land.merge.a]\npaths  = ["t/a.txt"]\ndriver = "da %O %A %B"\n\n'
          '[land.merge.b]\npaths  = ["dir"]\ndriver = "db %O %A %B %P"\n\n'
          '[land.merge.store]\npaths  = ["store.json"]\ndriver = "ds %O %A %B"\n')
    attrs = "t/a.txt merge=wz-a\ndir/** merge=wz-b\n*.bin binary\nu.txt merge=union\nv.txt -merge\n"
    files = {"bx.toml": bx, ".gitattributes": attrs, "t/a.txt": "a\n", "dir/x/y.txt": "y\n",
             "store.json": "{}\n", "other.txt": "o\n", "u.txt": "u\n", "v.txt": "v\n"}
    with Fixture() as fx:
        root = fx.root
        base = fx.commit(files)
        # CONTROL: git's own merges and a merge .gitattributes names nowhere (the store's) are none.
        expect("a tree whose attributes name the declared merges is clean", tree_findings(root, base) == [],
               tree_findings(root, base))
        found = clone_findings(root, base, integrator=False)
        # Red when a clone that registers no driver passes.
        expect("a clone that registers neither is refused, each by its name",
               len(found) == 2 and "merge.wz-a.driver is not registered" in found[0]
               and "merge.wz-b.driver is not registered" in found[1] and "dir/x/y.txt" in found[1], found)
        expect("the install registers each declared merge", install(root) == ["wz-a", "wz-b", "wz-store"])
        expect("the install registers the declared command and the second half",
               registered(root)["wz-b"] == session_driver("db %O %A %B %P"), registered(root))
        expect("an install that changes nothing writes nothing", install(root) == [])
        expect("CONTROL: an installed clone is clean", clone_findings(root, base, integrator=False) == [],
               clone_findings(root, base, integrator=False))
        expect("the check of an installed clone ends 0", judge(root, base, True, None) == (0, []))
        _run(root, "config", "merge.wz-a.driver", "da %O %A %B")
        found = clone_findings(root, base, integrator=False)
        # Red when a registration that differs from the declaration passes.
        expect("a stale registration is refused by its name, with the declared command",
               len(found) == 1 and found[0].startswith("merge.wz-a.driver is 'da %O %A %B', not")
               and INSTALL in found[0], found)
        expect("the check of a stale clone ends 1", judge(root, base, True, None)[0] == 1)
        _run(root, "config", "merge.wz-a.driver", "da %O %A %B" + FALLBACK_BEFORE)
        # Red when a landing that changes the second half is refused by the clone its tree has not reached, or
        # when an install leaves the second half before in place.
        expect("a registration with the second half before passes, and an install writes the one that stops",
               clone_findings(root, base, integrator=False) == [] and install(root) == ["wz-a"]
               and registered(root)["wz-a"] == session_driver("da %O %A %B"), registered(root))
        install(root)
        _run(root, "config", "merge.wz-gone.driver", "gone %O %A %B")
        # Red when a registration another worktree's tree may declare is refused.
        expect("a registration no declaration names is left alone", clone_findings(root, base, integrator=False) == []
               and install(root) == [] and "wz-gone" in registered(root))

        info = root / ".git/info/attributes"
        info.parent.mkdir(exist_ok=True)
        info.write_text("t/a.txt merge=text\n", encoding="utf-8")
        found = clone_findings(root, base, integrator=False)
        # Red when the clone is judged by the tree's attributes alone and not by what git reads.
        expect("a line of the clone's info/attributes that overrides a merge is refused",
               len(found) == 1 and "t/a.txt: this clone merges it by text, not wz-a" in found[0], found)
        info.write_text("", encoding="utf-8")

        undeclared = fx.commit({".gitattributes": attrs + "other.txt merge=wz-zzz\n"})
        found = tree_findings(root, undeclared)
        # Red when a name .gitattributes gives that bx.toml does not declare passes.
        expect("an undeclared merge= name is refused, with its line",
               any(f.startswith(".gitattributes (line 6): merge=wz-zzz names no merge") for f in found)
               and any(f.startswith("other.txt: .gitattributes merges it by wz-zzz, the landing queue by "
                                    "git's text merge, since no") for f in found), found)
        expect("the check of that tree ends 1", judge(root, undeclared, False, None)[0] == 1)
        uncovered = fx.commit({".gitattributes": attrs + "other.txt merge=wz-a\n"})
        found = tree_findings(root, uncovered)
        # Red when a path a session merges by a driver and the integrator merges as text passes.
        expect("a path .gitattributes drives that no declaration covers is refused",
               found == ["other.txt: .gitattributes merges it by wz-a, the landing queue by git's text merge, "
                         "since no [land.merge] of bx.toml covers it"], found)
        crossed = fx.commit({".gitattributes": attrs.replace("t/a.txt merge=wz-a", "t/a.txt merge=wz-b")})
        found = tree_findings(root, crossed)
        # Red when only the presence of a declaration is read and not which one covers the path.
        expect("a path .gitattributes gives another merge than bx.toml does is refused",
               found == ["t/a.txt: .gitattributes merges it by wz-b, the landing queue by [land.merge.a] of bx.toml"],
               found)
        broken = fx.commit({"bx.toml": bx + "\n[land.merge.c]\npaths  = [\"q\"]\n", ".gitattributes": attrs})
        found = tree_findings(root, broken)
        expect("a declaration that does not read is refused", len(found) == 1 and "[land.merge.c]" in found[0], found)

        _run(root, "checkout", "-q", base)
        grown = fx.commit({"bx.toml": bx + '\n[land.merge.d]\npaths  = ["new.txt"]\ndriver = "dd %O %A %B"\n',
                           ".gitattributes": attrs + "new.txt merge=wz-d\n", "new.txt": "n\n"})
        expect("CONTROL: the grown tree's own declaration is one this clone has not installed",
               any("merge.wz-d.driver is not registered" in f for f in clone_findings(root, grown, integrator=False)))
        # Red when --registered-for is not the tree the clone is held to.
        expect("a clone held to the base's declarations passes a candidate that declares a new merge",
               judge(root, grown, True, base) == (0, []), judge(root, grown, True, base))
        expect("a revision that is no tree judges nothing", judge(root, "no-such-rev", True, None)[0] == 2)

        _run(root, "checkout", "-q", base)
        _run(root, "config", INTEGRATOR_MARK, "true")
        expect("the integrator's clone is told by its mark", is_integrator(root))
        found = clone_findings(root, base)
        # Red when the integrator's clone is held to the session's names, or not held at all.
        expect("an integrator's clone bx has not installed the merges in is refused, each merge named",
               len(found) == 3 and all("bx has not installed [land.merge." in f for f in found)
               and "store.json" in found[2], found)
        land = declared_at(root, base)
        info.write_text("# bx land: begin\n" + declared_lines(land, INTEGRATOR_PREFIX) + "# bx land: end\n",
                        encoding="utf-8")
        for merge, (_, declared_command) in land.items():
            _run(root, "config", f"merge.{integrator_name(merge)}.driver",
                 f'echo "bx-land-merge: begin "%P >&2; ( {declared_command}\n); s=$?; exit $s')
        expect("CONTROL: an integrator's clone bx installed the merges in is clean", clone_findings(root, base) == [],
               clone_findings(root, base))
        _run(root, "config", "merge.bx-land-store.driver", "ds-old %O %A %B")
        found = clone_findings(root, base)
        # Red when the integrator's registration is read for its presence alone.
        expect("an integrator's registration that runs another command is refused",
               found == ["merge.bx-land-store.driver does not run 'ds %O %A %B', the command "
                         f"[land.merge.store] of {base} declares"], found)
        _run(root, "config", "--unset", "merge.bx-land-store.driver")
        found = clone_findings(root, base)
        expect("an integrator's clone with no registration of a merge is refused, the merge named",
               len(found) == 1 and found[0].startswith("merge.bx-land-store.driver is not registered"), found)

    # A merge of two sides that change one line each, far apart: git's text merge of it is clean.
    lines = [f"{n}\n" for n in range(12)]
    ours, theirs = ["ours\n", *lines[1:]], [*lines[:-1], "theirs\n"]
    text = "".join(["ours\n", *lines[1:-1], "theirs\n"])

    def merged(command: str) -> tuple[int, str, str, str]:
        """The exit of a real `git merge` by the session's registration of `command`, the paths it
        leaves unmerged, the file's text after it, and what it said."""
        with Fixture() as fx:
            base = fx.commit({".gitattributes": "a.txt merge=wz-a\n",
                              "a.txt": "".join(lines)})
            other = fx.commit({"a.txt": "".join(theirs)})
            _run(fx.root, "checkout", "-q", base)
            fx.commit({"a.txt": "".join(ours)})
            _run(fx.root, "config", "merge.wz-a.driver", session_driver(command))
            done = subprocess.run(["git", "-C", str(fx.root), "-c", "user.name=t", "-c", "user.email=t@t",
                                   "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
                                   "merge", "-q", "--no-edit", other],
                                  capture_output=True, text=True, env=clean_env(), check=False)
            unmerged = _run(fx.root, "diff", "--name-only", "--diff-filter=U").decode().strip()
            return done.returncode, unmerged, (fx.root / "a.txt").read_text(encoding="utf-8"), done.stderr

    # Red when a merge whose driver did not run is made by git's text merge and passes.
    rc, unmerged, held, said = merged("(exit 2)")
    expect("a driver that refuses its arguments stops the merge, the clean text merge left to read",
           rc != 0 and unmerged == "a.txt" and held == text and "refused its arguments" in said,
           (rc, unmerged, held, said))
    # Red when a driver's own refusal is written over by the text merge, or passes.
    rc, unmerged, held, said = merged("(exit 1)")
    expect("a driver that ends 1 stops the merge with what it left",
           rc != 0 and unmerged == "a.txt" and held == "".join(ours) and "refused its arguments" not in said,
           (rc, unmerged, held, said))
    rc, unmerged, held, _ = merged("(cat %B > %A)")
    expect("CONTROL: a driver that ends 0 makes the merge", (rc, unmerged, held) == (0, "", "".join(theirs)),
           (rc, unmerged, held))

    print(f"merge_drivers: selftest PASS ({cases} cases)")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--install", action="store_true")
    mode.add_argument("--check", action="store_true")
    parser.add_argument("--tree", default="HEAD", metavar="REV")
    parser.add_argument("--clone", action="store_true")
    parser.add_argument("--registered-for", metavar="REV")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    root = Path.cwd()
    if args.install:
        try:
            changed = install(root)
        except (Unjudged, ValueError) as err:
            print(f"merge_drivers: FAIL {err}", file=sys.stderr)
            return 1
        print(f"merge_drivers: registered {', '.join(changed)}" if changed
              else "merge_drivers: every declared merge was registered already")
        return 0
    if args.registered_for and not args.clone:
        parser.error("--registered-for reads the clone: give --clone")
    status, found = judge(root, args.tree, args.clone, args.registered_for)
    if status == 2:
        print(f"merge_drivers: could not judge: {found[0]}", file=sys.stderr)
        return 2
    for line in found:
        print(f"merge_drivers: FAIL {line}")
    if found:
        return 1
    what = "the clone registers each declared merge" if args.clone else "the clone was not read"
    print(f"merge_drivers: PASS -- .gitattributes and {BX_TOML} of {args.tree} name the same merges; {what}")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
