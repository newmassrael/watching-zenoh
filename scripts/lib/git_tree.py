#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- a commit's tree, read from git's objects.

RFC 0001 (`docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md`,
section 4.2) keys a lane's verdict by the content of what the lane reads, and that content is the
commit's tree object, never a working directory: a checkout can hold an untracked file the commit
lacks or an edit it does not carry, and a key computed from it would name a tree that does not
exist. The modules of stage M1 (`lane_decl.py`, `lane_graph.py`, `lane_digest.py`,
`lanes_gate.py`, `lane_input_closure.py`) read a tree through this one.

Interface (stable; the modules above and the receipt store of stage M2 call it):

    GitTree(root, rev)         the tree of commit `rev` in the repository at `root`
      .commit, .tree           the commit id and its tree id
      .entries                 {path: Entry(mode, kind, oid)} for every blob ("blob") and every
                               submodule gitlink ("commit") of the tree, recursively
      .read(path)              the blob's bytes, or None for a path that is no blob of the tree
      .text(path)              the same decoded as UTF-8
      .glob(pattern)           the sorted paths `pattern` matches (see `glob_regex`)
      .under(directory)        the sorted paths below `directory` ("" is the root)
      .paths()                 every path, sorted
    WorkTree(root)             the same reading surface over the checkout: the index's paths, the
                               files' bytes on disk; a gate run in a checkout judges what is there
    MemoryTree(files, gitlinks)
                               the same reading surface over files held in memory, every id the one
                               git gives that content; a selftest's tree with no repository behind it
    glob_regex(pattern)        `**/` any number of whole segments, `**` anything, `*` and `?`
                               inside one segment, every other character itself
    git(root, *args, env=)     git run with the caller's repository-locating variables removed,
                               and `env` added over what is left
    repo_env(root)             the environment `git` runs a command of `root` with
    scratch_objects(root)      a scope whose git writes of `root` go to a directory of this process,
                               removed when the scope ends; git reads it before the repository's
                               own objects, so what was written is read inside the scope alone; a
                               shell's is `git_scratch.py`
    objects_beside(root, dir)  the same scope over `dir`, kept after it: objects made to be read
                               again (a projection, `derive_inputs.py`) that no ref names
    scope_env(root)            the object variables of the open scope, for a caller's own environment
    object_dirs_env(w, reads)  the variables of any such scope: git writes in `w`, reads `reads` after
    scope_check(tree)          the scope rule held over the scripts of `tree`: a write of an object no
                               ref names outside a scope is a finding (`SCOPE_ALLOWED` the reasoned)
    top_of(root), common_dir_of(root)
                               the checkout's top directory, and the git directory its clone's worktrees
                               share, each asked of git once in a process
    links_beside(top, tree)    `tree` made a work tree of links to the checkout at `top`, where a
                               git run writes what it writes where it runs (a driver's files)
    checkout_apart(root, commit, at)
                               `at` made a repository with a checkout of `commit`, whose refs and
                               objects are the clone's and whose HEAD, index and new objects are its own
    Declaration(content, presence)
                               what a reader reads of a tree: the globs of the paths whose bytes it
                               reads and of those whose presence alone it reads
    guarded(tree, declaration, record=False)
                               a scope in which every reader of the tree `tree` (a tree id) is held
                               to `declaration`: a read, glob or listing outside it raises
                               `Undeclared`, or with `record` is kept in the guard's `asked`
    Fixture()                  a throwaway repository a selftest commits trees into, every commit
                               made with FIXTURE_COMMIT_ENV
    PassingDir(prefix)         a temporary directory for what one test reads and removes, in memory
                               where the machine has it; WZ_PASSING_DIR names another place
    temporaries_passing(prefix)
                               a scope whose every temporary file, a child's too, is made in one

`git` drops GIT_DIR, GIT_WORK_TREE, GIT_INDEX_FILE and the other variables that locate a
repository before it runs anything: a hook exports them, and a selftest that commits into its own
temporary repository from inside a hook would otherwise write into the repository being pushed.

  python3 scripts/lib/git_tree.py --selftest
  python3 scripts/lib/git_tree.py --check [<rev>]   (the scope rule, of the checkout or of commit rev)
"""

from __future__ import annotations

import array
import ast
import base64
import bisect
import contextlib
import functools
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, Iterable, Iterator, NamedTuple

# The variables git reads to find a repository, an index or an object store. A hook sets several.
_LOCATING = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
    "GIT_NAMESPACE",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
)

#: The author, committer and dates of every fixture commit. A commit id hashes all four, so a fixture
#: dated by the clock names other commits in every run, and one that takes the host's identity
#: names other commits on each host and fails on a host that has none, as a CI runner has not.
FIXTURE_COMMIT_ENV = {
    "GIT_AUTHOR_NAME": "fixture",
    "GIT_AUTHOR_EMAIL": "fixture@invalid",
    "GIT_AUTHOR_DATE": "@0 +0000",
    "GIT_COMMITTER_NAME": "fixture",
    "GIT_COMMITTER_EMAIL": "fixture@invalid",
    "GIT_COMMITTER_DATE": "@0 +0000",
}


class GitError(RuntimeError):
    """A git command failed; the message carries its arguments, directory and stderr."""


class Undeclared(Exception):
    """A reader of a guarded tree asked for what its declaration does not name (`guarded`). Not a
    GitError: a reader that takes a failed git read for an absent file must not take this one so."""


def clean_env() -> dict[str, str]:
    """The process environment without the repository-locating variables."""
    return {k: v for k, v in os.environ.items() if k not in _LOCATING}


class _Scope(NamedTuple):
    """An open object scope of one repository: where git writes (`writes`), what it reads after
    that in order (`reads`), and the repository's own object directory (`home`)."""
    writes: str
    reads: tuple[str, ...]
    home: str


#: Per repository (its real path), its open object scope.
_SCRATCH: dict[str, _Scope] = {}
#: The repositories whose open scope is an `objects_beside` one, which a scratch scope nests in.
_BESIDE: set[str] = set()

#: The name git gives a quarantine directory of its own objects directory (`tmp_objdir`), which
#: `git gc` removes once it is older than `gc.pruneExpire`: a scope of a process that was killed
#: leaves nothing that lasts.
SCRATCH_PREFIX = "tmp_objdir-wz-scratch-"


def _repo_key(root: Path) -> str:
    return os.path.realpath(root)


def object_dirs_env(writes: str | Path, reads: Iterable[str | Path]) -> dict[str, str]:
    """The variables that have git write every object in `writes` and look one up there first,
    then in each of `reads` in order: git's own quarantine of objects no ref will name."""
    return {"GIT_OBJECT_DIRECTORY": str(writes),
            "GIT_ALTERNATE_OBJECT_DIRECTORIES": os.pathsep.join(str(r) for r in reads)}


def env_alternates(env: dict[str, str]) -> list[str]:
    """The object directories `env` names as alternates, in order."""
    return [d for d in env.get("GIT_ALTERNATE_OBJECT_DIRECTORIES", "").split(os.pathsep) if d]


def scope_env(root: Path) -> dict[str, str]:
    """The object variables of the open scope of `root` (`object_dirs_env`), for a caller that
    builds its own environment; none outside a scope."""
    scope = _SCRATCH.get(_repo_key(root))
    return object_dirs_env(scope.writes, scope.reads) if scope is not None else {}


def repo_env(root: Path) -> dict[str, str]:
    """`clean_env`, and in a `scratch_objects` scope of `root` the scope's object directories."""
    return {**clean_env(), **scope_env(root)}


def _drop_readers(key: str) -> None:
    """Stop the `cat-file` readers of the repository `key`: one started outside a scope does not
    read the scope's objects, and one started inside it reads a directory the scope removes."""
    for held in [k for k in _CAT_FILES if _repo_key(Path(k[0])) == key]:
        reader = _CAT_FILES.pop(held)
        if reader.proc.poll() is None:
            reader.proc.kill()
        reader.proc.wait()


def _own_objects(root: Path) -> str:
    return git(root, "rev-parse", "--path-format=absolute", "--git-path", "objects").decode().strip()


def _scratch_dir(home: str) -> str:
    """A new directory of this process for a scope's objects: in the repository's own objects
    directory under git's quarantine name, or in the system's temporary directory when that one
    cannot be written (a clone mounted read-only is still judged)."""
    try:
        return tempfile.mkdtemp(prefix=SCRATCH_PREFIX, dir=home)
    except OSError:
        return tempfile.mkdtemp(prefix="wz-scratch-objects-")


@contextlib.contextmanager
def scratch_objects(root: Path) -> Iterator[None]:
    """A scope in which every object git writes for `root` (through `git`, `GitTree`, or a command
    run with `repo_env(root)` or `scope_env(root)`) lands in a temporary directory of this process,
    read before the repository's own objects and deleted when the scope ends, an exception included:
    a commit made only to be read, which no ref names, never reaches the repository's object store,
    where it would be a loose object nothing reaches. An object id taken out of the scope names
    nothing there. A scope inside a scope of the same repository is the outer one; inside an
    `objects_beside` scope it is a scope of its own, which reads the outer one's objects, so what is
    made only to be read is not kept there."""
    key = _repo_key(root)
    outer = _SCRATCH.get(key)
    if outer is not None and key not in _BESIDE:
        yield
        return
    if outer is None:
        home = _own_objects(root)
        reads: tuple[str, ...] = (home,)
    else:
        home, reads = outer.home, (outer.writes, *outer.reads)
    tmp = _scratch_dir(home)
    try:
        _drop_readers(key)
        _SCRATCH[key] = _Scope(tmp, reads, home)
        _BESIDE.discard(key)
        try:
            yield
        finally:
            if outer is None:
                del _SCRATCH[key]
            else:
                _SCRATCH[key] = outer
                _BESIDE.add(key)
            _drop_readers(key)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


@contextlib.contextmanager
def objects_beside(root: Path, directory: Path, alternates: tuple[Path, ...] = ()) -> Iterator[None]:
    """A scope like `scratch_objects` whose objects land in `directory`, made when missing and kept
    after the scope: objects made only to be read (a projection of a commit, `derive_inputs`) that
    later scopes read again, which no ref of the repository names and its object store never holds.
    The repository's own objects are read after it, then `alternates`. A scope is not opened inside
    another of the same repository."""
    key = _repo_key(root)
    if key in _SCRATCH:
        raise ValueError(f"an object scope of {root} is open already")
    objects = _own_objects(root)
    for sub in ("info", "pack"):
        (Path(directory) / sub).mkdir(parents=True, exist_ok=True)
    _drop_readers(key)
    _SCRATCH[key] = _Scope(str(directory), (objects, *(str(a) for a in alternates)), objects)
    _BESIDE.add(key)
    try:
        yield
    finally:
        del _SCRATCH[key]
        _BESIDE.discard(key)
        _drop_readers(key)


def in_scratch(root: Path) -> bool:
    """Whether a `scratch_objects` scope of `root` is open."""
    return _repo_key(root) in _SCRATCH


#: The files at a work tree's root that git reads without following a link (git 2.32 and later).
_READ_UNLINKED = frozenset({".gitattributes", ".gitignore", ".mailmap"})


def links_beside(top: Path, tree: Path) -> None:
    """`tree` made a work tree of links to each entry of the checkout at `top` but its git
    directory: the merge drivers' programs, and whatever else of the checkout they read, are the
    checkout's, and what git writes where it runs (the three files it hands a driver) is `tree`'s.
    A file git reads at the root without following a link is copied, so the work tree's attributes
    are the checkout's."""
    tree.mkdir()
    for entry in os.scandir(top):
        if entry.name == ".git":
            continue
        if entry.name in _READ_UNLINKED and entry.is_file(follow_symlinks=False):
            shutil.copyfile(entry.path, tree / entry.name)
        else:
            (tree / entry.name).symlink_to(entry.path, target_is_directory=entry.is_dir())


@functools.lru_cache(maxsize=None)
def _placed(at: str, *asked: str) -> Path:
    """What git says of where the checkout holding `at` is, asked once: it does not move while a process reads it."""
    return Path(os.fsdecode(git(Path(at), "rev-parse", "--path-format=absolute", *asked)).strip())


def top_of(root: Path) -> Path:
    """The top directory of the checkout `root` is in."""
    return _placed(os.path.abspath(root), "--show-toplevel")


def common_dir_of(root: Path) -> Path:
    """The git directory the worktrees of `root`'s clone share."""
    return _placed(os.path.abspath(root), "--git-common-dir")


def held_submodules(root: Path, at: Path) -> list[tuple[Path, Path]]:
    """Each submodule of the checkout `at` that the checkout at `root` holds the files of, with those."""
    top = top_of(root)
    links = [line.partition("\t")[2] for line in os.fsdecode(git(at, "ls-files", "-s", "-z")).split("\0")
             if line.startswith("160000 ")]
    return [(at / path, top / path) for path in links if (top / path).is_dir() and any(os.scandir(top / path))]


def link_submodules(modules: list[tuple[Path, Path]], linked: bool) -> None:
    """Each submodule's place in a checkout made a link to its files in another, or an empty directory."""
    for place, files in modules:
        if place.is_symlink():
            place.unlink()
        elif place.is_dir():
            place.rmdir()
        if linked:
            place.parent.mkdir(parents=True, exist_ok=True)
            place.symlink_to(files, target_is_directory=True)
        else:
            place.mkdir()


def checkout_apart(root: Path, commit: str, at: Path) -> None:
    """`at` made a repository with a clean checkout of `commit`: the clone of `root`, by links, with a HEAD,
    an index and an object store of its own. What a program run there asks git of the refs, the configuration or
    what the clone keeps is the clone's; no variable of the environment says where the objects are, so none of a
    gate's own programs loses them; and what is written there goes with the directory."""
    common = common_dir_of(root)
    objects = os.fsdecode(git(root, "rev-parse", "--path-format=absolute", "--git-path", "objects")).strip()
    of = at / ".git"
    for sub in ("info", "pack"):
        (of / "objects" / sub).mkdir(parents=True)
    (of / "objects" / "info" / "alternates").write_text(f"{objects}\n", encoding="utf-8")
    for entry in os.scandir(common):
        # Those of one checkout, and what another program holds the clone by.
        if entry.name not in ("index", "objects", "logs", "worktrees", "config.worktree") \
                and not entry.name.endswith(("HEAD", ".lock", ".pid")):
            (of / entry.name).symlink_to(entry.path, target_is_directory=entry.is_dir())
    (of / "HEAD").write_text(f"{commit}\n", encoding="ascii")
    git(at, "read-tree", commit)
    git(at, "checkout-index", "--all", "--index", "--quiet")
    link_submodules(held_submodules(root, at), True)


def git(root: Path, *args: str, env: dict[str, str] | None = None) -> bytes:
    """`git -C root args...`'s stdout, or GitError naming what failed."""
    done = subprocess.run(
        ["git", "-C", str(root), *args],
        capture_output=True,
        env={**repo_env(root), **(env or {})},
        check=False,
    )
    if done.returncode != 0:
        said = done.stderr.decode("utf-8", "replace").strip()
        raise GitError(f"git {' '.join(args)} in {root} failed (rc={done.returncode}): {said}")
    return done.stdout


class Entry(NamedTuple):
    mode: str
    #: "blob", or "commit" for a submodule gitlink
    kind: str
    oid: str


@functools.lru_cache(maxsize=None)
def glob_regex(pattern: str) -> re.Pattern[str]:
    """The regular expression a declaration glob matches a whole path with."""
    if not pattern or pattern.startswith("/") or "\\" in pattern or "//" in pattern:
        raise ValueError(f"glob {pattern!r}: a pattern is a non-empty path relative to the root")
    out: list[str] = []
    i = 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out.append("(?:[^/]+/)*")
            i += 3
        elif pattern.startswith("**", i):
            out.append(".*")
            i += 2
        elif pattern[i] == "*":
            out.append("[^/]*")
            i += 1
        elif pattern[i] == "?":
            out.append("[^/]")
            i += 1
        else:
            out.append(re.escape(pattern[i]))
            i += 1
    return re.compile("".join(out))


_WILD = re.compile(r"[*?]")


class Declaration(NamedTuple):
    """What a reader of a tree reads of it, as globs (`glob_regex`): the paths whose bytes it reads
    (`content`) and those whose presence alone it reads (`presence`)."""

    content: tuple[str, ...]
    presence: tuple[str, ...] = ()

    def reads(self, path: str) -> bool:
        """Whether the bytes of `path` are declared."""
        return any(glob_regex(g).fullmatch(path) for g in self.content)

    def lists(self, path: str) -> bool:
        """Whether `path`'s presence is declared (its bytes declared say so too)."""
        return self.reads(path) or any(glob_regex(g).fullmatch(path) for g in self.presence)

    def covers(self, pattern: str) -> bool:
        """Whether every path `pattern` can match is declared present, by a sufficient test: the
        pattern is a declared glob, a path declared, a glob below a declared `<dir>/**`, or ends in
        the fixed name a declared `**/<name>` names. A pattern this cannot show covered is not."""
        if not _WILD.search(pattern):
            return self.lists(pattern)
        fixed = pattern[:_WILD.search(pattern).start()]
        for glob in (*self.content, *self.presence):
            if glob == pattern or glob == "**":
                return True
            if glob.endswith("/**") and fixed.startswith(glob[:-2]):
                return True
            rest = glob[3:] if glob.startswith("**/") else None
            if rest and not _WILD.search(rest) and (pattern == rest or pattern.endswith("/" + rest)) \
                    and not _WILD.search(pattern.rpartition("/")[2]):
                return True
        return False


class Guard:
    """What a guarded tree's reader asked outside its declaration (`guarded`): each read, glob and
    directory listing, by kind. Kept when recording; refused (`Undeclared`) otherwise."""

    def __init__(self, declaration: Declaration, record: bool) -> None:
        self.declaration = declaration
        self.record = record
        self.asked: dict[str, set[str]] = {"read": set(), "glob": set(), "under": set()}
        #: the names of gathered probes whose questions it was asked (`_ask_guard`)
        self.heard: set[str] = set()

    def ask(self, kind: str, what: str) -> None:
        d = self.declaration
        ok = (d.reads(what) if kind == "read" else d.covers(what if kind == "glob" else
                                                             (what.rstrip("/") + "/**" if what else "**")))
        if ok:
            return
        self.asked[kind].add(what)
        if not self.record:
            raise Undeclared(f"{kind} {what!r}: not in the declaration of what this tree's reader reads")


#: The guards by the tree id they hold to: every reader of that tree, wherever it was made, asks.
_GUARDS: dict[str, Guard] = {}


@contextlib.contextmanager
def guarded(tree: str, declaration: Declaration, *, record: bool = False) -> Iterator[Guard]:
    """A scope in which every reader of the tree `tree` (its id) asks `declaration` before it reads
    a blob, globs or lists a directory, and is refused what it does not declare (`Undeclared`), or,
    `record`, has it kept in the guard's `asked`. A path's presence asked of `entries` directly is
    not asked: the tree a guarded reader is given holds only what is declared."""
    if tree in _GUARDS:
        raise ValueError(f"tree {tree} is guarded already")
    guard = _GUARDS[tree] = Guard(declaration, record)
    try:
        yield guard
    finally:
        del _GUARDS[tree]


# -- what a reading asks of a tree's paths ------------------------------------------------------
#
# A reading of a tree (a lane's analysis) depends on the content of the files it reads and on
# what it asks of the paths: whether one is there, which are below a directory, which a glob
# matches. The second is its existence dependency: a path added or removed moves the reading only
# where it changes an answer the reading got. Each question is a probe, recorded while a reading
# runs (`recording`) by the tree's own readers, so a reader that asks the table records what it
# asked without saying so; `moved` tells whether another tree answers any of them otherwise.
#
#   ("at", path)        whether `path` is an entry
#   ("dir", path)       whether `path` is a directory: whether an entry is below it
#   ("under", dir)      the entries below `dir`
#   ("glob", pattern)   the entries `pattern` matches (`glob_regex`)
#   ("match", regex)    the entries the regular expression matches whole (`.` any character)
#   ("links",)          the gitlinks
#   ("all",)            every entry
#   ("of", name)        what another reading asked, kept under `name` (`gather`)
#   ("asked", name)     what a reading within asked a guard of the tree (`Guard.ask`: a blob read,
#                       a glob, a listing), kept under `name` (`_questions_name`); no question of
#                       a path's presence, so no tree answers it otherwise, and kept so a reading
#                       taken again asks its guard all the same (`ask_again`)
#
# The questions a reading asks its guard itself are held beside its probes (`_Probes`), one entry
# a path, and leave it as one name: a reading around it holds the name and never the paths.
#
# A lane that builds a package asks of every string of its sources whether a path has that name:
# a million questions, whose answers are no. Kept one by one in each lane's analysis they were 30
# GB of a plan of every lane, and 95% of its records; so what a reading asked is gathered once,
# the questions of a path by an 8-byte mark of each, and every analysis that took the reading
# holds its name. Two paths of one mark can only make a reading again that stands.

ALL = ("all",)
LINKS = ("links",)
#: The kind of probe that is a guard's question (`ASKED_KINDS`), not a path's presence.
ASKED = "asked"
ASKED_KINDS = ("read", "glob", "under")
#: The probes gathered by the mark of their kind and path.
_PATHED = frozenset({"at", "dir", "under"})
#: A kept reading that asked no more than this is asked again probe by probe.
_FEW = 16
#: Where gathered probes are kept, a file a name, for every process that reads an analysis; None
#: keeps them in this process (`_ASKED`). The planner's store (`lane_digest`).
PROBES_STORE: Path | None = None
class _Probes(set):
    """A reading's probes (`recording`), and what it asked its guard itself, {kind: {path}}; what
    the readings within it asked comes as one name each (`ASKED`)."""

    __slots__ = ("questions", "named")

    def __init__(self) -> None:
        super().__init__()
        self.questions: dict[str, set[str]] = {}
        self.named: str | None = None


#: The probes of the readings running in this process, innermost last; None where a reading
#: states its probes itself (`unrecorded`).
_RECORDING: list[_Probes | None] = []


def probe(*probes: tuple) -> None:
    """Records that the running reading asked `probes` of a tree."""
    if _RECORDING and _RECORDING[-1] is not None:
        _RECORDING[-1].update(probes)


@contextlib.contextmanager
def recording() -> Iterator[_Probes]:
    """A scope whose readings of trees are recorded into the set it yields; what they asked is
    asked by the reading around it too, its guard questions as one name (`_folded`)."""
    got = _Probes()
    _RECORDING.append(got)
    try:
        yield got
    finally:
        _RECORDING.pop()
        probe(*_folded(got))


@contextlib.contextmanager
def unrecorded() -> Iterator[None]:
    """A scope whose reads of a table are not probes: a reading that scans every path for what it
    then states it asked (`probe`), or a name for a cache that is no answer at all."""
    _RECORDING.append(None)
    try:
        yield
    finally:
        _RECORDING.pop()


class Asked(NamedTuple):
    """Probes gathered under a name: the marks of those of a path, the others, the names of what
    other readings asked, and the name of what the reading asked its guard (`ASKED`, kept apart:
    `_questions`), "" for nothing and None for a record that does not say."""

    marks: array.array
    rest: tuple[tuple, ...]
    of: tuple[str, ...]
    asked: str | None = ""


#: The gathered probes no store keeps, by name, and the names this process saw kept.
_ASKED: dict[str, Asked] = {}
_KEPT: set[str] = set()
#: What readings asked their guards (`_questions`) that no store keeps, by name.
_QUESTIONS: dict[str, dict[str, list[str]]] = {}


def _mark(kind: str, path: str) -> int:
    said = f"{kind}\0{path}".encode("utf-8", "surrogateescape")
    return int.from_bytes(hashlib.blake2b(said, digest_size=8).digest(), "little")


def _keep_doc(doc: str, made: object, memory: dict) -> str:
    """The name of `doc`, kept under it in `PROBES_STORE`, or in `memory` as `made` where no store
    keeps it."""
    name = hashlib.sha256(doc.encode()).hexdigest()[:32]
    if name in _KEPT or name in memory:
        return name
    if PROBES_STORE is None:
        memory[name] = made
        return name
    path = _asked_file(name)
    try:
        try:
            _store().mark_used(path)
        except FileNotFoundError:
            _store().write_text(path, doc)
        _KEPT.add(name)
    except OSError:
        memory[name] = made
    return name


def _questions_name(got: set[tuple]) -> str:
    """The name of what the reading that asked `got` asked a guard (`_questions`): its own
    questions, and the names of those of the readings within it; "" for none. A reading that asked
    none itself and holds one name is that name."""
    named = getattr(got, "named", None)
    if named is not None:
        return named
    nested = sorted({p[1] for p in got if p[0] == ASKED})
    direct = getattr(got, "questions", None) or {}
    if not direct and len(nested) <= 1:
        name = nested[0] if nested else ""
    else:
        doc = {"questions": {kind: sorted(paths) for kind, paths in direct.items()}, "of": nested}
        name = _keep_doc(json.dumps(doc, sort_keys=True), doc, _QUESTIONS)
    if isinstance(got, _Probes):
        got.named = name
    return name


def _folded(got: set[tuple]) -> set[tuple]:
    """`got` with what it asked a guard as one name (`_questions_name`)."""
    name = _questions_name(got)
    out = {p for p in got if p[0] != ASKED}
    if name:
        out.add((ASKED, name))
    return out


def gather(asked: set[tuple]) -> str:
    """The name of the probes `asked`, kept under it; "" for none. What they asked a guard is kept
    apart, once under a name of its own that the probes hold (`_questions_name`): a reading of
    where a tree's paths are (`Shift`) never reads it, and two readings that asked alike hold it
    once."""
    if not asked and not getattr(asked, "questions", None):
        return ""
    said = _questions_name(asked)
    if ALL in asked:
        # Every path added or removed changes this answer: the others decide nothing.
        asked = {ALL}
    made = Asked(array.array("Q", sorted({_mark(*p) for p in asked if p[0] in _PATHED})),
                 tuple(sorted(p for p in asked if p[0] not in _PATHED and p[0] not in ("of", ASKED))),
                 tuple(sorted(p[1] for p in asked if p[0] == "of")), said)
    doc = json.dumps({"marks": base64.b64encode(made.marks.tobytes()).decode(), "rest": made.rest, "of": made.of,
                      "asked": said})
    return _keep_doc(doc, made, _ASKED)


def _store():
    """The reader and writer of the files of `PROBES_STORE`, which only the planner keeps."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import plan_store

    return plan_store


def _asked_file(name: str) -> Path:
    assert PROBES_STORE is not None
    return PROBES_STORE / name[:2] / f"{name}.json"


def gathered(name: str) -> Asked | None:
    """The probes gathered under `name`; None when nothing keeps them any more."""
    if name in _ASKED:
        return _ASKED[name]
    if PROBES_STORE is None:
        return None
    try:
        doc = json.loads(_store().read_text(_asked_file(name)))
        marks = array.array("Q")
        marks.frombytes(base64.b64decode(doc["marks"]))
        said = doc.get("asked")
        return Asked(marks, tuple(tuple(p) for p in doc["rest"]), tuple(doc["of"]),
                     said if isinstance(said, str) else None)
    except (OSError, ValueError, KeyError, TypeError):
        return None


def _questions(name: str) -> dict | None:
    """What a reading asked its guard, kept under `name` (`_questions_name`): {"questions": {kind:
    [path, ...]}, "of": [name, ...]}; None when nothing keeps it any more."""
    if name in _QUESTIONS:
        return _QUESTIONS[name]
    if PROBES_STORE is None:
        return None
    try:
        doc = json.loads(_store().read_text(_asked_file(name)))
        got, of = doc["questions"], doc["of"]
    except (OSError, ValueError, KeyError, TypeError):
        return None
    if not (isinstance(got, dict) and all(k in ASKED_KINDS and isinstance(v, list) for k, v in got.items())
            and isinstance(of, list) and all(isinstance(o, str) for o in of)):
        return None
    return doc


def _walk_questions(name: str, seen: set[str], take: Callable[[dict[str, list[str]]], None]) -> bool:
    """`take` of the questions kept under `name` and under each name they hold, a name of `seen`
    passed over and each walked added to it; False where one is kept no more."""
    if not name or name in seen:
        return True
    doc = _questions(name)
    if doc is None:
        return False
    take(doc["questions"])
    if not all(_walk_questions(other, seen, take) for other in doc["of"]):
        return False
    seen.add(name)
    return True


def _each_asked(probes: str | Iterable[tuple], seen: set[str], take: Callable[[dict[str, list[str]]], None]) -> bool:
    """`take` of each set of questions `probes` (a gathered name, or the probes) asked a guard,
    a name of `seen` passed over and each name walked added to it; False where a name it holds is
    kept no more or does not say, so what it asked is not known."""
    if isinstance(probes, str):
        if not probes or probes in seen:
            return True
        got = gathered(probes)
        if got is None or got.asked is None or not _walk_questions(got.asked, seen, take):
            return False
        if not all(_each_asked(other, seen, take) for other in got.of):
            return False
        seen.add(probes)
        return True
    for p in probes:
        if p[0] == ASKED and not _walk_questions(p[1], seen, take):
            return False
        if p[0] == "of" and not _each_asked(p[1], seen, take):
            return False
    return True


def asked_of(probes: str | Iterable[tuple]) -> set[tuple[str, str]] | None:
    """What a reading that asked `probes` (a gathered name, or the probes) asked a guard of its
    tree (`ASKED`), as (kind, path); None where what it asked is not known (`_each_asked`)."""
    out: set[tuple[str, str]] = set()
    known = _each_asked(probes, set(), lambda q: out.update((k, p) for k, paths in q.items() for p in paths))
    return out if known else None


def _ask_guard(guard: Guard, probes: str | Iterable[tuple]) -> bool:
    """Asks `guard` what `probes` asked a guard (`_each_asked`), a name once a guard: its asks
    are a set, so a name it heard asks it nothing more."""
    def take(questions: dict[str, list[str]]) -> None:
        for kind, paths in questions.items():
            for what in paths:
                guard.ask(kind, what)

    return _each_asked(probes, guard.heard, take)


def ask(tree: "_Tree", kind: str, what: str) -> None:
    """Asks what a reading of `tree` asks when it reads, lists or globs (`_Tree._asked`), for a
    reading that takes what such a read gave from a cache of the content: the read is the
    reading's all the same."""
    asker = getattr(tree, "_asked", None)
    if asker is not None:
        asker(kind, what)


#: The names whose questions are known whole (`ask_again`), so a reading taken again unguarded
#: reads none of them twice.
_KNOWN: set[str] = set()


def ask_again(tree: "_Tree", probes: str) -> bool:
    """Asks `tree`'s guard what a reading taken again asked it when it was made, by the name of
    its probes; whether that is known (`_each_asked`). Unguarded, only whether it is known."""
    guard = _GUARDS.get(tree.tree) if tree.tree is not None and _GUARDS else None
    if guard is not None:
        return _ask_guard(guard, probes)
    return _each_asked(probes, _KNOWN, lambda _q: None)


def asks(name: str, question: tuple) -> bool:
    """Whether the probes gathered under `name` ask `question`."""
    got = gathered(name) if name else None
    if got is None:
        return False
    return (question in got.rest or question[0] in _PATHED and _mark(*question) in got.marks
            or any(asks(other, question) for other in got.of))


def kept(cache: dict, key: object, make: Callable[[], object]) -> object:
    """`cache[key]`, made by `make` the first time: a cache of a reading of a tree keeps what the
    reading asked beside its value, gathered (`gather`), and asks it again for every reading that
    takes the value. A `Bounded` cache weighs the pair of both."""
    if isinstance(cache, Bounded):
        value, asked = cache.take(key, lambda: _recorded(make))
    else:
        if key not in cache:
            cache[key] = _recorded(make)
        value, asked = cache[key]
    probe(*asked)
    _ask_guards(asked)
    return value


def _ask_guards(asked: Iterable[tuple]) -> None:
    """Each guard asked what a kept reading's making asked of its guard (`ASKED`): a reading that
    takes the value reads what making it read, so a guard hears it whichever reading made it. Read
    of a guarded tree alone (`dll_lanes.py --check` guards one)."""
    for guard in list(_GUARDS.values()):
        _ask_guard(guard, asked)


def _recorded(make: Callable[[], object]) -> tuple[object, tuple[tuple, ...]]:
    """What `make` gives, and what it asked of a tree, which no other reading is told of."""
    got = _Probes()
    _RECORDING.append(got)
    try:
        value = make()
    except BaseException:
        _RECORDING.pop()
        probe(*_folded(got))
        raise
    _RECORDING.pop()
    folded = _folded(got)
    return value, tuple(folded) if len(folded) <= _FEW else (("of", gather(folded)),)


class Entries(dict):
    """A tree's table, {path: Entry}: a dict whose lookups and walks are probes (`probe`). A
    lookup asks whether its path is there; a walk asks every path."""

    __slots__ = ()

    def __contains__(self, path: object) -> bool:
        probe(("at", path))
        return dict.__contains__(self, path)

    def get(self, path, default=None):  # type: ignore[override]
        probe(("at", path))
        return dict.get(self, path, default)

    def __getitem__(self, path: str) -> Entry:
        probe(("at", path))
        return dict.__getitem__(self, path)

    def __iter__(self) -> Iterator[str]:
        probe(ALL)
        return dict.__iter__(self)

    def __len__(self) -> int:
        probe(ALL)
        return dict.__len__(self)

    def keys(self):  # type: ignore[override]
        probe(ALL)
        return dict.keys(self)

    def items(self):  # type: ignore[override]
        probe(ALL)
        return dict.items(self)

    def values(self):  # type: ignore[override]
        probe(ALL)
        return dict.values(self)


class Dirs(frozenset):
    """Every directory that holds a path of a tree: a set whose membership is a probe ("dir")."""

    __slots__ = ()

    def __contains__(self, path: object) -> bool:
        probe(("dir", path))
        return frozenset.__contains__(self, path)

    def __iter__(self) -> Iterator[str]:
        probe(ALL)
        return frozenset.__iter__(self)


class Shift:
    """The questions tree `now` answers otherwise than tree `then`, where `shifted` are the paths
    one of them has and the other has not (what a path both have holds is the caller's to
    compare)."""

    def __init__(self, then: "_Tree", now: "_Tree", shifted: Iterable[str]) -> None:
        self.paths = sorted(set(shifted))
        self.links = any(entry is not None and entry.kind == "commit" for tree in (then, now)
                         for entry in (dict.get(tree.entries, p) for p in self.paths))
        self.answers: set[tuple] = {("at", p) for p in self.paths}
        for above in {p[:i] for p in self.paths for i, c in enumerate(p) if c == "/"}:
            self.answers.add(("under", above))
            if then.holds_dir(above) != now.holds_dir(above):
                self.answers.add(("dir", above))
        self._marks = frozenset(_mark(*p) for p in self.answers)
        self._gathered: dict[str, bool] = {"": False}

    def moves(self, probes: Iterable[tuple]) -> bool:
        """Whether a reading that asked `probes` gets another answer to any of them."""
        return bool(self.paths) and any(self._moves(p) for p in probes)

    def _moves(self, asked: tuple) -> bool:
        kind = asked[0]
        if kind in _PATHED:
            return asked in self.answers
        if kind == "of":
            return self.moves_gathered(asked[1])
        if kind == ASKED:
            # What the reading read is the caller's to compare; where it is, another probe.
            return False
        if kind in ("glob", "match"):
            rx = glob_regex(asked[1]) if kind == "glob" else re.compile(asked[1], re.S)
            return any(rx.fullmatch(p) for p in self.paths)
        return asked == ALL or self.links

    def moves_gathered(self, name: str) -> bool:
        """`moves` of the probes gathered under `name`; true of a name nothing keeps any more."""
        if not self.paths:
            return False
        if name not in self._gathered:
            got = gathered(name)
            self._gathered[name] = (got is None or not self._marks.isdisjoint(got.marks) or self.moves(got.rest)
                                    or any(self.moves_gathered(other) for other in got.of))
        return self._gathered[name]


def moved(probes: Iterable[tuple], then: "_Tree", now: "_Tree", shifted: Iterable[str]) -> bool:
    """Whether a reading that asked `probes` of tree `then` gets another answer to any of them from
    tree `now` (`Shift`)."""
    return Shift(then, now, shifted).moves(probes)



class _Tree:
    """What GitTree and WorkTree share: the path table and the readers over it. The table is read
    once and never changes, so the sorted paths and the gitlinks are taken from it once."""

    root: Path
    _entries: Entries
    tree: str | None = None
    _paths: list[str] | None = None
    _links: dict[str, str] | None = None

    def _asked(self, kind: str, what: str) -> None:
        # A guard's own lookup is no question of the reading's (`probe`).
        entry = dict.get(self._entries, what) if kind == "read" else None
        # A gitlink holds no blob, and a symbolic link's target is kept by every projection.
        if entry is not None and entry.mode in ("160000", "120000"):
            return
        # Recorded guarded or not: a reading kept and taken again under a guard asks it then.
        held = _RECORDING[-1] if _RECORDING else None
        if held is not None:
            held.questions.setdefault(kind, set()).add(what)
        guard = _GUARDS.get(self.tree) if self.tree is not None and _GUARDS else None
        if guard is not None:
            guard.ask(kind, what)

    @property
    def entries(self) -> Entries:
        """{path: Entry}, its lookups and walks probes (`Entries`)."""
        return self._entries

    @entries.setter
    def entries(self, table: dict[str, Entry]) -> None:
        self._entries = table if isinstance(table, Entries) else Entries(table)
        self._paths = self._links = None

    def _sorted(self) -> list[str]:
        if self._paths is None:
            self._paths = sorted(dict.keys(self._entries))
        return self._paths

    def paths(self) -> list[str]:
        """Every path of the table, sorted (a probe of every path)."""
        probe(ALL)
        return self._sorted()

    def holds_dir(self, directory: str) -> bool:
        """Whether an entry is below `directory`; no probe (`moved` asks it of two trees)."""
        paths = self._sorted()
        prefix = directory.rstrip("/") + "/"
        at = bisect.bisect_left(paths, prefix)
        return at < len(paths) and paths[at].startswith(prefix)

    def read(self, path: str) -> bytes | None:
        raise NotImplementedError

    def text(self, path: str) -> str | None:
        raw = self.read(path)
        return None if raw is None else raw.decode("utf-8", "replace")

    def glob(self, pattern: str) -> list[str]:
        self._asked("glob", pattern)
        rx = glob_regex(pattern)
        probe(("glob", pattern))
        return [p for p in self._sorted() if rx.fullmatch(p)]

    def under(self, directory: str) -> list[str]:
        """Every path below `directory` ("" is the root), sorted."""
        self._asked("under", directory)
        paths = self._sorted()
        if not directory.rstrip("/"):
            probe(ALL)
            return list(paths)
        probe(("under", directory.rstrip("/")))
        prefix = directory.rstrip("/") + "/"
        # The paths that start with `prefix` are one run of the sorted table, from where it
        # would be inserted.
        out: list[str] = []
        for i in range(bisect.bisect_left(paths, prefix), len(paths)):
            if not paths[i].startswith(prefix):
                break
            out.append(paths[i])
        return out

    def gitlinks(self) -> dict[str, str]:
        """{path: commit} of every submodule gitlink."""
        probe(LINKS)
        if self._links is None:
            self._links = {p: e.oid for p, e in dict.items(self._entries) if e.kind == "commit"}
        return dict(self._links)


def _ls(raw: bytes) -> Entries:
    """`ls-tree -r -z` / `ls-files -s -z` records as entries (both print mode, a word, the oid)."""
    out = Entries()
    for record in raw.split(b"\0"):
        if not record:
            continue
        meta, path = record.split(b"\t", 1)
        fields = meta.decode().split()
        mode = fields[0]
        # ls-tree writes `mode type oid`, ls-files -s writes `mode oid stage`.
        oid = fields[2] if fields[1] in ("blob", "commit", "tree") else fields[1]
        kind = "commit" if mode == "160000" else "blob"
        out[path.decode("utf-8", "surrogateescape")] = Entry(mode, kind, oid)
    return out


class GitTree(_Tree):
    """The tree of one commit (see the module docstring)."""

    def __init__(self, root: Path, rev: str) -> None:
        self.root = Path(root)
        self.rev = rev
        self.commit = git(self.root, "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}").decode().strip()
        self.tree = git(self.root, "rev-parse", f"{self.commit}^{{tree}}").decode().strip()
        self.entries = _ls(git(self.root, "ls-tree", "-r", "-z", "--full-tree", self.commit))

    def read(self, path: str) -> bytes | None:
        self._asked("read", path)
        entry = self.entries.get(path)
        if entry is None or entry.kind != "blob":
            return None
        oid = entry.oid
        return _BLOBS.take(oid, lambda: _cat_file(self.root).read(oid))

    def text(self, path: str) -> str | None:
        self._asked("read", path)
        entry = self.entries.get(path)
        if entry is None or entry.kind != "blob":
            return None
        oid = entry.oid
        return _TEXTS.take(oid, lambda: (_BLOBS.get(oid) or _cat_file(self.root).read(oid)).decode("utf-8", "replace"))


class Bounded(dict):
    """A cache that holds what was taken last, up to `most` by `weigh` of a key and its value, and
    always the last one taken."""

    def __init__(self, most: int, weigh: Callable[[object, object], int] = lambda _key, value: len(value)) -> None:
        super().__init__()
        self.most = most
        self.weigh = weigh
        self.held = 0

    def take(self, key, make: Callable[[], object]):
        """The value of `key`, made by `make` when it is not held."""
        if key in self:
            # The table is ordered by insertion: taken again, it is the last to be let go.
            value = self[key] = self.pop(key)
            return value
        value = self[key] = make()
        self.held += self.weigh(key, value)
        while self.held > self.most and len(self) > 1:
            first = next(iter(self))
            self.held -= self.weigh(first, self.pop(first))
        return value

    def put(self, key, value) -> None:
        """Holds `value` for `key`, in place of what it held."""
        if key in self:
            self.held -= self.weigh(key, self.pop(key))
        self.take(key, lambda: value)

    def clear(self) -> None:
        super().clear()
        self.held = 0


def held_bytes(value) -> int:
    """The bytes a value's containers and what they hold take, an object held twice counted
    twice: the weight of a `Bounded` whose values are containers."""
    took = sys.getsizeof(value)
    if isinstance(value, dict):
        return took + sum(held_bytes(k) + held_bytes(v) for k, v in value.items())
    if isinstance(value, (tuple, list, set, frozenset)):
        return took + sum(map(held_bytes, value))
    return took


#: Blobs by object id. An id names its content, so two trees, or two repositories, that hold one
#: id hold the same bytes, and one read serves both.
_BLOBS = Bounded(16 << 20)
#: Their texts: a reader that keys its own work by a text finds the same string while it is held.
#: Weighed by the bytes they take: a text with a character past Latin-1 takes two for each.
_TEXTS = Bounded(32 << 20, lambda _oid, text: len(text) * (1 if text.isascii() else 2))


class _CatFile:
    """One `git cat-file --batch` of a repository, asked for each blob in turn: a process per blob
    costs more than the reads of a tree's sources together."""

    def __init__(self, root: Path) -> None:
        self.root = root
        self.proc = subprocess.Popen(["git", "-C", str(root), "cat-file", "--batch"], stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, env=repo_env(root))

    def read(self, oid: str) -> bytes:
        proc = self.proc
        assert proc.stdin is not None and proc.stdout is not None
        proc.stdin.write(oid.encode() + b"\n")
        proc.stdin.flush()
        header = proc.stdout.readline().split()
        if len(header) != 3 or header[1] != b"blob":
            raise GitError(f"git cat-file --batch in {self.root}: no blob {oid} "
                           f"({b' '.join(header).decode('utf-8', 'replace') or 'no answer'})")
        size = int(header[2])
        data = proc.stdout.read(size)
        proc.stdout.read(1)
        if len(data) != size:
            raise GitError(f"git cat-file --batch in {self.root}: blob {oid} ended after {len(data)} of {size} bytes")
        return data


#: The readers by repository and by the process that started them: a process forked from one
#: that holds a reader starts its own, since two processes writing to one reader interleave.
_CAT_FILES: dict[tuple[str, int], _CatFile] = {}


def _cat_file(root: Path) -> _CatFile:
    key = (str(root), os.getpid())
    reader = _CAT_FILES.get(key)
    if reader is None or reader.proc.poll() is not None:
        reader = _CAT_FILES[key] = _CatFile(root)
    return reader


def _let_go() -> None:
    """In a fork: close its copies of the readers' pipes, which it does not use. A reader ends when
    the process that started it does, and not when the last fork of that one does."""
    while _CAT_FILES:
        _, reader = _CAT_FILES.popitem()
        for end in (reader.proc.stdin, reader.proc.stdout):
            if end is not None:
                end.close()


if hasattr(os, "register_at_fork"):
    os.register_at_fork(after_in_child=_let_go)


class WorkTree(_Tree):
    """The checkout: the index's paths and oids, and each file's bytes as they are on disk."""

    def __init__(self, root: Path) -> None:
        self.root = Path(root)
        self.entries = _ls(git(self.root, "ls-files", "-s", "-z"))

    def read(self, path: str) -> bytes | None:
        entry = self.entries.get(path)
        if entry is None or entry.kind != "blob":
            return None
        try:
            return (self.root / path).read_bytes()
        except OSError:
            return None


def _object_id(kind: bytes, data: bytes) -> str:
    """The id git gives an object of `kind` holding `data`."""
    return hashlib.sha1(kind + b" " + str(len(data)).encode() + b"\0" + data).hexdigest()


def blob_id(data: bytes) -> str:
    """The id git gives a blob of `data`."""
    return _object_id(b"blob", data)


def _tree_id(entries: dict[str, Entry]) -> str:
    """The id git gives the tree of `entries`: one tree object per directory, its entries sorted
    by name, a directory's as its name and a slash."""
    below: dict[str, dict[str, Entry]] = {}
    items: list[tuple[str, str, str, str]] = []
    for path, entry in dict.items(entries):
        head, sep, rest = path.partition("/")
        if sep:
            below.setdefault(head, {})[rest] = entry
        else:
            items.append((path, entry.mode, path, entry.oid))
    items += [(name + "/", "40000", name, _tree_id(inner)) for name, inner in below.items()]
    body = b"".join(f"{mode} {name}".encode("utf-8", "surrogateescape") + b"\0" + bytes.fromhex(oid)
                    for _, mode, name, oid in sorted(items))
    return _object_id(b"tree", body)


class MemoryTree(_Tree):
    """A commit's tree held in memory: the reading surface of a GitTree over the files and gitlinks
    a caller names, each blob and the tree named by the id git gives that content, so a reader
    keys it as it keys a commit of those files. There is no repository behind it and no commit:
    `commit` is its tree id, which two trees of the same content share. A selftest hands it to a
    reader in place of a Fixture it would commit into."""

    def __init__(self, files: dict[str, str], gitlinks: dict[str, str] | None = None) -> None:
        self._blobs = {path: text.encode("utf-8") for path, text in files.items()}
        self.entries = {path: Entry("100644", "blob", blob_id(data)) for path, data in self._blobs.items()}
        self.entries.update((path, Entry("160000", "commit", oid)) for path, oid in (gitlinks or {}).items())
        self.tree = _tree_id(self.entries)
        self.commit = self.tree

    def read(self, path: str) -> bytes | None:
        self._asked("read", path)
        entry = self.entries.get(path)
        return self._blobs[path] if entry is not None and entry.kind == "blob" else None


#: Names the directory `PassingDir` makes its own in, in place of the machine's memory.
PASSING_ENV = "WZ_PASSING_DIR"
#: The most one holds when it goes, and what a file system in memory has free to be given one: several
#: selftests hold theirs side by side.
PASSING_MOST = 64 << 20
_PASSING_FREE = 16 * PASSING_MOST
#: A killed process leaves its own behind, in memory until the machine stops: gone once it is this old.
_PASSING_SECS = 24 * 60 * 60


def _passing_place() -> Path | None:
    """The directory of this user's in memory, made; None where no file system in memory has room or lets a
    file of it run, as a fixture's hooks and merge drivers are."""
    named = os.environ.get(PASSING_ENV)
    if named:
        return Path(named)
    if not hasattr(os, "ST_NOEXEC"):
        return None
    for memory in ("/dev/shm", os.environ.get("XDG_RUNTIME_DIR", "")):
        place = Path(memory, f"wz-passing-{os.getuid()}")
        try:
            room = os.statvfs(memory)
            if room.f_flag & os.ST_NOEXEC or room.f_bavail * room.f_frsize < _PASSING_FREE:
                continue
            place.mkdir(mode=0o700, exist_ok=True)
        except OSError:
            continue
        # Another user may have made it first in a directory all may write.
        if place.stat().st_uid == os.getuid() and os.access(place, os.W_OK):
            return place
    return None


def _passed(place: Path, before: float) -> None:
    """Remove from `place` what was made before `before`."""
    for entry in os.scandir(place):
        with contextlib.suppress(OSError):
            if entry.stat(follow_symlinks=False).st_mtime < before:
                shutil.rmtree(entry.path, ignore_errors=True)


def _bytes_under(root: Path) -> int:
    return sum(os.lstat(os.path.join(at, name)).st_size for at, _, names in os.walk(root) for name in names)


class PassingDir(tempfile.TemporaryDirectory[str]):
    """A temporary directory for what is made to be read by one test and removed seconds later, in memory
    where the machine has it: git waits for the disk at every object it writes, and each selftest writes
    thousands. One that holds more than `PASSING_MOST` as it goes is an error, so what is large is made
    where its caller says."""

    def __init__(self, prefix: str) -> None:
        place = _passing_place()
        super().__init__(prefix=prefix, dir=place)
        if place is not None and not os.environ.get(PASSING_ENV):
            _passed(place, os.stat(self.name).st_mtime - _PASSING_SECS)

    def __exit__(self, kind: type[BaseException] | None, *exc: object) -> None:
        held = _bytes_under(Path(self.name)) if kind is None else 0
        self.cleanup()
        if held > PASSING_MOST:
            raise ValueError(f"{self.name} held {held} bytes, more than the {PASSING_MOST} of a passing one")


@contextlib.contextmanager
def temporaries_passing(prefix: str) -> Iterator[None]:
    """A scope in which every temporary file of this process and of what it runs is made in one
    `PassingDir`: a script a selftest runs names its own by TMPDIR."""
    with PassingDir(prefix) as place:
        before = os.environ.get("TMPDIR")
        held, tempfile.tempdir = tempfile.tempdir, place
        os.environ["TMPDIR"] = place
        try:
            yield
        finally:
            tempfile.tempdir = held
            os.environ.pop("TMPDIR")
            if before is not None:
                os.environ["TMPDIR"] = before


class Fixture:
    """A repository in a `PassingDir`. `commit(files, gitlinks)` makes the next commit: a
    file or gitlink given None is removed, any other is written; the commit id is returned."""

    def __init__(self) -> None:
        self._tmp = PassingDir("wz-git-tree-")
        self.root = Path(self._tmp.name)
        git(self.root, "init", "-q")

    def commit(self, files: dict[str, str | None], gitlinks: dict[str, str | None] | None = None) -> str:
        for path, text in files.items():
            target = self.root / path
            if text is None:
                git(self.root, "rm", "-q", "--cached", "--", path)
                target.unlink()
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text, encoding="utf-8")
            git(self.root, "add", "--", path)
        for path, oid in (gitlinks or {}).items():
            if oid is None:
                git(self.root, "update-index", "--force-remove", "--", path)
            else:
                git(self.root, "update-index", "--add", "--cacheinfo", f"160000,{oid},{path}")
        git(
            self.root,
            "-c", "commit.gpgsign=false",
            "-c", "core.hooksPath=/dev/null",
            "commit", "-q", "--allow-empty", "-m", "fixture",
            env=FIXTURE_COMMIT_ENV,
        )
        return git(self.root, "rev-parse", "HEAD").decode().strip()

    def close(self) -> None:
        self.__exit__(None)

    def __enter__(self) -> "Fixture":
        return self

    def __exit__(self, *exc: object) -> None:
        reader = _CAT_FILES.pop((str(self.root), os.getpid()), None)
        if reader is not None:
            reader.proc.kill()
            reader.proc.wait()
        self._tmp.__exit__(*exc)

