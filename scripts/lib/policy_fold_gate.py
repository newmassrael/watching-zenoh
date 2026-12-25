#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a branch on a policy's value reads it by the build's domain.

## Why the branch

A policy whose domain the build leaves at one value is a constant of the build: a `Bound` of it
holds no byte and its `get` is the build's default, decided while the build is compiled
(crates/wz-session-core/src/policy_binding.rs). The value then travels: copied out of the snapshot
into a field of a stack, a socket's options, an argument. Once it has left the `Bound` the compiler
no longer knows it, and a branch on it links the code of every value, including the values the
domain leaves out. What a value selects is selected at a branch, so the branch is where the
build's domain must be read again: `PolicyValue::in_build` is that read, free where the domain is
wider (it is the value itself) and the build's default where it is one value. A field or an
argument that only carries the value onward selects nothing; holding every carrier to a type would
miss the locals and arguments a value also travels in, and would hold carriers that select nothing.

## The reading

Every Rust file under `crates/*/src`, but the generated policy module itself and test code: a file
under a `tests` directory, named `tests.rs` or `*_tests.rs`, a module file a `#[cfg(test)]`
declaration brings in (with the files under its directory), and every item under `#[cfg(test)]` or
`#[cfg(all(test, ...))]`. Comments and the bodies of literals are blanked first (rust_comments.py).
The policies are the types the generated module implements `PolicyValue` for, each with the variants
its enum declares. A branch on a policy's value is:

    a match whose arms' patterns name a variant of it        the scrutinee
    matches!(<expr>, <variant>...)                           <expr>
    if let / while let <pattern naming a variant> = <expr>   <expr>
    <expr> == <variant>, <variant> != <expr>, ...            <expr>

A variant read as a number (`<variant> as u64`) is a constant, not a branch on a value. The read is
the build's when the expression, its outer parentheses, a leading `*` or `&` taken off:

    ends in .in_build() or .get() (a Bound's read), or is in_build(<expr>), the const form
    ends in .map(in_build) or .map(PolicyValue::in_build), an Option of one
    calls one of the snapshot's accessors (the generated module's
      const fn <name>(&self) -> <policy> whose body is a Bound's read)
    calls an accessor of the tree's own: a fn <name>(&self) -> <policy> whose body is one
      expression read so (`derive_accessors`, read until none is added), matched by its
      name and the policy the branch names
    is the policy's DEFAULT, or a variant itself

and a tuple is when one of its elements is. `.get()` is read by its name, so a `Cell` of a
policy's value reads as the build's: a blind spot this reading accepts.

## The table

`deploy/policy_fold_ratchet.json`, schema `wz-policy-fold-ratchet/1`: every branch whose read is not the
build's, counted by the file, the innermost function around it and the policy, as
`<file>::<fn>::<policy>`, under `sites`. A row under `kept` is one whose branch takes a value
the build's domain does not bound (a program's own option for one object, beside the session's
policy), with its reason: it is left out of `sites`, and a kept row the tree no longer reaches
fails. The table is the tree's: a branch the table does not hold is a growth,
and a row the tree no longer reaches is a fall the table must take in the same commit, so each step
of the replacement (docs/size/steps/in-build.md) lowers it and none raises it.

  python3 scripts/lib/policy_fold_gate.py --check
  python3 scripts/lib/policy_fold_gate.py --table      the table the tree gives, on stdout
  python3 scripts/lib/policy_fold_gate.py --selftest

