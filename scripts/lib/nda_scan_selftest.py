#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2982 (no register item) -- the confidential-vocabulary scan matches a SHAPE
as well as a word.

`scripts/lib/nda-scan.sh` was fixed-string and word-bounded only. That cannot
express a vocabulary made of a prefix followed by any number of digits -- a
tracker's ticket ids, which are minted continuously -- because `grep -w` needs
the character after the match to be a non-word character, and the digits are
word characters. A `re:` line in the term list is a pattern term.

This drives the real shell function against throwaway git repositories, both
ways, so that the scan is proved to BLOCK what it exists to block and to LET
PASS what it must: a diff that deletes the vocabulary is a scrub, and blocking
it would block the fix. The fixtures use an invented prefix (`TKT`), never a
real one -- the real pattern lives in the untracked term list and must not be
written into a tracked file.

Every repository is created under a temporary directory that is removed on
exit; nothing is left behind.
"""

import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCAN = ROOT / "scripts" / "lib" / "nda-scan.sh"
REFS = ROOT / "scripts" / "lib" / "push-refs.sh"

GIT = ["git", "-c", "user.name=selftest", "-c", "user.email=selftest@invalid",
       "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]

FAILURES: list[str] = []


def git(repo: Path, *args: str) -> None:
    subprocess.run([*GIT, *args], cwd=repo, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def commit(repo: Path, body: str, message: str) -> None:
    (repo / "f.txt").write_text(body, encoding="utf-8")
    git(repo, "add", "f.txt")
    git(repo, "commit", "-q", "-m", message)


def scan(terms: str | None, first: str, second: str,
         first_msg: str = "base", second_msg: str = "change") -> tuple[int, str]:
    """Run `wz_nda_scan base..head` over a two-commit repository."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        commit(repo, first, first_msg)
        git(repo, "tag", "base")
        commit(repo, second, second_msg)
        env = {"PATH": "/usr/bin:/bin", "HOME": tmp}
        if terms is not None:
            listing = Path(tmp) / "terms.txt"
            listing.write_text(terms, encoding="utf-8")
            env["WZ_NDA_TERMS"] = str(listing)
        run = subprocess.run(
            ["bash", "-c", 'source "$1" && wz_nda_scan base..HEAD', "_", str(SCAN)],
            cwd=repo, env=env, capture_output=True, text=True)
        return run.returncode, run.stdout + run.stderr


def scan_files(terms: str, first: dict[str, str], second: dict[str, str | None]) -> tuple[int, str]:
    """`wz_nda_scan base..head` over two commits that write several files; a `None` body
    removes the file."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        for files, message in ((first, "base"), (second, "change")):
            for rel, body in files.items():
                path = repo / rel
                if body is None:
                    path.unlink()
                else:
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text(body, encoding="utf-8")
            git(repo, "add", "-A")
            git(repo, "commit", "-q", "-m", message)
            if message == "base":
                git(repo, "tag", "base")
        listing = Path(tmp) / "terms.txt"
        listing.write_text(terms, encoding="utf-8")
        run = subprocess.run(
            ["bash", "-c", 'source "$1" && wz_nda_scan base..HEAD', "_", str(SCAN)],
            cwd=repo, env={"PATH": "/usr/bin:/bin", "HOME": tmp, "WZ_NDA_TERMS": str(listing)},
            capture_output=True, text=True)
        return run.returncode, run.stdout + run.stderr


def scan_located(in_repo: str | None, in_home: str | None, added: str,
                 message: str = "change") -> tuple[int, str]:
    """`wz_nda_scan base..head` with no `WZ_NDA_TERMS`: the lists are found where the
    resolver looks, in the repository's `.git/` and in the account's home."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        commit(repo, "a\n", "base")
        git(repo, "tag", "base")
        commit(repo, "a\n" + added, message)
        if in_repo is not None:
            (repo / ".git" / "wz-nda-terms.txt").write_text(in_repo, encoding="utf-8")
        home = Path(tmp) / "home"
        if in_home is not None:
            listing = home / ".config" / "watching-zenoh" / "nda-terms.txt"
            listing.parent.mkdir(parents=True)
            listing.write_text(in_home, encoding="utf-8")
        run = subprocess.run(
            ["bash", "-c", 'source "$1" && wz_nda_scan base..HEAD', "_", str(SCAN)],
            cwd=repo, env={"PATH": "/usr/bin:/bin", "HOME": str(home)},
            capture_output=True, text=True)
        return run.returncode, run.stdout + run.stderr