# --- The scope rule: what writes an object no ref names writes it in a scope -----------------------
#
# A tree, a blob or a commit a script makes only to read (a re-merge, a trial merge, a changed tree
# to plan) is reachable from no ref. Written into the repository's own store it stays there as a
# loose object until `git gc` removes it two weeks later: a clone shared by every worktree held over
# fifty thousand of them in a day, and git's automatic collection then stops ("too many unreachable
# loose objects") until someone removes `gc.log`. So every tracked Python and shell script under
# `SCOPE_DIRS` runs a command of `SCOPE_WRITERS` (or `hash-object -w`) in one of
#
#   * a `with` of `scratch_objects(...)`, `objects_beside(...)` or `Fixture()`, lexically around it;
#   * a function that asks this module's `in_scratch`, so a call outside a scope is refused as it runs;
#   * a reasoned exception of `SCOPE_ALLOWED`, by file, function and command. An exception that names
#     nothing found is itself a finding, so the list says only what is true.
#
# A Python call is found by its words (a call or a list whose string arguments name the command), a
# shell one by its line; a docstring and a formatted message are not calls. Not judged: the Rust
# tools (their writes go through `wz_corpus::git::ScratchObjects`) and a command spelled through a
# variable. `git_tree.py --check [<rev>]` asks it of the checkout or of commit `rev`.

