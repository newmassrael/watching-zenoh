#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the pins copied from the SCE submodule, each held to its own.

    sce_pin_copies.py --check
    sce_pin_copies.py --selftest

bx reads the version of a tool of bx.toml (`version_file`) and the inputs of its install from
files of this repository alone, and some tools a lane needs are pinned by SCE, in a file of the
submodule vendor/sce. Each such pin is copied into a file of this repository, which the tool's
entry reads, and `--check` (Layer C0) holds every copy to its source value for value: a pin SCE
moved with the submodule and this repository did not is a finding, as are a pin the copy lacks
and one its source no longer holds.

- `scripts/formal-tools.json`: the entries `java` and `tlc` of the toolchain SCE's judge pins
  (`vendor/sce/sce-build/src/formal/toolchain.json`), read by `[tools.jre]` and `[tools.tlc]`
  and installed from by `formal_tools.py --store`;
- `scripts/arm-gnu-toolchain.pins`: the assignments `ARM_GNU_TOOLCHAIN_REV` and
  `ARM_GNU_TOOLCHAIN_SHA256` of SCE's installer of the Arm GNU Toolchain
  (`vendor/sce/scripts/install_arm_gnu_toolchain.sh`), read by `[tools.arm-gnu-toolchain]` and
  installed from by `scripts/install-arm-gnu-toolchain.sh`.

