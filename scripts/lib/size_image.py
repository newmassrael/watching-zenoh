#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- one image of the size verdict (`scripts/size-verdict.sh`), built
as bx's product action `size-<image>` (bx.toml) and written as its receipt.

## Why a product

A verdict reads four images at a base and at a head. Each is a function of the tree it is built
from, the compiler that tree's toolchain file names, and the system tools of the machine (bx docs/rfc/
0078, 4.10), so bx keys it by them and makes it once in the fleet (bx docs/rfc/0105): a base that
every landing of one day is measured against is built once, and a commit that moves nothing an
image is built from is the same product as its parent. A size is no measurement of time, so the
action asks for no quiet machine.

## What the action is given

Its copy is the driver, the commit the verdict is run from: this file, `ship_image.py`, and
deploy/size-pair.commit, which names the commits a call that gives none builds. bx lays beside it
the sources the call names (`--source <name>=<commit>`), `toolchain` read-only and `measured` as a
repository the build may write in (bx docs/rfc/0107, 27):

- `measured` at products/size-work/<image>/tree: the tree whose image is built, projected on the paths an image
  is built from (bx docs/rfc/0107, 15), so its key is what those paths hold and not the commit;
- `toolchain` at products/size-toolchain: the `rust-toolchain.toml` whose compiler builds it. A
  verdict builds a base with the head's (see "A base built by another compiler").

## The build