def scan_item(terms: str, base: str, branch: str, item: str) -> tuple[int, str]:
    """`wz_nda_scan` over the range the pre-push hook gives a queue item
    (`wz_queue_push_range`): the item branched from `base`, after which the branch
    moved to `branch` and the item wrote `item`."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        commit(repo, base, "base")
        git(repo, "branch", "-M", "main")
        git(repo, "branch", "item")
        commit(repo, branch, "the branch moves on")
        git(repo, "checkout", "-q", "item")
        commit(repo, item, "the item")
        listing = Path(tmp) / "terms.txt"
        listing.write_text(terms, encoding="utf-8")
        script = ('source "$1" && source "$2" && '
                  'range="$(wz_queue_push_range queue-items "" item 0 main)" || exit 9; wz_nda_scan "$range"')
        run = subprocess.run(["bash", "-c", script, "_", str(REFS), str(SCAN)],
                             cwd=repo, env={"PATH": "/usr/bin:/bin", "HOME": tmp, "WZ_NDA_TERMS": str(listing)},
                             capture_output=True, text=True)
        return run.returncode, run.stdout + run.stderr


def scan_range(terms: str, rng: str) -> tuple[int, str]:
    """`wz_nda_scan <rng>` over a two-commit repository whose second commit adds a term,
    for a range git may not be able to read."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp) / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        commit(repo, "a\n", "base")
        git(repo, "tag", "base")
        commit(repo, "a\nhas secretword here\n", "about secretword")
        listing = Path(tmp) / "terms.txt"
        listing.write_text(terms, encoding="utf-8")
        run = subprocess.run(
            ["bash", "-c", 'source "$1" && wz_nda_scan "$2"', "_", str(SCAN), rng],
            cwd=repo, env={"PATH": "/usr/bin:/bin", "HOME": tmp, "WZ_NDA_TERMS": str(listing)},
            capture_output=True, text=True)
        return run.returncode, run.stdout + run.stderr


def message_scan(terms: str, message: str) -> tuple[int, str]:
    """Run `wz_nda_scan_message <file>` over one commit message."""
    with tempfile.TemporaryDirectory() as tmp:
        listing = Path(tmp) / "terms.txt"
        listing.write_text(terms, encoding="utf-8")
        msg = Path(tmp) / "msg.txt"
        msg.write_text(message, encoding="utf-8")
        run = subprocess.run(
            ["bash", "-c", 'source "$1" && wz_nda_scan_message "$2"', "_", str(SCAN), str(msg)],
            env={"PATH": "/usr/bin:/bin", "HOME": tmp, "WZ_NDA_TERMS": str(listing)},
            capture_output=True, text=True)
        return run.returncode, run.stdout + run.stderr


def expect(name: str, got: tuple[int, str], rc: int, needle: str | None = None) -> None:
    code, out = got
    if code != rc:
        FAILURES.append(f"{name}: rc {code}, wanted {rc}\n{out}")
    elif needle is not None and needle not in out:
        FAILURES.append(f"{name}: output lacks {needle!r}\n{out}")