SCOPE_DIRS = ("scripts/", ".githooks/")
SCOPE_WRITERS = ("write-tree", "commit-tree", "mktree", "merge-tree")
SCOPE_HASH_WRITE = "hash-object -w"
#: The scopes a `with` opens around a write: this module's two, and a fixture repository of its own.
_SCOPE_WITHS = frozenset({"scratch_objects", "objects_beside", "Fixture"})
_SCOPE_SHELL_WRITE = re.compile(
    r"\bgit\b[^\n;|&]*?\s(write-tree|commit-tree|mktree|merge-tree|hash-object\b[^\n;|&]*\s-w)\b")
_SCOPE_SHELL_FUNC = re.compile(r"^\s*(?:function\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*\(\)\s*\{?\s*(?:#.*)?$")
#: Where a machine keeps the writes found in each script (plan_store.py), and how many scripts' it keeps for
#: each one a tree has: the trees judged side by side differ in few.
SITES_STORE = "scope-sites"
_SITES_KEPT = 4
#: The definitions of this file that name the commands as data (the rule's tables and its cases).
_SCOPE_DATA = frozenset({"SCOPE_WRITERS", "SCOPE_HASH_WRITE", "SCOPE_ALLOWED", "_scope_selftest"})
_SCOPE_SELF = "scripts/lib/git_tree.py"