`--check` exits 0 when every copy holds its source's pins, 1 with a line per pin that does not,
and 2, no verdict, when a source is absent (the submodule not checked out). `--selftest` checks
the readers and the comparison on literals.
"""

import argparse
import collections
import json
import os
import re
import sys

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

SCALAR = re.compile(r'^([A-Z_][A-Z0-9_]*)="([^"]*)"$')
ARRAY_OPEN = re.compile(r"^([A-Z_][A-Z0-9_]*)=\($")
ARRAY_ITEM = re.compile(r'^\s+"([^"]*)"$')


class NoVerdict(Exception):
    """A source of a copy cannot be read: the copy is judged by nothing."""


def json_pins(text):
    """The entries of a JSON object, by name."""
    data = json.loads(text)
    if not isinstance(data, dict):
        raise ValueError("not a JSON object")
    return data


def shell_pins(text):
    """The assignments of a shell script at the start of a line: `NAME="value"` as a string and
    `NAME=(` with one quoted item a line up to `)` as a list. Any other line is not a pin."""
    out = {}
    lines = text.split("\n")
    i = 0
    while i < len(lines):
        scalar = SCALAR.match(lines[i])
        opened = ARRAY_OPEN.match(lines[i])
        if scalar:
            out[scalar.group(1)] = scalar.group(2)
        elif opened:
            items = []
            i += 1
            while i < len(lines) and lines[i] != ")":
                item = ARRAY_ITEM.match(lines[i])
                if not item:
                    raise ValueError("the array %s holds the line %r" % (opened.group(1), lines[i]))
                items.append(item.group(1))
                i += 1
            if i == len(lines):
                raise ValueError("the array %s is never closed" % opened.group(1))
            out[opened.group(1)] = items
        i += 1
    return out


Copy = collections.namedtuple("Copy", "copy source names read")

COPIES = (
    Copy("scripts/formal-tools.json", "vendor/sce/sce-build/src/formal/toolchain.json",
         ("java", "tlc"), json_pins),
    Copy("scripts/arm-gnu-toolchain.pins", "vendor/sce/scripts/install_arm_gnu_toolchain.sh",
         ("ARM_GNU_TOOLCHAIN_REV", "ARM_GNU_TOOLCHAIN_SHA256"), shell_pins),
)


def findings(entry, text_of):
    """What `entry`'s copy holds other than its source's pins; `text_of(path)` reads a file of the
    repository, None when it is absent."""
    copied_text, source_text = text_of(entry.copy), text_of(entry.source)
    if source_text is None:
        raise NoVerdict("%s is absent, so %s is held to nothing; run: git submodule update "
                        "--init vendor/sce" % (entry.source, entry.copy))
    if copied_text is None:
        return ["%s is absent: copy %s of %s into it" % (entry.copy, ", ".join(entry.names),
                                                          entry.source)]
    copied, pinned = entry.read(copied_text), entry.read(source_text)
    out = []
    for name in entry.names:
        if name not in copied:
            out.append("%s does not copy %s of %s" % (entry.copy, name, entry.source))
        elif name not in pinned:
            out.append("%s copies %s, which %s no longer pins" % (entry.copy, name, entry.source))
        elif copied[name] != pinned[name]:
            out.append("%s copies %s as %r, and %s pins it as %r: copy the source's"
                       % (entry.copy, name, copied[name], entry.source, pinned[name]))
    extra = sorted(set(copied) - set(entry.names))
    if extra:
        out.append("%s holds %s, which no tool reads from it" % (entry.copy, ", ".join(extra)))
    return out


def repo_text(path):
    full = os.path.join(REPO, path)
    if not os.path.isfile(full):
        return None
    with open(full, encoding="utf-8") as f:
        return f.read()


def check(copies, text_of, out=sys.stdout, err=sys.stderr):
    found = []
    try:
        for entry in copies:
            found += findings(entry, text_of)
    except NoVerdict as e:
        print("sce-pin-copies: no verdict: %s" % e, file=err)
        return 2
    for f in found:
        print("sce-pin-copies: FAIL %s" % f, file=err)
    if found:
        return 1
    print("sce-pin-copies: %d cop(ies) hold the pins of their sources: %s"
          % (len(copies), ", ".join(e.copy for e in copies)), file=out)
    return 0


def selftest():
    fails = []
    script = ('#!/bin/sh\nset -eu\nREV="1.2"\nROOT="${ROOT:-$HOME/x}"\n'
              'SUMS=(\n    "a 01"\n    "b 02"\n)\necho "$REV"\n')
    if shell_pins(script) != {"REV": "1.2", "ROOT": "${ROOT:-$HOME/x}", "SUMS": ["a 01", "b 02"]}:
        fails.append("the shell reader read %r" % shell_pins(script))
    for bad in ('SUMS=(\n    "a"\n', 'SUMS=(\n    a\n)\n'):
        try:
            shell_pins(bad)
            fails.append("the shell reader took %r" % bad)
        except ValueError:
            pass
    pins = Copy("c.sh", "s.sh", ("REV", "SUMS"), shell_pins)
    chain = Copy("c.json", "s.json", ("java",), json_pins)
    source_json = '{"java": {"version": "9", "sha256": "ab"}, "other": {"version": "1"}}'
    copy_sh = '# copied\nREV="1.2"\nSUMS=(\n    "a 01"\n    "b 02"\n)\n'
    cases = (
        ("whole copies", {"c.sh": copy_sh, "s.sh": script,
                          "c.json": '{"java": {"version": "9", "sha256": "ab"}}',
                          "s.json": source_json}, (pins, chain), 0, None),
        ("a release the source moved", {"c.sh": copy_sh, "s.sh": script.replace('"1.2"', '"1.3"')},
         (pins,), 1, "copies REV as '1.2'"),
        ("a digest the source moved", {"c.sh": copy_sh, "s.sh": script.replace("b 02", "b 03")},
         (pins,), 1, "copies SUMS"),
        ("a pin the copy lacks", {"c.sh": 'REV="1.2"\n', "s.sh": script}, (pins,), 1,
         "does not copy SUMS"),
        ("a pin the source dropped", {"c.sh": copy_sh, "s.sh": 'REV="1.2"\n'}, (pins,), 1,
         "no longer pins"),
        ("a pin no tool reads", {"c.json": '{"java": {"version": "9", "sha256": "ab"}, '
                                           '"other": {"version": "1"}}', "s.json": source_json},
         (chain,), 1, "holds other"),
        ("an entry that differs in one field", {"c.json": '{"java": {"version": "9", '
                                                          '"sha256": "ac"}}', "s.json": source_json},
         (chain,), 1, "copies java"),
        ("an absent copy", {"s.sh": script}, (pins,), 1, "c.sh is absent"),
        ("an absent source", {"c.sh": copy_sh}, (pins,), 2, "no verdict"),
    )

    class Lines:
        def __init__(self):
            self.text = ""

        def write(self, s):
            self.text += s

    for what, files, copies, rc, said in cases:
        out, err = Lines(), Lines()
        got = check(copies, files.get, out, err)
        if got != rc or (said and said not in err.text):
            fails.append("%s: exit %d (expected %d), %r" % (what, got, rc, err.text))
    for entry in COPIES:
        if not entry.source.startswith("vendor/sce/") or entry.copy.startswith("vendor/"):
            fails.append("%s is not a copy into this repository of a file of vendor/sce" % (entry,))
    for f in fails:
        print("sce_pin_copies selftest: FAIL %s" % f, file=sys.stderr)
    print("sce_pin_copies selftest: %d case(s) of the check, %d failure(s)" % (len(cases), len(fails)))
    return 1 if fails else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    return check(COPIES, repo_text)


if __name__ == "__main__":
    import pathlib
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