def main() -> int:
    if not SCAN.is_file():
        print(f"nda-scan selftest: FAIL {SCAN} is missing")
        return 1

    word = "secretword\n"
    shape = "re:\\bTKT-[0-9]+\\b\n"

    # The fixed-string half, unchanged: the control that the rewrite did not
    # break what already worked.
    expect("word blocks", scan(word, "a\n", "a\nhas secretword here\n"), 1, "BLOCKED")
    expect("word substring passes", scan(word, "a\n", "a\nsecretwords\n"), 0)

    # The shape half. A ticket id is blocked wherever it stands in an added line.
    expect("shape blocks an added id", scan(shape, "a\n", "a\nsee TKT-1234 for why\n"), 1, "TKT-1234")
    expect("shape blocks a longer id", scan(shape, "a\n", "a\n// TKT-99999 --\n"), 1, "TKT-99999")
    # Near misses the boundary and the digits must not catch.
    expect("shape: prefix alone passes", scan(shape, "a\n", "a\nthe TKT- prefix\n"), 0)
    expect("shape: glued prefix passes", scan(shape, "a\n", "a\nXTKT-12 is not one\n"), 0)
    expect("shape: other prefix passes", scan(shape, "a\n", "a\nABC-1234\n"), 0)

    # Where the lists are found. An integrator account receives one in its home (the fleet
    # registry's hook_files) and its clone may keep another in `.git/`: the scan reads every
    # list there is and matches the terms of all of them, so neither list can take a term out
    # of the other's, not by lacking it and not by declaring itself empty. Neither list is the
    # refusal, and it names both places. The control: the home list is read at all.
    other = "otherword\n"
    expect("home list blocks", scan_located(None, word, "has secretword here\n"), 1, "BLOCKED")
    expect("home list blocks a message in a clone with no list",
           scan_located(None, word, "plain\n", message="about secretword"), 1, "commit message")
    expect("a declared-empty repo list does not hide the home list's term",
           scan_located("!acknowledged-empty\n", word, "has secretword here\n"), 1, "BLOCKED")
    expect("a repo list lacking the home list's term still blocks",
           scan_located(other, word, "has secretword here\n"), 1, "BLOCKED")
    expect("a repo list lacking the home list's term still blocks a message",
           scan_located(other, word, "plain\n", message="about secretword"), 1, "commit message")
    expect("repo list blocks beside a home list",
           scan_located(word, "!acknowledged-empty\n", "has secretword here\n"), 1, "BLOCKED")
    expect("both lists declared empty pass",
           scan_located("!acknowledged-empty\n", "!acknowledged-empty\n", "plain\n"), 0,
           "DECLARED EMPTY")
    expect("no list refuses and names the home place",
           scan_located(None, None, "plain\n"), 2, ".config/watching-zenoh/nda-terms.txt")
    # What the verdict read is said with it, each list by where it was found and its count,
    # and never by its path or a digest, which a public log could carry.
    both = scan_located(other, word, "plain\n")
    expect("the clean line names the lists it read", both, 0, "lists: git 1 term(s), home 1 term(s)")
    if "sha256" in both[1] or "nda-terms.txt" in both[1]:
        FAILURES.append(f"a clean line names a list's path or digest\n{both[1]}")

    # A range git cannot read gives no diff and no messages, which reads as clean: refused.
    expect("a range git cannot read refuses",
           scan_range(word, "base.." + "0" * 39 + "1"), 2, "cannot read the range")
    expect("a readable range still blocks", scan_range(word, "base..HEAD"), 1, "BLOCKED")

    # A diff that only DELETES the vocabulary is a scrub and must go through.
    expect("deleting an id passes", scan(shape, "a\nsee TKT-1234\n", "a\nsee the round\n"), 0)
    # A line that is UNCHANGED context is not an added line.
    expect("untouched id passes", scan(shape, "TKT-1234 stays\n", "TKT-1234 stays\nnew line\n"), 0)

    # The sealed ledger (mnemosyne Round 1344): a line MOVED from the store's main file into
    # a segment was published where it stood, so the move passes; a line the ledger did not
    # hold before is added wherever it lands, and a move between two ordinary files is two
    # files, not one record, so it is still an added line.
    main = "docs/.atomic/workspace.atomic.json"
    seg = "docs/.atomic/ledger/segment-0001.json"
    old = "  \"decision\": \"see TKT-1234\",\n"
    expect("ledger move passes",
           scan_files(shape, {main: "{\n" + old + "}\n"}, {main: "{\n}\n", seg: "{\n" + old + "}\n"}), 0)
    expect("a new line in a segment blocks",
           scan_files(shape, {main: "{\n" + old + "}\n"},
                      {main: "{\n}\n", seg: "{\n" + old + "  \"x\": \"TKT-9\",\n}\n"}), 1, "segment-0001.json")
    expect("a move between ordinary files blocks",
           scan_files(shape, {"a.txt": "keep\nsee TKT-1234\n", "b.txt": "other\n"},
                      {"a.txt": "keep\n", "b.txt": "other\nsee TKT-1234\n"}), 1, "b.txt")

    # A queue item on an older branch is graded for what it adds past the commit it shares
    # with the branch, never for what the branch changed since: a line the branch scrubbed
    # after the item branched is no line the item adds. The item's own term still blocks.
    held = "a\nhas secretword here\n"
    expect("an item on an older branch is not graded for the branch's lines",
           scan_item(word, held, "a\n", held + "clean line\n"), 0, "clean")
    expect("an item on an older branch is graded for its own lines",
           scan_item(word, "a\n", "a\nb\n", "a\nadds secretword\n"), 1, "BLOCKED")
    # Every file whose added lines hold a term is named, and a file whose do not is not.
    named = scan_files(word, {"a.txt": "x\n", "b.txt": "y\n", "c.txt": "z\n"},
                       {"a.txt": "x\nsecretword\n", "b.txt": "y\nclean\n" * 200, "c.txt": "z\nsecretword too\n"})
    expect("each file with a term is named", named, 1, "in a.txt")
    expect("each file with a term is named, the last too", named, 1, "in c.txt")
    if "in b.txt" in named[1]:
        FAILURES.append(f"a file whose added lines hold no term was named\n{named[1]}")

    # The commit messages of the range, where the known incident put it.
    expect("message id blocks", scan(shape, "a\n", "a\nb\n", second_msg="fix TKT-77 thing"), 1, "commit message")
    expect("message word blocks", scan(word, "a\n", "a\nb\n", second_msg="about secretword"), 1, "commit message")

    # Both kinds in one list, and a list of ONLY patterns is a real list, not an
    # empty one.
    expect("mixed list, word", scan(word + shape, "a\n", "a\nsecretword\n"), 1)
    expect("mixed list, shape", scan(word + shape, "a\n", "a\nTKT-5\n"), 1)
    expect("patterns only, clean", scan(shape, "a\n", "a\nnothing\n"), 0, "1 term(s)")

    # An uncompilable pattern matches nothing and would green every push, which
    # is the failure this gate exists to refuse: it must REFUSE, not pass, and say (2) that the
    # list, which is the machine's, is what is wrong and not the range.
    expect("bad pattern refuses", scan("re:(\n", "a\n", "a\nTKT-1\n"), 2, "not a valid")
    # An EMPTY pattern is the opposite failure: it matches every line, so it
    # would block every push and get the list ripped out.
    expect("empty pattern refuses", scan("re:\n", "a\n", "a\nb\n"), 2, "would match every line")
    # One bad pattern among good ones still refuses: the list is one input.
    expect("bad pattern among good refuses", scan(word + "re:(\n", "a\n", "a\nb\n"), 2, "not a valid")

    # The list itself: absent refuses, declared-empty passes -- as before.
    expect("declared empty passes", scan("!acknowledged-empty\n", "a\n", "a\nTKT-1\n"), 0, "DECLARED EMPTY")
    expect("comments only refuses", scan("# nothing\n", "a\n", "a\nb\n"), 2)

    # The message door the commit-msg hook calls, so the refusal comes at commit
    # time and not as a stranded commit at push time.
    expect("message door blocks id", message_scan(shape, "fix: thing (TKT-9)\n"), 1, "TKT-9")
    expect("message door passes", message_scan(shape, "fix: thing\n\n- a bullet\n"), 0)
    expect("message door word", message_scan(word, "about secretword\n"), 1)

    if FAILURES:
        print(f"nda-scan selftest: FAIL ({len(FAILURES)} case(s))")
        for failure in FAILURES:
            print("  - " + failure.replace("\n", "\n    "))
        return 1
    print("nda-scan selftest: OK (fixed-string and pattern terms, blocked and passing, both ways)")
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