#: (file, function, command) -> why the write is not a scope's. A shell script's top level is "".
SCOPE_ALLOWED: dict[tuple[str, str, str], str] = {
    (".githooks/pre-commit", "", "write-tree"):
        "the tree of the index being committed: the commit records the same tree",
    (".githooks/commit-msg", "", "write-tree"):
        "the tree of the index being committed: the commit records the same tree",
    ("scripts/lib/change-gates.sh", "_wz_change_asked", "write-tree"):
        "the selftest's own repository (git init in a temporary directory)",
    ("scripts/lib/derive_inputs.py", "write", SCOPE_HASH_WRITE):
        "written through git_tree.repo_env inside the caller's objects_beside scope (dll_lanes.written), or in the "
        "clone, where bx reads the source of an image (size_inputs.py)",
    ("scripts/lib/derive_inputs.py", "write", "write-tree"):
        "written through git_tree.repo_env inside the caller's objects_beside scope (dll_lanes.written)",
    ("scripts/lib/derive_inputs.py", "write", "commit-tree"):
        "written through git_tree.repo_env inside the caller's objects_beside scope (dll_lanes.written)",
    ("scripts/lib/derived_merge.py", "GitHost.merged_tree", "merge-tree"):
        "GitHost._keep_objects has this driver's git write in the merge's kept entry first",
    ("scripts/lib/derived_merge.py", "_rustfmt_case", "write-tree"):
        "the selftest's own repository (GIT_DIR in its scratch directory)",
    ("scripts/lib/land_preflight.py", "_ancestor", "commit-tree"):
        "called by _touched alone, which _stack asks inside preflight's scratch_objects scope and queue_forms.judge in its own",
    ("scripts/lib/land_preflight.py", "_judge_size", "commit-tree"):
        "called by preflight alone, inside its scratch_objects scope",
    ("scripts/lib/land_preflight.py", "_stack", "commit-tree"):
        "called by _preflight_merges alone, inside preflight's scratch_objects scope",
    ("scripts/lib/lane_digest.py", "_paths_changed.change", SCOPE_HASH_WRITE):
        "runs through _changed_commit's runner, which refuses outside a scratch_objects scope",
    ("scripts/lib/merge_keeps_parents_gate.py", "attr_source", SCOPE_HASH_WRITE):
        "the environment it is given is as_git_merge's, made inside its scratch_objects scope",
    ("scripts/lib/merge_keeps_parents_gate.py", "attr_source", "mktree"):
        "the environment it is given is as_git_merge's, made inside its scratch_objects scope",
    ("scripts/lib/merge_keeps_parents_gate.py", "remerge", "merge-tree"):
        "the environment it is given is as_git_merge's, made inside its scratch_objects scope",
    ("scripts/lib/pinned_library_gate.py", "snapshot", SCOPE_HASH_WRITE):
        "a bare repository of its own, whose one commit a pinned build fetches",
    ("scripts/lib/pinned_library_gate.py", "snapshot", "write-tree"):
        "a bare repository of its own, whose one commit a pinned build fetches",
    ("scripts/lib/pinned_library_gate.py", "snapshot", "commit-tree"):
        "a bare repository of its own, whose one commit a pinned build fetches",
    ("scripts/lib/push-refs.sh", "wz_empty_base", SCOPE_HASH_WRITE):
        "the empty tree, one fixed object on every machine",
    ("scripts/lib/push-refs.sh", "wz_empty_base", "commit-tree"):
        "one commit of fixed identity and dates: the same object every time",
    ("scripts/wz-verify.sh", "commit_of", "write-tree"):
        "a commit handed to bx, whose fleet reads it from other processes of the clone, past a scope's end; "
        "only for sources that differ from HEAD's",
    ("scripts/wz-verify.sh", "commit_of", "commit-tree"):
        "the same commit, of fixed identity and dates: one object for one content",
    ("scripts/lib/tree_run.py", "selftest", "write-tree"):
        "the selftest's own fixture repository",
}


