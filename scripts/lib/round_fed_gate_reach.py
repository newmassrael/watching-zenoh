#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2576 (no register item) -- the reader of a Python gate's subprocess calls,
kept for the module that imports it. This file is NOT the gate.

The round-fed gate reach gate is the wz-verify port of this module
(`tools/wz-verify`), and the pre-push hook and Layer C0 run it as
`bash scripts/wz-verify.sh round_fed_gate_reach`. The seed rules, the closure,
the deferrals and the selftest are the port's and nowhere else.

The file stays only until its importer is ported, and holds only what it uses:

    module_invocations   script_exercise_census

with its minimal closure, `SUBPROCESS_CALLS`, the call spellings it accepts as
running another gate. The reader is a second copy of the port's, which is the
residue this file carries until its importer is ported: a call spelling changed
in the port is changed here in the same commit, or the two readers disagree
about what a gate runs.
"""

from __future__ import annotations

import ast

#: The call spellings `module_invocations` accepts as RUNNING another gate:
#: `subprocess.run`/`check_call`/`check_output`/`call`/`Popen`, by the
#: attribute or bare name. A spelling absent here reports the callee unreached,
#: which is a finding someone answers rather than a silence.
SUBPROCESS_CALLS = frozenset(
    {"run", "call", "check_call", "check_output", "Popen"}
)


def module_invocations(src: str, population: set[str]) -> set[str]:
    """Which population modules THIS module names as a string constant in code.

    R2686 — the reach question is "does a push RUN this gate", and until now it
    was answered by reading the hook's text alone. A gate the hook runs may run
    another: `changed_crate_packages.py` shells out to `doclink_dependents.py`,
    which is how gate 4 gets its Layer C1bz population. Textually the hook
    stopped naming `doclink_dependents.py` the moment that call moved one level
    down, and this gate reported it unreached while every push still ran it.

    The alternatives were both worse than widening the reader. A DEFERRED row
    would have been FALSE -- the gate is not deferred, it runs on every push --
    and re-adding a direct hook call would run the same expansion twice per
    push to satisfy a text match. Neither is a measurement.

    ⛔ A MENTION IS NOT A CALL, and the first cut of this got that wrong in the
    loud direction -- worth recording because the tree has the same error filed
    as a search defect ("counting NAMES and calling it counting CALLS"). Reading
    any code-position string constant made the hook appear to run `bump_sweep`,
    `capi_c_abi_pin`, `cdylib_soname_gate`, `debt_plane_census` and
    `prose_named_identifier_gate` -- every one a module that some corpus-wide
    gate ENUMERATES by name. Five false reaches, each contradicting a DEFERRED
    row that was correct.

    So the rule is a CALL: a string naming a population module that reaches the
    argument list of a `subprocess` invocation, either written there or bound to
    a name first (`DOCLINK = ... / "doclink_dependents.py"`, then
    `subprocess.run([sys.executable, str(DOCLINK), ...])`, which is the shape
    that prompted this). Docstrings fall out for free: nothing in one reaches a
    call's arguments.

    ⚠ THE ERROR DIRECTION IS CHOSEN. An invocation spelled in a way this cannot
    see is reported UNREACHED -- a false finding someone must answer, which is
    loud. The opposite, a mention read as a call, is silent under-reporting, and
    under-reporting is the one defect this gate must not have. A file that does
    not parse contributes nothing, for the same reason.
    """
    try:
        tree = ast.parse(src)
    except SyntaxError:
        return set()

    def py_names(node) -> set[str]:
        found: set[str] = set()
        for sub in ast.walk(node):
            if isinstance(sub, ast.Constant) and isinstance(sub.value, str):
                name = sub.value.strip().rsplit("/", 1)[-1]
                if name in population:
                    found.add(name)
        return found

    # A name bound to a module path anywhere in the file, so the common
    # module-level-constant spelling is followed rather than missed.
    bindings: dict[str, set[str]] = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign) and node.value is not None:
            found = py_names(node.value)
            if found:
                for target in node.targets:
                    if isinstance(target, ast.Name):
                        bindings.setdefault(target.id, set()).update(found)
        elif isinstance(node, ast.AnnAssign) and node.value is not None:
            found = py_names(node.value)
            if found and isinstance(node.target, ast.Name):
                bindings.setdefault(node.target.id, set()).update(found)

    out: set[str] = set()
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        func = node.func
        callee = (
            func.attr
            if isinstance(func, ast.Attribute)
            else func.id if isinstance(func, ast.Name) else ""
        )
        if callee not in SUBPROCESS_CALLS:
            continue
        for arg in list(node.args) + [kw.value for kw in node.keywords if kw.value]:
            out |= py_names(arg)
            for sub in ast.walk(arg):
                if isinstance(sub, ast.Name) and sub.id in bindings:
                    out |= bindings[sub.id]
    return out