Exit codes: 0 the table is the tree's, or the selftest passed; 1 a branch the table does not
hold, a row the tree no longer reaches, or a table or generated module that cannot be read; 2 usage.
"""

from __future__ import annotations

import json
import re
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_comments import strip_comments  # noqa: E402

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {"--check": ("crates/**/*.rs", "deploy/policy_fold_ratchet.json")}

ROOT = Path(__file__).resolve().parents[2]
#: The generated policy module: the policies, their variants and the snapshot's accessors.
GENERATED = "crates/wz-session-core/src/policy_generated.rs"
#: The ratchet's table.
TABLE = "deploy/policy_fold_ratchet.json"
SCHEMA = "wz-policy-fold-ratchet/1"
ABOUT = ("Every branch on a policy's value that does not read it by the build's domain "
         "(.in_build(), a Bound's get, a snapshot accessor), counted by <file>::<fn>::<policy>; "
         "held by scripts/lib/policy_fold_gate.py, only falling.")

_TEST_ATTR = re.compile(r"#\[cfg\((?:test|all\(\s*test\b[^\]]*)\)\]")
_TEST_MOD = re.compile(r"#\[cfg\((?:test|all\(\s*test\b[^\]]*)\)\]\s*(?:#\[[^\]]*\]\s*)*"
                       r"(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
_FN = re.compile(r"\bfn\s+(\w+)")
_ENUM = re.compile(r"^pub enum (\w+) \{\n(.*?)^\}", re.M | re.S)
_VARIANT = re.compile(r"^\s+([A-Z]\w*)\s*(?:=\s*[^,]+)?,\s*$", re.M)
_ACCESSOR = re.compile(r"pub const fn (\w+)\(&self\) -> (\w+) \{\s*self\.\w+\.get\(\)\s*\}")
_KEYWORDS = ("if", "while", "return", "match", "else", "in", "break", "let", "mut", "move")


class Policies:
    """The policies of the generated module: each one's variants, and the snapshot's accessors."""

    def __init__(self, generated: str):
        implemented = set(re.findall(r"^impl PolicyValue for (\w+)", generated, re.M))
        self.variants: dict[str, set[str]] = {}
        for name, body in _ENUM.findall(generated):
            if name in implemented:
                self.variants[name] = set(_VARIANT.findall(body))
        missing = sorted(implemented - set(self.variants))
        if missing:
            raise ValueError(f"{GENERATED}: no enum read for the policies {', '.join(missing)}")
        self.accessors = {name for name, ty in _ACCESSOR.findall(generated) if ty in self.variants}
        #: The tree's own accessors, by name and policy: each `fn <name>(&self) -> <policy>` whose
        #: body is one expression read by the build's domain (`derive_accessors`).
        self.derived: set[tuple[str, str]] = set()
        names = "|".join(sorted(self.variants, key=len, reverse=True))
        self.path = re.compile(r"\b(" + names + r")::([A-Z]\w*)\b")
        self.returns = re.compile(r"\bfn\s+(\w+)\s*\(\s*&\s*self\s*\)\s*->\s*(?:[\w:]*::)?(" + names + r")\s*\{")

    def variant_at(self, text: str, start: int = 0):
        """The first variant of a policy named in `text` from `start`, read as a value: not a
        constant of the type (`DEFAULT`, `ALL`) and not cast to a number."""
        for found in self.path.finditer(text, start):
            if found.group(2) not in self.variants[found.group(1)]:
                continue
            if re.match(r"\s*as\b", text[found.end():]):
                continue
            return found
        return None


def brace_pairs(code: str) -> dict[int, int]:
    """Each `{` of `code` (comments and literals blanked) to its `}`."""
    stack: list[int] = []
    pairs: dict[int, int] = {}
    for at, char in enumerate(code):
        if char == "{":
            stack.append(at)
        elif char == "}" and stack:
            pairs[stack.pop()] = at
    return pairs


def _blank_span(chars: list[str], start: int, end: int) -> None:
    for at in range(start, min(end, len(chars))):
        if chars[at] != "\n":
            chars[at] = " "


def blank_tests(code: str) -> str:
    """`code` with every item under a test-only `cfg` blanked, lines kept."""
    pairs = brace_pairs(code)
    chars = list(code)
    for found in _TEST_ATTR.finditer(code):
        at = found.end()
        while at < len(code) and code[at] not in "{;":
            at += 1
        end = pairs.get(at, at) if at < len(code) and code[at] == "{" else at
        _blank_span(chars, found.start(), end + 1)
    return "".join(chars)


def is_test_path(rel: str) -> bool:
    """Whether the file at `rel` is test code by its path alone."""
    return "/tests/" in rel or rel.endswith("/tests.rs") or rel.endswith("_tests.rs")


def test_modules(rel: str, code: str) -> list[str]:
    """The paths, from the root, a `#[cfg(test)] mod <name>;` of the file `rel` brings in: the file
    of the module and the directory of its own modules, as rustc looks for them."""
    here = rel.rsplit("/", 1)[0]
    stem = rel.rsplit("/", 1)[1][:-3]
    base = here if stem in ("lib", "main", "mod") else f"{here}/{stem}"
    out: list[str] = []
    for name in _TEST_MOD.findall(code):
        out += [f"{base}/{name}.rs", f"{base}/{name}/"]
    return out


def _outer(expr: str) -> str:
    expr = expr.strip()
    while True:
        stripped = expr.lstrip("*&").strip()
        if stripped.startswith("mut "):
            stripped = stripped[4:].strip()
        if stripped.startswith("(") and _closes_at(stripped, 0) == len(stripped) - 1 and "," not in _top(stripped[1:-1]):
            stripped = stripped[1:-1].strip()
        if stripped == expr:
            return expr
        expr = stripped


def _closes_at(text: str, at: int) -> int:
    depth = 0
    for index in range(at, len(text)):
        if text[index] in "([{":
            depth += 1
        elif text[index] in ")]}":
            depth -= 1
            if depth == 0:
                return index
    return -1


def _top(text: str) -> str:
    """`text` with every bracketed part blanked, so a comma left is at its top level."""
    out: list[str] = []
    depth = 0
    for char in text:
        if char in "([{":
            depth += 1
        out.append(char if depth == 0 else " ")
        if char in ")]}":
            depth -= 1
    return "".join(out)


def _elements(expr: str) -> list[str]:
    expr = _outer(expr)
    if expr.startswith("(") and _closes_at(expr, 0) == len(expr) - 1:
        inner = expr[1:-1]
        top = _top(inner)
        cuts = [-1] + [at for at, char in enumerate(top) if char == ","] + [len(inner)]
        return [inner[a + 1:b].strip() for a, b in zip(cuts, cuts[1:]) if inner[a + 1:b].strip()]
    return [expr]


def folded(expr: str, policies: Policies, policy: str | None = None) -> bool:
    """Whether `expr` reads a policy's value (of `policy`, where the branch names it) by the build's
    domain (the module's section "The reading")."""
    for element in _elements(expr):
        element = _outer(element)
        if re.search(r"\.(?:in_build|get)\(\)$", element) or element.endswith("::DEFAULT"):
            return True
        if re.search(r"\.map\((?:[\w:]*::)?in_build\)$", element):
            return True
        call = re.match(r"(?:[\w:]*::)?in_build\(", element)
        if call and _closes_at(element, call.end() - 1) == len(element) - 1:
            return True
        called = re.search(r"(?:^|\.)(\w+)\(\)$", element)
        if called and (called.group(1) in policies.accessors or (called.group(1), policy) in policies.derived):
            return True
        whole = policies.variant_at(element)
        if whole and whole.start() == element.rfind(whole.group(0)) and element.endswith(whole.group(0)) \
                and re.fullmatch(r"[\w:]*", element[:whole.start()]):
            return True
    return False


def _left_operand(code: str, at: int) -> str:
    index = at - 1
    depth = 0
    while index >= 0:
        char = code[index]
        if char in ")]":
            depth += 1
        elif char in "([":
            if depth == 0:
                break
            depth -= 1
        elif depth == 0 and (char in ",;{}=<>&|!?" or (char == ":" and code[index - 1:index + 1] != "::"
                                                        and code[index:index + 2] != "::")):
            break
        index -= 1
    expr = code[index + 1:at].strip()
    words = expr.split()
    while words and words[0] in _KEYWORDS:
        words.pop(0)
    return " ".join(words)


def _right_operand(code: str, at: int) -> str:
    index = at
    depth = 0
    while index < len(code):
        char = code[index]
        if char in "([":
            depth += 1
        elif char in ")]":
            if depth == 0:
                break
            depth -= 1
        elif depth == 0 and (char in ",;{}=<>|?" or code.startswith("&&", index)):
            break
        index += 1
    return code[at:index].strip()


def _match_patterns(body: str) -> list[str]:
    """The patterns of a match's arms, guards taken off, from its body between the braces."""
    patterns: list[str] = []
    at = 0
    while at < len(body):
        arrow = body.find("=>", at)
        if arrow < 0:
            break
        pattern = body[at:arrow]
        guard = re.search(r"\bif\b", _top(pattern))
        patterns.append(pattern[:guard.start()] if guard else pattern)
        at = arrow + 2
        while at < len(body) and body[at].isspace():
            at += 1
        if at < len(body) and body[at] == "{":
            close = _closes_at(body, at)
            at = len(body) if close < 0 else close + 1
            while at < len(body) and (body[at].isspace() or body[at] == ","):
                at += 1
            continue
        depth = 0
        while at < len(body):
            char = body[at]
            if char in "([{":
                depth += 1
            elif char in ")]}":
                depth -= 1
            elif char == "," and depth == 0:
                at += 1
                break
            at += 1
    return patterns


def branches(code: str, policies: Policies) -> list[tuple[str, int, str, str, bool]]:
    """Every branch on a policy's value in `code` (comments, literals and tests blanked): its
    policy, its offset, the expression it reads, how it branches, and whether the read is the build's."""
    pairs = brace_pairs(code)
    out: list[tuple[str, int, str, str, bool]] = []
    for found in re.finditer(r"\bmatch\b", code):
        brace = code.find("{", found.end())
        if brace < 0 or ";" in code[found.end():brace] or brace not in pairs:
            continue
        scrutinee = code[found.end():brace]
        for pattern in _match_patterns(code[brace + 1:pairs[brace]]):
            named = policies.variant_at(pattern)
            if named:
                out.append((named.group(1), found.start(), " ".join(scrutinee.split()), "match",
                            folded(scrutinee, policies, named.group(1))))
                break
    for found in re.finditer(r"\bmatches!\(", code):
        close = _closes_at(code, found.end() - 1)
        inner = code[found.end():close]
        comma = _top(inner).find(",")
        if comma < 0:
            continue
        named = policies.variant_at(inner, comma)
        if named:
            expr = inner[:comma]
            out.append((named.group(1), found.start(), " ".join(expr.split()), "matches!",
                        folded(expr, policies, named.group(1))))
    for found in re.finditer(r"\b(?:if|while)\s+let\b", code):
        brace = code.find("{", found.end())
        head = code[found.end():brace]
        equal = re.search(r"(?<![=!<>])=(?![=>])", head)
        if brace < 0 or not equal or ";" in head:
            continue
        named = policies.variant_at(head[:equal.start()])
        if named:
            expr = head[equal.end():]
            out.append((named.group(1), found.start(), " ".join(expr.split()), "let",
                        folded(expr, policies, named.group(1))))
    for found in re.finditer(r"==|!=", code):
        left = _left_operand(code, found.start())
        right = _right_operand(code, found.end())
        for side, other in ((left, right), (right, left)):
            named = policies.variant_at(side)
            if named and _outer(side).endswith(named.group(0)) and re.fullmatch(r"[\w:]*", _outer(side)):
                out.append((named.group(1), found.start(), " ".join(other.split()), found.group(0),
                            folded(other, policies, named.group(1))))
                break
    _ = pairs
    return sorted(out, key=lambda row: row[1])


def enclosing_fn(code: str, pairs: dict[int, int], at: int) -> str:
    """The name of the innermost function whose body holds the offset `at` of `code`, or `<item>`."""
    name = "<item>"
    start = -1
    for found in _FN.finditer(code, 0, at):
        brace = found.end()
        while brace < len(code) and code[brace] not in "{;":
            brace += 1
        if brace < at and code[brace] == "{" and pairs.get(brace, -1) > at and brace > start:
            name, start = found.group(1), brace
    return name


def own_impls(code: str, policies: Policies) -> str:
    """`code` with `Self::` spelled as the policy inside each `impl` block of a policy's type, so a
    method of the type that branches on `self` is read as any other branch on its value."""
    pairs = brace_pairs(code)
    spans: list[tuple[int, int, str]] = []
    for found in re.finditer(r"\bimpl\b(?:\s*<[^>{]*>)?\s+(?:[\w:<>, ]+\s+for\s+)?(?:[\w:]*::)?(\w+)\s*\{", code):
        if found.group(1) in policies.variants and found.end() - 1 in pairs:
            spans.append((found.end(), pairs[found.end() - 1], found.group(1)))
    for start, end, name in sorted(spans, reverse=True):
        code = code[:start] + re.sub(r"\bSelf::", f"{name}::", code[start:end]) + code[end:]
    return code


def code_of(text: str, policies: Policies) -> str:
    """`text` as the reading reads it: comments, literals and test items blanked, `Self` named."""
    return own_impls(blank_tests(strip_comments(text, blank_literals=True)), policies)


def derive_accessors(codes: list[str], policies: Policies) -> None:
    """Add to `policies.derived` every `fn <name>(&self) -> <policy>` of `codes` whose body is one
    expression read by the build's domain, until no more is found: an accessor may read another."""
    candidates: list[tuple[str, str, str]] = []
    for code in codes:
        pairs = brace_pairs(code)
        for found in policies.returns.finditer(code):
            brace = found.end() - 1
            body = code[brace + 1:pairs.get(brace, brace)].strip()
            if body and ";" not in body:
                candidates.append((found.group(1), found.group(2), body))
    grew = True
    while grew:
        grew = False
        for name, policy, body in candidates:
            if (name, policy) not in policies.derived and folded(body, policies, policy):
                policies.derived.add((name, policy))
                grew = True


def file_sites(rel: str, text: str, policies: Policies, code: str | None = None) -> dict[str, int]:
    """The rows of the file `rel` with the text `text` (read as `code`, where it is already): each
    branch not read by the build's domain."""
    if code is None:
        code = code_of(text, policies)
    pairs = brace_pairs(code)
    rows: dict[str, int] = {}
    for policy, at, _expr, _how, is_folded in branches(code, policies):
        if not is_folded:
            key = f"{rel}::{enclosing_fn(code, pairs, at)}::{policy}"
            rows[key] = rows.get(key, 0) + 1
    return rows


def tree_sites(root: Path) -> dict[str, int]:
    """The table the tree at `root` gives."""
    policies = Policies((root / GENERATED).read_text(encoding="utf-8"))
    files = sorted(path.relative_to(root).as_posix() for path in (root / "crates").glob("*/src/**/*.rs"))
    texts = {rel: (root / rel).read_text(encoding="utf-8", errors="replace") for rel in files}
    excluded: list[str] = []
    for rel, text in texts.items():
        if _TEST_MOD.search(text):
            excluded += test_modules(rel, strip_comments(text))
    impl = re.compile(r"\bimpl\b[^{;]*\b(?:" + "|".join(policies.variants) + r")\s*\{")
    codes: dict[str, str] = {}
    for rel in files:
        if rel == GENERATED or is_test_path(rel) or any(rel == ex or (ex.endswith("/") and rel.startswith(ex))
                                                        for ex in excluded):
            continue
        text = texts[rel]
        if policies.path.search(text) or impl.search(text) or policies.returns.search(text):
            codes[rel] = code_of(text, policies)
    derive_accessors(list(codes.values()), policies)
    rows: dict[str, int] = {}
    for rel, code in codes.items():
        rows.update(file_sites(rel, texts[rel], policies, code))
    return dict(sorted(rows.items()))


def table_of(rows: dict[str, int], kept: dict[str, str] | None = None) -> str:
    """The table of `rows`, the ones of them `kept` left out under their reasons."""
    kept = kept or {}
    return json.dumps({"about": ABOUT, "schema": SCHEMA, "kept": dict(sorted(kept.items())),
                       "sites": {key: count for key, count in rows.items() if key not in kept}}, indent=2) + "\n"


def compare(held: dict[str, int], now: dict[str, int]) -> list[str]:
    """What keeps the table `held` from being the tree's `now`: each growth, then each fall."""
    out: list[str] = []
    for key in sorted(set(held) | set(now)):
        was, is_now = held.get(key, 0), now.get(key, 0)
        if is_now > was:
            out.append(f"{key}: {is_now} branch(es) on the policy's value, the table holds {was}: read it by the "
                       "build's domain at the branch (.in_build(), PolicyValue in wz_session_core::policy_binding)")
        elif is_now < was:
            out.append(f"{key}: {is_now} branch(es) left, the table holds {was}: lower the row in {TABLE} "
                       "(python3 scripts/lib/policy_fold_gate.py --table)")
    return out


def kept_findings(kept: dict[str, str], now: dict[str, int]) -> list[str]:
    """What keeps the rows `kept` from being the tree's: a row the tree no longer reaches, or one with
    no reason."""
    out: list[str] = []
    for key, reason in sorted(kept.items()):
        if key not in now:
            out.append(f"{key}: kept, and the tree has no such branch: take it out of {TABLE}'s kept rows")
        elif not isinstance(reason, str) or not reason.strip():
            out.append(f"{key}: kept with no reason: say why the branch takes a value the domain does not bound")
    return out


def check(root: Path) -> int:
    try:
        table = json.loads((root / TABLE).read_text(encoding="utf-8"))
        if table.get("schema") != SCHEMA or not isinstance(table.get("sites"), dict) \
                or not isinstance(table.get("kept", {}), dict):
            raise ValueError(f"{TABLE}: not a table of schema {SCHEMA}")
        now = tree_sites(root)
    except (OSError, ValueError) as err:
        print(f"  policy-fold: {err}", file=sys.stderr)
        return 1
    kept = table.get("kept", {})
    found = kept_findings(kept, now) + compare(table["sites"], {k: v for k, v in now.items() if k not in kept})
    now = {k: v for k, v in now.items() if k not in kept}
    for finding in found:
        print(f"  policy-fold: {finding}", file=sys.stderr)
    print(f"  policy-fold: {sum(now.values())} branch(es) in {len(now)} row(s) not read by the build's domain, "
          f"{len(kept)} kept: {'FAIL' if found else 'OK'}")
    return 1 if found else 0


_FIXTURE_GENERATED = """
pub enum Pace {
    /// a
    Slow,
    Fast,
}

pub enum Other {
    One,
}

pub enum NotAPolicy {
    Slow,
}

impl PolicyValue for Pace {}
impl PolicyValue for Other {}

impl SessionPolicy {
    pub const fn pace(&self) -> Pace {
        self.pace.get()
    }
}
"""


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool) -> None:
        if not ok:
            failures.append(what)

    policies = Policies(_FIXTURE_GENERATED)
    expect("the policies are the types that implement PolicyValue, with their enums' variants",
           policies.variants == {"Pace": {"Slow", "Fast"}, "Other": {"One"}})
    expect("an accessor is a snapshot's const fn that returns a Bound's read", policies.accessors == {"pace"})
    try:
        Policies("impl PolicyValue for Lost {}\n")
        expect("a policy whose enum is not read is refused", False)
    except ValueError:
        pass

    def rows(text: str) -> dict[str, int]:
        return file_sites("crates/a/src/x.rs", text, policies)

    expect("a match on a carried value is a row by its function and policy",
           rows("fn f(p: Pace) {\n match p {\n Pace::Slow => a(),\n Pace::Fast => {}\n }\n}\n")
           == {"crates/a/src/x.rs::f::Pace": 1})
    for what, text in (("in_build", "match p.in_build() {"), ("a Bound's get", "match self.pace.get() {"),
                       ("an accessor", "match policy().pace() {"), ("the default", "match Pace::DEFAULT {"),
                       ("in_build under parentheses", "match (p.in_build()) {"),
                       ("a tuple one of whose elements is read", "match (step, p.in_build()) {")):
        expect(f"a match read by {what} is no row",
               rows(f"fn f(p: Pace) {{\n {text}\n Pace::Slow => a(),\n _ => {{}}\n }}\n}}\n") == {})
    expect("a match whose arms name no policy's variant is no row, though its body does",
           rows("fn f(p: u8) {\n match p {\n 0 => g(Pace::Slow),\n _ => {}\n }\n}\n") == {})
    expect("a nested match is read by its own arms, not its outer one's",
           rows("fn f(p: u8, q: Pace) {\n match p {\n 0 => match q.in_build() {\n Pace::Slow => 1,\n _ => 2,\n },\n"
                " _ => 3,\n }\n}\n") == {})
    expect("a variant of a type that is not a policy is no row",
           rows("fn f(p: NotAPolicy) {\n match p {\n NotAPolicy::Slow => a(),\n }\n}\n") == {})
    expect("a comparison with a variant is a row on the side that is not the variant, either way round",
           rows("fn f(p: Pace) -> bool {\n p == Pace::Slow || Pace::Fast != self.q\n}\n")
           == {"crates/a/src/x.rs::f::Pace": 2})
    expect("a comparison read by the build's domain is no row",
           rows("fn f(p: Pace) -> bool {\n if p.in_build() == Pace::Slow && *q.in_build() != Pace::Fast { true } "
                "else { false }\n}\n") == {})
    expect("a variant cast to a number is a constant, no branch",
           rows("fn f(code: u64) -> bool {\n code == Pace::Slow as u64\n}\n") == {})
    expect("matches! and if let read their expression",
           rows("fn f(p: Pace) {\n if matches!(p, Pace::Slow | Pace::Fast) {}\n if let Pace::Slow = p {}\n"
                " if matches!(p.in_build(), Pace::Slow) {}\n}\n")
           == {"crates/a/src/x.rs::f::Pace": 2})
    expect("the innermost function names the row, and a branch outside any function is <item>",
           rows("fn outer() {\n fn inner(p: Other) -> bool { p == Other::One }\n}\n"
                "const X: bool = matches!(Q, Other::One);\n")
           == {"crates/a/src/x.rs::inner::Other": 1, "crates/a/src/x.rs::<item>::Other": 1})
    expect("a branch in a comment, a literal or a test-only item is no row",
           rows("// match p { Pace::Slow => 1 }\nfn f() { let s = \"p == Pace::Slow\"; }\n"
                "#[cfg(test)]\nmod tests {\n fn t(p: Pace) -> bool { p == Pace::Slow }\n}\n"
                "#[cfg(all(test, feature = \"x\"))]\nfn u(p: Pace) -> bool { p == Pace::Fast }\n") == {})
    expect("a method of a policy's own type that branches on self is a row; one reading self.in_build() is none",
           rows("impl Pace {\n fn bits(self) -> u8 {\n match self {\n Self::Slow => 1,\n Self::Fast => 2,\n }\n }\n"
                " fn wide(self) -> bool { self.in_build() == Self::Fast }\n}\n"
                "impl From<Pace> for u8 {\n fn from(p: Pace) -> u8 { matches!(p, Self::Slow) as u8 }\n}\n")
           == {"crates/a/src/x.rs::bits::Pace": 1})
    expect("a trait's impl for a policy's type reads Self as the policy",
           rows("impl core::fmt::Display for Other {\n fn fmt(&self) -> bool { *self == Self::One }\n}\n")
           == {"crates/a/src/x.rs::fmt::Other": 1})
    expect("a branch under a cfg that test is one arm of is read",
           rows("#[cfg(any(test, feature = \"x\"))]\nfn u(p: Pace) -> bool { p == Pace::Fast }\n")
           == {"crates/a/src/x.rs::u::Pace": 1})
    expect("a test module declared in lib.rs is its file and directory beside it",
           test_modules("crates/a/src/lib.rs", "#[cfg(test)]\nmod checks;\nmod real;\n")
           == ["crates/a/src/checks.rs", "crates/a/src/checks/"])
    expect("a test module declared in a module file is under that module's directory",
           test_modules("crates/a/src/net.rs", "#[cfg(test)]\n#[path = \"x\"]\npub(crate) mod probes;\n")
           == ["crates/a/src/net/probes.rs", "crates/a/src/net/probes/"])
    expect("tests by path", [is_test_path(p) for p in ("crates/a/src/tests.rs", "crates/a/src/x_tests.rs",
                                                       "crates/a/tests/t.rs", "crates/a/src/x.rs")]
           == [True, True, True, False])
    policies.derived.clear()
    derive_accessors([code_of("impl Params {\n pub const fn rule(&self) -> Pace { self.policy.pace() }\n"
                              " fn outer(&self) -> Pace { self.rule() }\n fn raw(&self) -> Pace { self.pace }\n"
                              " fn two(&self) -> Pace { let p = self.pace; p.in_build() }\n}\n", policies)],
                     policies)
    expect(f"an accessor of the tree's own is one whose one expression is read by the domain, through another "
           f"too ({policies.derived})", policies.derived == {("rule", "Pace"), ("outer", "Pace")})
    expect("a branch on the tree's accessor is no row; on one that reads a field it is",
           rows("fn f(x: Params) -> bool {\n x.outer() == Pace::Slow || x.raw() == Pace::Fast\n}\n")
           == {"crates/a/src/x.rs::f::Pace": 1})
    expect("an accessor is matched by the policy the branch names",
           rows("fn f(x: Params) -> bool {\n x.rule() == Other::One\n}\n") == {"crates/a/src/x.rs::f::Other": 1})
    expect("the const form in_build(<expr>) and an Option mapped by it are reads of the domain",
           rows("const fn f(p: Pace, o: Option<Pace>) -> u8 {\n match in_build(p) {\n Pace::Slow => 1,\n _ => 2,\n }\n"
                " + match o.map(PolicyValue::in_build) {\n Some(Pace::Fast) => 1,\n _ => 0,\n }\n}\n") == {})
    expect("in_build applied to part of an expression is not a read of the whole",
           rows("fn f(p: Pace) -> bool {\n pick(in_build(p), q) == Pace::Slow\n}\n") == {"crates/a/src/x.rs::f::Pace": 1})
    policies.derived.clear()
    expect("a kept row the tree no longer reaches, or one with no reason, is a finding",
           [line.split(": ", 1)[1][:4] for line in kept_findings({"a::f::P": "a program's option", "b::g::P": " ",
                                                                  "c::h::P": "gone"}, {"a::f::P": 1, "b::g::P": 1})]
           == ["kept", "kept"] and len(kept_findings({"a::f::P": "why"}, {"a::f::P": 2})) == 0)
    expect("a table leaves its kept rows out of its sites",
           json.loads(table_of({"a::f::P": 1, "b::g::P": 2}, {"a::f::P": "why"}))
           == {"about": ABOUT, "schema": SCHEMA, "kept": {"a::f::P": "why"}, "sites": {"b::g::P": 2}})
    expect("a growth and a fall are both findings, the first naming in_build and the second the table",
           [line.split(": ", 1)[1][:1] for line in compare({"a::f::P": 2, "b::g::P": 1}, {"a::f::P": 3})]
           == ["3", "0"] and "in_build" in compare({}, {"a::f::P": 1})[0]
           and TABLE in compare({"a::f::P": 1}, {})[0])
    expect("a table equal to the tree is no finding", compare({"a::f::P": 1}, {"a::f::P": 1}) == [])
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / GENERATED).parent.mkdir(parents=True)
        (root / GENERATED).write_text(_FIXTURE_GENERATED)
        (root / "crates/a/src/net").mkdir(parents=True)
        (root / "crates/a/src/lib.rs").write_text("#[cfg(test)]\nmod checks;\nmod net;\n"
                                                  "fn f(p: Pace) -> bool { p == Pace::Slow }\n")
        (root / "crates/a/src/checks.rs").write_text("fn t(p: Pace) -> bool { p == Pace::Slow }\n")
        (root / "crates/a/src/net/mod.rs").write_text("fn g(p: Other) -> bool { p.in_build() == Other::One }\n")
        now = tree_sites(root)
        expect(f"the tree's table: each file read, tests and the generated module left out ({now})",
               now == {"crates/a/src/lib.rs::f::Pace": 1})
        (root / "deploy").mkdir()
        (root / TABLE).write_text(table_of(now))
        expect("a table written from the tree checks", check(root) == 0)
        (root / TABLE).write_text(table_of({}))
        expect("a branch the table does not hold fails", check(root) == 1)
        (root / TABLE).write_text(table_of(now, {"crates/a/src/lib.rs::f::Pace": "a program's option"}))
        expect("a branch kept under a reason checks", check(root) == 0)
        (root / TABLE).write_text(table_of({}, {"crates/a/src/gone.rs::f::Pace": "a program's option"}))
        expect("a kept row the tree does not reach fails", check(root) == 1)
    for failure in failures:
        print(f"  policy_fold_gate selftest FAIL: {failure}", file=sys.stderr)
    print(f"  policy_fold_gate selftest: {'FAIL' if failures else 'OK'}")
    return 1 if failures else 0


def main() -> int:
    argv = sys.argv[1:]
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(ROOT)
    if argv == ["--table"]:
        try:
            sys.stdout.write(table_of(tree_sites(ROOT)))
        except (OSError, ValueError) as err:
            print(f"  policy-fold: {err}", file=sys.stderr)
            return 1
        return 0
    print("usage: policy_fold_gate.py --check | --table | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