The tree is built where it is laid, a place git ignores in the action's copy, and copied nowhere: a
copy wrote its half gigabyte a second time in every run. The place is the same words for one image, so the
build's paths are the same in every run of the action and a compiler cache the run is given
(`RUSTC_WRAPPER`, which `build_normalization.measured_env` keeps) is asked by the same words. A
build whose bytes are measured dates itself by its HEAD commit (`build_normalization.
source_date_epoch`), and a projected source has no commit: the tree is made a repository of one
commit at `EPOCH`, by the bx that lays it or here where it came with none (`own`), so what the
image holds is a function of the key and of nothing a commit adds. Then the tree's own program builds the image as Layer C1cs builds it (`capability_cost_gate.py`) or
links the package DLL as Layer C1pd links it (`ship_image.py`, by this driver's text), and the
lines of its receipt are written to products/size-<image>/receipt: `RSEC`/`PSEC`, `SYM`, `CAP` and
`FP` (scripts/lib/size_verdict.py, "The receipt"). The verdict adds the two lines that say where
it was built.

The program also names the file it measured, in a line of its own that is no line of the receipt
(`IMAGE <path>`), and that file is kept beside the receipt as `image` with its own suffix
(products/size-<image>/image.so, image.dll for the DLL): a size says how much moved and not what
the code became, and a verdict asked for it disassembles the two images it was handed
(scripts/size-verdict.sh, SIZE_VERDICT_ASM).

## A base built by another compiler

When the `toolchain` source names another channel than the tree's own file, the tree takes it, and
the workspace manifest's denied and forbidden lints are brought down to warnings (`warned`): a newer
compiler warns of code an older one took, and wz denies every warning. A lint level is no argument of
code generation. The receipt says so, `FP lints warned`, and stands for a base alone
(size_verdict.py, "A base a new compiler would refuse"). The file is rewritten after the commit, so
the tree reads as one with an edit, as a checkout rewritten for the build did.

## The C compiler

The images of the cost gate are built with the C compiler this driver pins (`pinned_cc.py`, read
with the driver's scripts/toolchain/cc/pin.json), whatever the measured tree's own scripts say, so a
base older than the pin is built with it as the head is. The actions that build them declare the
tool `cc` (bx.toml), so bx places them on a machine that holds it; a machine without it, or whose
entry is another release, refuses the image by name and never builds it with its own `cc`. The DLL
is linked by the toolchain `ship_image.py` names and is given none.

## Modes

- `build <image> <out>`: in the action's copy, build `<image>` (`nostd`, `pdef`, `api`, `ship`)
  and write its receipt under `<out>`; exit 1 when it is not built.
- `--selftest`: the manifest's lints, the channel read, the common capabilities, the repository of
  one commit, the receipt's lines, the image named and kept and the C compiler given, on synthetic
  input.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pinned_cc  # noqa: E402  -- the C compiler a measured build is made with

#: Each image of the verdict that is a case of capability_cost_gate.py, by the verdict's name of it.
IMAGES = {"nostd": "pico-client-coop-nostd", "pdef": "pico-default", "api": "pico-api-coop-nostd"}
#: The DLL of the pico C ABI, and the row of the images' forms (deploy/image_forms.toml, which
#: `wz_config.py --write` derives) that names the registered profile it is linked of (`ship_profile`).
SHIP, SHIP_FORM = "ship", "pico-ship-dll"
#: The images' forms, from a driver's root.
IMAGE_FORMS = Path("deploy/image_forms.toml")
#: One `key = "value"` line of a row of the images' forms, the value as the generator quotes it.
_FORM_TEXT = re.compile(r'^(\w+) = ("(?:[^"\\]|\\.)*")$')
#: Where bx lays the sources (bx.toml [actions.size-*]), from the copy's root: the measured tree at
#: `<image>/tree` below WORK, which is where it is built.
WORK, TOOLCHAIN_SOURCE = Path("products/size-work"), Path("products/size-toolchain")
#: The commit time of the measured tree's one commit (1980-01-01, the earliest an archive's file can say).
EPOCH = "315532800"
#: The file of a product that is the image's receipt.
RECEIPT = "receipt"
#: The lines of a build's output that are its receipt.
KEPT = re.compile(r"^(SYM [0-9]+|RSEC|PSEC|CAP|FP) ")
#: The line of a build's output that names the file it measured; no line of the receipt.
IMAGE_LINE = re.compile(r"^IMAGE (\S.*)$")
#: The file of a product that is the image measured, with that file's own suffix.
IMAGE_FILE = "image"
#: The fingerprint's line of a base built with its denied lints brought down to warnings.
LINTS_LINE = "FP lints warned"
#: The header of a manifest's table, and one that states lint levels.
_TABLE = re.compile(r"^\s*\[")
_LINT_TABLE = re.compile(r"^\s*\[(?:workspace\.)?lints[.\]]")
_CHANNEL = re.compile(r'^channel *= *"([^"]+)"', re.MULTILINE)

#: The program that builds one case of capability_cost_gate.py in the tree that is its working
#: directory and prints its sections, its defined symbols and the fingerprint of the machine's tools:
#: the compiler (rustc -vV), the linkers and the C driver, the C library, the digest of each start file
#: and static library the C driver links into a shared library, the linker cargo was pointed at, and
#: the digest of the library's .comment, which names what wrote it. It is the measured tree's, so it
#: reads nothing of the tree's but the build.
IMAGE_PROGRAM = """import subprocess, sys
sys.path.insert(0, 'scripts/lib')
import capability_cost_gate as g
env, prefixes = g.build_env()
case = next(c for c in g.CASES if c.id == __CASE__)
g.build(case, env, prefixes)
plan = g.case_build(case, env, prefixes=prefixes)
lib = g.SHIPPED_TARGET / case.id / plan.lib.name
print('IMAGE', lib.resolve())
for line in subprocess.run(['readelf', '-SW', str(lib)], capture_output=True, text=True,
                           check=True).stdout.splitlines():
    print('RSEC', line)
out = subprocess.run(['nm', '-S', '-C', '--size-sort', '-t', 'd', '--defined-only', str(lib)],
                     capture_output=True, text=True, check=True).stdout
for line in out.splitlines():
    p = line.split(None, 3)
    if len(p) == 4 and p[2] in 'tTrRdDbB':
        print('SYM', int(p[1]), p[2], p[3])
import hashlib, os
def said(cmd, cwd=None):
    try:
        got = subprocess.run(cmd, capture_output=True, text=True, env=plan.env, cwd=cwd, check=True)
    except (OSError, subprocess.CalledProcessError):
        return ['absent']
    return [line.strip() for line in got.stdout.splitlines() if line.strip()] or ['absent']
def digest(path):
    with open(path, 'rb') as f:
        return hashlib.sha256(f.read()).hexdigest()[:16]
for line in said(['rustc', '-vV'], cwd='crates'):
    print('FP rustc', line)
for tool in ('ld.bfd', 'ld', 'cc'):
    print('FP', tool, said([tool, '--version'])[0])
print('FP glibc', said(['getconf', 'GNU_LIBC_VERSION'])[0])
for name in ('crti.o', 'crtn.o', 'crtbeginS.o', 'crtendS.o', 'libgcc.a', 'libgcc_s.so', 'libc_nonshared.a'):
    path = said(['cc', '-print-file-name=' + name])[0]
    print('FP crt', name, digest(path) if os.path.isabs(path) and os.path.isfile(path) else 'absent')
linkers = sorted(k + '=' + os.path.basename(v) for k, v in plan.env.items()
                 if k.startswith('CARGO_TARGET_') and k.endswith('_LINKER'))
print('FP linker', ' '.join(linkers) or 'default')
comment = subprocess.run(['readelf', '-p', '.comment', str(lib)], capture_output=True, text=True).stdout
print('FP comment', hashlib.sha256(comment.encode()).hexdigest()[:16])
"""

#: How this driver's ship_image.py runs in the measured tree: as a module of that tree, which may be
#: older than the file; its `__main__` holds a tool of this tree to this tree's budget.
SHIP_RUNNER = """import sys, types
tool = types.ModuleType("ship_image")
exec(compile(sys.argv.pop(1), "ship_image.py", "exec"), tool.__dict__)
sys.exit(tool.main(sys.argv[1:]))"""


class Unbuilt(Exception):
    """An image that was not built, with why."""


def warned(manifest: str) -> str:
    """`manifest` with every lint its lint tables deny or forbid brought down to a warning."""
    out, lints = [], False
    for line in manifest.splitlines(keepends=True):
        if _TABLE.match(line):
            lints = _LINT_TABLE.match(line) is not None
        elif lints and not line.lstrip().startswith("#"):
            line = re.sub(r'"(?:deny|forbid)"', '"warn"', line)
        out.append(line)
    return "".join(out)


def channel(toolchain_file: str) -> str | None:
    """The channel a `rust-toolchain.toml` names, None when it names none."""
    m = _CHANNEL.search(toolchain_file)
    return m.group(1) if m else None


def workspace_manifest(tree: Path) -> Path:
    """The workspace manifest of `tree`: the root's, or crates/'s in a tree from before the
    workspace was rooted there."""
    root = tree / "Cargo.toml"
    return root if root.is_file() else tree / "crates" / "Cargo.toml"


def receipt_lines(output: str) -> list[str]:
    """The lines of a build's output that are its receipt."""
    return [line for line in output.splitlines() if KEPT.match(line)]


def image_of(output: str, tree: Path) -> Path:
    """The file a build's output names as the image it measured (`IMAGE_LINE`), a relative path read
    from `tree`: one line and a file, or `Unbuilt`."""
    named = [m.group(1) for m in map(IMAGE_LINE.match, output.splitlines()) if m]
    if len(named) != 1:
        raise Unbuilt(f"the build named {len(named)} image(s), not one")
    path = Path(named[0])
    path = path if path.is_absolute() else tree / path
    if not path.is_file():
        raise Unbuilt(f"the build named {path} as its image, which is no file")
    return path


def keep_image(image: Path, out: Path) -> Path:
    """`image` copied under `out` as `IMAGE_FILE` with its own suffix; the copy."""
    kept = out / (IMAGE_FILE + image.suffix)
    shutil.copyfile(image, kept)
    return kept


def _writable(tree: Path) -> None:
    """Every file and directory of `tree` writable by its owner (bx lays a source read-only)."""
    for path in [tree, *tree.rglob("*")]:
        if not path.is_symlink():
            path.chmod(path.stat().st_mode | stat.S_IWUSR)


def own(tree: Path) -> None:
    """Make the tree laid at `tree` one the build may write and date: writable, and a repository of
    one commit at `EPOCH`. One laid as a repository is both already, and is left as it is."""
    if not (tree / "crates").is_dir():
        raise Unbuilt(f"{tree} holds no tree of this repository")
    if not (tree / ".git").is_dir():
        _writable(tree)
        commit_tree(tree)


def git_env() -> dict[str, str]:
    """The environment of the tree's own git: no configuration of the machine or the caller, and
    the author and committer of the one commit at `EPOCH`."""
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    who = {"NAME": "size-image", "EMAIL": "size-image@invalid", "DATE": f"@{EPOCH} +0000"}
    env.update({f"GIT_{role}_{k}": v for role in ("AUTHOR", "COMMITTER") for k, v in who.items()})
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
    return env


def commit_tree(tree: Path) -> None:
    """Make `tree` a repository of one commit of every file it holds that its .gitignore keeps."""
    env = git_env()
    for words in (["init", "-q"], ["add", "-A"], ["-c", "core.hooksPath=" + os.devnull, "commit", "-q", "-m", "size"]):
        got = subprocess.run(["git", *words], cwd=tree, env=env, capture_output=True, text=True, check=False)
        if got.returncode != 0:
            raise Unbuilt(f"git {words[0]} in {tree}: {got.stderr.strip()[:300]}")


def take_toolchain(tree: Path, toolchain: Path) -> list[str]:
    """Give `tree` the toolchain file at `toolchain` when it names another channel than the
    tree's own, with its manifest's lints as warnings; the fingerprint's lines that say so."""
    given = (toolchain / "rust-toolchain.toml").read_text(encoding="utf-8")
    own_file = tree / "rust-toolchain.toml"
    own = own_file.read_text(encoding="utf-8") if own_file.is_file() else ""
    if channel(given) is None or channel(own) is None:
        raise Unbuilt("rust-toolchain.toml names no channel in the tree or in the toolchain source")
    if channel(given) == channel(own):
        return []
    own_file.write_text(given, encoding="utf-8")
    manifest = workspace_manifest(tree)
    manifest.write_text(warned(manifest.read_text(encoding="utf-8")), encoding="utf-8")
    return [LINTS_LINE]


def run_in(tree: Path, argv: list[str]) -> str:
    """The standard output of `argv` run in `tree` after the tree's kconfiglib is provisioned;
    its standard error goes to this one's."""
    prov = subprocess.run(["bash", "scripts/provision-kconfiglib.sh"], cwd=tree, stdout=subprocess.DEVNULL,
                          check=False)
    if prov.returncode != 0:
        raise Unbuilt(f"scripts/provision-kconfiglib.sh exited {prov.returncode} in {tree}")
    got = subprocess.run(argv, cwd=tree, stdout=subprocess.PIPE, text=True, check=False)
    if got.returncode != 0:
        raise Unbuilt(f"{' '.join(argv[:2])} ... exited {got.returncode} in {tree}")
    return got.stdout


def image_argv(image: str, driver: Path) -> list[str]:
    """The command that builds `image` in the tree it is started in and prints its receipt's lines:
    the cost gate's case by `IMAGE_PROGRAM`, or the DLL by `driver`'s ship_image.py. The one place
    each image's build is named, for this action and for the lane that reads the images at a landing (scripts/lib/landing_size.py)."""
    if image == SHIP:
        return ["python3", "-c", SHIP_RUNNER, (driver / "scripts/lib/ship_image.py").read_text(encoding="utf-8"),
                "build", "--profile", ship_profile(driver)]
    if image in IMAGES:
        return ["python3", "-c", IMAGE_PROGRAM.replace("__CASE__", repr(IMAGES[image]))]
    raise Unbuilt(f"no image {image!r}: name {', '.join([*IMAGES, SHIP])}")


def form_text(text: str, name: str, key: str) -> str:
    """The text `key` of the `[[form]]` row named `name` of an images' forms text, as
    `wz_config.emit_image_forms` writes one: a `key = "value"` a line. The floor interpreter has no
    tomllib, so this reads that shape and no other. A row or a key that is not there is `Unbuilt`."""
    for row in text.split("[[form]]")[1:]:
        fields = {m.group(1): json.loads(m.group(2))
                  for m in map(_FORM_TEXT.match, row.splitlines()) if m}
        if fields.get("name") == name:
            if key not in fields:
                raise Unbuilt(f"the image form {name} has no {key}")
            return fields[key]
    raise Unbuilt(f"no image form {name}: run scripts/lib/wz_config.py --write")


def ship_profile(driver: Path) -> str:
    """The registered profile the package DLL is linked of: `SHIP_FORM`'s, read of `driver`'s
    images' forms."""
    return form_text((driver / IMAGE_FORMS).read_text(encoding="utf-8"), SHIP_FORM, "profile")


def give_cc(image: str, use: Callable[[], object] = pinned_cc.use) -> bool:
    """Give the build of `image` the C compiler this driver pins, first on PATH of every program it
    starts (see "The C compiler"); whether it was given. Refused by name where the machine has none."""
    if image not in IMAGES:
        return False
    try:
        use()
    except pinned_cc.Refused as err:
        raise Unbuilt(f"not the C compiler this driver pins: {err}") from None
    return True


def build(image: str, out: Path, root: Path) -> list[str]:
    """The receipt of `image` built in the action's copy at `root`."""
    give_cc(image)
    tree = root / WORK / image / "tree"
    own(tree)
    extra = take_toolchain(tree, root / TOOLCHAIN_SOURCE)
    output = run_in(tree, image_argv(image, root))
    lines = receipt_lines(output) + extra
    if not any(line.startswith("FP ") for line in lines) or not any(line.startswith("SYM ") for line in lines):
        raise Unbuilt(f"the build of {image} printed no symbol or no fingerprint")
    measured = image_of(output, tree)
    out.mkdir(parents=True, exist_ok=True)
    (out / RECEIPT).write_text("".join(f"{line}\n" for line in lines), encoding="utf-8")
    keep_image(measured, out)
    return lines


# -- selftest ---------------------------------------------------------------------------------

MANIFEST = """[workspace]
members = ["a"]  # "deny" is a word of a member's here
[workspace.lints.rust]
# "deny" in a comment stays
warnings = "deny"
unsafe_code = { level = "forbid", priority = 1 }
unused = "allow"
[workspace.lints.clippy]
all = "deny"
[profile.release]
panic = "deny"
"""


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        if not ok:
            failures.append(f"{what}: {got!r}")

    changed = [(a, b) for a, b in zip(MANIFEST.splitlines(), warned(MANIFEST).splitlines()) if a != b]
    expect("each lint denied or forbidden is warned of, in the lint tables alone",
           len(warned(MANIFEST).splitlines()) == len(MANIFEST.splitlines())
           and [b for _, b in changed] == ['warnings = "warn"', 'unsafe_code = { level = "warn", priority = 1 }',
                                           'all = "warn"'], changed)
    expect("a package's own lint table is read as the workspace's",
           warned('[lints.rust]\nwarnings = "deny"\n') == '[lints.rust]\nwarnings = "warn"\n')
    expect("a manifest that denies nothing stays as it is", warned('[package]\nname = "deny"\n')
           == '[package]\nname = "deny"\n')
    expect("the channel is read, and a file that names none has none",
           channel('[toolchain]\nchannel = "1.100.0"\n') == "1.100.0" and channel("[toolchain]\n") is None)
    expect("only what a build prints as its receipt is kept",
           receipt_lines("noise\nIMAGE /t/lib.so\nRSEC  [ 1] .text\nSYM 4 T f\nSYM x\nPSEC .text 1 2\nCAP a\n"
                         "FP rustc 1\nFPX\n")
           == ["RSEC  [ 1] .text", "SYM 4 T f", "PSEC .text 1 2", "CAP a", "FP rustc 1"])
    given: list[str] = []
    expect("an image of the cost gate is given the pinned C compiler, and the DLL none",
           give_cc("nostd", lambda: given.append("nostd")) and not give_cc(SHIP, lambda: given.append(SHIP))
           and given == ["nostd"], given)

    def no_cc() -> None:
        raise pinned_cc.Refused("no cc at /pinned/bin/cc")

    try:
        give_cc("pdef", no_cc)
        failures.append("a machine without the pinned C compiler builds an image")
    except Unbuilt as err:
        expect("... and a machine without it refuses the image by name", "/pinned/bin/cc" in str(err), str(err))
    expect("the program names its case where the verdict asks", "__CASE__" in IMAGE_PROGRAM
           and "'pico-default'" in IMAGE_PROGRAM.replace("__CASE__", repr(IMAGES["pdef"])))
    # Red if either program stops naming the file it measured, or names it as a receipt's line.
    ship_text = (Path(__file__).resolve().parent / "ship_image.py").read_text(encoding="utf-8")
    expect("both programs name the file they measured, in a line the receipt does not keep",
           "print('IMAGE', lib.resolve())" in IMAGE_PROGRAM and 'print(f"IMAGE {dll.resolve()}")' in ship_text
           and receipt_lines("IMAGE /t/lib.so\n") == [])
    # Red if an image's build is named anywhere but image_argv, or names another case or profile.
    driver = Path(__file__).resolve().parents[2]
    api = image_argv("api", driver)
    ship = image_argv(SHIP, driver)
    expect("an image of the cost gate is built by its own case's program",
           api[:2] == ["python3", "-c"] and "'pico-api-coop-nostd'" in api[2] and "__CASE__" not in api[2], api[:2])
    expect("... and the DLL by the driver's ship_image.py, of the profile its form names",
           ship[:2] == ["python3", "-c"] and ship[2] == SHIP_RUNNER
           and ship[4:] == ["build", "--profile", ship_profile(driver)], ship[4:])
    # Red if the DLL's profile is read of another row or key, or a row without it is read as one.
    forms = ('# a comment\n\n[[form]]\nname = "other"\nprofile = "x"\n\n'
             f'[[form]]\nname = "{SHIP_FORM}"\nabout = "a \\"quoted\\" one"\nprofile = "p-q"\n')
    refused = []
    for name, key in ((SHIP_FORM, "package"), ("absent", "profile")):
        try:
            form_text(forms, name, key)
        except Unbuilt as err:
            refused.append(str(err))
    expect("the DLL's profile is read of its own row of the images' forms, and a row or key "
           "that is not there is refused",
           form_text(forms, SHIP_FORM, "profile") == "p-q" and form_text(forms, SHIP_FORM, "about")
           == 'a "quoted" one' and len(refused) == 2 and ship_profile(driver) != "", refused)
    try:
        image_argv("other", driver)
        failures.append("an image the verdict does not judge is given a build")
    except Unbuilt as err:
        expect("... and an image the verdict does not judge is refused by name", "'other'" in str(err), str(err))

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        tree = root / "work" / "tree"
        (tree / "crates").mkdir(parents=True)
        (tree / ".gitignore").write_text("/target\n")
        (tree / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.97.0"\n')
        (tree / "Cargo.toml").write_text(MANIFEST)
        (tree / "crates" / "a.rs").write_text("fn main() {}\n")
        (tree / "target").mkdir()
        (tree / "target" / "left").write_text("x\n")
        for path in [*tree.rglob("*")]:
            path.chmod(0o555 if path.is_dir() else 0o444)
        own(tree)
        expect("a source laid read-only is writable where it lies",
               all(path.stat().st_mode & stat.S_IWUSR for path in (tree, tree / "crates", tree / "crates" / "a.rs")))
        when = subprocess.run(["git", "log", "-1", "--format=%ct"], cwd=tree, env=git_env(), capture_output=True,
                              text=True, check=True).stdout.strip()
        listed = subprocess.run(["git", "ls-files"], cwd=tree, env=git_env(), capture_output=True, text=True,
                                check=True).stdout.split()
        expect("... and a repository of one commit at the epoch, of what its .gitignore keeps",
               when == EPOCH and "crates/a.rs" in listed and "target/left" not in listed, (when, listed))
        # Red if a source laid as a repository is committed again: its commit is the one it came with.
        head = (tree / ".git" / "logs" / "HEAD").read_text()
        (tree / "crates" / "a.rs").chmod(0o444)
        own(tree)
        expect("a source laid as a repository is left as it is",
               (tree / ".git" / "logs" / "HEAD").read_text() == head
               and not (tree / "crates" / "a.rs").stat().st_mode & stat.S_IWUSR)
        tool = root / "tool"
        tool.mkdir()
        (tool / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.97.0"\n')
        expect("the tree's own channel takes nothing", take_toolchain(tree, tool) == []
               and (tree / "Cargo.toml").read_text() == MANIFEST)
        (tool / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.100.0"\n')
        expect("another channel is taken, with the manifest's lints warned, and said",
               take_toolchain(tree, tool) == [LINTS_LINE]
               and channel((tree / "rust-toolchain.toml").read_text()) == "1.100.0"
               and (tree / "Cargo.toml").read_text() == warned(MANIFEST))
        (tool / "rust-toolchain.toml").write_text("[toolchain]\n")
        try:
            take_toolchain(tree, tool)
            failures.append("a toolchain file of no channel is taken")
        except Unbuilt:
            pass
        try:
            own(root / "tool")
            failures.append("a directory that holds no tree is built")
        except Unbuilt:
            pass

        # Red if the image is read of another line, of no tree, or kept under another name.
        built = tree / "target" / "libx.so"
        built.parent.mkdir(exist_ok=True)
        built.write_bytes(b"\x7fELF-measured")
        expect("the image is the one file the build names, a relative path read from its tree",
               image_of(f"RSEC x\nIMAGE {built}\nSYM 1 T f\n", root) == built
               and image_of("IMAGE target/libx.so\n", tree) == built)
        for what, output in (("no image line", "SYM 1 T f\n"), ("two image lines", f"IMAGE {built}\nIMAGE {built}\n"),
                             ("a file that is not there", "IMAGE target/absent.so\n")):
            try:
                image_of(output, tree)
                failures.append(f"a build output of {what} names an image")
            except Unbuilt:
                pass
        out = root / "products" / "size-api"
        out.mkdir(parents=True)
        dll = tree / "target" / "x.dll"
        dll.write_bytes(b"MZ-measured")
        kept = [keep_image(built, out), keep_image(dll, out)]
        expect("the image is kept beside the receipt as image, with its own suffix and bytes",
               kept == [out / "image.so", out / "image.dll"]
               and [p.read_bytes() for p in kept] == [b"\x7fELF-measured", b"MZ-measured"], kept)

    for failure in failures:
        print(f"size_image selftest: FAIL {failure}")
    print(f"size_image selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failure(s))")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) != 3 or argv[0] != "build":
        print("usage: size_image.py build <image> <out> | --selftest", file=sys.stderr)
        return 2
    try:
        build(argv[1], Path(argv[2]), Path.cwd())
    except (Unbuilt, OSError) as err:
        print(f"size-image: {err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
