#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a generated file under out/** whose sources moved is named
without running SCE.

## The defect

Layer B2 regenerates out/** with the pinned SCE and fails when the committed tree differs. It runs
as a lane, after a landing, so a commit that changes a document a generated file is made of and
does not regenerate passes every local check. MEASURED 2026-12-10: four commits added switches to
the session core's feature model (sources/features/wz-session-core.scxml), which three statecharts
import, none of them regenerated, and the nightly B2 lane named the three files a day later.

## What is checked

Every tracked file under out/** that opens with SCE's drift header (§synth-6.2.6) states the
digest of its input closure (SCE ADR 0094) as source-hash. This gate recomputes that digest from
the tree it is given, by the rule of the pinned SCE, and names every file whose header no longer
matches:

- the closure is the seed document and every file its generation reads, transitively
  (sce-build/src/import_closure.rs, reads): each sce:import, each invoke of a standard statechart,
  each sce:element-type of the root, a standard document resolved in SCE's library (stdlib/ of the
  pinned checkout, which sce-build embeds) and any other src beside the document naming it; a
  reference that names no document reads nothing;
- each member is keyed by its path relative to the seed's directory, a standard document by its
  sce:std/ name, and the digest is sha256 over (length as u64 LE, key, sha256 of the raw bytes) in
  std::path::Path order (sce-build/src/forge/drift.rs InputClosure, generator_witness.rs
  hash_btreemap). A file made of several documents (the bodies the codecs of a set share) states each
  in a source: line, all keyed from the deepest directory that holds them, and a deployment's file
  folds its deploy input beside them, which its own first line names;
- the seed is the document the header's From: line names; a header without one (forge kinds) is
  matched against every directory from which the source: lines name tracked documents, and passes
  when one of them gives its digest.

A form the rule reads that this gate does not model (xi:include, sce:use, a child document an
invoke starts by its file, sce:candidates, sce:migration, a host handle, an import of a link, a
recorded origin, a symbolic link) is refused as unjudged rather than guessed: teach
the gate the form from SCE's own reader when a document first uses it. A closure that reaches the
standard library when the pinned SCE checkout's objects are absent is reported and not judged.

## Where a stale file is refused

On main, where Layer C0 checks HEAD. A commit of a branch may leave one behind (`--owed`, the
pre-commit hook): the landing queue derives out/** on the candidate (`[actions.regen-codegen]` of
bx.toml), so a branch commits the sources alone, and two branches that each edit a document one
file is made of do not meet in that file's source-hash line. The file is named then, with the
command that writes it, and refuses nothing. One that cannot be judged is refused in either.

## What this does not claim

- That the generated text is what SCE would write: only that its header still describes its
  inputs. A template or generator change at a pin move is Layer B2's to see.
- The digest's options wz does not pass (limits, a platform class, an include path, an input
  root): a file generated with one is reported stale.

    python3 scripts/lib/out_source_hash_gate.py --check          HEAD
    python3 scripts/lib/out_source_hash_gate.py --check : --owed the index (the pre-commit hook)
    python3 scripts/lib/out_source_hash_gate.py --check <rev>    a commit
    python3 scripts/lib/out_source_hash_gate.py --selftest
"""

from __future__ import annotations

import contextlib
import hashlib
import io
import os
import posixpath
import re
import subprocess
import sys
import xml.etree.ElementTree as ET
from collections import deque
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import git_tree  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
PROG = "out_source_hash_gate"

BANNER = "SCE-GENERATED — DO NOT EDIT"
STD = "sce:std/"
SCE_NS = "http://sce.dev/ext"
SCXML_NS = "http://www.w3.org/2005/07/scxml"
#: The submodule the standard library and SCE's own documents are read from.
SCE_SUBMODULE = "vendor/sce"
STDLIB_DIR = "stdlib/"
OUT = "out/"
#: How far into a generated file the From: line is looked for.
FROM_LINES = 120
#: The key a closure folds a deploy input under, whatever its path (drift.rs, read_deploy).
DEPLOY_KEY = "deploy.yaml"
#: The line by which a deployment's file names its deploy input
#: (tools/codegen/templates/forge/rust/deployment.rs.jinja2).
DEPLOYMENT = re.compile(r"// SCE Forge: Auto-generated deployment `\w+` from (\S+)")


class Unjudged(Exception):
    """A closure this gate cannot compute faithfully; the reason names the document and the form."""


class Unreadable(Exception):
    """The objects a closure needs are not in this clone."""


# ── the fold (drift.rs, generator_witness.rs) ───────────────────────────────


def path_order(key: str) -> list[tuple[int, bytes]]:
    """std::path::Path order: component by component, a parent component before any name."""
    parts: list[tuple[int, bytes]] = []
    for part in key.split("/"):
        if part in ("", "."):
            continue
        parts.append((0, b"") if part == ".." else (1, part.encode("utf-8")))
    return parts


def fold(entries: dict[str, bytes]) -> str:
    """hash_btreemap: (length as u64 LE, key, member digest) per entry, in key order."""
    hasher = hashlib.sha256()
    for key in sorted(entries, key=path_order):
        raw = key.encode("utf-8")
        hasher.update(len(raw).to_bytes(8, "little"))
        hasher.update(raw)
        hasher.update(entries[key])
    return hasher.hexdigest()


# ── what a tree holds ──────────────────────────────────────────────────────


def _git(args: list[str], cwd: Path, git_dir: str | None = None,
         env: dict[str, str] | None = None) -> bytes:
    cmd = ["git"] + (["--git-dir", git_dir] if git_dir else []) + args
    done = subprocess.run(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    if done.returncode != 0:
        raise Unreadable(f"git {' '.join(args)}: {done.stderr.decode('utf-8', 'replace').strip()}")
    return done.stdout


class _Batch:
    """One git cat-file --batch process, read blob by blob."""

    def __init__(self, cwd: Path, git_dir: str | None) -> None:
        cmd = ["git"] + (["--git-dir", git_dir] if git_dir else []) + ["cat-file", "--batch"]
        self.proc = subprocess.Popen(cmd, cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def blob(self, sha: str) -> bytes:
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write(sha.encode() + b"\n")
        self.proc.stdin.flush()
        head = self.proc.stdout.readline().split()
        if len(head) != 3:
            raise Unreadable(f"object {sha} is not in this clone")
        data = self.proc.stdout.read(int(head[2]))
        self.proc.stdout.read(1)
        return data

    def close(self) -> None:
        if self.proc.stdin:
            self.proc.stdin.close()
        self.proc.wait()


def _parse_listing(raw: bytes, index: bool) -> dict[str, tuple[str, str]]:
    """path -> (mode, object) from ls-files -s -z (index) or ls-tree -r -z (a commit)."""
    found: dict[str, tuple[str, str]] = {}
    for record in raw.split(b"\0"):
        if not record:
            continue
        meta, _, path = record.partition(b"\t")
        fields = meta.decode().split()
        mode, sha = (fields[0], fields[1]) if index else (fields[0], fields[2])
        if index and fields[2] != "0":
            continue
        found[path.decode("utf-8", "surrogateescape")] = (mode, sha)
    return found


class GitTree:
    """The files of the index (spec ':') or of a commit, and of the SCE submodule it pins."""

    def __init__(self, root: Path, spec: str) -> None:
        self.root = root
        index = spec == ":"
        raw = _git(["ls-files", "-s", "-z"] if index else ["ls-tree", "-r", "-z", "--full-tree", spec], root)
        self.entries = _parse_listing(raw, index)
        self.batch = _Batch(root, None)
        self.sub: dict[str, tuple[str, str]] | None = None
        self.sub_batch: _Batch | None = None
        self.sub_error: str | None = None

    def paths(self) -> list[str]:
        return sorted(p for p, (mode, _) in self.entries.items() if mode != "160000")

    def _submodule(self) -> dict[str, tuple[str, str]]:
        if self.sub is not None:
            return self.sub
        if self.sub_error is not None:
            raise Unreadable(self.sub_error)
        link = self.entries.get(SCE_SUBMODULE)
        try:
            if link is None or link[0] != "160000":
                raise Unreadable(f"{SCE_SUBMODULE} is not a submodule of this tree")
            git_dir = self._submodule_git_dir(link[1])
            listing = _parse_listing(_git(["ls-tree", "-r", "-z", link[1]], self.root, git_dir), False)
        except Unreadable as e:
            self.sub_error = f"the pinned SCE checkout cannot be read ({e})"
            raise Unreadable(self.sub_error) from None
        self.sub = listing
        self.sub_batch = _Batch(self.root, git_dir)
        return listing

    def _submodule_git_dir(self, commit: str) -> str:
        candidates: list[str] = []
        if (self.root / SCE_SUBMODULE / ".git").exists():
            # A commit hook in a linked worktree inherits a GIT_DIR that names the worktree's own
            # repository, which rev-parse would answer with in place of the submodule's.
            own = _git(["rev-parse", "--absolute-git-dir"], self.root / SCE_SUBMODULE,
                       env=git_tree.clean_env())
            candidates.append(own.decode().strip())
        common = _git(["rev-parse", "--git-common-dir"], self.root).decode().strip()
        candidates.append(str((self.root / common / "modules" / SCE_SUBMODULE).resolve()))
        for git_dir in candidates:
            probe = subprocess.run(["git", "--git-dir", git_dir, "cat-file", "-e", commit + "^{commit}"],
                                   cwd=self.root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                   check=False)
            if probe.returncode == 0:
                return git_dir
        raise Unreadable(f"no repository here holds commit {commit}")

    def read(self, path: str) -> bytes | None:
        """The bytes of a tracked file, None when the tree holds no file there."""
        entry = self.entries.get(path)
        if entry is not None:
            if entry[0] == "120000":
                raise Unjudged(f"{path} is a symbolic link, which SCE reads through")
            return None if entry[0] == "160000" else self.batch.blob(entry[1])
        prefix = SCE_SUBMODULE + "/"
        if not path.startswith(prefix):
            return None
        sub = self._submodule().get(path[len(prefix):])
        if sub is None:
            return None
        if sub[0] == "120000":
            raise Unjudged(f"{path} is a symbolic link, which SCE reads through")
        assert self.sub_batch is not None
        return self.sub_batch.blob(sub[1])

    def submodule_paths(self) -> list[str]:
        return sorted(SCE_SUBMODULE + "/" + p for p, (mode, _) in self._submodule().items()
                      if mode != "160000")

    def close(self) -> None:
        self.batch.close()
        if self.sub_batch is not None:
            self.sub_batch.close()


class MemTree:
    """A tree held in memory, for the self-test: the same reads as GitTree."""

    def __init__(self, files: dict[str, bytes], sce: dict[str, bytes] | None = None) -> None:
        self.files = files
        self.sce = sce

    def paths(self) -> list[str]:
        return sorted(self.files)

    def read(self, path: str) -> bytes | None:
        if path in self.files:
            return self.files[path]
        prefix = SCE_SUBMODULE + "/"
        if not path.startswith(prefix):
            return None
        if self.sce is None:
            raise Unreadable("the pinned SCE checkout cannot be read (none in this test)")
        return self.sce.get(path[len(prefix):])

    def submodule_paths(self) -> list[str]:
        if self.sce is None:
            raise Unreadable("the pinned SCE checkout cannot be read (none in this test)")
        return sorted(SCE_SUBMODULE + "/" + p for p in self.sce)

    def close(self) -> None:
        pass


# ── the closure (import_closure.rs reads, drift.rs InputClosure) ─────────────


def _std_name(path: str) -> str | None:
    """stdlib folded_name: the library-relative name, None when it leaves the library."""
    if not path.startswith(STD):
        return None
    relative = path[len(STD):]
    if relative.startswith("/"):
        return None
    parts: list[str] = []
    for part in relative.split("/"):
        if part in ("", "."):
            continue
        if part == "..":
            if not parts:
                return None
            parts.pop()
        else:
            parts.append(part)
    return "/".join(parts)


def _std_read(tree, path: str) -> bytes | None:
    name = _std_name(path)
    if name is None:
        return None
    return tree.read(SCE_SUBMODULE + "/" + STDLIB_DIR + name)


def _identity(path: str) -> str:
    name = _std_name(path)
    if name is not None:
        return STD + name
    return posixpath.normpath(path)


def _resolve(base: str, src: str) -> str:
    if src.startswith(STD):
        return src
    return posixpath.join(base, src) if base else src


def _parent(document: str) -> str:
    return posixpath.dirname(document.rstrip("/"))


def _split(tag) -> tuple[str | None, str]:
    if not isinstance(tag, str):
        return None, ""
    if tag.startswith("{"):
        ns, _, local = tag[1:].partition("}")
        return ns, local
    return None, tag


def _parse(content: bytes):
    """The document's root element, None when it does not read as UTF-8 XML (its own run reports why)."""
    try:
        content.decode("utf-8")
        return ET.fromstring(content)
    except (UnicodeDecodeError, ET.ParseError):
        return None


def _references(root, document: str) -> list[tuple[str, str]]:
    """(how, src) of every reference the closure follows, refusing what it does not model."""
    found: list[tuple[str, str]] = []
    for node in root.iter():
        ns, local = _split(node.tag)
        if local == "include" or (ns == SCE_NS and local == "use"):
            raise Unjudged(f"{document} expands <{local}>, whose fragments this gate does not read")
        if ns == SCE_NS and local == "import":
            src = node.get("src")
            if src is not None:
                found.append(("import", src))
        elif ns == SCXML_NS and local == "invoke":
            if any(_split(name)[1] == "candidates" for name in node.attrib):
                raise Unjudged(f"{document} names invoke candidates, which this gate does not follow")
            src = node.get("src")
            if src and src.startswith(STD):
                found.append(("import", src))
            elif src:
                raise Unjudged(f"{document} starts a child by its src, which this gate does not follow")
    for node in list(root):
        ns, local = _split(node.tag)
        if ns != SCE_NS:
            continue
        if local in ("host-handle", "migration"):
            raise Unjudged(f"{document} declares sce:{local}, whose reads this gate does not model")
        if local == "import" and node.get("kind") == "link":
            raise Unjudged(f"{document} imports a link, whose derived imports this gate does not model")
        if local == "element-type":
            element = (node.text or "").strip()
            if element:
                found.append(("import", element + ".scxml"))
    return found


def _read_of(tree, base: str, src: str) -> str | None:
    path = _resolve(base, src)
    if path.startswith(STD):
        return _identity(path) if _std_read(tree, path) is not None else None
    folded = posixpath.normpath(path)
    return folded if tree.read(folded) is not None else None


def _load(tree, document: str) -> bytes | None:
    return _std_read(tree, document) if document.startswith(STD) else tree.read(posixpath.normpath(document))


def files_read(tree, seeds: list[str]) -> list[str]:
    """Every document the generation of seeds reads, the seeds first, each once."""
    pending: deque[str] = deque(seeds)
    walked: set[str] = set()
    found: list[str] = []
    while pending:
        document = pending.popleft()
        identity = _identity(document)
        if identity in walked:
            continue
        walked.add(identity)
        found.append(document)
        content = _load(tree, document)
        if content is None:
            continue
        root = _parse(content)
        if root is None:
            continue
        base = _parent(document)
        for _, src in _references(root, document):
            following = _read_of(tree, base, src)
            if following is not None:
                pending.append(following)
    return found


def closure(tree, seeds: list[str], anchor: str, deploy: str | None = None) -> tuple[str, list[str]]:
    """The source-hash of a file generated from the documents 'seeds', keyed from the directory
    'anchor', and from the deploy input 'deploy' where it has one, and the members it folds."""
    seeds = [posixpath.normpath(seed) for seed in seeds]
    for seed in seeds:
        content = tree.read(seed)
        if content is None:
            raise Unjudged(f"{seed} is not in the tree")
        if b"<?sce-origin" in content:
            raise Unjudged(f"{seed} records the document it came from, which this gate does not follow")
    entries: dict[str, bytes] = {}
    members: list[str] = []
    if deploy is not None:
        data = tree.read(posixpath.normpath(deploy))
        if data is None:
            raise Unjudged(f"{deploy}, the deploy input it names, is not in the tree")
        entries[DEPLOY_KEY] = hashlib.sha256(data).digest()
        members.append(deploy)
    for member in files_read(tree, seeds):
        if member.startswith(STD):
            data = _std_read(tree, member)
            key = _identity(member)
            if data is None or key in entries:
                continue
        else:
            real = posixpath.normpath(member)
            data = tree.read(real)
            key = posixpath.relpath(real, anchor or ".")
            if data is None or key in entries:
                continue
            member = real
        entries[key] = hashlib.sha256(data).digest()
        members.append(member)
    return fold(entries), members


# ── the header ─────────────────────────────────────────────────────────────


class Header(NamedTuple):
    """What a generated file says of what it is made of."""

    digest: str
    sources: list[str]      # the documents, keyed from the deepest directory that holds them all
    origin: str | None      # the document's path, where the file is of one kind that states it
    deploy: str | None      # the deploy input of a deployment's file, which no source line names


def header_of(text: str) -> Header | None:
    """The header of a file that opens with SCE's banner, else None."""
    lines = text.split("\n")
    prefix = next((p for p in ("// ", "# ") if lines and lines[0] == p + BANNER), None)
    if prefix is None:
        return None
    digest = ""
    sources: list[str] = []
    for line in lines[1:]:
        if not line.startswith(prefix):
            break
        key, sep, value = line[len(prefix):].partition(": ")
        if not sep:
            break
        if key == "source-hash":
            digest = value.strip()
        elif key == "source":
            sources.append(value.strip())
        else:
            break
    origin = None
    deploy = None
    # The lines after the header's own, one of which each source has.
    for line in lines[:FROM_LINES + len(sources)]:
        if origin is None and line.startswith(prefix + "From: "):
            origin = line[len(prefix) + len("From: "):].strip()
        made = DEPLOYMENT.fullmatch(line)
        if deploy is None and made is not None:
            deploy = made.group(1)
    return Header(digest, sources, origin, deploy)


def by_name(paths: list[str]) -> dict[str, list[str]]:
    """The files of 'paths' by the name each has in its directory."""
    named: dict[str, list[str]] = {}
    for path in paths:
        named.setdefault(posixpath.basename(path), []).append(path)
    return named


def anchors(named: dict[str, list[str]], sources: list[str]) -> list[str]:
    """The directories from which every one of 'sources' names a file of 'named'."""
    def held(path: str) -> bool:
        return path in named.get(posixpath.basename(path), [])

    first = sources[0]
    found = [path[:-len(first)].rstrip("/") for path in named.get(posixpath.basename(first), [])
             if path == first or path.endswith("/" + first)]
    return [at for at in found if all(held(posixpath.join(at, source)) for source in sources)]


# ── the verdict ────────────────────────────────────────────────────────────


def _named(sources: list[str]) -> str:
    return sources[0] if len(sources) == 1 else f"{sources[0]} and the {len(sources) - 1} beside it"


def judge(tree) -> tuple[list[str], list[str], list[str], int]:
    """(stale findings, unjudged findings, stale files, files read) over every headed file of out/."""
    stale: list[str] = []
    unjudged: list[str] = []
    stale_files: list[str] = []
    checked = 0
    paths = tree.paths()
    tracked = by_name(paths)
    for path in paths:
        if not path.startswith(OUT):
            continue
        data = tree.read(path)
        header = header_of(data.decode("utf-8", "replace")) if data is not None else None
        if header is None:
            continue
        checked += 1
        digest, sources, origin, deploy = header
        try:
            if not sources or not digest:
                raise Unjudged(f"its header names {len(sources)} sources and "
                               f"{'a' if digest else 'no'} source-hash")
            if origin is not None and len(sources) == 1:
                seeds = [(origin, [origin], _parent(posixpath.normpath(origin)))]
            else:
                held = anchors(tracked, sources) or anchors(by_name(tree.submodule_paths()), sources)
                if not held:
                    raise Unjudged(f"no directory of the tree holds {_named(sources)}")
                seeds = [(posixpath.join(at, _named(sources)), [posixpath.join(at, s) for s in sources], at)
                         for at in held]
            results = [(said, *closure(tree, of, at, deploy)) for said, of, at in seeds]
        except Unjudged as e:
            unjudged.append(f"{path}: not judged: {e}")
            continue
        except Unreadable as e:
            unjudged.append(f"{path}: not judged: {e}")
            continue
        if any(now == digest for _, now, _ in results):
            continue
        stale_files.append(path)
        for seed, now, members in results:
            stale.append(f"{path}: its header says source-hash {digest[:16]}..., the closure of {seed} "
                         f"is {now[:16]}... now (it reads {', '.join(members)})")
    return stale, unjudged, stale_files, checked


def run_check(tree, owed: bool = False) -> int:
    """Whether every generated file of 'tree' describes its sources, as an exit status; one that
    does not is said and passes where the landing writes it ('owed')."""
    try:
        stale, unjudged, stale_files, checked = judge(tree)
    finally:
        tree.close()
    if checked == 0:
        print(f"{PROG}: FAIL: no file under {OUT} carries SCE's drift header; the gate lost its subject",
              file=sys.stderr)
        return 1
    for line in stale + unjudged:
        print(f"{PROG}: {line}", file=sys.stderr)
    if stale_files and owed and not unjudged:
        print(f"{PROG}: {len(stale_files)} of {checked} generated files are written again by the landing: "
              f"{', '.join(stale_files)}", file=sys.stderr)
        print("  bx --actions -- regen-codegen writes them here now, and says whether the generator takes the documents",
              file=sys.stderr)
        return 0
    if stale_files and not owed:
        print(f"{PROG}: FAIL: regen needed for {len(stale_files)} of {checked} generated files: "
              f"{', '.join(stale_files)}", file=sys.stderr)
        print("  run scripts/regen-codegen.sh (bx --actions -- regen-codegen) and stage out/**",
              file=sys.stderr)
        return 1
    if unjudged:
        print(f"{PROG}: FAIL: {len(unjudged)} of {checked} generated files could not be judged",
              file=sys.stderr)
        return 1
    print(f"{PROG}: OK: {checked} generated files hold the source-hash of their sources")
    return 0


# ── self-test ──────────────────────────────────────────────────────────────


def _header(digest: str, source: str | list[str], origin: str | None) -> bytes:
    named = "".join(f"// source: {one}\n" for one in ([source] if isinstance(source, str) else source))
    text = f"// {BANNER}\n// source-hash: {digest}\n{named}\n"
    if origin:
        text += f"// From: {origin}\n"
    return (text + "pub fn x() {}\n").encode()


_MODEL = b'<scxml xmlns:sce="http://sce.dev/ext" sce:kind="feature-model"><sce:feature name="a"/></scxml>'
_CHART = (b'<scxml xmlns="http://www.w3.org/2005/07/scxml" xmlns:sce="http://sce.dev/ext" name="m">'
          b'<sce:import kind="feature-model" src="../features/m.scxml" as="f"/><state id="s"/></scxml>')


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, condition: bool, detail: object = "") -> None:
        if not condition:
            failures.append(f"{name}: {detail}")

    def status(files: dict[str, bytes], owed: bool = False) -> int:
        with contextlib.redirect_stderr(io.StringIO()):
            return run_check(MemTree(files), owed)

    # The fold against digests taken outside this module (sha256sum over the bytes written out).
    expect("the empty fold is the sha256 of nothing",
           fold({}) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", fold({}))
    one = {"a.scxml": hashlib.sha256(b"<scxml/>").digest()}
    expect("one entry folds as length, key, digest", fold(one) == _ONE_ENTRY, fold(one))
    expect("a parent component sorts before every name",
           sorted(["b.scxml", "../f/m.scxml", "a.scxml"], key=path_order) == ["../f/m.scxml", "a.scxml", "b.scxml"])
    expect("keys sort by component, not by byte",
           sorted(["a.x", "a/b"], key=path_order) == ["a/b", "a.x"])

    sources = {"sources/session/m.scxml": _CHART, "sources/features/m.scxml": _MODEL}
    fresh, members = closure(MemTree(sources), ["sources/session/m.scxml"], "sources/session")
    expected = fold({"m.scxml": hashlib.sha256(_CHART).digest(),
                     "../features/m.scxml": hashlib.sha256(_MODEL).digest()})
    expect("an imported feature model is in the closure", fresh == expected, (fresh, members))

    out = {"out/c/m_sm.rs": _header(fresh, "m.scxml", "sources/session/m.scxml")}
    stale, unjudged, files, checked = judge(MemTree({**sources, **out}))
    expect("a header that matches is not reported", not stale and not unjudged and checked == 1,
           (stale, unjudged, checked))

    moved = {**sources, "sources/features/m.scxml": _MODEL.replace(b'"a"', b'"b"'), **out}
    stale, unjudged, files, _ = judge(MemTree(moved))
    expect("a feature model edited without regenerating reports its importer",
           files == ["out/c/m_sm.rs"] and not unjudged, (stale, unjudged))
    expect("the finding names the closure it read",
           bool(stale) and "sources/features/m.scxml" in stale[0], stale)

    # Red if the branch that edits a document alone is refused, or main's stale file is not.
    expect("a stale file is refused, and passes where the landing writes it",
           (status(moved), status(moved, owed=True)) == (1, 0))

    plain = {"sources/session/m.scxml": _CHART, "out/c/m_sm.rs": _header(fresh, "m.scxml", "sources/session/m.scxml")}
    stale, _, files, _ = judge(MemTree(plain))
    expect("an import whose document is gone reads nothing", files == ["out/c/m_sm.rs"], stale)

    algo = b'<scxml xmlns:sce="http://sce.dev/ext" sce:kind="algorithm" name="k"/>'
    twin = b'<scxml xmlns:sce="http://sce.dev/ext" sce:kind="algorithm" name="k"><x/></scxml>'
    algo_digest = fold({"k.scxml": hashlib.sha256(algo).digest()})
    named = {"sources/algorithms/k.scxml": algo, "crates/x/sources/k.scxml": twin,
             "out/c/k.rs": _header(algo_digest, "k.scxml", None)}
    stale, unjudged, _, _ = judge(MemTree(named))
    expect("a header without From passes when one document of its name gives its digest",
           not stale and not unjudged, (stale, unjudged))
    named["sources/algorithms/k.scxml"] = algo.replace(b'"k"', b'"k" version="2"')
    stale, _, files, _ = judge(MemTree(named))
    expect("and is stale when none does, naming every candidate",
           files == ["out/c/k.rs"] and len(stale) == 2, stale)

    # A file of a set: every document of it in the header, keyed from the directory that holds them all.
    pair = {"s/a.scxml": algo, "s/n/b.scxml": twin}
    keys = {"a.scxml": hashlib.sha256(algo).digest(), "n/b.scxml": hashlib.sha256(twin).digest()}
    shared = {"out/c/shared.rs": _header(fold(keys), ["a.scxml", "n/b.scxml"], None)}
    stale, unjudged, _, checked = judge(MemTree({**pair, **shared}))
    expect("a file made of several documents passes by all of them",
           not stale and not unjudged and checked == 1, (stale, unjudged, checked))
    stale, _, files, _ = judge(MemTree({**pair, "s/n/b.scxml": algo, **shared}))
    expect("and is stale when one that is not the first moves", files == ["out/c/shared.rs"], stale)
    stale, unjudged, files, _ = judge(MemTree({"s/a.scxml": algo, **shared}))
    expect("and is not judged where one of them is gone", not files and len(unjudged) == 1, (stale, unjudged))

    # A deployment's: the deploy input is folded under one key and no source line names it.
    store = b"codecs: {}\n"
    keys["deploy.yaml"] = hashlib.sha256(store).digest()
    said = b"// SCE Forge: Auto-generated deployment `Node` from deploy/node.yaml\n"
    node = {"out/c/node.rs": _header(fold(keys), ["a.scxml", "n/b.scxml"], None) + said}
    stale, unjudged, _, _ = judge(MemTree({**pair, "deploy/node.yaml": store, **node}))
    expect("a deployment's file is judged with its deploy input", not stale and not unjudged, (stale, unjudged))
    stale, _, files, _ = judge(MemTree({**pair, "deploy/node.yaml": b"codecs: {a: 1}\n", **node}))
    expect("and is stale when only that moves", files == ["out/c/node.rs"], stale)
    stale, unjudged, files, _ = judge(MemTree({**pair, **node}))
    expect("and is not judged where it is gone", not files and len(unjudged) == 1, (stale, unjudged))

    put = b'<scxml xmlns:sce="http://sce.dev/ext" sce:kind="enum" name="put_outcome"/>'
    taker = (b'<scxml xmlns:sce="http://sce.dev/ext" sce:kind="algorithm" name="t">'
             b'<sce:import kind="enum" src="sce:std/collection/put_outcome.scxml" as="P"/></scxml>')
    std_digest = fold({"t.scxml": hashlib.sha256(taker).digest(),
                       "sce:std/collection/put_outcome.scxml": hashlib.sha256(put).digest()})
    with_std = {"sources/algorithms/t.scxml": taker, "out/c/t.rs": _header(std_digest, "t.scxml", None)}
    stale, unjudged, _, _ = judge(MemTree(with_std, {"stdlib/collection/put_outcome.scxml": put}))
    expect("a standard document is keyed by its library name", not stale and not unjudged, (stale, unjudged))
    stale, unjudged, files, _ = judge(MemTree(with_std, None))
    expect("without the pinned SCE checkout a closure reaching the library is not judged",
           not files and len(unjudged) == 1, (stale, unjudged))

    with git_tree.Fixture() as outer, git_tree.Fixture() as sub:
        pin = sub.commit({"stdlib/x.scxml": "<scxml/>\n"})
        commit = outer.commit({"a.txt": "a\n"}, {SCE_SUBMODULE: pin})
        checkout = outer.root / SCE_SUBMODULE
        checkout.mkdir(parents=True, exist_ok=True)
        (checkout / ".git").write_text(f"gitdir: {sub.root / '.git'}\n", encoding="utf-8")
        saved = os.environ.get("GIT_DIR")
        os.environ["GIT_DIR"] = str(outer.root / ".git")
        try:
            tree = GitTree(outer.root, commit)
            try:
                listed: object = tree.submodule_paths()
            except Unreadable as e:
                listed = e
            finally:
                tree.close()
        finally:
            if saved is None:
                del os.environ["GIT_DIR"]
            else:
                os.environ["GIT_DIR"] = saved
        expect("the submodule's own objects are read under a hook's GIT_DIR",
               listed == [SCE_SUBMODULE + "/stdlib/x.scxml"], listed)

    held = (b'<scxml xmlns:sce="http://sce.dev/ext" sce:kind="queue" name="q">'
            b'<sce:element-type>e</sce:element-type></scxml>')
    element = b'<scxml xmlns:sce="http://sce.dev/ext" sce:kind="codec" name="e"/>'
    got, members = closure(MemTree({"s/q.scxml": held, "s/e.scxml": element}), ["s/q.scxml"], "s")
    expect("an element type is read beside its holder", members == ["s/q.scxml", "s/e.scxml"], members)

    included = (b'<scxml xmlns="http://www.w3.org/2005/07/scxml" xmlns:xi="http://www.w3.org/2001/XInclude">'
                b'<xi:include href="f.xml"/></scxml>')
    stale, unjudged, files, _ = judge(MemTree({"s/i.scxml": included,
                                               "out/c/i_sm.rs": _header("0" * 64, "i.scxml", "s/i.scxml")}))
    expect("a form the gate does not model is unjudged, not passed", not files and len(unjudged) == 1,
           (stale, unjudged))
    modelless = {"s/i.scxml": included, "out/c/i_sm.rs": _header("0" * 64, "i.scxml", "s/i.scxml")}
    expect("and is refused where the landing writes the stale files too",
           (status(modelless, owed=True), status({**moved, **modelless}, owed=True)) == (1, 1))

    stale, unjudged, files, checked = judge(MemTree({"out/c/plain.rs": b"pub fn x() {}\n"}))
    expect("a file without the banner is not in the population", checked == 0, checked)

    for failure in failures:
        print(f"{PROG} selftest FAIL: {failure}", file=sys.stderr)
    if failures:
        return 1
    print(f"{PROG} selftest: OK")
    return 0


#: fold({"a.scxml": sha256(b"<scxml/>")}) taken with sha256sum over the bytes it hashes.
_ONE_ENTRY = "8a29329a9b014c7b27f4fa7d8cbe454c60ac04638fcf434cb21377e48d499d2d"


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    owed = len(argv) == 3 and argv[2] == "--owed"
    if argv and argv[0] == "--check" and (owed or len(argv) <= 2):
        spec = argv[1] if len(argv) > 1 else "HEAD"
        try:
            tree = GitTree(ROOT, spec)
        except Unreadable as e:
            print(f"{PROG}: cannot read {spec}: {e}", file=sys.stderr)
            return 2
        return run_check(tree, owed)
    print(f"usage: {PROG}.py --check [:|<rev>] | --check :|<rev> --owed | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
