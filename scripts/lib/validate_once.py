#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""`mnemosyne-cli validate-workspace`, run once per state of what it reads.

R4969 (no register item) -- the one door the git hooks validate the store through.

## Why

One landing ran the validator on the same state more than once (the pre-commit hook of a
commit, the pre-push hook of its push, the queue integrator's judgement and its push), and a
run costs 19-69 s. A pass is a function of what the validator reads, so a pass recorded under
the address of everything it read is a pass on any later run that reads the same things.

## What the validator reads, and what the key holds

Read in mnemosyne's source at the pin (`validate_workspace`, the `CommittedStores` it reads
revisions through, and the walk of its citation scan):

- the checkout: its configuration, its store and every file its walk reaches. The key holds the
  checkout as git would stage it (`git add -A` into a copy of the index, then
  `ls-files --stage`), and the content of every ignored file outside the
  directories the walk skips (`is_skipped_dir`: a name starting with a dot,
  `target`, `node_modules`);
- the index (`ls-files --stage` under the caller's `GIT_INDEX_FILE`);
- the store as HEAD and HEAD~1 committed it, and the census report at HEAD. The key holds the
  tree of the store's directory at each, which is the main file and the segments it lists; it
  holds the whole tree of the revision instead when the configuration moves the store or
  declares a census, or when a segment path leaves that directory;
- the program: the bytes of the `mnemosyne-cli` on PATH and of the pinned build
  it switches to, and every MNEMOSYNE_* and MN_* variable.

A submodule is keyed as the checkout is, in its own repository. A state the key cannot address
is run every time and never recorded: a path git marks assume-unchanged or skip-worktree
(staging would not read its content), a symbolic link out of the tree (what it points at is not
in the key), a path with a line break, a submodule path that is not a repository and not empty, and any git
query that fails.

## What is recorded

Only a pass whose output states its T1 orphan total, under `<host cache>/<key>`: the exit
status, that total, the output to replay and the facts the key was made of, which a read
compares before it trusts the record. A failure is never recorded, so a failing state runs on
every call.

The cache is the host's, not one clone's (`cache_dir`): no fact names where a checkout lies, so
a state passed in an author's clone is the same state in the queue integrator's clone on that
host, and its pass is replayed there. `WZ_VALIDATE_CACHE` (an absolute path) names it, else
`$XDG_CACHE_HOME/wz-validate-cache`, else `~/.cache/wz-validate-cache`; with none of those
known, the clone's git common directory.

Exit status: the validator's, recorded or run.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import git_tree  # noqa: E402

CLI = "mnemosyne-cli"
FORMAT = "wz-validate-once 1"
CACHE_DIR = "wz-validate-cache"
CACHE_ENV = "WZ_VALIDATE_CACHE"
CONFIG = "mnemosyne.toml"
# mnemosyne's DEFAULT_SIDECAR_REL; the store's directory holds its sealed segments too.
SIDECAR = "docs/.atomic/workspace.atomic.json"
STORE_DIR = "docs/.atomic"
T1_TOTAL = re.compile(rb"T1 orphan total=(\d+)")
PIN = re.compile(r'^pin = "([0-9a-f]{40})"$', re.M)
TABLE = re.compile(r"^\s*\[\s*([^\]\s]+)\s*\]")
ROOT_KEY = re.compile(r"^\s*root\s*=")
ENV_PREFIXES = ("MNEMOSYNE", "MN_")


class Unaddressable(Exception):
    """A state the key cannot address: run the validator and record nothing."""


# --- the judgement: pure, over facts ---------------------------------------------------------


def is_skipped(path: str, is_dir: bool) -> bool:
    """Whether the validator's walk never enters this path: a directory on it is skipped."""
    parts = [p for p in path.split("/") if p]
    dirs = parts if is_dir else parts[:-1]
    return any(p.startswith(".") or p in ("target", "node_modules") for p in dirs)


def store_is_narrow(config_text: str | None) -> bool:
    """Whether HEAD's store directory alone is what the validator reads of a revision.

    Not when the configuration names another workspace root or sidecar, or declares a census
    (whose report is read at HEAD from a path of its own). A configuration that cannot be read
    keys the whole revision.
    """
    if config_text is None:
        return False
    table = ""
    for line in config_text.splitlines():
        header = TABLE.match(line)
        if header:
            table = header.group(1)
            if table.split(".")[0] in ("census", "atomic"):
                return False
            continue
        if table == "workspace" and ROOT_KEY.match(line):
            return False
    return True


def segments_stay_inside(main_text: bytes) -> bool:
    """Whether every segment the main file lists resolves inside the store's directory."""
    try:
        main = json.loads(main_text)
    except ValueError:
        # The validator refuses it the same way whatever lies outside the directory.
        return True
    layout = main.get("ledger_layout") if isinstance(main, dict) else None
    rows = layout.get("segments") if isinstance(layout, dict) else None
    for row in rows if isinstance(rows, list) else []:
        name = row.get("file") if isinstance(row, dict) else None
        if not isinstance(name, str):
            continue
        parts = name.replace("\\", "/").split("/")
        if name.startswith(("/", "\\")) or ".." in parts or re.match(r"^[A-Za-z]:", name):
            return False
    return True


def cache_dir(env: dict[str, str], home: str | None, common: Path) -> Path:
    """The directory passes are kept in: the host's (see the module docstring), or `common`'s
    when the host names none. A relative path names no directory and is passed over."""
    named = env.get(CACHE_ENV, "")
    if named and Path(named).is_absolute():
        return Path(named)
    xdg = env.get("XDG_CACHE_HOME", "")
    if xdg and Path(xdg).is_absolute():
        return Path(xdg) / CACHE_DIR
    if home and Path(home).is_absolute():
        return Path(home) / ".cache" / CACHE_DIR
    return common / CACHE_DIR


def key_of(facts: dict[str, str]) -> str:
    """The address of a state: sha256 over every fact, by name."""
    text = FORMAT + "\n" + "".join(f"{k}\t{facts[k]}\n" for k in sorted(facts))
    return hashlib.sha256(text.encode()).hexdigest()


def lookup(cache: Path, facts: dict[str, str]) -> dict | None:
    """The recorded pass of this state, or None. A record that is not a pass of exactly these
    facts is no record."""
    try:
        record = json.loads((cache / key_of(facts)).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(record, dict):
        return None
    if record.get("format") != FORMAT or record.get("exit") != 0:
        return None
    if record.get("facts") != facts or not isinstance(record.get("t1_total"), int):
        return None
    if not isinstance(record.get("stdout"), str) or not isinstance(record.get("stderr"), str):
        return None
    return record


def record_pass(cache: Path, facts: dict[str, str], code: int, out: bytes, err: bytes) -> bool:
    """Record a run under its state's address when it passed and said its T1 total."""
    if code != 0:
        return False
    total = T1_TOTAL.search(out) or T1_TOTAL.search(err)
    if total is None:
        return False
    record = {
        "format": FORMAT,
        "exit": 0,
        "t1_total": int(total.group(1)),
        "stdout": out.decode("utf-8", "surrogateescape"),
        "stderr": err.decode("utf-8", "surrogateescape"),
        "facts": facts,
    }
    cache.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=cache, prefix=".record-")
    with os.fdopen(fd, "w", encoding="utf-8", errors="surrogateescape") as fh:
        json.dump(record, fh, sort_keys=True)
    os.replace(tmp, cache / key_of(facts))
    return True


def serve(facts: dict[str, str] | None, cache: Path, run) -> tuple[int, bytes, bytes, str]:
    """`(exit, stdout, stderr, note)` for one call: the recorded pass of this state, or a run of
    `run()`, recorded when it passed. `facts` is None for a state the key cannot address."""
    if facts is not None:
        record = lookup(cache, facts)
        if record is not None:
            return (
                0,
                record["stdout"].encode("utf-8", "surrogateescape"),
                record["stderr"].encode("utf-8", "surrogateescape"),
                f"validate-once: this state passed before (T1 orphan total="
                f"{record['t1_total']}, key {key_of(facts)[:12]}); not run again",
            )
    code, out, err = run()
    if facts is None:
        return code, out, err, ""
    if record_pass(cache, facts, code, out, err):
        return code, out, err, f"validate-once: recorded the pass as {key_of(facts)[:12]}"
    return code, out, err, ""


# --- the facts: what git and the file system say ---------------------------------------------


def _git(top: Path, *args: str, env: dict[str, str] | None = None,
         data: bytes | None = None) -> bytes:
    proc = subprocess.run(
        ["git", *args], cwd=top, env=env, input=data, capture_output=True, check=False
    )
    if proc.returncode != 0:
        said = proc.stderr.decode(errors="replace").strip().splitlines()
        raise Unaddressable(
            f"git {' '.join(args[:2])} failed in {top}: {said[0] if said else 'no message'}"
        )
    return proc.stdout


def _digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _file_digest(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def _names(listing: bytes) -> list[str]:
    return [e.decode("utf-8", "surrogateescape") for e in listing.split(b"\0") if e]


def _rev_store(top: Path, rev: str, narrow: bool) -> str:
    """What the validator reads of revision `rev`'s store, as a git object id."""
    if narrow:
        main = subprocess.run(["git", "cat-file", "blob", f"{rev}:{SIDECAR}"], cwd=top,
                              capture_output=True, check=False)
        if main.returncode != 0 or segments_stay_inside(main.stdout):
            out = subprocess.run(["git", "rev-parse", "-q", "--verify", f"{rev}:{STORE_DIR}"],
                                 cwd=top, capture_output=True, check=False)
            return "store " + (out.stdout.decode().strip() if out.returncode == 0 else "none")
    out = subprocess.run(["git", "rev-parse", "-q", "--verify", f"{rev}^{{tree}}"], cwd=top,
                         capture_output=True, check=False)
    return "tree " + (out.stdout.decode().strip() if out.returncode == 0 else "none")


def _links_inside(path: Path, root: Path) -> bool:
    """Whether a link's target lies in the tree the key addresses, which then holds its content."""
    return Path(os.path.realpath(path)).is_relative_to(root.resolve())


def _ignored(top: Path, env: dict[str, str] | None, root: Path) -> str:
    """The content of every ignored file of one repository that the validator's walk could
    reach."""
    listed = _git(top, "ls-files", "-z", "--others", "--ignored", "--exclude-standard",
                  "--directory", env=env)
    files: list[str] = []
    for name in _names(listed):
        # A directory the walk skips is skipped by its name, a link to one too (the artifact
        # root's link at target is listed as a file).
        if is_skipped(name, name.endswith("/") or (top / name).is_dir()):
            continue
        if not name.endswith("/"):
            files.append(name)
            continue
        inner = _git(top, "ls-files", "-z", "--others", "--ignored", "--exclude-standard",
                     "--", name, env=env)
        files.extend(n for n in _names(inner) if not is_skipped(n, False))
    files.sort()
    for name in files:
        if "\n" in name or ((top / name).is_symlink() and not _links_inside(top / name, root)):
            raise Unaddressable(f"the ignored path {name!r} cannot be addressed by its content")
    if not files:
        return "none"
    paths = "".join(f"{n}\n" for n in files).encode("utf-8", "surrogateescape")
    oids = _git(top, "hash-object", "--no-filters", "--stdin-paths", env=env, data=paths)
    return _digest(paths + oids)


def _checkout(top: Path, env: dict[str, str] | None, root: Path) -> tuple[bytes, str]:
    """One repository's checkout as git would stage it (`ls-files --stage` of a copy of its index
    after `add -A`), and the digest of its ignored files."""
    for line in _names(_git(top, "ls-files", "-v", "-z", env=env)):
        if line[:1].islower() or line[:1] == "S":
            raise Unaddressable(f"{line[2:]} is assume-unchanged or skip-worktree in {top}")
    base = os.environ if env is None else env
    named = base.get("GIT_INDEX_FILE")
    index = Path(named) if named else Path(
        _git(top, "rev-parse", "--path-format=absolute", "--git-path", "index",
             env=env).decode().strip()
    )
    if not index.is_absolute():
        index = top / index
    git_dir = _git(top, "rev-parse", "--path-format=absolute", "--git-dir", env=env)
    fd, scratch = tempfile.mkstemp(dir=git_dir.decode().strip(), prefix="wz-validate-index-")
    os.close(fd)
    try:
        if index.is_file():
            shutil.copyfile(index, scratch)
        else:
            os.unlink(scratch)
        # The blobs `add -A` writes name files no commit holds: they land in a scope of this run.
        with git_tree.scratch_objects(top):
            staged_env = {**base, "GIT_INDEX_FILE": scratch, **git_tree.scope_env(top)}
            _git(top, "add", "-A", "--", ".", env=staged_env)
            listing = _git(top, "ls-files", "--stage", "-z", env=staged_env)
    finally:
        for leftover in (scratch, scratch + ".lock"):
            if os.path.exists(leftover):
                os.unlink(leftover)
    for entry in _names(listing):
        if "\n" in entry:
            raise Unaddressable(f"a path in {top} holds a line break")
        rel = entry.split("\t", 1)[1]
        if entry.startswith("120000 ") and not _links_inside(top / rel, root):
            raise Unaddressable(f"{rel} in {top} links out of the tree")
    return listing, _ignored(top, env, root)


def _gitlinks(listing: bytes) -> list[str]:
    return [e.split("\t", 1)[1] for e in _names(listing) if e.startswith("160000 ")]


def gather(top: Path, cli: str) -> dict[str, str]:
    """Every fact the key holds, or Unaddressable."""
    facts: dict[str, str] = {}
    facts["index"] = _digest(_git(top, "ls-files", "--stage", "-z"))
    listing, ignored = _checkout(top, None, top)
    facts["checkout"] = _digest(listing)
    facts["ignored"] = ignored

    # A submodule is its own repository: the environment that locates this one must not reach it.
    local_vars = set(_git(top, "rev-parse", "--local-env-vars").decode().split())
    sub_env = {k: v for k, v in os.environ.items() if k not in local_vars}
    pending = [(top, listing, "")]
    while pending:
        repo, repo_listing, prefix = pending.pop()
        for rel in _gitlinks(repo_listing):
            path, label = repo / rel, prefix + rel
            probe = subprocess.run(["git", "rev-parse", "--show-toplevel"], cwd=path,
                                   env=sub_env, capture_output=True, check=False) \
                if path.is_dir() else None
            own = probe is not None and probe.returncode == 0 and (
                Path(probe.stdout.decode().strip()).resolve() == path.resolve()
            )
            if not own:
                if path.is_dir() and any(path.iterdir()):
                    raise Unaddressable(f"{label} is a submodule path git cannot read")
                facts[f"sub {label}"] = "not checked out"
                continue
            sub_listing, sub_ignored = _checkout(path, sub_env, top)
            facts[f"sub {label}"] = f"{_digest(sub_listing)} {sub_ignored}"
            pending.append((path, sub_listing, label + "/"))

    config = top / CONFIG
    config_text = config.read_text(encoding="utf-8") if config.is_file() else None
    narrow = store_is_narrow(config_text)
    facts["head"] = _rev_store(top, "HEAD", narrow)
    facts["head~1"] = _rev_store(top, "HEAD~1", narrow)

    # By their bytes, not their paths: one build reached through two PATHs is one program.
    facts["cli"] = _file_digest(Path(cli).resolve())
    pin = PIN.search(config_text or "")
    if pin:
        root = os.environ.get("MN_ROOT") or str(Path.home() / ".local" / "mn")
        pinned = Path(root) / pin.group(1) / "bin" / CLI
        facts["pinned"] = _file_digest(pinned) if pinned.is_file() else "absent"
    else:
        facts["pinned"] = "none"
    facts["env"] = _digest("".join(
        f"{k}={v}\0" for k, v in sorted(os.environ.items()) if k.startswith(ENV_PREFIXES)
    ).encode("utf-8", "surrogateescape"))
    return facts


def _run_cli(top: Path, cli: str, why: str):
    def run() -> tuple[int, bytes, bytes]:
        print(f"validate-once: {why}; running {CLI} validate-workspace", file=sys.stderr)
        proc = subprocess.run([cli, "validate-workspace"], cwd=top, capture_output=True,
                              check=False)
        code = proc.returncode if proc.returncode >= 0 else 128 - proc.returncode
        return code, proc.stdout, proc.stderr
    return run


def main(argv: list[str]) -> int:
    if "--selftest" in argv:
        return selftest()
    if argv:
        print(f"validate-once: unknown argument {argv[0]!r} (see this script's docstring)",
              file=sys.stderr)
        return 2
    cli = shutil.which(CLI)
    if cli is None:
        print(f"validate-once: {CLI} is not on PATH", file=sys.stderr)
        return 1
    top = Path.cwd()
    facts: dict[str, str] | None = None
    why = "no pass is recorded for this state"
    cache = top
    try:
        top = Path(_git(top, "rev-parse", "--show-toplevel").decode().strip())
        common = Path(_git(top, "rev-parse", "--path-format=absolute",
                           "--git-common-dir").decode().strip())
        cache = cache_dir(dict(os.environ), os.environ.get("HOME"), common)
        facts = gather(top, cli)
    except (Unaddressable, OSError) as error:
        facts = None
        why = f"{error}, so the run is not recorded"
    code, out, err, note = serve(facts, cache, _run_cli(top, cli, why))
    sys.stdout.buffer.write(out)
    sys.stdout.flush()
    sys.stderr.buffer.write(err)
    sys.stderr.flush()
    if note:
        print(note, file=sys.stderr)
    return code


# --- selftest ---------------------------------------------------------------------------------

PASS_OUT = b"=== mnemosyne-cli validate-workspace ===\nT1 orphan total=7 (ledger=7, new=+0)\n"


def selftest() -> int:
    failures: list[str] = []

    def check(name: str, ok: bool) -> None:
        if not ok:
            failures.append(name)

    base = {"index": "i1", "checkout": "c1", "ignored": "none", "head": "store h1",
            "head~1": "store h0", "cli": "d1", "pinned": "none", "env": "e1"}

    with tempfile.TemporaryDirectory() as tmp:
        cache = Path(tmp) / CACHE_DIR
        calls: list[int] = []

        def runner(code: int, out: bytes = PASS_OUT):
            def run() -> tuple[int, bytes, bytes]:
                calls.append(code)
                return code, out, b""
            return run

        serve(dict(base), cache, runner(0))
        code, out, _, note = serve(dict(base), cache, runner(0))
        check("a pass is reused", len(calls) == 1 and code == 0 and out == PASS_OUT
              and "T1 orphan total=7" in note)

        for fact, value in (("checkout", "c2"), ("index", "i2"), ("ignored", "x"),
                            ("head", "store h2"), ("head~1", "store h9"), ("cli", "d2"),
                            ("pinned", "d3"), ("env", "e2"), ("sub vendor/x", "s1")):
            calls.clear()
            serve(dict(base, **{fact: value}), cache, runner(0))
            check(f"a changed {fact} misses", calls == [0])

        calls.clear()
        failing = dict(base, checkout="bad")
        serve(failing, cache, runner(1))
        code, _, _, _ = serve(failing, cache, runner(1))
        check("a failure is not recorded", calls == [1, 1] and code == 1
              and not (cache / key_of(failing)).exists())

        calls.clear()
        serve(None, cache, runner(0))
        serve(None, cache, runner(0))
        check("an unaddressable state runs every time", calls == [0, 0])

        calls.clear()
        silent = dict(base, checkout="silent")
        serve(silent, cache, runner(0, b"no total here\n"))
        serve(silent, cache, runner(0, b"no total here\n"))
        check("a pass that states no T1 total is not recorded", calls == [0, 0])

        forged = dict(base, checkout="forged")
        (cache / key_of(forged)).write_text(json.dumps(
            {"format": FORMAT, "exit": 0, "t1_total": 0, "stdout": "", "stderr": "",
             "facts": dict(forged, index="other")}), encoding="utf-8")
        calls.clear()
        serve(forged, cache, runner(0))
        check("a record of other facts under the key is no record", calls == [0])

        failed = dict(base, checkout="failed")
        (cache / key_of(failed)).write_text(json.dumps(
            {"format": FORMAT, "exit": 1, "t1_total": 0, "stdout": "", "stderr": "",
             "facts": failed}), encoding="utf-8")
        calls.clear()
        serve(failed, cache, runner(0))
        check("a recorded failure is no pass", calls == [0])

    common_a, common_b = Path("/r/a/.git"), Path("/r/b/.git")
    check("two clones on a host share its cache",
          cache_dir({}, "/h", common_a) == cache_dir({}, "/h", common_b)
          == Path("/h/.cache") / CACHE_DIR)
    check("the named cache comes first",
          cache_dir({CACHE_ENV: "/c", "XDG_CACHE_HOME": "/x"}, "/h", common_a) == Path("/c"))
    check("the XDG cache comes before the home",
          cache_dir({"XDG_CACHE_HOME": "/x"}, "/h", common_a) == Path("/x") / CACHE_DIR)
    check("a relative name is passed over",
          cache_dir({CACHE_ENV: "c", "XDG_CACHE_HOME": "x"}, "/h", common_a)
          == Path("/h/.cache") / CACHE_DIR)
    check("a host with no cache keeps the clone's",
          cache_dir({}, None, common_a) == common_a / CACHE_DIR)
    with tempfile.TemporaryDirectory() as tmp:
        shared = cache_dir({CACHE_ENV: tmp}, None, common_a)
        ran: list[int] = []

        def counted() -> tuple[int, bytes, bytes]:
            ran.append(0)
            return 0, PASS_OUT, b""
        serve(dict(base), shared, counted)
        serve(dict(base), cache_dir({CACHE_ENV: tmp}, None, common_b), counted)
        check("a pass in one clone is a pass in another on the host", ran == [0])

    with git_tree.Fixture() as fx:
        fx.commit({"kept.txt": "kept\n"})
        (fx.root / "kept.txt").write_text("edited\n", encoding="utf-8")
        (fx.root / "new.txt").write_text("untracked\n", encoding="utf-8")
        clean = git_tree.clean_env()

        def loose() -> str:
            return git_tree.git(fx.root, "count-objects").decode().split()[0]

        before = loose()
        listing, _ = _checkout(fx.root, clean, fx.root)
        oid = _git(fx.root, "hash-object", "--stdin", env=clean, data=b"untracked\n").decode().strip()
        stored = subprocess.run(["git", "-C", str(fx.root), "cat-file", "-e", oid], env=clean,
                                capture_output=True, check=False).returncode == 0
        # Red if the blobs the key's `add -A` writes reach the repository's objects.
        check("the checkout's key names an untracked file and writes nothing into the repository",
              f"100644 {oid} 0\tnew.txt".encode() in listing.split(b"\0") and loose() == before
              and not stored)
    check("a dot directory is skipped", is_skipped("a/.git/x", False))
    check("target is skipped", is_skipped("crates/x/target/", True))
    check("a dot file is not", not is_skipped("crates/.env", False))
    check("an ignored file elsewhere is not", not is_skipped("crates/sweep.timestamp", False))
    check("a plain configuration keys the store directory",
          store_is_narrow('[workspace]\n\n[schema]\nentry_id_prefix = "Round "\n'))
    check("a census keys the whole revision", not store_is_narrow("[census]\nreport = 'x'\n"))
    check("a moved sidecar keys the whole revision",
          not store_is_narrow('[atomic]\nsidecar_path = "x/y.json"\n'))
    check("another workspace root keys the whole revision",
          not store_is_narrow('[workspace]\nroot = "../.."\n'))
    check("an unread configuration keys the whole revision", not store_is_narrow(None))
    check("a segment inside the directory stays",
          segments_stay_inside(b'{"ledger_layout": {"segments": [{"file": "ledger/s-1.json"}]}}'))
    check("a segment that climbs out does not",
          not segments_stay_inside(b'{"ledger_layout": {"segments": [{"file": "../s.json"}]}}'))
    check("an absolute segment does not",
          not segments_stay_inside(b'{"ledger_layout": {"segments": [{"file": "/s.json"}]}}'))

    if failures:
        for name in failures:
            print(f"  validate-once SELFTEST FAIL: {name}", file=sys.stderr)
        return 1
    print("  validate-once: selftest OK")
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