class ScopeSite(NamedTuple):
    """A write: where it is, in which function, the command, and whether a scope holds it."""
    path: str
    line: int
    function: str
    command: str
    scoped: bool


def _scope_command(words: list[str]) -> str | None:
    """The writing command `words` run, or None."""
    for word in words:
        if word in SCOPE_WRITERS:
            return None if word == "merge-tree" and "--trivial-merge" in words else word
    return SCOPE_HASH_WRITE if "hash-object" in words and "-w" in words else None


def _scope_words(node: ast.AST) -> list[str]:
    """The string words of a call's arguments or of a list's items, a list argument's included."""
    items = list(node.args) if isinstance(node, ast.Call) else list(getattr(node, "elts", []))
    out: list[str] = []
    for item in items:
        if isinstance(item, ast.Starred):
            item = item.value
        if isinstance(item, ast.Constant) and isinstance(item.value, str):
            out.append(item.value)
        elif isinstance(item, (ast.List, ast.Tuple)):
            out += [e.value for e in item.elts if isinstance(e, ast.Constant) and isinstance(e.value, str)]
    return out


def _scope_called(node: ast.AST) -> str:
    """The name a call calls, its attribute's for `a.b(...)`."""
    if not isinstance(node, ast.Call):
        return ""
    func = node.func
    return func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else ""


def _scope_guards(tree: ast.Module) -> set[str]:
    """The names a module calls this module's `in_scratch` by."""
    names = {"git_tree.in_scratch"}
    for node in ast.walk(tree):
        if isinstance(node, ast.ImportFrom) and node.module == "git_tree":
            names |= {a.asname or a.name for a in node.names if a.name == "in_scratch"}
    return names


def _scope_asks_guard(fn: ast.AST, guards: set[str]) -> bool:
    for node in ast.walk(fn):
        if isinstance(node, ast.Call):
            f = node.func
            spelled = (f.id if isinstance(f, ast.Name) else
                       f"{f.value.id}.{f.attr}" if isinstance(f, ast.Attribute) and isinstance(f.value, ast.Name) else "")
            if spelled in guards:
                return True
    return False


def _scope_docstrings(tree: ast.Module) -> set[int]:
    out = set()
    for node in ast.walk(tree):
        if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)) and node.body:
            first = node.body[0]
            if isinstance(first, ast.Expr) and isinstance(first.value, ast.Constant):
                out.add(id(first.value))
    return out


def _scope_defines(node: ast.AST) -> set[str]:
    """The top-level names `node` defines: a function's or a class's, an assignment's targets."""
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
        return {node.name}
    targets = node.targets if isinstance(node, ast.Assign) else [node.target] if isinstance(node, ast.AnnAssign) else []
    return {t.id for t in targets if isinstance(t, ast.Name)}


def scope_python_sites(path: str, text: str) -> list[ScopeSite]:
    """Every object write of the Python module `text`."""
    tree = ast.parse(text)
    asks = "in_scratch" in text
    guards = _scope_guards(tree) if asks else set()
    docs: set[int] | None = None
    data = _SCOPE_DATA if path == _SCOPE_SELF else frozenset()
    found: dict[tuple[int, str], ScopeSite] = {}

    def visit(node: ast.AST, stack: tuple[str, ...], scoped: bool) -> None:
        nonlocal docs
        if not stack and _scope_defines(node) & data:
            return
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            inner = scoped or (asks and not isinstance(node, ast.ClassDef) and _scope_asks_guard(node, guards))
            for child in ast.iter_child_nodes(node):
                visit(child, (*stack, node.name), inner)
            return
        if isinstance(node, (ast.With, ast.AsyncWith)):
            for item in node.items:
                visit(item.context_expr, stack, scoped)
            inner = scoped or any(_scope_called(i.context_expr) in _SCOPE_WITHS for i in node.items)
            for child in node.body:
                visit(child, stack, inner)
            return
        if isinstance(node, ast.JoinedStr):
            return
        command = None
        if isinstance(node, (ast.Call, ast.List, ast.Tuple)):
            command = _scope_command(_scope_words(node))
        elif isinstance(node, ast.Constant) and isinstance(node.value, str):
            met = _SCOPE_SHELL_WRITE.search(node.value)
            if met:
                docs = _scope_docstrings(tree) if docs is None else docs
                command = None if id(node) in docs else _scope_shell_command(met)
        if command:
            found.setdefault((node.lineno, command), ScopeSite(path, node.lineno, ".".join(stack), command, scoped))
        for child in ast.iter_child_nodes(node):
            visit(child, stack, scoped)

    for top in tree.body:
        visit(top, (), False)
    return sorted(found.values())


def _scope_shell_command(met: re.Match) -> str:
    word = met.group(1).split()[0]
    return SCOPE_HASH_WRITE if word == "hash-object" else word


def scope_shell_sites(path: str, text: str) -> list[ScopeSite]:
    """Every object write of the shell script `text`, in the function whose body it is in ("" at the top)."""
    sites = []
    function = ""
    for number, line in enumerate(text.splitlines(), 1):
        header = _SCOPE_SHELL_FUNC.match(line)
        if header:
            function = header.group(1)
            continue
        if line.startswith("}"):
            function = ""
            continue
        if line.lstrip().startswith("#"):
            continue
        met = _SCOPE_SHELL_WRITE.search(re.sub(r"\s#.*$", "", line))
        if met:
            sites.append(ScopeSite(path, number, function, _scope_shell_command(met), False))
    return sites


def scope_kind(path: str, text: str) -> str | None:
    """"py", "sh" or None: what a tracked file is, by its name or its first line."""
    first = text.split("\n", 1)[0]
    if path.endswith(".py") or (first.startswith("#!") and "python" in first):
        return "py"
    if path.endswith(".sh") or path.startswith(".githooks/") or (first.startswith("#!") and
                                                                 re.search(r"\b(ba|z)?sh\b", first)):
        return "sh"
    return None


def scope_sites(path: str, text: str) -> list[ScopeSite]:
    """Every object write of the script `text`, none for a file that is no script; a SyntaxError where a module
    does not parse."""
    which = scope_kind(path, text)
    return [] if which is None else scope_python_sites(path, text) if which == "py" else scope_shell_sites(path, text)


class KeptSites:
    """`scope_sites`, which are a function of a script's path and text, of this file and of the interpreter that
    parses it: told again from the one record `at` the last two name, and found where it has none. A module that does not
    parse is kept by nothing. What was found is kept when the `with` ends."""

    def __init__(self, root: Path) -> None:
        code = hashlib.sha256(f"{sys.version}\0".encode() + Path(__file__).read_bytes()).hexdigest()
        self.at = root / f"{code}.json"
        self.told: dict[str, list] = {}
        self.asked: dict[str, list] = {}
        self.made = 0

    def __enter__(self) -> "KeptSites":
        try:
            told = json.loads(_store().read_text(self.at))
            self.told = told if isinstance(told, dict) else {}
        except (OSError, ValueError):
            pass  # none is kept, or none that reads: every script is read, and it is written over
        return self

    def __exit__(self, *exc: object) -> None:
        if not self.made:
            return
        room = max(0, (_SITES_KEPT - 1) * len(self.asked))
        others = [name for name in self.told if name not in self.asked][-room:] if room else []
        with contextlib.suppress(OSError):  # a store that cannot be written costs the reading again
            _store().write_text(self.at, json.dumps({**{n: self.told[n] for n in others}, **self.asked}))

    def __call__(self, path: str, text: str) -> list[ScopeSite]:
        name = hashlib.sha256(f"{path}\0{text}".encode("utf-8")).hexdigest()
        try:
            sites = [ScopeSite(path, *site) for site in self.told[name]]
        except (KeyError, TypeError):
            sites = scope_sites(path, text)
            self.made += 1
        self.asked[name] = [list(site[1:]) for site in sites]
        return sites


def scope_findings(files: Iterable[tuple[str, str]], allowed: dict[tuple[str, str, str], str],
                   sites_of: Callable[[str, str], list[ScopeSite]] = scope_sites) -> list[str]:
    """What is wrong with `files` (path, text): each write outside a scope that `allowed` gives no
    reason for, and each entry of `allowed` that names no write. `sites_of` finds the writes of one."""
    out, used = [], set()
    for path, text in files:
        try:
            sites = sites_of(path, text)
        except SyntaxError as err:
            out.append(f"{path}: not read as Python ({err.msg}, line {err.lineno})")
            continue
        for site in sites:
            key = (site.path, site.function, site.command)
            if site.scoped:
                continue
            if key in allowed:
                used.add(key)
                continue
            out.append(f"{site.path}:{site.line}: `git {site.command}` in {site.function or 'the top level'} "
                       "writes into the repository's object store: run it in git_tree.scratch_objects "
                       "(a shell's: git_scratch.py), or give its reason in git_tree.SCOPE_ALLOWED")
    for key in sorted(set(allowed) - used):
        out.append(f"SCOPE_ALLOWED names {key}, and no such write is outside a scope: drop it")
    return out


def scope_files(tree: "_Tree") -> list[tuple[str, str]]:
    """The scripts of `tree` the rule reads: every tracked file under `SCOPE_DIRS` that is UTF-8."""
    out = []
    for path in tree.paths():
        if not path.startswith(SCOPE_DIRS):
            continue
        data = tree.read(path)
        if data is None:
            continue
        try:
            out.append((path, data.decode("utf-8")))
        except UnicodeDecodeError:
            continue
    return out


def scope_check(tree: "_Tree") -> int:
    """0 when every object write of `tree`'s scripts is a scope's or reasoned; 1, saying each, else."""
    with KeptSites(_store().store(SITES_STORE)) as sites_of:
        found = scope_findings(scope_files(tree), SCOPE_ALLOWED, sites_of)
    for line in found:
        print(f"FAIL: {line}", file=sys.stderr)
    if found:
        return 1
    print(f"git_tree: every object write of {', '.join(SCOPE_DIRS)} is a scope's or reasoned")
    return 0


def _scope_selftest(expect: Callable[..., None]) -> None:
    """The cases of the scope rule, each given to `expect`."""
    bare = ('import subprocess\n\n\ndef plan(root):\n'
            '    return subprocess.run(["git", "-C", root, "merge-tree", "--write-tree", "a", "b"])\n')
    # Red if a re-merge in the repository's own objects passes.
    met = scope_findings([("scripts/lib/x.py", bare)], {})
    expect("a merge-tree outside a scope is refused", len(met) == 1 and "x.py:5" in met[0], met)
    scoped = ('from git_tree import git, scratch_objects\n\n\ndef plan(root):\n'
              '    with scratch_objects(root):\n        return git(root, "commit-tree", "t", "-m", "m")\n')
    # Red if a write inside this module's scope is refused.
    expect("a commit-tree inside scratch_objects passes", scope_findings([("scripts/lib/x.py", scoped)], {}) == [])
    guarded = ('from git_tree import in_scratch\n\n\ndef make(root, run):\n    if not in_scratch(root):\n'
               '        raise RuntimeError("no scope")\n    return run("write-tree")\n')
    expect("a function that asks git_tree.in_scratch passes", scope_findings([("scripts/lib/x.py", guarded)], {}) == [])
    other = guarded.replace("from git_tree import in_scratch", "from derived_merge import in_scratch")
    # Red if a guard of another module's `in_scratch` (a directory, not an object scope) counts.
    expect("another module's in_scratch is no guard", len(scope_findings([("scripts/lib/x.py", other)], {})) == 1)
    words = ('import subprocess\n\n\ndef put(data):\n    """git hash-object -w, in a docstring."""\n'
             '    raise SystemExit(f"git write-tree failed: {data}")\n'
             '    return subprocess.run(["git", "hash-object", "--stdin"], input=data)\n')
    # Red if a docstring, a formatted message or a hash that writes nothing is taken for a write.
    expect("a docstring, a message and a hash-object without -w are no writes",
           scope_findings([("scripts/lib/x.py", words)], {}) == [])
    shell = '#!/bin/bash\nmake() {\n    # git write-tree in a comment\n    git -C "$1" hash-object -w --stdin\n}\ngit write-tree\n'
    sites = scope_shell_sites("scripts/x.sh", shell)
    expect("a shell write is found in its function, a comment is not",
           [(s.line, s.function, s.command) for s in sites] == [(4, "make", SCOPE_HASH_WRITE), (6, "", "write-tree")],
           sites)
    reason = {("scripts/x.sh", "make", SCOPE_HASH_WRITE): "a fixed object", ("scripts/x.sh", "", "write-tree"): "the commit's"}
    expect("a reasoned exception passes", scope_findings([("scripts/x.sh", shell)], reason) == [])
    stale = {**reason, ("scripts/x.sh", "gone", "mktree"): "nothing"}
    # Red if an exception that names nothing is kept.
    met = scope_findings([("scripts/x.sh", shell)], stale)
    expect("an exception that names no write is a finding", len(met) == 1 and "'gone'" in met[0], met)
    expect("a file that is no script is not read", scope_findings([("docs/x.md", bare)], {}) == []
           and scope_kind("scripts/lib/x.toml", "git write-tree\n") is None)
    data = 'SCOPE_WRITERS = ("write-tree",)\n\n\ndef _scope_selftest(expect):\n    return ["git", "mktree"]\n'
    # Red if this file's own tables are read as writes, or the same names elsewhere are not.
    expect("this file's tables and cases are data, the same names in another file are not",
           scope_findings([(_SCOPE_SELF, data)], {}) == [] and len(scope_findings([("scripts/lib/x.py", data)], {})) == 2)
    with tempfile.TemporaryDirectory(prefix="scope-sites-") as scratch:
        def kept(files: list[tuple[str, str]]) -> tuple[list[str], int]:
            with KeptSites(Path(scratch)) as sites_of:
                return scope_findings(files, {}, sites_of), sites_of.made

        two = [("scripts/lib/x.py", bare), ("scripts/x.sh", shell)]
        want = scope_findings(two, {})
        expect("writes are found, then told again", (kept(two), kept(two)) == ((want, 2), (want, 0)), kept(two))
        # Red if a script is told by its path or by its text alone.
        moved = [("scripts/lib/x.py", scoped), ("scripts/lib/y.py", bare), two[1]]
        expect("a script whose text or whose path is another is read", kept(moved) == (scope_findings(moved, {}), 2), kept(moved))
        expect("another tree's are kept beside it", kept(two) == (want, 0))
        # Red if a refusal is kept as a module with no write.
        broken = [("scripts/lib/x.py", "def x(:\n")]
        met = [kept(broken)[0] for _ in range(2)]
        expect("a module that does not parse is a finding each time", met[0] == met[1] and "not read as Python" in met[0][0], met)
        for bad in ("{", "[1]", json.dumps({hashlib.sha256(f"{p}\0{t}".encode()).hexdigest(): 1 for p, t in two})):
            for record in Path(scratch).glob("*.json"):
                record.write_text(bad, encoding="utf-8")
            expect(f"the record {bad[:9]} is written over", (kept(two), kept(two)) == ((want, 2), (want, 0)))
        # Red if a record grows with every script any tree ever had.
        for n in range(3 * _SITES_KEPT):
            kept([("scripts/lib/x.py", f"x = {n}\n")])
        held = [len(json.loads(p.read_text(encoding="utf-8"))) for p in Path(scratch).glob("*.json")]
        expect("a record holds so many scripts for each of a tree's", held == [_SITES_KEPT], held)
    with Fixture() as fx:
        made = fx.commit({"scripts/x.sh": shell, "docs/x.md": bare})
        # Red if the check reads another tree than the commit's, or passes a finding.
        expect("the check of a commit reads its scripts", scope_files(GitTree(fx.root, made)) == [("scripts/x.sh", shell)])


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"git_tree selftest: {name} FAILED {detail}")
        cases += 1

    rx = glob_regex("docs/**/x?.md")
    # Red if `**/` stops matching zero segments or `?` crosses a slash.
    expect("**/ matches zero and several segments", bool(rx.fullmatch("docs/x1.md")) and bool(rx.fullmatch("docs/a/b/x2.md")))
    expect("? stays in one segment", not rx.fullmatch("docs/x/.md"))
    # Red if `*` is translated to `.*`.
    expect("* stays in one segment", not glob_regex("crates/*.toml").fullmatch("crates/a/b.toml"))
    for bad in ("", "/abs", "a//b"):
        try:
            glob_regex(bad)
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"git_tree selftest: glob {bad!r} was accepted")
    table = _Tree()
    table.entries = {p: Entry("100644", "blob", "0" * 40) for p in ("a/b", "a-c/x", "ab/y", "a/c/d", "a")}
    # Red if `under` reads past the run of its prefix or stops inside it (`-` sorts before `/`).
    expect("under reads the one run of its directory in the sorted table",
           table.under("a") == ["a/b", "a/c/d"] and table.under("a/") == ["a/b", "a/c/d"]
           and table.under("") == sorted(table.entries) and table.under("z") == [], table.under("a"))
    with recording() as asked:
        _ = "a/b" in table.entries, table.entries.get("z"), table.under("a/c"), table.glob("a*/*")
        with unrecorded():
            _ = sorted(table.entries)
        with recording() as inner:
            table.gitlinks()
    # Red if a lookup, a listing, a glob or the gitlinks is not a probe of the reading that asks
    # it, a scope that states its probes records the walk it makes, or an inner reading's probes
    # are not the outer one's too.
    expect("each question a reading asks of a table is recorded once, in it and around it",
           asked == {("at", "a/b"), ("at", "z"), ("under", "a/c"), ("glob", "a*/*"), LINKS} and inner == {LINKS},
           asked)
    cache: dict = {}
    first_value = kept(cache, "k", lambda: table.entries.get("a"))
    with recording() as again:
        second_value = kept(cache, "k", lambda: None)
    # Red if a cached reading's probes are not asked again by a reading that takes its value.
    expect("a kept reading asks again what making it asked", first_value == second_value
           and again == {("at", "a")}, (again, second_value))
    with recording() as walked:
        _ = list(table.entries), table.paths(), table.under("")
    expect("a walk of every path probes every path", walked == {ALL}, walked)
    few = Bounded(10)
    taken = [few.take(k, lambda k=k: k * 4) for k in ("a", "b", "a", "c")]
    # Red if a cache holds more than its most, lets go of what was taken last, or loses count.
    expect("a bounded cache lets go of what was taken longest ago", taken == ["aaaa", "bbbb", "aaaa", "cccc"]
           and list(few) == ["a", "c"] and few.held == 8, (list(few), few.held))
    wide = _TEXTS.weigh("", "\u2014" * 10)
    # Red if a text is weighed by its characters and not by what it takes.
    expect("a text is weighed by the bytes it takes", (wide, _TEXTS.weigh("", "a" * 10)) == (20, 10), wide)
    few.take("d", lambda: "d" * 40)
    few.take("e", lambda: "e")
    expect("a value larger than the cache is held alone, until another is taken", list(few) == ["e"] and few.held == 1,
           list(few))
    few.put("e", "eeee")
    few.put("f", "ff")
    # Red if a value put in another's place is not the one held, or both are counted.
    expect("a value put in another's place is held and counted in its place", list(few.items()) == [("e", "eeee"), ("f", "ff")]
           and few.held == 6, (dict(few), few.held))
    # Red if what a container holds at any depth is not counted in its weight.
    one_name = "x" * 1000
    expect("the weight of a container holds what it holds",
           1000 < held_bytes(one_name) < 2000
           and all(3000 < held_bytes(v) < 4500 for v in ([one_name] * 3, ((one_name,), {one_name: [one_name]}),
                                                         {"k": (one_name, one_name), one_name: None})),
           held_bytes([one_name] * 3))
    # A reading of many names of no path, as a Rust source's strings are, taken by two readings.
    many: dict = {}

    def names() -> int:
        return sum(p in table.entries for p in (f"crates/x/no such file {i}" for i in range(5000)))

    with recording() as first_took:
        kept(many, "src", names)
    with recording() as then_took:
        kept(many, "src", lambda: None)
    one = gather(first_took)
    # Red if a reading holds the questions of the readings it took (5000 of them each) and not
    # their name, or what it asked is lost in the name.
    expect("a reading holds one name for what a kept reading asked", len(first_took) == 1 and first_took == then_took
           and asks(one, ("at", "crates/x/no such file 4999")) and not asks(one, ("at", "crates/x/no such file")),
           len(first_took))
    bounded = Bounded(1, lambda _key, pair: 1)
    with recording() as took_bounded:
        kept(bounded, "src", names)
    with recording() as took_again:
        kept(bounded, "src", lambda: None)
        kept(bounded, "other", lambda: None)
    # Red if a reading kept in a bounded cache is not asked again, or is never let go.
    expect("a reading kept in a bounded cache asks again what making it asked, until it is let go",
           first_took == took_bounded == took_again and list(bounded) == ["other"], (took_again, list(bounded)))
    expect("questions are kept in 8 bytes each", len(gathered(next(iter(first_took))[1]).marks) == 5000)
    came = _Tree()
    came.entries = {**dict(dict.items(table.entries)), "crates/x/no such file 7": Entry("100644", "blob", "4" * 40)}
    other_came = _Tree()
    other_came.entries = {**dict(dict.items(table.entries)), "crates/x/new": Entry("100644", "blob", "4" * 40)}
    # Red if a path a gathered reading asked for does not move it, or another path does.
    expect("a gathered reading is moved by a path it asked for, and by no other",
           Shift(table, came, ["crates/x/no such file 7"]).moves_gathered(one)
           and not Shift(table, other_came, ["crates/x/new"]).moves_gathered(one)
           and not Shift(table, other_came, ["crates/x/new"]).moves_gathered("")
           and Shift(table, other_came, ["crates/x/new"]).moves_gathered("0" * 32))
    every = gather({ALL, ("at", "a"), ("of", one)})
    expect("a reading that asked for every path keeps that question alone",
           (len(gathered(every).marks), gathered(every).rest, gathered(every).of) == (0, (ALL,), ()), gathered(every))
    with tempfile.TemporaryDirectory(prefix="wz-probes-") as tmp:
        global PROBES_STORE
        held = PROBES_STORE, dict(_ASKED), set(_KEPT)
        try:
            PROBES_STORE = Path(tmp)
            _ASKED.clear()
            _KEPT.clear()
            stored = gather({("at", "a/b"), ("glob", "a*/*"), LINKS, ("of", every)})
            # Red if what the store keeps is kept in the process too, or is not read back as made.
            expect("a store keeps what was gathered for every process", not _ASKED
                   and asks(stored, ("at", "a/b")) and gathered(stored).rest == (("glob", "a*/*"), LINKS)
                   and gathered(stored).of == (every,) and gathered("f" * 32) is None, gathered(stored))
        finally:
            PROBES_STORE = held[0]
            _ASKED.clear()
            _ASKED.update(held[1])
            _KEPT.clear()
            _KEPT.update(held[2])
    later = _Tree()
    later.entries = {**dict(dict.items(table.entries)), "a/c/e": Entry("100644", "blob", "1" * 40),
                     "n/new": Entry("100644", "blob", "2" * 40), "v/link": Entry("160000", "commit", "3" * 40)}
    gone = _Tree()
    gone.entries = {p: e for p, e in dict.items(table.entries) if p != "a/c/d"}
    stays = [("at", "a/b"), ("under", "a/b"), ("dir", "a"), ("dir", "a/c"), ("glob", "x/*")]
    # Red if a probe whose answer a shifted path does not change reads as moved, or one whose
    # answer it changes (the path asked, a listing or a glob it is in, a directory it makes or
    # empties, the gitlinks, every path) reads as unmoved.
    expect("a shifted path moves exactly the probes whose answers it changes",
           not moved(stays, table, later, ["a/c/e", "n/new"])
           and all(moved([p], table, later, ["a/c/e", "n/new", "v/link"]) for p in
                   (("at", "n/new"), ("under", "a/c"), ("dir", "n"), ("glob", "n/*"), ("match", r"n/.*"), LINKS, ALL))
           and moved([("dir", "a/c")], table, gone, ["a/c/d"]) and not moved([("dir", "a")], table, gone, ["a/c/d"])
           and not moved([ALL], table, table, []))
    # A hook's GIT_DIR must not reach the fixture's git (red if `clean_env` keeps it).
    saved = os.environ.get("GIT_DIR")
    os.environ["GIT_DIR"] = "/nonexistent/wz-git-tree-selftest"
    try:
        with Fixture() as fx:
            first = fx.commit({"a/one.txt": "1\n", "b.txt": "b\n"}, {"vendor/sub": "1" * 40})
            second = fx.commit({"a/one.txt": "2\n", "b.txt": None})
            t1, t2 = GitTree(fx.root, first), GitTree(fx.root, second)
            expect("a commit's blobs are read from the object store", t1.text("a/one.txt") == "1\n", t1.text("a/one.txt"))
            expect("an earlier commit is read after a later one", t2.text("a/one.txt") == "2\n" and t1.text("a/one.txt") == "1\n")
            expect("a removed file is no entry", "b.txt" in t1.entries and "b.txt" not in t2.entries)
            expect("a gitlink is an entry of kind commit", t1.entries["vendor/sub"] == Entry("160000", "commit", "1" * 40), t1.entries.get("vendor/sub"))
            expect("a gitlink has no blob to read", t1.read("vendor/sub") is None)
            expect("glob reads the table", t1.glob("a/**") == ["a/one.txt"], t1.glob("a/**"))
            held = MemoryTree({"a/one.txt": "1\n", "b.txt": "b\n"}, {"vendor/sub": "1" * 40})
            # Red if a tree held in memory names a blob, a gitlink or the tree otherwise than git:
            # a reader keying it would key another tree than the commit of the same files.
            expect("a tree held in memory has the entries and the tree id git gives the same files",
                   held.entries == t1.entries and held.tree == t1.tree and held.text("a/one.txt") == "1\n"
                   and held.read("vendor/sub") is None, (held.entries, held.tree, t1.tree))
            (fx.root / "a" / "one.txt").write_text("dirty\n", encoding="utf-8")
            wt = WorkTree(fx.root)
            # Red if WorkTree reads the index's blob instead of the file on disk.
            expect("the work tree reads the file on disk", wt.text("a/one.txt") == "dirty\n", wt.text("a/one.txt"))
            expect("the work tree keeps the index's gitlink", wt.gitlinks() == {"vendor/sub": "1" * 40}, wt.gitlinks())
            # Red if a fixture commit takes the clock's date: its dates are the fixed ones, and the
            # same files and parents in another repository name the same commit.
            dates = git(fx.root, "show", "-s", "--format=%at %ct", first).decode().split()
            expect("a fixture commit is dated by FIXTURE_COMMIT_ENV", dates == ["0", "0"], dates)
            # Red if a fixture commit takes the host's identity, which a CI runner does not have.
            who = git(fx.root, "show", "-s", "--format=%an %ae %cn %ce", first).decode().split()
            expect("a fixture commit is made by FIXTURE_COMMIT_ENV's identity",
                   who == ["fixture", "fixture@invalid"] * 2, who)
            with Fixture() as again:
                same = again.commit({"a/one.txt": "1\n", "b.txt": "b\n"}, {"vendor/sub": "1" * 40})
            expect("a fixture commit is named by its files and parents alone", same == first, (same, first))

            def loose() -> str:
                return git(fx.root, "count-objects").decode().split()[0]

            before = loose()
            t1.read("a/one.txt")
            with scratch_objects(fx.root):
                with scratch_objects(fx.root):
                    written = git(fx.root, "commit-tree", git(fx.root, "write-tree").decode().strip(), "-p", first,
                                  "-m", "scratch", env=FIXTURE_COMMIT_ENV).decode().strip()
                (fx.root / "scratch.txt").write_text("scratch\n", encoding="utf-8")
                blob = git(fx.root, "hash-object", "-w", "scratch.txt").decode().strip()
                (fx.root / "scratch.txt").unlink()
                inside = GitTree(fx.root, written)
                # Red if a scope's object is not read inside the scope, through git or a reader.
                expect("a scope reads the objects it wrote and the repository's",
                       inside.text("a/one.txt") == "2\n" and inside.entries.keys() == t2.entries.keys()
                       and git(fx.root, "cat-file", "-p", blob) == b"scratch\n", inside.entries)
            # Red if a scope writes into the repository's object store or leaves its objects readable.
            expect("a scope leaves the repository's objects as they were", loose() == before, (loose(), before))
            gone = True
            for oid in (written, blob):
                try:
                    git(fx.root, "cat-file", "-e", oid)
                    gone = False
                except GitError:
                    pass
            expect("an object written in a scope is gone after it", gone and not in_scratch(fx.root))
            expect("a reader is the repository's again after the scope", t1.text("a/one.txt") == "1\n")
            home = git(fx.root, "rev-parse", "--path-format=absolute", "--git-path", "objects").decode().strip()
            met = ""
            try:
                with scratch_objects(fx.root):
                    met = scope_env(fx.root)["GIT_OBJECT_DIRECTORY"]
                    raise KeyError("ended inside the scope")
            except KeyError:
                pass
            # Red if a scope's directory is not git's quarantine of the repository's own objects, or
            # outlives a scope an exception ended.
            expect("a scope writes in a quarantine of the repository's objects, gone after an exception",
                   Path(met).parent == Path(home) and Path(met).name.startswith(SCRATCH_PREFIX)
                   and not Path(met).exists() and not in_scratch(fx.root) and scope_env(fx.root) == {}, met)
            env = object_dirs_env("/w", ["/a", "/b"])
            # Red if the alternates of a scope's environment lose their order.
            expect("a scope's environment names where git writes and what it reads after, in order",
                   env["GIT_OBJECT_DIRECTORY"] == "/w" and env_alternates(env) == ["/a", "/b"]
                   and env_alternates({}) == [], env)
            before = loose()
            door = [sys.executable, "-I", str(Path(__file__).resolve().with_name("git_scratch.py")), str(fx.root)]
            ran = subprocess.run([*door, "--", "git", "-C", str(fx.root), "hash-object", "-w", "--stdin"],
                                 input=b"through the door\n", env=clean_env(), capture_output=True, check=False)
            failed = subprocess.run([*door, "--", "git", "-C", str(fx.root), "cat-file", "-e", "0" * 40],
                                    env=clean_env(), capture_output=True, check=False)
            wrong = [subprocess.run([*door, *args], env=clean_env(), capture_output=True, check=False).returncode
                     for args in ([], ["--"], ["true", "true"])]
            # Red if a call that names no command after `--` runs something or passes.
            expect("git_scratch.py refuses a call that names no command", wrong == [2, 2, 2], wrong)
            # Red if a shell's write through git_scratch.py reaches the repository, or its status is lost.
            expect("git_scratch.py runs a command in a scope of its own and gives back its status",
                   ran.returncode == 0 and len(ran.stdout.strip()) == 40 and loose() == before
                   and failed.returncode not in (0, 2) and not any(Path(home).glob(SCRATCH_PREFIX + "*")),
                   (ran, failed.returncode, loose(), before))
    finally:
        if saved is None:
            os.environ.pop("GIT_DIR", None)
        else:
            os.environ["GIT_DIR"] = saved
    # Red if a fork keeps the process's reader open: the reader would outlive the process that
    # started it for as long as any fork of that one runs.
    if hasattr(os, "fork"):
        with Fixture() as fx:
            fx.commit({"a.txt": "a\n"})
            reader = _cat_file(fx.root)
            fork = os.fork()
            if fork == 0:
                try:
                    time.sleep(60)
                finally:
                    os._exit(0)
            assert reader.proc.stdin is not None
            try:
                reader.proc.stdin.close()
                try:
                    ended = reader.proc.wait(timeout=20) == 0
                except subprocess.TimeoutExpired:
                    ended = False
            finally:
                os.kill(fork, signal.SIGKILL)
                os.waitpid(fork, 0)
        expect("a reader ends with the process that started it, whatever forks of that one run", ended)
    # A guarded tree: a reader is refused what its declaration does not name, and a recording
    # guard keeps it instead. Red if a read, a glob or a listing outside the declaration passes, if
    # a declared one is refused, or if the guard outlives its scope.
    decl = Declaration(("crates/**", "**/Cargo.toml", "lanes.toml"), ("docs/*.md",))
    covered = [decl.covers(p) for p in ("crates/a/*.rs", "vendor/**/Cargo.toml", "docs/*.md", "lanes.toml",
                                         "docs/**", "vendor/**/Cargo.*", "**")]
    expect("a declaration covers a pattern only where every path it matches is declared",
           covered == [True, True, True, True, False, False, False], covered)
    expect("presence alone does not declare the bytes", decl.lists("docs/a.md") and not decl.reads("docs/a.md"))
    held = MemoryTree({"crates/a/x.rs": "x\n", "docs/a.md": "a\n", "Cargo.toml": "[workspace]\n"})
    refused = []
    with guarded(held.tree, decl):
        ok = (held.text("crates/a/x.rs"), held.read("Cargo.toml"), held.glob("crates/**"), held.under("crates"))
        for ask in (lambda: held.read("docs/a.md"), lambda: held.glob("docs/**"), lambda: held.under(""),
                    lambda: held.text("README.md")):
            try:
                ask()
                refused.append(False)
            except Undeclared:
                refused.append(True)
    expect("a guarded reader reads what it declares and is refused the rest",
           ok == ("x\n", b"[workspace]\n", ["crates/a/x.rs"], ["crates/a/x.rs"]) and refused == [True] * 4,
           (ok, refused))
    with guarded(held.tree, Declaration(()), record=True) as guard:
        answers = (held.text("docs/a.md"), held.glob("crates/*"), held.under("docs"))
    expect("a recording guard keeps what was asked outside the declaration and refuses nothing",
           answers[0] == "a\n" and guard.asked == {"read": {"docs/a.md"}, "glob": {"crates/*"}, "under": {"docs"}},
           guard.asked)
    expect("a tree is unguarded after its scope", held.read("docs/a.md") == b"a\n" and not _GUARDS)
    # What a reading asks a guard is among its probes, guarded or not, kept where every path is
    # asked too, moved by no tree, and asked of the guard again when the reading is taken again.
    # Red if a read, glob or listing is left out, a gathered name drops it, a tree that adds a path
    # moves it, a name kept no more is read as asking nothing, or `ask_again` misses the guard.
    with recording() as heard:
        held.text("docs/a.md")
        held.glob("crates/*")
        held.under("")
    said = asked_of(gather(heard))
    grown = MemoryTree({"crates/a/x.rs": "x\n", "docs/a.md": "a\n", "docs/b.md": "b\n", "Cargo.toml": "[workspace]\n"})
    with guarded(held.tree, Declaration(()), record=True) as again:
        heard_again = ask_again(held, gather(heard))
    expect("what a reading asked its guard is kept with its probes and asked again",
           said == {("read", "docs/a.md"), ("glob", "crates/*"), ("under", "")} and ALL in heard
           and not Shift(held, grown, ["docs/b.md"]).moves({(ASKED, _questions_name(heard))})
           and asked_of("0" * 32) is None and asked_of("") == set()
           and again.asked == {"read": {"docs/a.md"}, "glob": {"crates/*"}, "under": {""}} and heard_again
           and ask_again(held, "0" * 32) is False, (said, again.asked))
    # What a reading asked its guard is kept once a store keeps it, by a name its probes hold in
    # place of the paths; a guard hears a name once; this process holds no copy of either. Red if
    # two readings that asked alike keep two documents or two names, a probes document holds a
    # question or a path, a guard is asked a name it heard, or the questions stay in memory.
    with tempfile.TemporaryDirectory(prefix="wz-git-tree-questions-") as kept_dir:
        globals()["PROBES_STORE"] = _store().bounded(Path(kept_dir) / "probes", "probes")
        held_in_memory = (dict(_QUESTIONS), dict(_ASKED))
        try:
            twice = []
            for _ in range(2):
                with recording() as alike:
                    with recording():
                        held.text("docs/a.md")
                    held.under("docs")
                twice.append(gather(alike))
            docs = [json.loads(p.read_text(encoding="utf-8")) for p in sorted(Path(kept_dir).rglob("*.json"))]
            question_docs = [d for d in docs if "questions" in d]
            probe_docs = [d for d in docs if "marks" in d]
            told: list[tuple[str, str]] = []
            with guarded(held.tree, Declaration(()), record=True) as counted:
                plain_ask = counted.ask
                counted.ask = lambda kind, what: (told.append((kind, what)), plain_ask(kind, what))[1]
                heard_first = ask_again(held, twice[0])
                told_first = list(told)
                heard_second = ask_again(held, twice[1])
            expect("questions asked alike are kept once, by a name the probes hold, heard once, held in no memory",
                   twice[0] == twice[1] and len(probe_docs) == 1 and len(question_docs) == 2
                   and all(set(d) == {"marks", "rest", "of", "asked"} and len(d["asked"]) == 32
                           and "docs/" not in json.dumps(d["rest"]) + json.dumps(d["of"]) for d in probe_docs)
                   and heard_first and heard_second and sorted(told_first) == [("read", "docs/a.md"), ("under", "docs")]
                   and told == told_first and (_QUESTIONS, _ASKED) == held_in_memory and "_ASKED_OF" not in globals(),
                   (twice, docs, told))
            # Red if keeping again what another process kept within the day writes to its record.
            kept_doc = _asked_file(twice[0])
            os.utime(kept_doc, (kept_doc.stat().st_mtime - 3600,) * 2)
            hour_old = kept_doc.stat().st_mtime_ns
            _KEPT.discard(twice[0])
            again_kept = gather(alike)
            expect("a document kept within the day is not written to when it is kept again",
                   again_kept == twice[0] and kept_doc.stat().st_mtime_ns == hour_old)
        finally:
            globals()["PROBES_STORE"] = None

    # Red if a kept scope writes into the repository, loses its objects when it ends, or keeps what
    # a scratch scope inside it made.
    with Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-git-tree-beside-") as side:
        fx.commit({"a.txt": "a\n"})

        def stored(oid: str) -> bool:
            return (Path(side) / oid[:2] / oid[2:]).exists()

        def put(data: bytes) -> str:
            return subprocess.run(["git", "-C", str(fx.root), "hash-object", "-w", "--stdin"], input=data,
                                  env=repo_env(fx.root), capture_output=True, check=True).stdout.decode().strip()

        with objects_beside(fx.root, Path(side)):
            kept_oid = put(b"kept\n")
            with scratch_objects(fx.root):
                passing = put(b"passing\n")
                seen = (git(fx.root, "cat-file", "-p", kept_oid), stored(passing))
            back = git(fx.root, "cat-file", "-p", kept_oid)
        in_repo = subprocess.run(["git", "-C", str(fx.root), "cat-file", "-e", kept_oid], env=clean_env(),
                                 capture_output=True, check=False).returncode == 0
        expect("a kept scope keeps its objects beside the repository, and a scratch scope inside it apart",
               seen == (b"kept\n", False) and back == b"kept\n" and stored(kept_oid) and not stored(passing)
               and not in_repo and not _SCRATCH and not _BESIDE, (seen, stored(kept_oid), in_repo))
    # Red if a work tree of links loses the checkout's attributes (git reads no linked
    # .gitattributes at the root), links the git directory, or names a file other than the checkout's.
    with Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-git-tree-links-") as side:
        fx.commit({".gitattributes": "k.txt merge=fx-kept\n", "k.txt": "k\n", "d/e.txt": "e\n"})
        tree = Path(side, "tree")
        links_beside(fx.root, tree)
        names = sorted(p.name for p in tree.iterdir())
        said = subprocess.run(["git", "check-attr", "merge", "k.txt"], cwd=tree, capture_output=True, text=True,
                              env={**clean_env(), "GIT_DIR": str(fx.root / ".git"), "GIT_WORK_TREE": str(tree)},
                              check=False).stdout
        expect("a work tree of links holds the checkout's entries but its git directory, and its attributes",
               names == [".gitattributes", "d", "k.txt"] and not (tree / ".gitattributes").is_symlink()
               and (tree / "k.txt").resolve() == (fx.root / "k.txt").resolve()
               and (tree / "d" / "e.txt").read_text(encoding="utf-8") == "e\n" and said.endswith("merge: fx-kept\n"),
               (names, said))
    # Red if a checkout of a commit is made of another's files, if what is written in it lands in the clone, or if
    # a submodule the clone holds the files of is left empty.
    with Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-git-tree-apart-") as side:
        first = fx.commit({"a.txt": "one\n", "gone.txt": "g\n"}, {"vendor/held": "1" * 40, "vendor/bare": "2" * 40})
        (fx.root / "vendor" / "held").mkdir(parents=True)
        (fx.root / "vendor" / "held" / "x.h").write_text("x\n", encoding="utf-8")
        second = fx.commit({"a.txt": "two\n", "gone.txt": None})
        apart = Path(side, "at")
        checkout_apart(fx.root, first, apart)
        read = {p: (apart / p).read_text(encoding="utf-8") for p in ("a.txt", "gone.txt", "vendor/held/x.h")}
        heads = [git(at, "rev-parse", "HEAD").decode().strip() for at in (apart, fx.root)]
        made = git(apart, "commit-tree", f"{first}^{{tree}}", "-m", "m", env=FIXTURE_COMMIT_ENV).decode().strip()
        in_repo = subprocess.run(["git", "-C", str(fx.root), "cat-file", "-e", made], env=clean_env(),
                                 capture_output=True, check=False).returncode == 0
        expect("a checkout apart holds its commit's files, the clone's submodules, and what is written in it",
               read == {"a.txt": "one\n", "gone.txt": "g\n", "vendor/held/x.h": "x\n"} and heads == [first, second]
               and not in_repo and not any((apart / "vendor" / "bare").iterdir()), (read, heads, in_repo))
    # Red if what is made to be removed is made where WZ_PASSING_DIR does not say, one that grew large goes
    # unsaid, an error of its own reader is hidden by that, or it stays after either.
    with tempfile.TemporaryDirectory(prefix="wz-git-tree-passing-") as side:
        most, before = PASSING_MOST, os.environ.get(PASSING_ENV)
        os.environ[PASSING_ENV] = side
        globals()["PASSING_MOST"] = 4
        said = []
        try:
            for text, error in (("four", None), ("fives", None), ("fives", KeyError("own"))):
                try:
                    with PassingDir("wz-one-") as one:
                        Path(one, "a.txt").write_text(text, encoding="utf-8")
                        said.append(Path(one).parent == Path(side))
                        if error is not None:
                            raise error
                    said.append("small")
                except (ValueError, KeyError) as raised:
                    said.append(type(raised).__name__)
        finally:
            globals()["PASSING_MOST"] = most
            os.environ.pop(PASSING_ENV)
            if before is not None:
                os.environ[PASSING_ENV] = before
        expect("a passing directory is where it is named, says that it grew large, and goes",
               said == [True, "small", True, "ValueError", True, "KeyError"] and not any(Path(side).iterdir()), said)
        # Red if what a killed process left stays, or what another holds now goes with it.
        for name, made in (("left", 1), ("held", 3)):
            Path(side, name).mkdir()
            Path(side, name, "a.txt").write_text("a\n", encoding="utf-8")
            os.utime(Path(side, name), (made, made))
        _passed(Path(side), 2)
        expect("what a killed process left in memory goes once it is old", os.listdir(side) == ["held"],
               os.listdir(side))
    # Red if a file a child of the scope makes is made elsewhere, or the scope's place outlives it.
    outside = (tempfile.gettempdir(), os.environ.get("TMPDIR"))
    with temporaries_passing("wz-scope-"):
        inside = tempfile.gettempdir()
        with tempfile.NamedTemporaryFile() as own:
            made = [own.name, subprocess.run(["mktemp", "-u"], capture_output=True, text=True, check=True).stdout]
    expect("every temporary of a scope is in its one passing directory",
           inside != outside[0] and all(Path(m).parent == Path(inside) for m in made) and not Path(inside).exists()
           and (tempfile.gettempdir(), os.environ.get("TMPDIR")) == outside, (inside, made, outside))
    place = _passing_place()
    expect("the place in memory is this user's alone",
           place is None or bool(os.environ.get(PASSING_ENV)) or place.stat().st_mode & 0o077 == 0, place)
    _scope_selftest(expect)
    print(f"git_tree selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv[:1] == ["--check"] and len(argv) <= 2:
        root = Path(__file__).resolve().parents[2]
        return scope_check(GitTree(root, argv[1]) if len(argv) == 2 else WorkTree(root))
    print("usage: git_tree.py --selftest | --check [<rev>]", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
